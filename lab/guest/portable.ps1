# Portable copy scenario (scenario key portable, docs/portable.md, analyzer rule 45), dot-sourced by run.ps1 right after the guard checks. Keep this file ASCII-only.
# The release uniinstaller.exe and the lab's uni.exe are copied, with an empty marker file named "portable", into three folders of this disposable guest:
#   C:\PortShared\Uni                              inherits from C:\ (Authenticated Users may modify it): the location rule must refuse a grant of rights there;
#   C:\Users\WDAGUtilityAccount\PortPrivate\Uni    only SYSTEM, Administrators and the user: the rule must not refuse, and the GUI must make portable-data;
#   C:\Program Files\PortRO\Uni                    written by this elevated runner, read-only for the medium token: the GUI must refuse to start (read-only box).
# Every program under test runs with a medium-integrity, non-administrator token (uni-lab spawn-medium), the way a real user starts it. Output: portable.json
# (one row per step: name, ok, detail). Nothing here touches the host.

$script:ScenarioName = 'portable'
$script:Pids = @()
$script:Shared = 'C:\PortShared\Uni'
$script:Private = 'C:\Users\WDAGUtilityAccount\PortPrivate\Uni'
$script:RO = 'C:\Program Files\PortRO\Uni'

function New-Copy([string]$Dir) {
    New-Item $Dir -ItemType Directory -Force | Out-Null
    Copy-Item "$bin\uniinstaller-release.exe" "$Dir\uniinstaller.exe" -Force
    Copy-Item "$bin\uni.exe" "$Dir\uni.exe" -Force
    New-Item "$Dir\portable" -ItemType File -Force | Out-Null
}
# A program with the standard user's token; returns its process id (not waited for: a short program may be gone before it could be looked up).
function Start-Medium([string]$Exe, [string[]]$ArgList, [switch]$Window) {
    $mode = @(if ($Window) { '--window' })
    $o = (& "$bin\uni-lab.exe" spawn-medium @mode $Exe @ArgList) -join "`n" | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or -not $o.pid -or $o.elevated -ne $false -or $o.integrity -ne 8192) { throw 'could not start a non-elevated medium process' }
    if ($Window) { Step "portable window pid=$($o.pid) integrity=$($o.integrity) elevated=$($o.elevated)" }
    $script:Pids += [int]$o.pid
    return [int]$o.pid
}
function Test-Alive([int]$ProcId) { [bool](Get-Process -Id $ProcId -ErrorAction SilentlyContinue) }
# One command line of a medium-token cmd.exe, output and exit code to files (a restricted child has no console of ours).
function Invoke-MediumCmd([string]$Name, [string]$Line, [int]$Seconds = 90) {
    $cmd = "$bin\$Name.cmd"
    Set-Content $cmd "@echo off`r`n$Line > `"$out\$Name.txt`" 2>&1 < NUL`r`necho %ERRORLEVEL% > `"$out\$Name.code`"" -Encoding ascii
    Remove-Item "$out\$Name.code" -ErrorAction SilentlyContinue
    $procId = Start-Medium "$env:SystemRoot\System32\cmd.exe" @('/c', $cmd)
    $finished = $false
    for ($i = 0; $i -lt $Seconds -and -not $finished; $i++) { if (Test-Path "$out\$Name.code") { $finished = $true } else { Start-Sleep 1 } }
    if (-not $finished) { Stop-Process -Id $procId -Force -ErrorAction SilentlyContinue } else { Start-Sleep -Milliseconds 300 }
    $text = if (Test-Path "$out\$Name.txt") { (Get-Content "$out\$Name.txt" -Raw -ErrorAction SilentlyContinue) } else { '' }
    $code = if ($finished) { [int]((Get-Content "$out\$Name.code" -Raw).Trim()) } else { $null }
    [ordered]@{ finished = $finished; code = $code; text = [string]$text }
}

