# Host only. Compare the guest's database rows, captured key paths and independent inventory.
# Every generated name is a string key in a snapshot. Never resolve a guest path on this machine.
function Measure-LabMsiTables($Tables, $Manifest, $Scenario, $Tokens, $Snapshots, [scriptblock]$ClassOf) {
    if (-not $Tables.product -or $Tables.product -ne $Manifest.product) { throw 'MSI tables and manifest name different products' }

    # shortcut: these directory ids and literal machine values belong to labmsi.wxs only.
    # Measure transformations and other component types separately before broadening the sample.
    $components = @{}
    foreach ($component in $Tables.components) {
        if ([string]$component.flags -notmatch '^[0-9]+$') { throw 'missing component attributes' }
        $flags = [int]$component.flags
        if (-not $component.id -or -not $component.keyFile -or ($flags -band 36) -or $components.ContainsKey($component.id)) {
            throw 'expected distinct components with file key paths'
        }
        $wide = ($flags -band 256) -ne 0
        $programs = if ($wide) { $Tokens.PF } else { $Tokens.PF86 }
        $dir = switch ($component.directory) {
            'INSTALLFOLDER' { "$programs\Lab Vendor\$($Scenario.target)" }
            'KeepDir'      { "$($Tokens.PD)\Lab Keep Data" }
            'PermDir'      { "$($Tokens.PD)\Lab Permanent Data" }
            'SharedDir'    { "$($Tokens.PD)\Lab Shared Data" }
            default        { throw 'unexpected lab component directory' }
        }
        $components[$component.id] = @{ dir = $dir; view = $(if ($wide) { '64' } else { '32' }); keyFile = $component.keyFile; seen = $false }
    }
    $registered = @{}
    foreach ($path in $Manifest.paths) {
        $id = Norm-Id "path:$($path.path)"
        if ($path.folder -or -not $path.path -or $registered.ContainsKey($id)) { throw 'expected distinct registered files' }
        $registered[$id] = $true
    }
    if (-not $registered.Count -or $registered.Count -ne $components.Count) { throw 'component count differs from the manifest' }

    $declared = @{}
    $files = @{}
    foreach ($file in $Tables.files) {
        $owner = $components[$file.component]
        $leaf = ([string]$file.name).Split('|')[-1]
        if (-not $owner -or -not $file.id -or $files.ContainsKey($file.id) -or -not $leaf -or $leaf -match '[\\/:]') {
            throw 'invalid File row or missing component'
        }
        $files[$file.id] = $true
        $id = Norm-Id "path:$($owner.dir)\$leaf"
        if ($declared.ContainsKey($id)) { throw 'duplicate file target' }
        if ($file.id -ceq $owner.keyFile) {
            if (-not $registered.ContainsKey($id)) { throw 'MSI key file missing from the manifest' }
            $owner.seen = $true
            $declared[$id] = 'keyFile'
        } else { $declared[$id] = 'extraFile' }
    }
    if (@($components.Values | Where-Object { -not $_.seen }).Count) { throw 'missing File row for a component key' }
    foreach ($value in $Tables.registry) {
        $owner = $components[$value.component]
        if (-not $owner -or $value.root -ne '2' -or -not $value.key -or "$($value.key)$($value.name)" -match '[\[\]|]' -or $value.name -in '+','-','*') {
            throw 'expected literal HKLM values in the lab MSI'
        }
        $id = Norm-Id "value:hklm$($owner.view):$($value.key)|$($value.name)"
        if ($declared.ContainsKey($id)) { throw 'duplicate registry target' }
        $declared[$id] = 'registry'
    }

    $installed = @{ keyFile = 0; extraFile = 0; registry = 0 }
    $survived = $installed.Clone()
    $controls = 0
    foreach ($id in $declared.Keys) {
        $kind = $declared[$id]
        $type = if ($kind -eq 'registry') { 'v' } else { 'f' }
        if ($Snapshots.s0.ContainsKey($id) -or -not ([string]$Snapshots.s1[$id]).StartsWith("$type`t")) {
            throw "MSI row not verified as newly installed: $id"
        }
        $installed[$kind]++
        if (-not $Snapshots.s2.ContainsKey($id)) { continue }
        $survived[$kind]++
        $class = & $ClassOf $id
        if ($class -notin 'owned','control') { throw "unclassified surviving MSI row: $id" }
        if ($class -eq 'control' -and $kind -ne 'keyFile') { $controls++ }
    }

    # Runtime markers were deliberately added independently of the MSI.
    $outside = @{}
    foreach ($action in $Scenario.after_install) {
        if ($action.file) { $raw = "path:$($action.file)" }
        elseif ($action.regval) { $raw = "value:$($action.regval)" }
        else { throw 'unrecognised MSI runtime marker' }
        foreach ($name in $Tokens.Keys) { $raw = $raw.Replace("{$name}", $Tokens[$name]) }
        $id = Norm-Id $raw
        if ($outside.ContainsKey($id) -or $declared.ContainsKey($id) -or $Snapshots.s0.ContainsKey($id) -or -not $Snapshots.s1.ContainsKey($id) -or
            -not $Snapshots.s2.ContainsKey($id) -or (& $ClassOf $id) -ne 'owned') { throw "invalid MSI runtime marker: $id" }
        $outside[$id] = $true
    }
    return [ordered]@{
        installed = $installed; afterNative = $survived; controlExtra = $controls
        ownedExtra = $survived.extraFile + $survived.registry - $controls; runtimeOutsideTables = $outside.Count
    }
}

# Require the complete fixture, including positive controls. Leave the observed owned count free.
function Assert-LabMsiCoverage([string]$Name, $Counts) {
    $expected = switch ($Name) {
        'msi-keep' { @{ keyFile = 4; extraFile = 3; registry = 4; controlExtra = 3; runtimeOutsideTables = 2 } }
        { $_ -in 'msi-located', 'msi-bare-x86' } { @{ keyFile = 1; extraFile = 1; registry = 3; controlExtra = 0; runtimeOutsideTables = 5 } }
        default { throw 'unknown MSI measurement scenario' }
    }
    foreach ($metric in $expected.Keys) {
        $count = if ($Counts.installed.ContainsKey($metric)) { $Counts.installed[$metric] } else { $Counts[$metric] }
        if ($count -ne $expected[$metric]) { throw "MSI fixture $metric expected $($expected[$metric]), observed $count" }
    }
}
