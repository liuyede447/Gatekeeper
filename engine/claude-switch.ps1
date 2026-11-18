# Claude 账号切换器 - Windows 核心脚本
# 用法: powershell -NoProfile -File claude-switch.ps1 check|status|switch A|B|checkdetail|fix
$ErrorActionPreference = 'Continue'
try { [Console]::OutputEncoding = [Text.Encoding]::UTF8 } catch {}

# ============ 安装时可配置项(安装器自动改写) ============
$TZ_TARGET = ''                  # Windows 时区ID；由 switcher-policy.json 提供，未配置时不判定为通过
$PROXY_GROUP = ""                # Clash 代理组名
# =======================================================

$BASE = Join-Path $env:USERPROFILE ".gatekeeper"
$LocaleMode = 'preserve'
try{$policy=Get-Content -LiteralPath (Join-Path $BASE 'switcher-policy.json') -Raw -ErrorAction Stop|ConvertFrom-Json;if($policy.timeZoneId){$TZ_TARGET=$policy.timeZoneId}}catch{}
if (Test-Path -LiteralPath "$BASE\locale-policy.json") {
    try { $LocaleMode = (Get-Content -LiteralPath "$BASE\locale-policy.json" -Raw | ConvertFrom-Json).mode } catch {}
}
$DATA = Join-Path $env:APPDATA "Claude"
# Microsoft Store deployments virtualize the roaming data directory.
$ClaudePackage = Get-AppxPackage -Name 'Claude' -ErrorAction SilentlyContinue | Select-Object -First 1
if ($ClaudePackage) {
    $StoreData = Join-Path $env:LOCALAPPDATA ("Packages\" + $ClaudePackage.PackageFamilyName + "\LocalCache\Roaming\Claude")
    if (Test-Path -LiteralPath $StoreData) { $DATA = $StoreData }
}
$LOG  = Join-Path $BASE "claude-switch.log"
$CLASH_DIR = Join-Path $env:APPDATA "io.github.clash-verge-rev.clash-verge-rev"
New-Item -ItemType Directory -Force -Path "$BASE\accounts" | Out-Null

function Log($m) {
    try { [IO.File]::WriteAllText($LOG, "$(Get-Date -Format 'yyyy-MM-dd HH:mm:ss') $m" + [Environment]::NewLine, [Text.UTF8Encoding]::new($true)) } catch {}
}

. (Join-Path $BASE 'proxy-runtime.ps1')
. (Join-Path $BASE 'direct-guard.ps1')
function Test-CoreUp { (Get-SwitcherProxyState).core }
function Test-TunUp { (Get-SwitcherProxyState).tun }

function Ensure-ProxyGuardVersion {
    $task = Get-ScheduledTask -TaskName 'ClaudeBodyguard' -ErrorAction SilentlyContinue
    if (-not $task -or $task.State -eq 'Disabled') { return }
    $status = $null
    try { $status = Get-Content -LiteralPath "$BASE\bodyguard-status.json" -Raw | ConvertFrom-Json } catch {}
    if ($task.State -eq 'Running' -and $status.adapterVersion -eq 5) { return }
    if (Test-ClaudeDesktopRunning) { throw '请先退出 Claude 桌面版，再更新断线保护适配器' }
    Stop-ScheduledTask -TaskName 'ClaudeBodyguard' -ErrorAction Stop
    for ($i=0;$i -lt 20;$i++) {
        if ((Get-ScheduledTask -TaskName ClaudeBodyguard).State -ne 'Running') { break }
        Start-Sleep -Milliseconds 250
    }
    Start-ScheduledTask -TaskName 'ClaudeBodyguard' -ErrorAction Stop
    for ($i=0;$i -lt 30;$i++) {
        Start-Sleep -Milliseconds 300
        try { $status=Get-Content -LiteralPath "$BASE\bodyguard-status.json" -Raw | ConvertFrom-Json } catch {}
        if ($status.adapterVersion -eq 5 -and (Get-ScheduledTask -TaskName ClaudeBodyguard).State -eq 'Running') { return }
    }
    throw '新版断线保护尚未就绪，未启动Claude'
}

function Get-ProbeRouteArguments($proxy) {
    if($proxy.scope -eq 'application'){return @('--proxy',('http://127.0.0.1:'+$proxy.port),'--noproxy','localhost.invalid')}
    return @('--noproxy','*')
}
function Get-NetworkFailureReason([int]$code,[string]$http) {
    switch($code){
        0 {if($http -match '^[45]') {return ('HTTP '+$http)};return '响应未提供有效出口信息'}
        5 {return '代理地址解析失败'}
        6 {return '目标域名解析失败'}
        7 {return '连接失败'}
        28 {return '连接或响应超时'}
        35 {return 'TLS握手失败'}
        60 {return 'TLS证书校验失败'}
        default {return ('请求失败，错误码'+$code)}
    }
}
function ConvertTo-SwitcherNativeArgument([string]$value) {
    # Windows CRT quoting; ProcessStartInfo.Arguments is used on .NET Framework 4.x.
    return '"'+[regex]::Replace([regex]::Replace($value,'(\\*)"','$1$1\"'),'(\\+)$','$1$1')+'"'
}
function Start-SwitcherHttp([string]$label,[string[]]$requestArguments) {
    $info=New-Object Diagnostics.ProcessStartInfo
    $info.FileName=[IO.Path]::Combine([Environment]::SystemDirectory,'curl.exe')
    $nativeArgs=@('-q','-4','--connect-timeout','5')+@($requestArguments)+@('--write-out',"`n__SWITCHER_HTTP__:%{http_code}:%{time_total}")
    $info.Arguments=(@($nativeArgs|ForEach-Object {ConvertTo-SwitcherNativeArgument $_}) -join ' ')
    $info.UseShellExecute=$false;$info.CreateNoWindow=$true
    $info.RedirectStandardOutput=$true;$info.RedirectStandardError=$true
    $info.StandardOutputEncoding=[Text.UTF8Encoding]::new($false)
    $process=New-Object Diagnostics.Process;$process.StartInfo=$info
    $clock=[Diagnostics.Stopwatch]::StartNew()
    try{[void]$process.Start()}catch{$process.Dispose();throw}
    return @{label=$label;arguments=@($requestArguments);attempt=1;process=$process;output=$process.StandardOutput.ReadToEndAsync();errors=$process.StandardError.ReadToEndAsync();clock=$clock;completed=$false;body=@()}
}
function Complete-SwitcherHttp($request) {
    if($request.completed){return $request.body}
    $process=$request.process
    try{
        # Curl enforces its own timeout; this also bounds a stuck child process.
        $remaining=[Math]::Max(0,12000-$request.clock.ElapsedMilliseconds)
        if(-not $process.WaitForExit([int]$remaining)){$process.Kill();$process.WaitForExit();$code=28}else{$code=$process.ExitCode}
        $raw=@([regex]::Split([string]$request.output.Result,'\r\n|\n|\r'))
    }finally{$process.Dispose()}
    $metadata=[regex]::Match(($raw -join "`n"),'__SWITCHER_HTTP__:(\d{3}):([\d.]+)')
    $status=$metadata.Groups[1].Value
    $duration=if($metadata.Success){[int]([double]::Parse($metadata.Groups[2].Value,[Globalization.CultureInfo]::InvariantCulture)*1000)}else{$request.clock.ElapsedMilliseconds}
    $script:SwitcherHttpResults+=@([pscustomobject]@{probe=$request.label;attempt=$request.attempt;curlExit=$code;http=$status;durationMs=$duration;reason=$(if($code -ne 0 -or $status -match '^[45]'){Get-NetworkFailureReason $code $status}else{'请求完成'})})
    $request.body=@($raw|Where-Object {$_ -and $_ -notmatch '^__SWITCHER_HTTP__:'})
    $request.completed=$true
    return $request.body
}
function Invoke-SwitcherHttp([string]$label,[string[]]$requestArguments) {
    Complete-SwitcherHttp (Start-SwitcherHttp $label $requestArguments)
}
function Test-TransientProbeFailure($result) {
    if(-not $result){return $false}
    if([int]$result.curlExit -in @(5,6,7,28,35,52,55,56,92)){return $true}
    return ([int]$result.curlExit -eq 0 -and [string]$result.http -in @('500','502','503','504'))
}
function Complete-SwitcherProbesWithRetry($requests,$initialProxy,[string[]]$labels) {
    $script:HttpRetrySkipped=''
    foreach($label in $labels){Complete-SwitcherHttp $requests[$label]|Out-Null}
    $retry=@($labels | Where-Object {
        $label=$_
        $latest=@($script:SwitcherHttpResults|Where-Object {$_.probe -eq $label}|Select-Object -Last 1)
        $latest.Count -and (Test-TransientProbeFailure $latest[0])
    })
    if(-not $retry.Count){return}
    $current=Get-SwitcherProxyState
    if(-not $current.healthy -or -not $initialProxy.fingerprint -or $current.fingerprint -ne $initialProxy.fingerprint -or $current.scope -ne $initialProxy.scope -or ($current.scope -eq 'application' -and $current.port -ne $initialProxy.port)){
        $script:HttpRetrySkipped='保护路径已变化，未重试'
        return
    }
    $newRequests=@{}
    foreach($label in $retry){
        $request=Start-SwitcherHttp $label @($requests[$label].arguments)
        $request.attempt=2
        $newRequests[$label]=$request;$requests[$label]=$request
    }
    foreach($label in $retry){Complete-SwitcherHttp $newRequests[$label]|Out-Null}
}
function Get-SwitcherServiceSummary($results,[string]$retrySkipped='') {
    $claude=@($results|Where-Object {$_.probe -eq 'service-claude'}|Select-Object -Last 1)
    $api=@($results|Where-Object {$_.probe -eq 'service-api'}|Select-Object -Last 1)
    if(-not $claude.Count -or -not $api.Count){return @{code='fail';detail='未收到完整服务探针结果'}}
    $a=$claude[0];$b=$api[0]
    $details='claude.ai:'+$(if($a.http){$a.http}else{'000'})+' api:'+$(if($b.http){$b.http}else{'000'})
    $failed=@($a,$b|Where-Object {[int]$_.curlExit -ne 0 -or [string]$_.http -notmatch '^[1-5]\d{2}$'})
    if($failed.Count){
        $reasons=@($failed|ForEach-Object {Get-NetworkFailureReason $_.curlExit $_.http}|Select-Object -Unique) -join '、'
        if($retrySkipped){$reasons+='；'+$retrySkipped}
        return @{code='fail';detail=$details+'；'+$reasons}
    }
    if($a.http -match '^5' -or $b.http -match '^5'){return @{code='fail';detail=$details+'；服务返回服务器错误'}}
    if($a.http -match '^4' -or ($b.http -match '^4' -and $b.http -ne '401')){return @{code='warn';detail=$details+'；收到拒绝或验证响应，请在浏览器确认'}}
    return @{code='ok';detail=$details+'；仅确认HTTP响应，未验证登录'}
}
function Get-Egress($proxy=$null,$PrimaryRequest=$null,$FallbackRequest=$null) {
    $probeRoute=@(Get-ProbeRouteArguments $proxy)
    $trace = if($PrimaryRequest){Complete-SwitcherHttp $PrimaryRequest}else{Invoke-SwitcherHttp 'egress-cloudflare' (@('-s')+$probeRoute+@('--max-time','8','https://www.cloudflare.com/cdn-cgi/trace'))}
    $ip  = ([string](($trace -split "`n" | Where-Object { $_ -like 'ip=*' }) -replace '^ip=','')).Trim()
    $loc = ([string](($trace -split "`n" | Where-Object { $_ -like 'loc=*' }) -replace '^loc=','')).Trim()
    if (-not $ip -or -not $loc) {
        try {
            $fallback = $(if($FallbackRequest){Complete-SwitcherHttp $FallbackRequest}else{Invoke-SwitcherHttp 'egress-ipinfo' (@('-s')+$probeRoute+@('--max-time','8','https://ipinfo.io/json'))}) | ConvertFrom-Json -ErrorAction Stop
            $parsedIp = $null
            if ([Net.IPAddress]::TryParse([string]$fallback.ip, [ref]$parsedIp) -and $fallback.country -match '^[A-Z]{2}$') {
                $ip = [string]$fallback.ip; $loc = [string]$fallback.country
            }
        } catch {}
    }
    $failure=@($script:SwitcherHttpResults|Where-Object {$_.probe -like 'egress-*' -or $_.probe -eq 'asn-ipinfo'}|ForEach-Object {$_.probe+':'+(Get-NetworkFailureReason $_.curlExit $_.http)}) -join '；'
    return @{ ip = $ip; loc = $loc; failure=$failure }
}
function Get-EgressWithRetry($proxy,$requests) {
    $egress=Get-Egress $proxy $requests['egress-cloudflare'] $requests['asn-ipinfo']
    if(-not $egress.ip -or -not $egress.loc){
        Complete-SwitcherProbesWithRetry $requests $proxy @('egress-cloudflare','asn-ipinfo')
        $egress=Get-Egress $proxy $requests['egress-cloudflare'] $requests['asn-ipinfo']
        if($script:HttpRetrySkipped){$egress.failure+='；'+$script:HttpRetrySkipped}
    }
    return $egress
}

# STUN 探针(纯 .NET UDP,手工构造 RFC5389 报文)
function Get-StunPublicIP([string]$server, [int]$port, [int]$timeoutMs = 2000) {
    try {
        $lookup=[Net.Dns]::BeginGetHostAddresses($server,$null,$null)
        if(-not $lookup.AsyncWaitHandle.WaitOne(1500)){return $null}
        $addr=([Net.Dns]::EndGetHostAddresses($lookup)|Where-Object {$_.AddressFamily -eq 'InterNetwork'}|Select-Object -First 1)
    } catch { return $null }
    if (-not $addr) { return $null }
    $udp = New-Object System.Net.Sockets.UdpClient
    $udp.Client.ReceiveTimeout = $timeoutMs
    try {
        $txn = New-Object byte[] 12; (New-Object Random).NextBytes($txn)
        $req = [byte[]](0x00, 0x01, 0x00, 0x00) + [byte[]](0x21, 0x12, 0xA4, 0x42) + $txn
        $udp.Connect($addr, $port)
        [void]$udp.Send($req, $req.Length)
        $remote = New-Object System.Net.IPEndPoint([System.Net.IPAddress]::Any, 0)
        $resp = $udp.Receive([ref]$remote)
        $pos = 20
        while ($pos + 4 -le $resp.Length) {
            $atype = ([int]$resp[$pos] -shl 8) -bor $resp[$pos + 1]
            $alen  = ([int]$resp[$pos + 2] -shl 8) -bor $resp[$pos + 3]
            if (($atype -eq 0x20 -or $atype -eq 0x01) -and $alen -ge 8 -and $resp[$pos + 5] -eq 0x01) {
                $ipBytes = @($resp[$pos + 8], $resp[$pos + 9], $resp[$pos + 10], $resp[$pos + 11])
                if ($atype -eq 0x20) {
                    $cookie = [byte[]](0x21, 0x12, 0xA4, 0x42)
                    for ($i = 0; $i -lt 4; $i++) { $ipBytes[$i] = $ipBytes[$i] -bxor $cookie[$i] }
                }
                return ($ipBytes -join '.')
            }
            $pos += 4 + $alen + ((4 - ($alen % 4)) % 4)
        }
    } catch { return $null } finally { $udp.Close() }
    return $null
}

function Test-WebRTC($exitIp) {
    if (-not $exitIp) { return @{ code = 'fail'; detail = '未获取到HTTP出口，无法比较' } }
    $servers = @(@("stun.miwifi.com", 3478), @("stun.chat.bilibili.com", 3478), @("stun.l.google.com", 19302), @("stun.cloudflare.com", 3478))
    $found = @();$jobs=@()
    $probe=(Get-Command Get-StunPublicIP).Definition
    try{
        foreach($s in $servers){
            $worker=[PowerShell]::Create()
            [void]$worker.AddScript(('function Get-StunPublicIP {'+$probe+'}; Get-StunPublicIP $args[0] $args[1]')).AddArgument($s[0]).AddArgument([int]$s[1])
            $jobs+=@(@{worker=$worker;pending=$worker.BeginInvoke()})
        }
        foreach($job in $jobs){
            foreach($r in @($job.worker.EndInvoke($job.pending))){if($r -and $found -notcontains [string]$r){$found+=[string]$r}}
        }
    }finally{foreach($job in $jobs){$job.worker.Dispose()}}
    if ($found.Count -eq 0) { return @{ code = 'warn'; detail = 'STUN未响应，无法确认UDP出口' } }
    $leak = $found | Where-Object { $_ -ne $exitIp }
    if ($leak) { return @{ code = 'fail'; detail = '检测到UDP与HTTP出口不一致' } }
    return @{ code = 'ok'; detail = '已响应的STUN出口与代理一致' }
}

function Test-IPv6Exposure {
    $physical = @(Get-NetAdapter -Physical -ErrorAction Stop)
    $enabled = @($physical | ForEach-Object { Get-NetAdapterBinding -Name $_.Name -ComponentID ms_tcpip6 -ErrorAction Stop } | Where-Object { $_.Enabled })
    $routes = @(Get-NetRoute -AddressFamily IPv6 -ErrorAction Stop | Where-Object { $_.DestinationPrefix -in @('::/0','::/1','8000::/1') })
    $global = @(Get-NetIPAddress -AddressFamily IPv6 -ErrorAction Stop | Where-Object { $_.IPAddress -match '^[23][0-9a-fA-F]{3}:' })
    if ($enabled.Count -eq 0 -and $routes.Count -eq 0 -and $global.Count -eq 0) {
        return @{ code='ok'; detail='物理网卡已关闭，无公网地址或默认路由' }
    }
    return @{ code='fail'; detail='需核查物理网卡、IPv6公网地址或默认路由' }
}

function Test-RulesPinned { (Get-SwitcherProxyState).rules }

function Invoke-CheckDetail($DirectGuard=$null) {
    $checkClock=[Diagnostics.Stopwatch]::StartNew()
    $script:SwitcherHttpResults=@()
    $proxyState = Get-SwitcherProxyState
    $canProbe=[bool]$proxyState.healthy
    $probeRoute=@(Get-ProbeRouteArguments $proxyState)
    $requests=@{}
    if($canProbe){
        foreach($probe in @(@('egress-cloudflare','https://www.cloudflare.com/cdn-cgi/trace'),@('asn-ipinfo','https://ipinfo.io/json'),@('service-claude','https://claude.ai/'),@('service-api','https://api.anthropic.com/v1/models'))){
            $requestArgs=@('-s')+$probeRoute+@('--max-time','8')
            if($probe[0] -like 'service-*'){$requestArgs+=@('-o','NUL')}
            $requests[$probe[0]]=Start-SwitcherHttp $probe[0] ($requestArgs+@($probe[1]))
        }
    }
    if ($proxyState.core) { "代理内核=ok:$($proxyState.label)" } else { "代理内核=fail:$($proxyState.detail)" }
    if($proxyState.scope -eq 'application'){"TUN网卡=warn:仅保护桌面主程序，不要求全机TUN"}
    elseif ($proxyState.tun -and $proxyState.publicProxy) { "TUN网卡=ok:公网代理、私有网段直连规则已核验" }
    elseif ($proxyState.tun -and $proxyState.publicProxyWithExceptions -and $proxyState.directDomainExceptions.Count) { "TUN网卡=ok:已授权国内白名单和应用直连，其余公网代理；规则已核验" }
    elseif ($proxyState.tun -and $proxyState.publicProxyWithExceptions) { "TUN网卡=ok:已授权应用进程直连，其余公网代理；规则已核验" }
    elseif ($proxyState.tun) { "TUN网卡=ok:$($proxyState.label) 隧道已接管，仍按客户端规则分流" } else { "TUN网卡=fail:$($proxyState.detail)" }

    $e = if($canProbe){Get-EgressWithRetry $proxyState $requests}else{@{ip='';loc='';failure='保护路径未就绪，未发送出口探针：'+$proxyState.detail}}
    $requiredExit=[string](Get-SwitcherProxySettings).requiredExitIp
    if(-not(Test-RequiredExitIp $e.ip $requiredExit)){"出口IP=fail:出口未匹配指定VPS；请手动切回，未启动Claude"}
    elseif ($e.loc -eq 'US') { "出口IP=ok:美国出口" }
    elseif($e.ip -and $e.loc){"出口IP=fail:出口国家未符合US要求"}
    else { "出口IP=fail:未确认美国出口；$($e.failure)" }

    $lastipFile = "$BASE\lastip.txt"
    $lastip = if (Test-Path $lastipFile) { (Get-Content $lastipFile -Raw).Trim() } else { '' }
    if (-not $e.ip) { "IP一致=fail:未获取到出口IP" }
    elseif (-not $lastip) { "IP一致=ok:首次记录" }
    elseif ($e.ip -eq $lastip) { "IP一致=ok" }
    else { "IP一致=warn:出口地址发生变化" }
    if ($e.ip) { $e.ip | Out-File -Encoding ascii -NoNewline $lastipFile }

    $tz = (Get-TimeZone).Id
    if (-not $TZ_TARGET) { "时区=warn:未配置目标时区，当前为$tz" }
    elseif ($tz -eq $TZ_TARGET) { "时区=ok" } else { "时区=fail:$tz" }

    # Home location is geographic; regional formatting and UI language are separate.
    try {
        $homeLocation = Get-WinHomeLocation -ErrorAction Stop
        if ($homeLocation.GeoId -eq 244) { "地区=ok:Windows国家/地区为美国" }
        else { "地区=fail:Windows国家/地区与美国出口不一致" }
    } catch { "地区=fail:无法读取Windows国家/地区" }

    try { $v6 = Test-IPv6Exposure; "IPv6=$($v6.code):$($v6.detail)" }
    catch { "IPv6=fail:无法读取IPv6状态" }

    $dns = if($proxyState.scope -eq 'application' -or -not $canProbe){@()}else{@(Resolve-DnsName claude.ai -Type A -ErrorAction SilentlyContinue | Where-Object IPAddress)}
    if($proxyState.scope -eq 'application'){"DNS=warn:应用经本地代理；未对全机DNS作无泄露结论"}
    elseif ($proxyState.provider -eq 'v2rayN') {
        if ($proxyState.dns -and $proxyState.tun -and $dns.Count) { "DNS=ok:v2rayN DNS接管配置已核验且解析成功；不要求Fake-IP" }
        else { "DNS=fail:v2rayN DNS接管或解析未确认" }
    } elseif ($proxyState.healthy -and @($dns | Where-Object {$_.IPAddress -like '198.18.*'}).Count) { "DNS=ok:Clash Fake-IP解析正常；不能单独证明无泄露" }
    else { "DNS=fail:未确认当前隧道的DNS解析；未改动系统DNS" }

    $w=if(-not $canProbe){@{code='fail';detail='保护路径未就绪，未发送STUN探针'}}elseif($proxyState.scope -eq 'application'){@{code='warn';detail='未验证全机STUN；当前主程序外网直连由防火墙拦截'}}else{Test-WebRTC $e.ip}
    "WebRTC=$($w.code):$($w.detail)"

    $directState=if($DirectGuard){$DirectGuard}else{Get-DirectGuardState}
    "protection-info=$($directState.detail)"
    $bg = Get-ScheduledTask -TaskName 'ClaudeBodyguard' -ErrorAction SilentlyContinue
    $heartbeat = Get-Item -LiteralPath "$BASE\bodyguard-heartbeat.txt" -ErrorAction SilentlyContinue
    $guardMode = ''
    try { $guardMode = (Get-Content -LiteralPath "$BASE\guard-policy.json" -Raw -ErrorAction Stop | ConvertFrom-Json).mode } catch {}
    if ($directState.installed -and -not $directState.valid) { '保镖=fail:防直连规则与当前Claude版本不匹配，请更新规则' }
    elseif ($bg.State -eq 'Running' -and $heartbeat -and ((Get-Date).ToUniversalTime() - $heartbeat.LastWriteTimeUtc).TotalSeconds -lt 30) {
        $sessionStatus=$null
        try{$sessionStatus=Get-Content -LiteralPath "$BASE\bodyguard-status.json" -Raw | ConvertFrom-Json}catch{}
        if($sessionStatus.mode -eq 'protecting'){"保镖=ok:保护中，仅管理本工具启动的会话"}
        else{"保镖=ok:已就绪，仅保护本工具启动的会话"}
    }
    elseif ($bg.State -eq 'Disabled' -and $guardMode -eq 'paused') { "保镖=warn:已暂停，不会自动终止Claude" }
    else { "保镖=fail:未运行或心跳失效" }

    if($proxyState.scope -eq 'application'){"规则置顶=warn:当前为显式应用代理和防火墙保护，不代表全机规则已核验"}
    elseif ($proxyState.rules) { "规则置顶=ok:$($proxyState.label) 的Claude/STUN优先规则已核验" } else { "规则置顶=fail:$($proxyState.detail)" }

    $clientLocale = $null
    try { $clientLocale = (Get-Content -LiteralPath "$DATA\config.json" -Raw -Encoding UTF8 -ErrorAction Stop | ConvertFrom-Json).locale } catch {}
    if ($clientLocale -eq 'en-US') { "客户端语言=ok:Claude设置为en-US" }
    elseif ($LocaleMode -eq 'preserve' -and $clientLocale) { "客户端语言=ok:保留用户选择($clientLocale)，与国家/地区独立" }
    elseif ($LocaleMode -eq 'preserve') { "客户端语言=warn:新账号使用默认语言，可在Claude中设置" }
    elseif (-not $clientLocale -and -not (Test-Path -LiteralPath "$DATA\config.json")) { "客户端语言=warn:新账号尚未生成语言设置" }
    else { "客户端语言=fail:Claude未设置为en-US" }

    $org = ''
    if($canProbe){try { $org = ((Complete-SwitcherHttp $requests['asn-ipinfo']) | ConvertFrom-Json).org } catch {}}
    if (-not $org) { "ASN属性=warn:未获取" }
    elseif ($org -match 'Comcast|AT&T|Verizon|Spectrum|Charter|Cox|T-Mobile|Cable|esidential') { "ASN属性=ok:$org" }
    else { "ASN属性=warn:疑似机房($org)" }

    if(-not $canProbe){'生态可达性=fail:保护路径未就绪，未发送HTTP探针'}
    else {
        Complete-SwitcherProbesWithRetry $requests $proxyState @('service-claude','service-api')
        $service=Get-SwitcherServiceSummary $script:SwitcherHttpResults $script:HttpRetrySkipped
        "生态可达性=$($service.code):$($service.detail)"
    }
    # Only fixed labels/status codes; never persist response bodies, URLs, IPs or certificates.
    @{checkedUtc=[datetime]::UtcNow.ToString('o');durationMs=$checkClock.ElapsedMilliseconds;engine='Windows system curl';probesAllowed=$canProbe;skippedReason=$(if($canProbe){''}else{$proxyState.detail});probes=@($script:SwitcherHttpResults)}|ConvertTo-Json -Depth 5|Set-Content -LiteralPath (Join-Path $BASE 'network-probe-status.json') -Encoding UTF8
}

function Invoke-Fix {
    if (-not (Stop-ClaudeApp)) { 'FAIL:请先保存并退出Claude，再修复'; return }
    'FIX:保留现有IPv6、DNS与代理分流设置'
    try{Update-DirectGuardVersion|Out-Null}catch{'FAIL:'+ $_.Exception.Message;return}
    $proxy=Get-SwitcherProxyState
    if (-not $proxy.core -or -not $proxy.tun) {
        'FAIL:请在所用客户端中启动内核并打开TUN；v2rayN还需Claude优先路由与DNS接管'
        return
    }
    $task = Get-ScheduledTask -TaskName 'ClaudeBodyguard' -ErrorAction SilentlyContinue
    if ($task.State -eq 'Disabled') { 'FIX:断线保护已手动暂停，保持暂停状态'; return }
    if ($task -and $task.State -ne 'Running') {
        try { Start-ScheduledTask -TaskName 'ClaudeBodyguard' -ErrorAction Stop; Start-Sleep 3 }
        catch { 'FAIL:无法启动守护任务，请检查任务计划程序'; return }
    }
    $checks=@(Invoke-CheckDetail)
    $checks|Out-File -Encoding utf8 "$BASE\last-check.txt"
    $checks
    'FIX:检查完成。未覆盖代理配置、未重启客户端、未更改网卡绑定。'
}

function Invoke-Status {
    $cur = if (Test-Path "$BASE\current.txt") { (Get-Content "$BASE\current.txt" -Raw).Trim() } else { 'none' }
    $hasA = if (Test-Path "$BASE\accounts\A") { 1 } else { 0 }
    $hasB = if (Test-Path "$BASE\accounts\B") { 1 } else { 0 }
    "current=$cur hasA=$hasA hasB=$hasB"
}

function Stop-ClaudeApp {
    # Account switching must never forcibly terminate a working desktop session.
    if (Test-ClaudeDesktopRunning) { return $false }
    # The browser may keep this account's native bridge running after Claude exits.
    $bridges=@(Get-CimInstance Win32_Process -Filter "Name='chrome-native-host.exe'" -ErrorAction SilentlyContinue | Where-Object {
        $_.ExecutablePath -and $_.ExecutablePath.StartsWith($DATA+'\',[StringComparison]::OrdinalIgnoreCase)
    })
    foreach($bridge in $bridges){Stop-Process -Id $bridge.ProcessId -Force -ErrorAction Stop}
    return $true
}

function Assert-WithinRoot([string]$path, [string]$root) {
    $full = [IO.Path]::GetFullPath($path).TrimEnd('\')
    $parent = [IO.Path]::GetFullPath($root).TrimEnd('\') + '\'
    if (-not $full.StartsWith($parent, [StringComparison]::OrdinalIgnoreCase)) { throw '路径超出允许的目录' }
}

function Remove-SwitcherBackup([string]$path,[string]$parent,[string]$namePattern) {
    # Only app-generated immediate children; never follow a junction or symlink.
    $directory = [IO.Path]::GetFullPath($parent).TrimEnd('\')
    $full = [IO.Path]::GetFullPath($path).TrimEnd('\')
    Assert-WithinRoot $full $directory
    if ((Split-Path -Parent $full) -ine $directory -or (Split-Path -Leaf $full) -notmatch $namePattern) { throw '不属于切换器的备份目录' }
    $ancestor = [IO.DirectoryInfo]::new($directory)
    while ($ancestor) {
        if ($ancestor.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw '备份路径包含链接' }
        $ancestor = $ancestor.Parent
    }
    $pending = [Collections.Generic.Stack[string]]::new()
    $pending.Push($full)
    while ($pending.Count) {
        $folder = $pending.Pop()
        $item = Get-Item -LiteralPath $folder -Force -ErrorAction Stop
        if (-not $item.PSIsContainer -or $item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw '备份目录包含链接' }
        foreach ($entry in Get-ChildItem -LiteralPath $folder -Force -ErrorAction Stop) {
            if ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw '备份内容包含链接' }
            if ($entry.PSIsContainer) { $pending.Push($entry.FullName) }
        }
    }
    Remove-Item -LiteralPath $full -Recurse -Force -ErrorAction Stop
}

function Move-AccountDirectory([string]$source,[string]$destination,[string]$root) {
    Assert-WithinRoot $source $root
    Assert-WithinRoot $destination $root
    if([IO.Path]::GetPathRoot($source) -ne [IO.Path]::GetPathRoot($destination)){throw '账号目录必须在同一卷内原子重命名'}
    if(Test-Path -LiteralPath $destination){throw '原子重命名的目标目录已存在'}
    # Directory.Move does not fall back to a partial per-file move when a file is locked.
    [IO.Directory]::Move([IO.Path]::GetFullPath($source),[IO.Path]::GetFullPath($destination))
}

function Copy-VerifiedTree([string]$source, [string]$destination) {
    if (-not (Test-Path -LiteralPath $source -PathType Container)) { throw '快照源目录不存在' }
    if (Test-Path -LiteralPath $destination) { throw '快照目标必须为新目录' }
    New-Item -ItemType Directory -Path $destination -ErrorAction Stop | Out-Null
    $pending = New-Object 'System.Collections.Generic.Stack[string]'
    $pending.Push([IO.Path]::GetFullPath($source).TrimEnd('\'))
    $root = [IO.Path]::GetFullPath($source).TrimEnd('\')
    while ($pending.Count -gt 0) {
        $folder = $pending.Pop()
        foreach ($item in Get-ChildItem -LiteralPath $folder -Force -ErrorAction Stop) {
            if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw '快照中含链接，停止以避免复制工作区之外的数据' }
            $relative = $item.FullName.Substring($root.Length).TrimStart('\')
            $target = Join-Path $destination $relative
            Assert-WithinRoot $target $destination
            if ($item.PSIsContainer) {
                New-Item -ItemType Directory -Path $target -ErrorAction Stop | Out-Null
                $pending.Push($item.FullName)
            } else {
                $inputStream = [IO.File]::OpenRead($item.FullName)
                try {
                    $outputStream = [IO.File]::Open($target, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
                    try { $inputStream.CopyTo($outputStream) } finally { $outputStream.Dispose() }
                } finally { $inputStream.Dispose() }
                if ((Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256 -ErrorAction Stop).Hash -ne (Get-FileHash -LiteralPath $target -Algorithm SHA256 -ErrorAction Stop).Hash) { throw '快照内容校验失败' }
                [IO.File]::SetLastWriteTimeUtc($target, $item.LastWriteTimeUtc)
            }
        }
    }
}

function Save-Account($name) {
    if ($name -notin @('A','B')) { throw '账号只能是A或B' }
    if (-not (Stop-ClaudeApp)) { throw '请先保存工作并完全退出Claude，再建立快照' }
    $stage = Join-Path $BASE ('staging\save-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path (Split-Path $stage) -Force | Out-Null
    Assert-WithinRoot $stage $BASE
    Copy-VerifiedTree $DATA $stage
    if (-not (Stop-ClaudeApp)) { throw 'Claude已重新运行，未发布快照' }
    $account = Join-Path $BASE "accounts\$name"
    Assert-WithinRoot $account $BASE
    if (Test-Path -LiteralPath $account) {
        $history = Join-Path $BASE ('snapshot-history\' + $name + '-' + [guid]::NewGuid().ToString('N'))
        Assert-WithinRoot $history $BASE
        New-Item -ItemType Directory -Path (Split-Path $history) -Force | Out-Null
        Move-AccountDirectory $account $history $BASE
    }
    try { Move-AccountDirectory $stage $account $BASE }
    catch {
        if($history -and (Test-Path -LiteralPath $history) -and -not(Test-Path -LiteralPath $account)){Move-AccountDirectory $history $account $BASE}
        throw
    }
    Log "已存档账号$name"
    # The new snapshot is published; keep the immediate predecessor for recovery.
    if ($history) {
        $historyParent = Split-Path -Parent $history
        $pattern = '^' + $name + '-[0-9a-f]{32}$'
        foreach ($old in Get-ChildItem -LiteralPath $historyParent -Directory -Force -ErrorAction SilentlyContinue) {
            if ($old.FullName -ieq $history -or $old.Name -notmatch $pattern) { continue }
            try { Remove-SwitcherBackup $old.FullName $historyParent $pattern }
            catch { Log "账号$name 已存档；旧备份未能清理" }
        }
    }
}

function Start-ClaudeApp {
    $launchProxy = Get-SwitcherProxyState
    if (-not $launchProxy.healthy) { throw ('代理保护未就绪，未启动Claude：'+$launchProxy.detail) }
    if (Test-ClaudeDesktopRunning) { throw '请先退出 Claude 桌面版（含托盘），再由切换器启动' }
    Remove-Item -LiteralPath "$BASE\managed-session.json" -ErrorAction SilentlyContinue
    $launchTime = (Get-Date).ToUniversalTime()
    $direct=Get-DirectGuardState
    if($direct.installed -and -not $direct.valid){throw '防直连规则需更新，未启动Claude'}
    if(-not(Test-LocalProxyEndpoint $launchProxy)){throw '所选内核的本地代理端口未通过验证，未启动Claude'}
    $exe=Get-ClaudeExecutable
    if(-not $exe){throw '未找到Claude可执行文件'}
    $desktopImages = @(Get-ClaudeDesktopImagePaths $exe)
    $savedEnvironment=@{}
    foreach($name in @('HTTP_PROXY','HTTPS_PROXY','ALL_PROXY','NO_PROXY')){$savedEnvironment[$name]=[Environment]::GetEnvironmentVariable($name,'Process')}
    try{
        $endpoint='http://127.0.0.1:'+$launchProxy.port
        $env:HTTP_PROXY=$endpoint;$env:HTTPS_PROXY=$endpoint;$env:ALL_PROXY=$endpoint;$env:NO_PROXY='localhost,127.0.0.1,::1'
        Start-Process -FilePath $exe -ArgumentList @(('--proxy-server='+$endpoint),'--disable-quic') -ErrorAction Stop
    }finally{foreach($name in $savedEnvironment.Keys){[Environment]::SetEnvironmentVariable($name,$savedEnvironment[$name],'Process')}}
    $roots = @()
    for ($attempt=0; $attempt -lt 30; $attempt++) {
        $roots = @(Get-Process -Name Claude -ErrorAction SilentlyContinue | ForEach-Object {
            $image = Get-ClaudeProcessImage $_
            if ($image -iin $desktopImages -and $_.StartTime -and $_.StartTime.ToUniversalTime() -ge $launchTime.AddSeconds(-2)) {
                [pscustomobject]@{id=$_.Id;startedUtc=$_.StartTime.ToUniversalTime().ToString('o');image=$image}
            }
        })
        if ($roots.Count -gt 0) { break }
        Start-Sleep -Milliseconds 300
    }
    if ($roots.Count -eq 0) { throw '启动命令已发送，但未检测到Claude进程' }
    $image = $roots[0].image
    $records = @($roots | Where-Object { $_.image -ieq $image } | Select-Object id,startedUtc)
    $manifest = @{session=[guid]::NewGuid().ToString('N');roots=$records;executable=$image;proxy=@{provider=$launchProxy.provider;fingerprint=$launchProxy.fingerprint}} | ConvertTo-Json -Depth 4
    $armFile=Join-Path $BASE 'managed-session.json'
    $tempArm=$armFile+'.tmp'
    [IO.File]::WriteAllText($tempArm,$manifest)
    if (Test-Path -LiteralPath $armFile) { [IO.File]::Replace($tempArm,$armFile,($armFile+'.previous')) }
    else { [IO.File]::Move($tempArm,$armFile) }
}

function Invoke-Switch([string]$target,[switch]$LaunchOnly) {
    if ($target -notin @('A','B')) { throw '账号只能是A或B' }
    if (Test-ClaudeDesktopRunning) { throw '请先保存工作并完全退出 Claude 桌面版，再启动或切换账号' }
    $cur = if (Test-Path "$BASE\current.txt") { (Get-Content "$BASE\current.txt" -Raw).Trim() } else { 'none' }
    if ($cur -notin @('none','A','B')) { throw '当前账号状态无效，停止操作' }
    # 'none' means the desktop has never been switched: its live login is the main account.
    if ($LaunchOnly -and ($target -ne 'A' -or $cur -notin @('none','A'))) { throw '当前桌面档位不是主号 A；只启动模式不会恢复或切换存档' }
    Ensure-ProxyGuardVersion
    $checks = @(Invoke-CheckDetail)
    $rows = @($checks | Where-Object { $_ -match '^[^=]+=(ok|warn|fail)(:|$)' })
    if ($rows.Count -ne 14 -or @($rows | Where-Object { $_ -match '=fail(:|$)' }).Count -gt 0) { throw '环境检查未通过，账号数据保持原状' }
    if ($LaunchOnly) {
        Start-ClaudeApp
        'OK:已启动 Claude'
        return
    }

    $savedCurrent = $false
    # 首次运行:收编当前登录为账号A
    if ($cur -eq 'none' -and (Test-Path $DATA) -and (Get-ChildItem $DATA -ErrorAction SilentlyContinue)) {
        if (-not (Stop-ClaudeApp)) { "FAIL:Claude 未能退出，请手动退出后重试"; return }
        Save-Account A
        $savedCurrent = $true
        $cur = 'A'; 'A' | Out-File -Encoding ascii -NoNewline "$BASE\current.txt"
        Log "首次运行:当前登录状态已收编为账号A"
        "NOTE:已将当前登录收编为账号A"
    }

    if ($cur -eq $target) { Start-ClaudeApp; "INFO:当前已是账号$target"; return }

    if (-not (Stop-ClaudeApp)) { "FAIL:Claude 未能退出，请手动退出后重试"; return }

    if (-not $savedCurrent -and $cur -ne 'none' -and (Test-Path $DATA)) {
        Save-Account $cur
        $savedCurrent = $true
    }

    $dataParent = Split-Path -Parent $DATA
    $restoreStage = Join-Path $dataParent ('Claude.switch-stage-' + [guid]::NewGuid().ToString('N'))
    $rollback = Join-Path $dataParent ('Claude.switch-rollback-' + [guid]::NewGuid().ToString('N'))
    Assert-WithinRoot $DATA $dataParent
    Assert-WithinRoot $restoreStage $dataParent
    Assert-WithinRoot $rollback $dataParent
    if (Test-Path -LiteralPath "$BASE\accounts\$target") { Copy-VerifiedTree "$BASE\accounts\$target" $restoreStage }
    else { New-Item -ItemType Directory -Path $restoreStage -ErrorAction Stop | Out-Null }
    if (-not (Stop-ClaudeApp)) { throw 'Claude已重新运行，停止切换' }
    if (Test-Path -LiteralPath $DATA) { Move-AccountDirectory $DATA $rollback $dataParent }
    try { Move-AccountDirectory $restoreStage $DATA $dataParent }
    catch {
        if ((Test-Path -LiteralPath $rollback) -and -not (Test-Path -LiteralPath $DATA)) { Move-AccountDirectory $rollback $DATA $dataParent }
        throw
    }
    $target | Out-File -Encoding ascii -NoNewline -ErrorAction Stop "$BASE\current.txt"
    try { Start-ClaudeApp }
    catch {
        Log "已切换到账号$target；启动未完成，保留回退副本"
        throw "已切换到账号$target，但启动未完成：$($_.Exception.Message)"
    }
    Log "已切换到账号$target 并启动"
    if ($savedCurrent -and (Test-Path -LiteralPath $rollback)) {
        try {
            $physicalParent = [Switcher.ProcessMetadata]::ResolveImagePath($dataParent)
            if (-not $physicalParent) { throw '无法核实回退目录的实际位置' }
            $physicalRollback = Join-Path $physicalParent (Split-Path -Leaf $rollback)
            Remove-SwitcherBackup $physicalRollback $physicalParent '^Claude\.switch-rollback-[0-9a-f]{32}$'
        } catch { Log "已切换到账号$target 并启动；回退副本未能清理" }
    }
    "OK:已切换到账号$target"
}

function Export-SwitcherReport {
    $last=Get-Content -LiteralPath "$BASE\last-check.txt" -Raw -Encoding UTF8 -ErrorAction Stop
    $allowed=@('代理内核','TUN网卡','出口IP','IP一致','时区','地区','IPv6','DNS','WebRTC','保镖','规则置顶','客户端语言','ASN属性','生态可达性')
    $items=@()
    foreach($line in [regex]::Split($last,'\r\n|\n|\r')){
        if($line.Trim() -notmatch '^([^=]+)=(ok|warn|fail)(?::(.*))?$'){continue}
        if($Matches[1] -notin $allowed){continue}
        $detail=[string]$Matches[3]
        $detail=[regex]::Replace($detail,'(?<![\w])(?:\d{1,3}\.){3}\d{1,3}(?![\w])','[IP已隐藏]')
        $detail=[regex]::Replace($detail,'(?i)(?:[0-9a-f]{0,4}:){2,}[0-9a-f:]{0,39}','[IPv6已隐藏]')
        $detail=[regex]::Replace($detail,'(?i)[a-z]:[\\/][^\r\n]*','[本地路径已隐藏]')
        $items+=@{name=$Matches[1];status=$Matches[2];detail=$detail}
    }
    if($items.Count -ne $allowed.Count){throw '检测结果不完整，请先重新检查再导出'}
    $directory=Join-Path $BASE 'reports';New-Item -ItemType Directory -Path $directory -Force|Out-Null
    $file=Join-Path $directory ('diagnostic-'+(Get-Date -Format 'yyyyMMdd-HHmmss')+'.json')
    @{application='Claude Switcher Desktop';version='0.2.0';exportedUtc=[datetime]::UtcNow.ToString('o');checkedUtc=(Get-Item -LiteralPath "$BASE\last-check.txt").LastWriteTimeUtc.ToString('o');privacy='Only allowlisted diagnostic results; IPs and local paths redacted. No account/config/log files.';checks=$items}|ConvertTo-Json -Depth 6|Set-Content -LiteralPath $file -Encoding UTF8
    'OK:脱敏报告已保存：'+$file
}

# Keep installation from interrupting the user's running session.
if (($args[0] -in @('switch', 'launch-desktop', 'fix')) -and (Test-Path -LiteralPath "$BASE\activation-deferred.txt")) {
    'FAIL:当前为仅检测模式。请完成 Claude 会话并退出后，再完成防护配置与账号切换启用。'
    exit 1
}

switch ($args[0]) {
    'check-and-adapt' {
        $direct=$null
        try{$direct=Update-DirectGuardVersion}catch{Log 'Claude版本规则更新未完成；保留失败状态，禁止启动'}
        $r = Invoke-CheckDetail $direct
        $r | Out-File -Encoding utf8 "$BASE\last-check.txt"
        $r
    }
    'checkdetail' {
        $r = Invoke-CheckDetail
        $r | Out-File -Encoding utf8 "$BASE\last-check.txt"
        $r
    }
    'status' { Invoke-Status }
    'export-report' {try{Export-SwitcherReport}catch{'FAIL:报告导出失败，请重新检查';exit 1}}
    'firewall-enable' {
        try{
            if(Test-ClaudeDesktopRunning){throw '请先退出 Claude 桌面版'}
            $state=Get-DirectGuardState
            if(-not $state.valid){
                $p=Start-Process powershell.exe -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ArgumentList @('-NoProfile','-ExecutionPolicy','Bypass','-File',('"'+(Join-Path $BASE 'manage-firewall.ps1')+'"'))
                if($p.ExitCode -ne 0){throw '防火墙设置未完成'}
            }
            $state=Get-DirectGuardState
            if(-not $state.valid){throw '规则未通过核验'}
            'OK:主程序防直连已启用并核验'
        }catch{'FAIL:'+ $_.Exception.Message;exit 1}
    }
    'proxy-info' { Get-SwitcherProxyState | ConvertTo-Json -Compress }
    'guard-on' {
        try {
            if (-not (Get-SwitcherProxyState).healthy) { throw '当前客户端的TUN、Claude路由或DNS保护未就绪' }; Ensure-ProxyGuardVersion
            Enable-ScheduledTask -TaskName 'ClaudeBodyguard' -ErrorAction Stop | Out-Null
            Start-ScheduledTask -TaskName 'ClaudeBodyguard' -ErrorAction Stop
            [IO.File]::WriteAllText("$BASE\guard-policy.json", '{"mode":"enabled"}')
            'OK:已启用当前客户端的断线保护，仅管理本工具启动的会话'
        } catch { "FAIL:$($_.Exception.Message)"; exit 1 }
    }
    'guard-off' {
        try {
            Stop-ScheduledTask -TaskName 'ClaudeBodyguard' -ErrorAction Stop
            Disable-ScheduledTask -TaskName 'ClaudeBodyguard' -ErrorAction Stop | Out-Null
            [IO.File]::WriteAllText("$BASE\guard-policy.json", '{"mode":"paused"}')
            'OK:已暂停断线保护'
        } catch { "FAIL:$($_.Exception.Message)"; exit 1 }
    }
    'fix'    { if (Test-ClaudeDesktopRunning) { 'FAIL:请先完全退出 Claude 桌面版，再修复网络'; exit 1 }; Invoke-Fix }
    { $_ -in @('switch','launch-desktop') } {
        $launchOnly = $_ -eq 'launch-desktop'
        $target = if ($launchOnly) { 'A' } else { $args[1] }
        $switchLock = New-Object Threading.Mutex($false, 'Local\ClaudeSwitcherAccountSwitch')
        if (-not $switchLock.WaitOne(0)) { $switchLock.Dispose(); 'FAIL:另一个账号切换正在进行'; exit 1 }
        try { Invoke-Switch $target -LaunchOnly:$launchOnly }
        catch { "FAIL:$($_.Exception.Message)"; exit 1 }
        finally { $switchLock.ReleaseMutex(); $switchLock.Dispose() }
    }
    default  { "用法: claude-switch.ps1 checkdetail|status|fix|launch-desktop|switch A|B" }
}
