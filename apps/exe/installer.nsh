; What the installer does besides copying files: ZTNET's service. `ztnet install`, `stop` and
; `uninstall` do the work (apps/firewall/src/windows/).

!macro NSIS_HOOK_PREINSTALL
  ; A running service keeps its program file open. The rules stay in force while it is stopped.
  ${If} ${FileExists} "$INSTDIR\ztnet.exe"
    nsExec::ExecToLog '"$INSTDIR\ztnet.exe" stop'
    Pop $0
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  nsExec::ExecToLog '"$INSTDIR\ztnet.exe" install'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONSTOP "ZTNET's service did not start, so no firewall rule is enforced. Start the installer again, or run $\"$INSTDIR\ztnet.exe$\" install as administrator to see why." /SD IDOK
    SetErrorLevel 1
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode = 1
    nsExec::ExecToLog '"$INSTDIR\ztnet.exe" stop'
  ${ElseIf} $DeleteAppDataCheckboxState = 1
    nsExec::ExecToLog '"$INSTDIR\ztnet.exe" uninstall --purge'
  ${Else}
    nsExec::ExecToLog '"$INSTDIR\ztnet.exe" uninstall'
  ${EndIf}
  Pop $0
!macroend
