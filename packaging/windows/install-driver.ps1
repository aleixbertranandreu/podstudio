<#
.SYNOPSIS
    Installs PodStudioAAP.sys (KMDF Bluetooth L2CAP driver) with Test-Signing support.
    Must be run as Administrator (launched automatically via UAC from PodStudio Settings).
#>
param(
    [switch]$Uninstall
)

$ErrorActionPreference = "Stop"

$isAdmin = ([Security.Principal.WindowsPrincipal] [Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
    [Security.Principal.WindowsBuiltInRole]::Administrator
)
if (-not $isAdmin) {
    Write-Error "Please run install-driver.ps1 as Administrator."
    exit 1
}

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$rootDir = Split-Path -Parent $scriptDir
$driverDir = Join-Path $rootDir "driver"
$infPath = Join-Path $driverDir "PodStudioAAP.inf"
$cerPath = Join-Path $driverDir "PodStudioTest.cer"

if ($Uninstall) {
    Write-Host "[PodStudio Driver] Removing PodStudioAAP driver..."
    $infs = pnputil /enum-drivers | Select-String -Pattern "PodStudioAAP.inf" -Context 2, 0
    foreach ($m in $infs) {
        if ($m.Context.PreContext -match "(oem\d+\.inf)") {
            pnputil /delete-driver $Matches[1] /uninstall /force
        }
    }
    Write-Host "[PodStudio Driver] Removed."
    exit 0
}

if (-not (Test-Path $infPath)) {
    Write-Error "PodStudioAAP.inf not found at $infPath"
    exit 1
}

# 1. Check Test-Signing state
$bcd = (bcdedit /enum "{current}" | Out-String)
if ($bcd -notmatch "testsigning\s+Yes") {
    Write-Warning "Windows Test-Signing mode is currently OFF."
    Write-Host "Because PodStudio is free & open source without a commercial EV certificate,"
    Write-Host "Windows requires Test-Signing mode to load PodStudioAAP.sys."
    $ans = Read-Host "Enable Test-Signing now (bcdedit /set testsigning on)? [Y/n]"
    if ($ans -eq "" -or $ans -match "^[Yy]") {
        bcdedit /set testsigning on
        Write-Host "Test-Signing enabled. A Windows REBOOT is required before the driver activates."
    } else {
        Write-Warning "Continuing without enabling Test-Signing; driver will not start until enabled."
    }
}

# 2. Trust our test-signing certificate
if (Test-Path $cerPath) {
    Write-Host "[PodStudio Driver] Importing test certificate into Root & TrustedPublisher..."
    Import-Certificate -FilePath $cerPath -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
    Import-Certificate -FilePath $cerPath -CertStoreLocation Cert:\LocalMachine\TrustedPublisher | Out-Null
}

# 3. Install INF via pnputil
Write-Host "[PodStudio Driver] Installing $infPath..."
pnputil /add-driver $infPath /install

Write-Host ""
Write-Host "[PodStudio Driver] Done! Reconnect your AirPods (or reboot if you just enabled Test-Signing)."
Read-Host "Press Enter to close"
