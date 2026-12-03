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
    child
        .stdin
        .take()
        .unwrap()
        .write_all(include_bytes!("../engine/system.ps1"))?;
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

pub fn control(i: usize) -> Receiver<Result<String, String>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let result = match i {
            1 | 2 | 7 => launch(Some(match i {
                1 => "WiFi",
                2 => "Bluetooth",
                _ => "Mute",
            }))
            .and_then(Child::wait_with_output)
            .map_err(|e| e.to_string())
            .and_then(|o| {
                if o.status.success() {
                    Ok(String::new())
                } else {
                    Err(String::from_utf8_lossy(&o.stderr)
                        .lines()
                        .next()
                        .unwrap_or("系统拒绝切换")
                        .to_string())
                }
            }),
            _ => Err("该控制项需要 Windows 设置".into()),
        };
        let _ = tx.send(result);
    });
    rx
}

pub fn open_settings(i: usize) -> std::io::Result<()> {
    let uri = match i {
        1 => "network-wifi",
        2 => "bluetooth",
        3 => "network-airplanemode",
        4 => "powersleep",
        5 => "nightlight",
        6 => "notifications",
        _ => "sound",
    };
    hidden("explorer.exe")
        .arg(format!("ms-settings:{uri}"))
        .spawn()
        .map(|_| ())
}

pub fn state(data: &Value, i: usize) -> Option<bool> {
    match i {
        1 | 2 => data[if i == 1 { "wifi" } else { "bluetooth" }]
            .as_str()
            .and_then(|s| match s {
                "On" => Some(true),
                "Off" => Some(false),
                _ => None,
            }),
        3 => data["airplane"].as_i64().map(|v| v != 0),
        4 => data["energy"].as_str().and_then(|v| match v {
            "On" => Some(true),
            "Off" | "Disabled" => Some(false),
            _ => None,
        }),
        7 => data["mute"].as_bool(),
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
            Some(s) => format!(
                "{}  {}%",
                match s {
                    "Charging" => "充电中",
                    "Discharging" => "使用电池",
                    _ => "已接通电源",
                },
                data["percent"]
            ),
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
