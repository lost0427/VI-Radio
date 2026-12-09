use crate::{
    library::{Track, home_dir, locate, now_ms},
    player::hidden,
    preferences::Network,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    io::{self, BufRead, Read, Write},
    mem::size_of,
    path::PathBuf,
    process::{Child, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::Media::Audio::{
    CALLBACK_NULL, HWAVEOUT, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WHDR_DONE,
    waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader,
    waveOutWrite,
};

#[derive(Deserialize)]
struct Request {
    tracks: Vec<Track>,
    epoch_ms: i64,
    volume: u8,
    #[serde(default)]
    local: Option<PathBuf>,
    #[serde(default)]
    gugu: bool,
    #[serde(default)]
    network: Network,
    #[serde(default)]
    quality: usize,
    #[serde(default)]
    warm: bool,
}
#[derive(Deserialize, Serialize, Clone)]
pub struct Stream {
    pub url: String,
    #[serde(default)]
    pub http_headers: BTreeMap<String, String>,
}

fn notify(kind: &str, text: &str) {
    println!("{}", serde_json::json!({"event":kind,"text":text}));
}
fn decode_error() -> io::Error {
    io::Error::other("无法解码音频，请检查音源或网络")
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// Resolved media URLs stay valid for hours, so reuse them across track
// changes and worker restarts instead of running the extractor again.
const CACHE_TTL_MS: i64 = 6 * 60 * 60 * 1000;
const CACHE_MAX_ENTRIES: usize = 512;
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Serialize, Deserialize)]
struct CachedStream {
    url: String,
    #[serde(default)]
    http_headers: BTreeMap<String, String>,
    at: i64,
}

struct Cache {
    path: PathBuf,
    map: Mutex<BTreeMap<String, CachedStream>>,
}
impl Cache {
    fn load(path: PathBuf) -> Self {
        let map = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            path,
            map: Mutex::new(map),
        }
    }
    fn get(&self, key: &str) -> Option<Stream> {
        let now = now_ms();
        let mut map = self.map.lock().ok()?;
        let entry = map.get(key)?;
        if now - entry.at > CACHE_TTL_MS {
            map.remove(key);
            return None;
        }
        Some(Stream {
            url: entry.url.clone(),
            http_headers: entry.http_headers.clone(),
        })
    }
    fn save(&self, map: &BTreeMap<String, CachedStream>) {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec(map) {
            let temp = self
                .path
                .with_extension(format!("{}.tmp", std::process::id()));
            if std::fs::write(&temp, bytes).is_ok() {
                let _ = std::fs::rename(&temp, &self.path);
            }
        }
    }
    fn put(&self, key: String, stream: &Stream) {
        let Ok(mut map) = self.map.lock() else {
            return;
        };
        let now = now_ms();
        map.insert(
            key,
            CachedStream {
                url: stream.url.clone(),
                http_headers: stream.http_headers.clone(),
                at: now,
            },
        );
        // Merge entries written by a concurrent warm helper before saving.
        if let Ok(bytes) = std::fs::read(&self.path) {
            if let Ok(disk) = serde_json::from_slice::<BTreeMap<String, CachedStream>>(&bytes) {
                for (key, entry) in disk {
                    map.entry(key).or_insert(entry);
                }
            }
        }
        map.retain(|_, entry| now - entry.at <= CACHE_TTL_MS);
        while map.len() > CACHE_MAX_ENTRIES {
            let Some(oldest) = map
                .iter()
                .min_by_key(|(_, entry)| entry.at)
                .map(|(key, _)| key.to_string())
            else {
                break;
            };
            map.remove(&oldest);
        }
        self.save(&map);
    }
    fn remove(&self, key: &str) {
        let Ok(mut map) = self.map.lock() else {
            return;
        };
        if map.remove(key).is_some() {
            self.save(&map);
        }
    }
}

