function Expand-SetupTool([string]$Uri, [string]$Hash, [string]$Directory, [string]$Cache, [switch]$Offline) {
    Add-Type -AssemblyName System.IO.Compression,System.IO.Compression.FileSystem
    [IO.Directory]::CreateDirectory($Cache) | Out-Null
    $archive = Join-Path $Cache ([IO.Path]::GetFileName($Uri))
    if (!(Test-Path -LiteralPath $archive -PathType Leaf) -or (Get-FileHash -LiteralPath $archive).Hash -ne $Hash) {
        if ($Offline) { throw "Missing or damaged build tool: $archive. Run the build once online." }
        $download = "$archive.$([guid]::NewGuid().ToString('N')).tmp"
        try {
            & curl.exe -fsSL --retry 2 -o $download $Uri
            if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $download).Hash -ne $Hash) { throw "Build tool download failed verification: $Uri" }
            if ([IO.File]::Exists($archive)) {
                [IO.File]::Replace($download, $archive, [Management.Automation.Language.NullString]::Value)
            } else {
                try { [IO.File]::Move($download, $archive) }
                catch [IO.IOException] { if (![IO.File]::Exists($archive)) { throw } }
            }
        } finally { if ([IO.File]::Exists($download)) { [IO.File]::Delete($download) } }
    }
    $stream = [IO.File]::OpenRead($archive)
    try {
        if ((Get-FileHash -InputStream $stream).Hash -ne $Hash) { throw "Build tool cache failed verification: $archive" }
        $stream.Position = 0
        $zip = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Read)
        try { [IO.Compression.ZipFileExtensions]::ExtractToDirectory($zip, $Directory) }
        finally { $zip.Dispose() }
    } finally { $stream.Dispose() }
}
