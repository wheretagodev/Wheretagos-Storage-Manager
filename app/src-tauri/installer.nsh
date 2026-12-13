; One double click: closes the running app, installs or updates it, and opens it. A first install
; asks one thing: a shortcut on the desktop or not. The app updates itself with /S /UPDATE /R.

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
    ${If} $UpdateMode <> 1
      ReadRegStr $0 HKCU "Control Panel\International" "LocaleName"
      StrCpy $0 $0 2
      StrCpy $1 "Add a shortcut to the desktop?"
      ${If} $0 == "es"
        StrCpy $1 "${U+00BF}Agregar un acceso directo al escritorio?"
      ${EndIf}
      MessageBox MB_YESNO|MB_ICONQUESTION $1 IDYES keep
        Delete "$DESKTOP\${PRODUCTNAME}.lnk"
      keep:
    ${EndIf}
    Call RunMainBinary
  ${EndIf}
!macroend
