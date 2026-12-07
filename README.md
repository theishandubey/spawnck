<h1 align="center">spawnck</h1>

<p align="center">
  <strong>Check before you spawn.</strong><br>
  spawnck tells your scripts, builds and AI agents whether the machine has room for more work, before they start it.
</p>

<p align="center">
  <a href="https://github.com/theishandubey/spawnck/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/theishandubey/spawnck/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="https://github.com/theishandubey/spawnck/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/theishandubey/spawnck?sort=semver&color=blue"></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue"></a>
  <img alt="Platforms: Linux and macOS" src="https://img.shields.io/badge/platform-Linux%20%7C%20macOS-lightgrey">
  <img alt="Peak memory under 5 MB" src="https://img.shields.io/badge/RAM-%3C%205%20MB-brightgreen">
  <img alt="Binary under 1 MB" src="https://img.shields.io/badge/binary-%3C%201%20MB-brightgreen">
  <a href="#mcp-server"><img alt="MCP server" src="https://img.shields.io/badge/MCP-server-8A2BE2"></a>
  <img alt="Written in Rust" src="https://img.shields.io/badge/rust-stable-orange?logo=rust">
</p>

<p align="center">
  <a href="https://spawnck.ishandubey.com">Homepage</a> ·
  <a href="#install">Install</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#use-with-ai-agents">AI agents</a> ·
  <a href="#configuration">Configuration</a> ·
  <a href="#exit-codes">Exit codes</a> ·
  <a href="#additional-documentation">Docs</a>
</p>

```console
$ spawnck check --needs mem=2G
go · ok · mem available 8G · fits 4 · cpu pressure 12%

$ spawnck check --needs mem=4G
wait · mem available 1.8G, need 4G · fits 0 · cpu pressure 12%
```

A single binary for Linux and macOS.
It uses under 5 MB of RAM, answers in about 2 ms, and runs no daemon.

## Why spawnck

Parallel work fails in an ugly way: agents spawn sub-agents, builds fan out, containers pile up, and the machine runs out of memory or swaps itself to a halt.
spawnck puts one question in front of every launch: is there room?

- **Go, wait or deny.** A clear verdict and exit code, not a wall of metrics.
- **Declare the cost.** Say what a job needs (`--needs mem=2G`) and get an exact answer, plus how many more would fit.
- **No double-booking.** Short leases stop ten callers from grabbing the same free memory at once.
- **Reads real pressure.** Linux PSI and macOS memory pressure, not just free memory and load average.
- **Container aware.** Respects cgroup v2 memory and CPU limits.
- **Built for agents.** A built-in MCP server and a ready-made Claude Code hook.
- **Tiny.** Under 5 MB of RAM, zero background CPU, no daemon.

spawnck never kills, pauses or queues anything.
It only answers.

## Who this project is for

- **People running AI agents** that start sub-agents, builds or tests in parallel on a laptop or workstation.
- **Script and CI authors** who fan out jobs with `xargs -P`, `make -j` or a queue, and want them to start only when there is room.
- **Anyone sharing a machine** with containers, local models or other heavy work, who wants a quick answer to "can I start this now?".

## Project dependencies

spawnck is one self-contained binary with nothing to install alongside it.

- Linux with a kernel from 4.20 on, for pressure (PSI) readings. Older kernels work without them.
- macOS on Apple silicon or Intel. Release builds are tested on the current macOS.
- Optional: `nvidia-smi` on the `PATH`, to check NVIDIA GPU memory.
- To build from source: Rust stable.

## Install

Run this on Linux or macOS:

```sh
curl -fsSL https://spawnck.ishandubey.com/install | sh
```

If that address is unreachable, run the same script straight from GitHub:

```sh
curl -fsSL https://raw.githubusercontent.com/theishandubey/spawnck/main/install.sh | sh
```

