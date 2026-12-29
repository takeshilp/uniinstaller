# The Windows Sandbox image gives Authenticated Users 0x1301bf (DELETE included) on the folder C:\ itself; a real Windows gives them only FILE_ADD_SUBDIRECTORY (0x4)
# there (measured on the owner's machine, docs/portable.md). The location rule is not loosened for the guest: this step puts the guest's C:\ DACL to the Windows
# default instead. SetFileSecurityW changes only that folder's DACL and never propagates to the tree (Set-Acl, icacls and SetNamedSecurityInfo do), and every other
# ACE (the AppContainer ACE, Administrators, SYSTEM, Users, all inherit-only ones) is kept as it is. The SDDL before and after goes to files.
function Set-RootDefaultDacl {
    # Recheck the guarded run.ps1 context before reading or writing a root ACL.
    # An absent flag, a string in place of a Boolean or another scenario fails closed.
    if ([Security.Principal.WindowsIdentity]::GetCurrent().Name -notmatch '\\WDAGUtilityAccount$' -or
        -not (Test-Guest) -or $check.user -ine 'WDAGUtilityAccount' -or
        $lab -cne 'C:\lab' -or $env:UNIINSTALLER_LAB -cne 'C:\lab' -or
        $bin -cne 'C:\labbin' -or $out -cne 'C:\out' -or
        -not (Test-Path -LiteralPath 'C:\lab\.uniinstaller-lab' -PathType Leaf) -or
        -not [object]::Equals($labWritable, $false) -or -not [object]::Equals($admin, $true) -or
        -not [object]::Equals($check.guest, $true) -or -not [object]::Equals($check.release, $true) -or
        -not [object]::Equals($check.elevated, $true)) { throw 'not a checked Windows Sandbox lab guest' }
    if ($script:ScenarioName -ceq 'portable' -and [object]::Equals($sc.portable, $true) -and -not $sc.ownMenu) {
        $prefix = 'port'
    } elseif ($script:ScenarioName -ceq 'own-menu' -and [object]::Equals($sc.ownMenu, $true) -and -not $sc.portable) {
        $prefix = 'own-menu'
    } else { throw 'root ACL fixture not allowed for this scenario' }

    if (-not ('LabSec.Native' -as [type])) {
        Add-Type -Namespace LabSec -Name Native -MemberDefinition '[DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode)] public static extern bool SetFileSecurityW(string file, uint info, byte[] sd);'
    }
    $before = (Get-Acl -LiteralPath 'C:\').GetSecurityDescriptorSddlForm('Access')
    Set-Content "$out\$prefix-root-before.txt" $before -Encoding ascii
    $sd = New-Object Security.AccessControl.RawSecurityDescriptor ($before)
    $changed = 0
    foreach ($ace in $sd.DiscretionaryAcl) {
        if ($ace.AceType -eq 'AccessAllowed' -and $ace.SecurityIdentifier.Value -eq 'S-1-5-11' -and [int]$ace.AceFlags -eq 0 -and $ace.AccessMask -eq 0x1301bf) { $ace.AccessMask = 0x4; $changed++ }
    }
    if ($changed) {
        $bytes = New-Object byte[] $sd.BinaryLength
        $sd.GetBinaryForm($bytes, 0)
        if (-not [LabSec.Native]::SetFileSecurityW('C:\', 4, $bytes)) { throw "SetFileSecurityW failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }
    }
    $after = (Get-Acl -LiteralPath 'C:\').GetSecurityDescriptorSddlForm('Access')
    Set-Content "$out\$prefix-root-after.txt" $after -Encoding ascii
    Step "$script:ScenarioName C:\ DACL: $changed Authenticated Users ACE(s) changed; before $before; after $after"
    $actual = New-Object Security.AccessControl.RawSecurityDescriptor ($after)
    if ($actual.DiscretionaryAcl.Count -ne $sd.DiscretionaryAcl.Count) { throw 'unexpected root ACE count' }
    for ($i = 0; $i -lt $sd.DiscretionaryAcl.Count; $i++) {
        if (-not $sd.DiscretionaryAcl[$i].Equals($actual.DiscretionaryAcl[$i])) { throw "unexpected root ACE at index $i" }
    }
    return [ordered]@{ changed = $changed; before = $before; after = $after }
}
