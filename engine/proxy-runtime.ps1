. (Join-Path $PSScriptRoot 'process-metadata.ps1')
# Read-only proxy adapters. Never start/reload a client or change host networking.
function Get-SwitcherProxySettings {
    $result = @{ provider='auto'; v2rayNRoot=''; node='';localProxyPort=0;protectionMode='auto';publicRoutingMode='any';directProcessExceptions=@();directDomainExceptions=@();requiredVpsAddress='';requiredExitIp='' }
    try {
        $saved = Get-Content -LiteralPath "$BASE\proxy-settings.json" -Raw -ErrorAction Stop | ConvertFrom-Json -ErrorAction Stop
        if ($saved.provider -in @('auto','clash','v2rayN','flclash')) { $result.provider=$saved.provider }
        $result.requiredVpsAddress=[string]$saved.requiredVpsAddress
        $result.requiredExitIp=[string]$saved.requiredExitIp
        $result.v2rayNRoot=[string]$saved.v2rayNRoot
        if($saved.protectionMode -in @('auto','tun')){$result.protectionMode=[string]$saved.protectionMode}
        if($saved.publicRoutingMode -in @('any','global')){$result.publicRoutingMode=[string]$saved.publicRoutingMode}
        $result.directProcessExceptions=@($saved.directProcessExceptions | Where-Object {$_})
        $result.directDomainExceptions=@($saved.directDomainExceptions | Where-Object {$_})
        if([int]$saved.localProxyPort -gt 0 -and [int]$saved.localProxyPort -le 65535){$result.localProxyPort=[int]$saved.localProxyPort}
    } catch {}
    try { $result.node=[string](Get-Content -LiteralPath "$BASE\controller-settings.json" -Raw -ErrorAction Stop | ConvertFrom-Json).node } catch {}
    return $result
}

function Test-RequiredVpsOutbound($config, [string]$RequiredAddress) {
    if(-not $RequiredAddress){return $true}
    $proxy=@($config.outbounds | Where-Object {$_.tag -eq 'proxy'})
    if($proxy.Count -ne 1){return $false}
    $p=$proxy[0]
    if($p.protocol -ne 'vless' -or $p.streamSettings.security -ne 'reality' -or $p.proxySettings.tag -or $p.streamSettings.sockopt.dialerProxy){return $false}
    if($p.settings.address){return [string]$p.settings.address -ceq $RequiredAddress}
    return $p.settings.vnext -and @($p.settings.vnext).Count -eq 1 -and [string]$p.settings.vnext[0].address -ceq $RequiredAddress
}

function Test-RequiredExitIp([string]$ActualIp, [string]$RequiredIp) {
    return -not $RequiredIp -or ($ActualIp -and $ActualIp -ceq $RequiredIp)
}

function Get-ProtectedProxyDomains {
    return @('ant.dev','anthropic.team','antspace.dev','chatbotclaude.com','claude.app','claude.dev','claude.new','claude.site','claudeacademy.com','claudepages.dev','claudestudio.com','servd-anthropic-website.b-cdn.net','claude.ai','claude.com','clau.de','anthropic.com','claudeusercontent.com','claudemcpclient.com','claudemcpcontent.com','googleapis.com','google.com','gstatic.com','googleusercontent.com','chatgpt.com','openai.com','oaistatic.com','oaiusercontent.com','challenges.cloudflare.com','datadoghq.com','segment.io','stripe.com','stripe.network','stripecdn.com','intercom.io','intercomcdn.com','intercomassets.com','stun.miwifi.com','stun.chat.bilibili.com','stun.l.google.com','stun.cloudflare.com')
}

function Get-SupportedDomesticDirectDomains {
    # Explicit first-party exceptions only. Never accept all .cn, geoip, regex or a CDN-wide shortcut.
    return @('tencent.com','tencentmeeting.com','weiyun.com','foxmail.com','qzone.com','baidu.com','bdstatic.com','qq.com','qpic.cn','gtimg.cn','gtimg.com','wechat.com','weixin.com','servicewechat.com','qlogo.cn','wechatpay.cn','tenpay.com','taobao.com','tmall.com','alipay.com','alicdn.com','jd.com','jdcdn.com','bilibili.com','hdslb.com','douyin.com','douyincdn.com','douyinpic.com','douyinstatic.com','douyinvod.com','iesdouyin.com','weibo.com','xiaohongshu.com','zhihu.com','163.com','126.com','yangjibao.com','scxszz.cn','yuketang.cn','matrix.tencent.com','meeting.tencent.com') | ForEach-Object {'domain:'+$_}
}

function Test-XrayNodeBootstrapDns($server,$config) {
    $out=@($config.outbounds|Where-Object {$_.tag -eq 'proxy'})
    if($out.Count -ne 1){return $false}
    $address=[string]$out[0].settings.address
    if(-not $address -and $out[0].settings.vnext -and @($out[0].settings.vnext).Count -eq 1){$address=[string]$out[0].settings.vnext[0].address}
    if(-not $address -or -not $server.domains -or @($server.domains).Count -ne 1 -or $server.domains[0] -cnotin @($address,('full:'+$address))){return $false}
    foreach($name in @(Get-ProtectedProxyDomains)){if($address -eq $name -or $address.EndsWith('.'+$name)){return $false}}
    if($server.address -notin @('119.29.29.29','223.5.5.5') -or ($server.port -and $server.port -ne 53) -or $server.skipFallback -ne $true -or [string]$server.tag -notmatch '^direct-dns-[12]$'){return $false}
    if(@($config.dns.servers|Where-Object {$_.tag -eq $server.tag}).Count -ne 1 -or @($config.inbounds|Where-Object {$_.tag -eq $server.tag}).Count){return $false}
    return Test-ProxyRuleUnconditional $server @('address','port','domains','skipFallback','tag')
}

function Get-AuthorizedDirectDnsTags($config,[string[]]$AllowedDomains) {
    foreach($server in @($config.dns.servers)) {
        if(Test-XrayNodeBootstrapDns $server $config){$server.tag;continue}
        if([string]$server.tag -notmatch '^direct-dns-\d+$'){continue}
        if(@($config.dns.servers|Where-Object {$_.tag -eq $server.tag}).Count -ne 1){continue}
        if($server.address -notin @('119.29.29.29','223.5.5.5') -or ($server.port -and $server.port -ne 53) -or $server.skipFallback -ne $true){continue}
        if(-not @($server.domains).Count -or @($server.domains|Where-Object {$_ -cnotin $AllowedDomains}).Count){continue}
        $overlapsProtected=$false
        foreach($pattern in @($server.domains)){
            $suffix=$pattern.Substring(7)
            foreach($name in @(Get-ProtectedProxyDomains)){
                if($name -eq $suffix -or $name.EndsWith('.'+$suffix) -or $suffix.EndsWith('.'+$name)){$overlapsProtected=$true;break}
            }
        }
        if($overlapsProtected){continue}
        if(-not(Test-ProxyRuleUnconditional $server @('address','port','domains','skipFallback','tag'))){continue}
        if(@($config.inbounds|Where-Object {$_.tag -eq $server.tag}).Count){continue}
        $server.tag
    }
}

