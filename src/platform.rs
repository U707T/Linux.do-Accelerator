use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, anyhow, bail};

use crate::config::AppConfig;

use windows_sys::Win32::Foundation::{
    CloseHandle, FILETIME, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE, STILL_ACTIVE,
    WAIT_FAILED,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows_sys::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    SetStdHandle,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, LoadImageW, PostMessageW, SW_HIDE,
    SW_NORMAL, SW_RESTORE, SW_SHOW, SendMessageW, SetForegroundWindow, ShowWindow, WM_CLOSE,
    WM_SETICON,
};

const LINUX_CA_FILE_NAME: &str = "linuxdo-accelerator-root-ca.crt";
const DEFAULT_CA_COMMON_NAME: &str = "Linux.do Accelerator Root CA";
const INSTALLED_CA_MARKER_FILE: &str = "linuxdo-accelerator-installed-ca.txt";

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
enum MacosCaState {
    Missing,
    Matching,
    Mismatched,
}

pub fn ensure_elevated(config: &AppConfig, for_setup: bool) -> Result<()> {
    let needs_privilege = for_setup || config.http_port < 1024 || config.https_port < 1024;
    if needs_privilege && !is_elevated() {
        bail!("this command requires administrator/root privileges");
    }
    Ok(())
}

pub fn is_elevated() -> bool {
    if cfg!(target_os = "windows") {
        let mut command = Command::new("fltmc");
        configure_hidden_windows_command(&mut command);
        return command
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false);
    }

    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim() == "0")
        .unwrap_or(false)
}

pub fn run_elevated(executable: &Path, args: &[String]) -> Result<()> {
    match std::env::consts::OS {
        "windows" => run_windows_elevated(executable, args),
        "macos" => run_macos_elevated(executable, args),
        "android" => run_android_elevated(executable, args),
        _ => run_linux_elevated(executable, args),
    }
}

