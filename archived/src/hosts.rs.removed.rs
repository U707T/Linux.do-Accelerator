// Archived from src/hosts.rs (U707T/Linux.do-Accelerator).
// These items are gated on Linux/macOS/Unix/other platforms and never
// compile in the Windows-only build. Kept here for reference only.

// ===== removed (original line 17, target: expression_statement) =====
    #[cfg(target_os = "android")]
    {
        return apply_android_hosts(config, paths);
    }
// ===== removed (original line 43, target: expression_statement) =====
    #[cfg(target_os = "android")]
    {
        let _ = config;
        return Ok(true);
    }
// ===== removed (original line 59, target: expression_statement) =====
    #[cfg(target_os = "android")]
    {
        return remove_android_hosts(_paths);
    }
// ===== removed (original line 82, target: expression_statement) =====
    #[cfg(target_os = "android")]
    {
        return backup_android_hosts(paths);
    }
// ===== removed (original line 98, target: expression_statement) =====
    #[cfg(target_os = "android")]
    {
        return restore_android_hosts(paths);
    }
// ===== removed (original line 116, target: expression_statement) =====
    #[cfg(target_os = "android")]
    {
        let _ = paths;
        return Ok(());
    }
// ===== removed (original line 214, target: function_item) =====
#[cfg(target_os = "android")]
fn apply_android_hosts(_config: &AppConfig, paths: &AppPaths) -> Result<()> {
    let marker_path = android_hosts_marker_path(paths);
    if let Some(parent) = marker_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    fs::write(
        &marker_path,
        "android uses internal dns_hosts overrides; system hosts is not touched\n",
    )
    .with_context(|| format!("failed to write {}", marker_path.display()))?;
    Ok(())
}
// ===== removed (original line 229, target: function_item) =====
#[cfg(target_os = "android")]
fn remove_android_hosts(paths: &AppPaths) -> Result<()> {
    let marker_path = android_hosts_marker_path(paths);
    if marker_path.exists() {
        fs::remove_file(&marker_path)
            .with_context(|| format!("failed to remove {}", marker_path.display()))?;
    }
    Ok(())
}
// ===== removed (original line 239, target: function_item) =====
#[cfg(target_os = "android")]
fn backup_android_hosts(paths: &AppPaths) -> Result<()> {
    fs::write(
        &paths.hosts_backup_path,
        "android uses internal dns_hosts overrides; no system hosts backup is required\n",
    )
    .with_context(|| format!("failed to write {}", paths.hosts_backup_path.display()))?;
    fs::write(
        &paths.hosts_backup_meta_path,
        "{\"android\":true,\"mode\":\"dns_hosts_override\"}\n",
    )
    .with_context(|| format!("failed to write {}", paths.hosts_backup_meta_path.display()))?;
    Ok(())
}
// ===== removed (original line 254, target: function_item) =====
#[cfg(target_os = "android")]
fn restore_android_hosts(paths: &AppPaths) -> Result<()> {
    remove_android_hosts(paths)
}
// ===== removed (original line 259, target: function_item) =====
#[cfg(target_os = "android")]
fn android_hosts_marker_path(paths: &AppPaths) -> PathBuf {
    paths.runtime_dir.join("android-dns-hosts.txt")
}
// ===== removed (original line 312, target: function_item) =====
#[cfg(target_os = "android")]
fn hosts_path() -> PathBuf {
    if cfg!(target_os = "android") {
        PathBuf::from("/system/etc/hosts")
    } else {
        unreachable!()
    }
}
