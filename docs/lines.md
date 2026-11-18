# 线路：AI 线路与下载线路

Gatekeeper 自带一个 [mihomo](https://github.com/MetaCubeX/mihomo) 内核，用你的机场订阅开两个只监听本机的入口：

| 入口 | 地址 | 给谁用 | 默认节点 |
| --- | --- | --- | --- |
| AI 线路 | `127.0.0.1:18390`（HTTP / SOCKS5 混合） | 所有浏览器里的 Google、Gemini，以及 Antigravity | 自动：最快的日本节点 |
| 下载线路 | `127.0.0.1:18391`（HTTP / SOCKS5 混合） | 下载浏览器，以及你手动设了代理的下载工具 | 自动：最快的 x1 IEPL 节点 |
| 控制接口 | `127.0.0.1:18399` | Gatekeeper 自己 | 带随机密钥 |

## 为什么要单独一个内核

主代理（v2rayN 里的 VPS）保护 Claude，流量贵；机场便宜，适合 Gemini 和大文件下载。把机场线路放进 v2rayN 也能做到，但每次换节点、换订阅都要重启 v2rayN 内核，而内核一重启，Claude 保镖就会关闭 Claude。放在 Gatekeeper 自己的内核里，换节点是热切换，v2rayN 不动。

## 不占 VPS 流量，也不会绕回来

- 内核的出站绑定在物理网卡（启动时自动识别默认路由所在的网卡，跳过 `xray_tun` 这类隧道），机场流量不进 v2rayN 的 TUN。
- 两条线路的规则里都没有 `DIRECT`：一个直连的 Google 请求会重新进入 TUN、再被 v2rayN 送回 18390，形成死循环。没匹配到的流量一律走线路组。
- DNS 用 DoH（`https://223.5.5.5/dns-query` 等）。v2rayN 的 TUN 开着防 DNS 泄漏时，会拦掉其他网卡上的普通 53 端口 DNS。
- Claude 和 OpenAI 的域名在两条线路上都被拒绝；Gemini、AI Studio、Antigravity 等 AI 域名在下载线路上被拒绝，避免 AI 会话意外换出口。

## 订阅

在“线路”页的“订阅”卡片里添加、启用、停用、删除订阅，或点“更新全部订阅”。

- 订阅地址只保存在本机 `D:\GatekeeperData\lines\store.json`，界面里以密码形式显示。
- 节点缓存在 `D:\GatekeeperData\mihomo\providers\`，订阅暂时拉不下来时照样能用。
- 每个订阅的节点名前面会加上订阅名，例如 `iKuuu · 日本S11 | IEPL`。
- 一个订阅过期了，停用它，换另一个即可。至少要保留一个启用的订阅。

## 选节点

- **智能选择**：先给候选节点测速，再把线路交给自动组。自动组每 5 分钟复测一次，只有新节点明显更快（超过 120 ms）才换，避免频繁换出口。
- **测速**：给整组测一次延迟，下拉框里显示毫秒数。
- **手动选**：下拉框里点任意节点，已有连接会断开，下一次请求就用新节点。

AI 线路只列出 Gemini 支持的地区（日本、新加坡、台湾、美国），排除下载专用、免费试用和流量信息条目。下载线路的自动组只用 x1 的 IEPL 节点：实测它们有 5 到 15 MB/s，而 0.1 倍节点从 24 KB/s 到 3.5 MB/s 不等，下载专用节点不通。节点命名规则不同的机场需要改筛选条件，见 [适配你的环境](adapting.md#线路的节点筛选)。

## 下载浏览器

“线路”页的“打开下载浏览器”会用独立的 Edge 配置文件启动 Edge，代理是下载线路。

- 配置文件：`D:\GatekeeperData\download-edge\profile`（登录状态和设置都在这里）。
- 缓存上限 256 MB（`--disk-cache-size`），不会再长到几个 GB。
- 默认下载位置：`D:\GatekeeperData\downloads`。
- 关闭了 QUIC，WebRTC 只走代理，避免绕过下载线路。

其他下载工具可以直接用下载线路，例如：

```powershell
$env:HTTPS_PROXY = "http://127.0.0.1:18391"
huggingface-cli download <模型名>
```

```powershell
aria2c --all-proxy=http://127.0.0.1:18391 <链接>
```

## 内核怎么运行

计划任务 `GatekeeperLines` 在登录时运行 `Gatekeeper.exe --lines-daemon`（普通权限，不弹管理员确认）。这个进程每次启动都会重新识别网卡、生成配置并校验，然后拉起 mihomo；mihomo 退出时它会自动重启，间隔从 2 秒逐步加到 60 秒。mihomo 放在一个“关闭即结束”的作业对象里，结束计划任务时内核也一起结束。

- 日志：`D:\GatekeeperData\mihomo\daemon.log`（守护进程）和 `core.log`（内核，超过 2 MB 自动轮换）。
- 换了网络（Wi-Fi 换成网线或热点）后，在“线路”页点“重启内核”，让它重新识别网卡。
- v2rayN 接入 AI 线路后，这个内核不运行时，所有浏览器都打不开 Google。

命令行：

```powershell
Gatekeeper.exe --lines-install   # 注册并启动 GatekeeperLines
Gatekeeper.exe --lines-status    # 输出线路状态 JSON
```
