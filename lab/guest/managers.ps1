# Package-manager scenarios (docs/package-managers.md), dot-sourced by run.ps1. Keep this file ASCII-only.
# Scoop and Chocolatey are laid out from files the host build pinned by SHA-256 (build.ps1 -Managers); the guest has no network.
# Invoke-ManagersProbe (managers-probe) only measures and dumps; Invoke-ManagersSetup (scoop-app, choco-batch) lays out one manager and one test package.
# shortcut: Scoop is laid out by extracting its release zip and calling its own scripts (the install.ps1 of the web needs the network), Chocolatey by the
# nupkg's own chocolateyInstall.ps1; if either path stops working with a newer release, the probe's dumps say what changed. Upgrade: when the lab gets a network.

$script:ScoopRoot = "$env:USERPROFILE\scoop"
$script:ChocoRoot = "$env:ProgramData\chocolatey"
$script:MgrWork = 'C:\LabManagers'   # test payloads and the local Chocolatey source; outside every inventoried root

function Save-Text([string]$Name, $Text) { Set-Content -LiteralPath "$out\$Name" -Value $Text -Encoding UTF8 }

# Runs a command line in a child process, keeps stdout+stderr (raw bytes decoded as the console code page would) and the exit code in one JSON file.
function Invoke-Capture([string]$Name, [string]$Exe, [string[]]$ArgList, [hashtable]$EnvVars = @{}) {
    $o = "$MgrWork\$Name.stdout"; $e = "$MgrWork\$Name.stderr"
    $psi = @{ FilePath = $Exe; ArgumentList = $ArgList; NoNewWindow = $true; PassThru = $true; RedirectStandardOutput = $o; RedirectStandardError = $e }
    $saved = @{}
    foreach ($k in $EnvVars.Keys) { $saved[$k] = [Environment]::GetEnvironmentVariable($k, 'Process'); [Environment]::SetEnvironmentVariable($k, $EnvVars[$k], 'Process') }
    try { $p = Start-Process @psi; $null = $p.Handle; $p.WaitForExit(600000) | Out-Null; $code = if ($p.HasExited) { $p.ExitCode } else { $p.Kill(); -1 } }
    finally { foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k], 'Process') } }
    $outText = if (Test-Path $o) { Get-Content -LiteralPath $o -Raw } else { '' }
    $errText = if (Test-Path $e) { Get-Content -LiteralPath $e -Raw } else { '' }
    [ordered]@{ name = $Name; exe = $Exe; args = $ArgList; exitCode = $code; stdout = $outText; stderr = $errText } |
        ConvertTo-Json -Depth 5 | Set-Content -LiteralPath "$out\mgr-$Name.json" -Encoding UTF8
    return $code
}

function Expand-LabZip([string]$Zip, [string]$Dest) {
    New-Item $Dest -ItemType Directory -Force | Out-Null
    # .NET, not Expand-Archive: the Microsoft.PowerShell.Archive module does not load in the guest (docs/bugs-lab-scenarios.md); a .nupkg is a zip too.
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory($Zip, $Dest)
}

function Get-ManagerFile([string]$Name) {
    $p = "$bin\managers\$Name"
    if (-not (Test-Path -LiteralPath $p)) { throw "$Name is not in the build (managers not built: run lab.ps1 with a managers scenario so build.ps1 downloads and checks it)" }
    $p
}

# --- Scoop -------------------------------------------------------------------------------------------------------------------------------------------------------

