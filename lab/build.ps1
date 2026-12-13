# Host: builds everything the guest needs into target\lab\build. It never runs any of it. Keep this file ASCII-only.
# -Managers also fetches the pinned Scoop release and Chocolatey nupkg of the package-manager scenarios (docs/package-managers.md): checked against a SHA-256, never executed here.
# -OwnSetup also builds the product's own installer (the own-menu scenario, docs/explorer-menu.md) and keeps the release uniinstaller.exe (the portable scenario): a release build, minutes long, without any signing key.
param([switch]$OwnSetup, [switch]$Managers)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$build = Join-Path $root 'target\lab\build'
if ($build -notmatch '\\target\\lab\\build$') { throw "unexpected build dir $build" }
$tools = Join-Path $root 'target\lab\tools'
function Invoke-Native([string]$Exe, [string[]]$ArgList) {
    $ErrorActionPreference = 'Continue'  # PowerShell 5.1 turns native stderr into errors under Stop
    & $Exe @ArgList
    if ($LASTEXITCODE -ne 0) { throw "$Exe failed with exit code $LASTEXITCODE" }
}
Remove-Item $build -Recurse -Force -ErrorAction SilentlyContinue   # build output only; never mapped into a guest
New-Item "$build\payload" -ItemType Directory -Force | Out-Null
$payload = "$build\payload\labapp.exe"
Copy-Item "$env:SystemRoot\System32\whoami.exe" $payload
Set-Content "$build\payload\readme.txt" 'Uniinstaller lab test program. Inert.' -Encoding ascii
# The lab's lock holder: a window program (no console), so Restart Manager may close it (lab/apps/lockholder.cs).
Add-Type -Path "$PSScriptRoot\apps\lockholder.cs" -OutputAssembly "$build\lockholder.exe" -OutputType WindowsApplication -ReferencedAssemblies System.Windows.Forms
# The fake Steam of the launcher scenarios (lab/apps/fakesteam.cs): a window program too. The guest copies it to C:\LabSteam\steam.exe.
Add-Type -Path "$PSScriptRoot\apps\fakesteam.cs" -OutputAssembly "$build\fakesteam.exe" -OutputType WindowsApplication
# The uninstaller of no known kind of the quiet-uninstall batch scenario (lab/apps/labask.cs); the NSIS app "Lab Ask" below embeds it.
Add-Type -Path "$PSScriptRoot\apps\labask.cs" -OutputAssembly "$build\labask.exe" -OutputType WindowsApplication -ReferencedAssemblies System.Windows.Forms

$makensis = @("$env:LOCALAPPDATA\tauri\NSIS\makensis.exe", (Get-Command makensis -ErrorAction SilentlyContinue).Source) |
    Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $makensis) { throw 'NSIS not found: run "npm run tauri build" once (Tauri downloads NSIS) or put makensis on PATH' }
