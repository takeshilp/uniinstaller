; Explorer menu verbs (roadmap 3g, docs/explorer-menu.md). Per user (HKCU) only. Keep in step with crates/core/src/open.rs: a test in src-tauri keeps the two equal.
; On = the verb keys exist. Off = the user turned the menu off in the app: the keys are deleted and ExplorerMenu = 0 in Tauri's own product key
; (HKCU\Software\github\Uniinstaller). This script never touches that value: only Tauri's "delete app data" removes the key, so auto update,
; a manual upgrade that uninstalls first, and a silent uninstall plus reinstall all keep "off".
!macro UNIINSTALLER_MENU_WRITE CLASS
  WriteRegStr HKCU "Software\Classes\${CLASS}\shell\Uniinstaller" "" "Удалить через Uniinstaller"
  WriteRegStr HKCU "Software\Classes\${CLASS}\shell\Uniinstaller" "Icon" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
  WriteRegStr HKCU "Software\Classes\${CLASS}\shell\Uniinstaller" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\${CLASS}\shell\Uniinstaller\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" --open-path $\"%1$\""
!macroend

!macro UNIINSTALLER_MENU_DELETE CLASS
  DeleteRegKey HKCU "Software\Classes\${CLASS}\shell\Uniinstaller"
!macroend

; Fresh install, manual upgrade and /UPDATE all write the keys (the path may have changed) unless the user turned the menu off.
!macro NSIS_HOOK_POSTINSTALL
  ; INSTALLMODE is defined after this file is included, so the check lives in the macro.
  !if "${INSTALLMODE}" != "currentUser"
    !error "hooks.nsh writes HKCU only"
  !endif
  ClearErrors
  ReadRegDWORD $0 HKCU "${MANUPRODUCTKEY}" "ExplorerMenu"
  ${If} ${Errors}
  ${OrIf} $0 <> 0
    !insertmacro UNIINSTALLER_MENU_WRITE "exefile"
    !insertmacro UNIINSTALLER_MENU_WRITE "lnkfile"
    !insertmacro UNIINSTALLER_MENU_WRITE "Directory"
  ${EndIf}
!macroend

; The per-user AppContainer profile of the signature worker (roadmap 6b, docs/signatures.md) is removed with the program, but not by an update (the new version uses it
; at once). The exe is still on disk here; a failure is ignored (the profile is a few registry keys and an empty folder; a portable copy leaves it as well).
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --remove-sig-container'
  ${EndIf}
!macroend

; An update keeps the keys (the new install rewrites them); any other uninstall removes them. The marker is left alone.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    !insertmacro UNIINSTALLER_MENU_DELETE "exefile"
    !insertmacro UNIINSTALLER_MENU_DELETE "lnkfile"
    !insertmacro UNIINSTALLER_MENU_DELETE "Directory"
  ${EndIf}
!macroend