fn format_selector(quality: usize) -> (&'static str, Option<&'static str>) {
    let pair = "bestaudio[protocol=https]/best[protocol=https]";
    match quality {
        2 => (pair, Some("+abr,+size")),
        1 => (pair, Some("abr:128")),
        _ => (pair, None),
    }
}

fn bundled(name: &str) -> PathBuf {
    let path = crate::player::install_bin().join(name);
    if path.is_file() {
        path
    } else {
        PathBuf::from(name)
    }
}

fn cache_key(t: &Track, req: &Request) -> String {
    let suffix = if req.gugu {
        "g".to_string()
    } else {
        req.quality.min(2).to_string()
    };
    format!("{}|{suffix}", t.id)
}

fn resolve(t: &Track, req: &Request, cache: &Cache) -> io::Result<Stream> {
    let key = cache_key(t, req);
    if let Some(stream) = cache.get(&key) {
        return Ok(stream);
    }
    let base = if t.id.starts_with("BV") {
        "https://www.bilibili.com/video/"
    } else {
        "https://www.youtube.com/watch?v="
    };
    let url = format!("{base}{}", t.id);
    let proxy = req.network.proxy(&url)?;
    let home = home_dir().join("tools");
    let mut cmd = if req.gugu {
        let gugu = home.join("gugu");
        let venv = gugu.join("venv/Scripts/python.exe");
        let mut cmd = hidden(if venv.exists() {
            venv
        } else {
            "python.exe".into()
        });
        cmd.env("PYTHONPATH", gugu)
            .env("PYTHONIOENCODING", "utf-8")
            .args(["-c", include_str!("../engine/gugu.py")]);
        cmd
    } else {
        let mut cmd = hidden(bundled("yt-dlp.exe"));
        let (selector, sort) = format_selector(req.quality.min(2));
        cmd.args([
            "--ignore-config",
            "--no-playlist",
            "--no-warnings",
            "--socket-timeout",
            "15",
            "--retries",
            "2",
            "-f",
            selector,
        ]);
        if let Some(sort) = sort {
            cmd.args(["-S", sort]);
        }
        cmd.args(["-J", "--"]).arg(url);
        cmd
    };
    crate::preferences::proxy_env(&mut cmd, proxy.as_deref());
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    if req.gugu {
        serde_json::to_writer(
            child.stdin.take().unwrap(),
            &serde_json::json!({"id":t.id,"proxy":proxy}),
        )?;
    }
    let mut stdout = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + RESOLVE_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(50));
    };
    let output = reader.join().unwrap_or_default();
    let Some(status) = status else {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "音源解析超时，请检查网络或代理",
        ));
    };
    if !status.success() {
        return Err(io::Error::other("音源解析失败，请检查来源、网络和解析器"));
    }
    let stream: Stream = serde_json::from_slice(&output)?;
    if !stream.url.starts_with("https://") {
        return Err(io::Error::other("音源未返回 HTTPS 地址"));
    }
    cache.put(key, &stream);
    Ok(stream)
}

struct Decoder {
    process: Process,
}
fn decoder(req: &Request, stream: Option<Stream>, i: usize, offset: u64) -> io::Result<Decoder> {
    let mut cmd = hidden(bundled("ffmpeg.exe"));
    cmd.args(["-hide_banner", "-nostdin", "-loglevel", "error"]);
    if let Some(stream) = stream {
        let proxy = req.network.proxy(&stream.url)?;
        let mut headers = String::new();
        for (k, v) in &stream.http_headers {
            if k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !v.contains(['\r', '\n'])
            {
                headers.push_str(&format!("{k}: {v}\r\n"));
            }
        }
        crate::preferences::proxy_env(&mut cmd, proxy.as_deref());
        cmd.args(["-rw_timeout", "15000000", "-headers", &headers]);
        let duration = req.tracks[i].duration_ms.saturating_sub(offset);
        cmd.args([
            "-ss",
            &format!("{:.3}", offset as f64 / 1000.),
            "-i",
            &stream.url,
            "-t",
            &format!("{:.3}", duration as f64 / 1000.),
        ]);
    } else {
        cmd.arg("-i").arg(req.local.as_ref().unwrap());
    }
    let child = cmd
        .args([
            "-vn", "-sn", "-dn", "-ar", "48000", "-ac", "2", "-f", "s16le", "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(Decoder {
        process: Process(child),
    })
}
fn gain(samples: &mut [u8], volume: u8) {
    if volume == 100 {
        return;
    }
    if volume == 0 {
        samples.fill(0);
        return;
    }
    for s in samples.chunks_exact_mut(2) {
        let v = i16::from_le_bytes([s[0], s[1]]) as i32 * i32::from(volume) / 100;
        s.copy_from_slice(&(v as i16).to_le_bytes());
    }
}