function Test-ProxyRuleUnconditional($rule, [string[]]$allowed) {
    foreach($property in $rule.PSObject.Properties) {
        if ($property.Name -notin $allowed -and $null -ne $property.Value -and [string]$property.Value -ne '' -and [string]$property.Value -ne 'False') { return $false }
    }
    return $true
}

# v2rayN 7.25.6 inserts five built-in rules ahead of the user's routing rules.
# Recognize only this exact prefix, including the core-only bypass allowlist.
function Get-XrayNativeTunPrefix($config, [string]$TrustedRoot) {
    $rules=@($config.routing.rules)
    if($rules.Count -lt 9){return $false}
    $a=$rules[0];$b=$rules[1];$dnsCore=$rules[2];$directCore=$rules[3];$dnsTun=$rules[4]
    $dnsOut=@($config.outbounds|Where-Object {$_.protocol -eq 'dns' -and $_.tag -in @('dns','dns-out')})
    if($dnsOut.Count -ne 1){return $false}
    $dnsTag=[string]$dnsOut[0].tag
    if($a.outboundTag -ne 'block' -or $a.network -ne 'udp' -or $a.port -ne '135,137-139,5353' -or -not(Test-ProxyRuleUnconditional $a @('type','network','port','outboundTag'))){return $false}
    if($b.outboundTag -ne 'block' -or @($b.ip).Count -ne 2 -or @($b.ip) -notcontains '224.0.0.0/3' -or @($b.ip) -notcontains 'ff00::/8' -or -not(Test-ProxyRuleUnconditional $b @('type','ip','outboundTag'))){return $false}
    $allowed=@('xray/','self/')
    if($TrustedRoot){$allowed+=(Join-Path $TrustedRoot 'bin\sing_box\sing-box.exe')}
    foreach($r in @($dnsCore,$directCore)) {
        if(-not @($r.process).Count -or @($r.process | Where-Object {$_ -notin $allowed}).Count){return $false}
    }
    if((@($dnsCore.process|Sort-Object) -join '|') -ne (@($directCore.process|Sort-Object) -join '|')){return $false}
    if($dnsCore.outboundTag -ne $dnsTag -or $dnsCore.port -ne '53' -or -not(Test-ProxyRuleUnconditional $dnsCore @('type','process','port','outboundTag'))){return $false}
    if($directCore.outboundTag -ne 'direct' -or -not(Test-ProxyRuleUnconditional $directCore @('type','process','outboundTag'))){return $false}
    if($dnsTun.outboundTag -ne $dnsTag -or $dnsTun.port -ne '53' -or @($dnsTun.inboundTag).Count -ne 1 -or $dnsTun.inboundTag[0] -ne 'tun' -or -not(Test-ProxyRuleUnconditional $dnsTun @('type','inboundTag','port','outboundTag'))){return $false}
    return @($config.inbounds|Where-Object {$_.protocol -eq 'tun' -and $_.tag -eq 'tun'}).Count -eq 1
}

function Test-XrayNativeDns($config, $dnsRoute) {
    if($config.dns.script){return $false}
    if(-not $dnsRoute -or -not $dnsRoute.inboundTag){return $false}
    if($dnsRoute.outboundTag -ne 'proxy' -or @($dnsRoute.inboundTag).Count -ne 1 -or $dnsRoute.inboundTag[0] -ne $config.dns.tag -or -not $config.dns.tag -or -not(Test-ProxyRuleUnconditional $dnsRoute @('type','inboundTag','outboundTag'))){return $false}
    # Parallel queries can contact every matching server. Check the whole selected
    # set, not only its first entry; all fallback resolvers must remain proxied too.
    foreach($name in @(Get-ProtectedProxyDomains)) {
        $matched=$false
        foreach($server in @($config.dns.servers)) {
            if(Test-XrayNodeBootstrapDns $server $config){continue}
            $patterns=@($server.domains)
            if($server -is [string]){
                if(-not $matched -or $server -notmatch '^https://'){return $false}
                continue
            }
            if(-not $server.domains){return $false}
            $matchesName=$false
            foreach($pattern in $patterns) {
                if($pattern -like 'full:*'){if($name -eq $pattern.Substring(5)){$matchesName=$true}}
                elseif($pattern -like 'domain:*'){$suffix=$pattern.Substring(7);if($name -eq $suffix -or $name.EndsWith('.'+$suffix)){$matchesName=$true}}
                else{return $false}
            }
            if(-not $matchesName){
                if($server.skipFallback -ne $true -and ($server.address -notmatch '^https://' -or $server.tag)){return $false}
                continue
            }
            if($server.address -notmatch '^https://' -or $server.tag -or $server.expectedIPs -or $server.skipFallback -ne $true){return $false}
            $matched=$true
        }
        if(-not $matched){return $false}
        if(@($config.dns.hosts.PSObject.Properties | Where-Object {$name -eq $_.Name -or $_.Name -like '*:*'}).Count){return $false}
    }
    return $true
}