$nsis = @(
    @{ Out = 'labnotes.exe';   D = @('NAME=Lab Notes', 'KEY=LabNotes', 'EXE=labnotes.exe', 'USER', 'DOCS', 'JUNCTION') },
    @{ Out = 'labmany.exe';    D = @('NAME=Lab Many', 'KEY=LabMany', 'EXE=labmany.exe', 'USER', 'LINKS') },
    @{ Out = 'labbroken.exe';  D = @('NAME=Lab Broken', 'KEY=LabBroken', 'EXE=labbroken.exe', 'USER') },
    @{ Out = 'labportable.exe'; D = @('NAME=Lab Portable', 'KEY=LabPortable', 'EXE=labportable.exe', 'USER', 'NOARP') },
    @{ Out = 'labsvc.exe';     D = @('NAME=Lab Service Tool', 'KEY=LabServiceTool', 'EXE=labsvc.exe', 'SERVICE', 'FOLDERS') },
    @{ Out = 'labstartup.exe'; D = @('NAME=Lab Startup Tool', 'KEY=LabStartup', 'EXE=labstartup.exe', 'SERVICE', 'STARTUP') },
    @{ Out = 'labbrowser.exe'; D = @('NAME=Lab Browser Tool', 'KEY=LabBrowser', 'EXE=labbrowser.exe', 'BROWSER') },
    @{ Out = 'labmachine.exe'; D = @('NAME=Lab Machine', 'KEY=LabMachine', 'EXE=labmachine.exe') },
    @{ Out = 'lablook.exe';    D = @('NAME=Lab Look', 'KEY=LabLook', 'EXE=lablook.exe') },
    @{ Out = 'labsuite.exe';   D = @('NAME=Lab Suite', 'KEY=LabSuite', 'EXE=labsuite.exe', 'SHARED_DLL') },
    @{ Out = 'labplugin.exe';  D = @('NAME=Lab Suite Plugin', 'KEY=LabSuitePlugin', 'EXE=labplugin.exe', 'SHARED_DLL',
                                     'DIR=$PROGRAMFILES64\Lab Vendor\Lab Suite\Plugin', 'REGKEY=SOFTWARE\Lab Vendor\Lab Suite\Plugin') },
    @{ Out = 'labeditor1.exe'; D = @('NAME=Lab Editor 1', 'KEY=LabEditor1', 'EXE=labeditor1.exe', 'EDITOR', 'VERSION=1.0') },
    @{ Out = 'labeditor2.exe'; D = @('NAME=Lab Editor 2', 'KEY=LabEditor2', 'EXE=labeditor2.exe', 'EDITOR', 'VERSION=2.0') },
    @{ Out = 'labtrace.exe';   D = @('NAME=Lab Trace', 'KEY=LabTrace', 'EXE=labtrace.exe', 'MODIFY', 'BACKGROUND') },
    @{ Out = 'labtrail.exe';   D = @('NAME=Lab Trail', 'KEY=LabTrail', 'EXE=labtrail.exe', 'USER', 'TRAIL') },
    @{ Out = 'labquiet.exe';   D = @('NAME=Lab Quiet', 'KEY=LabQuiet', 'EXE=labquiet.exe', 'USER', 'UIUNINST') },
    @{ Out = 'labask-setup.exe'; D = @('NAME=Lab Ask', 'KEY=LabAsk', 'EXE=labaskapp.exe', 'USER', 'ASKUNINST', "ASKEXE=$build\labask.exe") },
    @{ Out = 'labhidden.exe';  D = @('NAME=Lab Hidden', 'KEY=LabHidden', 'EXE=labhidden.exe', 'USER', 'HIDDEN') },
    @{ Out = 'labpluginhidden.exe'; D = @('NAME=Lab Suite Plugin', 'KEY=LabSuitePlugin', 'EXE=labplugin.exe', 'SHARED_DLL', 'HIDDEN',
                                     'DIR=$PROGRAMFILES64\Lab Vendor\Lab Suite\Plugin', 'REGKEY=SOFTWARE\Lab Vendor\Lab Suite\Plugin') }
)
foreach ($app in $nsis) {
    $defs = @($app.D | ForEach-Object { "/D$_" }) + @("/DOUT=$build\$($app.Out)", "/DPAYLOAD=$payload", '/V2', "$PSScriptRoot\apps\app.nsi")
    Invoke-Native $makensis $defs
}

# Inno Setup test app (docs/quiet.md): the compiler is a developer tool the lab needs only for the quiet scenarios; without it they cannot run, nothing else changes.
$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") |
    Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if ($iscc) {
    Invoke-Native $iscc @("/DPayload=$payload", "/O$build", '/Q', "$PSScriptRoot\apps\labinno.iss")
    Invoke-Native $iscc @("/DPayload=$payload", "/O$build", '/Q', "$PSScriptRoot\apps\labinnokeep.iss")   # the log scenario inno-keep (docs/inno.md)
}
else { Write-Host 'Inno test apps not built: ISCC not found (the batch-quiet and inno-* scenarios will fail without labinno.exe and labinnokeep.exe)' }

