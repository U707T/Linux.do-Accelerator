// Archived from src/hosts_store.rs (U707T/Linux.do-Accelerator).
// These items are gated on Linux/macOS/Unix/other platforms and never
// compile in the Windows-only build. Kept here for reference only.

// ===== removed (original line 241, target: expression_statement) =====
    #[cfg(not(windows))]
    {
        source_path.to_string_lossy() == recorded_path
    }
// ===== removed (original line 364, target: expression_statement) =====
    #[cfg(not(windows))]
    {
        Ok(HostsFileAttributes {
            readonly: metadata.permissions().readonly(),
        })
    }
// ===== removed (original line 381, target: expression_statement) =====
    #[cfg(not(windows))]
    {
        let _ = attributes;
        let mut permissions = fs::metadata(path)
            .with_context(|| format!("failed to stat {}", path.display()))?
            .permissions();
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions)
            .with_context(|| format!("failed to clear readonly on {}", path.display()))
    }
// ===== removed (original line 402, target: expression_statement) =====
    #[cfg(not(windows))]
    {
        let mut permissions = fs::metadata(path)
            .with_context(|| format!("failed to stat {}", path.display()))?
            .permissions();
        permissions.set_readonly(attributes.readonly);
        fs::set_permissions(path, permissions)
            .with_context(|| format!("failed to set permissions on {}", path.display()))
    }
// ===== removed (original line 487, target: function_item) =====
#[cfg(not(windows))]
fn replace_file_atomically(temp_path: &Path, target_path: &Path) -> Result<()> {
    fs::rename(temp_path, target_path).with_context(|| {
        format!(
            "failed to replace {} with {}",
            target_path.display(),
            temp_path.display()
        )
    })
}
