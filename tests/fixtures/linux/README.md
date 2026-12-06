# Linux fixtures

Each directory mirrors the files spawnck reads under `/`.

- `host_psi`: an Ubuntu 26.04 host (kernel 7.0) with PSI and cgroup v2, captured from a user session.
- `container_limit`: an Alpine container on that host run with `--memory=512m --cpus=1.5`, captured after it read a 300M file, so most of `memory.current` is reclaimable `inactive_file`.
- `no_psi`: `host_psi` with the PSI files removed, as on a kernel built without PSI.
- `cgroup_v1`: `host_psi` memory and load with a cgroup v1 `/proc/self/cgroup` and no v2 hierarchy.
