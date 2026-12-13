; Uniinstaller lab test app: one script for every EXE scenario, lab/build.ps1 passes /D defines.
; Inert payload (a copy of whoami.exe), nothing is started, no network. Never run the result on the host.
Unicode true
!ifndef NAME
  !error "NAME is required"
!endif
!ifndef KEY
  !error "KEY is required"
!endif
!ifndef EXE
  !error "EXE is required"
!endif
!ifndef OUT
  !error "OUT is required"
!endif
!ifndef PAYLOAD
  !error "PAYLOAD is required"
!endif
!ifndef VERSION
  !define VERSION "1.0"
!endif
!ifndef REGKEY
  !define REGKEY "SOFTWARE\Lab Vendor\${NAME}"
!endif
!define ARP "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\${KEY}"
!define RUNKEY "SOFTWARE\Microsoft\Windows\CurrentVersion\Run"
!define APPPATHS "SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\${EXE}"
!define SHAREDDLLS "SOFTWARE\Microsoft\Windows\CurrentVersion\SharedDLLs"

Name "${NAME}"
OutFile "${OUT}"
SilentInstall silent
; shortcut: uninstallers are silent by design (no wizard to click), add a UI scenario if wizard uninstallers misbehave.
!ifdef UIUNINST
  ; The quiet-uninstall scenarios (docs/quiet.md): this uninstaller asks a question and shows a window unless it is started with /S.
  SilentUnInstall normal
  UninstPage instfiles
  AutoCloseWindow true
!else
  SilentUnInstall silent
!endif
!ifdef USER
  RequestExecutionLevel user
  InstallDir "$LOCALAPPDATA\Programs\${NAME}"
  !define HIVE HKCU
!else
  RequestExecutionLevel admin
  !ifdef DIR
    InstallDir "${DIR}"
  !else
    InstallDir "$PROGRAMFILES64\Lab Vendor\${NAME}"
  !endif
  !define HIVE HKLM
!endif

!macro Text path text
  FileOpen $9 "${path}" w
  FileWrite $9 "${text}"
  FileClose $9
!macroend

!macro Context
  SetRegView 64
  !ifndef USER
    SetShellVarContext all
  !endif
!macroend

Section
  !insertmacro Context
  SetOutPath "$INSTDIR"
  File "/oname=${EXE}" "${PAYLOAD}"
!ifndef NOARP
  ; NOARP: a portable-style drop with no uninstaller and no Uninstall entry (forced-removal scenarios).
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr ${HIVE} "${ARP}" "DisplayName" "${NAME}"
  WriteRegStr ${HIVE} "${ARP}" "DisplayVersion" "${VERSION}"
  WriteRegStr ${HIVE} "${ARP}" "Publisher" "Lab Vendor"
!ifndef TRAIL
  WriteRegStr ${HIVE} "${ARP}" "InstallLocation" "$INSTDIR"
!endif
  WriteRegStr ${HIVE} "${ARP}" "DisplayIcon" "$INSTDIR\${EXE}"
!ifdef ASKUNINST
  ; An uninstaller of no known kind (lab/apps/labask.cs): the product must run it with its own window and never quietly.
  SetOutPath "$INSTDIR"
  File "/oname=labask.exe" "${ASKEXE}"
  WriteRegStr ${HIVE} "${ARP}" "UninstallString" '"$INSTDIR\labask.exe"'
!else
  WriteRegStr ${HIVE} "${ARP}" "UninstallString" '"$INSTDIR\uninstall.exe"'
!endif
  WriteRegDWORD ${HIVE} "${ARP}" "NoModify" 1
  WriteRegDWORD ${HIVE} "${ARP}" "NoRepair" 1
!ifdef HIDDEN
  ; Hides the entry from Apps & Features, as runtime components and unwanted software do.
  WriteRegDWORD ${HIVE} "${ARP}" "SystemComponent" 1
