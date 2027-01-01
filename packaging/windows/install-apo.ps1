<#
.SYNOPSIS
    Registers PodStudioAPO.dll (Spatial Audio KEMAR HRTF + 5-band EQ) and attaches it
    exclusively to Apple/Beats Bluetooth audio endpoints, backing up original FxProperties.
#>
param(
    [string]$EndpointId = "",
    [switch]$Uninstall
)

$ErrorActionPreference = "Stop"

$isAdmin = ([Security.Principal.WindowsPrincipal] [Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
    [Security.Principal.WindowsBuiltInRole]::Administrator
)
if (-not $isAdmin) {
    Write-Error "Please run install-apo.ps1 as Administrator."
    exit 1
}

$CLSID = "{8F4B9A21-7C3E-4D1F-A82E-51C0D94A2001}"
$PKEY_FX_SFX = "{d04e05a6-594b-4fb6-a80d-01af5eed7d1d},5"
$PKEY_FX_DISABLE = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5"

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$rootDir = Split-Path -Parent $scriptDir
$dllSrc = Join-Path $rootDir "apo\PodStudioAPO.dll"
$cerPath = Join-Path $rootDir "driver\PodStudioTest.cer"
$backupDir = Join-Path $env:ProgramData "PodStudio"
$backupFile = Join-Path $backupDir "apo-backup.json"
$renderRoot = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render"

function Find-TargetEndpoints {
    if ($EndpointId -and ($EndpointId -match "(\{[0-9a-fA-F\-]+\})$")) {
        $guid = $Matches[1]
        $path = Join-Path $renderRoot $guid
        if (Test-Path $path) { return @($path) }
    }
    $found = @()
    foreach ($ep in Get-ChildItem $renderRoot -ErrorAction SilentlyContinue) {
        $props = Join-Path $ep.PSPath "Properties"
        if (-not (Test-Path $props)) { continue }
        $vals = Get-ItemProperty $props -ErrorAction SilentlyContinue
        $text = ($vals.PSObject.Properties | ForEach-Object { "$($_.Value)" }) -join " "
        if ($text -match "VID&0001004C" -or $text -match "AirPods" -or $text -match "Beats") {
            $found += $ep.PSPath
        }
    }
    return $found
}

if ($Uninstall) {
    Write-Host "[PodStudio APO] Restoring original FxProperties..."
    if (Test-Path $backupFile) {
        $backup = Get-Content $backupFile -Raw | ConvertFrom-Json
        foreach ($prop in $backup.PSObject.Properties) {
            $fxPath = $prop.Name
            if (Test-Path $fxPath) {
                if ($null -eq $prop.Value -or $prop.Value -eq "") {
                    Remove-ItemProperty -Path $fxPath -Name $PKEY_FX_SFX -ErrorAction SilentlyContinue
                } else {
                    Set-ItemProperty -Path $fxPath -Name $PKEY_FX_SFX -Value $prop.Value
                }
            }
        }
        Remove-Item $backupFile -Force -ErrorAction SilentlyContinue
    } else {
        foreach ($ep in Find-TargetEndpoints) {
            $fxPath = Join-Path $ep "FxProperties"
            if (Test-Path $fxPath) {
                Remove-ItemProperty -Path $fxPath -Name $PKEY_FX_SFX -ErrorAction SilentlyContinue
            }
        }
    }
    if (Test-Path $dllSrc) {
        & regsvr32.exe /s /u $dllSrc
    }
    Restart-Service -Name Audiosrv -Force -ErrorAction SilentlyContinue
    Write-Host "[PodStudio APO] Uninstalled cleanly."
    exit 0
}

if (-not (Test-Path $dllSrc)) {
    Write-Error "PodStudioAPO.dll not found at $dllSrc"
    exit 1
}

if (Test-Path $cerPath) {
    Import-Certificate -FilePath $cerPath -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
    Import-Certificate -FilePath $cerPath -CertStoreLocation Cert:\LocalMachine\TrustedPublisher | Out-Null
}

# Register COM DLL
Write-Host "[PodStudio APO] Registering $dllSrc..."
& regsvr32.exe /s $dllSrc
if ($LASTEXITCODE -ne 0) {
    Write-Error "regsvr32 failed with code $LASTEXITCODE"
    exit 1
}

$targets = Find-TargetEndpoints
if ($targets.Count -eq 0) {
    Write-Warning "No connected/paired AirPods or Beats audio render endpoint found yet."
    Write-Host "PodStudioAPO.dll is registered; connect your headphones and run Install again to attach it."
    exit 0
}

New-Item -ItemType Directory -Force -Path $backupDir | Out-Null
$backup = @{}
if (Test-Path $backupFile) {
    $existing = Get-Content $backupFile -Raw | ConvertFrom-Json
    foreach ($p in $existing.PSObject.Properties) { $backup[$p.Name] = $p.Value }
}

foreach ($ep in $targets) {
    $fxPath = Join-Path $ep "FxProperties"
    if (-not (Test-Path $fxPath)) {
        New-Item -Path $fxPath -Force | Out-Null
    }
    $cur = (Get-ItemProperty -Path $fxPath -Name $PKEY_FX_SFX -ErrorAction SilentlyContinue).$PKEY_FX_SFX
    if (-not $backup.ContainsKey($fxPath) -and $cur -ne $CLSID) {
        $backup[$fxPath] = $cur
    }
    Set-ItemProperty -Path $fxPath -Name $PKEY_FX_SFX -Value $CLSID -Type String
    Set-ItemProperty -Path $fxPath -Name $PKEY_FX_DISABLE -Value 0 -Type DWord
    Write-Host "[PodStudio APO] Attached to $ep"
}

$backup | ConvertTo-Json | Set-Content -Path $backupFile -Encoding UTF8
Write-Host "[PodStudio APO] Restarting Windows Audio service..."
Restart-Service -Name Audiosrv -Force
Write-Host "[PodStudio APO] Spatial Audio & 5-Band EQ are now active!"
Read-Host "Press Enter to close"
