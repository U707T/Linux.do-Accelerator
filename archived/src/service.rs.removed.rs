// Archived from src/service.rs (U707T/Linux.do-Accelerator).
// These items are gated on Linux/macOS/Unix/other platforms and never
// compile in the Windows-only build. Kept here for reference only.

// ===== removed (original line 3, target: use_declaration) =====
#[cfg(target_family = "unix")]
use std::process::Command;
// ===== removed (original line 29, target: use_declaration) =====
#[cfg(unix)]
use crate::helper_ipc::HelperResponse;
// ===== removed (original line 153, target: let_declaration) =====
        #[cfg(target_os = "macos")]
        let _ = bundle;
// ===== removed (original line 264, target: function_item) =====
/// Run the privileged helper daemon that listens on a Unix domain socket.
/// This runs as root (via LaunchDaemon) and handles start/stop/status commands
/// from the GUI without requiring a password each time.
///
/// The helper also directly runs the proxy — no separate daemon process is
/// spawned, which avoids zombie-process issues entirely.
#[cfg(unix)]
pub fn run_privileged_helper(config_path: Option<PathBuf>) -> Result<()> {
    use crate::helper_ipc::{self, HelperRequest};

    let paths = resolve_paths(config_path.clone())?;
    log_info(
        &paths,
        "privileged-helper",
        "特权辅助守护进程启动，开始监听 socket",
    );

    // After a reboot the previous session's state files survive. This helper
    // has not started any proxy yet, so a leftover "running" state is always
    // stale; reconcile it before the GUI reads it, otherwise the GUI's
    // autostart sees a phantom running state and never starts acceleration.
    if let Err(error) = state::refresh(&paths) {
        log_error(
            &paths,
            "privileged-helper",
            &format!("清理残留服务状态失败: {error:#}"),
        );
    }

    // Shared state: holds the running proxy's shutdown channel and join handle.
    let proxy_state: Arc<Mutex<Option<ProxyHandle>>> = Arc::new(Mutex::new(None));
    let socket = helper_ipc::socket_path();

    let ps = proxy_state.clone();
    helper_ipc::run_server(&socket, move |request| match request {
        HelperRequest::Start { config_path } => handle_helper_start(config_path, &ps),
        HelperRequest::Stop { config_path } => handle_helper_stop(config_path, &ps),
        HelperRequest::Status { config_path } => handle_helper_status(config_path, &ps),
    })?;

    // Cleanup socket on exit (unreachable in practice since run_server loops forever).
    let _ = std::fs::remove_file(&socket);
    Ok(())
}
// ===== removed (original line 309, target: struct_item) =====
/// Handle for a running proxy instance.
#[cfg(unix)]
struct ProxyHandle {
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    join: std::thread::JoinHandle<()>,
}
// ===== removed (original line 316, target: function_item) =====
#[cfg(unix)]
fn handle_helper_start(
    config_path: &std::path::Path,
    proxy_state: &Arc<Mutex<Option<ProxyHandle>>>,
) -> HelperResponse {
    let config_path = config_path.to_path_buf();

    // If proxy is already running, stop it first.
    {
        let mut state = proxy_state.lock().unwrap();
        if let Some(handle) = state.take() {
            let _ = handle.shutdown_tx.send(true);
            let _ = handle.join.join();
        }
    }

    let result = (|| -> Result<()> {
        eprintln!("handle_helper_start: config={}", config_path.display());
        let paths = resolve_paths(Some(config_path.clone()))?;
        eprintln!("handle_helper_start: paths resolved");
        let _ = AppConfig::migrate_config_if_needed(&paths.config_path)?;
        let config = AppConfig::load_or_create(&paths.config_path)?;
        eprintln!("handle_helper_start: config loaded");

        ensure_loopback_alias(&config).context("ensure_loopback_alias failed")?;
        eprintln!("handle_helper_start: loopback ok");

        let bundle = ensure_bundle(&config, &paths.cert_dir).context("ensure_bundle failed")?;
        eprintln!("handle_helper_start: bundle ok");

        apply_hosts(&config, &paths).context("apply_hosts failed")?;
        eprintln!("handle_helper_start: hosts ok");
        let _ = flush_dns_cache();

        let pid = std::process::id();
        state::write_pid(&paths, pid)?;
        state::mark_running(&paths, pid)?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let ps = proxy_state.clone();
        let cfg = config.clone();
        let p = paths.clone();

        let join = std::thread::spawn(move || {
            let rt = tokio::runtime::Runtime::new().expect("failed to create tokio runtime");
            rt.block_on(async move {
                let result = run_proxy(cfg, p.clone(), bundle, shutdown_rx).await;
                let _ = state::clear_pid_if_matches(&p, pid);
                match &result {
                    Ok(_) => {
                        let _ = state::mark_stopped(&p, "加速服务已退出");
                    }
                    Err(error) => {
                        let _ = state::mark_error(&p, &error.to_string());
                    }
                }
            });
            // Remove handle from shared state when proxy exits.
            let mut s = ps.lock().unwrap();
            *s = None;
        });

        *proxy_state.lock().unwrap() = Some(ProxyHandle {
            shutdown_tx,
            join,
        });

        Ok(())
    })();

    match result {
        Ok(()) => HelperResponse {
            success: true,
            message: "加速服务已启动".to_string(),
            status: None,
        },
        Err(e) => HelperResponse {
            success: false,
            message: format!("{e:#}"),
            status: None,
        },
    }
}
// ===== removed (original line 400, target: function_item) =====
#[cfg(unix)]
fn handle_helper_stop(
    config_path: &std::path::Path,
    proxy_state: &Arc<Mutex<Option<ProxyHandle>>>,
) -> HelperResponse {

    let config_path = config_path.to_path_buf();

    let result = (|| -> Result<()> {
        let paths = resolve_paths(Some(config_path.clone()))?;
        let config = AppConfig::load_or_create(&paths.config_path)?;

        // Signal proxy to shut down.
        let handle = {
            let mut state = proxy_state.lock().unwrap();
            state.take()
        };

        if let Some(handle) = handle {
            let _ = handle.shutdown_tx.send(true);
            // Wait for proxy thread to finish (with timeout).
            let start = std::time::Instant::now();
            while !handle.join.is_finished() {
                if start.elapsed() > std::time::Duration::from_secs(10) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }

        // Clean up hosts, loopback, etc.
        let _ = restore_hosts_after_stop(&paths);
        let _ = remove_loopback_alias(&config);
        let _ = state::clear_pid(&paths);
        let _ = flush_dns_cache();
        let _ = state::mark_stopped(&paths, "已停止");

        Ok(())
    })();

    match result {
        Ok(()) => HelperResponse {
            success: true,
            message: "加速服务已停止".to_string(),
            status: None,
        },
        Err(e) => HelperResponse {
            success: false,
            message: format!("{e:#}"),
            status: None,
        },
    }
}
// ===== removed (original line 454, target: function_item) =====
#[cfg(unix)]
fn handle_helper_status(
    config_path: &std::path::Path,
    proxy_state: &Arc<Mutex<Option<ProxyHandle>>>,
) -> HelperResponse {

    match status(Some(config_path.to_path_buf())) {
        Ok(s) => HelperResponse {
            success: true,
            message: "ok".to_string(),
            status: Some(s),
        },
        Err(e) => HelperResponse {
            success: false,
            message: format!("{e:#}"),
            status: None,
        },
    }
}
// ===== removed (original line 671, target: expression_statement) =====
    #[cfg(target_family = "unix")]
    {
        let output = Command::new("ps")
            .args(["ax", "-o", "pid=,command="])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }

        let config_marker = paths.config_path.to_string_lossy();
        let binary_marker = cli_binary_name();
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }

            let mut parts = trimmed.splitn(2, char::is_whitespace);
            let pid = parts.next()?.trim().parse::<u32>().ok()?;
            let command = parts.next().unwrap_or("").trim();
            if command.contains(binary_marker)
                && command.contains(" daemon")
                && command.contains(config_marker.as_ref())
                && is_process_running(pid)
            {
                return Some(pid);
            }
        }
    }
