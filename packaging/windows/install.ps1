# Installs PodStudio for this user, without administrator permissions. With -Uninstall it takes
# everything out again, and the optional parts first. The settings stay in %APPDATA%.
param([switch]$Uninstall)

$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$target = Join-Path $env:LOCALAPPDATA "PodStudio"
$shortcut = Join-Path ([Environment]::GetFolderPath("Programs")) "PodStudio.lnk"
$entry = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\PodStudio"

# Only the copy installed here: Windows doesn't replace a program that's running.
function Stop-Installed {
    $running = Get-Process podstudio, podstudio-desktop -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and $_.Path.StartsWith("$target\", "OrdinalIgnoreCase") }
    if ($running) {
        $running | Stop-Process -Force
        $running | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue
    }
}

function Get-UserPath {
    # As it's written, with its %variables%.
    (Get-Item "HKCU:\Environment").GetValue("Path", "", "DoNotExpandEnvironmentNames")
}

function Set-UserPath($value) {
    Set-ItemProperty "HKCU:\Environment" Path $value -Type ExpandString
    # This one tells the programs that are open.
    [Environment]::SetEnvironmentVariable("PodStudioPath", $null, "User")
}

if ($Uninstall) {
    $podstudio = Join-Path $target "podstudio.exe"
    $parts = @{
        "sound remove"  = Test-Path "HKLM:\SOFTWARE\PodStudio\Sound"
        "driver remove" = $null -ne (Get-ItemProperty "HKLM:\SOFTWARE\PodStudio" -ErrorAction SilentlyContinue).Driver
    }
    Stop-Installed
    foreach ($part in $parts.Keys | Where-Object { $parts[$_] }) {
        $done = Start-Process $podstudio "setup $part" -Verb RunAs -Wait -PassThru
        if ($done.ExitCode -ne 0) { throw "Couldn't remove an optional part ($part). Nothing else was removed." }
    }
    Remove-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" PodStudio -ErrorAction SilentlyContinue
    Remove-Item "HKCU:\Software\Classes\AppUserModelId\app.podstudio.desktop" -Recurse -ErrorAction SilentlyContinue
    Remove-Item $entry, $shortcut -Recurse -ErrorAction SilentlyContinue
    Set-UserPath ((Get-UserPath).Split(";").Where({ $_ -and $_ -ne $target }) -join ";")
    Remove-Item $target -Recurse -Force
    Write-Host "PodStudio is gone."
    return
}

foreach ($needed in "podstudio.exe", "podstudio-desktop.exe") {
    if (-not (Test-Path (Join-Path $here $needed))) { throw "$needed is missing. Extract the whole ZIP first." }
}

Stop-Installed
New-Item -ItemType Directory -Force $target | Out-Null
$files = "podstudio.exe", "podstudio-desktop.exe", "podstudio-sdp-poc.exe", "podstudio.png", "install.ps1", "README.md"
foreach ($file in $files) {
    $from = Join-Path $here $file
    if (Test-Path $from) { Copy-Item $from $target -Force }
}
foreach ($folder in "driver", "apo") {
    $from = Join-Path $here $folder
    $to = Join-Path $target $folder
    if (Test-Path $from) {
        # Copied over an old one, it would end up inside.
        if (Test-Path $to) { Remove-Item $to -Recurse -Force }
        Copy-Item $from $to -Recurse
    }
}
Get-ChildItem $target -Recurse -File | Unblock-File

$desktop = Join-Path $target "podstudio-desktop.exe"
$link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
$link.TargetPath = $desktop
$link.WorkingDirectory = $target
$link.Save()

# For the `podstudio` command.
$path = Get-UserPath
if ($path.Split(";") -notcontains $target) { Set-UserPath ((@($path.TrimEnd(";"), $target) | Where-Object { $_ }) -join ";") }

# In Windows' list of apps.
New-Item $entry -Force | Out-Null
Set-ItemProperty $entry DisplayName "PodStudio"
Set-ItemProperty $entry DisplayVersion (Get-Item $desktop).VersionInfo.ProductVersion
Set-ItemProperty $entry Publisher "PodStudio"
Set-ItemProperty $entry DisplayIcon $desktop
Set-ItemProperty $entry InstallLocation $target
Set-ItemProperty $entry UninstallString "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$target\install.ps1`" -Uninstall"
Set-ItemProperty $entry NoModify 1 -Type DWord
Set-ItemProperty $entry NoRepair 1 -Type DWord

Start-Process $desktop
Write-Host "PodStudio is installed. Its icon is next to the clock."
