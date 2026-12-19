# Builds the release program and the installer into dist\:
#   AnyGuide-<version>-setup.msi     installs for the current user, no admin
#   AnyGuide-<version>-portable.exe  the same program, runs without installing
#
# Needs the WiX Toolset 5 command `wix`:
#   dotnet tool install --global wix --version 5.0.2
# Or pass -WixDll with the path to its wix.dll to run it through `dotnet`.

param(
    [string]$WixDll = '',
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $version) { throw 'No version found in Cargo.toml' }
Write-Host "AnyGuide $version"

if (-not $SkipBuild) {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
}
$exe = Join-Path $root 'target\release\anyguide.exe'
if (-not (Test-Path $exe)) { throw "Missing $exe" }

# Everything must be inside the program, as not every PC has this file.
$bytes = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe))
if ($bytes -match 'VCRUNTIME\d+(_1)?\.dll') { throw "The program needs $($Matches[0]). See .cargo\config.toml" }

$dist = Join-Path $root 'dist'
New-Item -ItemType Directory -Force $dist | Out-Null
$portable = Join-Path $dist "AnyGuide-$version-portable.exe"
$msi = Join-Path $dist "AnyGuide-$version-setup.msi"
Copy-Item $exe $portable -Force

$wixArgs = @('build', (Join-Path $PSScriptRoot 'AnyGuide.wxs'),
    '-arch', 'x64',
    '-d', "Version=$version",
    '-d', "ExePath=$exe",
    '-d', "IconPath=$(Join-Path $root 'assets\anyguide.ico')",
    '-o', $msi)
if ($WixDll) {
    dotnet $WixDll @wixArgs
} else {
    wix @wixArgs
}
if ($LASTEXITCODE -ne 0) { throw 'wix build failed' }

# WiX leaves a debug symbols file next to the installer; it is not shipped.
Remove-Item (Join-Path $dist "AnyGuide-$version-setup.wixpdb") -ErrorAction SilentlyContinue

Get-Item $portable, $msi | Format-Table Name, Length
