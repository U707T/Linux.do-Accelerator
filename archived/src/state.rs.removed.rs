// Archived from src/state.rs (U707T/Linux.do-Accelerator).
// These items are gated on Linux/macOS/Unix/other platforms and never
// compile in the Windows-only build. Kept here for reference only.

// ===== removed (original line 295, target: function_item) =====
#[cfg(not(target_os = "windows"))]
fn move_file_replace(src: &Path, dst: &Path) -> Result<()> {
    fs::rename(src, dst).context("rename failed")
}
