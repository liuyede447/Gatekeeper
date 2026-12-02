<h1 align="center">Gatekeeper 守门人</h1>

<p align="center">
  一台 Windows 电脑上同时跑几条代理线路，各走各的出口，互不干扰。<br>
  A Windows desktop app that keeps Claude, Google AI and downloads on separate proxy lines.
</p>

<p align="center">
  <a href="https://github.com/liuyede447/Gatekeeper/releases"><img src="https://img.shields.io/github/v/release/liuyede447/Gatekeeper?style=flat-square" alt="release"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078d4?style=flat-square" alt="platform">
  <img src="https://img.shields.io/badge/Rust-egui-dea584?style=flat-square" alt="Rust egui">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-blue?style=flat-square" alt="AGPL-3.0"></a>
</p>

<table align="center">
  <tr>
    <td align="center"><img src="assets/mascot/idle.png" width="110" alt="idle"><br><sub>待命</sub></td>
    <td align="center"><img src="assets/mascot/scan.png" width="110" alt="scan"><br><sub>检查中</sub></td>
    <td align="center"><img src="assets/mascot/low.png" width="110" alt="low"><br><sub>低风险</sub></td>
    <td align="center"><img src="assets/mascot/medium.png" width="110" alt="medium"><br><sub>中风险</sub></td>
    <td align="center"><img src="assets/mascot/high.png" width="110" alt="high"><br><sub>高风险</sub></td>
  </tr>
</table>
<p align="center"><sub>Claude 页检查时，检查员小人会按检查结果换表情。</sub></p>

## 它解决什么问题

只开一个代理客户端时，所有流量挤在同一个出口上：Claude 需要稳定的专用 VPS，Gemini 和 Antigravity 需要受支持地区的出口，下载大文件又不想占 VPS 流量。Gatekeeper 把这三类流量分开管理：

| 通道 | 走哪里 | Gatekeeper 做什么 |
| --- | --- | --- |
| **Claude 桌面版** | 主代理（你的 VPS） | 14 项环境检查；代理断开或出现直连时，保镖自动关闭 Claude；防直连防火墙规则；账号 A/B 存档切换 |
| **Gemini / Antigravity** | 机场的 AI 线路 | 所有浏览器都能用，登录和聊天在同一个出口；检查出口地区是否受支持；Antigravity 带代理参数启动，每 15 秒复核一次 |
| **下载** | 机场的下载线路 | 单独的一个 Edge 浏览器走下载线路，不占 VPS 流量 |

单个 exe 约 8 MB，界面用 Rust + egui 编写，不嵌入字体，也不创建 WebView 缓存。

## 功能一览

| 页面 | 功能 |
| --- | --- |
| **总览** | 一键检查全部通道，显示每条线路的状态和出口 |
| **Claude** | 账号 A/B 存档切换、14 项环境检查、保镖开关、防直连、代理客户端选择 |
| **Antigravity** | 带代理参数启动（不改系统代理），启动后定时复核 |
| **Gemini** | 检查分流规则、Google 是否同出口、出口地区是否受支持、网页能否连通 |
| **线路** | 订阅管理、选节点、测速、智能选择、下载浏览器、一键接入 v2rayN |
| **设置** | 主题切换、数据目录、诊断报告（IP 和本地路径已脱敏）、引擎修复 |

支持的主代理客户端：v2rayN（Xray / sing-box，TUN 模式）、Clash Verge Rev、FlClash。

## 工作原理

```mermaid
flowchart LR
    B["浏览器 / Antigravity"] --> T["v2rayN TUN"]
    T -->|"Claude 进程和其他流量"| V["VPS 主代理"]
    T -->|"Google、Antigravity"| P1["127.0.0.1:18390"]
    D["下载用 Edge"] --> P2["127.0.0.1:18391"]
    P1 --> M["Gatekeeper 的 mihomo 内核<br>绑定物理网卡"]
    P2 --> M
    M --> A["机场节点"]
```

- mihomo 内核由计划任务 `GatekeeperLines` 在登录时以普通权限启动。换节点、换订阅都是热切换，不用重启 v2rayN，Claude 也不会被关掉。
- 内核出站绑定物理网卡，机场流量不经过 v2rayN 的 TUN，不会绕回来。
- Claude 进程规则始终排在第一位，保镖用同一套核验规则确认这一点。

## 快速开始

