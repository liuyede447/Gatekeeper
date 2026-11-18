# Build a release and install it to ~\.gatekeeper\Gatekeeper.exe.
#   powershell -File tools\install.ps1           build, test, install the exe; copy engine scripts that are missing
#   powershell -File tools\install.ps1 -Engine   also overwrite existing engine scripts with the repository copies
# The build cache stays in the source folder's target\, never in the data folder.
# The line core (scheduled task GatekeeperLines, `Gatekeeper.exe --lines-daemon`) is stopped for the
# copy and started again afterwards; Google in the browsers pauses for a few seconds meanwhile.
param([switch]$Engine)
$ErrorActionPreference = 'Stop'
$src = Split-Path $PSScriptRoot -Parent
$dest = Join-Path $env:USERPROFILE '.gatekeeper'
$env:CARGO_TARGET_DIR = Join-Path $src 'target'
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
# Keep the user's home folder (and so the account name) out of panic paths baked into the exe.
$env:RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=~"
Push-Location $src
try {
    cargo test --release
    if ($LASTEXITCODE -ne 0) { throw '测试没有通过，未安装。' }
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw '编译失败。' }
} finally { Pop-Location }

$windows = @(Get-CimInstance Win32_Process -Filter "Name='Gatekeeper.exe'" | Where-Object { $_.CommandLine -notmatch '--lines-daemon' })
if ($windows.Count) { throw '请先关闭 Gatekeeper 窗口再安装。' }
New-Item -ItemType Directory -Force $dest | Out-Null

# Engine scripts: a fresh machine gets them all; an existing install keeps its own copies unless
# -Engine is given (the installed proxy-runtime.ps1 may carry local pins the repository copy lacks).
foreach ($f in Get-ChildItem (Join-Path $src 'engine') -File) {
    $target = Join-Path $dest $f.Name
    if ($Engine -or -not (Test-Path $target)) {
        Copy-Item $f.FullName $target -Force
        "引擎脚本：$($f.Name)"
    }
}

$ErrorActionPreference = 'Continue'
$null = cmd /c "schtasks /Query /TN GatekeeperLines >nul 2>&1"
$hadTask = $LASTEXITCODE -eq 0
$ErrorActionPreference = 'Stop'
if ($hadTask) {
    schtasks /End /TN GatekeeperLines | Out-Null
    $deadline = (Get-Date).AddSeconds(10)
    while ((Get-CimInstance Win32_Process -Filter "Name='Gatekeeper.exe'" | Where-Object { $_.CommandLine -match '--lines-daemon' }) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 300 }
}
Copy-Item (Join-Path $env:CARGO_TARGET_DIR 'release\Gatekeeper.exe') (Join-Path $dest 'Gatekeeper.exe') -Force
if ($hadTask) { schtasks /Run /TN GatekeeperLines | Out-Null; '线路内核已重新启动' }
'已安装到 ' + (Join-Path $dest 'Gatekeeper.exe')
