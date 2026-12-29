$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
$packages = cargo metadata --locked --format-version 1 --manifest-path relay/Cargo.toml --features desktop --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
if ($LASTEXITCODE) { throw 'Cannot collect package licenses' }
$notices = @(
    Get-Content -Raw LICENSE
    Get-Content -Raw relay/desktop/USBIP-LICENSE.txt
    Get-Content -Raw app/src/main/assets/THIRD_PARTY.txt
    foreach ($p in $packages.packages) {
        if (!$p.source) { continue }
        $dir = Split-Path $p.manifest_path
        $license = Get-ChildItem -LiteralPath $dir -File | Where-Object Name -Match '^licen[cs]e(-mit)?(\.txt)?$' | Select-Object -First 1
        if (!$license) { throw "Missing license for $($p.name)" }
        "$($p.name) $($p.version) ($($p.license))"
        Get-Content -LiteralPath $license.FullName -Raw
    }
)
$notices -join "`r`n`r`n" | Set-Content -Encoding utf8NoBOM vendor/NOTICES.txt
