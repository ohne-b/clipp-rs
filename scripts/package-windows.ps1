param([switch]$Offline)
$ErrorActionPreference = 'Stop'
$root = (Get-Item (Join-Path $PSScriptRoot '..')).FullName
Push-Location $root
try {
    function Get-CleanCommit {
        if (!(Test-Path -LiteralPath (Join-Path $root '.git'))) { return }
        $head = & git rev-parse --verify HEAD
        if ($LASTEXITCODE) { return }
        $changes = & git status --porcelain --untracked-files=normal
        if (!$LASTEXITCODE -and !$changes -and $head -match '^[a-f0-9]{40}$') { return $head }
    }
    $buildCommit = Get-CleanCommit
    $record = Join-Path $root 'dist/build.json'
    if ([IO.File]::Exists($record)) { [IO.File]::Delete($record) }
    $fetchArgs = @('-NoProfile','-ExecutionPolicy','Bypass','-File',(Join-Path $root 'scripts/fetch-media.ps1'))
    if ($Offline) { $fetchArgs += '-Offline' }
    & powershell.exe @fetchArgs
    if ($LASTEXITCODE) { throw 'Media build failed.' }
    $cargoArgs = @('build','--locked','--release','--workspace')
    if ($Offline) { $cargoArgs += '--offline' }
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw 'Cargo release build failed' }
    $metadata = & cargo metadata --format-version 1 --no-deps --locked --offline
    if ($LASTEXITCODE -ne 0) { throw 'Could not locate Cargo release artifacts' }
    $workspace = $metadata | ConvertFrom-Json
    $release = Join-Path $workspace.target_directory 'release'
    $dest = Join-Path $root 'dist/clipp-rs'
    $media = Join-Path $dest 'media'
    New-Item -ItemType Directory -Force $dest,$media | Out-Null
    $runtimeFiles = (Import-PowerShellDataFile -LiteralPath (Join-Path $root 'scripts/media-files.psd1')).Keys
    $expected = @('clipp-engine.exe','clipp-dashboard.exe','LICENSE','README.md','SHA256SUMS','THIRD-PARTY-NOTICES.txt',
        'media/clipp-media.dll','media/media-tools.md') + @($runtimeFiles | ForEach-Object { "media/$_" })
    foreach ($file in Get-ChildItem -LiteralPath $dest -Recurse -File -Force) {
        $relative = $file.FullName.Substring($dest.Length+1).Replace('\','/')
        if ($expected -notcontains $relative) { throw "Unexpected file in dist/clipp-rs: $relative. Move it out before packaging." }
    }
    foreach ($name in @('clipp-engine.exe','clipp-dashboard.exe')) {
        Copy-Item -LiteralPath (Join-Path $release $name) -Destination $dest -Force
    }
    $mediaSource = Join-Path $root 'target/media'
    foreach ($name in (@($runtimeFiles) + 'clipp-media.dll')) {
        Copy-Item -LiteralPath (Join-Path $mediaSource $name) -Destination $media -Force
    }
    Copy-Item -LiteralPath (Join-Path $root 'packaging/windows/README.md') -Destination (Join-Path $dest 'README.md') -Force
    Copy-Item -LiteralPath (Join-Path $root 'LICENSE.md') -Destination (Join-Path $dest 'LICENSE') -Force
    Copy-Item -LiteralPath (Join-Path $root 'docs/media-tools.md') -Destination $media -Force
    & (Join-Path $root 'scripts/generate-notices.ps1') -Destination $dest
    $manifest = @(Get-ChildItem -LiteralPath $dest -File -Recurse | Where-Object Name -ne 'SHA256SUMS' | Sort-Object FullName | ForEach-Object {
        (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant() + '  ' + $_.FullName.Substring($dest.Length+1).Replace('\','/')
    })
    [IO.File]::WriteAllLines((Join-Path $dest 'SHA256SUMS'),[string[]]$manifest)
    $archive = Join-Path $root 'dist/clipp-rs-windows-x64.zip'
    $pendingArchive = Join-Path (Split-Path -Parent $dest) ('portable-' + [guid]::NewGuid().ToString('N') + '.zip')
    try {
        & tar.exe -acf $pendingArchive -C (Split-Path -Parent $dest) 'clipp-rs'
        if ($LASTEXITCODE) { throw 'Portable archive creation failed' }
        if ([IO.File]::Exists($archive)) { [IO.File]::Replace($pendingArchive, $archive, [Management.Automation.Language.NullString]::Value) }
        else { [IO.File]::Move($pendingArchive, $archive) }
    } finally { if ([IO.File]::Exists($pendingArchive)) { [IO.File]::Delete($pendingArchive) } }
    Write-Output "Portable build ready in $dest and $archive"
    $setup = & (Join-Path $PSScriptRoot 'build-setup.ps1') -Offline:$Offline
    if ($buildCommit) {
        if ((Get-CleanCommit) -ne $buildCommit) { throw 'The checkout changed during the release build.' }
        $key = (& (Join-Path $dest 'clipp-engine.exe') --update-public-key | Out-String).Trim()
        if ($LASTEXITCODE) { throw 'Unable to read the compiled update public key.' }
        $expectedKey = & node (Join-Path $PSScriptRoot 'release.mjs') public-key
        if ($LASTEXITCODE -or !$key -or $key -cne $expectedKey) { throw 'The engine and release public keys differ.' }
        $provenance = [ordered]@{
            version=($workspace.packages | Where-Object name -eq 'clipp-engine').version
            commit=$buildCommit; setup=[IO.Path]::GetFileName($setup)
            setupSha256=(Get-FileHash -LiteralPath $setup).Hash.ToLowerInvariant()
            updatePublicKey=$key
        }
        [IO.File]::WriteAllText($record, ($provenance | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
    }
    Write-Output $setup
} finally { Pop-Location }
