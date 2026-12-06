use crate::out::{json_str, OUT_BUF};
use crate::units::Size;
use std::io::Write;
use std::time::{Duration, Instant};

pub const MAX_PROCS: usize = 32_768;
const SAMPLE: Duration = Duration::from_millis(200);
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Shell,
    Boundary,
    Other,
}

#[derive(Debug, Clone, Copy)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub kind: Kind,
    pub rss: u64,
    pub cpu_ns: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Row {
    pub pid: u32,
    pub rss: u64,
    pub cpu_pct: f32,
    pub procs: u32,
}

pub fn classify(comm: &[u8]) -> Kind {
    let name = comm.strip_prefix(b"-").unwrap_or(comm);
    let base = name.rsplit(|&b| b == b'/').next().unwrap_or(name);
    const SHELLS: [&[u8]; 10] = [
        b"sh", b"bash", b"zsh", b"fish", b"dash", b"ksh", b"mksh", b"tcsh", b"csh", b"nu",
    ];
    const BOUNDARIES: [&[u8]; 22] = [
        b"systemd",
        b"launchd",
        b"init",
        b"login",
        b"sshd",
        b"sshd-session",
        b"kthreadd",
        b"screen",
        b"startx",
        b"xinit",
        b"alacritty",
        b"kitty",
        b"foot",
        b"xterm",
        b"urxvt",
        b"st",
        b"konsole",
        b"tilix",
        b"terminator",
        b"ghostty",
        b"Terminal",
        b"iTerm2",
    ];
    const BOUNDARY_PREFIXES: [&[u8]; 6] = [
        b"tmux",
        b"containerd-shim",
        b"gnome-terminal",
        b"gnome-session",
        b"xfce4-terminal",
        b"wezterm",
    ];
    if SHELLS.contains(&base) {
        Kind::Shell
    } else if BOUNDARIES.contains(&base) || BOUNDARY_PREFIXES.iter().any(|p| base.starts_with(p)) {
        Kind::Boundary
    } else {
        Kind::Other
    }
}

fn find(table: &[Proc], pid: u32) -> Option<&Proc> {
    table
        .binary_search_by_key(&pid, |p| p.pid)
        .ok()
        .map(|i| &table[i])
}

pub fn root_of(table: &[Proc], start: &Proc) -> u32 {
    let mut path = [0u32; MAX_DEPTH];
    let mut highest_shell = None;
    let mut len = 0;
    let mut cur = start;
    loop {
        path[len] = cur.pid;
        if cur.kind == Kind::Shell {
            highest_shell = Some(len);
        }
        len += 1;
        if len == MAX_DEPTH || cur.ppid <= 1 || cur.ppid == cur.pid {
            break;
        }
        match find(table, cur.ppid) {
            Some(parent) if parent.kind != Kind::Boundary => cur = parent,
            _ => break,
        }
    }
    match highest_shell {
        Some(0) => path[0],
        Some(h) => path[h - 1],
        None => path[len - 1],
    }
}

pub fn rank(
    table: &mut [Proc],
    before: &[(u32, u64)],
    elapsed: Duration,
    group: bool,
    by_cpu: bool,
    n: usize,
) -> Vec<Row> {
    table.sort_unstable_by_key(|p| p.pid);
    let elapsed_ns = elapsed.as_nanos().max(1) as f64;
    let cpu_pct = |p: &Proc| -> f32 {
        let prev = before
            .binary_search_by_key(&p.pid, |&(pid, _)| pid)
            .map(|i| before[i].1)
            .unwrap_or(0);
        (p.cpu_ns.saturating_sub(prev) as f64 / elapsed_ns * 100.0) as f32
    };
    let mut keyed: Vec<(u32, Row)> = Vec::with_capacity(table.len());
    for p in table.iter() {
        let key = if group { root_of(table, p) } else { p.pid };
        keyed.push((
            key,
            Row {
                pid: key,
                rss: p.rss,
                cpu_pct: cpu_pct(p),
                procs: 1,
            },
        ));
    }
    keyed.sort_unstable_by_key(|&(k, _)| k);
    let mut top = TopN::new(n, by_cpu);
    let mut iter = keyed.into_iter().map(|(_, r)| r).peekable();
    while let Some(mut acc) = iter.next() {
        while let Some(next) = iter.next_if(|r| r.pid == acc.pid) {
            acc.rss += next.rss;
            acc.cpu_pct += next.cpu_pct;
            acc.procs += 1;
        }
        top.push(acc);
    }
    top.into_sorted()
}

