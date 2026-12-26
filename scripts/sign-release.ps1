[CmdletBinding(DefaultParameterSetName='Hosted')]
param(
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory, ParameterSetName='Hosted')][string]$ProofFile,
    [Parameter(Mandatory, ParameterSetName='Local')][switch]$Local,
    [Parameter(Mandatory, ParameterSetName='Local')][string]$ArtifactDirectory,
    [Parameter(Mandatory, ParameterSetName='Local')][string]$OutputDirectory,
    [Parameter(Mandatory, ParameterSetName='Local')][ValidatePattern('^[a-f0-9]{40}$')][string]$Commit,
    [switch]$Offline
)
$ErrorActionPreference = 'Stop'
$release = Join-Path $PSScriptRoot 'release.mjs'
function Invoke-Release {
    & node $release @args
    if ($LASTEXITCODE) { throw "Release check failed: $($args[0])" }
}
function Sign-File([string]$Message, [string]$Signature, [string]$Comment) {
    & (Join-Path $PSScriptRoot 'local-signing-key.ps1') -Action Sign -Minisign $minisign -Message $Message -Signature $Signature -TrustedComment $Comment
}

$out = if ($Local) { $OutputDirectory } else { $ProofFile }
$out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($out)
if (Test-Path -LiteralPath $out) { throw 'Choose a new release destination.' }
$parent = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($out)).FullName
$scratchParent = if ($Local) { $parent } else { (Get-Item -LiteralPath ([IO.Path]::GetTempPath())).FullName.TrimEnd('\') }
$scratch = (New-Item -ItemType Directory -Path (Join-Path $scratchParent ('.clipp-sign-' + [guid]::NewGuid()))).FullName
$assets = [IO.Directory]::CreateDirectory((Join-Path $scratch 'assets')).FullName
try {
    Invoke-Release package-version $Version | Out-Null
    $name = "clipp-rs-$Version-windows-x64-setup.exe"
    if ($Local) {
        $hash = Invoke-Release verify-local-build $ArtifactDirectory $Version $Commit
    } else {
        $linux = (Invoke-Release linux-packages $Version) | ConvertFrom-Json
        $zip = Join-Path $scratch 'validation.zip'
        $candidate = (Invoke-Release download-validation $Version $zip) | ConvertFrom-Json
        $Commit = $candidate.commit
        $ArtifactDirectory = [IO.Directory]::CreateDirectory((Join-Path $scratch 'validated')).FullName
        Add-Type -AssemblyName System.IO.Compression,System.IO.Compression.FileSystem
        $stream = [IO.File]::OpenRead($zip)
        try {
            if ($stream.Length -ne $candidate.size -or (Get-FileHash -InputStream $stream).Hash -ne $candidate.archiveHash) {
                throw 'Downloaded archive differs from the immutable GitHub artifact.'
            }
            $stream.Position = 0
            $archive = [IO.Compression.ZipArchive]::new($stream)
            try {
                if ($archive.Entries.Count -ne (2 + $linux.Count)) { throw 'Unexpected validation archive contents.' }
                foreach ($file in (@('build.json', $name) + $linux.name)) {
                    $entry = $archive.GetEntry($file)
                    $limit = if ($file -eq 'build.json') { 16KB } else { 512MB }
                    if (!$entry -or !$entry.Length -or $entry.Length -gt $limit) { throw "Invalid validation archive entry: $file" }
                    [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $ArtifactDirectory $file))
                }
            } finally { $archive.Dispose() }
        } finally { $stream.Dispose() }
        $hash = Invoke-Release verify-build $ArtifactDirectory $Version $Commit
    }

    $minisign = & (Join-Path $PSScriptRoot 'get-minisign.ps1') -Offline:$Offline
    $setup = Join-Path $assets $name
    Copy-Item -LiteralPath (Join-Path $ArtifactDirectory $name) -Destination $setup
    $lock = [IO.File]::OpenRead($setup)
    try {
        if ((Get-FileHash -InputStream $lock).Hash -ne $hash) { throw 'Setup changed before signing.' }
        if (!$Local) { Invoke-Release local-gate $Version $candidate.identity }
        $signature = Join-Path $scratch 'setup.minisig'
        Sign-File $setup $signature "desktop:$Version"
        Invoke-Release manifest $assets $Version $signature
        if (!$Local) {
            $record = Get-Content -Raw -LiteralPath (Join-Path $ArtifactDirectory 'build.json') | ConvertFrom-Json
            foreach ($package in $linux) {
                $file = Join-Path $assets $package.name
                Copy-Item -LiteralPath (Join-Path $ArtifactDirectory $package.name) -Destination $file
                $packageLock = [IO.File]::OpenRead($file)
                try {
                    $expected = $record.linux.PSObject.Properties[$package.name].Value
                    if ((Get-FileHash -InputStream $packageLock).Hash -ne $expected) { throw 'Linux package changed before signing.' }
                    $detached = Join-Path $scratch ($package.platform + '.minisig')
                    Sign-File $file $detached ($package.platform + ':' + $Version)
                } finally { $packageLock.Dispose() }
            }
            Invoke-Release desktop-manifest $assets $Version $scratch
        }
        Invoke-Release checksums $assets $Version
        if (!$Local) {
            $comment = Invoke-Release validation-comment $candidate.identity $Commit $hash
            $receipt = Join-Path $scratch 'validation.minisig'
            Sign-File (Join-Path $assets 'latest-v2.json') $receipt $comment
            Invoke-Release make-proof $assets $receipt $out $Version $Commit $candidate.identity $hash $minisign
        } else {
            Invoke-Release verify-signed $assets $Version $hash $minisign
        }
    } finally { $lock.Dispose() }
    if ($Local) { [IO.Directory]::Move($assets, $out) }
    Write-Output $out
} finally {
    if ([IO.Path]::GetDirectoryName($scratch) -ne $scratchParent) { throw 'Unexpected release scratch directory.' }
    [IO.Directory]::Delete($scratch, $true)
}
