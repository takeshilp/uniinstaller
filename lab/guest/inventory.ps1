# Independent inventory for the lab (does not use the product's scanner). Read-only. Keep this file ASCII-only.
# One TSV line per object: <kind>`t<id>`t<fingerprint>. kind: d dir, f file, l link, k key, v value, e error.
# Ids use the product's target_key form in lowercase: path:<full path>, key:<hive><view>:<path>, value:<key>|<name>.
# shortcut: scoped roots, depth-1 names for Classes and Services plus the full keys of the lab Classes keys (.labsvc, LabSvcTool.File; HKCU labtrail, ssh, .labtrail, LabTrail.File; a
# lab* prefix would catch Windows keys such as label) and of third-party services (image under {PF}/{PF86}/{PD}, no Windows*/Microsoft*
# folder), tasks outside \Microsoft through the API, size|mtime for files; widen when a scenario needs more.
# A running service, a custom security descriptor and password tasks are not exercised (the payload is not a service binary).
$script:LabFamilies = @()   # the data folders of the lab packages (scenario key msix) are listed one by one: %LOCALAPPDATA%\Packages itself is skipped
$script:Sha = [Security.Cryptography.SHA256]::Create()
function Get-Hash([string]$s) { -join ($script:Sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($s))[0..7] | ForEach-Object { $_.ToString('x2') }) }

function Get-LabTokens {
    $f = { param($n) [Environment]::GetFolderPath($n) }
    [ordered]@{
        PF = $env:ProgramFiles; PF86 = ${env:ProgramFiles(x86)}; CF = $env:CommonProgramFiles; PD = $env:ProgramData
        APPDATA = $env:APPDATA; LOCALAPPDATA = $env:LOCALAPPDATA
        DESKTOP = & $f 'Desktop'; PUBDESKTOP = & $f 'CommonDesktopDirectory'
        PROGRAMS = & $f 'Programs'; COMMONPROGRAMS = & $f 'CommonPrograms'; DOCS = & $f 'MyDocuments'
        TASKS = "$env:SystemRoot\System32\Tasks"; SCOOP = "$env:USERPROFILE\scoop"
    }
}

function Add-Files([string]$Root, [string[]]$Skip, $Lines) {
    if (-not (Test-Path -LiteralPath $Root)) { return }
    $stack = New-Object 'System.Collections.Generic.Stack[string]'
    $stack.Push($Root)
    $Lines.Add("d`tpath:$($Root.ToLower())`t")
    while ($stack.Count -gt 0) {
        $dir = $stack.Pop()
        try { $items = (New-Object IO.DirectoryInfo $dir).GetFileSystemInfos() }
        catch { $Lines.Add("e`tpath:$($dir.ToLower())`t$($_.Exception.GetType().Name)"); continue }
        foreach ($i in $items) {
            $p = $i.FullName.ToLower()
            if ($Skip -contains $p) { continue }
            if ($i.Attributes -band [IO.FileAttributes]::ReparsePoint) {
                $target = (Get-Item -LiteralPath $i.FullName -Force).Target -join ';'
                $Lines.Add("l`tpath:$p`t$($target.ToLower())")
            } elseif ($i -is [IO.DirectoryInfo]) {
                $Lines.Add("d`tpath:$p`t"); $stack.Push($i.FullName)
            } else {
                $Lines.Add("f`tpath:$p`t$($i.Length)|$($i.LastWriteTimeUtc.Ticks)")
            }
        }
    }
}

