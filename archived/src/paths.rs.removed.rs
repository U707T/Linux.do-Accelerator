// Archived from src/paths.rs (U707T/Linux.do-Accelerator).
// These items are gated on Linux/macOS/Unix/other platforms and never
// compile in the Windows-only build. Kept here for reference only.

// ===== removed (original line 97, target: expression_statement) =====
    #[cfg(target_os = "android")]
    {
        let root = PathBuf::from("/data/local/tmp/linuxdo-accelerator");
        return Ok((root.join("config"), root.join("data")));
    }
// ===== removed (original line 103, target: expression_statement) =====
    #[cfg(target_os = "linux")]
    {
        if let Some(home) = effective_linux_home_dir() {
            return Ok((
                home.join(".config").join("linuxdo-accelerator"),
                home.join(".local")
                    .join("share")
                    .join("linuxdo-accelerator"),
            ));
        }
    }
// ===== removed (original line 123, target: function_item) =====
#[cfg(target_os = "linux")]
fn effective_linux_home_dir() -> Option<PathBuf> {
    let uid = std::env::var("PKEXEC_UID")
        .ok()
        .or_else(|| std::env::var("SUDO_UID").ok())
        .and_then(|value| value.parse::<u32>().ok());

    if let Some(uid) = uid
        && let Some(home) = home_dir_from_uid(uid)
    {
        return Some(home);
    }

    std::env::var_os("HOME").map(PathBuf::from)
}
// ===== removed (original line 139, target: function_item) =====
#[cfg(target_os = "linux")]
fn home_dir_from_uid(uid: u32) -> Option<PathBuf> {
    unsafe {
        let passwd = libc::getpwuid(uid);
        if passwd.is_null() {
            return None;
        }
        let home = std::ffi::CStr::from_ptr((*passwd).pw_dir);
        Some(PathBuf::from(home.to_string_lossy().into_owned()))
    }
}
