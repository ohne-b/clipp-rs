[CmdletBinding()]
param(
    [switch]$Offline,
    [ValidatePattern('^qa-[a-z0-9]{6,32}$')][string]$QaNamespace,
    [string]$QaVersion,
    [string]$ArtifactDirectory = (Join-Path $PSScriptRoot '../dist')
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$artifacts = (Get-Item -LiteralPath $ArtifactDirectory).FullName
$payload = Join-Path $artifacts 'clipp-rs'
$windows = Join-Path $root 'packaging/windows'
$manifest = Join-Path $payload 'SHA256SUMS'
if (!(Test-Path -LiteralPath $manifest -PathType Leaf)) { throw 'Build the portable payload with scripts/package-windows.ps1 first.' }
if ($QaVersion -and !$QaNamespace) { throw 'Version overrides require an isolated QA namespace.' }
$metadata = & cargo metadata --manifest-path (Join-Path $root 'Cargo.toml') --no-deps --format-version 1 --offline --locked
if ($LASTEXITCODE) { throw 'Could not read the Cargo workspace version.' }
$version = (($metadata | ConvertFrom-Json).packages | Where-Object name -eq 'clipp-engine').version
if ($QaVersion) { $version = $QaVersion }
$numericVersion = & node (Join-Path $PSScriptRoot 'release.mjs') package-version $version
if ($LASTEXITCODE -or $numericVersion -notmatch '^\d+\.\d+\.\d+\.\d+$') { throw "Invalid setup version: $version" }

function Write-SetupConfig($Defines, $Path) {
    $lines = foreach ($key in $Defines.Keys) {
        $value = [string]$Defines[$key]
        if ($value -match '["$\r\n]') { throw "An installer build path contains an unsupported character: $key" }
        '!define ' + $key + ' "' + $value + '"'
    }
    [IO.File]::WriteAllLines($Path, [string[]]$lines, [Text.UTF8Encoding]::new($true))
}

$work = Join-Path $root 'target/installer'
$out = Join-Path $artifacts "clipp-rs-$version-windows-x64-setup.exe"
$slug = 'clipp-rs'
if ($QaNamespace) {
    $slug = "clipp-rs-$QaNamespace"
    $work = Join-Path $work $QaNamespace
    $qaName = if ($QaVersion) { "clipp-rs-$version-setup.exe" } else { 'clipp-rs-setup.exe' }
    $out = Join-Path $work $qaName
}
$stageName = [guid]::NewGuid().ToString('N')
$stage = Join-Path $work $stageName
[IO.Directory]::CreateDirectory($stage) | Out-Null
$locks = [Collections.Generic.List[IO.FileStream]]::new()
try {
    # Keep the verified bytes stable until WiX has built the cabinet.
    $locks.Add([IO.File]::OpenRead($manifest))
    $files = [Collections.Generic.List[string]]::new()
    foreach ($line in [IO.File]::ReadAllLines($manifest)) {
        if ($line -notmatch '^([a-fA-F0-9]{64})  ((?:media/)?[a-zA-Z0-9][a-zA-Z0-9._-]*)$') { throw "Invalid payload entry: $line" }
        $digest, $name = $Matches[1], $Matches[2].Replace('/','\')
        if ($files -contains $name -or $name -in @('SHA256SUMS','Uninstall.exe')) { throw "Duplicate or reserved install filename: $name" }
        $file = [IO.File]::OpenRead((Join-Path $payload $name))
        $locks.Add($file)
        if ((Get-FileHash -InputStream $file).Hash -ne $digest) { throw "The staged file has changed: $name" }
        $files.Add($name)
    }
    $files.Add('SHA256SUMS')
    foreach ($name in 'clipp-engine.exe','clipp-dashboard.exe','media\clipp-media.dll','media\ffmpeg.exe','media\ffprobe.exe','LICENSE','THIRD-PARTY-NOTICES.txt') {
        if ($files -notcontains $name) { throw "The installer payload is missing $name." }
    }

    . (Join-Path $PSScriptRoot 'setup-tools.ps1')
    $cache = Join-Path $root 'target/release-deps'
    $nsis = Join-Path $stage 'nsis'
    $wix = Join-Path $stage 'wix'
    Expand-SetupTool 'https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip' 'ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8' $nsis $cache -Offline:$Offline
    Expand-SetupTool 'https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip' '6ac824e1642d6f7277d0ed7ea09411a508f6116ba6fae0aa5f2c7daa2ff43d31' $wix $cache -Offline:$Offline
    $compiler = Join-Path $nsis 'nsis-3.13/makensis.exe'
    $built = Join-Path $stage 'clipp-rs-installer.exe'
    $helper = Join-Path $stage 'setup-helper.exe'
    $msi = Join-Path $stage 'desktop.msi'
    $config = Join-Path $stage 'config.nsh'
    $identity = Join-Path $stage 'setup-identity.h'
    [IO.File]::WriteAllLines($identity, @(
        ('#define SETUP_SLUG L"' + $slug + '"'),
        ('#define SETUP_VERSION L"' + $version + '"'),
        ('#define SETUP_QA ' + [int][bool]$QaNamespace)
    ))
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $windows 'build-helper.ps1') -Stage $stage | Out-Host
    if ($LASTEXITCODE) { throw 'Setup helper compilation failed.' }

    $defines = [ordered]@{
        SETUP_OUT=$built; VERSION=$version; PACKAGE_VERSION=$numericVersion
        BUILD_DIR=$stage; SETUP_HELPER=$helper; DESKTOP_MSI=$msi
        APP_ICON=(Join-Path $root 'assets/clipp.ico'); SIDEBAR=(Join-Path $windows 'art/sidebar.bmp')
        HEADER_IMAGE=(Join-Path $windows 'art/header.bmp')
    }
    if ($QaNamespace) { $defines.QA_NAMESPACE = $QaNamespace }
    Write-SetupConfig $defines $config
    $script = Join-Path $windows 'setup.nsi'
    & $compiler /V2 /DBUILD_UNINSTALLER "/DCONFIG=$config" $script | Out-Host
    if ($LASTEXITCODE) { throw 'Uninstaller compilation failed.' }
    $writer = Start-Process -FilePath (Join-Path $stage 'write-uninstaller.exe') -ArgumentList '/S' -Wait -WindowStyle Hidden -PassThru
    if ($writer.ExitCode -ne 0 -or !(Test-Path -LiteralPath (Join-Path $stage 'Uninstall.exe'))) { throw 'Could not build the uninstaller.' }
    $options = @{WixDir=$wix; Stage=$stage; Payload=$payload; Files=$files.ToArray(); Version=$version; PackageVersion=$numericVersion}
    if ($QaNamespace) { $options.QaNamespace = $QaNamespace }
    $code = & (Join-Path $PSScriptRoot 'build-desktop-msi.ps1') @options
    if ($code -notmatch '^\{[a-fA-F0-9-]{36}\}$' -or !(Test-Path -LiteralPath $msi)) { throw 'Invalid Windows Installer payload.' }
    $defines.MSI_PRODUCT_CODE = $code
    $defines.MSI_HASH = (Get-FileHash -LiteralPath $msi).Hash.ToLowerInvariant()
    Write-SetupConfig $defines $config
    & $compiler /V2 "/DCONFIG=$config" $script | Out-Host
    if ($LASTEXITCODE -or !(Test-Path -LiteralPath $built -PathType Leaf)) { throw 'Windows setup compilation failed.' }
    if ([IO.File]::Exists($out)) { [IO.File]::Replace($built, $out, [Management.Automation.Language.NullString]::Value) }
    else { [IO.File]::Move($built, $out) }
    Write-Output $out
} finally {
    foreach ($lock in $locks) { $lock.Dispose() }
    $scratch = Get-Item -LiteralPath $stage
    if ($scratch.Parent.FullName -ne [IO.Path]::GetFullPath($work) -or $scratch.Name -cne $stageName -or ($scratch.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Unexpected installer scratch path.'
    }
    Remove-Item -LiteralPath $scratch.FullName -Recurse -Force
}
