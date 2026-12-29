# Changelog

## v0.0.2-rc.1

- 修复进程/PID 与端口状态识别：PID 文件记录进程创建时间，停止和清理前校验身份，避免 Windows 复用 PID 时误杀无关进程；运行状态不再仅凭端口可连接判断。
- 修复 hosts 基线：每次启动且 hosts 干净时重新建立本次会话基线，正常停止不再覆盖用户在两次会话之间新增的 hosts 条目；启动失败会完整回滚 hosts 并清理残留。
- 修复证书生命周期：证书到期前 30 天自动重签，CA / 服务器 CN 变化会触发重签；卸载根证书改为严格检查 PowerShell 错误，并记录已安装 CA 的 CN 以清理旧证书。
- 恢复上游 TLS 证书与握手签名校验，移除全局跳过证书验证的逻辑。
- 新增多线路边缘优选：候选来自当前域名 DoH、厂商域名系统 DNS、Cloudflare 网段抽样和 `edge_candidates` 自定义节点，经 ECH 握手与 `/cdn-cgi/trace` 验证后固定同一出口地址；连续失败后自动重新优选，并保留 DoH 回退路径。
- 非幂等请求（POST/PUT/PATCH/DELETE）不再在多个上游地址间重发；修复复用 HTTP/2 连接失败后的重复请求风险。
- `dns_hosts` 的 IP 覆盖和 HTTP upstream 不再被 ECH 前置检查无条件拒绝；正常域名仍要求 ECH。
- 修复 `cleanup` 可能报告成功但根证书仍在的问题；修复 PowerShell 证书路径 / CN 转义。
- 开机自启计划任务不再设置 72 小时运行上限，避免长期加速在第三天自动结束。
- 运行日志只记录脱敏后的路径，不记录查询字符串和长令牌片段。
- 删除从未生效的 `fake_sni` 配置项；GUI 显示当前优选边缘的地址、地址族、来源和握手耗时。

## v0.0.1-rc.1

- 修复全新安装时 `migrate_config_if_needed` 在配置文件不存在时仍尝试备份，导致 `os error 2` 并静默退出的问题（上游 #18 / #20 / #26）。
- 修复便携版（hash 命名 exe）提示 `failed to locate CLI binary` 的问题；现在当前可执行文件即可作为 CLI 二进制（上游 #21）。
- 窗口关闭按钮（X / Alt+F4 / 任务栏关闭）默认改为缩到托盘，加速在后台继续；设置中可改回直接退出。新增 `close_behavior` 配置项（上游 #12 / #17）。
- 托盘菜单新增“开始加速 / 停止加速”，悬停提示显示当前加速状态。
- 启动失败时会弹出系统错误框，并将错误写入 `operations.log`；端口绑定失败时附带占用端口的进程名与 PID（上游 #1 / #9 / #10 / #14）。
- 修复上游 main 在 Windows 上因缺少非 Unix 版 `unix_process_is_ours` 而无法编译的问题。
- 平台收窄：只维护 Windows 版；Linux / macOS / Android 代码、打包与脚本归档到 `archived/`，CI 与 Release 只构建 Windows。
- README 补充 FAQ，说明 hosts / 回环反代架构的已知限制。
- 升级配置时不再整份重置为默认值：先备份到 `.bak`，能解析的配置保留用户设置、只刷新版本标记；只有损坏到无法解析才退回默认（上游 #5）。
- `hosts` 文件被删除（`os error 2`）时按微软默认模板自动重建，不再直接失败（上游 #16）。
- DoH 端点失败后冷却 60 秒避免重复踩坑；`type=HTTPS` 返回 400/404/405 时给出“该 DoH 可能不支持 HTTPS RR / ECH”的明确提示（上游 #6）。
- 并发 DoH 查询按 (host, record_type) 去重；DoH 缓存与解析缓存加上限（512 条）并淘汰最早过期项。
- 上游响应命中 Cloudflare 质询特征（`cf-mitigated: challenge`，或 403/429/503 + HTML + cf-ray）时记录 `cf challenge detected` 诊断日志（配合上游 #26 排查）。
- 上游建连加入 Happy Eyeballs 风格的 TCP 竞速：前两个候选地址并行建连、谁先连上先用谁，随后只发一次请求（避免重复提交 POST）。
- 新增 `probe-doh` 子命令：逐个探测配置中的 DoH 端点是否支持 DoH JSON API / HTTPS RR，帮助判断 ECH 不可用的原因；HTTP 400/404/405 的提示文案也明确区分了“不支持 JSON API”和“不支持 HTTPS RR”。

