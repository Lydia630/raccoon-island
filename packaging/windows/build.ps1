# Requires stable Rust (MSVC), Windows SDK and WiX CLI 5.
param([string]$Wix = 'wix')
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '../..')
try {
    if (-not (rustc -vV | Select-String "^host: x86_64-pc-windows-msvc$")) { throw "Requires x64 MSVC host" }
    cargo build --locked --release --target-dir target
    if ($LASTEXITCODE) { throw 'Rust build failed' }
    $version = (Select-String '^version = "([^"]+)"' Cargo.toml).Matches[0].Groups[1].Value
    $binary = 'target/release/raccoon-island.exe'
    $msi = "target/Raccoon-Island-$version-x64.msi"
    & $Wix build packaging/windows/package.wxs -arch x64 -d "Version=$version" -d "Binary=$binary" -o $msi
    if ($LASTEXITCODE) { throw 'MSI build failed' }
    Get-FileHash $msi -Algorithm SHA256
} finally {
    Pop-Location
}