# Method 1: extract the release into apps\scoop\<version>, a junction `current`, the config says "updated now" so that no update (git, network) is tried.
function Install-LabScoop {
    New-Item $MgrWork -ItemType Directory -Force | Out-Null
    $zip = Get-ManagerFile 'scoop.zip'
    $x = "$MgrWork\scoop-x"
    Expand-LabZip $zip $x
    $top = @(Get-ChildItem $x -Directory)[0].FullName
    $ver = (Split-Path $top -Leaf) -replace '^Scoop-', ''
    $dest = "$ScoopRoot\apps\scoop\$ver"
    New-Item "$ScoopRoot\apps\scoop" -ItemType Directory -Force | Out-Null
    Move-Item -LiteralPath $top $dest
    $null = New-Item -ItemType Junction -Path "$ScoopRoot\apps\scoop\current" -Target $dest
    foreach ($d in 'shims', 'buckets', 'persist', 'cache') { New-Item "$ScoopRoot\$d" -ItemType Directory -Force | Out-Null }
    # The shim of scoop itself (what the web installer makes): a small script that runs the current version.
    Set-Content "$ScoopRoot\shims\scoop.cmd" "@echo off`r`npowershell -NoProfile -ExecutionPolicy Bypass -File `"$ScoopRoot\apps\scoop\current\bin\scoop.ps1`" %*" -Encoding ascii
    $null = Invoke-Scoop 'config-last-update' @('config', 'last_update', (Get-Date).ToUniversalTime().ToString('o'))
    Step "scoop $ver laid out"
}

function Invoke-Scoop([string]$Name, [string[]]$ScoopArgs) {
    $argv = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$ScoopRoot\apps\scoop\current\bin\scoop.ps1") + $ScoopArgs
    Invoke-Capture "scoop-$Name" "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" $argv
}

# The test app: labscoop 1.0.0 with a bin, a shortcut, a persist folder and a pre_uninstall that records the environment Scoop's child process got.
# The manifest has a hash and a file:/// url; if Scoop cannot fetch a file url the zip is put in its cache under the name Scoop's own cache_path makes.
function New-LabScoopApp {
    $payload = "$MgrWork\labscoop-payload"
    New-Item $payload -ItemType Directory -Force | Out-Null
    Copy-Item "$env:SystemRoot\System32\whoami.exe" "$payload\labscoop.exe" -Force
    Set-Content "$payload\readme.txt" 'Uniinstaller lab test program. Inert.' -Encoding ascii
    $zip = "$MgrWork\labscoop-1.0.0.zip"
    Remove-Item $zip -ErrorAction SilentlyContinue
    Add-Type -AssemblyName System.IO.Compression.FileSystem   # not Compress-Archive: the archive module does not load in the guest
    [IO.Compression.ZipFile]::CreateFromDirectory($payload, $zip)
    $hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
    $url = 'file:///' + ($zip -replace '\\', '/')
    $envDump = $out
    $manifest = [ordered]@{
        version = '1.0.0'; description = 'Uniinstaller lab test program'; homepage = 'https://example.invalid/'; license = 'MIT'
        url = $url; hash = $hash; bin = 'labscoop.exe'; shortcuts = @(, @('labscoop.exe', 'Lab Scoop'))
        persist = 'data'
        pre_uninstall = @("Get-ChildItem Env: | Where-Object { `$_.Name -match '^(SCOOP|SCOOP_CACHE|SCOOP_GLOBAL|XDG_CONFIG_HOME|ChocolateyInstall|UNIINSTALLER)' } | ForEach-Object { `"`$(`$_.Name)=`$(`$_.Value)`" } | Set-Content '$envDump\scoop-env.txt' -Encoding UTF8")
    }
    $manifest | ConvertTo-Json -Depth 5 | Set-Content "$MgrWork\labscoop.json" -Encoding UTF8
    return [pscustomobject]@{ Zip = $zip; Url = $url; Manifest = "$MgrWork\labscoop.json" }
}

