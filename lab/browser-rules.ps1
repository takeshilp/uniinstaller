# Rule 30. Pure checks on normalized candidates and snapshots. No registry or guest access.
function Test-BrowserPolicies($Candidates, $Snapshots) {
    $chrome = 'value:hklm64:software\policies\google\chrome\extensioninstallforcelist|2'
    $edge = 'value:hklm64:software\policies\microsoft\edge\extensioninstallforcelist|1'
    foreach ($id in $chrome, $edge) {
        $rows = @($Candidates | Where-Object { $_.nid -ceq $id })
        if ($rows.Count -ne 1 -or $rows[0].selected -ne $false -or
                -not @($rows[0].blocks | Where-Object { $_.code -ceq 'browserPolicy' }).Count) {
            "missing or actionable installation policy: $id"
        }
        if ($null -eq $Snapshots['s1'] -or -not $Snapshots['s1'].ContainsKey($id)) {
            "installation policy missing before scan: $id"
            continue
        }
        foreach ($state in 's2', 's3', 's4', 's4r', 's5') {
            $snap = $Snapshots[$state]
            if ($null -eq $snap -or -not $snap.ContainsKey($id) -or $snap[$id] -cne $Snapshots['s1'][$id]) {
                "policy changed or missing at ${state}: $id"
            }
        }
    }
}
