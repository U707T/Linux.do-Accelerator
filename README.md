# Linux.do Accelerator

<div align="center">
  <img src="./assets/icons/128x128.png" alt="Linux.do Accelerator" width="88" />
  <h1>Linux.do Accelerator</h1>
  <p>一个原生 Rust 的 <code>linux.do</code> 专属加速器（Windows 桌面端），提供 <b>CLI + 桌面 GUI</b> 双形态。</p>

  <p>
    <img alt="Rust" src="https://img.shields.io/badge/Rust-Native-orange?style=flat-square" />
    <img alt="Platform" src="https://img.shields.io/badge/Platform-Windows-1f6feb?style=flat-square" />
    <img alt="Package" src="https://img.shields.io/badge/Package-EXE-2da44e?style=flat-square" />
    <img alt="Mode" src="https://img.shields.io/badge/Mode-CLI%20%2B%20Desktop-6f42c1?style=flat-square" />
  </p>

  <p>
    <a href="./CHANGELOG.md">更新日志 / Changelog</a>
  </p>
</div>
<p align="center">
  <img src="https://github.com/user-attachments/assets/cdb6c97f-1dcb-4585-97f9-6f96f2bda0f5" alt="Linux.do Accelerator GUI Preview" width="480" />
</p>

<p align="center">
  <img src="./docs/images/gui-preview.png" alt="Linux.do Accelerator GUI Preview" width="480" />
</p>

## Star History

