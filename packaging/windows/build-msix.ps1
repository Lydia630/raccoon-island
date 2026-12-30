# Builds an unsigned package. For external signing, pass the exact subject of
# the signing certificate as -Publisher. No certificate store is modified.
[CmdletBinding()]
param(
    [ValidateNotNullOrEmpty()][string]$Publisher = 'CN=Raccoon Island',
    [ValidateNotNullOrEmpty()][string]$Layout,
    [switch]$NoBuild
)

$ErrorActionPreference = 'Stop'
if ($Layout) {
    $Layout = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Layout)
    if ((Test-Path -LiteralPath $Layout) -and
        ((-not (Test-Path -LiteralPath $Layout -PathType Container)) -or
         (Get-ChildItem -LiteralPath $Layout -Force | Select-Object -First 1))) {
        throw 'Layout must be a new or empty directory.'
    }
}
Push-Location (Join-Path $PSScriptRoot '../..')
try {
    $makeAppx = (Get-Command makeappx.exe -ErrorAction SilentlyContinue).Source
    if (-not $makeAppx) {
        $kits = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots').KitsRoot10
        $makeAppx = Get-ChildItem (Join-Path $kits 'bin\10.*\x64\makeappx.exe') |
            Sort-Object { [version]$_.Directory.Parent.Name } -Descending |
            Select-Object -First 1 -ExpandProperty FullName
    }
    if (-not $makeAppx) { throw 'Install the Windows 10/11 SDK with MakeAppx.exe.' }

    if (-not $NoBuild) {
        if (-not (rustc -vV | Select-String '^host: x86_64-pc-windows-msvc$')) {
            throw 'Requires an x64 MSVC host.'
        }
        cargo build --locked --release --target-dir target
        if ($LASTEXITCODE) { throw 'Rust build failed.' }
    }

    $version = (Select-String '^version = "(\d+\.\d+\.\d+)"' Cargo.toml).Matches[0].Groups[1].Value
    $output = "target/Raccoon-Island-$version-x64-unsigned.msix"
    $work = New-Item -ItemType Directory -Force 'target/msix'
    [xml]$manifest = Get-Content -LiteralPath "$PSScriptRoot/AppxManifest.xml" -Raw -Encoding UTF8
    $manifest.Package.Identity.Publisher = $Publisher
    $manifest.Package.Identity.Version = "$version.0"
    $manifest.Save((Join-Path $work.FullName 'AppxManifest.xml'))

    # Use an explicit file list so previous build outputs or credentials
    # next to the executable cannot accidentally enter the package.
    $mapping = Join-Path $work.FullName 'files.txt'
    $files = [ordered]@{
        'target\msix\AppxManifest.xml' = 'AppxManifest.xml'
        'target\release\raccoon-island.exe' = 'raccoon-island.exe'
        'assets\icon.png' = 'Assets\icon.png'
        'THIRD-PARTY-NOTICES' = 'THIRD-PARTY-NOTICES'
    }
    @(
        '[Files]'
        foreach ($item in $files.GetEnumerator()) {
            '"{0}" "{1}"' -f $item.Key, $item.Value
        }
    ) | Set-Content -LiteralPath $mapping -Encoding Ascii

    & $makeAppx pack /o /f $mapping /p $output
    if ($LASTEXITCODE) { throw 'MSIX packaging failed.' }
    if ($Layout) {
        # Registration is an explicit developer action. Never overwrite
        # files in a previously registered layout.
        [void][IO.Directory]::CreateDirectory((Join-Path $Layout 'Assets'))
        foreach ($item in $files.GetEnumerator()) {
            [IO.File]::Copy((Resolve-Path -LiteralPath $item.Key).Path, (Join-Path $Layout $item.Value), $false)
        }
        Write-Host "Developer layout (not registered): $Layout"
    }
    Get-FileHash -LiteralPath $output -Algorithm SHA256
} finally {
    Pop-Location
}
