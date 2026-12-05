param([switch]$Offline)
$ErrorActionPreference = 'Stop'
$version = '9.1'
$archiveHash = '6bc6f09cd4379ed914489728044c1e0115861a9d47f7a1c07d71b8bec02708d7'
$media = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../target/media'))
$expected = Import-PowerShellDataFile -LiteralPath (Join-Path $PSScriptRoot 'media-files.psd1')
. (Join-Path $PSScriptRoot 'media-sdk.ps1')
$sdk = Join-Path $media 'sdk'
function Test-MediaFiles {
    foreach ($name in $expected.Keys) {
        $path = Join-Path $media $name
        if (!(Test-Path -LiteralPath $path -PathType Leaf)) { return $false }
        if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $expected[$name]) { return $false }
    }
    return Test-MediaSdk $sdk
}
if (Test-MediaFiles) {
    & (Join-Path $PSScriptRoot 'build-media-bridge.ps1')
    Write-Output "FFmpeg $version media tools verified."
    return
}
if ($Offline) { throw "Cached FFmpeg 9.1 files or SDK are missing or have changed. Run scripts/fetch-media.ps1 once online." }
$archive = Join-Path ([IO.Path]::GetTempPath()) ("clipp-ffmpeg-" + [guid]::NewGuid() + ".7z")
$prefix = "ffmpeg-$version-full_build-shared"
try {
    $url = "https://github.com/GyanD/codexffmpeg/releases/download/$version/$prefix.7z"
    & curl.exe --fail --location --silent --show-error --retry 2 --output $archive $url
    if ($LASTEXITCODE -ne 0) { throw 'FFmpeg download failed' }
    if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $archiveHash) { throw 'FFmpeg archive checksum mismatch' }
    New-Item -ItemType Directory -Force -Path $media | Out-Null
    $members = @($expected.Keys | Where-Object {$_ -ne 'LICENSE'} | ForEach-Object {"$prefix/bin/$_"})
    & tar.exe -xf $archive -C $media --strip-components 2 @members
    if ($LASTEXITCODE -ne 0) { throw 'Media tool extraction failed' }
    $staging = Join-Path $media ('sdk-new-' + [guid]::NewGuid().ToString('N'))
    $backup = Join-Path $media ('sdk-old-' + [guid]::NewGuid().ToString('N'))
    [IO.Directory]::CreateDirectory($staging) | Out-Null
    try {
        & tar.exe -xf $archive -C $staging --strip-components 1 "$prefix/include" "$prefix/lib"
        if ($LASTEXITCODE -or !(Test-MediaSdk $staging)) { throw 'The extracted FFmpeg SDK failed verification.' }
        if ([IO.Directory]::Exists($sdk)) {
            $current = Get-Item -LiteralPath $sdk
            if ($current.Parent.FullName -ne $media -or ($current.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                throw 'Expected a local FFmpeg SDK cache directory.'
            }
            [IO.Directory]::Move($sdk, $backup)
        }
        try { [IO.Directory]::Move($staging, $sdk) }
        catch {
            if ([IO.Directory]::Exists($backup)) { [IO.Directory]::Move($backup, $sdk) }
            throw
        }
    } finally {
        foreach ($scratch in $staging,$backup) {
            if (![IO.Directory]::Exists($scratch)) { continue }
            $dir = Get-Item -LiteralPath $scratch
            if ($dir.Parent.FullName -ne $media -or ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Unexpected SDK scratch path.' }
            # Keep the old copy if Windows could not restore it after a failed move.
            if ($scratch -ne $backup -or [IO.Directory]::Exists($sdk)) { Remove-Item -LiteralPath $dir.FullName -Recurse -Force }
        }
    }
    & tar.exe -xf $archive -C $media --strip-components 1 "$prefix/LICENSE"
    if ($LASTEXITCODE -ne 0 -or !(Test-MediaFiles)) { throw 'Extracted media tool verification failed' }
    & (Join-Path $PSScriptRoot 'build-media-bridge.ps1')
    Write-Output "FFmpeg $version media tools verified."
} finally {
    if (Test-Path -LiteralPath $archive) { Remove-Item -LiteralPath $archive }
}
