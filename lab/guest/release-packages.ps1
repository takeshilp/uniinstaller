# Published binaries only. run.ps1 has checked the Sandbox guest, lab marker, release driver and read-only input mapping.
# Both windows run as Medium. Verify the page by UI Automation so releases predating the app_info log line also work.
$script:ScenarioName = 'release-packages'
$script:Pids = @()
$script:ReleaseProduct = if ([version]$sc.version -lt [version]'0.24.0') { 'Uniinstaller' } else { 'Uninstaller' }

function Expand-PortablePackage([string]$Archive, [string]$Destination) {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($Archive)
    try {
        $names = 'portable', 'uni.exe', 'uniinstaller.exe'
        if ($zip.Entries.Count -ne 3 -or @(Compare-Object $names @($zip.Entries.FullName) -CaseSensitive).Count) { throw 'unexpected portable ZIP contents' }
        if ($zip.GetEntry('portable').Length -ne 0) { throw 'the portable marker is not empty' }
        New-Item -Path $Destination -ItemType Directory | Out-Null
        foreach ($name in $names) {
            # No archive-provided path is ever passed to the filesystem.
            [IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry($name), (Join-Path $Destination $name))
        }
    } finally { $zip.Dispose() }
}

function Test-PackageVersions([string]$Kind, [string]$Dir) {
    $gui = Get-Item -LiteralPath "$Dir\uniinstaller.exe"
    $cli = Get-Item -LiteralPath "$Dir\uni.exe"
    if ($gui.VersionInfo.ProductName -cne $script:ReleaseProduct) { throw "unexpected $Kind product name" }
    if ($gui.VersionInfo.ProductVersion -cne $sc.version) { throw "unexpected $Kind GUI version $($gui.VersionInfo.ProductVersion)" }
    $p = Start-Process $cli.FullName -ArgumentList '--version' -WindowStyle Hidden -PassThru -RedirectStandardOutput "$out\$Kind-cli.txt" -RedirectStandardError "$out\$Kind-cli.err"
    $code = Wait-Exit $p 1 "$Kind CLI version"
    # Version 0.15.0 also printed usage after the first line.
    $version = Get-Content -LiteralPath "$out\$Kind-cli.txt" -First 1 -Encoding UTF8
    if ($code -ne 0 -or $version -cne "uni $($sc.version)") { throw "$Kind CLI version '$version', exit $code" }
    $hash = (Get-FileHash -LiteralPath $cli.FullName).Hash
    if ($Kind -eq 'portable') { $script:PortableCliHash = $hash }
    elseif ($hash -ne $script:PortableCliHash) { throw 'the installed CLI differs from the one in the ZIP' }
    [ordered]@{ ok = $true; detail = "GUI $($gui.VersionInfo.ProductVersion), CLI $version, exit $code, CLI SHA-256 $hash, GUI SHA-256 $((Get-FileHash -LiteralPath $gui.FullName).Hash)" }
}

# shortcut: the published Russian UI must expose its Settings button, update this probe if that control or its accessible name changes.
function Test-PackageWindow([string]$Dir, [bool]$Portable) {
    Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
    $condition = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::Button)
    $settings = [regex]::Unescape('\u041d\u0430\u0441\u0442\u0440\u043e\u0439\u043a\u0438')
    $procId = Start-WithWebView (Get-GuestWebViewFolder) { Start-Medium "$Dir\uniinstaller.exe" @() -Window }
    $app = Get-Process -Id $procId
    try {
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $rendered = $false
        do {
            Start-Sleep -Milliseconds 400
            $app.Refresh()
            if ($app.HasExited) { throw "the GUI exited early ($($app.ExitCode))" }
            if ($app.MainWindowHandle -eq 0 -or $app.MainWindowTitle -cne $script:ReleaseProduct) { continue }
            try {
                $window = [Windows.Automation.AutomationElement]::FromHandle($app.MainWindowHandle)
                $buttons = $window.FindAll([Windows.Automation.TreeScope]::Descendants, $condition)
                $rendered = @($buttons | Where-Object { $_.Current.Name -like "*$settings*" -and -not $_.Current.IsOffscreen }).Count -gt 0
            } catch [Windows.Automation.ElementNotAvailableException] { continue }
        } while (-not $rendered -and $timer.Elapsed.TotalSeconds -lt 35)
        $local = "$env:LOCALAPPDATA\io.github.takeshilp.uniinstaller"
        $profile = if ($Portable) { "$Dir\portable-data\webview\EBWebView" } else { "$local\EBWebView" }
        $made = Test-Path -LiteralPath $profile -PathType Container
        $isolated = if ($Portable) { -not (Test-Path -LiteralPath $local) -and -not (Test-Path -LiteralPath "$env:APPDATA\io.github.takeshilp.uniinstaller") }
                    else { -not (Test-Path -LiteralPath "$Dir\portable-data") }
        [ordered]@{ ok = ($rendered -and $made -and $isolated -and -not $app.HasExited); detail = "Settings visible=$rendered, profile=$made, isolated=$isolated, pid=$procId, seconds=$([math]::Round($timer.Elapsed.TotalSeconds,1))" }
    } finally {
        if (-not $app.HasExited) { $app.Kill(); [void]$app.WaitForExit(5000) }
    }
}

function Invoke-ReleasePackages {
    $setup = "$bin\setup.exe"
    $archive = "$bin\portable.zip"
    if ((Get-FileHash -LiteralPath $setup).Hash -ne $sc.setupHash -or (Get-FileHash -LiteralPath $archive).Hash -ne $sc.zipHash) { throw 'the copied packages changed' }
    $private = "$env:USERPROFILE\UniPortable"
    $installed = "$env:LOCALAPPDATA\Uniinstaller"
    # Check the portable profile before the installer can create its own AppData folders.
    Test-Row 'zip archive, GUI and CLI versions' {
        Expand-PortablePackage $archive $private
        Test-PackageVersions 'portable' $private
    }
    Test-Row 'portable window and private profile' {
        if (-not $script:Rows[-1].ok) { throw 'portable package check failed' }
        Test-PackageWindow $private $true
    }
    Test-Row 'setup installer, GUI and CLI versions' {
        $info = (Get-Item -LiteralPath $setup).VersionInfo
        if ($info.ProductName -cne $script:ReleaseProduct) { throw 'unexpected installer product name' }
        $version = $info.ProductVersion
        if ($version -cne $sc.version) { throw "unexpected installer version $version" }
        $p = Start-Process $setup -ArgumentList '/S' -PassThru
        $code = Wait-Exit $p 5 'published installer'
        if ($code -ne 0) { throw "installer exit $code" }
        $result = Test-PackageVersions 'installed' $installed
        $result.detail = "installer $version exit $code, $($result.detail)"
        $result
    }
    Test-Row 'installed window and profile' {
        if (-not $script:Rows[-1].ok) { throw 'installed package check failed' }
        Test-PackageWindow $installed $false
    }
    [ordered]@{ version = $sc.version; rows = $script:Rows } | ConvertTo-Json -Depth 5 | Set-Content "$out\release-packages.json" -Encoding UTF8
}
