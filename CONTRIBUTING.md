# spawnck contributing guide

## Welcome

Thanks for helping make spawnck better.
This guide explains how to suggest a change, set up the code and get a pull request merged.

We welcome:

- Bug reports, especially a wrong verdict on a real machine, with `spawnck status --json` output attached.
- Fixes and tests.
- Support for a signal or platform spawnck doesn't read yet.
- Documentation fixes, from typos to whole pages.

We don't accept:

- Changes that make spawnck kill, pause or queue work. It only answers.
- A daemon, background thread or anything else that runs between calls.
- New dependencies or features that push peak memory toward 5 MB or `check` past 5 ms.

## spawnck overview

spawnck is a single Rust binary for Linux and macOS.
It reads memory, CPU, pressure and container limits straight from the kernel, rates them against a profile, and answers go, wait or deny.
It also runs as an MCP server for AI agents.

[docs/how-it-works.md](docs/how-it-works.md) walks through the design, and the source is small enough to read in an afternoon:

| Path | What lives there |
| --- | --- |
| `src/cli.rs` | Commands, flags and the check-and-lease step. |
| `src/policy.rs` | Ratings, headroom, `fits` and the verdict. |
| `src/signals/` | Linux, macOS and GPU readers. |
| `src/lease.rs` | The lease book. |
| `src/mcp.rs` | The MCP server. |
| `src/top.rs` | `spawnck top`. |
| `tests/` | Integration tests that run the real binary against fake snapshots. |

## Ground rules

- Be kind and assume good intent. Critique code, not people.
- Open an issue before starting a large change, so we can agree on the approach before you spend time on it.
- Keep each pull request to one change.
- Every change keeps the limits in the [README](README.md): under 5 MB of memory, `check` under 5 ms, and no daemon.

## Community engagement

Discussion happens in [GitHub issues](https://github.com/theishandubey/spawnck/issues).
Search there first: your question may already have an answer.

## Share ideas

Open an issue that describes the problem you hit, not only the fix you have in mind.
For a new signal or option, say which machines it helps and how you would test it.

## Before you start

You need:

- A GitHub account.
- Linux or macOS. spawnck doesn't build on Windows.
- Rust stable with `rustfmt` and `clippy`, installed through [rustup](https://rustup.rs).
- Git.

## Environment setup

1. Fork and clone the repository (see [Fork and clone repositories](#fork-and-clone-repositories)).
2. Build and run the tests:

   ```sh
   cargo test
   ```

3. Run the memory and latency checks on a release build:

   ```sh
   cargo test --release -- --nocapture
   ```

4. Try your build against the live machine:

   ```sh
   cargo run -- status
   ```

Tests don't read your real config or leases: each one runs in its own temporary directory, and most feed spawnck a fake snapshot through `SPAWNCK_SNAPSHOT`.

### Troubleshoot

| Platform | Issue | Solution |
| --- | --- | --- |
| macOS | `top` shows 0 for some processes. | macOS hides other users' processes without root. This is expected. |
| macOS | Latency tests are slow on a busy Mac. | The test measures spawnck's own work beyond a bare process start, best of three rounds. Close heavy apps and run it again. |
| Linux | `pressure` fields are `null`. | The kernel has no PSI (before 4.20) or it is turned off. Boot with `psi=1`. |
| Linux | Cross-compiling for aarch64 fails to link. | Install `gcc-aarch64-linux-gnu` and set `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=aarch64-linux-gnu-gcc`. |

## Best practices

- **Test first.** Reproduce a bug with a failing test, then fix it.
  Most tests build a fake snapshot (see `tests/common`) so they give the same answer on any machine.
- **Keep it small.** Read files into fixed buffers, avoid allocations on the `check` path, and prefer removing code to adding options.
- **Fail open.** An internal error exits 70 so callers treat it as go; a broken spawnck must never stop someone's work.
- **No comments that restate the code.** Make names and small functions carry the meaning. Write a one-line comment only for a constraint the code can't show, such as a kernel quirk.

## Content style guide

For docs, the README, error messages and the agent skill:

- Write plain, direct sentences in the active voice, and address the reader as "you".
- Use sentence case for headings.
- Put each sentence on its own line in Markdown files, so diffs stay readable.
- Use a plain hyphen, not an em dash.
- Show real commands and real output.

Reference pages in `docs/` follow [The Good Docs Project](https://gitlab.com/tgdp/templates) templates: reference pages for configuration, output and MCP, and a concept page for how it works.
`tests/docs.rs` checks that every config key is documented and every page is linked from the README.

## Contribution workflow

### Fork and clone repositories

1. Fork [theishandubey/spawnck](https://github.com/theishandubey/spawnck) on GitHub.
2. Clone your fork and add the original as `upstream`:

   ```sh
   git clone https://github.com/<you>/spawnck.git
   cd spawnck
   git remote add upstream https://github.com/theishandubey/spawnck.git
   ```

### Report issues and bugs

Open an issue with:

- what you ran and what you expected;
- the output of `spawnck --version` and `spawnck status --json`;
- your OS and version, and whether you run in a container.

### Issue management

A maintainer triages new issues and labels them.
If you want to work on an issue, say so in a comment so two people don't fix the same thing.

### Commit messages

- Write the subject as a short imperative sentence that says what changes: `Reject a resource named twice in --needs`.
- Use the body to explain why, when the code can't show it.
- Make each commit one complete change that builds and passes the tests on its own.

### Branch creation

Branch from `main` and name the branch for what it changes, in short kebab-case: `fix-macos-swap-rating`, `add-release-command`.

### Pull requests

1. Run the same checks CI runs:

   ```sh
   cargo fmt --check
   cargo clippy --all-targets -- -D warnings
   cargo test
   cargo test --release -- --nocapture
   ```

2. Add your change to the `Unreleased` section of [CHANGELOG.md](CHANGELOG.md), one line per change.
3. Open the pull request against `main` and describe what changed and how you tested it.

CI runs the tests on Linux and macOS, builds every release target, and reports test coverage on each run's summary page.
A maintainer reviews every pull request before it merges, and CI must pass.
If yours has had no reply for a week, leave a comment on it.

### Releases

Maintainers cut releases:

1. Move the `Unreleased` changelog entries under the new version, and bump `version` in `Cargo.toml`.
   Update the binary size table in the README from the release build of each target.
2. Merge to `main`, then push a tag such as `v0.1.1`.
3. The release workflow builds Linux x86_64 and aarch64 and macOS Apple silicon and Intel binaries, publishes them with SHA-256 checksums, and installs each one with `install.sh` to check it works.

Versions follow [Semantic Versioning](https://semver.org), and the changelog follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

### Text formats

Documentation is GitHub-flavored Markdown.
The agent skill in `skills/spawnck/SKILL.md` follows the Agent Skills format (YAML front matter with `name` and `description`) and is tested by `tests/skill_commands.rs`.
