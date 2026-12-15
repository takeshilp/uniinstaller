# Quiet batch scenario (scenario key batch, docs/quiet.md), dot-sourced by run.ps1 right after the s1 snapshot. Keep this file ASCII-only.
# One queue of programs through uni-lab's `batch` (the core's own batch::run, the GUI's route without the window): s1 (after the installs) -> queue -> s2.
# No scan and no apply: the scenario judges how the uninstallers were started and that each one finished before the next began (analyzer rule 33).
# shortcut: the queue runs in uni-lab, not through the GUI (WebView2 does not start in the guest, docs/bugs-lab-scenarios.md), so the confirmation dialog is covered by
# the UI harness only; upgrade when the GUI can run in the guest.

function Invoke-BatchScenario {
    $holder = $null
    try {
        if ($sc.batch.holdFile) {
            # A window program outside the program's folder holds one file inside it: the Windows Installer must not close it (MSIRESTARTMANAGERCONTROL=Disable).
            # It holds the file with sharing ("share"): an exclusive hold makes the quiet MSI run fail with 1306 -> 1603 (docs/bugs-lab-scenarios.md).
            $ready = "$out\lock-ready.txt"
            $holder = Start-Process "$bin\lockholder.exe" -PassThru -ArgumentList "`"$(X $sc.batch.holdFile)`"", "`"$ready`"", '3600', 'share'
            $null = $holder.Handle
            Wait-Until { Test-Path $ready } 30 'the lock holder'
        }
        $clicker = Start-Process powershell.exe -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$lab\guest\clicker.ps1", '-Log', "$out\clicks.log"
        $bargs = @('batch')
        if ($sc.batch.quiet) { $bargs += '--quiet' }
        if ($sc.batch.managers) { $bargs += '--managers' }   # rows a package manager owns run through the manager (docs/package-managers.md)
        $bargs += @($sc.batch.programs)
        # Windows Installer logs every msiexec run to %TEMP%\MSI*.LOG while the policy value is set; copied out so a failed quiet MSI run can be read.
        $pol = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\Installer'
        $null = New-Item $pol -Force; Set-ItemProperty $pol -Name Logging -Value 'voicewarmupx'
        $since = Get-Date
        try { $code = Lab 'op-batch.json' $bargs } finally {
            Stop-Process -Id $clicker.Id -Force -ErrorAction SilentlyContinue
            Remove-ItemProperty $pol -Name Logging -ErrorAction SilentlyContinue
            Get-ChildItem "$env:TEMP\MSI*.LOG", "$env:windir\Temp\MSI*.LOG" -ErrorAction SilentlyContinue | Where-Object { $_.LastWriteTime -ge $since } |
                ForEach-Object { Copy-Item $_.FullName "$out\msi-$($_.Name)" -ErrorAction SilentlyContinue }
        }
        if ($code -ne 0) { throw 'batch failed' }
        $k = 0
        foreach ($it in @((Read-Json 'op-batch.json').items)) {
            $k++
            if ($it.opId) { if ((Lab "op-batch-$k.json" @('show', $it.opId)) -ne 0) { throw "show of item $k failed" } }
        }
        if ($holder) { [ordered]@{ alive = -not $holder.HasExited } | ConvertTo-Json | Set-Content "$out\holder.json" -Encoding UTF8 }
        Save-Inventory $out 's2' $T; Step 's2'
    } finally {
        if ($holder -and -not $holder.HasExited) { Stop-Process -Id $holder.Id -Force -ErrorAction SilentlyContinue }
    }
}
