mod common;

const SIZE_CAP: u64 = 1 << 20;

#[test]
#[cfg_attr(debug_assertions, ignore = "measure the release build")]
fn the_binary_stays_under_1_mib() {
    let size = std::fs::metadata(common::bin()).unwrap().len();
    eprintln!("binary size {size} bytes ({:.0} KiB)", size as f64 / 1024.0);
    assert!(
        size < SIZE_CAP,
        "the binary is {size} bytes; the README promises under 1 MB"
    );
}
