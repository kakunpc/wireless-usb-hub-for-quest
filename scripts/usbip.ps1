# Build only. Do not launch the installer or change driver state.
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
$asset = 'USBip-0.9.8.1-x64.exe'
$path = "vendor/$asset"
New-Item -ItemType Directory -Force vendor | Out-Null
if (!(Test-Path -LiteralPath $path)) {
    Invoke-WebRequest "https://github.com/vadimgrn/usbip-win2/releases/download/v.0.9.8.1/$asset" -OutFile $path
}
$signature = Get-AuthenticodeSignature -LiteralPath $path
if ((Get-FileHash -LiteralPath $path).Hash -ne '38cad6d4432b52d5bb9409d9ad03b72fdffc4ada4cd3a48fbeca1a2752a8518a' -or
    $signature.Status -ne 'Valid' -or
    $signature.SignerCertificate.Thumbprint -ne '9AC56B6C76141395D74FFF6652818376E80B9C95') {
    throw 'usbip-win2 x64 package validation failed'
}
python scripts/verify_package.py
if ($LASTEXITCODE) { throw 'Package inventory failed' }
foreach ($name in 'usbip2_filter','usbip2_ude') {
    $cat = Get-AuthenticodeSignature -LiteralPath "vendor/$name.cat"
    if ($cat.Status -ne 'Valid' -or $cat.SignerCertificate.Subject -notlike 'CN=Microsoft Windows Hardware Compatibility Publisher,*') {
        throw "Invalid driver catalog $name"
    }
}
