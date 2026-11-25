# Runs in the Windows Sandbox guest as a second local account (lab/guest/run.ps1, scenario key otherUsers): writes what a per-machine program
# would have left for this user, then stays signed in for -Stay seconds so the user's hive stays loaded. Keep this file ASCII-only.
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Ready, [int]$Stay = 0)
$ErrorActionPreference = 'Stop'
$dir = Join-Path $env:APPDATA 'Lab Vendor\Lab Machine'
New-Item $dir -ItemType Directory -Force | Out-Null
Set-Content (Join-Path $dir 'settings.ini') '[lab]'
if ($Stay -gt 0) {
    $cu = [Microsoft.Win32.Registry]::CurrentUser
    $key = $cu.CreateSubKey('Software\Lab Vendor\Lab Machine')
    $key.SetValue('InstallDir', (Split-Path $Exe -Parent))
    $key.Close()
    $run = $cu.CreateSubKey('Software\Microsoft\Windows\CurrentVersion\Run')
    $run.SetValue('LabMachineUser', "`"$Exe`" /tray")
    $run.Close()
}
[Security.Principal.WindowsIdentity]::GetCurrent().User.Value | Set-Content $Ready
Start-Sleep $Stay
