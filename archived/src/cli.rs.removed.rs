// Archived from src/cli.rs (U707T/Linux.do-Accelerator).
// These items are gated on Linux/macOS/Unix/other platforms and never
// compile in the Windows-only build. Kept here for reference only.

// ===== removed (original line 72, target: expression_statement) =====
            #[cfg(target_os = "android")]
            {
                let _ = auto_start;
                anyhow::bail!("GUI is not supported on Android yet; use CLI subcommands");
            }
// ===== removed (original line 146, target: expression_statement) =====
            #[cfg(unix)]
            service::run_privileged_helper(cli.config)?;
// ===== removed (original line 157, target: expression_statement) =====
            #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
            {
                anyhow::bail!("tray-shell is not supported on this platform");
            }
