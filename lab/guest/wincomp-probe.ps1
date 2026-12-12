# Windows components probe (scenario key wincompProbe, docs/windows-components.md S0), dot-sourced by run.ps1 right after the guard checks. Keep this file ASCII-only.
# No product code: plain PowerShell and the DISM module read and change features and packages of this disposable guest and dump what they see (wc-*.json, wc-*.txt in C:\out):
# per-call times, the names and states the product's DISM API read must later match (S3), where DismHost.exe runs from, and the destructive probes (a feature on and off, an undo
# before a restart, the SSU/.NET rollup/LCU removal) followed by an in-guest restart. Phase 2 (after the restart) reads the same state again. Nothing here touches the host.

function Save-Json($Obj, [string]$Name) { ConvertTo-Json -InputObject $Obj -Depth 8 | Set-Content "$out\$Name" -Encoding UTF8 }
# One timed call: the value (or $null), the error text with its HRESULT, the milliseconds.
function Measure-Call([scriptblock]$Code) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $val = $null; $err = $null
    try { $val = & $Code } catch { $err = ('0x{0:X8} {1}' -f $_.Exception.HResult, $_.Exception.Message) }
    $sw.Stop()
    [pscustomobject]@{ ms = [int]$sw.ElapsedMilliseconds; value = $val; error = $err }
}
# The last 24 KB of a log as lines (a big log is never read whole: the guest has little memory).
function Get-LogTail([string]$Path) {
    try {
        $fs = [IO.File]::Open($Path, 'Open', 'Read', 'ReadWrite,Delete')
        try {
            $n = [Math]::Min(24576, $fs.Length); $null = $fs.Seek(-$n, 'End'); $buf = New-Object byte[] $n; $null = $fs.Read($buf, 0, $n)
            return @([Text.Encoding]::UTF8.GetString($buf) -split "`r?`n" | Select-Object -Last 60)
        } finally { $fs.Close() }
    } catch { return @("unreadable: $($_.Exception.Message)") }
}
function Get-BootTime { (Get-CimInstance Win32_OperatingSystem).LastBootUpTime.ToString('o') }
$script:WcErrors = @()
# The lists never throw: an error is kept in WcErrors (the guest's CBS store may refuse a listing) and the probe goes on.
function Get-FeatureRows {
    try { @(Get-WindowsOptionalFeature -Online | ForEach-Object { [ordered]@{ name = $_.FeatureName; state = [string]$_.State } }) }
    catch { $script:WcErrors += ('features: 0x{0:X8} {1}' -f $_.Exception.HResult, $_.Exception.Message); @() }
}
function Get-PackageRows {
    try { @(Get-WindowsPackage -Online | ForEach-Object { [ordered]@{ name = $_.PackageName; state = [string]$_.PackageState; release = [string]$_.ReleaseType; installTime = [string]$_.InstallTime } }) }
    catch { $script:WcErrors += ('packages: 0x{0:X8} {1}' -f $_.Exception.HResult, $_.Exception.Message); @() }
}
function Get-OneFeature([string]$Name) { $r = Measure-Call { Get-WindowsOptionalFeature -Online -FeatureName $Name }; if ($r.value) { [string]$r.value.State } elseif ($r.error) { "error: $($r.error)" } else { 'absent' } }
function Get-OnePackage([string]$Name) { $r = Measure-Call { Get-WindowsPackage -Online -PackageName $Name }; if ($r.value) { [string]$r.value.PackageState } elseif ($r.error) { "error: $($r.error)" } else { 'absent' } }
function Get-MumFacts([string]$Name) {
    $p = "$env:SystemRoot\servicing\Packages\$Name.mum"
    if (-not (Test-Path -LiteralPath $p)) { return [ordered]@{ name = $Name; mum = $false } }
    $t = Get-Content -LiteralPath $p -Raw -Encoding UTF8
    [ordered]@{ name = $Name; mum = $true; selfUpdate = ($t -match 'selfUpdate="true"'); permanence = ([regex]::Match($t, 'permanence="([^"]+)"').Groups[1].Value); bytes = $t.Length }
}
function Invoke-NativeText([string]$Exe, [string[]]$ArgList) {
    $ErrorActionPreference = 'Continue'   # PowerShell 5.1 turns native stderr into errors under Stop
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $text = (& $Exe @ArgList 2>&1 | Out-String)
    [pscustomobject]@{ exit = $LASTEXITCODE; ms = [int]$sw.ElapsedMilliseconds; text = $text }
}
# The result of an enable, disable or remove cmdlet: the restart flag and the log path as the module reports them.
function Show-Change($r) {
    [ordered]@{ ms = $r.ms; error = $r.error; restartNeeded = $(if ($r.value) { $r.value.RestartNeeded } else { $null }); logPath = $(if ($r.value) { [string]$r.value.LogPath } else { $null }) }
}

