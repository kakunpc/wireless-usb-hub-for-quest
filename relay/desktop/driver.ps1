# Embedded in the GUI. Inputs are fixed actions, never shell expressions from the LAN.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$signer = '9AC56B6C76141395D74FFF6652818376E80B9C95'
function Test-Publisher($file) {
    $signature = Get-AuthenticodeSignature -LiteralPath $file
    return $signature.Status -eq 'Valid' -and $signature.SignerCertificate.Thumbprint -eq $signer
}
function Get-DriverState {
    $key = 'Microsoft\Windows\CurrentVersion\Uninstall\{199505b0-b93d-4521-a8c7-897818e0205a}_is1'
    $entry = "HKLM:\SOFTWARE\$key"
    foreach ($root in 'HKCU:\SOFTWARE','HKLM:\SOFTWARE\WOW6432Node','HKCU:\SOFTWARE\WOW6432Node') {
        if (Test-Path -LiteralPath "$root\$key") { return 'conflict' }
    }
    $folder = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'USBip'
    if ((Join-Path $env:ProgramFiles 'USBip') -ne $folder) { return 'invalid' }
    $ude = Test-Path 'HKLM:\SYSTEM\CurrentControlSet\Services\usbip2_ude'
    $filter = Test-Path 'HKLM:\SYSTEM\CurrentControlSet\Services\usbip2_filter'
    if (!(Test-Path -LiteralPath $entry)) {
        if ($ude -or $filter -or (Test-Path -LiteralPath $folder) -or
            (Get-ChildItem 'HKLM:\SYSTEM\DriverDatabase\DriverPackages' | Where-Object PSChildName -Like 'usbip2_*') -or
            (Get-Command usbip.exe -ErrorAction SilentlyContinue)) { return 'conflict' }
        return 'absent'
    }
    $item = Get-ItemProperty -LiteralPath $entry
    if ($item.DisplayVersion -ne '0.9.8.1' -or !$ude -or !$filter -or
        $item.InstallLocation.TrimEnd('\') -ne $folder) { return 'conflict' }
    $exe = Join-Path $folder 'usbip.exe'
    $dll = Join-Path $folder 'libusbip.dll'
    if ((Get-FileHash -LiteralPath $exe).Hash -ne '817da219fa153b4b37c3bc1aa8fcc63f33e046188c57cc3dd2c60a6ef0883c56' -or
        (Get-FileHash -LiteralPath $dll).Hash -ne 'f123ef5d288b817a890cbe39a3c2d212b3d8b1765c691c8703ccb76c7337986c' -or
        !(Test-Publisher $exe)) { return 'invalid' }
    return 'ready'
}
function Invoke-Setup($file) {
    if ((Get-FileHash -LiteralPath $file).Hash -ne '38cad6d4432b52d5bb9409d9ad03b72fdffc4ada4cd3a48fbeca1a2752a8518a' -or
        !(Test-Publisher $file)) { return 'invalid' }
    if ((Get-DriverState) -ne 'absent') { return 'conflict' }
    $proc = Start-Process -FilePath $file -ArgumentList '/TYPE=compact','/NORESTART','/RESTARTEXITCODE=3010','/NOCLOSEAPPLICATIONS' -WorkingDirectory (Split-Path -LiteralPath $file) -Verb RunAs -Wait -PassThru
    switch ($proc.ExitCode) {
        0 { 'restart' }
        3010 { 'restart' }
        2 { 'cancelled' }
        5 { 'cancelled' }
        default { 'failed' }
    }
}
try {
    switch ($env:QUSB_ACTION) {
        'probe' { Get-DriverState }
        'install' { Invoke-Setup $env:QUSB_PACKAGE }
        default { 'failed' }
    }
} catch {
    if ($_.Exception.NativeErrorCode -eq 1223 -or $_.Exception.InnerException.NativeErrorCode -eq 1223) { 'cancelled' }
    else { 'failed' }
}
