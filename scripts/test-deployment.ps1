[CmdletBinding()]
param([Parameter(Mandatory)][string]$ArtifactDirectory)
$ErrorActionPreference = 'Stop'
if (![Environment]::Is64BitProcess) { throw 'Run the deployment check in 64-bit PowerShell.' }
. (Join-Path $PSScriptRoot 'qa/setup-checks.ps1')
$artifacts = (Get-Item -LiteralPath $ArtifactDirectory).FullName
$hashes = Get-PayloadHashes (Join-Path $artifacts 'clipp-rs')
$version = & node (Join-Path $PSScriptRoot 'release.mjs') version
if ($LASTEXITCODE) { throw 'Could not read the workspace version.' }
$reportDir = Join-Path $PSScriptRoot '../target/installer-ci'
$report = Join-Path $reportDir 'report.json'
if (Test-Path -LiteralPath $report) { Remove-Item -LiteralPath $report }
$production = Join-Path $artifacts "clipp-rs-$version-windows-x64-setup.exe"
$digest = (Get-FileHash -LiteralPath $production).Hash.ToLowerInvariant()
& (Join-Path $PSScriptRoot 'test-installer.ps1') -ArtifactDirectory $artifacts

$base = [version]($version.Split('-')[0])
$newVersion = if ($base.Build -lt 65535) { "$($base.Major).$($base.Minor).$($base.Build + 1)" }
              elseif ($base.Minor -lt 65535) { "$($base.Major).$($base.Minor + 1).0" }
              else { "$($base.Major + 1).0.0" }
