# Host only. Read-only checks of the isolated volume scenario. No path is taken from a guest report.
function Test-VolumeEvidence($Report, $Done, $Check, $EnvReport) {
    $yes = { param($v) $v -is [bool] -and $v }
    $no = { param($v) $v -is [bool] -and -not $v }
    $number = { param($v, $expected) ($v -is [int] -or $v -is [long]) -and $v -eq $expected }
    $guid = '^\\\\\?\\Volume\{[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}\}\\$'
    if (-not (& $yes $Done.ok) -or -not (& $yes $Check.guest) -or -not (& $yes $Check.elevated) -or
        -not (& $yes $Check.release) -or -not (& $no $EnvReport.labWritable) -or -not (& $number $Done.exitCodes.'check.json' 0)) { return $false }
    if ($Report.first -isnot [string] -or $Report.second -isnot [string] -or $Report.first -notmatch $guid -or
        $Report.second -notmatch $guid -or $Report.first -eq $Report.second) { return $false }
    foreach ($key in 'distinct','fixedNtfs','untouched') { if (-not (& $yes $Report.$key)) { return $false } }
    foreach ($key in 'installed','uninstalled','appDataRemoved','portable','kept') { if (-not (& $yes $Report.existing.$key)) { return $false } }
    foreach ($phase in 'seed','offline','swap','return') {
        $p = $Report.$phase
        $file = "volume-$phase.json"
        if ($p.phase -isnot [string] -or $p.phase -cne $phase -or -not (& $number $Done.exitCodes.$file 0) -or
            -not (& $no $p.token.elevated) -or -not (& $number $p.token.integrity 8192) -or
            -not (& $yes $p.admin.protected) -or -not (& $no $p.user.protected)) { return $false }
        foreach ($row in $p.admin, $p.user) {
            if ($phase -eq 'seed') { $keys = 'moved','fullStopped','sameObject','acl','readOnlyScan','wrongAcl','junction','duplicate' }
            elseif ($phase -eq 'return') { $keys = 'restored','sameObject','retired','replayed' }
            else {
                $keys = 'refused','retained'
                $why = if ($phase -eq 'offline') { 'VOLUME_UNAVAILABLE' } else { 'VOLUME_CHANGED' }
                if ($row.reason -isnot [string] -or $row.reason -cne $why) { return $false }
            }
            foreach ($key in $keys) { if (-not (& $yes $row.$key)) { return $false } }
        }
    }
    return $true
}