pub fn flush_dns_cache() -> Result<()> {
    match std::env::consts::OS {
        "windows" => run_command("ipconfig", &["/flushdns"]),
        "macos" => {
            let _ = run_command("dscacheutil", &["-flushcache"]);
            let _ = run_command("killall", &["-HUP", "mDNSResponder"]);
            Ok(())
        }
        "linux" => {
            if run_command("resolvectl", &["flush-caches"]).is_ok() {
                return Ok(());
            }
            if run_command("systemd-resolve", &["--flush-caches"]).is_ok() {
                return Ok(());
            }
            if run_command("service", &["nscd", "restart"]).is_ok() {
                return Ok(());
            }
            if run_command("rc-service", &["nscd", "restart"]).is_ok() {
                return Ok(());
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

pub fn prepare_windows_cli_stdio(args: &[OsString]) {
    if args.len() <= 1 {
        return;
    }

    let attached = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    if attached == 0 {
        return;
    }

    let input = open_windows_console_device("CONIN$", FILE_GENERIC_READ | FILE_GENERIC_WRITE);
    if input != INVALID_HANDLE_VALUE {
        unsafe {
            let _ = SetStdHandle(STD_INPUT_HANDLE, input);
        }
    }

    let output = open_windows_console_device("CONOUT$", FILE_GENERIC_READ | FILE_GENERIC_WRITE);
    if output != INVALID_HANDLE_VALUE {
        unsafe {
            let _ = SetStdHandle(STD_OUTPUT_HANDLE, output);
            let _ = SetStdHandle(STD_ERROR_HANDLE, output);
        }
    }
}


/// 启动失败时的原生错误框。
///
/// Windows 下 GUI 可执行文件是 `windows_subsystem = "windows"`，stderr 没有任何
/// 可见去处；首跑失败时用户只能看到"双击没反应"（上游 #18 / #20 / #8）。
/// 这里用系统 MessageBox 把失败原因直接展示给用户。
pub fn show_fatal_error_dialog(message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

    let caption = wide_null("Linux.do Accelerator");
    let text = wide_null(message);
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}


/// 绑定本地端口失败时，尝试说明是哪个进程占着这个端口（Windows）。
///
/// 上游 #10 只看到 `failed to bind HTTP listener on 127.211.73.84:80`，
/// 不知道被谁占用。这里用 `netstat -ano` 找监听该端口的 PID，再映射到进程名。
pub fn describe_tcp_port_owner(port: u16) -> Option<String> {
    let output = Command::new("netstat")
        .args(["-ano", "-p", "tcp"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }

    let suffix = format!(":{port}");
    let mut owners: Vec<String> = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let columns: Vec<&str> = line.split_whitespace().collect();
        if columns.len() < 5 || !columns[0].eq_ignore_ascii_case("TCP") {
            continue;
        }
        // 第一列协议，第二列本地地址，最后一列 PID；中间状态列可能随系统语言变化，
        // 所以只认端口和 PID，不依赖状态文本。
        if !columns[1].ends_with(&suffix) {
            continue;
        }
        let Some(pid) = columns.last().and_then(|value| value.parse::<u32>().ok()) else {
            continue;
        };
        if pid == 0 || pid == std::process::id() {
            continue;
        }
        let name =
            windows_process_name_for_pid(pid).unwrap_or_else(|| "未知进程".to_string());
        let entry = format!("{name}（PID {pid}）");
        if !owners.contains(&entry) {
            owners.push(entry);
        }
    }

    if owners.is_empty() {
        None
    } else {
        Some(format!("端口 {port} 被 {} 占用", owners.join("、")))
    }
}


fn windows_process_name_for_pid(pid: u32) -> Option<String> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return None;
    }
    let snapshot = HandleGuard(snapshot);

    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    let mut ok = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    while ok != 0 {
        if entry.th32ProcessID == pid {
            return Some(windows_process_name(&entry));
        }
        ok = unsafe { Process32NextW(snapshot.0, &mut entry) };
    }
    None
}

fn open_windows_console_device(name: &str, access: u32) -> HANDLE {
    let wide = wide_null(name);
    unsafe {
        CreateFileW(
            wide.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    }
}

pub fn spawn_detached(executable: &Path, args: &[String]) -> Result<u32> {

    {
        let mut command = Command::new(executable);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());


        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
        }

        let child = command
            .spawn()
            .with_context(|| format!("failed to spawn detached {}", executable.display()))?;
        let initial_pid = child.id();

        {
            let executable_name = executable
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| anyhow!("invalid executable name {}", executable.display()))?;
            if let Some(resolved_pid) = find_spawned_windows_child(initial_pid, executable_name)? {
                return Ok(resolved_pid);
            }
        }

        Ok(initial_pid)
    }
}

pub fn terminate_process(pid: u32) -> Result<()> {
    if cfg!(target_os = "windows") {
        run_command("taskkill", &["/PID", &pid.to_string(), "/T", "/F"])?;
        return Ok(());
    }

    run_command("kill", &["-TERM", &pid.to_string()])?;
    Ok(())
}

pub fn terminate_process_force(pid: u32) -> Result<()> {
    if cfg!(target_os = "windows") {
        run_command("taskkill", &["/PID", &pid.to_string(), "/T", "/F"])?;
        return Ok(());
    }

    run_command("kill", &["-KILL", &pid.to_string()])?;
    Ok(())
}

pub fn is_process_running(pid: u32) -> bool {
    if cfg!(target_os = "windows") {
        {
            return is_windows_process_running(pid);
        }
    }

    let kill_probe = Command::new("kill").args(["-0", &pid.to_string()]).output();

    let exists = match kill_probe {
        Ok(output) if output.status.success() => true,
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("Operation not permitted") {
                // Can't signal the process but it exists.
                true
            } else {
                Command::new("ps")
                    .args(["-p", &pid.to_string(), "-o", "pid="])
                    .output()
                    .ok()
                    .map(|ps| {
                        ps.status.success()
                            && !String::from_utf8_lossy(&ps.stdout).trim().is_empty()
                    })
                    .unwrap_or(false)
            }
        }
        Err(_) => false,
    };
    if !exists {
        return false;
    }

    // Process exists — but check if it's a zombie (already dead, just
    // waiting for the parent to reap it).  Treat zombies as "not running"
    // so that stop/cleanup can proceed without waiting for a kill timeout.
    if is_unix_zombie(pid) {
        return false;
    }

    unix_process_is_ours(pid)
}

