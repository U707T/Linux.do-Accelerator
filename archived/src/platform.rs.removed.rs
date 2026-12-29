// Archived from src/platform.rs (U707T/Linux.do-Accelerator).
// These items are gated on Linux/macOS/Unix/other platforms and never
// compile in the Windows-only build. Kept here for reference only.

// ===== removed (original line 4, target: use_declaration) =====
#[cfg(target_os = "macos")]
use std::net::Ipv4Addr;
// ===== removed (original line 6, target: use_declaration) =====
#[cfg(target_family = "unix")]
use std::os::unix::fs::MetadataExt;
// ===== removed (original line 12, target: use_declaration) =====
#[cfg(target_os = "android")]
use md5::compute as md5_compute;
// ===== removed (original line 14, target: use_declaration) =====
#[cfg(target_os = "android")]
use x509_parser::prelude::{FromDer, X509Certificate};
// ===== removed (original line 151, target: function_item) =====
#[cfg(not(target_os = "windows"))]
pub fn prepare_windows_cli_stdio<T>(_args: &[T]) {}
// ===== removed (original line 175, target: function_item) =====
#[cfg(not(target_os = "windows"))]
pub fn show_fatal_error_dialog(_message: &str) {}
// ===== removed (original line 225, target: function_item) =====
#[cfg(not(target_os = "windows"))]
pub fn describe_tcp_port_owner(_port: u16) -> Option<String> {
    None
}
// ===== removed (original line 269, target: expression_statement) =====
    #[cfg(target_os = "linux")]
    {
        let mut command = Command::new("setsid");
        command
            .arg(executable)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        let child = command
            .spawn()
            .with_context(|| format!("failed to spawn detached {}", executable.display()))?;
        return Ok(child.id());
    }
// ===== removed (original line 294, target: expression_statement) =====
        #[cfg(target_family = "unix")]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
// ===== removed (original line 393, target: function_item) =====
/// Verify the pid actually belongs to this application. After a reboot a
/// stale pid file often points at a recycled pid owned by an unrelated
/// process (system daemons get the low pids first), which previously made
/// `state::refresh` resurrect a phantom "running" state and the GUI skip
/// the autostart.
#[cfg(unix)]
fn unix_process_is_ours(pid: u32) -> bool {
    Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "comm="])
        .output()
        .ok()
        .map(|out| {
            // Linux truncates comm to 15 chars ("linuxdo-acceler"); match the
            // shared prefix so macOS full paths and Linux comms both pass.
            let comm = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
            comm.contains("linuxdo-acceler")
        })
        .unwrap_or(false)
}
// ===== removed (original line 421, target: function_item) =====
/// Check if a process is a zombie (defunct) on Unix.
#[cfg(unix)]
fn is_unix_zombie(pid: u32) -> bool {
    Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "state="])
        .output()
        .ok()
        .map(|out| {
            let state = String::from_utf8_lossy(&out.stdout);
            state.trim() == "Z"
        })
        .unwrap_or(false)
}
// ===== removed (original line 441, target: expression_statement) =====
    #[cfg(target_os = "macos")]
    {
        ensure_macos_loopback_aliases(_config)?;
    }
// ===== removed (original line 450, target: expression_statement) =====
    #[cfg(target_os = "macos")]
    {
        remove_macos_loopback_aliases(_config)?;
    }
// ===== removed (original line 547, target: expression_statement) =====
            #[cfg(target_os = "linux")]
            {
                install_ca_to_linux_nss(ca_cert_path, common_name)?;
                install_ca_to_firefox_profiles(ca_cert_path, common_name)?;
            }
