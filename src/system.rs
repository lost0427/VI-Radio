use crate::player::hidden;
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
};

fn powershell(code: &str) -> Command {
    // PowerShell's native command-line quoting varies by host. Read the UTF-8 script from stdin.
    let mut cmd = hidden("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", code]);
    cmd
}
fn launch(control: Option<&str>) -> std::io::Result<Child> {
    let mut cmd = powershell(
        "[Console]::InputEncoding=[Text.UTF8Encoding]::new($false); & ([scriptblock]::Create([Console]::In.ReadToEnd()))",
    );
    if let Some(name) = control {
        cmd.env("VI_RADIO_CONTROL", name);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let script: &[u8] = match control {
        Some("Airplane" | "Energy" | "Night" | "Quiet") => {
            include_bytes!("../engine/settings-control.ps1")
        }
        _ => include_bytes!("../engine/system.ps1"),
    };
    child.stdin.take().unwrap().write_all(script)?;
    Ok(child)
}
pub struct Monitor {
    child: Child,
    pub events: Receiver<Value>,
}
impl Monitor {
    pub fn start() -> std::io::Result<Self> {
        let mut child = launch(None)?;
        let output = child.stdout.take().unwrap();
        let (tx, events) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Ok(data) = serde_json::from_str(&line) {
                    if tx.send(data).is_err() {
                        break;
                    }
                }
            }
        });
        Ok(Self { child, events })
    }
}
impl Drop for Monitor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn control(i: usize) -> Receiver<Result<bool, String>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let name = [
            "",
            "WiFi",
            "Bluetooth",
            "Airplane",
            "Energy",
            "Night",
            "Quiet",
            "Mute",
        ][i];
        let result = launch(Some(name))
            .and_then(Child::wait_with_output)
            .map_err(|e| e.to_string())
            .and_then(|o| {
                if o.status.success() {
                    serde_json::from_slice::<bool>(&o.stdout).map_err(|e| e.to_string())
                } else {
                    Err(String::from_utf8_lossy(&o.stderr)
                        .lines()
                        .next()
                        .unwrap_or("系统拒绝切换")
                        .to_string())
                }
            });
        let _ = tx.send(result);
    });
    rx
}

const STATE_KEYS: [&str; 8] = [
    "",
    "wifi",
    "bluetooth",
    "airplane",
    "energy",
    "night",
    "quiet",
    "mute",
];

pub fn set_state(data: &mut Value, i: usize, enabled: bool) {
    data[STATE_KEYS[i]] = enabled.into();
}

pub fn state(data: &Value, i: usize) -> Option<bool> {
    let value = data.get(*STATE_KEYS.get(i)?)?;
    if let Some(enabled) = value.as_bool() {
        return Some(enabled);
    }
    match i {
        3 => value.as_i64().map(|v| v != 0),
        1 | 2 | 4 => value.as_str().and_then(|v| match v {
            "On" => Some(true),
            "Off" | "Disabled" => Some(false),
            _ => None,
        }),
        _ => None,
    }
}
pub fn metric(data: &Value, i: usize) -> String {
    let key = [
        "brand", "user", "brand", "battery", "cpu", "memory", "disk", "rx", "tx", "gpu", "vram",
    ][i];
    if i <= 2 {
        return data[key].as_str().unwrap_or("…").into();
    }
    if i == 3 {
        return match data[key].as_str() {
            Some("NotPresent") => "交流电源".into(),
            Some(s) => {
                let label = match s {
                    "Charging" => "充电中",
                    "Discharging" => "使用电池",
                    _ => "已接通电源",
                };
                data["percent"]
                    .as_u64()
                    .map_or_else(|| label.to_string(), |p| format!("{label}  {p}%"))
            }
            None => "—".into(),
        };
    }
    let Some(v) = data[key].as_f64() else {
        return "—".into();
    };
    match i {
        7 | 8 if v < 1048576. => format!("{:.1} KiB/s", v / 1024.),
        7 | 8 => format!("{:.1} MiB/s", v / 1048576.),
        10 => format!("{:.2} GiB", v / 1073741824.),
        _ => format!("{v:.0}%"),
    }
}
