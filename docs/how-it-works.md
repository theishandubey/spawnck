# How it works

Each call to spawnck reads the system's own counters, rates them against a profile, subtracts what other callers have reserved, and answers.
There is no daemon and no history: every answer comes from one fresh reading, in about a millisecond.
spawnck never kills, pauses or queues anything.

## 1. Read the signals

### Linux

Source: [src/signals/linux.rs](../src/signals/linux.rs).

| Signal | Read from |
| --- | --- |
| Total and available memory | `/proc/meminfo`: `MemTotal`, `MemAvailable`. `MemAvailable` is the kernel's own estimate of memory a new job can get without swapping, page cache included. |
| Swap | `/proc/meminfo`: `SwapTotal`, `SwapFree`. |
| Memory, CPU and I/O pressure | `/proc/pressure/memory`, `cpu`, `io` (PSI): the `some avg10` value, the share of the last 10 seconds in which at least one task stalled waiting for that resource. |
| Load | `/proc/loadavg`, the 1-minute average. |
| CPUs | `sysconf(_SC_NPROCESSORS_ONLN)` for online CPUs, and Rust's `available_parallelism`, which follows the cgroup CPU quota and CPU affinity. |
| Container memory | cgroup v2: the process's cgroup from `/proc/self/cgroup`, then `memory.max`, `memory.current` and `memory.stat` (`inactive_file`) in it and every parent. The tightest limit wins, and the room left under it caps available memory. The limited cgroup's own `memory.pressure` replaces the system-wide memory PSI. |
| GPU memory | `nvidia-smi --query-gpu=memory.used,memory.total`, only when the profile sets `gpu = true` or the job asks for `gpu=`. With several GPUs, the one with the most free memory counts. The result is cached for 2 seconds. |

Each file is read into a 4 KiB stack buffer; nothing is allocated per read.
PSI needs Linux 4.20 or later. Where a file is missing (old kernels, some containers), that signal is skipped.

### macOS

Source: [src/signals/macos.rs](../src/signals/macos.rs).

| Signal | Read from |
| --- | --- |
| Total memory | `sysctl hw.memsize`. |
| Available memory | `host_statistics64(HOST_VM_INFO64)`: total minus (app memory + wired + compressed), where app memory is internal pages minus purgeable ones. This is the "Memory Used" figure Activity Monitor shows. |
| Swap | `sysctl vm.swapusage`. Shown, not rated: macOS adds swap files on demand, so a high ratio is normal. |
| Memory pressure | `sysctl kern.memorystatus_vm_pressure_level`: 1 normal, 2 warn, 4 critical. This is the kernel's own judgement, and the signal Activity Monitor's pressure graph follows. |
| Load | `getloadavg`. |
| CPUs | `sysconf(_SC_NPROCESSORS_ONLN)` and `available_parallelism`. |
| GPU memory | Not separate: Apple silicon shares memory between CPU and GPU, so `gpu=` in `--needs` is added to `mem=`. |

macOS has no PSI, so `pressure` fields are `null` there.

## 2. Rate each signal

Source: [src/policy.rs](../src/policy.rs).

Each signal gets `ok`, `warn` or `critical` against the profile's thresholds (see [configuration.md](configuration.md)).
Available memory is rated after subtracting what active leases hold.
I/O pressure and memory `full` pressure are reported but not rated.

## 3. Check the job against the room left

When the caller gives `--needs`, each resource is checked against its headroom:

- **memory:** available, minus leases, minus `mem_reserve`;
- **CPU:** the smaller of usable cores and online CPUs minus load, minus leased CPU;
- **GPU:** free GPU memory, minus leased GPU memory.

If the job is bigger than the machine could ever give (total memory minus `mem_reserve`, all cores, or all GPU memory), the verdict is `deny` and the reply says so, because waiting won't help.
If it is bigger than the room left now, the verdict is at least `wait`.
`fits` is how many jobs of that size the tightest resource can hold.

## 4. Answer

The worst rating wins: any `critical` is `deny`, any `warn` is `wait`, otherwise `go`.
`why` names the signal or resource that decided it.

## Leases

Source: [src/lease.rs](../src/lease.rs).

Leases live in one small file per user:

- Linux: `$XDG_RUNTIME_DIR/spawnck/leases`, or `$TMPDIR/spawnck-<uid>/leases` without it.
- macOS: `$TMPDIR/spawnck-<uid>/leases`.

The directory must be owned by the user with mode 0700, and the file is opened with `O_NOFOLLOW`, so another user can't plant or redirect it.

A call that may add a lease takes an exclusive `flock` on the file, then reads the book, decides and writes the new lease before unlocking.
That makes check-and-reserve one atomic step: 300 callers racing for room for 7 jobs get exactly 7 go answers.
Calls that only read take a shared lock.

Each lease is a 40-byte record: id, owning process, CPU, memory, GPU and expiry time.
A lease stops counting when it expires, or when its owning process has exited (checked with `kill(pid, 0)`); `check` leases have no owner and last until they expire.
Ended leases are dropped every time the book is read, so the file cleans itself with no background work.
The book holds at most 256 leases.

## top

Source: [src/top.rs](../src/top.rs).

- **Linux:** every `/proc/<pid>/stat`, for parent, name, CPU time and resident memory.
- **macOS:** `proc_listallpids`, then `proc_pidinfo` (`PROC_PIDTBSDINFO` for parent and name, `PROC_PIDTASKINFO` for CPU time and resident memory) and `proc_name` for the full name.
  Without root, macOS hides other users' process details, so they show as 0.

CPU percent comes from two scans 200 ms apart.
`--group` walks each process up its parent chain to the command a shell started, stopping at session boundaries such as `systemd`, `launchd`, `sshd`, `tmux` and terminal emulators, and adds up each tree.
That is why a build with 40 compiler processes shows as one row.

## Footprint

spawnck is one binary (static on Linux) with no daemon and no background threads outside `serve`'s waits.
It stays under 5 MB of peak memory in every mode and answers `check` in about a millisecond; the test suite measures both on every CI run.

## Related resources

- [Configuration](configuration.md): the thresholds each signal is rated against.
- [Output and leases](output.md): what each field of an answer means.
- [Linux PSI documentation](https://docs.kernel.org/accounting/psi.html): how the kernel computes pressure.
- [cgroup v2 memory controller](https://docs.kernel.org/admin-guide/cgroup-v2.html#memory): `memory.max`, `memory.current` and `memory.stat`.
