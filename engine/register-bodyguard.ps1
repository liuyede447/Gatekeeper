# Register only the per-user bodyguard; preserve all network settings.
$ErrorActionPreference = 'Stop'
$base = Join-Path $env:USERPROFILE '.gatekeeper'
$user = [Security.Principal.WindowsIdentity]::GetCurrent().Name
$action = New-ScheduledTaskAction -Execute "$env:WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe" -Argument "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$base\claude-bodyguard.ps1`""
$trigger = New-ScheduledTaskTrigger -AtLogOn -User $user
$principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
try {
    $task = New-ScheduledTask -Action $action -Trigger $trigger -Principal $principal -Settings $settings
    Register-ScheduledTask -TaskName 'ClaudeBodyguard' -InputObject $task -Force | Out-Null
    Start-ScheduledTask -TaskName 'ClaudeBodyguard'
    [IO.File]::WriteAllText((Join-Path $base 'bodyguard-registration-result.txt'), 'OK')
} catch {
    [IO.File]::WriteAllText((Join-Path $base 'bodyguard-registration-result.txt'), 'FAILED: ' + $_.Exception.Message)
    exit 1
}
