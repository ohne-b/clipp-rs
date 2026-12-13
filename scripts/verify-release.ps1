param(
    [Parameter(Mandatory)][string]$Directory,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][ValidatePattern('^[a-f0-9]{64}$')][string]$ExpectedSetupHash,
    [switch]$Offline
)
$ErrorActionPreference = 'Stop'
$release = Join-Path $PSScriptRoot 'release.mjs'
$minisign = & (Join-Path $PSScriptRoot 'get-minisign.ps1') -Offline:$Offline
& node $release verify-signed $Directory $Version $ExpectedSetupHash $minisign
if ($LASTEXITCODE) { throw 'Release assets or signatures failed verification.' }
Write-Output "Verified clipp-rs $Version using the installer signature in latest.json."
