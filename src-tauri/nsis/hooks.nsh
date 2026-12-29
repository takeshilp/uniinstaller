; Explorer menu verbs (roadmap 3g, docs/explorer-menu.md). Per user (HKCU) only. Keep in step with crates/core/src/open.rs: a test in src-tauri keeps the two equal.
; On = the verb keys exist. Off = the user turned the menu off in the app: the keys are deleted and ExplorerMenu = 0 in the original product key
; (HKCU\Software\github\Uniinstaller). This script never touches that value: only Tauri's "delete app data" removes the key, so auto update,
; a manual upgrade that uninstalls first, and a silent uninstall plus reinstall all keep "off".
!macro UNIINSTALLER_MENU_WRITE CLASS
  WriteRegStr HKCU "Software\Classes\${CLASS}\shell\Uniinstaller" "" "Удалить через Uninstaller"
  WriteRegStr HKCU "Software\Classes\${CLASS}\shell\Uniinstaller" "Icon" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
  WriteRegStr HKCU "Software\Classes\${CLASS}\shell\Uniinstaller" "MultiSelectModel" "Single"
  WriteRegStr HKCU "Software\Classes\${CLASS}\shell\Uniinstaller\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" --open-path $\"%1$\""
!macroend

; Check the exact per-user keys before retiring any image. A missing key is
; normal. On removal, also verify that Windows actually removed the subtree.
; DELETE | KEY_WOW64_64KEY | KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE.
!macro UNIINSTALLER_MENU_KEY MODE KEY
  !if "${MODE}" == "remove"
    DeleteRegKey HKCU "${KEY}"
  !endif
  System::Call 'advapi32::RegOpenKeyExW(p 0x80000001, w "${KEY}", i 0, i 0x10109, *p .r3) i.r0'
  ${If} $0 = 0
    System::Call 'advapi32::RegCloseKey(p r3)'
    !if "${MODE}" == "remove"
      SetErrorLevel 2
      Abort "HKCU\${KEY}"
    !endif
  ${ElseIf} $0 <> 2
  ${AndIf} $0 <> 3
    SetErrorLevel 2
    Abort "HKCU\${KEY} ($0)"
  ${EndIf}
!macroend

!macro UNIINSTALLER_MENU_DELETE CLASS MODE
  !if "${MODE}" == "check"
    !insertmacro UNIINSTALLER_MENU_KEY "check" "Software\Classes\${CLASS}\shell\Uniinstaller\command"
  !endif
  !insertmacro UNIINSTALLER_MENU_KEY "${MODE}" "Software\Classes\${CLASS}\shell\Uniinstaller"
!macroend

; The shortcut retains its own command. Explorer passes CMF_VERBSONLY to
; the target's handler even for a group beginning with a shortcut.
!define MENU_MODULE "UninstallerMenu.dll"
!define MENU_ID "{b45f0d37-76ef-40ca-8cc8-d800e79d48e4}"
!define MENU_COM "Software\Classes\CLSID\${MENU_ID}"

!macro UNIINSTALLER_HANDLER_WRITE CLASS
  WriteRegStr HKCU "Software\Classes\${CLASS}\shellex\ContextMenuHandlers\Uniinstaller" "" "${MENU_ID}"
!macroend

!macro UNIINSTALLER_HANDLER_DELETE CLASS MODE
  !insertmacro UNIINSTALLER_MENU_KEY "${MODE}" "Software\Classes\${CLASS}\shellex\ContextMenuHandlers\Uniinstaller"
!macroend

!macro UNIINSTALLER_MENU_KEYS MODE
  !insertmacro UNIINSTALLER_MENU_DELETE "exefile" "${MODE}"
  !insertmacro UNIINSTALLER_MENU_DELETE "Directory" "${MODE}"
  !insertmacro UNIINSTALLER_MENU_DELETE "lnkfile" "${MODE}"
  !insertmacro UNIINSTALLER_HANDLER_DELETE "exefile" "${MODE}"
  !insertmacro UNIINSTALLER_HANDLER_DELETE "Directory" "${MODE}"
  !insertmacro UNIINSTALLER_MENU_KEY "${MODE}" "${MENU_COM}\InprocServer32"
!macroend

!macro UNIINSTALLER_MENU_CLEAR
  !insertmacro UNIINSTALLER_MENU_KEYS "remove"
  DeleteRegKey /ifempty HKCU "${MENU_COM}"
!macroend

!macro UNIINSTALLER_MENU_ERROR
  SetErrorLevel 2
  Abort "$INSTDIR\${MENU_MODULE}"
!macroend

