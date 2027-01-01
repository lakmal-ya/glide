# The gate: everything that has to be right before a new Glide may be installed.
#   .\tools\check.ps1            tests, pictures, release build, a short start in a folder of its own
#   .\tools\check.ps1 -Accept    the panels were changed on purpose: keep the new pictures as the good ones
param([switch]$Accept)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
$vars = 'GLIDE_HOME', 'GLIDE_SHOW', 'GLIDE_TAB', 'GLIDE_QUERY', 'GLIDE_WALL', 'GLIDE_HEAR', 'GLIDE_DEMO', 'GLIDE_STILL', 'PICTURES'
$tmp = Join-Path ([IO.Path]::GetTempPath()) "glide-check-$PID"
New-Item -ItemType Directory $tmp | Out-Null
$bad = @()

function Start-Cargo([string]$Name, [string]$Line) {
    $p = Start-Process $cargo $Line -WorkingDirectory $root -NoNewWindow -PassThru -RedirectStandardOutput "$tmp\$Name.txt" -RedirectStandardError "$tmp\$Name.err.txt"
    $null = $p.Handle # or the exit code would be lost
    $p
}
function Test-Part([string]$Name, $Process) {
    $Process.WaitForExit()
    if ($Process.ExitCode -eq 0) { Write-Host "ok      $Name"; return }
    $script:bad += $Name
    Write-Host "FAILED  $Name" -ForegroundColor Red
    Get-Content "$tmp\$Name.txt", "$tmp\$Name.err.txt" | Where-Object { $_ -match '^error|-->|panicked|FAILED|^\s{2,}\S' -and $_ -notmatch '^\s*(Compiling|Blocking|Finished|Running) ' } | Select-Object -First 40 | ForEach-Object { Write-Host "        $_" }
}

try {
    foreach ($v in $vars) { [Environment]::SetEnvironmentVariable($v, $null) }
    $build = Start-Cargo 'build' 'build --release'
    Test-Part 'tests' (Start-Cargo 'tests' 'test')
    if ($Accept) { $env:PICTURES = 'accept' }
    Test-Part 'pictures' (Start-Cargo 'pictures' 'test -- --ignored pictures')
    $env:PICTURES = $null
    Test-Part 'build' $build

    if ('build' -notin $bad) {
        $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
        $exe = Join-Path $target 'release\glide.exe'
        $env:GLIDE_SHOW = 'none'; $env:GLIDE_DEMO = '1'
        # Without a folder of its own a test must not start.
        $p = Start-Process $exe '--try' -PassThru; $null = $p.Handle
        if ($p.WaitForExit(4000) -and $p.ExitCode -eq 2) { Write-Host 'ok      a test without its own folder is refused' }
        else { $bad += 'refuse'; Write-Host 'FAILED  a test without its own folder was not refused' -ForegroundColor Red; if (!$p.HasExited) { Stop-Process -Id $p.Id -Force } }
        # With one it has to come up, and to be there still after a moment.
        $env:GLIDE_HOME = Join-Path $tmp 'home'
        New-Item -ItemType Directory $env:GLIDE_HOME | Out-Null
        Set-Content "$env:GLIDE_HOME\config.toml" "terminal_ready = false`nfind_files = false"
        $p = Start-Process $exe '--try' -PassThru; $null = $p.Handle
        $ended = $p.WaitForExit(5000)
        if ($ended -or (Test-Path "$env:GLIDE_HOME\crash.txt")) {
            $bad += 'start'
            Write-Host 'FAILED  it does not stay up' -ForegroundColor Red
            if (Test-Path "$env:GLIDE_HOME\crash.txt") { Get-Content "$env:GLIDE_HOME\crash.txt" -TotalCount 5 }
        }
        else { Write-Host 'ok      it starts and stays up' }
        if (!$p.HasExited) { Stop-Process -Id $p.Id -Force; $p.WaitForExit() }
    }
}
finally {
    foreach ($v in $vars) { [Environment]::SetEnvironmentVariable($v, $null) }
    Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
if ($bad) { Write-Host "Not ready: $($bad -join ', ')" -ForegroundColor Red; exit 1 }
Write-Host 'Everything passed.'
exit 0
