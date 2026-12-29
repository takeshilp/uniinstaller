# Explorer menu scenario (scenario key ownMenu, docs/explorer-menu.md), dot-sourced by run.ps1 right after the guard checks. Keep this file ASCII-only.
# It runs the product's own release installer (built by build.ps1 -OwnSetup without a signing key) in this disposable guest and checks, by its own reads of the
# registry and of the shell menu, that the verb keys are written, kept, removed and never resurrected against the user's "off" across the update paths,
# then that a second process hands its path to the first window. Output: own-menu.json (one row per step: name, ok, detail). Nothing here touches the host.

param([string]$SelectionSid)

$script:Setup = "$bin\own-setup.exe"
$script:Dir = "$env:LOCALAPPDATA\Uniinstaller"
$script:Exe = "$script:Dir\uniinstaller.exe"
$script:Classes = 'exefile', 'lnkfile', 'Directory'
$script:MenuDll = "$script:Dir\UninstallerMenu.dll"
$script:MenuClass = '{b45f0d37-76ef-40ca-8cc8-d800e79d48e4}'
$script:ComKey = "Software\Classes\CLSID\$script:MenuClass"
$script:MenuDigest = $null
$script:StaticKeys = @($script:Classes | ForEach-Object { "Software\Classes\$_\shell\Uniinstaller" })
$script:HandlerKeys = @('exefile', 'Directory' | ForEach-Object { "Software\Classes\$_\shellex\ContextMenuHandlers\Uniinstaller" })
$script:LinkHandler = 'Software\Classes\lnkfile\shellex\ContextMenuHandlers\Uniinstaller'
$script:MenuKeys = $script:StaticKeys + $script:HandlerKeys + $script:LinkHandler + $script:ComKey
$script:Singles = [ordered]@{ exe = 'x.exe'; lnk = 'x.lnk'; dir = 'fold'; dirLink = 'fold.lnk' }
$script:Groups = [ordered]@{
    exeLinks = 'lnk', 'lnk'; folderLinks = 'dirLink', 'dirLink'; mixedLinks = 'lnk', 'dirLink'
    executables = 'exe', 'exe'; folders = 'dir', 'dir'; mixedTargets = 'exe', 'dir'
    exeAndLink = 'exe', 'lnk'; folderAndLink = 'dir', 'dirLink'; mixedAll = 'exe', 'dir', 'lnk', 'dirLink'
}
$script:Pids = @()
$script:VerbText = [regex]::Unescape('\u0423\u0434\u0430\u043b\u0438\u0442\u044c \u0447\u0435\u0440\u0435\u0437 Uninstaller')
$script:ScenarioName = 'own-menu'
$script:Started = @()

