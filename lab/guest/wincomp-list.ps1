# Windows components list gate (scenario key wincompList, docs/windows-components.md S3), dot-sourced by run.ps1 right after the guard checks. Keep this file ASCII-only.
# The product's helper (uni-lab helper-serve, RedirectionGuard, System32-only DLLs, process-wide COM security) lists features and packages through the DISM API; this script
# records what PowerShell's own DISM module says about the same Windows first, and where DismHost.exe runs from while the helper works. The analyzer (rule 44) compares.
# Nothing here changes the guest.

function Save-JsonL($Obj, [string]$Name) { ConvertTo-Json -InputObject $Obj -Depth 8 | Set-Content "$out\$Name" -Encoding UTF8 }

function Invoke-WincompList {
    # 1. PowerShell's own view (the ground truth the API list must equal)
    $psFeatures = $null; $psFeaturesError = $null
    try { $psFeatures = @(Get-WindowsOptionalFeature -Online | ForEach-Object { [ordered]@{ name = $_.FeatureName; state = [string]$_.State } }) }
    catch { $psFeaturesError = ('0x{0:X8} {1}' -f $_.Exception.HResult, $_.Exception.Message) }
    $psPackages = $null; $psPackagesError = $null
    try { $psPackages = @(Get-WindowsPackage -Online | ForEach-Object { [ordered]@{ name = $_.PackageName; state = [string]$_.PackageState; release = [string]$_.ReleaseType } }) }
    catch { $psPackagesError = ('0x{0:X8} {1}' -f $_.Exception.HResult, $_.Exception.Message) }
    # the module's own per-package details: the same call the product's details request makes (a package whose info Windows refuses is refused by both)
    $psDetails = [ordered]@{}
    foreach ($p in @($psPackages)) {
        try { $x = Get-WindowsPackage -Online -PackageName $p.name; $psDetails[$p.name] = [ordered]@{ ok = $true; state = [string]$x.PackageState; release = [string]$x.ReleaseType; restart = [string]$x.RestartRequired } }
        catch { $psDetails[$p.name] = [ordered]@{ ok = $false; error = ('0x{0:X8} {1}' -f $_.Exception.HResult, $_.Exception.Message) } }
    }
    Save-JsonL ([ordered]@{ details = $psDetails; features = $psFeatures; featuresError = $psFeaturesError; packages = $psPackages; packagesError = $psPackagesError }) 'wcl-ps.json'
    Step "ps view: features $(@($psFeatures).Count) (error: $psFeaturesError), packages $(@($psPackages).Count)"

    # 2. a sampler in its own process: every DismHost.exe that appears, its image path and command line, and what appears in %TEMP% and C:\Windows\Temp
    $tmpBefore = @(Get-ChildItem $env:TEMP -Force -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
    $wtBefore = @(Get-ChildItem "$env:SystemRoot\Temp" -Force -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
    New-Item 'C:\wcl' -ItemType Directory -Force | Out-Null
    Set-Content 'C:\wcl\sampler.ps1' @'
$seen = @{}
for ($i = 0; $i -lt 6000; $i++) {
    foreach ($p in @(Get-Process -Name DismHost -ErrorAction SilentlyContinue)) {
        if (-not $seen.ContainsKey($p.Id)) {
            $path = $null; try { $path = $p.Path } catch { }
            $c = Get-CimInstance Win32_Process -Filter "ProcessId=$($p.Id)" -ErrorAction SilentlyContinue
            if ($c.ExecutablePath) { $path = $c.ExecutablePath }
            if (-not $path) { continue }   # the process ended before it could be read: tried again on the next pass
            $seen[$p.Id] = 1
            Add-Content 'C:\out\wcl-dismhost.txt' ("{0}|{1}|{2}" -f $p.Id, $path, $c.CommandLine)
        }
    }
    Start-Sleep -Milliseconds 30
}
'@
    $sampler = Start-Process "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -ArgumentList @('-NoProfile', '-File', 'C:\wcl\sampler.ps1') -PassThru -WindowStyle Hidden
    Start-Sleep -Seconds 2
    try {
        # 3. the product's helper, one request per session
        $null = Invoke-HelperKind 'components-list' 'op-0' 'h-comp'
        $i = 0
        foreach ($p in @($psPackages)) {
            $i++
            $null = Invoke-HelperKind "component-details=update=$($p.name)" 'op-0' "h-comp-pkg$i"
        }
        $null = Invoke-HelperKind 'component-details=feature=TelnetClient' 'op-0' 'h-comp-feat'
        $null = Invoke-HelperKind 'component-details=update=bad name' 'op-0' 'h-comp-bad'
        $null = Invoke-HelperKind 'components-list' 'op-0' 'h-comp-again'
    } finally {
        Start-Sleep -Seconds 1
        Stop-Process -Id $sampler.Id -Force -ErrorAction SilentlyContinue
    }
    Save-JsonL ([ordered]@{
        tempNew = @(Get-ChildItem $env:TEMP -Force -ErrorAction SilentlyContinue | Where-Object { $tmpBefore -notcontains $_.Name } | ForEach-Object { $_.Name })
        windowsTempNew = @(Get-ChildItem "$env:SystemRoot\Temp" -Force -ErrorAction SilentlyContinue | Where-Object { $wtBefore -notcontains $_.Name } | ForEach-Object { $_.Name })
        packageCount = @($psPackages).Count
    }) 'wcl-temp.json'
}
