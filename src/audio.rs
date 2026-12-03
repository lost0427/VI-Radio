use crate::{
    library::{Track, home_dir, locate, now_ms},
    player::hidden,
    preferences::Network,
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::{self, BufRead, Read, Write},
    path::PathBuf,
    process::{Child, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    thread,
    time::Instant,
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
}
#[derive(Deserialize)]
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

fn resolve(t: &Track, req: &Request, proxy: Option<&str>) -> io::Result<Stream> {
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
        let exe = home.join("yt-dlp.exe");
        let mut cmd = hidden(if exe.is_file() {
            exe
        } else {
            "yt-dlp.exe".into()
        });
        let base = if t.id.starts_with("BV") {
            "https://www.bilibili.com/video/"
        } else {
            "https://www.youtube.com/watch?v="
        };
        cmd.args([
            "--ignore-config",
            "--no-playlist",
            "--no-warnings",
            "--socket-timeout",
            "15",
            "--retries",
            "2",
            "-f",
            "bestaudio[protocol=https]/best[protocol=https]",
            "-J",
            "--",
        ])
        .arg(format!("{base}{}", t.id));
        cmd
    };
    crate::preferences::proxy_env(&mut cmd, proxy);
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
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(io::Error::other("音源解析失败，请检查来源、网络和解析器"));
    }
    let stream: Stream = serde_json::from_slice(&output.stdout)?;
    if !stream.url.starts_with("https://") {
        return Err(io::Error::other("音源未返回 HTTPS 地址"));
    }
    Ok(stream)
}

// Keep the relay alive while FFmpeg uses its seekable URL.
struct Decoder {
    process: Process,
    _relay: Option<crate::relay::Relay>,
}
fn decoder(
    req: &Request,
    stream: Option<Stream>,
    i: usize,
    offset: u64,
    proxy: Option<&str>,
) -> io::Result<Decoder> {
    let mut cmd = hidden("ffmpeg.exe");
    cmd.args(["-hide_banner", "-nostdin", "-loglevel", "error"]);
    let mut relay = None;
    if let Some(stream) = stream {
        let url = if proxy.is_some_and(|p| !p.is_empty()) {
            let r = crate::relay::Relay::new(stream, proxy.map(str::to_owned))?;
            let url = r.url.clone();
            relay = Some(r);
            url
        } else {
            let mut headers = String::new();
            for (k, v) in stream.http_headers {
                if k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    && !v.contains(['\r', '\n'])
                {
                    headers.push_str(&format!("{k}: {v}\r\n"));
                }
            }
            crate::preferences::proxy_env(&mut cmd, proxy);
            cmd.args(["-rw_timeout", "15000000", "-headers", &headers]);
            stream.url
        };
        let duration = req.tracks[i].duration_ms - offset;
        cmd.args([
            "-ss",
            &format!("{:.3}", offset as f64 / 1000.),
            "-i",
            &url,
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
        _relay: relay,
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

fn play(req: Arc<Request>, volume: &AtomicU8) -> io::Result<()> {
    let online = req.local.is_none();
    let proxy = if online { req.network.proxy()? } else { None };
    let mut i = 0;
    let mut offset = 0;
    let mut source = if online {
        loop {
            i = locate(&req.tracks, req.epoch_ms, now_ms()).0;
            let stream = resolve(&req.tracks[i], &req, proxy.as_deref())?;
            let (current, pos) = locate(&req.tracks, req.epoch_ms, now_ms());
            if current == i {
                offset = pos;
                break decoder(&req, Some(stream), i, pos, proxy.as_deref())?;
            }
        }
    } else {
        decoder(&req, None, 0, 0, None)?
    };
    let mut sink = Process(
        hidden("ffplay.exe")
            .args([
                "-nodisp",
                "-autoexit",
                "-loglevel",
                "error",
                "-probesize",
                "32",
                "-analyzeduration",
                "0",
                "-f",
                "s16le",
                "-ar",
                "48000",
                "-ch_layout",
                "stereo",
                "-i",
                "pipe:0",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?,
    );
    let mut out = sink.0.stdin.take().unwrap();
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
            let n = input.read(&mut buf[tail..])?;
            if n == 0 {
                break;
            }
            if online && last.elapsed().as_secs() > 7 {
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
                let proxy = proxy.clone();
                pending = Some(thread::spawn(move || {
                    let stream = resolve(&req.tracks[next], &req, proxy.as_deref())?;
                    decoder(&req, Some(stream), next, 0, proxy.as_deref())
                }));
            }
            gain(&mut buf[..whole], volume.load(Ordering::Relaxed));
            out.write_all(&buf[..whole])?;
            sent += whole as u64;
            buf.copy_within(whole..used, 0);
        }
        if !source.process.0.wait()?.success() || sent == 0 {
            return Err(decode_error());
        }
        if !online {
            drop(out);
            return if sink.0.wait()?.success() {
                Ok(())
            } else {
                Err(io::Error::other("音频输出失败"))
            };
        }
        if sent / 192 + offset + 1000 < t.duration_ms {
            return Err(decode_error());
        }
        source = match pending {
            Some(p) => p.join().map_err(|_| decode_error())??,
            None => decoder(
                &req,
                Some(resolve(&req.tracks[next], &req, proxy.as_deref())?),
                next,
                0,
                proxy.as_deref(),
            )?,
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
        if let Err(e) = play(req.clone(), &volume) {
            if req.local.is_some() {
                return Err(e);
            }
            notify("cue", "正在重新连接…");
            play(req, &volume)?;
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
}
