#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::env;

use clap::Parser;
use linuxdo_accelerator::cli::{self, Cli};
#[cfg(target_os = "windows")]
use linuxdo_accelerator::platform::prepare_windows_cli_stdio;

fn main() -> anyhow::Result<()> {
    let args: Vec<_> = env::args_os().collect();
    #[cfg(target_os = "windows")]
    prepare_windows_cli_stdio(&args);
    let cli = Cli::parse_from(args);

    // 入口处的错误必须留下可读痕迹：Windows 下 GUI 子系统与提权子进程的
    // stderr 都不可见，用户只能看到"没反应"或"exited with code 1"。
    // （上游 #1 / #9 / #10 / #14 / #18 / #20）
    let config_override = cli.config.clone();
    #[cfg(target_os = "windows")]
    let launched_as_gui = matches!(&cli.command, None | Some(cli::Command::Gui));
    let result = cli::run(cli);
    if let Err(error) = &result {
        let message = format!("{error:#}");
        linuxdo_accelerator::service::log_fatal_error(config_override, &message);
        #[cfg(target_os = "windows")]
        if launched_as_gui {
            linuxdo_accelerator::platform::show_fatal_error_dialog(&format!(
                "启动失败：\n{message}\n\n详细日志已写入 operations.log。"
            ));
        }
    }
    result
}
