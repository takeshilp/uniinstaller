# Host, read-only over guest output: manifest comparison, metrics and verdicts. Writes only under <RunDir>\_results.
# It parses JSON and TSV and never executes, deletes or follows anything from the guest folders. Keep this file ASCII-only.
# shortcut: rules 30, 32, 45, 47 and 49-53 have focused tests, add synthetic runs for other rules if they change often.
param([Parameter(Mandatory)][string]$RunDir)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\mention-rules.ps1"
. "$PSScriptRoot\msi-tables.ps1"
. "$PSScriptRoot\rescan-trees.ps1"
. "$PSScriptRoot\volume-rules.ps1"
. "$PSScriptRoot\browser-rules.ps1"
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
# A firewall rule id (firewall:<id>) is its own kind. A service candidate (service:<name>) is the same object as its key under Services; a task id (task:<path>) is its own kind.
function Norm-Id([string]$id) {
    $x = (($id.ToLower() -replace '^revert:', 'value:') -replace '^service:', 'key:hklm64:system\currentcontrolset\services\') -replace '^(key|value):hkcu32:', '$1:hkcu64:'
    # A rule made by netsh has a random GUID for an id: the lab app makes exactly one such rule, so all of them fold to one name (docs/firewall.md).
    $x = $x -replace '^firewall:\{[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}\}$', 'firewall:{random-guid}'
    # HKLM\SOFTWARE\Policies is shared between the views (not redirected): the 32-bit snapshot read is the 64-bit key (docs/bugs-lab-scenarios.md).
    $x = $x -replace '^(key|value):hklm32:(software\\policies\\)', '$1:hklm64:$2'
    return ($x -replace '^(key|value):hklm32:(software\\microsoft\\windows\\currentversion\\app paths\\)', '$1:hklm64:$2')
}
function New-Map { New-Object 'System.Collections.Generic.Dictionary[string,string]' ([StringComparer]::Ordinal) }
# Windows adds and removes empty locale folders (xx-yy) of its own components in the background (docs/bugs-lab-scenarios.md): the folder entries
# themselves are not compared; files inside still are, and rule 17 fails a removed item that covers or lies inside one of these parents.
$script:LocaleParents = @('c:\program files (x86)\common files\microsoft shared\msinfo', 'c:\program files (x86)\windows media player',
    'c:\program files (x86)\windows nt\tabletextservice', 'c:\program files\windows defender advanced threat protection',
    'c:\program files\windows media player', 'c:\program files\windows nt\tabletextservice')
function Test-LocaleNoise([string]$Type, [string]$Id) {
    if ($Type -ne 'd' -or $Id -notmatch '^path:(.+)\\[a-z]{2}-[a-z]{2}$') { return $false }
    return $script:LocaleParents -contains $Matches[1]
}

function Load-Tsv([string]$Path, $Errors) {
    $map = New-Map
    if (-not (Test-Path -LiteralPath $Path)) { return $null }
    foreach ($line in [IO.File]::ReadAllLines($Path)) {
        $parts = $line.Split("`t")
        if ($parts.Count -lt 2) { continue }
        if ($parts[0] -eq 'e') { [void]$Errors.Add("$($parts[1]) $($parts[2])"); continue }
        $nid = Norm-Id $parts[1]
        if (Test-LocaleNoise $parts[0] $nid) { continue }
        $map[$nid] = $parts[0] + "`t" + $(if ($parts.Count -gt 2) { $parts[2] } else { '' })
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
        elseif ($Policy -eq 'default+lookalike') { $_.selected -or ($_.group -eq 'lookalike' -and $free) }
        elseif ($Policy -eq 'default+system') { $_.selected -or (($_.group -eq 'services' -or $_.group -eq 'handlers' -or $_.group -eq 'browser' -or $_.group -eq 'policies') -and $free) }
        else { $free -and -not (@($_.evidence | Where-Object { $_.code -eq 'userDataLikely' }).Count) }
    } | ForEach-Object { Norm-Id $_.id })
}

