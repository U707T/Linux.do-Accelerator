use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::autostart;
use crate::config::AppConfig;
use crate::gui;
use crate::service;

#[derive(Debug, Parser)]
#[command(name = "linuxdo-accelerator")]
#[command(about = "linux.do accelerator CLI")]
pub struct Cli {
    #[arg(long)]
    pub config: Option<PathBuf>,

    /// Launch the GUI and immediately start acceleration (used by macOS/Linux auto-start entries)
    #[arg(long)]
    pub autostart: bool,

    #[arg(long, hide = true)]
    pub tray_ready_file: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    Gui,
    InitConfig,
    Setup,
    Run,
    Start,
    Stop,
    Status,
    CleanHosts,
    ApplyHosts,
    BackupHosts,
    RestoreHosts,
    UninstallCert,
    Cleanup,
    /// Register this binary to launch automatically on user login
    EnableAutostart,
    /// Remove the auto-start entry for this binary
    DisableAutostart,
    /// 探测配置里的 DoH 端点是否支持 HTTPS RR（ECH 所需）与普通 A 查询
    ProbeDoh,
    #[command(hide = true)]
    ConfigJson,
    #[command(hide = true)]
    HelperStart,
    #[command(hide = true)]
    HelperStop,
    #[command(hide = true)]
    Daemon,
    #[command(hide = true)]
    PrivilegedHelper,
    #[command(hide = true)]
    TrayShell,
}

pub fn run(cli: Cli) -> Result<()> {
    let auto_start = cli.autostart;
    match cli.command {
        None | Some(Command::Gui) => {
            {
                let config_path = service::init_config(cli.config.clone())?;
                gui::run(config_path, auto_start)?;
            }
        }
        Some(Command::InitConfig) => {
            let config_path = service::init_config(cli.config)?;
            println!("config ready: {}", config_path.display());
        }
        Some(Command::Setup) => {
            service::setup(cli.config)?;
            println!("setup complete");
        }
        Some(Command::Run) => {
            run_async(service::run_foreground(cli.config, false))?;
        }
        Some(Command::Start) => {
            run_async(service::run_foreground(cli.config, true))?;
        }
        Some(Command::Stop) | Some(Command::HelperStop) => {
            service::helper_stop(cli.config)?;
            println!("service stopped");
        }
        Some(Command::Status) => {
            let status = service::status(cli.config)?;
            println!("{}", serde_json::to_string_pretty(&status)?);
        }
        Some(Command::CleanHosts) => {
            service::clean_hosts(cli.config)?;
            println!("hosts cleaned");
        }
        Some(Command::ApplyHosts) => {
            service::apply_hosts_only(cli.config)?;
            println!("hosts applied");
        }
        Some(Command::BackupHosts) => {
            service::backup_hosts(cli.config)?;
            println!("hosts backup ready");
        }
        Some(Command::RestoreHosts) => {
            service::restore_hosts(cli.config)?;
            println!("hosts restored");
        }
        Some(Command::UninstallCert) => {
            service::uninstall_certificate(cli.config)?;
            println!("certificate removed");
        }
        Some(Command::Cleanup) => {
            service::cleanup(cli.config)?;
            println!("cleanup complete");
        }
        Some(Command::EnableAutostart) => {
            let config_path = service::init_config(cli.config)?;
            autostart::enable(&config_path)?;
            println!("autostart enabled");
        }
        Some(Command::DisableAutostart) => {
            autostart::disable()?;
            println!("autostart disabled");
        }
        Some(Command::ProbeDoh) => {
            let paths = service::resolve_paths(cli.config)?;
            let config = AppConfig::load_or_create(&paths.config_path)?;
            run_async(async move {
                let results = crate::proxy::probe_doh_endpoints(&config).await;
                if results.is_empty() {
                    anyhow::bail!("未配置 DoH 端点");
                }
                let mut any_https = false;
                for result in &results {
                    println!("- {}", result.endpoint);
                    println!("    A     : {}", result.a_detail);
                    println!("    HTTPS : {}", result.https_detail);
                    any_https |= result.https_ok;
                }
                if !any_https {
                    anyhow::bail!(
                        "没有支持 HTTPS RR (type=HTTPS) 的 DoH 端点，无法获取 ECH 配置"
                    );
                }
                Ok(())
            })?;
        }
        Some(Command::ConfigJson) => {
            let paths = service::resolve_paths(cli.config)?;
            let config = AppConfig::load_or_create(&paths.config_path)?;
            println!("{}", serde_json::to_string_pretty(&config)?);
        }
        Some(Command::HelperStart) => {
            service::helper_start(cli.config)?;
            println!("service started");
        }
        Some(Command::Daemon) => {
            run_async(service::run_foreground(cli.config, false))?;
        }
        Some(Command::PrivilegedHelper) => {
            anyhow::bail!("privileged-helper is only supported on Unix");
        }
        Some(Command::TrayShell) => {
            {
                let config_path = service::init_config(cli.config)?;
                gui::run_tray_shell(config_path, cli.tray_ready_file)?;
            }
        }
    }

    Ok(())
}

fn run_async<F>(future: F) -> Result<()>
where
    F: std::future::Future<Output = Result<()>>,
{
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(future)
}