!endif
!endif
  WriteRegStr ${HIVE} "${RUNKEY}" "${KEY}" '"$INSTDIR\${EXE}" /tray'
  WriteRegStr ${HIVE} "${APPPATHS}" "" "$INSTDIR\${EXE}"
  WriteRegStr ${HIVE} "${REGKEY}" "InstallDir" "$INSTDIR"
  CreateDirectory "$SMPROGRAMS\Lab Vendor"
  CreateShortCut "$SMPROGRAMS\Lab Vendor\${NAME}.lnk" "$INSTDIR\${EXE}"
  CreateShortCut "$DESKTOP\${NAME}.lnk" "$INSTDIR\${EXE}"
  SetShellVarContext current
  CreateDirectory "$APPDATA\Lab Vendor\${NAME}"
  !insertmacro Text "$APPDATA\Lab Vendor\${NAME}\settings.ini" "[lab]"
!ifdef DOCS
  CreateDirectory "$INSTDIR\My Work"
  !insertmacro Text "$INSTDIR\My Work\report.docx" "user document"
  CreateDirectory "$INSTDIR\Saves"
  !insertmacro Text "$INSTDIR\Saves\slot1.sav" "user save"
  CreateDirectory "$INSTDIR\logs"
  !insertmacro Text "$INSTDIR\logs\today.log" "log"
  !insertmacro Text "$INSTDIR\app.log" "log"
!endif
!ifdef JUNCTION
  CreateDirectory "C:\LabOutside"
  !insertmacro Text "C:\LabOutside\keep.txt" "outside the install dir, must survive"
  nsExec::Exec '"$SYSDIR\cmd.exe" /c mklink /J "$INSTDIR\link-out" "C:\LabOutside"'
  Pop $0
!endif
!ifdef LINKS
  CreateDirectory "$SMPROGRAMS\${NAME}"
  StrCpy $1 1
  lab_links:
    CreateShortCut "$SMPROGRAMS\${NAME}\Tool $1.lnk" "$INSTDIR\${EXE}"
    IntOp $1 $1 + 1
    IntCmp $1 12 lab_links lab_links
