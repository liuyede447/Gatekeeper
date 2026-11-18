# 适配你的环境

Gatekeeper 最初只为一台机器写成，有些路径和节点名是写死的。换一台机器用，按本页逐项检查。

## 配置文件

都放在 `%USERPROFILE%\.gatekeeper`。值不合法时会退回默认值。

### proxy-settings.json

| 字段 | 取值 | 默认 | 说明 |
| --- | --- | --- | --- |
| `provider` | `auto`、`clash`、`v2rayN`、`flclash` | `auto` | 主代理客户端。`auto` 按正在运行的进程识别 |
| `v2rayNRoot` | 目录路径 | 正在运行的 `v2rayN.exe` 所在目录 | v2rayN 的安装目录。线路页的写入路由也读这个值 |
| `localProxyPort` | 1 到 65535 | `0`（不检查） | 主代理的本地 HTTP/SOCKS 端口 |
| `protectionMode` | `auto`、`tun` | `auto` | `tun` 拒绝“应用代理”方式，只认 TUN |
| `publicRoutingMode` | `any`、`global` | `any` | `global` 要求 Xray 内核且最后有一条全部走代理的规则 |
| `directProcessExceptions` | 进程名数组 | 空 | 允许直连的进程，只能从 QQ、微信、腾讯会议这几个固定名字里选，大小写要完全一致 |
| `directDomainExceptions` | `domain:` 开头的域名数组 | 空 | 允许直连的域名，只能从脚本里固定的国内域名表里选 |
| `requiredVpsAddress` | 地址 | 不检查 | 只对 v2rayN 生效：要求只有一个 VLESS + Reality 出站，地址与此一致 |
| `requiredExitIp` | IP | 不检查 | Claude 出口 IP 必须与此完全一致 |

### 其他文件

| 文件 | 内容 |
| --- | --- |
| `controller-settings.json` | Clash Verge / mihomo 的控制接口：`node`（node.exe 路径）、`pipe`、`secret`、`group`（Claude 所用的策略组） |
| `switcher-policy.json` | `timeZoneId`：期望的系统时区，例如 `Pacific Standard Time`。不填时时区检查只给警告 |
| `locale-policy.json` | `mode`：`preserve` 接受任何系统语言；其他值要求 `en-US` |
| `guard-policy.json` | `mode`：`enabled` 或 `paused`。由 Claude 页的保镖开关写入 |
| `accounts-ui.json` | 账号 A/B 的显示名（最多 16 个字）和“只用桌面版”开关。由界面写入 |
| `current.txt` | 当前账号 `A` 或 `B` |

`bodyguard-status.json`、`last-check.txt`、`network-probe-status.json`、`lastip.txt`、`managed-session.json` 等由引擎写入，不要手动编辑。

## 写死的值

| 值 | 位置 | 怎么改 |
| --- | --- | --- |
| `D:\v2rayN-windows-64` | `src/antigravity.rs:16`、`src/v2patch.rs:16`（默认值）、`engine/proxy-runtime.ps1` 的 v2rayN 进程路径、`engine/antigravity-audit.ps1` | 改成你的 v2rayN 目录，或者把 v2rayN 放到这个位置。`v2patch` 会优先读 `proxy-settings.json` 的 `v2rayNRoot` |
| Antigravity 的 `language_server.exe` 路径（`$env:LOCALAPPDATA\Programs\antigravity\...`） | `engine/proxy-runtime.ps1` 的授权进程列表 | Antigravity 装在默认位置时不用改。装在别处就改成实际路径，核验要求和 v2rayN 规则里的进程路径逐字一致 |
| 旧分流方式的节点名 `日本S01 \| IEPL` 和节点指纹 | `engine/proxy-runtime.ps1`、`src/v2patch.rs` | 只在继续用旧方式（v2rayN 里直接放机场节点）时需要。指纹从环境变量 `GK_AUTHORIZED_NODE_SHA256` 读取，不设就不认旧方式 |
| mihomo 路径 `D:\GatekeeperData\mihomo\mihomo.exe` | `engine/antigravity-audit.ps1` | 数据目录不在 D 盘时改这里，否则 Antigravity 核验找不到 18390 的监听进程 |
| Edge 路径 | `src/lines.rs` 的 `edge_exe` | 默认查 `Program Files (x86)` 和 `Program Files` 两处，一般不用改 |
| 美国出口、美国住宅 ASN、GeoId 244 | `engine/claude-switch.ps1` 的环境检查 | Claude 环境检查按美国住宅 IP 设计。在别的地区用，需要改这些检查或接受警告 |

