param([switch]$Offline)
$ErrorActionPreference = 'Stop'
$cache = Join-Path (Split-Path -Parent $PSScriptRoot) 'target/release-deps'
$zip = Join-Path $cache 'minisign-0.12-win64.zip'
$hash = '37b600344e20c19314b2e82813db2bfdcc408b77b876f7727889dbd46d539479'
[IO.Directory]::CreateDirectory($cache) | Out-Null
if (!(Test-Path -LiteralPath $zip -PathType Leaf)) {
    if ($Offline) { throw "Missing pinned Minisign archive: $zip" }
    $download = "$zip.$([guid]::NewGuid()).tmp"
    try {
        Invoke-WebRequest -UseBasicParsing -Uri 'https://github.com/jedisct1/minisign/releases/download/0.12/minisign-0.12-win64.zip' -OutFile $download
        if ((Get-FileHash -LiteralPath $download).Hash -ne $hash) { throw 'Minisign download checksum mismatch.' }
        Move-Item -LiteralPath $download -Destination $zip
    } finally { if (Test-Path -LiteralPath $download) { Remove-Item -LiteralPath $download } }
}
Add-Type -AssemblyName System.IO.Compression,System.IO.Compression.FileSystem
$stream = [IO.File]::OpenRead($zip)
try {
    if ((Get-FileHash -InputStream $stream).Hash -ne $hash) { throw 'Minisign cache checksum mismatch.' }
    $stream.Position = 0
    $archive = [IO.Compression.ZipArchive]::new($stream)
    try {
        $exe = Join-Path $cache 'minisign.exe'
        $entry = $archive.GetEntry('minisign-win64/x86_64/minisign.exe')
        $source = $entry.Open()
        try { $expected = (Get-FileHash -InputStream $source).Hash } finally { $source.Dispose() }
        if (!(Test-Path -LiteralPath $exe -PathType Leaf) -or (Get-FileHash -LiteralPath $exe).Hash -ne $expected) {
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $exe, $true)
        }
    } finally { $archive.Dispose() }
} finally { $stream.Dispose() }
$exe
