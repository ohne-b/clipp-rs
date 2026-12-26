$ErrorActionPreference = 'Stop'
$media = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../target/media'))
$sdk = Join-Path $media 'sdk'
$source = Join-Path $PSScriptRoot '../apps/engine/src/capture/windows/media.c'
$dll = Join-Path $media 'clipp-media.dll'
$stamp = Join-Path $sdk 'clipp-media.sha256'
. (Join-Path $PSScriptRoot 'media-sdk.ps1')
if (!(Test-MediaSdk $sdk)) { throw 'The FFmpeg SDK differs from the pinned headers and import libraries. Run scripts/fetch-media.ps1.' }
$encoding = Join-Path (Split-Path -Parent $source) 'encoding.h'
$hdr = Join-Path (Split-Path -Parent $source) 'hdr.h'
$inputs = ((Get-FileHash -LiteralPath $source,$encoding,$hdr,$PSCommandPath -Algorithm SHA256).Hash -join ' ') + ' ' + $mediaSdkHash
if ((Test-Path -LiteralPath $dll) -and (Test-Path -LiteralPath $stamp)) {
    $current = $inputs + ' ' + (Get-FileHash -LiteralPath $dll -Algorithm SHA256).Hash
    if ([IO.File]::ReadAllText($stamp) -eq $current) { return }
}
$installer = Join-Path (${env:ProgramFiles(x86)}) 'Microsoft Visual Studio/Installer/vswhere.exe'
$installerDirectory = Split-Path -Parent $installer
if (($env:Path -split ';') -notcontains $installerDirectory) { $env:Path = $installerDirectory + ';' + $env:Path }
$install = & $installer -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (!$install) { throw 'Install Visual Studio Build Tools with Desktop development with C++' }
Import-Module (Join-Path $install 'Common7/Tools/Microsoft.VisualStudio.DevShell.dll')
$env:PATH = (Split-Path -Parent $installer) + ';' + $env:PATH
Enter-VsDevShell -VsInstallPath $install -DevCmdArguments '-arch=x64 -host_arch=x64' -SkipAutomaticLocation | Out-Null
& cl.exe /nologo /std:c17 /O2 /MT /LD "/I$sdk/include" "/Fo$sdk/clipp-media.obj" $source /link /NOLOGO "/OUT:$media/clipp-media.dll" "/IMPLIB:$sdk/clipp-media.lib" "/LIBPATH:$sdk/lib" avcodec.lib avformat.lib avfilter.lib avutil.lib
if ($LASTEXITCODE -ne 0) {throw 'Capture media bridge build failed'}
[IO.File]::WriteAllText($stamp,$inputs + ' ' + (Get-FileHash -LiteralPath $dll -Algorithm SHA256).Hash)
