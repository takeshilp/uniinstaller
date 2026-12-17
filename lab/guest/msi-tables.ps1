# Windows Sandbox guest only, called by the guarded runner before installing either package.
# Read the local copy of our WiX input. Do not locate or open the Installer cache.
function Save-LabMsiTables([string]$Package) {
    if (-not (Test-Guest) -or $env:UNIINSTALLER_LAB -ne 'C:\lab' -or $bin -ne 'C:\labbin' -or
        $Package -notin 'labmsi-x64.msi', 'labmsi-x86.msi', 'labmsi-keep.msi') { throw 'not a lab MSI measurement' }

    function Read-Rows([string]$Sql, [string[]]$Names) {
        $view = $db.OpenView($Sql)
        try {
            # A COM method can emit a null pipeline element. Only records belong in the row array.
            [void]$view.Execute()
            while ($null -ne ($record = $view.Fetch())) {
                try {
                    $row = [ordered]@{}
                    for ($i = 0; $i -lt $Names.Count; $i++) {
                        $row[$Names[$i]] = [string]$record.StringData($i + 1)
                    }
                    [pscustomobject]$row
                } finally { [void][Runtime.InteropServices.Marshal]::ReleaseComObject($record) }
            }
        } finally {
            [void]$view.Close()
            [void][Runtime.InteropServices.Marshal]::ReleaseComObject($view)
        }
    }

    $installer = New-Object -ComObject WindowsInstaller.Installer
    $db = $null
    try {
        $db = $installer.OpenDatabase("$bin\$Package", 0) # msiOpenDatabaseModeReadOnly
        $identity = @(Read-Rows 'SELECT `Value` FROM `Property` WHERE `Property` = ''ProductCode''' @('code'))
        if ($identity.Count -ne 1 -or -not $identity[0].code) { throw "missing MSI product identity, rows $($identity.Count)" }
        $tables = [ordered]@{
            product = $identity[0].code
            components = @(Read-Rows 'SELECT `Component`,`Directory_`,`Attributes`,`KeyPath` FROM `Component`' @('id','directory','flags','keyFile'))
            files = @(Read-Rows 'SELECT `File`,`Component_`,`FileName` FROM `File`' @('id','component','name'))
            registry = @(Read-Rows 'SELECT `Component_`,`Root`,`Key`,`Name` FROM `Registry`' @('component','root','key','name'))
        }
        Step "MSI table counts: $($tables.components.Count) components, $($tables.files.Count) files, $($tables.registry.Count) values"
        if (-not $tables.components.Count -or -not $tables.files.Count -or -not $tables.registry.Count) { throw 'empty MSI measurement' }
        $tables | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath "$out\msi-tables.json" -Encoding UTF8
    } finally {
        if ($null -ne $db) { [void][Runtime.InteropServices.Marshal]::ReleaseComObject($db) }
        [void][Runtime.InteropServices.Marshal]::ReleaseComObject($installer)
    }
}