$wix = "$tools\wix\wix.exe"
if (-not (Test-Path $wix)) { Invoke-Native 'dotnet' @('tool', 'install', 'wix', '--version', '5.0.2', '--tool-path', "$tools\wix") }
$msis = @(
    @{ Out = 'labmsi-x64.msi'; Arch = 'x64'; D = @('Name=Lab Msi', 'Exe=labmsi.exe', 'RunName=LabMsi', 'SetLoc=1', 'Keep=0', 'Shared=0',
        'ProductCode={6C1A0B52-3D4E-4F60-9A71-0B2C3D4E5F01}', 'UpgradeCode={6C1A0B52-3D4E-4F60-9A71-0B2C3D4E5F11}') },
    @{ Out = 'labmsi-x86.msi'; Arch = 'x86'; D = @('Name=Lab Msi Bare', 'Exe=labmsibare.exe', 'RunName=LabMsiBare', 'SetLoc=0', 'Keep=0', 'Shared=0',
        'ProductCode={6C1A0B52-3D4E-4F60-9A71-0B2C3D4E5F02}', 'UpgradeCode={6C1A0B52-3D4E-4F60-9A71-0B2C3D4E5F12}') },
    # msi-keep: Keep=1 needs Shared=1 (the folders are declared in the Shared block). The twin shares the Lab Shared Data component.
    @{ Out = 'labmsi-keep.msi'; Arch = 'x64'; D = @('Name=Lab Msi Keep', 'Exe=labmsikeep.exe', 'RunName=LabMsiKeep', 'SetLoc=1', 'Keep=1', 'Shared=1',
        'ProductCode={6C1A0B52-3D4E-4F60-9A71-0B2C3D4E5F03}', 'UpgradeCode={6C1A0B52-3D4E-4F60-9A71-0B2C3D4E5F13}') },
    @{ Out = 'labmsi-twin.msi'; Arch = 'x64'; D = @('Name=Lab Msi Twin', 'Exe=labmsitwin.exe', 'RunName=LabMsiTwin', 'SetLoc=1', 'Keep=0', 'Shared=1',
        'ProductCode={6C1A0B52-3D4E-4F60-9A71-0B2C3D4E5F04}', 'UpgradeCode={6C1A0B52-3D4E-4F60-9A71-0B2C3D4E5F14}') }
)
foreach ($msi in $msis) {
    $defs = @('build', '-arch', $msi.Arch)
    foreach ($def in $msi.D + "PayloadDir=$build\payload") { $defs += '-d'; $defs += $def }
    Invoke-Native $wix ($defs + @("$PSScriptRoot\apps\labmsi.wxs", '-o', "$build\$($msi.Out)"))
}

# Store-app stand-ins for the msix-user scenario (docs/store-apps.md): two small signed MSIX packages (the app and a control twin). The certificate
# is made in memory for every build, its subject is the manifest's publisher, only its public part (.cer) goes into the build folder; the key and
# its password stay in target\lab\tools\sign (never mapped into a guest, never in the repo).
$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64" -Directory -ErrorAction SilentlyContinue | Sort-Object FullName -Descending |
    Where-Object { (Test-Path "$($_.FullName)\makeappx.exe") -and (Test-Path "$($_.FullName)\signtool.exe") } | Select-Object -First 1
