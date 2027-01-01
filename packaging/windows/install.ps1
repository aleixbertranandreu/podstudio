<#
.SYNOPSIS
    1-click user installer for PodStudio on Windows 10/11 (x64).
    Installs the 2-process ultra-lightweight Rust app (`podstudio.exe` + `podstudio-desktop.exe`),
    adds `podstudio` to user PATH, creates a Start Menu shortcut, and optionally invokes UAC
    to install the KMDF AAP driver (`PodStudioAAP.sys`) and Spatial/EQ APO (`PodStudioAPO.dll`).
#>
param(
    [string]$InstallDir = "$env:LOCALAPPDATA\PodStudio",
    [switch]$WithDriver,
    [switch]$WithApo
)

$ErrorActionPreference = "Stop"
$srcDir = Split-Path -Parent $MyInvocation.MyCommand.Path

Write-Host "Installing PodStudio to $InstallDir..."
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

foreach ($item in @("podstudio.exe", "podstudio-desktop.exe", "podstudio-sdp-poc.exe")) {
    $src = Join-Path $srcDir $item
    if (Test-Path $src) {
        Copy-Item -Path $src -Destination (Join-Path $InstallDir $item) -Force
    }
}
foreach ($sub in @("scripts", "driver", "apo")) {
    $src = Join-Path $srcDir $sub
    if (Test-Path $src) {
        Copy-Item -Path $src -Destination (Join-Path $InstallDir $sub) -Recurse -Force
    }
}

# Add to user PATH so `podstudio anc`, `podstudio toggle`, etc. work in any terminal
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if (-not ($userPath -split ";" | Where-Object { $_ -eq $InstallDir })) {
    $nextPath = if ($userPath) { "$userPath;$InstallDir" } else { $InstallDir }
    [Environment]::SetEnvironmentVariable("Path", $nextPath, "User")
    Write-Host "Added $InstallDir to user PATH."
}

# Create Start Menu shortcut launching `podstudio.exe app`
$startMenu = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\PodStudio.lnk"
$wsh = New-Object -ComObject WScript.Shell
$sc = $wsh.CreateShortcut($startMenu)
$sc.TargetPath = Join-Path $InstallDir "podstudio.exe"
$sc.Arguments = "app"
$sc.WorkingDirectory = $InstallDir
$sc.IconLocation = "$(Join-Path $InstallDir 'podstudio-desktop.exe'),0"
$sc.Description = "PodStudio — AirPods and Beats for Windows"
$sc.Save()

if ($WithDriver) {
    Start-Process powershell.exe -Verb RunAs -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$InstallDir\scripts\install-driver.ps1`"" -Wait
}
if ($WithApo) {
    Start-Process powershell.exe -Verb RunAs -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$InstallDir\scripts\install-apo.ps1`"" -Wait
}

Write-Host ""
Write-Host "PodStudio installed! Launching..."
Start-Process (Join-Path $InstallDir "podstudio.exe") -ArgumentList "app"
