Unicode true
!include "${CONFIG}"
!addplugindir /x86-unicode "${BUILD_DIR}"
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "Sections.nsh"
!include "x64.nsh"
!include "WinVer.nsh"
!include "nsDialogs.nsh"
!include "setup-support.nsh"

!ifdef QA_NAMESPACE
!define SLUG "clipp-rs-${QA_NAMESPACE}"
SetCompressor zlib
!else
!define SLUG "clipp-rs"
SetCompressor /SOLID lzma
!endif
!define ARP "Software\Microsoft\Windows\CurrentVersion\Uninstall\${SLUG}"
!define PENDING "Software\${SLUG}\Setup"
Name "clipp-rs"
RequestExecutionLevel user
ManifestSupportedOS all
ManifestDPIAware true
CRCCheck force
!ifdef BUILD_UNINSTALLER
InstallDir ""
!else
; NSIS uses the final component when Browse selects a parent folder.
InstallDir "$LOCALAPPDATA\Programs\${SLUG}"
!endif
VIProductVersion "${PACKAGE_VERSION}"
VIAddVersionKey /LANG=1033 "ProductName" "clipp-rs"
VIAddVersionKey /LANG=1033 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=1033 "LegalCopyright" "clipp-rs contributors"
BrandingText " "
!define MUI_ICON "${APP_ICON}"
!define MUI_UNICON "${APP_ICON}"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${SIDEBAR}"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "${SIDEBAR}"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "${HEADER_IMAGE}"
!define MUI_HEADERIMAGE_UNBITMAP "${HEADER_IMAGE}"
!define MUI_FINISHPAGE_REBOOTLATER_DEFAULT

Var Quiet
Var Mode
Var EraseArg
Var DesktopArg
Var StartupArg
Var Previous
Var Result
!ifndef BUILD_UNINSTALLER
Var ExplicitDirectory
!endif

!ifdef BUILD_UNINSTALLER
OutFile "${BUILD_DIR}\write-uninstaller.exe"
VIAddVersionKey /LANG=1033 "FileDescription" "clipp-rs Uninstaller"
SilentInstall silent
Var DeleteControl
!insertmacro MUI_UNPAGE_WELCOME
UninstPage custom un.Options un.OptionsLeave
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH
!else
OutFile "${SETUP_OUT}"
VIAddVersionKey /LANG=1033 "FileDescription" "clipp-rs Setup"
!define MUI_WELCOMEPAGE_TEXT "Install clipp-rs ${VERSION} for your Windows account."
!insertmacro MUI_PAGE_WELCOME
!define MUI_COMPONENTSPAGE_SMALLDESC
!define MUI_COMPONENTSPAGE_TEXT_TOP "Choose whether to add a desktop shortcut or start clipp-rs at sign-in."
!insertmacro MUI_PAGE_COMPONENTS
!define MUI_PAGE_CUSTOMFUNCTION_PRE DirectoryPre
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE DirectoryLeave
!define MUI_DIRECTORYPAGE_TEXT_TOP "To install in a different folder, click Browse."
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\clipp-dashboard.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Open clipp-rs"
!insertmacro MUI_PAGE_FINISH
!endif
!insertmacro MUI_LANGUAGE "English"

!macro BaseInit Prefix
    SetRegView 64
    SetShellVarContext current
    StrCpy $Quiet interactive
    IfSilent 0 +2
    StrCpy $Quiet silent
    !insertmacro RunSetup 'personal'
    ${If} $Result != -1
        SetErrorLevel $Result
        Quit
    ${EndIf}
    InitPluginsDir
    Call ${Prefix}ParseOptions
!macroend

!ifdef BUILD_UNINSTALLER
Section
    WriteUninstaller "$EXEDIR\Uninstall.exe"
    IfErrors 0 +2
    SetErrorLevel 1
SectionEnd

!insertmacro ParseOptions "un."
Function un.onInit
    !insertmacro BaseInit "un."
    ReadRegStr $Previous HKCU "${ARP}" InstallLocation
    StrCmp $DesktopArg "" 0 invalid
    StrCmp $StartupArg "" 0 invalid
    StrCmp $Mode "" 0 invalid
    ${If} $Previous != ""
        StrCmp $Previous $INSTDIR 0 invalid
        StrCmp $EraseArg "" 0 loaded
        StrCpy $EraseArg 0
    ${Else}
        ReadRegStr $0 HKCU "${PENDING}" EraseIdentity
        ${If} $0 != ""
            StrCmp $EraseArg "" 0 loaded
            StrCpy $EraseArg 1
        ${Else}
            ReadRegStr $0 HKCU "${PENDING}" DesktopReceipt
            StrCmp $0 "" invalid
            StrCmp $EraseArg 1 invalid
            StrCpy $EraseArg 0
        ${EndIf}
    ${EndIf}
