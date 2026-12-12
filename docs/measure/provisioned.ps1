# Read-only measuring script for roadmap row 3a2 (docs/provisioned.md). Run it elevated by hand (Windows PowerShell 5.1); it writes nothing, provisions nothing and removes nothing.
# It prints what Windows returns for the provisioned packages, so the notes in docs/provisioned.md ("who has the package") can be settled:
#   1. the build number and the state of the 'Pre-staged app cleanup' task;
#   2. the key names under AppxAllUserStore\Applications beside Windows' own list (FindProvisionedPackages), by name and by family;
#   3. for Microsoft.MicrosoftOfficeHub and one installed bundle: FindPackagesByPackageFamilyName (all users) and FindUsers per returned full name, IsBundle and SignatureKind.
# Keep this file ASCII-only.
$ErrorActionPreference = 'Continue'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
[void][Windows.Management.Deployment.PackageManager, Windows.Management.Deployment, ContentType = WindowsRuntime]
$pm = New-Object Windows.Management.Deployment.PackageManager
$elevated = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
"elevated: $elevated"
"build: $([Environment]::OSVersion.Version)"
try { $t = Get-ScheduledTask -TaskPath '\Microsoft\Windows\AppxDeploymentClient\' -TaskName 'Pre-staged app cleanup' -ErrorAction Stop; "cleanup task: $($t.State)" } catch { "cleanup task: missing ($($_.Exception.Message))" }

$store = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry64').OpenSubKey('SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore')
$keys = @($store.OpenSubKey('Applications').GetSubKeyNames() | Sort-Object)
$famOf = { param($full) $p = $full -split '_'; "$($p[0])_$($p[-1])" }
"Applications keys: $($keys.Count)"
try {
    $found = @($pm.FindProvisionedPackages())
    "FindProvisionedPackages: $($found.Count)"
    $foundFull = @($found | ForEach-Object { $_.Id.FullName })
    $byName = @($keys | Where-Object { $foundFull -contains $_ }).Count
    $byFam = @($keys | Where-Object { $f = & $famOf $_; @($foundFull | Where-Object { (& $famOf $_) -eq $f }).Count -gt 0 }).Count
    "keys with the same full name in Windows' list: $byName of $($keys.Count); with the same family: $byFam"
    foreach ($k in $keys | Where-Object { $foundFull -notcontains $_ }) { $f = & $famOf $k; "  key name not in the list: $k (family match: $(@($foundFull | Where-Object { (& $famOf $_) -eq $f }) -join ', '))" }
} catch { "FindProvisionedPackages failed: $($_.Exception.Message)" }

function Show-Family([string]$Name) {
    "--- $Name"
    $fam = @($keys | Where-Object { $_ -like "$Name`_*" })[0]
    if (-not $fam) { "  no Applications key"; return }
    $family = & $famOf $fam
    "  Applications key: $fam"
    try {
        foreach ($p in @($pm.FindPackagesByPackageFamilyName($family))) {
            $users = @($pm.FindUsers($p.Id.FullName) | ForEach-Object { "$($_.InstallState)" })
            "  all-users package: $($p.Id.FullName) | IsBundle $($p.IsBundle) | Signature $($p.SignatureKind) | users: $($users -join ',')"
        }
    } catch { "  all-users find failed: $($_.Exception.Message)" }
    try {
        $main = @(Get-AppxPackage -AllUsers -Name $Name)
        foreach ($m in $main) { "  Get-AppxPackage -AllUsers: $($m.PackageFullName) | users $(@($m.PackageUserInformation | ForEach-Object { [string]$_.InstallState }) -join ',')" }
    } catch { "  Get-AppxPackage failed: $($_.Exception.Message)" }
}
Show-Family 'Microsoft.MicrosoftOfficeHub'
Show-Family 'Microsoft.Paint'
$store.Close()