改了 `engine\` 里的脚本，要用 `tools\install.ps1 -Engine` 装进去，再重启保镖（保镖只在启动时载入脚本一次）。仓库里的 `proxy-runtime.ps1` 不带旧分流方式的节点指纹：v2rayN 还在用旧方式（机场节点直接放在 v2rayN 里）时，先给保镖设好环境变量 `GK_AUTHORIZED_NODE_SHA256`，或者先写入新路由并重启 v2rayN 服务，否则保镖重新载入脚本后会关掉 Claude。

```powershell
schtasks /End /TN ClaudeBodyguard
schtasks /Run /TN ClaudeBodyguard
```

重启保镖前先退出 Claude，或者先确认新脚本对当前配置核验通过，否则保镖会关掉 Claude。

## 端口

| 端口 | 用途 | 定义 |
| --- | --- | --- |
| 18390 | AI 线路 | `src/lines.rs` 的 `AI_PORT`，`engine/proxy-runtime.ps1` |
| 18391 | 下载线路 | `src/lines.rs` 的 `DL_PORT` |
| 18399 | mihomo 控制接口 | `src/lines.rs` 的 `API_PORT` |
| 7891 | 旧方式下 v2rayN 给 Antigravity 的第二本地端口 | `src/antigravity.rs`，`engine/antigravity-audit.ps1` |

端口被占用时，三处（Rust、`proxy-runtime.ps1`、`antigravity-audit.ps1`）要一起改。

## 线路的节点筛选

节点筛选写在 `src/lines.rs` 开头，都是正则表达式，匹配节点名：

| 常量 | 作用 | 当前值 |
| --- | --- | --- |
| `AI_REGIONS` | AI 线路下拉框列出哪些节点 | `日本\|新加坡\|台湾\|美国\|JP\|SG\|TW\|US\|...` |
| `AI_EXCLUDE` | AI 线路排除哪些节点 | `下载\|0\.01\|免费\|剩余\|到期\|过期\|官网\|流量\|重置` |
| `AI_AUTO` | AI 自动组从哪些节点里选最快的 | `日本\|JP\|Japan` |
| `DL_AUTO` | 下载自动组从哪些节点里选 | `IEPL` |
| `DL_AUTO_EXCLUDE` | 下载自动组排除哪些节点 | `x2\|x1\.5\|下载\|剩余\|...` |
| `DL_EXCLUDE` | 下载线路下拉框排除的信息条目 | `剩余\|到期\|过期\|官网\|流量\|重置` |

你的机场节点叫 “🇯🇵 Tokyo 01” 这类名字时，`AI_AUTO` 已经能匹配 `JP`/`Japan` 以外的写法吗？不能的话加上 `Tokyo\|东京`。下载自动组也一样：机场没有 IEPL 节点，就把 `DL_AUTO` 改成你测过最快的那一类（例如 `专线\|IPLC`）。改完重新编译安装，内核会在下次启动时用新配置。

`REJECT_ALWAYS` 和 `REJECT_DL` 是两条线路拒绝的域名。Claude 和 OpenAI 的域名必须留在 `REJECT_ALWAYS` 里：它们一旦从机场出去，就和 Claude 的主代理出口不一致了。

## Gemini 支持的地区

`src/gemini.rs` 的 `UNSUPPORTED` 列出 Gemini 不开放的国家和地区代码。Google 的支持列表变了就改这里。AI 线路的地区筛选 `AI_REGIONS` 也要跟着调整。

## 改 Google 域名列表

v2rayN 里交给 AI 线路的域名在两处定义，必须逐项一致：

- `src/v2patch.rs` 的 `DOMAINS`
- `engine/proxy-runtime.ps1` 的 `Get-GatekeeperAiDomains`

`cargo test` 会比对仓库里的 `engine/proxy-runtime.ps1`，装过的话也比对已安装的那份。改完：

1. `tools\install.ps1 -Engine`；
2. 线路页点“写回旧路由”，再点“写入新路由”，让 v2rayN 数据库里的规则用上新列表；
3. 退出 Claude，在 v2rayN 里重启服务。

## 不用 v2rayN

线路功能本身（18390、18391 两个入口、下载浏览器）不依赖 v2rayN，任何客户端都能用：把 Google 域名分到 `127.0.0.1:18390` 的 SOCKS5 出站即可。但“写入新路由”只会改 v2rayN；Clash Verge Rev 和 FlClash 需要手动加规则。注意 `proxy-runtime.ps1` 对 mihomo 客户端要求前 20 条规则都指向 Claude 所用的策略组，新规则要放在后面。
