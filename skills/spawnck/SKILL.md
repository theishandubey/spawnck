---
name: spawnck
description: Check whether this machine has room before spawning sub-agents, agent teams, parallel jobs, builds, test suites, containers or model loads. Use before launching any work that needs significant memory, CPU or GPU, and when the machine seems slow or commands time out.
---

# spawnck: check before you spawn

spawnck answers go, wait or deny for new work, based on live memory, CPU, pressure and GPU signals. Follow its verdict.

## 1. Pick the interface

1. If tools named `check`, `wait` and `top` from a spawnck MCP server are available, use them.
2. Otherwise, if `command -v spawnck` succeeds, use the CLI with `--json`.
3. Otherwise, tell the user spawnck is not installed and offer to install it with `curl -fsSL https://raw.githubusercontent.com/theishandubey/spawnck/main/install.sh | sh`. Do not install without their OK.

If the user wants MCP for this agent and the binary is installed, offer to register it, for example in Claude Code: `claude mcp add spawnck -- spawnck serve`. Register only with their OK.

## 2. When to check

- Before spawning sub-agents or an agent team: one check for the whole batch.
- Before builds, test suites, `docker run`, or loading a local model.
- When commands time out or the machine is slow: run `top` to see why.

## 3. Declare what the work needs

Pass `needs` when you can estimate it, for example `mem=2G,cpu=2` or `gpu=3G`.
To estimate an agent's size, look at a similar running process in `spawnck top --group --json`.
If you cannot estimate, leave `needs` out and rely on the verdict.

## 4. Act on the verdict

| Verdict | CLI exit | Do this |
| --- | --- | --- |
| go | 0 | Proceed. `fits` says how many jobs of that size fit; spawn at most that many. |
| wait | 75 | Do not spawn now. Use `wait` (timeout up to 120 s), then check again, or run fewer jobs in parallel. |
| deny | 69 | Do not spawn. Tell the user the `why` field and suggest a smaller job or fewer parallel jobs. |
| usage | 64 | Your arguments or the user's config are wrong. Read stderr, fix the command and run it again. This is not a verdict. |
| error | 70 | spawnck failed. Proceed carefully and mention the error to the user. |

## 5. Reserve before you launch

When you will spawn right away, reserve the resources so parallel callers cannot take them:

- MCP: `check` with `needs` and `lease_s` set to how long you expect the job to take. A lease without `needs` reserves nothing.
- CLI: `spawnck check --needs mem=2G --lease 2m --json`.
- The reply's `lease.id` names the lease and `lease.ttl_s` says how long it lasts; the user's `lease_max` may shorten it.
- When the job finishes early, release it: MCP `release` with `lease`, or `spawnck release <id>`. Otherwise it ends on its own.
- For a shell command, `spawnck run --needs mem=2G --lease 2m -- <command>` waits, reserves and runs in one step; its lease also ends when the command exits.

## CLI quick reference

```sh
spawnck check [--needs SPEC] [--profile NAME] [--lease 30s] --json
spawnck wait [--needs SPEC] --timeout 2m --json
spawnck run [--needs SPEC] [--lease 2m] --timeout 5m -- <command>
spawnck release <id>
spawnck top -n 5 --group --json
```

## Do not

- Poll `check` in a loop; use `wait`.
- Spawn anyway after wait or deny.
- Kill processes to make room without the user's OK.
