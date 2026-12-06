use crate::units::{parse_duration, parse_size};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Amount {
    Percent(f32),
    Bytes(u64),
}

impl Amount {
    pub fn of(self, total: u64) -> u64 {
        match self {
            Amount::Percent(p) => (total as f64 * p as f64 / 100.0) as u64,
            Amount::Bytes(b) => b,
        }
    }

    fn parse(s: &str) -> Result<Amount, String> {
        match s.trim().strip_suffix('%') {
            Some(p) => p
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|p| (0.0..=100.0).contains(p))
                .map(Amount::Percent)
                .ok_or_else(|| format!("bad percentage {s:?}")),
            None => parse_size(s).map(Amount::Bytes),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub name: String,
    pub mem_reserve: u64,
    pub mem_avail_warn: Amount,
    pub mem_avail_crit: Amount,
    pub swap_used_warn: Amount,
    pub swap_used_crit: Amount,
    pub load_per_core_warn: f32,
    pub load_per_core_crit: f32,
    pub psi_mem_warn: f32,
    pub psi_mem_crit: f32,
    pub psi_cpu_warn: f32,
    pub psi_cpu_crit: f32,
    pub macos_pressure_warn: u32,
    pub macos_pressure_crit: u32,
    pub gpu: bool,
    pub lease_max: Duration,
}

impl Default for Profile {
    fn default() -> Profile {
        Profile {
            name: "default".into(),
            mem_reserve: 1 << 30,
            mem_avail_warn: Amount::Percent(15.0),
            mem_avail_crit: Amount::Percent(5.0),
            swap_used_warn: Amount::Percent(50.0),
            swap_used_crit: Amount::Percent(80.0),
            load_per_core_warn: 1.5,
            load_per_core_crit: 3.0,
            psi_mem_warn: 10.0,
            psi_mem_crit: 25.0,
            psi_cpu_warn: 40.0,
            psi_cpu_crit: 80.0,
            macos_pressure_warn: 2,
            macos_pressure_crit: 4,
            gpu: false,
            lease_max: Duration::from_secs(600),
        }
    }
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProfile {
    inherit: Option<String>,
    mem_reserve: Option<String>,
    mem_avail_warn: Option<String>,
    mem_avail_crit: Option<String>,
    swap_used_warn: Option<String>,
    swap_used_crit: Option<String>,
    load_per_core_warn: Option<f32>,
    load_per_core_crit: Option<f32>,
    psi_mem_warn: Option<f32>,
    psi_mem_crit: Option<f32>,
    psi_cpu_warn: Option<f32>,
    psi_cpu_crit: Option<f32>,
    macos_pressure_warn: Option<u32>,
    macos_pressure_crit: Option<u32>,
    gpu: Option<bool>,
    lease_max: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    #[serde(default)]
    profile: BTreeMap<String, RawProfile>,
}

const BUILTIN: &str = r#"
[profile.default]

[profile.agents]
inherit = "default"
mem_avail_warn = "25%"

[profile.builds]
inherit = "default"
load_per_core_warn = 2.0
"#;

pub fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("spawnck").join("config.toml"))
}

