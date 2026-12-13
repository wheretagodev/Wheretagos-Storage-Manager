; One double click: no questions, closes the running app, installs or updates it, and opens it.

; Inserted before the finish page, the first hook after the installer's variables exist.
!macro NSIS_HOOK_PREFINISHPAGE
  Function JustInstall
    StrCpy $PassiveMode 1
    ; Already there: replace the files and leave shortcuts as the user has them.
    ReadRegStr $0 SHCTX "${UNINSTKEY}" "UninstallString"
    ${If} $0 != ""
      StrCpy $UpdateMode 1
    ${EndIf}
  FunctionEnd
!macroend
!define MUI_CUSTOMFUNCTION_GUIINIT JustInstall

!macro NSIS_HOOK_POSTINSTALL
  ${IfNot} ${Silent}
    Call RunMainBinary
  ${EndIf}
!macroend