$token = 'qa-' + [Guid]::NewGuid().ToString('N')
$slug = "clipp-rs-$token"
$local = [Environment]::GetFolderPath('LocalApplicationData')
$programs = Join-Path $local 'Programs'
$initial = Join-Path $programs $slug
$moved = Join-Path $programs "$slug moved"
$data = Join-Path $local $slug
$shellDir = Join-Path $local "clipp-rs-installer-tests\$slug"
$realLinks = @('DesktopDirectory','Programs') | ForEach-Object { Join-Path ([Environment]::GetFolderPath($_)) "$slug.lnk" }
$desktop = Join-Path $shellDir "Desktop\$slug.lnk"
$start = Join-Path $shellDir "Programs\$slug.lnk"
$arp = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$slug"
$run = "HKCU:\Software\clipp-rs-installer-tests\$slug\Run"
$realRun = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$pending = "HKCU:\Software\$slug\Setup"
$buildRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../target/installer'))
$work = Join-Path $buildRoot $token
$other = Join-Path $programs "$slug protected"
$fixture = Join-Path $data 'media\fixture.mp4'
$settings = Join-Path $data 'settings.json'
$msi = New-Object -ComObject WindowsInstaller.Installer
$shell = New-Object -ComObject WScript.Shell
function Assert($Condition, [string]$Message) { if (!$Condition) { throw $Message } }
function Read-Value($Key, $Name) {
    $item = Get-Item -LiteralPath $Key -ErrorAction SilentlyContinue
    if ($item) { $item.GetValue($Name) }
}
function Assert-Data {
    Assert ((Get-FileHash -LiteralPath $fixture).Hash -eq $mediaHash -and (Get-FileHash -LiteralPath $settings).Hash -eq $settingsHash) 'Fixture data changed.'
}
function Assert-Installed($Path, $Version, $DesktopOn, $StartupOn) {
    $entry = Get-ItemProperty -LiteralPath $arp
    Assert ($entry.InstallLocation -eq $Path -and $entry.DisplayVersion -ceq $Version -and $entry.VersionOrder) 'Wrong installation or version.'
    Assert ($entry.Desktop -eq [int]$DesktopOn -and $entry.Startup -eq [int]$StartupOn) 'Wrong shell options.'
    Assert ($entry.UninstallString -eq ('"{0}\Uninstall.exe"' -f $Path) -and $entry.QuietUninstallString -eq ($entry.UninstallString + ' /S')) 'Wrong uninstall command.'
    Assert ($msi.ProductState($entry.ProductCode) -eq 5 -and $msi.ProductInfo($entry.ProductCode,'ProductName') -eq $slug) 'Missing private MSI registration.'
    $extras = 'Uninstall.exe','.clipp-rs-install.ini'
    Assert-Payload $Path $hashes $extras
    $registered = (Get-Item -LiteralPath "$arp\Files").GetValueNames()
    $names = @($hashes.Keys | ForEach-Object { $_.Replace('/','\') }) + $extras
    Assert (!(Compare-Object $names $registered)) 'Installed file receipts differ from the payload.'
    Assert ((Test-Path -LiteralPath $desktop) -eq $DesktopOn) 'Wrong desktop shortcut option.'
    foreach ($file in @($start) + @(if ($DesktopOn) { $desktop })) {
        Assert (Test-Path -LiteralPath $file) "Missing shortcut: $file"
        $link = $shell.CreateShortcut($file)
        Assert ($link.TargetPath -eq "$Path\clipp-dashboard.exe" -and $link.WorkingDirectory -eq $Path -and !$link.Arguments) 'Wrong shortcut target.'
    }
    $expectedRun = if ($StartupOn) { '"{0}\clipp-engine.exe" --background' -f $Path }
    Assert ((Read-Value $run $slug) -eq $expectedRun) 'Wrong fixture startup entry.'
    foreach ($file in $realLinks) { Assert (!(Test-Path -LiteralPath $file)) 'Setup used a real shell folder.' }
    Assert (!(Read-Value $realRun $slug)) 'Setup used the real startup key.'
    $entry.ProductCode
}
function Assert-Removed($Path,$Product) {
    foreach ($file in $Path,$arp,$start,$desktop) { Assert (!(Test-Path -LiteralPath $file)) "Uninstall left $file" }
    Assert ($msi.ProductState($Product) -ne 5 -and !(Read-Value $run $slug)) 'Uninstall left MSI or startup registration.'
}

foreach ($path in @($work,$initial,$moved,$other,$data,$shellDir,$arp,"HKCU:\Software\$slug","HKCU:\Software\clipp-rs-installer-tests\$slug") + $realLinks) {
    Assert (!(Test-Path -LiteralPath $path)) "Fixture already exists: $path"
}
Assert (!(Read-Value $realRun $slug)) 'Fixture startup entry already exists.'
$complete = $false
try {
    $build = @{ ArtifactDirectory=$artifacts; QaNamespace=$token; Offline=$true }
    $builder = Join-Path $PSScriptRoot 'build-setup.ps1'
    $setup = & $builder @build
    $upgrade = & $builder @build -QaVersion $newVersion
    foreach ($system in @($env:ProgramW6432, [Environment]::GetFolderPath('ProgramFilesX86')) | Select-Object -Unique) {
        Invoke-SetupCheck $setup "/S /D=$system" -ExitCode 740
    }
    Invoke-SetupCheck $setup '/S /UPDATE' -Reject
    $null = New-Item -ItemType Directory -Path (Split-Path -Parent $desktop) -Force
    [IO.File]::WriteAllText($desktop, 'foreign shortcut')
    Invoke-SetupCheck $setup '/S'
    Assert ([IO.File]::ReadAllText($desktop) -ceq 'foreign shortcut') 'Setup replaced an unrelated shortcut.'
    Remove-Item -LiteralPath $desktop
    $null = Assert-Installed $initial $version $false $false

    $null = New-Item -ItemType Directory -Path (Split-Path -Parent $fixture) -Force
    [IO.File]::WriteAllText($fixture, 'synthetic recording')
    [IO.File]::WriteAllText($settings, '{"installerQA":true}')
    $mediaHash = (Get-FileHash -LiteralPath $fixture).Hash
    $settingsHash = (Get-FileHash -LiteralPath $settings).Hash
    Copy-Item -LiteralPath $start -Destination $desktop
    $foreignHash = (Get-FileHash -LiteralPath $desktop).Hash
    Invoke-SetupCheck $setup '/S /DESKTOP=1' -Reject
    Assert ((Get-FileHash -LiteralPath $desktop).Hash -eq $foreignHash) 'Setup took ownership of a foreign shortcut.'
    Remove-Item -LiteralPath $desktop
    & icacls.exe (Split-Path -Parent $desktop) /grant '*S-1-5-32-545:(OI)(CI)M' | Out-Null
    if ($LASTEXITCODE) { throw 'Could not configure the private Desktop fixture.' }
    [IO.File]::WriteAllText($desktop, 'foreign shortcut')
    Invoke-SetupCheck $setup '/S /DESKTOP=1' -Reject
    Assert ([IO.File]::ReadAllText($desktop) -ceq 'foreign shortcut') 'Setup overwrote a shared Desktop collision.'
    Remove-Item -LiteralPath $desktop
    Invoke-SetupCheck $setup '/S /DESKTOP=1'
    $null = Assert-Installed $initial $version $true $false
    $link = $shell.CreateShortcut($desktop)
    $link.Description = 'Custom shortcut'; $link.Save()
    $customHash = (Get-FileHash -LiteralPath $desktop).Hash
    Invoke-SetupCheck $setup '/S /STARTUP=1'
    Invoke-SetupCheck $setup '/S /UPDATE'
    Assert ((Get-FileHash -LiteralPath $desktop).Hash -eq $customHash) 'Update replaced the customized shortcut.'
    Invoke-SetupCheck $setup "/S /UPDATE /D=$moved" -Reject

    $lock = [IO.File]::Open((Join-Path $data 'engine.lock'),'OpenOrCreate','ReadWrite','None')
    try { Invoke-SetupCheck $setup '/S /UPDATE' -Reject } finally { $lock.Dispose() }
    Invoke-SetupCheck $setup '/S /UPDATE'
    $original = Assert-Installed $initial $version $true $true
    $null = New-Item -ItemType Directory -Path $other
    $keep = Join-Path $other 'keep.mp4'
    Copy-Item -LiteralPath $fixture -Destination $keep
    foreach ($path in "$data\nested","$initial\nested",$other) { Invoke-SetupCheck $setup "/S /D=$path" -Reject }
    Assert (!(Test-Path -LiteralPath "$data\nested") -and !(Test-Path -LiteralPath "$initial\nested")) 'Setup created an invalid destination.'
    $locations = "$arp\Locations"
    $location = Read-Value $locations $original
    Assert ($location -eq $initial) 'Wrong MSI location receipt.'
    Set-ItemProperty -LiteralPath $locations -Name $original -Value $other
    try {
        Invoke-SetupCheck $setup '/S /UPDATE' -Reject
        Invoke-SetupCheck $setup '/S /UNINSTALL' -Reject
    } finally { Set-ItemProperty -LiteralPath $locations -Name $original -Value $location }
    foreach ($prefix in '/D=','_?=') {
        Invoke-SetupCheck $setup "/S /UNINSTALL /REMOVEDATA=1 $prefix$other /REMOVEDATA=0" -Reject
    }
    $uninstaller = Join-Path $work 'Uninstall.exe'
    Copy-Item -LiteralPath "$initial\Uninstall.exe" -Destination $uninstaller
    Invoke-SetupCheck $uninstaller "/S /REMOVEDATA=1 _?=$initial /REMOVEDATA=0" -Reject
    Invoke-SetupCheck $setup "/S /D=$moved"
    $previous = Assert-Installed $moved $version $true $true
    Assert (!(Test-Path -LiteralPath $initial) -and $shell.CreateShortcut($desktop).Description -ceq 'Custom shortcut') 'Move lost the shortcut or left the old folder.'
    Invoke-SetupCheck $upgrade '/S /UPDATE'
    $product = Assert-Installed $moved $newVersion $true $true
    Assert ($previous -ne $product -and $msi.ProductState($previous) -ne 5) 'Upgrade retained the previous MSI.'
    Invoke-SetupCheck $setup '/S /UPDATE' -Reject
    Assert-Data
    Invoke-SetupCheck $upgrade '/S /DESKTOP=0 /STARTUP=0'
    $product = Assert-Installed $moved $newVersion $false $false
    Copy-Item -LiteralPath "$moved\Uninstall.exe" -Destination $uninstaller -Force
    Invoke-SetupCheck $uninstaller "/S _?=$moved"
    Assert-Removed $moved $product
    Invoke-SetupCheck $upgrade '/S /UNINSTALL /REMOVEDATA=1' -Reject
    Assert-Data

    $receipt = "$product|00000000-0000000000000000|$moved\clipp-dashboard.exe|$moved|"
    $null = New-Item -Path $pending -Force
    Set-ItemProperty -LiteralPath $pending -Name DesktopReceipt -Value $receipt
    Invoke-SetupCheck $upgrade '/S /UNINSTALL /REMOVEDATA=1' -Reject
    Assert ((Read-Value $pending 'DesktopReceipt') -ceq $receipt) 'Unregistered erase consumed a shortcut receipt.'
    Invoke-SetupCheck $upgrade '/S /UNINSTALL'
    Assert (!(Read-Value $pending 'DesktopReceipt')) 'Uninstall left a pending shortcut receipt.'
    Assert-Data
    Invoke-SetupCheck $upgrade '/S /DESKTOP=1 /STARTUP=1'
    $product = Assert-Installed $initial $newVersion $true $true
    $lock = [IO.File]::Open($fixture,'Open','ReadWrite','None')
    try { Invoke-SetupCheck $upgrade '/S /UNINSTALL /REMOVEDATA=1' -Reject } finally { $lock.Dispose() }
    Assert-Removed $initial $product
    $intent = Read-Value $pending 'EraseIdentity'
    Assert ($intent -clike 'committed *') 'Missing committed erase receipt.'
    Set-ItemProperty -LiteralPath $pending -Name EraseIdentity -Value $intent.Replace('committed ','armed ')
    try {
        Invoke-SetupCheck $upgrade '/S /UNINSTALL' -Reject
        Assert-Data
    } finally { Set-ItemProperty -LiteralPath $pending -Name EraseIdentity -Value $intent }
    Invoke-SetupCheck $upgrade '/S /UNINSTALL'
    Assert (!(Test-Path -LiteralPath $data) -and !(Read-Value $pending 'EraseIdentity')) 'Erase retry did not finish.'
    Invoke-SetupCheck $upgrade '/S /UNINSTALL' -Reject
    Assert ((Get-FileHash -LiteralPath $keep).Hash -eq $mediaHash) 'An unrelated recording changed.'
    $complete = $true
    'Passed isolated install, update, upgrade, move, shortcuts, uninstall and data retention.'
} finally {
    $entry = Get-ItemProperty -LiteralPath $arp -ErrorAction SilentlyContinue
    if ($entry -and $entry.InstallLocation -in @($initial,$moved) -and $msi.ProductInfo($entry.ProductCode,'ProductName') -ceq $slug) {
        Invoke-SetupCheck "$env:SystemRoot\System32\msiexec.exe" "/x $($entry.ProductCode) /qn /norestart"
    }
    if ($complete) {
        foreach ($path in $work,$other,$shellDir) {
            if (!(Test-Path -LiteralPath $path)) { continue }
            $dir = Get-Item -LiteralPath $path
            Assert ($dir.FullName -eq $path -and $dir.Name -in @($token,"$slug protected",$slug) -and !($dir.Attributes -band [IO.FileAttributes]::ReparsePoint)) 'Unexpected fixture cleanup path.'
            Remove-Item -LiteralPath $dir.FullName -Recurse -Force
        }
        foreach ($key in "HKCU:\Software\$slug","HKCU:\Software\clipp-rs-installer-tests\$slug") {
            if (Test-Path -LiteralPath $key) { Remove-Item -LiteralPath $key -Recurse -Force }
        }
    } else { Write-Warning "Retained isolated fixture $slug for diagnosis." }
}

Assert ((Get-FileHash -LiteralPath $production).Hash -eq $digest) 'Setup changed during verification.'
$null = New-Item -ItemType Directory -Force -Path $reportDir
[IO.File]::WriteAllText($report, (@{ passed = $true; version = $version; setup_sha256 = $digest } | ConvertTo-Json))
