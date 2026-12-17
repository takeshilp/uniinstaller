# Host-only rule 52. Read saved objects and normalized snapshots, never a path named by a guest.
# The fixture has two path trees, each with a DWORD at its root and on labtrail.exe.
function Assert-LabTreeTarget($Target, [string]$Id) {
    $key = $Target.key
    if ($Target.type -cne 'regKey' -or $key.hive -cne 'hkcu' -or $key.view -ne '64' -or
        "key:hkcu64:$($key.path)".ToLowerInvariant() -cne $Id) { throw 'wrong tree target, hive or view' }
}

function Assert-LabTreeData($Ident, [string]$Name, [int]$Data) {
    $dir = $Ident.node
    $exe = $dir.keys[0]
    if ($Ident.type -cne 'key' -or $dir.name -ne 'Lab Trail' -or $dir.keys.Count -ne 1 -or
        $exe.name -ne 'labtrail.exe' -or $exe.keys.Count -ne 0) { throw 'wrong tree structure' }
    foreach ($node in $dir, $exe) {
        $value = $node.values[0]
        if ($node.values.Count -ne 1 -or $value.name -ne $Name -or $value.kind -ne 4 -or
            ($value.data -join ',') -cne "$Data,0,0,0") { throw 'wrong tree value, type or data' }
    }
}

function Assert-LabRescanTrees($Scan, $First, $Again, $Second, $Restore, $Snapshots, [string]$Local, $Declared) {
    if (-not $Local -or -not $Scan.id) { throw 'missing fixture folder or operation id' }
    foreach ($op in $First, $Again, $Second, $Restore) {
        if ($op.id -cne $Scan.id) { throw 'operation id changed' }
    }
    $folder = "$Local\Programs\Lab Trail".ToLowerInvariant()
    $cv = 'key:hkcu64:software\microsoft\windows\currentversion'
    $trees = @("$cv\start\tileproperties\w~$folder", "$cv\notifications\settings\$folder")
    if ($Declared.Count -ne 2 -or $First.verify.rescanMayFind -ne 2 -or $Again.verify.rescanMayFind -or
        $Second.verify.rescanMayFind) { throw 'wrong tree count or stale rescan hint' }
    $eligible = @($Again.plan.candidates | Where-Object { $_.selected -or -not $_.blocks.Count })
    if ($eligible.Count -ne 2 -or $Second.status -cne 'completed' -or $Restore.status -cne 'restored') {
        throw 'unexpected second selection or operation status'
    }
    if ($First.items.Count -eq 0 -or $Again.items.Count -ne $First.items.Count -or
        $Second.items.Count -ne ($First.items.Count + 2) -or $Restore.items.Count -ne $Second.items.Count) {
        throw 'unexpected item count across passes'
    }
    foreach ($item in $First.items) {
        foreach ($op in $Again, $Second, $Restore) {
            $kept = @($op.items | Where-Object { $_.candidateId -ceq $item.candidateId -and $_.atMs -eq $item.atMs })
            if ($kept.Count -ne 1 -or $kept[0].status -cne $item.status) { throw 'lost or replaced a first-pass item' }
        }
    }

    $objects = @()
    foreach ($tree in $trees) {
        if ($Declared -cnotcontains $tree) { throw 'wrong declared tree' }
        $was = @($Scan.plan.candidates | Where-Object { $_.id -ceq $tree })
        $now = @($Again.plan.candidates | Where-Object { $_.id -ceq $tree })
        $removed = @($Second.items | Where-Object { $_.candidateId -ceq $tree })
        $back = @($Restore.items | Where-Object { $_.candidateId -ceq $tree })
        if ($was.Count -ne 1 -or $now.Count -ne 1 -or $removed.Count -ne 1 -or $back.Count -ne 1) {
            throw 'missing or duplicated tree candidate or item'
        }
        if ($was[0].selected -ne $false -or $was[0].tier -cne 'blocked' -or $was[0].blocks.Count -ne 1 -or
            $was[0].blocks[0].code -cne 'appStillInstalled' -or $was[0].blocks[0].path -ne $folder -or
            $now[0].selected -ne $true -or $now[0].blocks.Count -ne 0 -or $now[0].tier -cne 'safe' -or
            $was[0].group -cne 'traces' -or $now[0].group -cne 'traces') { throw 'wrong block or selection across scans' }
        if ($removed[0].status -cne 'removed' -or $back[0].restore -cne 'restored' -or
            $removed[0].atMs -ne $back[0].atMs) { throw 'tree removal or restore failed' }
        foreach ($row in $was[0], $now[0], $removed[0], $back[0]) { Assert-LabTreeTarget $row.target $tree }
        $name, $value = if ($tree -ceq $trees[0]) { 'category', 3 } else { 'enabled', 1 }
        foreach ($data in $was[0].ident, $now[0].ident, $removed[0].regBackup) { Assert-LabTreeData $data $name $value }
        foreach ($key in $tree, "$tree\labtrail.exe") {
            $objects += $key
            $objects += 'value:' + $key.Substring(4) + '|' + $name
        }
    }

    foreach ($n in 's2', 's3', 's4', 's4r', 's4b', 's5') {
        $map = $Snapshots[$n]
        if ($null -eq $map) { throw "missing snapshot $n" }
        if ($map.ContainsKey("path:$folder") -ne ($n -in 's2','s3','s5')) { throw "folder state at $n" }
        foreach ($id in $objects) {
            if ($n -eq 's4b') {
                if ($map.ContainsKey($id)) { throw 'tree survived second apply' }
            } elseif (-not $map.ContainsKey($id) -or $map[$id] -cne $Snapshots['s3'][$id]) {
                throw "tree absent or changed at $n"
            }
        }
    }
    $before = $Snapshots['s4r']; $after = $Snapshots['s4b']
    if ($before.Count - $after.Count -ne $objects.Count) { throw 'unexpected second-pass inventory delta' }
    foreach ($id in $after.Keys) {
        if (-not $before.ContainsKey($id) -or $before[$id] -cne $after[$id]) { throw 'second apply changed an unrelated object' }
    }
}
