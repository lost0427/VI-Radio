use crate::{audio::Stream, player::hidden, preferences::proxy_env};
use std::{
    io::{self, BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

pub struct Relay {
    pub url: String,
    stop: Arc<AtomicBool>,
    addr: std::net::SocketAddr,
}
impl Relay {
    pub fn new(stream: Stream, proxy: Option<String>) -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let stream = Arc::new(stream);
        let token = std::collections::hash_map::RandomState::new();
        use std::hash::BuildHasher;
        let path = format!("/{:016x}", token.hash_one(addr));
        let url = format!("http://{addr}{path}");
        thread::spawn(move || {
            for sock in listener.incoming().map_while(Result::ok) {
                if done.load(Ordering::Acquire) {
                    break;
                }
                let stream = stream.clone();
                let proxy = proxy.clone();
                let path = path.clone();
                thread::spawn(move || {
                    let mut sock = sock;
                    if serve(&mut sock, &path, &stream, proxy.as_deref()).is_err() {
                        let _ = sock.shutdown(std::net::Shutdown::Both);
                    }
                });
            }
        });
        Ok(Self { url, stop, addr })
    }
}
impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr);
    }
}

fn serve(sock: &mut TcpStream, path: &str, stream: &Stream, proxy: Option<&str>) -> io::Result<()> {
    sock.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut input = BufReader::new(&*sock);
    let mut line = String::new();
    input.read_line(&mut line)?;
    let mut words = line.split_whitespace();
    if words.next() != Some("GET") || words.next() != Some(path) {
        return sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
    }
    let mut cmd = hidden("curl.exe");
    cmd.args([
        "--disable",
        "--silent",
        "--fail",
        "--location",
        "--max-redirs",
        "5",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "15",
        "--suppress-connect-headers",
        "--dump-header",
        "-",
    ]);
    for (k, v) in &stream.http_headers {
        if k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && !v.contains(['\r', '\n']) {
            cmd.arg("-H").arg(format!("{k}: {v}"));
        }
    }
    let mut length = line.len();
    loop {
        line.clear();
        if input.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        length += line.len();
        if length > 16384 {
            return Err(io::Error::other("请求头太长"));
        }
        if let Some((k, v)) = line.trim_end().split_once(':') {
            if k.eq_ignore_ascii_case("Range") {
                cmd.arg("-H").arg(format!("Range: {}", v.trim()));
            }
        }
    }
    proxy_env(&mut cmd, proxy);
    let mut proc = cmd
        .arg("--")
        .arg(&stream.url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let result = (|| -> io::Result<()> {
        let mut output = BufReader::new(proc.stdout.take().unwrap());
        loop {
            line.clear();
            if output.read_line(&mut line)? == 0 {
                return sock.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
            }
            let code = line
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or(502);
            let mut headers = format!("HTTP/1.1 {code} Media\r\nConnection: close\r\n");
            loop {
                line.clear();
                if output.read_line(&mut line)? == 0 || line == "\r\n" {
                    break;
                }
                if let Some((k, _)) = line.split_once(':') {
                    if [
                        "Content-Range",
                        "Content-Type",
                        "Content-Length",
                        "Accept-Ranges",
                    ]
                    .iter()
                    .any(|h| k.eq_ignore_ascii_case(h))
                    {
                        headers.push_str(&line);
                    }
                }
            }
            if (300..400).contains(&code) || code == 100 {
                continue;
            }
            headers.push_str("\r\n");
            sock.write_all(headers.as_bytes())?;
            break;
        }
        io::copy(&mut output, sock)?;
        Ok(())
    })();
    let _ = proc.kill();
    let _ = proc.wait();
    result
}
