# archived — 非 Windows 代码归档

本目录保存的是从 Windows-only 分支中**移除出构建路径**的 Linux / macOS / Android 代码与打包配置，
仅作参考，不参与编译、打包与 CI。合并历史见对应提交与 git log。

## 内容

| 路径 | 说明 |
| --- | --- |
| `src/*.removed.rs` | 从 `src/` 各文件按 `cfg(...)` 条件**逐项剥离**下来的 Linux / macOS / Unix-only 代码块，每段前有 `// ===== removed (original line N, target: ...) =====` 标记 |
| `src/helper_ipc.rs` | 原 Unix 特权辅助进程（Unix domain socket）实现，整个模块不再声明 |
| `packaging/linux`、`packaging/macos` | 原 deb / DMG 打包模板与脚本 |
| `assets/dmg/background.png` | 原 macOS DMG 背景图 |
| `scripts/` | 原 Linux / macOS / Android 启动与打包脚本（`start-linux.sh`、`start-macos.sh`、`build-android-apk.sh`、`build-macos-dmg.sh`、`install_linux_tray_deps.sh`、`run_linuxdo_proxy.sh`、`demergi.js`、`linuxdo_dpi_overrides.json`、`sni_ttl_probe.py`） |

另外，`scripts/` 下四个仅用于 Linux 方案的大体积二进制（`ghostcp-release.zip`、
`linux_do_stable_full.tar.gz`、`linuxdo_h3_proxy_minimal.tar.gz`、`phantomsocks-linuxdo.tar.gz`）
直接从仓库删除以减小体积，仍可从 git 历史取出。
Android 工程（`android/` 目录）同样已整体移除，并已从 CI 删除对应的 APK 构建任务。

## 如何恢复

1. 从本次提交的父提交取回文件，例如：`git show <base-sha>:src/helper_ipc.rs > src/helper_ipc.rs`。
2. 把 `src/*.removed.rs` 中的代码块按其原始行号/位置放回对应源文件；`cfg(...)` 判断条件已经从代码里去掉，
   如果需要重新支持多平台，按原提交里的写法补回 `#[cfg(...)]` 属性即可。
3. 恢复 `Cargo.toml` 中 `[package.metadata.packager]` 的 `deb` / `dmg` / `app` 配置与对应依赖
   （`ksni`、`objc`、Linux 版 `eframe` 特性）。
4. 恢复 `.github/workflows/` 中非 Windows 的构建矩阵与 Android 任务。

> 归档内容不再随上游维护更新，可能出现/对象库 API 变化而无法直接编译。
