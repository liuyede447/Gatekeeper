# Per-executable firewall guard. Loopback proxy traffic remains allowed.
. (Join-Path $PSScriptRoot 'process-metadata.ps1')
$script:ClaudeStoreImagePattern = '^(?<root>.+\\WindowsApps\\Claude_)\d+(?:\.\d+){3}(?<identity>_[^\\]+\\app\\claude\.exe)$'

function Get-ClaudeLegacyExecutables {
    if ($env:LOCALAPPDATA) { "$env:LOCALAPPDATA\AnthropicClaude\Claude.exe"; "$env:LOCALAPPDATA\Programs\Claude\Claude.exe" }
}
function Get-ClaudeProcessImage($process) {
    [Switcher.ProcessMetadata]::ReadImage($process.Id)
}
function Get-ClaudeDesktopImagePaths([string]$registered) {
    if (-not $registered) { return }
    $registered
    # Appx can register a junction on C: when its executable is on another volume.
    $resolved = [Switcher.ProcessMetadata]::ResolveImagePath($registered)
    if ($resolved -and $resolved -ine $registered) { $resolved }
}
function Test-ClaudeDesktopImagePath([string]$image,[string[]]$installed) {
    if (-not $image) { return $false }
    if ($image -iin $installed -or $image -iin @(Get-ClaudeLegacyExecutables)) { return $true }
    # Allow another version only in the same trusted package root and identity.
    foreach ($path in $installed) {
        if ($path -match $script:ClaudeStoreImagePattern) {
            $versionPattern = '^' + [regex]::Escape($Matches.root) + '\d+(?:\.\d+){3}' + [regex]::Escape($Matches.identity) + '$'
            if ($image -match $versionPattern) { return $true }
        }
    }
    return $false
}
function Get-ClaudeDesktopProcessState {
    $state = @{running=$false;unknown=$false}
    $checkedInstall = $false
    $installed = $script:ClaudeDesktopImage
    foreach ($process in Get-Process -Name Claude -ErrorAction SilentlyContinue) {
        $image = Get-ClaudeProcessImage $process
        if ($image -match $script:ClaudeStoreImagePattern -and -not $installed -and -not $checkedInstall) {
            $installed = @(Get-ClaudeDesktopImagePaths (Get-ClaudeExecutable))
            if ($installed) { $script:ClaudeDesktopImage = $installed }
            $checkedInstall = $true
        }
        if (Test-ClaudeDesktopImagePath $image $installed) { $state.running = $true; break }
        if ((-not $image -and -not $process.HasExited) -or ($image -match $script:ClaudeStoreImagePattern -and -not $installed)) { $state.unknown = $true }
    }
    return $state
}
function Test-ClaudeDesktopRunning {
    $state = Get-ClaudeDesktopProcessState
    return ($state.running -or $state.unknown)
}
function Get-ClaudeExecutable {
    $package=Get-AppxPackage -Name Claude -ErrorAction SilentlyContinue|Select-Object -First 1
    if($package){$candidate=Join-Path $package.InstallLocation 'app\claude.exe';if(Test-Path -LiteralPath $candidate){return $candidate}}
    foreach($candidate in Get-ClaudeLegacyExecutables){if(Test-Path -LiteralPath $candidate){return $candidate}}
    return $null
}
function Get-DirectGuardState {
    $answer=@{installed=$false;valid=$false;needsUpdate=$false;name='';detail='主程序防直连：未安装，当前仅提供会话轮询保护'}
    $expected=Get-ClaudeExecutable
    foreach($name in @('ClaudeSwitcher.DirectGuard','Codex.Claude.MainProxyOnly.v3')){
        $rule=Get-NetFirewallRule -PolicyStore ActiveStore -Name $name -ErrorAction SilentlyContinue
        if(-not $rule){continue}
        $answer.installed=$true;$answer.name=$name
        $app=$rule|Get-NetFirewallApplicationFilter
        $addresses=@(($rule|Get-NetFirewallAddressFilter).RemoteAddress)
        $remote=@('0.0.0.0-126.255.255.255','128.0.0.0-255.255.255.255','::2-ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff')
        $sameRanges=-not [bool](Compare-Object ($addresses|Sort-Object) ($remote|Sort-Object))
        $profilesEnabled=-not [bool](Get-NetFirewallProfile|Where-Object {-not $_.Enabled})
        $policyValid=-not $app.Package -and [string]$rule.Enabled -eq 'True' -and [string]$rule.Action -eq 'Block' -and [string]$rule.Direction -eq 'Outbound' -and [string]$rule.Profile -eq 'Any' -and $sameRanges -and $profilesEnabled
        $programMatches=$expected -and [string]::Equals($app.Program,$expected,[StringComparison]::OrdinalIgnoreCase)
        $answer.valid=$programMatches -and $policyValid
        $answer.needsUpdate=[bool]($expected -and $policyValid -and -not $programMatches -and [string]$app.Program -match '(?i)[\\/]claude\.exe$')
        $answer.detail=if($answer.valid){'主程序防直连：已核验；仅允许经本地代理连接'}elseif($answer.needsUpdate){'主程序防直连：Claude版本路径已变化，需更新已有规则'}else{'主程序防直连：版本、规则或防火墙状态需更新'}
        return $answer
    }
    return $answer
}
function Update-DirectGuardVersion {
    $state=Get-DirectGuardState
    # Called only by an explicit user action. Never install a new policy or override
    # a disabled/damaged rule as part of version adaptation.
    if(-not $state.needsUpdate -or (Test-ClaudeDesktopRunning)){return $state}
    if(([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)){
        return Enable-DirectGuard
    }
    $shell=Join-Path $env:WINDIR 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $script=Join-Path $env:USERPROFILE '.gatekeeper\manage-firewall.ps1'
    $p=Start-Process -FilePath $shell -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ArgumentList @('-NoProfile','-ExecutionPolicy','Bypass','-File',('"'+$script+'"')) -ErrorAction Stop
    if($p.ExitCode -ne 0){throw 'Claude升级后的防直连规则更新未完成'}
    $state=Get-DirectGuardState
    if(-not $state.valid){throw 'Claude升级后的防直连规则未通过核验'}
    return $state
}
function Enable-DirectGuard {
    if(Test-ClaudeDesktopRunning){throw '请先完全退出 Claude 桌面版，再更新防直连规则'}
    $exe=Get-ClaudeExecutable
    if(-not $exe){throw '未找到Claude主程序'}
    $existing=Get-DirectGuardState
    if($existing.valid){return $existing}
    if(-not ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)){throw '需要管理员权限更新防火墙规则'}
    if(Get-NetFirewallProfile|Where-Object {-not $_.Enabled}){throw '防火墙已关闭，未安装规则'}
    $signature=Get-AuthenticodeSignature -LiteralPath $exe
    if($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'Anthropic'){throw 'Claude程序签名未通过，未修改规则'}
    $name=if($existing.installed){$existing.name}else{'ClaudeSwitcher.DirectGuard'}
    $remote=@('0.0.0.0-126.255.255.255','128.0.0.0-255.255.255.255','::2-ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff')
    if(Test-ClaudeDesktopRunning){throw 'Claude 桌面版已重新运行，规则更新延后'}
    if($existing.installed){
        # Update only a recognized block rule, never a rule with another action/scope.
        $rule=Get-NetFirewallRule -Name $name -ErrorAction Stop
        if([string]$rule.Action -ne 'Block' -or [string]$rule.Direction -ne 'Outbound' -or ($rule|Get-NetFirewallApplicationFilter).Package){throw '现有规则所有权不明确，未修改'}
        $rule|Set-NetFirewallRule -Enabled True -Profile Any -RemoteAddress $remote|Out-Null
        $rule|Get-NetFirewallApplicationFilter|Set-NetFirewallApplicationFilter -Program $exe|Out-Null
    }else{New-NetFirewallRule -Name $name -DisplayName 'Claude Switcher: main executable proxy only' -Direction Outbound -Action Block -Profile Any -Enabled True -Program $exe -RemoteAddress $remote|Out-Null}
    $result=Get-DirectGuardState
    if(-not $result.valid){throw '防直连规则未通过最终核验'}
    return $result
}
function Test-LocalProxyEndpoint($proxy){
    if(Get-Command Get-SwitcherProxySettings -ErrorAction SilentlyContinue){$settings=Get-SwitcherProxySettings;if($settings.localProxyPort -and [int]$proxy.port -ne [int]$settings.localProxyPort){return $false}}
    if([int]$proxy.port -le 0 -or [int]$proxy.port -gt 65535){return $false}
    $listeners=@(Get-NetTCPConnection -State Listen -LocalPort ([int]$proxy.port) -ErrorAction SilentlyContinue|Where-Object {$_.LocalAddress -in @('127.0.0.1','0.0.0.0','::','::1') -and @($proxy.corePids) -contains [int]$_.OwningProcess})
    if(-not $listeners.Count){return $false}
    $client=[Net.Sockets.TcpClient]::new()
    try{$pending=$client.BeginConnect('127.0.0.1',[int]$proxy.port,$null,$null);if(-not $pending.AsyncWaitHandle.WaitOne(1500)){return $false};$client.EndConnect($pending);return $true}catch{return $false}finally{$client.Dispose()}
}