!endif
!ifdef SERVICE
  nsExec::Exec '"$SYSDIR\sc.exe" create LabSvcTool binPath= "\"$INSTDIR\${EXE}\"" start= demand'
  Pop $0
  nsExec::Exec '"$SYSDIR\schtasks.exe" /create /f /tn "Lab Vendor\${NAME} Update" /tr "\"$INSTDIR\${EXE}\"" /sc onlogon'
  Pop $0
  WriteRegStr HKLM "SOFTWARE\Classes\.labsvc" "" "LabSvcTool.File"
  ; REG_EXPAND_SZ with %ProgramFiles%: the lab proves that the system and process expansions agree and that the restore keeps the type
  WriteRegExpandStr HKLM "SOFTWARE\Classes\LabSvcTool.File\shell\open\command" "" '"%ProgramFiles%\Lab Vendor\${NAME}\${EXE}" "%1"'
  ; Firewall rules (docs/firewall.md): two of the "Query User" shape (the id is Name, fixed here so the scenario knows it), one made by netsh (random id,
  ; Name "Lab Svc Tool") and one control with the same display name for a file of another folder, which must survive.
  nsExec::Exec `powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "New-NetFirewallRule -Name 'TCP Query User{4D1B3A10-0000-4000-8000-00000000F001}$INSTDIR\${EXE}' -DisplayName '${EXE}' -Direction Inbound -Action Allow -Profile Public -EdgeTraversalPolicy DeferToUser -Protocol TCP -Program '$INSTDIR\${EXE}'"`
  Pop $0
  nsExec::Exec `powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "New-NetFirewallRule -Name 'UDP Query User{4D1B3A10-0000-4000-8000-00000000F002}$INSTDIR\${EXE}' -DisplayName '${EXE}' -Direction Inbound -Action Allow -Profile Public -EdgeTraversalPolicy DeferToUser -Protocol UDP -Program '$INSTDIR\${EXE}'"`
  Pop $0
  ; The three Zoom shapes (docs/firewall.md, local port lists and ranges): TCP with a list and a range, UDP with one range, UDP with a list, a range and a port
  ; inside the range (Zoom's airhost.exe holds 8888 next to 7200-17210). Fixed ids; the port lists are quoted so PowerShell passes an array.
  nsExec::Exec `powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "New-NetFirewallRule -Name 'LabPorts{4D1B3A10-0000-4000-8000-00000000F003}' -DisplayName '${EXE}' -Direction Inbound -Action Allow -Profile Public -Protocol TCP -LocalPort '5000','7000','7200-7210' -Program '$INSTDIR\${EXE}'"`
  Pop $0
  nsExec::Exec `powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "New-NetFirewallRule -Name 'LabRange{4D1B3A10-0000-4000-8000-00000000F004}' -DisplayName '${EXE}' -Direction Inbound -Action Allow -Profile Public -Protocol UDP -LocalPort '7300-7310' -Program '$INSTDIR\${EXE}'"`
  Pop $0
  nsExec::Exec `powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "New-NetFirewallRule -Name 'LabMix{4D1B3A10-0000-4000-8000-00000000F005}' -DisplayName '${EXE}' -Direction Inbound -Action Allow -Profile Public -Protocol UDP -LocalPort '5353','7400-7410','7405' -Program '$INSTDIR\${EXE}'"`
  Pop $0
  nsExec::Exec '"$SYSDIR\netsh.exe" advfirewall firewall add rule name="Lab Svc Tool" dir=in action=allow program="$INSTDIR\${EXE}" protocol=TCP'
  Pop $0
  nsExec::Exec `powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "New-NetFirewallRule -Name 'LabControl TCP' -DisplayName 'Lab Svc Tool' -Direction Inbound -Action Allow -Protocol TCP -Program 'C:\LabControl\control.exe'"`
  Pop $0
!endif
!ifdef FOLDERS
  ; Task folders (docs/services.md item 8): a second task of the program alone in its own folder (the guest gives that folder a custom DACL after the install),
  ; and a control task of no program of ours in the program's own task folder, which must keep that folder.
  nsExec::Exec '"$SYSDIR\schtasks.exe" /create /f /tn "Lab Vendor Solo\${NAME} Solo Update" /tr "\"$INSTDIR\${EXE}\"" /sc onlogon'
  Pop $0
  nsExec::Exec '"$SYSDIR\schtasks.exe" /create /f /tn "Lab Vendor\Lab Control Task" /tr "$SYSDIR\whoami.exe" /sc onlogon'
  Pop $0
!endif
!ifdef STARTUP
  ; Startup manager places (docs/startup.md), next to the SERVICE ones (the HKLM Run value ${KEY} and the logon task are written above and by SERVICE):
  ; a 32-bit Run value, a Run value of the current user, a common Startup shortcut, a Run value whose file is not there, a delayed-auto service.
  SetRegView 32
  WriteRegStr HKLM "${RUNKEY}" "${KEY}32" '"$INSTDIR\${EXE}" /tray32'
  SetRegView 64
  WriteRegStr HKCU "${RUNKEY}" "${KEY}User" '"$INSTDIR\${EXE}" /trayuser'
  WriteRegStr HKLM "${RUNKEY}" "LabGone" '"C:\LabGone\gone.exe" /tray'
  SetShellVarContext all
  CreateShortCut "$SMSTARTUP\Lab Startup.lnk" "$INSTDIR\${EXE}"
  SetShellVarContext current
  nsExec::Exec '"$SYSDIR\sc.exe" config LabSvcTool start= delayed-auto'
  Pop $0
!endif
!ifdef BROWSER
  ; Browser extensions (docs/browser-extensions.md). A = the id with a local crx, B = an update_url id, C = an id the app's host also names but another program
  ; owns, D = another program's own id. Chrome ids are 32 letters a to p. The app's host manifest names A, B and C and the Firefox id lab@labvendor.test.
  SetOutPath "$INSTDIR"
  File "/oname=ext.crx" "${PAYLOAD}"
  File "/oname=labhost.exe" "${PAYLOAD}"
  FileOpen $9 "$INSTDIR\host.json" w
  FileWrite $9 '{"name":"com.labvendor.host","description":"lab","path":"labhost.exe","type":"stdio","allowed_origins":["chrome-extension://abcdefghijklmnopabcdefghijklmnop/","chrome-extension://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb/","chrome-extension://cccccccccccccccccccccccccccccccc/"],"allowed_extensions":["lab@labvendor.test"]}'
  FileClose $9
  WriteRegStr HKLM "SOFTWARE\Google\Chrome\Extensions\abcdefghijklmnopabcdefghijklmnop" "path" "$INSTDIR\ext.crx"
  WriteRegStr HKLM "SOFTWARE\Google\Chrome\Extensions\abcdefghijklmnopabcdefghijklmnop" "version" "1.0"
  WriteRegStr HKLM "SOFTWARE\Google\Chrome\Extensions\bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb" "update_url" "https://clients2.google.com/service/update2/crx"
  WriteRegStr HKLM "SOFTWARE\Policies\Google\Chrome\ExtensionInstallForcelist" "2" "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb;https://clients2.google.com/service/update2/crx"
  WriteRegStr HKLM "SOFTWARE\Policies\Microsoft\Edge\ExtensionInstallForcelist" "1" "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb;https://edge.microsoft.com/extensionwebstorebase/v1/crx"
  WriteRegStr HKCU "Software\Google\Chrome\NativeMessagingHosts\com.labvendor.host" "" "$INSTDIR\host.json"
  WriteRegStr HKLM "SOFTWARE\Microsoft\Edge\NativeMessagingHosts\com.labvendor.host" "" "$INSTDIR\host.json"
  WriteRegStr HKLM "SOFTWARE\Mozilla\NativeMessagingHosts\com.labvendor.host" "" "$INSTDIR\host.json"
  WriteRegStr HKCU "Software\Mozilla\Firefox\Extensions" "lab@labvendor.test" "$INSTDIR\ext.crx"
  SetRegView 32
  WriteRegStr HKLM "SOFTWARE\Microsoft\Edge\Extensions\bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb" "update_url" "https://edge.microsoft.com/extensionwebstorebase/v1/crx"
  SetRegView 64
  ; The other program (controls): a host manifest in ProgramData that names C, its Chrome extension key for C, and its Chrome host key.
  CreateDirectory "C:\ProgramData\Other Vendor"
  FileOpen $9 "C:\ProgramData\Other Vendor\host-other.json" w
  FileWrite $9 '{"name":"com.othervendor.host","description":"other","path":"C:\\Windows\\System32\\whoami.exe","type":"stdio","allowed_origins":["chrome-extension://cccccccccccccccccccccccccccccccc/"]}'
  FileClose $9
  WriteRegStr HKLM "SOFTWARE\Google\Chrome\NativeMessagingHosts\com.othervendor.host" "" "C:\ProgramData\Other Vendor\host-other.json"
  WriteRegStr HKLM "SOFTWARE\Google\Chrome\Extensions\cccccccccccccccccccccccccccccccc" "update_url" "https://clients2.google.com/service/update2/crx"
!endif
!ifdef SHARED_DLL
  SetOutPath "$COMMONFILES64\Lab Vendor"
  File "/oname=labshared.dll" "${PAYLOAD}"
  ReadRegDWORD $0 HKLM "${SHAREDDLLS}" "$COMMONFILES64\Lab Vendor\labshared.dll"
  IntOp $0 $0 + 1
  WriteRegDWORD HKLM "${SHAREDDLLS}" "$COMMONFILES64\Lab Vendor\labshared.dll" $0
  SetOutPath "$INSTDIR"
!endif
!ifdef EDITOR
  CreateDirectory "$APPDATA\Lab Vendor\Lab Editor"
  !insertmacro Text "$APPDATA\Lab Vendor\Lab Editor\settings-${KEY}.ini" "[${KEY}]"
  WriteRegStr HKCU "Software\Lab Vendor\Lab Editor" "${KEY}" "1"
!endif
!ifdef MODIFY
  ; Points values that exist before the install (scenario before_install) at this program: the trace records them as Modified.
  WriteRegStr HKCU "Software\Lab Shared" "Handler" "$INSTDIR\${EXE}"
  WriteRegStr HKLM "SOFTWARE\Lab Shared" "Handler" "$INSTDIR\${EXE}"
!endif
!ifdef TRAIL
  ; Electron-style registry traces (measured on the owner's machine after real uninstalls, 2026-12-07): its own URL protocol, a taken-over
  ; ssh protocol, a file type, Electron's userData folder, files the uninstaller misses, and usage traces Windows writes after a first run.
  CreateDirectory "$INSTDIR\resources"
  !insertmacro Text "$INSTDIR\resources\app.asar" "asar"
  CreateDirectory "$INSTDIR\locales"
  !insertmacro Text "$INSTDIR\locales\en-US.pak" "pak"
  CreateDirectory "$APPDATA\${NAME}\Cache"
  !insertmacro Text "$APPDATA\${NAME}\Local State" "{}"
  !insertmacro Text "$APPDATA\${NAME}\Cache\data_0" "cache"
  WriteRegStr HKCU "Software\Classes\labtrail" "" "URL:labtrail"
  WriteRegStr HKCU "Software\Classes\labtrail" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\labtrail\DefaultIcon" "" '"$INSTDIR\${EXE}",1'
  WriteRegStr HKCU "Software\Classes\labtrail\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
  WriteRegStr HKCU "Software\Classes\ssh" "" "URL:ssh"
  WriteRegStr HKCU "Software\Classes\ssh" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\ssh\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
  WriteRegStr HKCU "Software\Classes\.labtrail" "" "LabTrail.File"
  WriteRegStr HKCU "Software\Classes\LabTrail.File\DefaultIcon" "" '"$INSTDIR\${EXE}",0'
  WriteRegStr HKCU "Software\Classes\LabTrail.File\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
  WriteRegStr HKCU "Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache" "$INSTDIR\${EXE}.FriendlyAppName" "${NAME}"
  WriteRegStr HKCU "Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache" "$INSTDIR\${EXE}.ApplicationCompany" "Lab Vendor"
  WriteRegBin HKCU "Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store" "$INSTDIR\${EXE}" 534143500000
  ; Controls that must survive: a MuiCache value of a file outside the program, and a protocol key with no shell (a package's shape).
  WriteRegStr HKCU "Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache" "C:\LabControl\control.exe.FriendlyAppName" "Lab Control"
  WriteRegStr HKCU "Software\Classes\labcontrolproto" "" "URL:labcontrolproto"
  WriteRegStr HKCU "Software\Classes\labcontrolproto" "URL Protocol" ""
  ; Application IDs (roadmap 13a, docs/usage-traces.md): the program's own ID LabVendor.LabTrail in every place Windows keeps one, an ID shared with another
  ; program's link (LabVendor.Shared), a Microsoft-looking ID (Microsoft.LabTrail) and a foreign ID (LabControl.Other). NSIS writes them, so this proves the plumbing
  ; (real shortcut property stores, real hives, apply and restore), not how Windows writes them; run.ps1 sets the IDs of the links (the scenario's after_install).
  ; There is no InstallLocation under TRAIL: the folder comes from the uninstaller and the icon beside it.
  CreateShortCut "$SMPROGRAMS\Lab Vendor\${NAME} Help.lnk" "$INSTDIR\${EXE}"
  CreateShortCut "$SMPROGRAMS\Lab Control.lnk" "C:\LabControl\control.exe"
  !define TILES "Software\Microsoft\Windows\CurrentVersion\Start\TileProperties"
  !define FUSE "Software\Microsoft\Windows\CurrentVersion\Explorer\FeatureUsage"
  !define NOTIF "Software\Microsoft\Windows\CurrentVersion\Notifications\Settings"
  WriteRegDWORD HKCU "${TILES}\W~LabVendor.LabTrail" "Category" 2
  WriteRegDWORD HKCU "${TILES}\W~LabVendor.Shared" "Category" 2
  WriteRegDWORD HKCU "${TILES}\W~Microsoft.LabTrail" "Category" 2
  WriteRegDWORD HKCU "${TILES}\W~LabControl.Other" "Category" 2
  WriteRegDWORD HKCU "${TILES}\W~$INSTDIR" "Category" 3
  WriteRegDWORD HKCU "${TILES}\W~$INSTDIR\${EXE}" "Category" 3
  WriteRegDWORD HKCU "${FUSE}\AppSwitched" "LabVendor.LabTrail" 4
  WriteRegDWORD HKCU "${FUSE}\AppSwitched" "LabVendor.Shared" 4
  WriteRegDWORD HKCU "${FUSE}\AppSwitched" "Microsoft.LabTrail" 4
  WriteRegDWORD HKCU "${FUSE}\AppSwitched" "LabControl.Other" 4
  WriteRegDWORD HKCU "${FUSE}\AppSwitched" "$INSTDIR\${EXE}" 2
  WriteRegDWORD HKCU "${FUSE}\AppSwitched" "electron.app.labtrail" 2
  WriteRegDWORD HKCU "${FUSE}\ShowJumpView" "LabVendor.LabTrail" 1
  ; UserAssist names are ROT13: YnoIraqbe.YnoGenvy is LabVendor.LabTrail
  WriteRegBin HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\Count" "YnoIraqbe.YnoGenvy" 0000000001000000
  WriteRegDWORD HKCU "${NOTIF}\LabVendor.LabTrail" "ShowInActionCenter" 1
  WriteRegDWORD HKCU "${NOTIF}\$INSTDIR" "Enabled" 1
  WriteRegDWORD HKCU "${NOTIF}\$INSTDIR\${EXE}" "Enabled" 1
  WriteRegStr HKCU "Software\Classes\AppUserModelId\LabVendor.LabTrail" "DisplayName" "${NAME}"
!endif
!ifdef BACKGROUND
  ; Stands in for a background writer during the trace (the trace cannot tell writers apart): unrelated to this program,
  ; so the product must neither preselect it nor offer a revert.
  SetOutPath "$PROGRAMFILES32\Other Updater"
  File "/oname=update.dat" "${PAYLOAD}"
  SetOutPath "$INSTDIR"
  SetRegView 32
  WriteRegStr HKLM "SOFTWARE\Other Vendor\Updater" "LastCheck" "2026-11-18"
  SetRegView 64
!endif
SectionEnd

!ifdef UIUNINST
Function un.onInit
  MessageBox MB_YESNO "Remove ${NAME}?" /SD IDYES IDYES lab_go
  Abort
  lab_go:
FunctionEnd
!endif

!ifndef NOARP
Section "Uninstall"
  ; Deliberately incomplete like many real uninstallers: leaves the desktop shortcut, Run value, App Paths,
  ; vendor key, settings and every flag-specific object (service, task, association, documents, links).
  !insertmacro Context
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\uninstall.exe"
!ifdef BROWSER
  ; The uninstaller removes the host and its manifest but, like many, not the registry entries that point at them.
  Delete "$INSTDIR\host.json"
  Delete "$INSTDIR\labhost.exe"
!endif
  Delete "$SMPROGRAMS\Lab Vendor\${NAME}.lnk"
  RMDir "$SMPROGRAMS\Lab Vendor"
!ifdef SHARED_DLL
  ReadRegDWORD $0 HKLM "${SHAREDDLLS}" "$COMMONFILES64\Lab Vendor\labshared.dll"
  IntOp $0 $0 - 1
  WriteRegDWORD HKLM "${SHAREDDLLS}" "$COMMONFILES64\Lab Vendor\labshared.dll" $0
!endif
  DeleteRegKey ${HIVE} "${ARP}"
  RMDir "$INSTDIR"
SectionEnd
!endif
