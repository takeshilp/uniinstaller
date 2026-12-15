# Provisioned packages scenario (scenario key provisioned, docs/provisioned.md), dot-sourced by run.ps1 right after the s1 snapshot. Keep this file ASCII-only.
# It provisions the lab's bundle (ProvApp, provisioned only) and the plain twin (ProvTwin, also installed for this user) with DISM, then drives uni-lab: the lists, the
# blocks, the deprovision through the helper, the undo, the re-offer probe, the bundle nobody has (loss gate, staged samples, the cleanup task) and a crash after the intent.
# Every state is read here with its own code (not the product's) into prov-state-<step>.json, so the analyzer judges bytes. Nothing is ever done to the host.

$script:PvStore = 'SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore'
function Get-PvKeyNames([string]$Sub) {
    $k = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry64').OpenSubKey("$script:PvStore\$Sub")
    if ($null -eq $k) { return @() }
    $names = @($k.GetSubKeyNames() | Where-Object { $_ -like 'UniinstallerLab.*' } | Sort-Object)
    $k.Close()
    return $names
}
function Get-PvAllKeyNames([string]$Sub) {
    $k = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry64').OpenSubKey("$script:PvStore\$Sub")
    if ($null -eq $k) { return @() }
    $names = @($k.GetSubKeyNames() | Sort-Object)
    $k.Close()
    return $names
}
# One state, as Windows and the registry report it, for the lab's two families.
function Save-Prov([string]$Name) {
    $root = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry64').OpenSubKey($script:PvStore)
    $perUser = [ordered]@{}
    foreach ($sub in @($root.GetSubKeyNames() | Where-Object { $_ -like 'S-1-5-*' })) {
        $u = $root.OpenSubKey($sub)
        $row = [ordered]@{}
        foreach ($part in 'Applications', 'Deleted', 'EndOfLife') {
            $pk = $u.OpenSubKey($part)
            if ($null -ne $pk) { $row[$part] = @($pk.GetSubKeyNames() | Where-Object { $_ -like 'UniinstallerLab.*' } | Sort-Object); $pk.Close() }
        }
        $perUser['user'] = $row   # the SID itself is not kept (the lab has one account)
        $u.Close()
    }
    $root.Close()
    $prov = @(Get-AppxProvisionedPackage -Online | Where-Object { $_.DisplayName -like 'UniinstallerLab.*' } | ForEach-Object { $_.PackageName } | Sort-Object)
    $users = @(Get-AppxPackage -AllUsers | Where-Object { $_.Name -like 'UniinstallerLab.*' } | ForEach-Object { [ordered]@{ name = $_.Name; full = $_.PackageFullName; status = [string]$_.Status; users = @($_.PackageUserInformation | ForEach-Object { [string]$_.InstallState }) } })
    $dirs = @(Get-ChildItem "$env:ProgramFiles\WindowsApps" -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -like 'UniinstallerLab.*' } | ForEach-Object { $_.Name } | Sort-Object)
    $others = @(Get-AppxPackage -AllUsers | Where-Object { $_.Name -notlike 'UniinstallerLab.*' } | ForEach-Object { $_.PackageFullName } | Sort-Object)
    $data = if ($script:PvTwinFamily) { Test-Path -LiteralPath "$env:LOCALAPPDATA\Packages\$($script:PvTwinFamily)\LocalState\notes.txt" } else { $null }
    [ordered]@{
        applications = @(Get-PvKeyNames 'Applications'); deprovisioned = @(Get-PvKeyNames 'Deprovisioned'); inbox = @(Get-PvKeyNames 'InboxApplications')
        perUser = $perUser; cmdletProvisioned = $prov; packages = $users; windowsApps = $dirs; otherPackagesHash = (Get-Hash ($others -join '|')); otherPackagesCount = $others.Count
        twinData = $data; deprovisionedAll = (Get-PvAllKeyNames 'Deprovisioned').Count
    } | ConvertTo-Json -Depth 8 | Set-Content "$out\prov-state-$Name.json" -Encoding UTF8
}
function Get-PvEntry($list, [string]$Name) { @($list.provisioned | Where-Object { $_.fullName -like "$Name`_*" })[0] }
function Get-PvLatestOp {
    $dir = "$env:ProgramData\uniinstaller\$([Security.Principal.WindowsIdentity]::GetCurrent().User.Value)\operations"
    @(Get-ChildItem $dir -Directory | Sort-Object LastWriteTime | Select-Object -Last 1)[0].Name
}