// Raw PCM output: 48 kHz, 16-bit, stereo.
const RATE: usize = 48_000;
const CHANNELS: usize = 2;
const BYTES_PER_FRAME: usize = CHANNELS * 2;
const BYTES_PER_SEC: usize = RATE * BYTES_PER_FRAME;
const BUFFER_BYTES: usize = BYTES_PER_SEC / 10;
const BUFFER_COUNT: usize = 4;

fn sink() -> io::Result<Box<dyn Write + Send>> {
    if std::env::var_os("VI_RADIO_NULL_AUDIO").is_some() {
        return Ok(Box::new(NullSink::default()));
    }
    Ok(Box::new(WaveSink::open()?))
}

// Paces discard writes at the real playback rate so timing logic still holds.
#[derive(Default)]
struct NullSink {
    budget: f64,
}
impl Write for NullSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.budget += buf.len() as f64;
        let millis = (self.budget / (BYTES_PER_SEC as f64 / 1000.)) as u64;
        if millis > 0 {
            self.budget -= millis as f64 * (BYTES_PER_SEC as f64 / 1000.);
            thread::sleep(Duration::from_millis(millis));
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct WaveHandle(HWAVEOUT);
unsafe impl Send for WaveHandle {}

struct WaveSink {
    tx: SyncSender<Vec<u8>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl WaveSink {
    fn open() -> io::Result<Self> {
        let handle = unsafe { open_device()? };
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(4);
        let worker = thread::spawn(move || unsafe { pump(handle, rx) });
        Ok(Self {
            tx,
            worker: Some(worker),
        })
    }
}
impl Write for WaveSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.tx
            .send(buf.to_vec())
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "音频设备已关闭"))?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Drop for WaveSink {
    fn drop(&mut self) {
        // Drop the sender first so the pump drains and exits.
        let (dummy, _) = mpsc::sync_channel(1);
        drop(std::mem::replace(&mut self.tx, dummy));
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

unsafe fn open_device() -> io::Result<WaveHandle> {
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: CHANNELS as u16,
        nSamplesPerSec: RATE as u32,
        nAvgBytesPerSec: BYTES_PER_SEC as u32,
        nBlockAlign: BYTES_PER_FRAME as u16,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let mut handle: HWAVEOUT = std::ptr::null_mut();
    let code = unsafe { waveOutOpen(&mut handle, WAVE_MAPPER, &format, 0, 0, CALLBACK_NULL) };
    if code != 0 {
        return Err(io::Error::other(format!("无法打开音频设备（{code}）")));
    }
    Ok(WaveHandle(handle))
}

struct Slot {
    data: Box<[u8]>,
    header: Box<WAVEHDR>,
}

unsafe fn pump(handle: WaveHandle, rx: Receiver<Vec<u8>>) {
    unsafe {
    let mut slots: Vec<Slot> = (0..BUFFER_COUNT)
        .map(|_| {
            let data = vec![0u8; BUFFER_BYTES].into_boxed_slice();
            let mut header = Box::new(WAVEHDR::default());
            header.lpData = data.as_ptr() as _;
            header.dwBufferLength = BUFFER_BYTES as u32;
            Slot { data, header }
        })
        .collect();
    let mut prepared = 0;
    for slot in &mut slots {
        if waveOutPrepareHeader(handle.0, slot.header.as_mut(), size_of::<WAVEHDR>() as u32) != 0 {
            break;
        }
        prepared += 1;
    }
    if prepared == BUFFER_COUNT {
        let mut pending: VecDeque<u8> = VecDeque::new();
        let mut queued = [false; BUFFER_COUNT];
        let mut closed = false;
        loop {
            if !closed {
                loop {
                    match rx.try_recv() {
                        Ok(chunk) => pending.extend(chunk),
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            closed = true;
                            break;
                        }
                    }
                }
            }
            let mut wrote = false;
            for i in 0..BUFFER_COUNT {
                let free = !queued[i] || (slots[i].header.dwFlags & WHDR_DONE) != 0;
                if free && pending.len() >= BUFFER_BYTES {
                    for (j, byte) in pending.drain(..BUFFER_BYTES).enumerate() {
                        slots[i].data[j] = byte;
                    }
                    slots[i].header.dwFlags &= !WHDR_DONE;
                    slots[i].header.dwBufferLength = BUFFER_BYTES as u32;
                    if waveOutWrite(handle.0, slots[i].header.as_mut(), size_of::<WAVEHDR>() as u32)
                        == 0
                    {
                        queued[i] = true;
                        wrote = true;
                    }
                }
            }
            let drained = closed && pending.is_empty();
            let done = slots
                .iter()
                .enumerate()
                .all(|(i, slot)| !queued[i] || (slot.header.dwFlags & WHDR_DONE) != 0);
            if drained && done {
                break;
            }
            if !wrote {
                thread::sleep(Duration::from_millis(5));
            }
        }
    }
    waveOutReset(handle.0);
    for slot in &mut slots {
        waveOutUnprepareHeader(handle.0, slot.header.as_mut(), size_of::<WAVEHDR>() as u32);
    }
    waveOutClose(handle.0);
    }
}

fn play(req: Arc<Request>, volume: &AtomicU8, cache: Arc<Cache>) -> io::Result<()> {
    let online = req.local.is_none();
    let (mut i, mut offset, mut source);
    if online {
        let (mut index, mut position) = locate(&req.tracks, req.epoch_ms, now_ms());
        let mut stream = resolve(&req.tracks[index], &req, &cache)?;
        // Only re-resolve if the broadcast clock moved past the whole track
        // while the extractor was running. A single retry, never a loop.
        if position >= req.tracks[index].duration_ms {
            let (current, next_position) = locate(&req.tracks, req.epoch_ms, now_ms());
            index = current;
            position = next_position;
            stream = resolve(&req.tracks[index], &req, &cache)?;
        }
        i = index;
        offset = position;
        source = decoder(&req, Some(stream), i, offset).map_err(|e| {
            cache.remove(&cache_key(&req.tracks[i], &req));
            e
        })?;
    } else {
        i = 0;
        offset = 0;
        source = decoder(&req, None, 0, 0)?;
    }
    let mut out = sink()?;
    loop {
        let t = &req.tracks[i];
        let next = (i + 1) % req.tracks.len();
        let mut pending = None;
        let mut sent = 0u64;
        let mut tail = 0;
        let mut last_cue = None;
        let mut buf = [0u8; 16384];
        let mut last = Instant::now();
        let mut input = source.process.0.stdout.take().unwrap();
        loop {
            let n = input.read(&mut buf[tail..]).map_err(|e| {
                cache.remove(&cache_key(t, &req));
                e
            })?;
            if n == 0 {
                break;
            }
            if online && last.elapsed().as_secs() > 7 {
                cache.remove(&cache_key(t, &req));
                return Err(io::Error::other("广播已重新定位"));
            }
            last = Instant::now();
            let used = n + tail;
            let whole = used / 4 * 4;
            tail = used - whole;
            let pos = offset + sent / 192;
            let cue = t.cue(pos);
            if last_cue != Some(cue.at_ms) {
                notify("cue", &format!("{}\n{}", cue.title, cue.artist));
                last_cue = Some(cue.at_ms);
            }
            if online && pending.is_none() && t.duration_ms.saturating_sub(pos) <= 30_000 {
                let req = req.clone();
                let cache = cache.clone();
                pending = Some(thread::spawn(move || {
                    let stream = resolve(&req.tracks[next], &req, &cache)?;
                    decoder(&req, Some(stream), next, 0)
                }));
            }
            gain(&mut buf[..whole], volume.load(Ordering::Relaxed));
            out.write_all(&buf[..whole])?;
            sent += whole as u64;
            buf.copy_within(whole..used, 0);
        }
        if !source.process.0.wait()?.success() || sent == 0 {
            cache.remove(&cache_key(t, &req));
            return Err(decode_error());
        }
        if !online {
            drop(out);
            return Ok(());
        }
        if sent / 192 + offset + 1000 < t.duration_ms {
            cache.remove(&cache_key(t, &req));
            return Err(decode_error());
        }
        source = match pending {
            Some(p) => {
                let result = p.join().map_err(|_| decode_error())?;
                match result {
                    Ok(decoder) => decoder,
                    Err(e) => {
                        cache.remove(&cache_key(&req.tracks[next], &req));
                        return Err(e);
                    }
                }
            }
            None => decoder(&req, Some(resolve(&req.tracks[next], &req, &cache)?), next, 0)
                .map_err(|e| {
                    cache.remove(&cache_key(&req.tracks[next], &req));
                    e
                })?,
        };
        i = next;
        offset = 0;
    }
}

pub fn worker() -> i32 {
    let result = (|| -> io::Result<()> {
        let mut line = String::new();
        io::stdin().lock().read_line(&mut line)?;
        let req: Request = serde_json::from_str(&line)?;
        if req.tracks.is_empty()
            || req.tracks.iter().any(|t| {
                t.cues.first().map(|c| c.at_ms) != Some(0)
                    || (req.local.is_none() && t.duration_ms == 0)
            })
        {
            return Err(io::Error::other("节目表无效"));
        }
        let cache = Arc::new(Cache::load(home_dir().join("stream-cache.json")));
        if req.warm {
            let (i, _) = locate(&req.tracks, req.epoch_ms, now_ms());
            let _ = resolve(&req.tracks[i], &req, &cache);
            return Ok(());
        }
        let volume = Arc::new(AtomicU8::new(req.volume.min(100)));
        let v = volume.clone();
        thread::spawn(move || {
            for line in io::stdin().lock().lines().map_while(Result::ok) {
                if let Ok(n) = line.parse::<u8>() {
                    v.store(n.min(100), Ordering::Relaxed);
                }
            }
        });
        let req = Arc::new(req);
        if let Err(e) = play(req.clone(), &volume, cache.clone()) {
            if req.local.is_some() || e.kind() == io::ErrorKind::TimedOut {
                return Err(e);
            }
            notify("cue", "正在重新连接…");
            play(req, &volume, cache)?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            notify("ended", "");
            0
        }
        Err(e) => {
            notify("error", &e.to_string());
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adjusts_full_range_pcm_without_overflow() {
        let mut b = [0, 128, 255, 127, 0, 0];
        gain(&mut b, 50);
        assert_eq!(b, [0, 192, 255, 63, 0, 0]);
        gain(&mut b, 0);
        assert_eq!(b, [0; 6]);
    }
    #[test]
    fn quality_selectors_cap_bitrate() {
        assert_eq!(format_selector(0).1, None);
        assert_eq!(format_selector(1).1, Some("abr:128"));
        assert_eq!(format_selector(2).1, Some("+abr,+size"));
    }
}
