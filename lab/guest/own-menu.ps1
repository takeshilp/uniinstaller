# Explorer menu scenario (scenario key ownMenu, docs/explorer-menu.md), dot-sourced by run.ps1 right after the guard checks. Keep this file ASCII-only.
# It runs the product's own release installer (built by build.ps1 -OwnSetup without a signing key) in this disposable guest and checks, by its own reads of the
# registry and of the shell menu, that the verb keys are written, kept, removed and never resurrected against the user's "off" across the update paths,
# then that a second process hands its path to the first window. Output: own-menu.json (one row per step: name, ok, detail). Nothing here touches the host.

$script:Setup = "$bin\own-setup.exe"
$script:Dir = "$env:LOCALAPPDATA\Uniinstaller"
$script:Exe = "$script:Dir\uniinstaller.exe"
$script:Classes = 'exefile', 'lnkfile', 'Directory'
$script:VerbText = [regex]::Unescape('\u0423\u0434\u0430\u043b\u0438\u0442\u044c \u0447\u0435\u0440\u0435\u0437 Uniinstaller')
$script:Rows = @()
$script:Started = @()

function Add-Row([string]$Name, [bool]$Ok, [string]$Detail, [bool]$Gap = $false) {
    $script:Rows += [ordered]@{ name = $Name; ok = $Ok; gap = $Gap; detail = $Detail }
    Step "own-menu $Name -> $Ok$(if ($Gap) { ' (known gap)' }) $Detail"
}
function Test-Row([string]$Name, [scriptblock]$Body) {
    try { $r = & $Body; Add-Row $Name ([bool]$r.ok) ([string]$r.detail) ([bool]$r.gap) }
    catch { Add-Row $Name $false "exception: $($_.Exception.Message)" }
}
function Open-Hkcu([string]$Sub) { [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Registry64').OpenSubKey($Sub) }

# What the guest finds in one class: the values of the verb key and of its command, or $null when the key is not there.
function Get-VerbKey([string]$Class) {
    $k = Open-Hkcu "Software\Classes\$Class\shell\Uniinstaller"
    if (-not $k) { return $null }
    $c = $k.OpenSubKey('command')
    $r = [ordered]@{ text = $k.GetValue(''); icon = $k.GetValue('Icon'); multi = $k.GetValue('MultiSelectModel'); command = $(if ($c) { $c.GetValue('') } else { $null }) }
    if ($c) { $c.Close() }
    $k.Close()
    $r
}
function Get-Marker {
    $k = Open-Hkcu 'Software\github\Uniinstaller'
    if (-not $k) { return $null }
    $v = $k.GetValue('ExplorerMenu', $null)
    $k.Close()
    $v
}
function Test-KeysOn {
    $want = "`"$script:Exe`" --open-path `"%1`""
    $bad = @()
    foreach ($c in $script:Classes) {
        $v = Get-VerbKey $c
        if (-not $v) { $bad += "$c missing"; continue }
        if ($v.text -ne $script:VerbText) { $bad += "$c text" }
        if ($v.multi -ne 'Single') { $bad += "$c multi=$($v.multi)" }
        if ($v.icon -ne "`"$script:Exe`",0") { $bad += "$c icon=$($v.icon)" }
        if ($v.command -ne $want) { $bad += "$c command=$($v.command)" }
    }
    [ordered]@{ ok = ($bad.Count -eq 0); detail = ($bad -join '; ') }
}
function Test-KeysOff {
    $left = @($script:Classes | Where-Object { Get-VerbKey $_ })
    [ordered]@{ ok = ($left.Count -eq 0); detail = ($left -join ',') }
}
function Remove-VerbKeys {
    $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Registry64')
    foreach ($c in $script:Classes) { $base.DeleteSubKeyTree("Software\Classes\$c\shell\Uniinstaller", $false) }
    $base.Close()
}
function Set-MarkerOff {
    $k = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Registry64').CreateSubKey('Software\github\Uniinstaller')
    $k.SetValue('ExplorerMenu', 0, 'DWord'); $k.Close()
}
function Remove-Marker {
    $k = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Registry64').OpenSubKey('Software\github\Uniinstaller', $true)
    if ($k) { $k.DeleteValue('ExplorerMenu', $false); $k.Close() }
}
function Invoke-Own([string]$File, [string[]]$Params) {
    $p = Start-Process $File -ArgumentList $Params -PassThru
    $code = Wait-Exit $p 5 "$File $($Params -join ' ')"
    Step "own-menu run $File $($Params -join ' ') -> $code"
    $code
}
# How many items of ours the shell shows for each kind (the same read as the S0 probe).
function Get-MenuCounts {
    $shell = New-Object -ComObject Shell.Application
    $count = { param($item) @($item.Verbs() | Where-Object { $_.Name -eq $script:VerbText }).Count }
    $r = [ordered]@{}
    $r['exe'] = & $count $shell.Namespace('C:\probe').ParseName('x.exe')
    $r['lnk'] = & $count $shell.Namespace('C:\probe').ParseName('x.lnk')
    $r['dir'] = & $count $shell.Namespace('C:\probe').ParseName('fold')
    $r
}

# The pipes of ours that exist now.
function Get-Pipes { @([IO.Directory]::GetFiles('\\.\pipe\') | Where-Object { $_ -like '*uniinstaller-open-v1-*' }) }
# The top-level windows of one process as "title|class" (a message box has the class #32770): proves the startup watchdog's box exists (docs/explorer-menu.md, "The hang").
function Get-PidWindows([int]$ProcId) {
    try {
        if (-not ('LabWin' -as [type])) {
            Add-Type -TypeDefinition @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public class LabWin {
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  public static string[] Of(int pid) {
    var r = new List<string>();
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == (uint)pid) { var t = new StringBuilder(256); var c = new StringBuilder(256); GetWindowText(h, t, 256); GetClassName(h, c, 256); r.Add(t + "|" + c + "|visible=" + IsWindowVisible(h)); } return true; }, IntPtr.Zero);
    return r.ToArray();
  }
}
'@
        }
        $w = @([LabWin]::Of($ProcId))
        "windows of pid ${ProcId}: [" + ($w -join '; ') + "]"
    } catch { "windows of pid ${ProcId}: error $($_.Exception.Message)" }
}
# Everything the guest can say about why the first window serves no pipe (one run must be enough to tell).
function Get-HandOffDiag([int]$FirstPid) {
    $f = Get-Process -Id $FirstPid -ErrorAction SilentlyContinue
    $alive = if ($f) { "alive session=$($f.SessionId) mainWindow=$($f.MainWindowHandle) responding=$($f.Responding)" } else { 'gone' }
    $wv = @(Get-Process -Name msedgewebview2 -ErrorAction SilentlyContinue | ForEach-Object { "$($_.Id)@$($_.StartTime.ToString('HH:mm:ss'))" }) -join ','
    $ver = @('HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}') |
        ForEach-Object { $v = (Get-ItemProperty $_ -ErrorAction SilentlyContinue).pv; "$_=$v" }
    $pipes = @([IO.Directory]::GetFiles('\\.\pipe\') | Where-Object { $_ -like '*niinstaller*' }) -join ','
    $log = Join-Path $env:TEMP 'uniinstaller-lab.log'
    $text = if (Test-Path $log) { (Get-Content $log -ErrorAction SilentlyContinue) -join ' | ' } else { 'no log file' }
    $eb = "$env:LOCALAPPDATA\io.github.takeshilp.uniinstaller\EBWebView"
    $crash = "$eb\Crashpad\reports"
    $dumps = @(Get-ChildItem $crash -ErrorAction SilentlyContinue)
    if ($dumps.Count -gt 0) {
        New-Item 'C:\out\own-menu-crash' -ItemType Directory -Force | Out-Null
        $dumps | Copy-Item -Destination 'C:\out\own-menu-crash' -Force -ErrorAction SilentlyContinue
    }
    $ev = @()
    foreach ($prov in 'Application Error', 'Windows Error Reporting') {
        $e = @(Get-WinEvent -FilterHashtable @{ LogName = 'Application'; ProviderName = $prov; StartTime = (Get-Date).AddMinutes(-3) } -MaxEvents 5 -ErrorAction SilentlyContinue)
        foreach ($x in $e) { $ev += "[$prov] " + ((($x.Message -split "`r?`n") | Select-Object -First 5) -join ' / ') }
    }
    "first=$alive; $(Get-PidWindows $FirstPid); own session=$((Get-Process -Id $PID).SessionId); webview2=[$wv]; runtime: $($ver -join '; '); EBWebView=$(Test-Path $eb) Crashpad reports=$($dumps.Count); pipes=[$pipes]; events: $($ev -join ' || '); app log: $text"
}
# Starts the first window. How is 'wmi' (Win32_Process.Create, which is how an Explorer click starts a program) or 'start' (Start-Process); waits up to $Seconds for the pipe.
# Returns the process id (tracked in $script:Started, stopped at the end) and the seconds to the pipe, or $null when there was none.
function Start-First([string]$How, [int]$Seconds) {
    if ($How -eq 'wmi') {
        $r = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = "`"$script:Exe`"" }
        $id = [int]$r.ProcessId
        if ($r.ReturnValue -ne 0 -or $id -eq 0) { Step "own-menu wmi create failed: $($r.ReturnValue)"; return [ordered]@{ id = 0; secs = $null } }
    } else {
        $p = Start-Process $script:Exe -PassThru
        $null = $p.Handle
        $id = $p.Id
    }
    $script:Started += $id
    $t = Get-Date
    while (((Get-Date) - $t).TotalSeconds -lt $Seconds) {
        if (@(Get-Pipes).Count -gt 0) { return [ordered]@{ id = $id; secs = [math]::Round(((Get-Date) - $t).TotalSeconds, 1) } }
        Start-Sleep -Milliseconds 500
    }
    [ordered]@{ id = $id; secs = $null }
}
# Runs the second process (the Explorer menu's command) and waits at most 8 s; a process that is still there is killed by its id.
function Invoke-HandOff([string]$QuotedPath) {
    $p = Start-Process $script:Exe -ArgumentList @('--open-path', $QuotedPath) -PassThru
    $null = $p.Handle
    $t = Get-Date
    $exited = $p.WaitForExit(8000)
    $secs = [math]::Round(((Get-Date) - $t).TotalSeconds, 1)
    if (-not $exited) { $script:Started += $p.Id; Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue; return [ordered]@{ code = 'timeout'; secs = $secs } }
    [ordered]@{ code = $p.ExitCode; secs = $secs }
}

function Invoke-OwnMenu {
    if (-not (Test-Path $script:Setup)) { throw 'own-setup.exe is not in the build (run build.ps1 -OwnSetup)' }
    New-Item 'C:\probe' -ItemType Directory -Force | Out-Null
    Copy-Item "$env:SystemRoot\System32\whoami.exe" 'C:\probe\x.exe' -Force
    $ws = New-Object -ComObject WScript.Shell
    $lnk = $ws.CreateShortcut('C:\probe\x.lnk'); $lnk.TargetPath = 'C:\probe\x.exe'; $lnk.Save()
    New-Item 'C:\probe\fold' -ItemType Directory -Force | Out-Null

    # 1. a fresh silent install writes the key set, and the shell shows one item on .exe, .lnk and folders
    Test-Row '1 install writes the keys' { $null = Invoke-Own $script:Setup @('/S'); Test-KeysOn }
    Test-Row '1 one item each' { $m = Get-MenuCounts; [ordered]@{ ok = ($m['exe'] -eq 1 -and $m['lnk'] -eq 1 -and $m['dir'] -eq 1); detail = ($m | ConvertTo-Json -Compress) } }
    Test-Row '1 no marker after a plain install' { $v = Get-Marker; [ordered]@{ ok = ($null -eq $v); detail = "marker=$v" } }

    # 2. the user turned it off in the app (keys deleted, marker 0): an update install keeps it off
    Test-Row '2 off survives /UPDATE' {
        Remove-VerbKeys; Set-MarkerOff
        $null = Invoke-Own $script:Setup @('/S', '/UPDATE')
        $off = Test-KeysOff; $m = Get-Marker
        [ordered]@{ ok = ($off.ok -and $m -eq 0); detail = "left=$($off.detail) marker=$m" }
    }

    # 3. a full silent uninstall keeps the marker, so the next install is still off
    Test-Row '3 uninstall keeps the marker, reinstall stays off' {
        $null = Invoke-Own "$script:Dir\uninstall.exe" @('/S', "_?=$script:Dir")
        $off1 = Test-KeysOff; $m1 = Get-Marker
        $null = Invoke-Own $script:Setup @('/S')
        $off2 = Test-KeysOff; $m2 = Get-Marker
        [ordered]@{ ok = ($off1.ok -and $m1 -eq 0 -and $off2.ok -and $m2 -eq 0); detail = "afterUninstall left=$($off1.detail) marker=$m1; afterInstall left=$($off2.detail) marker=$m2" }
    }

    # 3b. a second plain install over the existing one is the manual upgrade ("uninstall before installing" runs the old uninstaller without /UPDATE): still off
    Test-Row '3b manual upgrade over an install keeps off' {
        $null = Invoke-Own $script:Setup @('/S')
        $off = Test-KeysOff; $m = Get-Marker
        [ordered]@{ ok = ($off.ok -and $m -eq 0); detail = "left=$($off.detail) marker=$m" }
    }

    # 4. no marker and a command that points elsewhere: an update install rewrites every key
    Test-Row '4 /UPDATE rewrites a stale key' {
        Remove-Marker
        $k = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Registry64').CreateSubKey('Software\Classes\exefile\shell\Uniinstaller\command')
        $k.SetValue('', '"C:\nowhere.exe" --open-path "%1"'); $k.Close()
        $null = Invoke-Own $script:Setup @('/S', '/UPDATE')
        Test-KeysOn
    }

    # 5. the hand-off: the guest token is elevated, so both processes are at high integrity and use the "high" pipe name
    $script:handOff = $false
    $script:noWebView = $false
    Test-Row '5 a second process hands its path to the first window' {
        $first = Start-First 'wmi' 90
        $how = "wmi pid=$($first.id) session=$((Get-Process -Id $first.id -ErrorAction SilentlyContinue).SessionId) own session=$((Get-Process -Id $PID).SessionId) pipeAfter=$($first.secs)s"
        if ($null -eq $first.secs) {
            $diag = Get-HandOffDiag $first.id
            Stop-Process -Id $first.id -Force -ErrorAction SilentlyContinue
            Start-Sleep 3
            $second = Start-First 'start' 45
            $how += "; start pid=$($second.id) pipeAfter=$($second.secs)s $(Get-PidWindows $second.id)"
            if ($null -eq $second.secs) {
                # Measured precondition: WebView2 never started in this guest (no EBWebView folder, no msedgewebview2 process), so no window can serve the pipe. That is a gap of the lab, not a defect;
                # if WebView2 did start, a missing pipe stays a failure.
                $script:noWebView = (-not (Test-Path "$env:LOCALAPPDATA\io.github.takeshilp.uniinstaller\EBWebView")) -and @(Get-Process -Name msedgewebview2 -ErrorAction SilentlyContinue).Count -eq 0
                if ($script:noWebView) { return [ordered]@{ ok = $false; gap = $true; detail = "not verifiable: WebView2 did not start in the guest; $how; $diag" } }
                return [ordered]@{ ok = $false; detail = "no open pipe by either start method: $how; $diag" }
            }
            Step "own-menu the pipe came only with Start-Process; wmi diag: $diag"
        }
        $named = $true
        $before = @(Get-Process -Name uniinstaller -ErrorAction SilentlyContinue).Count
        $r = Invoke-HandOff '"C:\probe\x.exe"'
        $after = @(Get-Process -Name uniinstaller -ErrorAction SilentlyContinue).Count
        $script:handOff = ($r.code -eq 0 -and $r.secs -lt 5 -and $after -eq $before)
        [ordered]@{ ok = $script:handOff; detail = "$how; exit=$($r.code) secs=$($r.secs) processes before=$before after=$after" }
    }
    Test-Row '5 the same with a Cyrillic file name' {
        if (-not $script:handOff) {
            if ($script:noWebView) { return [ordered]@{ ok = $false; gap = $true; detail = 'not verifiable: WebView2 did not start in the guest' } }
            return [ordered]@{ ok = $false; detail = 'skipped: no hand-off' }
        }
        $cyr = 'C:\probe\' + [regex]::Unescape('\u0416\u0443k-\u0444\u0430\u0439\u043b') + '.exe'
        Copy-Item 'C:\probe\x.exe' $cyr -Force
        $before = @(Get-Process -Name uniinstaller -ErrorAction SilentlyContinue).Count
        $r = Invoke-HandOff "`"$cyr`""
        $after = @(Get-Process -Name uniinstaller -ErrorAction SilentlyContinue).Count
        [ordered]@{ ok = ($r.code -eq 0 -and $r.secs -lt 5 -and $after -eq $before); detail = "exit=$($r.code) secs=$($r.secs) processes before=$before after=$after" }
    }
    foreach ($id in $script:Started) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }   # only the window this step started
    $script:Started = @()
    Start-Sleep 3

    # 6. an update uninstall keeps the keys, an update install rewrites them, the final uninstall removes the key set and nothing else of ours
    Test-Row '6 update uninstall keeps the keys' {
        $null = Invoke-Own "$script:Dir\uninstall.exe" @('/S', '/UPDATE', "_?=$script:Dir")
        Test-KeysOn
    }
    Test-Row '6 install again, then a full uninstall removes the keys' {
        $null = Invoke-Own $script:Setup @('/S')
        $on = Test-KeysOn
        $null = Invoke-Own "$script:Dir\uninstall.exe" @('/S', "_?=$script:Dir")
        $off = Test-KeysOff
        $rest = @($script:Classes | Where-Object { $k = Open-Hkcu "Software\Classes\$_\shell"; $has = $k -and (@($k.GetSubKeyNames() | Where-Object { $_ -eq 'Uniinstaller' }).Count -gt 0); if ($k) { $k.Close() }; $has })
        [ordered]@{ ok = ($on.ok -and $off.ok -and $rest.Count -eq 0); detail = "on=$($on.ok) $($on.detail); left=$($off.detail); shellLeft=$($rest -join ',')" }
    }
    [ordered]@{ rows = $script:Rows } | ConvertTo-Json -Depth 5 | Set-Content "$out\own-menu.json" -Encoding UTF8
}
