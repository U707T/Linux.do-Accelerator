// Archived from src/autostart.rs (U707T/Linux.do-Accelerator).
// These items are gated on Linux/macOS/Unix/other platforms and never
// compile in the Windows-only build. Kept here for reference only.

// ===== removed (original line 2, target: use_declaration) =====
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::path::PathBuf;
// ===== removed (original line 9, target: const_item) =====
#[cfg(target_os = "macos")]
const AUTOSTART_LABEL: &str = "io.linuxdo.accelerator";
// ===== removed (original line 222, target: function_item) =====
#[cfg(target_os = "macos")]
fn platform_enable(exe: &Path, config_path: &Path) -> Result<()> {
    use std::fs;

    let plist_path = macos_plist_path()?;
    if let Some(parent) = plist_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }

    let exe = absolute_display_path(exe);
    let config = absolute_display_path(config_path);
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe}</string>
        <string>--config</string>
        <string>{config}</string>
        <string>{flag}</string>
        <string>gui</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>ProcessType</key>
    <string>Interactive</string>
</dict>
</plist>
"#,
        label = AUTOSTART_LABEL,
        exe = xml_escape(&exe),
        config = xml_escape(&config),
        flag = AUTOSTART_FLAG,
    );

    fs::write(&plist_path, plist)
        .with_context(|| format!("failed to write {}", plist_path.display()))?;

    let _ = std::process::Command::new("launchctl")
        .args(["unload", &plist_path.to_string_lossy()])
        .output();
    let _ = std::process::Command::new("launchctl")
        .args(["load", &plist_path.to_string_lossy()])
        .output();
    Ok(())
}
// ===== removed (original line 274, target: function_item) =====
#[cfg(target_os = "macos")]
fn platform_disable() -> Result<()> {
    use std::fs;

    let plist_path = macos_plist_path()?;
    if plist_path.exists() {
        let _ = std::process::Command::new("launchctl")
            .args(["unload", &plist_path.to_string_lossy()])
            .output();
        fs::remove_file(&plist_path)
            .with_context(|| format!("failed to remove {}", plist_path.display()))?;
    }
    Ok(())
}
// ===== removed (original line 289, target: function_item) =====
#[cfg(target_os = "macos")]
fn platform_is_enabled() -> Result<bool> {
    Ok(macos_plist_path()
        .map(|path| path.exists())
        .unwrap_or(false))
}
// ===== removed (original line 296, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_plist_path() -> Result<PathBuf> {
    let home = home_dir().context("failed to resolve user home directory")?;
    Ok(home
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{AUTOSTART_LABEL}.plist")))
}
// ===== removed (original line 305, target: function_item) =====
#[cfg(target_os = "macos")]
fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
// ===== removed (original line 317, target: const_item) =====
#[cfg(target_os = "macos")]
const HELPER_LABEL: &str = "io.linuxdo.accelerator.helper";
// ===== removed (original line 320, target: function_item) =====
#[cfg(target_os = "macos")]
fn helper_plist_path() -> std::path::PathBuf {
    std::path::PathBuf::from("/Library/LaunchDaemons").join(format!("{HELPER_LABEL}.plist"))
}
// ===== removed (original line 325, target: function_item) =====
/// Check whether the privileged helper LaunchDaemon plist is installed.
/// We only check plist existence — the service may not be loaded yet
/// (launchd loads it on next boot or when explicitly started).
#[cfg(target_os = "macos")]
pub fn is_privileged_helper_installed() -> bool {
    helper_plist_path().exists()
}
// ===== removed (original line 333, target: function_item) =====
/// Install the privileged helper LaunchDaemon.  Requires administrator privileges
/// (triggers a one-time password prompt via osascript).
#[cfg(target_os = "macos")]
pub fn install_privileged_helper(exe: &std::path::Path, config_path: &std::path::Path) -> Result<()> {
    use std::fs;

    let plist_path = helper_plist_path();
    let exe = absolute_display_path(exe);
    let config = absolute_display_path(config_path);

    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe}</string>
        <string>--config</string>
        <string>{config}</string>
        <string>privileged-helper</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>ProcessType</key>
    <string>Standard</string>