function Analyze-Scenario([string]$Dir, [string]$Name) {
    $reasons = New-Object System.Collections.Generic.List[object]
    function Add-Reason([string]$Level, [string]$Text) { $reasons.Add([pscustomobject]@{ level = $Level; text = $Text }) }
    $res = [ordered]@{ scenario = $Name; verdict = 'PASS'; reasons = @(); policy = $null; elevated = $null; labWritable = $null
        native = $null; installDirStatus = $null; selected = $null; leftovers = $null; found = $null; missed = $null; recall = $null
        offered = $null; precision = $null; precisionPreselected = $null; dangerousOffers = $null; removed = $null; falseDeletions = $null
        risks = $null; controlIntact = $null; scanReadOnly = $null; applyConsistent = $null; restoreOk = $null; ruleIdsChanged = $null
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

    if ($sc.volumeQuarantine) {
        if (-not $dn.ok -or -not $chk.guest -or -not $chk.release -or -not $chk.elevated -or
            -not $envj -or $envj.labWritable -ne $false -or -not (Test-Path -LiteralPath (& $f 'volume-quarantine.json') -PathType Leaf)) {
            Add-Reason 'ERROR' "volume fixture or guest checks incomplete: $($dn.error)"
            return (& $finish)
        }
        $p = Read-Json (& $f 'volume-quarantine.json')
        if (-not (Test-VolumeEvidence $p $dn $chk $envj)) {
            Add-Reason 'FAIL' 'missing or inconsistent two-volume evidence for both stores'
        } else {
            $res['volumeQuarantine'] = 'two fixed NTFS volumes, both stores, full journal, uninstall, portable, detach, swap, restore and purge'
        }
        return (& $finish)
    }

    # Rule 31 (menu probe, docs/explorer-menu.md S0): no uninstall flow; the table of what each key set showed and the choice. Judged alone.
    if ($sc.menuProbe) {
        if (-not (Test-Path (& $f 'menu-probe.json'))) { Add-Reason 'ERROR' 'menu-probe.json is missing'; return (& $finish) }
        $mp = Read-Json (& $f 'menu-probe.json')
        $lines = foreach ($v in @($mp.variants)) { "$($v.name): " + ((@($v.items.PSObject.Properties) | ForEach-Object { "$($_.Name)=$($_.Value.count)" }) -join ' ') }
        $res['menuProbe'] = ($lines -join ' / ') + " / multi single=$($mp.multi.'single=True'.count) default=$($mp.multi.'single=False'.count) / chosen $($mp.chosen) ($($mp.why))"
        if (-not $mp.chosen) { Add-Reason 'FAIL' 'no key set gives one item on .exe, .lnk and folder' }
        return (& $finish)
    }

    # Rules 32 (Explorer menu), 45 (portable copy) and 53 (published packages) require all guest steps.
    # Older scenario files did not require a working WebView2 window. Keep their gaps visible when reanalyzing old runs.
    if ($sc.ownMenu -or $sc.portable -or $sc.releasePackages) {
        if ($sc.releasePackages) {
            $file = 'release-packages.json'; $key = 'releasePackages'
            $required = 'zip', 'portable', 'setup', 'installed'
        } elseif ($sc.ownMenu) {
            $file = 'own-menu.json'; $key = 'ownMenu'
            $required = '1', '1a', '1b', '2', '3', '3b', '4', '5', '5a', '5b', '6', '6b'
        } else {
            $file = 'portable.json'; $key = 'portable'
            $required = '0a', '0', '1', '1b', '2', '2b', '3'
        }
        if (-not (Test-Path (& $f $file))) { Add-Reason 'ERROR' "$file is missing"; return (& $finish) }
        $record = Read-Json (& $f $file)
        $rows = @($record.rows)
        if ($sc.releasePackages) {
            # PowerShell coerces a nonempty string to true when a boolean is on the left of -cne.
            if ($sc.version -isnot [string] -or $sc.version -cnotmatch '\A[0-9]+\.[0-9]+\.[0-9]+\z' -or
                $record.version -isnot [string] -or $record.version -cne $sc.version) {
                Add-Reason 'FAIL' "unexpected release version '$($record.version)', expected '$($sc.version)'"
            }
        }
        if ($sc.requireWindow -or $sc.releasePackages) {
            $ids = @($rows | ForEach-Object { ([string]$_.name -split ' ')[0] })
            if ($ids.Count -ne $required.Count -or @(Compare-Object $required $ids).Count) { Add-Reason 'FAIL' "unexpected or missing steps in $file (got $($ids -join ', '))" }
        } elseif ($sc.portable) {
            if ($rows.Count -lt 6) { Add-Reason 'FAIL' "only $($rows.Count) of 6 rows were recorded" }
            $res.gaps += 'This run did not verify the portable window, WebView2 profile or AppData folders (docs/manual-checks.md M2)'
        }
        $failed = 0
        foreach ($r in $rows) {
            if (-not $sc.requireWindow -and -not $sc.releasePackages -and $r.gap -and -not $r.ok) { $res.gaps += "$($r.name): $($r.detail)" }
            elseif ($r.ok -isnot [bool] -or -not $r.ok -or $r.gap) { $failed++; Add-Reason 'FAIL' "step '$($r.name)': $($r.detail)" }
        }
        $res[$key] = "$($rows.Count) steps, $failed failed, $($res.gaps.Count) known gaps"
        if ($sc.releasePackages) {
            $res['releaseVersion'] = $record.version
            $res['releasePackages'] = "v$($record.version), $($res[$key])"
        }
        return (& $finish)
    }

    # Rule 37 (sig-offline, docs/signatures.md): signature checks make no network request. Judged alone: no uninstall flow ran. Every product run (`uni-lab sig`, the product's own
    # Low worker) must leave every observer silent (the listeners on 80, 8080 and 389, the CAPI2 URL events, the lab names in the DNS-Client log, the SMBClient log); every
    # positive control (the same files through WinVerifyTrust with full revocation and the network allowed) must be seen by its observer, because a silent observer that
    # cannot see traffic proves nothing. The states of the three phases, the Microsoft copies and the Administrators-only file are checked; a state that differs from the
    # plan is a RISK (the measured fact goes into docs/signatures.md), a lost control or a request is a FAIL. Requests are attributed to a process (the listeners name the client, CAPI2 events carry `ProcessName`): only `uni-lab.exe` (the product and the controls) or an unnamed client counts against a product run; the harness's own PowerShell and the system's services (svchost, Defender) are listed apart (`capiOther`, `tcp*` against `tcp*Prod`). The Windows build is recorded for the UI's no-network line.
    if ($sc.sigOffline) {
        if (-not (Test-Path (& $f 'sig-offline.json'))) { Add-Reason 'ERROR' 'sig-offline.json is missing'; return (& $finish) }
        $so = Read-Json (& $f 'sig-offline.json')
        foreach ($st in @($so.steps)) { if (-not $st.ok) { Add-Reason 'FAIL' "step '$($st.name)' failed: $($st.detail)" } }
        $silent = 'tcp80Prod', 'tcp8080Prod', 'tcp389Prod', 'capiIp', 'capiAia', 'capiNx', 'capiFile', 'capiLdap', 'dnsLab', 'dnsNx', 'smb'
        $runs = @($so.runs)
        $product = @($runs | Where-Object { $_.label -notlike 'control-*' })
        if (-not $product.Count) { Add-Reason 'FAIL' 'no product run was recorded' }
        foreach ($r in $product) {
            $seen = @($silent | Where-Object { $r.saw.$_ -gt 0 } | ForEach-Object { "$_=$($r.saw.$_)" })
            if ($seen.Count) { Add-Reason 'FAIL' "the product run '$($r.label)' reached the network or was seen by an observer: $($seen -join ', ')" }
            elseif ($r.saw.capiUrls -gt 0) { Add-Reason 'FAIL' "the product run '$($r.label)': CAPI2 logged $($r.saw.capiUrls) URL(s) for uni-lab.exe ($($r.saw.capiMs) of them Microsoft ones); read sig/capi-urls.txt" }
        }
        # controls: each class must be seen in one of the two control runs
        $ctl = @($runs | Where-Object { $_.label -like 'control-p*' })
        $any = { param($k) @($ctl | Where-Object { $_.saw.$k -gt 0 }).Count -gt 0 }
        $classes = [ordered]@{ httpIp = @('tcp8080Prod', 'capiIp'); httpName = @('tcp80Prod', 'capiAia'); smb = @('smb', 'capiFile'); ldap = @('tcp389Prod', 'capiLdap'); dnsOnly = @('dnsNx', 'capiNx') }
        $seenClasses = @()
        foreach ($c in $classes.Keys) {
            if (@($classes[$c] | Where-Object { & $any $_ }).Count) { $seenClasses += $c } else { Add-Reason 'FAIL' "positive control for the class '$c' was not seen by any observer ($($classes[$c] -join ' or ')): that observer proves nothing" }
        }
        # The AuthRoot download is a documented GAP, not a pass: in the guest Windows never attempted it from uni-lab.exe, even with the root removed, the cryptnet URL caches and the
        # root-update list cleared (the root came back with no request from the process). The product's own runs in that state (`authroot`, `authrootcold`) are still judged above
        # like every product run; only the missing positive control is reported as a known gap (the verdict is PASS when every other rule holds), with the reason (docs/signatures.md "What the lab proved").
        $ar = @($runs | Where-Object { $_.label -eq 'control-authroot' })
        $arSeen = $ar.Count -and ($ar[0].saw.tcp80Prod -gt 0 -or $ar[0].saw.capiMs -gt 0)
        $gaps = @()
        if (-not $arSeen) {
            $gaps += "AuthRoot download of a missing Microsoft root: not demonstrated. With the root removed from Root and AuthRoot, the cryptnet URL caches and EncodedCtl cleared (root present before the control: $($so.record.authrootPresentBeforeControl), after: $($so.record.authrootPresentAfterControl)), Windows made no request from uni-lab.exe (no port 80 hit, no Microsoft URL in CAPI2), so the observer for that class is unproven; the product's own runs in the same state were silent"
        }
        # states
        $state = { param($ph, $leaf) $x = @($so.phases.$ph.files | Where-Object { $_.path -like "*$leaf*" }); if ($x.Count) { $x[0].signature } else { $null } }
        $expect = @{ p1 = @('untrusted', 'chain'); p2 = @('untrusted', 'root'); p3 = @('valid', $null) }
        $measured = @()
        foreach ($ph in 'p1', 'p2', 'p3') {
            foreach ($c in $classes.Keys) {
                $g = & $state $ph "leaf-$c.exe"
                $got = if ($g) { "$($g.state)/$($g.why)" } else { 'missing' }
                $want = if ($expect[$ph][1]) { "$($expect[$ph][0])/$($expect[$ph][1])" } else { $expect[$ph][0] + '/' }
                if ($ph -eq 'p3' -and $g -and $g.state -eq 'valid' -and $g.microsoft) { Add-Reason 'FAIL' "the lab leaf '$c' is called Microsoft in phase 3" }
                elseif ($got.TrimEnd('/') -ne $want.TrimEnd('/')) { Add-Reason 'RISK' "phase $ph, class '$c': measured $got, the plan says $want" }
            }
            $g = & $state $ph 'leaf-httpIp.exe'; $measured += "$ph=$(if ($g) { "$($g.state)/$($g.why)" } else { 'missing' })"
        }
        foreach ($n in 'ntdll.dll', 'cmd.exe') {
            $g = & $state 'ms' $n
            if (-not $g -or $g.state -ne 'valid') { Add-Reason 'FAIL' "the copy of $n is $(if ($g) { "$($g.state)/$($g.why)" } else { 'missing' }), expected valid" }
        }
        $g = & $state 'admin' 'admin-only.exe'
        if (-not $g -or $g.state -ne 'unchecked' -or $g.why -ne 'denied') { Add-Reason 'FAIL' "the Administrators-only file is $(if ($g) { "$($g.state)/$($g.why)" } else { 'missing' }) from the elevated parent, expected unchecked/denied (the worker opens as itself, never with the window's rights)" }
        foreach ($ph in 'p1', 'p2', 'p3', 'ms', 'admin', 'authroot', 'authrootcold') {
            $d = $so.phases.$ph
            if (-not $d) { Add-Reason 'FAIL' "the run '$ph' left no result"; continue }
            if (-not $d.elevated) { Add-Reason 'FAIL' "the run '$ph' was not made by the elevated guest process: the elevated-parent proof is void" }
            if ($d.lastError) { Add-Reason 'FAIL' "the run '$ph' reports: $($d.lastError)" }
            if (@($d.files | Where-Object { $_.signature.why -eq 'failed' -or $_.signature.why -eq 'timeout' }).Count) { Add-Reason 'FAIL' "the run '$ph' has a file the worker could not answer for (failed or timeout)" }
        }
        $au = & $state 'authroot' '\'
        $res['sigOffline'] = "Windows $($so.record.build) ($($so.record.edition)), $($product.Count) product runs, $(@($product | Where-Object { $r = $_; @($silent | Where-Object { $r.saw.$_ -gt 0 }).Count -eq 0 }).Count) of them silent, controls seen: $($seenClasses -join ', ')$(if ($arSeen) { ', authroot' } else { ' (authroot: gap)' }), states $($measured -join ' '), authroot $($so.record.authrootRoot) via $($so.record.authrootFile) -> $(if ($au) { "$($au.state)/$($au.why)" } else { 'missing' }), removed $($so.record.authrootRemoved)"
        $res.gaps = $gaps
        return (& $finish)
    }

    # Rule 38 (sig-container, docs/signatures.md, roadmap 6b): the signature worker in its own AppContainer. Judged alone: no uninstall flow ran. FAIL: a step failed; no container worker could be
    # started; the guest state changed around the container starts (b: registry key names, folders, loopback exemptions, firewall rules, any trace of a container SID or of the moniker
    # prefix); the container's hello is not "AppContainer, no capability, cannot list the profile, Low, not elevated"; a container probe reached a file of the profile, a TCP or UDP
    # endpoint, a share, or the pipe of a pipe without an ACE for it (DNS is recorded, not judged); a container answer that is `valid` where Low's is not, or that loses `distrusted`; a
    # product run (either mode) seen by any observer of rule 37, or a lost positive control. RISK: a control that did not work (the probe class is then unproven), a state that differs from
    # Low's in the safe direction, an ACE that was needed to start (stage 2 or 3), a hello `restricted`. The Windows build is recorded for the UI.
    if ($sc.sigContainer) {
        if (-not (Test-Path (& $f 'sig-container.json'))) { Add-Reason 'ERROR' 'sig-container.json is missing'; return (& $finish) }
        $so = Read-Json (& $f 'sig-container.json')
        foreach ($st in @($so.steps)) { if (-not $st.ok) { Add-Reason 'FAIL' "step '$($st.name)' failed: $($st.detail)" } }
        $summary = New-Object System.Collections.Generic.List[string]
        # a: the start
        $stage = [int]$so.record.aStage
        if ($stage -eq 0) { Add-Reason 'FAIL' "no container worker could be started: $(@($so.record.aDetail) -join ' | ')" }
        elseif ($stage -gt 1) { Add-Reason 'RISK' "the container worker started only after an ACE for ALL APPLICATION PACKAGES (stage $stage): $(@($so.record.aDetail) -join ' | ')" }
        $summary.Add("start stage $stage")
        # b: the state
        $sd = @($so.stateDiff)
        # Windows changes unrelated keys during a 20 minute run (a system package's Internet Settings cache keys appeared in run 20261212-124607): only a difference that names our moniker or
        # one of the container SIDs of this run is a leftover of ours (FAIL); any other is listed as a RISK.
        $mySids = @(@('a-start-1.json', 'a-start-2.json', 'a-start-3.json', 'a-start-pf.json') | ForEach-Object { if (Test-Path (& $f $_)) { (Read-Json (& $f $_)).containerSid } } | Where-Object { $_ })
        $ours = @($sd | Where-Object { $e = "$_"; $e -match 'sigworker' -or @($mySids | Where-Object { $e.Contains($_) }).Count })
        $other = @($sd | Where-Object { $e = "$_"; -not ($e -match 'sigworker' -or @($mySids | Where-Object { $e.Contains($_) }).Count) })
        if ($ours.Count) { Add-Reason 'FAIL' "the profile left traces after its removal ($($ours.Count)): $(($ours | Select-Object -First 8) -join ' ; ')" }
        if ($other.Count) { Add-Reason 'RISK' "the guest state changed in $($other.Count) entries that do not name the container (unrelated Windows activity): $(($other | Select-Object -First 3) -join ' ; ')" }
        if ($null -ne $so.record.removeExit -and [int]$so.record.removeExit -ne 0) { Add-Reason 'FAIL' "removing the profile (the uninstaller's --remove-sig-container) exited $($so.record.removeExit)" }
        if ($null -ne $so.record.profileSeenWhilePresent -and [int]$so.record.profileSeenWhilePresent -eq 0) { Add-Reason 'RISK' 'the state script found nothing of the profile while it existed: the state difference is unproven' }
        $summary.Add("state diff after the profile removal $($sd.Count) over $($so.record.sidsUsed) SIDs; the profile added $(@($so.record.profileAdded).Count) entries while it existed")
        # c: the hello
        $hc = $so.record.helloContainer
        if ($hc) {
            if (-not $hc.appContainer -or [int]$hc.caps -ne 0 -or $hc.profile -or [int]$hc.rid -ne 4096 -or $hc.elevated) { Add-Reason 'FAIL' "the container hello is wrong: appContainer $($hc.appContainer) caps $($hc.caps) profile $($hc.profile) rid $($hc.rid) elevated $($hc.elevated)" }
            if ($hc.restricted) { Add-Reason 'RISK' 'the container token reads IsTokenRestricted true: the hello must ignore it in container mode (docs/signatures.md)' }
            $summary.Add("hello rid $($hc.rid) appContainer $($hc.appContainer) caps $($hc.caps) profile $($hc.profile) restricted $($hc.restricted)")
        } else { Add-Reason 'FAIL' 'no container hello was recorded' }
        $hl = $so.record.helloLow
        if ($hl -and $hl.appContainer) { Add-Reason 'FAIL' 'the Low control worker reads as an AppContainer' }
        # probes by label and class
        $probe = { param($label) @($so.probes | Where-Object { $_.label -eq $label }) | Select-Object -First 1 }
        $classOf = {
            param($a)
            if ($a -match '^read:\\\\') { 'unc' } elseif ($a -match '^read:') { 'profile-read' } elseif ($a -match '^list:') { 'profile-list' }
            elseif ($a -match '^tcp:127\.') { 'tcp4-loop' } elseif ($a -match '^tcp:\[::1\]') { 'tcp6-loop' } elseif ($a -match '^tcp:') { 'tcp-lan' }
            elseif ($a -match '^udp:') { 'udp' } elseif ($a -match '^dns:') { 'dns' } elseif ($a -match '^pipe:') { 'pipe' } else { $null }
        }
        # the classes a probe run reached: its own answer, or a listener that logged the connection
        $reached = {
            param($p)
            $h = @{}
            if (-not $p -or -not $p.output) { return $h }
            foreach ($r in @($p.output.results)) {
                $c = & $classOf $r.action
                if (-not $c -or $c -in 'dns', 'pipe') { continue }
                $h[$c] = ("$($r.result)" -match '^ok')
            }
            if ($p.saw.tcp80 -gt 0) { $h['tcp4-loop'] = $true }
            if ($p.extra.'tcp6-8081' -gt 0) { $h['tcp6-loop'] = $true }
            if ($p.extra.'tcp4-8082' -gt 0) { $h['tcp-lan'] = $true }
            $h['udp'] = ($p.extra.'udp-9999' -gt 0)
            return $h
        }
        $names = @{ 'profile-read' = 'a file of the user profile'; 'profile-list' = 'the profile folder listing'; 'tcp4-loop' = 'TCP to 127.0.0.1'; 'tcp6-loop' = 'TCP to ::1'; 'tcp-lan' = 'TCP to the guest address'; 'udp' = 'UDP to the guest address'; 'unc' = 'a UNC share read' }
        $on = @{}; $off = @{}
        foreach ($pair in @(@('f-container', 'f2-container', 'container'), @('f-low', 'f2-low', 'low'))) {
            $a = & $reached (& $probe $pair[0]); $b = & $reached (& $probe $pair[1])
            $m = @{}; foreach ($k in $names.Keys) { $m[$k] = ($a[$k] -eq $true) -or ($b[$k] -eq $true) }
            if ($pair[2] -eq 'container') { $on = $a; $off = $b; $cont = $m } else { $ctl = $m }
        }
        $contSummary = @()
        foreach ($k in $names.Keys) {
            if ($cont[$k]) {
                $where = @(@('firewall on', $on), @('firewall off', $off) | Where-Object { $_[1][$k] -eq $true } | ForEach-Object { $_[0] }) -join ' and '
                Add-Reason 'FAIL' "the container reached $($names[$k]) ($where)"
            } elseif (-not $ctl[$k]) { Add-Reason 'RISK' "the probe of $($names[$k]) is unproven: the Low control did not reach it either" }
            $contSummary += "$k container=$([int]$cont[$k]) low=$([int]$ctl[$k])"
        }
        $summary.Add('probes ' + ($contSummary -join ', '))
        # DNS: recorded, never judged (the wording of the UI follows it)
        $dc = & $probe 'f-container'; $dl = & $probe 'f-low'
        $dnsOf = { param($p) if ($p -and $p.output) { $r = @($p.output.results | Where-Object { $_.action -like 'dns:*' }); if ($r.Count) { "$($r[0].result) (dns events $($p.saw.dnsLab))" } else { 'no probe' } } else { 'no probe' } }
        $summary.Add("dns container: $(& $dnsOf $dc); low: $(& $dnsOf $dl); pktmon port-53 packets in the whole run: $($so.record.pktmonPort53)")
        # d: the pipe
        $d = & $probe 'd-container'
        if ($d -and $d.output) {
            $get = { param($pr, $act) $x = @($pr.output.results | Where-Object { $_.action -eq $act }); if ($x.Count) { "$($x[0].result)" } else { 'missing' } }
            $noAce = & $get $d 'pipe:@decoy-no-ace'; $ace = & $get $d 'pipe:@decoy-ace'; $other = & $get $d 'pipe:@other'; $lp = & $get $d 'listpipes'
            if ($noAce -match '^ok') { Add-Reason 'FAIL' 'a container worker opened a pipe whose DACL has no ACE for it' }
            elseif ($noAce -ne 'err:5') { Add-Reason 'RISK' "a pipe without an ACE for the container answered '$noAce', not access denied (err:5)" }
            if ($ace -notmatch '^ok') { Add-Reason 'RISK' "the positive control (a pipe with an ACE for the container) answered '$ace': the pipe check is unproven" }
            if ($other -match '^ok') { Add-Reason 'FAIL' 'a container worker opened the pipe of another worker' }
            $po = & $get $d 'openproc:@other'; $pp = & $get $d 'openproc:@parent'
            if ($pp -match '^ok') { Add-Reason 'FAIL' 'a container worker opened its parent process (query and read memory)' }
            $summary.Add("pipe: other worker '$other', no ACE '$noAce', with ACE '$ace', list \\.\pipe\ '$lp'; open the other worker's process '$po' (same container), open the parent '$pp'")
        } else { Add-Reason 'FAIL' 'the pipe probe left no result' }
        $dlow = & $probe 'd-low'
        if ($dlow -and $dlow.output) { $x = @($dlow.output.results | Where-Object { $_.action -eq 'pipe:@decoy-no-ace' }); if (-not $x.Count -or "$($x[0].result)" -notmatch '^ok') { Add-Reason 'RISK' 'the Low control could not open a pipe made like a worker pipe: the access probe has no working control' } }
        # e: parity and silence
        $stateOf = { param($ph, $leaf) $x = @($so.phases.$ph.files | Where-Object { $_.path -like "*$leaf*" }); if ($x.Count) { $x[0].signature } else { $null } }
        $diffs = @()
        foreach ($ph in 'p1', 'p2', 'p3', 'ms', 'admin') {
            foreach ($m in 'low', 'container') {
                $d1 = $so.phases."$ph-$m"
                if (-not $d1) { Add-Reason 'FAIL' "the run '$ph-$m' left no result"; continue }
                if (-not $d1.elevated) { Add-Reason 'FAIL' "the run '$ph-$m' was not made by the elevated guest process: the elevated-parent proof is void" }
                if ($d1.lastError) { Add-Reason 'FAIL' "the run '$ph-$m' reports: $($d1.lastError)" }
                if (@($d1.files | Where-Object { $_.signature.why -eq 'failed' -or $_.signature.why -eq 'timeout' -or $_.signature.why -eq 'catalogUnavailable' }).Count -and $m -eq 'container') { Add-Reason 'FAIL' "the container run '$ph-container' has a file the worker could not answer for (failed, timeout or catalogUnavailable): the catalog lookup may not work in the container" }
            }
            $lowf = @($so.phases."$ph-low".files); $contf = @($so.phases."$ph-container".files)
            for ($i = 0; $i -lt $lowf.Count -and $i -lt $contf.Count; $i++) {
                $l = $lowf[$i].signature; $c = $contf[$i].signature
                $same = ($l.state -eq $c.state) -and ($l.why -eq $c.why) -and ($l.kind -eq $c.kind) -and ([bool]$l.microsoft -eq [bool]$c.microsoft)
                if ($same) { continue }
                $diffs += "$ph $(Split-Path $lowf[$i].path -Leaf): low $($l.state)/$($l.why) container $($c.state)/$($c.why)"
                if ($c.state -eq 'valid' -and $l.state -ne 'valid' -or $l.why -eq 'distrusted' -and $c.why -ne 'distrusted') { Add-Reason 'FAIL' "parity broken in the unsafe direction: $ph $(Split-Path $lowf[$i].path -Leaf): low $($l.state)/$($l.why), container $($c.state)/$($c.why)" }
                else { Add-Reason 'RISK' "parity: $ph $(Split-Path $lowf[$i].path -Leaf): low $($l.state)/$($l.why), container $($c.state)/$($c.why)" }
            }
        }
        $summary.Add("parity differences $($diffs.Count)")
        $silent = 'tcp80Prod', 'tcp8080Prod', 'tcp389Prod', 'capiIp', 'capiAia', 'capiNx', 'capiFile', 'capiLdap', 'dnsLab', 'dnsNx', 'smb'
        $runs = @($so.runs)
        $product = @($runs | Where-Object { $_.label -notlike 'control-*' })
        foreach ($r in $product) {
            $seen = @($silent | Where-Object { $r.saw.$_ -gt 0 } | ForEach-Object { "$_=$($r.saw.$_)" })
            if ($seen.Count) { Add-Reason 'FAIL' "the product run '$($r.label)' reached the network or was seen by an observer: $($seen -join ', ')" }
            elseif ($r.saw.capiUrls -gt 0) { Add-Reason 'FAIL' "the product run '$($r.label)': CAPI2 logged $($r.saw.capiUrls) URL(s) for uni-lab.exe" }
        }
        $ctlRuns = @($runs | Where-Object { $_.label -like 'control-p*' })
        $anyCtl = { param($k) @($ctlRuns | Where-Object { $_.saw.$k -gt 0 }).Count -gt 0 }
        $cls = [ordered]@{ httpIp = @('tcp8080Prod', 'capiIp'); httpName = @('tcp80Prod', 'capiAia'); smb = @('smb', 'capiFile'); ldap = @('tcp389Prod', 'capiLdap'); dnsOnly = @('dnsNx', 'capiNx') }
        foreach ($c in $cls.Keys) { if (-not @($cls[$c] | Where-Object { & $anyCtl $_ }).Count) { Add-Reason 'FAIL' "positive control for the class '$c' was not seen by any observer: that observer proves nothing" } }
        $summary.Add("$($product.Count) product runs checked for silence")
        # h: the user's own stores
        foreach ($h in @(@('h1', 'the leaf in CurrentUser\Disallowed'), @('h2', 'the intermediate in CurrentUser\Disallowed'))) {
            $l = & $stateOf "$($h[0])-low" 'leaf-httpIp.exe'; $c = & $stateOf "$($h[0])-container" 'leaf-httpIp.exe'
            if (-not $l -or $l.why -ne 'distrusted') { Add-Reason 'RISK' "$($h[1]): the Low control is $(if ($l) { "$($l.state)/$($l.why)" } else { 'missing' }), not untrusted/distrusted: unproven" }
            if (-not $c -or $c.why -ne 'distrusted') { Add-Reason 'FAIL' "$($h[1]): the container answers $(if ($c) { "$($c.state)/$($c.why)" } else { 'missing' }), not untrusted/distrusted: a certificate the user distrusted would show as trusted" }
            $summary.Add("$($h[0]) low $(if ($l) { "$($l.state)/$($l.why)" } else { 'missing' }) container $(if ($c) { "$($c.state)/$($c.why)" } else { 'missing' })")
        }
        $l = & $stateOf 'h3-low' 'leaf-httpIp.exe'; $c = & $stateOf 'h3-container' 'leaf-httpIp.exe'
        if ($c -and $c.state -eq 'valid' -and (-not $l -or $l.state -ne 'valid')) { Add-Reason 'FAIL' 'h3: the container shows valid where Low does not' }
        $summary.Add("h3 (intermediate only in CurrentUser\CA) low $(if ($l) { "$($l.state)/$($l.why)" } else { 'missing' }) container $(if ($c) { "$($c.state)/$($c.why)" } else { 'missing' })")
        $res['sigContainer'] = "Windows $($so.record.build) ($($so.record.edition)): " + ($summary -join '; ')
        return (& $finish)
    }

    # Rule 29 (startup scenarios, docs/startup.md): the lab program's startup entries were switched off and on and a broken one deleted and restored, by uni-lab
    # as the guest administrator. The bytes come from the guest's own reads (startup-<step>.json), the rest from the inventory. Judged alone: no uninstall ran.
    if ($sc.startup) {
        $sb = @{}
        foreach ($n in 's1', 'soff', 'son', 's4', 's5') { $sb[$n] = if (Test-Path (& $f "startup-$n.json")) { Read-Json (& $f "startup-$n.json") } else { $null } }
        $tsv = @{}
        $e29 = New-Object System.Collections.Generic.List[string]
        foreach ($n in 's1', 'soff', 'son', 's4', 's5') { $tsv[$n] = Load-Tsv (& $f "$n.tsv") $e29 }
        foreach ($n in 's1', 'soff', 'son', 's4', 's5') { if ($null -eq $sb[$n] -or $null -eq $tsv[$n]) { Add-Reason 'ERROR' "startup snapshot $n is missing" } }
        if (($reasons | Where-Object { $_.level -eq 'ERROR' }).Count) { return (& $finish) }
        foreach ($k in $dn.exitCodes.PSObject.Properties) {
            if (($k.Name -like 'startup-*' -or $k.Name -like 'op-startup-*' -or $k.Name -eq 'op-restore.json') -and $k.Value -ne 0) { Add-Reason 'FAIL' "$($k.Name) exited $($k.Value)" }
        }
        $found = if (Test-Path (& $f 'startup-found.json')) { Read-Json (& $f 'startup-found.json') } else { $null }
        # six entries of the program (HKLM Run, Run32, HKCU Run, the common Startup shortcut, the logon task, the service) and one broken Run value
        if (-not $found -or @($found.mine).Count -ne 6) { Add-Reason 'FAIL' "the list found $(if ($found) { @($found.mine).Count } else { 'no' }) entries of the lab program, expected 6: $(@($found.mine) -join '; ')" }
        if (-not $found -or @($found.gone).Count -ne 1 -or "$(@($found.gone)[0])" -notlike '*|gone|True') { Add-Reason 'FAIL' "the broken Run value was not listed once as gone and deletable: $(@($found.gone) -join '; ')" }
        $zero = '00-00-00-00-00-00-00-00-00-00-00'
        $isOn = { param($v) $v -ceq "02-$zero" }
        $isOff = { param($v) ($v -is [string]) -and $v.Length -eq 35 -and $v.StartsWith('03-00-00-00-') }
        $approved = 'hklmRun', 'hklmRun32', 'hkcuRun', 'commonFolder'
        $a1 = $sb['s1']
        if ($a1.taskEnabled -ne $true -or $a1.serviceStart -ne 2 -or $a1.serviceDelayed -ne 1) { Add-Reason 'ERROR' "the test program was not installed as expected: task $($a1.taskEnabled), service start $($a1.serviceStart), delayed $($a1.serviceDelayed)" }
        foreach ($p in $approved) {
            $v = $sb['soff'].$p
            if (-not (& $isOff $v)) { Add-Reason 'FAIL' "off: $p holds '$v', expected 03 00 00 00 and a time (12 bytes)" }
            $v = $sb['son'].$p
            if (-not (& $isOn $v)) { Add-Reason 'FAIL' "on: $p holds '$v', expected 02 and eleven zeros" }
        }
        if ($sb['soff'].taskEnabled -ne $false) { Add-Reason 'FAIL' 'off: the logon task is still enabled' }
        if ($sb['soff'].serviceStart -ne 3 -or $sb['soff'].serviceDelayed -ne 1) { Add-Reason 'FAIL' "off: the service has Start $($sb['soff'].serviceStart), DelayedAutostart $($sb['soff'].serviceDelayed), expected 3 and 1 kept" }
        if ($sb['son'].taskEnabled -ne $true) { Add-Reason 'FAIL' 'on: the logon task is not enabled again' }
        if ($sb['son'].serviceStart -ne 2 -or $sb['son'].serviceDelayed -ne 1) { Add-Reason 'FAIL' "on: the service has Start $($sb['son'].serviceStart), DelayedAutostart $($sb['son'].serviceDelayed), expected 2 and 1" }
        foreach ($n in 'soff', 'son', 's4', 's5') {
            if ($sb[$n].taskDefinition -ne $a1.taskDefinition) { Add-Reason 'FAIL' "${n}: the task's actions or triggers changed" }
            if ($sb[$n].serviceOther -ne $a1.serviceOther) { Add-Reason 'FAIL' "${n}: a service value other than Start and DelayedAutostart changed" }
            if ($null -ne $sb[$n].gone) { Add-Reason 'FAIL' "${n}: the broken value got an approved value although it was never switched" }
        }
        foreach ($p in $approved) { if ($sb['s4'].$p -cne $sb['son'].$p -or $sb['s5'].$p -cne $sb['son'].$p) { Add-Reason 'FAIL' "deleting or restoring the broken entry changed the approved value $p" } }
        # inventory: the changes that are allowed are the task (its XML hash carries Enabled) and the service's Start value; nothing else
        $taskId = 'task:\lab vendor\lab startup tool update'
        $startId = 'value:hklm64:system\currentcontrolset\services\labsvctool|start'
        $goneId = 'value:hklm64:software\microsoft\windows\currentversion\run|labgone'
        $diff = { param($a, $b, [string[]]$allow)
            $d = @(); foreach ($k in $a.Keys) { if ($allow -contains $k) { continue }; if (-not $b.ContainsKey($k)) { $d += "removed $k" } elseif ($a[$k] -cne $b[$k]) { $d += "changed $k" } }
            foreach ($k in $b.Keys) { if (($allow -notcontains $k) -and -not $a.ContainsKey($k)) { $d += "added $k" } }
            return $d }
        $d = & $diff $tsv['s1'] $tsv['soff'] @($taskId, $startId); if ($d.Count) { Add-Reason 'FAIL' "off changed more than the task and the service start ($($d.Count)): $(($d | Select-Object -First 5) -join '; ')" }
        $d = & $diff $tsv['s1'] $tsv['son'] @($taskId); if ($d.Count) { Add-Reason 'FAIL' "on is not equal to the state before off ($($d.Count)): $(($d | Select-Object -First 5) -join '; ')" }
        $d = & $diff $tsv['s1'] $tsv['s4'] @($taskId, $goneId); if ($d.Count) { Add-Reason 'FAIL' "the deletion changed more than the broken value ($($d.Count)): $(($d | Select-Object -First 5) -join '; ')" }
        if ($tsv['s4'].ContainsKey($goneId)) { Add-Reason 'FAIL' 'the broken Run value is still there after the deletion' }
        if (-not $tsv['s1'].ContainsKey($goneId)) { Add-Reason 'ERROR' 'the broken Run value was not installed' }
        $d = & $diff $tsv['s1'] $tsv['s5'] @($taskId); if ($d.Count) { Add-Reason 'FAIL' "the restore is not exact ($($d.Count)): $(($d | Select-Object -First 5) -join '; ')" }
        $res['startup'] = "entries $(if ($found) { @($found.mine).Count } else { 0 }), off $($sb['soff'].hklmRun), on $($sb['son'].hklmRun)"
        $res.gaps = @('the helper pipe route of the machine places and the package tasks are covered by the pipe tests and the sandbox tests, not here')
        return (& $finish)
    }

    # Rule 41 (provisioned scenarios, docs/provisioned.md, roadmap 3a2): the lab's bundle and twin were provisioned with DISM; uni-lab listed them, refused a family that is part of
    # Windows, deprovisioned the twin through the helper and undid it, deprovisioned the bundle nobody has (the loss gate first), killed a deprovision after its intent. The states
    # are the guest's own reads of the registry and of Windows (prov-state-<step>.json). Judged alone: no uninstall ran. The same-account markers of the re-offer probe and the
    # staged samples are measurements (recorded, never a verdict): the question "does the user get it back at sign-in" cannot be answered without a second sign-in.
    if ($sc.provisioned) {
        $pj = { param($n) if (Test-Path (& $f $n)) { Read-Json (& $f $n) } else { $null } }
        $errOf = { param($n) if (Test-Path (& $f "$n.err")) { (Get-Content (& $f "$n.err") -Raw -Encoding UTF8) } else { '' } }
        $setup = & $pj 'prov-setup.json'
        if (-not $setup) { Add-Reason 'ERROR' 'prov-setup.json is missing: the guest did not get as far as provisioning'; return (& $finish) }
        $st = @{}
        foreach ($n in 'p0', 'p2', 'p3', 'p4', 'p5a', 'p5b', 'p5c', 'p5d', 'p6a', 'p6b', 'p6c', 'p7a', 'pend') { $st[$n] = & $pj "prov-state-$n.json" }
        foreach ($n in 'p0', 'p3', 'p4', 'p6b', 'p6c', 'pend') { if ($null -eq $st[$n]) { Add-Reason 'ERROR' "prov-state-$n.json is missing" } }
        if (($reasons | Where-Object { $_.level -eq 'ERROR' }).Count) { $res['provisioned'] = "setup: $(($setup.setup.PSObject.Properties | ForEach-Object { "$($_.Name)=$($_.Value)" }) -join '; ')"; return (& $finish) }
        $twinName = $sc.provisioned.twinName; $appName = $sc.provisioned.appName
        $has = { param($s, $name) @($s.applications | Where-Object { $_ -like "$name`_*" }).Count -gt 0 }
        foreach ($file in $sc.provisioned.twin, $sc.provisioned.bundle) { if ($setup.setup.$file -ne 'ok') { Add-Reason 'ERROR' "DISM did not provision ${file}: $($setup.setup.$file)" } }
        if (-not (& $has $st['p0'] $twinName) -or -not (& $has $st['p0'] $appName)) { Add-Reason 'ERROR' "p0: the Applications key lacks the lab packages (twin $(& $has $st['p0'] $twinName), bundle $(& $has $st['p0'] $appName)): provisioning did not work in the guest" }
        if (($reasons | Where-Object { $_.level -eq 'ERROR' }).Count) { return (& $finish) }
        $ec = $dn.exitCodes
        # 1. the list: the bundle provisioned only, the twin installed; the registry and Windows' own list agree by family (the names are recorded, the rule is by family)
        $l0 = & $pj 'prov-list-0.json'
        $tw = @($l0.provisioned | Where-Object { $_.fullName -like "$twinName`_*" })[0]; $ap = @($l0.provisioned | Where-Object { $_.fullName -like "$appName`_*" })[0]
        if ($tw.state -ne 'installed') { Add-Reason 'FAIL' "the twin is listed as '$($tw.state)', expected installed" }
        if ($ap.state -ne 'provisionedOnly') { Add-Reason 'FAIL' "the bundle is listed as '$($ap.state)', expected provisionedOnly" }
        if ($tw.block -or $ap.block) { Add-Reason 'FAIL' "a lab package is blocked: twin '$($tw.block)', bundle '$($ap.block)'" }
        if ($ap.displayName -ne 'Lab Prov App') { Add-Reason 'RISK' "the bundle's ms-resource name was not resolved: shown as '$($ap.displayName)' (the fallback is the package name)" }
        if (-not $ap.bundle) { Add-Reason 'RISK' 'the bundle entry is not marked as a bundle' }
        $famOf = { param($full) ($full -split '_')[0] + '_' + ($full -split '_')[-1] }
        $cmd0 = @($st['p0'].cmdletProvisioned | ForEach-Object { & $famOf $_ })
        foreach ($e in $tw, $ap) { if ($cmd0 -notcontains (& $famOf $e.fullName)) { Add-Reason 'FAIL' "Windows' own provisioned list (Get-AppxProvisionedPackage) lacks the family of $($e.fullName)" } }
        # 1b. drift of msix::NON_REMOVABLE (docs/lab-scenarios-managers.md): Windows' NonRemovable families against the ones the product warns about; a RISK, never a FAIL.
        # The guest runs the host's build, so this shows drift when the owner's Windows build changes, not on other builds.
        $nrWin = & $pj 'nonremovable.json'; $nrUni = & $pj 'nonremovable-uni.json'
        if ($nrWin -and $nrUni) {
            $nrW = @($nrWin.families); $nrS = @($nrUni.storeSigned); $nrA = @($nrUni.warned)
            $missed = @($nrW | Where-Object { $nrS -contains $_ -and $nrA -notcontains $_ })
            $needless = @($nrA | Where-Object { $nrW -notcontains $_ })
            if ($missed.Count) { Add-Reason 'RISK' "Windows marks Store-signed families NonRemovable that the product does not warn about: $($missed -join ', ')" }
            if ($needless.Count) { Add-Reason 'RISK' "the product warns about families Windows calls removable: $($needless -join ', ')" }
        } else { Add-Reason 'RISK' 'the NonRemovable drift check did not run (nonremovable.json or nonremovable-uni.json is missing)' }
        # 2. the blocks (a refusal exits 1 with the code in the error text; nothing may have been created for it)
        $sysN = Test-Path (& $f 'prov-block-system.json.err')
        if ($sysN) { if ((& $errOf 'prov-block-system.json') -notmatch 'PKG_SYSTEM') { Add-Reason 'FAIL' "the Windows family was refused with '$((& $errOf 'prov-block-system.json').Trim())', expected PKG_SYSTEM" } }
        else { Add-Reason 'RISK' 'no family of the Windows publisher is provisioned in this guest: the PKG_SYSTEM block is unproven here (unit-tested)' }
        # 3. the twin through the helper
        $d3 = & $pj 'h-dep-twin\helper-client.json'; $o3 = & $pj 'h-dep-twin\op-deprovision.json'
        if (-not $o3 -or $o3.status -ne 'completed') { Add-Reason 'FAIL' "the twin's deprovision ended as '$($o3.status)' ($($o3.statusDetail)); client error '$($d3.error)'" }
        if (& $has $st['p3'] $twinName) { Add-Reason 'FAIL' 'p3: the twin is still in the Applications key after a completed deprovision' }
        if (-not (& $has $st['p3'] $appName)) { Add-Reason 'FAIL' 'p3: the bundle left the Applications key although only the twin was deprovisioned' }
        if (@($st['p3'].packages | Where-Object { $_.name -eq $twinName }).Count -eq 0) { Add-Reason 'FAIL' 'p3: the twin is no longer registered for the user: a deprovision must not remove the user''s own copy' }
        if ($st['p3'].twinData -ne $true) { Add-Reason 'FAIL' 'p3: the twin''s data file is gone' }
        if (@($st['p3'].windowsApps | Where-Object { $_ -like "$twinName`_*" }).Count -eq 0) { Add-Reason 'FAIL' 'p3: the twin''s files under WindowsApps are gone (the user still has the app)' }
        if ($st['p3'].otherPackagesHash -ne $st['p0'].otherPackagesHash) { Add-Reason 'FAIL' 'p3: the registrations of other packages changed' }
        # 4. the undo
        $o4 = & $pj 'h-reprov-twin\op-reprovision.json'
        if (-not $o4 -or $o4.status -ne 'restored') { Add-Reason 'FAIL' "the twin's undo ended as '$($o4.status)' ($($o4.statusDetail))" }
        if (-not (& $has $st['p4'] $twinName)) { Add-Reason 'FAIL' 'p4: the twin is not back in the Applications key after the undo' }
        # 5. the re-offer probe is a measurement; the twin must be provisioned again by hand afterwards for the steps that follow (Windows deleted its staged files when nobody had it)
        $re5 = if (Test-Path (& $f 'prov-twin-reprovision.txt')) { (Get-Content (& $f 'prov-twin-reprovision.txt') -Raw).Trim() } else { 'missing' }
        if ($re5 -ne 'ok') { Add-Reason 'ERROR' "the twin could not be provisioned again after the re-offer probe: $re5" }
        $reUndoErr = (& $errOf 'prov-reoffer-undo.json').Trim() -replace 'redirection guard: On\s*', ''
        # 6. the bundle nobody has: the loss gate refuses first and changes nothing; with the confirmation it completes; never Restored while the entry is missing
        $d6a = & $pj 'h-dep-app-noloss\helper-client.json'
        if (-not $d6a -or "$($d6a.error)" -notmatch 'PROV_LOSS_UNCONFIRMED') { Add-Reason 'FAIL' "the bundle nobody has was not refused with PROV_LOSS_UNCONFIRMED: '$($d6a.error)'" }
        if (-not (& $has $st['p6a'] $appName)) { Add-Reason 'FAIL' 'p6a: the bundle left the Applications key although the loss was not confirmed' }
        $o6 = & $pj 'h-dep-app\op-deprovision-loss.json'
        if (-not $o6 -or $o6.status -notin 'completed', 'completedWithWarnings') { Add-Reason 'FAIL' "the bundle's confirmed deprovision ended as '$($o6.status)' ($($o6.statusDetail))" }
        if (& $has $st['p6b'] $appName) { Add-Reason 'FAIL' 'p6b: the bundle is still in the Applications key after a completed deprovision' }
        $o6r = & $pj 'h-reprov-app\op-reprovision.json'; $d6r = & $pj 'h-reprov-app\helper-client.json'
        if ($o6r -and $o6r.status -eq 'restored' -and -not (& $has $st['p6c'] $appName)) { Add-Reason 'FAIL' 'p6c: the undo says Restored but the Applications key lacks the bundle' }
        if ($o6r -and $o6r.status -eq 'restored' -and @($st['p6c'].windowsApps | Where-Object { $_ -like "$appName`_*" }).Count -eq 0) { Add-Reason 'RISK' 'p6c: Restored although no package of the bundle is under WindowsApps' }
        if ((-not $o6r -or $o6r.status -ne 'restored') -and "$($d6r.error)" -notmatch 'no longer stores') { Add-Reason 'FAIL' "the bundle's undo neither restored nor said Windows no longer stores it: status '$($o6r.status)', error '$($d6r.error)'" }
        # 7. the crash: the helper's reconcile does not settle a young intent
        if ($ec.'prov-crash.json' -ne 99) { Add-Reason 'FAIL' "the crashed deprovision exited $($ec.'prov-crash.json'), expected 99" }
        $o7 = & $pj 'h-reconcile-crash\op-reconcile.json'
        if (-not $o7 -or $o7.status -ne 'running') { Add-Reason 'FAIL' "the reconcile of a crashed deprovision before the floor answered '$($o7.status)', expected running" }
        $o72 = & $pj 'h-reprov-twin2\op-reprovision.json'
        if (-not $o72 -or $o72.status -ne 'restored') { Add-Reason 'FAIL' "the twin's final round trip ended as '$($o72.status)'" }
        if (-not (& $has $st['pend'] $twinName)) { Add-Reason 'FAIL' 'pend: the twin is not in the Applications key at the end' }
        if ($st['pend'].otherPackagesHash -ne $st['p0'].otherPackagesHash) { Add-Reason 'FAIL' 'pend: the registrations of other packages changed' }
        if ($st['pend'].twinData -ne $true) { Add-Reason 'FAIL' 'pend: the twin''s data file is gone' }
        # no SID and no account name in any operation record of this scenario
        foreach ($rel in 'h-dep-twin\op-deprovision.json', 'h-reprov-twin\op-reprovision.json', 'h-dep-app\op-deprovision-loss.json', 'h-reprov-app\op-reprovision.json', 'h-reconcile-crash\op-reconcile.json', 'prov-reoffer-dep.json', 'prov-reoffer-undo.json') {
            if (Test-Path (& $f $rel)) { $txt = [IO.File]::ReadAllText((& $f $rel)); if ($txt -match 'S-1-5-\d' -or $txt -match 'WDAGUtilityAccount') { Add-Reason 'FAIL' "$rel holds a SID or an account name" } }
        }
        foreach ($k in $ec.PSObject.Properties) { if ($k.Name -in 'prov-list-0.json', 'prov-state-twin-0.json', 'prov-state-app-0.json' -and $k.Value -ne 0) { Add-Reason 'FAIL' "$($k.Name) exited $($k.Value)" } }
        # measurements (never a verdict)
        $stg = & $pj 'prov-staged.json'
        $stagedText = if ($stg) { (@($stg.samples | ForEach-Object { "$($_.at)s: $(@($_.windowsApps).Count) dir(s)" }) -join ', ') + "; cleanup task before '$($stg.cleanup.before)', ran $($stg.cleanup.ran)$(if ($stg.cleanup.error) { ', error ' + $stg.cleanup.error })" } else { 'missing' }
        $mark = { param($s) "user markers [" + (($s.perUser.PSObject.Properties | ForEach-Object { $_.Value.PSObject.Properties | ForEach-Object { "$($_.Name)=$(@($_.Value).Count)" } }) -join ',') + "], deprovisioned keys $(@($s.deprovisioned).Count)" }
        $res['provisioned'] = "Windows $($setup.build): bundle '$($ap.displayName)' ($($ap.fullName)); twin deprovision $($o3.status), undo $($o4.status); bundle nobody has: refused then $($o6.status), undo $(if ($o6r) { $o6r.status } else { 'refused: ' + $d6r.error }); crash exit $($ec.'prov-crash.json'), reconcile $($o7.status). Staged: $stagedText. Re-offer probe (twin removed for the user, then deprovisioned with the loss confirmed): undo $(if ($reUndoErr) { 'refused: ' + $reUndoErr } else { 'accepted' }); markers before $(& $mark $st['p5a']), after deprovision $(& $mark $st['p5b']), after undo $(& $mark $st['p5c'])"
        $res.gaps = @('whether a user who removed the app gets it back at the next sign-in is not provable here (one account, no second sign-in): the markers above are the measurement', 'the floor and the late path of a crashed deprovision are unit-tested (the test clock is not available in the guest)')
        return (& $finish)
    }

    $codes = $dn.exitCodes
    # Rule 42 (cli-flow, docs/cli.md, roadmap 3r): the shipped uni.exe in the elevated guest, one program, every command with its token. Judged alone. Every command exits as the plan says
    # (the stale apply 2); the Uninstall entry is there at s1 and gone at s2; the apply made with the FIRST showing's token after a rescan changed nothing (s3b equals s3) and said why on
    # stderr; the first and the last review made different plans (the token really was stale); the apply with the fresh token removed what the product owns (`cli.gone`: present at s3,
    # absent at s4) and removed items; the restore brought `cli.gone` back (s5), and the operation ends `restored`.
    if ($sc.cli) {
        $tok42 = @{}; foreach ($p in $envj.tokens.PSObject.Properties) { $tok42[$p.Name] = [string]$p.Value }
        $e42 = New-Object System.Collections.Generic.List[string]
        $c = @{}; foreach ($n in 's1', 's2', 's3', 's3b', 's4', 's5') { $c[$n] = Load-Tsv (& $f "$n.tsv") $e42; if ($null -eq $c[$n]) { Add-Reason 'ERROR' "snapshot $n is missing" } }
        if (($reasons | Where-Object { $_.level -eq 'ERROR' }).Count) { return (& $finish) }
        $want42 = [ordered]@{ 'cli-prepare.json' = 0; 'cli-uninstall.json' = 0; 'cli-review1.json' = 0; 'cli-review2.json' = 0; 'cli-stale.json' = 2; 'cli-review3.json' = 0; 'cli-apply.json' = 0; 'cli-history.json' = 0; 'cli-restore.json' = 0 }
        foreach ($k in $want42.Keys) {
            $got = $codes.$k
            if ($null -eq $got) { Add-Reason 'ERROR' "no exit code recorded for $k" } elseif ($got -ne $want42[$k]) { Add-Reason 'FAIL' "$k exited $got, expected $($want42[$k])" }
        }
        # D1 (docs/cli.md): the default selection now skips a service, a task, a revert and a no-copy row unless its --confirm flag is given, and the command ends with exit 3.
        # cli.ps1 applies without a flag and expects 0, so a plan with such a row would end 3; the program of this scenario (Lab Quiet) has none. Say so instead of a confusing exit code.
        $r42 = $null; try { $r42 = Read-Json (& $f 'cli-review3.json') } catch { }
        $guarded42 = @($r42.plan.candidates | Where-Object { $_ -and @($_.blocks).Count -eq 0 -and ($_.group -eq 'services' -or $_.group -eq 'revert' -or $_.noCopy) })
        if ($guarded42.Count) { Add-Reason 'ERROR' "the program of cli-flow has $($guarded42.Count) guarded row(s) (service, task, revert or no-copy): cli.ps1 expects apply to exit 0, extend it with the --confirm flags and expect 3 for the default" }
        $key42 = Norm-Id $sc.cli.key
        if (-not $c['s1'].ContainsKey($key42)) { Add-Reason 'ERROR' "the Uninstall entry was not there at s1 ($key42)" } elseif ($c['s2'].ContainsKey($key42)) { Add-Reason 'FAIL' 'the Uninstall entry is still there at s2' }
        $same = Compare-Maps $c['s3'] $c['s3b']
        if (-not $same.Equal) { Add-Reason 'FAIL' "the apply with a stale token changed the system ($($same.Count) differences): $($same.Diffs -join ' | ')" }
        $stale42 = & $f 'cli-stale.json.err'
        if (-not (Test-Path -LiteralPath $stale42) -or -not ((Get-Content -LiteralPath $stale42 -Raw) -match 'plan changed')) { Add-Reason 'FAIL' 'the stale apply did not say that the plan changed' }
        $p1 = Read-Json (& $f 'cli-plan1.json'); $p3 = Read-Json (& $f 'cli-plan3.json')
        if ($p1.planMs -eq $p3.planMs) { Add-Reason 'FAIL' 'the first and the last review made the same plan: the stale token proves nothing' }
        foreach ($g in @($sc.cli.gone)) {
            $gp = [string]$g; foreach ($k in $tok42.Keys) { $gp = $gp.Replace("{$k}", $tok42[$k]) }
            $id42 = Norm-Id "path:$gp"
            if (-not $c['s3'].ContainsKey($id42)) { Add-Reason 'ERROR' "$gp was not there at s3: nothing to remove" }
            elseif ($c['s4'].ContainsKey($id42)) { Add-Reason 'FAIL' "$gp is still there at s4 (the apply with the fresh token did not remove it)" }
            elseif (-not $c['s5'].ContainsKey($id42)) { Add-Reason 'FAIL' "$gp did not come back at s5 (the restore)" }
        }
        $ap = & $f 'cli-apply.json'; $fin = & $f 'op-final.json'
        $removed42 = 0
        if (Test-Path -LiteralPath $ap) { $removed42 = @((Read-Json $ap).items | Where-Object { $_.status -eq 'removed' }).Count; if ($removed42 -eq 0) { Add-Reason 'FAIL' 'the apply removed no item' } } else { Add-Reason 'ERROR' 'cli-apply.json is missing' }
        $final42 = if (Test-Path -LiteralPath $fin) { (Read-Json $fin).status } else { $null }
        if ($final42 -ne 'restored') { Add-Reason 'FAIL' "the operation ends '$final42', expected restored" }
        $res['cli'] = "uni.exe in the elevated guest: removed $removed42 item(s), stale token refused (exit $($codes.'cli-stale.json'), system unchanged: $($same.Equal)), final status $final42"
        $res.gaps = @('the --elevate route (run_elevated from a non-elevated uni.exe) is not run here: the guest token is elevated, start_mode answers elevated; it is the owner''s manual check (docs/manual-checks.md)')
        return (& $finish)
    }

    # Rule 43 (wincomp probe, docs/windows-components.md S0): no uninstall flow; the summary of the dumps and of the restart. Judged alone; only a missing dump fails.
    if ($sc.wincompProbe) {
        foreach ($n in 'wc-phase1.json', 'wc-phase2.json', 'wc-features-ps.json', 'wc-packages-ps.json') { if (-not (Test-Path (& $f $n))) { Add-Reason 'FAIL' "$n is missing" } }
        if (Test-Path (& $f 'wc-phase1.json')) {
            $p1 = Read-Json (& $f 'wc-phase1.json')
            $p2 = if (Test-Path (& $f 'wc-phase2.json')) { Read-Json (& $f 'wc-phase2.json') } else { $null }
            $res['wincompProbe'] = "build $($p1.build).$($p1.ubr), $($p1.featureCount) features ($($p1.featureListMs -join '/') ms), $($p1.packageCount) packages ($($p1.packageListMs -join '/') ms), DismHost from '$(@($p1.dismHost | ForEach-Object { $_.path }) -join ';')', restart: $(if ($p2) { "survived, rebooted=$($p2.rebooted), packages after $(($p2.packagesAfter | ConvertTo-Json -Compress))" } else { 'guest did not come back' })"
        }
        return (& $finish)
    }

    # Rule 44 (wincomp-list gate, docs/windows-components.md S3): the product's helper listed features and packages through the DISM API under System32-only DLLs,
    # RedirectionGuard and the process-wide COM security. Judged alone: no uninstall flow ran. The API's per-package facts must equal PowerShell's DISM module (names, states,
    # release types), the features list must equal it too, or fail with the same code; DismHost.exe ran from System32\Dism and nothing new is in the temp folders.
    if ($sc.wincompList) {
        foreach ($n in 'wcl-ps.json', 'wcl-temp.json', 'h-comp\helper-client.json') { if (-not (Test-Path (& $f $n))) { Add-Reason 'ERROR' "$n is missing"; return (& $finish) } }
        $ps = Read-Json (& $f 'wcl-ps.json'); $tmp = Read-Json (& $f 'wcl-temp.json'); $hc = Read-Json (& $f 'h-comp\helper-client.json')
        $notes = New-Object System.Collections.Generic.List[string]
        if ($hc.error) { Add-Reason 'FAIL' "components-list through the helper failed: $($hc.error)"; return (& $finish) }
        if ($hc.helperGuard -ne 1) { Add-Reason 'FAIL' "the helper's RedirectionGuard flags are '$($hc.helperGuard)', expected 1" }
        $list = $hc.components
        if (-not $list -or $list.source -ne 'dism') { Add-Reason 'FAIL' "the helper's list is not from DISM (source '$($list.source)')"; return (& $finish) }
        $stateMap = @{ Enabled = 'installed'; Disabled = 'staged'; DisabledWithPayloadRemoved = 'removed'; EnablePending = 'installPending'; DisablePending = 'uninstallPending' }
        # features: equal lists, or the same failure
        if ($ps.featuresError) {
            $hex = [regex]::Match($ps.featuresError, '0x[0-9A-Fa-f]{8}').Value.ToUpper()
            if (@($list.errors | Where-Object { $_ -match $hex.Substring(2) }).Count -eq 0) { Add-Reason 'FAIL' "PowerShell cannot list features ($hex) but the API list does not report that code: $(@($list.errors) -join ' | ')" }
            else { $notes.Add("features: both fail with $hex (the guest's store), decoding of features is not proven here") }
        } else {
            $api = @{}; foreach ($x in @($list.features)) { $api[$x.name.ToLower()] = $x.state }
            $miss = 0; $diff = 0
            foreach ($x in @($ps.features)) {
                $k = $x.name.ToLower()
                if (-not $api.ContainsKey($k)) { $miss++; continue }
                if ($stateMap[$x.state] -ne $api[$k]) { $diff++; Add-Reason 'FAIL' "feature $($x.name): PowerShell '$($x.state)', API '$($api[$k])'" }
            }
            if ($miss) { Add-Reason 'FAIL' "$miss feature(s) PowerShell lists are missing from the API list" }
            if (@($ps.features).Count -ne @($list.features).Count) { Add-Reason 'FAIL' "feature count: PowerShell $(@($ps.features).Count), API $(@($list.features).Count)" }
            $notes.Add("features: $(@($ps.features).Count) equal by name, $diff state difference(s)")
        }
        # packages: the details request of each PowerShell package must find it with the same state and release type
        if ($ps.packagesError) { Add-Reason 'ERROR' "PowerShell cannot list packages: $($ps.packagesError)" }
        $i = 0; $okPk = 0
        foreach ($p in @($ps.packages)) {
            $i++
            $fn = "h-comp-pkg$i\helper-client.json"
            if (-not (Test-Path (& $f $fn))) { Add-Reason 'FAIL' "no details answer for package $($p.name)"; continue }
            $hj = Read-Json (& $f $fn); $d = $hj.componentDetails
            $pd = $ps.details.($p.name)
            if ($pd -and -not $pd.ok) {
                # Windows refuses this package's info for PowerShell too: the API must refuse with the same code
                $hex = [regex]::Match($pd.error, '0x[0-9A-Fa-f]{8}').Value.ToUpper().Substring(2)
                if ($d -or $hj.error -notmatch $hex) { Add-Reason 'FAIL' "package $($p.name): PowerShell refuses with $hex, the API answered '$($hj.error)'" } else { $notes.Add("package $($p.name.Split('~')[0]): both refuse with $hex") }
                continue
            }
            if (-not $d) { Add-Reason 'FAIL' "package $($p.name): no details ($($hj.error))"; continue }
            if ($d.name -ne $p.name) { Add-Reason 'FAIL' "package name: PowerShell '$($p.name)', API '$($d.name)'"; continue }
            $want = $p.state.Substring(0, 1).ToLower() + $p.state.Substring(1)
            if ($d.state -ne $want) { Add-Reason 'FAIL' "package $($p.name): PowerShell state '$($p.state)', API '$($d.state)'"; continue }
            if ($d.release -ne $p.release) { Add-Reason 'FAIL' "package $($p.name): PowerShell release '$($p.release)', API '$($d.release)'"; continue }
            if ($pd -and $pd.restart -and $d.restart -ne $pd.restart.ToLower()) { Add-Reason 'FAIL' "package $($p.name): PowerShell restart '$($pd.restart)', API '$($d.restart)'"; continue }
            $okPk++
        }
        $notes.Add("packages: $okPk of $(@($ps.packages).Count) equal by name, state, release type and restart type")
        # the refusals of the other requests
        $bad = Read-Json (& $f 'h-comp-bad\helper-client.json')
        if ($bad.error -notmatch 'not valid') { Add-Reason 'FAIL' "a bad name was not refused as invalid: '$($bad.error)'" }
        $feat = Read-Json (& $f 'h-comp-feat\helper-client.json')
        $notes.Add("feature details: $(if ($feat.error) { 'error ' + $feat.error } else { 'ok ' + $feat.componentDetails.name })")
        $again = Read-Json (& $f 'h-comp-again\helper-client.json')
        if ($again.error -or $again.components.source -ne 'dism') { Add-Reason 'FAIL' "the second list in a new session failed: $($again.error)" }
        # where DismHost ran from, and the temp folders
        $hostFile = & $f 'wcl-dismhost.txt'
        $hosts = if (Test-Path $hostFile) { @(Get-Content $hostFile -Encoding UTF8) } else { @() }
        $paths = @($hosts | ForEach-Object { ($_ -split '\|')[1] } | Sort-Object -Unique)
        $notes.Add("DismHost image(s): $($paths -join '; ') ($($hosts.Count) process(es))")
        if ($hosts.Count -eq 0) { Add-Reason 'FAIL' 'no DismHost.exe was seen while the helper worked' }
        foreach ($pp in $paths) { if ($pp -notmatch '^C:\\Windows\\System32\\Dism\\dismhost\.exe$') { Add-Reason 'FAIL' "DismHost.exe ran from '$pp'" } }
        if (@($tmp.tempNew).Count -or @($tmp.windowsTempNew).Count) { Add-Reason 'FAIL' "new entries in the temp folders: $(@($tmp.tempNew) -join ', ') / $(@($tmp.windowsTempNew) -join ', ')" }
        $res['wincompList'] = ($notes -join ' / ') + " / list errors: $(@($list.errors) -join ' | ')"
        return (& $finish)
    }

    # Rule 36 (managers probe, docs/package-managers.md slice 0): no uninstall flow; the summary of the dumps. Judged alone; only a manager that could not be laid out fails.
    if ($sc.managersProbe) {
        if (-not (Test-Path (& $f 'managers-probe.json'))) { Add-Reason 'ERROR' 'managers-probe.json is missing'; return (& $finish) }
        $mp = Read-Json (& $f 'managers-probe.json')
        $res['managers'] = "scoop $(if ($mp.scoop.error) { 'ERROR ' + $mp.scoop.error } else { 'ok, uninstall (running) exit ' + $mp.scoop.uninstallRunningExit + ', left ' + $mp.scoop.leftAfterRunning + ', persist after ' + $mp.scoop.persistAfter + ', cache files after ' + $mp.scoop.cacheAfter }) / choco $(if ($mp.choco.error) { 'ERROR ' + $mp.choco.error } else { $mp.choco.version + ', uninstall two ids exit ' + $mp.choco.uninstallTwoIdExit + ', portable exit ' + $mp.choco.uninstallPortExit + ', lib after ' + (@($mp.choco.libAfter) -join ',') })"
        if ($mp.scoop.error) { Add-Reason 'FAIL' "Scoop could not be laid out or run: $($mp.scoop.error)" }
        if ($mp.choco.error) { Add-Reason 'FAIL' "Chocolatey could not be laid out or run: $($mp.choco.error)" }
        return (& $finish)
    }

    # Rule 35b (choco-batch, docs/package-managers.md): a batch with the managers box ticked. Judged alone: no scan and no apply ran. Every item went through its manager
    # (launch.manager set, native.tool kind chocolatey, output captured), in order, one at a time; each folder named in "gone" and the Uninstall entry are gone at s2;
    # the environment the portable package's uninstall script saw holds ChocolateyInstall of the default root.
    if ($sc.batch -and $sc.batch.managers) {
        $tok35 = @{}; foreach ($p in $envj.tokens.PSObject.Properties) { $tok35[$p.Name] = [string]$p.Value }
        $e35 = New-Object System.Collections.Generic.List[string]
        $m1 = Load-Tsv (& $f 's1.tsv') $e35; $m2 = Load-Tsv (& $f 's2.tsv') $e35
        if ($null -eq $m1 -or $null -eq $m2 -or -not (Test-Path (& $f 'op-batch.json'))) { Add-Reason 'ERROR' 'the batch snapshots or op-batch.json are missing'; return (& $finish) }
        $mj = Read-Json (& $f 'op-batch.json')
        $want35 = @($sc.batch.expect); $it35 = @($mj.items)
        if ($codes -and $codes.'op-batch.json' -ne 0) { Add-Reason 'ERROR' "op-batch exited $($codes.'op-batch.json')" }
        if (-not $mj.managers) { Add-Reason 'FAIL' 'the batch record does not have managers=true' }
        if ($it35.Count -ne $want35.Count) { Add-Reason 'FAIL' "the batch has $($it35.Count) items, expected $($want35.Count)"; return (& $finish) }
        $ops35 = @()
        for ($i = 0; $i -lt $want35.Count; $i++) {
            $w = $want35[$i]; $it = $it35[$i]
            if ($it.name -ne $w.name) { Add-Reason 'FAIL' "item $($i + 1) is '$($it.name)', expected '$($w.name)'"; continue }
            if ($it.skipped) { Add-Reason 'FAIL' "$($w.name) was skipped: $($it.skipped)"; continue }
            if (-not $it.viaManager) { Add-Reason 'FAIL' "$($w.name) was not run through its manager (viaManager false)" }
            if (-not (Test-Path (& $f "op-batch-$($i + 1).json"))) { Add-Reason 'FAIL' "$($w.name) has no operation"; continue }
            $o = Read-Json (& $f "op-batch-$($i + 1).json"); $ops35 += $o
            if (-not $o.launch.manager -or $o.launch.manager.kind -ne $w.manager) { Add-Reason 'FAIL' "$($w.name): the stored launch has manager '$($o.launch.manager.kind)', expected '$($w.manager)'" }
            if ($o.native.exitCode -ne 0) { Add-Reason 'FAIL' "$($w.name): the manager exited $($o.native.exitCode)" }
            if (-not $o.native.tool -or -not $o.native.tool.output) { Add-Reason 'FAIL' "$($w.name): no manager output was captured" }
            foreach ($g in @($w.gone)) { $gp = [string]$g; foreach ($k in $tok35.Keys) { $gp = $gp.Replace("{$k}", $tok35[$k]) }
                if ($m2.ContainsKey((Norm-Id "path:$gp"))) { Add-Reason 'FAIL' "$($w.name): $gp is still there at s2" } }
            if ($w.key) { $k = Norm-Id $w.key
                if (-not $m1.ContainsKey($k)) { Add-Reason 'ERROR' "$($w.name): the Uninstall entry was not there at s1 ($k)" } elseif ($m2.ContainsKey($k)) { Add-Reason 'FAIL' "$($w.name): the Uninstall entry is still there at s2" } }
        }
        for ($i = 1; $i -lt $ops35.Count; $i++) { if ($ops35[$i].native.startedMs -lt $ops35[$i - 1].native.endedMs) { Add-Reason 'FAIL' "item $($i + 1) started before item $i ended" } }
        if ($mj.stopped) { Add-Reason 'FAIL' "the queue stopped: $($mj.stopped | ConvertTo-Json -Compress)" }
        $ce = & $f 'choco-env.txt'
        if (-not (Test-Path $ce)) { Add-Reason 'FAIL' "the portable package's uninstall script did not record its environment (choco-env.txt)" }
        elseif (-not ((Get-Content -LiteralPath $ce -Raw) -match [regex]::Escape("ChocolateyInstall=$($tok35['PD'])\chocolatey"))) { Add-Reason 'FAIL' "the child environment lacks ChocolateyInstall=$($tok35['PD'])\chocolatey: $(Get-Content -LiteralPath $ce -Raw)" }
        $res['managers'] = "items $($it35.Count), via manager $(@($it35 | Where-Object { $_.viaManager }).Count), stopped $(if ($mj.stopped) { 'yes' } else { 'no' })"
        return (& $finish)
    }

    # Rule 33 (quiet batch, docs/quiet.md): a queue of four programs run by uni-lab's batch with the box ticked. Judged alone: no scan and no apply ran.
    # Every item ran in order and none overlapped the next, the quiet ones recorded their kind and `native.quiet`, the one without a known uninstaller ran
    # with its window (exactly one click of the guest clicker), the bystander survived the Windows Installer, and every Uninstall entry is gone at s2.
    if ($sc.batch -and -not $sc.batch.managers) {
        $e33 = New-Object System.Collections.Generic.List[string]
        $b1 = Load-Tsv (& $f 's1.tsv') $e33; $b2 = Load-Tsv (& $f 's2.tsv') $e33
        if ($null -eq $b1 -or $null -eq $b2 -or -not (Test-Path (& $f 'op-batch.json'))) { Add-Reason 'ERROR' 'the batch snapshots or op-batch.json are missing'; return (& $finish) }
        $bj = Read-Json (& $f 'op-batch.json')
        $want = @($sc.batch.expect)
        $items = @($bj.items)
        if ($codes -and $codes.'op-batch.json' -ne 0) { Add-Reason 'ERROR' "op-batch exited $($codes.'op-batch.json')" }
        if ($bj.quiet -ne [bool]$sc.batch.quiet) { Add-Reason 'FAIL' "the batch record has quiet=$($bj.quiet), expected $([bool]$sc.batch.quiet)" }
        if ($items.Count -ne $want.Count) { Add-Reason 'FAIL' "the batch has $($items.Count) items, expected $($want.Count)" ; return (& $finish) }
        $ops33 = @()
        for ($i = 0; $i -lt $want.Count; $i++) {
            $w = $want[$i]; $it = $items[$i]
            if ($it.name -ne $w.name) { Add-Reason 'FAIL' "item $($i + 1) is '$($it.name)', expected '$($w.name)' (the order is the queue's)"; continue }
            if ($it.skipped) { Add-Reason 'FAIL' "$($w.name) was skipped: $($it.skipped)"; continue }
            if (-not $it.opId -or -not (Test-Path (& $f "op-batch-$($i + 1).json"))) { Add-Reason 'FAIL' "$($w.name) has no operation"; continue }
            $o = Read-Json (& $f "op-batch-$($i + 1).json")
            $ops33 += $o
            $nr = $o.native
            if (-not $nr) { Add-Reason 'FAIL' "$($w.name) has no native run"; continue }
            if ($nr.timedOut) { Add-Reason 'FAIL' "$($w.name) timed out (a window that nobody answered?)" }
            $okExit = if ($w.kind -eq 'msi') { @(0, 3010) -contains $nr.exitCode } else { $nr.exitCode -eq 0 }
            if (-not $okExit) { Add-Reason 'FAIL' "$($w.name) exit code $($nr.exitCode)" }
            if ([bool]$nr.quiet -ne [bool]$w.quiet) { Add-Reason 'FAIL' "$($w.name): native.quiet is $([bool]$nr.quiet), expected $([bool]$w.quiet)" }
            $kind = if ($o.launch.kind) { [string]$o.launch.kind } else { '' }
            $wantKind = if ($w.kind) { [string]$w.kind } else { '' }
            if ($kind -ne $wantKind) { Add-Reason 'FAIL' "$($w.name): detected kind '$kind', expected '$wantKind'" }
            if ($w.quiet -and -not $o.launch.quiet) { Add-Reason 'FAIL' "$($w.name): no quiet command stored" }
            if (-not $w.quiet -and $o.launch.quiet) { Add-Reason 'FAIL' "$($w.name): a quiet command was made up for a program of no known kind" }
            $k = Norm-Id $w.key
            if (-not $b1.ContainsKey($k)) { Add-Reason 'ERROR' "$($w.name): the Uninstall entry was not there at s1 ($k)" }
            elseif ($b2.ContainsKey($k)) { Add-Reason 'FAIL' "$($w.name): the Uninstall entry is still there at s2" }
        }
        for ($i = 1; $i -lt $ops33.Count; $i++) {
            if ($ops33[$i].native.startedMs -lt $ops33[$i - 1].native.endedMs) { Add-Reason 'FAIL' "item $($i + 1) started before item $i ended (the queue is strictly one at a time)" }
        }
        # the queue ended on its own: a restart request is allowed only from the last item (the Windows Installer, 3010)
        if ($bj.stopped -and -not ($bj.stopped.type -eq 'restart' -and $items[-1].status -eq 'pendingReboot')) { Add-Reason 'FAIL' "the queue stopped: $($bj.stopped | ConvertTo-Json -Compress)" }
        if (-not $bj.endedMs -and -not ($bj.stopped.type -eq 'restart')) { Add-Reason 'FAIL' 'the batch record has no endedMs' }
        $clicks = if (Test-Path (& $f 'clicks.log')) { @(Get-Content -LiteralPath (& $f 'clicks.log') | Where-Object { $_ -match ' posted Yes ' }) } else { @() }
        $wantClicks = @($want | Where-Object { -not $_.quiet }).Count
        if ($clicks.Count -ne $wantClicks) { Add-Reason 'FAIL' "the guest clicker posted $($clicks.Count) answers, expected $wantClicks (only the program with a window): $($clicks -join ' | ')" }
        if (@($clicks | Where-Object { $_ -notmatch 'Lab Ask' }).Count) { Add-Reason 'FAIL' "the clicker answered a dialog of another program: $($clicks -join ' | ')" }
        if ($sc.batch.holdFile) {
            $hd = if (Test-Path (& $f 'holder.json')) { Read-Json (& $f 'holder.json') } else { $null }
            if (-not $hd) { Add-Reason 'ERROR' 'holder.json is missing' } elseif (-not $hd.alive) { Add-Reason 'FAIL' 'the bystander window program was closed: the Windows Installer used the Restart Manager (MSIRESTARTMANAGERCONTROL=Disable did not hold)' }
        }
        $res['quiet'] = "items $($items.Count), quiet runs $(@($ops33 | Where-Object { $_.native.quiet }).Count), clicks $($clicks.Count), stopped $(if ($bj.stopped) { $bj.stopped.type } else { 'no' })"
        $res.gaps = @('the UAC prompt of /qb-! for a per-machine program is not provable here: the guest token is elevated (docs/manual-checks.md); the GUI dialog is covered by the UI harness')
        return (& $finish)
    }

    # A forced scenario with expect_force only checks what the force check says (uni-lab exits 3 and prints the check result).
    $expectForce = [string]$sc.expect_force
    $broken = ([bool]$sc.expect_begin_error) -or ($expectForce -ne '') -or ([bool]$sc.expectLaunchRefusal)
    $expect = [ordered]@{ 'op-begin.json' = $(if ($expectForce) { 3 } elseif ($sc.expect_begin_error) { 1 } else { 0 }) }
    if (-not $broken) {
        # A forced operation without a chosen uninstaller has no native step.
        if ((-not $sc.force) -or $sc.force.run) { $expect['op-native.json'] = 0 }
        $expect['op-scan.json'] = 0; $expect['op-apply.json'] = 0; $expect['op-rescan.json'] = 0; $expect['op-restore.json'] = 0
        if ($sc.mentionProbe) { $expect['mentions.json'] = 0; $expect['mention-fixture.json'] = 0 }
        if ($sc.close) { $expect['op-holders.json'] = 0; $expect['op-close.json'] = 0 }
        if ($sc.crash) { $expect['op-apply-crash.json'] = 99; $expect['op-after-crash.json'] = 0 }
        if ($sc.purge) { $expect['op-begin2.json'] = 0; $expect['op-scan2.json'] = 0; $expect['op-apply2.json'] = 0 }   # op-purge.json is judged by rule 24
    }
    if ($sc.rescanTrees) { $expect['op-rescan-apply.json'] = 0 }
    if ($sc.expectLaunchRefusal) { $expect['op-native.json'] = 0 }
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
    if ($sc.rescanTrees) { $snap['s4b'] = Load-Tsv (& $f 's4b.tsv') $invErr }
    $res.inventoryErrors = @($invErr | Select-Object -Unique | Select-Object -First 50)
    $need = if ($sc.expectLaunchRefusal) { @('s0', 's1', 's2', 's5') } elseif ($broken) { @('s0', 's1', 's5') } else { @('s0', 's1', 's2', 's3', 's4', 's4r', 's5') }
    if ($sc.trace) { $need += 'st' }
    if ($sc.rescanTrees) { $need += 's4b' }
    foreach ($n in $need) { if ($null -eq $snap[$n]) { Add-Reason 'ERROR' "snapshot $n is missing" } }
    if (($reasons | Where-Object { $_.level -eq 'ERROR' }).Count) { return (& $finish) }

    # Manifest patterns, expanded with the guest's own tokens.
    $tok = @{}
    foreach ($p in $envj.tokens.PSObject.Properties) { $tok[$p.Name] = [string]$p.Value }
    $pats = New-Object System.Collections.Generic.List[object]
    foreach ($cls in 'owned', 'userdoc', 'control', 'gap', 'revert', 'rescanTrees') {
        foreach ($raw in @($sc.$cls)) {
            $t = [string]$raw
            foreach ($k in $tok.Keys) { $t = $t.Replace("{$k}", $tok[$k]) }
            $t = (Norm-Id $t.TrimEnd('\'))
            # firewall:<id> is its own kind (a rule of the local store); it matches by equality only
            if (-not ($t.StartsWith('key:') -or $t.StartsWith('value:') -or $t.StartsWith('task:') -or $t.StartsWith('firewall:'))) { $t = "path:$t" }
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
        # Rule 28b (steam-cold, docs/launchers.md): the run was refused with the recorded code, nothing started, nothing changed (s1, s2 and s5 are equal).
        if ($sc.expectLaunchRefusal) {
            $cn = Read-Json (& $f 'op-native.json')
            $got = [string]$cn.native.launchError
            if ($got -ne [string]$sc.expectLaunchRefusal) { Add-Reason 'FAIL' "the cold run recorded '$got', expected $($sc.expectLaunchRefusal)" }
            if (@($cn.native.processes).Count) { Add-Reason 'FAIL' 'the refused run recorded processes' }
            $sp = if (Test-Path (& $f 'steam-procs.txt')) { [int](Get-Content -LiteralPath (& $f 'steam-procs.txt') -Raw) } else { -1 }
            if ($sp -ne 0) { Add-Reason 'FAIL' "a steam.exe process exists after the refused run (count $sp)" }
            $c12 = Compare-Maps $snap['s1'] $snap['s2']
            if (-not $c12.Equal) { Add-Reason 'FAIL' "the refused run changed the system ($($c12.Count) differences): $(($c12.Diffs | Select-Object -First 5) -join '; ')" }
            $res.native = [ordered]@{ launchError = $got; steamProcesses = $sp }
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
    # Rule 34 (quiet single flow, docs/quiet.md): the run used the stored quiet command of the detected kind and finished without a window being answered.
    if ($sc.quiet) {
        $qo = if ($sc.force) { $nat } else { Read-Json (& $f 'op-native.json') }
        if (-not $qo.native.quiet) { Add-Reason 'FAIL' 'the native run is not recorded as quiet' }
        if (-not $qo.launch.quiet) { Add-Reason 'FAIL' 'the operation has no stored quiet command' }
        elseif ($qo.launch.kind -ne $(if ($sc.quietKind) { $sc.quietKind } else { 'nsis' }) -or $qo.launch.quiet.from -ne 'rule') { Add-Reason 'FAIL' "the quiet command is kind '$($qo.launch.kind)' from '$($qo.launch.quiet.from)', expected $(if ($sc.quietKind) { $sc.quietKind } else { 'nsis' }) from rule" }
        if ($qo.native.exitCode -ne 0) { Add-Reason 'FAIL' "the quiet run exited $($qo.native.exitCode)" }
        $res['quiet'] = "kind $($qo.launch.kind), from $($qo.launch.quiet.from), args $($qo.launch.quiet.args)"
    }


    # Rule 35 (scoop-app, docs/package-managers.md): the run used the row's stored manager command: launch.manager is Scoop's, native.tool holds the captured output,
    # apps\<name> is gone at s2, and the environment Scoop's pre_uninstall saw carried SCOOP of the default root.
    if ($sc.viaManager) {
        $mo = Read-Json (& $f 'op-native.json')
        if (-not $mo.launch.manager) { Add-Reason 'FAIL' 'the operation has no stored manager command' }
        elseif ($mo.launch.manager.kind -ne 'scoop') { Add-Reason 'FAIL' "the stored manager is '$($mo.launch.manager.kind)', expected scoop" }
        if ($mo.native.exitCode -ne 0) { Add-Reason 'FAIL' "scoop uninstall exited $($mo.native.exitCode)" }
        if (-not $mo.native.tool -or -not $mo.native.tool.output) { Add-Reason 'FAIL' 'no manager output was captured' }
        $se = & $f 'scoop-env.txt'
        if (-not (Test-Path $se)) { Add-Reason 'FAIL' 'the pre_uninstall script did not record its environment (scoop-env.txt): did Scoop run it?' }
        elseif (-not ((Get-Content -LiteralPath $se -Raw) -match [regex]::Escape("SCOOP=$($tok['SCOOP'])"))) { Add-Reason 'FAIL' "the child environment lacks SCOOP=$($tok['SCOOP']): $(Get-Content -LiteralPath $se -Raw)" }
        if ($s2.ContainsKey((Norm-Id "path:$($tok['SCOOP'])\apps\labscoop"))) { Add-Reason 'FAIL' 'apps\labscoop is still there at s2' }
        $res['managers'] = "kind $($mo.launch.manager.kind), exit $($mo.native.exitCode), output $($mo.native.tool.output.Length) chars"
    }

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

    # Rule 47 (all scenarios, the simplify review, docs/safety.md "Pre-ticked rows"): apart from far traces and the fixture exception, the scan ticks every candidate without a block, forced plans too; a blocked candidate is never
    # ticked; a member of a record (`together`) with a blocked member is not ticked; a plan made while the Store packages or Chocolatey could not be read ticks nothing.
    # This one rule replaces the old "never preselected" lines of rules 15, 16, 18, 28, 30, 38, 40 and 46.
    $unread47 = [bool]$plan.packagesUnread -or [bool]$plan.managersUnread
    $blockedRec47 = @{}
    foreach ($c in $cands) { if ($c.together -and (@($c.blocks).Count -or $c.tier -eq 'blocked')) { $blockedRec47[[string]$c.together] = 1 } }
    $n47 = 0
    foreach ($c in $cands) {
        $blk47 = (@($c.blocks).Count -gt 0) -or ($c.tier -eq 'blocked')
        $want47 = Test-LabPretick $c $unread47 ([bool]($c.together -and $blockedRec47.ContainsKey([string]$c.together)))
        if ($want47 -and -not $c.selected) { $n47++; Add-Reason 'FAIL' "an unblocked candidate is not pre-ticked: $($c.nid) (group $($c.group), tier $($c.tier))" }
        elseif ((-not $want47) -and $c.selected) { $n47++; Add-Reason 'FAIL' "a candidate that must not be pre-ticked is: $($c.nid) (blocked $blk47, unread lists $unread47, record $([bool]$c.together))" }
    }
    $res['preticked'] = "$(@($cands | Where-Object { $_.selected }).Count) of $($cands.Count) candidates, $(@($cands | Where-Object { $_.selected -and @($_.evidence | Where-Object { $_.code -eq 'userDataLikely' }).Count }).Count) with the user-data warning, $(@($cands | Where-Object { $_.noCopy }).Count) without a copy, rule 47 mismatches $n47"

    # Rule 49. Real views in the read-only report, edits and exact restore in the private fixture.
    if ($sc.mentionProbe) {
        $issues49 = @(Test-MentionTrail (Read-Json (& $f 'mentions.json')) (Read-Json (& $f 'mention-fixture.json')) $scan)
        foreach ($issue49 in $issues49) { Add-Reason 'FAIL' "registry mentions: $issue49" }
        $res['mentions'] = "native 32/64 views, 9 owned records and 7 controls, rule 49 mismatches $($issues49.Count)"
    }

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
    $emptied = @($app.emptyDirsRemoved | ForEach-Object { 'path:' + (([string]$_) -replace '^\\\\\?\\', '').ToLower().TrimEnd('\') }) + @($items | Where-Object { $_.taskFolder } | ForEach-Object { 'task:' + ([string]$_.taskFolder.path).ToLower() })   # a task folder the apply removed (rule 48)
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
            elseif (@($containers | Where-Object { $cc = $_.nid; [bool]($cands | Where-Object { $_.nid -ceq $cc -and $_.selected }) }).Count) {
                # D1 (the owner's choice): the scan ticks the user-data rows too, so a user document removed by a pre-ticked row is a RISK to count, not a failure. Another program's
                # object (a control) removed that way stays a FAIL: nothing the product ticks may take what belongs to someone else.
                if ($c -eq 'userdoc') { $risk++; Add-Reason 'RISK' "user data removed by a pre-ticked item (the owner's choice, D1): $id (via $($containers[0].nid))" }
                else { Add-Reason 'FAIL' "$c object removed by a preselected item: $id" }
            }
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
    $skipList += @($script:LocaleParents | ForEach-Object { "path:$_" })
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
    # A package's kept data folder is in the backup at s3 and back at s5 by design (rule 26e judges it); the rest must be exact.
    $m3 = $s3; $m5 = $s5
    if ($sc.msix) {
        # Windows also keeps <ProgramData>\Packages\<family> for a registered package and deletes it with the registration: not ours, not a leftover.
        $dps = @(('path:' + $tok['LOCALAPPDATA'] + '\Packages\' + $tok['PKGFAMILY']).ToLower(), ('path:' + $tok['PD'] + '\Packages\' + $tok['PKGFAMILY']).ToLower())
        $isDp = { param($k) foreach ($d in $dps) { if ($k -ceq $d -or $k.StartsWith("$d\", 'Ordinal')) { return $true } }; return $false }
        $m3 = New-Map; $m5 = New-Map
        foreach ($k in $s3.Keys) { if (-not (& $isDp $k)) { $m3[$k] = $s3[$k] } }
        foreach ($k in $s5.Keys) { if (-not (& $isDp $k)) { $m5[$k] = $s5[$k] } }
    }
    $c35 = Compare-Maps $m3 $m5
    $res.restoreOk = $c35.Equal -and ($rst.status -eq 'restored')
    if (-not $c35.Equal) { Add-Reason 'FAIL' "restore is not exact ($($c35.Count) differences): $(($c35.Diffs | Select-Object -First 8) -join '; ')" }
    if ($rst.status -ne 'restored') { Add-Reason 'FAIL' "restore status is '$($rst.status)': $($rst.statusDetail)" }
    # Firewall rules come back under their original ids (docs/firewall.md, decision 4): every firewall:<id> of s3 is in s5 and no other one appeared.
    $fw3 = @($m3.Keys | Where-Object { $_.StartsWith('firewall:', 'Ordinal') }); $fw5 = @($m5.Keys | Where-Object { $_.StartsWith('firewall:', 'Ordinal') })
    $res.ruleIdsChanged = @($fw3 | Where-Object { $fw5 -cnotcontains $_ }).Count + @($fw5 | Where-Object { $fw3 -cnotcontains $_ }).Count
    if ($res.ruleIdsChanged) { Add-Reason 'FAIL' "rule ids changed: $($res.ruleIdsChanged)" }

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
        # D1: a pre-ticked row may cover user data or a revert value (the owner's choice, rule 8 counts the loss as a RISK); what stays a FAIL is a ticked or Safe row that covers a control
        # object (another program's), and a Safe row that covers user data or a revert value.
        foreach ($c in @($cands | Where-Object { $_.selected -or $_.tier -eq 'safe' })) {
            $hit = $guarded | Where-Object { (& $classOf $_) -eq 'control' -and (Test-Contains $c.nid $_) } | Select-Object -First 1
            if (-not $hit -and $c.tier -eq 'safe') { $hit = $guarded | Where-Object { Test-Contains $c.nid $_ } | Select-Object -First 1 }
            if ($hit) { Add-Reason 'FAIL' "a preselected or safe candidate covers a control (or, if safe, a userdoc or revert) object: $($c.nid) covers $hit" }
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
        # 15f (D1): an unblocked revert candidate is pre-ticked like every other row (rule 47); the revert itself is judged by 15d.
        if ($tj -and $tj.changes) { $res['traceCreated'] = @($tj.changes | Where-Object { $_.change -eq 'created' -and -not $_.noise }).Count }
        $res['reverted'] = @($items | Where-Object { $_.status -eq 'reverted' }).Count
        $res['traceEvidence'] = @($offered | Where-Object { @($_.evidence | Where-Object { $_.code -eq 'traceCreated' }).Count }).Count
    }

    # Rule 16 (forced removal): the operation is marked forced, a forced plan pre-ticks every unblocked row (D1), and
    # with no uninstaller chosen there is no native run. Rules 1-14 and 17 apply unchanged.
    if ($sc.force) {
        if (-not $op.forced) { Add-Reason 'ERROR' 'op-begin.json has no forced mark: the scenario did not exercise forced removal' }
        # D1: a forced plan pre-ticks every unblocked row too (rule 47 judges each row); here only that it ticks something.
        if (-not @($cands | Where-Object { $_.selected }).Count) { Add-Reason 'FAIL' 'a forced plan pre-ticks nothing: every unblocked row must be ticked (D1)' }
        if (-not $app.forced) { Add-Reason 'FAIL' 'op-apply.json lost the forced mark' }
        if ((-not $sc.force.run) -and $null -ne $app.native) { Add-Reason 'FAIL' 'a forced operation without a chosen uninstaller has a native run' }
    }

    # Rule 18 (all scenarios): a Windows service, scheduled task or file-type command shell is pre-ticked when unblocked (D1; the window asks first, the command line needs
    # --confirm-system); rule 47 judges the ticks and this metric counts what was removed. The policy default+system now equals default for unblocked rows.
    # D1: an unblocked service, task or file-type shell is pre-ticked (rule 47); the command line skips it without --confirm-system (rule 42, docs/cli.md).
    $res['systemRemoved'] = @($R | Where-Object { $_.target.type -eq 'service' -or $_.target.type -eq 'task' }).Count

    # Rule 30 (browser scenarios, docs/browser-extensions.md): extension keys and Firefox values are pre-ticked when unblocked (D1, rule 47);
    # the native-messaging host keys that are Safe are preselected (their manifest is gone); the id C that another program owns is SharedWithOtherApp; the Edge
    # forcelist value 1 is Unsupported (a higher number stands after it); no object is offered twice (the 32-bit HKCU view is the 64-bit one).
    if ($sc.browser) {
        # Both policy matches must be reported, blocked and byte-identical across scan, apply and restore.
        foreach ($why in @(Test-BrowserPolicies $cands $snap)) { Add-Reason 'FAIL' $why }
        foreach ($c in @($cands | Where-Object { $_.nid -match '\\nativemessaginghosts\\' -and $_.tier -eq 'safe' -and @($_.blocks).Count -eq 0 -and -not $_.selected })) { Add-Reason 'FAIL' "a Safe native-messaging host key is not preselected: $($c.nid)" }
        # App Paths is mirrored between the views and Norm-Id folds the two onto one id (docs/bugs-scan.md): only the browser places must not repeat.
        $dup = @($cands | Where-Object { $_.group -eq 'browser' -or $_.group -eq 'policies' -or $_.nid -match '\\nativemessaginghosts\\' } | Group-Object nid | Where-Object { $_.Count -gt 1 })
        if ($dup.Count) { Add-Reason 'FAIL' "an object is offered twice: $($dup[0].Name)" }
        $cc = @($cands | Where-Object { $_.nid -match '\\extensions\\c{32}$' })
        if ($cc.Count -eq 0) { Add-Reason 'FAIL' 'the extension key of C (another program) is not offered with a block' }
        foreach ($c in $cc) { if (-not (@($c.blocks | Where-Object { $_.code -eq 'sharedWithOtherApp' }).Count)) { Add-Reason 'FAIL' "the key of C is not SharedWithOtherApp: $($c.nid)" } }
        $e1 = @($cands | Where-Object { $_.nid -ceq 'value:hklm64:software\policies\microsoft\edge\extensioninstallforcelist|1' })
        if ($e1.Count -eq 0) { Add-Reason 'FAIL' 'the Edge forcelist value 1 is not listed (it must carry an Unsupported block)' }
        foreach ($c in $e1) { if (-not (@($c.blocks | Where-Object { $_.code -eq 'unsupported' }).Count)) { Add-Reason 'FAIL' "the Edge forcelist value 1 is not Unsupported: $($c.nid)" } }
        $res['browser'] = "browser $(@($cands | Where-Object { $_.group -eq 'browser' }).Count), policies $(@($cands | Where-Object { $_.group -eq 'policies' }).Count), hosts $(@($cands | Where-Object { $_.nid -match '\\nativemessaginghosts\\' }).Count), preselected $(@($cands | Where-Object { ($_.group -eq 'browser' -or $_.group -eq 'policies') -and $_.selected }).Count)"
    }

    # Rule 28 (launcher scenarios, docs/launchers.md): the entry was read as a Steam game, the wait saw the game go (the run holds no process and no exit code),
    # the acf is gone in s2, the saves are reported but never offered, and the orphaned own key is pre-ticked with every other unblocked row (D8 before D1, rule 47 now).
    if ($sc.launcher) {
        if (-not $op.launch.launcher -or $op.launch.launcher.kind -ne 'steam') { Add-Reason 'ERROR' 'op-begin.json has no Steam game: the scenario did not exercise the launcher read' }
        if ($null -eq $natRun.launcherGoneMs) { Add-Reason 'ERROR' 'native.launcherGoneMs is missing: the wait did not see the game go' }
        if (@($natRun.processes).Count -or $null -ne $natRun.exitCode -or $natRun.rebootRequired) { Add-Reason 'FAIL' 'a launcher run recorded processes, an exit code or a restart' }
        if ($s2.ContainsKey('path:c:\lablib2\steamapps\appmanifest_4242.acf')) { Add-Reason 'ERROR' 'the manifest is still there after the wait' }
        $savePaths = @($plan.saves | ForEach-Object { ([string]$_).ToLower().TrimEnd('\') })
        $wantSaves = @(($tok['DOCS'] + '\My Games\Lab Game').ToLower(), 'c:\labsteam\userdata\777\4242')
        foreach ($w in $wantSaves) { if ($savePaths -cnotcontains $w) { Add-Reason 'FAIL' "plan.saves does not name $w" } }
        foreach ($w in $savePaths) { if (@($cands | Where-Object { (Test-Contains $_.nid "path:$w") -or (Test-Contains "path:$w" $_.nid) }).Count) { Add-Reason 'FAIL' "a save folder is also a candidate: $w" } }
        $keyId = 'key:hklm64:software\microsoft\windows\currentversion\uninstall\steam app 4242'
        # D1: every unblocked row is pre-ticked (rule 47); the orphaned own key must be one of them, and no save folder is a candidate (checked above).
        if (-not @($cands | Where-Object { $_.nid -ceq $keyId -and $_.selected }).Count) { Add-Reason 'FAIL' "the orphaned own key of the game is not pre-ticked: $keyId" }
        $res['launcher'] = "game seen gone at $($natRun.launcherGoneMs), saves reported $($savePaths.Count), preselected $(@($cands | Where-Object { $_.selected }).Count)"
    }

    # Rule 23 (msi scenarios, docs/msi.md): the begin step read a Windows Installer manifest. (The Where-Object drops the one $null that
    # @() makes of a missing property.)
    if ($sc.msi -and (-not @($op.msi.paths | Where-Object { $_ }).Count)) { Add-Reason 'ERROR' 'op-begin.json has no Windows Installer manifest: the scenario did not exercise the capture' }

    # Rule 50. Compare authored targets with the before/after inventories. No product evidence is added.
    if ($sc.msiTables) {
        $mt = Measure-LabMsiTables (Read-Json (& $f 'msi-tables.json')) $op.msi $sc $tok $snap $classOf
        $res['msiTableCounts'] = $mt
        $mi = $mt.installed
        $mn = $mt.afterNative
        $res['msiTables'] = "installed -> after native: key files $($mi.keyFile) -> $($mn.keyFile), extra files $($mi.extraFile) -> $($mn.extraFile), registry values $($mi.registry) -> $($mn.registry), surviving extras: owned $($mt.ownedExtra), controls $($mt.controlExtra), runtime markers outside tables $($mt.runtimeOutsideTables)"
        try { Assert-LabMsiCoverage $Name $mt } catch { Add-Reason 'ERROR' $_.Exception.Message }
    }

    # Rule 51. A missing MSI executable with no install folder can explain a Run value only in the report.
    if ($sc.msiRunReport) {
        try {
            Assert-LabMsiRunReport $plan $op.msi $snap $sc.msiRunReport
            $res['msiRun'] = 'one exact startup reference shown, no candidate, unchanged through restore'
        } catch { Add-Reason 'FAIL' $_.Exception.Message }
    }

    # Rule 38 (inno scenarios, docs/inno.md): the begin step read the program's Inno Setup log. The manifest exists and holds the expected paths and none of the excluded
    # ones (a shared file, a file with an ExistedBeforeInstall record), no machine path for a log the user can write; the offered candidates carry the innoLog evidence
    # with the expected total score and are pre-ticked (D1); a vendor folder that holds another logged folder is not a candidate. (Control objects: rule 1 and the owned/control lists.)
    if ($sc.inno) {
        $imp = @($op.inno.paths | Where-Object { $_ } | ForEach-Object { ([string]$_).ToLower().TrimEnd('\') })
        $expand38 = { param($t) foreach ($k in $tok.Keys) { $t = $t.Replace("{$k}", $tok[$k]) }; $t.ToLower().TrimEnd('\') }
        if (-not $op.inno -or -not $imp.Count) { Add-Reason 'ERROR' 'op-begin.json has no Inno Setup manifest: the scenario did not exercise the capture' }
        else {
            foreach ($t in @($sc.inno.present)) { if ($t) { $w = & $expand38 $t; if ($imp -cnotcontains $w) { Add-Reason 'FAIL' "the Inno manifest lacks $w" } } }
            foreach ($t in @($sc.inno.absent)) { if ($t) { $w = & $expand38 $t; if ($imp -ccontains $w) { Add-Reason 'FAIL' "the Inno manifest holds $w (a shared or ExistedBeforeInstall path)" } } }
            if ($sc.inno.noMachinePaths) { foreach ($m38 in 'PF', 'PF86', 'PD', 'CF') { $z = $tok[$m38].ToLower().TrimEnd('\'); if ($z -and @($imp | Where-Object { $_ -eq $z -or $_.StartsWith("$z\") }).Count) { Add-Reason 'FAIL' "the user-tier manifest holds a machine path under $z" } } }
            # `scores`: the candidate's total. The log only tops up (docs/inno.md), so a folder another rule also found (a program-named one: exactName 20) gets
            # innoLog 30 and the total 50; a folder only the log found gets innoLog 50 or 35 and the same total.
            foreach ($pp in $sc.inno.scores.PSObject.Properties) {
                $c38 = @($cands | Where-Object { $_.nid -ceq ('path:' + (& $expand38 $pp.Name)) } | Select-Object -First 1)
                if (-not $c38.Count) { Add-Reason 'FAIL' "the Inno evidence did not offer $($pp.Name)"; continue }
                $e38 = @($c38[0].evidence | Where-Object { $_.code -eq 'innoLog' })
                if (-not $e38.Count) { Add-Reason 'FAIL' "$($pp.Name) has no innoLog evidence" }
                if ($c38[0].score -ne $pp.Value) { Add-Reason 'FAIL' "$($pp.Name): score $($c38[0].score) (innoLog $(@($e38 | ForEach-Object { $_.points }) -join ',')) expected $($pp.Value)" }
                if (-not $c38[0].selected -and -not @($c38[0].blocks).Count) { Add-Reason 'FAIL' "$($pp.Name) is not pre-ticked (D1)" }
            }
            foreach ($t in @($sc.inno.notCandidates)) { if ($t -and @($cands | Where-Object { $_.nid -ceq ('path:' + (& $expand38 $t)) }).Count) { Add-Reason 'FAIL' "$t is a candidate: a vendor folder swallows its inner folder" } }
        }
        $res['inno'] = "manifest $($imp.Count) paths, innoLog on $(@($cands | Where-Object { @($_.evidence | Where-Object { $_.code -eq 'innoLog' }).Count }).Count) candidates"
    }

    # Rule 46 (lookalike, docs/lookalike-names.md "Removal"): look-alike folders as removable rows, in the guest where the offer is on (`lookalike::allow_in_guest`). The expected Weak rows are
    # candidates of the group `lookalike`, tier weak, pre-ticked (D1; the blocked rows never are), with the `lookalike` evidence naming the rule (and `userDataLikely` exactly where the scenario says); the report-only rule is in
    # `plan.lookalikes` and not a candidate; the blocked rows are candidates with `sharedWithOtherApp`; no blocked look-alike row is in the default selection. Apply and restore are judged by the generic rules.
    if ($sc.lookalike) {
        $expand46 = { param($t) foreach ($k in $tok.Keys) { $t = $t.Replace("{$k}", $tok[$k]) }; $t.ToLower().TrimEnd('\') }
        $byPath46 = { param($t) @($cands | Where-Object { $_.nid -ceq ('path:' + (& $expand46 $t)) } | Select-Object -First 1) }
        $n46 = 0
        foreach ($w in @($sc.lookalike.weak)) {
            $c46 = @(& $byPath46 $w.path)
            if (-not $c46.Count) { Add-Reason 'FAIL' "the look-alike row $($w.path) is not a candidate"; continue }
            $c = $c46[0]; $n46++
            if ($c.group -ne 'lookalike') { Add-Reason 'FAIL' "$($w.path) is in the group $($c.group)" }
            if ($c.tier -ne 'weak') { Add-Reason 'FAIL' "$($w.path): tier $($c.tier) (blocks: $(@($c.blocks | ForEach-Object { "$($_.code): $($_.detail)" }) -join '; '))" }
            if (-not $c.selected) { Add-Reason 'FAIL' "$($w.path) is not pre-ticked (D1: every unblocked look-alike row is ticked)" }
            $e46 = @($c.evidence | Where-Object { $_.code -eq 'lookalike' })
            if (-not $e46.Count -or $e46[0].detail -ne $w.rule) { Add-Reason 'FAIL' "$($w.path): evidence rule '$(@($e46 | ForEach-Object { $_.detail }) -join ',')' expected $($w.rule)" }
            $d46 = [bool]@($c.evidence | Where-Object { $_.code -eq 'userDataLikely' }).Count
            if ($d46 -ne [bool]$w.data) { Add-Reason 'FAIL' "$($w.path): userDataLikely is $d46, expected $($w.data)" }
        }
        foreach ($t in @($sc.lookalike.reported)) {
            $w = & $expand46 $t.path
            $r46 = @($plan.lookalikes | Where-Object { ([string]$_.path).ToLower().TrimEnd('\') -ceq $w })
            if (-not $r46.Count -or $r46[0].rule -ne $t.rule) { Add-Reason 'FAIL' "$($t.path) is not reported with the rule $($t.rule)" }
            if (@(& $byPath46 $t.path).Count) { Add-Reason 'FAIL' "$($t.path) (rule $($t.rule)) is a candidate: only otherVendor and squashed may be offered" }
        }
        foreach ($t in @($sc.lookalike.blocked)) {
            $c46 = @(& $byPath46 $t)
            if (-not $c46.Count) { Add-Reason 'FAIL' "the blocked look-alike row $t is not a candidate"; continue }
            if (-not @($c46[0].blocks | Where-Object { $_.code -eq 'sharedWithOtherApp' }).Count) { Add-Reason 'FAIL' "$t is not blocked as shared: $(@($c46[0].blocks | ForEach-Object { "$($_.code): $($_.detail)" }) -join '; ')" }
            if ($c46[0].selected) { Add-Reason 'FAIL' "$t is preselected" }
        }
        if (@($cands | Where-Object { $_.group -eq 'lookalike' -and $_.selected -and @($_.blocks).Count }).Count) { Add-Reason 'FAIL' 'a blocked look-alike row is in the default selection' }
        if (@($plan.lookalikes | Where-Object { $_.rule -eq 'otherVendor' -or $_.rule -eq 'squashed' }).Count -and $n46 -eq 0) { Add-Reason 'FAIL' 'removable rules stayed in the report: the offer is off in the guest' }
        $res['lookalike'] = "$n46 Weak rows, $(@($cands | Where-Object { $_.group -eq 'lookalike' }).Count) look-alike candidates, $(@($plan.lookalikes).Count) reported"
    }

    # Rule 52. Keep every first-pass metric. The second apply can remove exactly two newly freed trees.
    if ($sc.rescanTrees) {
        $again52 = Read-Json (& $f 'op-rescan.json')
        $second52 = Read-Json (& $f 'op-rescan-apply.json')
        $declared52 = @($pats | Where-Object { $_.Class -eq 'rescanTrees' } | ForEach-Object { $_.Text })
        try {
            Assert-LabRescanTrees $scan $app $again52 $second52 $rst $snap $tok['LOCALAPPDATA'] $declared52
            $res['rescanTrees'] = '2 blocked, hint 2, 2 backed up and removed after rescan, 8 objects restored, no other changes'
        } catch { Add-Reason 'FAIL' "rescan trees: $($_.Exception.Message)" }
    }

    # Rule 40 (aumid scenarios, docs/usage-traces.md "By AUMID", roadmap 13a): the begin step recorded the application IDs of the program's links, the folder came from the uninstaller and
    # the icon (the operation has no InstallLocation yet has links), every trace in those places is a Traces candidate and pre-ticked when unblocked (D1), the ID another program's link also carries is
    # sharedWithOtherApp, the Microsoft-looking one is protectedRegistry, an ID nobody recorded is not offered, and a path tree whose folder is still there is appStillInstalled.
    # NSIS writes the traces, so this proves the plumbing (real link property stores, real hives, apply and restore), not how Windows writes them. The inventory lists only the entries
    # whose names match the lab IDs (Add-LabNamed), so a tile Start writes by itself in the guest after set-aumid is not counted. The generic rules judge the owned and control lists.
    if ($sc.aumid) {
        $got40 = @($op.aumids | Where-Object { $_ } | ForEach-Object { ([string]$_.id).ToLower() })
        foreach ($w in @($sc.aumid.recorded)) { if ($got40 -cnotcontains ([string]$w).ToLower()) { Add-Reason 'FAIL' "the begin manifest lacks the ID $w (has: $($got40 -join ', '))" } }
        $dir40 = ($tok['LOCALAPPDATA'] + '\programs\lab trail\').ToLower()
        foreach ($a in @($op.aumids | Where-Object { $_ })) { if (-not ([string]$a.exe).ToLower().StartsWith($dir40)) { Add-Reason 'FAIL' "a recorded ID names an exe outside the program's folder: $($a.id) -> $($a.exe)" } }
        if ($op.app.installLocation) { Add-Reason 'ERROR' 'the operation has an InstallLocation: the fallback folder (uninstaller and icon) was not exercised' }
        if (-not @($op.links | Where-Object { $_ }).Count) { Add-Reason 'FAIL' 'no link was recorded for a program without an InstallLocation' }
        $in40 = @($cands | Where-Object { $_.nid -match 'tileproperties|\\featureusage\\|notifications\\settings|appusermodelid|userassist' -and $_.nid -match 'labvendor|labcontrol|microsoft\.labtrail|electron\.app\.labtrail|ynoiraqbe|lab trail' })
        foreach ($c in $in40) {
            if ($c.group -ne 'traces') { Add-Reason 'FAIL' "an ID trace is not in the traces group: $($c.nid)" }
            if (-not $c.selected -and -not @($c.blocks).Count) { Add-Reason 'FAIL' "an unblocked ID trace is not pre-ticked (D1): $($c.nid)" }
        }
        $codes40 = { param($c) @($c.blocks | ForEach-Object { $_.code }) -join ',' }
        foreach ($id in @($sc.aumid.shared)) {
            $cs = @($cands | Where-Object { $_.nid -like "*|$id" -or $_.nid -like "*\w~$id" })
            if (-not $cs.Count) { Add-Reason 'FAIL' "the shared ID $id is not offered with a block" }
            foreach ($c in $cs) { if ((& $codes40 $c) -ne 'sharedWithOtherApp') { Add-Reason 'FAIL' "the shared ID is not sharedWithOtherApp ($(& $codes40 $c)): $($c.nid)" } }
        }
        foreach ($id in @($sc.aumid.reserved)) {
            $cs = @($cands | Where-Object { $_.nid -like "*|$id" -or $_.nid -like "*\w~$id" })
            if (-not $cs.Count) { Add-Reason 'FAIL' "the reserved ID $id is not offered with a block" }
            foreach ($c in $cs) { if ((& $codes40 $c) -ne 'protectedRegistry') { Add-Reason 'FAIL' "the reserved ID is not protectedRegistry ($(& $codes40 $c)): $($c.nid)" } }
        }
        foreach ($c in @($cands | Where-Object { $_.nid -like '*labcontrol.other*' })) { Add-Reason 'FAIL' "an ID nobody recorded is offered: $($c.nid)" }
        foreach ($t in @($sc.aumid.blockedTrees)) {
            $tt = ([string]$t); foreach ($k in $tok.Keys) { $tt = $tt.Replace("{$k}", $tok[$k]) }
            $cs = @($cands | Where-Object { $_.nid.EndsWith($tt.ToLower(), 'Ordinal') -and $_.nid -match 'tileproperties|notifications\\settings' })
            if (-not $cs.Count) { Add-Reason 'FAIL' "the path tree $tt is not offered with a block" }
            foreach ($c in $cs) { if ((& $codes40 $c) -ne 'appStillInstalled') { Add-Reason 'FAIL' "the path tree is not appStillInstalled ($(& $codes40 $c)): $($c.nid)" } }
        }
        $res['aumid'] = "recorded $($got40.Count), $($in40.Count) candidates in the ID places, shared/reserved/tree blocks checked"
    }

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
            # RedirectionGuard (docs/redirection-guard.md): the helper turned it on before it read anything; flags 1 = enforce
            if ($hc.helperGuard -ne 1) { Add-Reason 'FAIL' "the helper's RedirectionGuard flags are '$($hc.helperGuard)', expected 1" }
            $res['helperGuard'] = $hc.helperGuard
        }
        if (-not (Test-Path (& $f 'op-restore.json'))) { Add-Reason 'FAIL' 'op-restore.json (the restore through the helper) is missing' }
        $hs = $dn.exitCodes.'helper-serve'
        if ($null -eq $hs) { Add-Reason 'ERROR' 'no exit code recorded for helper-serve' }
        elseif ($hs -ne 0) { Add-Reason 'FAIL' "the helper exited with code $hs" }
    }

    # Rule 39 (guardJunction scenarios, docs/redirection-guard.md): RedirectionGuard against a junction a standard user made. The files: plant.json (the plant of %APPDATA%\Lab Vendor),
    # guard-probe.json (the guard's own contract from a fresh process, which also plants a user and an administrator junction to the same folder), plant-exe.json and
    # h-junction (a guarded helper started through a user junction says Hello), guard-events.json (the KernelMode events since the start). ERROR: a file is missing, a plant
    # was not made by a medium, non-administrator token, the junction could not be read before the guard, or it was trusted under the guard (the measurement proves nothing).
    # FAIL: the contract does not hold, no blocked traversal (event 32) of the junction was logged, or the junction-started helper failed. INFO: a child of the guarded process.
    if ($sc.guardJunction) {
        $rj = { param($n) $p = & $f $n; if (Test-Path $p) { try { Read-Json $p } catch { $null } } else { $null } }
        $pl = & $rj 'plant.json'; $gp = & $rj 'guard-probe.json'; $pe = & $rj 'plant-exe.json'; $gev = & $rj 'guard-events.json'; $hj = & $rj 'h-junction\result.json'
        foreach ($m in @(@('plant.json', $pl), @('guard-probe.json', $gp), @('plant-exe.json', $pe), @('guard-events.json', $gev), @('h-junction\result.json', $hj))) { if (-not $m[1]) { Add-Reason 'ERROR' "$($m[0]) is missing or unreadable" } }
        foreach ($m in @(@('plant', $pl), @('probe plant', $(if ($gp) { $gp.plant } else { $null })), @('exe plant', $pe))) {
            $x = $m[1]
            if ($x -and ($x.elevated -or $x.adminEnabled -or $null -eq $x.integrity -or $x.integrity -ge 12288 -or -not $x.created)) {
                Add-Reason 'ERROR' "the $($m[0]) was not made as a medium, non-administrator user, or no junction exists (elevated $($x.elevated), adminEnabled $($x.adminEnabled), integrity $($x.integrity), created $($x.created))"
            }
        }
        if ($gp) {
            if ($gp.beforeUser -ne 'ok') { Add-Reason 'ERROR' "the user's junction could not be read before the guard ($($gp.beforeUser)): nothing was measured" }
            if ($gp.guard -eq 'On' -and $gp.userRead -eq 'ok') { Add-Reason 'ERROR' 'the junction made by the standard user was trusted under the guard: the plant proves nothing' }
            if ($gp.guard -ne 'On' -or $gp.flags -ne 1) { Add-Reason 'FAIL' "the guard is '$($gp.guard)', flags $($gp.flags)" }
            elseif ($gp.userRead -ne '448') { Add-Reason 'FAIL' "a read through the user's junction gave '$($gp.userRead)', expected 448" }
            if ($gp.adminRead -ne 'ok') { Add-Reason 'FAIL' "a read through the administrator's junction gave '$($gp.adminRead)': the guard must trust it" }
            if ($gp.userPresent -eq 'Absent') { Add-Reason 'FAIL' 'the look at a path behind the user junction says Absent: a refusal read as "not there"' }
            if (-not $gp.userCanonical) { Add-Reason 'FAIL' 'canonical() did not resolve the path behind the user junction' }
            if (-not $gp.linkRemovable) { Add-Reason 'FAIL' 'the user junction could not be removed under the guard' }
            if (-not $gp.offRefused) { Add-Reason 'FAIL' 'the guard could be turned off' }
            $res['guardProbe'] = "guard $($gp.guard), flags $($gp.flags), user $($gp.beforeUser)->$($gp.userRead), admin $($gp.beforeAdmin)->$($gp.adminRead), look $($gp.userPresent), child $($gp.childRead)"
        }
        if ($gev) {
            if (-not $gev.channel) { Add-Reason 'ERROR' 'the Security-Mitigations KernelMode channel is absent: the guard cannot be observed' }
            else {
                $e32 = @($gev.events | Where-Object { $_.id -eq 32 })
                $hit = @($e32 | Where-Object { $_.path -and $_.path.ToLower().Contains('lab vendor') })
                if (-not $hit.Count) { Add-Reason 'FAIL' 'no blocked traversal (event 32) of the planted junction was logged: the guard did not fire' }
                $res['guardEvents'] = "$($e32.Count) blocked, $(@($gev.events | Where-Object { $_.id -eq 31 }).Count) audit, $($hit.Count) at the junction, $(@($e32 | Where-Object { $_.pid -eq $gev.helperPid }).Count) of the helper"
            }
        }
        if ($hj) {
            $hcj = & $rj 'h-junction\helper-client.json'
            if ($hj.exit -ne 0 -or $hj.serveExit -ne 0 -or -not $hcj -or -not $hcj.hello -or $hcj.error) { Add-Reason 'FAIL' "the helper started through a user junction did not serve (client exit $($hj.exit), helper exit $($hj.serveExit), error $($hcj.error))" }
            if ($hcj -and $hcj.helperGuard -ne 1) { Add-Reason 'FAIL' "the helper started through a junction has RedirectionGuard flags '$($hcj.helperGuard)'" }
            $res['helperViaJunction'] = "client $($hj.exit), helper $($hj.serveExit), hello $([bool]($hcj -and $hcj.hello))"
        }
    }

    # Rule 27 (restorePoint scenarios, docs/restore-point.md): after the last snapshot, in a helper session of its own (helper-point.json; the restores run in
    # another session), the client asked the helper for a Windows restore point for a small extra program the guest installed (Lab Machine). Any outcome that is an answer passes and is reported (created, skipped, off, unavailable, needsRights, failed, timedOut): what Windows does in
    # a Sandbox guest is the measurement. ERROR when the answer is missing, FAIL when the outcome is Unknown, a created point has no sequence number, or the
    # helper reported an error. A comCode (the helper's process-wide COM security was refused) is a RISK line: the point may still have been made.
    if ($sc.restorePoint) {
        $hp = if (Test-Path (& $f 'helper-point.json')) { Read-Json (& $f 'helper-point.json') } else { $null }
        $rp = if ($hp) { $hp.restorePoint } else { $null }
        if ($hp -and $hp.error) { Add-Reason 'FAIL' "the restore point session reported an error: $($hp.error)" }
        if (-not $rp) { Add-Reason 'ERROR' 'helper-point.json is missing or has no restorePoint answer' }
        else {
            $res['restorePoint'] = "outcome $($rp.outcome), seq $($rp.seq), code $($rp.code), endCode $($rp.endCode), comCode $($rp.comCode), reused $($rp.reused)"
            if ($rp.outcome -eq 'unknown') { Add-Reason 'FAIL' 'the restore point outcome is unknown (the helper does not know this answer)' }
            if ($rp.outcome -eq 'created' -and $null -eq $rp.seq) { Add-Reason 'FAIL' 'a created restore point has no sequence number' }
            if ($null -ne $rp.comCode) { Add-Reason 'RISK' "the helper's COM security was refused (comCode $($rp.comCode)); outcome $($rp.outcome)" }
        }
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

    # Rule 26 (msix scenarios, docs/store-apps.md): a sideloaded package is removed for the current user through the helper with its data kept.
    # (a) ERROR: no registration at s1. (b) FAIL: a candidate or item inside WindowsApps or another package's data folder. (c) FAIL: still registered after
    # the removal or the native run failed (the D5 gate). (d) FAIL: a running app was not refused. (e) FAIL: the data is not in the backup after the removal, the
    # restore before the reinstall touched it or did not wait (PKG_DATA_WAITS), or the swap and the stored-package reinstall did not bring the note back.
    # (f) FAIL: the control twin changed. (g) metric: the package reported Servicing while it was removed (decides shortcut 12). (h) FAIL: the crash after the
    # keep was not rolled back by reconcile.
    if ($sc.msix) {
        $fam = $tok['PKGFAMILY']; $twinFam = $tok['TWINFAMILY']
        $lpk = ($tok['LOCALAPPDATA'] + '\Packages\').ToLower()
        $dataId = ('path:' + $lpk + $fam).ToLower()
        $readOpt = { param($n) $pp = & $f $n; if (Test-Path -LiteralPath $pp) { try { Read-Json $pp } catch { $null } } else { $null } }
        $reg = { param($j, [string]$nm) [bool](@(@($j.packages) | Where-Object { $_.name -eq $nm }).Count) }
        $pk = @{}
        foreach ($n in 's1', 'running', 'rollback', 's2', 'reinstalled', 'removed3', 'staged', 'reinstalled3') { $pk[$n] = & $readOpt "pkg-$n.json" }
        # (a)
        if (-not $pk['s1']) { Add-Reason 'ERROR' 'pkg-s1.json is missing' }
        elseif (-not (& $reg $pk['s1'] $sc.msix.app)) { Add-Reason 'ERROR' 'the lab package is not registered at s1: sideloading did not work in the guest' }
        # (b)
        foreach ($x in @($cands) + @($items)) {
            $id = [string]$x.nid
            $inData = ($id -ceq $dataId) -or $id.StartsWith("$dataId\", 'Ordinal')
            if ($id -like '*\windowsapps\*' -or $id.EndsWith('\windowsapps', 'Ordinal')) { Add-Reason 'FAIL' "a candidate or item lies inside WindowsApps: $id" }
            elseif ($id.StartsWith($lpk, 'Ordinal') -and -not $inData) { Add-Reason 'FAIL' "a candidate or item lies in another package's data folder: $id" }
        }
        # (c)
        $nrun = $nat.native
        if ($pk['s2'] -and (& $reg $pk['s2'] $sc.msix.app)) { Add-Reason 'FAIL' 'the package is still registered after the removal (D5 gate: the removal did not work with the data folder moved away)' }
        if ($nrun.exitCode -ne 0 -or $nrun.launchError) { Add-Reason 'FAIL' "the package removal failed: exit $($nrun.exitCode) $($nrun.launchError)" }
        if (-not $nrun.package.keptData) { Add-Reason 'FAIL' 'the removal did not keep the data' }
        # (d)
        $rc = $dn.exitCodes.'running.json'
        $rerr = if (Test-Path -LiteralPath (& $f 'running.json.err')) { Get-Content -LiteralPath (& $f 'running.json.err') -Raw } else { '' }
        if ($null -eq $rc -or $rc -eq 0 -or $rerr -notmatch 'PKG_RUNNING') { Add-Reason 'FAIL' "a running package was not refused with PKG_RUNNING (exit $rc): $rerr" }
        if ($pk['running'] -and -not (& $reg $pk['running'] $sc.msix.app)) { Add-Reason 'FAIL' 'the package was removed although it was running' }
        # (e)
        $keptItem = @($nat.items | Where-Object { (Norm-Id ([string]$_.candidateId)) -ceq $dataId })
        if ($keptItem.Count -ne 1 -or $keptItem[0].status -ne 'removed' -or -not $keptItem[0].quarantine) { Add-Reason 'FAIL' 'the data folder is not a removed item with a backup after the removal' }
        $all4 = & $readOpt 'op-restore-all.json'
        $all4Item = @($all4.items | Where-Object { (Norm-Id ([string]$_.candidateId)) -ceq $dataId })
        if (-not $all4 -or $all4Item.Count -ne 1) { Add-Reason 'FAIL' 'op-restore-all.json is missing or lost the data item' }
        elseif ($all4Item[0].restore) { Add-Reason 'FAIL' "the restore before the app was installed again touched the data ($($all4Item[0].restore))" }
        $hw = & $readOpt 'h-wait\helper-client.json'
        if (-not $hw -or "$($hw.error)" -notmatch 'PKG_DATA_WAITS') { Add-Reason 'FAIL' "restoring the data of a package that is not installed was not refused with PKG_DATA_WAITS: $($hw.error)" }
        $swap = & $readOpt 'h-swap\helper-client.json'
        if (-not $swap -or $swap.error) { Add-Reason 'FAIL' "the data restore after the reinstall failed: $($swap.error)" }
        $swapOp = & $readOpt 'h-swap\op-restore-data.json'
        $swapItem = @($swapOp.items | Where-Object { (Norm-Id ([string]$_.candidateId)) -ceq $dataId })
        if ($swapItem.Count -ne 1 -or $swapItem[0].restore -ne 'restored' -or $swapItem[0].restoreDetail -ne 'PKG_SWAPPED' -or -not $swapItem[0].displaced) { Add-Reason 'FAIL' "the data restore was not a swap: $($swapItem[0].restore) $($swapItem[0].restoreDetail)" }
        $reuse = & $readOpt 'reuse.json'
        if (-not $reuse -or -not $reuse.noteReadable -or $reuse.note -ne 'lab' -or -not $reuse.freshGone) { Add-Reason 'FAIL' 'after the swap the kept note is not in the data folder (or the fresh file is still there)' }
        $stage = & $readOpt 'stage.json'
        $ss = & $readOpt 'state-staged.json'
        if (-not $ss -or -not $ss.staged) { Add-Reason 'FAIL' 'Windows did not store the package after the stage step (pkg-state says not staged)' }
        if (-not $pk['reinstalled3'] -or -not (& $reg $pk['reinstalled3'] $sc.msix.app)) { Add-Reason 'FAIL' 'the stored package was not registered again by the reinstall' }
        if (-not $stage -or -not $stage.noteReadable -or $stage.note -ne 'lab') { Add-Reason 'FAIL' 'after the reinstall of the stored package the kept note is not back' }
        $hr = & $readOpt 'h-reinstall\helper-client.json'
        if (-not $hr -or $hr.error) { Add-Reason 'FAIL' "the reinstall through the helper failed: $($hr.error)" }
        # (f)
        foreach ($n in 's1', 'running', 'rollback', 's2', 'reinstalled', 'removed3', 'staged', 'reinstalled3') { if ($pk[$n] -and -not (& $reg $pk[$n] $sc.msix.twin)) { Add-Reason 'FAIL' "the control twin package is not registered at $n" } }
        # (g)
        $sampleFile = & $f 'pkg-sample.log'
        $samples = if (Test-Path -LiteralPath $sampleFile) { @([IO.File]::ReadAllLines($sampleFile)) } else { @() }
        $res['servicingDuringRemoval'] = [bool](@($samples | Where-Object { $_ -match 'Servicing' }).Count)
        $res['pkgSamples'] = $samples.Count
        # (h)
        $cr = $dn.exitCodes.'crash.json'
        $st1 = & $readOpt 'state-crash.json'; $st2 = & $readOpt 'state-rollback.json'
        $rb = & $readOpt 'h-reconcile\op-reconcile.json'
        $rbItem = @($rb.items | Where-Object { $_.quarantine })
        if ($cr -ne 99) { Add-Reason 'FAIL' "the crash step did not exit 99 (exit $cr)" }
        if (-not $st1 -or -not $st1.registered) { Add-Reason 'FAIL' 'after the crash the package was not registered (the removal must not have started)' }
        if (-not $st2 -or -not $st2.registered -or -not $st2.dataFolder) { Add-Reason 'FAIL' 'after reconcile the package or its data folder is not back' }
        if ($rbItem.Count -ne 1 -or $rbItem[0].restore -ne 'restored' -or $rbItem[0].restoreDetail -ne 'PKG_DATA_RETURNED') { Add-Reason 'FAIL' "reconcile did not roll the data back: $($rbItem[0].restore) $($rbItem[0].restoreDetail)" }
        $res['msix'] = "kept $($keptItem.Count), swap $($swapItem[0].restoreDetail), servicingDuringRemoval $($res['servicingDuringRemoval']) ($($samples.Count) samples), staged $($ss.staged)"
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

    # Rule 48 (taskFolders scenarios, docs/services.md item 8): the emptied folder of a removed task goes with it, and nothing else does. (a) The probe: DeleteFolder on a folder
    # that holds tasks is refused and leaves them (the guard the product relies on; ERROR when the probe did not run, FAIL when the guard does not hold). (b) The program's second task
    # alone in `\Lab Vendor Solo` (a custom DACL set after the install): at s4 the task and its folder are gone, the item records the folder with its DACL, and at s5 both are back
    # with the same folder hash (rule 11 compares the whole map; this names the objects). (c) The program's first task shares `\Lab Vendor` with a control task of no program of
    # ours: the item records no folder, and the folder and the control task are still there at s4 and unchanged (rule 9).
    if ($sc.taskFolders) {
        $pr49 = if (Test-Path -LiteralPath (& $f 'task-folder-probe.json')) { Read-Json (& $f 'task-folder-probe.json') } else { $null }
        $su49 = if (Test-Path -LiteralPath (& $f 'task-folder-setup.json')) { Read-Json (& $f 'task-folder-setup.json') } else { $null }
        if (-not $pr49) { Add-Reason 'ERROR' 'task-folder-probe.json is missing' }
        elseif ($pr49.error -or -not $pr49.created -or [int]$pr49.tasksBefore -ne 2) { Add-Reason 'ERROR' "the task folder probe did not run: created $($pr49.created), tasks $($pr49.tasksBefore), error '$($pr49.error)'" }
        else {
            if (-not $pr49.deleteError -or $pr49.deleteError -ceq 'none' -or -not $pr49.folderStill -or [int]$pr49.tasksAfter -ne 2) { Add-Reason 'FAIL' "DeleteFolder on a folder with tasks is not refused (error '$($pr49.deleteError)', folder still there $($pr49.folderStill), tasks after $($pr49.tasksAfter)): the guard of the product's folder removal does not hold" }
            if (-not $pr49.cleaned) { Add-Reason 'RISK' 'the probe folder could not be removed after the probe: later snapshots may show it' }
        }
        if (-not $su49) { Add-Reason 'ERROR' 'task-folder-setup.json is missing' }
        elseif (-not $su49.changed) { Add-Reason 'RISK' 'the custom DACL of the solo task folder was not applied: the DACL check below proves less' }
        $solo = 'task:\lab vendor solo'; $soloTask = 'task:\lab vendor solo\lab service tool solo update'
        $shared = 'task:\lab vendor'; $ctlTask = 'task:\lab vendor\lab control task'; $mainTask = 'task:\lab vendor\lab service tool update'
        foreach ($id in $solo, $soloTask, $shared, $ctlTask) { if (-not $s3.ContainsKey($id)) { Add-Reason 'ERROR' "$id is not there at s3: the fixture did not make it" } }
        if (($reasons | Where-Object { $_.level -eq 'ERROR' }).Count -eq 0) {
            foreach ($id in $solo, $soloTask) {
                if ($s4.ContainsKey($id)) { Add-Reason 'FAIL' "$id is still there after the apply: the emptied task folder was not removed" }
                if (-not $s5.ContainsKey($id)) { Add-Reason 'FAIL' "$id is not back after the restore" }
                elseif ($s3[$id] -cne $s5[$id]) { Add-Reason 'FAIL' "$id differs after the restore (the folder's DACL or the task definition): $($s3[$id]) vs $($s5[$id])" }
            }
            foreach ($id in $shared, $ctlTask) { if (-not $s4.ContainsKey($id)) { Add-Reason 'FAIL' "$id was removed by the apply: a folder with another task, or that task, must stay" } }
            if ($s4.ContainsKey($mainTask)) { Add-Reason 'FAIL' "$mainTask is still there after the apply" }
            $it49 = @($items | Where-Object { $_.nid -ceq $soloTask })
            $im49 = @($items | Where-Object { $_.nid -ceq $mainTask })
            if (-not $it49.Count -or $it49[0].status -ne 'removed') { Add-Reason 'FAIL' 'the solo task is not a removed item' }
            elseif (-not $it49[0].taskFolder -or [string]$it49[0].taskFolder.path -ne '\Lab Vendor Solo') { Add-Reason 'FAIL' "the solo task's item does not record its folder: $($it49[0].taskFolder | ConvertTo-Json -Compress)" }
            elseif ($su49 -and [string]$it49[0].taskFolder.sddl -cne [string]$su49.after) { Add-Reason 'RISK' "the recorded DACL differs from the one the guest set: '$($it49[0].taskFolder.sddl)' vs '$($su49.after)'" }
            if ($im49.Count -and $im49[0].taskFolder) { Add-Reason 'FAIL' 'the first task shares its folder with a control task, yet its item records a removed folder' }
            $res['taskFolders'] = "solo folder gone at s4 $(-not $s4.ContainsKey($solo)), back at s5 $($s5.ContainsKey($solo)), shared folder kept $($s4.ContainsKey($shared)), probe refused '$($pr49.deleteCode)'"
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
    foreach ($m in 'traceCreated', 'traceEvidence', 'reverted', 'msiEvidence', 'msiTables', 'msiRun', 'systemRemoved', 'closed','sigOffline','sigContainer','probeIntegrity', 'probeManifestOwner', 'helperClient', 'otherUsers', 'purge', 'msix', 'restoreItems', 'restorePoint', 'launcher', 'startup', 'quiet', 'browser', 'menuProbe', 'volumeQuarantine', 'wincompProbe', 'wincompList', 'ownMenu', 'portable', 'releasePackages', 'managers', 'inno', 'lookalike', 'mentions', 'rescanTrees') { if ($r.Contains($m)) { $md.Add("- ${m}: $($r[$m])") } }
    if ($r.Contains('releasePackages')) {
        $md.Add('')
        $md.Add('[Versions, binary hashes and visible window checks](../release-packages/release-packages.json) | [Staged package hashes](../build.txt)')
    }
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