function Test-XrayPublicProxyRules($config, [string]$TrustedRoot, [string[]]$AllowedDirectProcesses=@(), [string[]]$AllowedDirectDomains=@()) {
    # Explicit opt-in only; browsers, Claude, wildcards and path prefixes are never exceptions.
    $supported=@('QQ','qq','QQEX','qqex','WeChat','wechat','Weixin','weixin','WeChatAppEx','wechatappex','WeixinExt','weixinext','WeMeetApp','wemeetapp')
    if(@($AllowedDirectProcesses | Where-Object {$_ -cnotin $supported}).Count){return $false}
    $supportedDomains=@(Get-SupportedDomesticDirectDomains)
    if(@($AllowedDirectDomains|Where-Object {$_ -cnotin $supportedDomains}).Count){return $false}
    $directDnsTags=@(Get-AuthorizedDirectDnsTags $config $AllowedDirectDomains)
    # v2rayN numbers node bootstrap DNS before domestic DNS. Switching from an
    # IP-address VPS to a hostname node shifts the domestic tag from 1 to 2.
    # An unused tag cannot match traffic; never allow it if an inbound or DNS
    # server actually defines it without passing the scoped DNS audit above.
    if($AllowedDirectDomains.Count){
        $directDnsTags+=@('direct-dns-1','direct-dns-2') | Where-Object {
            $tag=$_
            -not @($config.inbounds|Where-Object {$_.tag -eq $tag}).Count -and -not @($config.dns.servers|Where-Object {$_.tag -eq $tag}).Count
        }
    }
    if(-not(Get-XrayNativeTunPrefix $config $TrustedRoot) -or $config.routing.script -or $config.routing.balancers){return $false}
    $direct=@($config.outbounds|Where-Object {$_.tag -eq 'direct'})
    if($direct.Count -ne 1 -or $direct[0].protocol -ne 'freedom' -or $direct[0].settings.redirect){return $false}
    $block=@($config.outbounds|Where-Object {$_.tag -eq 'block'})
    if($block.Count -ne 1 -or $block[0].protocol -ne 'blackhole'){return $false}
    $private=@('10.0.0.0/8','172.16.0.0/12','192.168.0.0/16','127.0.0.0/8','169.254.0.0/16','::1/128','fc00::/7','fe80::/10')
    $catchAll=$false
    foreach($rule in @($config.routing.rules|Select-Object -Skip 5)) {
        if($rule.balancerTag){return $false}
        if($rule.outboundTag -eq 'direct') {
            if(@($rule.process).Count -and $AllowedDirectProcesses.Count -and -not @($rule.process | Where-Object {$_ -cnotin $AllowedDirectProcesses}).Count -and (Test-ProxyRuleUnconditional $rule @('type','process','outboundTag'))){continue}
            if(@($rule.domain).Count -and $AllowedDirectDomains.Count -and -not @($rule.domain|Where-Object {$_ -cnotin $AllowedDirectDomains}).Count -and (Test-ProxyRuleUnconditional $rule @('type','domain','outboundTag'))){continue}
            if(@($rule.inboundTag).Count -and $directDnsTags.Count -and -not @($rule.inboundTag|Where-Object {$_ -cnotin $directDnsTags}).Count -and (Test-ProxyRuleUnconditional $rule @('type','inboundTag','outboundTag'))){continue}
            # No geosite/geoip country shortcuts or public DNS exceptions in global mode.
            if(-not @($rule.ip).Count -or @($rule.ip|Where-Object {$_ -notin $private}).Count -or -not(Test-ProxyRuleUnconditional $rule @('type','ip','port','network','outboundTag'))){return $false}
        } elseif($rule.outboundTag -eq 'proxy') {
            if($rule.network -in @('tcp,udp','udp,tcp') -and (Test-ProxyRuleUnconditional $rule @('type','network','outboundTag'))){$catchAll=$true}
        } elseif($rule.outboundTag -ne 'block'){return $false}
    }
    return $catchAll
}


# Authorized Google AI split: validate the exception before auditing the original
# Claude protection policy. No Claude traffic or generic Google domains qualify.
function Get-GatekeeperAiDomains {
    return @('domain:gemini.google.com','domain:google.com','domain:googleapis.com','domain:gstatic.com','domain:googleusercontent.com','domain:ggpht.com','domain:recaptcha.net','domain:google.dev','domain:antigravity.google','domain:gvt1.com','domain:gvt2.com','domain:googletagmanager.com','domain:google-analytics.com','domain:doubleclick.net','domain:googlesyndication.com','domain:googleadservices.com','domain:withgoogle.com')
}

# Gatekeeper AI line: v2rayN hands the Google family and Antigravity to Gatekeeper's own core on
# loopback 18390 (one ikuuu exit for every app). Claude's process pin stays first.
function ConvertTo-GatekeeperAuditConfig($config, $out) {
    $tag = [string]$out.tag
    $rules = @($config.routing.rules)
    if(-not (Get-XrayNativeTunPrefix $config 'D:\v2rayN-windows-64')){throw 'Gatekeeper AI line requires native Xray TUN'}
    $split = @($rules | Where-Object {$_.outboundTag -ceq $tag})
    if($split.Count -ne 2 -or $rules[6].outboundTag -cne $tag -or $rules[7].outboundTag -cne $tag){throw 'Gatekeeper AI line must follow Claude process pin'}
    $expectedProcesses = @('Antigravity','antigravity','language_server_windows_x64',"$env:LOCALAPPDATA\Programs\antigravity\resources\bin\language_server.exe")
    $p=$rules[6];$d=$rules[7]
    if(-not(Test-ProxyRuleUnconditional $p @('type','process','outboundTag')) -or (@($p.process) -join "`n") -cne ($expectedProcesses -join "`n")){throw 'Unexpected Gatekeeper AI process scope'}
    if(-not(Test-ProxyRuleUnconditional $d @('type','domain','outboundTag')) -or (@($d.domain) -join "`n") -cne ((Get-GatekeeperAiDomains) -join "`n")){throw 'Unexpected Gatekeeper AI domain scope'}
    if($out.protocol -cne 'socks' -or $out.proxySettings.tag -or $out.streamSettings.sockopt.dialerProxy -or $out.streamSettings.security){throw 'Gatekeeper AI outbound must be a plain SOCKS hop'}
    # v2rayN 7.x writes the flat form (settings.address/port); older Xray configs use settings.servers[].
    $servers=@(if($out.settings.PSObject.Properties.Name -contains 'servers'){$out.settings.servers}else{$out.settings})
    if($servers.Count -ne 1 -or [string]$servers[0].address -cne '127.0.0.1' -or [int]$servers[0].port -ne 18390){throw 'Gatekeeper AI outbound must be loopback 127.0.0.1:18390'}
    if(@($config.inbounds | Where-Object {$_.port -eq 18390}).Count){throw 'Port 18390 belongs to Gatekeeper, not v2rayN'}
    $copy=$config | ConvertTo-Json -Depth 100 | ConvertFrom-Json
    $copy.routing.rules=@($copy.routing.rules[0..5])+@($copy.routing.rules[8..($copy.routing.rules.Count-1)])
    $copy.outbounds=@($copy.outbounds | Where-Object {$_.tag -cne $tag})
    return $copy
}

