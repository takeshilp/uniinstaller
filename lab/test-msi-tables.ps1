# Host tests, synthetic objects only. Real view folding is covered by msi-bare-x86.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\msi-tables.ps1"
function Norm-Id([string]$Id) { return $Id.ToLowerInvariant() }

function Test-Measurement([scriptblock]$Edit = {}, [string]$Refuse = '') {
    $tokens = @{ PF = 'Z:\Programs'; PF86 = 'Z:\Programs32'; PD = 'Z:\Data' }
    $scenario = @{ target = 'Sample'; after_install = @(@{ file = '{PD}\runtime.bin' }) }
    $folder = 'z:\programs32\lab vendor\sample'
    $key = "path:$folder\main.exe"
    $sibling = "path:$folder\another file.txt"
    $value = 'value:hklm32:software\lab vendor\sample|'
    $run = 'path:z:\data\runtime.bin'
    $manifest = @{ product = 'product'; paths = @(@{ path = "$folder\main.exe"; folder = $false }) }
    $tables = @{
        product = 'product'
        components = @(@{ id = 'main'; flags = '0'; directory = 'INSTALLFOLDER'; keyFile = 'exe' })
        files = @(@{ id = 'exe'; component = 'main'; name = 'main.exe' },
                   @{ id = 'txt'; component = 'main'; name = 'ANOTHE~1.TXT|Another File.txt' })
        registry = @(@{ component = 'main'; root = '2'; key = 'Software\Lab Vendor\Sample'; name = '' })
    }
    $snap = @{ s0 = @{}; s1 = @{}; s2 = @{} }
    foreach ($id in $key,$sibling,$run) { $snap.s1[$id] = "f`t12" }
    $snap.s1[$value] = "v`thash"
    $snap.s2[$run] = $snap.s1[$run]
    $classes = { param($Name) if ($Name -eq $value) { 'control' } else { 'owned' } }.GetNewClosure()

    . $Edit
    try { $metrics = Measure-LabMsiTables $tables $manifest $scenario $tokens $snap $classes }
    catch {
        if ($Refuse -and $_.Exception.Message.Contains($Refuse)) { return }
        throw
    }
    if ($Refuse) { throw "malformed fixture accepted, expected $Refuse" }
    if ($metrics.installed.keyFile -ne 1 -or $metrics.installed.extraFile -ne 1 -or
        $metrics.installed.registry -ne 1 -or $metrics.runtimeOutsideTables -ne 1) { throw 'incorrect installed inventory' }
    return $metrics
}

$clean = Test-Measurement
if ($clean.ownedExtra -or $clean.controlExtra -or $clean.afterNative.keyFile) { throw 'clean removal counted' }
$live = Test-Measurement { $snap.s2 = $snap.s1.Clone() }
if ($live.ownedExtra -ne 1 -or $live.controlExtra -ne 1 -or $live.afterNative.keyFile -ne 1 -or
    $live.afterNative.extraFile -ne 1 -or $live.afterNative.registry -ne 1) { throw 'surviving rows misclassified' }

Test-Measurement { $tables.product = 'other' } 'different products'
Test-Measurement { $manifest.paths = @() } 'component count'
Test-Measurement { $manifest.paths[0].path = 'Z:\Data\main.exe' } 'missing from the manifest'
Test-Measurement { $tables.components[0].Remove('flags') } 'missing component attributes'
Test-Measurement { $tables.components[0].flags = '4' } 'file key paths'
Test-Measurement { $tables.components[0].keyFile = 'absent' } 'missing File row'
Test-Measurement { $tables.files[1].component = 'other' } 'missing component'
Test-Measurement { $tables.files[1].name = 'MAIN.exe' } 'duplicate file target'
Test-Measurement { $tables.files[1].name = '..\other' } 'invalid File row'
Test-Measurement { $tables.registry[0].root = '1' } 'literal HKLM'
Test-Measurement { $tables.registry[0].key = 'SOFTWARE\[NAME]' } 'literal HKLM'
Test-Measurement { $tables.registry += $tables.registry[0] } 'duplicate registry'
Test-Measurement { $snap.s0[$key] = $snap.s1[$key] } 'newly installed'
Test-Measurement { $snap.s1.Remove($value) } 'newly installed'
Test-Measurement { $snap.s2[$value] = $snap.s1[$value]; $classes = { 'unknown' } } 'unclassified'
Test-Measurement { $snap.s2.Remove($run) } 'runtime marker'
Test-Measurement { $scenario.after_install += $scenario.after_install[0] } 'runtime marker'
$expected = @{ installed = @{ keyFile = 4; extraFile = 3; registry = 4 }; controlExtra = 3; runtimeOutsideTables = 2 }
Assert-LabMsiCoverage 'msi-keep' $expected
$expected.controlExtra = 2
try { Assert-LabMsiCoverage 'msi-keep' $expected; throw 'missing control accepted' }
catch { if (-not $_.Exception.Message.Contains('controlExtra expected 3')) { throw } }
$ordinary = @{ installed = @{ keyFile = 1; extraFile = 1; registry = 3 }; controlExtra = 0; runtimeOutsideTables = 5 }
Assert-LabMsiCoverage 'msi-bare-x86' $ordinary
Assert-LabMsiCoverage 'msi-located' $ordinary
Write-Output 'MSI table comparison passed'

function Test-RunReport([scriptblock]$Edit = {}, [string]$Refuse = '') {
    $root = 'Software\Microsoft\Windows\CurrentVersion\Run'
    $id = Norm-Id "value:hkcu64:$root|Tray"
    $file = 'Z:\Sample\demo.exe'
    $manifest = @{ paths = @(@{ path = $file; folder = $false }) }
    $row = @{ key = @{ hive = 'hkcu'; view = '64'; path = $root }; kind = 'run'; value = 'Tray'; missing = $true; path = $file }
    $plan = @{ installDirStatus = @{ type = 'notSet' }; references = @{ found = @($row) }; candidates = @(@{ id = 'key:hkcu64:software\sample' }) }
    $snap = @{}
    foreach ($stage in 's1','s2','s3','s4','s4r','s5') { $snap[$stage] = @{ $id = "v`tString|abc" } }
    $snap.s1[(Norm-Id "path:$file")] = "f`tdata"
    . $Edit
    try { Assert-LabMsiRunReport $plan $manifest $snap 'Tray' }
    catch {
        if ($Refuse -and $_.Exception.Message.Contains($Refuse)) { return }
        throw
    }
    if ($Refuse) { throw "missing refusal: $Refuse" }
}
Test-RunReport
Test-RunReport { $plan.installDirStatus.type = 'rejected' } 'no install folder'
Test-RunReport { $snap.s2[(Norm-Id "path:$file")] = "f`tdata" } 'did not disappear'
Test-RunReport { $plan.references.found = @() } 'expected one Run reference'
Test-RunReport { $row.missing = $false } 'expected one Run reference'
Test-RunReport { $row.path = 'Z:\Sample\other.exe' } 'expected one Run reference'
Test-RunReport { $row.key.hive = 'hklm' } 'another value'
Test-RunReport { $plan.candidates += @{ id = $id; selected = $false } } 'offered for removal'
Test-RunReport { $snap.s3.Remove($id) } 'changed in s3'
Test-RunReport { $snap.s5[$id] = 'other' } 'changed in s5'
Write-Output 'MSI startup report checks passed'
