# Windows Sandbox guest runner (LogonCommand via run.cmd), one scenario per launch. Keep this file ASCII-only.
# It installs software, removes it with uni-lab and shuts the machine down, so the guard below must stay first.
$ErrorActionPreference = 'Stop'
function Test-Guest { [Security.Principal.WindowsIdentity]::GetCurrent().Name -match '\\WDAGUtilityAccount$' }
if (-not (Test-Guest)) { Write-Output 'refused: not a Windows Sandbox guest'; exit 3 }

# Never use two variable names that differ only in case: PowerShell treats them as one ($T holds the tokens).
$out = 'C:\out'; $lab = 'C:\lab'; $bin = 'C:\labbin'
$done = [ordered]@{ ok = $false; error = $null; exitCodes = [ordered]@{} }
# a host reader that holds progress.log open (a `tail -f` on the shared folder) must not kill the run: the line is dropped
function Step([string]$text) { try { Add-Content "$out\progress.log" "$(Get-Date -Format o) $text" -Encoding UTF8 -ErrorAction Stop } catch { } }
function Read-Json([string]$file) { Get-Content "$out\$file" -Raw -Encoding UTF8 | ConvertFrom-Json }
# Start-Process -Wait also waits for descendants (a stuck msiexec client), so wait for the process itself only.
function Wait-Exit($proc, [int]$Minutes, [string]$What) {
    $null = $proc.Handle   # keeps the handle so ExitCode is available in PowerShell 5.1
    if (-not $proc.WaitForExit($Minutes * 60000)) { throw "$What did not finish within $Minutes min" }
    return $proc.ExitCode
}
function Lab([string]$file, [string[]]$argv) {
    # Start-Process joins -ArgumentList without quoting in PowerShell 5.1: an app id with spaces ("HKLM64:Steam App 4242") would split.
    $argv = @($argv | ForEach-Object { if ($_ -match ' ' -and $_ -notmatch '^"') { "`"$_`"" } else { $_ } })
    $proc = Start-Process "$bin\uni-lab.exe" -ArgumentList $argv -NoNewWindow -PassThru `
        -RedirectStandardOutput "$out\$file" -RedirectStandardError "$out\$file.err"
    $code = Wait-Exit $proc 15 "uni-lab $($argv -join ' ')"
    $done.exitCodes[$file] = $code
    Step "uni-lab $($argv -join ' ') -> $code"
    return $code
}
# A fast check can exit before Start-Process -PassThru opens a handle in Windows PowerShell.
# Start the child directly so its original process handle and both output streams stay ours.
function Invoke-LabCheck {
    $info = [Diagnostics.ProcessStartInfo]::new("$bin\uni-lab.exe", 'check')
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $info.RedirectStandardError = $true
    $info.StandardOutputEncoding = $info.StandardErrorEncoding = [Text.Encoding]::UTF8
    $proc = [Diagnostics.Process]::Start($info)
    try {
        $stdout = $proc.StandardOutput.ReadToEndAsync()
        $stderr = $proc.StandardError.ReadToEndAsync()
        $code = Wait-Exit $proc 15 'uni-lab check'
        [IO.File]::WriteAllText("$out\check.json", $stdout.GetAwaiter().GetResult())
        [IO.File]::WriteAllText("$out\check.json.err", $stderr.GetAwaiter().GetResult())
    } finally { $proc.Dispose() }
    $done.exitCodes['check.json'] = $code
    Step "uni-lab check -> $code"
    if ($code -isnot [int] -or $code -ne 0) { throw "uni-lab check refused: $(Get-Content "$out\check.json" -Raw)" }
}
# One scenario action (before_install and after_install share them): file, delete, plant, aumid, delkey or regval.
function Invoke-Action($act) {
    if ($act.file) { $path = X $act.file; New-Item (Split-Path $path) -ItemType Directory -Force | Out-Null; Set-Content -LiteralPath $path 'lab' }
    elseif ($act.delete) { Remove-Item -LiteralPath (X $act.delete) -Force }
    elseif ($act.plant) {
        # RedirectionGuard (docs/redirection-guard.md): the folder moves to where only an administrator made it, and the standard user's junction takes its place.
        $link = X $act.plant.link; $target = X $act.plant.target
        New-Item (Split-Path $target) -ItemType Directory -Force | Out-Null
        Move-Item -LiteralPath $link -Destination $target
        ((& "$bin\uni-lab.exe" plant $link $target) -join "`n") | Set-Content "$out\plant.json" -Encoding UTF8
    }
    elseif ($act.aumid) {
        # Roadmap 13a (docs/usage-traces.md): the explicit application ID of a link, written by uni-lab as VT_LPWSTR (a PowerShell COM write makes a BSTR).
        if ((Lab "aumid-$([IO.Path]::GetFileNameWithoutExtension((X $act.aumid.lnk))).txt" @('set-aumid', (X $act.aumid.lnk), $act.aumid.id)) -ne 0) { throw "set-aumid failed for $($act.aumid.lnk)" }
    }
    elseif ($act.delkey) {
        $m = [regex]::Match($act.delkey, '^(hklm|hkcu)(64|32):(.+)$')
        if (-not $m.Success) { throw "bad delkey $($act.delkey)" }
        $hive = if ($m.Groups[1].Value -eq 'hklm') { 'LocalMachine' } else { 'CurrentUser' }
        $view = if ($m.Groups[2].Value -eq '32') { 'Registry32' } else { 'Registry64' }
        [Microsoft.Win32.RegistryKey]::OpenBaseKey($hive, $view).DeleteSubKeyTree($m.Groups[3].Value)
    }
    elseif ($act.regval) {
        $m = [regex]::Match($act.regval, '^(hklm|hkcu)(64|32):(.+)\|(.+)$')
        if (-not $m.Success) { throw "bad regval $($act.regval)" }
        $hive = if ($m.Groups[1].Value -eq 'hklm') { 'LocalMachine' } else { 'CurrentUser' }
        $view = if ($m.Groups[2].Value -eq '32') { 'Registry32' } else { 'Registry64' }
        $rk = [Microsoft.Win32.RegistryKey]::OpenBaseKey($hive, $view).CreateSubKey($m.Groups[3].Value)
        $rk.SetValue($m.Groups[4].Value, (X $act.data)); $rk.Close()
    } else { throw "unknown action: $($act | ConvertTo-Json -Compress)" }
}

# Other users (scenario key otherUsers, docs/profiles.md): the files of each Roaming\Lab Vendor (a folder is listed by name only: NTFS updates a folder's
# modification time lazily, so it differs between two reads with no change in between) and bob's key and Run value, as text. The scan, the
# apply, the rescan and the restore must leave all of it equal (analyzer rule 22). Bob's hive is loaded while his process runs; carol's is not.
function Save-OtherUsers([string]$Name) {
    $rows = [ordered]@{}
    foreach ($who in 'BOB', 'CAROL') {
        $dir = Join-Path $T["${who}PROFILE"] 'AppData\Roaming\Lab Vendor'
        $rows[$who] = @(Get-ChildItem -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue | Sort-Object FullName |
            ForEach-Object { if ($_.PSIsContainer) { "{0}|dir" -f $_.FullName.Substring($dir.Length) } else { "{0}|{1}|{2}" -f $_.FullName.Substring($dir.Length), $_.Length, $_.LastWriteTimeUtc.Ticks } })
    }
    $users = [Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::Users, [Microsoft.Win32.RegistryView]::Registry64)
    $key = $users.OpenSubKey("$($T.BOBSID)\Software\Lab Vendor\Lab Machine")
    $run = $users.OpenSubKey("$($T.BOBSID)\Software\Microsoft\Windows\CurrentVersion\Run")
    $rows['bobKey'] = if ($key) { "InstallDir=" + $key.GetValue('InstallDir', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) } else { 'missing' }
    $rows['bobRun'] = if ($run) { "LabMachineUser=" + $run.GetValue('LabMachineUser', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) } else { 'missing' }
    foreach ($h in $key, $run, $users) { if ($h) { $h.Close() } }
    $rows | ConvertTo-Json -Depth 6 | Set-Content "$out\other-$Name.json" -Encoding UTF8
}
# An open handle keeps a loaded hive loaded, so the probe closes the key at once.
function Test-Hive([string]$Sid) {
    $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::Users, [Microsoft.Win32.RegistryView]::Registry64)
    $k = $base.OpenSubKey($Sid)
    $loaded = [bool]$k
    if ($k) { $k.Close() }
    $base.Close()
    return $loaded
}
function Invoke-Net([string[]]$ArgList) {
    $ErrorActionPreference = 'Continue'   # PowerShell 5.1 turns native stderr into errors under Stop
    $text = (& net.exe @ArgList 2>&1 | Out-String).Trim()
    if ($LASTEXITCODE -ne 0) { throw "net $($ArgList[0]) $($ArgList[1]) failed with exit code ${LASTEXITCODE}: $text" }
}
function Wait-Until([scriptblock]$Cond, [int]$Seconds, [string]$What) {
    for ($i = 0; $i -lt $Seconds; $i++) { if (& $Cond) { return }; Start-Sleep 1 }
    throw "$What did not happen within $Seconds s"
}
$bobProc = $null

# Packages (scenario key msix, docs/store-apps.md): the registration of the lab packages as Windows reports it, as JSON (pkg-<name>.json).
function Save-Pkg([string]$Name) {
    $rows = @(Get-AppxPackage | Where-Object { $_.Name -like 'UniinstallerLab.*' } | ForEach-Object {
        [ordered]@{ name = $_.Name; family = $_.PackageFamilyName; full = $_.PackageFullName; status = [string]$_.Status; partiallyStaged = [bool]$_.IsPartiallyStaged } })
    [ordered]@{ packages = $rows } | ConvertTo-Json -Depth 6 | Set-Content "$out\pkg-$Name.json" -Encoding UTF8
}
# One request to the helper as its own session: a serving process (the elevated guest, the same exe and checks as the GUI's grant) and a
# medium-integrity, non-administrator client of the same user. The result files land in $out\<Sub> (op-<kind>.json, helper-client.json).
function Invoke-HelperKind([string]$Kind, [string]$OpId, [string]$Sub, [string]$Exe = "$bin\uni-lab.exe") {
    $null = New-Item "$out\$Sub" -ItemType Directory -Force
    $pipe = 'uniinstaller-helper-' + [guid]::NewGuid().ToString('N')
    $nonce = [guid]::NewGuid().ToString('N') + [guid]::NewGuid().ToString('N')
    $srv = Start-Process $Exe -ArgumentList @('helper-serve', "`"$pipe`"", "`"$nonce`"") -NoNewWindow -PassThru `
        -RedirectStandardOutput "$out\$Sub\helper-serve.out" -RedirectStandardError "$out\$Sub\helper-serve.err"
    $null = $srv.Handle
    $code = Lab "$Sub\client.out" @('helper-client', "`"$pipe`"", "`"$nonce`"", "`"$($srv.Id)`"", "`"$OpId`"", "`"$out\$Sub`"", $Kind)
    $done.exitCodes["$Sub\helper-serve"] = Wait-Exit $srv 5 'helper-serve'
    return $code
}

try {
    Set-Content "$out\started.txt" (Get-Date -Format o)
    $sc = Read-Json 'scenario.json'
    $labWritable = $true
    try { Set-Content "$lab\.probe" 'probe' -ErrorAction Stop } catch { $labWritable = $false }
    New-Item $bin -ItemType Directory -Force | Out-Null
    if (-not $sc.volumeQuarantine) {
        try { Add-MpPreference -ExclusionPath $bin } catch { Step "defender exclusion not set: $_" }   # before the copy: scanning acts on write
    }
    Copy-Item "$lab\build\*" $bin -Recurse -Force   # installers, msiexec and uni-lab run from the local disk
    $env:UNIINSTALLER_LAB = $lab
    . "$lab\guest\inventory.ps1"
    $T = Get-LabTokens
    function X([string]$text) { foreach ($key in $T.Keys) { $text = $text.Replace("{$key}", $T[$key]) }; $text }

    Invoke-LabCheck
    $check = Read-Json 'check.json'
    $uac = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System'
    $admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    [ordered]@{ tokens = $T; check = $check; labWritable = $labWritable; adminRole = $admin; enableLua = $uac.EnableLUA
        consentPromptBehaviorAdmin = $uac.ConsentPromptBehaviorAdmin; os = [Environment]::OSVersion.VersionString } |
        ConvertTo-Json -Depth 10 | Set-Content "$out\env.json" -Encoding UTF8
    if ($labWritable) { throw 'C:\lab is writable: the read-only mapping is not in effect' }
    if (-not $check.release) { throw 'uni-lab is a debug build' }
    if (-not $check.elevated) { throw 'the guest token is not elevated: per-machine installers would wait on a UAC prompt' }

    if ($sc.volumeQuarantine) { . "$lab\guest\volume-quarantine.ps1"; Invoke-VolumeQuarantine; $done.ok = $true; return }

    # Explorer menu probe (docs/explorer-menu.md S0): no install, no snapshots, its own file; return runs the finally block below.
    if ($sc.menuProbe) { . "$lab\guest\menu-probe.ps1"; Invoke-MenuProbe; $done.ok = $true; return }
    # Windows components probe (docs/windows-components.md S0): phase 1 ends with an in-guest restart; the logon command runs this script again and phase 2 finishes the run.
    if ($sc.wincompProbe) { . "$lab\guest\wincomp-probe.ps1"; Invoke-WincompProbe; $done.ok = $true; return }
    if ($sc.wincompList) { . "$lab\guest\wincomp-list.ps1"; Invoke-WincompList; $done.ok = $true; return }
    if ($sc.managersProbe) { . "$lab\guest\managers.ps1"; Invoke-ManagersProbe; $done.ok = $true; return }
    if ($sc.sigOffline) { . "$lab\guest\sig-offline.ps1"; Invoke-SigOffline; $done.ok = $true; return }
    if ($sc.sigContainer) { . "$lab\guest\sig-offline.ps1"; . "$lab\guest\sig-container.ps1"; Invoke-SigContainer; $done.ok = $true; return }
    if ($sc.ownMenu -or $sc.portable -or $sc.releasePackages) { . "$lab\guest\webview.ps1" }
    if ($sc.releasePackages) { . "$lab\guest\release-packages.ps1"; Invoke-ReleasePackages; $done.ok = $true; return }
    if ($sc.ownMenu) { . "$lab\guest\own-menu.ps1"; Invoke-OwnMenu; $done.ok = $true; return }
    if ($sc.portable) { . "$lab\guest\portable.ps1"; Invoke-Portable; $done.ok = $true; return }   # the portable copy (docs/portable.md)

    # State that must exist before the baseline (a trace scenario overwrites it during the install).
    if ($sc.before_install) { foreach ($act in $sc.before_install) { Invoke-Action $act; Step "before_install $($act | ConvertTo-Json -Compress)" } }
    if ($sc.taskFolders) { . "$lab\guest\taskfolders.ps1"; Invoke-TaskFolderProbe }   # before s0: the folder it makes is gone again (docs/services.md item 8)
    $t0 = Get-Date   # the start of the scenario: the RedirectionGuard events (docs/redirection-guard.md) are read from here
    if ($sc.msiTables) {
        . "$lab\guest\msi-tables.ps1"
        Save-LabMsiTables $sc.install[0]
        Step 'read the target MSI tables'
    }
    Save-Inventory $out 's0' $T; Step 's0'
    $n = 0
    foreach ($inst in $sc.install) {
        $n++
        if ($sc.trace) {
            # A trace scenario has exactly one installer, run by uni-lab between two snapshots; 'st' is the state right after it.
            if ((Lab 'trace.json' @('trace', "$bin\$inst")) -ne 0) { throw "trace of $inst failed" }
            Save-Inventory $out 'st' $T; Step 'st'
            continue
        }
        $log = "$bin\install-$n.log"   # the Windows Installer service writes it; keep it off the mapped folder
        if ($inst -like '*.msi') { $proc = Start-Process msiexec.exe -ArgumentList '/i', "$bin\$inst", '/qn', '/l*v', $log -PassThru }
        elseif ($sc.installArgs -and $sc.installArgs.$inst) { $proc = Start-Process "$bin\$inst" -ArgumentList $sc.installArgs.$inst -PassThru }   # an Inno installer needs /VERYSILENT
        else { $proc = Start-Process "$bin\$inst" -PassThru }
        $code = Wait-Exit $proc 10 "install $inst"
        if (Test-Path $log) { Copy-Item $log $out }
        Step "install $inst -> $code"
        if ($code -ne 0) { throw "install $inst failed with $code" }
    }
    if ($sc.msix) {
        # Sideloading in the guest: the lab's own certificate is trusted here only, then the packages are installed for this user.
        $null = Import-Certificate -FilePath "$bin\$($sc.msix.cer)" -CertStoreLocation Cert:\LocalMachine\TrustedPeople
        foreach ($pk in $sc.msix.packages) { Add-AppxPackage -Path "$bin\$pk"; Step "Add-AppxPackage $pk" }
        $T['PKGFAMILY'] = (Get-AppxPackage -Name $sc.msix.app).PackageFamilyName
        $T['TWINFAMILY'] = (Get-AppxPackage -Name $sc.msix.twin).PackageFamilyName
        $script:LabFamilies = @($T.PKGFAMILY, $T.TWINFAMILY)
        $envj = Read-Json 'env.json'
        foreach ($k in 'PKGFAMILY', 'TWINFAMILY') { $envj.tokens | Add-Member -NotePropertyName $k -NotePropertyValue $T[$k] -Force }
        $envj | ConvertTo-Json -Depth 10 | Set-Content "$out\env.json" -Encoding UTF8
    }
    foreach ($act in $sc.after_install) { Invoke-Action $act; Step "after_install $($act | ConvertTo-Json -Compress)" }
    if ($sc.taskFolders) { Invoke-TaskFolderSetup }   # a custom DACL on the folder of the program's second task
    # The Inno Setup log is deleted by its own uninstaller: keep a copy for the fixture of tests/fixtures/inno (docs/inno.md; only sandbox names inside).
    if ($sc.innoLog) { Copy-Item -LiteralPath (X $sc.innoLog) "$out\inno-log.dat" -Force; Step 'copied the Inno log' }
    if ($sc.msix) {
        # The shortcut a Store app gets on the desktop, in the hand-made form that the product reads by the app's name.
        $ws = New-Object -ComObject WScript.Shell
        $lnk = $ws.CreateShortcut((X '{DESKTOP}\Lab Store App.lnk'))
        $lnk.TargetPath = "$env:SystemRoot\explorer.exe"; $lnk.Arguments = "shell:AppsFolder\$($T.PKGFAMILY)!App"; $lnk.Save()
    }
    if ($sc.otherUsers) {
        # Two local accounts that exist only in this disposable guest: bob stays signed in (a process under his credentials keeps his hive loaded),
        # carol signs in once and out (her hive is unloaded). Each writes what the program would have left for it (lab/guest/other-user.ps1).
        Copy-Item "$lab\guest\other-user.ps1" $bin -Force
        Start-Service seclogon
        $exe = X '{PF}\Lab Vendor\Lab Machine\labmachine.exe'
        $procs = @{}
        foreach ($acct in @(@{ Key = 'BOB'; Name = 'unibob'; Stay = 3600 }, @{ Key = 'CAROL'; Name = 'unicarol'; Stay = 0 })) {
            $pw = 'Lb1!' + [guid]::NewGuid().ToString('N').Substring(0, 10)   # 14 characters: net.exe asks for a confirmation above that
            Invoke-Net @('user', $acct.Name, $pw, '/add')
            $cred = New-Object System.Management.Automation.PSCredential(".\$($acct.Name)", (ConvertTo-SecureString $pw -AsPlainText -Force))
            $ready = "C:\Users\Public\lab-ready-$($acct.Key).txt"
            $argText = "-NoProfile -ExecutionPolicy Bypass -File `"$bin\other-user.ps1`" -Exe `"$exe`" -Ready `"$ready`" -Stay $($acct.Stay)"
            $procs[$acct.Key] = Start-Process powershell.exe -Credential $cred -LoadUserProfile -WindowStyle Hidden -PassThru -WorkingDirectory "$env:SystemRoot\System32" -ArgumentList $argText
            $null = $procs[$acct.Key].Handle
            Step "started $($acct.Name)"
        }
        $bobProc = $procs['BOB']
        foreach ($acct in 'BOB', 'CAROL') {
            $ready = "C:\Users\Public\lab-ready-$acct.txt"
            Wait-Until { (Test-Path $ready) -and [bool](Get-Content $ready -ErrorAction SilentlyContinue) } 120 "$acct ready file"
            $sid = (Get-Content $ready -Raw).Trim()
            $T["${acct}SID"] = $sid
            $T["${acct}PROFILE"] = (Get-CimInstance Win32_UserProfile | Where-Object { $_.SID -eq $sid }).LocalPath
            Step "$acct $sid $($T["${acct}PROFILE"])"
        }
        $null = $procs['CAROL'].WaitForExit(60000)
        Wait-Until { -not (Test-Hive $T.CAROLSID) } 60 'carol hive unload'
        [ordered]@{ tokens = [ordered]@{ BOBSID = $T.BOBSID; BOBPROFILE = $T.BOBPROFILE; CAROLSID = $T.CAROLSID; CAROLPROFILE = $T.CAROLPROFILE } } |
            ConvertTo-Json -Depth 6 | Set-Content "$out\other-users.json" -Encoding UTF8
    }
    if ($sc.launcher) {
        # Launcher scenarios (docs/launchers.md): the fake Steam lays out its folders, games and keys (lab/apps/fakesteam.cs); a resident client plays
        # Steam's own process, so the entry's command hands the removal over and exits. Without a client (steam-cold) no steam.exe runs at all.
        $fs = Start-Process "$bin\fakesteam.exe" -ArgumentList '-install' -PassThru
        Step "fakesteam -install -> $(Wait-Exit $fs 2 'fakesteam -install')"
        if ($sc.launcher.client) {
            $null = Start-Process 'C:\LabSteam\steam.exe' -ArgumentList '-client' -PassThru
            Wait-Until { Test-Path 'C:\LabSteam\client.ready' } 30 'the fake Steam client'
        }
    }
    if ($sc.managers) { . "$lab\guest\managers.ps1"; Invoke-ManagersSetup $sc.managers.setup }   # Scoop or Chocolatey and one test package (docs/package-managers.md)
    Save-Inventory $out 's1' $T; Step 's1'
    if ($sc.msix) { Save-Pkg 's1' }
    if ($sc.otherUsers) { Save-OtherUsers 's1' }

    # Startup manager scenario (docs/startup.md): its own steps and snapshots, no uninstall of the program.
    # Quiet batch scenario (docs/quiet.md): the same, its own steps in guest\batch.ps1.
    $startupOnly = [bool]$sc.startup -or [bool]$sc.batch -or [bool]$sc.provisioned -or [bool]$sc.cli
    if ($sc.startup) { . "$lab\guest\startup.ps1"; Invoke-StartupScenario }
    if ($sc.batch) { . "$lab\guest\batch.ps1"; Invoke-BatchScenario }
    if ($sc.cli) { . "$lab\guest\cli.ps1"; Invoke-CliScenario }   # the command line (docs/cli.md)
    if ($sc.provisioned) { . "$lab\guest\provisioned.ps1"; Invoke-ProvisionedScenario }   # packages Windows installs for new users (docs/provisioned.md)

    if ($startupOnly) {
    } elseif ($sc.force) {
        # Forced removal: the program is named by path, not picked from the list. Every argument is quoted, because Start-Process
        # -ArgumentList joins the array without quoting in PowerShell 5.1 and these values hold spaces.
        $fargs = @('force', "`"$(X $sc.force.path)`"", "`"$($sc.force.name)`"")
        if ($sc.force.publisher) { $fargs += @('--publisher', "`"$($sc.force.publisher)`"") }
        if ($sc.force.run) { $fargs += '--run' }
        $code = Lab 'op-begin.json' $fargs
    } else {
        if ($sc.msix) {
            # Step 1: a running package is never removed. Step 2: a crash right after the data was kept: the helper rolls it back. Both on a probe
            # operation of their own (a rolled-back operation is final), the main operation follows.
            $null = Lab 'apps0.json' @('list')
            $app0 = @((Read-Json 'apps0.json') | Where-Object { $_.displayName -eq $sc.target })
            if ($app0.Count -ne 1) { throw "expected one program named '$($sc.target)', found $($app0.Count)" }
            if ((Lab 'probe-begin.json' @('begin', $app0[0].id)) -ne 0) { throw 'probe begin failed' }
            $probe = (Read-Json 'probe-begin.json').id
            $null = Start-Process explorer.exe -ArgumentList "shell:AppsFolder\$($T.PKGFAMILY)!App"
            Wait-Until { @(Get-Process labstore -ErrorAction SilentlyContinue).Count -gt 0 } 60 'the lab store app to start'
            $null = Lab 'running.json' @('remove-package', $probe)   # must refuse (PKG_RUNNING), exit 1, in running.json.err
            Save-Pkg 'running'
            Get-Process labstore -ErrorAction SilentlyContinue | Stop-Process -Force
            Wait-Until { @(Get-Process labstore -ErrorAction SilentlyContinue).Count -eq 0 } 30 'the lab store app to stop'
            $null = Lab 'crash.json' @('remove-package', $probe, '--crash-after-keep')   # exit 99
            $null = Lab 'state-crash.json' @('pkg-state', $T.PKGFAMILY)
            $null = Invoke-HelperKind 'reconcile' $probe 'h-reconcile'
            $null = Lab 'state-rollback.json' @('pkg-state', $T.PKGFAMILY)
            Save-Pkg 'rollback'
        }
        $null = Lab 'apps.json' @('list')
        $app = @((Read-Json 'apps.json') | Where-Object { $_.displayName -eq $sc.target })
        if ($app.Count -ne 1) { throw "expected one program named '$($sc.target)', found $($app.Count)" }
        $code = Lab 'op-begin.json' @('begin', $app[0].id)
    }
    if ($startupOnly) {
    } elseif ($sc.expect_begin_error -or $sc.expect_force -or $sc.expectLaunchRefusal) {
        if ($sc.expectLaunchRefusal) {
            # steam-cold: the guest is elevated and no steam.exe runs, so the run must be refused before anything starts (D12); nothing else runs.
            if ($code -ne 0) { throw 'begin failed' }
            $null = Lab 'op-native.json' @('native', (Read-Json 'op-begin.json').id)
            @(Get-Process -Name steam -ErrorAction SilentlyContinue).Count | Set-Content "$out\steam-procs.txt"
            Save-Inventory $out 's2' $T; Step 's2'
        }
        Save-Inventory $out 's5' $T; Step 's5'
    } else {
        if ($code -ne 0) { throw 'begin failed' }
        $op = (Read-Json 'op-begin.json').id
        # An elevated process works only on the protected store (docs/elevation.md): <ProgramData>\uniinstaller\<user SID>.
        $q = "$env:ProgramData\uniinstaller\$([Security.Principal.WindowsIdentity]::GetCurrent().User.Value)\operations\$op\q"
        # A forced operation without --run has no native step (nothing was chosen to run).
        if ($sc.msix) {
            # Step 3: the removal runs in the helper (keep data); the package's status is sampled while it runs (analyzer rule 26g).
            $sampler = Start-Process powershell.exe -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$lab\guest\pkgsample.ps1", '-Name', $sc.msix.app, '-Log', "$out\pkg-sample.log"
            Wait-Until { Test-Path "$out\pkg-sample.log" } 60 'the package sampler'   # sampling is under way before the removal starts
            try { $code = Invoke-HelperKind 'remove-package' $op 'h-remove' } finally { Start-Sleep 1; Stop-Process -Id $sampler.Id -Force -ErrorAction SilentlyContinue }
            Copy-Item "$out\h-remove\op-remove-package.json" "$out\op-native.json"
            $done.exitCodes['op-native.json'] = $code
            if ($code -ne 0) { throw 'remove-package through the helper failed' }
            Save-Pkg 's2'
        } elseif ((-not $sc.force) -or $sc.force.run) {
            $clicker = Start-Process powershell.exe -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$lab\guest\clicker.ps1", '-Log', "$out\clicks.log"
            $nargs = @('native', $op)
            if ($sc.viaManager) { $nargs += '--via-manager' }   # the stored package-manager command, not the program's own uninstaller
            if ($sc.quiet) { $nargs += '--quiet' }   # the stored quiet command, no windows (docs/quiet.md)
            try { $code = Lab 'op-native.json' $nargs } finally { Stop-Process -Id $clicker.Id -Force -ErrorAction SilentlyContinue }
            if ($code -ne 0) { throw 'native failed' }
        }
        Save-Inventory $out 's2' $T; Step 's2'
        if ($sc.otherUsers) {
            $alive = (-not $bobProc.HasExited) -and (Test-Hive $T.BOBSID)
            [ordered]@{ tokens = (Read-Json 'other-users.json').tokens; bobAliveAtScan = $alive; carolLoadedAtScan = (Test-Hive $T.CAROLSID) } |
                ConvertTo-Json -Depth 6 | Set-Content "$out\other-users.json" -Encoding UTF8
        }
        if ((Lab 'op-scan.json' @('scan', $op)) -ne 0) { throw 'scan failed' }
        if ($sc.mentionProbe) {
            # The shipped CLI reads a protected operation in the guest. The inventory includes both
            # views and must stay byte-identical across the scan and this report.
            $report = Start-Process "$bin\uni.exe" -WindowStyle Hidden -PassThru -ArgumentList @('mentions', $op, '--json') `
                -RedirectStandardOutput "$out\mentions.json" -RedirectStandardError "$out\mentions.json.err"
            $done.exitCodes['mentions.json'] = Wait-Exit $report 2 'uni mentions'
            if ($done.exitCodes['mentions.json'] -ne 0) { throw 'registry report failed' }
            Step 'registry report'
        }
        Save-Inventory $out 's3' $T; Step 's3'
        $locker = $null; $bystander = $null
        if ($sc.lock) {
            $lockPath = X $sc.lock; $ready = "$out\lock-ready.txt"; $ready2 = "$out\bystander-ready.txt"
            # A window program holds the file; a second copy that holds nothing must survive the close (lab/apps/lockholder.cs). The guest is one elevated
            # administrator, so both start with a standard user's token (uni-lab spawn-medium): the product refuses to close an elevated program (docs/locked.md).
            function Start-Medium([string[]]$a) {
                $o = (& "$bin\uni-lab.exe" spawn-medium "$bin\lockholder.exe" @a) -join "`n" | ConvertFrom-Json
                $p = Get-Process -Id $o.pid -ErrorAction Stop; $null = $p.Handle   # keeps the handle so HasExited is available in PowerShell 5.1
                return $p
            }
            $locker = Start-Medium @($lockPath, $ready, '3600')
            $bystander = Start-Medium @('-', $ready2, '3600')
            $waited = 0
            while (-not ((Test-Path $ready) -and (Test-Path $ready2))) { Start-Sleep 1; $waited++; if ($waited -gt 30) { throw 'lock holder did not start' } }
        }
        try {
            if ($sc.crash) {
                $null = Lab 'op-apply-crash.json' @('apply', $op, $sc.select, '--crash-after-first-move')
                @(Get-ChildItem $q -Name -ErrorAction SilentlyContinue) | Set-Content "$out\q-after-crash.txt"
                Save-Inventory $out 's4a' $T; Step 's4a'
                $null = Lab 'op-after-crash.json' @('show', $op)
            }
            if ((Lab 'op-apply.json' @('apply', $op, $sc.select)) -ne 0) { throw 'apply failed' }
            if ($sc.close) {
                if ((Lab 'op-holders.json' @('holders', $op)) -ne 0) { throw 'holders failed' }
                if ((Lab 'op-close.json' @('close-retry', $op)) -ne 0) { throw 'close-retry failed' }
                [ordered]@{ pid = $locker.Id; exited = $locker.HasExited; bystanderPid = $bystander.Id; bystanderExited = $bystander.HasExited } |
                    ConvertTo-Json | Set-Content "$out\locker.json" -Encoding UTF8
            }
        } finally {
            foreach ($held in @($locker, $bystander)) { if ($held -and -not $held.HasExited) { Stop-Process -Id $held.Id -Force -ErrorAction SilentlyContinue } }
        }
        @(Get-ChildItem $q -Name -ErrorAction SilentlyContinue) | Set-Content "$out\q-list.txt"
        Save-Inventory $out 's4' $T; Step 's4'
        if ($sc.otherUsers) { Save-OtherUsers 's4' }
        if ($sc.storeProbe) {
            # A standard user's token (Medium integrity, Administrators deny-only, no privileges) must not be able to write to the protected store
            # the elevated flow just used. uni-lab builds that token in-process and probes on a thread under it (runas /trustlevel keeps the
            # guest's elevated flag and High integrity, docs/bugs-lab.md); the result is store-probe.json in $out. A failure is the analyzer's ERROR.
            $null = Lab 'store-probe.out' @('store-probe', $op, $out)
        }
        if ((Lab 'op-rescan.json' @('scan', $op)) -ne 0) { throw 'rescan failed' }
        Save-Inventory $out 's4r' $T; Step 's4r'
        if ($sc.rescanTrees) {
            # registry-trail only. The first apply removes the folder. Confirm the new plan is
            # exactly the two expected HKCU trees before using the ordinary default selection.
            $folder52 = X '{LOCALAPPDATA}\Programs\Lab Trail'
            $cv52 = 'Software\Microsoft\Windows\CurrentVersion'
            $keys52 = @("$cv52\Start\TileProperties\W~$folder52", "$cv52\Notifications\Settings\$folder52")
            $again52 = Read-Json 'op-rescan.json'
            $rows52 = @($again52.plan.candidates | Where-Object { $_.selected -or -not $_.blocks.Count })
            if ($sc.target -cne 'Lab Trail' -or $again52.id -cne $op -or $rows52.Count -ne 2) { throw 'unexpected second selection' }
            foreach ($path52 in $keys52) {
                $id52 = "key:hkcu64:$path52".ToLowerInvariant()
                $tree52 = @($rows52 | Where-Object { $_.id -ceq $id52 })
                if ($tree52.Count -ne 1 -or $tree52[0].group -cne 'traces' -or $tree52[0].selected -ne $true -or
                    $tree52[0].blocks.Count -or $tree52[0].target.type -cne 'regKey' -or $tree52[0].target.key.hive -cne 'hkcu' -or
                    $tree52[0].target.key.view -ne '64' -or $tree52[0].target.key.path -ne $path52) { throw 'unexpected rescan tree' }
            }
            if ((Lab 'op-rescan-apply.json' @('apply', $op, 'default')) -ne 0) { throw 'second apply failed' }
            Save-Inventory $out 's4b' $T; Step 's4b'
        }
        if ($sc.helper) {
            # The restore goes through the helper: the guest's elevated administrator serves the pipe (the same exe and the same checks as the GUI's
            # grant), a medium-integrity client of the same user asks it to restore. The client retries until the pipe exists (no Test-Path on a pipe).
            $pipe = 'uniinstaller-helper-' + [guid]::NewGuid().ToString('N')
            $nonce = [guid]::NewGuid().ToString('N') + [guid]::NewGuid().ToString('N')
            $srv = Start-Process "$bin\uni-lab.exe" -ArgumentList @('helper-serve', "`"$pipe`"", "`"$nonce`"") -NoNewWindow -PassThru `
                -RedirectStandardOutput "$out\helper-serve.out" -RedirectStandardError "$out\helper-serve.err"
            $null = $srv.Handle
            $hargs = @('helper-client', "`"$pipe`"", "`"$nonce`"", "`"$($srv.Id)`"", "`"$op`"", "`"$out`"")
            # "restoreItems": target types (service, task) restored first, one call bound to the records of the rescan (op-restore-items.json), before the restore of the rest
            if ($sc.restoreItems) { $hargs += (@($sc.restoreItems) -join ',') }
            $code = Lab 'helper-client.out' $hargs
            $done.exitCodes['op-restore.json'] = $code   # the restore result is the client's, written as op-restore.json
            $done.exitCodes['helper-serve'] = Wait-Exit $srv 5 'helper-serve'
            Step "helper-serve -> $($done.exitCodes['helper-serve'])"
            if ($code -ne 0) { throw 'restore through the helper failed' }
        } elseif ((Lab 'op-restore.json' @('restore', $op)) -ne 0) { throw 'restore failed' }
        if ($sc.msix) {
            # The standard restore above skipped the kept data: the app is not installed (step 4). Step 5: installed again with a fresh folder (what a
            # Store reinstall does), the data restore swaps it. Step 6: removed again, Windows stores the package, reinstall brings everything back.
            Copy-Item "$out\op-restore.json" "$out\op-restore-all.json"
            $null = Invoke-HelperKind 'restore-data' $op 'h-wait'   # must refuse: PKG_DATA_WAITS
            Add-AppxPackage -Path "$bin\$($sc.msix.packages[0])"; Step 'Add-AppxPackage again'
            Save-Pkg 'reinstalled'
            $dataDir = X '{LOCALAPPDATA}\Packages\{PKGFAMILY}'
            New-Item "$dataDir\LocalState" -ItemType Directory -Force | Out-Null
            Set-Content -LiteralPath "$dataDir\LocalState\fresh.txt" 'fresh'
            $code = Invoke-HelperKind 'restore-data' $op 'h-swap'
            $done.exitCodes['op-restore.json'] = $code
            Copy-Item "$out\h-swap\op-restore-data.json" "$out\op-restore.json"
            $note = Join-Path $dataDir 'LocalState\notes.txt'
            [ordered]@{ noteReadable = (Test-Path -LiteralPath $note); note = $(if (Test-Path -LiteralPath $note) { (Get-Content -LiteralPath $note -Raw).Trim() } else { $null })
                freshGone = -not (Test-Path -LiteralPath "$dataDir\LocalState\fresh.txt") } | ConvertTo-Json | Set-Content "$out\reuse.json" -Encoding UTF8
        }
        Save-Inventory $out 's5' $T; Step 's5'
        if ($sc.guardJunction) {
            # RedirectionGuard (docs/redirection-guard.md, rule 39), after the last snapshot (nothing is compared after it). 1: the guard's own contract from a fresh
            # process (guard-probe.json). 2: a helper started through a junction the standard user made (LabGuardExe -> an administrator's copy of this folder):
            # the guarded helper must still say Hello (h-junction). 3: the events the guard logged since the start (guard-events.json).
            $null = Lab 'guard-probe.out' @('guard-probe', "`"$out`"")
            $copy = 'C:\LabGuardExe'
            Copy-Item -LiteralPath $bin -Destination $copy -Recurse -Force
            $exeLink = X '{LOCALAPPDATA}\LabGuardExe'
            ((& "$bin\uni-lab.exe" plant $exeLink $copy) -join "`n") | Set-Content "$out\plant-exe.json" -Encoding UTF8
            $jcode = Invoke-HelperKind 'hello' $op 'h-junction' "$exeLink\uni-lab.exe"
            [ordered]@{ exit = $jcode; serveExit = $done.exitCodes['h-junction\helper-serve'] } | ConvertTo-Json | Set-Content "$out\h-junction\result.json" -Encoding UTF8
            $chan = [bool](Get-WinEvent -ListLog 'Microsoft-Windows-Security-Mitigations/KernelMode' -ErrorAction SilentlyContinue)
            $evs = @()
            if ($chan) {
                foreach ($id in 31, 32) {
                    $evs += @(Get-WinEvent -FilterHashtable @{ LogName = 'Microsoft-Windows-Security-Mitigations/KernelMode'; Id = $id; StartTime = $t0 } -ErrorAction SilentlyContinue | ForEach-Object {
                        $d = @{}; foreach ($n in ([xml]$_.ToXml()).Event.EventData.Data) { $d[$n.Name] = $n.'#text' }
                        [ordered]@{ id = $id; pid = [int64]$d['ProcessId']; path = $d['OperationPath']; image = $d['ProcessPath'] }
                    })
                }
            }
            [ordered]@{ channel = $chan; helperPid = $srv.Id; events = $evs } | ConvertTo-Json -Depth 5 | Set-Content "$out\guard-events.json" -Encoding UTF8
        }
        if ($sc.msix) {
            $null = Lab 'op-begin3.json' @('begin', ((Read-Json 'apps.json') | Where-Object { $_.displayName -eq $sc.target }).id)
            $op3 = (Read-Json 'op-begin3.json').id
            $code = Invoke-HelperKind 'remove-package' $op3 'h-remove3'
            Save-Pkg 'removed3'
            Add-AppxPackage -Path "$bin\$($sc.msix.packages[0])" -Stage; Step 'Add-AppxPackage -Stage'
            $null = Lab 'state-staged.json' @('pkg-state', $T.PKGFAMILY, $op3)
            Save-Pkg 'staged'
            $null = Invoke-HelperKind 'reinstall-data' $op3 'h-reinstall'
            Save-Pkg 'reinstalled3'
            $note = Join-Path (X '{LOCALAPPDATA}\Packages\{PKGFAMILY}') 'LocalState\notes.txt'
            [ordered]@{ noteReadable = (Test-Path -LiteralPath $note); note = $(if (Test-Path -LiteralPath $note) { (Get-Content -LiteralPath $note -Raw).Trim() } else { $null }) } |
                ConvertTo-Json | Set-Content "$out\stage.json" -Encoding UTF8
        }
        if ($sc.mentionProbe) {
            # The fixture runs after the final system inventory, in its own HKCU test branch.
            if ((Lab 'mention-fixture.json' @('mention-fixture')) -ne 0) { throw 'registry fixture failed' }
        }
        if ($sc.otherUsers) { Save-OtherUsers 's5' }
        if ($sc.purge) {
            # Deleting a backup (docs/backups.md) needs payloads in quarantine: the restore above put them back, so a second forced operation of the
            # same path removes them again (force scenarios only: a per-user drop has no uninstaller and no Uninstall entry, force::check accepts it again).
            if (-not $sc.force) { throw 'purge needs a force scenario' }
            if ((Lab 'op-begin2.json' $fargs) -ne 0) { throw 'second begin failed' }
            $op2 = (Read-Json 'op-begin2.json').id
            $q2 = "$env:ProgramData\uniinstaller\$([Security.Principal.WindowsIdentity]::GetCurrent().User.Value)\operations\$op2\q"
            if ((Lab 'op-scan2.json' @('scan', $op2)) -ne 0) { throw 'second scan failed' }
            if ((Lab 'op-apply2.json' @('apply', $op2, $sc.select)) -ne 0) { throw 'second apply failed' }
            @(Get-ChildItem $q2 -Name -ErrorAction SilentlyContinue) | Set-Content "$out\q2-list.txt"
            Save-Inventory $out 's6' $T; Step 's6'
            $null = Lab 'op-purge.json' @('purge', $op2)
            [ordered]@{ qExists = (Test-Path -LiteralPath $q2) } | ConvertTo-Json | Set-Content "$out\purge.json" -Encoding UTF8
            Save-Inventory $out 's7' $T; Step 's7'
        }
    }
    if ($sc.restorePoint -and -not $sc.force -and -not $sc.expect_begin_error) {
        # The restore point step runs after the last snapshot (s5) and nothing is compared after it: a real point makes Windows remove empty locale folders under
        # Program Files in the background shortly afterwards, which rule 10 (the scan changed the system) reads as a change when the point comes before a snapshot
        # (docs/bugs-lab-scenarios.md). The scenario's own program is gone by now, and the helper refuses an id it does not know, so a small extra program is installed
        # (labmachine.exe, per machine) and the point is requested for it, in a helper session of its own that restores nothing (helper-point.json).
        # Nothing here may stop the scenario: any failure is logged and the analyzer (rule 27) reports it.
        try {
            try { Enable-ComputerRestore -Drive 'C:\' -ErrorAction Stop; Step 'Enable-ComputerRestore C:' }
            catch { Step "Enable-ComputerRestore failed: $($_.Exception.Message)" }
            $pproc = Start-Process "$bin\labmachine.exe" -PassThru
            Step "install labmachine.exe for the restore point -> $(Wait-Exit $pproc 10 'install labmachine.exe')"
            $null = Lab 'apps-point.json' @('list')
            $papp = @((Read-Json 'apps-point.json') | Where-Object { $_.displayName -eq 'Lab Machine' })
            if ($papp.Count -ne 1) { throw "expected one program named 'Lab Machine', found $($papp.Count)" }
            $ppipe = 'uniinstaller-helper-' + [guid]::NewGuid().ToString('N')
            $pnonce = [guid]::NewGuid().ToString('N') + [guid]::NewGuid().ToString('N')
            $psrv = Start-Process "$bin\uni-lab.exe" -ArgumentList @('helper-serve', "`"$ppipe`"", "`"$pnonce`"") -NoNewWindow -PassThru `
                -RedirectStandardOutput "$out\helper-point-serve.out" -RedirectStandardError "$out\helper-point-serve.err"
            $null = $psrv.Handle
            $null = Lab 'helper-point.out' @('helper-client', "`"$ppipe`"", "`"$pnonce`"", "`"$($psrv.Id)`"", 'op-0', "`"$out`"", "`"--point=$($papp[0].id)`"")
            $done.exitCodes['helper-serve-point'] = Wait-Exit $psrv 15 'helper-serve (restore point)'
            Step "helper-serve (restore point) -> $($done.exitCodes['helper-serve-point'])"
        } catch { Step "restore point step failed: $($_.Exception.Message)" }
    }
    $done.ok = $true
} catch {
    $done.error = "$_"
    Step "error: $_ ($($_.InvocationInfo.ScriptName):$($_.InvocationInfo.ScriptLineNumber) $($_.InvocationInfo.Line.Trim()))"
} finally {
    if ($bobProc -and -not $bobProc.HasExited) { Stop-Process -Id $bobProc.Id -Force -ErrorAction SilentlyContinue }
    if (-not $script:Rebooting) {   # a restart in progress (wincomp-probe phase 1) writes no verdict and no shutdown: the next run of this script does
        $done | ConvertTo-Json -Depth 10 | Set-Content "$out\done.json" -Encoding UTF8
        if (Test-Guest) { shutdown.exe /s /t 5 }
    }   # a timeout above 0 implies /f
}