function ConvertTo-ClaudeAuditConfig($config) {
    $gk = @($config.outbounds | Where-Object {([string]$_.tag) -clike '*-proxy-Gatekeeper-AI'})
    if($gk.Count -gt 1){throw 'Ambiguous Gatekeeper AI outbound'}
    if($gk.Count -eq 1){ return ConvertTo-GatekeeperAuditConfig $config $gk[0] }
    $tag = '5409542941125710296-proxy-日本S01 | IEPL'
    $rules = @($config.routing.rules)
    $split = @($rules | Where-Object {$_.outboundTag -ceq $tag})
    if(-not $split.Count){ return $config }
    if(-not (Get-XrayNativeTunPrefix $config 'D:\v2rayN-windows-64')){throw 'Google AI split requires native Xray TUN'}
    if($split.Count -ne 3 -or $rules[6].outboundTag -cne $tag -or $rules[7].outboundTag -cne $tag -or $rules[8].outboundTag -cne $tag){throw 'Google AI split must follow Claude process pin'}
    $expectedProcesses = @('Antigravity','antigravity','language_server_windows_x64',"$env:LOCALAPPDATA\Programs\antigravity\resources\bin\language_server.exe")
    $expectedDomains = @('domain:gemini.google.com','domain:antigravity.google','domain:antigravity.google.com','domain:cloudcode-pa.googleapis.com','domain:daily-cloudcode-pa.googleapis.com','domain:generativelanguage.googleapis.com')
    $p=$rules[6];$d=$rules[7]
    if(-not(Test-ProxyRuleUnconditional $p @('type','process','outboundTag')) -or (@($p.process) -join "`n") -cne ($expectedProcesses -join "`n")){throw 'Unexpected Google AI process scope'}
    if(-not(Test-ProxyRuleUnconditional $d @('type','domain','outboundTag')) -or (@($d.domain) -join "`n") -cne ($expectedDomains -join "`n")){throw 'Unexpected Google AI domain scope'}
    $entry=$rules[8]
    $entryDomains=@('domain:googleapis.com','domain:google.com','domain:gstatic.com','domain:googleusercontent.com','domain:antigravity.google','full:api.ipify.org')
    if(-not(Test-ProxyRuleUnconditional $entry @('type','inboundTag','domain','outboundTag')) -or @($entry.inboundTag).Count -ne 1 -or $entry.inboundTag[0] -cne 'socks2' -or (@($entry.domain) -join "`n") -cne ($entryDomains -join "`n")){throw 'Unexpected Antigravity dedicated-entry scope'}
    $listener=@($config.inbounds | Where-Object {$_.tag -ceq 'socks2'})
    if($listener.Count -ne 1 -or $listener[0].protocol -cne 'mixed' -or $listener[0].listen -cne '127.0.0.1' -or $listener[0].port -ne 7891){throw 'Antigravity entry must be loopback-only port 7891'}
    if(@($config.inbounds | Where-Object {$_.port -eq 7891}).Count -ne 1){throw 'Ambiguous dedicated port'}
    $out=@($config.outbounds | Where-Object {$_.tag -ceq $tag})
    if($out.Count -ne 1 -or $out[0].protocol -cne 'shadowsocks'){throw 'Unexpected Google AI outbound'}
    $o=$out[0];$s=$o.settings
    if($o.proxySettings.tag -or $o.streamSettings.sockopt.dialerProxy -or $o.streamSettings.security -or $o.streamSettings.network -notin @($null,'','tcp','raw')){throw 'Google AI outbound cannot chain or change transport'}
    if(-not(Test-ProxyRuleUnconditional $s @('address','port','password','method','ota','level'))){throw 'Unexpected Shadowsocks settings'}
    $payload=([string]$s.address)+"`n"+([string]$s.port)+"`n"+([string]$s.method)+"`n"+([string]$s.password)
    $sha=[Security.Cryptography.SHA256]::Create()
    try{$actual=([BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($payload)))).Replace('-','').ToLowerInvariant()}finally{$sha.Dispose()}
    # The installed copy pins the authorized node by SHA-256 of address/port/method/password; removed from the repository.
    $authorized=[string]$env:GK_AUTHORIZED_NODE_SHA256
    if(-not $authorized -or $actual -cne $authorized){throw 'Google AI node differs from authorized ikuuu node'}
    $copy=$config | ConvertTo-Json -Depth 100 | ConvertFrom-Json
    $copy.routing.rules=@($copy.routing.rules[0..5])+@($copy.routing.rules[9..($copy.routing.rules.Count-1)])
    $copy.inbounds=@($copy.inbounds | Where-Object {$_.tag -cne 'socks2'})
    # v2rayN may add direct bootstrap DNS for this exact node hostname.
    # Validate it using the existing node-bootstrap audit, then omit only this
    # server from the normalized Claude audit; protected-domain DNS stays intact.
    $bootstrapContext=$config | ConvertTo-Json -Depth 100 | ConvertFrom-Json
    $nodeCopy=$o | ConvertTo-Json -Depth 100 | ConvertFrom-Json
    $nodeCopy.tag='proxy'
    $bootstrapContext.outbounds=@($nodeCopy)
    $copy.dns.servers=@($copy.dns.servers | Where-Object {-not(Test-XrayNodeBootstrapDns $_ $bootstrapContext)})
    $copy.outbounds=@($copy.outbounds | Where-Object {$_.tag -cne $tag})
    return $copy
}

