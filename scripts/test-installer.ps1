[CmdletBinding()]
param([Parameter(Mandatory)][string]$ArtifactDirectory)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'qa/setup-checks.ps1')
$artifacts = (Get-Item -LiteralPath $ArtifactDirectory).FullName
$portable = Join-Path $artifacts 'clipp-rs'
$hashes = Get-PayloadHashes $portable
Assert-Payload $portable $hashes

Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::OpenRead((Join-Path $artifacts 'clipp-rs-windows-x64.zip'))
try {
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($entry in $archive.Entries) {
        if (!$entry.Name) { continue }
        if (!$entry.FullName.StartsWith('clipp-rs/', [StringComparison]::Ordinal)) { throw "Unexpected ZIP entry: $($entry.FullName)" }
        $name = $entry.FullName.Substring('clipp-rs/'.Length)
        if (!$seen.Add($name) -or !$hashes.ContainsKey($name)) { throw "Unexpected ZIP entry: $name" }
        $stream = $entry.Open()
        try {
            if ((Get-FileHash -InputStream $stream).Hash -ne $hashes[$name]) { throw "ZIP hash mismatch: $name" }
        } finally { $stream.Dispose() }
    }
    if (!$seen.SetEquals($hashes.Keys)) { throw 'ZIP contents differ from the manifest.' }
} finally { $archive.Dispose() }

$version = & node (Join-Path $PSScriptRoot 'release.mjs') version
if ($LASTEXITCODE) { throw 'Could not read the workspace version.' }
$setup = Join-Path $artifacts "clipp-rs-$version-windows-x64-setup.exe"
# Verify the embedded manifests of the actual binaries, including NSIS.
$sdk = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots').KitsRoot10
$mt = Get-ChildItem "$sdk\bin\10.*\x64\mt.exe" | Sort-Object FullName -Descending | Select-Object -First 1
if (!$mt) { throw 'Windows SDK manifest tool not found.' }
$manifest = [IO.Path]::GetTempFileName()
try {
    foreach ($exe in $setup, "$portable\clipp-engine.exe", "$portable\clipp-dashboard.exe") {
        & $mt.FullName -nologo "-inputresource:$exe;#1" "-out:$manifest"
        if ($LASTEXITCODE) { throw "Cannot read embedded manifest in $exe" }
        $xml = [xml](Get-Content -Raw -LiteralPath $manifest)
        $level = $xml.assembly.trustInfo.security.requestedPrivileges.requestedExecutionLevel
        if ($level.level -cne 'asInvoker' -or $level.uiAccess -cne 'false') { throw "Unexpected execution level in $exe" }
    }
} finally { Remove-Item -LiteralPath $manifest }

$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$scratch = Join-Path $tempRoot ('clipp setup ' + [Guid]::NewGuid().ToString('N'))
$oldTemp, $oldTmp = $env:TEMP, $env:TMP
$null = New-Item -ItemType Directory -Path $scratch
try {
    $short = (New-Object -ComObject Scripting.FileSystemObject).GetFolder($scratch).ShortPath
    $env:TEMP = $env:TMP = $short
    Invoke-SetupCheck $setup '/S /VERIFYONLY'
    $child = New-Item -ItemType Directory -Path (Join-Path $scratch 'extraction')
    & icacls.exe $scratch /deny '*S-1-1-0:(RD)' | Out-Null
    if ($LASTEXITCODE) { throw 'Could not create the traverse-only fixture.' }
    try {
        $env:TEMP = $env:TMP = $child.FullName
        Invoke-SetupCheck $setup '/S /VERIFYONLY'
    } finally {
        & icacls.exe $scratch /remove:d '*S-1-1-0' | Out-Null
        if ($LASTEXITCODE) { throw 'Could not restore the fixture permissions.' }
    }
} finally {
    $env:TEMP, $env:TMP = $oldTemp, $oldTmp
    $dir = Get-Item -LiteralPath $scratch
    if ($dir.Parent.FullName -ne $tempRoot -or $dir.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Unexpected setup fixture path.' }
    Remove-Item -LiteralPath $dir.FullName -Recurse -Force
}
"Verified $($hashes.Count) files in the portable folder and ZIP, and the embedded installer payload."
