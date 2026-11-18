# 常见问题

## Gemini 能打开，发不出消息

1. 打开 Gemini 页，看“Google 同出口”一项。不通过说明登录和聊天走了不同出口，按 [Gemini 与 v2rayN 接入](gemini.md) 写入新路由，然后退出 Claude、在 v2rayN 里重启服务。
2. 写入了却没生效：线路页的 v2rayN 卡片显示“已写入，等待 v2rayN 重启服务”时，v2rayN 还在用旧配置。
3. 看“出口地区”。出口在香港、中国大陆等不支持的地区时，在线路页把 AI 线路换成日本、新加坡、台湾或美国节点。
4. 换过节点后，浏览器里已有的 Google 连接可能还在旧出口上。关掉所有 Google 标签页再打开。

## 写入新路由之后，所有浏览器都打不开 Google

Google 的流量现在都交给了 18390。线路页显示“线路内核没有运行”时：

- 点“启动线路内核”或“重启内核”；
- 看 `D:\GatekeeperData\mihomo\daemon.log` 和 `core.log`；
- 确认 `mihomo.exe` 在数据目录的 `mihomo\` 下；
- 确认计划任务存在：`schtasks /Query /TN GatekeeperLines`，没有就运行 `Gatekeeper.exe --lines-install`。

内核在运行但节点全超时：订阅可能过期了，换一个订阅，或点“更新全部订阅”。

急用时可以点“写回旧路由”，再在 v2rayN 里重启服务，Google 就回到原来的线路。

## core.log 里有 “dns resolve failed”

v2rayN 的 TUN 开了防 DNS 泄漏，拦掉了其他网卡上的普通 DNS。Gatekeeper 生成的配置默认用 DoH，正常不会出现。手改过 `config.yaml` 的话，它会在下次启动时被重新生成覆盖。

## 换了网络后线路断了

内核的出站绑在启动时识别到的物理网卡上。从 Wi-Fi 换到网线或手机热点后，点“重启内核”让它重新识别。

## 点了某个按钮后 Claude 被关掉了

保镖发现保护条件变了就会关闭 Claude。常见原因：

- v2rayN 内核重启过（重启服务、切换节点、更新订阅后自动重启）。核心指纹一变，保镖就关闭 Claude。所以重启 v2rayN 前先退出 Claude。
- 刚改了 `proxy-runtime.ps1` 并重启了保镖，新规则对当前配置核验不通过。

在 Claude 页点“检查环境”，看哪一项失败。

## Antigravity 连不上

- Antigravity 页的“只检查”会说明当前用哪个端口：旧方式 7891，新方式 18390。
- 新方式下 18390 的监听进程必须是数据目录下的 `mihomo.exe`，否则核验失败。数据目录不在 `D:\GatekeeperData` 时，按 [适配你的环境](adapting.md#写死的值) 改 `antigravity-audit.ps1`。
- 要从 Gatekeeper 启动 Antigravity，才会注入代理参数。直接双击 Antigravity 不会。

## 下载很慢

- 线路页给下载线路点“测速”，再点“智能选择”。
- 下载自动组只用节点名含 `IEPL` 的 x1 节点。你的机场命名不同，就改 `DL_AUTO`，见 [节点筛选](adapting.md#线路的节点筛选)。
- 确认下载走的是下载浏览器或设了 `127.0.0.1:18391` 代理的工具。平时用的浏览器走 v2rayN 的 VPS。

## 安装脚本报“请先关闭 Gatekeeper 窗口”

`install.ps1` 只允许后台的 `--lines-daemon` 进程在运行。关掉 Gatekeeper 窗口再装。

## 安装脚本卡住，弹出了 Gatekeeper 窗口

旧 exe 不认识新的命令行参数时会直接打开界面。关掉窗口，确认 `target\release\Gatekeeper.exe` 已编译成功，再运行一次安装脚本。

## 要看什么日志

| 文件 | 内容 |
| --- | --- |
| `D:\GatekeeperData\mihomo\daemon.log` | 线路守护进程：网卡识别、配置校验、内核重启 |
| `D:\GatekeeperData\mihomo\core.log` | mihomo 输出 |
| `%USERPROFILE%\.gatekeeper\last-check.txt` | 最近一次 Claude 检查 |
| `%USERPROFILE%\.gatekeeper\bodyguard-last-failure.json` | 保镖最近一次关闭 Claude 的原因 |
| `%USERPROFILE%\.gatekeeper\reports\` | 设置页“导出诊断报告”生成的脱敏报告 |

发给别人看之前，确认里面没有订阅地址或节点信息。`store.json`、`config.yaml` 和 `providers\` 都含订阅或节点密码，不要外传。