// ===== removed (original line 559, target: function_item) =====
#[cfg(target_os = "macos")]
fn ensure_macos_loopback_aliases(config: &AppConfig) -> Result<()> {
    for addr in macos_loopback_aliases(config) {
        let output = Command::new("ifconfig")
            .args(["lo0", "alias", &addr, "up"])
            .output()
            .with_context(|| format!("failed to execute ifconfig for loopback alias {addr}"))?;
        if output.status.success() {
            continue;
        }

        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.contains("File exists") {
            continue;
        }

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            "unknown error".to_string()
        };
        bail!("ifconfig lo0 alias {addr} failed: {detail}");
    }

    Ok(())
}
// ===== removed (original line 589, target: function_item) =====
#[cfg(target_os = "macos")]
fn remove_macos_loopback_aliases(config: &AppConfig) -> Result<()> {
    for addr in macos_loopback_aliases(config) {
        let output = Command::new("ifconfig")
            .args(["lo0", "-alias", &addr])
            .output()
            .with_context(|| {
                format!("failed to execute ifconfig for loopback alias cleanup {addr}")
            })?;
        if output.status.success() {
            continue;
        }

        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.contains("Can't assign requested address") || stderr.contains("does not exist") {
            continue;
        }

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            "unknown error".to_string()
        };
        bail!("ifconfig lo0 -alias {addr} failed: {detail}");
    }

    Ok(())
}
// ===== removed (original line 621, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_loopback_aliases(config: &AppConfig) -> Vec<String> {
    let mut addrs = Vec::new();
    for candidate in [&config.listen_host, &config.hosts_ip] {
        if let Ok(ip) = candidate.parse::<Ipv4Addr>() {
            if ip.octets()[0] == 127 && ip != Ipv4Addr::new(127, 0, 0, 1) {
                let addr = candidate.to_string();
                if !addrs.contains(&addr) {
                    addrs.push(addr);
                }
            }
        }
    }
    addrs
}
// ===== removed (original line 687, target: expression_statement) =====
            #[cfg(target_os = "linux")]
            {
                uninstall_ca_from_linux_nss(common_name)?;
                uninstall_ca_from_firefox_profiles(common_name)?;
            }
