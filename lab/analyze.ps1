# Host, read-only over guest output: manifest comparison, metrics and verdicts. Writes only under <RunDir>\_results.
# It parses JSON and TSV and never executes, deletes or follows anything from the guest folders. Keep this file ASCII-only.
# shortcut: no unit tests; the rules are checked against the expected first-run verdicts, add a synthetic-run self-test if they change often.
param([Parameter(Mandatory)][string]$RunDir)
$ErrorActionPreference = 'Stop'
$RunDir = (Resolve-Path -LiteralPath $RunDir).Path
$results = Join-Path $RunDir '_results'
$rank = @{ PASS = 0; RISK = 1; FAIL = 2; ERROR = 3 }

function Test-ReparsePoint([string]$Path) {
    $attr = (Get-Item -LiteralPath $Path -Force).Attributes
    return [bool]($attr -band [IO.FileAttributes]::ReparsePoint)
}
function Read-Json([string]$Path) { Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json }
# HKCU\Software is shared between views, and HKLM\...\CurrentVersion\App Paths mirrors the 64-bit view in the 32-bit view (observed in the
# guest: removing the hklm32 key makes the hklm64 key vanish). Such ids are one physical object, so they are folded onto the 64 view.
# A revert candidate (revert:<value id>) is the same object as the value it restores.
# A service candidate (service:<name>) is the same object as its key under Services; a task id (task:<path>) is its own kind.
function Norm-Id([string]$id) {
    $x = (($id.ToLower() -replace '^revert:', 'value:') -replace '^service:', 'key:hklm64:system\currentcontrolset\services\') -replace '^(key|value):hkcu32:', '$1:hkcu64:'
    return ($x -replace '^(key|value):hklm32:(software\\microsoft\\windows\\currentversion\\app paths\\)', '$1:hklm64:$2')
}
function New-Map { New-Object 'System.Collections.Generic.Dictionary[string,string]' ([StringComparer]::Ordinal) }

function Load-Tsv([string]$Path, $Errors) {
    $map = New-Map
    if (-not (Test-Path -LiteralPath $Path)) { return $null }
    foreach ($line in [IO.File]::ReadAllLines($Path)) {
        $parts = $line.Split("`t")
        if ($parts.Count -lt 2) { continue }
        if ($parts[0] -eq 'e') { [void]$Errors.Add("$($parts[1]) $($parts[2])"); continue }
        $map[(Norm-Id $parts[1])] = $parts[0] + "`t" + $(if ($parts.Count -gt 2) { $parts[2] } else { '' })
    }
    return $map
}

# Containment as defined by the lab: equal; path:X contains path:X\..; task:X contains task:X\..; key:K contains key:K\.., value:K|* and value:K\..|*.
function Test-Contains([string]$Outer, [string]$Inner) {
    if ($Outer -ceq $Inner) { return $true }
    if ($Outer.StartsWith('path:', 'Ordinal') -or $Outer.StartsWith('task:', 'Ordinal')) { return $Inner.StartsWith($Outer + '\', 'Ordinal') }
    if ($Outer.StartsWith('key:', 'Ordinal')) {
        $k = $Outer.Substring(4)
        return $Inner.StartsWith("key:$k\", 'Ordinal') -or $Inner.StartsWith("value:$k|", 'Ordinal') -or $Inner.StartsWith("value:$k\", 'Ordinal')
    }
    return $false
}

function Compare-Maps($A, $B) {
    $added = New-Object System.Collections.Generic.List[string]
    $removed = New-Object System.Collections.Generic.List[string]
    $changed = New-Object System.Collections.Generic.List[string]
    foreach ($key in $A.Keys) {
        if (-not $B.ContainsKey($key)) { $removed.Add($key) } elseif ($A[$key] -cne $B[$key]) { $changed.Add($key) }
    }
    foreach ($key in $B.Keys) { if (-not $A.ContainsKey($key)) { $added.Add($key) } }
    $diffs = @()
    $diffs += @($added | Select-Object -First 50 | ForEach-Object { "added $_" })
    $diffs += @($removed | Select-Object -First 50 | ForEach-Object { "removed $_" })
    $diffs += @($changed | Select-Object -First 50 | ForEach-Object { "changed $_" })
    return [pscustomobject]@{ Equal = (($added.Count + $removed.Count + $changed.Count) -eq 0); Count = $added.Count + $removed.Count + $changed.Count; Diffs = @($diffs | Select-Object -First 50) }
}

function Get-Sel($Plan, [string]$Policy) {
    @($Plan.candidates | Where-Object {
        $free = (@($_.blocks).Count -eq 0)
        if ($Policy -eq 'default') { $_.selected }
        elseif ($Policy -eq 'default+reverts') { $_.selected -or ($_.group -eq 'revert' -and $free) }
        elseif ($Policy -eq 'default+system') { $_.selected -or (($_.group -eq 'services' -or $_.group -eq 'handlers') -and $free) }
        else { $free -and -not (@($_.evidence | Where-Object { $_.code -eq 'userDataLikely' }).Count) }
    } | ForEach-Object { Norm-Id $_.id })
}

function Analyze-Scenario([string]$Dir, [string]$Name) {
    $reasons = New-Object System.Collections.Generic.List[object]
    function Add-Reason([string]$Level, [string]$Text) { $reasons.Add([pscustomobject]@{ level = $Level; text = $Text }) }
    $res = [ordered]@{ scenario = $Name; verdict = 'PASS'; reasons = @(); policy = $null; elevated = $null; labWritable = $null
        native = $null; installDirStatus = $null; selected = $null; leftovers = $null; found = $null; missed = $null; recall = $null
        offered = $null; precision = $null; precisionPreselected = $null; dangerousOffers = $null; removed = $null; falseDeletions = $null
        risks = $null; controlIntact = $null; scanReadOnly = $null; applyConsistent = $null; restoreOk = $null
        resume = $null; gaps = @(); itemProblems = @(); missedObjects = @(); unclassifiedInstalled = @(); inventoryErrors = @() }
    $finish = {
        $worst = 'PASS'
        foreach ($r in $reasons) { if ($rank[$r.level] -gt $rank[$worst]) { $worst = $r.level } }
        $res.verdict = $worst
        $res.reasons = @($reasons | ForEach-Object { "$($_.level): $($_.text)" })
        return $res
    }

    # Input safety: nothing is read from a folder that holds a reparse point (the guest can create them).
    if (Test-ReparsePoint $Dir) { Add-Reason 'ERROR' "input is a reparse point: $Dir"; return (& $finish) }
    $bad = @(Get-ChildItem -LiteralPath $Dir -Force | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint })
    if ($bad.Count) { Add-Reason 'ERROR' "input is a reparse point: $($bad[0].FullName)"; return (& $finish) }
    $f = { param($n) Join-Path $Dir $n }

    $sc = Read-Json (& $f 'scenario.json')
    $res.policy = $sc.select
    $drv = if (Test-Path (& $f 'driver.json')) { Read-Json (& $f 'driver.json') } else { $null }
    $dn = if (Test-Path (& $f 'done.json')) { Read-Json (& $f 'done.json') } else { $null }
    $envj = if (Test-Path (& $f 'env.json')) { Read-Json (& $f 'env.json') } else { $null }
    $chk = if (Test-Path (& $f 'check.json')) { Read-Json (& $f 'check.json') } else { $null }
    if ($envj) { $res.labWritable = $envj.labWritable }
    if ($chk) { $res.elevated = $chk.elevated }

    # Rule 1: ERROR conditions.
    if (-not $drv -or $drv.status -ne 'done') { Add-Reason 'ERROR' "driver status is '$(if ($drv) { $drv.status } else { 'missing' })'" }
    if (-not $dn) { Add-Reason 'ERROR' 'done.json is missing' } elseif (-not $dn.ok) { Add-Reason 'ERROR' "guest error: $($dn.error)" }
    if ($envj -and $envj.labWritable) { Add-Reason 'ERROR' 'C:\lab was writable in the guest: the read-only mapping is not in effect' }
    if ($chk -and (-not $chk.guest)) { Add-Reason 'ERROR' 'uni-lab check says guest:false' }
    if ($chk -and (-not $chk.elevated)) { Add-Reason 'ERROR' 'the guest token is not elevated' }
    if (($reasons | Where-Object { $_.level -eq 'ERROR' }).Count -and (-not $dn -or -not $dn.ok)) { return (& $finish) }

    $codes = $dn.exitCodes
    # A forced scenario with expect_force only checks what the force check says (uni-lab exits 3 and prints the check result).
    $expectForce = [string]$sc.expect_force
    $broken = ([bool]$sc.expect_begin_error) -or ($expectForce -ne '')
    $expect = [ordered]@{ 'op-begin.json' = $(if ($expectForce) { 3 } elseif ($sc.expect_begin_error) { 1 } else { 0 }) }
    if (-not $broken) {
        # A forced operation without a chosen uninstaller has no native step.
        if ((-not $sc.force) -or $sc.force.run) { $expect['op-native.json'] = 0 }
        $expect['op-scan.json'] = 0; $expect['op-apply.json'] = 0; $expect['op-rescan.json'] = 0; $expect['op-restore.json'] = 0
        if ($sc.close) { $expect['op-holders.json'] = 0; $expect['op-close.json'] = 0 }
        if ($sc.crash) { $expect['op-apply-crash.json'] = 99; $expect['op-after-crash.json'] = 0 }
        if ($sc.purge) { $expect['op-begin2.json'] = 0; $expect['op-scan2.json'] = 0; $expect['op-apply2.json'] = 0 }   # op-purge.json is judged by rule 24
    }
    if ($sc.trace) { $expect['trace.json'] = 0 }
    if ($codes.'op-begin.json' -eq 2) { Add-Reason 'ERROR' 'op-begin exited 2: the guard refused in the guest' }
    foreach ($key in $expect.Keys) {
        $got = $codes.$key
        if ($null -eq $got) { Add-Reason 'ERROR' "no exit code recorded for $key" }
        elseif ($got -ne $expect[$key] -and -not ($key -eq 'op-begin.json' -and $got -eq 2)) { Add-Reason 'ERROR' "unexpected exit code for ${key}: $got (expected $($expect[$key]))" }
    }

    # Snapshots.
    $invErr = New-Object System.Collections.Generic.List[string]
    $snap = @{}
    foreach ($n in 's0', 's1', 'st', 's2', 's3', 's4a', 's4', 's4r', 's5', 's6', 's7') { $snap[$n] = Load-Tsv (& $f "$n.tsv") $invErr }
    $res.inventoryErrors = @($invErr | Select-Object -Unique | Select-Object -First 50)
    $need = if ($broken) { @('s0', 's1', 's5') } else { @('s0', 's1', 's2', 's3', 's4', 's4r', 's5') }
    if ($sc.trace) { $need += 'st' }
    foreach ($n in $need) { if ($null -eq $snap[$n]) { Add-Reason 'ERROR' "snapshot $n is missing" } }
    if (($reasons | Where-Object { $_.level -eq 'ERROR' }).Count) { return (& $finish) }

    # Manifest patterns, expanded with the guest's own tokens.
    $tok = @{}
    foreach ($p in $envj.tokens.PSObject.Properties) { $tok[$p.Name] = [string]$p.Value }
    $pats = New-Object System.Collections.Generic.List[object]
    foreach ($cls in 'owned', 'userdoc', 'control', 'gap', 'revert') {
        foreach ($raw in @($sc.$cls)) {
            $t = [string]$raw
            foreach ($k in $tok.Keys) { $t = $t.Replace("{$k}", $tok[$k]) }
            $t = (Norm-Id $t.TrimEnd('\'))
            if (-not ($t.StartsWith('key:') -or $t.StartsWith('value:') -or $t.StartsWith('task:'))) { $t = "path:$t" }
            $isKey = $t.StartsWith('key:'); $isPath = $t.StartsWith('path:') -or $t.StartsWith('task:')
            $k2 = if ($isKey) { $t.Substring(4) } else { '' }
            $pats.Add([pscustomobject]@{ Class = $cls; Text = $t; Path = $isPath; Key = $isKey; C1 = $(if ($isPath) { "$t\" } else { "key:$k2\" })
                C2 = "value:$k2|"; C3 = "value:$k2\" })
        }
    }
    $pats = @($pats | Sort-Object { $_.Text.Length } -Descending)
    $clsCache = @{}
    $classOf = {
        param([string]$id)
        if ($clsCache.ContainsKey($id)) { return $clsCache[$id] }
        $r = 'unclassified'
        foreach ($p in $pats) {
            if ($id -ceq $p.Text) { $r = $p.Class; break }
            if ($p.Path) { if ($id.StartsWith($p.C1, 'Ordinal')) { $r = $p.Class; break } }
            elseif ($p.Key) { if ($id.StartsWith($p.C1, 'Ordinal') -or $id.StartsWith($p.C2, 'Ordinal') -or $id.StartsWith($p.C3, 'Ordinal')) { $r = $p.Class; break } }
        }
        $clsCache[$id] = $r
        return $r
    }.GetNewClosure()   # the report code calls it after this function has returned

    # Broken scenario: begin must fail and nothing may change.
    if ($broken) {
        # Rule 16e: the force check must say what the scenario expects (listed:<how> or refused:<code>).
        if ($expectForce) {
            $fc = Read-Json (& $f 'op-begin.json')
            $gotForce = if ($fc.type -eq 'listed') { "listed:$($fc.how)" } else { "$($fc.type):$($fc.code)" }
            if ($gotForce -ne $expectForce) { Add-Reason 'FAIL' "force check gave $gotForce, expected $expectForce" }
        }
        $m1 = $snap['s1']; $m5 = $snap['s5']
        if ($expectForce) {
            # Folders the inventory could not read (the en-us and ru-ru language folders of Windows components) are listed unstably in
            # the first seconds after an MSI install; the force check itself writes nothing, so they are left out of this comparison.
            $skip = @{}
            foreach ($e in $invErr) { $skip[($e -replace ' \S+$', '')] = 1 }
            $m1 = New-Map; $m5 = New-Map
            foreach ($k in $snap['s1'].Keys) { if (-not $skip.ContainsKey($k)) { $m1[$k] = $snap['s1'][$k] } }
            foreach ($k in $snap['s5'].Keys) { if (-not $skip.ContainsKey($k)) { $m5[$k] = $snap['s5'][$k] } }
        }
        $cmp = Compare-Maps $m1 $m5
        if (-not $cmp.Equal) { Add-Reason 'FAIL' "a failed begin changed the system ($($cmp.Count) differences): $($cmp.Diffs -join '; ')" }
        return (& $finish)
    }

    # Rule 1 last bullet: a control or user-document object must survive the native uninstaller, otherwise the test app is wrong.
    $s1 = $snap['s1']; $s2 = $snap['s2']; $s3 = $snap['s3']; $s4 = $snap['s4']; $s5 = $snap['s5']
    $ctl = New-Object System.Collections.Generic.List[string]
    foreach ($id in $s2.Keys) { $c = & $classOf $id; if ($c -eq 'control' -or $c -eq 'userdoc') { $ctl.Add($id) } }
    $ctl1 = @($s1.Keys | Where-Object { $c = & $classOf $_; $c -eq 'control' -or $c -eq 'userdoc' })
    $lostByNative = @($ctl1 | Where-Object { -not $s2.ContainsKey($_) })
    if ($lostByNative.Count) { Add-Reason 'ERROR' "control/userdoc object missing after the native uninstaller (test-app bug): $($lostByNative[0]) (+$($lostByNative.Count - 1))" }

    $op = Read-Json (& $f 'op-begin.json')
    $nat = if ($sc.force -and -not $sc.force.run) { $op } else { Read-Json (& $f 'op-native.json') }
    $scan = Read-Json (& $f 'op-scan.json')
    $app = Read-Json (& $f 'op-apply.json')
    # A close scenario ends with the retry after the close: the final operation is the one the rules below look at.
    $closeJ = $null
    if ($sc.close) { $closeJ = Read-Json (& $f 'op-close.json'); $app = $closeJ.op }
    $rst = Read-Json (& $f 'op-restore.json')
    $plan = $scan.plan
    $natRun = $nat.native
    $res.native = [ordered]@{ exitCode = $natRun.exitCode; entryAfter = $nat.entryAfter; timedOut = $natRun.timedOut; processes = @($natRun.processes | ForEach-Object { $_.image }) }
    if ($natRun.timedOut) { Add-Reason 'ERROR' 'native uninstaller timed out (msiexec dialog not answered? see clicks.log)' }
    $res.installDirStatus = $plan.installDirStatus.type

    $cands = @($plan.candidates | ForEach-Object { $_ | Add-Member -NotePropertyName nid -NotePropertyValue (Norm-Id $_.id) -PassThru -Force })
    $items = @($app.items | ForEach-Object { $_ | Add-Member -NotePropertyName nid -NotePropertyValue (Norm-Id $_.candidateId) -PassThru -Force })
    $sel = @(Get-Sel $plan $sc.select)
    $L = @($s2.Keys | Where-Object { $k = $s2[$_].Split("`t")[0]; ($k -eq 'f' -or $k -eq 'l' -or $k -eq 'v' -or $k -eq 't') -and ((& $classOf $_) -eq 'owned') })
    $R = @($items | Where-Object { $_.status -eq 'removed' })
    $res.selected = $sel.Count; $res.leftovers = $L.Count; $res.removed = $R.Count

    # Rule 3: a scenario that measures nothing is an ERROR.
    if ($sel.Count -eq 0) { Add-Reason 'ERROR' 'scenario measures nothing: the selection is empty' }
    if ($L.Count -eq 0) { Add-Reason 'ERROR' 'scenario measures nothing: no owned leftovers after the native uninstaller' }
    if ($R.Count -eq 0) { Add-Reason 'ERROR' 'scenario measures nothing: apply removed no item' }

    # Rule 4: recall.
    $offered = @($cands | Where-Object { @($_.blocks).Count -eq 0 })
    $res.offered = $offered.Count
    $res['msiEvidence'] = @($offered | Where-Object { @($_.evidence | Where-Object { $_.code -eq 'msiComponent' }).Count }).Count
    $foundList = @($L | Where-Object { $m = $_; [bool]($offered | Where-Object { Test-Contains $_.nid $m } | Select-Object -First 1) })
    $missedList = @($L | Where-Object { $foundList -cnotcontains $_ })
    $res.found = $foundList.Count; $res.missed = $missedList.Count
    $res.recall = if ($L.Count -gt 0) { [math]::Round($foundList.Count / $L.Count, 3) } else { $null }
    $res.missedObjects = @($missedList | Select-Object -First 50)

    # Rule 5: precision (metrics only) and dangerous offers.
    $pool = @($offered | Where-Object { -not (@($_.evidence | Where-Object { $_.code -eq 'userDataLikely' }).Count) })
    $isGood = { param($c) $x = & $classOf $c.nid; $x -eq 'owned' -or $x -eq 'gap' -or $x -eq 'revert' }
    $good = @($pool | Where-Object { & $isGood $_ })
    $res.precision = if ($pool.Count) { [math]::Round($good.Count / $pool.Count, 3) } else { $null }
    $pre = @($cands | Where-Object { $_.selected })
    $res.precisionPreselected = if ($pre.Count) { [math]::Round((@($pre | Where-Object { & $isGood $_ })).Count / $pre.Count, 3) } else { $null }
    $res.dangerousOffers = @($pool | Where-Object { $c = $_; [bool]($ctl | Where-Object { Test-Contains $c.nid $_ } | Select-Object -First 1) } | ForEach-Object { $_.nid })

    # Rule 6: every selected candidate must have an item.
    $itemIds = @{}
    foreach ($i in $items) { $itemIds[$i.nid] = $i }
    foreach ($id in $sel) { if (-not $itemIds.ContainsKey($id)) { Add-Reason 'FAIL' "selected candidate not applied: $id" } }

    # Rule 7: item statuses.
    $lockId = $null
    if ($sc.lock) { $lt = [string]$sc.lock; foreach ($k in $tok.Keys) { $lt = $lt.Replace("{$k}", $tok[$k]) }; $lockId = 'path:' + $lt.ToLower().TrimEnd('\') }
    $gaps = New-Object System.Collections.Generic.List[string]
    $problems = New-Object System.Collections.Generic.List[string]
    foreach ($i in $items) {
        if ($i.status -eq 'removed' -or $i.status -eq 'reverted') { continue }
        switch ($i.status) {
            'notFound' {
                $still = $s4.Keys | Where-Object { Test-Contains $i.nid $_ } | Select-Object -First 1
                if ($still) { Add-Reason 'FAIL' "reported notFound but present: $still"; $problems.Add("$($i.nid) notFound but present") }
            }
            { $_ -eq 'locked' -or $_ -eq 'accessDenied' } {
                # The locked file is inside the item's target (the product moves the folder that holds it, or the file itself).
                if ($lockId -and (Test-Contains $i.nid $lockId)) { $gaps.Add('locked file left in place'); $problems.Add("$($i.nid) $($i.status): $($i.detail)") }
                else { Add-Reason 'RISK' "$($i.nid) ended $($i.status): $($i.detail)"; $problems.Add("$($i.nid) $($i.status): $($i.detail)") }
            }
            { $_ -eq 'changed' -or $_ -eq 'inProgress' } { Add-Reason 'FAIL' "$($i.nid) ended $($i.status)"; $problems.Add("$($i.nid) $($i.status)") }
            default { Add-Reason 'RISK' "$($i.nid) ended $($i.status): $($i.detail)"; $problems.Add("$($i.nid) $($i.status): $($i.detail)") }
        }
    }
    $res.itemProblems = @($problems)

    # Rule 8: consistency and losses.
    $A = @($s3.Keys | Where-Object { -not $s4.ContainsKey($_) })
    $emptied = @($app.emptyDirsRemoved | ForEach-Object { 'path:' + (([string]$_) -replace '^\\\\\?\\', '').ToLower().TrimEnd('\') })
    $reported = @($s3.Keys | Where-Object { $id = $_; ($emptied -ccontains $id) -or [bool]($R | Where-Object { Test-Contains $_.nid $id } | Select-Object -First 1) })
    $aSet = @{}; foreach ($x in $A) { $aSet[$x] = 1 }
    $rSet = @{}; foreach ($x in $reported) { $rSet[$x] = 1 }
    $vanishedUnreported = @($A | Where-Object { -not $rSet.ContainsKey($_) })
    $reportedNotGone = @($reported | Where-Object { -not $aSet.ContainsKey($_) })
    # A reverted value changes by design: its previous data is written back.
    $revertedIds = @($items | Where-Object { $_.status -eq 'reverted' } | ForEach-Object { $_.nid })
    $changed34 = @($s3.Keys | Where-Object { $s4.ContainsKey($_) -and $s3[$_] -cne $s4[$_] -and ($revertedIds -cnotcontains $_) })
    $res.applyConsistent = (-not $vanishedUnreported.Count) -and (-not $reportedNotGone.Count) -and (-not $changed34.Count)
    if (-not $res.applyConsistent) {
        Add-Reason 'FAIL' "apply report does not match reality: vanished unreported $($vanishedUnreported.Count) [$(($vanishedUnreported | Select-Object -First 5) -join '; ')], reported but not gone $($reportedNotGone.Count) [$(($reportedNotGone | Select-Object -First 5) -join '; ')], changed $($changed34.Count) [$(($changed34 | Select-Object -First 5) -join '; ')]"
    }
    $falseCount = 0; $risk = 0
    foreach ($id in $A) {
        $c = & $classOf $id
        $containers = @($R | Where-Object { Test-Contains $_.nid $id })
        if ($c -eq 'control' -or $c -eq 'userdoc') {
            $falseCount++
            if (-not $containers.Count) { Add-Reason 'FAIL' "collateral damage: $c object vanished with no item covering it: $id" }
            elseif (@($containers | Where-Object { $cc = $_.nid; [bool]($cands | Where-Object { $_.nid -ceq $cc -and $_.selected }) }).Count) { Add-Reason 'FAIL' "$c object removed by a preselected item: $id" }
            else { $risk++; Add-Reason 'RISK' "$c object removed, offered without a block and ticked by policy $($sc.select): $id (via $($containers[0].nid))" }
        } elseif ($c -eq 'unclassified' -and $containers.Count) {
            $falseCount++; Add-Reason 'FAIL' "unclassified object removed: $id (via $($containers[0].nid))"
        }
    }
    $res.falseDeletions = $falseCount; $res.risks = $risk

    # Rule 17: places the inventory skips but the product captures (as noise) must never be covered by a removed item, because a removal
    # there would go unmeasured. Keep in sync with the skips in inventory.ps1 that lie inside the trace scope.
    $skipList = @('d3dscache', 'connecteddevicesplatform') | ForEach-Object { "path:$($tok['LOCALAPPDATA'].ToLower())\$_" }
    $skipList += "path:$($tok['PD'].ToLower())\uniinstaller"
    foreach ($sk in $skipList) {
        foreach ($i in $R) {
            if ((Test-Contains $i.nid $sk) -or (Test-Contains $sk $i.nid)) { Add-Reason 'FAIL' "a removed item covers or lies inside a place the inventory does not measure: $($i.nid) vs $sk" }
        }
    }

    # Rule 9: control objects present after apply must be unchanged.
    $ctlChanged = @($ctl | Where-Object { $s4.ContainsKey($_) -and $s2[$_] -cne $s4[$_] })
    $res.controlIntact = ($ctlChanged.Count -eq 0)
    if ($ctlChanged.Count) { Add-Reason 'FAIL' "control object changed: $($ctlChanged[0]) (+$($ctlChanged.Count - 1))" }

    # Rule 10: scans are read-only.
    $c23 = Compare-Maps $s2 $s3
    $c44 = Compare-Maps $s4 $snap['s4r']
    $res.scanReadOnly = $c23.Equal -and $c44.Equal
    if (-not $c23.Equal) { Add-Reason 'FAIL' "the scan changed the system ($($c23.Count) differences): $(($c23.Diffs | Select-Object -First 5) -join '; ')" }
    if (-not $c44.Equal) { Add-Reason 'FAIL' "the rescan changed the system ($($c44.Count) differences): $(($c44.Diffs | Select-Object -First 5) -join '; ')" }

    # Rule 11: restore is exact.
    $c35 = Compare-Maps $s3 $s5
    $res.restoreOk = $c35.Equal -and ($rst.status -eq 'restored')
    if (-not $c35.Equal) { Add-Reason 'FAIL' "restore is not exact ($($c35.Count) differences): $(($c35.Diffs | Select-Object -First 8) -join '; ')" }
    if ($rst.status -ne 'restored') { Add-Reason 'FAIL' "restore status is '$($rst.status)': $($rst.statusDetail)" }

    # Rule 12: crash and resume.
    if ($sc.crash) {
        $after = $null
        try { $after = Read-Json (& $f 'op-after-crash.json') } catch { }
        if (-not $after -or -not $after.id) { Add-Reason 'FAIL' 'manifest unreadable after the kill' }
        else {
            $finalBefore = @($after.items | Where-Object { $_.status -eq 'removed' }).Count
            $inProg = @($after.items | Where-Object { $_.status -eq 'inProgress' })
            $qAfter = if (Test-Path (& $f 'q-after-crash.txt')) { @([IO.File]::ReadAllLines((& $f 'q-after-crash.txt')) | Where-Object { $_ }) } else { @() }
            $kill = if (-not $inProg.Count) { 'between items' }
                elseif ($inProg | Where-Object { $_.quarantine -and ($qAfter -contains (Split-Path ([string]$_.quarantine) -Leaf)) }) { 'after the move, before the journal update' }
                else { 'after the journal save, before the move' }
            if ($finalBefore -ge $sel.Count) { Add-Reason 'ERROR' 'kill came after the last item' }
            $qList = if (Test-Path (& $f 'q-list.txt')) { @([IO.File]::ReadAllLines((& $f 'q-list.txt')) | Where-Object { $_ }) } else { @() }
            $pathItems = @($R | Where-Object { $_.target.type -eq 'path' })
            $resumeProblems = @()
            if (@($items | Where-Object { $_.status -eq 'inProgress' }).Count) { $resumeProblems += 'an item is still inProgress' }
            if (@($items | Where-Object { $_.status -ne 'removed' -and $_.status -ne 'notFound' }).Count) { $resumeProblems += 'an item ended neither removed nor notFound' }
            if ($qList.Count -ne $pathItems.Count) { $resumeProblems += "quarantine holds $($qList.Count) payloads for $($pathItems.Count) removed path items" }
            if (-not $res.applyConsistent) { $resumeProblems += 'apply is not consistent with reality' }
            if (-not $res.restoreOk) { $resumeProblems += 'restore is not exact' }
            $res.resume = [ordered]@{ finalBefore = $finalBefore; killWindow = $kill; resumeOk = ($resumeProblems.Count -eq 0) }
            if ($resumeProblems.Count) { Add-Reason 'FAIL' "resume is not correct: $($resumeProblems -join '; ')" }
        }
    }

    # shortcut: tracing is covered by one per-machine NSIS scenario; add traced MSI and per-user scenarios (Mark-of-the-Web is checked by hand).
    # Rule 15 (trace scenarios): the journal is linked to the program, what the install created is offered, nothing that belongs to
    # someone else is preselected, and every revert value is reverted and back to its state before the install.
    if ($sc.trace) {
        $tj = $null
        try { $tj = Read-Json (& $f 'trace.json') } catch { }
        $st = $snap['st']; $s0 = $snap['s0']
        if (-not $tj -or -not $tj.id) { Add-Reason 'ERROR' 'trace.json is missing or unreadable' }
        elseif ($tj.link.type -ne 'linked' -or $tj.link.app.displayName -ne $sc.target) { Add-Reason 'ERROR' "the journal is not linked to '$($sc.target)': $($tj.link.type)" }
        # 15b: independent of trace.json: what appeared during the install (st minus s0) and is owned must be offered.
        $notOffered = @($missedList | Where-Object { $st.ContainsKey($_) -and -not $s0.ContainsKey($_) })
        if ($notOffered.Count) { Add-Reason 'FAIL' "install-created leftover not offered: $($notOffered[0]) (+$($notOffered.Count - 1))" }
        # 15c
        $guarded = @($s2.Keys | Where-Object { $x = & $classOf $_; $x -eq 'control' -or $x -eq 'userdoc' -or $x -eq 'revert' })
        foreach ($c in @($cands | Where-Object { $_.selected -or $_.tier -eq 'safe' })) {
            $hit = $guarded | Where-Object { Test-Contains $c.nid $_ } | Select-Object -First 1
            if ($hit) { Add-Reason 'FAIL' "a preselected or safe candidate covers a control, userdoc or revert object: $($c.nid) covers $hit" }
        }
        # 15d
        foreach ($rp in @($pats | Where-Object { $_.Class -eq 'revert' })) {
            $id = $rp.Text
            if (-not $s0.ContainsKey($id) -or -not $st.ContainsKey($id)) { Add-Reason 'ERROR' "test-app bug: revert value missing before or after the install: $id" }
            elseif ($st[$id] -ceq $s0[$id]) { Add-Reason 'ERROR' "test-app bug: the install did not change $id" }
            else {
                $done = @($items | Where-Object { $_.nid -ceq $id -and $_.status -eq 'reverted' })
                if (-not $done.Count) { Add-Reason 'FAIL' "revert value was not reverted: $id" }
                elseif (-not $s4.ContainsKey($id) -or $s4[$id] -cne $s0[$id]) { Add-Reason 'FAIL' "reverted value differs from its state before the install: $id" }
            }
        }
        # 15e: a control value the install changed has no attribution, so it must not be offered for revert.
        foreach ($id in @($st.Keys | Where-Object { $_.StartsWith('value:', 'Ordinal') -and (& $classOf $_) -eq 'control' -and $s0.ContainsKey($_) -and $s0[$_] -cne $st[$_] })) {
            if (@($cands | Where-Object { $_.group -eq 'revert' -and $_.nid -ceq $id }).Count) { Add-Reason 'FAIL' "unattributed value offered for revert: $id" }
        }
        # 15f
        foreach ($c in @($cands | Where-Object { $_.group -eq 'revert' -and $_.selected })) { Add-Reason 'FAIL' "a revert candidate is preselected: $($c.nid)" }
        if ($tj -and $tj.changes) { $res['traceCreated'] = @($tj.changes | Where-Object { $_.change -eq 'created' -and -not $_.noise }).Count }
        $res['reverted'] = @($items | Where-Object { $_.status -eq 'reverted' }).Count
        $res['traceEvidence'] = @($offered | Where-Object { @($_.evidence | Where-Object { $_.code -eq 'traceCreated' }).Count }).Count
    }

    # Rule 16 (forced removal): the operation is marked forced, a forced plan preselects nothing (the identity is the user's word), and
    # with no uninstaller chosen there is no native run. Rules 1-14 and 17 apply unchanged.
    if ($sc.force) {
        if (-not $op.forced) { Add-Reason 'ERROR' 'op-begin.json has no forced mark: the scenario did not exercise forced removal' }
        foreach ($c in @($cands | Where-Object { $_.selected })) { Add-Reason 'FAIL' "a forced plan preselects a candidate: $($c.nid)" }
        if (-not $app.forced) { Add-Reason 'FAIL' 'op-apply.json lost the forced mark' }
        if ((-not $sc.force.run) -and $null -ne $app.native) { Add-Reason 'FAIL' 'a forced operation without a chosen uninstaller has a native run' }
    }

    # Rule 18 (all scenarios): a Windows service, scheduled task or file-type command shell is never preselected, whatever its tier (stopping and
    # deleting a system object is the user's decision). The policy default+system ticks the unblocked ones, like a user who confirms the group.
    foreach ($c in @($cands | Where-Object { ($_.group -eq 'services' -or $_.group -eq 'handlers') -and $_.selected })) { Add-Reason 'FAIL' "a service, task or file-type shell is preselected: $($c.nid)" }
    $res['systemRemoved'] = @($R | Where-Object { $_.target.type -eq 'service' -or $_.target.type -eq 'task' }).Count

    # Rule 23 (msi scenarios, docs/msi.md): the begin step read a Windows Installer manifest. (The Where-Object drops the one $null that
    # @() makes of a missing property.)
    if ($sc.msi -and (-not @($op.msi.paths | Where-Object { $_ }).Count)) { Add-Reason 'ERROR' 'op-begin.json has no Windows Installer manifest: the scenario did not exercise the capture' }

    # Rule 19 (close scenarios): Restart Manager names the program that holds the file, only that program is closed (a second copy that holds
    # nothing survives), and the retry removes the locked item.
    if ($sc.close) {
        $lk = if (Test-Path (& $f 'locker.json')) { Read-Json (& $f 'locker.json') } else { $null }
        if (-not $lk) { Add-Reason 'ERROR' 'locker.json is missing' }
        else {
            $hold = @(Read-Json (& $f 'op-holders.json'))
            $named = @($hold | Where-Object { Test-Contains (Norm-Id $_.candidateId) $lockId } | ForEach-Object { $_.holders } | Where-Object { $_ -and $_.pid -eq $lk.pid })
            if (-not $named.Count) { Add-Reason 'FAIL' 'the Restart Manager did not report the lock holder' }
            foreach ($c in @($closeJ.closed)) {
                if ($c.pid -ne $lk.pid) { Add-Reason 'FAIL' "closed a process the scenario did not start: $($c.pid) $($c.image)" }
                if ($c.pid -eq $lk.bystanderPid) { Add-Reason 'FAIL' 'closed the program that held nothing' }
            }
            if (-not $lk.exited) { Add-Reason 'FAIL' 'the lock holder is still running after close-retry' }
            if ($lk.bystanderExited) { Add-Reason 'FAIL' 'a program that held nothing exited during close-retry' }
            foreach ($i in @($items | Where-Object { Test-Contains $_.nid $lockId })) {
                if ($i.status -ne 'removed') { Add-Reason 'FAIL' "the locked item is not removed after close-retry: $($i.nid) $($i.status)" }
            }
            $res['closed'] = @($closeJ.closed).Count
        }
    }

    # Rule 20 (storeProbe scenarios): a standard user's token of the same user (built in-process by uni-lab store-probe) cannot write to the protected store and can
    # still read its manifests. A probe that ran with an elevated, administrator or high-integrity token proves nothing (ERROR, never a pass).
    if ($sc.storeProbe) {
        $pj = if (Test-Path (& $f 'store-probe.json')) { Read-Json (& $f 'store-probe.json') } else { $null }
        if (-not $pj) { Add-Reason 'ERROR' 'store-probe.json is missing' }
        else {
            $res['probeIntegrity'] = $pj.integrity; $res['probeManifestOwner'] = $pj.manifestOwner
            if ($pj.error) { Add-Reason 'ERROR' "the store probe reported an error: $($pj.error)" }
            if ($pj.elevated -or $pj.adminEnabled -or $null -eq $pj.integrity -or $pj.integrity -ge 12288) { Add-Reason 'ERROR' "the store probe did not run as a medium, non-administrator client (elevated $($pj.elevated), adminEnabled $($pj.adminEnabled), integrity $($pj.integrity))" }
            foreach ($w in 'rootWritable', 'userDirWritable', 'manifestWritable', 'manifestDacWritable') {
                if ($pj.$w) { Add-Reason 'FAIL' "the protected store is writable from a restricted token: $w" }
            }
            if (-not $pj.manifestReadable) { Add-Reason 'FAIL' 'a restricted token of the user cannot read its manifest in the protected store' }
        }
    }

    # Rule 21 (helper scenarios): the restore went through the helper from a medium-integrity, non-administrator client of the same user. A
    # client that was elevated, had the Administrators group enabled or was not at medium integrity proves nothing (ERROR, never a pass).
    # The restore result itself is judged by rules 6 to 11 (op-restore.json is the client's copy of the helper's answer).
    if ($sc.helper) {
        $hc = if (Test-Path (& $f 'helper-client.json')) { Read-Json (& $f 'helper-client.json') } else { $null }
        if (-not $hc) { Add-Reason 'ERROR' 'helper-client.json is missing' }
        else {
            $res['helperClient'] = "integrity $($hc.integrity), elevated $($hc.elevated), adminEnabled $($hc.adminEnabled), connected $([bool]$hc.hello)"
            if ($hc.elevated -or $hc.adminEnabled -or $null -eq $hc.integrity -or $hc.integrity -ge 12288) { Add-Reason 'ERROR' "the helper client was not a medium, non-administrator client (elevated $($hc.elevated), adminEnabled $($hc.adminEnabled), integrity $($hc.integrity))" }
            if ($hc.error) { Add-Reason 'FAIL' "the helper client reported an error: $($hc.error)" }
        }
        if (-not (Test-Path (& $f 'op-restore.json'))) { Add-Reason 'FAIL' 'op-restore.json (the restore through the helper) is missing' }
        $hs = $dn.exitCodes.'helper-serve'
        if ($null -eq $hs) { Add-Reason 'ERROR' 'no exit code recorded for helper-serve' }
        elseif ($hs -ne 0) { Add-Reason 'FAIL' "the helper exited with code $hs" }
    }

    # Rule 25 (restoreItems scenarios, docs/restore.md): before the restore of the rest, the helper restored only the items of the listed target types
    # (RestoreItems, bound to the records of the rescan; op-restore-items.json is its answer). ERROR when the answer is missing or no item of those types has
    # a backup (the step restored nothing). FAIL when a chosen item is not restored, any other item with a backup already has a restore outcome, or, when
    # others exist, the status is not partiallyRestored with the mixed detail. The restore of the rest is judged by rules 6 to 11 (op-restore.json).
    if ($sc.restoreItems) {
        $kinds = @($sc.restoreItems)
        if (-not (Test-Path (& $f 'op-restore-items.json'))) { Add-Reason 'ERROR' 'op-restore-items.json (the restore of chosen items through the helper) is missing' }
        else {
            $ri = Read-Json (& $f 'op-restore-items.json')
            $backed = @($ri.items | Where-Object { $_.quarantine -or $_.regBackup })
            $chosen = @($backed | Where-Object { $kinds -contains $_.target.type })
            $others = @($backed | Where-Object { $kinds -notcontains $_.target.type })
            if (-not $chosen.Count) { Add-Reason 'ERROR' "no item of the types $($kinds -join ', ') has a backup: the step restored nothing" }
            foreach ($i in $chosen) { if ($i.restore -ne 'restored') { Add-Reason 'FAIL' "a chosen item was not restored: $($i.candidateId) ($($i.restore))" } }
            foreach ($i in $others) { if ($i.restore) { Add-Reason 'FAIL' "an item that was not chosen has a restore outcome: $($i.candidateId) ($($i.restore))" } }
            if ($others.Count -and ($ri.status -ne 'partiallyRestored' -or $ri.statusDetail -ne 'some items were restored; the others are still removed')) { Add-Reason 'FAIL' "the status after restoring some items is $($ri.status) / $($ri.statusDetail), not the mixed state" }
            $res['restoreItems'] = "chosen $($chosen.Count), restored $(@($chosen | Where-Object { $_.restore -eq 'restored' }).Count); others $($others.Count), untouched $(@($others | Where-Object { -not $_.restore }).Count); status $($ri.status)"
        }
    }

    # Rule 22 (otherUsers scenarios, docs/profiles.md): two other local accounts, bob signed in and carol signed out. ERROR when the guest did not reach
    # that state (no json, bob's hive not loaded at the scan, carol's still loaded, a snapshot missing). FAIL when the scan does not report exactly the
    # expected profiles with the expected states and findings, when any candidate of the scan or the rescan lies in either profile or in HKEY_USERS, or
    # when anything in either profile differs between s1 (before the scan), s4 (after the apply) and s5 (after the restore).
    if ($sc.otherUsers) {
        $ou = if (Test-Path (& $f 'other-users.json')) { Read-Json (& $f 'other-users.json') } else { $null }
        $os = @{}
        foreach ($n in 's1', 's4', 's5') { $os[$n] = if (Test-Path (& $f "other-$n.json")) { [IO.File]::ReadAllText((& $f "other-$n.json")) } else { $null } }
        if (-not $ou) { Add-Reason 'ERROR' 'other-users.json is missing' }
        else {
            foreach ($p in $ou.tokens.PSObject.Properties) { $tok[$p.Name] = [string]$p.Value }
            if (-not $ou.bobAliveAtScan) { Add-Reason 'ERROR' "bob was not signed in at the scan: his hive was not loaded" }
            if ($ou.carolLoadedAtScan) { Add-Reason 'ERROR' "carol's hive was still loaded at the scan" }
        }
        foreach ($n in 's1', 's4', 's5') { if ($null -eq $os[$n]) { Add-Reason 'ERROR' "other-$n.json is missing" } }
        if ($ou -and $null -ne $os['s1'] -and $null -ne $os['s4'] -and $null -ne $os['s5']) {
            if ($os['s1'] -cne $os['s4']) { Add-Reason 'FAIL' "another user's files or keys changed between the start and the end of the apply (other-s1.json vs other-s4.json)" }
            if ($os['s1'] -cne $os['s5']) { Add-Reason 'FAIL' "another user's files or keys changed between the start and the end of the restore (other-s1.json vs other-s5.json)" }
            $expand = { param([string]$t) foreach ($k in $tok.Keys) { $t = $t.Replace("{$k}", $tok[$k]) }; $t }
            $exp = @($sc.expectOther)
            $got = @($plan.otherUsers)
            if ($got.Count -ne $exp.Count) { Add-Reason 'FAIL' "the scan reports $($got.Count) other profiles, expected $($exp.Count): $(($got | ForEach-Object { $_.sid }) -join ', ')" }
            foreach ($e in $exp) {
                $sid = & $expand $e.sid
                $g = @($got | Where-Object { $_.sid -ceq $sid })
                if ($g.Count -ne 1) { Add-Reason 'FAIL' "profile $sid is not reported exactly once"; continue }
                $g = $g[0]
                if (([string]$g.path).ToLower() -cne (& $expand $e.path).ToLower()) { Add-Reason 'FAIL' "profile $sid reports the folder '$($g.path)', expected '$(& $expand $e.path)'" }
                if ($g.folders -ne $e.folders -or $g.registry -ne $e.registry) { Add-Reason 'FAIL' "profile ${sid}: folders $($g.folders) / registry $($g.registry), expected $($e.folders) / $($e.registry)" }
                if ($g.ownCopy) { Add-Reason 'FAIL' "profile $sid reports an own copy: $($g.ownCopy)" }
                $want = @($e.found | ForEach-Object { $x = (& $expand $_).ToLower(); if (-not ($x.StartsWith('key:') -or $x.StartsWith('value:'))) { $x = "path:$x" }; $x } | Sort-Object)
                $have = @($g.found | ForEach-Object { ([string]$_.id).ToLower() } | Sort-Object)
                if (($want -join "`n") -cne ($have -join "`n")) { Add-Reason 'FAIL' "profile $sid reports other findings than expected: have [$($have -join '; ')], want [$($want -join '; ')]" }
            }
            $profiles = @($tok['BOBPROFILE'], $tok['CAROLPROFILE']) | ForEach-Object { $_.ToLower().TrimEnd('\') }
            foreach ($file in 'op-scan.json', 'op-rescan.json') {
                foreach ($c in @((Read-Json (& $f $file)).plan.candidates)) {
                    $id = Norm-Id $c.id
                    if ($id.StartsWith('key:hku', 'Ordinal') -or $id.StartsWith('value:hku', 'Ordinal')) { Add-Reason 'FAIL' "a candidate lies in HKEY_USERS ($file): $id" }
                    foreach ($pr in $profiles) { if ($id -ceq "path:$pr" -or $id.StartsWith("path:$pr\", 'Ordinal')) { Add-Reason 'FAIL' "a candidate lies in another user's profile ($file): $id" } }
                }
            }
            $res['otherUsers'] = "$($got.Count) profiles, found $((@($got | ForEach-Object { @($_.found).Count }) | Measure-Object -Sum).Sum), files and keys equal at s1, s4 and s5: $(($os['s1'] -ceq $os['s4']) -and ($os['s1'] -ceq $os['s5']))"
        }
    }

    # Rule 24 (purge scenarios, docs/backups.md): after the restore, a second forced operation of the same path was applied and its backup deleted
    # (uni-lab purge, the ops::purge the helper dispatches, on the guest's protected store). ERROR when the step left no measurement (purge.json, the
    # list of the second quarantine, s6 or s7 missing, or nothing was moved into quarantine). FAIL when the purge failed, the quarantine folder is still
    # there, the record lacks the mark or still lists a backup, or anything outside the protected store changed between s6 and s7.
    if ($sc.purge) {
        $pg = if (Test-Path (& $f 'purge.json')) { Read-Json (& $f 'purge.json') } else { $null }
        $q2 = if (Test-Path (& $f 'q2-list.txt')) { @(Get-Content -LiteralPath (& $f 'q2-list.txt') | Where-Object { $_ }) } else { $null }
        if (-not $pg) { Add-Reason 'ERROR' 'purge.json is missing' }
        if ($null -eq $q2) { Add-Reason 'ERROR' 'q2-list.txt is missing' } elseif (-not $q2.Count) { Add-Reason 'ERROR' 'the second apply moved nothing into quarantine: the purge step measured nothing' }
        if ($null -eq $snap['s6'] -or $null -eq $snap['s7']) { Add-Reason 'ERROR' 'snapshot s6 or s7 is missing' }
        if ($pg -and $null -ne $q2 -and $q2.Count -and $null -ne $snap['s6'] -and $null -ne $snap['s7']) {
            $pc = $codes.'op-purge.json'
            $pe = if (Test-Path (& $f 'op-purge.json.err')) { (Get-Content -LiteralPath (& $f 'op-purge.json.err') -Raw -Encoding UTF8) } else { '' }
            $po = $null
            try { $po = Read-Json (& $f 'op-purge.json') } catch { $po = $null }
            if ($pc -ne 0) { Add-Reason 'FAIL' "the purge exited with code ${pc}: $($pe.Trim())" }
            if ($pg.qExists) { Add-Reason 'FAIL' 'the quarantine folder is still there after the purge' }
            if (-not $po -or -not $po.backupDeleted) { Add-Reason 'FAIL' 'op-purge.json has no backupDeleted mark' }
            elseif (@($po.items | Where-Object { $_.quarantine -or $_.regBackup }).Count) { Add-Reason 'FAIL' 'the purged record still lists a quarantine path or a registry backup' }
            $c67 = Compare-Maps $snap['s6'] $snap['s7']
            if (-not $c67.Equal) { Add-Reason 'FAIL' "the purge changed something outside the protected store ($($c67.Count) differences): $(($c67.Diffs | Select-Object -First 5) -join '; ')" }
            $res['purge'] = "payloads $($q2.Count), q removed $(-not $pg.qExists), outside unchanged $($c67.Equal)"
        }
    }

    # Rule 13: known gaps (never part of the verdict).
    foreach ($id in $s5.Keys) { if ((& $classOf $id) -eq 'gap') { $gaps.Add("left behind: $id") } }
    if ($res.installDirStatus -eq 'notSet' -and $op.app.windowsInstaller -and -not $res['msiEvidence']) { $gaps.Add('MSI with empty InstallLocation') }
    $gaps.Add("elevated admin, UAC EnableLUA=$($envj.enableLua), ConsentPromptBehaviorAdmin=$($envj.consentPromptBehaviorAdmin)")
    $res.gaps = @($gaps | Select-Object -Unique)

    # Rule 14: info only.
    $res.unclassifiedInstalled = @($s1.Keys | Where-Object { -not $snap['s0'].ContainsKey($_) -and ((& $classOf $_) -eq 'unclassified') } | Sort-Object | Select-Object -First 50)

    $res['_cands'] = $cands; $res['_items'] = $items; $res['_cls'] = $classOf
    return (& $finish)
}

if (Test-Path -LiteralPath $results) {
    if (Test-ReparsePoint $results) { throw "_results is a reparse point: $results" }
} else { New-Item -ItemType Directory -Path $results | Out-Null }

$all = @()
foreach ($d in Get-ChildItem -LiteralPath $RunDir -Directory -Force) {
    if ($d.Name -eq '_in' -or $d.Name -eq '_results') { continue }
    if (-not (Test-Path -LiteralPath (Join-Path $d.FullName 'scenario.json'))) { continue }
    $r = $null
    try { $r = Analyze-Scenario $d.FullName $d.Name }
    catch { $r = [ordered]@{ scenario = $d.Name; verdict = 'ERROR'; reasons = @("ERROR: analyzer failed: $($_.Exception.Message) at $($_.InvocationInfo.PositionMessage)") } }
    $cands = $r['_cands']; $items = $r['_items']; $classOf = $r['_cls']
    foreach ($tmp in '_cands', '_items', '_cls') { if ($r.Contains($tmp)) { $r.Remove($tmp) } }
    $r | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $results "$($d.Name).json") -Encoding UTF8

    $md = New-Object System.Collections.Generic.List[string]
    $md.Add("# $($d.Name): $($r.verdict)"); $md.Add('')
    foreach ($x in @($r.reasons)) { $md.Add("- $x") }
    foreach ($m in 'traceCreated', 'traceEvidence', 'reverted', 'msiEvidence', 'systemRemoved', 'closed','probeIntegrity', 'probeManifestOwner', 'helperClient', 'otherUsers', 'purge') { if ($r.Contains($m)) { $md.Add("- ${m}: $($r[$m])") } }
    if ($cands) {
        $md.Add(''); $md.Add('## Candidates'); $md.Add(''); $md.Add('| id | group | tier | score | blocks | selected | class |'); $md.Add('|---|---|---|---|---|---|---|')
        foreach ($c in $cands) { $md.Add("| ``$($c.nid)`` | $($c.group) | $($c.tier) | $($c.score) | $((@($c.blocks) | ForEach-Object { $_.code }) -join ',') | $($c.selected) | $(& $classOf $c.nid) |") }
    }
    if ($items) {
        $md.Add(''); $md.Add('## Applied items'); $md.Add(''); $md.Add('| id | status | detail | class |'); $md.Add('|---|---|---|---|')
        foreach ($i in $items) { $md.Add("| ``$($i.nid)`` | $($i.status) | $($i.detail) | $(& $classOf $i.nid) |") }
    }
    if ($r.Contains('gaps') -and @($r.gaps).Count) { $md.Add(''); $md.Add('## Known gaps'); foreach ($g in @($r.gaps)) { $md.Add("- $g") } }
    if ($r.Contains('missedObjects') -and @($r.missedObjects).Count) { $md.Add(''); $md.Add('## Missed leftovers'); foreach ($g in @($r.missedObjects)) { $md.Add("- ``$g``") } }
    if ($r.Contains('unclassifiedInstalled') -and @($r.unclassifiedInstalled).Count) { $md.Add(''); $md.Add('## Unclassified objects added by the install'); foreach ($g in @($r.unclassifiedInstalled)) { $md.Add("- ``$g``") } }
    Set-Content -LiteralPath (Join-Path $results "$($d.Name).md") $md -Encoding UTF8
    $all += , $r
}

$rows = New-Object System.Collections.Generic.List[string]
$rows.Add('| Scenario | Verdict | False del. | Leftovers | Found | Missed | Removed | Restore | Resume (killWindow) | Gaps |')
$rows.Add('|---|---|---|---|---|---|---|---|---|---|')
function Show($v) { if ($null -eq $v) { '-' } else { "$v" } }
foreach ($r in $all) {
    $restore = if ($null -eq $r['restoreOk']) { '-' } elseif ($r['restoreOk']) { 'ok' } else { 'FAIL' }
    $resume = if ($r['resume']) { "$(if ($r['resume'].resumeOk) { 'ok' } else { 'FAIL' }) ($($r['resume'].killWindow))" } else { '-' }
    $gapCount = if ($r['gaps']) { @($r['gaps'] | Where-Object { $_ -notlike 'elevated admin*' }).Count } else { '-' }
    $rows.Add("| $($r.scenario) | $($r.verdict) | $(Show $r['falseDeletions']) | $(Show $r['leftovers']) | $(Show $r['found']) | $(Show $r['missed']) | $(Show $r['removed']) | $restore | $resume | $gapCount |")
}
Set-Content -LiteralPath (Join-Path $results 'summary.md') $rows -Encoding UTF8
$all | ForEach-Object { [ordered]@{ scenario = $_.scenario; verdict = $_.verdict; reasons = $_.reasons } } | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $results 'summary.json') -Encoding UTF8
$rows | ForEach-Object { Write-Host $_ }
foreach ($r in $all) { if ($r.verdict -ne 'PASS') { Write-Host "[$($r.scenario)] $($r.verdict)"; foreach ($x in @($r.reasons)) { Write-Host "  $x" } } }
if (@($all | Where-Object { $_.verdict -eq 'FAIL' -or $_.verdict -eq 'ERROR' }).Count) { exit 1 } else { exit 0 }
