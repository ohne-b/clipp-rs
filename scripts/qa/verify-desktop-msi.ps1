# Exercise Windows Installer itself, including a failure that the Setup wizard would reject before installation.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$WixDir)
$ErrorActionPreference = 'Stop'
if (![Environment]::Is64BitProcess) { throw 'Run this fixture with 64-bit PowerShell on Windows.' }
$token = 'qa-' + [Guid]::NewGuid().ToString('N')
$slug = "clipp-rs-$token"
$temp = (Get-Item -LiteralPath ([IO.Path]::GetTempPath())).FullName.TrimEnd('\')
$work = Join-Path $temp $slug
$arp = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$slug"
$shellPath = Join-Path $env:LOCALAPPDATA "clipp-rs-installer-tests\$slug"
$fakeRun = "HKCU:\Software\clipp-rs-installer-tests\$slug\Run"
foreach ($path in $work,$arp,$shellPath,$fakeRun) { if (Test-Path -LiteralPath $path) { throw "QA namespace exists: $path" } }
$null = New-Item -ItemType Directory -Path $work
$source = Join-Path $work 'links'
$initial = Join-Path $work 'Original Program'
$moved = Join-Path $work ('Mov' + [char]0xE9 + ' program')
$broken = Join-Path $work 'Unwritable target'
$start = Join-Path $shellPath "Programs\$slug.lnk"
$desktop = Join-Path $shellPath "Desktop\$slug.lnk"
$build = Join-Path (Split-Path -Parent $PSScriptRoot) 'build-desktop-msi.ps1'
$installer = New-Object -ComObject WindowsInstaller.Installer
$shell = New-Object -ComObject WScript.Shell

function Assert($condition, [string]$message) {
    if (!$condition) { throw $message }
}
function New-FixturePackage($name, $version, $numeric, $mediaFile) {
    $stage = Join-Path $work $name
    $payload = Join-Path $stage 'payload'
    $null = New-Item -ItemType Directory -Path (Join-Path $payload 'media') -Force
    # This stock command prints help. Both editions deliberately have the same PE file version.
    foreach ($exe in 'clipp-engine.exe','clipp-dashboard.exe') {
        $file = Join-Path $payload $exe
        Copy-Item -LiteralPath (Join-Path ([Environment]::SystemDirectory) 'where.exe') -Destination $file
        [IO.File]::AppendAllText($file, $name)
    }
    [IO.File]::WriteAllText((Join-Path $payload "media\$mediaFile"), $version)
    [IO.File]::WriteAllText((Join-Path $stage 'Uninstall.exe'), "inert $name")
    $code = & $build -WixDir $WixDir -Stage $stage -Payload $payload -Files @('clipp-engine.exe','clipp-dashboard.exe',"media\$mediaFile") -Version $version -PackageVersion $numeric -QaNamespace $token
    @{ Path = (Join-Path $stage 'desktop.msi'); Code = $code; Payload = $payload }
}
function Invoke-Msi($name, $arguments, $expected = 0) {
    $log = Join-Path $work "$name.log"
    $proc = Start-Process -FilePath (Join-Path ([Environment]::SystemDirectory) 'msiexec.exe') -Wait -PassThru -WindowStyle Hidden -ArgumentList "/qn /norestart /l*v `"$log`" $arguments"
    Assert ($proc.ExitCode -eq $expected) "$name returned $($proc.ExitCode), expected $expected. See $log"
}
function Install($label, $package, $target, $desk, $startup, $extra = '', $expected = 0) {
    Invoke-Msi $label ("/i `"$($package.Path)`" INSTALLFOLDER=`"$target`" STARTLINKSOURCE=`"$source`" DESKTOPLINKSOURCE=`"$source`" DESKTOP=$desk STARTUP=$startup $extra") $expected
}
function New-Links($target) {
    foreach ($name in 'start','desktop') {
        $link = $shell.CreateShortcut((Join-Path $source "$name.lnk"))
        $link.TargetPath = Join-Path $target 'clipp-dashboard.exe'
        $link.WorkingDirectory = $target
        $link.Description = "Customized $name"
        $link.Save()
    }
}
function Assert-FileEqual($a, $b) {
    Assert ((Get-FileHash -LiteralPath $a).Hash -eq (Get-FileHash -LiteralPath $b).Hash) "File differs: $a"
}
$complete = $false
try {
    $old = New-FixturePackage old '0.1.0-rc.7' '0.1.0.40007' 'obsolete.dll'
    $new = New-FixturePackage new '0.1.0' '0.1.0.65535' 'current.dll'
    $null = New-Item -ItemType Directory -Path $source
    New-Links $initial
    Install first $old $initial 1 1
    # Costing succeeds. InstallFiles subsequently fails while trying to replace this directory with a file.
    $null = New-Item -ItemType Directory -Path (Join-Path $broken 'clipp-dashboard.exe') -Force
    Install fault $new $broken 0 0 '' 1603
    $entry = Get-ItemProperty -LiteralPath $arp
    Assert ($entry.ProductCode -eq $old.Code -and $entry.InstallLocation -eq $initial -and $entry.Desktop -eq 1 -and $entry.Startup -eq 1) 'The old ARP entry was not restored.'
    Assert ($installer.ProductState($old.Code) -eq 5) 'The old MSI is no longer installed.'
    Assert (Test-Path -LiteralPath ($installer.ProductInfo($old.Code,'LocalPackage')) -PathType Leaf) 'The cached old MSI was lost.'
    Assert-FileEqual (Join-Path $initial 'clipp-engine.exe') (Join-Path $old.Payload 'clipp-engine.exe')
    Assert-FileEqual $start (Join-Path $source 'start.lnk')
    Assert-FileEqual $desktop (Join-Path $source 'desktop.lnk')
    Assert ((Get-ItemPropertyValue -LiteralPath $fakeRun -Name $slug) -eq "`"$initial\clipp-engine.exe`" --background") 'The private startup entry was lost.'
    $previousScope = $env:CLIPP_SCOPE
    try {
        $env:CLIPP_SCOPE = $token
        $fixtureExe = Start-Process -FilePath (Join-Path $initial 'clipp-engine.exe') -ArgumentList '/?' -Wait -PassThru -WindowStyle Hidden
    } finally { $env:CLIPP_SCOPE = $previousScope }
    Assert ($fixtureExe.ExitCode -eq 0) 'The restored fixture executable failed.'
    Invoke-Msi restored-uninstall "/x $($old.Code)"
    Assert (!(Test-Path -LiteralPath $arp) -and !(Test-Path -LiteralPath $initial)) 'The restored installation could not be removed.'
    Assert (!(Test-Path -LiteralPath $desktop) -and !(Test-Path -LiteralPath $start) -and !(Get-ItemPropertyValue -LiteralPath $fakeRun -Name $slug -ErrorAction SilentlyContinue)) 'Removing the restored install left enabled shell options behind.'

    Install reinstall $old $initial 1 0
    Install upgrade $new $initial 1 0
    $entry = Get-ItemProperty -LiteralPath $arp
    Assert ($entry.DisplayVersion -ceq '0.1.0' -and $entry.VersionOrder -ceq 'v00000.00001.00000.65535') 'Incorrect version or release order.'
    Assert-FileEqual (Join-Path $initial 'clipp-engine.exe') (Join-Path $new.Payload 'clipp-engine.exe')
    Assert-FileEqual (Join-Path $initial 'media\current.dll') (Join-Path $new.Payload 'media\current.dll')
    Assert (!(Test-Path -LiteralPath (Join-Path $initial 'media\obsolete.dll'))) 'The obsolete payload file survived upgrade.'
    Assert ((Get-Item -LiteralPath "$arp\Files").GetValueNames() -notcontains 'media\obsolete.dll') 'The obsolete receipt survived upgrade.'
    Install downgrade $old $initial 0 0 '' 1603
    Assert ((Get-ItemPropertyValue -LiteralPath $arp -Name ProductCode) -eq $new.Code) 'Downgrade altered the registration.'
    New-Links $moved
    Install move $new $moved 0 0 'TRANSFORMS=:Alternate MSINEWINSTANCE=1'
    $entry = Get-ItemProperty -LiteralPath $arp
    Assert ($entry.InstallLocation -ceq $moved -and $entry.ProductCode -ne $new.Code -and !(Test-Path -LiteralPath $initial)) 'The same-package move left the old location or identity.'
    Assert-FileEqual $start (Join-Path $source 'start.lnk')
    Assert (!(Test-Path -LiteralPath $desktop)) 'The disabled desktop link survived.'
    Assert (([IO.File]::ReadAllText((Join-Path $moved '.clipp-rs-install.ini'))).Contains("Path=$moved")) 'The Unicode location marker differs.'
    Install reenable $new $moved 1 1
    $entry = Get-ItemProperty -LiteralPath $arp
    Assert ((Test-Path -LiteralPath $start) -and (Test-Path -LiteralPath $desktop) -and (Get-ItemPropertyValue -LiteralPath $fakeRun -Name $slug)) 'Restoring shell options after moving failed.'
    [IO.File]::WriteAllText((Join-Path $moved 'unrelated.txt'), 'keep me')
    Invoke-Msi final-uninstall "/x $($entry.ProductCode)"
    Assert (!(Test-Path -LiteralPath $arp) -and !(Test-Path -LiteralPath $shellPath) -and !(Get-ItemPropertyValue -LiteralPath $fakeRun -Name $slug -ErrorAction SilentlyContinue)) 'Uninstall left ARP or shell entries.'
    Assert (@(Get-ChildItem -LiteralPath $moved -Force).Count -eq 1 -and [IO.File]::ReadAllText((Join-Path $moved 'unrelated.txt')) -ceq 'keep me') 'Uninstall changed an unrelated file.'
    $complete = $true
    'Passed MSI install, forced rollback, cached uninstall, major upgrade, downgrade rejection, Unicode move and cleanup.'
} finally {
    if (Test-Path -LiteralPath $arp) {
        $entry = Get-ItemProperty -LiteralPath $arp
        if ($entry.DisplayName -eq $slug -and $entry.InstallLocation.StartsWith("$work\", [StringComparison]::OrdinalIgnoreCase)) {
            Invoke-Msi fixture-cleanup "/x $($entry.ProductCode)"
        }
    }
    if ($complete) {
        $dir = Get-Item -LiteralPath $work
        Assert ($dir.Parent.FullName -eq $temp -and $dir.Name -ceq $slug -and !($dir.Attributes -band [IO.FileAttributes]::ReparsePoint)) 'Unexpected fixture directory.'
        Remove-Item -LiteralPath $dir.FullName -Force -Recurse
    } else { Write-Warning "Retained QA fixture and MSI logs in $work" }
}