if (-not $sdk) { throw 'makeappx.exe and signtool.exe not found: install the Windows SDK (Windows Kits\10\bin\<version>\x64)' }
$sign = "$tools\sign"
Remove-Item $sign -Recurse -Force -ErrorAction SilentlyContinue
New-Item $sign -ItemType Directory -Force | Out-Null
$rsa = [Security.Cryptography.RSA]::Create(2048)
$req = New-Object Security.Cryptography.X509Certificates.CertificateRequest('CN=Uniinstaller Lab', $rsa, [Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1)
$req.CertificateExtensions.Add((New-Object Security.Cryptography.X509Certificates.X509BasicConstraintsExtension($false, $false, 0, $true)))
$req.CertificateExtensions.Add((New-Object Security.Cryptography.X509Certificates.X509KeyUsageExtension([Security.Cryptography.X509Certificates.X509KeyUsageFlags]::DigitalSignature, $true)))
$oids = New-Object Security.Cryptography.OidCollection
[void]$oids.Add((New-Object Security.Cryptography.Oid('1.3.6.1.5.5.7.3.3')))
$req.CertificateExtensions.Add((New-Object Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension($oids, $true)))
$cert = $req.CreateSelfSigned([DateTimeOffset]::UtcNow.AddDays(-1), [DateTimeOffset]::UtcNow.AddYears(1))
$pfxPass = [guid]::NewGuid().ToString('N')
[IO.File]::WriteAllBytes("$sign\labstore.pfx", $cert.Export([Security.Cryptography.X509Certificates.X509ContentType]::Pfx, $pfxPass))
[IO.File]::WriteAllBytes("$build\labstore.cer", $cert.Export([Security.Cryptography.X509Certificates.X509ContentType]::Cert))
Add-Type -AssemblyName System.Drawing
function New-LabPng([string]$Path, [int]$Size) {
    $bmp = New-Object System.Drawing.Bitmap($Size, $Size)
    $g = [System.Drawing.Graphics]::FromImage($bmp); $g.Clear([System.Drawing.Color]::FromArgb(45, 108, 223)); $g.Dispose()
    $bmp.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
}
foreach ($pkg in @(@{ Name = 'UniinstallerLab.StoreApp'; Display = 'Lab Store App'; Out = 'labstore.msix' }, @{ Name = 'UniinstallerLab.StoreTwin'; Display = 'Lab Store Twin'; Out = 'labtwin.msix' })) {
    $layout = "$sign\layout-$($pkg.Name)"
    New-Item "$layout\Assets" -ItemType Directory -Force | Out-Null
    Add-Type -Path "$PSScriptRoot\apps\labstore.cs" -OutputAssembly "$layout\labstore.exe" -OutputType WindowsApplication -ReferencedAssemblies System.Windows.Forms
    New-LabPng "$layout\Assets\StoreLogo.png" 50; New-LabPng "$layout\Assets\Square150x150Logo.png" 150; New-LabPng "$layout\Assets\Square44x44Logo.png" 44
    $xml = (Get-Content "$PSScriptRoot\apps\labstore\AppxManifest.xml" -Raw).Replace('@NAME@', $pkg.Name).Replace('@DISPLAY@', $pkg.Display)
    [IO.File]::WriteAllText("$layout\AppxManifest.xml", $xml, (New-Object Text.UTF8Encoding($false)))
    Invoke-Native "$($sdk.FullName)\makeappx.exe" @('pack', '/o', '/d', $layout, '/p', "$build\$($pkg.Out)")
    Invoke-Native "$($sdk.FullName)\signtool.exe" @('sign', '/fd', 'SHA256', '/f', "$sign\labstore.pfx", '/p', $pfxPass, "$build\$($pkg.Out)")
}

# Provisioned-package stand-ins for the msix-provisioned scenario (docs/provisioned.md): labprovtwin.msix, a plain package, and labprov.msixbundle, a bundle around one x64
# package whose DisplayName is an ms-resource string (resources.pri from makepri) and whose bundle version (1.1.0.0) differs from the package's (1.0.0.0), like Microsoft's
# own bundles. Same certificate as above; nothing here is installed or provisioned on this machine.
$makepri = "$($sdk.FullName)\makepri.exe"
if (-not (Test-Path $makepri)) { throw 'makepri.exe not found next to makeappx.exe' }
$provManifest = (Get-Content "$PSScriptRoot\apps\labstore\AppxManifest.xml" -Raw)
$layout = "$sign\layout-UniinstallerLab.ProvTwin"
New-Item "$layout\Assets" -ItemType Directory -Force | Out-Null
Add-Type -Path "$PSScriptRoot\apps\labstore.cs" -OutputAssembly "$layout\labstore.exe" -OutputType WindowsApplication -ReferencedAssemblies System.Windows.Forms
New-LabPng "$layout\Assets\StoreLogo.png" 50; New-LabPng "$layout\Assets\Square150x150Logo.png" 150; New-LabPng "$layout\Assets\Square44x44Logo.png" 44
[IO.File]::WriteAllText("$layout\AppxManifest.xml", $provManifest.Replace('@NAME@', 'UniinstallerLab.ProvTwin').Replace('@DISPLAY@', 'Lab Prov Twin'), (New-Object Text.UTF8Encoding($false)))
Invoke-Native "$($sdk.FullName)\makeappx.exe" @('pack', '/o', '/d', $layout, '/p', "$build\labprovtwin.msix")
Invoke-Native "$($sdk.FullName)\signtool.exe" @('sign', '/fd', 'SHA256', '/f', "$sign\labstore.pfx", '/p', $pfxPass, "$build\labprovtwin.msix")
$layout = "$sign\layout-UniinstallerLab.ProvApp"
$bundleDir = "$sign\bundle-UniinstallerLab.ProvApp"
New-Item "$layout\Assets", "$layout\strings\en-us", $bundleDir -ItemType Directory -Force | Out-Null
Add-Type -Path "$PSScriptRoot\apps\labstore.cs" -OutputAssembly "$layout\labstore.exe" -OutputType WindowsApplication -ReferencedAssemblies System.Windows.Forms
New-LabPng "$layout\Assets\StoreLogo.png" 50; New-LabPng "$layout\Assets\Square150x150Logo.png" 150; New-LabPng "$layout\Assets\Square44x44Logo.png" 44
[IO.File]::WriteAllText("$layout\strings\en-us\Resources.resw", '<?xml version="1.0" encoding="utf-8"?><root><resheader name="resmimetype"><value>text/microsoft-resx</value></resheader><resheader name="version"><value>2.0</value></resheader><resheader name="reader"><value>System.Resources.ResXResourceReader, System.Windows.Forms, Version=4.0.0.0, Culture=neutral, PublicKeyToken=b77a5c561934e089</value></resheader><resheader name="writer"><value>System.Resources.ResXResourceWriter, System.Windows.Forms, Version=4.0.0.0, Culture=neutral, PublicKeyToken=b77a5c561934e089</value></resheader><data name="AppName" xml:space="preserve"><value>Lab Prov App</value></data></root>', (New-Object Text.UTF8Encoding($false)))
[IO.File]::WriteAllText("$layout\AppxManifest.xml", $provManifest.Replace('@NAME@', 'UniinstallerLab.ProvApp').Replace('@DISPLAY@', 'ms-resource:AppName'), (New-Object Text.UTF8Encoding($false)))
Invoke-Native $makepri @('createconfig', '/cf', "$sign\priconfig.xml", '/dq', 'en-US', '/o')
Invoke-Native $makepri @('new', '/pr', $layout, '/cf', "$sign\priconfig.xml", '/of', "$layout\resources.pri", '/o')
Remove-Item "$layout\strings" -Recurse -Force   # the strings live in resources.pri now
Invoke-Native "$($sdk.FullName)\makeappx.exe" @('pack', '/o', '/d', $layout, '/p', "$bundleDir\labprovapp.msix")
Invoke-Native "$($sdk.FullName)\makeappx.exe" @('bundle', '/o', '/d', $bundleDir, '/bv', '1.1.0.0', '/p', "$build\labprov.msixbundle")
Invoke-Native "$($sdk.FullName)\signtool.exe" @('sign', '/fd', 'SHA256', '/f', "$sign\labstore.pfx", '/p', $pfxPass, "$build\labprov.msixbundle")

# The product's own installer for the own-menu scenario (docs/explorer-menu.md). The updater artifacts are switched off for this build so that no signing key is
# needed, and any signing key in this process's environment is removed first. This script never reads ~/.tauri and never runs the installer.
if ($OwnSetup) {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
    foreach ($v in 'TAURI_SIGNING_PRIVATE_KEY', 'TAURI_SIGNING_PRIVATE_KEY_PASSWORD', 'TAURI_SIGNING_PRIVATE_KEY_PATH') { Remove-Item "Env:$v" -ErrorAction SilentlyContinue }
    $labConf = "$root\target\lab\tauri-lab.json"
    Set-Content $labConf '{"bundle":{"createUpdaterArtifacts":false}}' -Encoding ascii
    $started = Get-Date
    Push-Location $root
    try { Invoke-Native 'npm.cmd' @('run', 'tauri', 'build', '--', '--bundles', 'nsis', '--config', $labConf) } finally { Pop-Location }
    $setup = Get-ChildItem "$root\target\release\bundle\nsis\*-setup.exe" | Where-Object { $_.LastWriteTime -gt $started } | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $setup) { throw 'the own installer was not built' }
    Copy-Item $setup.FullName "$build\own-setup.exe"
    # The release program file itself, for the portable scenario (docs/portable.md): a debug build never elevates, so the location rule is only reached by this one.
    Copy-Item "$root\target\release\uniinstaller.exe" "$build\uniinstaller-release.exe"
}

