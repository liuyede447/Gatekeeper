# 下载与安装

## 需要什么

| 项目 | 要求 |
| --- | --- |
| 系统 | Windows 10 / 11，64 位。Home 版也可以 |
| Claude | 微软商店版 Claude 桌面版（包名 `Claude`） |
| 主代理 | v2rayN（Xray 或 sing-box 内核，TUN 模式）、Clash Verge Rev 或 FlClash 之一，只能开一个 |
| 机场订阅 | 一个或多个 Clash / mihomo 格式的订阅地址，线路功能要用 |
| mihomo | Windows amd64 版，单独下载，仓库里不附带 |
| Edge | 下载浏览器要用，系统自带的即可 |
| 编译（可选） | Rust stable（`x86_64-pc-windows-msvc`）和 Visual Studio Build Tools |

## 第 1 步：拿到程序

两种方式任选：

- **用编译好的 exe**：在仓库的 Releases 页面下载 `Gatekeeper.exe`。
- **自己编译**：

  ```powershell
  git clone https://github.com/liuyede447/Gatekeeper.git D:\Gatekeeper
  cd D:\Gatekeeper
  powershell -ExecutionPolicy Bypass -File tools\install.ps1
  ```

  `install.ps1` 先跑全部测试，再编译 release 版，然后把 `Gatekeeper.exe` 和 `engine\` 里缺少的脚本复制到 `%USERPROFILE%\.gatekeeper`。已经装过的机器上，它不会覆盖已安装的脚本；要覆盖就加 `-Engine`。

用 Releases 里的 exe 时，手动建好 `%USERPROFILE%\.gatekeeper`，把 exe 和 `engine\` 里的全部文件放进去。程序固定从这个目录读取引擎脚本和状态文件。

## 第 2 步：放好 mihomo

1. 到 [mihomo Releases](https://github.com/MetaCubeX/mihomo/releases) 下载 `mihomo-windows-amd64-<版本>.zip`（开发时用的是 v1.19.32）。CPU 较老时选文件名带 `compatible` 的版本。
2. 解压，把里面的 exe 改名为 `mihomo.exe`，放到数据目录下的 `mihomo\` 里。

数据目录按以下顺序决定：

1. 设置了环境变量 `GK_DATA` 就用它；
2. 否则有 D 盘就用 `D:\GatekeeperData`；
3. 否则用 `%USERPROFILE%\.gatekeeper`。

所以默认位置是 `D:\GatekeeperData\mihomo\mihomo.exe`。设置页会显示当前用的数据目录。

## 第 3 步：注册保镖

保镖是一个计划任务，Claude 运行时每隔几秒复核一次代理保护，出问题就关掉 Claude。新机器上要手动注册一次：

```powershell
powershell -ExecutionPolicy Bypass -File "$env:USERPROFILE\.gatekeeper\register-bodyguard.ps1"
```

它会注册当前用户的计划任务 `ClaudeBodyguard`（登录时启动，普通权限，失败后每分钟重试，最多 3 次）并立即运行，结果写在 `bodyguard-registration-result.txt`。没注册时，在 Claude 页开启保镖会失败。

## 第 4 步：写配置文件

在 `%USERPROFILE%\.gatekeeper` 里建 `proxy-settings.json`。最小的 v2rayN 配置：

```json
{
  "provider": "v2rayN",
  "v2rayNRoot": "D:\\v2rayN-windows-64",
  "protectionMode": "tun"
}
```

全部字段和其他配置文件见 [适配你的环境](adapting.md)。

## 第 5 步：首次运行

1. 双击 `%USERPROFILE%\.gatekeeper\Gatekeeper.exe`。总览页会自动跑一遍检查。
2. 打开 **Claude** 页，点“检查环境”，按提示修正不通过的项目。
3. 打开 **线路** 页。显示“线路内核没有运行”时点“启动线路内核”，程序会注册计划任务 `GatekeeperLines`（登录时运行）并启动内核。然后添加订阅，点“更新全部订阅”。也可以在命令行注册任务：

   ```powershell
   & "$env:USERPROFILE\.gatekeeper\Gatekeeper.exe" --lines-install
   ```

4. 用 v2rayN 的话，想让所有浏览器里的 Gemini 都能用，按 [Gemini 与 v2rayN 接入](gemini.md) 写入新路由。
5. 可选：要走“应用代理”（非 TUN）方式时，运行一次 `claude-switch.ps1 firewall-enable` 添加防直连防火墙规则，会弹管理员确认。TUN 方式不需要。

## 更新

自己编译的话，拉取新代码后再跑一次 `tools\install.ps1`。脚本会先停掉线路内核，复制新 exe，再启动内核；期间浏览器里的 Google 会断开几秒。如果新版本改了引擎脚本，加 `-Engine`，并确认 Claude 已退出或保护核验通过。

安装前要关掉 Gatekeeper 窗口，否则 exe 被占用，脚本会拒绝安装。

## 卸载

```powershell
schtasks /End /TN GatekeeperLines
schtasks /Delete /TN GatekeeperLines /F
schtasks /End /TN ClaudeBodyguard
schtasks /Delete /TN ClaudeBodyguard /F
```

如果写入过新路由，先在线路页点“写回旧路由”并重启 v2rayN 服务，否则浏览器里的 Google 会因为 18390 没人监听而打不开。然后删除 `%USERPROFILE%\.gatekeeper` 和数据目录。`accounts\` 里是 Claude 账号存档，删除前确认不再需要。