/// 当前进程是否就是 PID 对应的原始进程。
///
/// Windows 会在进程退出后很快复用 PID。只要 PID 文件里记录了进程创建时间，
/// 停止/清理前就必须同时核对创建时间，避免误杀复用了该 PID 的无关进程。
pub fn process_start_time(pid: u32) -> Option<u64> {
    if cfg!(target_os = "windows") {
        if !is_process_running(pid) {
            return None;
        }
        return windows_process_start_time(pid);
    }
    None
}

/// PID 对应的可执行文件完整路径（仅 Windows 实现）。
pub fn process_image_path(pid: u32) -> Option<String> {
    if cfg!(target_os = "windows") {
        return windows_process_image_path(pid);
    }
    None
}

/// 兼容旧版只写数字 PID 的文件：只能按可执行文件名判断是否为本程序。
pub fn is_accelerator_process(pid: u32) -> bool {
    if !is_process_running(pid) {
        return false;
    }
    process_image_path(pid)
        .and_then(|path| {
            Path::new(&path)
                .file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.to_ascii_lowercase())
        })
        .is_some_and(|name| name.contains("linuxdo-accelerator"))
}

fn windows_process_start_time(pid: u32) -> Option<u64> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let handle = HandleGuard(handle);

    let mut creation = unsafe { std::mem::zeroed::<FILETIME>() };
    let mut exit = unsafe { std::mem::zeroed::<FILETIME>() };
    let mut kernel = unsafe { std::mem::zeroed::<FILETIME>() };
    let mut user = unsafe { std::mem::zeroed::<FILETIME>() };
    let ok = unsafe {
        GetProcessTimes(
            handle.0,
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return None;
    }

    Some(
        ((creation.dwHighDateTime as u64) << 32)
            | creation.dwLowDateTime as u64,
    )
}

fn windows_process_image_path(pid: u32) -> Option<String> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let handle = HandleGuard(handle);

    let mut buffer = vec![0u16; 32 * 1024];
    let mut length = buffer.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(handle.0, 0, buffer.as_mut_ptr(), &mut length)
    };
    if ok == 0 || length == 0 {
        return None;
    }

    Some(String::from_utf16_lossy(&buffer[..length as usize]))
}


/// Windows 下 `is_process_running` 在 Windows 分支里已经提前返回，这里只是让
/// 编译器在非 Unix 目标上也能找到该函数（上游 main 的 Windows 构建曾因此报
/// E0425，导致 `cargo test --lib` 和 `cargo build` 都过不去）。
fn unix_process_is_ours(_pid: u32) -> bool {
    false
}


fn is_unix_zombie(_pid: u32) -> bool {
    false
}

pub fn ensure_loopback_alias(_config: &AppConfig) -> Result<()> {

    Ok(())
}

pub fn remove_loopback_alias(_config: &AppConfig) -> Result<()> {

    Ok(())
}

fn is_windows_process_running(pid: u32) -> bool {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return false;
    }
    let handle = HandleGuard(handle);

    let mut exit_code = 0u32;
    let ok = unsafe { GetExitCodeProcess(handle.0, &mut exit_code) };
    ok != 0 && exit_code == STILL_ACTIVE as u32
}