function Get-V2rayConfigAudit($config, [string]$kind, [string]$TrustedRoot, [string[]]$AllowedDirectProcesses=@(), [string[]]$AllowedDirectDomains=@()) {
    if($kind -eq 'xray'){ $config=ConvertTo-ClaudeAuditConfig $config }
    $answer=@{kind=$kind;interface='';tun=$false;pinned=$false;dns=$false;port=0;proxyTag='proxy';publicProxy=$false;publicProxyWithExceptions=$false;directProcessExceptions=@();directDomainExceptions=@()}
    $proxy=@($config.outbounds | Where-Object {$_.tag -eq 'proxy'})
    # A loopback SOCKS chain needs an additional runtime audit; do not claim it safe here.
    if($proxy.Count -ne 1){return $answer}
    if($kind -eq 'xray') {
        if($proxy[0].protocol -in @('freedom','blackhole','dns','loopback','socks','http') -or -not $proxy[0].protocol -or $proxy[0].streamSettings.sockopt.dialerProxy){return $answer}
        $tun=@($config.inbounds | Where-Object {$_.protocol -eq 'tun'})
        $mixed=@($config.inbounds | Where-Object {$_.protocol -in @('mixed','socks','http')})
        if($mixed.Count){$answer.port=[int]$mixed[0].port}
        if($tun.Count -ne 1){return $answer}
        $answer.interface=[string]$tun[0].settings.name
        $answer.tun=(@($tun[0].settings.autoSystemRoutingTable) -contains '0.0.0.0/0') -and (@($tun[0].settings.autoSystemWfpBlockLeak) -contains 'dns')
        $rules=@($config.routing.rules)
        if($config.routing.script -or $rules.Count -lt 4){return $answer}
        $native=Get-XrayNativeTunPrefix $config $TrustedRoot
        $offset=if($native){5}else{0}
        $processRule=$rules[$offset]; $first=$rules[$offset+1]
        $second=$rules[$offset+2]; $stunRule=$rules[$offset+3]
        if($native){
            $stunOffset=$offset+2
            $appRule=$rules[$stunOffset]
            if($appRule.outboundTag -eq 'direct' -and @($appRule.process).Count -and $AllowedDirectProcesses.Count -and -not @($appRule.process|Where-Object {$_ -cnotin $AllowedDirectProcesses}).Count -and (Test-ProxyRuleUnconditional $appRule @('type','process','outboundTag'))){$stunOffset++}
            $stunRule=$rules[$stunOffset];$second=$rules[$stunOffset+1]
        }
        $missing=@(Get-ProtectedProxyDomains | Where-Object { @($first.domain) -notcontains ('domain:'+$_) })
        $processPinned=$processRule.outboundTag -eq 'proxy' -and @($processRule.process) -ccontains 'Claude' -and @($processRule.process) -ccontains 'claude' -and (Test-ProxyRuleUnconditional $processRule @('type','process','outboundTag'))
        $stunPinned=$stunRule.outboundTag -eq 'proxy' -and $stunRule.network -eq 'udp' -and @(([string]$stunRule.port).Split(',')) -contains '3478' -and @(([string]$stunRule.port).Split(',')) -contains '19302' -and (Test-ProxyRuleUnconditional $stunRule @('type','port','network','outboundTag'))
        $answer.pinned=$stunPinned -and $processPinned -and $first.outboundTag -eq 'proxy' -and $missing.Count -eq 0 -and (Test-ProxyRuleUnconditional $first @('type','domain','outboundTag'))
        $answer.dns=$answer.tun -and $second.outboundTag -eq 'proxy' -and [string]$second.port -eq '53' -and ([string]$second.network -in @('','tcp,udp','udp,tcp')) -and (Test-ProxyRuleUnconditional $second @('type','port','network','outboundTag')) -and @($tun[0].settings.dns | Where-Object {$_}).Count -gt 0
        if($native){$answer.dns=$answer.tun -and (Test-XrayNativeDns $config $second) -and @($tun[0].settings.dns|Where-Object {$_}).Count -gt 0}
        if($native){$answer.publicProxy=Test-XrayPublicProxyRules $config $TrustedRoot}
        if($native -and ($AllowedDirectProcesses.Count -or $AllowedDirectDomains.Count) -and (Test-XrayPublicProxyRules $config $TrustedRoot $AllowedDirectProcesses $AllowedDirectDomains)){
            $answer.directProcessExceptions=@($rules | Select-Object -Skip 5 | Where-Object {$_.outboundTag -eq 'direct'} | ForEach-Object {$_.process} | Where-Object {$_} | Sort-Object -Unique -CaseSensitive)
            $answer.directDomainExceptions=@($rules | Select-Object -Skip 5 | Where-Object {$_.outboundTag -eq 'direct'} | ForEach-Object {$_.domain} | Where-Object {$_} | Sort-Object -Unique -CaseSensitive)
            $answer.publicProxyWithExceptions=$answer.directProcessExceptions.Count -gt 0 -or $answer.directDomainExceptions.Count -gt 0
        }
    } elseif($kind -eq 'sing-box') {
        if($proxy[0].type -in @('direct','block','dns','selector','urltest','socks','http') -or -not $proxy[0].type -or $proxy[0].detour){return $answer}
        $tun=@($config.inbounds | Where-Object {$_.type -eq 'tun'})
        $mixed=@($config.inbounds | Where-Object {$_.type -in @('mixed','socks','http')})
        if($mixed.Count){$answer.port=[int]$mixed[0].listen_port}
        if($tun.Count -ne 1){return $answer}
        $answer.interface=[string]$tun[0].interface_name
        $answer.tun=$tun[0].auto_route -eq $true -and $tun[0].strict_route -eq $true -and -not @($tun[0].route_exclude_address | Where-Object {$_}).Count -and -not @($tun[0].route_address | Where-Object {$_}).Count
        $routing=@($config.route.rules)
        # Only sniff and DNS interception can precede the protected routing prefix.
        $prefix=@();$dnsIntercept=$false
        foreach($rule in $routing) {
            if($rule.action -eq 'sniff' -and (Test-ProxyRuleUnconditional $rule @('action','sniffer','timeout'))){continue}
            if($rule.action -eq 'hijack-dns' -and @($rule.protocol) -contains 'dns' -and (Test-ProxyRuleUnconditional $rule @('action','protocol'))){$dnsIntercept=$true;continue}
            $prefix+=$rule; if($prefix.Count -eq 2){break}
        }
        $processPinned=$prefix.Count -eq 2 -and $prefix[0].outbound -eq 'proxy' -and @($prefix[0].process_name) -ccontains 'Claude.exe' -and @($prefix[0].process_name) -ccontains 'claude.exe' -and ([string]$prefix[0].action -in @('','route')) -and (Test-ProxyRuleUnconditional $prefix[0] @('process_name','outbound','action'))
        foreach($rule in $prefix) {
            $missing=@(Get-ProtectedProxyDomains | Where-Object { @($rule.domain_suffix) -notcontains $_ })
            if($rule.outbound -eq 'proxy' -and ([string]$rule.action -in @('','route')) -and $missing.Count -eq 0 -and (Test-ProxyRuleUnconditional $rule @('domain','domain_suffix','outbound','action'))){$answer.pinned=$true;break}
            if(-not ($rule.outbound -eq 'proxy' -and @($rule.process_name) -contains 'claude.exe' -and (Test-ProxyRuleUnconditional $rule @('process_name','outbound','action')))){break}
        }
        $answer.pinned=$answer.pinned -and $processPinned
        # Protected domains must have the first DNS rule, resolved by a proxied resolver.
        $dnsRule=@($config.dns.rules | Select-Object -First 1)
        if($dnsRule.Count) {
            $missing=@(Get-ProtectedProxyDomains | Where-Object { @($dnsRule[0].domain_suffix) -notcontains $_ })
            $server=@($config.dns.servers | Where-Object {$_.tag -eq $dnsRule[0].server})
            $answer.dns=$dnsIntercept -and $answer.tun -and $missing.Count -eq 0 -and (Test-ProxyRuleUnconditional $dnsRule[0] @('domain','domain_suffix','server','action')) -and $server.Count -eq 1 -and $server[0].detour -eq 'proxy'
        }
    }
    return $answer
}

