# Task folder scenario (scenario key taskFolders, docs/services.md item 8), dot-sourced by run.ps1. Keep this file ASCII-only.
# It measures with the Task Scheduler's own API (never the product's code) and writes JSON next to the snapshots; the analyzer's rule 48 judges it.
#   Invoke-TaskFolderProbe  before s0: the guard the product relies on. A throw-away folder with two tasks; DeleteFolder on it must be refused and leave both tasks.
#   Invoke-TaskFolderSetup  after the install: the folder that holds the program's second task gets a custom DACL (schtasks cannot set one).

function Get-LabTaskService {
    $sch = New-Object -ComObject Schedule.Service
    $sch.Connect()
    return $sch
}

function Invoke-TaskFolderProbe {
    $name = 'Lab Probe'
    $xml = '<Task xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task"><Triggers><LogonTrigger><Enabled>true</Enabled></LogonTrigger></Triggers><Actions Context="Author"><Exec><Command>%SystemRoot%\System32\whoami.exe</Command></Exec></Actions></Task>'
    $r = [ordered]@{ created = $false; tasksBefore = 0; deleteError = $null; deleteCode = $null; folderStill = $false; tasksAfter = 0; cleaned = $false; error = $null }
    $sch = Get-LabTaskService
    $root = $sch.GetFolder('\')
    try {
        $folder = $root.CreateFolder($name)
        $r.created = $true
        foreach ($t in 'One', 'Two') { $null = $folder.RegisterTask($t, $xml, 6, 'SYSTEM', $null, 5) }
        $r.tasksBefore = [int]$folder.GetTasks(1).Count
        try {
            $root.DeleteFolder($name, 0)
            $r.deleteError = 'none'
        } catch {
            $r.deleteError = [string]$_.Exception.Message
            $r.deleteCode = ('0x{0:X8}' -f [int]$_.Exception.HResult)
        }
        try {
            $again = $sch.GetFolder("\$name")
            $r.folderStill = $true
            $r.tasksAfter = [int]$again.GetTasks(1).Count
        } catch { $r.folderStill = $false }
    } catch {
        $r.error = [string]$_.Exception.Message
    }
    # clean up whatever is left, so no snapshot ever sees the folder
    try {
        $left = $sch.GetFolder("\$name")
        foreach ($t in @($left.GetTasks(1))) { $left.DeleteTask($t.Name, 0) }
        $root.DeleteFolder($name, 0)
    } catch { }
    try { $null = $sch.GetFolder("\$name") } catch { $r.cleaned = $true }
    $r | ConvertTo-Json | Set-Content "$out\task-folder-probe.json" -Encoding ASCII
    Step "task folder probe: created $($r.created), delete error '$($r.deleteError)', tasks after $($r.tasksAfter), cleaned $($r.cleaned)"
}

function Invoke-TaskFolderSetup {
    $sch = Get-LabTaskService
    $folder = $sch.GetFolder('\Lab Vendor Solo')
    $before = [string]$folder.GetSecurityDescriptor(4)
    # an extra read ACE for Authenticated Users: a folder DACL the product's default would not give back
    $folder.SetSecurityDescriptor($before + '(A;;GR;;;AU)', 0)
    $after = [string]$folder.GetSecurityDescriptor(4)
    [ordered]@{ path = '\Lab Vendor Solo'; before = $before; after = $after; changed = ($after -cne $before) } | ConvertTo-Json | Set-Content "$out\task-folder-setup.json" -Encoding ASCII
    Step "task folder DACL set: changed $($after -cne $before)"
}
