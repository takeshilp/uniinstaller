# Host-only fixtures for analyzer rules 32, 45 and 53. No guest code or binaries run here.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..").Path
$dir = Join-Path $root "target\lab\window-tests-$([guid]::NewGuid().ToString('N'))"
New-Item $dir -ItemType Directory | Out-Null
$expected = @{}
function Add-Case([string]$Name, [string]$Kind, [string]$Verdict, [int]$Gaps, [switch]$Old, [switch]$Gap, [switch]$Missing, [switch]$Duplicate, [switch]$Broken) {
    $folder = Join-Path $dir $Name
    New-Item $folder -ItemType Directory | Out-Null
    $sc = @{ requireWindow = -not $Old }
    if ($Kind -eq 'release-packages') {
        $sc.releasePackages = $true; $sc.version = '1.2.3'
        $ids = 'zip', 'portable', 'setup', 'installed'
    } elseif ($Kind -eq 'portable') {
        $sc.portable = $true
        $ids = '0a', '0', '1', '1b', '2', '3'
        if (-not $Old) { $ids += '2b' }
    } else {
        $sc.ownMenu = $true
        $ids = '1', '1a', '1b', '2', '3', '3b', '4', '5', '5b', '6', '6b'
        if (-not $Old) { $ids += '5a' }
    }
    if ($Old) { $sc.Remove('requireWindow') }
    if ($Duplicate) { $ids[-1] = $ids[0] }
    $rows = foreach ($id in $ids) {
        if ($Missing -and $id -eq $ids[-1]) { continue }
        $skip = $Gap -and $id -eq $ids[-1]
        @{ name = "$id sample"; ok = (-not $skip -and -not ($Broken -and $id -eq $ids[0])); gap = $skip; detail = 'fixture' }
    }
    $sc | ConvertTo-Json | Set-Content "$folder\scenario.json" -Encoding ascii
    $record = @{ rows = $rows }
    if ($sc.releasePackages) {
        $record.version = $sc.version
        if ($Name -eq 'different-version') { $record.version = '1.2.2' }
        if ($Name -eq 'invalid-version') { $record.version = $true }
    }
    $record | ConvertTo-Json -Depth 4 | Set-Content "$folder\$Kind.json" -Encoding ascii
    '{"status":"done"}' | Set-Content "$folder\driver.json" -Encoding ascii
    '{"ok":true}' | Set-Content "$folder\done.json" -Encoding ascii
    '{"guest":true,"elevated":true}' | Set-Content "$folder\check.json" -Encoding ascii
    $expected[$Name] = @{ verdict = $Verdict; gaps = $Gaps }
}
# Work with inert files only, no GitHub request or executable in these host tests.
function Test-PackageStaging([string]$Root) {
    . "$PSScriptRoot\release-packages.ps1"
    $source = Join-Path $Root 'fixture'
    New-Item $source -ItemType Directory | Out-Null
    $assets = foreach ($name in 'Uninstaller_1.2.3_x64-setup.exe', 'Uninstaller_1.2.3_x64_portable.zip') {
        $path = Join-Path $source $name
        Set-Content -LiteralPath $path -Value "fixture for $name" -Encoding ascii
        @{ name = $name; digest = 'sha256:' + (Get-FileHash -LiteralPath $path).Hash.ToLowerInvariant(); size = (Get-Item $path).Length }
    }
    foreach ($case in 'valid','draft','prerelease','wrongTag','invalidTag','missing','duplicate','noDigest','tampered','badSize') {
        $stage = Join-Path $Root $case
        New-Item $stage -ItemType Directory | Out-Null
        $meta = @{ tag_name = 'v1.2.3'; draft = $false; prerelease = $false; assets = @($assets[0].Clone(), $assets[1].Clone()) }
        switch ($case) {
            'draft'      { $meta.draft = $true }
            'prerelease' { $meta.prerelease = $true }
            'wrongTag'   { $meta.tag_name = 'v0.0.0' }
            'invalidTag' { $meta.tag_name = $true }
            'missing'    { $meta.assets = @($assets[0]) }
            'duplicate'  { $meta.assets += $assets[0] }
            'noDigest'   { $meta.assets[0].digest = $null }
            'tampered'   { $meta.assets[1].digest = 'sha256:' + ('0' * 64) }
            'badSize'    { $meta.assets[0].size++ }
        }
        $errorText = $null
        try { $scenario = Copy-ReleasePackages 'v1.2.3' $meta $source $stage } catch { $errorText = $_.Exception.Message }
        if ($case -eq 'valid') {
            if ($errorText -or $scenario.version -ne '1.2.3' -or -not $scenario.requireWindow -or -not $scenario.releasePackages) { throw "valid package fixture failed: $errorText" }
            if ($scenario.setupHash -ne $assets[0].digest.Substring(7) -or $scenario.zipHash -ne $assets[1].digest.Substring(7)) { throw 'unbound SHA-256' }
        } elseif (-not $errorText) { throw "accepted $case release metadata" }
    }
    # Match the exact name on either side of the spelling change. Even an otherwise valid pair with the wrong name fails.
    foreach ($version in '0.15.0','0.24.0') {
        foreach ($product in 'Uniinstaller','Uninstaller') {
            $case = "$product-$version"
            $stage = Join-Path $Root $case
            New-Item $stage -ItemType Directory | Out-Null
            $pair = foreach ($asset in $assets) {
                $item = $asset.Clone()
                $item.name = $item.name.Replace('Uninstaller_1.2.3', "$($product)_$version")
                [IO.File]::Copy((Join-Path $source $asset.name), (Join-Path $source $item.name), $false)
                $item
            }
            $meta = @{ tag_name = "v$version"; draft = $false; prerelease = $false; assets = $pair }
            $errorText = $null
            try { $scenario = Copy-ReleasePackages "v$version" $meta $source $stage } catch { $errorText = $_.Exception.Message }
            if (($version -eq '0.15.0') -eq ($product -ceq 'Uniinstaller')) {
                if ($errorText -or $scenario.version -cne $version) { throw "valid $case failed: $errorText" }
            } elseif ($errorText -notlike 'Expected one asset named *') { throw "wrong brand not rejected for $case" }
        }
    }
    Write-Output '14 release input fixtures passed'
}

