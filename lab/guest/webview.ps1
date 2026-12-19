# Dot-sourced only after run.ps1 has verified the guest and the read-only lab mapping.
$script:Rows = @()
function Test-Row([string]$Name, [scriptblock]$Body) {
    try { $r = & $Body }
    catch { $r = @{ ok = $false; detail = "exception: $($_.Exception.Message)" } }
    $ok = $r.ok -is [bool] -and $r.ok
    $script:Rows += [ordered]@{ name = $Name; ok = $ok; detail = [string]$r.detail }
    Step "$script:ScenarioName $Name -> $ok $($r.detail)"
}

# Some Sandbox images register an obsolete WebView2 version and retain multiple newer builds.
# shortcut: only a newer x64 runtime at the standard location is considered, add another measured layout if a later guest image needs it.
# Restrict the workaround to that mismatch, never a path supplied by the registry or scenario.
function Get-GuestWebViewFolder {
    if ($env:WEBVIEW2_BROWSER_EXECUTABLE_FOLDER) { return }
    $client = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
    if ((Get-ItemProperty "HKCU:\SOFTWARE\$client" -ErrorAction SilentlyContinue).pv) { return }
    $registered = (Get-ItemProperty "HKLM:\SOFTWARE\WOW6432Node\$client" -ErrorAction SilentlyContinue).pv
    $version = '^[0-9]{1,5}(\.[0-9]{1,5}){3}$'
    if (-not $registered -or $registered -notmatch $version) { return }
    $root = [Environment]::GetFolderPath('ProgramFilesX86')
    foreach ($part in 'Microsoft', 'EdgeWebView', 'Application') {
        $root = Join-Path $root $part
        $item = Get-Item -LiteralPath $root -ErrorAction SilentlyContinue
        if (-not $item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { return }
    }
    if (Test-Path -LiteralPath "$root\$registered") { return }
    $newest = Get-ChildItem -LiteralPath $root -Directory -Force |
        Where-Object { $_.Name -match $version -and [version]$_.Name -gt [version]$registered } |
        Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
    if (-not $newest) { Step "WebView2 version $registered is absent and no newer guest runtime exists"; return }
    $folder = $newest.FullName
    foreach ($path in $folder, "$folder\EBWebView", "$folder\EBWebView\x64") {
        $item = Get-Item -LiteralPath $path -ErrorAction SilentlyContinue
        if (-not $item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "unexpected WebView2 directory $path" }
    }
    foreach ($path in "$folder\msedgewebview2.exe", "$folder\EBWebView\x64\EmbeddedBrowserWebView.dll") {
        $item = Get-Item -LiteralPath $path -Force
        if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $item.VersionInfo.ProductVersion -ne $newest.Name) {
            throw "unexpected WebView2 binary $path ($($item.Attributes), $($item.VersionInfo.ProductVersion))"
        }
    }
    Step "WebView2 machine registration=$registered, guest GUI only uses $folder"
    return $folder
}

# Process inheritance only. Never change the guest's WebView2 registration or the environment of later commands.
function Start-WithWebView([string]$Folder, [scriptblock]$Launch) {
    $previous = $env:WEBVIEW2_BROWSER_EXECUTABLE_FOLDER
    try {
        if ($Folder) { $env:WEBVIEW2_BROWSER_EXECUTABLE_FOLDER = $Folder }
        & $Launch
    } finally { $env:WEBVIEW2_BROWSER_EXECUTABLE_FOLDER = $previous }
}

# A program with the standard user's token; returns its process id (not waited for: a short program may be gone before it could be looked up).
function Start-Medium([string]$Exe, [string[]]$ArgList, [switch]$Window) {
    $mode = @(if ($Window) { '--window' })
    $o = (& "$bin\uni-lab.exe" spawn-medium @mode $Exe @ArgList) -join "`n" | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or -not $o.pid -or $o.elevated -ne $false -or $o.integrity -ne 8192) { throw 'could not start a non-elevated medium process' }
    if ($Window) { Step "$script:ScenarioName window pid=$($o.pid) integrity=$($o.integrity) elevated=$($o.elevated)" }
    $script:Pids += [int]$o.pid
    return [int]$o.pid
}

function Get-LabLog([int]$ProcId) {
    $log = Join-Path ([IO.Path]::GetTempPath()) 'uniinstaller-lab.log'
    if (-not (Test-Path $log)) { return @() }
    @(Get-Content $log -Encoding UTF8 -ErrorAction SilentlyContinue | Where-Object { $_ -like "pid $($ProcId):*" })
}

# A visible native error box also has the title Uniinstaller. Require a call from the page in this process.
function Wait-GuestWindow([int]$ProcId) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while ($timer.Elapsed.TotalSeconds -lt 45) {
        $app = Get-Process -Id $ProcId -ErrorAction SilentlyContinue
        if (-not $app) { break }
        $lines = @(Get-LabLog $ProcId)
        if ($lines -like '*runtime unavailable*' -or $lines -like '*portable refused*') { break }
        if ($app.MainWindowHandle -ne 0 -and $app.MainWindowTitle -eq 'Uniinstaller' -and $lines -like '*frontend requested app_info') { return $true }
        Start-Sleep -Milliseconds 250
    }
    Step "No working window for pid $ProcId. App log: $($lines -join ' | ')"
    return $false
}