## v0.1.15

- 标题栏新增独立的“最小化到托盘”按钮（位于 `-` 与 `X` 左侧），Windows / Linux / macOS 三端均支持。点击后窗口隐藏到系统托盘（不再占用任务栏），单击托盘图标或托盘菜单“打开窗口”即可恢复。原有的 `-` 按钮恢复为常规的“最小化到任务栏/Dock”，不再自动进入托盘。
- 新增 `idcflare.com` 及其子域的支持，与 `linux.do` 统一纳入代理、hosts 和证书管理范围。
- macOS / Linux 新增特权辅助守护进程：首次安装时输入一次密码（macOS LaunchDaemon / Linux systemd service），之后"开始加速/停止加速"不再需要密码。辅助进程通过 Unix domain socket 与 GUI 通信；socket 连接失败时自动回退到原有的提权方式。
- 修复部分 DoH（如私人 DoH `query-dns`）返回 HTTPS/SVCB 记录的 SvcParams 可读格式（如 `1 . alpn=h3,h2 ech=AEX+...`）时解析失败、ECH 配置为空的问题；现在同时兼容 RFC 3597 `\# <长度> <hex>` 与 RFC 9460 SvcParams 展示格式，还原 ECH 强制/可选模式的正常握手。

## v0.1.14

- 修复 Windows 上前端仍在运行时被误判为“前端异常退出”的问题；守护进程现在仅在 UI lease 真正过期或持续缺失后才自动停止。
- 修复 UI lease / 状态文件在 Windows 上的原子替换稳定性，降低共享占用或瞬时文件缺失导致的误判概率。
- 修复 Edge 预发布包内显示的版本号始终停留在 `0.1.12` 的问题；现在会正确显示实际的 edge / release 构建版本。
- 调整 GitHub Actions 的 release / edge 构建流程，把版本号注入到桌面端构建环境中，保持包名、界面显示和发布版本一致。
- macOS 打包流程改为先构建 `.app` 再生成 `.dmg`，并修正 DMG 安装界面的背景布局与图标大小。

## v0.1.10

- 增加桌面端和 Android 端的 TTL-based DoH 缓存，减少重复解析并加快 `linux.do`、`cdn.linux.do`、`cdn3.linux.do`、`ping.linux.do` 等域名的二次访问。
- Android 非 Root 版真机验证通过，`linux.do` 相关 DNS 会继续走自定义 DoH，普通域名仍走系统默认 DNS。
- 修复 Android 停止加速后的状态展示，正常停止后会显示“已停止”，不再误显示“服务已销毁”。
- 版本号更新到 `0.1.10`，Android APK 版本更新到 `0.1.10-android` / `versionCode=3`。

## v0.1.9

- 增加 Android 非 Root 版，基于 Android VPN DNS 接管 `linux.do` 及其子域名，无需 Root、无需安装证书。
- 增加 Android 配置文件落地到用户可直接修改的位置：`/storage/emulated/0/Android/media/io.linuxdo.accelerator.android/linuxdo-accelerator.toml`。
- 增加 Android 快捷磁贴、桌面图标与主界面入口，统一使用 Linux.do 风格图标资源。
- 增加 GitHub Actions Android 构建，自动输出 `arm64-v8a` 和 `x86_64` 两个 APK。
- README 补充 Android 实现方式说明：当前为 DNS 代理接管方案，推荐 Chrome / Edge，系统浏览器和 WebView 兼容性有限，后续可能继续提供 Root 版。