; $2 holds the file. $3 receives the volume serial and the complete 128-bit
; FileIdInfo, or an empty string on failure. Never trust a reused path alone.
!macro UNIINSTALLER_MENU_FILE_ID
  StrCpy $3 ""
  System::Alloc 24
  Pop $6
  ${If} $6 <> 0
    System::Call 'kernel32::GetFileInformationByHandleEx(p r2, i 18, p r6, i 24) i.r0'
    ${If} $0 <> 0
      System::Call '*$6(l .r7, l .r8, l .r9)'
      StrCpy $3 "$7:$8:$9"
    ${EndIf}
    System::Free $6
  ${EndIf}
!macroend

; A mapped image cannot be deleted. Move just the verified handle to a
; unique temporary name on the same volume. No replacement is allowed.
; NSIS is a 32-bit process, so FILE_RENAME_INFO starts with three DWORDs.
Var MenuRetiredHandle
!macro UNIINSTALLER_MENU_RETIRE_IN DIR
  StrCpy $7 "${DIR}\UninstallerMenu-$6.tmp"
  StrLen $8 $7
  IntOp $8 $8 * 2
  System::Call '*(i 0, p 0, i r8, &w${NSIS_MAX_STRLEN} r7) p.r9'
  ${If} $9 <> 0
    IntOp $8 $8 + 14
    System::Call 'kernel32::SetFileInformationByHandle(p r2, i 22, p r9, i r8) i.r0'
    System::Free $9
  ${Else}
    StrCpy $0 0
  ${EndIf}
!macroend

!macro UNIINSTALLER_MENU_RETIRE
  System::Call 'ole32::CoCreateGuid(g .r6) i.r0'
  ${If} $0 = 0
    InitPluginsDir
    !insertmacro UNIINSTALLER_MENU_RETIRE_IN "$PLUGINSDIR"
    ${If} $0 = 0
      ; The installation can be on a different volume from the temp folder.
      !insertmacro UNIINSTALLER_MENU_RETIRE_IN "$INSTDIR"
    ${EndIf}
    ${If} $0 <> 0
      StrCpy $MenuRetiredHandle $2
    ${EndIf}
  ${Else}
    StrCpy $0 0
  ${EndIf}
!macroend

; Retry the very same object after the shell notification. Never reopen
; a filename for cleanup.
; // shortcut: a COM host holding the image beyond 5 s can leave a temp file.
; Revisit the wait if field reports show frequent prolonged holds.
!macro UNIINSTALLER_MENU_FINISH
  ${If} $MenuRetiredHandle != ""
    StrCpy $2 $MenuRetiredHandle
    StrCpy $1 50
    ${Do}
      System::Call 'kernel32::SetFileInformationByHandle(p r2, i 21, *i 3, i 4) i.r0'
      ${If} $0 <> 0
      ${OrIf} $1 = 0
        ${ExitDo}
      ${EndIf}
      Sleep 100
      IntOp $1 $1 - 1
    ${Loop}
    System::Call 'kernel32::CloseHandle(p r2)'
    StrCpy $MenuRetiredHandle ""
  ${EndIf}
!macroend

; Never delete a path obtained from the registry. The previous installer
; must own this exact name. Refuse directories, links and foreign files.
; Retire through the opened handle if Explorer still maps the old image.
; Do not stop a shell process or queue a privileged reboot action.
!macro UNIINSTALLER_MENU_UNLINK
  StrCpy $4 "$INSTDIR\${MENU_MODULE}"
  System::Call 'kernel32::GetFileAttributesW(w r4) i.r0 ?e'
  Pop $1
  ${If} $0 = -1
    ${If} $1 != 2
    ${AndIf} $1 != 3
      !insertmacro UNIINSTALLER_MENU_ERROR
    ${EndIf}
  ${Else}
    ClearErrors
    ReadRegStr $1 HKCU "${UNINSTKEY}" "MenuLibrary"
    IntOp $0 $0 & 0x410
    ${If} $0 <> 0
    ${OrIf} $1 != $4
      !insertmacro UNIINSTALLER_MENU_ERROR
    ${EndIf}
    ; DELETE | FILE_READ_ATTRIBUTES, share read/write/delete, OPEN_EXISTING, OPEN_REPARSE_POINT.
    System::Call 'kernel32::CreateFileW(w r4, i 0x10080, i 7, p 0, i 3, i 0x200000, p 0) p.r2'
    ${If} $2 = -1
      !insertmacro UNIINSTALLER_MENU_ERROR
    ${EndIf}
    ; FileAttributeTagInfo and FileIdInfo must describe the same handle
    ; we unlink. Leave a replacement alone. CopyFileW refuses a collision.
    System::Call 'kernel32::GetFileInformationByHandleEx(p r2, i 9, *l .r3, i 8) i.r0'
    IntOp $3 $3 & 0x410
    ${If} $0 <> 0
    ${AndIf} $3 = 0
      !insertmacro UNIINSTALLER_MENU_FILE_ID
      ReadRegStr $1 HKCU "${UNINSTKEY}" "MenuLibraryId"
      ${If} $3 != ""
      ${AndIf} $3 == $1
        ; FileDispositionInfoEx, DELETE | POSIX_SEMANTICS (Windows 11).
        System::Call 'kernel32::SetFileInformationByHandle(p r2, i 21, *i 3, i 4) i.r0 ?e'
        Pop $1
        ${If} $0 = 0
        ${AndIf} $1 = 5
          !insertmacro UNIINSTALLER_MENU_RETIRE
        ${EndIf}
      ${Else}
        StrCpy $0 1
      ${EndIf}
    ${Else}
      StrCpy $0 0
    ${EndIf}
    ${If} $MenuRetiredHandle == ""
      System::Call 'kernel32::CloseHandle(p r2)'
    ${EndIf}
    ${If} $0 = 0
      !insertmacro UNIINSTALLER_MENU_ERROR
    ${EndIf}
  ${EndIf}
