# Windows Sandbox only. The caller has already checked uni-lab's token, marker and the read-only lab mapping.
if ([Security.Principal.WindowsIdentity]::GetCurrent().Name -notmatch '\\WDAGUtilityAccount$' -or
    $env:UNIINSTALLER_LAB -cne 'C:\lab' -or -not (Test-Path -LiteralPath 'C:\lab\.uniinstaller-lab') -or
    -not $check.guest -or -not $check.release -or -not $check.elevated -or $labWritable) { throw 'not a checked lab guest' }

function New-TestVolume([ValidateSet('Q','R')][string]$Tag) {
    $image = "C:\uni-vol-$Tag.vhd"
    if (-not (Test-Guest) -or (Test-Path -LiteralPath $image)) { throw 'refusing existing image or non-guest' }
    # Write only an ordinary new image file before attaching. Never initialize or format a physical disk.
    $label = 'uni' + [Guid]::NewGuid().ToString('N').Substring(0,12)
    $stream = [IO.File]::Open($image, 'CreateNew', 'ReadWrite', 'None')
    try {
        $disk = [DiscUtils.Vhd.Disk]::InitializeDynamic($stream, [DiscUtils.Streams.Ownership]::None, 256MB)
        try {
            $disk.Signature = Get-Random -Minimum 1 -Maximum 2147483647
            $null = [DiscUtils.Partitions.BiosPartitionTable]::Initialize($disk, [DiscUtils.Partitions.WellKnownPartitionType]::WindowsNtfs)
            $parts = [DiscUtils.VolumeManager]::GetPhysicalVolumes($disk)
            $nt = [DiscUtils.Ntfs.NtfsFileSystem]::Format($parts[0], $label)
            try {
                $acl = [Security.AccessControl.RawSecurityDescriptor]::new('O:BAG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;0x1200ad;;;AU)(A;OICIIO;FA;;;CO)')
                $nt.SetSecurity('\', $acl)
                $nt.CreateDirectory($label)
                $nt.SetSecurity(('\' + $label), [Security.AccessControl.RawSecurityDescriptor]::new('O:BAG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;0x1200a9;;;AU)'))
            } finally { $nt.Dispose() }
        } finally { $disk.Dispose() }
    } finally { $stream.Dispose() }
    Step "prepared private NTFS image $Tag"
    $img = Mount-DiskImage -ImagePath $image -Access ReadWrite -PassThru
    Step "image attached=$($img.Attached) dev=$($img.DevicePath) from $($img.ImagePath)"
    for ($poll = 0; $poll -lt 30; $poll++) {
        $vols = @([IO.DriveInfo]::GetDrives() | Where-Object {
            $_.IsReady -and $_.DriveType -eq 'Fixed' -and $_.DriveFormat -eq 'NTFS' -and $_.VolumeLabel -eq $label
        })
        if ($vols.Count -eq 1) { break }
        Start-Sleep -Milliseconds 400
    }
    if ($vols.Count -ne 1) {
        Step "drives $([Environment]::GetLogicalDrives())"
        Step "volumes $((& mountvol.exe) -join ' ')"
        throw 'the guest did not mount the new fixed NTFS volume'
    }
    $letter = $vols[0].Name
    $path = ((& mountvol.exe $letter /L) -join '').Trim()
    if (-not (Test-Path -LiteralPath "$letter$label" -PathType Container) -or $path -notmatch '^\\\\\?\\Volume\{[a-f0-9-]{36}\}\\$') {
        throw 'new image identity is missing'
    }
    Step "new $letter NTFS $path"
    Step "root $((Get-Acl -LiteralPath $letter).Sddl) marker $((Get-Acl -LiteralPath ($letter + $label)).Sddl)"
    return [pscustomobject]@{ path=$path; root=$letter; label=$label; image=$image }
}

# Letter changes are confined to the two new test images. Check both the GUID and the random marker first.
function Assert-TestLetter($Vol, [string]$Letter) {
    if (-not (Test-Guest) -or $Letter -cnotmatch '^[D-Z]:\\$' -or
        $Vol.image -cnotmatch '^C:\\uni-vol-[QR]\.vhd$' -or $Vol.label -cnotmatch '^uni[a-f0-9]{12}$' -or
        ((& mountvol.exe $Letter /L) -join '').Trim() -ne $Vol.path -or
        -not [IO.Directory]::Exists($Letter + $Vol.label)) { throw "unexpected test volume at $Letter" }
}
function Set-TestLetter($Vol, [string]$Letter) {
    if (-not (Test-Guest) -or $Letter -cnotmatch '^[D-Z]:\\$' -or
        $Vol.path -notmatch '^\\\\\?\\Volume\{[a-f0-9-]{36}\}\\$' -or
        [Environment]::GetLogicalDrives() -contains $Letter) { throw "not a free test letter: $Letter" }
    $message = & mountvol.exe $Letter $Vol.path
    if ($LASTEXITCODE) { throw "mountvol failed at $Letter with $LASTEXITCODE $message" }
    Assert-TestLetter $Vol $Letter
}
function Clear-TestLetter($Vol, [string]$Letter) {
    Assert-TestLetter $Vol $Letter
    $message = & mountvol.exe $Letter /D
    if ($LASTEXITCODE) { throw "could not detach $Letter with $LASTEXITCODE $message" }
}
function Invoke-VolumeStep([string]$Phase, $Vol, $Spare) {
    $file = "volume-$Phase.json"
    if ((Lab $file @('volume-fixture', $Phase, $Vol.root.Substring(0,1), $Vol.label, $Spare.root.Substring(0,1), $Spare.label)) -ne 0) {
        throw "volume $Phase failed"
    }
    return Read-Json $file
}

# Tauri changes exactly one three-byte field when bundling for NSIS. Compare the installed file
# to the expected bundle bytes, without writing either of the executables.
function Assert-InstalledBinary([string]$Installed) {
    $portableExe = "$bin\uniinstaller-release.exe"
    $version = (Get-Item -LiteralPath $portableExe).VersionInfo.ProductVersion
    if (-not $version -or (Get-Item -LiteralPath $Installed).VersionInfo.ProductVersion -cne $version) { throw 'installed version mismatch' }
    $bytes = [IO.File]::ReadAllBytes($portableExe)
    $text = [Text.Encoding]::ASCII.GetString($bytes)
    $tag = '__TAURI_BUNDLE_TYPE_VAR_UNK'
    $at = $text.IndexOf($tag, [StringComparison]::Ordinal)
    if ($at -lt 0 -or $at -ne $text.LastIndexOf($tag, [StringComparison]::Ordinal)) { throw 'unknown bundle marker' }
    [Text.Encoding]::ASCII.GetBytes('NSS').CopyTo($bytes, $at + $tag.Length - 3)
    $stream = [IO.MemoryStream]::new($bytes, $false)
    try { $expected = (Get-FileHash -InputStream $stream).Hash } finally { $stream.Dispose() }
    if ($expected -cne (Get-FileHash -LiteralPath $Installed).Hash) { throw 'installed payload differs from the NSIS build' }
    Step "matched NSIS binary $version"
}

# A normal install, uninstall and portable launch with the very same operations on disk.
# shortcut: expect the current English NSIS captions and action ID. Add verified labels if the installer is localized.
# Verify the actual optional NSIS data cleanup. Only the newly installed guest process is addressed,
# by its own HWND and UI Automation controls. No desktop keys, pointer input or other windows.
function Test-AppDataRemoval([string]$Installed) {
    if (-not (Test-Guest) -or $Installed -cne "$env:LOCALAPPDATA\Uniinstaller") { throw 'not the guest installation' }
    $dirs = @("$env:APPDATA\io.github.takeshilp.uniinstaller", "$env:LOCALAPPDATA\io.github.takeshilp.uniinstaller")
    foreach ($dir in $dirs) {
        if (Test-Path -LiteralPath $dir) { throw 'app data exists before the checkbox probe' }
        New-Item -ItemType Directory -Path $dir | Out-Null
        [IO.File]::WriteAllText("$dir\probe.txt", 'guest')
    }
    Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
    # A hidden NSIS window is absent from Process.MainWindowHandle. Scope the lookup to this guest PID.
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class VolumeTestDialog {
    delegate bool Visit(IntPtr h, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(Visit cb, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr h, uint msg, IntPtr w, IntPtr l, uint flags, uint ms, out IntPtr result);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
    public static void Press(int pid, IntPtr h) {
        uint owner;
        GetWindowThreadProcessId(h, out owner);
        // A hidden NSIS button exposes its handle but no UIA Invoke pattern. BM_CLICK addresses just that control.
        if (owner != (uint)pid || !PostMessage(h, 0xF5, IntPtr.Zero, IntPtr.Zero)) throw new InvalidOperationException("NSIS button changed");
    }
    public static bool Check(int pid, IntPtr h) {
        uint owner;
        IntPtr state;
        GetWindowThreadProcessId(h, out owner);
        // BM_SETCHECK, then the same BM_GETCHECK read as NSIS on leaving this page.
        return owner == (uint)pid && SendMessageTimeout(h, 0xF1, (IntPtr)1, IntPtr.Zero, 2, 2000, out state) != IntPtr.Zero
            && SendMessageTimeout(h, 0xF0, IntPtr.Zero, IntPtr.Zero, 2, 2000, out state) != IntPtr.Zero && state == (IntPtr)1;
    }
    public static IntPtr Find(int pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, d) => {
            uint owner;
            GetWindowThreadProcessId(h, out owner);
            if (owner == (uint)pid) {
                var s = new StringBuilder(160);
                GetWindowText(h, s, s.Capacity);
                if (s.ToString().Contains("Uniinstaller")) found = h;
            }
            return found == IntPtr.Zero;
        }, IntPtr.Zero);
        return found;
    }
}
"@
    $exe = "$Installed\uninstall.exe"
    $p = Start-Process -FilePath $exe -ArgumentList "_?=$Installed" -WindowStyle Hidden -PassThru
    try {
        $null = $p.Handle
        $scope = [Windows.Automation.TreeScope]::Descendants
        $all = [Windows.Automation.Condition]::TrueCondition
        $timer = [Diagnostics.Stopwatch]::StartNew()
        $box = $null
        do {
            Start-Sleep -Milliseconds 200
            $p.Refresh()
            if ($p.HasExited -or $p.Path -ine $exe) { throw 'the test uninstaller exited or changed' }
            $handle = [VolumeTestDialog]::Find($p.Id)
            if ($handle -eq [IntPtr]::Zero) { continue }
            $window = [Windows.Automation.AutomationElement]::FromHandle($handle)
            if ($window.Current.ProcessId -ne $p.Id -or $window.Current.ClassName -ne '#32770' -or
                $window.Current.Name -notlike '*Uniinstaller*') { throw 'unexpected NSIS window' }
            $controls = @($window.FindAll($scope, $all) | Where-Object {
                $_.Current.ProcessId -eq $p.Id -and $_.Current.ClassName -eq 'Button' -and $_.Current.IsEnabled
            })
            $box = @($controls | Where-Object { $_.Current.Name -ceq 'Delete the application data' })
        } until ($box.Count -or $timer.Elapsed.TotalSeconds -ge 15)
        $next = @($controls | Where-Object { $_.Current.AutomationId -eq '1' -and $_.Current.Name -ceq 'Uninstall' })
        if ($box.Count -ne 1 -or $next.Count -ne 1 -or
            -not [VolumeTestDialog]::Check($p.Id, [IntPtr]$box[0].Current.NativeWindowHandle)) {
            throw "NSIS confirmation mismatch: checkboxes=$($box.Count) actions=$($next.Count)"
        }
        Step "verified guest NSIS window pid=$($p.Id), app data checked"
        [VolumeTestDialog]::Press($p.Id, [IntPtr]$next[0].Current.NativeWindowHandle)
        $timer.Restart()
        do {
            if ($p.WaitForExit(300)) { break }
            $close = @($window.FindAll($scope, $all) | Where-Object {
                $_.Current.ProcessId -eq $p.Id -and $_.Current.AutomationId -eq '1' -and
                    $_.Current.ClassName -eq 'Button' -and $_.Current.Name -ceq 'Close' -and $_.Current.IsEnabled
            })
            if ($close.Count -eq 1) {
                [VolumeTestDialog]::Press($p.Id, [IntPtr]$close[0].Current.NativeWindowHandle)
                break
            }
        } while ($timer.Elapsed.TotalSeconds -lt 25)
        if (-not $p.WaitForExit(5000) -or $p.ExitCode -ne 0 -or (Test-Path -LiteralPath "$Installed\uniinstaller.exe")) {
            throw 'checkbox uninstall failed'
        }
        foreach ($dir in $dirs) {
            if (Test-Path -LiteralPath $dir) { throw 'checkbox did not clean test app data' }
        }
    } finally { if (-not $p.HasExited -and $p.Path -ieq $exe) { $p.Kill() } }
}

function Test-ExistingVolumeStores {
    . "$lab\guest\webview.ps1"
    $script:ScenarioName = 'volume-quarantine'
    $script:Pids = @()
    $sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    $stores = @("$env:LOCALAPPDATA\uniinstaller-data", "$env:ProgramData\uniinstaller\$sid")
    $manifests = @()
    foreach ($store in $stores) {
        $id = [IO.File]::ReadAllText("$store\guest-volume-id.txt")
        if ($id -cnotmatch '^op-[0-9]{1,20}$') { throw 'invalid test operation id' }
        $manifests += "$store\operations\$id\manifest.json"
    }
    $digest = { @($manifests | ForEach-Object { (Get-FileHash -LiteralPath $_).Hash }) -join '|' }
    $before = & $digest
    $installed = "$env:LOCALAPPDATA\Uniinstaller"
    $portable = Join-Path $env:USERPROFILE 'VolumePortable'
    if ((Test-Path -LiteralPath $installed) -or (Test-Path -LiteralPath $portable)) { throw 'not a fresh guest' }
    $proc = Start-Process -FilePath "$bin\own-setup.exe" -ArgumentList '/S' -PassThru -WindowStyle Hidden
    if ((Wait-Exit $proc 4 'install') -ne 0) { throw 'installer failed' }
    Assert-InstalledBinary "$installed\uniinstaller.exe"
    $proc = Start-Process -FilePath "$installed\uninstall.exe" -ArgumentList '/S', "_?=$installed" -PassThru -WindowStyle Hidden
    if ((Wait-Exit $proc 4 'uninstall') -ne 0 -or (Test-Path -LiteralPath "$installed\uniinstaller.exe") -or (& $digest) -cne $before) {
        throw 'uninstall failed or changed the operations'
    }
    Step 'own installer removed, both manifests unchanged'

    $proc = Start-Process -FilePath "$bin\own-setup.exe" -ArgumentList '/S' -PassThru -WindowStyle Hidden
    if ((Wait-Exit $proc 4 'reinstall') -ne 0) { throw 'guest reinstall failed' }
    Assert-InstalledBinary "$installed\uniinstaller.exe"
    Test-AppDataRemoval $installed
    if ((& $digest) -cne $before) { throw 'checkbox uninstall changed the operations' }
    Step 'checkbox removed both app data markers, journals unchanged'

    New-Item -Path $portable -ItemType Directory | Out-Null
    Copy-Item -LiteralPath "$bin\uniinstaller-release.exe" -Destination "$portable\uniinstaller.exe"
    New-Item -Path "$portable\portable" -ItemType File | Out-Null
    $runtime = Get-GuestWebViewFolder
    $procId = Start-WithWebView $runtime { Start-Medium "$portable\uniinstaller.exe" @() -Window }
    try {
        if (-not (Wait-GuestWindow $procId) -or -not (Test-Path -LiteralPath "$portable\portable-data\webview\EBWebView" -PathType Container)) {
            throw 'no working portable window'
        }
        if ((Test-Path -LiteralPath "$portable\portable-data\operations") -or (& $digest) -cne $before) {
            throw 'portable mode moved or changed the existing journals'
        }
    } finally {
        $app = Get-Process -Id $procId -ErrorAction SilentlyContinue
        if ($app -and $app.Path -eq "$portable\uniinstaller.exe") {
            if (-not $app.CloseMainWindow() -or -not $app.WaitForExit(5000)) { $app.Kill() }
        }
    }
    Step 'portable UI loaded, both manifests unchanged'
    return [ordered]@{ installed = $true; uninstalled = $true; appDataRemoved = $true; portable = $true; kept = $true }
}

function Invoke-VolumeQuarantine {
    foreach ($part in 'Streams','Core','Ntfs','Vhd') { $null = [Reflection.Assembly]::LoadFrom("$bin\DiscUtils.$part.dll") }
    $first = New-TestVolume Q
    $second = New-TestVolume R
    if (-not $first.path -or -not $second.path -or $first.path -eq $second.path) { throw 'volumes are not distinct' }
    Assert-TestLetter $first $first.root
    Assert-TestLetter $second $second.root
    $evidence = [ordered]@{ distinct = $true; fixedNtfs = $true; first = $first.path; second = $second.path }
    $evidence.seed = Invoke-VolumeStep 'seed' $first $second
    $evidence.existing = Test-ExistingVolumeStores

    Dismount-DiskImage -ImagePath $first.image | Out-Null
    if ((Get-DiskImage -ImagePath $first.image).Attached -or [Environment]::GetLogicalDrives() -contains $first.root) {
        throw 'source image still attached'
    }
    $evidence.offline = Invoke-VolumeStep 'offline' $first $second

    # Swap the letters. The original is actually online again, but at the wrong letter.
    Clear-TestLetter $second $second.root
    Set-TestLetter $second $first.root
    Mount-DiskImage -ImagePath $first.image -NoDriveLetter -Access ReadWrite | Out-Null
    Set-TestLetter $first $second.root
    Assert-TestLetter $second $first.root
    Step "swapped $($first.root) and $($second.root)"
    $sentinel = $first.root + $second.label + '\keep.txt'
    [IO.File]::WriteAllText($sentinel, $second.label)
    $snapshot = { @(Get-ChildItem -LiteralPath $first.root -Force -ErrorAction Stop | Select-Object -ExpandProperty Name | Sort-Object) -join '|' }
    $before = & $snapshot
    $evidence.swap = Invoke-VolumeStep 'swap' $first $second
    if ($before -cne (& $snapshot) -or [IO.File]::ReadAllText($sentinel) -cne $second.label) { throw 'replacement changed' }
    $evidence.untouched = $true

    Clear-TestLetter $first $second.root
    Clear-TestLetter $second $first.root
    Set-TestLetter $first $first.root
    Set-TestLetter $second $second.root
    $evidence.return = Invoke-VolumeStep 'return' $first $second
    $evidence | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath "$out\volume-quarantine.json" -Encoding UTF8
}
