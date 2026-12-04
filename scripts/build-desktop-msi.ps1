[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$WixDir,
    [Parameter(Mandatory)][string]$Stage,
    [Parameter(Mandatory)][string]$Payload,
    [Parameter(Mandatory)][string[]]$Files,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$PackageVersion,
    [ValidatePattern('^qa-[a-z0-9]{6,32}$')][string]$QaNamespace
)
$ErrorActionPreference = 'Stop'
$WixDir = (Get-Item -LiteralPath $WixDir).FullName
$Stage = (Get-Item -LiteralPath $Stage).FullName
$Payload = (Get-Item -LiteralPath $Payload).FullName
$slug = if ($QaNamespace) { "clipp-rs-$QaNamespace" } else { 'clipp-rs' }
$expected = & node (Join-Path $PSScriptRoot 'release.mjs') package-version $Version
if ($LASTEXITCODE -or $PackageVersion -cne $expected) { throw 'MSI version differs from the release package version.' }
$parts = [version]$PackageVersion
$order = 'v{0:D5}.{1:D5}.{2:D5}.{3:D5}' -f $parts.Major, $parts.Minor, $parts.Build, $parts.Revision
# MSI compares 8/8/16 bits. Saturate overflowing fields and use the full order in the launch condition.
$msiVersion = if ($parts.Major -gt 255) { '255.255.65535' }
              elseif ($parts.Minor -gt 255) { "$($parts.Major).255.65535" }
              else { "$($parts.Major).$($parts.Minor).$($parts.Build)" }

# The namespace is shared across versions of one slug. Different QA runs must never discover each other.
function Get-Identity([string]$name) {
    $hasher = [Security.Cryptography.SHA256]::Create()
    try { $digest = $hasher.ComputeHash([Text.Encoding]::UTF8.GetBytes("ohne-b/clipp-rs/msi/$slug/$name")) }
    finally { $hasher.Dispose() }
    $digest[7] = ($digest[7] -band 15) -bor 128
    $digest[8] = ($digest[8] -band 63) -bor 128
    [Guid]::new([byte[]]$digest[0..15]).ToString('B').ToUpperInvariant()
}
$upgrade = Get-Identity 'upgrade'
$stamp = Get-Identity 'file/.clipp-rs-install.ini'
$primary = [Guid]::NewGuid().ToString('B').ToUpperInvariant()
$alternate = [Guid]::NewGuid().ToString('B').ToUpperInvariant()
$defines = @("-dSlug=$slug", "-dPrimaryCode=$primary", "-dAlternateCode=$alternate", "-dUpgradeCode=$upgrade",
             "-dStampCode=$stamp", "-dVersion=$Version", "-dVersionOrder=$order", "-dMsiVersion=$msiVersion", "-dPayload=$Payload", "-dStage=$Stage")
if ($QaNamespace) { $defines += "-dQaNamespace=$QaNamespace" }

$seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
$oldFiles = [Collections.Generic.List[string]]::new()
$rows = foreach ($entry in @($Files) + 'Uninstall.exe') {
    $name = $entry.Replace('/','\')
    if ($name -notmatch '^(?:media\\)?[a-z0-9][a-z0-9._-]*$' -or $name.EndsWith('.') -or !$seen.Add($name)) {
        throw "Invalid or duplicate MSI file: $entry"
    }
    $leaf = [IO.Path]::GetFileName($name)
    $dir = if ($name.Contains('\')) { 'MediaDir' } else { 'INSTALLFOLDER' }
    $source = if ($name -eq 'Uninstall.exe') { '$(var.Stage)' } else { '$(var.Payload)' }
    $index = $seen.Count
    $component = Get-Identity ('file/' + $name.ToLowerInvariant())
    $oldDir = if ($dir -eq 'MediaDir') { 'MovedMedia' } else { 'MovedRoot' }
    $oldFiles.Add(('<RemoveFile Id="Moved{0}" Name="{1}" Property="{2}" On="uninstall"/>' -f $index,$leaf,$oldDir))
    @"
    <Component Id="Item$index" Directory="$dir" Guid="$component" Win64="yes">
      <File Id="File$index" Name="$leaf" Source="$source\$name"/>
      <RegistryValue Root="HKCU" Key="`$(var.Arp)\Files" Name="$name" Type="integer" Value="1" KeyPath="yes"/>
    </Component>
"@
}
$include = Join-Path $Stage 'payload.wxi'
$moveInclude = Join-Path $Stage 'move-files.wxi'
$marker = Join-Path $Stage 'marker.ini'
$obj = Join-Path $Stage 'desktop.wixobj'
$msi = Join-Path $Stage 'desktop.msi'
$authoring = Join-Path (Split-Path -Parent $PSScriptRoot) 'packaging/windows/desktop.wxs'
try {
    $header = '<Include xmlns="http://schemas.microsoft.com/wix/2006/wi">'
    [IO.File]::WriteAllLines($include, [string[]](@($header) + $rows + '</Include>'))
    [IO.File]::WriteAllLines($moveInclude, [string[]](@($header) + $oldFiles.ToArray() + '</Include>'))
    [IO.File]::WriteAllText($marker, "[Install]`r`n", [Text.Encoding]::Unicode)
    & (Join-Path $WixDir 'candle.exe') -nologo -arch x64 "-I$Stage" @defines -out $obj $authoring | Out-Host
    if ($LASTEXITCODE) { throw 'Desktop MSI compilation failed.' }
    & (Join-Path $WixDir 'light.exe') -nologo -spdb -out $msi $obj | Out-Host
    if ($LASTEXITCODE -or !(Test-Path -LiteralPath $msi -PathType Leaf)) { throw 'Desktop MSI linking failed.' }
    $primary
} finally {
    [IO.File]::Delete($obj)
    [IO.File]::Delete($include)
    [IO.File]::Delete($moveInclude)
    [IO.File]::Delete($marker)
}
