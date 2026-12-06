mod common;

use common::*;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

const RUNS: usize = 200;
const ROUNDS: usize = 3;
static ALONE: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    ALONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn p99(mut samples: Vec<Duration>) -> Duration {
    samples.sort();
    samples[(samples.len() * 99 / 100).min(samples.len() - 1)]
}

fn best_p99(
    what: &str,
    limit: Duration,
    runs: usize,
    mut once: impl FnMut() -> Duration,
) -> Duration {
    let mut best = Duration::MAX;
    for round in 1..=ROUNDS {
        let p = p99((0..runs).map(|_| once()).collect());
        eprintln!(
            "{what} p99 {:.2} ms over {runs} runs (round {round})",
            p.as_secs_f64() * 1000.0
        );
        best = best.min(p);
        if best < limit {
            break;
        }
    }
    best
}

#[test]
#[cfg_attr(debug_assertions, ignore = "time the release build")]
fn check_p99_under_5ms() {
    let _alone = alone();
    let sb = Sandbox::new("lat-check");
    let mut warm = sb.cmd(&["check", "--needs", "mem=1G"]);
    warm.stdout(std::process::Stdio::null());
    let _ = warm.status().unwrap();
    let p = best_p99("check", Duration::from_millis(5), RUNS, || {
        let mut c = sb.cmd(&["check", "--needs", "mem=1G", "--json"]);
        c.stdout(std::process::Stdio::null());
        let t = Instant::now();
        let _ = c.status().unwrap();
        t.elapsed()
    });
    assert!(
        p < Duration::from_millis(5),
        "check p99 {p:?} is not under 5 ms"
    );
}

fn serve_once(sb: &Sandbox) -> Duration {
    use std::io::{BufRead, BufReader, Write};
    let mut c = sb.cmd(&["serve"]);
    c.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped());
    let t = Instant::now();
    let mut child = c.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin
        .write_all(br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#)
        .and_then(|_| stdin.write_all(b"\n"))
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let elapsed = t.elapsed();
    assert!(line.contains("\"protocolVersion\""), "{line}");
    drop(stdin);
    child.wait().unwrap();
    elapsed
}

#[test]
#[cfg_attr(debug_assertions, ignore = "time the release build")]
fn serve_first_response_under_10ms() {
    let _alone = alone();
    let sb = Sandbox::new("lat-serve");
    serve_once(&sb);
    let p = best_p99(
        "serve first response",
        Duration::from_millis(10),
        RUNS / 4,
        || serve_once(&sb),
    );
    assert!(
        p < Duration::from_millis(10),
        "serve startup p99 {p:?} is not under 10 ms"
    );
}