function Install-LabScoopApp {
    $app = New-LabScoopApp
    $code = Invoke-Scoop 'install-file-url' @('install', '--no-update-scoop', $app.Manifest)
    if (-not (Test-Path "$ScoopRoot\apps\labscoop\current\labscoop.exe")) {
        Step "scoop install with a file url failed ($code), trying the cache"
        # The name Scoop's own function gives the download, so the cache hit is exact.
        $probe = "$MgrWork\cachename.ps1"
        Set-Content $probe ". '$ScoopRoot\apps\scoop\current\lib\core.ps1'; . '$ScoopRoot\apps\scoop\current\lib\download.ps1'; `$SCOOP_CACHE = '$ScoopRoot\cache'; (cache_path 'labscoop' '1.0.0' '$($app.Url)')" -Encoding ascii
        $null = Invoke-Capture 'scoop-cachename' "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $probe)
        $named = ((Get-Content "$MgrWork\scoop-cachename.stdout" -ErrorAction SilentlyContinue) | Where-Object { $_ } | Select-Object -Last 1)
        if ($named) { Copy-Item -LiteralPath $app.Zip $named -Force }
        $code = Invoke-Scoop 'install-cache' @('install', '--no-update-scoop', $app.Manifest)
    }
    if (-not (Test-Path "$ScoopRoot\apps\labscoop\current\labscoop.exe")) { throw "labscoop was not installed by Scoop (exit $code); see mgr-scoop-*.json" }
    # What the app would have kept: a file in its persist folder (Scoop made the junction apps\labscoop\current\data -> persist\labscoop\data).
    New-Item "$ScoopRoot\persist\labscoop\data" -ItemType Directory -Force | Out-Null
    Set-Content "$ScoopRoot\persist\labscoop\data\notes.txt" 'user notes' -Encoding ascii
    # A control: another app and a bucket that must survive.
    New-Item "$ScoopRoot\buckets\main" -ItemType Directory -Force | Out-Null
    Set-Content "$ScoopRoot\buckets\main\README.txt" 'control' -Encoding ascii
    Step 'labscoop installed by Scoop'
}

# --- Chocolatey -------------------------------------------------------------------------------------------------------------------------------------------------

# The nupkg's own chocolateyInstall.ps1 does what the web installer does after unpacking (it creates the folders, copies choco.exe, sets the environment).
function Install-LabChoco {
    New-Item $MgrWork -ItemType Directory -Force | Out-Null
    $nupkg = Get-ManagerFile 'chocolatey.nupkg'
    $x = "$MgrWork\choco-x"
    Expand-LabZip $nupkg $x
    $env:ChocolateyInstall = $ChocoRoot
    [Environment]::SetEnvironmentVariable('ChocolateyInstall', $ChocoRoot, 'Machine')
    $null = Invoke-Capture 'choco-setup' "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$x\tools\chocolateyInstall.ps1") @{ ChocolateyInstall = $ChocoRoot }
    if (-not (Test-Path "$ChocoRoot\choco.exe")) { throw 'Chocolatey was not laid out; see mgr-choco-setup.json' }
    Step 'chocolatey laid out'
}

function Invoke-Choco([string]$Name, [string[]]$ChocoArgs) { Invoke-Capture "choco-$Name" "$ChocoRoot\choco.exe" $ChocoArgs @{ ChocolateyInstall = $ChocoRoot } }

