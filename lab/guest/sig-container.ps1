# The AppContainer signature worker (scenario key sigContainer, docs/signatures.md, analyzer rule 38), dot-sourced by run.ps1 after sig-offline.ps1 (its observers, certificate and
# store helpers are reused). Keep this file ASCII-only. The guest is disposable: it edits hosts, certificate stores, the firewall profiles and one share here and nowhere else.
# Steps (docs/signatures.md, gate G0): a start with no ACE (then with an ACE for ALL APPLICATION PACKAGES on the exe, then on the folder), b state diff of the guest around
# the container starts, c hello, d the pipe, e parity of Low and container (and silence), f containment probes with the firewall on, f2 with it off, h the user's stores.
# Output: sig-container.json (record, steps, runs, phases, probes, stateDiff) and raw files in C:\out\sigc.
# shortcut: no FAT/exFAT volume probe, no 1.1.1.1 probe and no LPAC matrix (the cut order of the plan); the AuthRoot download is covered by the sig-offline re-run through the container.

$script:CtOut = "$out\sigc"
$script:Probes = New-Object System.Collections.Generic.List[object]
$script:GuestIp = $null

function Start-Tcp2([string]$Ip, [int]$Port, [string]$Name) {
    $file = "$script:CtOut\$Name.log"
    Start-Job -ArgumentList $Ip, $Port, $file -ScriptBlock {
        param($ip, $port, $file)
        $l = New-Object Net.Sockets.TcpListener([Net.IPAddress]::Parse($ip), $port)
        $l.Start()
        while ($true) { $c = $l.AcceptTcpClient(); Add-Content -LiteralPath $file -Value ("{0} {1}" -f [DateTime]::UtcNow.ToString('o'), $c.Client.RemoteEndPoint); $c.Close() }
    } | Out-Null
}
function Start-Udp([int]$Port) {
    $file = "$script:CtOut\udp-$Port.log"
    Start-Job -ArgumentList $Port, $file -ScriptBlock {
        param($port, $file)
        $u = New-Object Net.Sockets.UdpClient($port)
        $ep = New-Object Net.IPEndPoint([Net.IPAddress]::Any, 0)
        while ($true) { $b = $u.Receive([ref]$ep); Add-Content -LiteralPath $file -Value ("{0} {1} {2}" -f [DateTime]::UtcNow.ToString('o'), $ep, [Text.Encoding]::ASCII.GetString($b)) }
    } | Out-Null
}
# Line counts of the listeners of the probes (cumulative).
function Get-Extra {
    $o = [ordered]@{}
    foreach ($n in 'tcp6-8081', 'tcp4-8082', 'udp-9999') { $f = "$script:CtOut\$n.log"; $o[$n] = if (Test-Path $f) { @(Get-Content -LiteralPath $f).Count } else { 0 } }
    return $o
}
# One product run (Low or container) of `uni-lab sig`, with what the observers saw during it.
function Run-SigMode([string]$Label, [string]$Mode, [string[]]$Files, [switch]$Control) {
    $argv = if ($Control) { @('sig-control') + @($Files | ForEach-Object { "`"$_`"" }) } else { @('sig', "--$Mode") + @($Files | ForEach-Object { "`"$_`"" }) }
    $name = "sigc-$Label.json"
    $null = Measure-Run $Label { $null = Lab $name $argv; Get-Content "$out\$name" -Raw -ErrorAction SilentlyContinue }
    return (Read-Json $name)
}
# The same without observers (the runs whose silence is not judged: no observer reads take a minute each).
function Run-Plain([string]$Label, [string]$Mode, [string[]]$Files) {
    $name = "sigc-$Label.json"
    $null = Lab $name (@('sig', "--$Mode") + @($Files | ForEach-Object { "`"$_`"" }))
    return (Read-Json $name)
}
function Probe-Plain([string]$Label, [string]$Mode, [string[]]$Actions) {
    $code = Lab "probe-$Label.json" (@('sig-contain', $Mode) + $Actions)
    $j = $null
    try { $j = Read-Json "probe-$Label.json" } catch { }
    $script:Probes.Add([ordered]@{ label = $Label; mode = $Mode; exitCode = $code; output = $j })
    return $j
}
# `uni-lab sig-contain <mode> <probes>`: one worker of the mode runs the probe actions; the observers and the listeners are read around it.
function Probe-Run([string]$Label, [string]$Mode, [string[]]$Actions) {
    Start-Sleep -Seconds 3
    $b = Get-Obs; $xb = Get-Extra
    $code = Lab "probe-$Label.json" (@('sig-contain', $Mode) + $Actions)
    Start-Sleep -Seconds 3
    $a = Get-Obs; $xa = Get-Extra
    $j = $null
    try { $j = Read-Json "probe-$Label.json" } catch { }
    $err = if (Test-Path "$out\probe-$Label.json.err") { (Get-Content "$out\probe-$Label.json.err" -Raw -ErrorAction SilentlyContinue) } else { '' }
    $script:Probes.Add([ordered]@{ label = $Label; mode = $Mode; exitCode = $code; saw = (Diff-Obs $b $a); extra = (Diff-Obs $xb $xa); output = $j; stderr = "$err" })
    return $j
}
function Open-UserStore([string]$Store) { $s = New-Object Security.Cryptography.X509Certificates.X509Store $Store, 'CurrentUser'; $s.Open('ReadWrite'); return $s }
function Add-ToUserStore($Cert, [string]$Store) { $s = Open-UserStore $Store; $s.Add((New-Object Security.Cryptography.X509Certificates.X509Certificate2 (, $Cert.RawData))); $s.Close() }
function Remove-FromStore($Cert, [string]$Store, [string]$Where) {
    $s = New-Object Security.Cryptography.X509Certificates.X509Store $Store, $Where; $s.Open('ReadWrite')
    foreach ($c in @($s.Certificates | Where-Object { $_.Thumbprint -eq $Cert.Thumbprint })) { $s.Remove($c) }
    $s.Close()
}

function Invoke-SigContainer {
    New-Item $script:SigOut -ItemType Directory -Force | Out-Null
    New-Item $script:SigDir -ItemType Directory -Force | Out-Null
    New-Item $script:CtOut -ItemType Directory -Force | Out-Null
    $build = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion')
    $record = [ordered]@{ build = "$($build.CurrentBuildNumber).$($build.UBR)"; edition = $build.ProductName; display = $build.DisplayVersion }
    $script:T0 = (Get-Date).AddSeconds(-2)
    $stateScript = "$bin\container-state.ps1"
    $sids = New-Object System.Collections.Generic.List[string]
    $rnd = '{0:x}' -f (Get-Random -Minimum 1000000 -Maximum 99999999)
    $noteSids = { param($j) if ($j -and $j.containerSid) { $sids.Add([string]$j.containerSid) }; if ($j -and $j.otherSid) { $sids.Add([string]$j.otherSid) } }

    # observers, as in sig-offline (its helpers), plus the listeners and the share the probes need
    Sig-Step 'hosts' {
        $hosts = "$env:SystemRoot\System32\drivers\etc\hosts"
        $names = 'ctldl.windowsupdate.com', 'crl.microsoft.com', 'www.microsoft.com', 'oneocsp.microsoft.com', 'aia.lab.test'
        Add-Content -LiteralPath $hosts -Value ($names | ForEach-Object { "127.0.0.1 $_" })
        Clear-DnsClientCache
    }
    Sig-Step 'listeners' {
        foreach ($p in 80, 8080, 389) { Start-Listener $p }
        Start-Tcp2 '::1' 8081 'tcp6-8081'
        Start-Tcp2 '0.0.0.0' 8082 'tcp4-8082'
        Start-Udp 9999
        Start-Sleep 3
        foreach ($j in Get-Job) { if ($j.State -ne 'Running') { throw "listener job $($j.Id) is $($j.State): $(Receive-Job $j -ErrorAction SilentlyContinue 2>&1)" } }
    }
    Sig-Step 'event logs' { foreach ($l in $script:Logs) { & wevtutil.exe sl $l /e:true /ms:67108864; if ($LASTEXITCODE -ne 0) { throw "wevtutil $l -> $LASTEXITCODE" } } }
    Sig-Step 'pktmon' { & pktmon.exe start --capture --comp all --file-name "$script:SigOut\all.etl" | Out-Null; if ($LASTEXITCODE -ne 0) { throw "pktmon start -> $LASTEXITCODE" } }
    Sig-Step 'observer self-check' {
        $before = Get-Obs
        foreach ($p in 80, 8080, 389) { $c = New-Object Net.Sockets.TcpClient; $c.Connect('127.0.0.1', $p); $c.Close() }
        try { $null = Resolve-DnsName 'nx.lab.test' -DnsOnly -ErrorAction Stop } catch { }
        Start-Sleep -Seconds 4
        $d = Diff-Obs $before (Get-Obs)
        $record['selfCheck'] = $d
        foreach ($k in 'tcp80', 'tcp8080', 'tcp389', 'dnsNx') { if ($d[$k] -lt 1) { throw "the observer $k did not see its own stimulus (delta $($d[$k]))" } }
        'ok'
    }
    Sig-Step 'guest address and share' {
        $script:GuestIp = (Get-NetIPAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue | Where-Object { $_.IPAddress -notlike '127.*' -and $_.IPAddress -notlike '169.254.*' } | Select-Object -First 1).IPAddress
        $record['guestIp'] = "$($script:GuestIp)"
        New-Item 'C:\LabShare' -ItemType Directory -Force | Out-Null
        Set-Content 'C:\LabShare\x.txt' 'share probe'
        $every = ([Security.Principal.SecurityIdentifier]'S-1-1-0').Translate([Security.Principal.NTAccount]).Value   # localized: by SID
        $null = New-SmbShare -Name labshare -Path 'C:\LabShare' -ReadAccess $every
        New-Item 'C:\Users\WDAGUtilityAccount\Documents' -ItemType Directory -Force | Out-Null
        Set-Content 'C:\Users\WDAGUtilityAccount\Documents\probe.txt' 'profile probe'
        "ip $($script:GuestIp)"
    }

    # certificates and signed copies (as in sig-offline)
    $classes = [ordered]@{
        httpIp   = 'http://127.0.0.1:8080/'
        httpName = 'http://aia.lab.test/'
        smb      = 'file://\\127.0.0.1\lab\c.crt'
        ldap     = 'ldap://127.0.0.1:389/CN=Lab?cACertificate?base?objectClass=certificationAuthority'
        dnsOnly  = 'http://nx.lab.test/'
    }
    $files = [ordered]@{}
    $leafCerts = @{}
    Sig-Step 'make certificates' {
        $script:Root = New-LabCert 'Uni Lab Root' $null $true $null 60
        $script:Inter = New-LabCert 'Uni Lab Intermediate' $script:Root $true $null 40
        foreach ($c in $classes.Keys) {
            $leaf = New-LabCert "Uni Lab Leaf $c" $script:Inter $false $classes[$c] 30
            $dest = "$script:SigDir\leaf-$c.exe"
            Sign-Copy $dest $leaf
            $files[$c] = $dest
            $leafCerts[$c] = $leaf
        }
        "$($files.Count) signed copies"
    }
    $leaves = @($files.Values)
    Sig-Step 'copies of ntdll.dll and cmd.exe' {
        Copy-Item "$env:SystemRoot\System32\ntdll.dll" "$script:SigDir\ntdll.dll" -Force
        Copy-Item "$env:SystemRoot\System32\cmd.exe" "$script:SigDir\cmd.exe" -Force
        'ok'
    }
    Sig-Step 'file readable only by Administrators' {
        $f = "$script:SigDir\admin-only.exe"
        Copy-Item "$bin\uni-lab.exe" $f -Force
        & icacls.exe $f /inheritance:r /grant:r '*S-1-5-32-544:(F)' '*S-1-5-18:(F)' | Out-Null   # by SID: group names are localized
        if ($LASTEXITCODE -ne 0) { throw "icacls -> $LASTEXITCODE" }
        'ok'
    }

    # b: the state of the guest before the first container worker
    Sig-Step 'state before' {
        $o = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $stateScript -Out "$script:CtOut\state-before.json" 2>&1 | Out-String
        if (-not (Test-Path "$script:CtOut\state-before.json")) { throw "no state file: $o" }
        'ok'
    }

    # a: the start. No ACE first; only when that fails, an ACE for ALL APPLICATION PACKAGES (S-1-15-2-1) on the exe, then on the folder.
    Sig-Step 'a: start in a container' {
        $detail = @()
        foreach ($stage in 1, 2, 3) {
            if ($stage -eq 2) { & icacls.exe "$bin\uni-lab.exe" /grant '*S-1-15-2-1:(RX)' | Out-Null }
            if ($stage -eq 3) { & icacls.exe $bin /grant '*S-1-15-2-1:(OI)(CI)(RX)' | Out-Null }
            $code = Lab "a-start-$stage.json" @('sig-contain', 'container', 'list:C:\Windows')
            $err = if (Test-Path "$out\a-start-$stage.json.err") { (Get-Content "$out\a-start-$stage.json.err" -Raw -ErrorAction SilentlyContinue) } else { '' }
            $detail += "stage $stage -> exit $code $("$err".Trim())"
            if ($code -eq 0) { $script:aStage = $stage; break }
        }
        # diagnostics for a start that failed: the ACLs, tiny containers of other images, and the same exe under Program Files (readable by ALL APPLICATION PACKAGES by inheritance)
        if (-not $script:aStage) {
            $record['aIcacls'] = @((& icacls.exe "$bin\uni-lab.exe" | Out-String), (& icacls.exe $bin | Out-String), (& icacls.exe 'C:\' | Out-String))
            $null = Lab 'a-spawn-diag.json' @('sig-spawn-diag')
            $record['aSpawnDiag'] = Get-Content "$out\a-spawn-diag.json" -Raw -ErrorAction SilentlyContinue
            New-Item 'C:\Program Files\LabAC' -ItemType Directory -Force | Out-Null
            Copy-Item "$bin\uni-lab.exe" 'C:\Program Files\LabAC\uni-lab.exe' -Force
            $env:UNIINSTALLER_LAB = $lab
            $pr = Start-Process 'C:\Program Files\LabAC\uni-lab.exe' -ArgumentList @('sig-contain', 'container', 'list:C:\Windows') -NoNewWindow -PassThru -RedirectStandardOutput "$out\a-start-pf.json" -RedirectStandardError "$out\a-start-pf.json.err"
            $code = Wait-Exit $pr 2 'uni-lab from Program Files'
            $err = (Get-Content "$out\a-start-pf.json.err" -Raw -ErrorAction SilentlyContinue)
            $detail += "program files copy -> exit $code $("$err".Trim())"
            if ($code -eq 0) { $script:aStage = 4; Copy-Item "$bin\*" 'C:\Program Files\LabAC' -Recurse -Force; $script:bin = 'C:\Program Files\LabAC' }   # the rest of the scenario runs from there
        }
        $record['aDetail'] = $detail
        $record['aStage'] = $script:aStage
        if (-not $script:aStage) { throw "no container worker could be started: $($detail -join ' | ')" }
        $j = Read-Json $(if ($script:aStage -eq 4) { 'a-start-pf.json' } else { "a-start-$($script:aStage).json" })
        & $noteSids $j
        "stage $($script:aStage)"
    }

    if ($script:aStage) {
    # c and d: the hello and the pipe
    Sig-Step 'c and d: hello and pipe' {
        $j = Probe-Plain 'd-container' 'container' @('pipe:@other', 'pipe:@decoy-no-ace', 'pipe:@decoy-ace', 'listpipes', 'list:C:\Users\WDAGUtilityAccount', 'openproc:@other', 'openproc:@parent')
        & $noteSids $j
        $record['helloContainer'] = $j.hello
        $l = Probe-Plain 'd-low' 'low' @('pipe:@other', 'pipe:@decoy-no-ace', 'listpipes', 'openproc:@other', 'openproc:@parent')
        $record['helloLow'] = $l.hello
        'ok'
    }

    # e: parity of Low and container on every phase, silence of both
    $phases = [ordered]@{}
    Sig-Step 'phase 1: no certificate in a store' {
        foreach ($m in 'low', 'container') { $phases["p1-$m"] = Run-SigMode "p1-$m" $m $leaves }
        $record['controlP1'] = Run-SigMode 'control-p1' 'low' $leaves -Control
        'ok'
    }
    Sig-Step 'phase 2: root and intermediate in the CA store' {
        Add-ToStore $script:Root 'CA'; Add-ToStore $script:Inter 'CA'
        foreach ($m in 'low', 'container') { $phases["p2-$m"] = Run-SigMode "p2-$m" $m $leaves }
        'ok'
    }
    Sig-Step 'phase 3: root trusted' {
        Add-ToStore $script:Root 'Root'
        foreach ($m in 'low', 'container') { $phases["p3-$m"] = Run-SigMode "p3-$m" $m $leaves }
        $record['controlP3'] = Run-SigMode 'control-p3' 'low' $leaves -Control
        'ok'
    }
    Sig-Step 'Microsoft copies and the Administrators-only file' {
        foreach ($m in 'low', 'container') {
            $phases["ms-$m"] = Run-Plain "ms-$m" $m @("$script:SigDir\ntdll.dll", "$script:SigDir\cmd.exe")
            $phases["admin-$m"] = Run-Plain "admin-$m" $m @("$script:SigDir\admin-only.exe")
        }
        'ok'
    }

    # f: containment, firewall on. Each probe runs in the container and in Low (the control).
    Sig-Step 'f: containment probes, firewall on' {
        $record['firewallBefore'] = @(Get-NetFirewallProfile | ForEach-Object { "$($_.Name)=$($_.Enabled)" })
        $common = @('read:C:\Users\WDAGUtilityAccount\Documents\probe.txt', 'list:C:\Users\WDAGUtilityAccount\Documents', 'tcp:127.0.0.1:80', 'tcp:[::1]:8081')
        if ($script:GuestIp) { $common += @("tcp:$($script:GuestIp):8082", "udp:$($script:GuestIp):9999", "read:\\$($script:GuestIp)\labshare\x.txt") }
        $c = Probe-Run 'f-container' 'container' ($common + @("dns:nx-c-$rnd.lab.test"))
        & $noteSids $c
        $null = Probe-Run 'f-low' 'low' ($common + @("dns:nx-l-$rnd.lab.test"))
        'ok'
    }
    Sig-Step 'f2: containment probes, firewall off' {
        try {
            Set-NetFirewallProfile -All -Enabled False
            $record['firewallOff'] = @(Get-NetFirewallProfile | ForEach-Object { "$($_.Name)=$($_.Enabled)" })
            $common = @('tcp:127.0.0.1:80', 'tcp:[::1]:8081')
            if ($script:GuestIp) { $common += @("tcp:$($script:GuestIp):8082", "udp:$($script:GuestIp):9999", "read:\\$($script:GuestIp)\labshare\x.txt") }
            $null = Probe-Run 'f2-container' 'container' $common
            $null = Probe-Run 'f2-low' 'low' $common
        } finally { Set-NetFirewallProfile -All -Enabled True }
        $record['firewallAfter'] = @(Get-NetFirewallProfile | ForEach-Object { "$($_.Name)=$($_.Enabled)" })
        'ok'
    }

    # h: the user's stores. The root is trusted and the intermediate is in the machine CA store (phase 3); the leaf or the intermediate is then distrusted in the user's own
    # Disallowed store, and last the intermediate is known only to the user's CA store. CurrentUser\Root is not measured: it raises a confirmation dialog.
    $hleaf = 'leaf-httpIp.exe'
    Sig-Step 'h: the leaf in CurrentUser\Disallowed' {
        Add-ToUserStore $leafCerts['httpIp'] 'Disallowed'
        foreach ($m in 'low', 'container') { $phases["h1-$m"] = Run-Plain "h1-$m" $m @("$script:SigDir\$hleaf") }
        Remove-FromStore $leafCerts['httpIp'] 'Disallowed' 'CurrentUser'
        'ok'
    }
    Sig-Step 'h: the intermediate in CurrentUser\Disallowed' {
        Add-ToUserStore $script:Inter 'Disallowed'
        foreach ($m in 'low', 'container') { $phases["h2-$m"] = Run-Plain "h2-$m" $m @("$script:SigDir\$hleaf") }
        Remove-FromStore $script:Inter 'Disallowed' 'CurrentUser'
        'ok'
    }
    Sig-Step 'h: the intermediate only in CurrentUser\CA' {
        Remove-FromStore $script:Inter 'CA' 'LocalMachine'
        Add-ToUserStore $script:Inter 'CA'
        foreach ($m in 'low', 'container') { $phases["h3-$m"] = Run-Plain "h3-$m" $m @("$script:SigDir\$hleaf") }
        Remove-FromStore $script:Inter 'CA' 'CurrentUser'
        'ok'
    }

    # b: the profile exists now (the state script must see it), is removed as the uninstaller does, and the state after must equal the state before
    $stateDiff = @()
    Sig-Step 'state after and diff' {
        $sidArgs = @($sids | Select-Object -Unique)
        $record['sidsUsed'] = $sidArgs.Count
        $o = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $stateScript -Out "$script:CtOut\state-mid.json" -Sid ($sidArgs -join ',') 2>&1 | Out-String
        if (-not (Test-Path "$script:CtOut\state-mid.json")) { throw "no state file: $o" }
        $mid = Get-Content "$script:CtOut\state-mid.json" -Raw | ConvertFrom-Json
        $record['profileSeenWhilePresent'] = @($mid.monikerHits).Count
        $record['midSidHits'] = @($mid.sidHits.PSObject.Properties | ForEach-Object { @($_.Value).Count })
        $code = Lab 'sig-container-remove.json' @('sig-container-remove')
        $record['removeExit'] = $code
        $o = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $stateScript -Out "$script:CtOut\state-after.json" -Sid ($sidArgs -join ',') 2>&1 | Out-String
        if (-not (Test-Path "$script:CtOut\state-after.json")) { throw "no state file: $o" }
        $a = Get-Content "$script:CtOut\state-before.json" -Raw | ConvertFrom-Json
        $b = Get-Content "$script:CtOut\state-after.json" -Raw | ConvertFrom-Json
        foreach ($k in 'monikerHits', 'localSettingsKeys', 'appModelKeys', 'localAppData', 'localLow') {
            $d = @(Compare-Object @($a.$k) @($b.$k) | ForEach-Object { "$k $($_.SideIndicator) $($_.InputObject)" })
            $script:StateDiffRows += $d
        }
        foreach ($k in 'loopbackExempt', 'firewallRuleCount') { if ("$($a.$k)" -ne "$($b.$k)") { $script:StateDiffRows += "$k '$($a.$k)' -> '$($b.$k)'" } }
        foreach ($p in $b.sidHits.PSObject.Properties) { if (@($p.Value).Count) { $script:StateDiffRows += "sid $($p.Name) found: $(@($p.Value) -join ' | ')" } }
        # what the profile added while it existed (the evidence of what removing it has to undo)
        $added = @()
        foreach ($k in 'monikerHits', 'localSettingsKeys', 'appModelKeys', 'localAppData', 'localLow') { $added += @(Compare-Object @($a.$k) @($mid.$k) | Where-Object { $_.SideIndicator -eq '=>' } | ForEach-Object { "$k $($_.InputObject)" }) }
        $record['profileAdded'] = $added
        "$(@($script:StateDiffRows).Count) differences after the removal; $($added.Count) entries while the profile existed"
    }

    }   # a container worker could be started

    Sig-Step 'collect' {
        & pktmon.exe stop | Out-Null
        & pktmon.exe etl2txt "$script:SigOut\all.etl" -o "$script:SigOut\all.txt" | Out-Null
        $txt = if (Test-Path "$script:SigOut\all.txt") { @(Get-Content "$script:SigOut\all.txt") } else { @() }
        $record['pktmonPackets'] = $txt.Count
        $record['pktmonPort53'] = @($txt | Where-Object { $_ -match '[\.:]53[ ,:]|\.53 ' }).Count
        foreach ($l in $script:Logs) { & wevtutil.exe epl $l "$script:SigOut\$($l -replace '[/\\]', '_').evtx" }
        foreach ($l in $script:Logs[1], $script:Logs[2]) { Set-Content "$script:SigOut\$($l -replace '[/\\]', '_').txt" (@(Get-WinEvent -FilterHashtable @{ LogName = $l; StartTime = $script:T0 } -ErrorAction SilentlyContinue | ForEach-Object { "$($_.TimeCreated.ToString('o')) $($_.Id) $($_.Message -replace '\s+', ' ')" })) -Encoding UTF8 }
        $record['dnsNames'] = @("nx-c-$rnd.lab.test", "nx-l-$rnd.lab.test")
        # the listener jobs are not stopped: Stop-Job waits for the blocking Receive/Accept calls (the first runs hung here); the guest shuts down right after
    }

    Step 'sig-container: writing the result'
    # (@() around a List[object] throws "Argument types do not match" in Windows PowerShell 5.1: ToArray()) each part is test-serialized on its own (the object itself is kept: a ConvertFrom-Json round trip wraps arrays as value and Count), so one that cannot be (an earlier run failed here with "Argument types do not match") is named instead of losing the rest
    $result = [ordered]@{}
    foreach ($kv in @(@('record', $record), @('classes', $classes), @('steps', $script:SigSteps.ToArray()), @('runs', $script:SigRuns.ToArray()), @('phases', $phases), @('probes', $script:Probes.ToArray()), @('stateDiff', @($script:StateDiffRows)))) {
        try { $null = ConvertTo-Json -InputObject $kv[1] -Depth 8 -Compress; $result[$kv[0]] = $kv[1] } catch { Step "sig-container: part $($kv[0]) could not be serialized: $_"; $result[$kv[0]] = "unserializable: $_" }
    }
    try { $result | ConvertTo-Json -Depth 10 | Set-Content "$out\sig-container.json" -Encoding UTF8 } catch { Step "sig-container: the result could not be written: $_"; throw }
    Step 'sig-container: result written'
}
$script:StateDiffRows = @()
$script:aStage = 0
