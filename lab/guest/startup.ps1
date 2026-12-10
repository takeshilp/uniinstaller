# Startup manager scenario (scenario key startup, docs/startup.md), dot-sourced by run.ps1 right after the s1 snapshot. Keep this file ASCII-only.
# It reads the startup state with its own code (not the product's) into startup-<step>.json, so the analyzer judges bytes, not hashes.
# Steps: s1 (after install) -> every lab entry off -> soff -> every lab entry on -> son -> delete the broken one -> s4 -> restore that operation -> s5.
# shortcut: the entries are switched through uni-lab's direct core calls as the guest administrator (the machine places take their real route);
# the helper pipe route of the same requests is covered by crates/core/tests/helper.rs, add a helper-client mode when a pipe-only bug shows up.

$script:ApprovedKey = 'SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved'

function Read-Approved([string]$Hive, [string]$Sub, [string]$Name) {
    $h = if ($Hive -eq 'hklm') { [Microsoft.Win32.RegistryHive]::LocalMachine } else { [Microsoft.Win32.RegistryHive]::CurrentUser }
    $k = [Microsoft.Win32.RegistryKey]::OpenBaseKey($h, [Microsoft.Win32.RegistryView]::Registry64).OpenSubKey("$script:ApprovedKey\$Sub")
    if ($null -eq $k) { return $null }
    $v = $k.GetValue($Name, $null)
    $k.Close()
    if ($v -is [byte[]]) { return [BitConverter]::ToString($v) }
    return $null
}

function Save-StartupState([string]$Name) {
    $svcKey = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry64').OpenSubKey('SYSTEM\CurrentControlSet\Services\LabSvcTool')
    $other = @()
    foreach ($n in $svcKey.GetValueNames() | Sort-Object) {
        if ($n -eq 'Start' -or $n -eq 'DelayedAutostart') { continue }
        $d = $svcKey.GetValue($n, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        $other += "$n=$(if ($d -is [byte[]]) { [BitConverter]::ToString($d) } else { $d -join ',' })"
    }
    $sch = New-Object -ComObject Schedule.Service
    $sch.Connect()
    $task = $sch.GetFolder('\Lab Vendor').GetTask('Lab Startup Tool Update')
    # Only <Settings><Enabled> is ours to change (a trigger's own Enabled stays in the hash). A disabled task carries the element, an enabled one may not, so the
    # whitespace before it goes too (lab run 20261210-140929: our code only calls put_Enabled, and the hash after on equals s1, so the difference seen after off can only be that element and its whitespace; check the XML if it recurs).
    $eval = [System.Text.RegularExpressions.MatchEvaluator]{ param($m) [regex]::Replace($m.Value, '\s*<Enabled>(true|false)</Enabled>', '') }
    $xml = [regex]::Replace([string]$task.Xml, '(?s)<Settings>.*?</Settings>', $eval)
    $xml = [regex]::Replace($xml, '>\s+<', '><')
    $r = [ordered]@{
        hklmRun = Read-Approved 'hklm' 'Run' 'LabStartup'
        hklmRun32 = Read-Approved 'hklm' 'Run32' 'LabStartup32'
        hkcuRun = Read-Approved 'hkcu' 'Run' 'LabStartupUser'
        commonFolder = Read-Approved 'hklm' 'StartupFolder' 'Lab Startup.lnk'
        gone = Read-Approved 'hklm' 'Run' 'LabGone'
        taskEnabled = [bool]$task.Enabled
        taskDefinition = Get-Hash $xml
        serviceStart = [int]$svcKey.GetValue('Start')
        serviceDelayed = $svcKey.GetValue('DelayedAutostart', $null)
        serviceOther = Get-Hash ($other -join '|')
    }
    $svcKey.Close()
    $r | ConvertTo-Json | Set-Content "$out\startup-$Name.json" -Encoding UTF8
}

function Invoke-StartupScenario {
    Save-StartupState 's1'
    if ((Lab 'startup-list.json' @('startup', 'list')) -ne 0) { throw 'startup list failed' }
    $list = Read-Json 'startup-list.json'
    # the lab program's entries by their command; the broken one points at C:\LabGone
    $mine = @($list.entries | Where-Object { $_.command -like '*labstartup.exe*' })
    $gone = @($list.entries | Where-Object { $_.command -like '*\LabGone\gone.exe*' })
    [ordered]@{ mine = @($mine | ForEach-Object { "$($_.kind)|$($_.scope)|$($_.name)|$($_.state)|$($_.fileState)" }); gone = @($gone | ForEach-Object { "$($_.kind)|$($_.name)|$($_.fileState)|$($_.deletable)" }) } |
        ConvertTo-Json | Set-Content "$out\startup-found.json" -Encoding UTF8
    foreach ($e in $mine) { $null = Lab "startup-off-$($e.id -replace '[^a-z0-9]', '_').json" @('startup', 'set', $e.id, 'off') }
    Save-Inventory $out 'soff' $T; Step 'soff'; Save-StartupState 'soff'
    foreach ($e in $mine) { $null = Lab "startup-on-$($e.id -replace '[^a-z0-9]', '_').json" @('startup', 'set', $e.id, 'on') }
    Save-Inventory $out 'son' $T; Step 'son'; Save-StartupState 'son'
    if ($gone.Count -eq 1) {
        if ((Lab 'op-startup-delete.json' @('startup', 'delete', $gone[0].id)) -ne 0) { throw 'startup delete failed' }
    }
    Save-Inventory $out 's4' $T; Step 's4'; Save-StartupState 's4'
    if ($gone.Count -eq 1) {
        if ((Lab 'op-restore.json' @('restore', (Read-Json 'op-startup-delete.json').id)) -ne 0) { throw 'startup restore failed' }
    }
    Save-Inventory $out 's5' $T; Step 's5'; Save-StartupState 's5'
}
