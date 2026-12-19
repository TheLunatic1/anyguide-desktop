# Installs the built installer, starts the program, and uninstalls it again.
# Meant for GitHub Actions: on your own PC it would remove your installed AnyGuide.

param([Parameter(Mandatory)][string]$Version)

$ErrorActionPreference = 'Stop'
if (-not $env:GITHUB_ACTIONS) { throw 'This script is only for GitHub Actions' }
$dist = Join-Path (Split-Path -Parent $PSScriptRoot) 'dist'
$msi = Join-Path $dist "AnyGuide-$Version-setup.msi"
$portable = Join-Path $dist "AnyGuide-$Version-portable.exe"
$program = Join-Path $env:LOCALAPPDATA 'Programs\AnyGuide\anyguide.exe'
$shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\AnyGuide.lnk'

function Invoke-Msi([string]$Action) {
    $run = Start-Process msiexec -ArgumentList "$Action `"$msi`" /qn /norestart" -Wait -PassThru
    if ($run.ExitCode -ne 0) { throw "msiexec $Action ended with $($run.ExitCode)" }
}
function Assert-Version([string]$Path) {
    $said = & $Path --version | Out-String
    if ($said.Trim() -ne "anyguide $Version") { throw "$Path says '$said', not version $Version" }
}

Assert-Version $portable
Invoke-Msi '/i'
Assert-Version $program
if (-not (Test-Path $shortcut)) { throw 'There is no Start menu shortcut' }
if ((Get-FileHash $program).Hash -ne (Get-FileHash $portable).Hash) { throw 'The two downloads hold different programs' }
Invoke-Msi '/x'
if ((Test-Path $program) -or (Test-Path $shortcut)) { throw 'Uninstalling left files behind' }
Write-Host "Version $Version installs, starts and uninstalls"
