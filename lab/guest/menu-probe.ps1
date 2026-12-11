# Explorer menu probe (scenario key menuProbe, docs/explorer-menu.md S0), dot-sourced by run.ps1 right after the guard checks. Keep this file ASCII-only.
# It decides the key set of the "Remove with Uniinstaller" verb: which classes (exefile, lnkfile, Directory) show it once and not twice on .exe, .lnk and folders,
# and what %1 looks like for odd paths. It writes probe verbs under HKCU\Software\Classes of the disposable guest (never anything of the product) and reads the
# menu the way Explorer builds it (Shell.Application ... Verbs()), then runs ours with DoIt(). Output: menu-probe.json and probe-hits.txt in C:\out.

$script:ProbeRoot = 'C:\probe'
$script:Hits = "$out\probe-hits.txt"

function Clear-ProbeVerbs {
    $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Registry64')
    foreach ($c in 'exefile', 'lnkfile', 'Directory') { try { $base.DeleteSubKeyTree("Software\Classes\$c\shell\UniProbe", $false) } catch { } }
    $base.Close()
}
function Set-ProbeVerb([string]$Class, [string]$Variant, [string]$AppliesTo, [bool]$Single) {
    $base = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Registry64')
    $k = $base.CreateSubKey("Software\Classes\$Class\shell\UniProbe")
    $k.SetValue('', "UniProbe $Class")
    if ($Single) { $k.SetValue('MultiSelectModel', 'Single') }
    if ($AppliesTo) { $k.SetValue('AppliesTo', $AppliesTo) }
    $c = $k.CreateSubKey('command')
    # chcp 65001 makes cmd write the redirected text as UTF-8, so Cyrillic and emoji names survive into the file.
    $c.SetValue('', "cmd.exe /c chcp 65001>nul & echo HIT $Variant $Class `"%1`">>$script:Hits")
    $c.Close(); $k.Close(); $base.Close()
}
function Get-Hits { if (Test-Path $script:Hits) { @(Get-Content -LiteralPath $script:Hits -Encoding UTF8) } else { @() } }

# Runs every probe verb of one menu and returns what it saw: names of ours, all names, and the line each one wrote.
function Test-Menu($Verbs) {
    $all = @(); $ours = @(); $hits = @()
    foreach ($v in $Verbs) {
        $all += [string]$v.Name
        if ($v.Name -like '*UniProbe*') {
            $ours += [string]$v.Name
            $before = (Get-Hits).Count
            $v.DoIt()
            for ($i = 0; $i -lt 40 -and (Get-Hits).Count -le $before; $i++) { Start-Sleep -Milliseconds 250 }
            $hits += @((Get-Hits) | Select-Object -Skip $before)
        }
    }
    [ordered]@{ count = $ours.Count; ours = $ours; hits = $hits; all = $all }
}
function Get-ProbeItems($Shell) {
    $r = [ordered]@{}
    $r['exe'] = $Shell.Namespace($script:ProbeRoot).ParseName('x.exe')
    $r['lnk'] = $Shell.Namespace($script:ProbeRoot).ParseName('x.lnk')
    $r['dir'] = $Shell.Namespace($script:ProbeRoot).ParseName('fold')
    $r['cyrExe'] = $Shell.Namespace($script:ProbeRoot).ParseName($script:CyrExe)
    $r['emojiDir'] = $Shell.Namespace($script:ProbeRoot).ParseName($script:EmojiDir)
    $r['longDir'] = try { $Shell.Namespace($script:LongParent).ParseName($script:LongLeaf) } catch { $null }
    if ($script:ShortDir) { $r['shortDir'] = $Shell.Namespace($script:ShortDir).Self }
    # An item the shell cannot parse (a path it cannot open) is left out and shows as missing in the table, not as a failed run.
    foreach ($k in @($r.Keys)) { if ($null -eq $r[$k]) { $r.Remove($k) } }
    $r
}

function Invoke-MenuProbe {
    New-Item $script:ProbeRoot -ItemType Directory -Force | Out-Null
    Remove-Item -LiteralPath $script:Hits -Force -ErrorAction SilentlyContinue
    $info = [ordered]@{ fsutil8dot3 = ((& fsutil.exe 8dot3name query C: 2>&1) -join ' ') }
    try { & fsutil.exe 8dot3name set C: 0 | Out-Null } catch { }   # 8.3 names on, so the short-name case exists (volume-level: applies to folders made next)
    Copy-Item "$env:SystemRoot\System32\whoami.exe" "$script:ProbeRoot\x.exe"
    $ws = New-Object -ComObject WScript.Shell
    $lnk = $ws.CreateShortcut("$script:ProbeRoot\x.lnk"); $lnk.TargetPath = "$script:ProbeRoot\x.exe"; $lnk.Save()
    New-Item "$script:ProbeRoot\fold" -ItemType Directory -Force | Out-Null
    $script:CyrExe = ([string][char]0x0416) + ([string][char]0x0443) + 'k-' + ([string][char]0x0444) + ([string][char]0x0430) + ([string][char]0x0439) + ([string][char]0x043B) + '.exe'
    Copy-Item "$script:ProbeRoot\x.exe" "$script:ProbeRoot\$script:CyrExe"
    $script:EmojiDir = 'emoji-' + [char]::ConvertFromUtf32(0x1F600)
    New-Item "$script:ProbeRoot\$script:EmojiDir" -ItemType Directory -Force | Out-Null
    # A folder whose full path is over 260 characters: its parent stays under, so the shell can still enumerate it.
    $script:LongParent = $script:ProbeRoot + ('\' + ('p' * 50)) * 4
    $script:LongLeaf = 'leaf-' + ('q' * 55)
    New-Item ('\\?\' + $script:LongParent + '\' + $script:LongLeaf) -ItemType Directory -Force | Out-Null
    $info['longPathLength'] = ($script:LongParent + '\' + $script:LongLeaf).Length
    New-Item "$script:ProbeRoot\Long Folder Name" -ItemType Directory -Force | Out-Null
    $script:ShortDir = $null
    try {
        $sp = (New-Object -ComObject Scripting.FileSystemObject).GetFolder("$script:ProbeRoot\Long Folder Name").ShortPath
        $info['shortPath'] = $sp
        if ($sp -ne "$script:ProbeRoot\Long Folder Name") { $script:ShortDir = $sp }
    } catch { $info['shortPath'] = "error: $($_.Exception.Message)" }
    New-Item "$script:ProbeRoot\multi" -ItemType Directory -Force | Out-Null
    Copy-Item "$script:ProbeRoot\x.exe" "$script:ProbeRoot\multi\m1.exe"; Copy-Item "$script:ProbeRoot\x.exe" "$script:ProbeRoot\multi\m2.exe"
    Step 'probe files made'

    $shell = New-Object -ComObject Shell.Application
    Clear-ProbeVerbs
    $baseline = [ordered]@{}
    foreach ($e in (Get-ProbeItems $shell).GetEnumerator()) {
        $baseline[$e.Key] = @($e.Value.Verbs() | ForEach-Object { [string]$_.Name })
        $info["path-$($e.Key)"] = [string]$e.Value.Path
    }
    # Existing keys of the real classes (read only), for the docs.
    $hkcr = [Microsoft.Win32.Registry]::ClassesRoot
    foreach ($c in 'exefile', 'lnkfile', 'Directory') {
        $k = $hkcr.OpenSubKey("$c\shell")
        $info["shell-$c"] = if ($k) { @($k.GetSubKeyNames()) -join ',' } else { 'none' }
        if ($k) { $k.Close() }
    }
    Step 'probe baseline'

    $variants = @(
        @{ name = 'a';  classes = @('exefile', 'lnkfile', 'Directory'); exeApplies = $null },
        @{ name = 'b1'; classes = @('exefile', 'lnkfile', 'Directory'); exeApplies = 'System.ItemType:<>".lnk"' },
        @{ name = 'b2'; classes = @('exefile', 'lnkfile', 'Directory'); exeApplies = 'NOT System.FileExtension:=".lnk"' },
        @{ name = 'c';  classes = @('exefile', 'Directory'); exeApplies = $null }
    )
    $results = @()
    foreach ($v in $variants) {
        Clear-ProbeVerbs
        foreach ($c in $v.classes) { Set-ProbeVerb $c $v.name $(if ($c -eq 'exefile') { $v.exeApplies } else { $null }) $true }
        $rows = [ordered]@{}
        foreach ($e in (Get-ProbeItems $shell).GetEnumerator()) {
            $rows[$e.Key] = Test-Menu $e.Value.Verbs()
        }
        $results += [ordered]@{ name = $v.name; classes = $v.classes; exeApplies = $v.exeApplies; items = $rows }
        Step "probe variant $($v.name)"
    }

    # Several items selected: FolderItems.Verbs() is the menu of the whole selection. With and without MultiSelectModel=Single.
    $multi = [ordered]@{}
    foreach ($single in $true, $false) {
        Clear-ProbeVerbs
        Set-ProbeVerb 'exefile' "multi-$single" $null $single
        $multi["single=$single"] = Test-Menu ($shell.Namespace("$script:ProbeRoot\multi").Items().Verbs())
    }
    Clear-ProbeVerbs

    # The choice: the first variant with exactly one item on .exe, .lnk and folder, the .lnk one getting the shortcut's own path (not the target); else the first with one each.
    $chosen = $null; $why = 'none'
    foreach ($r in $results) {
        $i = $r['items']
        $one = ($i['exe']['count'] -eq 1) -and ($i['lnk']['count'] -eq 1) -and ($i['dir']['count'] -eq 1)
        $lnkOk = $one -and (@($i['lnk']['hits']) -join ' ') -match 'x\.lnk'
        if ($lnkOk) { $chosen = $r['name']; $why = 'one item each, .lnk gets its own path'; break }
        if ($one -and -not $chosen) { $chosen = $r['name']; $why = 'one item each, .lnk path is the target' }
    }
    [ordered]@{ info = $info; baseline = $baseline; variants = $results; multi = $multi; chosen = $chosen; why = $why } |
        ConvertTo-Json -Depth 8 | Set-Content "$out\menu-probe.json" -Encoding UTF8
    Step "probe done, chosen $chosen ($why)"
}
