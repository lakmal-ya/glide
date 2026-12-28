# Tests, then builds target\release\glide.exe. Rust is installed for this user only and is
# not on PATH, so it is called by its full path.
$cargo = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
& $cargo test
if ($LASTEXITCODE -ne 0) { exit 1 }
& $cargo build --release
if ($LASTEXITCODE -ne 0) { exit 1 }
Get-Item (Join-Path $PSScriptRoot 'target\release\glide.exe') | Select-Object FullName, Length