struct TopN {
    rows: Vec<Row>,
    n: usize,
    by_cpu: bool,
}

impl TopN {
    fn new(n: usize, by_cpu: bool) -> TopN {
        TopN {
            rows: Vec::with_capacity(n + 1),
            n,
            by_cpu,
        }
    }

    fn weight(&self, r: &Row) -> f64 {
        if self.by_cpu {
            r.cpu_pct as f64
        } else {
            r.rss as f64
        }
    }

    fn push(&mut self, row: Row) {
        if self.rows.len() < self.n {
            self.rows.push(row);
            return;
        }
        let (min_i, min_w) = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| (i, self.weight(r)))
            .fold((0, f64::INFINITY), |a, b| if b.1 < a.1 { b } else { a });
        if self.weight(&row) > min_w {
            self.rows[min_i] = row;
        }
    }

    fn into_sorted(mut self) -> Vec<Row> {
        let by_cpu = self.by_cpu;
        self.rows.sort_by(|a, b| {
            let (wa, wb) = if by_cpu {
                (a.cpu_pct as f64, b.cpu_pct as f64)
            } else {
                (a.rss as f64, b.rss as f64)
            };
            wb.total_cmp(&wa)
        });
        self.rows
    }
}

pub fn sample(n: usize, by_cpu: bool, group: bool) -> Vec<Row> {
    let mut table = Vec::new();
    platform::scan(&mut table);
    let mut before: Vec<(u32, u64)> = table.iter().map(|p| (p.pid, p.cpu_ns)).collect();
    before.sort_unstable_by_key(|&(pid, _)| pid);
    let start = Instant::now();
    std::thread::sleep(SAMPLE);
    platform::scan(&mut table);
    rank(&mut table, &before, start.elapsed(), group, by_cpu, n)
}

pub fn printable_name(raw: &[u8], out: &mut String) {
    out.clear();
    for chunk in raw.utf8_chunks() {
        out.extend(
            chunk
                .valid()
                .chars()
                .map(|c| if c.is_control() { '?' } else { c }),
        );
        if !chunk.invalid().is_empty() {
            out.push(char::REPLACEMENT_CHARACTER);
        }
    }
}

pub fn write_json(out: &mut Vec<u8>, rows: &[Row], by_cpu: bool, group: bool) {
    let mut raw = [0u8; 64];
    let mut name = String::with_capacity(64);
    let _ = write!(
        out,
        "{{\"by\":\"{}\",\"group\":{group},\"procs\":[",
        if by_cpu { "cpu" } else { "mem" }
    );
    for (i, r) in rows.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        let _ = write!(out, "{{\"pid\":{},\"name\":", r.pid);
        printable_name(platform::name(r.pid, &mut raw), &mut name);
        json_str(out, &name);
        let _ = write!(
            out,
            ",\"rss\":\"{}\",\"cpu\":{}",
            Size(r.rss),
            (r.cpu_pct * 10.0).round() / 10.0
        );
        if group {
            let _ = write!(out, ",\"n\":{}", r.procs);
        }
        out.push(b'}');
    }
    out.extend_from_slice(b"]}");
}

fn write_human(out: &mut Vec<u8>, rows: &[Row], group: bool) {
    let mut raw = [0u8; 64];
    let mut name = String::with_capacity(64);
    let _ = write!(
        out,
        "{:>7}  {:<24} {:>7} {:>6}",
        "PID", "NAME", "RSS", "CPU%"
    );
    if group {
        let _ = write!(out, " {:>6}", "PROCS");
    }
    out.push(b'\n');
    for r in rows {
        printable_name(platform::name(r.pid, &mut raw), &mut name);
        let label = truncate(&name, 24);
        let _ = write!(
            out,
            "{:>7}  {:<24} {:>7} {:>6.1}",
            r.pid,
            label,
            Size(r.rss).to_string(),
            r.cpu_pct
        );
        if group {
            let _ = write!(out, " {:>6}", r.procs);
        }
        out.push(b'\n');
    }
}

