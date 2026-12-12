;Inno Setup test app for the log-evidence scenario inno-keep (docs/inno.md): per machine (the log lies in Program Files, so its writers are administrators only),
;inert payload, files outside the program's folder in the user's AppData and in ProgramData, a vendor folder that is not named like the publisher, a shared
;file, and an [UninstallDelete] folder. Built by lab/build.ps1 with /DPayload=<exe> /O<dir>; never run on the host. Keep this file ASCII-only.
[Setup]
AppId=com.labvendor.innokeep
AppName=Lab Inno Keep
AppVersion=1.0
AppPublisher=Lab Vendor
UninstallDisplayName=Lab Inno Keep
DefaultDirName={autopf}\Lab Vendor\Lab Inno Keep
DisableProgramGroupPage=yes
DisableDirPage=yes
DisableReadyPage=yes
PrivilegesRequired=admin
ArchitecturesInstallIn64BitMode=x64compatible
OutputBaseFilename=labinnokeep
Compression=none
Uninstallable=yes

[Files]
Source: "{#Payload}"; DestDir: "{app}"; DestName: "labinnokeep.exe"
Source: "{#Payload}"; DestDir: "{userappdata}\com.labvendor.innokeep\layouts"; DestName: "a.json"
Source: "{#Payload}"; DestDir: "{commonappdata}\LIK Runtime"; DestName: "seed.dat"
Source: "{#Payload}"; DestDir: "{commonappdata}\LabV\Keep"; DestName: "k.dat"
Source: "{#Payload}"; DestDir: "{commonappdata}\LabV Shared"; DestName: "shared.dll"; Flags: sharedfile

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\LIK Cache"