function New-LabChocoPackage([string]$Id, [string]$Version, [string[]]$Depends, [hashtable]$Files, [string]$InstallScript, [string]$UninstallScript) {
    $d = "$MgrWork\src-$Id"
    Remove-Item $d -Recurse -Force -ErrorAction SilentlyContinue
    New-Item "$d\tools" -ItemType Directory -Force | Out-Null
    $deps = if ($Depends) { '<dependencies>' + (($Depends | ForEach-Object { "<dependency id=`"$_`" version=`"$Version`" />" }) -join '') + '</dependencies>' } else { '' }
    Set-Content "$d\$Id.nuspec" "<?xml version=`"1.0`"?><package xmlns=`"http://schemas.microsoft.com/packaging/2015/06/nuspec.xsd`"><metadata><id>$Id</id><version>$Version</version><title>$Id</title><authors>lab</authors><description>Uniinstaller lab test package</description>$deps</metadata></package>" -Encoding UTF8
    foreach ($k in $Files.Keys) { Copy-Item -LiteralPath $Files[$k] "$d\tools\$k" -Force }
    if ($InstallScript) { Set-Content "$d\tools\chocolateyInstall.ps1" $InstallScript -Encoding UTF8 }
    if ($UninstallScript) { Set-Content "$d\tools\chocolateyUninstall.ps1" $UninstallScript -Encoding UTF8 }
    New-Item "$MgrWork\feed" -ItemType Directory -Force | Out-Null
    $null = Invoke-Choco "pack-$Id" @('pack', "$d\$Id.nuspec", "--out", "$MgrWork\feed", '--no-color')
}

# Three packages: labchoco (a meta package) + labchoco.install (wraps the NSIS test app "Lab Machine", per machine, the registry-snapshot uninstall) and
# labchocoport (a portable package: no Uninstall entry, a shim and a chocolateyUninstall that records the environment).
function Install-LabChocoPackages {
    $envDump = $out
    $setup = "$bin\labmachine.exe"
    if (-not (Test-Path $setup)) { throw 'labmachine.exe is not in the build' }
    $inst = "`$ErrorActionPreference = 'Stop'`r`n`$f = Join-Path (Split-Path -Parent `$MyInvocation.MyCommand.Definition) 'labmachine.exe'`r`nInstall-ChocolateyInstallPackage -PackageName 'labchoco.install' -FileType 'exe' -SilentArgs '/S' -File `$f"
    # The uninstall script community packages ship for an exe installer: the free auto uninstaller cannot tell the NSIS type and, under -y, takes the
    # default No and removes nothing while reporting success (run 20261212-014919, docs/bugs-lab-scenarios.md).
    $uninst = "`$ErrorActionPreference = 'Stop'`r`n`$k = @(Get-UninstallRegistryKey -SoftwareName 'Lab Machine')`r`nif (`$k.Count -eq 1) { Uninstall-ChocolateyPackage -PackageName 'labchoco.install' -FileType 'exe' -SilentArgs '/S' -File (`$k[0].UninstallString -replace '`"', '') }"
    New-LabChocoPackage 'labchoco.install' '1.0.0' @() @{ 'labmachine.exe' = $setup } $inst $uninst
    New-LabChocoPackage 'labchoco' '1.0.0' @('labchoco.install') @{} $null $null
    $exe = "$env:SystemRoot\System32\whoami.exe"
    $un = "Get-ChildItem Env: | Where-Object { `$_.Name -match '^(SCOOP|ChocolateyInstall|UNIINSTALLER)' } | ForEach-Object { `"`$(`$_.Name)=`$(`$_.Value)`" } | Set-Content '$envDump\choco-env.txt' -Encoding UTF8"
    New-LabChocoPackage 'labchocoport' '1.0.0' @() @{ 'labchocoport.exe' = $exe } $null $un
    foreach ($id in 'labchoco', 'labchocoport') {
        $code = Invoke-Choco "install-$id" @('install', $id, '--source', "$MgrWork\feed", '-y', '--no-progress', '--no-color')
        if ($code -ne 0) { throw "choco install $id exited $code; see mgr-choco-install-$id.json" }
    }
    Step 'chocolatey packages installed'
}

# --- Scenario entry points ---------------------------------------------------------------------------------------------------------------------------------------

# The setup of scoop-app and choco-batch: runs after the program installs and before s1, so the new files are what the scenario's removal must take.
function Invoke-ManagersSetup([string]$Which) {
    New-Item $MgrWork -ItemType Directory -Force | Out-Null
    if ($Which -eq 'scoop') { Install-LabScoop; Install-LabScoopApp }
    elseif ($Which -eq 'choco') { Install-LabChoco; Install-LabChocoPackages }
    else { throw "unknown managers setup '$Which'" }
}

# The probe (docs/package-managers.md slice 0): every dump is a file in C:\out; nothing here is judged except that the two managers could be laid out.
function Invoke-ManagersProbe {
    New-Item $MgrWork -ItemType Directory -Force | Out-Null
    $report = [ordered]@{ scoop = [ordered]@{}; choco = [ordered]@{} }
    try {
        Install-LabScoop
        $report.scoop.version = Get-Content "$ScoopRoot\apps\scoop\current\scoop-version.txt" -ErrorAction SilentlyContinue
        Install-LabScoopApp
        $null = Invoke-Scoop 'list' @('list')
        $null = Invoke-Scoop 'config' @('config')
        Save-Text 'mgr-scoop-config.json.txt' (Get-Content "$env:USERPROFILE\.config\scoop\config.json" -Raw -ErrorAction SilentlyContinue)
        Save-Text 'mgr-scoop-icacls.txt' ((& icacls.exe $ScoopRoot) -join "`n")
        Save-Text 'mgr-scoop-links.txt' ((Get-ChildItem "$ScoopRoot\apps" -Recurse -Depth 3 -Force -ErrorAction SilentlyContinue | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint } |
            ForEach-Object { "$($_.FullName) -> $($_.Target -join ';')" }) -join "`n")
        Save-Text 'mgr-scoop-manifest.json.txt' (Get-Content "$ScoopRoot\apps\labscoop\current\manifest.json" -Raw -ErrorAction SilentlyContinue)
        Save-Text 'mgr-scoop-install.json.txt' (Get-Content "$ScoopRoot\apps\labscoop\current\install.json" -Raw -ErrorAction SilentlyContinue)
        Save-Text 'mgr-scoop-cache.txt' ((Get-ChildItem "$ScoopRoot\cache" -Force | ForEach-Object { $_.Name }) -join "`n")
        # uninstall with the app running: what Scoop does (exit code, message, what is left)
        $running = Start-Process "$ScoopRoot\apps\labscoop\current\labscoop.exe" -PassThru -ErrorAction SilentlyContinue
        $report.scoop.uninstallRunningExit = Invoke-Scoop 'uninstall-running' @('uninstall', 'labscoop')
        $report.scoop.leftAfterRunning = Test-Path "$ScoopRoot\apps\labscoop"
        if ($running -and -not $running.HasExited) { Stop-Process -Id $running.Id -Force -ErrorAction SilentlyContinue }
        if (Test-Path "$ScoopRoot\apps\labscoop") { $report.scoop.uninstallExit = Invoke-Scoop 'uninstall' @('uninstall', 'labscoop') }
        $report.scoop.leftAfterUninstall = Test-Path "$ScoopRoot\apps\labscoop"
        $report.scoop.persistAfter = Test-Path "$ScoopRoot\persist\labscoop"
        $report.scoop.cacheAfter = @(Get-ChildItem "$ScoopRoot\cache" -Filter 'labscoop#*' -ErrorAction SilentlyContinue).Count
    } catch { $report.scoop.error = "$_"; Step "probe scoop: $_" }
    try {
        Install-LabChoco
        $report.choco.version = (& "$ChocoRoot\choco.exe" --version) -join ''
        Install-LabChocoPackages
        $null = Invoke-Choco 'list-limit' @('list', '--limit-output', '--no-color')
        $null = Invoke-Choco 'list-local' @('list', '--local-only', '--no-color')
        Save-Text 'mgr-choco-icacls.txt' ((& icacls.exe $ChocoRoot) -join "`n")
        Save-Text 'mgr-choco-libs.txt' ((Get-ChildItem "$ChocoRoot\lib" -Recurse -Depth 2 -Force -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName }) -join "`n")
        Save-Text 'mgr-choco-dotchocolatey.txt' ((Get-ChildItem "$ChocoRoot\.chocolatey" -Recurse -Force -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName }) -join "`n")
        Save-Text 'mgr-choco-registry.txt' (Get-ChildItem "$ChocoRoot\.chocolatey" -Recurse -Filter '.registry' -Force -ErrorAction SilentlyContinue | ForEach-Object { "== $($_.FullName)`n" + (Get-Content -LiteralPath $_.FullName -Raw) } | Out-String)
        Save-Text 'mgr-choco-nuspecs.txt' (Get-ChildItem "$ChocoRoot\lib" -Recurse -Filter '*.nuspec' -Force -ErrorAction SilentlyContinue | ForEach-Object { "== $($_.FullName)`n" + (Get-Content -LiteralPath $_.FullName -Raw) } | Out-String)
        $report.choco.uninstallTwoIdExit = Invoke-Choco 'uninstall-two' @('uninstall', 'labchoco.install', 'labchoco', '-y', '--no-progress', '--no-color')
        $report.choco.uninstallPortExit = Invoke-Choco 'uninstall-port' @('uninstall', 'labchocoport', '-y', '--no-progress', '--no-color')
        $report.choco.libAfter = @(Get-ChildItem "$ChocoRoot\lib" -Directory -Filter 'labchoco*' -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
    } catch { $report.choco.error = "$_"; Step "probe choco: $_" }
    $report | ConvertTo-Json -Depth 6 | Set-Content "$out\managers-probe.json" -Encoding UTF8
}