function Open-Hkcu([string]$Sub) {
    $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Registry64')
    try { $base.OpenSubKey($Sub) } finally { $base.Close() }
}
function Test-HkcuKey([string]$Sub) {
    $k = Open-Hkcu $Sub
    if (-not $k) { return $false }
    $k.Close()
    $true
}
function Test-StringValue($Key, [string]$Name, [string]$Expected) {
    if (-not $Key) { return $false }
    $raw = $Key.GetValue($Name, $null, 'DoNotExpandEnvironmentNames')
    $null -ne $raw -and $Key.GetValueKind($Name) -eq 'String' -and $raw -ceq $Expected
}
function Get-Marker {
    $k = Open-Hkcu 'Software\github\Uniinstaller'
    if (-not $k) { return $null }
    try {
        $v = $k.GetValue('ExplorerMenu', $null)
        if ($null -ne $v -and $k.GetValueKind('ExplorerMenu') -ne 'DWord') { throw 'wrong marker type' }
        $v
    } finally { $k.Close() }
}
function Test-KeysOn {
    $bad = @()
    $k = Open-Hkcu 'Software\Classes\lnkfile\shell\Uniinstaller'
    $cmd = if ($k) { $k.OpenSubKey('command') }
    try {
        if (-not (Test-StringValue $k '' $script:VerbText)) { $bad += 'lnkfile text' }
        if (-not (Test-StringValue $k 'MultiSelectModel' 'Single')) { $bad += 'lnkfile multi' }
        if (-not (Test-StringValue $k 'Icon' ('"' + $script:Exe + '",0'))) { $bad += 'lnkfile icon' }
        if (-not (Test-StringValue $cmd '' ('"' + $script:Exe + '" --open-path "%1"'))) { $bad += 'lnkfile command' }
    } finally { if ($cmd) { $cmd.Close() }; if ($k) { $k.Close() } }
    foreach ($c in 'exefile', 'Directory') {
        if (Test-HkcuKey "Software\Classes\$c\shell\Uniinstaller") { $bad += "$c stale static verb" }
    }
    if (Test-HkcuKey $script:LinkHandler) { $bad += 'unexpected lnkfile handler' }
    foreach ($path in $script:HandlerKeys) {
        $k = Open-Hkcu $path
        try { if (-not (Test-StringValue $k '' $script:MenuClass)) { $bad += "$path CLSID" } }
        finally { if ($k) { $k.Close() } }
    }
    $server = Open-Hkcu "$script:ComKey\InprocServer32"
    try {
        if (-not (Test-StringValue $server '' $script:MenuDll)) { $bad += 'InprocServer32 path' }
        if (-not (Test-StringValue $server 'ThreadingModel' 'Apartment')) { $bad += 'ThreadingModel' }
    } finally { if ($server) { $server.Close() } }
    [ordered]@{ ok = ($bad.Count -eq 0); detail = ($bad -join '; ') }
}
function Test-KeysOff([switch]$Uninstalled) {
    $left = @($script:MenuKeys | Where-Object { Test-HkcuKey $_ })
    if ($Uninstalled -and (Test-Path -LiteralPath $script:MenuDll)) { $left += 'UninstallerMenu.dll' }
    [ordered]@{ ok = ($left.Count -eq 0); detail = ($left -join ',') }
}
function Remove-VerbKeys {
    $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Registry64')
    try { foreach ($path in $script:MenuKeys) { $base.DeleteSubKeyTree($path, $false) } }
    finally { $base.Close() }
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
    if ($code -ne 0) { throw "installer exit $code" }
    $code
}
# Run in a fresh medium x64 STA under the same account. Hold the menu while checking
# the loaded image, then let the process exit before testing the installer again.
function Get-MenuCounts {
    $shell = New-Object -ComObject Shell.Application
    $r = [ordered]@{}
    $count = {
        param($item, [switch]$VerifyImage)
        if (-not $item) { throw 'missing Shell item' }
        $verbs = @($item.Verbs() | Where-Object { $_.Name })
        if (-not $verbs.Count) { throw 'Shell returned an empty menu' }
        if ($VerifyImage) {
            $modules = @([Diagnostics.Process]::GetCurrentProcess().Modules | Where-Object { $_.ModuleName -eq 'UninstallerMenu.dll' })
            if ($modules.Count -ne 1 -or $modules[0].FileName -ne $script:MenuDll) { throw "unexpected handler image: $($modules.FileName -join ',')" }
            $r['loaded'] = (Get-FileHash -LiteralPath $modules[0].FileName).Hash
        }
        @($verbs | Where-Object { $_.Name -eq $script:VerbText }).Count
    }
    $folder = $shell.Namespace('C:\probe')
    foreach ($entry in $script:Singles.GetEnumerator()) {
        $r[$entry.Key] = & $count $folder.ParseName($entry.Value) -VerifyImage:($entry.Key -eq 'exe')
    }
    foreach ($entry in $script:Groups.GetEnumerator()) {
        $group = $entry.Key
        $items = $shell.Namespace("C:\probe\$group").Items()
        if ($items.Count -ne $entry.Value.Count) { throw "missing group control $group" }
        foreach ($item in $items) {
            if ((& $count $item) -ne 1) { throw "expected one item on the single control for $group" }
        }
        $r[$group] = & $count $items
    }
    $r
}

