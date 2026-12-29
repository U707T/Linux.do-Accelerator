use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::config::AppConfig;
use crate::hosts_store::{
    BackupState, backup_state, clear_hosts_backup, ensure_hosts_backup,
    restore_hosts_from_backup, validate_hosts_backup, write_hosts_content,
};
use crate::paths::AppPaths;

const START_MARKER: &str = "# >>> linuxdo-accelerator >>>";
const END_MARKER: &str = "# <<< linuxdo-accelerator <<<";

pub fn apply_hosts(config: &AppConfig, paths: &AppPaths) -> Result<()> {

    {
        let path = hosts_path();
        let original = read_hosts_for_update(&path)?;
        let backup_baseline = backup_baseline_content(&original);
        // hosts 当前干净时重新建立本次会话的基线。这样上次停止后用户或
        // 其他工具新增的条目会被纳入备份，不会被很久以前的旧快照覆盖。
        // 如果 hosts 里仍有本程序的 marker block（例如上次异常退出），则
        // 保留原基线，避免把已经被本程序修改过的内容当作原始状态。
        if backup_baseline == original && matches!(backup_state(paths), BackupState::Ready) {
            clear_hosts_backup(paths)?;
        }
        ensure_hosts_backup(paths, &path, &backup_baseline)?;
        let content = render_managed_hosts(&original, config);

        if content == original {
            return Ok(());
        }

        // 先生成备份，再用原子替换方式落盘，尽量避免 hosts 被写坏。
        write_hosts_content(&path, &original, &content)
            .with_context(|| format!("failed to update hosts file {}", path.display()))?;
        Ok(())
    }
}

pub fn hosts_are_applied(config: &AppConfig) -> Result<bool> {

    {
        let path = hosts_path();
        // 只读检查不做写操作：hosts 缺失时按“未应用”处理，等开始加速时再重建。
        let original = match fs::read_to_string(&path) {
            Ok(content) => content,
            Err(error) if error.kind() == ErrorKind::NotFound => windows_hosts_template(),
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("failed to read hosts file {}", path.display()));
            }
        };
        Ok(render_managed_hosts(&original, config) == original)
    }
}

pub fn remove_hosts(_paths: &AppPaths) -> Result<()> {

    {
        let path = hosts_path();
        let original = read_hosts_for_update(&path)?;
        let stripped = strip_managed_block(&original);

        if stripped == original {
            return Ok(());
        }

        write_hosts_content(&path, &original, &stripped)
            .with_context(|| format!("failed to clean hosts file {}", path.display()))?;
        Ok(())
    }
}

pub fn backup_hosts_file(paths: &AppPaths) -> Result<()> {

    {
        let path = hosts_path();
        let original = read_hosts_for_update(&path)?;
        let backup_baseline = backup_baseline_content(&original);
        ensure_hosts_backup(paths, &path, &backup_baseline)
    }
}

/// 记录本次启动前的 hosts 原文，用于启动失败时精确回滚。
pub fn snapshot_hosts_content() -> Result<Option<String>> {
    let path = hosts_path();
    match fs::read_to_string(&path) {
        Ok(content) => Ok(Some(content)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("failed to read {}", path.display())),
    }
}

pub fn restore_hosts_content(snapshot: Option<&str>) -> Result<()> {
    let path = hosts_path();
    match snapshot {
        Some(content) => {
            let current = read_hosts_for_update(&path)?;
            if current == content {
                return Ok(());
            }
            write_hosts_content(&path, &current, content)
                .with_context(|| format!("failed to restore hosts snapshot {}", path.display()))
        }
        None => match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error)
                .with_context(|| format!("failed to remove recreated hosts {}", path.display())),
        },
    }
}

pub fn restore_hosts_file(paths: &AppPaths) -> Result<()> {

    {
        let path = hosts_path();
        let original = read_hosts_for_update(&path)?;

        // 正常停止或上一次 restore-hosts 成功后基线会被清除。此时只要当前
        // hosts 已经没有本程序的 marker block，恢复就是幂等的无操作。
        if matches!(backup_state(paths), BackupState::Missing)
            && strip_managed_block(&original) == original
        {
            return Ok(());
        }
        if matches!(backup_state(paths), BackupState::Missing) {
            bail!(
                "hosts backup is unavailable; cannot restore a hosts file that still contains the managed block"
            );
        }

        // 完整恢复会覆盖当前 hosts，因此使用备份作为明确回滚点。备份在
        // 下一次启动且 hosts 干净时重新建立，不在恢复后立即删除，这样
        // 显式 restore-hosts 仍然可用。
        restore_hosts_from_backup(paths, &path, &original)?;
        Ok(())
    }
}