**需要准备**：Windows 10/11 64 位、微软商店版 Claude 桌面版、一个主代理客户端（上面三选一，只开一个）、机场订阅（Clash / mihomo 格式），以及单独下载的 [mihomo](https://github.com/MetaCubeX/mihomo/releases)。

**1. 安装程序**

从 [Releases](https://github.com/liuyede447/Gatekeeper/releases) 下载 `Gatekeeper.exe`，再下载本仓库（Code → Download ZIP），把 exe 和 `engine\` 里的全部文件一起放进 `%USERPROFILE%\.gatekeeper`。

也可以自己编译（需要 Rust stable 和 Visual Studio Build Tools），脚本会先跑测试再安装：

```powershell
git clone https://github.com/liuyede447/Gatekeeper.git
cd Gatekeeper
powershell -ExecutionPolicy Bypass -File tools\install.ps1
```

**2. 放好 mihomo**

下载 `mihomo-windows-amd64-<版本>.zip`，解压后改名为 `mihomo.exe`，放到 `D:\GatekeeperData\mihomo\`。没有 D 盘或想换位置，设置环境变量 `GK_DATA`。

**3. 注册保镖**

```powershell
powershell -ExecutionPolicy Bypass -File "$env:USERPROFILE\.gatekeeper\register-bodyguard.ps1"
```

**4. 写配置**

在 `%USERPROFILE%\.gatekeeper\proxy-settings.json` 里写最小配置（以 v2rayN 为例）：

```json
{
  "provider": "v2rayN",
  "v2rayNRoot": "D:\\v2rayN-windows-64",
  "protectionMode": "tun"
}
```

**5. 打开使用**

1. 双击 `Gatekeeper.exe`，总览页会自动检查一遍。
2. Claude 页点“检查环境”，按提示修正不通过的项。
3. 线路页点“启动线路内核”，添加订阅，点“更新全部订阅”。
4. 用 v2rayN 的话，在线路页点“写入新路由”，退出 Claude，在 v2rayN 里重启服务，所有浏览器里的 Gemini 就能用了。

每一步的细节和卸载方法见 [下载与安装](docs/install.md)。

> [!IMPORTANT]
> Gatekeeper 最初是为一台机器写的，v2rayN 目录等少数路径有默认值。换到自己的电脑上，先看一遍 [适配你的环境](docs/adapting.md)。

## 文档

| 文档 | 内容 |
| --- | --- |
| [下载与安装](docs/install.md) | 系统要求、编译、mihomo、保镖注册、首次运行、更新、卸载 |
| [线路](docs/lines.md) | AI 线路和下载线路、订阅、选节点、下载浏览器、内核守护进程 |
| [Gemini 与 v2rayN 接入](docs/gemini.md) | Gemini 发不出消息的原因、写入新路由、撤销、保护核验 |
| [适配你的环境](docs/adapting.md) | 配置文件字段、写死的路径、端口、节点筛选规则 |
| [常见问题](docs/troubleshooting.md) | 症状、原因和处理办法，日志位置 |

## 命令行

| 参数 | 作用 |
| --- | --- |
| `--page claude\|antigravity\|gemini\|lines\|settings` | 直接打开指定页面 |
| `--theme light\|dark`、`--no-auto-check` | 主题；启动时不自动检查 |
| `--check-antigravity`、`--check-gemini`、`--lines-status` | 在命令行运行检查，输出 JSON |
| `--lines-install` | 注册并启动 `GatekeeperLines` |
| `--v2rayn-write` | 写入新路由，等同于线路页的按钮 |
| `--v2rayn-dryrun <guiNDB.db>` | 对数据库副本试改，不碰真实配置 |

## 安全边界

- 不启动、不关闭、不提权 v2rayN，只改它的数据库，改之前先备份，可以一键写回。
- 只有防火墙规则相关的操作会请求管理员权限。
- 订阅地址和节点信息只保存在本机数据目录里，界面里以密码形式显示。
- 仓库里的 `engine/proxy-runtime.ps1` 不含任何节点指纹，旧分流方式的指纹从环境变量 `GK_AUTHORIZED_NODE_SHA256` 读取。

## 开发

```powershell
cargo test --release
```

测试覆盖配置拒绝、启动参数、检查结果解析、Claude 进程识别、Gemini 出口判断、线路配置生成、v2rayN 改写，以及 Rust 与 PowerShell 两份 Google 域名列表是否一致。

| 路径 | 内容 |
| --- | --- |
| `src/` | Rust 源码：`lines.rs` 线路内核，`v2patch.rs` v2rayN 路由改写，`gemini.rs` / `antigravity.rs` / `claude.rs` 各页检查，`ui.rs` 界面 |
| `engine/` | PowerShell 引擎：`claude-switch.ps1` 检查与切换，`claude-bodyguard.ps1` 保镖，`proxy-runtime.ps1` 代理核验，`direct-guard.ps1` 防直连 |
| `tools/` | `install.ps1` 编译安装，`screenshot.ps1` 窗口截图 |

## 致谢与许可

- Claude 保护部分（`engine/` 里的检查、切换与保镖）来自 [YOURSJEYO/claude-switcher](https://github.com/YOURSJEYO/claude-switcher)，该项目使用 AGPL-3.0，本项目随之采用 [AGPL-3.0](LICENSE)。
- 线路内核使用 [MetaCubeX/mihomo](https://github.com/MetaCubeX/mihomo)，需单独下载，仓库不附带。
- 界面基于 [egui / eframe](https://github.com/emilk/egui)。
- 检查员小人图片由作者提供，说明见 [assets/mascot/NOTICE.md](assets/mascot/NOTICE.md)。
