#![allow(dead_code)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

pub const MIB: u64 = 1 << 20;
pub const CAP: u64 = 5 * MIB;
pub const WARN: u64 = 4 * MIB;

pub fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_spawnck")
}

pub struct Sandbox {
    pub dir: PathBuf,
}

impl Sandbox {
    pub fn new(tag: &str) -> Sandbox {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "spawnck-test-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join("config/spawnck")).unwrap();
        std::fs::create_dir_all(dir.join("run")).unwrap();
        Sandbox { dir }
    }

    pub fn config(&self, toml: &str) {
        std::fs::write(self.dir.join("config/spawnck/config.toml"), toml).unwrap();
    }

    pub fn fake(&self, json: &str) -> PathBuf {
        let path = self.dir.join("snapshot.json");
        std::fs::write(&path, json).unwrap();
        path
    }

    pub fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(bin());
        c.args(args)
            .env_remove("SPAWNCK_SNAPSHOT")
            .env("XDG_CONFIG_HOME", self.dir.join("config"))
            .env("XDG_RUNTIME_DIR", self.dir.join("run"))
            .env("TMPDIR", self.dir.join("run"))
            .stdin(Stdio::null());
        c
    }

    pub fn faked(&self, args: &[&str], snapshot: &Path) -> Command {
        let mut c = self.cmd(args);
        c.env("SPAWNCK_SNAPSHOT", snapshot);
        c
    }
}

pub struct Finished {
    pub code: i32,
    pub peak: u64,
    pub also: u64,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

pub fn run_measured(mut cmd: Command, input: Option<Vec<u8>>) -> Finished {
    static N: AtomicU32 = AtomicU32::new(0);
    let peak_file = std::env::temp_dir().join(format!(
        "spawnck-peak-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    cmd.env(spawnck::peak::PEAK_FILE_ENV, &peak_file);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    if input.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().expect("spawn spawnck");
    let writer = input.map(|bytes| {
        let mut stdin = child.stdin.take().unwrap();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&bytes);
        })
    });
    let out = drain(child.stdout.take().unwrap());
    let err = drain(child.stderr.take().unwrap());
    let (code, peak, also) = reap(&mut child, &peak_file);
    if let Some(w) = writer {
        w.join().unwrap();
    }
    Finished {
        code,
        peak,
        also,
        stdout: out.join().unwrap(),
        stderr: err.join().unwrap(),
    }
}

fn drain(mut r: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = r.read_to_end(&mut v);
        v
    })
}

#[cfg(target_os = "macos")]
fn reap(child: &mut Child, _peak_file: &Path) -> (i32, u64, u64) {
    let pid = child.id() as i32;
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as u32,
            &mut info,
            libc::WEXITED | libc::WNOWAIT,
        )
    };
    assert_eq!(rc, 0, "waitid");
    let (footprint, resident) =
        spawnck::signals::macos::peak_footprint(pid).expect("proc_pid_rusage");
    let status = child.wait().unwrap();
    (status.code().unwrap_or(-1), footprint, resident)
}

#[cfg(target_os = "linux")]
fn reap(child: &mut Child, peak_file: &Path) -> (i32, u64, u64) {
    let pid = child.id() as i32;
    let mut status = 0;
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::wait4(pid, &mut status, 0, &mut ru) };
    assert_eq!(rc, pid, "wait4");
    let code = if libc::WIFEXITED(status) {
        libc::WEXITSTATUS(status)
    } else {
        -1
    };
    let with_children = ru.ru_maxrss as u64 * 1024;
    let own = std::fs::read_to_string(peak_file)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .expect("spawnck wrote no VmHWM report");
    let _ = std::fs::remove_file(peak_file);
    (code, own, with_children)
}

pub fn assert_under_cap(mode: &str, f: &Finished) {
    let metric = if cfg!(target_os = "macos") {
        "lifetime max phys_footprint"
    } else {
        "peak RSS (VmHWM)"
    };
    eprintln!(
        "memory {mode}: {metric} {:.2} MiB, {} {:.2} MiB",
        f.peak as f64 / MIB as f64,
        if cfg!(target_os = "macos") {
            "resident"
        } else {
            "with reaped children"
        },
        f.also as f64 / MIB as f64
    );
    if f.peak >= WARN {
        println!(
            "::warning::spawnck {mode} peak {:.2} MiB is over 4 MiB",
            f.peak as f64 / MIB as f64
        );
    }
    assert!(
        f.peak < CAP,
        "{mode}: peak {} bytes is at or over the 5 MiB cap",
        f.peak
    );
}

pub const ROOMY_8G: &str =
    r#"{"mem_total":8589934592,"mem_avail":8589934592,"load1":0.0,"cores":8.0}"#;
pub const TIGHT: &str =
    r#"{"mem_total":8589934592,"mem_avail":1073741824,"load1":0.0,"cores":8.0}"#;
pub const CRITICAL: &str = r#"{"mem_total":8589934592,"mem_avail":8589934592,"load1":0.0,"cores":8.0,"psi_mem_some":90.0,"macos_pressure":4}"#;