pub fn install_ca(ca_cert_path: &Path, common_name: &str) -> Result<()> {
    let cert_dir = ca_cert_path
        .parent()
        .ok_or_else(|| anyhow!("invalid root certificate path {}", ca_cert_path.display()))?;

    if !cfg!(target_os = "macos") {
        uninstall_ca(common_name, cert_dir)
            .context("failed to remove the previous root certificate before installing a new one")?;
    }

    match std::env::consts::OS {
        "windows" => {
            let path = powershell_quote(&ca_cert_path.to_string_lossy());
            let script = format!(
                "$ErrorActionPreference = 'Stop'; Import-Certificate -FilePath {path} \
                 -CertStoreLocation Cert:\\LocalMachine\\Root | Out-Null"
            );
            run_command(
                "powershell",
                &[
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    &script,
                ],
            )?;
        }
        "macos" => {
            match macos_ca_state(ca_cert_path, common_name)? {
                MacosCaState::Matching => {
                    write_installed_ca_marker(cert_dir, common_name)?;
                    println!("root certificate already installed: {common_name}");
                    return Ok(());
                }
                MacosCaState::Missing => {}
                MacosCaState::Mismatched => {
                    uninstall_ca(common_name, cert_dir)?;
                }
            }
            let keychain = macos_install_keychain_path();
            let keychain = keychain.to_string_lossy().into_owned();
            let cert = ca_cert_path.to_string_lossy().into_owned();
            let args = if keychain == "/Library/Keychains/System.keychain" {
                vec![
                    "add-trusted-cert",
                    "-d",
                    "-r",
                    "trustRoot",
                    "-k",
                    &keychain,
                    &cert,
                ]
            } else {
                vec![
                    "add-trusted-cert",
                    "-r",
                    "trustRoot",
                    "-k",
                    &keychain,
                    &cert,
                ]
            };
            run_command("security", &args)?;
        }
        "android" => {
            android_install_ca(ca_cert_path, common_name)?;
        }
        _ => {
            let dest = linux_trust_store_path()
                .ok_or_else(|| anyhow!("unsupported Linux trust store layout"))?;
            fs::create_dir_all(
                dest.parent()
                    .ok_or_else(|| anyhow!("invalid Linux trust store path"))?,
            )
            .with_context(|| format!("failed to create {}", dest.display()))?;
            fs::copy(ca_cert_path, &dest)
                .with_context(|| format!("failed to copy CA to {}", dest.display()))?;

            if dest.starts_with("/usr/local/share/ca-certificates") {
                run_command("update-ca-certificates", &[])?;
            } else {
                run_command("update-ca-trust", &["extract"])?;
            }

        }
    }

    write_installed_ca_marker(cert_dir, common_name)?;
    println!("installed root certificate: {common_name}");
    Ok(())
}




pub fn uninstall_ca(common_name: &str, cert_dir: &Path) -> Result<()> {
    let common_names = installed_ca_common_names(common_name, cert_dir);
    match std::env::consts::OS {
        "windows" => {
            remove_windows_ca(&common_names)?;
        }
        "macos" => {
            for common_name in &common_names {
                let _ = run_command(
                    "security",
                    &[
                        "delete-certificate",
                        "-c",
                        common_name,
                        "/Library/Keychains/System.keychain",
                    ],
                );
                if let Some(login_keychain) = macos_login_keychain_path() {
                    let login_keychain = login_keychain.to_string_lossy().into_owned();
                    let _ = run_command(
                        "security",
                        &["delete-certificate", "-c", common_name, &login_keychain],
                    );
                }
            }
        }
        "android" => {
            android_uninstall_ca(common_name)?;
        }
        _ => {
            if let Some(path) = linux_trust_store_path() {
                if path.exists() {
                    fs::remove_file(&path)
                        .with_context(|| format!("failed to remove {}", path.display()))?;
                }

                if path.starts_with("/usr/local/share/ca-certificates") {
                    run_command("update-ca-certificates", &[])?;
                } else {
                    run_command("update-ca-trust", &["extract"])?;
                }
            }

        }
    }

    clear_installed_ca_marker(cert_dir)?;
    Ok(())
}

fn remove_windows_ca(common_names: &[String]) -> Result<()> {
    let subjects = common_names
        .iter()
        .map(|common_name| powershell_quote(&format!("CN={common_name}")))
        .collect::<Vec<_>>()
        .join(", ");
    let script = format!(
        "$ErrorActionPreference = 'Stop'; \
         $subjects = @({subjects}); \
         $store = 'Cert:\\LocalMachine\\Root'; \
         $found = @(Get-ChildItem -Path $store | Where-Object {{ $subjects -contains $_.Subject }}); \
         if ($found.Count -gt 0) {{ $found | Remove-Item -Force -ErrorAction Stop }}; \
         $remaining = @(Get-ChildItem -Path $store | Where-Object {{ $subjects -contains $_.Subject }}); \
         if ($remaining.Count -gt 0) {{ throw 'failed to remove one or more Linux.do Accelerator root certificates' }}"
    );
    run_command(
        "powershell",
        &["-NoProfile", "-NonInteractive", "-Command", &script],
    )
}

