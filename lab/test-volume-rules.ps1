# Host only. Synthetic JSON shapes. Never launch software or touch any of the paths they describe.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\volume-rules.ps1"
function Assert-Evidence([bool]$Expected) {
    $ok = Test-VolumeEvidence $p $done $check $guest
    if ($ok -isnot [bool] -or $ok -ne $Expected) { throw "volume evidence mismatch at $($MyInvocation.ScriptLineNumber)" }
}
$done = @{ ok = $true; exitCodes = @{ 'check.json' = 0 } }
$check = @{ guest = $true; elevated = $true; release = $true }
$guest = @{ labWritable = $false }
$p = @{ distinct = $true; fixedNtfs = $true; untouched = $true
    first = '\\?\Volume{01234567-0000-0000-007e-000000000000}\'
    second = '\\?\Volume{12345670-0000-0000-007e-000000000000}\'
    existing = @{ installed = $true; uninstalled = $true; appDataRemoved = $true; portable = $true; kept = $true }
}
foreach ($phase in 'seed','offline','swap','return') {
    $row = switch ($phase) {
        seed { @{ moved = $true; fullStopped = $true; sameObject = $true; readOnlyScan = $true; acl = $true
                  wrongAcl = $true; junction = $true; duplicate = $true } }
        offline { @{ refused = $true; retained = $true; reason = 'VOLUME_UNAVAILABLE' } }
        swap { @{ refused = $true; retained = $true; reason = 'VOLUME_CHANGED' } }
        default { @{ restored = $true; sameObject = $true; retired = $true; replayed = $true } }
    }
    $done.exitCodes["volume-$phase.json"] = 0
    $p[$phase] = @{ phase = $phase; token = @{ integrity = 8192; elevated = $false }
                    admin = $row + @{ protected = $true }; user = $row + @{ protected = $false } }
}
Assert-Evidence $true
$done.exitCodes.Remove('check.json')
Assert-Evidence $false
foreach ($bad in $null, $false, '0', 2) {
    $done.exitCodes['check.json'] = $bad
    Assert-Evidence $false
}
$done.exitCodes['check.json'] = 0
Assert-Evidence $true
foreach ($phase in 'seed','offline','swap','return') {
    foreach ($store in 'admin','user') {
        $row = $p[$phase][$store]
        foreach ($key in @($row.Keys)) {
            $saved = $row[$key]
            $row.Remove($key)
            Assert-Evidence $false
            $row[$key] = 'true'
            Assert-Evidence $false
            $row[$key] = $saved
        }
    }
    $p[$phase].token.elevated = $true
    Assert-Evidence $false
    $p[$phase].token.elevated = $false
    $done.exitCodes["volume-$phase.json"] = '0'
    Assert-Evidence $false
    $done.exitCodes["volume-$phase.json"] = 0
}
Assert-Evidence $true
foreach ($key in @($p.existing.Keys)) {
    $p.existing.Remove($key)
    Assert-Evidence $false
    $p.existing[$key] = 'true'
    Assert-Evidence $false
    $p.existing[$key] = $false
    Assert-Evidence $false
    $p.existing[$key] = $true
}
Assert-Evidence $true
$guest.labWritable = $true
Assert-Evidence $false
$guest.labWritable = $false
$p.second = $p.first
Assert-Evidence $false
