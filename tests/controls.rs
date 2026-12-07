#[allow(dead_code)]
#[path = "../src/system.rs"]
mod system;

use std::time::{Duration, Instant};

#[test]
fn reads_all_controls_together() {
    let start = Instant::now();
    let states = system::Monitor::start()
        .events
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    eprintln!(
        "control sample {:.1} ms {states}",
        start.elapsed().as_secs_f64() * 1000.
    );
    for key in [
        "wifi",
        "bluetooth",
        "airplane",
        "energy",
        "night",
        "quiet",
        "mute",
    ] {
        let value = states.get(key).unwrap();
        assert!(value.is_boolean() || value.is_null());
    }
}

#[test]
#[ignore = "changes real Windows settings and restores them"]
fn switches_and_restores_selected_control() {
    let index: usize = std::env::var("VI_CONTROL_TEST").unwrap().parse().unwrap();
    let sample = || {
        let monitor = system::Monitor::start();
        let values = monitor.events.recv_timeout(Duration::from_secs(5)).ok()?;
        system::state(&values, index)
    };
    let switch = |target: bool| -> Result<bool, String> {
        let Some(exe) = std::env::var_os("VI_CONTROL_EXE").or_else(|| {
            option_env!("CARGO_BIN_EXE_vi-radio")
                .filter(|path| std::path::Path::new(path).is_file())
                .map(Into::into)
        }) else {
            return system::control(index, target);
        };
        let output = std::process::Command::new(exe)
            .args(["--set-control", &index.to_string(), &target.to_string()])
            .output()
            .map_err(|e| e.to_string())?;
        serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?
    };
    let original = sample().expect("control unavailable");
    let changed = switch(!original);
    let observed = sample();
    let restored = switch(original);
    assert_eq!(
        (changed, observed, restored, sample()),
        (Ok(!original), Some(!original), Ok(original), Some(original))
    );
}