fn installed_ca_common_names(common_name: &str, cert_dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    if let Some(previous) = read_installed_ca_marker(cert_dir) {
        names.push(previous);
    }
    names.push(common_name.to_string());
    if !common_name.eq_ignore_ascii_case(DEFAULT_CA_COMMON_NAME) {
        names.push(DEFAULT_CA_COMMON_NAME.to_string());
    }

    let mut deduplicated: Vec<String> = Vec::new();
    for name in names {
        if name.trim().is_empty() {
            continue;
        }
        if !deduplicated
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&name))
        {
            deduplicated.push(name);
        }
    }
    deduplicated
}

fn installed_ca_marker_path(cert_dir: &Path) -> PathBuf {
    cert_dir.join(INSTALLED_CA_MARKER_FILE)
}

fn read_installed_ca_marker(cert_dir: &Path) -> Option<String> {
    fs::read_to_string(installed_ca_marker_path(cert_dir))
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn write_installed_ca_marker(cert_dir: &Path, common_name: &str) -> Result<()> {
    let path = installed_ca_marker_path(cert_dir);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    fs::write(&path, common_name)
        .with_context(|| format!("failed to write {}", path.display()))?;
    sync_user_ownership(&path)?;
    Ok(())
}

fn clear_installed_ca_marker(cert_dir: &Path) -> Result<()> {
    let path = installed_ca_marker_path(cert_dir);
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("failed to remove {}", path.display())),
    }
}


fn macos_ca_state(_ca_cert_path: &Path, _common_name: &str) -> Result<MacosCaState> {
    Ok(MacosCaState::Missing)
}


fn macos_login_keychain_path() -> Option<PathBuf> {
    None
}


fn macos_install_keychain_path() -> PathBuf {
    PathBuf::new()
}





pub fn sync_user_ownership(_path: &Path) -> Result<()> {

    Ok(())
}



pub fn update_windows_shortcuts_for_exe(executable: &Path) -> Result<()> {
    let script = format!(
        r#"
$exe = '{exe}'
$roots = @(
  [Environment]::GetFolderPath('Desktop'),
  [Environment]::GetFolderPath('CommonDesktopDirectory'),
  [Environment]::GetFolderPath('Programs'),
  [Environment]::GetFolderPath('CommonPrograms')
) | Where-Object {{ $_ -and (Test-Path $_) }} | Select-Object -Unique
$shell = New-Object -ComObject WScript.Shell
foreach ($root in $roots) {{
  Get-ChildItem -Path $root -Filter '*.lnk' -Recurse -ErrorAction SilentlyContinue | ForEach-Object {{
    try {{
      $shortcut = $shell.CreateShortcut($_.FullName)
      if ($shortcut.TargetPath -and $shortcut.TargetPath.ToLowerInvariant() -eq $exe.ToLowerInvariant()) {{
        $shortcut.IconLocation = "$exe,0"
        $shortcut.Save()
      }}
    }} catch {{}}
  }}
}}
if (Get-Command ie4uinit.exe -ErrorAction SilentlyContinue) {{
  Start-Process ie4uinit.exe -ArgumentList '-show' -WindowStyle Hidden -Wait -ErrorAction SilentlyContinue
}}
"#,
        exe = powershell_literal(executable),
    );

    run_powershell_file(&script)
}

pub fn hide_app_window(hwnd: isize) -> Result<()> {
    let hwnd = hwnd as HWND;
    let shown = unsafe { ShowWindow(hwnd, SW_HIDE) };
    let _ = shown;
    Ok(())
}

pub fn restore_app_window(hwnd: isize) -> Result<()> {
    let hwnd = hwnd as HWND;
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        ShowWindow(hwnd, SW_RESTORE);
        SetForegroundWindow(hwnd);
    }
    Ok(())
}

pub fn close_app_window(hwnd: isize) -> Result<()> {
    let hwnd = hwnd as HWND;
    let posted = unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
    if posted == 0 {
        return Err(std::io::Error::last_os_error()).context("failed to post close message");
    }
    Ok(())
}