// ===== removed (original line 698, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_ca_state(ca_cert_path: &Path, common_name: &str) -> Result<MacosCaState> {
    let expected_hash = certificate_sha256(ca_cert_path)?;
    let system_hashes =
        macos_keychain_cert_hashes(common_name, Path::new("/Library/Keychains/System.keychain"))?;
    let login_hashes = if let Some(login_keychain) = macos_login_keychain_path() {
        macos_keychain_cert_hashes(common_name, &login_keychain)?
    } else {
        Vec::new()
    };

    let trusted = macos_ca_trusted(ca_cert_path)?;
    let system_matches =
        !system_hashes.is_empty() && system_hashes.iter().all(|h| h == &expected_hash);
    let login_matches =
        !login_hashes.is_empty() && login_hashes.iter().all(|h| h == &expected_hash);
    let any_mismatch = system_hashes
        .iter()
        .chain(login_hashes.iter())
        .any(|hash| hash != &expected_hash);

    if trusted && (system_matches || login_matches) {
        return Ok(MacosCaState::Matching);
    }
    if any_mismatch {
        return Ok(MacosCaState::Mismatched);
    }
    Ok(MacosCaState::Missing)
}
// ===== removed (original line 733, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_login_keychain_path() -> Option<PathBuf> {
    let output = Command::new("stat")
        .args(["-f", "%Su", "/dev/console"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let user = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if user.is_empty() || user == "root" {
        return None;
    }
    Some(
        PathBuf::from("/Users")
            .join(user)
            .join("Library")
            .join("Keychains")
            .join("login.keychain-db"),
    )
}
// ===== removed (original line 760, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_install_keychain_path() -> PathBuf {
    macos_login_keychain_path()
        .unwrap_or_else(|| PathBuf::from("/Library/Keychains/System.keychain"))
}
// ===== removed (original line 771, target: function_item) =====
#[cfg(target_os = "macos")]
fn certificate_sha256(path: &Path) -> Result<String> {
    let output = Command::new("openssl")
        .args([
            "x509",
            "-in",
            &path.to_string_lossy(),
            "-noout",
            "-fingerprint",
            "-sha256",
        ])
        .output()
        .with_context(|| format!("failed to fingerprint {}", path.display()))?;
    if !output.status.success() {
        bail!(
            "openssl fingerprint failed for {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let fingerprint = stdout
        .lines()
        .find_map(|line| line.split_once('='))
        .map(|(_, value)| value.trim().replace(':', "").to_ascii_uppercase())
        .ok_or_else(|| {
            anyhow!(
                "failed to parse certificate fingerprint for {}",
                path.display()
            )
        })?;
    Ok(fingerprint)
}
// ===== removed (original line 806, target: function_item) =====
#[cfg(target_os = "macos")]
fn parse_security_sha256_hashes(output: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(output)
        .lines()
        .filter_map(|line| line.strip_prefix("SHA-256 hash: "))
        .map(|hash| hash.trim().replace(':', "").to_ascii_uppercase())
        .collect()
}
// ===== removed (original line 815, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_keychain_cert_hashes(common_name: &str, keychain: &Path) -> Result<Vec<String>> {
    let keychain = keychain.to_string_lossy().into_owned();
    let output = Command::new("security")
        .args(["find-certificate", "-a", "-c", common_name, "-Z", &keychain])
        .output()
        .with_context(|| format!("failed to query {keychain}"))?;
    if !output.status.success() || output.stdout.is_empty() {
        return Ok(Vec::new());
    }
    Ok(parse_security_sha256_hashes(&output.stdout))
}
// ===== removed (original line 828, target: function_item) =====
#[cfg(target_os = "macos")]
fn macos_ca_trusted(ca_cert_path: &Path) -> Result<bool> {
    let output = Command::new("security")
        .args([
            "verify-cert",
            "-c",
            &ca_cert_path.to_string_lossy(),
            "-p",
            "basic",
        ])
        .output()
        .with_context(|| format!("failed to verify trust for {}", ca_cert_path.display()))?;
    Ok(output.status.success())
}
// ===== removed (original line 844, target: expression_statement) =====
    #[cfg(target_family = "unix")]
    {
        if !is_elevated() {
            return Ok(());
        }

        let Some((uid, gid)) = sync_target_user_ids(_path) else {
            return Ok(());
        };

        if _path.exists() {
            chown_recursive(_path, uid, gid)?;
        }
    }
// ===== removed (original line 862, target: function_item) =====
#[cfg(target_family = "unix")]
fn sync_target_user_ids(path: &Path) -> Option<(u32, u32)> {
    #[cfg(target_os = "linux")]
    if let Some(ids) = original_user_ids() {
        return Some(ids);
    }

    owner_ids_from_parent(path)
}
// ===== removed (original line 872, target: function_item) =====
#[cfg(target_family = "unix")]
fn owner_ids_from_parent(path: &Path) -> Option<(u32, u32)> {
    let mut current = if path.is_dir() {
        Some(path)
    } else {
        path.parent()
    }?;

    loop {
        if let Ok(metadata) = fs::metadata(current) {
            return Some((metadata.uid(), metadata.gid()));
        }
        current = current.parent()?;
    }
}
// ===== removed (original line 989, target: function_item) =====
#[cfg(target_os = "linux")]
fn original_user_ids() -> Option<(u32, u32)> {
    let uid = std::env::var("PKEXEC_UID")
        .ok()
        .or_else(|| std::env::var("SUDO_UID").ok())
        .and_then(|value| value.parse::<u32>().ok())?;

    unsafe {
        let passwd = libc::getpwuid(uid);
        if passwd.is_null() {
            return None;
        }
        Some((uid, (*passwd).pw_gid))
    }
}
// ===== removed (original line 1005, target: function_item) =====
#[cfg(target_family = "unix")]
fn chown_recursive(path: &Path, uid: u32, gid: u32) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }

    chown_path(path, uid, gid)?;

    if path.is_dir() {
        for entry in fs::read_dir(path)
            .with_context(|| format!("failed to read directory {}", path.display()))?
        {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    return Err(error)
                        .with_context(|| format!("failed to walk directory {}", path.display()));
                }
            };
            chown_recursive(&entry.path(), uid, gid)?;
        }
    }

    Ok(())
}
// ===== removed (original line 1032, target: function_item) =====
#[cfg(target_family = "unix")]
fn chown_path(path: &Path, uid: u32, gid: u32) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }

    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let c_path = CString::new(path.as_os_str().as_bytes())
        .with_context(|| format!("invalid path {}", path.display()))?;
    let result = unsafe { libc::chown(c_path.as_ptr(), uid, gid) };
    if result != 0 {
        return Err(std::io::Error::last_os_error())
            .with_context(|| format!("failed to chown {}", path.display()));
    }
    Ok(())
}
// ===== removed (original line 1069, target: function_item) =====
#[cfg(target_os = "android")]
fn android_install_ca(ca_cert_path: &Path, common_name: &str) -> Result<()> {
    let cert_pem = fs::read(ca_cert_path)
        .with_context(|| format!("failed to read {}", ca_cert_path.display()))?;
    let hash = android_cert_subject_hash_old(&cert_pem)?;
    let file_name = format!("{hash}.0");
    let destinations = android_ca_store_destinations(&file_name);
    let mut installed = false;

    for dest in destinations {
        if let Some(parent) = dest.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match fs::write(&dest, &cert_pem) {
            Ok(_) => {
                android_fixup_ca_permissions(&dest)?;
                installed = true;
            }
            Err(_) => continue,
        }
    }

    if !installed {
        bail!("failed to install Android CA into any known trust store");
    }

    println!("installed root certificate: {common_name}");
    Ok(())
}
// ===== removed (original line 1104, target: function_item) =====
#[cfg(target_os = "android")]
fn android_uninstall_ca(common_name: &str) -> Result<()> {
    let mut removed = false;
    for store in android_ca_store_dirs() {
        if !store.exists() {
            continue;
        }
        for entry in fs::read_dir(&store)
            .with_context(|| format!("failed to read directory {}", store.display()))?
        {
            let entry = entry.with_context(|| format!("failed to walk {}", store.display()))?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let cert_pem = match fs::read(&path) {
                Ok(value) => value,
                Err(_) => continue,
            };
            let parsed_cn = match android_cert_common_name(&cert_pem) {
                Ok(value) => value,
                Err(_) => continue,
            };
            if parsed_cn == common_name {
                fs::remove_file(&path)
                    .with_context(|| format!("failed to remove {}", path.display()))?;
                removed = true;
            }
        }
    }

    if !removed {
        println!("root certificate not found in Android trust store: {common_name}");
    }
    Ok(())
}
// ===== removed (original line 1146, target: function_item) =====
#[cfg(target_os = "android")]
fn android_ca_store_dirs() -> Vec<PathBuf> {
    let candidates = [
        "/apex/com.android.conscrypt/cacerts",
        "/system/etc/security/cacerts",
    ];
    candidates
        .iter()
        .map(PathBuf::from)
        .filter(|path| path.exists())
        .collect()
}
// ===== removed (original line 1159, target: function_item) =====
#[cfg(target_os = "android")]
fn android_ca_store_destinations(file_name: &str) -> Vec<PathBuf> {
    android_ca_store_dirs()
        .into_iter()
        .map(|dir| dir.join(file_name))
        .collect()
}
// ===== removed (original line 1167, target: function_item) =====
#[cfg(target_os = "android")]
fn android_fixup_ca_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let permissions = fs::Permissions::from_mode(0o644);
    fs::set_permissions(path, permissions)
        .with_context(|| format!("failed to chmod {}", path.display()))?;
    Ok(())
}
// ===== removed (original line 1177, target: function_item) =====
#[cfg(target_os = "android")]
fn android_cert_subject_hash_old(cert_pem: &[u8]) -> Result<String> {
    let mut reader = std::io::BufReader::new(cert_pem);
    let mut certs = rustls_pemfile::certs(&mut reader);
    let der = certs
        .next()
        .transpose()
        .context("failed to parse PEM certificate")?
        .ok_or_else(|| anyhow!("certificate PEM is empty"))?;
    let (_, cert) = X509Certificate::from_der(der.as_ref())
        .map_err(|error| anyhow!("failed to parse X509 certificate: {error}"))?;
    let digest = md5_compute(cert.tbs_certificate.subject.as_raw());
    let value = u32::from_le_bytes([digest.0[0], digest.0[1], digest.0[2], digest.0[3]]);
    Ok(format!("{value:08x}"))
}
// ===== removed (original line 1193, target: function_item) =====
#[cfg(target_os = "android")]
fn android_cert_common_name(cert_pem: &[u8]) -> Result<String> {
    let mut reader = std::io::BufReader::new(cert_pem);
    let mut certs = rustls_pemfile::certs(&mut reader);
    let der = certs
        .next()
        .transpose()
        .context("failed to parse PEM certificate")?
        .ok_or_else(|| anyhow!("certificate PEM is empty"))?;
    let (_, cert) = X509Certificate::from_der(der.as_ref())
        .map_err(|error| anyhow!("failed to parse X509 certificate: {error}"))?;
    let subject = cert.subject();
    let attribute = subject
        .iter_common_name()
        .next()
        .ok_or_else(|| anyhow!("certificate common name is missing"))?;
    let cn = attribute
        .as_str()
        .map_err(|error| anyhow!("failed to decode certificate common name: {error}"))?;
    Ok(cn.to_string())
}
// ===== removed (original line 1223, target: function_item) =====
#[cfg(not(target_os = "windows"))]
fn configure_hidden_windows_command(_command: &mut Command) {}
// ===== removed (original line 1265, target: function_item) =====
#[cfg(target_os = "linux")]
fn install_ca_to_linux_nss(ca_cert_path: &Path, common_name: &str) -> Result<()> {
    let Some(home) = original_user_home_dir() else {
        return Ok(());
    };

    let nss_dir = home.join(".pki").join("nssdb");
    fs::create_dir_all(&nss_dir)
        .with_context(|| format!("failed to create {}", nss_dir.display()))?;

    if command_exists("certutil") {
        let db = format!("sql:{}", nss_dir.display());
        if !nss_dir.join("cert9.db").exists() {
            run_command("certutil", &["-d", &db, "-N", "--empty-password"])?;
        }

        let _ = run_command("certutil", &["-d", &db, "-D", "-n", common_name]);
        run_command(
            "certutil",
            &[
                "-d",
                &db,
                "-A",
                "-t",
                "C,,",
                "-n",
                common_name,
                "-i",
                &ca_cert_path.to_string_lossy(),
            ],
        )?;
        sync_user_ownership(&nss_dir)?;
    }

    Ok(())
}
// ===== removed (original line 1302, target: function_item) =====
#[cfg(target_os = "linux")]
fn uninstall_ca_from_linux_nss(common_name: &str) -> Result<()> {
    let Some(home) = original_user_home_dir() else {
        return Ok(());
    };

    let nss_dir = home.join(".pki").join("nssdb");
    if !nss_dir.exists() || !command_exists("certutil") {
        return Ok(());
    }

    let db = format!("sql:{}", nss_dir.display());
    let _ = run_command("certutil", &["-d", &db, "-D", "-n", common_name]);
    sync_user_ownership(&nss_dir)?;
    Ok(())
}
// ===== removed (original line 1319, target: function_item) =====
#[cfg(target_os = "linux")]
fn install_ca_to_firefox_profiles(ca_cert_path: &Path, common_name: &str) -> Result<()> {
    for profile_db in firefox_profile_dbs()? {
        import_ca_to_nss_db(&profile_db, ca_cert_path, common_name)?;
    }
    Ok(())
}
// ===== removed (original line 1327, target: function_item) =====
#[cfg(target_os = "linux")]
fn uninstall_ca_from_firefox_profiles(common_name: &str) -> Result<()> {
    for profile_db in firefox_profile_dbs()? {
        remove_ca_from_nss_db(&profile_db, common_name)?;
    }
    Ok(())
}
// ===== removed (original line 1335, target: function_item) =====
#[cfg(target_os = "linux")]
fn firefox_profile_dbs() -> Result<Vec<PathBuf>> {
    let Some(home) = original_user_home_dir() else {
        return Ok(Vec::new());
    };

    let mut dbs = Vec::new();
    for root in [
        home.join(".mozilla").join("firefox"),
        home.join("snap")
            .join("firefox")
            .join("common")
            .join(".mozilla")
            .join("firefox"),
    ] {
        if !root.exists() {
            continue;
        }

        for entry in
            fs::read_dir(&root).with_context(|| format!("failed to read {}", root.display()))?
        {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() && path.join("cert9.db").exists() {
                dbs.push(path);
            }
        }
    }

    Ok(dbs)
}
// ===== removed (original line 1368, target: function_item) =====
#[cfg(target_os = "linux")]
fn import_ca_to_nss_db(db_dir: &Path, ca_cert_path: &Path, common_name: &str) -> Result<()> {
    if !command_exists("certutil") {
        return Ok(());
    }

    let db = format!("sql:{}", db_dir.display());
    let _ = run_command("certutil", &["-d", &db, "-D", "-n", common_name]);
    run_command(
        "certutil",
        &[
            "-d",
            &db,
            "-A",
            "-t",
            "C,,",
            "-n",
            common_name,
            "-i",
            &ca_cert_path.to_string_lossy(),
        ],
    )?;
    sync_user_ownership(db_dir)?;
    Ok(())
}
// ===== removed (original line 1394, target: function_item) =====
#[cfg(target_os = "linux")]
fn remove_ca_from_nss_db(db_dir: &Path, common_name: &str) -> Result<()> {
    if !command_exists("certutil") {
        return Ok(());
    }

    let db = format!("sql:{}", db_dir.display());
    let _ = run_command("certutil", &["-d", &db, "-D", "-n", common_name]);
    sync_user_ownership(db_dir)?;
    Ok(())
}
// ===== removed (original line 1406, target: function_item) =====
#[cfg(target_os = "linux")]
fn original_user_home_dir() -> Option<PathBuf> {
    let uid = std::env::var("PKEXEC_UID")
        .ok()
        .or_else(|| std::env::var("SUDO_UID").ok())
        .and_then(|value| value.parse::<u32>().ok());

    if let Some(uid) = uid {
        unsafe {
            let passwd = libc::getpwuid(uid);
            if !passwd.is_null() {
                let home = std::ffi::CStr::from_ptr((*passwd).pw_dir);
                return Some(PathBuf::from(home.to_string_lossy().into_owned()));
            }
        }
    }

    std::env::var_os("HOME").map(PathBuf::from)
}
// ===== removed (original line 1426, target: function_item) =====
#[cfg(target_os = "linux")]
fn command_exists(command: &str) -> bool {
    Command::new("which")
        .arg(command)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}
