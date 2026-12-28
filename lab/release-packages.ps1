# Host only. Check downloaded release assets before mapping them into the guest. Never unpack or execute either here.
# Windows PowerShell launched by a test process may not auto-load the Get-FileHash function.
Import-Module -Name "$PSHOME\Modules\Microsoft.PowerShell.Utility\Microsoft.PowerShell.Utility.psd1" -ErrorAction Stop

function Copy-ReleasePackages([string]$Tag, $Release, [string]$Source, [string]$Stage) {
    if ($Tag -cnotmatch '\Av[0-9]+\.[0-9]+\.[0-9]+\z' -or $Release.tag_name -isnot [string] -or $Release.tag_name -cne $Tag -or
        $Release.draft -isnot [bool] -or $Release.draft -or $Release.prerelease -isnot [bool] -or $Release.prerelease) {
        throw "Expected a published stable release for $Tag"
    }
    $version = $Tag.Substring(1)
    $product = if ([version]$version -lt [version]'0.24.0') { 'Uniinstaller' } else { 'Uninstaller' }
    $stem = "$($product)_$($version)_x64"
    $packages = [ordered]@{ 'setup.exe' = "$stem-setup.exe"; 'portable.zip' = "$($stem)_portable.zip" }
    $hashes = @{}
    foreach ($dest in $packages.Keys) {
        $name = $packages[$dest]
        $matchesByName = @($Release.assets | Where-Object { $_.name -is [string] -and $_.name -eq $name })
        if ($matchesByName.Count -ne 1 -or $matchesByName[0].name -cne $name) { throw "Expected one asset named $name" }
        $asset = $matchesByName[0]
        if ($asset.digest -isnot [string] -or $asset.digest -cnotmatch '\Asha256:[0-9a-f]{64}\z') { throw "Missing SHA-256 for $name" }
        $inputFile = Get-Item -LiteralPath (Join-Path $Source $name) -Force
        if ($inputFile.PSIsContainer -or ($inputFile.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $inputFile.Length -ne $asset.size) {
            throw "Unexpected file or size for $name"
        }
        $copy = Join-Path $Stage $dest
        [IO.File]::Copy($inputFile.FullName, $copy, $false)
        $hashes[$dest] = (Get-FileHash -LiteralPath $copy -Algorithm SHA256).Hash.ToLowerInvariant()
        if ("sha256:$($hashes[$dest])" -cne $asset.digest) { throw "SHA-256 mismatch for $name" }
    }
    [ordered]@{ releasePackages = $true; requireWindow = $true; version = $version; setupHash = $hashes['setup.exe']; zipHash = $hashes['portable.zip'] }
}

function New-ReleaseScenario([string]$Tag, [string]$RepoRoot, [string]$Stage) {
    $metadata = & gh api --hostname github.com "repos/takeshilp/uniinstaller/releases/tags/$Tag"
    if ($LASTEXITCODE -ne 0) { throw "Could not read the GitHub release for $Tag" }
    $scenario = Copy-ReleasePackages $Tag ($metadata -join ' ' | ConvertFrom-Json) "$RepoRoot\target\releases\$Tag" $Stage

    # Keep build.ps1's package set, target and static CRT. Selecting only uni-lab changes the unified Windows
    # features and recompiles windows and uni-core after the full lab. Only the driver is copied from this build.
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
    $env:RUSTFLAGS = '-C target-feature=+crt-static'
    $env:CARGO_TARGET_DIR = "$RepoRoot\target\lab\cargo"
    & cargo build --release --locked -p uni-lab -p uni-cli --target x86_64-pc-windows-msvc --manifest-path "$RepoRoot\Cargo.toml" | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'Failed to build uni-lab' }
    Copy-Item -LiteralPath "$env:CARGO_TARGET_DIR\x86_64-pc-windows-msvc\release\uni-lab.exe" -Destination $Stage
    $driverHash = (Get-FileHash -LiteralPath "$Stage\uni-lab.exe").Hash
    @("GitHub release $Tag", "$($scenario.setupHash) setup.exe", "$($scenario.zipHash) portable.zip", "$driverHash uni-lab.exe") |
        Set-Content -LiteralPath "$Stage\build.txt" -Encoding ascii
    return $scenario
}
