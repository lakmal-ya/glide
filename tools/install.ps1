# Installs what was built, but only through the gate, and keeps the version before.
#   .\tools\install.ps1          check everything, then install and start
#   .\tools\install.ps1 -Back    back to the version before
param([switch]$Back)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$dir = Join-Path $env:LOCALAPPDATA 'Programs\Glide'
$exe = Join-Path $dir 'glide.exe'
$good = Join-Path $dir 'glide.good.exe'
$crash = Join-Path $env:LOCALAPPDATA 'Glide\crash.txt'
function Get-Hash([string]$f) { if (Test-Path $f) { (Get-FileHash $f).Hash } }

# Open terminals run from the old file: it cannot be overwritten then, but renamed.
function Set-Glide([string]$From) {
    if (Test-Path $exe) {
        Start-Process $exe '--quit' -Wait
        Move-Item $exe (Join-Path $dir "glide.old$(Get-Random).exe")
    }
    Copy-Item $From $exe
}
# True if it is still there after ten seconds.
function Start-Glide {
    $since = Get-Date
    $p = Start-Process $exe -PassThru; $null = $p.Handle
    $ended = $p.WaitForExit(10000)
    !$ended -and !((Test-Path $crash) -and (Get-Item $crash).LastWriteTime -gt $since)
}

if ($Back) {
    if (!(Test-Path $good)) { Write-Host 'There is no version before this one.'; exit 1 }
    $new = $good
}
else {
    & (Join-Path $PSScriptRoot 'check.ps1')
    if ($LASTEXITCODE -ne 0) { Write-Host 'Nothing was installed.'; exit 1 }
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
    $new = Join-Path $target 'release\glide.exe'
}
# The real Glide has nothing to do with tests.
Get-ChildItem env:GLIDE_* | ForEach-Object { [Environment]::SetEnvironmentVariable($_.Name, $null) }
New-Item -ItemType Directory -Force $dir | Out-Null
# Those nobody uses any more; the others are locked and stay.
Get-ChildItem $dir -Filter 'glide.old*.exe' | ForEach-Object { try { Remove-Item $_.FullName -Force } catch { } }

$same = (Get-Hash $new) -eq (Get-Hash $exe)
if (!$Back -and !$same -and (Test-Path $exe)) { Copy-Item $exe $good -Force }
Set-Glide $new
if (Start-Glide) { Write-Host "Installed$(if ($Back) { ': the version before' }). It runs."; exit 0 }
Write-Host 'It did not stay up.' -ForegroundColor Red
if (!$Back -and !$same -and (Test-Path $good)) {
    Set-Glide $good
    if (Start-Glide) { Write-Host 'The version before is back and runs.' }
}
exit 1
