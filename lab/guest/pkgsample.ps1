# Guest helper of the msix scenario: samples the lab package's registration and status every 200 ms into a log, so the analyzer can tell whether
# the package reported Servicing while Uniinstaller removed it (lab rule 26g). Runs until its process is stopped. Read-only. Keep this file ASCII-only.
param([Parameter(Mandatory)][string]$Name, [Parameter(Mandatory)][string]$Log)
$ErrorActionPreference = 'Continue'
while ($true) {
    $p = @(Get-AppxPackage -Name $Name -ErrorAction SilentlyContinue)
    $row = if ($p.Count) { "{0}|{1}|{2}" -f $p[0].PackageFullName, $p[0].Status, $p[0].IsPartiallyStaged } else { 'none' }
    Add-Content -LiteralPath $Log -Value ("{0:o} {1}" -f (Get-Date), $row) -Encoding ASCII
    Start-Sleep -Milliseconds 200
}