pub fn validate_hosts_backup_file(paths: &AppPaths) -> Result<()> {

    {
        validate_hosts_backup(paths, &hosts_path())
    }
}

/// 读取 hosts；文件不存在时用系统默认模板重建（上游 #16）。
///
/// Windows 的 `etc\hosts` 可能被优化/清理工具删掉，之后的写入、备份、
/// `snapshot_file_attributes` 都会因 `os error 2` 失败。这里先按微软默认模板
/// 建回文件，再交给原有流程。
fn read_hosts_for_update(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(content) => Ok(content),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let template = windows_hosts_template();
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("failed to create {}", parent.display()))?;
            }
            fs::write(path, &template)
                .with_context(|| format!("failed to recreate hosts file {}", path.display()))?;
            Ok(template)
        }
        Err(error) => Err(error)
            .with_context(|| format!("failed to read hosts file {}", path.display())),
    }
}

/// 微软默认 hosts 内容（用于文件被删除后的重建）。
fn windows_hosts_template() -> String {
    [
        "# Copyright (c) 1993-2009 Microsoft Corp.",
        "#",
        "# This is a sample HOSTS file used by Microsoft TCP/IP for Windows.",
        "#",
        "# This file contains the mappings of IP addresses to host names. Each",
        "# entry should be kept on an individual line. The IP address should",
        "# be placed in the first column followed by the corresponding host name.",
        "# The IP address and the host name should be separated by at least one",
        "# space.",
        "#",
        "# Additionally, comments (such as these) may be inserted on individual",
        "# lines or following the machine name denoted by a '#' symbol.",
        "#",
        "# localhost name resolution is handled within DNS itself.",
        "#\t127.0.0.1       localhost",
        "#\t::1             localhost",
        "",
    ]
    .join("\r\n")
}

fn render_managed_hosts(original: &str, config: &AppConfig) -> String {
    let newline = detect_newline(original);
    let managed_hosts = config
        .hosts_domains()
        .iter()
        .filter(|host| !host.starts_with("*."))
        .map(|host| host.to_ascii_lowercase())
        .collect::<HashSet<_>>();
    let mut content =
        strip_conflicting_host_entries(&strip_managed_block(original), &managed_hosts);

    if !content.is_empty() && !content.ends_with(newline) {
        content.push_str(newline);
    }

    content.push_str(START_MARKER);
    content.push_str(newline);
    for host in config.hosts_domains() {
        if host.starts_with("*.") {
            continue;
        }
        content.push_str(&format!("{} {}", config.hosts_ip, host));
        content.push_str(newline);
    }
    content.push_str(END_MARKER);
    content.push_str(newline);
    content
}

fn strip_conflicting_host_entries(content: &str, managed_hosts: &HashSet<String>) -> String {
    if managed_hosts.is_empty() {
        return content.to_string();
    }

    let newline = detect_newline(content);
    let mut output = Vec::new();

    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            output.push(raw_line.to_string());
            continue;
        }

        let (line_body, comment) = match raw_line.find('#') {
            Some(index) => (&raw_line[..index], Some(&raw_line[index..])),
            None => (raw_line, None),
        };

        let fields = line_body.split_whitespace().collect::<Vec<_>>();
        if fields.len() < 2 {
            output.push(raw_line.to_string());
            continue;
        }

        let address = fields[0];
        let remaining_hosts = fields[1..]
            .iter()
            .copied()
            .filter(|host| !managed_hosts.contains(&host.to_ascii_lowercase()))
            .collect::<Vec<_>>();

        if remaining_hosts.is_empty() {
            continue;
        }

        let mut rebuilt = format!("{address} {}", remaining_hosts.join(" "));
        if let Some(comment) = comment {
            if !comment.trim().is_empty() {
                rebuilt.push(' ');
                rebuilt.push_str(comment.trim_start());
            }
        }
        output.push(rebuilt);
    }

    output.join(newline)
}

fn backup_baseline_content(original: &str) -> String {
    strip_managed_block(original)
}






fn detect_newline(content: &str) -> &'static str {
    if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

