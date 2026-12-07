# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- A homepage at [spawnck.ishandubey.com](https://spawnck.ishandubey.com).

### Changed

- Install with `curl -fsSL https://spawnck.ishandubey.com/install | sh`; the raw GitHub URL still works.
- CI skips the Rust jobs for changes that only touch the site.
- The installer shows the detected OS, CPU and version, a progress bar, the machine's first verdict and next steps.
- On an Intel shell under Rosetta, the installer picks the native Apple silicon build.

### Fixed

- Two installs running at once no longer fail with `spawnck.new: File exists`.
- The Claude Code hook guide shows the wait message with its threshold, as spawnck prints it.

## [0.1.1] - 2026-12-07

### Added

- `spawnck release <id>` and an MCP `release` tool free a lease before it runs out.
- `check` reports the lease it took: id and seconds left, in text and JSON.
- `run --lease` sets how long `run` holds its reservation (default 30s).
- `lease_max` profile key caps every lease (default 10m); longer requests are shortened.
- `status` and `status --json` show `lease_max`.
- Reference docs in `docs/`: configuration, output and leases, MCP server, and how it works.
- A contributing guide, and docs shaped on The Good Docs Project templates.
- `status --json` now reports the profile, each signal with its rating, and active leases.

### Changed

- MCP `lease_s` is no longer limited to 600; `lease_max` caps it instead.
- On macOS, swap use is shown but no longer rated; the system memory pressure level decides.
- Naming a resource twice in `--needs` (such as `mem=1G,mem=8G`) is now a usage error.

### Fixed

- `run` no longer waits forever on a Mac with normal pressure and well-used swap.
- A full lease book now keeps the largest reservations instead of letting new leases evict each other.
- `top` replaces control characters in process names, so they can't reach the terminal.
- `top` shows names cut mid-character on Linux with U+FFFD instead of a bare `?`.

## [0.1.0] - 2026-12-07

### Added

- First release: `check`, `run`, `wait`, `top`, `status`, `serve` (MCP) and `skill`.
- Leases, so parallel callers can't claim the same free memory.
- Claude Code hook recipe, agent skill and `install.sh`.
- Prebuilt binaries for Linux x86_64 and aarch64 and macOS Apple Silicon and Intel.

[Unreleased]: https://github.com/theishandubey/spawnck/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/theishandubey/spawnck/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/theishandubey/spawnck/releases/tag/v0.1.0
