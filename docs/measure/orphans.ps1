# measure-orphans.ps1 - roadmap 3j "Leftovers with no program", read-only measurement.
# Lists the folders in Program Files, Program Files (x86), ProgramData, Roaming, Local, Local\Programs and LocalLow that no listed
# program anchors, with every exclusion as a column, so the owner can label each remaining row.
# READ ONLY: it reads the registry, the file system, the task scheduler, WMI and the process list. It writes nothing but the -out CSV.
# It never runs, opens for writing, moves or deletes anything it finds. Never use Test-Path or Split-Path on registry text here:
# they throw on malformed strings ("path contains invalid characters"); every disk check goes through Exists-* below.
# Windows PowerShell 5.1, ASCII only. Usage:
#   powershell -NoProfile -ExecutionPolicy Bypass -File measure-orphans.ps1 -out C:\temp\orphans.csv
param(
  [Parameter(Mandatory = $true)][string]$out,
  [int]$days = 30,
  [int]$maxEntries = 200000,
  [int]$maxSeconds = 20,
  [switch]$walkAll,
  [switch]$noVendor
)
$ErrorActionPreference = 'SilentlyContinue'
# The output: its folder must exist and the file must not (never overwrite anything).
$outFull = ''; try { $outFull = [IO.Path]::GetFullPath($out) } catch {}
if (-not $outFull -or -not [IO.Directory]::Exists([IO.Path]::GetDirectoryName($outFull))) { Write-Host "the folder of -out does not exist: $out"; exit 2 }
if ([IO.File]::Exists($outFull) -or [IO.Directory]::Exists($outFull)) { Write-Host "-out already exists, pick a new name: $out"; exit 2 }
$out = $outFull
$sw = [Diagnostics.Stopwatch]::StartNew()
$meta = New-Object System.Collections.Generic.List[object]
function Meta([string]$k, $v) { $meta.Add([pscustomobject]@{ root = $k; path = [string]$v }) }
function Lap([string]$what) { Meta "ms:$what" $sw.ElapsedMilliseconds; $sw.Restart() }
# A place that could not be read whole makes the run incomplete (the product then shows no "program removed" and no "no trace" rows).
$script:incomplete = New-Object System.Collections.Generic.List[string]
function Place-Failed([string]$place, [string]$why) { $script:incomplete.Add($place); Meta "error:$place" $why }