fn truncate(s: &str, max: usize) -> &str {
    match s.char_indices().nth(max) {
        Some((at, _)) => &s[..at],
        None => s,
    }
}

pub fn command(n: usize, by_cpu: bool, group: bool, json: bool) -> Result<i32, String> {
    let rows = sample(n, by_cpu, group);
    let mut out = Vec::with_capacity(OUT_BUF);
    if json {
        write_json(&mut out, &rows, by_cpu, group);
        out.push(b'\n');
    } else {
        write_human(&mut out, &rows, group);
    }
    crate::out::flush(&out);
    Ok(0)
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{classify, Proc, MAX_PROCS};
    use crate::signals::linux::{parse_u64, read_into, BUF};
    use std::path::PathBuf;

    pub fn scan(out: &mut Vec<Proc>) {
        out.clear();
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(1) as u64;
        let tick_ns = 1_000_000_000 / unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;
        let Ok(dir) = std::fs::read_dir("/proc") else {
            return;
        };
        let mut buf = [0u8; BUF];
        let mut path = PathBuf::with_capacity(32);
        for entry in dir.flatten() {
            if out.len() == MAX_PROCS {
                break;
            }
            let name = entry.file_name();
            let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
                continue;
            };
            path.clear();
            path.push("/proc");
            path.push(&name);
            path.push("stat");
            let Some(stat) = read_into(&path, &mut buf) else {
                continue;
            };
            if let Some(p) = parse_stat(pid, stat, page, tick_ns) {
                out.push(p);
            }
        }
    }

    pub fn parse_stat(pid: u32, stat: &[u8], page: u64, tick_ns: u64) -> Option<Proc> {
        let open = stat.iter().position(|&b| b == b'(')?;
        let close = stat.iter().rposition(|&b| b == b')')?;
        let comm = &stat[open + 1..close];
        let mut fields = stat[close + 1..]
            .split(|&b| b == b' ')
            .filter(|f| !f.is_empty());
        let ppid = parse_u64(fields.nth(1)?)? as u32;
        let utime = parse_u64(fields.nth(9)?)?;
        let stime = parse_u64(fields.next()?)?;
        let rss_pages = parse_u64(fields.nth(8)?)?;
        Some(Proc {
            pid,
            ppid,
            kind: classify(comm),
            rss: rss_pages * page,
            cpu_ns: (utime + stime) * tick_ns,
        })
    }

    pub fn name(pid: u32, buf: &mut [u8; 64]) -> &[u8] {
        let mut stat = [0u8; BUF];
        let path = format!("/proc/{pid}/stat");
        let comm = read_into(std::path::Path::new(&path), &mut stat).and_then(|s| {
            let open = s.iter().position(|&b| b == b'(')?;
            let close = s.iter().rposition(|&b| b == b')')?;
            Some(&s[open + 1..close])
        });
        let comm = comm.unwrap_or(b"?");
        let n = comm.len().min(buf.len());
        buf[..n].copy_from_slice(&comm[..n]);
        &buf[..n]
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::{classify, Proc};
    use crate::signals::macos::{list_pids, proc_info, proc_name, Timebase};

    pub fn scan(out: &mut Vec<Proc>) {
        out.clear();
        let tb = Timebase::default();
        let mut pids = Vec::new();
        list_pids(&mut pids);
        for pid in pids {
            if let Some(info) = proc_info(pid, &tb) {
                out.push(Proc {
                    pid: pid as u32,
                    ppid: info.ppid,
                    kind: classify(&info.comm[..info.comm_len]),
                    rss: info.rss,
                    cpu_ns: info.cpu_ns,
                });
            }
        }
    }

    pub fn name(pid: u32, buf: &mut [u8; 64]) -> &[u8] {
        let n = proc_name(pid as i32, buf);
        if n == 0 {
            return b"?";
        }
        &buf[..n]
    }
}

#[cfg(target_os = "linux")]
pub use platform::parse_stat;
