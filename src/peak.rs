pub const PEAK_FILE_ENV: &str = "SPAWNCK_PEAK_FILE";

#[cfg(target_os = "linux")]
pub fn report() {
    let Some(path) = std::env::var_os(PEAK_FILE_ENV) else {
        return;
    };
    let mut buf = [0u8; crate::signals::linux::BUF];
    let status =
        crate::signals::linux::read_into(std::path::Path::new("/proc/self/status"), &mut buf);
    if let Some(kb) = status.and_then(|s| crate::signals::linux::field_value(s, b"VmHWM:")) {
        let _ = std::fs::write(path, (kb * 1024).to_string());
    }
}

#[cfg(not(target_os = "linux"))]
pub fn report() {}
