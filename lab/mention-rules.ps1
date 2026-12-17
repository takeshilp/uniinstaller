# Host only. Read-only predicates for the main plan (rule 47) and the separate seed (rule 49).
# Never run, resolve or open a name from a report. Keep this file ASCII-only.
function Test-LabPretick($Candidate, [bool]$Unread, [bool]$BlockedRecord, [bool]$Untied = $false) {
    $blocked = @($Candidate.blocks).Count -gt 0 -or $Candidate.tier -eq 'blocked'
    $far = @($Candidate.evidence | Where-Object { $_.code -eq 'traceCreated' -and [string]$_.detail -like '*away from the program*' }).Count -gt 0
    return -not ($blocked -or $Unread -or $BlockedRecord -or $far -or $Untied)
}

function Test-MentionTrail($Report, $Fixture, $Scan) {
    # The program itself remains report-only outside a seeded tree. Native WOW64 mapping
    # is observable in the guest and the two MappedFile values are inventory controls.
    if (-not $Scan.id -or $Report.opId -cne $Scan.id -or $Report.planMs -ne $Scan.plan.createdMs -or
        $null -ne $Scan.plan.mentionIds -or $Report.why -or $Report.error -or $Report.cut -or $Report.dropped -or $Report.userSkipped) {
        'missing, incomplete or stale native registry report, or unexpected integrated system plan'
    }
    $native = @($Report.found | Where-Object { $_.key.hive -eq 'hklm' -and $_.key.path -eq 'software\lab vendor\trailview' -and $_.value -eq 'MappedFile' })
    if ($native.Count -ne 1 -or $native[0].key.view -ne '32' -or $native[0].offered -ne 'yes' -or $native[0].ticked -ne $true) {
        'the native report must find only the 32-bit MappedFile and predict an owned value'
    }

    $owned = @('userVendor', 'machine32', 'icon', 'verb', 'typeLib', 'userPath', 'machinePath', 'jumpList', 'tray')
    $controls = @('sibling', 'machine64', 'otherVendor', 'otherVerb', 'sharedTypeLib', 'indirect', 'untied')
    $labels = $owned + $controls
    if ($Fixture.scanUnchanged -ne $true -or $Fixture.exactRestore -ne $true -or $Fixture.cut) { 'the fixture scan or restore changed the baseline, or the walk was partial' }
    if (@($Fixture.rows).Count -ne $labels.Count -or @($Fixture.selected).Count -ne $owned.Count -or $Fixture.items -ne $owned.Count) {
        'unexpected fixture row, selection or item count'
    }
    $seen = @{}
    function Json-Record($Record) { ConvertTo-Json -InputObject $Record -Depth 32 -Compress }
    foreach ($label in $labels) {
        $matches49 = @($Fixture.rows | Where-Object { $_.label -ceq $label })
        if ($matches49.Count -ne 1) { "$label must appear exactly once"; continue }
        $r = $matches49[0]
        if (-not $r.id -or $seen.ContainsKey([string]$r.id)) { "$label has a missing or repeated id"; continue }
        $seen[[string]$r.id] = 1
        $before = Json-Record $r.before
        if ($null -eq $r.before -or $before -cne (Json-Record $r.final)) { "$label missing or changed after restore" }
        $untied = $label -ceq 'untied'
        $ours = $owned -ccontains $label
        $selected = $Fixture.selected -ccontains $r.id
        if ($ours -or $untied) {
            $c = $r.candidate
            if ($r.count -ne 1 -or $r.marked -ne $true -or $r.targetMatches -ne $true -or $c.id -cne $r.id -or @($c.blocks).Count) {
                "$label missing, duplicated, blocked or bound to the wrong bytes"
            }
            if ($untied -and $c.tier -cne 'review') { 'untied vendor must be marked for review' }
            $want = Test-LabPretick $c $false $false $untied
            if ($want -ne $ours -or $c.selected -ne $want -or $selected -ne $want) { "$label violates rule 47" }
        } elseif ($r.count -ne 0 -or $r.marked -or $null -ne $r.candidate) {
            "$label control was offered"
        }
        if ($ours) {
            $edit = $label -in 'userPath', 'machinePath'
            $status = if ($edit) { 'reverted' } else { 'removed' }
            if ($r.status -cne $status -or $r.backupMatches -ne $true -or $r.restore -cne 'restored') { "$label missing apply, backup or restore" }
            if ($edit) {
                if ($null -eq $r.expectedAfter -or (Json-Record $r.expectedAfter) -cne (Json-Record $r.after) -or $before -ceq (Json-Record $r.after)) {
                    "$label did not remove exactly the owned entries"
                }
            } elseif ($null -ne $r.after) { "$label survived apply" }
        } elseif ($selected -or $r.candidate.selected -or $r.status -or $r.restore -or $before -cne (Json-Record $r.after)) {
            "$label control was ticked, touched or changed"
        }
    }
}
