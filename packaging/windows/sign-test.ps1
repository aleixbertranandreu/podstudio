<#
.SYNOPSIS
    Generates a self-signed test certificate and signs PodStudio's Windows binaries,
    KMDF driver (PodStudioAAP.sys + .cat), and Core Audio APO (PodStudioAPO.dll).
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$BundleDir,
    [string]$CertSubject = "CN=PodStudio Community Test Signing"
)

$ErrorActionPreference = "Stop"

function Find-Tool($Name) {
    $cmd = Get-Command $Name -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $roots = @(
        "${env:ProgramFiles(x86)}\Windows Kits\10\bin",
        "${env:ProgramFiles}\Windows Kits\10\bin"
    )
    foreach ($root in $roots) {
        if (Test-Path $root) {
            $found = Get-ChildItem -Path $root -Recurse -Filter $Name -ErrorAction SilentlyContinue |
                Where-Object { $_.FullName -match '\\x64\\' } |
                Sort-Object FullName -Descending |
                Select-Object -First 1
            if ($found) { return $found.FullName }
        }
    }
    return $null
}

$signtool = Find-Tool "signtool.exe"
if (-not $signtool) {
    throw "signtool.exe not found. Install Windows SDK."
}

# Create or reuse test signing certificate in CurrentUser\My
$cert = Get-ChildItem Cert:\CurrentUser\My |
    Where-Object { $_.Subject -eq $CertSubject -and $_.HasPrivateKey } |
    Sort-Object NotAfter -Descending |
    Select-Object -First 1

if (-not $cert) {
    Write-Host "[sign] Creating self-signed test certificate ($CertSubject)..."
    $cert = New-SelfSignedCertificate `
        -Type CodeSigningCert `
        -Subject $CertSubject `
        -KeyUsage DigitalSignature `
        -FriendlyName "PodStudio Test Signing" `
        -CertStoreLocation "Cert:\CurrentUser\My" `
        -KeyExportPolicy Exportable `
        -NotAfter (Get-Date).AddYears(5)
}

$cerOut = Join-Path $BundleDir "driver\PodStudioTest.cer"
New-Item -ItemType Directory -Force -Path (Split-Path $cerOut) | Out-Null
Export-Certificate -Cert $cert -FilePath $cerOut -Force | Out-Null
Write-Host "[sign] Exported public certificate to $cerOut (Thumbprint: $($cert.Thumbprint))"

# Generate PodStudioAAP.cat if inf2cat.exe is available (WDK)
$driverDir = Join-Path $BundleDir "driver"
$inf2cat = Find-Tool "inf2cat.exe"
if ($inf2cat -and (Test-Path (Join-Path $driverDir "PodStudioAAP.inf"))) {
    Write-Host "[sign] Generating PodStudioAAP.cat via inf2cat..."
    & $inf2cat /driver:$driverDir /os:10_X64 /verbose | Out-Null
}

$targets = @(
    (Join-Path $BundleDir "podstudio.exe"),
    (Join-Path $BundleDir "podstudio-desktop.exe"),
    (Join-Path $BundleDir "podstudio-sdp-poc.exe"),
    (Join-Path $BundleDir "apo\PodStudioAPO.dll"),
    (Join-Path $BundleDir "driver\PodStudioAAP.sys"),
    (Join-Path $BundleDir "driver\PodStudioAAP.cat")
)

foreach ($file in $targets) {
    if (Test-Path $file) {
        Write-Host "[sign] Signing $file..."
        & $signtool sign /v /fd SHA256 /s My /sha1 $cert.Thumbprint $file
        if ($LASTEXITCODE -ne 0) {
            throw "signtool failed on $file (exit $LASTEXITCODE)"
        }
    }
}

Write-Host "[sign] All available Windows binaries, driver, and APO signed successfully."
