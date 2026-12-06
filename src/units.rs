use std::fmt;
use std::time::Duration;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Needs {
    pub mem: u64,
    pub gpu: u64,
    pub cpu: f32,
}

impl Needs {
    pub fn on_this_machine(&self) -> Needs {
        if cfg!(target_os = "macos") {
            Needs {
                mem: self.mem.saturating_add(self.gpu),
                gpu: 0,
                cpu: self.cpu,
            }
        } else {
            *self
        }
    }

    pub fn is_empty(&self) -> bool {
        self.mem == 0 && self.gpu == 0 && self.cpu == 0.0
    }
}

pub fn parse_needs(spec: &str) -> Result<Needs, String> {
    let mut needs = Needs::default();
    let mut seen: Vec<&str> = Vec::with_capacity(3);
    for part in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (key, value) = part
            .split_once('=')
            .ok_or_else(|| format!("needs: expected key=value, got {part:?}"))?;
        let key = key.trim();
        if seen.contains(&key) {
            return Err(format!("needs: {key} given twice"));
        }
        seen.push(key);
        match key {
            "mem" => needs.mem = parse_size(value)?,
            "gpu" => needs.gpu = parse_size(value)?,
            "cpu" => {
                needs.cpu = value
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|c| c.is_finite() && *c >= 0.0)
                    .ok_or_else(|| format!("needs: bad cpu count {value:?}"))?
            }
            other => {
                return Err(format!(
                    "needs: unknown resource {other:?} (use mem, gpu, cpu)"
                ))
            }
        }
    }
    Ok(needs)
}

pub fn parse_size(s: &str) -> Result<u64, String> {
    let s = s.trim();
    let (num, unit) = split_unit(s);
    let mult: u64 = match unit.to_ascii_uppercase().trim_end_matches(['B', 'I']) {
        "" => 1,
        "K" => 1 << 10,
        "M" => 1 << 20,
        "G" => 1 << 30,
        "T" => 1 << 40,
        _ => return Err(format!("bad size {s:?} (use K, M, G or T)")),
    };
    let n: f64 = num.parse().map_err(|_| format!("bad size {s:?}"))?;
    if !n.is_finite() || n < 0.0 {
        return Err(format!("bad size {s:?}"));
    }
    Ok((n * mult as f64) as u64)
}

pub fn parse_duration(s: &str) -> Result<Duration, String> {
    let s = s.trim();
    let (num, unit) = split_unit(s);
    let n: f64 = num.parse().map_err(|_| format!("bad duration {s:?}"))?;
    let secs = match unit {
        "ms" => n / 1000.0,
        "" | "s" => n,
        "m" => n * 60.0,
        "h" => n * 3600.0,
        _ => return Err(format!("bad duration {s:?} (use ms, s, m or h)")),
    };
    Duration::try_from_secs_f64(secs).map_err(|_| format!("bad duration {s:?}"))
}

fn split_unit(s: &str) -> (&str, &str) {
    let at = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(s.len());
    (&s[..at], s[at..].trim())
}

pub struct Size(pub u64);

impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        const UNITS: [(&str, u64); 4] = [
            ("T", 1 << 40),
            ("G", 1 << 30),
            ("M", 1 << 20),
            ("K", 1 << 10),
        ];
        for (name, size) in UNITS {
            if self.0 >= size {
                let tenths = (self.0 as f64 / size as f64 * 10.0).round() / 10.0;
                return if tenths >= 100.0 || tenths.fract() == 0.0 {
                    write!(f, "{}{name}", tenths.round() as u64)
                } else {
                    write!(f, "{tenths:.1}{name}")
                };
            }
        }
        write!(f, "{}B", self.0)
    }
}
