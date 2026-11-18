param([int]$Port = 7891, [switch]$Gatekeeper)
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$ErrorActionPreference = 'Stop'
$BASE = Join-Path $env:USERPROFILE '.gatekeeper'
try {
    . (Join-Path $BASE 'proxy-runtime.ps1')
    . (Join-Path $BASE 'direct-guard.ps1')
    $settings = Get-SwitcherProxySettings
    $state = Get-SwitcherProxyState 'v2rayN'
    $listeners = @(Get-NetTCPConnection -State Listen -LocalPort $Port -ErrorAction SilentlyContinue)
    if ($Gatekeeper) {
        # Gatekeeper AI line: the listener must belong to Gatekeeper's own line core.
        $core = @(Get-Process mihomo -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq 'D:\GatekeeperData\mihomo\mihomo.exe' } | ForEach-Object { $_.Id })
        $owned = @($listeners | Where-Object { $_.LocalAddress -eq '127.0.0.1' -and $_.OwningProcess -in $core }).Count -eq 1
    } else {
        $owned = @($listeners | Where-Object { $_.LocalAddress -eq '127.0.0.1' -and $_.OwningProcess -in @($state.corePids) }).Count -eq 1
    }
    $tcpReachable = $false
    if ($owned) {
        $client = [Net.Sockets.TcpClient]::new()
        try {
            $pending = $client.BeginConnect('127.0.0.1', $Port, $null, $null)
            if ($pending.AsyncWaitHandle.WaitOne(400)) { $client.EndConnect($pending); $tcpReachable = $true }
        } catch {} finally { $client.Dispose() }
    }
    $bodyguardMode = 'unknown'
    try {
        $bgPath = Join-Path $BASE 'bodyguard-status.json'
        if (Test-Path -LiteralPath $bgPath) {
            $bg = Get-Content -LiteralPath $bgPath -Raw -ErrorAction Stop | ConvertFrom-Json -ErrorAction Stop
            if ($bg.mode) { $bodyguardMode = [string]$bg.mode }
        }
    } catch {}
    $v2rayNRoot = if ($settings.v2rayNRoot) { [string]$settings.v2rayNRoot } else { 'D:\v2rayN-windows-64' }
    @{
        healthy = [bool]$state.healthy
        ownedListener = $owned
        tcpReachable = $tcpReachable
        detail = [string]$state.detail
        bodyguardMode = $bodyguardMode
        v2rayNRoot = $v2rayNRoot
        corePid = if ($state.corePids -and @($state.corePids).Count -gt 0) { [int]$state.corePids[0] } else { 0 }
    } | ConvertTo-Json -Compress
} catch {
    @{
        healthy = $false
        ownedListener = $false
        tcpReachable = $false
        detail = '无法核验现有代理保护，请在 Claude 哨兵中检查 v2rayN。'
        bodyguardMode = 'unknown'
        v2rayNRoot = 'D:\v2rayN-windows-64'
        corePid = 0
    } | ConvertTo-Json -Compress
}
