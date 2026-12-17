# Host test. The Rust test supplies real fixture output. No guest code or real registry is used here.
param([Parameter(Mandatory)][string]$FixturePath)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\mention-rules.ps1"

$plain = @{ blocks = @(); tier = 'review'; evidence = @() }
$far = @{ blocks = @(); evidence = @(@{ code = 'traceCreated'; detail = 'created away from the program folder' }) }
if (-not (Test-LabPretick $plain $false $false)) { throw 'ordinary row left unticked' }
if ((Test-LabPretick $plain $true $false) -or (Test-LabPretick $plain $false $true) -or
    (Test-LabPretick $plain $false $false $true) -or (Test-LabPretick $far $false $false) -or
    (Test-LabPretick @{ blocks = @('held') } $false $false) -or
    (Test-LabPretick @{ blocks = @(); tier = 'blocked' } $false $false)) { throw 'unexpected preselection' }

$original = Get-Content -Raw -Encoding UTF8 -LiteralPath $FixturePath
function Test-Case([string]$Name, [scriptblock]$Change, [string]$Expected) {
    $fixture = $original | ConvertFrom-Json
    $scan = @{ id = 'op'; plan = @{ createdMs = 321 } }
    $native = @{ key = @{ hive = 'hklm'; path = 'SOFTWARE\Lab Vendor\TrailView'; view = '32' }; value = 'MappedFile'; offered = 'yes'; ticked = $true }
    $report = @{ opId = 'op'; planMs = 321; found = @($native) }
    $row = @{}
    foreach ($r in $fixture.rows) { $row[$r.label] = $r }
    & $Change
    $errors49 = @(Test-MentionTrail $report $fixture $scan)
    if ($Expected) {
        if (-not ($errors49 -like "*$Expected*")) { throw "$Name missed '$Expected': $errors49" }
    } elseif ($errors49.Count) { throw "$Name rejected: $errors49" }
}
Test-Case 'good' { } ''
Test-Case 'other operation' { $report.opId = 'old' } 'stale'
Test-Case 'other plan' { $report.planMs++ } 'stale'
Test-Case 'truncated' { $report.cut = 'keys' } 'incomplete'
Test-Case 'integrated system plan' { $scan.plan.mentionIds = @() } 'system plan'
Test-Case 'wrong view' { $native.key.view = '64' } '32-bit'
Test-Case 'both views' { $report.found += $native } '32-bit'
Test-Case 'not predicted' { $native.ticked = $false } '32-bit'
Test-Case 'partial fixture' { $fixture.cut = 'deadline' } 'partial'
Test-Case 'scan changed' { $fixture.scanUnchanged = $false } 'baseline'
Test-Case 'extra item' { $fixture.items++ } 'item count'
Test-Case 'missing row' { $fixture.rows = @($fixture.rows | Where-Object { $_.label -ne 'tray' }) } 'tray must appear'
Test-Case 'duplicate row' { $fixture.rows += $row.verb } 'verb must appear'
Test-Case 'unverified but safe' { $row.untied.candidate.tier = 'safe' } 'must be marked for review'
Test-Case 'preselected untied' { $row.untied.candidate.selected = $true } 'untied violates'
Test-Case 'control offered' { $row.sharedTypeLib.count++ } 'control was offered'
Test-Case 'control changed' { $row.otherVendor.after = $null } 'control was ticked'
Test-Case 'control not restored' { $row.machine64.final = $null } 'machine64 missing or changed'
Test-Case 'wrong target' { $row.icon.targetMatches = $false } 'wrong bytes'
Test-Case 'missing backup' { $row.jumpList.backupMatches = $false } 'backup'
Test-Case 'not removed' { $row.typeLib.after = $row.typeLib.before } 'survived'
Test-Case 'wrong list status' { $row.userPath.status = 'removed' } 'userPath missing apply'
Test-Case 'lost type' { $row.machinePath.after.val.kind = 1 } 'owned entries'
Test-Case 'changed tail' { $row.userPath.after.val.data[-1] = 9 } 'owned entries'
Test-Case 'bad restore' { $row.tray.restore = 'conflict' } 'restore'
Test-Case 'restore changed' { $fixture.exactRestore = $false } 'baseline'
