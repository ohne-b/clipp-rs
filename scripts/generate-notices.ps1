param([Parameter(Mandatory)][string]$Destination)

$ErrorActionPreference = 'Stop'
$root = (Get-Item (Join-Path $PSScriptRoot '..')).FullName
$dest = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Destination)
$target = 'x86_64-pc-windows-msvc'
$noticesDir = Join-Path $root 'assets/licenses'
$fallback = @{}
foreach ($group in (Get-Content -LiteralPath (Join-Path $noticesDir 'sources.json') -Raw | ConvertFrom-Json)) {
    foreach ($packageName in $group.packages) { $fallback[$packageName] = $group }
}

function Get-NoticeFiles([string]$Directory) {
    Get-ChildItem -LiteralPath $Directory -Recurse -File | Where-Object {
        $relative = $_.FullName.Substring($Directory.Length + 1)
        ($_.Name -match '^(licen[cs]e|notice|copyright|copying|unlicense|authors|attributions?)([._ -]|$)' -or
            $relative -match '(^|[\\/])(licen[cs]es|notices)[\\/]') -and
            $_.Extension -notin @('.rs', '.c', '.h', '.js', '.toml', '.json')
    }
}

function Add-TextFile($Lines, [System.IO.FileInfo]$File, [string]$Base) {
    $Lines.Add('')
    $Lines.Add("[$($File.FullName.Substring($Base.Length + 1).Replace('\', '/'))]")
    $Lines.Add([IO.File]::ReadAllText($File.FullName))
}

Push-Location $root
try {
    $tree = & cargo tree --locked --offline --workspace --target $target --edges normal,no-proc-macro --prefix none --format '{p}' --color never
    if ($LASTEXITCODE -ne 0) { throw 'Could not resolve locked Windows runtime dependencies' }
    $metadataJson = & cargo metadata --locked --offline --format-version 1 --filter-platform $target
    if ($LASTEXITCODE -ne 0) { throw 'Could not load locked Cargo package metadata' }
    $metadata = $metadataJson | ConvertFrom-Json
    $runtime = @{}
    foreach ($item in $tree) {
        if ($item -match '^(\S+) v(\S+)') { $runtime["$($Matches[1])-$($Matches[2])"] = $true }
    }
    $packages = @($metadata.packages | Where-Object {
        $_.source -and ($runtime.ContainsKey("$($_.name)-$($_.version)") -or $_.name -eq 'i-slint-compiler')
    } | Sort-Object name, version)
    if (!$packages) { throw 'The Windows dependency graph is empty' }

    $lines = [Collections.Generic.List[string]]::new()
    $lines.Add('clipp-rs portable build third-party notices')
    $lines.Add("Windows x64 native package ($target)")
    $lines.Add('The Rust package sections cover locked normal dependencies and Slint widget source included at build time.')
    $lines.Add('Each section includes the license expression and the license and notice files supplied by the dependency.')
    foreach ($package in $packages) {
        $key = "$($package.name)-$($package.version)"
        $base = Split-Path -Parent $package.manifest_path
        $files = @(Get-NoticeFiles $base)
        if ($package.license_file) {
            $files += Get-Item -LiteralPath (Join-Path $base $package.license_file)
        }
        $source = "https://crates.io/crates/$($package.name)/$($package.version)"
        if ($fallback.ContainsKey($key)) {
            $group = $fallback[$key]
            $base = Join-Path $noticesDir $group.directory
            $files = @(Get-NoticeFiles $base)
            $source = $group.source
        }
        if (@($files | Where-Object {
            $_.Name -match '^(licen[cs]e|copying|unlicense)([._ -]|$)' -or
                $_.FullName.Substring($base.Length + 1) -match '(^|[\\/])licen[cs]es[\\/]' -or
                $_.Name -eq $package.license_file
        }).Count -eq 0) { throw "License text is missing for $key" }
        $lines.Add('')
        $lines.Add("=== $($package.name) $($package.version) ===")
        if ($package.license) { $lines.Add("License expression $($package.license)") }
        if ($package.authors.Count) { $lines.Add("Package authors $($package.authors -join ', ')") }
        $lines.Add($source)
        foreach ($file in ($files | Sort-Object -Property FullName -Unique)) {
            Add-TextFile $lines $file $base
        }
        if ($package.name -eq 'libsqlite3-sys') {
            $sqlite = Join-Path (Split-Path -Parent $package.manifest_path) 'sqlite3/sqlite3.c'
            $lines.Add('')
            $lines.Add('[SQLite amalgamation, source and disclaimer from sqlite3/sqlite3.c]')
            $lines.Add((Get-Content -LiteralPath $sqlite -TotalCount 42) -join [Environment]::NewLine)
        }
    }

    $rust = & rustc --version
    if ($LASTEXITCODE -ne 0) { throw 'Could not identify the Rust standard library' }
    $sysroot = & rustc --print sysroot
    if ($LASTEXITCODE -ne 0) { throw 'Could not locate the Rust standard library notices' }
    $rustDocs = Join-Path $sysroot 'share/doc/rust'
    $lines.Add('')
    $lines.Add("=== Rust standard library ($rust) ===")
    Add-TextFile $lines (Get-Item -LiteralPath (Join-Path $rustDocs 'COPYRIGHT-library.html')) $rustDocs
    foreach ($file in (Get-ChildItem -LiteralPath (Join-Path $rustDocs 'licenses') -File | Sort-Object Name)) {
        Add-TextFile $lines $file $rustDocs
    }

    $assets = Join-Path $root 'assets'
    $lines.Add('')
    $lines.Add('=== clipp-rs artwork ===')
    Add-TextFile $lines (Get-Item -LiteralPath (Join-Path $assets 'logo-notice.txt')) $assets
    $font = Join-Path $assets 'fonts'
    $lines.Add('')
    $lines.Add('=== Manrope typeface ===')
    Add-TextFile $lines (Get-Item -LiteralPath (Join-Path $font 'OFL.txt')) $font
    $icons = Join-Path $root 'assets/icons'
    $lines.Add('')
    $lines.Add('=== Tabler Icons ===')
    Add-TextFile $lines (Get-Item -LiteralPath (Join-Path $icons 'LICENSE')) $icons

    $installer = Join-Path $root 'packaging/windows'
    $lines.Add('')
    $lines.Add('=== NSIS Windows installer and LZMA module ===')
    $lines.Add('NSIS source: https://sourceforge.net/p/nsis/code/HEAD/tree/')
    Add-TextFile $lines (Get-Item -LiteralPath (Join-Path $installer 'NSIS-COPYING.txt')) $installer

    $media = Join-Path $root 'target/media'
    $lines.Add('')
    $lines.Add('=== FFmpeg media tools and libraries ===')
    $lines.Add('See media/media-tools.md for the packaged Windows media tools, binary provenance, and source links.')
    Add-TextFile $lines (Get-Item -LiteralPath (Join-Path $media 'LICENSE')) $media

    New-Item -ItemType Directory -Force -Path $dest | Out-Null
    [IO.File]::WriteAllLines((Join-Path $dest 'THIRD-PARTY-NOTICES.txt'), $lines, [Text.UTF8Encoding]::new($false))
    Write-Output "Third-party notices generated for $($packages.Count) Rust packages."
} finally {
    Pop-Location
}
