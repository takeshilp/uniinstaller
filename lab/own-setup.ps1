# Host only. Build the installer without signing material and copy it and the matching binary into a guest stage.
# Never invoke either here. The focused volume scenario keeps even its Cargo output separate from release artifacts.
param([Parameter(Mandatory)][string]$Stage, [switch]$Isolated)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
foreach ($v in 'TAURI_SIGNING_PRIVATE_KEY', 'TAURI_SIGNING_PRIVATE_KEY_PASSWORD', 'TAURI_SIGNING_PRIVATE_KEY_PATH') {
    Remove-Item -LiteralPath "Env:$v" -ErrorAction SilentlyContinue
}
$target = if ($Isolated) { "$root\target\lab\volume-app" } else { "$root\target" }
$env:CARGO_TARGET_DIR = $target
$labConf = "$root\target\lab\tauri-lab.json"
Set-Content -LiteralPath $labConf -Value '{"bundle":{"createUpdaterArtifacts":false}}' -Encoding ascii
$started = Get-Date
Push-Location $root
try {
    $ErrorActionPreference = 'Continue' # Tauri writes build progress to stderr
    & npm.cmd run tauri build -- --bundles nsis --config $labConf
    if ($LASTEXITCODE) { throw "lab installer build failed: $LASTEXITCODE" }
} finally {
    $ErrorActionPreference = 'Stop'
    Pop-Location
}
$setup = Get-ChildItem "$target\release\bundle\nsis\*-setup.exe" | Where-Object { $_.LastWriteTime -ge $started } |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $setup) { throw 'the own installer was not built' }
Copy-Item -LiteralPath $setup.FullName -Destination "$Stage\own-setup.exe"
Copy-Item -LiteralPath "$target\release\uniinstaller.exe" -Destination "$Stage\uniinstaller-release.exe"