The script detects your OS and CPU, downloads the latest release, checks its SHA-256 checksum and installs to `~/.local/bin`, without `sudo`.
Run it again at any time to upgrade to the newest version.
Set `SPAWNCK_INSTALL_DIR` to install somewhere else, or `SPAWNCK_VERSION=0.1.0` to install a specific release.
It prints what it detected and what to run next; set `NO_COLOR=1` to turn colour off.

### Check the install

```sh
spawnck --version
spawnck status
```

## Quick start

```sh
# Is there room right now?
spawnck check

# Room for a job that needs 2 GB of memory and 2 cores?
spawnck check --needs mem=2G,cpu=2

# Wait for room, then run the command
spawnck run --needs mem=2G -- make test

# What is using the machine?
spawnck top --group
```

## Commands

| Command | What it does |
| --- | --- |
| `spawnck check` | Gives a verdict now. Add `--lease 30s` to reserve what you asked for; it prints the lease id. |
| `spawnck run -- <cmd>` | Waits for room, reserves it (`--lease`, default 30s), then runs the command in its place. |
| `spawnck wait` | Blocks until there is room or the timeout passes. |
| `spawnck top` | Lists the heaviest processes; `--group` folds process trees together. |
| `spawnck status` | Shows every signal, threshold and active lease. |
| `spawnck release <id>` | Frees a lease before its time runs out. |
| `spawnck serve` | Runs the MCP server on stdio. |
| `spawnck skill` | Prints the agent skill. |

Common flags: `--needs mem=2G,gpu=1G,cpu=2`, `--profile <name>`, `--lease 2m`, `--timeout 5m`, `--json`.

### Leases

A lease reserves what a job needs for as long as you expect it to take, so parallel callers can't claim the same room.

- Give the expected time with `--lease`. The profile's `lease_max` (default 10 minutes) caps it.
- A lease ends on its own when its time runs out. A `run` lease also ends when the command exits.
- Done early? `spawnck release <id>` frees it at once.

```console
$ spawnck check --needs mem=2G --lease 5m
go · ok · mem available 8G · fits 4 · lease 9f3c2a71d04e8b16 for 300s

$ spawnck release 9f3c2a71d04e8b16
9f3c2a71d04e8b16 released
```

On macOS, `top` can't read the memory and CPU of other users' processes without root, so they show as 0.

## Exit codes

| Code | Verdict | Meaning |
| --- | --- | --- |
| 0 | go | There is room. |
| 75 | wait | Busy right now, or the job doesn't fit yet. Try again later. |
| 69 | deny | Critical pressure, or the job is bigger than this machine can ever give. |
| 64 | - | Bad arguments or config. |
| 70 | - | Internal error. Treat as go. |

Use it in any script:

```sh
if spawnck check --needs mem=8G; then
  ./train.sh
fi
```

## Use with AI agents

### MCP server

Add spawnck to Claude Code:

```sh
claude mcp add spawnck -- spawnck serve
```

Any MCP client that runs stdio servers works the same way.
Agents get four tools:

| Tool | Use it to |
| --- | --- |
| `check` | Ask before spawning sub-agents or heavy commands. |
| `wait` | Pause until the machine has room, without polling. |
| `top` | See what is using memory and CPU. |
| `release` | Free a lease from `check` when the job ends early. |

### Agent skill

The spawnck skill teaches your agent when to check, how to act on each verdict, and which interface to use.
It uses the MCP tools when they are loaded, falls back to the CLI, and can help you set up the MCP server.

