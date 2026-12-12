# container-state.ps1 - roadmap 6b, "does starting a worker in a derived AppContainer leave state behind?" Read-only measurement.
# Records, as JSON: registry hits for the container moniker prefix and for each SID given (HKCU and HKLM), the key names under HKCU\...\Local Settings and
# HKLM\...\AppModel, the first two folder levels of %LOCALAPPDATA% and LocalLow (names only; Temp is listed, not entered), the loopback exemptions and the
# number of firewall rules. Run it before and after a container worker was started and compare the two files: any difference is a finding.
# READ ONLY: it reads the registry, folders, CheckNetIsolation and Get-NetFirewallRule. It writes nothing but the -Out file (which must not exist).
# Windows PowerShell 5.1, ASCII only. Usage:
#   powershell -NoProfile -ExecutionPolicy Bypass -File container-state.ps1 -Out C:\temp\state-before.json [-Sid S-1-15-2-...,S-1-15-2-...]
param(
  [Parameter(Mandatory = $true)][string]$Out,
  [string]$Sid = '',   # comma-separated container SIDs to look for
  [string]$Moniker = 'Uniinstaller.SigWorker',
  [switch]$Full   # search whole HKCU and HKLM\SOFTWARE and HKLM\SYSTEM (minutes); the default searches the places a container profile and a package registration use
)
$ErrorActionPreference = 'SilentlyContinue'
$outFull = ''; try { $outFull = [IO.Path]::GetFullPath($Out) } catch {}
if (-not $outFull -or -not [IO.Directory]::Exists([IO.Path]::GetDirectoryName($outFull))) { Write-Host "the folder of -Out does not exist: $Out"; exit 2 }
if ([IO.File]::Exists($outFull)) { Write-Host "refusing to overwrite $outFull"; exit 2 }

# reg.exe is much faster than the provider for a recursive search; /f searches key names, value names and data as a substring
# the summary line of reg.exe is localized: only key lines and lines holding the text are kept
function Find-Reg([string]$Root, [string]$Text) {
  $lines = @(& reg.exe query $Root /f $Text /s 2>$null | Where-Object { $_ -like 'HKEY_*' -or $_ -like "*$Text*" })
  return @($lines | Sort-Object -Unique)
}
function Key-Names([string]$Root) {
  return @(& reg.exe query $Root /s 2>$null | Where-Object { $_ -like 'HKEY_*' } | Sort-Object -Unique)
}
function Folder-Names([string]$Root) {
  $rows = @()
  if (-not (Test-Path -LiteralPath $Root)) { return $rows }
  foreach ($d in Get-ChildItem -LiteralPath $Root -Force -Directory) {
    $rows += $d.Name
    if ($d.Name -ne 'Temp') { foreach ($c in Get-ChildItem -LiteralPath $d.FullName -Force -Directory) { $rows += ($d.Name + '\' + $c.Name) } }
  }
  return @($rows | Sort-Object -Unique)
}

# the searches match the moniker prefix as a substring of a key name, value name or data, in every hive a profile or an app model could use
$roots = 'HKCU\Software\Classes\Local Settings', 'HKCU\Software\Microsoft\Windows\CurrentVersion', 'HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModel', 'HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Appx'
if ($Full) { $roots = 'HKCU', 'HKLM\SOFTWARE', 'HKLM\SYSTEM\CurrentControlSet' }
$monikerHits = @(); foreach ($r in $roots) { $monikerHits += Find-Reg $r $Moniker }
$sidHits = [ordered]@{}
foreach ($s in @($Sid -split ',' | Where-Object { $_ })) { $h = @(); foreach ($r in $roots) { $h += Find-Reg $r $s }; $sidHits[$s] = $h }
$loop = (& CheckNetIsolation.exe LoopbackExempt -s 2>$null | Out-String).Trim() -replace '\s+', ' '
$fw = @(Get-NetFirewallRule).Count
$state = [ordered]@{
  monikerPrefix = $Moniker
  monikerHits = $monikerHits
  sidHits = $sidHits
  localSettingsKeys = Key-Names 'HKCU\Software\Classes\Local Settings'
  appModelKeys = Key-Names 'HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModel'
  localAppData = Folder-Names $env:LOCALAPPDATA
  localLow = Folder-Names (Join-Path $env:USERPROFILE 'AppData\LocalLow')
  loopbackExempt = $loop
  firewallRuleCount = $fw
}
$state | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $outFull -Encoding UTF8
Write-Host "wrote $outFull"
