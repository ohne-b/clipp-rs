; Windows argument boundaries matter for the permanent data erase option.
!macro ParseOptions Prefix
Function ${Prefix}ParseOptions
    System::Call 'kernel32::GetCommandLineW() p.r0'
    System::Call 'shell32::CommandLineToArgvW(p r0, *i .r1) p.r2'
    StrCmp $2 0 invalid
    StrCpy $3 1
    StrCpy $8 ""
loop:
    IntCmp $3 $1 parsed 0 invalid
    IntOp $4 $3 * ${NSIS_PTR_SIZE}
    IntOp $4 $2 + $4
    System::Call '*$4(p.r5)'
    System::Call 'kernel32::lstrlenW(p r5) i.r6'
    IntCmp $6 ${NSIS_MAX_STRLEN} invalid 0 invalid
    System::Call 'kernel32::lstrcpynW(w .r6, p r5, i ${NSIS_MAX_STRLEN}) p'
    IntOp $3 $3 + 1
    ; NSIS consumes the remaining raw path, including spaces. Reject switches
    ; in that tail instead of allowing an earlier erase choice to hide them.
    ${If} $8 != ""
        StrCpy $7 $6 1
        StrCmp $7 "/" invalid
        StrCpy $7 $6 3
        StrCmp $7 "_?=" invalid loop
    ${EndIf}
    StrCmp $6 "/S" loop
    StrCpy $7 $6 3
!if "${Prefix}" == "un."
    StrCmp $7 "/D=" invalid
    StrCmp $7 "_?=" tail
!else
    StrCmp $7 "_?=" invalid
    StrCmp $7 "/D=" install_tail
!endif
    StrCmp $6 "/UPDATE" mode_update
    StrCmp $6 "/VERIFYONLY" mode_verify
    StrCmp $6 "/UNINSTALL" mode_uninstall
    StrCmp $6 "/REMOVEDATA=0" remove
    StrCmp $6 "/REMOVEDATA=1" remove
    StrCmp $6 "/DESKTOP=0" desktop
    StrCmp $6 "/DESKTOP=1" desktop
    StrCmp $6 "/STARTUP=0" startup
    StrCmp $6 "/STARTUP=1" startup invalid
!if "${Prefix}" != "un."
install_tail:
    StrCmp $Mode verify invalid
    StrCmp $Mode uninstall invalid
    StrCmp $EraseArg "" 0 invalid
    StrCpy $ExplicitDirectory 1
!else
tail:
!endif
    StrCpy $8 1
    Goto loop
mode_update:
    StrCmp $Mode "" 0 invalid
    StrCpy $Mode update
    Goto loop
mode_verify:
    StrCmp $Mode "" 0 invalid
    StrCpy $Mode verify
    Goto loop
mode_uninstall:
    StrCmp $Mode "" 0 invalid
    StrCpy $Mode uninstall
    Goto loop
remove:
    StrCmp $EraseArg "" 0 invalid
    StrCpy $EraseArg $6 1 -1
    Goto loop
desktop:
    StrCmp $DesktopArg "" 0 invalid
    StrCpy $DesktopArg $6 1 -1
    Goto loop
startup:
    StrCmp $StartupArg "" 0 invalid
    StrCpy $StartupArg $6 1 -1
    Goto loop
parsed:
    System::Call 'kernel32::LocalFree(p r2)'
    Return
invalid:
    MessageBox MB_OK|MB_ICONSTOP "The setup options are invalid." /SD IDOK
    SetErrorLevel 87
    Quit
FunctionEnd
!macroend

!macro LoadHelper
    InitPluginsDir
    SetOutPath "$PLUGINSDIR"
    File /oname=setup-helper.exe "${SETUP_HELPER}"
    SetOutPath "$SYSDIR"
!macroend

!macro RunHelper Args
    ClearErrors
    ExecWait '"$PLUGINSDIR\setup-helper.exe" $Quiet ${Args}' $Result
    IfErrors 0 +2
    StrCpy $Result 1
!macroend