# The Windows Sandbox image gives Authenticated Users 0x1301bf (DELETE included) on the folder C:\ itself; a real Windows gives them only FILE_ADD_SUBDIRECTORY (0x4)
# there (measured on the owner's machine, docs/portable.md). The location rule is not loosened for the guest: this step puts the guest's C:\ DACL to the Windows
# default instead. SetFileSecurityW changes only that folder's DACL and never propagates to the tree (Set-Acl, icacls and SetNamedSecurityInfo do), and every other
# ACE (the AppContainer ACE, Administrators, SYSTEM, Users, all inherit-only ones) is kept as it is. The SDDL before and after goes to files.
function Set-RootDefaultDacl {
    if (-not ('LabSec.Native' -as [type])) {
        Add-Type -Namespace LabSec -Name Native -MemberDefinition '[DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode)] public static extern bool SetFileSecurityW(string file, uint info, byte[] sd);'
    }
    $before = (Get-Acl -LiteralPath 'C:\').GetSecurityDescriptorSddlForm('Access')
    Set-Content "$out\port-root-before.txt" $before -Encoding ascii
    $sd = New-Object Security.AccessControl.RawSecurityDescriptor ($before)
    $changed = 0
    foreach ($ace in $sd.DiscretionaryAcl) {
        if ($ace.SecurityIdentifier.Value -eq 'S-1-5-11' -and [int]$ace.AceFlags -eq 0 -and $ace.AccessMask -eq 0x1301bf) { $ace.AccessMask = 0x4; $changed++ }
    }
    if ($changed) {
        $bytes = New-Object byte[] $sd.BinaryLength
        $sd.GetBinaryForm($bytes, 0)
        if (-not [LabSec.Native]::SetFileSecurityW('C:\', 4, $bytes)) { throw "SetFileSecurityW failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }
    }
    $after = (Get-Acl -LiteralPath 'C:\').GetSecurityDescriptorSddlForm('Access')
    Set-Content "$out\port-root-after.txt" $after -Encoding ascii
    Step "portable C:\ DACL: $changed Authenticated Users ACE(s) changed; before $before; after $after"
    return [ordered]@{ changed = $changed; before = $before; after = $after }
}

function Invoke-Portable {
    $root = Set-RootDefaultDacl
    Test-Row '0a the guest C:\ DACL is the Windows default (Authenticated Users 0x4 on the folder itself)' {
        $left = @((New-Object Security.AccessControl.RawSecurityDescriptor ($root.after)).DiscretionaryAcl | Where-Object { $_.SecurityIdentifier.Value -eq 'S-1-5-11' -and [int]$_.AceFlags -eq 0 -and $_.AccessMask -eq 0x1301bf }).Count
        [ordered]@{ ok = ($left -eq 0); detail = "ACEs changed: $($root.changed); AU 0x1301bf ACEs left on C:\: $left; before=$($root.before); after=$($root.after)" }
    }
    New-Copy $script:Shared
    New-Copy $script:Private
    New-Copy $script:RO
    $log = Join-Path ([IO.Path]::GetTempPath()) 'uniinstaller-lab.log'
    Remove-Item $log -ErrorAction SilentlyContinue

    # a program for `uni uninstall --elevate` to be asked about: the per-user NSIS app of quiet-nsis
    $proc = Start-Process "$bin\labquiet.exe" -PassThru
    $null = Wait-Exit $proc 10 'install labquiet'
    $null = Lab 'port-apps.json' @('list')
    $app = @((Read-Json 'port-apps.json') | Where-Object { $_.displayName -eq 'Lab Quiet' })
    if ($app.Count -ne 1) { throw "expected one program named Lab Quiet, found $($app.Count)" }
    $id = $app[0].id

    # 0. what the location rule answers for each copy under the medium token (uni-lab location), with the security report of the path it names
    $script:Loc = @{}
    Test-Row '0 the location rule: shared folder is not private, the profile folder is' {
        foreach ($k in 'Shared', 'Private', 'RO') {
            $dir = (Get-Variable -Scope Script -Name $k).Value
            $r = Invoke-MediumCmd "port-loc-$k" "`"$bin\uni-lab.exe`" location `"$dir\uniinstaller.exe`""
            $j = $null; try { $j = $r.text | ConvertFrom-Json } catch { }
            $script:Loc[$k] = if ($j) { $j.location.kind } else { "unreadable: $($r.text.Trim())" }
            Step "portable location $k -> $($script:Loc[$k]) $(if ($j) { $j.location.path }) $(if ($j) { $j.report })"
        }
        [ordered]@{ ok = ($script:Loc['Shared'] -eq 'shared' -and $script:Loc['Private'] -eq 'private'); detail = "shared copy: $($script:Loc['Shared']); profile copy: $($script:Loc['Private']); read-only copy: $($script:Loc['RO']) (see progress.log and port-loc-*.txt)" }
    }

    # 1. a grant of rights from the shared folder is refused before any runas; the same command from the private folder is not stopped by the location rule
    Test-Row '1 shared folder: --elevate is refused with the location text' {
        $prep = Invoke-MediumCmd 'port-prep' "`"$script:Shared\uni.exe`" prepare `"$id`" --out `"$out\port-list.json`""
        if ($prep.code -ne 0) { return [ordered]@{ ok = $false; detail = "prepare exited $($prep.code): $($prep.text)" } }
        $before = @(Get-Process -Name uniinstaller, consent -ErrorAction SilentlyContinue).Count
        $r = Invoke-MediumCmd 'port-row1' "`"$script:Shared\uni.exe`" uninstall `"$id`" --seen `"$out\port-list.json`" --quiet --elevate"
        $after = @(Get-Process -Name uniinstaller, consent -ErrorAction SilentlyContinue).Count
        $said = $r.text -match 'copy the folder into your profile'
        [ordered]@{ ok = ($r.finished -and $said -and $r.code -ne 0 -and $after -eq $before); detail = "exit=$($r.code) location text=$said uniinstaller/consent processes before=$before after=$after; output: $($r.text.Trim())" }
    }
    Test-Row '1b private folder: the location rule does not refuse' {
        $r = Invoke-MediumCmd 'port-row1b' "`"$script:Private\uni.exe`" uninstall `"$id`" --seen `"$out\port-list.json`" --quiet --elevate" 120
        $said = $r.text -match 'copy the folder into your profile'
        [ordered]@{ ok = ($r.finished -and -not $said); detail = "exit=$($r.code) location text=$said; output: $($r.text.Trim())" }
    }
    # whatever row 1b started
    foreach ($n in 'uniinstaller', 'uni') { Get-Process -Name $n -ErrorAction SilentlyContinue | Where-Object { $_.Path -like 'C:\Port*' -or $_.Path -like 'C:\Users\WDAGUtilityAccount\PortPrivate\*' -or $_.Path -like 'C:\Program Files\PortRO\*' } | Stop-Process -Force -ErrorAction SilentlyContinue }

    # 2. The private copy starts as a normal user and reaches the UI with a private WebView2 profile.
    $script:WindowReady = $false
    Test-Row '2 private folder: the GUI creates portable-data' {
        $folder = Get-GuestWebViewFolder
        $procId = Start-WithWebView $folder { Start-Medium "$script:Private\uniinstaller.exe" @() -Window }
        try {
            $script:WindowReady = Wait-GuestWindow $procId
            $made = Test-Path "$script:Private\portable-data" -PathType Container
            $refused = @(Get-LabLog $procId | Where-Object { $_ -like '*portable refused*' }).Count
            [ordered]@{ ok = ($made -and $refused -eq 0); detail = "portable-data=$made refusals=$refused pid=$procId" }
        } finally { Stop-Process -Id $procId -Force -ErrorAction SilentlyContinue }
    }
    Test-Row '2b private folder: the page loaded and only the portable profile exists' {
        $profile = Test-Path "$script:Private\portable-data\webview\EBWebView" -PathType Container
        $local = Test-Path "$env:LOCALAPPDATA\io.github.takeshilp.uniinstaller"
        $roaming = Test-Path "$env:APPDATA\io.github.takeshilp.uniinstaller"
        [ordered]@{ ok = ($script:WindowReady -and $profile -and -not $local -and -not $roaming); detail = "window and app_info=$script:WindowReady EBWebView=$profile LocalAppData=$local AppData=$roaming" }
    }

    # 3. the GUI from the read-only folder refuses to start and leaves no portable-data
    Test-Row '3 read-only folder: the GUI refuses with the read-only box' {
        $procId = Start-Medium "$script:RO\uniinstaller.exe" @()
        $seen = $false
        for ($i = 0; $i -lt 30 -and -not $seen; $i++) { Start-Sleep 1; $seen = @(Get-LabLog $procId | Where-Object { $_ -like '*portable refused: readonly*' }).Count -gt 0 }
        $stuck = Test-Alive $procId   # the box waits for a click
        Stop-Process -Id $procId -Force -ErrorAction SilentlyContinue
        $made = Test-Path "$script:RO\portable-data"
        [ordered]@{ ok = ($seen -and -not $made); detail = "lab log line=$seen box still open=$stuck portable-data=$made" }
    }

    foreach ($id2 in $script:Pids) { Stop-Process -Id $id2 -Force -ErrorAction SilentlyContinue }
    [ordered]@{ rows = $script:Rows } | ConvertTo-Json -Depth 5 | Set-Content "$out\portable.json" -Encoding UTF8
}