</dict>
</plist>
"#,
        label = HELPER_LABEL,
        exe = xml_escape(&exe),
        config = xml_escape(&config),
    );

    // Write the plist and load it via an elevated osascript call (one-time prompt).
    let script = format!(
        "do shell script \"mkdir -p /Library/LaunchDaemons && cat > {plist_path} <<'PLIST_EOF'\n{plist}\nPLIST_EOF\nlaunchctl unload -w {plist_path} 2>/dev/null; launchctl load -w {plist_path}\" with prompt \"Linux.do Accelerator 需要安装特权辅助进程以实现免密码加速。\" with administrator privileges",
        plist_path = plist_path.display(),
        plist = plist,
    );

    // We need to write the plist content through osascript because the target
    // directory is root-owned.  Use a temp file approach for reliability.
    let tmp = std::env::temp_dir().join(format!("{HELPER_LABEL}.plist"));
    fs::write(&tmp, &plist).context("failed to write temporary plist")?;

    let socket = crate::helper_ipc::socket_path();
    let install_script = format!(
        "do shell script \"cp '{tmp}' '{dest}' && rm -f '{sock}' && launchctl unload -w '{dest}' 2>/dev/null; launchctl load -w '{dest}'\" with prompt \"Linux.do Accelerator 需要安装特权辅助进程以实现免密码加速。\" with administrator privileges",
        tmp = tmp.display(),
        dest = plist_path.display(),
        sock = socket.display(),
    );

    crate::platform::run_command("osascript", &["-e", &install_script])
        .context("failed to install privileged helper (osascript)")?;

    // Clean up temp file.
    let _ = fs::remove_file(&tmp);

    // Give launchd a moment to start the helper.
    std::thread::sleep(std::time::Duration::from_millis(500));

    Ok(())
}
// ===== removed (original line 403, target: function_item) =====
/// Ensure the privileged helper is running.  If the plist is installed but the
/// service is not loaded (e.g. after a reboot), load it.  This requires root on
/// macOS, so we use osascript (which will prompt for a password the first time
/// after each reboot, but NOT on subsequent start/stop clicks within the same
/// session — launchd keeps the service alive via KeepAlive).
#[cfg(target_os = "macos")]
pub fn ensure_privileged_helper_running(_config_path: &std::path::Path) -> Result<()> {
    use std::process::Command;

    let plist_path = helper_plist_path();
    if !plist_path.exists() {
        return Ok(());
    }

    // Try loading without elevation first (may work if already loaded).
    let status = Command::new("launchctl")
        .args(["load", "-w", &plist_path.to_string_lossy()])
        .status();
    if let Ok(s) = status {
        if s.success() {
            return Ok(());
        }
    }

    // Need elevation — use osascript.
    let script = format!(
        "do shell script \"launchctl load -w '{plist}'\" with prompt \"Linux.do Accelerator 需要启动特权辅助进程。\" with administrator privileges",
        plist = plist_path.display(),
    );
    crate::platform::run_command("osascript", &["-e", &script])
        .context("failed to load privileged helper")?;

    std::thread::sleep(std::time::Duration::from_millis(500));
    Ok(())
}
// ===== removed (original line 439, target: function_item) =====
#[cfg(target_os = "linux")]
pub fn ensure_privileged_helper_running(_config_path: &std::path::Path) -> Result<()> {
    use std::process::Command;

    let status = Command::new("systemctl")
        .args(["is-active", "--quiet", HELPER_SERVICE_NAME])
        .status();
    if let Ok(s) = status {
        if s.success() {
            return Ok(());
        }
    }

    let status = Command::new("pkexec")
        .args(["systemctl", "start", HELPER_SERVICE_NAME])
        .status()
        .context("failed to execute pkexec")?;
    if !status.success() {
        bail!("pkexec rejected the request or systemctl failed");
    }
    std::thread::sleep(std::time::Duration::from_millis(500));
    Ok(())
}
// ===== removed (original line 468, target: function_item) =====
/// Uninstall the privileged helper LaunchDaemon.
#[cfg(target_os = "macos")]
pub fn uninstall_privileged_helper() -> Result<()> {
    let plist_path = helper_plist_path();
    if !plist_path.exists() {
        return Ok(());
    }

    let script = format!(
        "do shell script \"launchctl unload -w '{plist}' 2>/dev/null; rm -f '{plist}'\" with prompt \"Linux.do Accelerator 需要卸载特权辅助进程。\" with administrator privileges",
        plist = plist_path.display(),
    );

    crate::platform::run_command("osascript", &["-e", &script])
        .context("failed to uninstall privileged helper")?;
    Ok(())
}
// ===== removed (original line 490, target: const_item) =====
#[cfg(target_os = "linux")]
const HELPER_SERVICE_NAME: &str = "linuxdo-accelerator-helper";
// ===== removed (original line 493, target: function_item) =====
#[cfg(target_os = "linux")]
fn helper_service_path() -> Result<PathBuf> {
    // Use a system-level service so it runs as root without per-user setup.
    Ok(PathBuf::from("/etc/systemd/system")
        .join(format!("{HELPER_SERVICE_NAME}.service")))
}
// ===== removed (original line 500, target: function_item) =====
/// Check whether the privileged helper systemd service is installed and active.
#[cfg(target_os = "linux")]
pub fn is_privileged_helper_installed() -> bool {
    let Ok(path) = helper_service_path() else {
        return false;
    };
    if !path.exists() {
        return false;
    }
    std::process::Command::new("systemctl")
        .args(["is-active", "--quiet", HELPER_SERVICE_NAME])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}
