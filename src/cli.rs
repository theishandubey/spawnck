use crate::config::{self, Profile};
use crate::lease::{parse_lease_id, Book, Lease, Reserved, TTL_ONLY};
use crate::out::{self, EXIT_DENY, EXIT_HOOK_BLOCK, EXIT_SOFTWARE, EXIT_USAGE, EXIT_WAIT, OUT_BUF};
use crate::policy::{decide, Decision, Verdict};
use crate::signals::{Snapshot, Source};
use crate::units::{parse_duration, parse_needs, Needs};
use lexopt::prelude::*;
use std::ffi::OsString;
use std::time::{Duration, Instant};

pub const USAGE: &str = "\
spawnck - check before you spawn

usage:
  spawnck check [--needs SPEC] [--profile NAME] [--lease TTL] [--json] [--hook claude]
  spawnck run   [--needs SPEC] [--profile NAME] [--lease TTL] [--timeout DUR] -- <cmd> [args]
  spawnck wait  [--needs SPEC] [--profile NAME] [--timeout DUR] [--json]
  spawnck top   [-n 10] [--by mem|cpu] [--group] [--json]
  spawnck status [--profile NAME] [--json]
  spawnck release <lease id>
  spawnck serve
  spawnck skill
  spawnck --version

SPEC is mem=2G,gpu=1G,cpu=2. TTL and DUR take ms, s, m or h (30s, 5m).
A lease lasts TTL (default 30s for run), capped by the profile's lease_max.
exit codes: 0 go, 75 wait, 69 deny, 64 bad usage, 70 internal error (treat as go)
";

const HOOK_INPUT_IDLE_MS: i32 = 200;
pub const LEASE_TTL: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(500);

pub enum Fail {
    Usage(String),
    Internal(String),
}

impl From<lexopt::Error> for Fail {
    fn from(e: lexopt::Error) -> Fail {
        Fail::Usage(e.to_string())
    }
}

fn usage(e: String) -> Fail {
    Fail::Usage(e)
}

fn internal(e: String) -> Fail {
    Fail::Internal(e)
}

#[derive(Default)]
struct Opts {
    needs: Needs,
    profile: Option<String>,
    lease: Option<Duration>,
    timeout: Option<Duration>,
    json: bool,
    hook: bool,
    help: bool,
    top_n: Option<usize>,
    by_cpu: bool,
    group: bool,
    command: Vec<OsString>,
    lease_id: Option<OsString>,
}

#[derive(Clone, Copy, PartialEq)]
enum Cmd {
    Check,
    Run,
    Wait,
    Top,
    Status,
    Serve,
    Skill,
    Release,
}

impl Cmd {
    fn accepts(self, flag: &str) -> bool {
        let shared = matches!(flag, "help");
        shared
            || match self {
                Cmd::Check => matches!(flag, "needs" | "profile" | "lease" | "json" | "hook"),
                Cmd::Run => matches!(flag, "needs" | "profile" | "lease" | "timeout"),
                Cmd::Wait => matches!(flag, "needs" | "profile" | "timeout" | "json"),
                Cmd::Top => matches!(flag, "n" | "by" | "group" | "json"),
                Cmd::Status => matches!(flag, "profile" | "json"),
                Cmd::Serve | Cmd::Skill | Cmd::Release => false,
            }
    }
}

pub fn main() -> i32 {
    match dispatch() {
        Ok(code) => code,
        Err(Fail::Usage(msg)) => {
            eprintln!("spawnck: {msg}\n\n{USAGE}");
            EXIT_USAGE
        }
        Err(Fail::Internal(msg)) => {
            eprintln!("spawnck: internal error, treat as go: {msg}");
            EXIT_SOFTWARE
        }
    }
}