Install it with the [skills CLI](https://skills.sh), which works with Claude Code, Codex, Cursor, OpenCode and many more agents:

```sh
# This project only
npx skills add theishandubey/spawnck

# All projects, Claude Code only
npx skills add theishandubey/spawnck -g -a claude-code
```

The skill also ships inside every release.
To save it by hand:

```sh
mkdir -p ~/.claude/skills/spawnck
spawnck skill > ~/.claude/skills/spawnck/SKILL.md
```

Use the skill, the MCP server, or both.
Each works on its own.

### Claude Code hook

A hook makes the check automatic: if the machine is full, the sub-agent spawn is blocked and the model is told why.
Add this to `~/.claude/settings.json`:

```json
{
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Task|Agent",
        "hooks": [
          { "type": "command", "command": "spawnck check --profile agents --needs mem=1G --lease 30s --hook claude" }
        ]
      }
    ]
  }
}
```

[hooks/claude-code.md](hooks/claude-code.md) explains what the hook does on each verdict.

## More examples

```sh
# Parallel jobs that only start when there is room
ls jobs/*.sh | xargs -P 8 -I{} spawnck run --needs mem=1G -- sh {}

# A container launch
spawnck run --needs mem=4G -- docker run --rm my-image

# A local LLM that needs GPU memory (uses the gpu profile from Configuration)
spawnck run --profile gpu --needs gpu=3G -- ./serve-model
```

## Configuration

spawnck works with no config.
To tune it, create `~/.config/spawnck/config.toml`:

```toml
[profile.default]
mem_reserve    = "1G"    # never hand this out
mem_avail_warn = "15%"
mem_avail_crit = "5%"
load_per_core_warn = 1.5
lease_max = "10m"        # longest lease anyone can take

[profile.agents]
inherit = "default"
mem_avail_warn = "25%"   # agents grow fast; keep more room

[profile.gpu]
inherit = "default"
gpu = true                # probe NVIDIA GPU memory
```

Run `spawnck status` to see the thresholds in effect.
[docs/configuration.md](docs/configuration.md) lists every key.

## How it decides

1. Reads memory, swap, load, pressure and container limits straight from the kernel.
2. Rates each signal ok, warn or critical against the profile.
3. Subtracts memory already reserved by other callers' leases.
4. Returns the worst rating: ok is go, warn is wait, critical is deny.

If a signal isn't available on your system, spawnck skips it and decides from the rest.

## Platform support

| Signal | Linux | macOS |
| --- | --- | --- |
| Memory and swap | Yes | Yes |
| Load per core | Yes | Yes |
| Memory pressure | Yes (PSI) | Yes (system pressure level) |
| CPU and I/O pressure | Yes (PSI) | No |
| Container limits | Yes (cgroup v2) | Not applicable |
| GPU memory | NVIDIA, opt-in | Shared with system memory |

Prebuilt binaries, sizes as of 0.1.1:

| Target | Binary size |
| --- | --- |
| Linux x86_64 (static, musl) | 825 KB |
| Linux aarch64 (static, musl) | 724 KB |
| macOS Apple silicon | 623 KB |
| macOS Intel | 646 KB |

The release tests fail if the binary reaches 1 MB.

## Troubleshoot

| Issue | Solution |
| --- | --- |
| `check` always says wait. | Run `spawnck status` to see which signal is rated warn, then raise that threshold in your config or free some memory. |
| `spawnck: command not found` after installing. | Add `~/.local/bin` to your `PATH`, or set `SPAWNCK_INSTALL_DIR` to a folder already on it and install again. |
| A job got go, then the machine ran short. | Give `--needs` and `--lease` so parallel callers can't claim the same memory. See [leases](#leases). |
| Exit code 64. | spawnck didn't understand the arguments or your config. The message on stderr says which. |
| `top` shows 0 for some processes on macOS. | macOS hides other users' processes from non-root users. Run it with `sudo` to see them. |

## Additional documentation

- [Configuration](docs/configuration.md): every profile key, its default and value formats.
- [Output and leases](docs/output.md): exit codes, JSON fields and how leases behave.
- [MCP server](docs/mcp.md): tools, arguments, limits and protocol support.
- [How it works](docs/how-it-works.md): the Linux and macOS APIs spawnck reads and how it decides.
- [Changelog](CHANGELOG.md): what changed in each release.

## How to get help

Open an [issue](https://github.com/theishandubey/spawnck/issues) with what you ran, what you expected, and the output of `spawnck status --json`.

## Contributing guidelines

Issues and pull requests are welcome.
Read [CONTRIBUTING.md](CONTRIBUTING.md) to set up the code, run the tests and open a pull request.

## Terms of use

spawnck is licensed under the [MIT License](LICENSE).
