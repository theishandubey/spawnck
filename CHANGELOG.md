# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.1] - 2026-12-07

### Added

- `status --json` now reports the profile, each signal with its rating, and active leases.

### Changed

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