# ---------- safe helpers (never throw on malformed text) ----------
# Probe: 1 = exists, 0 = not found, 2 = unknown (denied, malformed, any other error). Only 0 makes a reference dead.
$script:probeUnknown = 0
function Probe([string]$p) {
  if (-not $p -or $p.IndexOf('\..') -ge 0 -or $p.StartsWith('\\')) { $script:probeUnknown++; return 2 }
  try { $null = [IO.File]::GetAttributes($p); return 1 }
  catch [IO.FileNotFoundException] { }
  catch [IO.DirectoryNotFoundException] { }
  catch { $script:probeUnknown++; return 2 }
  # Not found: an existing link on the way means the product's component walk would not follow it, so it is unknown, not dead.
  $q = $p
  while ($true) {
    $i = $q.LastIndexOf('\'); if ($i -le 2) { break }
    $q = $q.Substring(0, $i)
    try { $a = [IO.File]::GetAttributes($q); if ($a -band [IO.FileAttributes]::ReparsePoint) { $script:probeUnknown++; return 2 }; break } catch {}
  }
  return 0
}
function Exists-File([string]$p) { try { return [IO.File]::Exists($p) } catch { return $false } }
function Exists-Dir([string]$p) { try { return [IO.Directory]::Exists($p) } catch { return $false } }
function Exists-Any([string]$p) { (Probe $p) -ne 0 }
# CSV cells: no control or bidi characters, and no leading = + - @ (a spreadsheet would run it as a formula).
function Cell($v) {
  if ($null -eq $v -or -not ($v -is [string])) { return $v }
  $s = [regex]::Replace($v, '[\p{Cc}\u200E\u200F\u061C\u202A-\u202E\u2066-\u2069]', ' ')
  if ($s.Length -gt 0 -and '=+-@'.IndexOf($s[0]) -ge 0) { $s = "'" + $s }
  return $s
}
function Norm([string]$p) {
  if (-not $p) { return '' }
  $t = $p.Trim().Trim('"').Trim().ToLowerInvariant().Replace('/', '\')
  if ($t.StartsWith('\\?\')) { $t = $t.Substring(4) } elseif ($t.StartsWith('\??\')) { $t = $t.Substring(4) }
  while ($t.Length -gt 3 -and $t.EndsWith('\')) { $t = $t.Substring(0, $t.Length - 1) }
  return $t
}
function Parent-Of([string]$p) { $i = $p.LastIndexOf('\'); if ($i -le 2) { return $null }; return $p.Substring(0, $i) }
function Expand([string]$s) { if ($s -and $s.IndexOf('%') -ge 0) { try { return [Environment]::ExpandEnvironmentVariables($s) } catch { return $s } }; return $s }
function Reg-Text($k, [string]$name) {
  try {
    $v = $k.GetValue($name)
    if ($null -eq $v) { return $null }
    if ($v -is [string]) { return $v }
    if ($v -is [string[]]) { return ($v -join "`n") }
  } catch {}
  return $null
}
function Open-Base($hive, $view) { [Microsoft.Win32.RegistryKey]::OpenBaseKey($hive, $view) }
$HKLM = [Microsoft.Win32.RegistryHive]::LocalMachine; $HKCU = [Microsoft.Win32.RegistryHive]::CurrentUser; $HKU = [Microsoft.Win32.RegistryHive]::Users
$V64 = [Microsoft.Win32.RegistryView]::Registry64; $V32 = [Microsoft.Win32.RegistryView]::Registry32
function Sub($base, [string]$path) { try { return $base.OpenSubKey($path, $false) } catch { $script:denied++; return $null } }
function Subkeys($k) { try { return $k.GetSubKeyNames() } catch { $script:denied++; return @() } }
function ValueNames($k) { try { return $k.GetValueNames() } catch { return @() } }
$script:denied = 0

# ---------- roots ----------
$local = $env:LOCALAPPDATA
$rootList = @(
  @('PF', $env:ProgramW6432), @('PF86', ${env:ProgramFiles(x86)}), @('PD', $env:ProgramData), @('RO', $env:APPDATA),
  @('LO', $local), @('LP', (Join-Path $local 'Programs')), @('LL', (Join-Path $env:USERPROFILE 'AppData\LocalLow')))
if (-not $env:ProgramW6432) { $rootList[0][1] = $env:ProgramFiles }
$fso = New-Object -ComObject Scripting.FileSystemObject
$roots = @()
$rootForms = @()
$formSeen = @{}
function Add-Form([string]$key, [string]$p) {
  $p = Norm $p; if (-not $p -or $p.Length -lt 4) { return }
  $f = "$p\"; if ($formSeen.ContainsKey($f)) { return }; $formSeen[$f] = $true
  $script:rootForms += [pscustomobject]@{ key = $key; form = $f }
  try { $sp = Norm ($fso.GetFolder($p).ShortPath); if ($sp -and -not $formSeen.ContainsKey("$sp\")) { $formSeen["$sp\"] = $true; $script:rootForms += [pscustomobject]@{ key = $key; form = "$sp\" } } } catch {}
}
foreach ($r in $rootList) {
  $p = Norm $r[1]
  if (-not $p -or -not (Exists-Dir $p)) { continue }
  $roots += [pscustomobject]@{ key = $r[0]; path = $p }
  Add-Form $r[0] $p
  # The canonical form when the root itself is a link (a moved ProgramData or profile).
  try { $it = Get-Item -LiteralPath $p -Force -ErrorAction Stop; if ($it.Attributes -band [IO.FileAttributes]::ReparsePoint) { foreach ($t in @($it.Target)) { Add-Form $r[0] $t } } } catch {}
}
# Every other spelling a reference may use for a root: the raw known folders, environment values, the registry's ProgramFilesDir values and the
# legacy aliases Windows keeps as junctions (All Users, Application Data, Local Settings, Documents and Settings).
$prof = Norm $env:USERPROFILE; $user = [IO.Path]::GetFileName($prof); $sysDrive = Norm $env:SystemDrive
$aliases = @(
  @('PF', [Environment]::GetFolderPath('ProgramFiles')), @('PF', $env:ProgramFiles), @('PF', $env:ProgramW6432),
  @('PF86', [Environment]::GetFolderPath('ProgramFilesX86')), @('PF86', ${env:ProgramFiles(x86)}),
  @('PD', [Environment]::GetFolderPath('CommonApplicationData')), @('PD', $env:ALLUSERSPROFILE), @('PD', "$sysDrive\users\all users"),
  @('PD', "$sysDrive\documents and settings\all users\application data"), @('PD', "$sysDrive\documents and settings\all users"),
  @('RO', [Environment]::GetFolderPath('ApplicationData')), @('RO', "$prof\application data"), @('RO', "$sysDrive\documents and settings\$user\application data"),
  @('LO', [Environment]::GetFolderPath('LocalApplicationData')), @('LO', "$prof\local settings\application data"), @('LO', "$prof\local settings"),
  @('LO', "$sysDrive\documents and settings\$user\local settings\application data"), @('LO', "$sysDrive\documents and settings\$user\local settings"),
  @('LP', "$prof\local settings\programs"), @('LP', "$prof\local settings\application data\programs"))
$cv = $null; try { $cv = [Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::LocalMachine, [Microsoft.Win32.RegistryView]::Registry64).OpenSubKey('SOFTWARE\Microsoft\Windows\CurrentVersion') } catch {}
if ($cv) { foreach ($v in @(@('PF', 'ProgramFilesDir'), @('PF', 'ProgramW6432Dir'), @('PF86', 'ProgramFilesDir (x86)'))) { try { $aliases += , @($v[0], [string]$cv.GetValue($v[1])) } catch {} } }
foreach ($a in $aliases) { if (($roots | Where-Object key -eq $a[0])) { Add-Form $a[0] $a[1] } }
# Longest first so Local\Programs wins over Local.
$rootForms = @($rootForms | Sort-Object { $_.form.Length } -Descending)
foreach ($r in $roots) { Meta "root:$($r.key)" $r.path }
Meta 'count:rootForms' $rootForms.Count
foreach ($f in $rootForms) { Meta "form:$($f.key)" $f.form }

# Protected trees and roots (docs/safety.md), lower-case full paths. A candidate equal to or inside one is skipped.
$pf = ($roots | Where-Object key -eq 'PF').path; $pf86 = ($roots | Where-Object key -eq 'PF86').path
$pd = ($roots | Where-Object key -eq 'PD').path; $ro = ($roots | Where-Object key -eq 'RO').path; $lo = ($roots | Where-Object key -eq 'LO').path
$protected = @(
  "$pf\common files", "$pf86\common files", "$pf\windowsapps", "$pf\modifiablewindowsapps", "$pd\microsoft", "$pd\package cache",
  "$ro\microsoft", "$lo\microsoft", "$lo\packages", "$lo\package cache", "$lo\temp", "$lo\uniinstaller-data", (Norm $env:TEMP)) | Where-Object { $_ }

# Windows, driver and runtime folders by name per root (seed list; extended from real machines).
$allow = @{
  'PF'   = @('windows defender', 'windows defender advanced threat protection', 'windows mail', 'windows media player', 'windows multimedia platform',
             'windows nt', 'windows photo viewer', 'windows portable devices', 'windows security', 'windows sidebar', 'windowspowershell',
             'internet explorer', 'microsoft update health tools', 'reference assemblies', 'uninstall information', 'msbuild', 'dotnet',
             'windows kits', 'microsoft.net', 'packages', 'microsoft', 'windows journal', 'windows media components')
  'PF86' = @('windows defender', 'windows mail', 'windows media player', 'windows multimedia platform', 'windows nt', 'windows photo viewer',
             'windows portable devices', 'windows sidebar', 'windowspowershell', 'internet explorer', 'reference assemblies', 'msbuild',
             'microsoft.net', 'windows kits', 'microsoft sdks', 'dotnet', 'microsoft', 'installshield installation information', 'windows journal')
  'PD'   = @('packages', 'regid.1991-06.com.microsoft', 'ssh', 'usoprivate', 'usoshared', 'softwaredistribution', 'comms', 'windowsholographicdevices',
             'desktop.ini', 'device stage', 'mozilla-1de4eec8-1241-4177-a864-e594e8d1fb38', 'appv', 'dbg', 'intel', 'amd', 'nvidia',
             'nvidia corporation', 'oracle', 'sun', 'templates', 'start menu', 'application data', 'documents', 'desktop', 'favorites')
  'RO'   = @('adobe', 'sun', 'oracle', 'nvidia', 'intel', 'amd')
  'LO'   = @('d3dscache', 'connecteddevicesplatform', 'placeholdertilelogofolder', 'publishers', 'crashdumps', 'virtualstore', 'comms', 'peerdistrepub',
             'nvidia', 'nvidia corporation', 'amd', 'intel', 'history', 'temporary internet files', 'application data', 'elevateddiagnostics',
             'fontcache', 'squirreltemp', 'cef', 'gdipfontcache')
  'LP'   = @('common')
  'LL'   = @('microsoft', 'sun', 'oracle', 'temp')
}

# ---------- reference index ----------
# key "ROOT|child" or "ROOT|child|grandchild" (lower case) -> @{ live = @{src = sample}; dead = @{src = sample} }
$idx = @{}
$anch = @{}       # same keys -> program names that anchor them
$anchExact = @{}  # keys an anchor names exactly (the folder itself)
$stopChars = [char[]]@('\', '"', ';', '|', "`n", "`r", "`t", ',', '<', '>', '*', '?')
function Add-Key($table, [string]$key, [string]$src, [string]$place, [bool]$live) {
  $e = $table[$key]
  if (-not $e) { $e = @{ live = @{}; dead = @{} }; $table[$key] = $e }
  $bucket = if ($live) { $e.live } else { $e.dead }
  if (-not $bucket.ContainsKey($src)) { $bucket[$src] = $place }
}
# Every name a component can stand for when the text is not quoted: "foo bar /s" -> "foo bar /s", "foo bar", "foo".
# Capped at 16 names (hostile text: a component of many spaces); the cut is counted.
function Comp-Names([string]$c) {
  $c = $c.TrimEnd(' ', '.')
  $list = New-Object System.Collections.Generic.List[string]
  if (-not $c) { return $list }
  $list.Add($c)
  $i = $c.LastIndexOf(' ')
  while ($i -gt 0) {
    if ($list.Count -ge 16) { $script:prefixCut++; break }
    $s = $c.Substring(0, $i).TrimEnd(' ', '.'); if ($s) { $list.Add($s) }; $i = $c.LastIndexOf(' ', $i - 1)
  }
  return $list
}
$script:texts = 0; $script:tooLong = 0; $script:hits = 0; $script:prefixCut = 0; $script:occCut = 0
$quoteStop = [char[]]@('\', '"', "`n", "`r")
function Is-Live([string]$t, [int]$at) {
  $end = $t.IndexOfAny([char[]]@('"', ';', '|', "`n", "`r", ','), $at); if ($end -lt 0) { $end = $t.Length }
  $tok = $t.Substring($at, $end - $at).TrimEnd()
  while ($tok) {
    if (Exists-Any $tok) { return $true }
    $sp = $tok.LastIndexOf(' '); if ($sp -le 3) { break }
    $tok = $tok.Substring(0, $sp).TrimEnd()
  }
  return $false
}
# Finds every path into a root in $text and records the root's child (and grandchild) as referenced by $src.
function Index-Text([string]$text, [string]$src, [string]$place, $table, [bool]$checkLive, [bool]$exactAnchor) {
  if (-not $text) { return }
  $script:texts++
  if ($text.Length -gt 65536) { $script:tooLong++; return }
  $t = (Expand $text).ToLowerInvariant().Replace('/', '\')
  while ($t.IndexOf('\\') -ge 0) { $t = $t.Replace('\\', '\') }
  if ($t.IndexOf(':\') -lt 0) { return }
  $occ = 0
  foreach ($rf in $rootForms) {
    $from = 0
    while ($from -lt $t.Length) {
      $i = $t.IndexOf($rf.form, $from, [StringComparison]::Ordinal)
      if ($i -lt 0) { break }
      $from = $i + $rf.form.Length
      if ($i -gt 0 -and [char]::IsLetterOrDigit($t[$i - 1])) { continue }
      # Local\Programs is its own root: skip a Local match that is really Local\Programs.
      if ($rf.key -eq 'LO' -and $t.Substring($from).StartsWith('programs\')) { continue }
      # At most 32 occurrences per text (hostile text: thousands of paths in one value); the cut is counted.
      $occ++; if ($occ -gt 32) { $script:occCut++; return }
      $e = $t.IndexOfAny($stopChars, $from); if ($e -lt 0) { $e = $t.Length }
      $c1 = $t.Substring($from, $e - $from)
      if (-not $c1.Trim()) { continue }
      $script:hits++
      $live = $true
      if ($checkLive) { $live = Is-Live $t $i }
      $ended = ($e -ge $t.Length) -or ($t[$e] -ne '\')
      # Inside quotes a folder name may hold , ; and spaces: register the quoted component whole as well.
      $names = @(Comp-Names $c1)
      if ($i -gt 0 -and $t[$i - 1] -eq '"') {
        $eq = $t.IndexOfAny($quoteStop, $from); if ($eq -lt 0) { $eq = $t.Length }
        $cq = $t.Substring($from, $eq - $from).TrimEnd(' ', '.')
        if ($cq -and $cq -ne $c1) { $names += $cq; if ($eq -lt $t.Length -and $t[$eq] -eq '\') { $ended = $false } }
      }
      foreach ($n in $names) {
        $k1 = "$($rf.key)|$n"
        Add-Key $table $k1 $src $place $live
        if ($exactAnchor -and $ended) { $anchExact[$k1] = $true }
      }
      if (-not $ended) {
        $f2 = $e + 1
        $e2 = $t.IndexOfAny($stopChars, $f2); if ($e2 -lt 0) { $e2 = $t.Length }
        $c2 = $t.Substring($f2, $e2 - $f2)
        $ended2 = ($e2 -ge $t.Length) -or ($t[$e2] -ne '\')
        if ($c2.Trim()) {
          foreach ($n2 in (Comp-Names $c2)) {
            $k2 = "$($rf.key)|$($c1.TrimEnd(' ', '.'))|$n2"
            Add-Key $table $k2 $src $place $live
            if ($exactAnchor -and $ended2) { $anchExact[$k2] = $true }
          }
        }
      }
    }
  }
}
function Ref([string]$text, [string]$src, [string]$place) { Index-Text $text $src $place $idx $true $false }
function RefNoLive([string]$text, [string]$src, [string]$place) { Index-Text $text $src $place $idx $false $false }

# ---------- name rules (scan::name_variants, publisher_variants) ----------
$stopNames = @('app', 'application', 'program', 'programs', 'setup', 'tools', 'update', 'updater', 'common', 'shared', 'runtime', 'driver', 'drivers',
  'microsoft', 'windows', 'data', 'temp', 'cache', 'user', 'users', 'documents', 'desktop', 'system')
function Usable([string]$s) { $s -and $s.Length -ge 3 -and -not ($stopNames -contains $s.ToLowerInvariant()) -and $s.IndexOfAny([char[]]'\/:*?"<>|') -lt 0 -and -not $s.EndsWith('.') -and -not $s.EndsWith(' ') }
function Name-Variants([string]$d) {
  $full = $d.Trim(); $s = $full
  while ($true) {
    $t = $s.TrimEnd()
    if ($t.EndsWith(')') -and $t.LastIndexOf('(') -ge 0) { $s = $t.Substring(0, $t.LastIndexOf('(')); continue }
    $sp = $t.LastIndexOf(' ')
    if ($sp -gt 0) {
      $last = $t.Substring($sp + 1).ToLowerInvariant(); $v = $last.TrimStart('v')
      if (($v -match '^[0-9][0-9.]*$') -or (@('x64', 'x86', '64-bit', '32-bit', 'amd64') -contains $last)) { $s = $t.Substring(0, $sp); continue }
    }
    $s = $t; break
  }
  @($full, $s) | Where-Object { Usable $_ } | Select-Object -Unique
}
function Publisher-Variants([string]$p) {
  if (-not $p) { return @() }
  $full = $p.Trim(); $low = $full.ToLowerInvariant(); $out = @($full)
  foreach ($suf in @(', inc.', ' inc.', ' llc', ' ltd.', ' gmbh', ' corporation', ' corp.')) {
    if ($low.EndsWith($suf)) { $out += $full.Substring(0, $full.Length - $suf.Length).TrimEnd(',').Trim() }
  }
  $out | Where-Object { Usable $_ } | Select-Object -Unique
}
function Squash-Name([string]$s) { ($s.ToLowerInvariant() -replace '[^\p{L}\p{Nd}]', '') }
function Tokens([string]$s) { @(([regex]::Split($s.ToLowerInvariant(), '[^\p{L}\p{Nd}]+')) | Where-Object { $_.Length -ge 3 -and -not ($stopNames -contains $_) }) }

# ---------- 1. listed programs: anchors (scan::anchors_of) ----------
$appDataRoots = @($ro, $lo, (Norm (Join-Path $env:USERPROFILE 'AppData\LocalLow')), $pd) | Where-Object { $_ }
$programs = New-Object System.Collections.Generic.List[object]
$script:hints = New-Object System.Collections.Generic.List[object]
function Exe-Of([string]$cmd) {
  if (-not $cmd) { return $null }
  $s = (Expand $cmd).Trim()
  if ($s.StartsWith('"')) { $e = $s.IndexOf('"', 1); if ($e -lt 0) { return $null }; return $s.Substring(1, $e - 1) }
  if ($s.ToLowerInvariant().StartsWith('msiexec')) { return $null }
  $parts = $s.Split(' ')
  for ($i = $parts.Count; $i -ge 1; $i--) { $p = ($parts[0..($i - 1)] -join ' '); if (Exists-File $p) { return $p } }
  return $parts[0]
}
function Icon-Of([string]$icon) {
  if (-not $icon) { return $null }
  $s = (Expand $icon).Trim().Trim('"')
  $c = $s.LastIndexOf(','); if ($c -gt 2) { $s = $s.Substring(0, $c) }
  return $s.Trim().Trim('"')
}
# Squashed names of listed programs and the leaves of their folders: a gone run record that names one of them is that program moved or renamed.
$script:listedSquash = @{}
$exeSkip = '^(unins.*|uninstall.*|setup.*|update.*|updater.*|crashpad.*|crashreport.*|helper.*|elevate.*|notification_helper)$'
function Add-Program([string]$name, [string]$publisher, [string[]]$paths, [string]$kind) {
  $programs.Add([pscustomobject]@{ name = $name; publisher = $publisher; kind = $kind })
  foreach ($p in $paths) { if ($p) { Index-Text (Norm $p) "prog" $name $anch $false $true } }
  $loc = Norm $paths[0]
  if ($loc -and $loc.Length -gt 3) {
    $leaf = Squash-Name ([IO.Path]::GetFileName($loc)); if ($leaf.Length -ge 3) { $script:listedSquash[$leaf] = $name }
    # The program's top-level exe names: Roaming\vlc is VLC's even when VLC's folder is "VideoLAN\VLC".
    $exes = @(); try { $exes = [IO.Directory]::GetFiles($loc, '*.exe') } catch {}
    foreach ($x in ($exes | Select-Object -First 64)) {
      $b = [IO.Path]::GetFileNameWithoutExtension($x).ToLowerInvariant()
      if ($b -notmatch $exeSkip) { $sb = Squash-Name $b; if ($sb.Length -ge 3) { $script:hints.Add(@($sb, "exe:$b.exe ($name)", @())) } }
    }
  }
  $pvs = @(Publisher-Variants $publisher)
  foreach ($n in (Name-Variants $name)) {
    $sq = Squash-Name $n; if ($sq.Length -ge 3) { $script:listedSquash[$sq] = $name }
    $script:hints.Add(@((Squash-Name $n), "prog:$name", (Tokens $n)))
    foreach ($r in $appDataRoots) {
      $d = "$r\$n"; if (Exists-Dir $d) { Index-Text (Norm $d) "data" $name $anch $false $true }
      foreach ($pv in $pvs) { $d2 = "$r\$pv\$n"; if (Exists-Dir $d2) { Index-Text (Norm $d2) "data" $name $anch $false $true } }
    }
  }
  foreach ($pv in $pvs) { $script:hints.Add(@((Squash-Name $pv), "pub:$publisher ($name)", (Tokens $pv))) }
}
$win = Norm $env:windir
$uninstRoots = @(@($HKLM, $V64, 'HKLM64'), @($HKLM, $V32, 'HKLM32'), @($HKCU, $V64, 'HKCU'))
$listed = 0; $unlisted = 0
foreach ($r in $uninstRoots) {
  $base = Open-Base $r[0] $r[1]
  $u = Sub $base 'SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall'
  if (-not $u) { continue }
  foreach ($n in (Subkeys $u)) {
    $k = Sub $u $n; if (-not $k) { continue }
    $dn = [string](Reg-Text $k 'DisplayName')
    $rt = ([string](Reg-Text $k 'ReleaseType')).Trim().ToLowerInvariant()
    $isListed = $dn.Trim() -and -not (Reg-Text $k 'ParentKeyName') -and -not (@('update', 'hotfix', 'security update') -contains $rt)
    $loc = Reg-Text $k 'InstallLocation'; $us = Reg-Text $k 'UninstallString'; $ic = Reg-Text $k 'DisplayIcon'
    if ($isListed) {
      $listed++
      $exe = Exe-Of $us; $icon = Icon-Of $ic
      $paths = @($loc, $exe, $icon)
      if (-not ([string]$loc).Trim() -and $exe -and $icon) {
        $pe = Parent-Of (Norm $exe); $pi = Parent-Of (Norm $icon)
        if ($pe -and $pe -eq $pi -and -not $pe.StartsWith($win)) { $paths += $pe }
      }
      Add-Program $dn.Trim() ([string](Reg-Text $k 'Publisher')) $paths 'reg'
    } else { $unlisted++ }
    # Every Uninstall key's text is a reference (nameless entries, updates, children): force::check rule 8.
    foreach ($v in @('InstallLocation', 'UninstallString', 'QuietUninstallString', 'DisplayIcon', 'ModifyPath', 'InstallSource')) {
      $tx = Reg-Text $k $v; if ($tx) { if ($v -eq 'InstallSource') { Ref $tx 'installSource' "$($r[2])\$n" } else { Ref $tx 'uninstall' "$($r[2])\$n" } }
    }
  }
}
Meta 'count:listedEntries' $listed
# GUIDs Windows still knows: Uninstall key names, MSI product codes, dependency provider keys and their dependents.
$guids = @{}
function Add-Guids([string]$s) { foreach ($m in [regex]::Matches($s, '\{?[0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12}\}?')) { $guids[$m.Value.Trim('{', '}').ToLowerInvariant()] = $true } }
function Unpack([string]$p) {
  if ($p -notmatch '^[0-9A-Fa-f]{32}$') { return $null }
  $rv = { param($x) -join ($x.ToCharArray()[($x.Length - 1)..0]) }
  $g = (& $rv $p.Substring(0, 8)) + '-' + (& $rv $p.Substring(8, 4)) + '-' + (& $rv $p.Substring(12, 4)) + '-'
  $rest = ''; for ($i = 16; $i -lt 32; $i += 2) { $rest += $p[$i + 1]; $rest += $p[$i] }
  return ($g + $rest.Substring(0, 4) + '-' + $rest.Substring(4)).ToLowerInvariant()
}
foreach ($r in $uninstRoots) { $u = Sub (Open-Base $r[0] $r[1]) 'SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall'; foreach ($n in (Subkeys $u)) { Add-Guids $n } }
foreach ($r in @(@($HKLM, $V64, 'SOFTWARE\Classes\Installer\Products'), @($HKCU, $V64, 'Software\Microsoft\Installer\Products'))) { foreach ($n in (Subkeys (Sub (Open-Base $r[0] $r[1]) $r[2]))) { $g = Unpack $n; if ($g) { $guids[$g] = $true } } }
foreach ($r in @(@($HKLM, $V64, 'SOFTWARE\Classes\Installer\Dependencies'), @($HKCU, $V64, 'Software\Classes\Installer\Dependencies'))) {
  $dk = Sub (Open-Base $r[0] $r[1]) $r[2]
  foreach ($n in (Subkeys $dk)) { Add-Guids $n; $sk = Sub $dk $n; if ($sk) { Add-Guids ([string](Reg-Text $sk '')); $dd = Sub $sk 'Dependents'; foreach ($x in (Subkeys $dd)) { Add-Guids $x } } }
}
Meta 'count:knownGuids' $guids.Count; Meta 'count:otherUninstallKeys' $unlisted
# Other signed-in users' per-user programs (their hive is already loaded; read only, never load a hive).
$me = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$hku = Open-Base $HKU $V64; $others = 0
foreach ($sid in (Subkeys $hku)) {
  if ($sid -notmatch '^S-1-(5-21|12-1)-' -or $sid -like '*_Classes' -or $sid -eq $me) { continue }
  $u = Sub $hku "$sid\Software\Microsoft\Windows\CurrentVersion\Uninstall"; if (-not $u) { continue }
  foreach ($n in (Subkeys $u)) {
    $k = Sub $u $n; if (-not $k) { continue }
    foreach ($v in @('InstallLocation', 'UninstallString', 'DisplayIcon')) { $tx = Reg-Text $k $v; if ($tx) { Ref $tx 'otherUser' "$sid\$n" } }
    $others++
  }
}
Meta 'count:otherUsersEntries' $others
# Store and MSIX packages: installed folder, display name and publisher.
try {
  $null = [Windows.Management.Deployment.PackageManager, Windows.Management.Deployment, ContentType = WindowsRuntime]
  $pm = New-Object Windows.Management.Deployment.PackageManager
  $pk = 0
  foreach ($p in $pm.FindPackagesForUser('')) {
    $pk++
    $loc = ''; try { $loc = $p.InstalledLocation.Path } catch {}
    $dn = ''; try { $dn = $p.DisplayName } catch {}; if (-not $dn) { $dn = $p.Id.Name }
    $pub = ''; try { $pub = $p.PublisherDisplayName } catch {}
    if ($p.IsFramework -or $p.IsResourcePackage) { if ($loc) { Index-Text $loc 'prog' $dn $anch $false $true }; continue }
    Add-Program $dn $pub @($loc) 'pkg'
    $script:hints.Add(@((Squash-Name $p.Id.Name), "pkg:$($p.Id.Name)", (Tokens $p.Id.Name)))
  }
  Meta 'count:packages' $pk
} catch { Place-Failed 'packages' $_.Exception.Message }
Lap 'programs'

# ---------- 2. references ----------
# Services (ImagePath, FailureCommand, Parameters\ServiceDll), drivers included.
$svc = Sub (Open-Base $HKLM $V64) 'SYSTEM\CurrentControlSet\Services'
if (-not $svc) { Place-Failed 'services' 'not readable' }
foreach ($n in (Subkeys $svc)) {
  $k = Sub $svc $n; if (-not $k) { continue }
  foreach ($v in @('ImagePath', 'FailureCommand')) { $tx = Reg-Text $k $v; if ($tx) { $tx = $tx -replace '^\\\?\?\\', ''; $tx = $tx -replace '(?i)^\\systemroot\\', "$env:windir\"; Ref $tx 'service' $n } }
  $pk = Sub $k 'Parameters'; if ($pk) { $tx = Reg-Text $pk 'ServiceDll'; if ($tx) { Ref $tx 'service' $n } }
}
Lap 'services'
# Scheduled tasks (exec actions; without rights some are hidden).
$taskCount = 0; $taskDenied = 0
try {
  $ts = New-Object -ComObject Schedule.Service; $ts.Connect()
  $stack = New-Object System.Collections.Stack; $stack.Push($ts.GetFolder('\'))
  while ($stack.Count -gt 0) {
    $f = $stack.Pop()
    try { foreach ($sub in $f.GetFolders(0)) { $stack.Push($sub) } } catch { $taskDenied++ }
    try { $tasks = $f.GetTasks(1) } catch { $taskDenied++; continue }
    foreach ($t in $tasks) {
      $taskCount++
      try { foreach ($a in $t.Definition.Actions) { if ($a.Type -eq 0) { Ref ("`"$($a.Path)`" $($a.Arguments)") 'task' $t.Path; if ($a.WorkingDirectory) { Ref $a.WorkingDirectory 'task' $t.Path } } } } catch { $taskDenied++ }
    }
  }
} catch { Place-Failed 'tasks' $_.Exception.Message }
Meta 'count:tasks' $taskCount; Meta 'count:tasksDenied' $taskDenied
Lap 'tasks'
# Run keys, App Paths, IFEO, Winlogon, AppInit, environment variables.
$regPlaces = @(
  @($HKCU, $V64, 'Software\Microsoft\Windows\CurrentVersion\Run', 'run'), @($HKCU, $V64, 'Software\Microsoft\Windows\CurrentVersion\RunOnce', 'run'),
  @($HKCU, $V64, 'Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run', 'run'),
  @($HKLM, $V64, 'SOFTWARE\Microsoft\Windows\CurrentVersion\Run', 'run'), @($HKLM, $V32, 'SOFTWARE\Microsoft\Windows\CurrentVersion\Run', 'run'),
  @($HKLM, $V64, 'SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce', 'run'), @($HKLM, $V32, 'SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce', 'run'),
  @($HKLM, $V64, 'SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run', 'run'),
  @($HKLM, $V64, 'SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon', 'winlogon'), @($HKLM, $V64, 'SOFTWARE\Microsoft\Windows NT\CurrentVersion\Windows', 'appinit'),
  @($HKLM, $V32, 'SOFTWARE\Microsoft\Windows NT\CurrentVersion\Windows', 'appinit'),
  @($HKLM, $V64, 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment', 'env'), @($HKCU, $V64, 'Environment', 'env'))
foreach ($rp in $regPlaces) {
  $k = Sub (Open-Base $rp[0] $rp[1]) $rp[2]; if (-not $k) { continue }
  foreach ($v in (ValueNames $k)) { $tx = Reg-Text $k $v; if ($tx) { Ref $tx $rp[3] "$($rp[2])\$v" } }
}
foreach ($r in @(@($HKLM, $V64), @($HKLM, $V32), @($HKCU, $V64))) {
  $ap = Sub (Open-Base $r[0] $r[1]) 'SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths'
  foreach ($n in (Subkeys $ap)) { $k = Sub $ap $n; if ($k) { foreach ($v in @('', 'Path')) { $tx = Reg-Text $k $v; if ($tx) { Ref $tx 'appPaths' $n } } } }
  $ifeo = Sub (Open-Base $r[0] $r[1]) 'SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options'
  foreach ($n in (Subkeys $ifeo)) { $k = Sub $ifeo $n; if ($k) { foreach ($v in @('Debugger', 'VerifierDlls', 'MonitorProcess')) { $tx = Reg-Text $k $v; if ($tx) { Ref $tx 'ifeo' $n } } } }
}
Lap 'run-apppaths-ifeo-env'
# Shortcuts: Start Menu, desktops, Startup, Quick Launch and pinned items (.lnk read, never resolved; .url text).
$wsh = New-Object -ComObject WScript.Shell
# Own walk: links are not followed, cloud placeholders (Offline, Recall on open, Recall on data access) are not opened but counted as unchecked.
# ReparsePoint 0x400, Offline 0x1000, RecallOnOpen 0x40000, RecallOnDataAccess 0x400000 (the last two are not in .NET Framework's enum).
$skipAttr = 0x441400
$lnkDirs = @(@([Environment]::GetFolderPath('Programs'), 4), @([Environment]::GetFolderPath('CommonPrograms'), 4), @([Environment]::GetFolderPath('Desktop'), 1),
  @([Environment]::GetFolderPath('CommonDesktopDirectory'), 1), @([Environment]::GetFolderPath('Startup'), 1), @([Environment]::GetFolderPath('CommonStartup'), 1),
  @((Join-Path $env:APPDATA 'Microsoft\Internet Explorer\Quick Launch'), 4))
$lnks = 0; $lnkUnchecked = 0; $lnkDirErrors = 0
foreach ($ld in $lnkDirs) {
  if (-not $ld[0] -or -not (Exists-Dir $ld[0])) { continue }
  $stack = New-Object System.Collections.Stack; $stack.Push(@((New-Object IO.DirectoryInfo $ld[0]), 1))
  while ($stack.Count -gt 0) {
    $item = $stack.Pop(); $d = $item[0]
    $list = @(); try { $list = @($d.EnumerateFileSystemInfos()) } catch { $lnkDirErrors++; Meta 'error:shortcutDir' $d.FullName; continue }
    foreach ($f in $list) {
      if ([int]$f.Attributes -band $skipAttr) { $lnkUnchecked++; continue }
      if ($f -is [IO.DirectoryInfo]) { if ($item[1] -lt $ld[1]) { $stack.Push(@($f, $item[1] + 1)) }; continue }
      $ext = $f.Extension.ToLowerInvariant()
      if ($ext -eq '.lnk') {
        $lnks++
        $s = $null
        try { $s = $wsh.CreateShortcut($f.FullName); Ref ("`"$($s.TargetPath)`" $($s.Arguments)") 'shortcut' $f.FullName; Ref $s.WorkingDirectory 'shortcut' $f.FullName; Ref $s.IconLocation 'shortcut' $f.FullName } catch {}
      } elseif ($ext -eq '.url' -and $f.Length -le 65536) {
        try { foreach ($line in [IO.File]::ReadAllLines($f.FullName)) { if ($line -match '^(URL|IconFile)=(.*)$') { Ref ($matches[2] -replace '^file:///', '') 'shortcut' $f.FullName } } } catch {}
      }
    }
  }
}
Meta 'count:shortcuts' $lnks; Meta 'count:shortcutsUnchecked' $lnkUnchecked; Meta 'count:shortcutDirErrors' $lnkDirErrors
Lap 'shortcuts'
# File types and protocols: <base>\shell\<verb>\command and DefaultIcon, HKLM and HKCU classes.
$clsCount = 0
foreach ($r in @(@($HKLM, 'SOFTWARE\Classes'), @($HKCU, 'Software\Classes'))) {
  $root = Sub (Open-Base $r[0] $V64) $r[1]; if (-not $root) { continue }
  $bases = New-Object System.Collections.Generic.List[string]
  foreach ($n in (Subkeys $root)) {
    if ($n -eq 'CLSID' -or $n -eq 'Wow6432Node') { continue }
    $bases.Add($n)
    if ($n -eq 'Applications' -or $n -eq 'SystemFileAssociations') { $sk = Sub $root $n; foreach ($c in (Subkeys $sk)) { $bases.Add("$n\$c") } }
  }
  $bases.Add('Directory\Background')
  foreach ($b in $bases) {
    $bk = Sub $root $b; if (-not $bk) { continue }
    $di = Sub $bk 'DefaultIcon'; if ($di) { $tx = Reg-Text $di ''; if ($tx) { Ref $tx 'fileType' "$b\DefaultIcon" } }
    $sh = Sub $bk 'shell'; if (-not $sh) { continue }
    foreach ($verb in (Subkeys $sh)) { $ck = Sub $sh "$verb\command"; if ($ck) { $clsCount++; $tx = Reg-Text $ck ''; if ($tx) { Ref $tx 'fileType' "$b ($verb)" } } }
  }
}
Meta 'count:commands' $clsCount
Lap 'classes'
# COM servers (InprocServer32, LocalServer32), both views of HKLM and HKCU.
$comCount = 0
foreach ($r in @(@($HKLM, $V64, 'SOFTWARE\Classes\CLSID'), @($HKLM, $V32, 'SOFTWARE\Classes\CLSID'), @($HKCU, $V64, 'Software\Classes\CLSID'), @($HKCU, $V32, 'Software\Classes\CLSID'))) {
  $root = Sub (Open-Base $r[0] $r[1]) $r[2]; if (-not $root) { continue }
  foreach ($n in (Subkeys $root)) {
    foreach ($s in @('InprocServer32', 'LocalServer32')) { $k = Sub $root "$n\$s"; if ($k) { $comCount++; $tx = Reg-Text $k ''; if ($tx) { Ref $tx 'com' $n } } }
  }
}
Meta 'count:comServers' $comCount
Lap 'com'
# Firewall rules (App=), event sources (message files), SharedDLLs (names), Windows Installer folders (names).
$fw = Sub (Open-Base $HKLM $V64) 'SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules'
foreach ($v in (ValueNames $fw)) { $tx = Reg-Text $fw $v; if ($tx -and $tx -match '\|App=([^|]*)') { Ref $matches[1] 'firewall' $v } }
$ev = Sub (Open-Base $HKLM $V64) 'SYSTEM\CurrentControlSet\Services\EventLog'
foreach ($log in (Subkeys $ev)) {
  if (@('Security', 'State', 'Parameters') -contains $log) { continue }
  $lk = Sub $ev $log
  foreach ($src in (Subkeys $lk)) { $sk = Sub $lk $src; if ($sk) { foreach ($v in @('EventMessageFile', 'CategoryMessageFile', 'ParameterMessageFile')) { $tx = Reg-Text $sk $v; if ($tx) { Ref $tx 'eventSource' "$log\$src" } } } }
}
foreach ($r in @(@($HKLM, $V64), @($HKLM, $V32))) {
  $sd = Sub (Open-Base $r[0] $r[1]) 'SOFTWARE\Microsoft\Windows\CurrentVersion\SharedDLLs'
  foreach ($v in (ValueNames $sd)) { RefNoLive $v 'sharedDll' $v }
}
$mf = Sub (Open-Base $HKLM $V64) 'SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\Folders'
foreach ($v in (ValueNames $mf)) { RefNoLive $v 'msiFolder' $v }
Lap 'firewall-events-shareddlls'
# Windows Installer component key paths (force::check rule 9): every registered file of every MSI product.
$comps = 0
$ud = Sub (Open-Base $HKLM $V64) 'SOFTWARE\Microsoft\Windows\CurrentVersion\Installer\UserData'
if (-not $ud) { Place-Failed 'msiComponents' 'not readable' }
foreach ($sid in (Subkeys $ud)) {
  $ck = Sub $ud "$sid\Components"; if (-not $ck) { continue }
  foreach ($c in (Subkeys $ck)) {
    $k = Sub $ck $c; if (-not $k) { continue }
    foreach ($v in (ValueNames $k)) { $comps++; $tx = Reg-Text $k $v; if ($tx -and $tx.Length -gt 3 -and $tx[1] -eq ':' -and [char]::IsLetter($tx[0])) { RefNoLive $tx 'msiComponent' $v } }
  }
}
Meta 'count:msiComponentValues' $comps
Lap 'msi-components'
# WMI event consumers (command lines).
try {
  foreach ($c in (Get-CimInstance -Namespace 'root\subscription' -ClassName CommandLineEventConsumer -ErrorAction Stop)) { Ref "$($c.ExecutablePath) $($c.CommandLineTemplate)" 'wmi' $c.Name }
} catch { Place-Failed 'wmi' $_.Exception.Message }
# Running processes (image paths; some are unreadable without rights).
$procs = 0; $procDenied = 0
foreach ($p in (Get-Process)) { $procs++; $path = $null; try { $path = $p.Path } catch {}; if ($path) { RefNoLive $path 'process' "$($p.ProcessName) $($p.Id)" } else { $procDenied++ } }
try { foreach ($p in (Get-CimInstance Win32_Process -ErrorAction Stop)) { if ($p.ExecutablePath) { RefNoLive $p.ExecutablePath 'process' "$($p.Name) $($p.ProcessId)" } } } catch {}
Meta 'count:processes' $procs; Meta 'count:processesNoPath' $procDenied
Lap 'wmi-processes'
# Vendor registry keys (HKLM\SOFTWARE both views, HKCU\Software; not Microsoft, Classes, Policies, Wow6432Node): every string value, depth <= 6.
# Recorded as a separate source: a vendor key that names the folder is often a leftover of the same program.
$vendorKeys = 0
if (-not $noVendor) {
  $skip = @('microsoft', 'classes', 'policies', 'wow6432node', 'clients', 'registeredapplications')
  foreach ($r in @(@($HKLM, $V64, 'SOFTWARE'), @($HKLM, $V32, 'SOFTWARE'), @($HKCU, $V64, 'Software'))) {
    $root = Sub (Open-Base $r[0] $r[1]) $r[2]; if (-not $root) { continue }
    foreach ($vendor in (Subkeys $root)) {
      if ($skip -contains $vendor.ToLowerInvariant()) { continue }
      $stack = New-Object System.Collections.Stack; $stack.Push(@($vendor, 1))
      while ($stack.Count -gt 0 -and $vendorKeys -lt 300000) {
        $item = $stack.Pop(); $k = Sub $root $item[0]; if (-not $k) { continue }
        $vendorKeys++
        foreach ($v in (ValueNames $k)) { $tx = Reg-Text $k $v; if ($tx -and $tx.Length -lt 4096 -and $tx.IndexOf(':\') -ge 0) { Ref $tx 'vendorKey' "$($r[2])\$($item[0])" } }
        if ($item[1] -lt 6) { foreach ($s in (Subkeys $k)) { $stack.Push(@("$($item[0])\$s", $item[1] + 1)) } }
      }
    }
  }
}
Meta 'count:vendorKeys' $vendorKeys
if ($vendorKeys -ge 300000) { Meta 'vendorCut' 1 } else { Meta 'vendorCut' 0 }
# Programs that ran (MuiCache, Compatibility Assistant, AppCompat Layers, UserAssist; the places usage.rs reads): the exe path and whether it exists.
# A portable program has no other trace. The value names are raw text: never Test-Path them (a quoted .sdb path made Test-Path throw).
$runs = New-Object System.Collections.Generic.List[object]
$genericParts = @('temp', 'tmp', 'microsoft', 'windows', 'programfiles', 'programfilesx86', 'users', 'appdata', 'local', 'roaming', 'locallow', 'programs',
  'programdata', 'downloads', 'desktop', 'documents', 'steamapps', 'common', 'binaries', 'win64', 'win32', 'bin', 'app', 'application', (Squash-Name $env:USERNAME))
# usage.rs KNOWN_FOLDERS: the FOLDERID prefixes of UserAssist names.
$known = @{
  '{905e63b6-c1bf-494e-b29c-65b732d3d21a}' = [Environment]::GetFolderPath('ProgramFiles'); '{6d809377-6af0-444b-8957-a3773f02200e}' = [Environment]::GetFolderPath('ProgramFiles')
  '{7c5a40ef-a0fb-4bfc-874a-c0f2e0b9fa8e}' = [Environment]::GetFolderPath('ProgramFilesX86'); '{a77f5d77-2e2b-44c3-a6a2-aba601054a51}' = [Environment]::GetFolderPath('Programs')
  '{0139d44e-6afe-49f2-8690-3dafcae6ffb8}' = [Environment]::GetFolderPath('CommonPrograms'); '{b4bfcc3a-db2c-424c-b029-7fe99a87c641}' = [Environment]::GetFolderPath('Desktop')
  '{c4aa340d-f20f-4863-afef-f87ef2e6ba25}' = [Environment]::GetFolderPath('CommonDesktopDirectory'); '{f1b32785-6fba-4fcf-9d55-7b8e7f157091}' = [Environment]::GetFolderPath('LocalApplicationData')
  '{3eb685db-65f9-4cf6-a03a-e3ef65729f3d}' = [Environment]::GetFolderPath('ApplicationData') }
function Rot13([string]$s) {
  $c = $s.ToCharArray()
  for ($j = 0; $j -lt $c.Length; $j++) { $x = [int]$c[$j]; if ($x -ge 65 -and $x -le 90) { $c[$j] = [char](65 + ($x - 65 + 13) % 26) } elseif ($x -ge 97 -and $x -le 122) { $c[$j] = [char](97 + ($x - 97 + 13) % 26) } }
  -join $c
}
$seenRun = @{}
function Add-Run([string]$x, [string]$place) {
  $x = $x.Trim().Trim('"'); if ($x.Length -lt 4 -or $x[1] -ne ':' -or $x[2] -ne '\') { return }
  $lx = (Norm $x); if ($seenRun.ContainsKey($lx)) { return }; $seenRun[$lx] = $true
  $parts = @($lx.Split('\') | Select-Object -Skip 1 | ForEach-Object { Squash-Name ([IO.Path]::GetFileNameWithoutExtension($_)) } | Where-Object { $_.Length -ge 3 -and -not ($genericParts -contains $_) })
  $parent = Parent-Of $lx
  # Gone means: the drive is here, and the probe found neither the exe nor its folder (not found, not denied: unknown is not gone).
  $pe = Probe $lx; $pp = 2; if ($parent) { $pp = Probe $parent }
  $runs.Add([pscustomobject]@{ path = $lx; exists = ($pe -ne 0); gone = ($pe -eq 0 -and $pp -eq 0 -and (Exists-Dir $lx.Substring(0, 3))); parts = $parts
    base = (Squash-Name ([IO.Path]::GetFileNameWithoutExtension($lx))); place = $place })
}
$k = Sub (Open-Base $HKCU $V64) 'Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache'
foreach ($n in (ValueNames $k)) { $x = $n; $d = $x.LastIndexOf('.'); if ($d -gt 0 -and ($x.EndsWith('.FriendlyAppName') -or $x.EndsWith('.ApplicationCompany'))) { $x = $x.Substring(0, $d) }; Add-Run $x 'muiCache' }
$k = Sub (Open-Base $HKCU $V64) 'Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store'
foreach ($n in (ValueNames $k)) { Add-Run $n 'compatStore' }
foreach ($r in @(@($HKCU, $V64), @($HKLM, $V64), @($HKLM, $V32))) { $k = Sub (Open-Base $r[0] $r[1]) 'SOFTWARE\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers'; foreach ($n in (ValueNames $k)) { Add-Run $n 'layers' } }
$ua = Sub (Open-Base $HKCU $V64) 'Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist'
foreach ($g in (Subkeys $ua)) {
  $k = Sub $ua "$g\Count"
  foreach ($n in (ValueNames $k)) {
    $plain = Rot13 $n
    if ($plain.Length -gt 39 -and $plain[0] -eq '{' -and $plain[38] -eq '}' -and $plain[39] -eq '\') { $base = $known[$plain.Substring(0, 38).ToLowerInvariant()]; if ($base) { $plain = $base + $plain.Substring(38) } else { continue } }
    Add-Run $plain 'userAssist'
  }
}
Meta 'count:runRecords' $runs.Count
Meta 'count:runRecordsExisting' (@($runs | Where-Object { $_.exists })).Count
Meta 'count:runRecordsGone' (@($runs | Where-Object { $_.gone })).Count
$liveBases = @{}; foreach ($r in $runs) { if ($r.exists -and $r.base.Length -ge 3) { $liveBases[$r.base] = $r.path } }
# E9 (the folder still runs a program): step 1 a run record inside the folder whose exe exists, whatever its name;
# step 2 a run record whose path names the folder or one of its first-level children (LocalLow studio folders) and whose exe exists.
# Name matching here may be loose (prefix of 4+): it only removes rows from the report.
$genericChild = @('cache', 'gpucache', 'codecache', 'logs', 'log', 'config', 'data', 'saved', 'crashes', 'crashpad', 'temp', 'tmp', 'engine', 'plugins',
  'default', 'network', 'userdata', 'localstorage', 'sessionstorage', 'blobstorage', 'shadercache', 'dawncache', 'grshadercache', 'settings', 'profiles',
  'backup', 'backups', 'updates', 'update', 'packages', 'bin', 'lib', 'resources', 'locales', 'node', 'nodemodules', 'extensions', 'storage')
function Ran-Exists([string]$low, [string[]]$shorts, [string]$own, [string[]]$children) {
  foreach ($r in $runs) { if (-not $r.exists) { continue }; foreach ($p in (@($low) + $shorts)) { if ($p -and $r.path.StartsWith("$p\")) { return "inside:$($r.path)" } } }
  $f = Squash-Name $own
  # The children are compared by exact name only, and never by a generic one (Cache, Logs, Engine...).
  $cs = @($children | ForEach-Object { Squash-Name $_ } | Where-Object { $_.Length -ge 4 -and -not ($genericChild -contains $_) -and -not ($genericParts -contains $_) } | Select-Object -Unique)
  foreach ($r in $runs) {
    if (-not $r.exists) { continue }
    foreach ($c in $r.parts) {
      if ($f.Length -ge 3 -and ($c -eq $f -or ($f.Length -ge 4 -and $c.Length -ge 4 -and ($c.StartsWith($f) -or $f.StartsWith($c))))) { return "name:$($r.path)" }
      if ($cs -contains $c) { return "child:$($r.path)" }
    }
  }
  return ''
}
# Group A ("the program seems removed"): exact equality only. A gone run record with a path component equal to the folder's name,
# unless the same exe name still runs elsewhere (moved), or another component of the gone path is a listed program's name or folder leaf
# (renamed or moved): then it is a hint (group C), not A.
function Ran-Gone([string]$hname) {
  $f = Squash-Name $hname; if ($f.Length -lt 3) { return @('', '') }
  foreach ($r in $runs) {
    if (-not $r.gone -or -not ($r.parts -contains $f)) { continue }
    if ($r.base.Length -ge 3 -and $liveBases.ContainsKey($r.base)) { return @('', "movedExe:$($r.path) -> $($liveBases[$r.base])") }
    foreach ($c in $r.parts) { if ($c -ne $f -and $script:listedSquash.ContainsKey($c)) { return @('', "listed:$($r.path) ~ $($script:listedSquash[$c])") } }
    return @($r.path, '')
  }
  return @('', '')
}
Lap 'vendor-registry'
Meta 'count:texts' $script:texts; Meta 'count:textsTooLong' $script:tooLong; Meta 'count:rootHits' $script:hits; Meta 'count:keysDenied' $script:denied

# ---------- 3. candidates ----------
$now = Get-Date
$refsStrong = @('uninstall', 'otherUser', 'service', 'task', 'run', 'winlogon', 'appinit', 'env', 'appPaths', 'ifeo', 'shortcut', 'fileType', 'com', 'firewall', 'eventSource', 'wmi')
$refsInstalled = @('msiComponent', 'msiFolder', 'sharedDll')
function Ref-Info([string]$key) {
  $e = $idx[$key]
  if (-not $e) { return @{ live = @(); dead = @(); installed = @(); vendor = @(); proc = @(); src = '' } }
  $liveS = @($e.live.Keys); $deadS = @($e.dead.Keys | Where-Object { -not $e.live.ContainsKey($_) })
  $src = (@($e.live.Keys | ForEach-Object { "L:$_=$($e.live[$_])" }) + @($deadS | ForEach-Object { "D:$_=$($e.dead[$_])" })) -join ' ; '
  if ($src.Length -gt 400) { $src = $src.Substring(0, 400) }
  @{
    live = @($liveS | Where-Object { $refsStrong -contains $_ }); dead = @($deadS | Where-Object { $refsStrong -contains $_ })
    installed = @(($liveS + $deadS) | Where-Object { $refsInstalled -contains $_ }); vendor = @($liveS | Where-Object { $_ -eq 'vendorKey' })
    proc = @($liveS | Where-Object { $_ -eq 'process' }); src = $src
  }
}
# The owner: an unreadable owner fails closed (the folder is left out, as the product does).
function Owner-Of([string]$p) { try { $o = (Get-Acl -LiteralPath $p -ErrorAction Stop).Owner; if ($o) { return $o } } catch {}; return 'ERR' }
# Walk: links not followed, cloud placeholders (Offline, Recall on open, Recall on data access) never opened: a tree that holds one is cut,
# and a cut tree counts as recent (not reported). The product stops at the first fresh entry; this full walk also measures the size for labelling.
function Walk([string]$p) {
  $r = @{ uninst = 0; files = 0; dirs = 0; bytes = [int64]0; exes = 0; newest = [DateTime]::MinValue; links = 0; denied = 0; cut = ''; recall = 0 }
  $t0 = [Diagnostics.Stopwatch]::StartNew()
  $root = New-Object IO.DirectoryInfo $p
  # The folder's own times count too: an uninstaller emptying it moves its write time.
  $w0 = $root.LastWriteTime; if ($root.CreationTime -gt $w0) { $w0 = $root.CreationTime }; if ($w0 -le $now.AddDays(1)) { $r.newest = $w0 }
  $stack = New-Object System.Collections.Stack; $stack.Push($root)
  while ($stack.Count -gt 0) {
    if (($r.files + $r.dirs) -ge $maxEntries -or $t0.Elapsed.TotalSeconds -ge $maxSeconds) { $r.cut = 'limit'; break }
    $d = $stack.Pop()
    $list = @(); try { $list = @($d.EnumerateFileSystemInfos()) } catch { $r.denied++; continue }
    foreach ($i in $list) {
      $w = $i.LastWriteTime; if ($i.CreationTime -gt $w) { $w = $i.CreationTime }
      if ($w -gt $r.newest -and $w -le $now.AddDays(1)) { $r.newest = $w }
      if ($i.Attributes -band [IO.FileAttributes]::ReparsePoint) { $r.links++; continue }
      if ([int]$i.Attributes -band 0x441000) { $r.recall++; if (-not $r.cut) { $r.cut = 'recall' }; continue }
      if ($i -is [IO.DirectoryInfo]) { $r.dirs++; $stack.Push($i) } else {
        $r.files++; $r.bytes += $i.Length
        if ($d.FullName.TrimEnd('\') -eq $p.TrimEnd('\') -and $i.Name -match '^(unins.*|uninstall.*)\.exe$') { $r.uninst++ }
        $x = $i.Extension.ToLowerInvariant(); if ($x -eq '.exe' -or $x -eq '.dll' -or $x -eq '.sys') { $r.exes++ }
      }
    }
  }
  return $r
}
function Name-Hint([string]$name) {
  $n = Squash-Name $name; $ft = Tokens $name
  foreach ($h in $script:hints) {
    if ($n.Length -ge 4 -and $h[0] -eq $n) { return "eq:$($h[1])" }
  }
  if ($ft.Count -eq 0) { return '' }
  foreach ($h in $script:hints) {
    $ht = $h[2]; if (-not $ht -or $ht.Count -eq 0) { continue }
    $sub = $true; foreach ($t in $ft) { if (-not ($ht -contains $t)) { $sub = $false; break } }
    if ($sub) { return "tok:$($h[1])" }
  }
  return ''
}
# Weaker: the same first word (at least 4 letters) or one squashed name starts the other (at least 5): often the same vendor.
function Vendor-Hint([string]$name) {
  $n = Squash-Name $name; $ft = @(Tokens $name)
  foreach ($h in $script:hints) {
    $ht = @($h[2]); $s = $h[0]
    if ($ft.Count -gt 0 -and $ht.Count -gt 0 -and $ft[0].Length -ge 4 -and $ft[0] -eq $ht[0]) { return "word:$($h[1])" }
    if ($n.Length -ge 4 -and $s.Length -ge 4 -and ($n.StartsWith($s) -or $s.StartsWith($n))) { return "prefix:$($h[1])" }
  }
  return ''
}
$rows = New-Object System.Collections.Generic.List[object]
$queue = New-Object System.Collections.Generic.List[object]
foreach ($r in $roots) {
  $kids = @(); try { $kids = [IO.Directory]::GetDirectories($r.path) } catch { Meta "error:list:$($r.key)" $_.Exception.Message }
  Meta "count:children:$($r.key)" $kids.Count
  foreach ($k in $kids) { $queue.Add(@($r, $k, 1, '')) }
}
$candErrors = 0
$qi = 0
while ($qi -lt $queue.Count) {
  $q = $queue[$qi]; $qi++
  # Every per-candidate variable starts empty: nothing carries over from the previous folder.
  $r = $q[0]; $full = $q[1]; $depth = $q[2]; $parent = $q[3]
  $low = ''; $name = ''; $hname = ''; $key = ''; $short = ''; $keys = @(); $prot = $false; $allowHit = $false; $anchBy = @(); $exact = $false; $inside = $false
  $ri = $null; $owner = ''; $ti = $false; $row = $null; $stage = ''; $w = $null; $ran = ''; $gone = @('', ''); $childNames = @(); $isLink = $false
  try {
    $low = Norm $full; $name = [IO.Path]::GetFileName($full)
    # electron-builder keeps its download cache in "<app>-updater": judge it by the app's name.
    $hname = $name; if ($name -match '^(.+)-updater$') { $hname = $matches[1] }
    $rel = $low.Substring($r.path.Length + 1)
    $key = "$($r.key)|$($rel.Replace('\', '|'))"
    $di = New-Object IO.DirectoryInfo $full
    $isLink = [bool]([int]$di.Attributes -band 0x441400)
    try { $short = $fso.GetFolder($full).ShortName.ToLowerInvariant() } catch {}
    $keys = @($key); $shortFull = @()
    if ($short -and $short -ne $name.ToLowerInvariant()) {
      $keys += $(if ($depth -eq 1) { "$($r.key)|$short" } else { "$($r.key)|$(($rel.Split('\'))[0])|$short" })
      $shortFull += (Join-Path (Parent-Of $low) $short)
    }
    $prot = [bool]($protected | Where-Object { $low -eq $_ -or $low.StartsWith("$_\") }) -or [bool]($roots | Where-Object { $low -eq $_.path })
    $allowHit = ($depth -eq 1) -and ($allow[$r.key] -contains $name.ToLowerInvariant())
    # Anchored: a listed program's folder, file or settings folder is this folder or inside it.
    foreach ($kk in $keys) {
      if ($anch.ContainsKey($kk)) { $anchBy += @($anch[$kk].live.Values) + @($anch[$kk].dead.Values); if ($anchExact[$kk]) { $exact = $true } }
      $pre = "$kk|"; foreach ($ak in $anch.Keys) { if ($ak.StartsWith($pre)) { $inside = $true; if (-not $anchBy) { $anchBy += @($anch[$ak].live.Values) + @($anch[$ak].dead.Values) }; break } }
    }
    $anchBy = @($anchBy | Select-Object -Unique)
    $ri = Ref-Info $key; if ($keys.Count -gt 1) { $r2 = Ref-Info $keys[1]; foreach ($f in 'live', 'dead', 'installed', 'vendor', 'proc') { $ri[$f] = @($ri[$f] + $r2[$f] | Select-Object -Unique) }; if ($r2.src) { $ri.src = "$($ri.src) ; $($r2.src)" } }
    $owner = Owner-Of $full
    $ti = $owner -match 'TrustedInstaller'
    $row = [ordered]@{
      kind = 'cand'; root = $r.key; depth = $depth; path = $full; name = $name; parent = $parent
      created = $di.CreationTime.ToString('yyyy-MM-dd'); lastWrite = $di.LastWriteTime.ToString('yyyy-MM-dd'); owner = $owner
      link = [int]$isLink; protected = [int]$prot; allow = [int]$allowHit; trustedInstaller = [int]$ti
      anchored = [int]($anchBy.Count -gt 0); anchorExact = [int]$exact; anchorInside = [int]$inside; anchoredBy = (($anchBy | Select-Object -First 3) -join ' | ')
      installed = (($ri.installed) -join ','); refLive = (($ri.live) -join ','); refDead = (($ri.dead) -join ','); vendorKey = [int]($ri.vendor.Count -gt 0)
      process = [int]($ri.proc.Count -gt 0); refs = $ri.src; nameHint = (Name-Hint $hname); vendorHint = (Vendor-Hint $hname); group = ''
      ranExists = ''; ranGone = ''; goneNote = ''
      guid = $(if ($name -match '^\{?([0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12})\}?') { if ($guids[$matches[1].ToLowerInvariant()]) { 'known' } else { 'unknown' } } else { '' })
      uninstallers = ''
      sizeMB = ''; files = ''; exes = ''; newest = ''; ageDays = ''; walkCut = ''; recall = ''; stage = ''; label = ''; note = ''
    }
    # Stage: the first exclusion that removes the folder, in the product's order: cheap reads first, the walk last.
    $stage = if ($isLink) { '1-link' } elseif ($prot) { '1-protected' } elseif ($allowHit) { '2-allow' } elseif ($owner -eq 'ERR') { '2-ownerUnknown' }
      elseif ($ti) { '2-trustedInstaller' } elseif ($anchBy.Count -gt 0) { '3-anchored' } elseif ($ri.installed.Count -gt 0) { '4-installed' }
      elseif ($ri.live.Count -gt 0) { '5-refLive' } elseif ($ri.vendor.Count -gt 0) { '5-vendorKey' } elseif ($ri.proc.Count -gt 0) { '6-process' } else { '' }
    # A vendor folder that holds a listed program's folder but is not one: its other children are candidates too (depth 2).
    if ($depth -eq 1 -and -not $isLink -and -not $prot -and $inside -and -not $exact) {
      $kids2 = @(); try { $kids2 = [IO.Directory]::GetDirectories($full) } catch {}
      foreach ($k2 in $kids2) { $queue.Add(@($r, $k2, 2, $name)) }
      $stage = '3-container'
    }
    # E9 before the walk: a program inside the folder, or named by it or by one of its children, still exists.
    if (-not $isLink -and -not $prot) {
      try { $childNames = @([IO.Directory]::GetDirectories($full) | Select-Object -First 64 | ForEach-Object { [IO.Path]::GetFileName($_) }) } catch {}
      $ran = Ran-Exists $low $shortFull $hname $childNames; $row.ranExists = $ran
      if (-not $stage -and $ran) { $stage = '7-ranExists' }
    }
    if (($walkAll -or -not $stage -or $stage -eq '5-vendorKey') -and -not $isLink -and -not $prot) {
      $w = Walk $full
      $row.sizeMB = [math]::Round($w.bytes / 1MB, 2); $row.files = $w.files; $row.uninstallers = $w.uninst; $row.exes = $w.exes; $row.walkCut = $w.cut; $row.recall = $w.recall
      if ($w.newest -gt [DateTime]::MinValue) { $row.newest = $w.newest.ToString('yyyy-MM-dd'); $row.ageDays = [int]($now - $w.newest).TotalDays }
      if (-not $stage -and $w.newest -gt [DateTime]::MinValue -and ($now - $w.newest).TotalDays -lt $days) { $stage = '8-recent' }
      if (-not $stage -and $w.cut) { $stage = '8-cut' }
    }
    if (-not $stage) { $stage = '9-report' }
    $row.stage = $stage
    if ($stage -eq '9-report') {
      $gone = Ran-Gone $hname; $row.ranGone = $gone[0]; $row.goneNote = $gone[1]
      $strongHint = [bool]$row.nameHint
      $row.group = if ($row.guid -eq 'known') { 'knownGuid' } elseif ($row.guid -eq 'unknown') { 'cache' }
        elseif ($depth -eq 1 -and $gone[0] -and -not $strongHint) { 'gone' } elseif ($depth -eq 2) { 'vendorChild' }
        elseif ($strongHint -or $gone[1]) { 'hint' } elseif ($row.vendorHint) { 'vendor' } elseif ($row.files -eq 0) { 'empty' }
        elseif ($row.exes -gt 0) { 'binaries' } else { 'none' }
    }
    $rows.Add([pscustomobject]$row)
  } catch {
    $candErrors++
    $rows.Add([pscustomobject][ordered]@{ kind = 'cand'; root = $r.key; depth = $depth; path = $full; name = $name; parent = $parent; stage = 'error'; note = $_.Exception.Message })
  }
}
Meta 'count:candidateErrors' $candErrors
Lap 'candidates'
$machine = ''; try { $it = (Sub (Open-Base $HKLM $V64) 'SOFTWARE\Microsoft\Windows NT\CurrentVersion').GetValue('InstallDate'); $machine = ([DateTime]'1970-01-01').AddSeconds($it).ToString('yyyy-MM-dd') } catch {}
Meta 'machine:windowsInstallDate' $machine
Meta 'machine:build' ([Environment]::OSVersion.Version.ToString())
Meta 'machine:profileCreated' ((New-Object IO.DirectoryInfo $env:USERPROFILE).CreationTime.ToString('yyyy-MM-dd'))
$otherProfiles = 0; try { $otherProfiles = @([IO.Directory]::GetDirectories((Parent-Of $prof)) | Where-Object { (Norm $_) -ne $prof -and @('public', 'default', 'default user', 'all users') -notcontains ([IO.Path]::GetFileName($_).ToLowerInvariant()) }).Count } catch {}
Meta 'machine:otherProfiles' $otherProfiles
Meta 'param:days' $days
Meta 'count:prefixCut' $script:prefixCut; Meta 'count:occurrenceCut' $script:occCut; Meta 'count:probeUnknown' $script:probeUnknown
Meta 'complete' $(if ($script:incomplete.Count -eq 0) { 1 } else { 0 })
Meta 'incompletePlaces' ($script:incomplete -join ',')
# Candidates first (their columns), then the meta rows in the first columns (kind, root, depth = value). Every text cell goes through Cell.
$cols = @($rows[0].PSObject.Properties | ForEach-Object { $_.Name })
$ok = $false
try {
  $safe = foreach ($x in $rows) { $o = [ordered]@{}; foreach ($c in $cols) { $o[$c] = Cell $x.$c }; [pscustomobject]$o }
  $lines = New-Object System.Collections.Generic.List[string]
  foreach ($l in ($safe | ConvertTo-Csv -NoTypeInformation -ErrorAction Stop)) { $lines.Add($l) }
  foreach ($m in $meta) { $lines.Add(('"meta","{0}","{1}"' -f ((Cell $m.root) -replace '"', '""'), ((Cell $m.path) -replace '"', '""'))) }
  [IO.File]::WriteAllLines($out, $lines, (New-Object Text.UTF8Encoding $true))
  $ok = $true
} catch { Write-Host "export failed: $($_.Exception.Message)" }
$byStage = $rows | Group-Object stage | Sort-Object Name | ForEach-Object { "$($_.Name)=$($_.Count)" }
Write-Host "candidates: $($rows.Count); $($byStage -join ', ')"
if ($ok) { Write-Host "written: $out" } else { exit 1 }
