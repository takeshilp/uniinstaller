# Host driver for the Windows Sandbox lab: builds, stages the guest input, launches one sandbox per scenario, waits, analyses.
# It never runs an installer, a guest script or uni-lab on this machine, and never deletes anything under target\lab\out.
# Keep this file ASCII-only.
param([string[]]$Scenario, [int]$TimeoutMin = 20, [switch]$StopStale, [switch]$VGpu, [ValidatePattern('\Av[0-9]+\.[0-9]+\.[0-9]+\z')][string]$ReleaseTag)   # -VGpu: the guest gets the virtual GPU (WebView2 diagnosis only)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if (-not (Get-Command wsb -ErrorAction SilentlyContinue)) { throw 'wsb.exe (Windows Sandbox CLI) not found: enable Windows Sandbox and update it' }

# One run at a time (build.ps1 rebuilds target\lab\build). The handle closes when this process exits, so no stale lock.
New-Item "$root\target\lab" -ItemType Directory -Force | Out-Null
try { $runLock = [IO.File]::Open("$root\target\lab\lab.lock", 'OpenOrCreate', 'ReadWrite', 'None') }
catch { throw 'another lab.ps1 run is active (target\lab\lab.lock is held)' }

function Get-SandboxIds {
    $ErrorActionPreference = 'Continue'
    $raw = (wsb list 2>$null) -join "`n"
    @([regex]::Matches($raw, '[0-9a-fA-F]{8}-(?:[0-9a-fA-F]{4}-){3}[0-9a-fA-F]{12}') | ForEach-Object { $_.Value })
}
# WindowsSandboxServer runs permanently even with no sandbox open, so it is not listed here.
function Get-SandboxProcs { @(Get-Process -Name WindowsSandbox, WindowsSandboxClient, WindowsSandboxRemoteSession -ErrorAction SilentlyContinue) }
function Test-SandboxRunning { ((Get-SandboxIds).Count -gt 0) -or ((Get-SandboxProcs).Count -gt 0) }
function Stop-Sandbox {
    $ErrorActionPreference = 'Continue'
    foreach ($id in Get-SandboxIds) { wsb stop --id $id | Out-Null }
    Get-SandboxProcs | Stop-Process -Force -ErrorAction SilentlyContinue
}
function Assert-NoSandbox {
    if (-not (Test-SandboxRunning)) { return }
    if (-not $StopStale) { throw "Windows Sandbox is already running (ids: $(Get-SandboxIds); processes: $((Get-SandboxProcs).ProcessName)). Close it or rerun with -StopStale." }
    Stop-Sandbox; Start-Sleep 10
    if (Test-SandboxRunning) { throw 'a running Windows Sandbox could not be stopped; close it by hand' }
}
function Wait-Guest([string]$Dir) {
    $start = Get-Date
    while (-not (Test-Path "$Dir\started.txt")) {
        if (((Get-Date) - $start).TotalMinutes -gt 3) { return 'not-started' }
        Start-Sleep 1
    }
    # Only once started.txt exists can "no sandbox" mean the guest exited early.
    $missing = 0; $rebootSeen = $null
    while (-not (Test-Path "$Dir\done.json")) {
        if (((Get-Date) - $start).TotalMinutes -gt $TimeoutMin) { return 'timeout' }
        if (Test-SandboxRunning) { $missing = 0 } else { $missing++ }
        # An in-guest restart (wincomp scenarios): the guest may vanish for a while and must run its logon command again; bounded wait, then 'reboot-lost'.
        if ((Test-Path "$Dir\reboot-requested.txt") -and -not (Test-Path "$Dir\phase2-started.txt")) {
            if (-not $rebootSeen) { $rebootSeen = Get-Date }
            if (((Get-Date) - $rebootSeen).TotalMinutes -gt 8) { return 'reboot-lost' }
            $missing = 0
        }
        if ($missing -ge 3) { return 'exited' }
        Start-Sleep 10
    }
    $doneAt = Get-Date
    while ((Test-SandboxRunning) -and ((Get-Date) - $doneAt).TotalSeconds -lt 120) { Start-Sleep 5 }
    return 'done'
}
function Escape-Xml([string]$text) { [Security.SecurityElement]::Escape($text) }