[![Star History Chart](https://api.star-history.com/svg?repos=U707T%2FLinux.do-Accelerator&type=Date)](https://www.star-history.com/#U707T/Linux.do-Accelerator&Date)

> **平台说明**：当前仓库只维护 **Windows** 桌面端。原项目的 Linux / macOS / Android 代码与打包配置已归档到 [`archived/`](./archived/)，CI 与 Release 只构建 Windows（x64 / arm64）。相关历史见 CHANGELOG 与 git 记录。

## Overview

`linuxdo-accelerator` 的目标很直接：

- 一键生成并安装本地根证书
- 一键写入和清理 `hosts`
- 本地监听 `127.211.73.84:80/443`
- 为 `linux.do`、`idcflare.com` 及其子域提供本地接管和转发
- 同时支持脚本场景下的 `CLI`，以及普通用户可双击使用的桌面 GUI
- 关闭窗口默认缩到托盘，加速在后台继续运行

## Why This Exists

相信大多佬友都是用梯子访问论坛的，但看之前的[我的帖子](https://linux.do/t/topic/1763604/21)和这个[帖子](https://linux.do/t/topic/1761457/63)，`linux.do` 实际上是被 `SNI` 阻断的。运营商检测到 `linux.do` 的 `SNI` 后，会直接发出 `RST` 包，导致连接被重置。

类似 [`steamcommunity302`](https://www.dogfight360.com/blog/18682/)、`Watt Toolkit`、`dev-sidecar` 这类项目，很多是通过 `SNI` 伪造来解决问题。但 `linux.do` 运行在 Cloudflare 上，而 Cloudflare 不支持这套 `SNI` 伪造方案，所以这条路走不通。

至少以目前这个项目的验证结果来看，直接依赖传统 `SNI` 伪造并不现实。

对 `linux.do` 来说，比较可行的办法是通过 `ECH` 对 `SNI` 进行加密，从而绕过运营商的阻断。但问题又来了：运营商会拦截 `linux.do` 正常 DNS 返回里的 `ECH key`，导致浏览器拿不到密钥，自然也就无法完成 `ECH`。

这也是这个项目存在的原因。

- 通过私人 `DoH` 获取可用的 `ECH key`
- 支持在配置文件中填入多个 `DoH`
- 支持缓存，避免每次都重新解析
- 避免把私人 `DoH` 配成系统全局，减少额外负载
- 目前测试可在 `IPv6` 网络环境下加速 `linux.do`
- 同时支持 `idcflare.com` 及其子域的加速

几个关键点：

- 项目可以无需梯子一键加速 `linux.do`
- 默认内置的是秦始皇的 `DoH`，同时也支持你自己配置多个私人 `DoH`
- 项目所有流量都在本地处理，没有任何第三方服务器转发
- 需要安装系统证书，并会监听 `127.211.73.84` 上的 `80/443` 端口
- 理论上也支持其他被阻断、但支持 `ECH` 的网站，不过这类站点很少

如有 bug，欢迎反馈和 PR。

## Highlights

- 原生 Rust 实现，不依赖 Node 运行时
- GUI 与后台代理逻辑分离，窗口关闭或最小化后后台仍可继续工作
- 关闭窗口默认缩到托盘（可在设置中改为直接退出），托盘菜单支持开始/停止加速
- 支持系统提权，适合证书安装、`hosts` 写入和 `127.211.73.84:80/443` 低端口监听
- 配置项集中在单个 `linuxdo-accelerator.toml`
- 首次运行不再因配置文件缺失而静默崩溃；启动失败会弹出错误框并写入 `operations.log`
- 端口被占用时会提示占用端口的进程名与 PID
- 多线路边缘优选：从 DoH、系统 DNS 厂商域名、Cloudflare 网段和自定义节点收集候选，经 ECH 与 `/cdn-cgi/trace` 验证后固定同一出口

## 多线路边缘优选

默认开启 `edge_pool = true`。加速启动后，程序在后台做一轮本地优选，不阻塞首次监听：

1. **收集候选**：当前域名的 DoH 结果、`www.visa.com.*` / `openai.com` 等托管在 Cloudflare 的厂商域名（系统 DNS）、Cloudflare 公布网段抽样，以及 `edge_candidates` 中的自定义 IP / 域名。
2. **验证**：对候选并发发起带 ECH 的 TLS 握手，内层 SNI 为目标站，请求 `/cdn-cgi/trace`，只有响应里 `h=<目标站>` 的节点才算通过。只看 TCP 能连上是不够的。
3. **固定出口**：最快节点会成为赢家，`linux.do`、`*.linux.do`、`idcflare.com` 等被接管域名共用它，并且只回退到同一地址族的地址。这样 Cloudflare 看到的出口 IP 不会在请求之间悄悄变化，减少验证循环和掉登录。
4. **失败切换**：赢家在 60 秒内累计失败 2 次会解除固定，后台重新优选；优选失败或没有可用节点时，自动回退到当前域名 DoH 返回的地址。

`edge_node` 仍然是严格固定单个地址；`edge_candidates` 只作为候选池，程序会选其中能通过验证且最快的节点。把 `edge_pool` 设为 `false` 可以完全退回原来的 DoH 解析路径。自定义节点只保存在本机配置，不会上传；优选过程不会发送 Cookie、令牌或页面内容。

## GUI

桌面端默认提供：

- `开始加速 / 停止加速`
- `恢复 hosts / 彻底恢复原始状态`
- 标题栏三个窗口控件（从左到右）：`↧` 最小化到托盘、`-` 最小化到任务栏、`X` 关闭
- 状态与最近操作日志展示
- 当前上游、DoH、证书和域名接管范围预览
- 配置和关于面板

窗口行为：

- `X`、`Alt+F4`、任务栏“关闭窗口”默认**缩到托盘**，加速在后台继续；
- 可在「详情与设置 → 关闭窗口行为」里取消勾选，改为直接退出（对应配置项 `close_behavior = "exit"`）；
- 托盘菜单包含 `打开窗口 / 开始加速 / 停止加速 / 退出程序`，悬停提示显示当前状态；
- 托盘菜单的「退出程序」始终是直接退出。

## 合规说明

本项目定位为本地网络接管与调试工具，主要在用户自己的设备上完成以下操作：

- 本地监听指定回环地址和端口
- 本地生成或安装证书，用于本机 HTTPS 接管测试
- 按配置文件对指定域名进行 DNS / hosts / 本地代理处理

本项目不提供境外代理服务器、中转节点或专用传输通道，不自建国际通信出入口，也不承诺可用于绕过任何地区、网络或平台的访问控制要求。用户访问目标站点时，相关网络连接仍依赖用户现有网络服务提供者提供的通信链路。

用户应自行确认其使用场景符合所在地法律法规、平台规则和单位内部制度。请勿将本项目用于任何违法违规用途；如用于企业、组织或公开分发场景，建议事先咨询专业律师或合规顾问。

## Quick Start

初始化默认配置：

```powershell
cargo run --bin linuxdo-accelerator -- init-config
```

准备证书和 `hosts`（需要管理员权限）：

```powershell
cargo run --bin linuxdo-accelerator -- setup
```

仅准备 `hosts` 规则：

```powershell
cargo run --bin linuxdo-accelerator -- apply-hosts
```

手动确保首次 `hosts` 基线备份存在：

```powershell
cargo run --bin linuxdo-accelerator -- backup-hosts
```

恢复到首次接管前的 `hosts` 完整备份：

```powershell
cargo run --bin linuxdo-accelerator -- restore-hosts
```

> `backup-hosts` 默认只创建**首次基线备份**，不会覆盖已有备份；每次启动时如果 `hosts` 是干净的，会自动重新建立本次会话的基线，避免沿用旧快照。
> `clean-hosts` / `restore-hosts` 仅适合在加速服务已停止时使用；
> 如果目标是“尽量完整回到初始状态”，优先使用 `cleanup`。

前台直接启动：

```powershell
cargo run --bin linuxdo-accelerator -- start
```

停止后台加速：

```powershell
cargo run --bin linuxdo-accelerator -- stop
```

查看当前状态：

```powershell
cargo run --bin linuxdo-accelerator -- status
```

直接打开 GUI：

```powershell
cargo run --bin linuxdo-accelerator
```

探测配置里的 DoH 端点是否支持 HTTPS RR / ECH（不启动加速）：

```powershell
cargo run --bin linuxdo-accelerator -- probe-doh
```

输出会分别给出每个端点的 `A` 与 `HTTPS` 查询结果；没有任何端点支持 HTTPS RR 时命令返回非零退出码。

## Configuration Paths

默认情况下，程序只使用一个主配置文件 `linuxdo-accelerator.toml`。

| 平台 | 主配置文件 | 运行状态目录 | 证书目录 |
| --- | --- | --- | --- |
| Windows | `%APPDATA%\linuxdo\linuxdo-accelerator\config\linuxdo-accelerator.toml` | `%LOCALAPPDATA%\linuxdo\linuxdo-accelerator\data\runtime` | `%LOCALAPPDATA%\linuxdo\linuxdo-accelerator\data\certs` |

如果显式指定：

```powershell
linuxdo-accelerator --config C:\path\to\linuxdo-accelerator.toml
```

程序会改用该配置文件；对应的 `runtime` 和 `certs` 目录也会优先跟着这个配置目录走。
`runtime` 目录中还会保存 `hosts.backup` 与 `hosts.backup.json`，用于完整恢复首次接管前的
`hosts` 内容与原始文件属性。
此外还会写入 `operations.log`，记录启动、停止、恢复和清理等关键操作结果，便于排查问题。
启动失败（含提权子进程失败）的原因也会写入这里。

## Config Example

```toml
listen_host = "127.211.73.84"
hosts_ip = "127.211.73.84"
http_port = 80
https_port = 443
upstream = "https://linux.do"
proxy_domains = ["linux.do", "www.linux.do"]
certificate_domains = ["linux.do", "www.linux.do", "*.linux.do"]
ca_common_name = "Linux.do Accelerator Root CA"
server_common_name = "linux.do"
# 关闭窗口时的行为："tray"（默认，缩到托盘，后台继续加速）或 "exit"（直接退出）
close_behavior = "tray"
# 多线路边缘优选；设为 false 则只用当前域名 DoH 返回的地址
edge_pool = true
# 额外候选边缘，元素可以是 IP 或域名
edge_candidates = []
```

当前项目把以下内容统一放在同一个配置文件中：

- DoH 上游
- 接管域名列表
- 证书 SAN 域名列表
- 监听地址和端口
- 关窗行为（缩到托盘 / 直接退出）
- 多线路边缘优选与自定义候选节点

`upstream` 的协议和端口用于决定如何连接上游；`Host`、SNI 和 ECH 内层名称始终跟随浏览器请求的域名。修改 `upstream` 的主机名或路径不会把请求改写到另一个站点，这避免本地接管后出现证书域名与目标站点不一致。

默认监听地址和 hosts 回环地址使用 `127.211.73.84`，而不是 `127.0.0.1`，这样可以尽量减少与其他只占用 `127.0.0.1` 的本地代理/抓包/加速软件冲突。

## Binaries

项目当前只包含一个统一可执行文件：

- `linuxdo-accelerator.exe`
  - 默认直接打开桌面 GUI
  - 传入命令参数后作为 CLI 使用
  - 负责 `setup / apply-hosts / backup-hosts / restore-hosts / start / stop / status / gui` 等命令
  - Windows 下打包为可双击启动的 `.exe`
  - 便携版（filename 带 hash 的裸 exe）同样可以正常工作，不再要求文件名必须是 `linuxdo-accelerator.exe`

## Packaging

项目使用 [`cargo-packager`](https://github.com/crabnebula-dev/cargo-packager)，打包配置直接写在 [`Cargo.toml`](./Cargo.toml) 的 `[package.metadata.packager]` 下：

- Windows：`NSIS .exe`，同时输出 `x64` 和 `arm64` 两个变体

本地打包：

```powershell
cargo install cargo-packager --locked
cargo packager --release
```

## GitHub Actions

- Windows x64：生成 `x64 NSIS .exe`
- Windows ARM：生成 `arm64 NSIS .exe`

相关工作流见：

- [`.github/workflows/build-release.yml`](./.github/workflows/build-release.yml)
- [`.github/workflows/publish-edge-pre-release.yml`](./.github/workflows/publish-edge-pre-release.yml)
- [`.github/workflows/pr-ci.yml`](./.github/workflows/pr-ci.yml)

`pr-ci.yml` 只在 `windows-latest` 上运行 `cargo test --release --locked --lib` 与二进制构建。

## Current Scope

当前定位仍然比较明确：

- 站点专属本地接管，不是系统全局代理
- 以 `HTTP / HTTPS` 为主
- 侧重 `linux.do`、`idcflare.com` 及其关联域名
- Windows 桌面端

## Development Notes

本项目已经完成并验证过的关键点：

- Windows 托盘恢复、图标打包和无黑框提权
- 证书、`hosts` 和运行状态文件统一管理
- 首次启动（空配置目录）不再崩溃
- 关闭窗口默认缩到托盘，加速在后台继续
- 托盘菜单可开始/停止加速，悬停提示显示状态

## Hosts Safety Notes

- 首次写入系统 `hosts` 前，会在 `runtime` 目录自动创建完整备份
- `clean-hosts` 只删除 `linuxdo-accelerator` 自己维护的 marker block
- `restore-hosts` 会用当前保存的完整备份覆盖 `hosts`；备份会在下次启动且 `hosts` 干净时重新建立，因此正常停止后执行它仍能回到上次会话前的状态
- `cleanup` 会优先尝试恢复首次接管前的完整备份；如果完整备份缺失、损坏、状态异常或恢复失败，会退化为仅清理 marker block；遇到损坏 / 异常备份时还会顺带清掉失效备份，避免后续继续卡在错误状态
- Windows 下会在写入前自动处理 `hosts` 的只读属性，并在写入后恢复原始文件属性
- Windows 下对 `hosts` 原子替换增加了共享冲突重试，降低杀软 / 系统进程短暂占用导致的恢复失败概率
- 当前恢复范围以 `hosts` 内容与常见文件属性为主，不额外恢复自定义 ACL / owner

## FAQ / 已知限制

### 为什么开启加速后，某个 App 无法访问？

本项目的接管方式只有 **`hosts`（域名 → 回环 IP）+ 本地 80/443 反代**，因此：

- 只对配置里列出的域名生效；
- 如果那个 App 使用 IP 直连、自己的 DNS / DoH、或自带代理，hosts 不会改变它的解析结果；
- 如果它解析到了 `127.211.73.84`，但也只监听 80/443，那么非 HTTP(S) 协议会失败；
- 无法按“进程”或“URL”排除，因为 hosts 本身不支持。

如遇此类问题，可以临时把不想要的域名从 `proxy_domains` / `hosts_domains` 中移除后再重启加速。

### 和 Steam++ 等 hosts 模式的加速工具冲突怎么办？

两个工具都会改写同一份 `hosts`，会互相覆盖。请**先停止另一方**，再启动本程序；停止本程序时再恢复 `hosts`。

### 关闭窗口后加速没了？

旧版本里确实如此。现在默认 `X` / `Alt+F4` 会缩到托盘（加速继续），并在设置里提供“直接退出”的选项。若你改成了 `exit`，或在托盘里点了「退出程序」，加速会随程序退出。

### 端口 80/443 被占用

启动失败时日志会写明占用端口的进程（例如 `端口 80 被 xxx.exe（PID 1234）占用`）。常见占用者：IIS / World Wide Web Publishing 服务、其他本地代理/加速器、旧的本程序进程。停止占用方后重试，或修改配置中的 `http_port` / `https_port`。

### 当前走的是哪条线路？

GUI 的「详情与设置」会显示自动优选出的当前边缘 IP、地址族、来源和握手耗时。想固定到某个实测可用的地址，可以把 `edge_node` 设为该 IP 或域名；想给自动优选增加候选，使用 `edge_candidates = ["104.16.x.x", "edge.example.com"]`。自定义候选必须是 Cloudflare 网段内的地址。

### 我用的 DoH 返回 400 / 不支持 ECH

并非所有 DoH 都支持 `type=HTTPS` 查询（例如 `223.5.5.5` 的阿里 DoH 只支持 A/AAAA）。本项目依赖 HTTPS RR 里的 ECH 配置，请使用支持 HTTPS RR 的 DoH。遇到 400 时先换一个 DoH 端点。

失败的 DoH 端点会被暂时跳过 60 秒再自动重试，不会每个请求都去撞一次坏端点；
日志里会出现 `returned HTTP 400 for type=HTTPS` 或 `failed recently, cooling down` 之类的提示。
也可以用 `linuxdo-accelerator probe-doh` 直接检测配置里的端点：`400/404/405` 通常说明该地址
不支持 DoH JSON API（`application/dns-json`），而不是项目本身出错。

### 升级后配置会被覆盖吗？

不会。升级时会先把旧配置备份到 `linuxdo-accelerator.toml.bak`，只要配置还能解析就保留你的设置，只刷新版本标记；只有在配置文件损坏到无法解析时才会退回默认配置（此时 `.bak` 里是升级前的内容）。

### 日志里出现 `cf challenge detected` 是什么？

说明上游返回了 Cloudflare 质询相关的响应（`cf-mitigated: challenge`，或 403/429/503 的 HTML 且带 `cf-ray`）。这通常表示当前出口被 Cloudflare 要求验证；日志会带上 `cf-ray`、状态码和 content-type 供排查。如果浏览器卡在验证循环，请把 `operations.log` 中这一行附在反馈里。

### 启动失败 / 没有任何界面

现在启动失败会弹出系统错误框，同时把原因写入 `runtime\operations.log`。反馈问题时请附上该日志。

### 为什么没有 Linux / macOS / Android 版了？

本仓库当前只维护 Windows 端；原平台代码与打包脚本已归档在 [`archived/`](./archived/) 目录，仅作参考，不参与构建。如有需要可以基于归档自行恢复。

## Inspirations

- [docmirror/dev-sidecar](https://github.com/docmirror/dev-sidecar)
- [`steamcommunity302`](https://www.dogfight360.com/blog/18682/)