# Package-manager scenarios (docs/package-managers.md): Scoop's release zip and the Chocolatey nupkg, pinned by SHA-256 (taken from the downloads of 2026-12-12), downloaded
# once into target\lab\cache\managers and copied into the build. The files are only copied to the guest; nothing is extracted or run on this machine.
# shortcut: the pins are the releases of 2026-12-12; when a URL disappears or a scenario is moved to a newer release, update the pair of URL and hash together, and rerun managers-probe.
if ($Managers) {
    $cache = "$root\target\lab\cache\managers"
    New-Item $cache -ItemType Directory -Force | Out-Null
    New-Item "$build\managers" -ItemType Directory -Force | Out-Null
    $pins = @(
        @{ Name = 'scoop.zip'; Url = 'https://github.com/ScoopInstaller/Scoop/archive/refs/tags/v0.6.0.zip'; Sha256 = '77fa70f3133c70a7b17698235130767c3301d072c7ba2deaa2c939014e380875' },
        @{ Name = 'chocolatey.nupkg'; Url = 'https://packages.chocolatey.org/chocolatey.2.8.0.nupkg'; Sha256 = 'ee434a25ee80583a667647f117bd9d18dfce4aefbb3b17bf05f5a54a63641a93' }
    )
    foreach ($pin in $pins) {
        $file = "$cache\$($pin.Name)"
        if (-not ((Test-Path $file) -and ((Get-FileHash $file -Algorithm SHA256).Hash -eq $pin.Sha256))) {
            Remove-Item $file -ErrorAction SilentlyContinue
            Invoke-WebRequest -Uri $pin.Url -OutFile $file -UseBasicParsing
            if ((Get-FileHash $file -Algorithm SHA256).Hash -ne $pin.Sha256) { Remove-Item $file -ErrorAction SilentlyContinue; throw "$($pin.Name): the download does not match its pinned SHA-256; not used" }
        }
        Copy-Item $file "$build\managers\$($pin.Name)"
    }
}

