use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn worker_decodes_local_wav_to_completion() {
    let path = std::env::temp_dir().join(format!("vi-radio-{}.wav", std::process::id()));
    let samples = [0u8; 1600];
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + samples.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(8000u32.to_le_bytes());
    wav.extend(16000u32.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((samples.len() as u32).to_le_bytes());
    wav.extend(samples);
    fs::write(&path, wav).unwrap();
    let mut proc = Command::new(env!("CARGO_BIN_EXE_vi-radio-audio"))
        .env("VI_RADIO_NULL_AUDIO", "1")
        .env(
            "VI_RADIO_HOME",
            std::env::temp_dir().join(format!("vi-radio-home-{}", std::process::id())),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let req = serde_json::json!({"local":path,"volume":0,"epoch_ms":0,"tracks":[{"id":"","duration_ms":0,"cues":[{"title":"Probe","artist":"Test"}]}]});
    writeln!(proc.stdin.take().unwrap(), "{req}").unwrap();
    let output = proc.wait_with_output().unwrap();
    fs::remove_file(path).unwrap();
    let events = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{events}");
    let events: Vec<serde_json::Value> = events
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(events[0]["text"], "Probe\nTest");
    assert_eq!(events.last().unwrap()["event"], "ended");
}
