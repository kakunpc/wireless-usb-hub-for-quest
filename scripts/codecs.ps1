$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
New-Item -ItemType Directory -Force vendor | Out-Null
function Get-CodecSource($project, $name, $version, $sha) {
    $file = "$name-$version.tar.gz"
    $archive = "vendor/$file"
    if (!(Test-Path $archive)) {
        Invoke-WebRequest "https://github.com/$project/releases/download/v$version/$file" -OutFile $archive
    }
    if ((Get-FileHash $archive).Hash -ne $sha) { throw "SHA256 mismatch: $file" }
    tar -xzf $archive -C vendor "$name-$version/lib" "$name-$version/LICENSE"
    if ($LASTEXITCODE) { throw "Cannot extract $file" }
}
Get-CodecSource lz4/lz4 lz4 1.12.0 90da509d3f0e5d4c6457ab1046a32c986a8e0785ab899086df1cffbcc2220954
Get-CodecSource meta/zstd zstd 1.6.0 2ba599ae2a257976278e7e71e998433a387bfd18aa7b78678229fd5d84f5e9b8