function Test-MenuSelection {
    if (-not $script:MenuDigest) { throw 'missing verified installation' }
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $result = "$env:TEMP\own-menu-selection.json"
    if (Test-Path -LiteralPath $result) { throw 'stale selection report' }
    $ps = "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe"
    # Redirect the launcher directly. A PowerShell pipeline can wait for its
    # console descendant before returning the PID, losing the process handle.
    $argv = @('spawn-medium', '--window', $ps, '-NoProfile', '-NonInteractive', '-STA', '-WindowStyle', 'Hidden',
        '-ExecutionPolicy', 'Bypass', '-File', "$lab\guest\own-menu.ps1", '-SelectionSid', $identity.User.Value)
    if ((Lab 'menu-reader.json' $argv) -ne 0) { throw 'selection launcher failed' }
    $child = Read-Json 'menu-reader.json'
    if (-not $child.pid -or $child.elevated -ne $false -or $child.integrity -ne 8192) { throw 'wrong selection token' }
    $proc = Get-Process -Id $child.pid -ErrorAction Stop
    $code = Wait-Exit $proc 2 'medium Shell selection reader'
    $m = Get-Content -LiteralPath $result -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($code -ne 0 -or $m.error) { throw "selection reader exit=$code $($m.error)" }
    $ok = $m.loaded -ceq $script:MenuDigest
    foreach ($name in $script:Singles.Keys) { if ($m.$name -ne 1) { $ok = $false } }
    foreach ($name in $script:Groups.Keys) { if ($m.$name -ne 0) { $ok = $false } }
    [ordered]@{ ok = $ok; detail = ($m | ConvertTo-Json -Compress) }
}

if ($SelectionSid) {
    $ErrorActionPreference = 'Stop'
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    if ($identity.Name -notmatch '\\WDAGUtilityAccount$' -or $identity.User.Value -cne $SelectionSid -or
        -not [Environment]::Is64BitProcess -or [Threading.Thread]::CurrentThread.GetApartmentState() -ne 'STA' -or
        [Security.Principal.WindowsPrincipal]::new($identity).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'refused: expected the same guest account at medium integrity in x64 STA'
    }
    try {
        $keys = Test-KeysOn
        if (-not $keys.ok) { throw "unexpected medium HKCU: $($keys.detail)" }
        $report = Get-MenuCounts
    } catch { $report = @{ error = $_.Exception.Message } }
    $report | ConvertTo-Json -Compress | Set-Content -LiteralPath "$env:TEMP\own-menu-selection.json" -Encoding UTF8
    if ($report.error) { exit 1 }
    exit 0
}

