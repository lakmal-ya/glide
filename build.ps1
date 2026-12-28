# Tests, then builds target\release\glide.exe and dist\Glide-Setup.exe, the one file to hand out.
# Rust is installed for this user only and is not on PATH, so it is called by its full path.
$cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
& $cargo test
if ($LASTEXITCODE -ne 0) { exit 1 }
& $cargo build --release
if ($LASTEXITCODE -ne 0) { exit 1 }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot 'target' }
$dist = New-Item -ItemType Directory -Force (Join-Path $PSScriptRoot 'dist')
# It knows by its name that it is the setup.
Copy-Item (Join-Path $target 'release\glide.exe') (Join-Path $dist 'Glide-Setup.exe') -Force
Get-Item (Join-Path $dist 'Glide-Setup.exe') | Select-Object FullName, Length
