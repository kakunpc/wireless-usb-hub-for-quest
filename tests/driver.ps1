# No external process, registry access, files or driver APIs in these tests.
$ErrorActionPreference = 'Stop'
$env:QUSB_ACTION = 'mock'
$null = . "$PSScriptRoot/../relay/desktop/driver.ps1"
$valid = $true
$publisher = $signer
$hash = '38cad6d4432b52d5bb9409d9ad03b72fdffc4ada4cd3a48fbeca1a2752a8518a'
$version = '0.9.8.1'
$installed = $false
$leftover = $false
$script:launches = 0
function Get-AuthenticodeSignature($LiteralPath) {
    @{Status=$(if ($valid) {'Valid'} else {'HashMismatch'});SignerCertificate=@{Thumbprint=$publisher}}
}
function Get-FileHash($LiteralPath) {
    if ($LiteralPath -like '*usbip.exe') { return @{Hash='817da219fa153b4b37c3bc1aa8fcc63f33e046188c57cc3dd2c60a6ef0883c56'} }
    if ($LiteralPath -like '*libusbip.dll') { return @{Hash='f123ef5d288b817a890cbe39a3c2d212b3d8b1765c691c8703ccb76c7337986c'} }
    @{Hash=$hash}
}
function Test-Path($LiteralPath) {
    if ($LiteralPath -like '*CurrentControlSet*') { return $leftover -or $installed }
    return $installed -and $LiteralPath -like 'HKLM:\SOFTWARE\Microsoft*'
}
function Get-ItemProperty($LiteralPath) {
    @{DisplayVersion=$version;InstallLocation=(Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'USBip')}
}
function Get-ChildItem { @() }
function Get-Command { $null }
function Start-Process($FilePath,$Verb,$ArgumentList) {
    if ($Verb -ne 'RunAs' -or $ArgumentList -notcontains '/NORESTART') { throw 'unsafe flags' }
    $script:launches++
    @{ExitCode=$code}
}
function Check($actual,$expected) { if ($actual -ne $expected) { throw "$actual != $expected" } }
$mock = 'C:\mock\setup.exe'
Check (Get-DriverState) absent
$leftover = $true
Check (Invoke-Setup $mock) conflict
$leftover = $false
$installed = $true
Check (Get-DriverState) ready
Check (Invoke-Setup $mock) conflict
$version = '0.9.7'
Check (Get-DriverState) conflict
$installed = $false
$valid = $false
Check (Invoke-Setup $mock) invalid
$valid = $true
$publisher = 'unknown'
Check (Invoke-Setup $mock) invalid
$publisher = $signer
$original = $hash
$hash = 'corrupt'
Check (Invoke-Setup $mock) invalid
Check $script:launches 0
$hash = $original
foreach ($code in 2,5) { Check (Invoke-Setup $mock) cancelled }
foreach ($code in 0,3010) { Check (Invoke-Setup $mock) restart }
$code=4
Check (Invoke-Setup $mock) failed
Check $script:launches 5