function Get-V2rayRuntimeConfigPath($process, [string]$root) {
    # Audit the exact config passed to the running core, not a stale generated file.
    $matches=[regex]::Matches([string]$process.CommandLine,'(?:^|\s)(?:-c|--config|-config)(?:\s+|=)(?:"([^"]+)"|([^\s"]+))')
    if($matches.Count -ne 1){throw 'Cannot identify one running core configuration'}
    $value=$matches[0].Groups[1].Value
    if(-not $value){$value=$matches[0].Groups[2].Value}
    if(-not [IO.Path]::IsPathRooted($value)) {
        # v2rayN 7.25.6 starts a core in Utils.GetBinConfigPath(), as verified in CoreManager.cs.
        # Accept only its two bare filenames and an actual, older v2rayN parent process.
        if($value -notin @('config.json','configPre.json') -or -not $process.ParentProcessId){throw 'Untrusted relative core configuration'}
        $parent=Get-CimInstance Win32_Process -Filter ('ProcessId='+$process.ParentProcessId) -ErrorAction Stop
        if(-not $parent -or $parent.Name -ine 'v2rayN.exe' -or ([datetime]$parent.CreationDate).ToUniversalTime() -gt ([datetime]$process.CreationDate).ToUniversalTime()){throw 'Untrusted core launcher'}
        $parentImage=[Switcher.ProcessMetadata]::Read([int]$parent.ProcessId)[0]
        if(-not [string]::Equals($parentImage,(Join-Path $root 'v2rayN.exe'),[StringComparison]::OrdinalIgnoreCase)){throw 'Core launcher outside selected v2rayN installation'}
        $value=Join-Path (Join-Path $root 'binConfigs') $value
    }
    $file=[IO.Path]::GetFullPath($value)
    $allowed=[IO.Path]::GetFullPath((Join-Path $root 'binConfigs')).TrimEnd('\')+'\'
    if(-not $file.StartsWith($allowed,[StringComparison]::OrdinalIgnoreCase) -or [IO.Path]::GetFileName($file) -notin @('config.json','configPre.json')){throw 'Unrecognized runtime configuration'}
    $info=Get-Item -LiteralPath $file -ErrorAction Stop
    if($info.LastWriteTimeUtc -gt ([datetime]$process.CreationDate).ToUniversalTime().AddSeconds(2)){throw 'Config changed after core startup; runtime not confirmed'}
    return $file
}

function Test-V2raySpeedTestProcess($process, [string]$root, $guiProcesses) {
    # Only ignore v2rayN's own short-lived, loopback-only test core. Any ambiguity
    # remains subject to the normal fail-closed runtime audit.
    try {
        if($process.Name -ine 'xray.exe' -or -not $process.ParentProcessId){return $false}
        $expectedGui=[IO.Path]::GetFullPath((Join-Path $root 'v2rayN.exe'))
        $parent=@($guiProcesses | Where-Object { $_.ProcessId -eq $process.ParentProcessId -and $_.Name -ieq 'v2rayN.exe' })
        if($parent.Count -ne 1 -or -not $parent[0].ExecutablePath -or -not [string]::Equals([IO.Path]::GetFullPath($parent[0].ExecutablePath),$expectedGui,[StringComparison]::OrdinalIgnoreCase)){return $false}
        if(([datetime]$parent[0].CreationDate).ToUniversalTime() -gt ([datetime]$process.CreationDate).ToUniversalTime()){return $false}
        if([string]$process.CommandLine -notmatch '^\s*(?:"[^"]+"|\S+)\s+run\s+-c\s+(?:"[^"]+"|[^\s"]+)\s*$'){return $false}
        $matches=[regex]::Matches([string]$process.CommandLine,'(?:^|\s)(?:-c|--config|-config)(?:\s+|=)(?:"([^"]+)"|([^\s"]+))')
        if($matches.Count -ne 1){return $false}
        $value=$matches[0].Groups[1].Value;if(-not $value){$value=$matches[0].Groups[2].Value}
        if([IO.Path]::GetFileName($value) -notmatch '^configTest\d+\.json$'){return $false}
        $configDir=[IO.Path]::GetFullPath((Join-Path $root 'binConfigs')).TrimEnd('\')
        $file=if([IO.Path]::IsPathRooted($value)){[IO.Path]::GetFullPath($value)}else{
            if($value -ne [IO.Path]::GetFileName($value)){return $false}
            [IO.Path]::GetFullPath((Join-Path $configDir $value))
        }
        if(-not [string]::Equals([IO.Path]::GetDirectoryName($file),$configDir,[StringComparison]::OrdinalIgnoreCase)){return $false}
        $info=Get-Item -LiteralPath $file -ErrorAction Stop
        if(($info.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $info.Length -gt 2097152 -or $info.LastWriteTimeUtc -gt ([datetime]$process.CreationDate).ToUniversalTime().AddSeconds(2)){return $false}
        $config=Get-Content -LiteralPath $file -Raw -ErrorAction Stop | ConvertFrom-Json -ErrorAction Stop
        $inbounds=@($config.inbounds)
        if(-not $inbounds.Count){return $false}
        foreach($inbound in $inbounds){
            if($inbound.protocol -notin @('mixed','socks','http') -or $inbound.listen -notin @('127.0.0.1','::1')){return $false}
        }
        return $true
    } catch {return $false}
}

function Test-ProxyTunRoutes([string]$interface, $adapters, $routes) {
    if(-not $interface){return $false}
    $adapter=@($adapters | Where-Object {$_.Name -eq $interface -and $_.Status -eq 'Up'})
    if($adapter.Count -ne 1){return $false}
    $index=$adapter[0].ifIndex
    $own=@($routes | Where-Object {$_.InterfaceIndex -eq $index})
    if(@($own | Where-Object {$_.DestinationPrefix -eq '0.0.0.0/1'}).Count -and @($own | Where-Object {$_.DestinationPrefix -eq '128.0.0.0/1'}).Count){return $true}
    $defaults=@($routes | Where-Object {$_.DestinationPrefix -eq '0.0.0.0/0'} | Sort-Object { [int]$_.RouteMetric+[int]$_.InterfaceMetric })
    if(-not $defaults.Count){return $false}
    $best=[int]$defaults[0].RouteMetric+[int]$defaults[0].InterfaceMetric
    $bestRoutes=@($defaults | Where-Object {([int]$_.RouteMetric+[int]$_.InterfaceMetric) -eq $best})
    return $bestRoutes.Count -eq 1 -and $bestRoutes[0].InterfaceIndex -eq $index
}

function Enable-ApplicationProxyState($state) {
    $required=Get-SwitcherProxySettings
    if($required.protectionMode -eq 'tun' -or $required.publicRoutingMode -eq 'global'){$state.scope='tun';$state.detail='当前设备要求TUN，普通代理不能启动Claude';return $state}
    # This capability requires the executable firewall. It never claims global TUN/DNS protection.
    if(-not(Get-Command Get-DirectGuardState -ErrorAction SilentlyContinue) -or -not(Get-Command Test-LocalProxyEndpoint -ErrorAction SilentlyContinue)){return $state}
    $firewall=Get-DirectGuardState
    if($firewall.valid -and (Test-LocalProxyEndpoint $state)){
        $state.scope='application';$state.healthy=$true
        $state.detail='已核验主程序防火墙和所属内核的本地代理；全机DNS、UDP和TUN不作通过结论'
    }
    return $state
}

function Get-SwitcherProxyState([string]$Preferred='auto') {
    $state=@{scope='tun';provider='none';label='未识别代理';core=$false;tun=$false;rules=$false;dns=$false;healthy=$false;detail='未发现受支持的代理内核';port=0;fingerprint=''}
    try {
        $settings=Get-SwitcherProxySettings
        if($Preferred -eq 'auto'){$Preferred=$settings.provider}
        $processes=@(Get-CimInstance Win32_Process -Filter "Name='verge-mihomo.exe' OR Name='v2rayN.exe' OR Name='xray.exe' OR Name='sing-box.exe' OR Name='FlClash.exe' OR Name='FlClashCore.exe'" -ErrorAction Stop)
        $processes=@($processes | ForEach-Object {
            $image=[string]$_.ExecutablePath; $command=[string]$_.CommandLine
            if(-not $image -or -not $command) {
                $limited=[Switcher.ProcessMetadata]::Read([int]$_.ProcessId)
                if(-not $image){$image=$limited[0]};if(-not $command){$command=$limited[1]}
            }
            [pscustomobject]@{Name=$_.Name;ProcessId=$_.ProcessId;ParentProcessId=$_.ParentProcessId;CreationDate=$_.CreationDate;ExecutablePath=$image;CommandLine=$command}
        })
        $flclash=@($processes|Where-Object {$_.Name -ieq 'FlClashCore.exe'})
        $flGui=@($processes|Where-Object {$_.Name -ieq 'FlClash.exe' -and $_.ExecutablePath})
        $clash=@($processes | Where-Object {$_.Name -ieq 'verge-mihomo.exe'})
        $root=$settings.v2rayNRoot
        $gui=@($processes | Where-Object {$_.Name -ieq 'v2rayN.exe' -and $_.ExecutablePath})
        if(-not $root -and $gui.Count -eq 1){$root=Split-Path -Parent $gui[0].ExecutablePath}
        $v2cores=@()
        if($root) {
            $coreRoot=[IO.Path]::GetFullPath((Join-Path $root 'bin')).TrimEnd('\')+'\'
            $v2cores=@($processes | Where-Object {$_.Name -in @('xray.exe','sing-box.exe') -and $_.ExecutablePath -and $_.ExecutablePath.StartsWith($coreRoot,[StringComparison]::OrdinalIgnoreCase)})
            $v2cores=@($v2cores | Where-Object {-not (Test-V2raySpeedTestProcess $_ $root $gui)})
        }
        $activeProviders=@()
        if($clash.Count){$activeProviders+='Clash'}
        if($v2cores.Count){$activeProviders+='v2rayN'}
        if($flclash.Count){$activeProviders+='FlClash'}
        if($activeProviders.Count -gt 1){
            $state.conflict='multiple-clients';$state.conflictingProviders=$activeProviders
            $state.detail='多个代理内核同时运行（'+($activeProviders -join '、')+'）；请停止多余客户端及后台服务，选择检查对象不能隔离它们的TUN'
            return $state
        }
        if($Preferred -eq 'auto') {
            $Preferred=if($flclash.Count){'flclash'}elseif($v2cores.Count){'v2rayN'}elseif($clash.Count){'clash'}else{'none'}
        }
        $state.provider=$Preferred
        if($settings.requiredVpsAddress -and $Preferred -ne 'v2rayN'){$state.detail='本设备仅允许已核验的v2rayN固定VPS启动Claude；请手动切回';return $state}
        if($settings.publicRoutingMode -eq 'global' -and $Preferred -ne 'v2rayN'){$state.detail='本设备要求公网全代理；当前仅核验v2rayN原生Xray的此项能力';return $state}
        if($Preferred -eq 'flclash') {
            $state.label='FlClash · 主程序代理保护';$state.core=$flclash.Count -eq 1
            if(-not $state.core -or $flGui.Count -ne 1){$state.detail='FlClash运行实例不明确，未接管会话';return $state}
            $guiRoot=(Split-Path $flGui[0].ExecutablePath).TrimEnd('\')+'\'
            $core=$flclash[0];$trusted=$core.ExecutablePath -and $core.ExecutablePath.StartsWith($guiRoot,[StringComparison]::OrdinalIgnoreCase)
            if(-not $trusted){
                $service=Get-CimInstance Win32_Service -Filter "Name='FlClashHelperService'" -ErrorAction SilentlyContinue
                $serviceImage=([regex]::Match([string]$service.PathName,'^"([^"]+)"|^(\S+)')).Groups
                $image=$serviceImage[1].Value;if(-not $image){$image=$serviceImage[2].Value}
                $trusted=$service -and $service.ProcessId -eq $core.ParentProcessId -and $image.StartsWith($guiRoot,[StringComparison]::OrdinalIgnoreCase)
            }
            if(-not $trusted){$state.detail='无法核验FlClash核心归属';return $state}
            $internet=Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings' -ErrorAction Stop
            $portMatch=[regex]::Match([string]$internet.ProxyServer,'(?:^|;)(?:http=)?(?:http://)?(?:127\.0\.0\.1|localhost):(\d+)(?:;|$)')
            if(-not $portMatch.Success -or $internet.ProxyEnable -ne 1){$state.detail='请在FlClash界面确认本地HTTP代理已开启；本工具不会替你修改';return $state}
            $state.port=[int]$portMatch.Groups[1].Value;$state.corePids=@([int]$core.ProcessId)
            $state.fingerprint='flclash:'+$core.ProcessId+':'+([datetime]$core.CreationDate).ToUniversalTime().Ticks
            $state=Enable-ApplicationProxyState $state
            if(-not $state.healthy -and $settings.protectionMode -ne 'tun'){$state.detail='FlClash连接保留；主程序防火墙或本地代理未通过核验'}
            return $state
        }
        if($Preferred -eq 'clash') {
            $state.label='Clash / Mihomo';$state.core=$clash.Count -eq 1;$state.corePids=@($clash|ForEach-Object{[int]$_.ProcessId})
            if(-not $state.core){$state.detail='Clash 内核未运行或存在多个实例';return $state}
            $audit=(& $settings.node "$BASE\mihomo-audit.js" 2>$null) | ConvertFrom-Json -ErrorAction Stop
            $adapters=@(Get-NetAdapter -ErrorAction Stop)
            $routes=@(Get-NetRoute -AddressFamily IPv4 -PolicyStore ActiveStore -ErrorAction Stop)
            $state.port=[int]$audit.port
            $state.fingerprint='clash:'+ $clash[0].ProcessId +':'+([datetime]$clash[0].CreationDate).ToUniversalTime().Ticks
            $state.tun=$audit.reachable -and $audit.tun -and (Test-ProxyTunRoutes ([string]$audit.device) $adapters $routes)
            if(@($adapters | Where-Object {$_.Status -eq 'Up' -and $_.Name -in @('singbox_tun','xray_tun') -and (Test-ProxyTunRoutes $_.Name $adapters $routes)}).Count){$state.tun=$false}
            $state.rules=$audit.reachable -and $audit.pinned -and $audit.mode -eq 'rule'
            $state.dns=$false # DNS is checked by an actual resolution in the core checks.
            $state.healthy=$state.core -and $state.tun -and $state.rules
            $state.detail=if($state.healthy){'Clash 运行中，已核验实时 TUN 与路由'}else{'Clash 实时 TUN 或受保护路由未通过'}
            return $state
        }
        if($Preferred -ne 'v2rayN'){return $state}
        $state.label='v2rayN';$state.core=$v2cores.Count -gt 0
        if(-not $state.core){$state.detail='v2rayN 内核未运行';return $state}
        $audits=@();$localCandidate=$null
        foreach($process in $v2cores) {
            $file=Get-V2rayRuntimeConfigPath $process $root
            $config=Get-Content -LiteralPath $file -Raw -ErrorAction Stop | ConvertFrom-Json -ErrorAction Stop
            $kind=if($process.Name -ieq 'xray.exe'){'xray'}else{'sing-box'}
            if(-not(Test-RequiredVpsOutbound $config $settings.requiredVpsAddress)){$state.detail='当前活动节点不是指定VPS；下载可继续，启动Claude前请手动切回VPS';return $state}
            $audit=Get-V2rayConfigAudit $config $kind $root @($settings.directProcessExceptions | Where-Object {$_}) @($settings.directDomainExceptions | Where-Object {$_})
            if($audit.port -gt 0){$localCandidate=@{port=$audit.port;process=$process;kind=$kind}}
            if($audit.interface){$audit.process=$process;$audits+=$audit}
        }
        if($audits.Count -ne 1){
            if($v2cores.Count -eq 1 -and $localCandidate){
                $state.port=$localCandidate.port;$state.corePids=@([int]$localCandidate.process.ProcessId)
                $state.fingerprint='v2rayN:'+$localCandidate.process.ProcessId+':'+([datetime]$localCandidate.process.CreationDate).ToUniversalTime().Ticks
                $state.label='v2rayN · 主程序代理保护';$state=Enable-ApplicationProxyState $state
                if($state.healthy -or $settings.protectionMode -eq 'tun'){return $state}
            }
            $state.detail='普通代理未配主程序防火墙，或存在未验证的多核心链；不会自动修改客户端';return $state
        }
        $audit=$audits[0]
        $adapters=@(Get-NetAdapter -ErrorAction Stop)
        $routes=@(Get-NetRoute -AddressFamily IPv4 -PolicyStore ActiveStore -ErrorAction Stop)
        $state.tun=$audit.tun -and (Test-ProxyTunRoutes $audit.interface $adapters $routes)
        # Detect a second active proxy tunnel instead of allowing a silent chained test.
        $otherTun=@($adapters | Where-Object {$_.Status -eq 'Up' -and $_.Name -ne $audit.interface -and ($_.InterfaceDescription -match 'Mihomo|sing.?box|Xray' -or $_.Name -in @('Mihomo','singbox_tun','xray_tun')) -and (Test-ProxyTunRoutes $_.Name $adapters $routes)})
        if($otherTun.Count){$state.detail='存在另一条代理隧道，请先退出当前 Claude 再手动切换代理';return $state}
        $state.publicProxy=$audit.publicProxy
        $state.publicProxyWithExceptions=$audit.publicProxyWithExceptions
        $state.directProcessExceptions=$audit.directProcessExceptions
        $state.directDomainExceptions=$audit.directDomainExceptions
        $state.rules=$audit.pinned -and ($settings.publicRoutingMode -ne 'global' -or $audit.publicProxy -or $audit.publicProxyWithExceptions);$state.dns=$audit.dns;$state.port=$audit.port;$state.corePids=@([int]$audit.process.ProcessId)
        $state.label='v2rayN / '+$audit.kind
        $state.fingerprint='v2rayN:'+$audit.process.ProcessId+':'+([datetime]$audit.process.CreationDate).ToUniversalTime().Ticks
        $state.healthy=$state.core -and $state.tun -and $state.rules -and $state.dns
        $state.detail=if(-not $state.tun){'TUN 或默认路由未接管'}elseif(-not $state.rules){'Claude/STUN 优先路由未配置'}elseif(-not $state.dns){'DNS 接管及远程解析路径未确认'}else{'TUN、Claude 路由与 DNS 配置核验通过；仍需出口和 STUN 实测'}
        if($settings.publicRoutingMode -eq 'global' -and -not($audit.publicProxy -or $audit.publicProxyWithExceptions)){$state.detail='本设备要求公网代理；存在未授权直连例外或缺少代理兜底'}
    } catch {$global:SwitcherLastAuditFailure=$_.Exception.Message; $state.detail='无法核验代理运行配置；未自动修改客户端设置'}
    return $state
}
