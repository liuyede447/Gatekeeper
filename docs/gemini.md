# Gemini 与 v2rayN 接入

## 症状：Gemini 能打开，却发不出消息

Gemini 只有在 Google 看到整个会话（登录、人机验证、设备校验和聊天请求）都来自同一个受支持地区时，才会正常回复。常见的错误配置是只把 `gemini.google.com` 分到机场，`accounts.google.com`、`www.google.com/recaptcha`、`*.clients6.google.com`、`gstatic.com` 仍走主代理。这样聊天请求从日本出去，登录和验证从美国出去，页面能打开，发送却失败。

另外 Gemini 不对中国大陆、香港、澳门、俄罗斯等地区开放（完整列表见 `src/gemini.rs` 的 `UNSUPPORTED`），出口在这些地区时也会失败。

Gatekeeper 的 Gemini 页会检查四项：

| 检查项 | 内容 |
| --- | --- |
| 分流规则 | `gemini.google.com` 是否对所有程序（不限入口）分到了机场线路 |
| Google 同出口 | 登录、人机验证所用的 `google.com`、`gstatic.com`、`googleapis.com` 是否和 Gemini 在同一条规则里 |
| 出口地区 | 线路出口 IP 所在国家是否受支持 |
| 网页连通 | 像浏览器一样经 TUN 访问 Gemini 3 次 |

## 修复：把 Google 全家交给 AI 线路

“线路”页底部的“写入新路由”会修改 v2rayN 当前启用的路由：

1. 新建一个 SOCKS 节点 `Gatekeeper-AI`，指向 `127.0.0.1:18390`。它的订阅 ID 为空，更新订阅时不会被删掉。
2. Antigravity 进程规则改指 `Gatekeeper-AI`。
3. Gemini 域名规则改指 `Gatekeeper-AI`，域名扩大到 Google 全家（见下表）。
4. 删掉原来只对 7891 入口生效的那条规则。7891 入口本身保留。

| 域名 | 用途 |
| --- | --- |
| `gemini.google.com`、`google.com`、`googleapis.com` | Gemini、登录、接口 |
| `gstatic.com`、`googleusercontent.com`、`ggpht.com` | 静态资源、头像、上传的文件 |
| `recaptcha.net` | 人机验证 |
| `google.dev`、`antigravity.google`、`withgoogle.com` | 开发者站点、Antigravity |
| `gvt1.com`、`gvt2.com` | Google 下载 CDN |
| `googletagmanager.com`、`google-analytics.com`、`doubleclick.net`、`googlesyndication.com`、`googleadservices.com` | 页面加载的统计与广告脚本 |

YouTube 不在其中，仍走原来的线路。

Claude 进程规则始终排在第一条，Claude 桌面版的所有流量（包括它内置的 Google 登录）仍走主代理。

### 操作步骤

Gatekeeper 不会启动、关闭或提权 v2rayN，客户端怎么开由你决定。

1. 在 Gatekeeper → 线路，点“写入新路由”。会先备份到 `D:\GatekeeperData\backups\v2rayN-<时间>`，再改数据库。这一步不影响正在运行的 v2rayN 和 Claude。
2. 退出 Claude。v2rayN 内核一重启，保镖就会关闭 Claude。
3. 在 v2rayN 里点“重启服务”，或者照常退出再打开 v2rayN（TUN 照常开着）。
4. 回到“线路”页点“重新检查”。看到“Claude 保护核验：通过”后，从 Gatekeeper 启动 Claude。
5. 在平时用的浏览器里给 Gemini 发一条消息。

命令行等价于第 1 步：

```powershell
Gatekeeper.exe --v2rayn-write
```

### 撤销

“写回旧路由”从最近一次备份里取出原来的路由写回 v2rayN，并删掉 `Gatekeeper-AI` 节点。同样要在 v2rayN 里重启服务才生效，重启前先退出 Claude。

### 保护核验怎么认这套路由

`engine/proxy-runtime.ps1` 的 `ConvertTo-ClaudeAuditConfig` 在核验 Claude 保护前，会先识别并剥离经过授权的分流规则：

- 新方式：存在 `*-proxy-Gatekeeper-AI` 出站时，要求它是指向 `127.0.0.1:18390` 的纯 SOCKS 跳转，两条规则紧跟在 Claude 进程规则之后，进程列表和域名列表与 `Get-GatekeeperAiDomains` 完全一致。
- 旧方式：三条规则指向固定的 Shadowsocks 节点，外加 7891 入口。

两边任何一处不一致都判为核验失败。Rust 里的域名列表 `src/v2patch.rs` 的 `DOMAINS` 必须和脚本里的列表逐项相同，`cargo test` 会比对仓库里和已安装的两份脚本。改域名时两处一起改。

保镖进程只在启动时载入一次 `proxy-runtime.ps1`。脚本更新后，Gatekeeper 会在 Claude 未运行、或新规则对当前内核核验通过时自动重启保镖。