function Invoke-ProvisionedScenario {
    $pv = $sc.provisioned
    $null = Import-Certificate -FilePath "$bin\$($pv.cer)" -CertStoreLocation Cert:\LocalMachine\TrustedPeople
    $setup = [ordered]@{}
    foreach ($file in $pv.twin, $pv.bundle) {
        try { $r = Add-AppxProvisionedPackage -Online -PackagePath "$bin\$file" -SkipLicense; $setup[$file] = 'ok'; Step "Add-AppxProvisionedPackage $file" }
        catch { $setup[$file] = "$($_.Exception.Message)"; Step "Add-AppxProvisionedPackage $file failed: $($_.Exception.Message)" }
    }
    Add-AppxPackage -Path "$bin\$($pv.twin)"; Step 'Add-AppxPackage twin'
    $twin = Get-AppxPackage -Name $pv.twinName
    $script:PvTwinFamily = $twin.PackageFamilyName
    $pubId = ($script:PvTwinFamily -split '_')[1]
    $appFamily = "$($pv.appName)_$pubId"
    # the bundle's own package is not for this user: if provisioning registered it, only this user's registration goes
    $mine = @(Get-AppxPackage -Name $pv.appName)
    foreach ($m in $mine) { Remove-AppxPackage -Package $m.PackageFullName; Step "Remove-AppxPackage $($m.PackageFullName) (the bundle is provisioned only)" }
    $dataFile = "$env:LOCALAPPDATA\Packages\$($script:PvTwinFamily)\LocalState\notes.txt"
    New-Item (Split-Path $dataFile) -ItemType Directory -Force | Out-Null
    Set-Content -LiteralPath $dataFile 'lab'
    $task = $null
    try { $task = Get-ScheduledTask -TaskPath '\Microsoft\Windows\AppxDeploymentClient\' -TaskName 'Pre-staged app cleanup' -ErrorAction Stop } catch { }
    [ordered]@{ setup = $setup; twinFamily = $script:PvTwinFamily; appFamily = $appFamily; build = [Environment]::OSVersion.Version.ToString(); cleanupTask = $(if ($task) { [string]$task.State } else { 'missing' }) } |
        ConvertTo-Json | Set-Content "$out\prov-setup.json" -Encoding UTF8
    Save-Prov 'p0'
    if ((Lab 'prov-list-0.json' @('provisioned')) -ne 0) { throw 'provisioned failed' }
    $null = Lab 'prov-state-twin-0.json' @('prov-state', $script:PvTwinFamily)
    $null = Lab 'prov-state-app-0.json' @('prov-state', $appFamily)
    # Drift check of msix::NON_REMOVABLE (rule 41, a RISK only): Windows' NonRemovable families of this user against the families uni-lab warns about.
    $nr = @(Get-AppxPackage | Where-Object { $_.NonRemovable -and -not $_.IsFramework } | ForEach-Object { $_.PackageFamilyName } | Sort-Object)
    [ordered]@{ families = $nr } | ConvertTo-Json | Set-Content "$out\nonremovable.json" -Encoding UTF8
    $null = Lab 'nonremovable-uni.json' @('non-removable')
    $list = Read-Json 'prov-list-0.json'
    $twinE = Get-PvEntry $list $pv.twinName; $appE = Get-PvEntry $list $pv.appName
    if ($null -eq $twinE -or $null -eq $appE) { throw "the lab packages are not in the provisioned list: twin $([bool]$twinE), bundle $([bool]$appE)" }

    # 2. blocks: a family that is part of Windows (PKG_SYSTEM) and an essential one, if present; the refusal comes before anything is created
    $sys = @($list.provisioned | Where-Object { $_.block -eq 'PKG_SYSTEM' })[0]
    if ($sys) { $null = Lab 'prov-block-system.json' @('deprovision', "msix:$($sys.family)", $sys.fullName) }
    $ess = @($list.provisioned | Where-Object { $_.block -eq 'PROV_ESSENTIAL' })[0]
    if ($ess) { $null = Lab 'prov-block-essential.json' @('deprovision', "msix:$($ess.family)", $ess.fullName) }
    Save-Prov 'p2'

    # 3. the twin through the helper (as the GUI does): the list entry goes, the user's own copy and its data stay
    $twinId = "msix:$($script:PvTwinFamily)"
    $null = Invoke-HelperKind "deprovision=$twinId=$($twinE.fullName)" 'op-0' 'h-dep-twin'
    Save-Prov 'p3'
    $null = Lab 'prov-state-twin-3.json' @('prov-state', $script:PvTwinFamily)
    $depOp = $null
    if (Test-Path "$out\h-dep-twin\op-deprovision.json") { $depOp = (Read-Json 'h-dep-twin\op-deprovision.json').id }

    # 4. the undo
    if ($depOp) { $null = Invoke-HelperKind 'reprovision' $depOp 'h-reprov-twin' }
    Save-Prov 'p4'
    $null = Lab 'prov-state-twin-4.json' @('prov-state', $script:PvTwinFamily)

    # 5. the re-offer probe: the twin removed for this user only, deprovisioned (nobody has it: loss gate confirmed), provisioned again; the markers before and after
    $twinNow = Get-AppxPackage -Name $pv.twinName
    if ($twinNow) { Remove-AppxPackage -Package $twinNow.PackageFullName; Step 'Remove-AppxPackage twin (re-offer probe)' }
    Save-Prov 'p5a'
    $null = Lab 'prov-reoffer-dep.json' @('deprovision', $twinId, $twinE.fullName, '--loss-ok')
    Save-Prov 'p5b'
    $reOp = $null
    if (Test-Path "$out\prov-reoffer-dep.json") { $reOp = (Read-Json 'prov-reoffer-dep.json').id }
    if ($reOp) { $null = Lab 'prov-reoffer-undo.json' @('reprovision', $reOp) }
    Save-Prov 'p5c'
    Add-AppxPackage -Path "$bin\$($pv.twin)"; Step 'Add-AppxPackage twin again'
    New-Item (Split-Path $dataFile) -ItemType Directory -Force | Out-Null; Set-Content -LiteralPath $dataFile 'lab'  # removing the package deleted its data
    # Windows deleted the staged files when nobody had the package any more (that is what the loss gate is for), so the twin is provisioned again by hand for the steps that follow
    $reprov = 'ok'
    try { $null = Add-AppxProvisionedPackage -Online -PackagePath "$bin\$($pv.twin)" -SkipLicense } catch { $reprov = "$($_.Exception.Message)" }
    Set-Content "$out\prov-twin-reprovision.txt" $reprov
    Step "Add-AppxProvisionedPackage twin again: $reprov"
    Save-Prov 'p5d'

    # 6. the bundle nobody has: the loss gate first (nothing may change), then with the confirmation, staged sampled, the cleanup task, the undo
    $appId = "msix:$appFamily"
    $null = Invoke-HelperKind "deprovision=$appId=$($appE.fullName)" 'op-0' 'h-dep-app-noloss'
    Save-Prov 'p6a'
    $null = Invoke-HelperKind "deprovision-loss=$appId=$($appE.fullName)" 'op-0' 'h-dep-app'
    $samples = @()
    $t0 = Get-Date
    foreach ($at in 0, 5, 30, 60) {
        $wait = $at - [int]((Get-Date) - $t0).TotalSeconds
        if ($wait -gt 0) { Start-Sleep $wait }
        $dirsNow = @(Get-ChildItem "$env:ProgramFiles\WindowsApps" -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -like "$($pv.appName)_*" } | ForEach-Object { $_.Name })
        $samples += [ordered]@{ at = "$at"; windowsApps = @($dirsNow); entry = @(Get-PvKeyNames 'Applications' | Where-Object { $_ -like "$($pv.appName)_*" }).Count }
    }
    $cleanup = [ordered]@{ before = $(if ($task) { [string](Get-ScheduledTask -TaskPath '\Microsoft\Windows\AppxDeploymentClient\' -TaskName 'Pre-staged app cleanup').State } else { 'missing' }); ran = $false; error = $null }
    if ($task) {
        try { Start-ScheduledTask -TaskPath '\Microsoft\Windows\AppxDeploymentClient\' -TaskName 'Pre-staged app cleanup'; $cleanup.ran = $true; Start-Sleep 20 } catch { $cleanup.error = "$($_.Exception.Message)" }
    }
    $afterDirs = @(Get-ChildItem "$env:ProgramFiles\WindowsApps" -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -like "$($pv.appName)_*" } | ForEach-Object { $_.Name })
    $samples += [ordered]@{ at = 'after-cleanup'; windowsApps = @($afterDirs); entry = @(Get-PvKeyNames 'Applications' | Where-Object { $_ -like "$($pv.appName)_*" }).Count }
    [ordered]@{ samples = $samples; cleanup = $cleanup } | ConvertTo-Json -Depth 6 | Set-Content "$out\prov-staged.json" -Encoding UTF8
    Save-Prov 'p6b'
    $null = Lab 'prov-state-app-6.json' @('prov-state', $appFamily)
    $appOp = $null
    if (Test-Path "$out\h-dep-app\op-deprovision-loss.json") { $appOp = (Read-Json 'h-dep-app\op-deprovision-loss.json').id }
    if ($appOp) { $null = Invoke-HelperKind 'reprovision' $appOp 'h-reprov-app' }
    Save-Prov 'p6c'
    $null = Lab 'prov-state-app-6c.json' @('prov-state', $appFamily)

    # 7. a crash right after the intent: the operation stays Running and the helper's reconcile does not settle it before the floor; then a real round trip puts the twin back
    $null = Lab 'prov-crash.json' @('deprovision', $twinId, $twinE.fullName, '--crash-after-intent')   # exit 99
    $crashOp = Get-PvLatestOp
    Set-Content "$out\prov-crash-op.txt" $crashOp
    $null = Invoke-HelperKind 'reconcile' $crashOp 'h-reconcile-crash'
    Save-Prov 'p7a'
    $null = Invoke-HelperKind "deprovision=$twinId=$($twinE.fullName)" 'op-0' 'h-dep-twin2'
    $op2 = $null
    if (Test-Path "$out\h-dep-twin2\op-deprovision.json") { $op2 = (Read-Json 'h-dep-twin2\op-deprovision.json').id }
    if ($op2) { $null = Invoke-HelperKind 'reprovision' $op2 'h-reprov-twin2' }
    Save-Prov 'pend'
    Save-Inventory $out 's5' $T; Step 's5'
}
