# Synthetic snapshots only. Run directly in Windows PowerShell or pwsh.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\browser-rules.ps1"
$ids = @('value:hklm64:software\policies\google\chrome\extensioninstallforcelist|2',
         'value:hklm64:software\policies\microsoft\edge\extensioninstallforcelist|1')
$rows = @($ids | ForEach-Object { @{ nid = $_; selected = $false; blocks = @(@{ code = 'browserPolicy' }) } })
$snap = @{}
foreach ($step in 's1','s2','s3','s4','s4r','s5') {
    $snap[$step] = @{ $ids[0] = 'ChromeBytes'; $ids[1] = 'EdgeBytes' }
}
function Assert-PolicyResult($Candidates, [int]$Expected) {
    $failures = @(Test-BrowserPolicies $Candidates $snap)
    if ($failures.Count -ne $Expected) { throw "expected $Expected failure(s), got $($failures.Count): $failures" }
}
Assert-PolicyResult $rows 0
foreach ($r in $rows) {
    $id = $r.nid
    Assert-PolicyResult @($r) 1
    Assert-PolicyResult ($rows + $r) 1
    $r.selected = $true
    Assert-PolicyResult $rows 1
    $r.selected = $false
    $r.blocks[0].code = 'unsupported'
    Assert-PolicyResult $rows 1
    $r.blocks[0].code = 'browserPolicy'
    foreach ($step in $snap.Keys) {
        $value = $snap[$step][$id]
        $snap[$step].Remove($id)
        Assert-PolicyResult $rows 1
        if ($step -ne 's1') {
            $snap[$step][$id] = $value.ToLowerInvariant()
            Assert-PolicyResult $rows 1
        }
        $snap[$step][$id] = $value
    }
}
Assert-PolicyResult $rows 0
'PASS browser installation policies: missing, duplicate, selected, wrong block, missing or changed at each snapshot'
