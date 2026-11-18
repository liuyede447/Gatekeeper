# Session ownership is recorded by the switcher; ordinary Claude launches are excluded.
function Test-ManagedClaudeImage($process,[string]$executable) {
    if (-not $process -or $process.ProcessName -ine 'claude') { return $false }
    $image = Get-ClaudeProcessImage $process
    if (-not $image) { return $false }
    if ($executable) { return $image -ieq $executable }
    # Compatibility for a manifest from before the launch path was recorded.
    $installed = if ($image -match $script:ClaudeStoreImagePattern) { @(Get-ClaudeDesktopImagePaths (Get-ClaudeExecutable)) }
    return Test-ClaudeDesktopImagePath $image $installed
}
function Get-ManagedClaudeProcesses($manifest, $known) {
    $owned = New-Object 'System.Collections.Generic.HashSet[int]'
    foreach ($record in @($manifest.roots) + @($known.Values)) {
        if (-not $record) { continue }
        $process = Get-Process -Id ([int]$record.id) -ErrorAction SilentlyContinue
        if ((Test-ManagedClaudeImage $process $manifest.executable) -and $process.StartTime.ToUniversalTime().ToString('o') -eq $record.startedUtc) { [void]$owned.Add($process.Id) }
    }
    if ($owned.Count -eq 0) { return @() }
    $tree = @(Get-CimInstance Win32_Process -ErrorAction Stop)
    do {
        $changed = $false
        foreach ($entry in $tree) {
            if ($owned.Contains([int]$entry.ParentProcessId) -and $owned.Add([int]$entry.ProcessId)) { $changed = $true }
        }
    } while ($changed)
    $result = @()
    foreach ($entry in $tree) {
        if ($entry.Name -ieq 'claude.exe' -and $owned.Contains([int]$entry.ProcessId)) {
            $process = Get-Process -Id $entry.ProcessId -ErrorAction SilentlyContinue
            if (Test-ManagedClaudeImage $process $manifest.executable) {
                $known[$process.Id] = [pscustomobject]@{id=$process.Id;startedUtc=$process.StartTime.ToUniversalTime().ToString('o')}
                $result += $process
            }
        }
    }
    return $result
}

function Stop-ManagedClaudeProcesses($processes,[string]$executable) {
    foreach ($process in @($processes)) {
        $current = Get-Process -Id $process.Id -ErrorAction SilentlyContinue
        if ((Test-ManagedClaudeImage $current $executable) -and $current.StartTime -eq $process.StartTime) { Stop-Process -Id $current.Id -Force -ErrorAction SilentlyContinue }
    }
}
