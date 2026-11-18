# Gatekeeper 守门人

Gatekeeper 是一个 Windows 桌面工具，管理一台机器上几条互不干扰的网络通道：

- **Claude**：桌面版只走主代理（VPS），断线或直连时由保镖关闭 Claude。这部分来自开源的 [claude-switcher](https://github.com/YOURSJEYO/claude-switcher)。
- **Gemini 和 Antigravity**：走机场的 AI 线路，所有浏览器都能用，登录和聊天在同一个出口。
- **下载**：一个单独的 Edge 走机场的下载线路，不占 VPS 流量。

界面用 Rust 和 egui 编写，单个 exe 约 6 MB，启动时读取系统的微软雅黑，不嵌入字体，也不创建 WebView 缓存。Claude 相关的检查和保护仍由 `engine\` 里的 PowerShell 引擎完成。

![检查员小人](assets/mascot/idle.png)

## 六个页面

| 页面 | 做什么 |
| --- | --- |
| 总览 | 一次检查全部通道，显示每条线路的状态和出口 |
| Claude | 账号 A/B 存档切换、14 项环境检查、保镖开关、防直连、代理客户端选择。检查时检查员小人按结果换表情 |
| Antigravity | 带代理参数启动 Antigravity（不改系统代理），启动后每 15 秒复核一次 |
| Gemini | 检查分流规则、Google 是否同出口、出口地区是否受支持、网页能否连通 |
| 线路 | AI 线路和下载线路：订阅管理、选节点、测速、智能选择、下载浏览器、接入 v2rayN |
| 设置 | 主题、数据目录、诊断报告、引擎修复 |

## 工作方式

```
浏览器、Antigravity ─► v2rayN TUN ─┬─► Claude 进程和其他流量 ─► VPS（主代理）
                                   └─► Google 全家、Antigravity ─► 127.0.0.1:18390 ─┐
下载浏览器 ─────────────────────────────────────────────────────► 127.0.0.1:18391 ─┤
                                                                                    ▼
                                         Gatekeeper 的 mihomo 内核（绑定物理网卡）─► 机场节点
```

- mihomo 内核由计划任务 `GatekeeperLines` 在登录时启动，普通权限。换节点、换订阅都是热切换，不需要重启 v2rayN，Claude 也不会因此被关掉。
- 内核出站绑在物理网卡上，机场流量不经过 v2rayN 的 TUN，不会绕回来。
- Claude 进程规则始终排第一，保镖用同一套核验规则确认这一点。

## 快速开始

1. 下载 Releases 里的 `Gatekeeper.exe`，或者自己编译：`powershell -File tools\install.ps1`。
2. 下载 [mihomo](https://github.com/MetaCubeX/mihomo/releases)，放到 `D:\GatekeeperData\mihomo\mihomo.exe`。
3. 注册保镖：`powershell -File "$env:USERPROFILE\.gatekeeper\register-bodyguard.ps1"`。
4. 写 `%USERPROFILE%\.gatekeeper\proxy-settings.json`。
5. 打开 Gatekeeper，在线路页启动内核、添加订阅。
6. 用 v2rayN 的话，在线路页点“写入新路由”，退出 Claude，在 v2rayN 里重启服务。

每一步的细节见 [下载与安装](docs/install.md)。

## 文档

| 文档 | 内容 |
| --- | --- |
| [下载与安装](docs/install.md) | 系统要求、编译、mihomo、保镖注册、首次运行、更新、卸载 |
| [线路](docs/lines.md) | AI 线路和下载线路、订阅、选节点、下载浏览器、内核守护进程 |
| [Gemini 与 v2rayN 接入](docs/gemini.md) | Gemini 发不出消息的原因、写入新路由、撤销、保护核验 |
| [适配你的环境](docs/adapting.md) | 配置文件字段、写死的路径、端口、节点筛选规则 |
| [常见问题](docs/troubleshooting.md) | 症状、原因和处理办法，日志位置 |

## 目录

| 位置 | 内容 |
| --- | --- |
| `%USERPROFILE%\.gatekeeper` | `Gatekeeper.exe`、PowerShell 引擎、配置和状态文件。`accounts\` 可以是指向数据目录的目录联接 |
| `D:\GatekeeperData` | 数据目录（可用环境变量 `GK_DATA` 改）：账号存档 `accounts\`、内核 `mihomo\`、订阅 `lines\`、下载浏览器 `download-edge\`、下载文件 `downloads\`、v2rayN 备份 `backups\` |

## 仓库结构

| 路径 | 内容 |
| --- | --- |
| `src/` | Rust 源码。`lines.rs` 线路内核，`v2patch.rs` v2rayN 路由改写，`gemini.rs`、`antigravity.rs`、`claude.rs` 各页面的检查，`ui.rs` 界面 |
| `engine/` | PowerShell 引擎：`claude-switch.ps1`（检查与切换）、`claude-bodyguard.ps1`（保镖）、`proxy-runtime.ps1`（代理核验）、`direct-guard.ps1`（防直连）、`antigravity-audit.ps1` 等 |
| `tools/` | `install.ps1` 编译安装，`make-icon.ps1` 生成图标，`screenshot.ps1` 截图 |
| `assets/` | 图标和检查员小人图片 |
| `docs/` | 文档 |

仓库里的 `engine/proxy-runtime.ps1` 不含任何节点指纹，旧分流方式的节点指纹改从环境变量 `GK_AUTHORIZED_NODE_SHA256` 读取。

## 开发

```powershell
cargo test --release
powershell -File tools\install.ps1
```

测试覆盖配置拒绝、启动参数、检查结果解析、Claude 进程识别、Gemini 出口判断、线路配置生成、v2rayN 改写，以及 Rust 与 PowerShell 两份 Google 域名列表是否一致。

命令行参数：

| 参数 | 作用 |
| --- | --- |
| `--page claude\|antigravity\|gemini\|lines\|settings` | 直接打开指定页面 |
| `--theme light\|dark`、`--no-auto-check` | 主题、启动时不自动检查 |
| `--check-antigravity`、`--check-gemini`、`--lines-status` | 在命令行运行检查，输出 JSON |
| `--lines-install` | 注册并启动 `GatekeeperLines` |
| `--lines-daemon` | 线路守护进程（由计划任务调用） |
| `--v2rayn-write` | 写入新路由，等同于线路页的按钮 |
| `--v2rayn-dryrun <guiNDB.db>` | 对数据库副本试改，不碰真实配置 |

## 安全边界

- Gatekeeper 不启动、不关闭、不提权 v2rayN，只改它的数据库，改之前先备份。
- 只有防火墙规则相关的操作会请求管理员权限。
- 订阅地址和节点信息只保存在本机数据目录里。诊断报告只含白名单内的检查结果，IP 和本地路径已脱敏。

## 授权

检查员小人图片由作者提供，说明见 [assets/mascot/NOTICE.md](assets/mascot/NOTICE.md)。仓库目前没有开源许可证。
