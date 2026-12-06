use spawnck::signals::gpu::parse_csv;
use spawnck::signals::linux::{cgroup_v2_path, field_value, psi_avg10, Linux};
use spawnck::signals::Signals;

fn fixture(name: &str) -> Linux {
    Linux::at(format!(
        "{}/tests/fixtures/linux/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
}

const KB: u64 = 1024;
const HOST_TOTAL: u64 = 23_922_480 * KB;
const HOST_AVAIL: u64 = 21_524_908 * KB;

#[test]
fn host_with_psi_and_unlimited_cgroups() {
    let s = fixture("host_psi").read();
    assert_eq!(s.mem_total, Some(HOST_TOTAL));
    assert_eq!(s.mem_avail, Some(HOST_AVAIL));
    assert_eq!(s.mem_limit, None);
    assert_eq!(s.swap_total, Some(63_999_996 * KB));
    assert_eq!(s.swap_used, Some(516 * KB));
    assert_eq!(s.psi_mem_some, Some(0.0));
    assert_eq!(s.psi_cpu_some, Some(0.0));
    assert_eq!(s.psi_io_some, Some(0.0));
    assert_eq!(s.load1, Some(0.01));
    assert!(s.cores.is_some());
}

#[test]
fn container_memory_max_caps_total_and_available() {
    let s = fixture("container_limit").read();
    let max = 536_870_912;
    let current = 326_414_336;
    let inactive_file = 314_593_280;
    assert_eq!(s.mem_limit, Some(max));
    assert_eq!(s.mem_total, Some(max));
    assert_eq!(s.mem_avail, Some(max - (current - inactive_file)));
    assert_eq!(s.psi_mem_some, Some(0.0));
}

#[test]
fn missing_psi_is_unavailable_not_an_error() {
    let s = fixture("no_psi").read();
    assert_eq!(s.mem_avail, Some(HOST_AVAIL));
    assert_eq!(s.psi_mem_some, None);
    assert_eq!(s.psi_cpu_some, None);
    assert_eq!(s.psi_io_some, None);
}

#[test]
fn cgroup_v1_is_ignored() {
    let s = fixture("cgroup_v1").read();
    assert_eq!(s.mem_total, Some(HOST_TOTAL));
    assert_eq!(s.mem_limit, None);
    assert_eq!(s.psi_mem_some, None);
}

#[test]
fn empty_root_gives_an_empty_snapshot() {
    let s = fixture("does_not_exist").read();
    assert_eq!(s.mem_total, None);
    assert_eq!(s.mem_avail, None);
    assert_eq!(s.load1, None);
}

#[test]
fn psi_parses_nonzero_averages() {
    let psi = b"some avg10=12.34 avg60=3.00 avg300=1.00 total=99\nfull avg10=5.50 avg60=0.00 avg300=0.00 total=7\n";
    assert_eq!(psi_avg10(psi, b"some"), Some(12.34));
    assert_eq!(psi_avg10(psi, b"full"), Some(5.5));
    assert_eq!(psi_avg10(b"", b"some"), None);
}

#[test]
fn meminfo_and_cgroup_lines() {
    let m = b"MemTotal:       1000 kB\nMemAvailable:    250 kB\n";
    assert_eq!(field_value(m, b"MemAvailable:"), Some(250));
    assert_eq!(field_value(m, b"SwapTotal:"), None);
    assert_eq!(cgroup_v2_path(b"0::/a/b\n"), Some(&b"/a/b"[..]));
    assert_eq!(cgroup_v2_path(b"11:memory:/a\n"), None);
}

#[test]
fn nvidia_smi_output_picks_the_roomiest_gpu() {
    assert_eq!(
        parse_csv(b"1000, 8000\n7000, 24000\n"),
        Some((7000 << 20, 24000 << 20))
    );
    assert_eq!(parse_csv(b""), None);
    assert_eq!(parse_csv(b"Failed to initialize NVML\n"), None);
    assert_eq!(
        parse_csv(b"[N/A], [N/A]\n1024, 24576\n"),
        Some((1024 << 20, 24576 << 20))
    );
}
