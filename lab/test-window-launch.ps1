# Host-only fixtures for analyzer rules 32 and 45. No guest code or binaries run here.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..").Path
$dir = Join-Path $root "target\lab\window-tests-$([guid]::NewGuid().ToString('N'))"
New-Item $dir -ItemType Directory | Out-Null
$expected = @{}
function Add-Case([string]$Name, [string]$Kind, [string]$Verdict, [int]$Gaps, [switch]$Old, [switch]$Gap, [switch]$Missing, [switch]$Duplicate, [switch]$Broken) {
    $folder = Join-Path $dir $Name
    New-Item $folder -ItemType Directory | Out-Null
    $sc = @{ requireWindow = -not $Old }
    if ($Kind -eq 'portable') {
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
        @{ name = "$id sample"; ok = (-not $skip -and -not ($Broken -and $id -eq '1')); gap = $skip; detail = 'fixture' }
    }
    $sc | ConvertTo-Json | Set-Content "$folder\scenario.json" -Encoding ascii
    @{ rows = $rows } | ConvertTo-Json -Depth 4 | Set-Content "$folder\$Kind.json" -Encoding ascii
    '{"status":"done"}' | Set-Content "$folder\driver.json" -Encoding ascii
    '{"ok":true}' | Set-Content "$folder\done.json" -Encoding ascii
    '{"guest":true,"elevated":true}' | Set-Content "$folder\check.json" -Encoding ascii
    $expected[$Name] = @{ verdict = $Verdict; gaps = $Gaps }
}
try {
    Add-Case old-portable portable PASS 1 -Old
    Add-Case old-menu own-menu PASS 1 -Old -Gap
    foreach ($kind in 'portable', 'own-menu') {
        Add-Case "$kind-ready" $kind PASS 0
        Add-Case "$kind-skipped" $kind FAIL 0 -Gap
        Add-Case "$kind-incomplete" $kind FAIL 0 -Missing
        Add-Case "$kind-duplicate" $kind FAIL 0 -Duplicate
        Add-Case "$kind-failed" $kind FAIL 0 -Broken
    }
    $outcome = & "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PSScriptRoot\analyze.ps1" -RunDir $dir
    foreach ($name in $expected.Keys) {
        $result = Get-Content "$dir\_results\$name.json" -Raw -Encoding UTF8 | ConvertFrom-Json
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
