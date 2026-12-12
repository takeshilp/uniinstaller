;Inno Setup test app for the quiet-uninstall scenarios (docs/quiet.md) and the per-user log scenario inno-user (docs/inno.md): per user, inert payload, no tasks, no wizard pages. Built by lab/build.ps1 with
;/DPayload=<exe> /O<dir>; never run on the host. Keep this file ASCII-only.
[Setup]
AppId={{6C1A0B52-3D4E-4F60-9A71-0B2C3D4E5F31}
AppName=Lab Inno
AppVersion=1.0
AppPublisher=Lab Vendor
UninstallDisplayName=Lab Inno
DefaultDirName={localappdata}\Programs\Lab Inno
DisableProgramGroupPage=yes
DisableDirPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
OutputBaseFilename=labinno
Compression=none
Uninstallable=yes

[Files]
Source: "{#Payload}"; DestDir: "{app}"; DestName: "labinno.exe"
Source: "{#Payload}"; DestDir: "{userappdata}\Lab Inno\data"; DestName: "d.dat"