loaded:
    Return
invalid:
    MessageBox MB_OK|MB_ICONSTOP "Run Uninstall from the registered clipp-rs installation." /SD IDOK
    SetErrorLevel 87
    Quit
FunctionEnd

Function un.Options
    ${If} $Previous == ""
        ReadRegStr $0 HKCU "${PENDING}" EraseIdentity
        StrCmp $0 "" 0 +2
        Abort
    ${EndIf}
    !insertmacro MUI_HEADER_TEXT "Remove clipp-rs" "Choose what to keep for your Windows account."
    nsDialogs::Create 1018
    Pop $0
    ${NSD_CreateLabel} 0 4u 100% 26u "The application will be removed from your Windows account."
    Pop $0
    ${NSD_CreateCheckbox} 0 42u 100% 14u "Delete my recordings and settings"
    Pop $DeleteControl
    ${NSD_SetState} $DeleteControl $EraseArg
    ${NSD_CreateLabel} 12u 60u 90% 36u "Also permanently deletes this Windows account's clip library, bookmarks, and unfinished recordings. Leave unchecked to use them again after reinstalling."
    Pop $0
    nsDialogs::Show
FunctionEnd
Function un.OptionsLeave
    ${NSD_GetState} $DeleteControl $EraseArg
FunctionEnd

Section "Uninstall"
retry:
    !insertmacro RunSetup 'uninstall "$Previous" $EraseArg'
    StrCmp $Result 32 0 finish
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Choose Quit clipp-rs from the notification area and wait for your recordings to finish saving, then click Retry." /SD IDCANCEL IDRETRY retry
finish:
    SetErrorLevel $Result
    StrCmp $Result 0 done
    StrCmp $Result 3010 reboot
    StrCmp $Result 1641 reboot
    Abort
reboot:
    SetRebootFlag true
done:
SectionEnd
!else
!insertmacro ParseOptions ""
!macro InitChoice Section Value Arg
    ClearErrors
    ReadRegDWORD $0 HKCU "${ARP}" "${Value}"
    ${If} ${Errors}
        StrCmp $Previous "" 0 invalid
        StrCpy $0 0
    ${EndIf}
    StrCmp $0 0 +2
    StrCmp $0 1 0 invalid
    ${If} ${Arg} != ""
        StrCmp $Mode update invalid
        StrCpy $0 ${Arg}
    ${EndIf}
    ${If} $Mode == update
        IntOp $0 $0 | ${SF_RO}
    ${EndIf}
    SectionSetFlags ${Section} $0
!macroend

Section "clipp-rs (required)" SecApp
    SectionIn RO
    SetOutPath "$PLUGINSDIR"
    File /oname=desktop.msi "${DESKTOP_MSI}"
    SetOutPath "$SYSDIR"
    ${If} $Mode == verify
        !insertmacro RunSetup 'verify "$PLUGINSDIR\desktop.msi" ${MSI_HASH}'
    ${Else}
        Call ReadChoices
retry:
        !insertmacro RunSetup 'install "$PLUGINSDIR\desktop.msi" ${MSI_HASH} "$INSTDIR" $DesktopArg $StartupArg $Mode "$Previous"'
        StrCmp $Result 32 0 finish
        MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Choose Quit clipp-rs from the notification area and wait for your recordings to finish saving, then click Retry." /SD IDCANCEL IDRETRY retry
    ${EndIf}
finish:
    SetErrorLevel $Result
    StrCmp $Result 0 done
    StrCmp $Result 3010 reboot
    StrCmp $Result 1641 reboot
    Abort
reboot:
    SetRebootFlag true
done:
SectionEnd
Section /o "Create a desktop shortcut" SecDesktop
SectionEnd
Section /o "Launch at sign-in" SecStartup
SectionEnd
!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
    !insertmacro MUI_DESCRIPTION_TEXT ${SecApp} "Install the clip dashboard and recorder."
    !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Add a clipp-rs shortcut to your desktop."
    !insertmacro MUI_DESCRIPTION_TEXT ${SecStartup} "Start the recorder when you sign in to Windows."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Function ReadChoices
    SectionGetFlags ${SecDesktop} $0
    IntOp $DesktopArg $0 & ${SF_SELECTED}
    SectionGetFlags ${SecStartup} $0
    IntOp $StartupArg $0 & ${SF_SELECTED}