try {
    Test-PackageStaging $dir
    Add-Case different-version release-packages FAIL 0
    Add-Case invalid-version release-packages FAIL 0
    Add-Case old-portable portable PASS 1 -Old
    Add-Case old-menu own-menu PASS 1 -Old -Gap
    foreach ($kind in 'portable', 'own-menu', 'release-packages') {
        Add-Case "$kind-ready" $kind PASS 0
        Add-Case "$kind-skipped" $kind FAIL 0 -Gap
        Add-Case "$kind-incomplete" $kind FAIL 0 -Missing
        Add-Case "$kind-duplicate" $kind FAIL 0 -Duplicate
        Add-Case "$kind-failed" $kind FAIL 0 -Broken
    }
    $outcome = & "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PSScriptRoot\analyze.ps1" -RunDir $dir
    foreach ($name in $expected.Keys) {
        $result = Get-Content "$dir\_results\$name.json" -Raw -Encoding UTF8 | ConvertFrom-Json
        if ($name -eq 'release-packages-ready' -and ($result.releaseVersion -cne '1.2.3' -or -not $result.releasePackages)) {
            throw 'version or summary missing from the release result'
        }
        if ($result.verdict -ne $expected[$name].verdict -or @($result.gaps).Count -ne $expected[$name].gaps) {
            throw "$name unexpected verdict=$($result.verdict) gaps=$(@($result.gaps).Count) reasons=$($result.reasons)"
        }
    }
    if ($LASTEXITCODE -ne 1) { throw "expected a failing aggregate for the negative fixtures: $outcome" }
    Write-Output "$($expected.Count) window launch analyzer fixtures passed"
} finally {
    $actual = (Resolve-Path -LiteralPath $dir).Path
    if ($actual -eq $dir -and $actual.StartsWith("$root\target\lab\window-tests-") -and -not ((Get-Item -LiteralPath $actual).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        Remove-Item -LiteralPath $actual -Recurse -Force
    }
}