!macroend

!macro UNIINSTALLER_MENU_INSTALL
  !if "${ARCH}" != "x64"
    !error "The classic Explorer handler requires x64"
  !endif
  !searchreplace MENU_SOURCE "${MAINBINARYSRCPATH}" "${MAINBINARYNAME}.exe" "${MENU_MODULE}"
  InitPluginsDir
  File "/oname=$PLUGINSDIR\${MENU_MODULE}" "${MENU_SOURCE}"
  !insertmacro UNIINSTALLER_MENU_KEYS "check"
  !insertmacro UNIINSTALLER_MENU_UNLINK
  ; An old offer must be unusable before a new image can occupy the path.
  !insertmacro UNIINSTALLER_MENU_CLEAR
  StrCpy $5 "$PLUGINSDIR\${MENU_MODULE}"
  System::Call 'kernel32::CopyFileW(w r5, w r4, i 1) i.r0'
  ${If} $0 = 0
    !insertmacro UNIINSTALLER_MENU_ERROR
  ${EndIf}
  System::Call 'kernel32::CreateFileW(w r4, i 0x80, i 7, p 0, i 3, i 0x200000, p 0) p.r2'
  ${If} $2 = -1
    !insertmacro UNIINSTALLER_MENU_ERROR
  ${EndIf}
  !insertmacro UNIINSTALLER_MENU_FILE_ID
  System::Call 'kernel32::CloseHandle(p r2)'
  ${If} $3 == ""
    !insertmacro UNIINSTALLER_MENU_ERROR
  ${EndIf}
  ClearErrors
  WriteRegStr HKCU "${UNINSTKEY}" "MenuLibrary" "$4"
  WriteRegStr HKCU "${UNINSTKEY}" "MenuLibraryId" "$3"
  ${If} ${Errors}
    !insertmacro UNIINSTALLER_MENU_ERROR
  ${EndIf}
!macroend

; Fresh install, manual upgrade and /UPDATE all write the keys (the path may have changed) unless the user turned the menu off.
!macro NSIS_HOOK_POSTINSTALL
  ; INSTALLMODE is defined after this file is included, so the check lives in the macro.
  !if "${INSTALLMODE}" != "currentUser"
    !error "hooks.nsh writes HKCU only"
  !endif
  ; Require either a missing marker or a nonzero REG_DWORD in the 64-bit
  ; view. A malformed or unreadable preference is not consent.
  System::Call 'advapi32::RegGetValueW(p 0x80000001, w "${MANUPRODUCTKEY}", w "ExplorerMenu", i 0x10010, p 0, *i .r0, *i 4) i.r1'
  ${If} $1 = 2
  ${OrIf} $1 = 3
    StrCpy $0 1
  ${ElseIf} $1 <> 0
    StrCpy $0 0
  ${EndIf}
  ${If} $0 <> 0
    ; A public location is usable as an app, but it may not supply code
    ; to other programs. A failed launch of the verifier is a hard error.
    SetOutPath "$PLUGINSDIR"
    File "/oname=$PLUGINSDIR\verify-menu.exe" "${MAINBINARYSRCPATH}"
    StrCpy $0 2
    ClearErrors
    ExecWait '"$PLUGINSDIR\verify-menu.exe" --check-menu-install "$INSTDIR\${MAINBINARYNAME}.exe"' $0
    ${If} ${Errors}
      !insertmacro UNIINSTALLER_MENU_ERROR
    ${EndIf}
    SetOutPath "$INSTDIR"
    ${If} $0 = 0
      ClearErrors
      !insertmacro UNIINSTALLER_MENU_WRITE "lnkfile"
      WriteRegStr HKCU "${MENU_COM}\InprocServer32" "" "$INSTDIR\${MENU_MODULE}"
      WriteRegStr HKCU "${MENU_COM}\InprocServer32" "ThreadingModel" "Apartment"
      !insertmacro UNIINSTALLER_HANDLER_WRITE "exefile"
      !insertmacro UNIINSTALLER_HANDLER_WRITE "Directory"
      ${If} ${Errors}
        !insertmacro UNIINSTALLER_MENU_CLEAR
        !insertmacro UNIINSTALLER_MENU_ERROR
      ${EndIf}
    ${ElseIf} $0 = 4
      DetailPrint "${MENU_MODULE} (4)"
    ${Else}
      !insertmacro UNIINSTALLER_MENU_ERROR
    ${EndIf}
  ${EndIf}
  ClearErrors
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  !insertmacro UNIINSTALLER_MENU_FINISH
!macroend