# The release-only smoke uses existing public packages. It is never part of a default run.
if ($PSBoundParameters.ContainsKey('ReleaseTag')) {
    if ($PSBoundParameters.ContainsKey('Scenario') -or $ReleaseTag -cnotmatch '\Av[0-9]+\.[0-9]+\.[0-9]+\z') { throw 'Use -ReleaseTag vX.Y.Z by itself' }
    $Scenario = @('release-packages')
    . "$PSScriptRoot\release-packages.ps1"
} else {
    $all = @(Get-ChildItem "$PSScriptRoot\scenarios\*.json" | ForEach-Object { $_.BaseName })
    $Scenario = @($Scenario | ForEach-Object { $_ -split ',' } | Where-Object { $_ })   # -File passes "a,b" as one string
    if (-not $Scenario) { $Scenario = $all }
    foreach ($name in $Scenario) { if ($all -notcontains $name) { throw "unknown scenario $name (known: $($all -join ', '))" } }
}
Assert-NoSandbox
# The isolated two-volume run needs only the lab driver and our own keyless build. Leave unrelated installers alone.
$volumeOnly = @($Scenario).Count -eq 1 -and $Scenario -contains 'volume-quarantine'
if (-not $ReleaseTag -and -not $volumeOnly) {
    & "$PSScriptRoot\build.ps1" -OwnSetup:(($Scenario -contains 'own-menu') -or ($Scenario -contains 'portable') -or ($Scenario -contains 'volume-quarantine')) -Managers:(@($Scenario | Where-Object { $_ -in 'managers-probe', 'scoop-app', 'choco-batch' }).Count -gt 0)
}
$run = Join-Path $root "target\lab\out\$(Get-Date -Format yyyyMMdd-HHmmss)"
$in = Join-Path $run '_in'   # the only folder the guest sees read-only; no host-executed script is ever in it
New-Item "$in\build" -ItemType Directory -Force | Out-Null
Copy-Item "$PSScriptRoot\guest" $in -Recurse
if ($ReleaseTag) {
    $packageScenario = New-ReleaseScenario $ReleaseTag $root "$in\build"
} elseif ($volumeOnly) {
    & "$PSScriptRoot\own-setup.ps1" -Stage "$in\build" -Isolated
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
    $env:RUSTFLAGS = '-C target-feature=+crt-static'
    $env:CARGO_TARGET_DIR = "$root\target\lab\cargo"
    & cargo build --locked --release -p uni-lab --target x86_64-pc-windows-msvc --manifest-path "$root\Cargo.toml"
    if ($LASTEXITCODE) { throw 'uni-lab build failed' }
    Copy-Item -LiteralPath "$root\target\lab\cargo\x86_64-pc-windows-msvc\release\uni-lab.exe" -Destination "$in\build"
    $hashes = @(Get-ChildItem "$in\build\*.exe" | ForEach-Object { "$((Get-FileHash -LiteralPath $_.FullName).Hash) $($_.Name)" })
    @("commit $(git -C $root rev-parse HEAD)", "dirty $([bool](git -C $root status --porcelain))") + $hashes |
        Set-Content -LiteralPath "$in\build\build.txt" -Encoding ascii
} else {
    Copy-Item "$root\target\lab\build\*" "$in\build" -Recurse
}
if ($Scenario -contains 'volume-quarantine') {
    . "$PSScriptRoot\volume-tools.ps1"
    Copy-VolumeTools $root "$in\build"
}
Copy-Item "$PSScriptRoot\.uniinstaller-lab" $in
Copy-Item "$in\build\build.txt" $run
$exitCode = 1
try {
    foreach ($name in $Scenario) {
        Assert-NoSandbox
        $dir = Join-Path $run $name
        New-Item $dir -ItemType Directory -Force | Out-Null
        if ($ReleaseTag) {
            $packageScenario | ConvertTo-Json | Set-Content -LiteralPath "$dir\scenario.json" -Encoding ascii
        } else {
            Copy-Item "$PSScriptRoot\scenarios\$name.json" "$dir\scenario.json"
        }
        $wsb = Join-Path $run "$name.wsb"   # outside every mapped folder
        $xml = @"
<Configuration>
  <vGPU>$(if ($VGpu) { 'Enable' } else { 'Disable' })</vGPU>
  <Networking>$(if ((Get-Content "$dir\scenario.json" -Raw | ConvertFrom-Json).network) { 'Default' } else { 'Disable' })</Networking>
  <ClipboardRedirection>Disable</ClipboardRedirection>
  <AudioInput>Disable</AudioInput>
  <MappedFolders>
    <MappedFolder>
      <HostFolder>$(Escape-Xml $in)</HostFolder>
      <SandboxFolder>C:\lab</SandboxFolder>
      <ReadOnly>true</ReadOnly>
    </MappedFolder>
    <MappedFolder>
      <HostFolder>$(Escape-Xml $dir)</HostFolder>
      <SandboxFolder>C:\out</SandboxFolder>
      <ReadOnly>false</ReadOnly>
    </MappedFolder>
  </MappedFolders>
  <LogonCommand>
    <Command>C:\lab\guest\run.cmd</Command>
  </LogonCommand>
</Configuration>
"@
        Set-Content $wsb $xml -Encoding UTF8
        Write-Host "[$name] launching Windows Sandbox"
        $launched = Get-Date
        if ($volumeOnly) { Start-Process -FilePath $wsb -WindowStyle Hidden }
        else { Start-Process -FilePath $wsb }
        $status = Wait-Guest $dir
        if (Test-SandboxRunning) { Stop-Sandbox; Start-Sleep 10 }   # also after 'done' if the guest did not close within 120 s
        [ordered]@{ status = $status; seconds = [int]((Get-Date) - $launched).TotalSeconds } |
            ConvertTo-Json -Depth 10 | Set-Content "$dir\driver.json" -Encoding UTF8
        Write-Host "[$name] $status"
        if ($status -eq 'not-started') { Write-Host 'Windows Sandbox did not start; stopping the run'; break }
    }
} finally {
    & "$PSScriptRoot\analyze.ps1" -RunDir $run
    $exitCode = $LASTEXITCODE
    $runLock.Dispose()
}
if ($ReleaseTag -and $exitCode -eq 0) {
    # Never accept an empty analysis or a result from a different scenario/version.
    $result = Get-Content -LiteralPath "$run\_results\release-packages.json" -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($result.verdict -isnot [string] -or $result.verdict -cne 'PASS' -or -not $result.releasePackages -or
        $result.releaseVersion -isnot [string] -or $result.releaseVersion -cne $packageScenario.version) {
        throw "No successful package result for $ReleaseTag"
    }
}
exit $exitCode
