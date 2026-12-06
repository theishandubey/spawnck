# Output and leases

Every command answers with an exit code, and `check`, `wait`, `status` and `top` also print text or, with `--json`, one line of JSON.
The JSON fields below are a stable contract: new fields may be added, existing ones keep their meaning.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | go: there is room. |
| 75 | wait: busy now, or the job doesn't fit yet. `wait` also exits 75 when it times out. |
| 69 | deny: critical pressure, or the job is larger than the machine can ever give. |
| 64 | Bad arguments or config. Not a verdict. |
| 70 | Internal error. Treat it as go: spawnck fails open. |

`run` exits with the command's own exit code once it starts it, 127 if the command is not found and 126 if it can't be run.
`check --hook claude` exits 2 instead of 75 or 69, which is how Claude Code hooks block a tool call.

## check and wait

```json
{"v":"go","why":"ok","headroom":{"mem":"5.1G","cpu":6.4,"gpu":null},"fits":5,"pressure":{"cpu":3.2,"mem":0.0,"io":0.1},"lease":{"id":"9f3c2a71d04e8b16","ttl_s":300}}
```

| Field | Meaning |
| --- | --- |
| `v` | The verdict: `go`, `wait` or `deny`. |
| `why` | `ok`, or the reason for the worst rating, such as `mem available 1.8G, need 4G`. |
| `headroom.mem` | Memory available, minus active leases, minus `mem_reserve`. |
| `headroom.cpu` | Idle cores: the smaller of usable cores and online CPUs minus load, minus leased CPU. |
| `headroom.gpu` | GPU memory free, minus leased GPU memory. `null` unless the GPU was probed. |
| `fits` | How many jobs of the `--needs` size fit right now. `null` without `--needs`. |
| `pressure.cpu`, `.mem`, `.io` | Linux PSI `some avg10`, in percent. `null` where PSI is missing, as on macOS. |
| `lease` | Present only when a lease was taken: its `id` and `ttl_s`, the seconds it lasts. |
| `timed_out` | Present and `true` only when `wait` gave up at its timeout. |

Sizes are strings in powers of 1024 (`"512M"`, `"5.1G"`). A value spawnck could not read is `null`.

The text form puts the same facts on one line:

```console
go · ok · mem available 5.1G · fits 5 · cpu pressure 3% · lease 9f3c2a71d04e8b16 for 300s
```

## status

`status --json` prints the `check` fields above (without `lease` and `timed_out`) and adds:

| Field | Meaning |
| --- | --- |
| `profile` | The profile in effect. |
| `lease_max_s` | The profile's `lease_max`, in seconds. |
| `signals` | Every signal read, as `{"name","rating","detail"}`. Ratings are `ok`, `warn` and `critical`. |
| `leases` | Totals for active leases: `active` count, `mem`, `gpu` and `cpu` held. |

Signal names are `mem_avail`, `swap_used`, `load`, `psi_mem`, `psi_cpu` and `macos_pressure`; a signal the system doesn't offer is left out.
The text form also lists each lease with its id, owning process, size and seconds left.

## top

```json
{"by":"mem","group":true,"procs":[{"pid":4121,"name":"node","rss":"2.3G","cpu":41.5,"n":12}]}
```

`rss` is resident memory, `cpu` is percent of one core over a 200 ms sample, and `n` (only with `--group`) is how many processes were folded into the row.
Process names are cleaned: control characters become `?` and invalid UTF-8 becomes U+FFFD.

## Leases

A lease reserves what a job declared in `--needs`, so callers that check at the same moment can't all claim the same free memory.

- **Take one** with `check --needs ... --lease 5m`, the MCP `check` tool's `lease_s`, or `run --needs ...` (`--lease`, default 30s).
  Only a go with non-empty needs takes a lease.
- **Give it a time** close to how long the job needs the room.
  The profile's `lease_max` caps it; the reply's `ttl_s` shows the real length.
- **It ends on its own** when its time runs out.
  A `run` lease also ends as soon as the command exits, because it belongs to that process.
- **Release it early** with `spawnck release <id>` or the MCP `release` tool.
  Releasing a lease that already ended is harmless and reports `not held`.
- **See them** with `spawnck status`.

A lease that lasts the whole job counts its memory twice once the job has allocated it: once as reserved, once as used.
That is why `run` defaults to 30 seconds, enough to cover start-up.
Use a longer lease for jobs that allocate slowly, and release it once they have.

The book holds at most 256 leases.
When it is full, the smallest lease gives way to a larger new one, and a new lease no larger than the smallest is not stored; the reply then has no `lease` field.