fn dispatch() -> Result<i32, Fail> {
    let mut p = lexopt::Parser::from_env();
    let cmd = match p.next()? {
        Some(Long("version")) | Some(Short('V')) => {
            println!("spawnck {}", env!("CARGO_PKG_VERSION"));
            return Ok(0);
        }
        Some(Long("help")) | Some(Short('h')) | None => {
            print!("{USAGE}");
            return Ok(0);
        }
        Some(Value(v)) => match v.to_str() {
            Some("check") => Cmd::Check,
            Some("run") => Cmd::Run,
            Some("wait") => Cmd::Wait,
            Some("top") => Cmd::Top,
            Some("status") => Cmd::Status,
            Some("serve") => Cmd::Serve,
            Some("skill") => Cmd::Skill,
            Some("release") => Cmd::Release,
            _ => return Err(usage(format!("unknown command {v:?}"))),
        },
        Some(arg) => return Err(arg.unexpected().into()),
    };
    let o = parse_opts(cmd, &mut p)?;
    if o.help {
        print!("{USAGE}");
        return Ok(0);
    }
    match cmd {
        Cmd::Check => check(&o),
        Cmd::Run => run(o),
        Cmd::Wait => wait(&o),
        Cmd::Top => {
            crate::top::command(o.top_n.unwrap_or(10), o.by_cpu, o.group, o.json).map_err(internal)
        }
        Cmd::Status => status(&o),
        Cmd::Serve => crate::mcp::serve().map(|_| 0).map_err(internal),
        Cmd::Skill => {
            out::flush(crate::SKILL.as_bytes());
            Ok(0)
        }
        Cmd::Release => release(&o),
    }
}

fn parse_opts(cmd: Cmd, p: &mut lexopt::Parser) -> Result<Opts, Fail> {
    let mut o = Opts::default();
    while let Some(arg) = p.next()? {
        let flag = match &arg {
            Long("n") => return Err(arg.unexpected().into()),
            Long(name) => (*name).to_owned(),
            Short('h') => "help".into(),
            Short('n') => "n".into(),
            Value(v) if cmd == Cmd::Run => {
                o.command.push(v.clone());
                o.command.extend(p.raw_args()?);
                break;
            }
            Value(v) if cmd == Cmd::Release && o.lease_id.is_none() => {
                o.lease_id = Some(v.clone());
                continue;
            }
            _ => return Err(arg.unexpected().into()),
        };
        if !cmd.accepts(&flag) {
            return Err(arg.unexpected().into());
        }
        match flag.as_str() {
            "help" => o.help = true,
            "json" => o.json = true,
            "group" => o.group = true,
            "n" => {
                let v = string(p)?;
                let n = v.parse::<usize>().ok().filter(|n| (1..=1000).contains(n));
                o.top_n = Some(n.ok_or_else(|| usage(format!("bad -n {v:?}")))?);
            }
            "by" => match string(p)?.as_str() {
                "mem" => o.by_cpu = false,
                "cpu" => o.by_cpu = true,
                other => return Err(usage(format!("bad --by {other:?} (use mem or cpu)"))),
            },
            "needs" => o.needs = parse_needs(&string(p)?).map_err(usage)?,
            "profile" => o.profile = Some(string(p)?),
            "lease" => {
                let ttl = duration(p)?;
                if ttl < Duration::from_millis(1) {
                    return Err(usage("--lease must be at least 1ms".into()));
                }
                o.lease = Some(ttl);
            }
            "timeout" => o.timeout = Some(duration(p)?),
            "hook" => match string(p)?.as_str() {
                "claude" => o.hook = true,
                other => return Err(usage(format!("unknown hook {other:?} (supported: claude)"))),
            },
            _ => return Err(arg.unexpected().into()),
        }
    }
    if cmd == Cmd::Run && o.command.is_empty() && !o.help {
        return Err(usage("run needs a command after --".into()));
    }
    if cmd == Cmd::Release && o.lease_id.is_none() && !o.help {
        return Err(usage("release needs a lease id (from check)".into()));
    }
    Ok(o)
}

fn string(p: &mut lexopt::Parser) -> Result<String, Fail> {
    Ok(p.value()?.string()?)
}

fn duration(p: &mut lexopt::Parser) -> Result<Duration, Fail> {
    parse_duration(&string(p)?).map_err(usage)
}

pub struct Checker {
    pub profile: Profile,
    source: Source,
}

impl Checker {
    pub fn new(profile_name: Option<&str>) -> Result<Checker, Fail> {
        Ok(Checker {
            profile: config::load(profile_name).map_err(usage)?,
            source: Source::from_env(),
        })
    }