// ===== removed (original line 1491, target: function_item) =====
#[cfg(not(target_os = "windows"))]
fn run_windows_elevated(_executable: &Path, _args: &[String]) -> Result<()> {
    bail!("windows elevation is unavailable on this platform")
}
// ===== removed (original line 1510, target: function_item) =====
#[cfg(target_os = "macos")]
fn run_macos_elevated(executable: &Path, args: &[String]) -> Result<()> {
    let command_line = shell_join(executable, args);
    let prompt =
        "Linux.do Accelerator 需要管理员权限来安装证书、更新 hosts 并监听本地 80/443 端口。";
    let script = format!(
        "do shell script \"{}\" with prompt \"{}\" with administrator privileges",
        applescript_escape(&command_line),
        applescript_escape(prompt),
    );
    match run_command("osascript", &["-e", &script]) {
        Ok(()) => Ok(()),
        Err(error) if should_fallback_to_macos_sudo(&error.to_string()) => {
            run_macos_sudo_prompt(executable, args)
                .with_context(|| format!("AppleScript elevation failed: {error}"))
        }
        Err(error) => Err(error),
    }
}
// ===== removed (original line 1567, target: function_item) =====
#[cfg(target_os = "android")]
fn run_android_elevated(executable: &Path, args: &[String]) -> Result<()> {
    let mut command_line = shell_quote_arg(&executable.to_string_lossy());
    for arg in args {
        command_line.push(' ');
        command_line.push_str(&shell_quote_arg(arg));
    }

    let output = Command::new("su")
        .args(["-c", &command_line])
        .output()
        .context("failed to execute su")?;

    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if stderr.is_empty() {
        bail!("su rejected the elevation request");
    }
    bail!("su failed: {stderr}");
}
// ===== removed (original line 1596, target: function_item) =====
#[cfg(target_os = "android")]
fn shell_quote_arg(value: &str) -> String {
    if value.is_empty() {
        return "''".to_string();
    }
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}
// ===== removed (original line 1604, target: function_item) =====
#[cfg(target_os = "macos")]
fn shell_join(executable: &Path, args: &[String]) -> String {
    let mut parts = vec![shell_quote(&executable.to_string_lossy())];
    parts.extend(args.iter().map(|arg| shell_quote(arg)));
    parts.join(" ")
}
// ===== removed (original line 1611, target: function_item) =====
#[cfg(target_os = "macos")]
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}
// ===== removed (original line 1616, target: function_item) =====
#[cfg(target_os = "macos")]
fn applescript_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}
// ===== removed (original line 1621, target: function_item) =====
#[cfg(target_os = "macos")]
fn should_fallback_to_macos_sudo(detail: &str) -> bool {
    detail.contains("-60007")
        || detail.contains("-50")
        || detail.contains("管理员用户名或密码不正确")
        || detail.contains("authorization failed")
        || detail.contains("授权失败")
}
// ===== removed (original line 1630, target: function_item) =====
#[cfg(target_os = "macos")]
fn run_macos_sudo_prompt(executable: &Path, args: &[String]) -> Result<()> {
    let password = prompt_macos_administrator_password()?;
    let mut command = Command::new("sudo");
    command
        .arg("-k")
        .arg("-S")
        .arg("-p")
        .arg("")
        .arg("--")
        .arg(executable)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .with_context(|| format!("failed to execute sudo for {}", executable.display()))?;

    {
        use std::io::Write;

        let stdin = child
            .stdin
            .as_mut()
            .ok_or_else(|| anyhow!("failed to open sudo stdin"))?;
        stdin
            .write_all(password.as_bytes())
            .context("failed to write password to sudo stdin")?;
        stdin
            .write_all(b"\n")
            .context("failed to terminate sudo password input")?;
        stdin
            .flush()
            .context("failed to flush sudo password input")?;
    }

    let output = child
        .wait_with_output()
        .context("failed while waiting for sudo")?;
    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if stderr.is_empty() {
        bail!("sudo rejected the administrator password");
    }

    bail!("{stderr}");
}
// ===== removed (original line 1682, target: function_item) =====
#[cfg(target_os = "macos")]
fn prompt_macos_administrator_password() -> Result<String> {
    let script = format!(
        "text returned of (display dialog \"{}\" with title \"Linux.do Accelerator\" default answer \"\" with hidden answer buttons {{\"取消\", \"继续\"}} default button \"继续\")",
        applescript_escape(
            "请输入 macOS 管理员密码，用于安装证书、更新 hosts 并监听本地 80/443 端口。"
        ),
    );
    let output = Command::new("osascript")
        .args(["-e", &script])
        .output()
        .context("failed to prompt for administrator password")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("-128") || stderr.contains("User canceled") || stderr.contains("取消")
        {
            bail!("user canceled administrator password prompt");
        }
        bail!("password prompt failed: {}", stderr.trim());
    }

    let password = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if password.is_empty() {
        bail!("empty administrator password");
    }

    Ok(password)
}