pub fn apply_app_window_icon(hwnd: isize) -> Result<()> {
    let hwnd = hwnd as HWND;
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    if instance.is_null() {
        return Err(std::io::Error::last_os_error()).context("failed to get module handle");
    }

    let flags = LR_DEFAULTSIZE | LR_SHARED;
    let resource = 1usize as *const u16;
    let small_icon = unsafe { LoadImageW(instance, resource, IMAGE_ICON, 32, 32, flags) };
    let big_icon = unsafe { LoadImageW(instance, resource, IMAGE_ICON, 256, 256, flags) };

    if small_icon.is_null() || big_icon.is_null() {
        return Err(std::io::Error::last_os_error()).context("failed to load icon resource");
    }

    unsafe {
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small_icon as isize);
        SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, big_icon as isize);
    }

    Ok(())
}

fn linux_trust_store_path() -> Option<PathBuf> {
    if Path::new("/usr/local/share/ca-certificates").exists() {
        return Some(PathBuf::from(format!(
            "/usr/local/share/ca-certificates/{LINUX_CA_FILE_NAME}"
        )));
    }
    if Path::new("/etc/pki/ca-trust/source/anchors").exists() {
        return Some(PathBuf::from(format!(
            "/etc/pki/ca-trust/source/anchors/{LINUX_CA_FILE_NAME}"
        )));
    }
    None
}




pub fn run_command(command: &str, args: &[&str]) -> Result<()> {
    let mut child = Command::new(command);
    child.args(args);
    configure_hidden_windows_command(&mut child);
    let output = child
        .output()
        .with_context(|| format!("failed to execute {command}"))?;

    if !output.status.success() {
        bail!(
            "{command} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }

    Ok(())
}


fn android_install_ca(_ca_cert_path: &Path, _common_name: &str) -> Result<()> {
    bail!("android certificate installation is unavailable on this platform")
}


fn android_uninstall_ca(_common_name: &str) -> Result<()> {
    bail!("android certificate removal is unavailable on this platform")
}






fn configure_hidden_windows_command(command: &mut Command) {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}


fn run_powershell_file(script: &str) -> Result<()> {
    let script_path = std::env::temp_dir().join(format!(
        "linuxdo-shortcut-refresh-{}.ps1",
        std::process::id()
    ));
    fs::write(&script_path, script)
        .with_context(|| format!("failed to write {}", script_path.display()))?;

    let result = (|| -> Result<()> {
        let mut command = Command::new("powershell");
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ]);
        command.arg(&script_path);
        configure_hidden_windows_command(&mut command);
        let output = command.output().context("failed to run powershell")?;
        if !output.status.success() {
            bail!(
                "powershell failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(())
    })();

    let _ = fs::remove_file(&script_path);
    result
}

fn powershell_literal(path: &Path) -> String {
    powershell_quote(&path.to_string_lossy())
}

fn powershell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use super::powershell_quote;

    #[test]
    fn powershell_quote_escapes_single_quotes() {
        assert_eq!(powershell_quote("O'Brien"), "'O''Brien'");
        assert_eq!(powershell_quote(r"C:\Program Files\x"), r"'C:\Program Files\x'");
    }
}










fn run_windows_elevated(executable: &Path, args: &[String]) -> Result<()> {
    let exe_wide = wide_null(executable.as_os_str());
    let verb_wide = wide_null("runas");
    let params = windows_command_line(args);
    let params_wide = wide_null(&params);

    let mut execute_info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: std::ptr::null_mut::<std::ffi::c_void>() as HWND,
        lpVerb: verb_wide.as_ptr(),
        lpFile: exe_wide.as_ptr(),
        lpParameters: params_wide.as_ptr(),
        lpDirectory: std::ptr::null(),
        nShow: SW_NORMAL,
        ..unsafe { std::mem::zeroed() }
    };

    let launched = unsafe { ShellExecuteExW(&mut execute_info) };
    if launched == 0 {
        return Err(std::io::Error::last_os_error()).with_context(|| {
            format!(
                "failed to elevate {} with ShellExecuteExW",
                executable.display()
            )
        });
    }

    if execute_info.hProcess.is_null() {
        bail!("ShellExecuteExW did not return a process handle");
    }

    let process = HandleGuard(execute_info.hProcess);
    let wait_result = unsafe { WaitForSingleObject(process.0, INFINITE) };
    if wait_result == WAIT_FAILED {
        return Err(std::io::Error::last_os_error())
            .context("failed while waiting for elevated process");
    }

    let mut exit_code = 0u32;
    let exit_code_ok = unsafe { GetExitCodeProcess(process.0, &mut exit_code) };
    if exit_code_ok == 0 {
        return Err(std::io::Error::last_os_error())
            .context("failed to fetch elevated process exit code");
    }

    if exit_code != 0 {
        bail!("elevated command exited with code {exit_code}");
    }

    Ok(())
}


