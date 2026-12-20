; Runs the Windows effect setup and removal with the installer's own
; administrator rights. Logs live in %ProgramData%\Neutrafi\effect\logs.

!macro NSIS_HOOK_POSTINSTALL
  ExecWait '"$INSTDIR\neutrafi.exe" effect setup' $0
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONEXCLAMATION "Neutrafi installed, but the Windows effect was not set up (exit code $0). Log: $COMMONAPPDATA\Neutrafi\effect\logs\setup.log"
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ExecWait '"$INSTDIR\neutrafi.exe" effect remove' $0
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONSTOP "Neutrafi was not uninstalled: the Windows effect could not be removed (exit code $0).$\r$\n$\r$\nTo finish: open a terminal as administrator, run $\"$INSTDIR\neutrafi.exe$\" effect remove, then uninstall Neutrafi again.$\r$\n$\r$\nLog: $COMMONAPPDATA\Neutrafi\effect\logs\setup.log"
    Abort
  ${EndIf}
!macroend
