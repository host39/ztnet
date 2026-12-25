; What the installer does besides copying files: ZTNET's service. `ztnet install`, `stop` and
; `uninstall` do the work (apps/firewall/src/windows/).
;
; A setup of another version offers to uninstall the old one first, and its default is to do so.
; The old uninstaller must not take the filters with it: they would be gone until the setup is
; through, or for good when it is cancelled. The setup tells it through the environment, which the
; uninstaller it starts inherits.

; In this hook, because the template defines VERSION only after it includes this file.
!macro NSIS_HOOK_PREFINISHPAGE
  !define MUI_CUSTOMFUNCTION_GUIINIT ztnetSetup
  Function ztnetSetup
    System::Call 'kernel32::SetEnvironmentVariable(t "ZTNET_SETUP", t "${VERSION}")'
  FunctionEnd
!macroend

; Sets OTHER to 1 when a setup started this uninstaller to update. With the same version a setup
; starts it because the person chose to uninstall, except in passive mode, which has no choice.
!macro ZTNET_OTHER_SETUP OTHER
  StrCpy ${OTHER} 0
  ReadEnvStr $0 ZTNET_SETUP
  ${If} $0 != ""
    ${If} $0 != "${VERSION}"
    ${OrIf} $PassiveMode = 1
      StrCpy ${OTHER} 1
    ${EndIf}
  ${EndIf}
!macroend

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
  !insertmacro ZTNET_OTHER_SETUP $7
  ${If} $UpdateMode = 1
    nsExec::ExecToLog '"$INSTDIR\ztnet.exe" stop'
    Pop $0
  ${ElseIf} $7 = 1
  ${AndIf} $DeleteAppDataCheckboxState != 1
    ; The service, ztnet.exe and the filters stay for the new version to take over. The setup
    ; wants the app gone, and after a cancel the next setup must not look for an uninstaller.
    ; Not Tauri's CheckIfAppIsRunning: a section can hold it once, and the template does.
    nsExec::Exec '"$SYSDIR\taskkill.exe" /F /IM "${MAINBINARYNAME}.exe"'
    Pop $0
    Sleep 1000
    Delete "$INSTDIR\${MAINBINARYNAME}.exe"
    ${If} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
      SetErrorLevel 2
      Quit
    ${EndIf}
    DeleteRegKey SHCTX "${UNINSTKEY}"
    SetErrorLevel 0
    Quit
  ${Else}
    ${If} $DeleteAppDataCheckboxState = 1
      nsExec::ExecToLog '"$INSTDIR\ztnet.exe" uninstall --purge'
    ${Else}
      nsExec::ExecToLog '"$INSTDIR\ztnet.exe" uninstall'
    ${EndIf}
    Pop $0
    ${If} $0 != 0
      ; The program stays, so that it can try again.
      MessageBox MB_OK|MB_ICONSTOP "ZTNET could not remove its service or its firewall filters, so it is not uninstalled. Restart the computer and uninstall again, or run $\"$INSTDIR\ztnet.exe$\" uninstall as administrator to see why. If that file is gone, run the setup again, then uninstall." /SD IDOK
      SetErrorLevel 2
      Abort
    ${EndIf}
  ${EndIf}
!macroend
