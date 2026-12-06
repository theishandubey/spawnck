mod common;

use common::*;
use std::time::{Duration, Instant};

const RUNS: usize = 200;

fn p99(mut samples: Vec<Duration>) -> Duration {
    samples.sort();
    samples[(samples.len() * 99 / 100).min(samples.len() - 1)]
}

#[test]
#[cfg_attr(debug_assertions, ignore = "time the release build")]
fn check_p99_under_5ms() {
    let sb = Sandbox::new("lat-check");
    let mut warm = sb.cmd(&["check", "--needs", "mem=1G"]);
    warm.stdout(std::process::Stdio::null());
    let _ = warm.status().unwrap();
    let samples: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let mut c = sb.cmd(&["check", "--needs", "mem=1G", "--json"]);
            c.stdout(std::process::Stdio::null());
            let t = Instant::now();
            let _ = c.status().unwrap();
            t.elapsed()
        })
        .collect();
    let p = p99(samples);
    eprintln!(
        "check p99 {:.2} ms over {RUNS} runs",
        p.as_secs_f64() * 1000.0
    );
    assert!(
        p < Duration::from_millis(5),
        "check p99 {p:?} is not under 5 ms"
    );
}