// ===== removed (original line 516, target: function_item) =====
/// Install the privileged helper as a systemd service.  Requires root (pkexec).
#[cfg(target_os = "linux")]
pub fn install_privileged_helper(exe: &std::path::Path, config_path: &std::path::Path) -> Result<()> {
    use std::fs;

    let service_path = helper_service_path()?;
    let exe = exe.canonicalize().unwrap_or_else(|_| exe.to_path_buf());
    let config = config_path.canonicalize().unwrap_or_else(|_| config_path.to_path_buf());

    let unit = format!(
        r#"[Unit]
Description=Linux.do Accelerator Privileged Helper
After=network.target

[Service]
Type=simple
ExecStart={exe} --config {config} privileged-helper
Restart=on-failure
RestartSec=3

[Install]
WantedBy=multi-user.target
"#,
        exe = exe.display(),
        config = config.display(),
    );

    // Write the unit file via pkexec (one-time root prompt).
    let tmp = std::env::temp_dir().join(format!("{HELPER_SERVICE_NAME}.service"));
    fs::write(&tmp, &unit).context("failed to write temporary service file")?;

    let dest = service_path.display();
    let status = std::process::Command::new("pkexec")
        .args([
            "bash",
            "-c",
            &format!(
                "cp '{tmp}' '{dest}' && systemctl daemon-reload && systemctl enable --now '{name}'",
                tmp = tmp.display(),
                dest = dest,
                name = HELPER_SERVICE_NAME,
            ),
        ])
        .status()
        .context("failed to execute pkexec")?;

    let _ = fs::remove_file(&tmp);

    if !status.success() {
        bail!("pkexec rejected the request or systemctl failed");
    }

    // Give systemd a moment to start the helper.
    std::thread::sleep(std::time::Duration::from_millis(500));
    Ok(())
}
// ===== removed (original line 573, target: function_item) =====
/// Uninstall the privileged helper systemd service.
#[cfg(target_os = "linux")]
pub fn uninstall_privileged_helper() -> Result<()> {
    let Ok(path) = helper_service_path() else {
        return Ok(());
    };
    if !path.exists() {
        return Ok(());
    }

    let status = std::process::Command::new("pkexec")
        .args([
            "bash",
            "-c",
            &format!(
                "systemctl disable --now '{name}' 2>/dev/null; rm -f '{path}' && systemctl daemon-reload",
                name = HELPER_SERVICE_NAME,
                path = path.display(),
            ),
        ])
        .status()
        .context("failed to execute pkexec")?;

    if !status.success() {
        bail!("pkexec rejected the request or systemctl failed");
    }
    Ok(())
}
// ===== removed (original line 616, target: function_item) =====
#[cfg(target_os = "linux")]
fn platform_enable(exe: &Path, config_path: &Path) -> Result<()> {
    use std::fs;

    let desktop_path = linux_desktop_path()?;
    if let Some(parent) = desktop_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }

    let exec = format!(
        "{} --config {} {} gui",
        desktop_quote(&absolute_display_path(exe)),
        desktop_quote(&absolute_display_path(config_path)),
        AUTOSTART_FLAG,
    );

    let contents = format!(
        "[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\nIcon=linuxdo-accelerator\nTerminal=false\nStartupNotify=false\nX-GNOME-Autostart-enabled=true\n",
        name = AUTOSTART_DISPLAY_NAME,
        exec = exec,
    );

    fs::write(&desktop_path, contents)
        .with_context(|| format!("failed to write {}", desktop_path.display()))?;
    Ok(())
}
// ===== removed (original line 644, target: function_item) =====
#[cfg(target_os = "linux")]
fn platform_disable() -> Result<()> {
    use std::fs;

    let desktop_path = linux_desktop_path()?;
    if desktop_path.exists() {
        fs::remove_file(&desktop_path)
            .with_context(|| format!("failed to remove {}", desktop_path.display()))?;
    }
    Ok(())
}
// ===== removed (original line 656, target: function_item) =====
#[cfg(target_os = "linux")]
fn platform_is_enabled() -> Result<bool> {
    Ok(linux_desktop_path()
        .map(|path| path.exists())
        .unwrap_or(false))
}
// ===== removed (original line 663, target: function_item) =====
#[cfg(target_os = "linux")]
fn linux_desktop_path() -> Result<PathBuf> {
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|home| home.join(".config")))
        .context("failed to resolve user config directory")?;
    Ok(config_home
        .join("autostart")
        .join("linuxdo-accelerator.desktop"))
}
// ===== removed (original line 674, target: function_item) =====
#[cfg(target_os = "linux")]
fn desktop_quote(value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}
// ===== removed (original line 680, target: function_item) =====
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}
// ===== removed (original line 707, target: function_item) =====
#[cfg(not(target_os = "windows"))]
fn strip_extended_length_prefix(value: String) -> String {
    value
}
// ===== removed (original line 712, target: function_item) =====
#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn platform_enable(_exe: &Path, _config_path: &Path) -> Result<()> {
    bail!("autostart is not supported on this platform")
}
// ===== removed (original line 717, target: function_item) =====
#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn platform_disable() -> Result<()> {
    bail!("autostart is not supported on this platform")
}
// ===== removed (original line 722, target: function_item) =====
#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn platform_is_enabled() -> Result<bool> {
    Ok(false)
}
