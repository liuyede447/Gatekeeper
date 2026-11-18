$ErrorActionPreference='Stop'
$base=Join-Path $env:USERPROFILE '.gatekeeper'
. (Join-Path $base 'direct-guard.ps1')
try{
    $result=Enable-DirectGuard
    $result|ConvertTo-Json|Set-Content -LiteralPath (Join-Path $base 'direct-guard-result.json') -Encoding UTF8
}catch{
    @{valid=$false;detail=$_.Exception.Message}|ConvertTo-Json|Set-Content -LiteralPath (Join-Path $base 'direct-guard-result.json') -Encoding UTF8
    exit 1
}
