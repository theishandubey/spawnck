# MCP server

`spawnck serve` runs a Model Context Protocol server on stdio.
Add it to Claude Code with:

```sh
claude mcp add spawnck -- spawnck serve
```

Any MCP client that starts stdio servers works the same way.

## Tools

Each tool returns one JSON object as text, with the fields described in [output.md](output.md).
Arguments a tool doesn't know, or values out of range, return a tool error (`isError: true`) that says what was wrong.

### check

Ask whether there is room now.

| Argument | Type | Meaning |
| --- | --- | --- |
| `needs` | string | What the job needs, such as `mem=2G,cpu=2,gpu=1G`. |
| `profile` | string | Profile to judge by. Default `default`. |
| `lease_s` | integer, 1 or more | On go, reserve `needs` for this many seconds, capped by `lease_max`. |

Returns `v`, `why`, `headroom`, `fits`, `pressure`, and `lease` when one was taken.

### wait

Block until there is room, without the agent polling.

| Argument | Type | Meaning |
| --- | --- | --- |
| `needs` | string | As for `check`. |
| `profile` | string | As for `check`. |
| `timeout_s` | integer, 1 to 120 | How long to wait. Default 60. |

Returns at once on go, or with `deny` when the job can never fit.
Otherwise it checks every 500 ms and returns on go, or with `timed_out: true` at the timeout.
`wait` never takes a lease: call `check` with `lease_s` once it returns go.

### top

List the process groups using the most memory or CPU.

| Argument | Type | Meaning |
| --- | --- | --- |
| `n` | integer, 1 to 20 | How many rows. Default 5. |
| `by` | `mem` or `cpu` | Sort order. Default `mem`. |

Rows are always grouped by process tree, as `spawnck top --group` does.

### release

Free a lease before its time runs out.

| Argument | Type | Meaning |
| --- | --- | --- |
| `lease` | string, required | The `lease.id` from `check`. |

Returns `{"released":true}`, or `{"released":false}` when the lease had already ended.

## Concurrency and cancellation

Waits run in the background, so other requests are answered while one is waiting.
Up to 16 waits can run at once; one more returns a tool error asking to try again later.
A `notifications/cancelled` naming a waiting request ends it with no reply, as the protocol asks.
At end of input the server finishes its waits and exits.

## Protocol

- Versions `2025-03-26`, `2025-06-18` and `2025-11-25` through `initialize`.
- Version `2026-07-28` without a session: `server/discover`, with the version in each request's `_meta`.
  An unsupported version gets error `-32022` listing the supported ones.
- Methods: `initialize`, `ping`, `server/discover`, `tools/list`, `tools/call`.
- One JSON-RPC message per line, at most 64 KiB.
  Malformed input gets a JSON-RPC error, never a crash; responses from the client are ignored.

The tool list stays under 1200 bytes (about 300 tokens), so it costs agents little context.