FunctionEnd

Function DirectoryPre
    ${If} $Mode == update
        Abort
    ${EndIf}
FunctionEnd

Function DirectoryLeave
    ; A typed destination is normally exact. Treat the standard Programs parent
    ; the same as picking it in Browse.
    ${If} $INSTDIR == "$LOCALAPPDATA\Programs"
        StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${SLUG}"
        ${NSD_SetText} $mui.DirectoryPage.Directory $INSTDIR
    ${EndIf}
    !insertmacro RunSetup 'check "$INSTDIR" "$Previous"'
    ${If} $Result == 740
        StrCpy $0 $Previous
        StrCmp $0 "" 0 +2
        StrCpy $0 "$LOCALAPPDATA\Programs\${SLUG}"
        MessageBox MB_YESNO|MB_ICONINFORMATION "Windows protects Program Files. clipp-rs installs for your account.$\r$\n$\r$\nUse this folder instead?$\r$\n$0" IDNO stay
        StrCpy $INSTDIR $0
        ${NSD_SetText} $mui.DirectoryPage.Directory $INSTDIR
        !insertmacro RunSetup 'check "$INSTDIR" "$Previous"'
    ${EndIf}
    ${If} $Result != 0
stay:
        Abort
    ${EndIf}
FunctionEnd

Function .onInit
    !insertmacro BaseInit ""
    ${If} $Mode == verify
        StrCmp $EraseArg "" 0 invalid
        StrCmp $DesktopArg "" 0 invalid
        StrCmp $StartupArg "" 0 invalid
        SetSilent silent
        StrCpy $Quiet silent
        Return
    ${EndIf}
    ReadRegStr $Previous HKCU "${ARP}" InstallLocation
    ${If} $Mode == uninstall
        StrCmp $DesktopArg "" 0 invalid
        StrCmp $StartupArg "" 0 invalid
        InitPluginsDir
        SetOutPath "$PLUGINSDIR"
        File /oname=Uninstall.exe "${BUILD_DIR}\Uninstall.exe"
        SetOutPath "$SYSDIR"
        StrCpy $0 ""
        IfSilent 0 +2
        StrCpy $0 "/S"
        StrCmp $EraseArg "" +2
        StrCpy $0 "$0 /REMOVEDATA=$EraseArg"
        StrCpy $1 $Previous
        StrCmp $1 "" 0 +2
        StrCpy $1 "$PLUGINSDIR"
        ClearErrors
        ExecWait '"$PLUGINSDIR\Uninstall.exe" $0 _?=$1' $Result
        IfErrors 0 +2
        StrCpy $Result 1
        SetErrorLevel $Result
        Quit
    ${EndIf}
    StrCmp $EraseArg "" 0 invalid
    ${IfNot} ${IsNativeAMD64}
    ${OrIfNot} ${AtLeastBuild} 19045
        MessageBox MB_OK|MB_ICONSTOP "This version requires Windows 10 22H2 (build 19045) or later on x64." /SD IDOK
        Goto invalid
    ${EndIf}
    ${If} $Mode == update
        StrCmp $Previous "" invalid
        StrCmp $ExplicitDirectory "" +2
        StrCmp $INSTDIR $Previous 0 invalid
    ${Else}
        StrCpy $Mode install
    ${EndIf}
    ${If} $ExplicitDirectory == ""
        StrCpy $INSTDIR $Previous
        StrCmp $INSTDIR "" 0 +2
        StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${SLUG}"
    ${EndIf}
    !insertmacro InitChoice ${SecDesktop} Desktop $DesktopArg
    !insertmacro InitChoice ${SecStartup} Startup $StartupArg
!ifdef QA_NAMESPACE
    System::Call 'kernel32::SetEnvironmentVariableW(w "CLIPP_SCOPE", w "${QA_NAMESPACE}")'
!endif
    Return
invalid:
    MessageBox MB_OK|MB_ICONSTOP "The setup options or registered installation are invalid." /SD IDOK
    SetErrorLevel 87
    Quit
FunctionEnd
!endif