    pub fn reload_profile(&mut self, name: Option<&str>) -> Result<(), Fail> {
        self.profile = config::load(name).map_err(usage)?;
        Ok(())
    }

    pub fn snapshot(&mut self, needs: &Needs) -> Result<Snapshot, Fail> {
        self.source
            .read(self.profile.gpu || needs.gpu > 0)
            .map_err(internal)
    }

    pub fn decide(
        &mut self,
        needs: &Needs,
        lease: Option<(u32, Duration)>,
    ) -> Result<(Decision, Snapshot, Option<Lease>), Fail> {
        let needs = &needs.on_this_machine();
        let snap = self.snapshot(needs)?;
        let held_book = Book::open(lease.is_some());
        let (held, book) = match held_book {
            Ok(book) => (book.reserved(), Some(book)),
            Err(e) if lease.is_none() => {
                eprintln!("spawnck: ignoring leases: {e}");
                (Reserved::default(), None)
            }
            Err(e) => return Err(internal(e)),
        };
        let d = decide(&snap, &self.profile, &held, Some(needs));
        let mut granted = None;
        if let (Some((pid, ttl)), Some(mut book)) = (lease, book) {
            if d.verdict == Verdict::Go && !needs.is_empty() {
                let lease = Lease::new(pid, needs, ttl.min(self.profile.lease_max));
                if book.add(lease).map_err(internal)? {
                    granted = Some(lease);
                }
            }
        }
        Ok((d, snap, granted))
    }
}

fn check(o: &Opts) -> Result<i32, Fail> {
    if o.hook {
        drain_hook_input();
    }
    let mut c = Checker::new(o.profile.as_deref())?;
    let lease = o.lease.map(|ttl| (TTL_ONLY, ttl));
    let (d, snap, granted) = c.decide(&o.needs, lease)?;
    if o.hook {
        return Ok(hook_reply(&d));
    }
    let mut buf = Vec::with_capacity(OUT_BUF);
    if o.json {
        out::decision_json(&mut buf, &d, &snap, false);
        if let Some(l) = &granted {
            out::lease_json(&mut buf, l);
        }
    } else {
        out::decision_human(&mut buf, &d, &snap);
        if let Some(l) = &granted {
            out::lease_human(&mut buf, l);
        }
    }
    buf.push(b'\n');
    out::flush(&buf);
    Ok(out::exit_code(d.verdict))
}