# Static CRT: a clean guest may lack vcruntime140.dll. --target keeps RUSTFLAGS away from build scripts and proc macros.
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
$env:RUSTFLAGS = '-C target-feature=+crt-static'
$env:CARGO_TARGET_DIR = "$root\target\lab\cargo"
Invoke-Native 'cargo' @('build', '--release', '-p', 'uni-lab', '-p', 'uni-cli', '--target', 'x86_64-pc-windows-msvc', '--manifest-path', "$root\Cargo.toml")
Copy-Item "$root\target\lab\cargo\x86_64-pc-windows-msvc\release\uni-lab.exe" $build
# The shipped command line of the cli-flow scenario (docs/cli.md): the same release build, static CRT like uni-lab.
Copy-Item "$root\target\lab\cargo\x86_64-pc-windows-msvc\release\uni.exe" $build

# The read-only state script of the sig-container scenario (docs/measure/container-state.ps1): the guest runs it before and after the container starts.
Copy-Item "$root\docs\measure\container-state.ps1" $build

$commit = git -C $root rev-parse HEAD
$dirty = [bool](git -C $root status --porcelain)
$lines = @("commit $commit", "dirty $dirty") + @(Get-ChildItem $build -Recurse -File | ForEach-Object { "$((Get-FileHash $_.FullName).Hash) $($_.FullName.Substring($build.Length + 1))" })
Set-Content "$build\build.txt" $lines -Encoding ascii
Write-Host "built into $build"