pub fn load(name: Option<&str>) -> Result<Profile, String> {
    let user = match config_path() {
        Some(path) => match std::fs::read_to_string(&path) {
            Ok(text) => Some((path, text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("reading {}: {e}", path.display())),
        },
        None => None,
    };
    let user_text = user.as_ref().map(|(_, t)| t.as_str());
    resolve_from(user_text, name.unwrap_or("default")).map_err(|e| match &user {
        Some((path, _)) => format!("{}: {e}", path.display()),
        None => e,
    })
}

pub fn resolve_from(user: Option<&str>, name: &str) -> Result<Profile, String> {
    let mut profiles = parse(BUILTIN)?;
    if let Some(text) = user {
        for (key, raw) in parse(text)? {
            let merged = match profiles.remove(&key) {
                Some(base) => overlay(base, raw),
                None => raw,
            };
            profiles.insert(key, merged);
        }
    }
    let mut chain = vec![name.to_owned()];
    loop {
        let current = chain.last().map(String::as_str).unwrap_or("default");
        let raw = profiles
            .get(current)
            .ok_or_else(|| format!("unknown profile {current:?}"))?;
        match raw.inherit.as_deref() {
            Some(parent) if chain.iter().any(|c| c == parent) => {
                return Err(format!("profile {current:?} inherits in a loop"))
            }
            Some(parent) => chain.push(parent.to_owned()),
            None => break,
        }
    }
    let mut profile = Profile::default();
    for key in chain.iter().rev() {
        apply(&mut profile, &profiles[key])?;
    }
    profile.name = name.to_owned();
    validate(&profile)?;
    Ok(profile)
}

fn parse(text: &str) -> Result<BTreeMap<String, RawProfile>, String> {
    toml::from_str::<RawConfig>(text)
        .map(|c| c.profile)
        .map_err(|e| e.message().to_owned())
}

fn overlay(base: RawProfile, top: RawProfile) -> RawProfile {
    RawProfile {
        inherit: top.inherit.or(base.inherit),
        mem_reserve: top.mem_reserve.or(base.mem_reserve),
        mem_avail_warn: top.mem_avail_warn.or(base.mem_avail_warn),
        mem_avail_crit: top.mem_avail_crit.or(base.mem_avail_crit),
        swap_used_warn: top.swap_used_warn.or(base.swap_used_warn),
        swap_used_crit: top.swap_used_crit.or(base.swap_used_crit),
        load_per_core_warn: top.load_per_core_warn.or(base.load_per_core_warn),
        load_per_core_crit: top.load_per_core_crit.or(base.load_per_core_crit),
        psi_mem_warn: top.psi_mem_warn.or(base.psi_mem_warn),
        psi_mem_crit: top.psi_mem_crit.or(base.psi_mem_crit),
        psi_cpu_warn: top.psi_cpu_warn.or(base.psi_cpu_warn),
        psi_cpu_crit: top.psi_cpu_crit.or(base.psi_cpu_crit),
        macos_pressure_warn: top.macos_pressure_warn.or(base.macos_pressure_warn),
        macos_pressure_crit: top.macos_pressure_crit.or(base.macos_pressure_crit),
        gpu: top.gpu.or(base.gpu),
        lease_max: top.lease_max.or(base.lease_max),
    }
}

fn apply(p: &mut Profile, raw: &RawProfile) -> Result<(), String> {
    fn amount(field: &str, v: &Option<String>, slot: &mut Amount) -> Result<(), String> {
        if let Some(v) = v {
            *slot = Amount::parse(v).map_err(|e| format!("{field}: {e}"))?;
        }
        Ok(())
    }
    if let Some(v) = &raw.mem_reserve {
        p.mem_reserve = parse_size(v).map_err(|e| format!("mem_reserve: {e}"))?;
    }
    amount("mem_avail_warn", &raw.mem_avail_warn, &mut p.mem_avail_warn)?;
    amount("mem_avail_crit", &raw.mem_avail_crit, &mut p.mem_avail_crit)?;
    amount("swap_used_warn", &raw.swap_used_warn, &mut p.swap_used_warn)?;
    amount("swap_used_crit", &raw.swap_used_crit, &mut p.swap_used_crit)?;
    let floats = [
        (&mut p.load_per_core_warn, raw.load_per_core_warn),
        (&mut p.load_per_core_crit, raw.load_per_core_crit),
        (&mut p.psi_mem_warn, raw.psi_mem_warn),
        (&mut p.psi_mem_crit, raw.psi_mem_crit),
        (&mut p.psi_cpu_warn, raw.psi_cpu_warn),
        (&mut p.psi_cpu_crit, raw.psi_cpu_crit),
    ];
    for (slot, v) in floats {
        if let Some(v) = v {
            *slot = v;
        }
    }
    if let Some(v) = raw.macos_pressure_warn {
        p.macos_pressure_warn = v;
    }
    if let Some(v) = raw.macos_pressure_crit {
        p.macos_pressure_crit = v;
    }
    if let Some(v) = raw.gpu {
        p.gpu = v;
    }
    if let Some(v) = &raw.lease_max {
        p.lease_max = parse_duration(v)
            .ok()
            .filter(|d| !d.is_zero())
            .ok_or_else(|| format!("lease_max: bad duration {v:?}"))?;
    }
    Ok(())
}

fn validate(p: &Profile) -> Result<(), String> {
    let pairs = [
        ("load_per_core", p.load_per_core_warn, p.load_per_core_crit),
        ("psi_mem", p.psi_mem_warn, p.psi_mem_crit),
        ("psi_cpu", p.psi_cpu_warn, p.psi_cpu_crit),
    ];
    for (name, warn, crit) in pairs {
        if !(warn.is_finite() && crit.is_finite() && warn >= 0.0 && warn <= crit) {
            return Err(format!("{name}_warn must be between 0 and {name}_crit"));
        }
    }
    if p.macos_pressure_warn > p.macos_pressure_crit {
        return Err("macos_pressure_warn must not exceed macos_pressure_crit".into());
    }
    let same_kind_ordered = |low: Amount, high: Amount| match (low, high) {
        (Amount::Percent(l), Amount::Percent(h)) => l <= h,
        (Amount::Bytes(l), Amount::Bytes(h)) => l <= h,
        _ => true,
    };
    if !same_kind_ordered(p.mem_avail_crit, p.mem_avail_warn) {
        return Err("mem_avail_crit must not exceed mem_avail_warn".into());
    }
    if !same_kind_ordered(p.swap_used_warn, p.swap_used_crit) {
        return Err("swap_used_warn must not exceed swap_used_crit".into());
    }
    Ok(())
}