fn strip_managed_block(content: &str) -> String {
    let newline = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let lines: Vec<&str> = content.lines().collect();
    let mut output = Vec::with_capacity(lines.len());
    let mut index = 0;

    while index < lines.len() {
        if lines[index].trim() == START_MARKER {
            if let Some(end_index) = lines[index + 1..]
                .iter()
                .position(|line| line.trim() == END_MARKER)
                .map(|offset| index + 1 + offset)
            {
                index = end_index + 1;
                continue;
            }
        }

        output.push(lines[index]);
        index += 1;
    }

    output.join(newline)
}

fn hosts_path() -> PathBuf {
    if cfg!(target_os = "windows") {
        PathBuf::from(r"C:\Windows\System32\drivers\etc\hosts")
    } else {
        PathBuf::from("/etc/hosts")
    }
}


#[cfg(test)]
mod tests {
    use super::{
        backup_baseline_content, render_managed_hosts, strip_conflicting_host_entries,
        read_hosts_for_update, strip_managed_block, windows_hosts_template,
    };
    use crate::config::AppConfig;
    use std::collections::HashSet;

    #[test]
    fn strip_managed_block_only_removes_owned_lines() {
        let content = [
            "127.0.0.1 localhost",
            "# >>> linuxdo-accelerator >>>",
            "127.211.73.84 linux.do",
            "# <<< linuxdo-accelerator <<<",
            "1.1.1.1 example.com",
        ]
        .join("\n");

        let stripped = strip_managed_block(&content);
        assert_eq!(stripped, "127.0.0.1 localhost\n1.1.1.1 example.com");
    }

    #[test]
    fn render_managed_hosts_skips_wildcards_and_replaces_old_block() {
        let mut config = AppConfig::default();
        config.hosts_ip = "127.211.73.84".to_string();
        config.hosts_domains = vec![
            "linux.do".to_string(),
            "*.linux.do".to_string(),
            "www.linux.do".to_string(),
        ];

        let original = [
            "127.0.0.1 localhost",
            "# >>> linuxdo-accelerator >>>",
            "127.0.0.1 stale.example",
            "# <<< linuxdo-accelerator <<<",
        ]
        .join("\n");

        let rendered = render_managed_hosts(&original, &config);

        assert!(rendered.contains("127.0.0.1 localhost"));
        assert!(rendered.contains("127.211.73.84 linux.do"));
        assert!(rendered.contains("127.211.73.84 www.linux.do"));
        assert!(!rendered.contains("stale.example"));
        assert!(!rendered.contains("*.linux.do"));
    }

    #[test]
    fn strip_managed_block_keeps_tail_when_end_marker_is_missing() {
        let content = [
            "127.0.0.1 localhost",
            "# >>> linuxdo-accelerator >>>",
            "127.211.73.84 linux.do",
            "1.1.1.1 example.com",
        ]
        .join("\n");

        let stripped = strip_managed_block(&content);
        assert_eq!(stripped, content);
    }

    #[test]
    fn backup_baseline_strips_existing_managed_block() {
        let content = [
            "127.0.0.1 localhost",
            "# >>> linuxdo-accelerator >>>",
            "127.211.73.84 linux.do",
            "# <<< linuxdo-accelerator <<<",
            "1.1.1.1 example.com",
        ]
        .join("\n");

        let backup = backup_baseline_content(&content);
        assert_eq!(backup, "127.0.0.1 localhost\n1.1.1.1 example.com");
    }

    /// 上游 #16：hosts 文件被删掉后，写入流程应自动按默认模板重建它。
    #[test]
    fn read_hosts_for_update_recreates_missing_file() {
        let mut dir = std::env::temp_dir();
        dir.push(format!("linuxdo-hosts-recreate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("hosts");
        assert!(!path.exists());

        let content = read_hosts_for_update(&path).unwrap();

        assert!(path.exists());
        assert_eq!(content, windows_hosts_template());
        assert!(content.contains("127.0.0.1") && content.contains("localhost"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strip_conflicting_host_entries_removes_older_duplicate_host_mappings() {
        let content = [
            "127.0.0.1 localhost",
            "172.66.166.61 linux.do",
            "8.8.8.8 example.com www.linux.do # keep example only",
            "1.1.1.1 untouched.example",
        ]
        .join("\n");
        let managed_hosts = ["linux.do", "www.linux.do"]
            .into_iter()
            .map(str::to_string)
            .collect::<HashSet<_>>();

        let stripped = strip_conflicting_host_entries(&content, &managed_hosts);

        assert!(!stripped.contains("172.66.166.61 linux.do"));
        assert!(stripped.contains("8.8.8.8 example.com # keep example only"));
        assert!(stripped.contains("1.1.1.1 untouched.example"));
    }
}