; The per-user AppContainer profile of the signature worker (roadmap 6b, docs/signatures.md) is removed with the program, but not by an update (the new version uses it
; at once). The exe is still on disk here; a failure is ignored (the profile is a few registry keys and an empty folder; a portable copy leaves it as well).
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    !insertmacro UNIINSTALLER_MENU_KEYS "check"
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --remove-sig-container'
  ${EndIf}
!macroend

; An update keeps the keys (the new install rewrites them); any other uninstall removes them. The marker is left alone.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
    ClearErrors
  ${EndIf}
  !insertmacro UNIINSTALLER_MENU_FINISH
!macroend

; Only consider ordinary links in real known folders. IsShortcutTarget is Tauri's
; read-only IShellLink check against the full path, also used by its uninstaller.
; Returns 1 for our link, 0 otherwise, -1 if the folder itself is unsafe.
!macro IsOwnedLink FOLDER NAME
  StrCpy $0 -1
  StrCpy $4 "${FOLDER}"
  System::Call 'kernel32::GetFileAttributesW(w r4) i.r1'
  IntOp $1 $1 & 0x410
  ${If} $1 = 0x10
    StrCpy $0 0
    StrCpy $4 "${FOLDER}\${NAME}.lnk"
    System::Call 'kernel32::GetFileAttributesW(w r4) i.r1'
    IntOp $1 $1 & 0x410
    ${If} $1 = 0
      !insertmacro IsShortcutTarget "${FOLDER}\${NAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
      Pop $0
    ${EndIf}
  ${EndIf}
!macroend

!macro InstallOwnedLink FOLDER
  ; An old link remains usable when the new name is taken. MoveFileW never replaces it.
  !insertmacro IsOwnedLink "${FOLDER}" "${INSTALLIDENTITY}"
  ${If} $0 = -1
    Return
  ${ElseIf} $0 = 1
    StrCpy $4 "${FOLDER}\${INSTALLIDENTITY}.lnk"
    StrCpy $5 "${FOLDER}\${PRODUCTNAME}.lnk"
    System::Call 'kernel32::MoveFileW(w r4, w r5) i.r0'
    Return
  ${EndIf}
  ; An update must not recreate links that the user removed.
  ${If} $UpdateMode = 1
  ${OrIf} $NoShortcutMode = 1
    Return
  ${EndIf}
  ; Build privately. CopyFileW with bFailIfExists also guards against a concurrent creator.
  InitPluginsDir
  ClearErrors
  CreateShortcut "$PLUGINSDIR\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  ${IfNot} ${Errors}
    !insertmacro SetLnkAppUserModelId "$PLUGINSDIR\${PRODUCTNAME}.lnk"
    StrCpy $4 "$PLUGINSDIR\${PRODUCTNAME}.lnk"
    StrCpy $5 "${FOLDER}\${PRODUCTNAME}.lnk"
    System::Call 'kernel32::CopyFileW(w r4, w r5, i 1) i.r0'
    Delete "$PLUGINSDIR\${PRODUCTNAME}.lnk"
  ${EndIf}
!macroend

!macro RemoveOwnedLink FOLDER NAME
  !insertmacro IsOwnedLink "${FOLDER}" "${NAME}"
  ${If} $0 = 1
    !insertmacro UnpinShortcut "${FOLDER}\${NAME}.lnk"
    Delete "${FOLDER}\${NAME}.lnk"
  ${EndIf}
!macroend