fn find_spawned_windows_child(parent_pid: u32, executable_name: &str) -> Result<Option<u32>> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);

    while std::time::Instant::now() < deadline {
        if let Some(pid) = snapshot_windows_child_pid(parent_pid, executable_name)? {
            return Ok(Some(pid));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    Ok(None)
}


fn run_macos_elevated(_executable: &Path, _args: &[String]) -> Result<()> {
    bail!("macos elevation is unavailable on this platform")
}

fn run_linux_elevated(executable: &Path, args: &[String]) -> Result<()> {
    if Command::new("pkexec")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
    {
        let output = Command::new("pkexec")
            .arg(executable)
            .args(args)
            .output()
            .context("failed to execute pkexec")?;
        if output.status.success() {
            return Ok(());
        }

        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            "pkexec rejected the elevation request".to_string()
        };

        bail!("{detail}");
    }

    bail!("pkexec is required on Linux for GUI elevation prompts")
}


fn run_android_elevated(_executable: &Path, _args: &[String]) -> Result<()> {
    bail!("android elevation is unavailable on this platform")
}








fn snapshot_windows_child_pid(parent_pid: u32, executable_name: &str) -> Result<Option<u32>> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error())
            .context("failed to snapshot Windows process list");
    }
    let snapshot = HandleGuard(snapshot);

    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..unsafe { std::mem::zeroed() }
    };

    let mut ok = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    while ok != 0 {
        if entry.th32ParentProcessID == parent_pid
            && windows_process_name(&entry).eq_ignore_ascii_case(executable_name)
        {
            return Ok(Some(entry.th32ProcessID));
        }
        ok = unsafe { Process32NextW(snapshot.0, &mut entry) };
    }

    let last_error = unsafe { GetLastError() };
    if last_error != 0 && last_error != 18 {
        return Err(std::io::Error::from_raw_os_error(last_error as i32))
            .context("failed to iterate Windows process list");
    }

    Ok(None)
}

fn windows_process_name(entry: &PROCESSENTRY32W) -> String {
    let len = entry
        .szExeFile
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(entry.szExeFile.len());
    String::from_utf16_lossy(&entry.szExeFile[..len])
}

fn wide_null(value: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;

    value.as_ref().encode_wide().chain(Some(0)).collect()
}

fn windows_command_line(args: &[String]) -> String {
    args.iter()
        .map(|arg| windows_quote_arg(arg))
        .collect::<Vec<_>>()
        .join(" ")
}

fn windows_quote_arg(value: &str) -> String {
    if value.is_empty() {
        return "\"\"".to_string();
    }

    let needs_quotes = value.chars().any(|ch| matches!(ch, ' ' | '\t' | '"'));
    if !needs_quotes {
        return value.to_string();
    }

    let mut result = String::from("\"");
    let mut backslashes = 0;
    for ch in value.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                result.push_str(&"\\".repeat(backslashes * 2 + 1));
                result.push('"');
                backslashes = 0;
            }
            _ => {
                if backslashes > 0 {
                    result.push_str(&"\\".repeat(backslashes));
                    backslashes = 0;
                }
                result.push(ch);
            }
        }
    }
    if backslashes > 0 {
        result.push_str(&"\\".repeat(backslashes * 2));
    }
    result.push('"');
    result
}

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}
