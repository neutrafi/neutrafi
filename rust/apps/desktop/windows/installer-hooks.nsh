; Runs the Windows effect setup and removal with the installer's own
; administrator rights. Logs live in %ProgramData%\Neutrafi\effect\logs.
; `/SD IDOK` answers a message in a silent run, where nobody can.

!macro NSIS_HOOK_POSTINSTALL
  ExecWait '"$INSTDIR\neutrafi.exe" effect setup' $0
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONEXCLAMATION "Neutrafi installed, but the Windows effect was not set up (exit code $0). Log: $COMMONPROGRAMDATA\Neutrafi\effect\logs\setup.log" /SD IDOK
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Tauri closes the app after this hook. An app that still runs keeps its lock
  ; file open and writes its settings again after the removal deleted them.
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  ExecWait '"$INSTDIR\neutrafi.exe" effect remove' $0
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONSTOP "Neutrafi was not uninstalled: the Windows effect could not be removed (exit code $0).$\r$\n$\r$\nTo finish: open a terminal as administrator, run $\"$INSTDIR\neutrafi.exe$\" effect remove, then uninstall Neutrafi again.$\r$\n$\r$\nLog: $COMMONPROGRAMDATA\Neutrafi\effect\logs\setup.log" /SD IDOK
    Abort
  ${EndIf}
!macroend