function Invoke-WincompPhase1 {
    $info = [ordered]@{ phase = 1; os = [Environment]::OSVersion.VersionString; boot = (Get-BootTime) }
    $ubr = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').UBR
    $info.ubr = $ubr; $info.build = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').CurrentBuild
    $info.tempDir = $env:TEMP
    Step "wincomp phase 1: $($info.os) ubr $ubr"

    # 1. The lists through the DISM module, timed twice (the first call pays the module load and DismInitialize).
    $f1 = Measure-Call { Get-FeatureRows }; $f2 = Measure-Call { Get-FeatureRows }
    $features = @($f2.value)
    $info.featureListMs = @($f1.ms, $f2.ms); $info.featureCount = $features.Count
    $info.featureStates = @($features | Group-Object { $_.state } | ForEach-Object { "$($_.Name)=$($_.Count)" })
    Save-Json $features 'wc-features-ps.json'
    $p1 = Measure-Call { Get-PackageRows }; $p2 = Measure-Call { Get-PackageRows }
    $packages = @($p2.value)
    $info.packageListMs = @($p1.ms, $p2.ms); $info.packageCount = $packages.Count
    $info.packageStates = @($packages | Group-Object { $_.state } | ForEach-Object { "$($_.Name)=$($_.Count)" })
    $info.packageReleases = @($packages | Group-Object { $_.release } | ForEach-Object { "$($_.Name)=$($_.Count)" })
    Save-Json $packages 'wc-packages-ps.json'
    $info.featureNameMaxLen = ($features | ForEach-Object { $_.name.Length } | Measure-Object -Maximum).Maximum
    $info.packageNameMaxLen = ($packages | ForEach-Object { $_.name.Length } | Measure-Object -Maximum).Maximum
    $info.featureNamesOutsideCharset = @($features | Where-Object { $_.name -notmatch '^[A-Za-z0-9._-]+$' } | ForEach-Object { $_.name })
    $info.packageNamesOutsideCharset = @($packages | Where-Object { $_.name -notmatch '^[A-Za-z0-9._~-]+$' } | ForEach-Object { $_.name })
    Step "lists: $($features.Count) features ($($f1.ms)/$($f2.ms) ms), $($packages.Count) packages ($($p1.ms)/$($p2.ms) ms)"

    # 2. The same lists as dism.exe prints them (an independent reference for the S3 comparison).
    $d1 = Invoke-NativeText "$env:SystemRoot\System32\dism.exe" @('/Online', '/Get-Features', '/Format:Table', '/English')
    $d2 = Invoke-NativeText "$env:SystemRoot\System32\dism.exe" @('/Online', '/Get-Packages', '/Format:Table', '/English')
    Set-Content "$out\wc-dism-features.txt" $d1.text -Encoding UTF8; Set-Content "$out\wc-dism-packages.txt" $d2.text -Encoding UTF8
    $info.dismExe = [ordered]@{ featuresMs = $d1.ms; featuresExit = $d1.exit; packagesMs = $d2.ms; packagesExit = $d2.exit }

    # 3. Details per call (the product reads them lazily for the selected row): ten features, the interesting packages.
    $featDetails = @()
    foreach ($n in @($features | Select-Object -First 10 | ForEach-Object { $_.name }) + 'TelnetClient', 'Printing-Foundation-Features', 'SMB1Protocol', 'Microsoft-Hyper-V-All', 'NetFx4-AdvSrvs') {
        $r = Measure-Call { Get-WindowsOptionalFeature -Online -FeatureName $n }
        if ($r.value) {
            $v = $r.value
            $featDetails += [ordered]@{ name = $n; ms = $r.ms; state = [string]$v.State; display = [string]$v.DisplayName; description = [string]$v.Description
                restartRequired = [string]$v.RestartRequired; custom = @($v.CustomProperties | ForEach-Object { "$($_.Name)=$($_.Value)" }) }
        } else { $featDetails += [ordered]@{ name = $n; ms = $r.ms; error = $r.error } }
    }
    Save-Json $featDetails 'wc-feature-details.json'
    $pkgDetails = @()
    $named = @($packages | Where-Object { $_.name -like 'Package_for_RollupFix*' -or $_.name -like 'Package_for_ServicingStack*' -or $_.name -like 'Package_for_DotNet*' -or $_.name -like 'Package_for_KB*' } | ForEach-Object { $_.name })
    foreach ($n in @($packages | Select-Object -First 10 | ForEach-Object { $_.name }) + $named) {
        $r = Measure-Call { Get-WindowsPackage -Online -PackageName $n }
        if ($r.value) {
            $v = $r.value
            $pkgDetails += [ordered]@{ name = $n; ms = $r.ms; state = [string]$v.PackageState; release = [string]$v.ReleaseType; display = [string]$v.DisplayName; description = [string]$v.Description
                restartRequired = [string]$v.RestartRequired; support = [string]$v.SupportInformation; installClient = [string]$v.InstallClient; installPackageName = [string]$v.InstallPackageName
                installTime = [string]$v.InstallTime; mum = (Get-MumFacts $n) }
        } else { $pkgDetails += [ordered]@{ name = $n; ms = $r.ms; error = $r.error } }
    }
    Save-Json $pkgDetails 'wc-package-details.json'
    Step "details: $($featDetails.Count) features, $($pkgDetails.Count) packages"

    # 4. The documented unelevated sources, as the product will read them.
    $w = Measure-Call { @(Get-CimInstance Win32_OptionalFeature | ForEach-Object { [ordered]@{ name = $_.Name; install = $_.InstallState; caption = $_.Caption } }) }
    $q = Measure-Call { @(Get-CimInstance Win32_QuickFixEngineering | ForEach-Object { [ordered]@{ id = $_.HotFixID; description = $_.Description; installed = [string]$_.InstalledOn } }) }
    $u = Measure-Call {
        $s = (New-Object -ComObject Microsoft.Update.Session).CreateUpdateSearcher()
        $n = $s.GetTotalHistoryCount()
        @($s.QueryHistory(0, [Math]::Min($n, 300)) | ForEach-Object { [ordered]@{ title = [string]$_.Title; result = [int]$_.ResultCode; date = [string]$_.Date } })
    }
    $info.wmiFeatures = [ordered]@{ ms = $w.ms; count = @($w.value).Count; error = $w.error }
    $info.qfe = [ordered]@{ ms = $q.ms; count = @($q.value).Count; error = $q.error }
    $info.wuaHistory = [ordered]@{ ms = $u.ms; count = @($u.value).Count; error = $u.error }
    Save-Json @{ wmiFeatures = $w.value; qfe = $q.value; wuaHistory = $u.value } 'wc-unelevated.json'

    # 5. Where DismHost.exe runs from: a child PowerShell lists the features while this process polls for DismHost.exe.
    $tmpBefore = @(Get-ChildItem $env:TEMP -Force -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
    $wtBefore = @(Get-ChildItem "$env:SystemRoot\Temp" -Force -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
    $kid = Start-Process "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -ArgumentList @('-NoProfile', '-Command', 'Get-WindowsOptionalFeature -Online | Out-Null; Get-WindowsPackage -Online | Out-Null') -PassThru -WindowStyle Hidden
    $null = $kid.Handle
    $seen = @{}
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while (-not $kid.HasExited -and $sw.Elapsed.TotalSeconds -lt 120) {
        foreach ($p in @(Get-Process -Name DismHost -ErrorAction SilentlyContinue)) {
            if (-not $seen.ContainsKey($p.Id)) {
                $cim = Get-CimInstance Win32_Process -Filter "ProcessId=$($p.Id)" -ErrorAction SilentlyContinue
                $seen[$p.Id] = [ordered]@{ pid = $p.Id; path = [string]$cim.ExecutablePath; commandLine = [string]$cim.CommandLine; parent = [int]$cim.ParentProcessId }
            }
        }
        Start-Sleep -Milliseconds 40
    }
    $info.dismHost = @($seen.Values)
    $info.tempNew = @(Get-ChildItem $env:TEMP -Force -ErrorAction SilentlyContinue | Where-Object { $tmpBefore -notcontains $_.Name } | ForEach-Object { $_.Name })
    $info.windowsTempNew = @(Get-ChildItem "$env:SystemRoot\Temp" -Force -ErrorAction SilentlyContinue | Where-Object { $wtBefore -notcontains $_.Name } | ForEach-Object { $_.Name })
    Step "DismHost seen: $(@($seen.Values | ForEach-Object { $_.path }) -join '; ')"

    # 6. Destructive probes (this guest only). A feature on and off, an undo before a restart, a children-follow disable.
    $dest = [ordered]@{}
    $dest.telnetBefore = Get-OneFeature 'TelnetClient'
    $r = Measure-Call { Enable-WindowsOptionalFeature -Online -FeatureName TelnetClient -NoRestart }
    $dest.telnetEnable = Show-Change $r; $dest.telnetAfterEnable = Get-OneFeature 'TelnetClient'
    $r = Measure-Call { Disable-WindowsOptionalFeature -Online -FeatureName TelnetClient -NoRestart }
    $dest.telnetDisable = Show-Change $r; $dest.telnetAfterDisable = Get-OneFeature 'TelnetClient'
    $dest.printBefore = Get-OneFeature 'Printing-Foundation-Features'
    $dest.printChildrenBefore = @($features | Where-Object { $_.name -like 'Printing-Foundation-*' } | ForEach-Object { "$($_.name)=$($_.state)" })
    $r = Measure-Call { Disable-WindowsOptionalFeature -Online -FeatureName Printing-Foundation-Features -NoRestart }
    $dest.printDisable = Show-Change $r; $dest.printAfterDisable = Get-OneFeature 'Printing-Foundation-Features'
    $dest.printChildrenAfterDisable = @(Get-FeatureRows | Where-Object { $_.name -like 'Printing-Foundation-*' } | ForEach-Object { "$($_.name)=$($_.state)" })
    $r = Measure-Call { Enable-WindowsOptionalFeature -Online -FeatureName Printing-Foundation-Features -NoRestart }
    $dest.printUndo = Show-Change $r; $dest.printAfterUndo = Get-OneFeature 'Printing-Foundation-Features'
    $dest.printChildrenAfterUndo = @(Get-FeatureRows | Where-Object { $_.name -like 'Printing-Foundation-*' } | ForEach-Object { "$($_.name)=$($_.state)" })
    # An undo of an enable done in the same session of the restart (TelnetClient enabled, then disabled again before any restart).
    $r = Measure-Call { Enable-WindowsOptionalFeature -Online -FeatureName TelnetClient -NoRestart }
    $dest.telnet2Enable = Show-Change $r; $dest.telnet2StateAfterEnable = Get-OneFeature 'TelnetClient'
    $r = Measure-Call { Disable-WindowsOptionalFeature -Online -FeatureName TelnetClient -NoRestart }
    $dest.telnet2Disable = Show-Change $r; $dest.telnet2StateAfterDisable = Get-OneFeature 'TelnetClient'
    # A feature whose payload is not in the guest (the source-missing code): enabling one that is Disabled with no files may fail without a network.
    $dest.smb1Before = Get-OneFeature 'SMB1Protocol'
    $r = Measure-Call { Enable-WindowsOptionalFeature -Online -FeatureName SMB1Protocol -NoRestart }
    $dest.smb1Enable = Show-Change $r; $dest.smb1AfterEnable = Get-OneFeature 'SMB1Protocol'
    $r = Measure-Call { Disable-WindowsOptionalFeature -Online -FeatureName SMB1Protocol -NoRestart }
    $dest.smb1Disable = Show-Change $r; $dest.smb1AfterDisable = Get-OneFeature 'SMB1Protocol'
    Save-Json $dest 'wc-destructive-features.json'
    Step "feature probes done"

    # 7. Packages: the SSU removal (expected refused), the .NET rollup, the LCU. All -NoRestart; the restart follows.
    $pk = [ordered]@{}
    $cur = Get-PackageRows
    foreach ($kind in @(@('ssu', 'Package_for_ServicingStack*'), @('dotnet', 'Package_for_DotNetRollup*'), @('lcu', 'Package_for_RollupFix*'))) {
        $cands = @($cur | Where-Object { $_.name -like $kind[1] -and $_.state -eq 'Installed' })
        $pk[$kind[0]] = [ordered]@{ candidates = @($cands | ForEach-Object { $_.name }) }
        if ($cands.Count -eq 0) { continue }
        $t = $cands[-1].name
        $pk[$kind[0]].target = $t; $pk[$kind[0]].mum = Get-MumFacts $t; $pk[$kind[0]].before = Get-OnePackage $t
        $r = Measure-Call { Remove-WindowsPackage -Online -PackageName $t -NoRestart }
        $pk[$kind[0]].remove = Show-Change $r
        $pk[$kind[0]].afterRemove = Get-OnePackage $t
        Step "remove $($kind[0]) $t -> $($pk[$kind[0]].remove.error) restart=$($pk[$kind[0]].remove.restartNeeded) state=$($pk[$kind[0]].afterRemove)"
    }
    Save-Json $pk 'wc-destructive-packages.json'
    # the lists as they stand right before the restart (pending states)
    Save-Json (Get-FeatureRows) 'wc-features-before-reboot.json'
    Save-Json (Get-PackageRows) 'wc-packages-before-reboot.json'
    $info.pendingKeys = [ordered]@{
        rebootPending = (Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending')
        packagesPending = (Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\PackagesPending')
        wuRebootRequired = (Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired') }
    $info.tiWorker = @(Get-Process -Name TiWorker -ErrorAction SilentlyContinue).Count
    # Can a second change go in while one is pending (CBS busy / pending code)?
    $r = Measure-Call { Enable-WindowsOptionalFeature -Online -FeatureName TelnetClient -NoRestart }
    $info.changeWhilePending = Show-Change $r
    $info.errors = $script:WcErrors
    $info.cbsLogTail = Get-LogTail "$env:SystemRoot\Logs\CBS\CBS.log"
    $info.dismLogTail = Get-LogTail "$env:SystemRoot\Logs\DISM\dism.log"
    Save-Json $info 'wc-phase1.json'
    Set-Content "$out\reboot-requested.txt" (Get-Date -Format o)
    Step "phase 1 done, restarting the guest"
    $script:Rebooting = $true
    shutdown.exe /r /t 5
}

function Invoke-WincompPhase2 {
    Set-Content "$out\phase2-started.txt" (Get-Date -Format o)
    $p1 = Get-Content "$out\wc-phase1.json" -Raw | ConvertFrom-Json
    $info = [ordered]@{ phase = 2; bootBefore = $p1.boot; boot = (Get-BootTime); ubr = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').UBR
        labbinSurvived = (Test-Path "$bin\uni-lab.exe"); probeDirsSurvived = (Test-Path 'C:\Windows\Temp') }
    $info.rebooted = ($info.boot -ne $info.bootBefore)
    $feat = Get-FeatureRows; $pkg = Get-PackageRows
    Save-Json $feat 'wc-features-after-reboot.json'; Save-Json $pkg 'wc-packages-after-reboot.json'
    $info.featureStates = @($feat | Group-Object { $_.state } | ForEach-Object { "$($_.Name)=$($_.Count)" })
    $info.packageStates = @($pkg | Group-Object { $_.state } | ForEach-Object { "$($_.Name)=$($_.Count)" })
    $dp = Get-Content "$out\wc-destructive-packages.json" -Raw | ConvertFrom-Json
    $after = [ordered]@{}
    foreach ($k in 'ssu', 'dotnet', 'lcu') {
        $e = $dp.$k
        if ($e -and $e.target) { $row = @($pkg | Where-Object { $_.name -eq $e.target })[0]; $after[$k] = [ordered]@{ target = $e.target; presentAfterReboot = [bool]$row; stateAfterReboot = $(if ($row) { $row.state } else { 'gone' }) } }
    }
    $info.packagesAfter = $after
    $info.telnetAfterReboot = Get-OneFeature 'TelnetClient'
    $info.smb1AfterReboot = Get-OneFeature 'SMB1Protocol'
    $info.printAfterReboot = Get-OneFeature 'Printing-Foundation-Features'
    $info.tiWorker = @(Get-Process -Name TiWorker -ErrorAction SilentlyContinue).Count
    Save-Json $info 'wc-phase2.json'
    Step "phase 2 done: rebooted=$($info.rebooted) packages after: $(($after | ConvertTo-Json -Compress))"
}

function Invoke-WincompProbe {
    if (Test-Path "$out\reboot-requested.txt") { Invoke-WincompPhase2 } else { Invoke-WincompPhase1 }
}