function Add-Reg([string]$Hive, [string]$View, [string]$Path, [string[]]$Skip, [bool]$NamesOnly, $Lines) {
    $h = if ($Hive -eq 'hklm') { [Microsoft.Win32.RegistryHive]::LocalMachine } else { [Microsoft.Win32.RegistryHive]::CurrentUser }
    $v = if ($View -eq '32') { [Microsoft.Win32.RegistryView]::Registry32 } else { [Microsoft.Win32.RegistryView]::Registry64 }
    $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey($h, $v)
    $pre = "$Hive$View"
    $stack = New-Object 'System.Collections.Generic.Stack[string]'
    $stack.Push($Path)
    while ($stack.Count -gt 0) {
        $kp = $stack.Pop(); $id = $kp.ToLower()
        try { $k = $base.OpenSubKey($kp) } catch { $Lines.Add("e`tkey:${pre}:$id`t$($_.Exception.GetType().Name)"); continue }
        if ($null -eq $k) { continue }
        $Lines.Add("k`tkey:${pre}:$id`t")
        if ($NamesOnly) {
            foreach ($s in $k.GetSubKeyNames()) { $Lines.Add("k`tkey:${pre}:$id\$($s.ToLower())`t") }
        } else {
            foreach ($n in $k.GetValueNames()) {
                $data = $k.GetValue($n, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
                $text = if ($data -is [byte[]]) { [BitConverter]::ToString($data) } elseif ($data -is [string[]]) { $data -join "`n" } else { "$data" }
                $Lines.Add("v`tvalue:${pre}:$id|$($n.ToLower())`t$($k.GetValueKind($n))|$(Get-Hash $text)")
            }
            foreach ($s in $k.GetSubKeyNames()) { $c = "$kp\$s"; if ($Skip -notcontains $c.ToLower()) { $stack.Push($c) } }
        }
        $k.Close()
    }
}

# Usage-trace keys of HKCU hold values of every program Windows ever ran: only the values naming a lab install folder are listed.
function Add-LabValues([string]$Path, $Lines) {
    $k = [Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::CurrentUser, [Microsoft.Win32.RegistryView]::Registry64).OpenSubKey($Path)
    if ($null -eq $k) { return }
    foreach ($n in $k.GetValueNames()) {
        if ($n.ToLower() -notlike '*\lab trail\*' -and $n.ToLower() -notlike '*\labcontrol\*') { continue }
        $data = $k.GetValue($n, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        $text = if ($data -is [byte[]]) { [BitConverter]::ToString($data) } else { "$data" }
        $Lines.Add("v`tvalue:hkcu64:$($Path.ToLower())|$($n.ToLower())`t$($k.GetValueKind($n))|$(Get-Hash $text)")
    }
    $k.Close()
}

# Roadmap 13a (docs/usage-traces.md): the names of the lab application IDs (LabVendor.*, LabControl.*, Microsoft.LabTrail, electron.app.labtrail) and the lab install folder, in the
# FeatureUsage subkeys and in UserAssist (ROT13 names, decoded here). Windows' own entries of the same places are not listed; an entry Start writes by itself in the guest after
# set-aumid is listed only when its name matches, which is the point of the filter.
function Get-Rot13([string]$s) { -join ($s.ToCharArray() | ForEach-Object { if ($_ -cmatch '[a-z]') { [char]((([int]$_ - 97 + 13) % 26) + 97) } elseif ($_ -cmatch '[A-Z]') { [char]((([int]$_ - 65 + 13) % 26) + 65) } else { $_ } }) }
function Test-LabId([string]$n) { $l = $n.ToLower(); $l.StartsWith('labvendor.') -or $l.StartsWith('labcontrol.') -or $l.StartsWith('microsoft.labtrail') -or $l.StartsWith('electron.app.labtrail') -or $l.Contains('\lab trail\') }
function Add-LabNamed([string]$Path, [bool]$Rot, $Lines) {
    $k = [Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::CurrentUser, [Microsoft.Win32.RegistryView]::Registry64).OpenSubKey($Path)
    if ($null -eq $k) { return }
    foreach ($n in $k.GetValueNames()) {
        if (-not (Test-LabId $(if ($Rot) { Get-Rot13 $n } else { $n }))) { continue }
        $data = $k.GetValue($n, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        $text = if ($data -is [byte[]]) { [BitConverter]::ToString($data) } else { "$data" }
        $Lines.Add("v`tvalue:hkcu64:$($Path.ToLower())|$($n.ToLower())`t$($k.GetValueKind($n))|$(Get-Hash $text)")
    }
    $k.Close()
}
function Add-LabAumid($T, $Lines) {
    $cv = 'Software\Microsoft\Windows\CurrentVersion'
    foreach ($s in 'AppSwitched', 'ShowJumpView') { Add-LabNamed "$cv\Explorer\FeatureUsage\$s" $false $Lines }
    Add-LabNamed "$cv\Explorer\UserAssist\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\Count" $true $Lines
    foreach ($id in 'LabVendor.LabTrail', 'LabVendor.Shared', 'Microsoft.LabTrail', 'LabControl.Other') {
        # Windows rewrites the Category value of the tile key of an ID that a live link carries, a second after the link got the ID (measured, run 20261212-145056): names only for those two
        Add-Reg 'hkcu' '64' "$cv\Start\TileProperties\W~$id" @() ($id -eq 'LabVendor.Shared' -or $id -eq 'Microsoft.LabTrail') $Lines
        Add-Reg 'hkcu' '64' "$cv\Notifications\Settings\$id" @() $false $Lines
        Add-Reg 'hkcu' '64' "Software\Classes\AppUserModelId\$id" @() $false $Lines
    }
    # the two path trees of the install folder (the key is the path split at the backslashes)
    $dir = "$($T.LOCALAPPDATA)\Programs\Lab Trail"
    Add-Reg 'hkcu' '64' "$cv\Start\TileProperties\W~$dir" @() $false $Lines
    Add-Reg 'hkcu' '64' "$cv\Notifications\Settings\$dir" @() $false $Lines
}

# The firewall rules of the lab apps: one line per rule of the local store whose text names \lab vendor\ or \labcontrol\, id firewall:<lowercase id>, data
# the hash of the rule body without its version prefix and with the fields sorted (a restored rule may carry another version, docs/firewall.md).
function Add-LabRules($Lines) {
    $k = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry64').OpenSubKey('SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules')
    if ($null -eq $k) { return }
    foreach ($n in $k.GetValueNames()) {
        $text = [string]$k.GetValue($n, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        $low = $text.ToLower()
        if (-not ($low.Contains('\lab vendor\') -or $low.Contains('\labcontrol\'))) { continue }
        $body = (($text -split '\|' | Where-Object { $_ -and $_ -notmatch '^v\d+\.\d+$' } | Sort-Object { $_.ToLower() }) -join '|')
        $Lines.Add("v`tfirewall:$($n.ToLower())`t$(Get-Hash $body)")
    }
    $k.Close()
}

# Full keys (values and subkeys) of third-party services only: the image lies under {PF}, {PF86} or {PD} and in no folder named Windows* or
# Microsoft* (Defender, Media Player, ATP and Edge are Windows'; their keys change with platform updates and would break unrelated scenarios).
function Add-Services($T, $Lines) {
    $roots = @("$($T.PF)\".ToLower(), "$($T.PF86)\".ToLower(), "$($T.PD)\".ToLower())
    $root = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry64').OpenSubKey('SYSTEM\CurrentControlSet\Services')
    foreach ($n in $root.GetSubKeyNames()) {
        $k = $null
        try { $k = $root.OpenSubKey($n) } catch { continue }
        if ($null -eq $k) { continue }
        $img = [string]$k.GetValue('ImagePath', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        $k.Close()
        $x = [Environment]::ExpandEnvironmentVariables($img).Trim().TrimStart('"').ToLower()
        $under = @($roots | Where-Object { $x.StartsWith($_) }).Count -gt 0
        if ($under -and $x -notmatch '\\(windows|microsoft)[^\\]*\\') { Add-Reg 'hklm' '64' "SYSTEM\CurrentControlSet\Services\$n" @() $false $Lines }
    }
}

# Scheduled tasks outside \Microsoft through the Task Scheduler API (not the product's code): every folder (n) and task (t, its XML hashed).
# The task files under System32\Tasks are not listed: re-registering a task rewrites its file, the API view is the state.
function Add-Tasks($Lines) {
    $svc = New-Object -ComObject Schedule.Service
    $svc.Connect()
    $stack = New-Object 'System.Collections.Generic.Stack[object]'
    $stack.Push($svc.GetFolder('\'))
    while ($stack.Count -gt 0) {
        $f = $stack.Pop()
        # a folder carries a hash of its DACL (SDDL, the owner left out): a folder the product removes and restores must come back with the same one (rule 48)
        $sd = 'unreadable'
        try { $sd = [string]$f.GetSecurityDescriptor(4) } catch { }
        if ($f.Path -ne '\') { $Lines.Add("n`ttask:$($f.Path.ToLower())`t$(Get-Hash $sd)") }
        try { foreach ($t in $f.GetTasks(1)) { $Lines.Add("t`ttask:$($t.Path.ToLower())`t$(Get-Hash $t.Xml)") } }
        catch { $Lines.Add("e`ttask:$($f.Path.ToLower())`t$($_.Exception.GetType().Name)") }
        foreach ($sub in $f.GetFolders(0)) { if ($sub.Path -ne '\Microsoft') { $stack.Push($sub) } }
    }
}

function Save-Inventory([string]$Dir, [string]$Name, $T) {
    $L = New-Object 'System.Collections.Generic.List[string]'
    $lp = $T.LOCALAPPDATA.ToLower(); $ap = $T.APPDATA.ToLower(); $pd = $T.PD.ToLower()
    Add-Files $T.PF @("$($T.PF.ToLower())\windowsapps") $L
    Add-Files $T.PF86 @() $L
    Add-Files $T.PD @("$pd\microsoft", "$pd\package cache", "$pd\uniinstaller") $L
    Add-Files $T.APPDATA @("$ap\microsoft") $L
    Add-Files $T.LOCALAPPDATA @("$lp\microsoft", "$lp\packages", "$lp\temp", "$lp\uniinstaller-data", "$lp\d3dscache", "$lp\connecteddevicesplatform") $L
    foreach ($fam in $script:LabFamilies) { Add-Files "$lp\packages\$($fam.ToLower())" @() $L }
    Add-Files "$env:USERPROFILE\AppData\LocalLow" @() $L
    foreach ($r in 'PROGRAMS', 'COMMONPROGRAMS', 'DESKTOP', 'PUBDESKTOP', 'DOCS') { Add-Files $T[$r] @() $L }
    Add-Files 'C:\LabOutside' @() $L
    Add-Files 'C:\LabSteam' @() $L   # the fake Steam of the launcher scenarios (lab/apps/fakesteam.cs)
    Add-Files 'C:\LabLib2' @() $L
    Add-Files $T.SCOOP @() $L   # Scoop's root of the package-manager scenarios (docs/package-managers.md); Chocolatey lives in ProgramData, read above
    Add-Tasks $L
    $cv = 'SOFTWARE\Microsoft\Windows\CurrentVersion'
    foreach ($hv in 'hklm64', 'hklm32', 'hkcu64') {
        $h = $hv.Substring(0, 4); $v = $hv.Substring(4)
        Add-Reg $h $v 'SOFTWARE' @('software\microsoft', 'software\classes', 'software\wow6432node') $false $L
        foreach ($s in 'Uninstall', 'App Paths', 'Run', 'RunOnce') { Add-Reg $h $v "$cv\$s" @() $false $L }
    }
    Add-Reg 'hklm' '64' "$cv\SharedDLLs" @() $false $L
    # Browser extensions (rule 30): the Edge keys are under Microsoft, which the SOFTWARE walk skips. The Chrome, Mozilla and Policies keys are walked above.
    foreach ($hv in 'hklm64', 'hklm32', 'hkcu64') {
        $h = $hv.Substring(0, 4); $v = $hv.Substring(4)
        foreach ($b in 'Extensions', 'NativeMessagingHosts') { Add-Reg $h $v "SOFTWARE\Microsoft\Edge\$b" @() $false $L }
    }
    Add-Reg 'hklm' '64' 'SOFTWARE\Classes' @() $true $L
    foreach ($b in '.labsvc', 'LabSvcTool.File') { Add-Reg 'hklm' '64' "SOFTWARE\Classes\$b" @() $false $L }
    Add-Reg 'hkcu' '64' 'Software\Classes' @() $true $L
    foreach ($b in 'labtrail', 'ssh', '.labtrail', 'LabTrail.File', 'labcontrolproto') { Add-Reg 'hkcu' '64' "Software\Classes\$b" @() $false $L }
    Add-LabValues 'Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache' $L
    Add-LabValues 'Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store' $L
    Add-LabAumid $T $L
    Add-Reg 'hklm' '64' 'SYSTEM\CurrentControlSet\Services' @() $true $L
    Add-Services $T $L
    Add-LabRules $L
    $L.Sort([StringComparer]::Ordinal)
    [IO.File]::WriteAllLines((Join-Path $Dir "$Name.tsv"), $L)
}
