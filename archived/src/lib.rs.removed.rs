// Archived from src/lib.rs (U707T/Linux.do-Accelerator).
// These items are gated on Linux/macOS/Unix/other platforms and never
// compile in the Windows-only build. Kept here for reference only.

// ===== removed (original line 7, target: mod_item) =====
#[cfg(unix)]
pub mod helper_ipc;
