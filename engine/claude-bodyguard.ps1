# Claude 保镖 (Windows) —— 代理离线时自动关闭 Claude
# 由安装器注册为计划任务,登录时启动,隐藏窗口常驻
$ErrorActionPreference = 'SilentlyContinue'
$heartbeat = Join-Path $env:USERPROFILE '.gatekeeper\bodyguard-heartbeat.txt'
$base = Join-Path $env:USERPROFILE '.gatekeeper'
. (Join-Path $base 'managed-session.ps1')
. (Join-Path $base 'proxy-runtime.ps1')
. (Join-Path $base 'direct-guard.ps1')
$armFile = Join-Path $base 'managed-session.json'
$known = @{}
$sessionId = ''
$lastAudit = [datetime]::MinValue
$rulesHealthy = $true

function Save-GuardFailure([string]$reason,$state,[bool]$coreChanged,[int]$managedCount) {
    # Preserve the failed audit, not URLs, process paths, credentials or exception text.
    if($reason -notin @('proxy-audit-failed','core-changed','guard-check-exception')){$reason='guard-check-exception'}
    try {
        @{checkedUtc=[datetime]::UtcNow.ToString('o');reason=$reason;core=[bool]$state.core;tun=[bool]$state.tun;rules=[bool]$state.rules;dns=[bool]$state.dns;coreChanged=$coreChanged;managedProcesses=$managedCount} |
            ConvertTo-Json -Compress | Set-Content -LiteralPath (Join-Path $base 'bodyguard-last-failure.json') -Encoding UTF8
    } catch {}
}

$created = $false
$mutex = New-Object Threading.Mutex($true, 'Local\ClaudeSwitcherBodyguard', [ref]$created)
if (-not $created) { $mutex.Dispose(); exit }
try {
    while ($true) {
        $status = 'standby'; $targets = @(); $manifest = $null
        if (Test-Path -LiteralPath $armFile) {
            try {
                $manifest = Get-Content -LiteralPath $armFile -Raw -ErrorAction Stop | ConvertFrom-Json -ErrorAction Stop
                if ($manifest.session -ne $sessionId) { $known=@{}; $sessionId=$manifest.session; $lastAudit=[datetime]::MinValue }
                $targets = @(Get-ManagedClaudeProcesses $manifest $known)
                if ($targets.Count -eq 0) {
                    Remove-Item -LiteralPath $armFile -ErrorAction SilentlyContinue
                    $known=@{}
                } else {
                    $status = 'protecting'
                    if (((Get-Date)-$lastAudit).TotalSeconds -ge 5) {
                        $boundProvider='clash' # Existing manifests were created by the Clash adapter.
                        if($manifest.proxy.provider -in @('clash','v2rayN','flclash')){$boundProvider=$manifest.proxy.provider}
                        $proxyState=Get-SwitcherProxyState $boundProvider
                        $rulesHealthy=$proxyState.healthy
                        $coreChanged=[bool]($manifest.proxy.fingerprint -and $manifest.proxy.fingerprint -ne $proxyState.fingerprint)
                        if($coreChanged){$rulesHealthy=$false}
                        $lastAudit=Get-Date
                    }
                    if (-not $rulesHealthy) {
                        Save-GuardFailure $(if($coreChanged){'core-changed'}else{'proxy-audit-failed'}) $proxyState $coreChanged $targets.Count
                        Stop-ManagedClaudeProcesses $targets $manifest.executable
                        $status='stopped'
                        Remove-Item -LiteralPath $armFile -ErrorAction SilentlyContinue
                    }
                }
            } catch {
                Save-GuardFailure 'guard-check-exception' $null $false @($targets).Count
                $fallbackTargets=@($targets)
                foreach($record in @($manifest.roots)+@($known.Values)) {
                    if(-not $record){continue}
                    $candidate=Get-Process -Id ([int]$record.id) -ErrorAction SilentlyContinue
                    if((Test-ManagedClaudeImage $candidate $manifest.executable) -and $candidate.StartTime.ToUniversalTime().ToString('o') -eq $record.startedUtc){$fallbackTargets+=$candidate}
                }
                if ($fallbackTargets.Count -gt 0) { Stop-ManagedClaudeProcesses $fallbackTargets $manifest.executable; $status='stopped' }
            }
        }
        [IO.File]::WriteAllText($heartbeat, (Get-Date).ToUniversalTime().ToString('o'))
        [IO.File]::WriteAllText((Join-Path $base 'bodyguard-status.json'),(@{mode=$status;managedProcesses=$targets.Count;adapterVersion=5}|ConvertTo-Json -Compress))
        Start-Sleep -Seconds 2
    }
} finally {
    $mutex.ReleaseMutex()
    $mutex.Dispose()
}
