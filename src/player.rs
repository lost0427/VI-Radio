use crate::library::{Cue, LocalTrack, Track};
use serde::Deserialize;
use serde_json::json;
use std::{
    io::{self, BufRead, BufReader, Write},
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    ptr,
    sync::mpsc::{self, Receiver},
    thread,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::JobObjects::*,
};

pub fn hidden(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new(program);
    c.creation_flags(0x08000000);
    c
}

pub fn install_bin() -> PathBuf {
    crate::library::install_root().join("bin")
}

// Prefer the small audio helper in bin/; fall back to re-running this
// executable in worker mode for development builds without a packaged helper.
pub fn worker_command() -> io::Result<Command> {
    let helper = install_bin().join("vi-radio-audio.exe");
    if helper.is_file() {
        return Ok(hidden(helper));
    }
    let mut command = hidden(std::env::current_exe()?);
    command.arg("--audio-worker");
    Ok(command)
}

#[derive(Deserialize)]
pub struct Event {
    pub event: String,
    pub text: String,
}

pub struct Player {
    child: Child,
    job: HANDLE,
    pub events: Receiver<Event>,
}

impl Player {
    pub fn start(home: &Path, request: serde_json::Value) -> io::Result<Self> {
        let mut command = worker_command()?;
        command
            .env("VI_RADIO_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // The helper waits for its first input before starting any descendants.
        let mut child = command.spawn()?;
        let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = !job.is_null()
            && unsafe {
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    std::mem::size_of_val(&info) as u32,
                ) != 0
                    && AssignProcessToJobObject(job, child.as_raw_handle()) != 0
            };
        if !ok {
            let e = io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            if !job.is_null() {
                unsafe {
                    CloseHandle(job);
                }
            }
            return Err(e);
        }
        let (tx, events) = mpsc::channel();
        let stdout = child.stdout.take().unwrap();
        let mut handle = Self { child, job, events };
        writeln!(handle.child.stdin.as_mut().unwrap(), "{request}")?;
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(e) = serde_json::from_str(&line) {
                    if tx.send(e).is_err() {
                        break;
                    }
                }
            }
        });
        Ok(handle)
    }

    pub fn set_volume(&mut self, vol: u8) {
        if let Some(stdin) = self.child.stdin.as_mut() {
            let _ = writeln!(stdin, "{vol}");
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.job);
        }
        let _ = self.child.wait();
    }
}

pub fn request(
    tracks: &[Track],
    epoch: i64,
    gugu: bool,
    network: serde_json::Value,
    volume: u8,
    quality: usize,
) -> serde_json::Value {
    json!({"tracks":tracks,"epoch_ms":epoch,"gugu":gugu,"network":network,"volume":volume,"quality":quality})
}

// Resolve one track into the shared cache without starting playback.
pub fn warm(
    tracks: &[Track],
    epoch: i64,
    gugu: bool,
    network: serde_json::Value,
    quality: usize,
) -> serde_json::Value {
    json!({"tracks":tracks,"epoch_ms":epoch,"gugu":gugu,"network":network,"volume":0,"quality":quality,"warm":true})
}

pub fn spawn_warm(home: &Path, request: serde_json::Value) {
    let Ok(mut command) = worker_command() else {
        return;
    };
    command
        .env("VI_RADIO_HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else {
        return;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = writeln!(stdin, "{request}");
    }
    thread::spawn(move || {
        let _ = child.wait();
    });
}

pub fn local_request(t: &LocalTrack, volume: u8) -> serde_json::Value {
    json!({"local":t.path,"volume":volume,"epoch_ms":0,"tracks":[{"id":"","duration_ms":0,"cues":[Cue{at_ms:0,title:t.title.clone(),artist:t.artist.clone()}]}]})
}