# The pipes of ours that exist now.
function Get-Pipes { @([IO.Directory]::GetFiles('\\.\pipe\') | Where-Object { $_ -like '*uniinstaller-open-v1-*' }) }
# Top-level windows of the given process. A native message box has the class #32770.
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
# Exercise the release binary with an unavailable WebView2 folder. Inspect only this child and close only its own verified box.
function Test-MissingRuntime {
    $missing = Join-Path $bin 'no-webview2'
    if (Test-Path -LiteralPath $missing) { throw 'the missing runtime fixture exists' }
    $p = Start-WithWebView $missing { Start-Process $script:Exe -PassThru }
    $null = $p.Handle
    try {
        $p.WaitForInputIdle(5000) | Out-Null
        $timer = [Diagnostics.Stopwatch]::StartNew()
        do {
            $p.Refresh()
            if ($p.HasExited) { throw "early exit $($p.ExitCode)" }
            if ($p.MainWindowHandle -ne 0) { break }
            Start-Sleep -Milliseconds 200
        } while ($timer.Elapsed.TotalSeconds -lt 10)
        $windows = Get-PidWindows $p.Id
        if ($windows -notmatch 'Uninstaller\|#32770\|visible=True' -or ([regex]::Matches($windows, '#32770')).Count -ne 1) { throw "expected a single error box, got $windows" }
        Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
        $box = [Windows.Automation.AutomationElement]::FromHandle($p.MainWindowHandle)
        $labels = $box.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name }
        $russian = [regex]::Unescape('\u0423\u0441\u0442\u0430\u043d\u043e\u0432\u0438\u0442\u0435')
        $text = ($labels -join ' ')
        $seen = @(Get-LabLog $p.Id | Where-Object { $_ -like '*WebView2 runtime unavailable' }).Count -eq 1
        if (-not $seen -or $text -notlike '*WebView2 Runtime*' -or $text -notlike "*$russian*") { throw "wrong startup error: $text" }
        if (-not $p.CloseMainWindow() -or -not $p.WaitForExit(5000)) { throw 'the process stayed after the startup error was dismissed' }
        [ordered]@{ ok = ($p.ExitCode -eq 3); detail = "single Russian WebView2 error, exit=$($p.ExitCode)" }
    } finally { if (-not $p.HasExited) { $p.Kill() } }
}

# WMI does not inherit the caller's environment. Supply the guest lab flag and the runtime selection to this child too.
function Start-First([string]$How, [int]$Seconds) {
    if ($How -eq 'wmi') {
        $vars = [string[]]@(Get-ChildItem Env: | Sort-Object Name | ForEach-Object { "$($_.Name)=$($_.Value)" })
        $startup = New-CimInstance -ClassName Win32_ProcessStartup -ClientOnly -Property @{ EnvironmentVariables = $vars; CreateFlags = [uint32]1024 }
        $r = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = '"' + $script:Exe + '"'; ProcessStartupInformation = $startup }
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
        if (-not (Get-Process -Id $id -ErrorAction SilentlyContinue) -or @(Get-LabLog $id | Where-Object { $_ -like '*runtime unavailable' }).Count) { break }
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

# Same installed paths and ARP key, different public name. Never infer ownership from a filename.
function Assert-OwnProduct {
    $arp = 'Software\Microsoft\Windows\CurrentVersion\Uninstall'
    $entry = Open-Hkcu "$arp\Uniinstaller"
    $other = Open-Hkcu "$arp\Uninstaller"
    $product = Open-Hkcu 'Software\github\Uniinstaller'
    try {
        if (-not $entry -or $other -or -not $product -or $product.GetValue('') -ne $script:Dir -or
            $entry.GetValue('DisplayName') -cne 'Uninstaller' -or $entry.GetValue('MainBinaryName') -cne 'uniinstaller.exe' -or
            $entry.GetValue('UninstallString') -ne ('"' + $script:Dir + '\uninstall.exe"')) { throw 'installation identity changed' }
        if ((Get-Item -LiteralPath $script:Exe).VersionInfo.ProductName -cne 'Uninstaller') { throw 'wrong installed product name' }
        if ($entry.GetValue('MenuLibrary') -ne $script:MenuDll -or
            $entry.GetValue('MenuLibraryId') -cnotmatch '^-?[0-9]+:-?[0-9]+:-?[0-9]+$') { throw 'missing menu image identity' }
        $image = Get-Item -LiteralPath $script:MenuDll -ErrorAction Stop
        if ($image.PSIsContainer -or $image.Length -eq 0) { throw 'empty or missing menu DLL' }
        $digest = (Get-FileHash -LiteralPath $image.FullName).Hash
        if ($script:MenuDigest -and $digest -cne $script:MenuDigest) { throw 'menu DLL changed across reinstalls of the same installer' }
        $script:MenuDigest = $digest
    } finally { foreach ($key in $entry,$other,$product) { if ($key) { $key.Close() } } }
}

function Assert-OwnLink([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { throw "missing shortcut $Path" }
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($Path)
    if ($link.TargetPath -ne $script:Exe -or $link.Arguments) { throw "wrong shortcut $Path" }
}

function Invoke-OwnMenu {
    if (-not (Test-Path $script:Setup)) { throw 'own-setup.exe is not in the build (run build.ps1 -OwnSetup)' }
    . "$lab\guest\private-location.ps1"
    $null = Set-RootDefaultDacl
    New-Item 'C:\probe' -ItemType Directory -Force | Out-Null
    Copy-Item "$env:SystemRoot\System32\whoami.exe" 'C:\probe\x.exe' -Force
    $ws = New-Object -ComObject WScript.Shell
    $lnk = $ws.CreateShortcut('C:\probe\x.lnk'); $lnk.TargetPath = 'C:\probe\x.exe'; $lnk.Save()
    New-Item 'C:\probe\fold' -ItemType Directory -Force | Out-Null

    $folderLink = $ws.CreateShortcut('C:\probe\fold.lnk'); $folderLink.TargetPath = 'C:\probe\fold'; $folderLink.Save()
    foreach ($entry in $script:Groups.GetEnumerator()) {
        $path = "C:\probe\$($entry.Key)"
        New-Item -Path $path -ItemType Directory | Out-Null
        for ($i = 0; $i -lt $entry.Value.Count; $i++) {
            $name = $script:Singles[$entry.Value[$i]]
            if ($name -eq 'fold') { New-Item "$path\$i" -ItemType Directory | Out-Null }
            else { [IO.File]::Copy("C:\probe\$name", "$path\$i$([IO.Path]::GetExtension($name))", $false) }
        }
    }

    # 1. a fresh silent install registers one action per target and none on a group
    $desktop = [Environment]::GetFolderPath('DesktopDirectory')
    $programs = [Environment]::GetFolderPath('Programs')
    if (-not $desktop -or -not $programs) { throw 'no guest shortcut folders' }
    Test-Row '1 install writes the keys' {
        $null = Invoke-Own $script:Setup @('/S')
        Assert-OwnProduct
        foreach ($folder in $desktop,$programs) {
            Assert-OwnLink "$folder\Uninstaller.lnk"
            if (Test-Path -LiteralPath "$folder\Uniinstaller.lnk") { throw 'legacy link on a fresh install' }
        }
        Test-KeysOn
    }
    Test-Row '1a one item each' { Test-MenuSelection }
    Test-Row '1b no marker after a plain install' { $v = Get-Marker; [ordered]@{ ok = ($null -eq $v); detail = "marker=$v" } }

    # 2. the user turned it off in the app (keys deleted, marker 0): an update install keeps it off
    Test-Row '2 off survives /UPDATE' {
        Remove-VerbKeys; Set-MarkerOff
        # Simulate both original links. Occupy just the desktop destination with an unrelated link.
        foreach ($folder in $desktop,$programs) {
            Assert-OwnLink "$folder\Uninstaller.lnk"
            [IO.File]::Move("$folder\Uninstaller.lnk", "$folder\Uniinstaller.lnk")
        }
        [IO.File]::Copy('C:\probe\x.lnk', "$desktop\Uninstaller.lnk", $false)
        $script:ControlLinkDigest = (Get-FileHash -LiteralPath "$desktop\Uninstaller.lnk").Hash
        $null = Invoke-Own $script:Setup @('/S', '/UPDATE')
        Assert-OwnProduct
        Assert-OwnLink "$programs\Uninstaller.lnk"
        Assert-OwnLink "$desktop\Uniinstaller.lnk"
        if (Test-Path -LiteralPath "$programs\Uniinstaller.lnk") { throw 'duplicate Start menu link' }
        if ((Get-FileHash -LiteralPath "$desktop\Uninstaller.lnk").Hash -ne $script:ControlLinkDigest) { throw 'update replaced an unrelated link' }
        $off = Test-KeysOff; $m = Get-Marker
        [ordered]@{ ok = ($off.ok -and $m -eq 0); detail = "left=$($off.detail) marker=$m" }
    }

    # 3. a full silent uninstall keeps the marker, so the next install is still off
    Test-Row '3 uninstall keeps the marker, reinstall stays off' {
        $null = Invoke-Own "$script:Dir\uninstall.exe" @('/S', "_?=$script:Dir")
        $off1 = Test-KeysOff -Uninstalled; $m1 = Get-Marker
        if ((Test-Path -LiteralPath "$programs\Uninstaller.lnk") -or (Test-Path -LiteralPath "$desktop\Uniinstaller.lnk")) { throw 'own links left after uninstall' }
        if ((Get-FileHash -LiteralPath "$desktop\Uninstaller.lnk").Hash -ne $script:ControlLinkDigest) { throw 'uninstall touched an unrelated link' }
        $null = Invoke-Own $script:Setup @('/S')
        Assert-OwnProduct
        Assert-OwnLink "$programs\Uninstaller.lnk"
        if ((Get-FileHash -LiteralPath "$desktop\Uninstaller.lnk").Hash -ne $script:ControlLinkDigest) { throw 'reinstall touched an unrelated link' }
        $off2 = Test-KeysOff; $m2 = Get-Marker
        [ordered]@{ ok = ($off1.ok -and $m1 -eq 0 -and $off2.ok -and $m2 -eq 0); detail = "afterUninstall left=$($off1.detail) marker=$m1; afterInstall left=$($off2.detail) marker=$m2" }
    }

    # 3b. a second plain install over the existing one is the manual upgrade ("uninstall before installing" runs the old uninstaller without /UPDATE): still off
    Test-Row '3b manual upgrade over an install keeps off' {
        $null = Invoke-Own $script:Setup @('/S')
        Assert-OwnProduct
        $off = Test-KeysOff; $m = Get-Marker
        [ordered]@{ ok = ($off.ok -and $m -eq 0); detail = "left=$($off.detail) marker=$m" }
    }

    # 4. no marker and a command that points elsewhere: an update install rewrites every key
    Test-Row '4 /UPDATE rewrites a stale key' {
        Remove-Marker
        $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Registry64')
        try {
            foreach ($path in $script:StaticKeys) {
                $k = $base.CreateSubKey("$path\command")
                try { $k.SetValue('', '"C:\nowhere.exe" --open-path "%1"') } finally { $k.Close() }
            }
        } finally { $base.Close() }
        # A missing shortcut and a foreign shortcut under the old name must both stay that way.
        Assert-OwnLink "$programs\Uninstaller.lnk"
        [IO.File]::Move("$programs\Uninstaller.lnk", 'C:\probe\removed.lnk')
        [IO.File]::Copy('C:\probe\x.lnk', "$programs\Uniinstaller.lnk", $false)
        $null = Invoke-Own $script:Setup @('/S', '/UPDATE')
        Assert-OwnProduct
        if (Test-Path -LiteralPath "$programs\Uninstaller.lnk") { throw 'update recreated a removed link' }
        if ((Get-FileHash -LiteralPath "$programs\Uniinstaller.lnk").Hash -ne $script:ControlLinkDigest) { throw 'foreign legacy link changed' }
        Test-KeysOn
    }

    # 5. the hand-off: the guest token is elevated, so both processes are at high integrity and use the "high" pipe name
    $script:handOff = $false
    Test-Row '5a missing runtime: one localized error and exit 3' { Test-MissingRuntime }
    $folder = Get-GuestWebViewFolder
    Test-Row '5 a second process hands its path to the first window' {
        $first = Start-WithWebView $folder { Start-First 'wmi' 90 }
        $server = $first.id
        $how = "wmi pid=$($first.id) session=$((Get-Process -Id $first.id -ErrorAction SilentlyContinue).SessionId) own session=$((Get-Process -Id $PID).SessionId) pipeAfter=$($first.secs)s"
        if ($null -eq $first.secs) {
            $diag = Get-HandOffDiag $first.id
            Stop-Process -Id $first.id -Force -ErrorAction SilentlyContinue
            Start-Sleep 3
            $second = Start-WithWebView $folder { Start-First 'start' 45 }
            $server = $second.id
            $how += "; start pid=$($second.id) pipeAfter=$($second.secs)s $(Get-PidWindows $second.id)"
            if ($null -eq $second.secs) {
                return [ordered]@{ ok = $false; detail = "no open pipe by either start method: $how; $diag" }
            }
            Step "own-menu the pipe came only with Start-Process; wmi diag: $diag"
        }
        if (-not (Wait-GuestWindow $server)) { throw "no frontend in serving process: $how" }
        $before = @(Get-Process -Name uniinstaller -ErrorAction SilentlyContinue).Count
        $r = Invoke-HandOff '"C:\probe\x.exe"'
        $after = @(Get-Process -Name uniinstaller -ErrorAction SilentlyContinue).Count
        $script:handOff = ($r.code -eq 0 -and $r.secs -lt 5 -and $after -eq $before)
        [ordered]@{ ok = $script:handOff; detail = "$how; exit=$($r.code) secs=$($r.secs) processes before=$before after=$after" }
    }
    Test-Row '5b the same with a Cyrillic file name' {
        if (-not $script:handOff) {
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
    Test-Row '6b install again, then a full uninstall removes the keys' {
        $null = Invoke-Own $script:Setup @('/S')
        Assert-OwnProduct
        $on = Test-KeysOn
        $null = Invoke-Own "$script:Dir\uninstall.exe" @('/S', "_?=$script:Dir")
        $off = Test-KeysOff -Uninstalled
        foreach ($control in "$programs\Uniinstaller.lnk","$desktop\Uninstaller.lnk") {
            if ((Get-FileHash -LiteralPath $control).Hash -ne $script:ControlLinkDigest) { throw "unrelated link changed: $control" }
        }
        $rest = @($script:Classes | Where-Object { $k = Open-Hkcu "Software\Classes\$_\shell"; $has = $k -and (@($k.GetSubKeyNames() | Where-Object { $_ -eq 'Uniinstaller' }).Count -gt 0); if ($k) { $k.Close() }; $has })
        [ordered]@{ ok = ($on.ok -and $off.ok -and $rest.Count -eq 0); detail = "on=$($on.ok) $($on.detail); left=$($off.detail); shellLeft=$($rest -join ',')" }
    }
    [ordered]@{ rows = $script:Rows } | ConvertTo-Json -Depth 5 | Set-Content "$out\own-menu.json" -Encoding UTF8
}