fn drain_hook_input() {
    if unsafe { libc::isatty(0) } != 0 {
        return;
    }
    let mut buf = [0u8; 4096];
    loop {
        let mut fd = libc::pollfd {
            fd: 0,
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut fd, 1, HOOK_INPUT_IDLE_MS) };
        if ready <= 0 {
            return;
        }
        let n = unsafe { libc::read(0, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
        if n <= 0 {
            return;
        }
    }
}

fn hook_reply(d: &Decision) -> i32 {
    if d.verdict == Verdict::Go {
        return 0;
    }
    let advice = if d.never_fits {
        "This job is larger than the machine can provide; use a smaller job or fewer sub-agents."
    } else if d.verdict == Verdict::Deny {
        "The machine is under critical pressure; do not spawn now. Wait, or work without sub-agents."
    } else {
        "The machine is busy; spawn fewer sub-agents or retry in a minute."
    };
    eprintln!("spawnck: {} ({}). {advice}", d.verdict.as_str(), d.why);
    EXIT_HOOK_BLOCK
}

fn print_decision(d: &Decision, snap: &Snapshot, json: bool, timed_out: bool) {
    let mut buf = Vec::with_capacity(OUT_BUF);
    if json {
        out::decision_json(&mut buf, d, snap, timed_out);
    } else {
        out::decision_human(&mut buf, d, snap);
    }
    buf.push(b'\n');
    out::flush(&buf);
}

pub enum Waited {
    Go(Decision, Snapshot),
    Never(Decision, Snapshot),
    TimedOut(Decision, Snapshot),
}

pub fn wait_for_room(
    c: &mut Checker,
    needs: &Needs,
    timeout: Option<Duration>,
    lease: Option<(u32, Duration)>,
    mut keep_waiting: impl FnMut(&Decision) -> bool,
) -> Result<Waited, Fail> {
    let start = Instant::now();
    loop {
        let (d, snap, _) = c.decide(needs, lease)?;
        if d.verdict == Verdict::Go {
            return Ok(Waited::Go(d, snap));
        }
        if d.never_fits {
            return Ok(Waited::Never(d, snap));
        }
        let left = timeout.map(|t| t.saturating_sub(start.elapsed()));
        if left == Some(Duration::ZERO) {
            return Ok(Waited::TimedOut(d, snap));
        }
        if !keep_waiting(&d) {
            return Ok(Waited::TimedOut(d, snap));
        }
        std::thread::sleep(left.map_or(POLL, |l| l.min(POLL)));
    }
}

fn wait(o: &Opts) -> Result<i32, Fail> {
    let mut c = Checker::new(o.profile.as_deref())?;
    let (code, d, snap, timed_out) =
        match wait_for_room(&mut c, &o.needs, o.timeout, None, |_| true)? {
            Waited::Go(d, s) => (0, d, s, false),
            Waited::Never(d, s) => (EXIT_DENY, d, s, false),
            Waited::TimedOut(d, s) => (EXIT_WAIT, d, s, true),
        };
    print_decision(&d, &snap, o.json, timed_out);
    Ok(code)
}

fn run(o: Opts) -> Result<i32, Fail> {
    use std::os::unix::process::CommandExt;
    let mut c = Checker::new(o.profile.as_deref())?;
    let me = std::process::id();
    let mut said = false;
    let say = |d: &Decision| {
        if !said {
            eprintln!("spawnck: waiting · {}", d.why);
            said = true;
        }
        true
    };
    let lease = (me, o.lease.unwrap_or(LEASE_TTL));
    match wait_for_room(&mut c, &o.needs, o.timeout, Some(lease), say)? {
        Waited::Go(..) => {}
        Waited::Never(d, _) => {
            eprintln!("spawnck: deny · {}", d.why);
            return Ok(EXIT_DENY);
        }
        Waited::TimedOut(d, _) => {
            eprintln!("spawnck: timed out waiting · {}", d.why);
            return Ok(EXIT_WAIT);
        }
    }
    crate::peak::report();
    let err = std::process::Command::new(&o.command[0])
        .args(&o.command[1..])
        .exec();
    eprintln!("spawnck: cannot run {:?}: {err}", o.command[0]);
    Ok(if err.kind() == std::io::ErrorKind::NotFound {
        127
    } else {
        126
    })
}

fn status(o: &Opts) -> Result<i32, Fail> {
    let mut c = Checker::new(o.profile.as_deref())?;
    let snap = c.snapshot(&Needs::default())?;
    let book = Book::open(false)
        .map_err(|e| eprintln!("spawnck: ignoring leases: {e}"))
        .ok();
    let held = book.as_ref().map(Book::reserved).unwrap_or_default();
    let leases = book.as_ref().map_or(&[][..], Book::leases);
    let d = decide(&snap, &c.profile, &held, None);
    let mut buf = Vec::with_capacity(OUT_BUF);
    if o.json {
        out::status_json(&mut buf, &d, &snap, &c.profile, &held);
        buf.push(b'\n');
    } else {
        out::status(&mut buf, &d, &snap, &c.profile, &held, leases);
    }
    drop(book);
    out::flush(&buf);
    Ok(out::exit_code(d.verdict))
}

fn release(o: &Opts) -> Result<i32, Fail> {
    let raw = o.lease_id.as_deref().unwrap_or_default();
    let id = raw
        .to_str()
        .ok_or_else(|| format!("bad lease id {raw:?}"))
        .and_then(parse_lease_id)
        .map_err(usage)?;
    let mut book = Book::open(true).map_err(internal)?;
    let msg = if book.release(id).map_err(internal)? {
        "released"
    } else {
        "not held (expired, already released, or its process ended)"
    };
    drop(book);
    out::flush(format!("{} {msg}\n", crate::lease::lease_id(id)).as_bytes());
    Ok(0)
}
