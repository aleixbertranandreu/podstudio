# Signs the package with a certificate made here. It proves nothing about who made it, but in
# test mode Windows takes the driver. Real signatures need a paid certificate and Microsoft.
#
# First -Parts, which signs the optional parts and returns their hashes. `podstudio.exe` is built
# with them in PODSTUDIO_PARTS, and only installs those. Then, without it, signs the programs.
param(
    [Parameter(Mandatory = $true)]
    [string]$BundleDir,
    [switch]$Parts,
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

function Sign($File) {
    & $signtool sign /fd SHA256 /s My /sha1 $cert.Thumbprint $File | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "signtool failed on $File ($LASTEXITCODE)" }
}

if (-not $Parts) {
    foreach ($file in "podstudio.exe", "podstudio-desktop.exe", "podstudio-sdp-poc.exe") {
        Sign (Join-Path $BundleDir $file)
    }
    return
}

$driverDir = (Resolve-Path (Join-Path $BundleDir "driver")).Path
Export-Certificate -Cert $cert -FilePath (Join-Path $driverDir "PodStudioTest.cer") -Force | Out-Null

# Without its catalog Windows doesn't install the driver, and the catalog keeps what the driver
# looks like: signed first.
$inf2cat = Find-Tool "inf2cat.exe"
if (-not $inf2cat) { throw "inf2cat.exe not found. It comes with the Windows Driver Kit." }
Sign (Join-Path $driverDir "PodStudioAAP.sys")
& $inf2cat /driver:$driverDir /os:10_X64 /verbose | Out-Host
if ($LASTEXITCODE -ne 0) { throw "inf2cat failed ($LASTEXITCODE)" }
Sign (Join-Path $driverDir "PodStudioAAP.cat")
Sign (Join-Path $BundleDir "apo\PodStudioAPO.dll")

(Get-ChildItem $driverDir, (Join-Path $BundleDir "apo") -File |
    ForEach-Object { "$($_.Name)=$((Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower())" }) -join ";"
