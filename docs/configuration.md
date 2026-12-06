# Configuration

spawnck works with no config file.
To tune it, create `~/.config/spawnck/config.toml` (or `$XDG_CONFIG_HOME/spawnck/config.toml` when that is set).
Run `spawnck status` to see the values in effect.

## Profiles

A config file is a set of named profiles.
Pick one with `--profile NAME` on the command line, or the `profile` argument of an MCP tool.
Without either, spawnck uses `default`.

```toml
[profile.default]
mem_reserve = "2G"

[profile.agents]
inherit = "default"
mem_avail_warn = "30%"

[profile.ci]
inherit = "builds"
lease_max = "30m"
```

Three profiles are built in:

| Profile | Differs from the defaults below |
| --- | --- |
| `default` | Nothing. |
| `agents` | `mem_avail_warn = "25%"`, so sub-agents keep more room free. |
| `builds` | `load_per_core_warn = 2.0`, since builds are expected to load the CPU. |

A profile in your file with the same name as a built-in one changes only the keys you set.
`inherit` makes a profile start from another; chains are allowed and loops are an error.
Unknown keys, bad values and out-of-order thresholds are usage errors (exit 64), so a typo never goes unnoticed.

The MCP server reads the config again on every call, so edits apply without a restart.

## Keys

| Key | Default | Meaning |
| --- | --- | --- |
| `inherit` | none | Profile to start from. |
| `mem_reserve` | `"1G"` | Memory never handed out. It is taken off headroom and off the largest job the machine can ever fit. |
| `mem_avail_warn` | `"15%"` | Available memory below this rates warn (verdict wait). |
| `mem_avail_crit` | `"5%"` | Available memory below this rates critical (verdict deny). |
| `swap_used_warn` | `"50%"` | Swap use at or above this rates warn. Linux only; see below. |
| `swap_used_crit` | `"80%"` | Swap use at or above this rates critical. Linux only. |
| `load_per_core_warn` | `1.5` | 1-minute load average divided by online CPUs, at or above this rates warn. |
| `load_per_core_crit` | `3.0` | The same, rating critical. |
| `psi_mem_warn` | `10` | Linux memory pressure (`some avg10`, percent) at or above this rates warn. |
| `psi_mem_crit` | `25` | The same, rating critical. |
| `psi_cpu_warn` | `40` | Linux CPU pressure (`some avg10`, percent) at or above this rates warn. |
| `psi_cpu_crit` | `80` | The same, rating critical. |
| `macos_pressure_warn` | `2` | macOS memory pressure level at or above this rates warn. The kernel reports 1 (normal), 2 (warn) and 4 (critical). |
| `macos_pressure_crit` | `4` | The same, rating critical. |
| `gpu` | `false` | Probe NVIDIA GPU memory with `nvidia-smi` on every check. Asking for `gpu=` in `--needs` probes it anyway. |
| `lease_max` | `"10m"` | Longest lease anyone can take. Longer requests are shortened to this. |

Memory thresholds measure available memory after subtracting active leases.
Each `warn` must not be stricter than its `crit`: for example `mem_avail_crit` can't exceed `mem_avail_warn` when both are percentages or both are sizes.

On macOS, swap use is shown in `status` but never rated, because macOS adds swap files as it needs them.
The kernel pressure level is the memory signal there.

## Value formats

- **Sizes:** a number with `K`, `M`, `G` or `T`, in powers of 1024: `"512M"`, `"1.5G"`. `B`, `KB` and `KiB` spellings are accepted.
- **Percentages:** `"15%"`, from 0 to 100, of total memory or total swap.
- **Durations:** a number with `ms`, `s`, `m` or `h`: `"90s"`, `"10m"`. A bare number means seconds.
- **Thresholds** without units (`load_per_core_*`, `psi_*`, `macos_pressure_*`) are plain numbers.

The same size and duration formats apply to `--needs` and `--lease`.
