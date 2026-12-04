#[path = "../src/hardware.rs"]
mod hardware;

#[test]
fn receives_fresh_samples() {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let monitor = hardware::Monitor::start();
    let mut seen = std::collections::HashSet::new();
    let mut missing = vec!["memory", "cpu", "rx", "tx", "disk"];
    while start.elapsed() < Duration::from_secs(5) {
        let data = monitor.events.recv_timeout(Duration::from_secs(3)).unwrap();
        for key in ["memory", "disk", "cpu", "rx", "tx", "gpu", "vram"] {
            if let Some(value) = data[key].as_f64() {
                assert!(value.is_finite() && value >= 0.);
                if matches!(key, "memory" | "disk" | "cpu" | "gpu") {
                    assert!(value <= 100.);
                }
                missing.retain(|k| *k != key);
                if seen.insert(key) {
                    eprintln!("{key}: {:.1} ms", start.elapsed().as_secs_f64() * 1000.);
                }
            }
        }
        if missing.is_empty() && seen.contains("gpu") && seen.contains("vram") {
            break;
        }
    }
    assert!(missing.is_empty(), "Missing metrics: {missing:?}");
}
