param([Parameter(Mandatory)][string]$Stage)
$ErrorActionPreference = 'Stop'
$windows = $PSScriptRoot
$identity = Join-Path $Stage 'setup-identity.h'
$plugin = Join-Path $Stage 'ClippSetup.dll'
$vswhere = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio/Installer/vswhere.exe'
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (!$vs) { throw 'Install Visual Studio Build Tools with Desktop development with C++.' }
$commandPath = Split-Path -Parent $vswhere
if (($env:Path -split ';') -notcontains $commandPath) { $env:Path = $commandPath + ';' + $env:Path }
Import-Module (Join-Path $vs 'Common7/Tools/Microsoft.VisualStudio.DevShell.dll')
Enter-VsDevShell -VsInstallPath $vs -DevCmdArguments '-arch=x86 -host_arch=x64' -SkipAutomaticLocation | Out-Null
$source = Join-Path $windows 'setup-plugin.cpp'
& cl.exe /nologo /std:c++20 /utf-8 /EHsc /MT /LD "/I$Stage\nsis\nsis-3.13\Examples\Plugin\nsis" /O2 /W4 /WX /DUNICODE /D_UNICODE /DWIN32_LEAN_AND_MEAN /DNOMINMAX "/FI$identity" "/Fo$stage\setup-plugin.obj" $source "/Fe:$plugin" /link "/IMPLIB:$stage\ClippSetup.lib" /DEPENDENTLOADFLAG:0x800 bcrypt.lib advapi32.lib shell32.lib shlwapi.lib pathcch.lib ole32.lib user32.lib msi.lib version.lib comctl32.lib | Out-Host
if ($LASTEXITCODE -or !(Test-Path -LiteralPath $plugin)) { throw 'Setup plugin compilation failed.' }
