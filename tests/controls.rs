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
        let values = monitor.events.recv_timeout(Duration::from_secs(5)).unwrap();
        system::state(&values, index).unwrap()
    };
    let original = sample();
    let start = Instant::now();
    let changed = system::control(index, !original).unwrap();
    eprintln!(
        "control {index} {changed} {:.1} ms",
        start.elapsed().as_secs_f64() * 1000.
    );
    let observed = sample();
    let start = Instant::now();
    let restored = system::control(index, original).unwrap();
    eprintln!(
        "control {index} {restored} {:.1} ms",
        start.elapsed().as_secs_f64() * 1000.
    );
    assert_eq!(
        (changed, observed, restored, sample()),
        (!original, !original, original, original)
    );
}
