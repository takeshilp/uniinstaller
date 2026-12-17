# Synthetic input only. No registry, file inventory, program or guest action.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\rescan-trees.ps1"

function New-TestTreeRun {
    $localDir = 'C:\Users\Test\AppData\Local'
    $folder = "$localDir\Programs\Lab Trail".ToLowerInvariant()
    $cv = 'software\microsoft\windows\currentversion'
    $path = "path:$folder"
    $first = [pscustomobject]@{ candidateId = $path; atMs = 10; status = 'removed' }
    $run = @{
        Scan = [pscustomobject]@{ id = 'op-1'; plan = @{ candidates = @() } }
        First = [pscustomobject]@{ id = 'op-1'; items = @($first); verify = @{ rescanMayFind = 2 } }
        Again = [pscustomobject]@{ id = 'op-1'; items = @($first); plan = @{ candidates = @() }; verify = @{} }
        Second = [pscustomobject]@{ id = 'op-1'; items = @($first); status = 'completed'; verify = @{} }
        Restore = [pscustomobject]@{ id = 'op-1'; items = @($first); status = 'restored' }
        Local = $localDir
        Declared = @()
        Snapshots = @{}
    }
    $objects = @{ 'control' = 'keep' }
    foreach ($key in "$cv\start\tileproperties\w~$folder", "$cv\notifications\settings\$folder") {
        $id = "key:hkcu64:$key"
        $run.Declared += $id
        $target = [pscustomobject]@{ type = 'regKey'; key = @{ path = $key; view = '64'; hive = 'hkcu' } }
        $name, $value = if ($key.Contains('tileproperties')) { 'category', 3 } else { 'enabled', 1 }
        $v = [pscustomobject]@{ name = $name; kind = 4; data = @($value, 0, 0, 0) }
        $exe = [pscustomobject]@{ name = 'labtrail.exe'; values = @($v); keys = @() }
        $reg = [pscustomobject]@{ type = 'key'; node = [pscustomobject]@{ name = 'Lab Trail'; values = @($v); keys = @($exe) } }
        $block = [pscustomobject]@{ code = 'appStillInstalled'; path = $folder }
        $run.Scan.plan.candidates += [pscustomobject]@{ id = $id; target = $target; selected = $false; group = 'traces'; blocks = @($block); tier = 'blocked'; ident = $reg }
        $run.Again.plan.candidates += [pscustomobject]@{ id = $id; target = $target; selected = $true; group = 'traces'; blocks = @(); tier = 'safe'; ident = $reg }
        $run.Second.items += [pscustomobject]@{ candidateId = $id; target = $target; atMs = 20; status = 'removed'; regBackup = $reg }
        $run.Restore.items += [pscustomobject]@{ candidateId = $id; target = $target; atMs = 20; status = 'removed'; restore = 'restored' }
        foreach ($k in $id, "$id\labtrail.exe") {
            $objects[$k] = 'k'
            $objects['value:' + $k.Substring(4) + '|' + $name] = "dword|$value"
        }
    }
    foreach ($n in 's2', 's3', 's4', 's4r', 's5') {
        $run.Snapshots[$n] = $objects.Clone()
        if ($n -in 's2','s3','s5') { $run.Snapshots[$n][$path] = 'dir' }
    }
    $run.Snapshots['s4b'] = @{ 'control' = 'keep' }
    return $run
}

$valid = New-TestTreeRun
Assert-LabRescanTrees @valid
$badCases = @{
    noHint = { $sample.First.verify.rescanMayFind = 0 }
    staleHint = { $sample.Again.verify.rescanMayFind = 2 }
    changedOp = { $sample.Second.id = 'op-2' }
    initialTick = { $sample.Scan.plan.candidates[0].selected = $true }
    changedBlock = { $sample.Scan.plan.candidates[0].blocks[0].code = 'outsideAllowedZone' }
    lostFolder = { $sample.Snapshots.s3.Remove($sample.First.items[0].candidateId) }
    unknownRow = { $sample.Again.plan.candidates += [pscustomobject]@{ selected = $true } }
    wrongHive = { $sample.Again.plan.candidates[0].target.key.hive = 'hklm' }
    wrongView = { $sample.Second.items[1].target.key.view = '32' }
    stillBlocked = { $sample.Again.plan.candidates[1].blocks = @('appStillInstalled') }
    omittedRow = { $sample.Again.plan.candidates[1].selected = $false }
    lostRecord = { $sample.Second.items = @($sample.Second.items[1], $sample.Second.items[2]) }
    noBackup = { $sample.Second.items[1].regBackup = $null }
    badValue = { $sample.Second.items[2].regBackup.node.keys[0].values[0].data[0] = 9 }
    notRemoved = { $sample.Second.items[1].status = 'changed' }
    notRestored = { $sample.Restore.items[1].restore = 'failed' }
    missingSnapshot = { $sample.Snapshots.Remove('s4b') }
    treeLeft = { $sample.Snapshots.s4b[$sample.Declared[0]] = 'k' }
    lostControl = { $sample.Snapshots.s4b.Remove('control') }
    changedControl = { $sample.Snapshots.s4b.control = 'changed' }
    replacedControl = { $sample.Snapshots.s4b = @{ 'different' = 'keep' } }
    restoredWrong = { $sample.Snapshots.s5[$sample.Declared[1]] = 'changed' }
}
foreach ($case in $badCases.Keys) {
    $sample = New-TestTreeRun
    & $badCases[$case]
    $rejected = $false
    try { Assert-LabRescanTrees @sample } catch { $rejected = $true }
    if (-not $rejected) { throw "rule 52 accepted: $case" }
}
"Rule 52 passed the valid fixture and rejected $($badCases.Count) invalid cases"
