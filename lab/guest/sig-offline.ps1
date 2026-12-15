# Signature checks and the network (scenario key sigOffline, docs/signatures.md, analyzer rule 37), dot-sourced by run.ps1 right after the guard checks. Keep this file ASCII-only.
# The guest is disposable: it edits hosts, certificate stores and event-log settings here and nowhere else. No installer and no product uninstall flow runs.
# Output: sig-offline.json (steps, observer deltas per product run, the states, the controls, the build) and the raw logs in C:\out\sig.
# shortcut: the certificates are made with CertificateRequest and raw DER for AIA and CDP, and signed with Set-AuthenticodeSignature without a timestamp; if a newer
# Windows stops accepting them, the steps array says which one failed. Upgrade: none planned.

$script:SigOut = "$out\sig"
$script:SigDir = 'C:\LabSig'
$script:SigSteps = New-Object System.Collections.Generic.List[object]
$script:SigRuns = New-Object System.Collections.Generic.List[object]
$script:T0 = $null
function Sig-Step([string]$Name, [scriptblock]$Do) {
    try { $r = & $Do; $script:SigSteps.Add([ordered]@{ name = $Name; ok = $true; detail = "$r" }) }
    catch { $script:SigSteps.Add([ordered]@{ name = $Name; ok = $false; detail = "$_" }); Step "sig step '$Name' failed: $_ (line $($_.InvocationInfo.ScriptLineNumber): $($_.InvocationInfo.Line.Trim()))" }
}

# ---- observers ----
# One background job per port: it accepts connections for the whole run and appends "<time> <first line>" per connection to a file.
function Start-Listener([int]$Port) {
    $file = "$script:SigOut\listen-$Port.log"
    Start-Job -ArgumentList $Port, $file -ScriptBlock {
        param($port, $file)
        $l = New-Object Net.Sockets.TcpListener([Net.IPAddress]::Loopback, $port)
        $l.Start()
        while ($true) {
            $c = $l.AcceptTcpClient()
            try {
                # who connected: the client's own socket is (local = its ephemeral port, remote = ours); '?' when it is gone already
                $who = '?'
                try {
                    $rp = $c.Client.RemoteEndPoint.Port
                    $conn = Get-NetTCPConnection -LocalPort $rp -RemotePort $port -ErrorAction Stop | Select-Object -First 1
                    $who = (Get-Process -Id $conn.OwningProcess -ErrorAction Stop).ProcessName
                } catch { }
                $c.ReceiveTimeout = 500
                $buf = New-Object byte[] 512
                $n = 0
                try { $n = $c.GetStream().Read($buf, 0, 512) } catch { }
                $text = if ($n -gt 0) { ([Text.Encoding]::ASCII.GetString($buf, 0, $n) -split "`r?`n")[0] } else { '(connect)' }
                Add-Content -LiteralPath $file -Value ("{0} {1} {2}" -f [DateTime]::UtcNow.ToString('o'), $who, $text)
            } finally { $c.Close() }
        }
    } | Out-Null
}
$script:Logs = 'Microsoft-Windows-CAPI2/Operational', 'Microsoft-Windows-DNS-Client/Operational', 'Microsoft-Windows-SMBClient/Connectivity'
# The event logs are read incrementally (by record id) and accumulated: each event is looked at once. CAPI2 messages carry no URL, so the URLs come from the event XML
# (namespace attributes stripped). SMBClient events of the sandbox's own mapped folders (share \\VSMB-{guid}, transport VMBUS, server 0.0.0.0: the host-guest share of C:\lab and
# C:\out, docs/bugs-lab-scenarios.md) are counted apart as smbVsmb; `smb` counts every other SMB connection.
$script:LogRec = @{}
$script:Acc = [ordered]@{ capiOther = 0; capiUrls = 0; capiIp = 0; capiAia = 0; capiNx = 0; capiFile = 0; capiLdap = 0; capiMs = 0; dnsLab = 0; dnsNx = 0; smb = 0; smbVsmb = 0 }
function Read-NewEvents([string]$Log) {
    $last = if ($script:LogRec.ContainsKey($Log)) { $script:LogRec[$Log] } else { 0 }
    $ev = @(Get-WinEvent -FilterHashtable @{ LogName = $Log; StartTime = $script:T0 } -ErrorAction SilentlyContinue | Where-Object { $_.RecordId -gt $last } | Sort-Object RecordId)
    if ($ev.Count) { $script:LogRec[$Log] = $ev[-1].RecordId }
    return $ev
}
function Update-Acc {
    foreach ($e in Read-NewEvents $script:Logs[0]) {
        $xml = $e.ToXml() -replace "xmlns='[^']*'", ''
        $proc = [regex]::Match($xml, "ProcessName='([^']*)'").Groups[1].Value
        foreach ($m in [regex]::Matches($xml, '(?i)(https?|ldap|file)://[^\s<"'']+')) {
            $u = $m.Value
            Add-Content -LiteralPath "$script:SigOut\capi-urls.txt" -Value ("{0} {1} {2} {3}" -f $e.TimeCreated.ToString('o'), $e.Id, $proc, $u)
            # the product and the controls are uni-lab.exe; the harness (powershell.exe) and the system's own services (svchost, Defender) are counted apart
            if ($proc -notlike 'uni-lab*') { $script:Acc['capiOther']++; continue }
            $script:Acc['capiUrls']++
            if ($u -match '127\.0\.0\.1:8080') { $script:Acc['capiIp']++ }
            if ($u -match 'aia\.lab\.test') { $script:Acc['capiAia']++ }
            if ($u -match 'nx\.lab\.test') { $script:Acc['capiNx']++ }
            if ($u -match '^file:') { $script:Acc['capiFile']++ }
            if ($u -match '^ldap:') { $script:Acc['capiLdap']++ }
            if ($u -match 'windowsupdate|microsoft\.com') { $script:Acc['capiMs']++ }
        }
    }
    foreach ($e in Read-NewEvents $script:Logs[1]) {
        $t = $e.Message
        if ($t -match 'lab\.test') { $script:Acc['dnsLab']++ }
        if ($t -match 'nx\.lab\.test') { $script:Acc['dnsNx']++ }
    }
    foreach ($e in Read-NewEvents $script:Logs[2]) {
        if ($e.Message -match 'VSMB-\{') { $script:Acc['smbVsmb']++ } else { $script:Acc['smb']++ }
    }
}
# Cumulative counts of what each observer has seen since the start.
function Get-Obs {
    $o = [ordered]@{}
    foreach ($p in 80, 8080, 389) {
        $f = "$script:SigOut\listen-$p.log"
        $lines = if (Test-Path $f) { @(Get-Content -LiteralPath $f) } else { @() }
        $o["tcp$p"] = $lines.Count
        $o["tcp${p}Prod"] = @($lines | Where-Object { $_ -match '^\S+ (uni-lab|\?) ' }).Count   # the product, the controls, or a client that was gone before it could be named
    }
    Update-Acc
    foreach ($k in $script:Acc.Keys) { $o[$k] = $script:Acc[$k] }
    return $o
}
function Diff-Obs($a, $b) { $d = [ordered]@{}; foreach ($k in $b.Keys) { $d[$k] = $b[$k] - $a[$k] }; return $d }
# Everything the observers saw during one command, plus the command's output.
function Measure-Run([string]$Label, [scriptblock]$Do) {
    Start-Sleep -Seconds 3   # events of the step before may still be arriving
    $before = Get-Obs
    $text = & $Do
    Start-Sleep -Seconds 3   # the listeners and the event logs lag a little behind the call
    $after = Get-Obs
    $script:SigRuns.Add([ordered]@{ label = $Label; saw = (Diff-Obs $before $after); output = "$text" })
    return $text
}
function Run-Sig([string]$Label, [string[]]$Files, [switch]$Control) {
    $argv = @($(if ($Control) { 'sig-control' } else { 'sig' })) + @($Files | ForEach-Object { "`"$_`"" })
    $name = "sig-$Label.json"
    $null = Measure-Run $Label { $null = Lab $name $argv; Get-Content "$out\$name" -Raw -ErrorAction SilentlyContinue }
    return (Read-Json $name)
}

# ---- certificates ----
Add-Type -AssemblyName System.Security
function Der([int]$Tag, [byte[]]$Body) {
    $n = $Body.Length
    $len = if ($n -lt 128) { [byte[]]@($n) } elseif ($n -lt 256) { [byte[]]@(0x81, $n) } else { [byte[]]@(0x82, [byte]($n -shr 8), [byte]($n -band 255)) }
    $r = New-Object byte[] (1 + $len.Length + $n)
    $r[0] = $Tag; [Array]::Copy($len, 0, $r, 1, $len.Length); [Array]::Copy($Body, 0, $r, 1 + $len.Length, $n)
    return , $r
}
function Join-Bytes([object[]]$Parts) { $ms = New-Object IO.MemoryStream; foreach ($p in $Parts) { [byte[]]$b = $p; $ms.Write($b, 0, $b.Length) }; return , $ms.ToArray() }
function Ascii([string]$Text) { return , [Text.Encoding]::ASCII.GetBytes($Text) }
$script:OidCaIssuers = [byte[]]@(0x06, 0x08, 0x2B, 0x06, 0x01, 0x05, 0x05, 0x07, 0x30, 0x02)
$script:OidOcsp = [byte[]]@(0x06, 0x08, 0x2B, 0x06, 0x01, 0x05, 0x05, 0x07, 0x30, 0x01)
# AuthorityInfoAccess: caIssuers and OCSP both at `$Url`.
function Aia-Ext([string]$Url) {
    $uri = Der 0x86 (Ascii $Url)
    $body = Join-Bytes @((Der 0x30 (Join-Bytes @($script:OidCaIssuers, $uri))), (Der 0x30 (Join-Bytes @($script:OidOcsp, $uri))))
    return [Security.Cryptography.X509Certificates.X509Extension]::new('1.3.6.1.5.5.7.1.1', (Der 0x30 $body), $false)
}
function Cdp-Ext([string]$Url) {
    $name = Der 0xA0 (Der 0xA0 (Der 0x86 (Ascii $Url)))
    return [Security.Cryptography.X509Certificates.X509Extension]::new('2.5.29.31', (Der 0x30 (Der 0x30 $name)), $false)
}
# `$Days` shrinks down the chain: a certificate may not outlive its issuer.
function New-LabCert([string]$Subject, $Issuer, [bool]$Ca, [string]$Url, [int]$Days) {
    $x = 'System.Security.Cryptography.X509Certificates'
    $rsa = [Security.Cryptography.RSA]::Create(2048)
    $req = New-Object "$x.CertificateRequest" "CN=$Subject", $rsa, ([Security.Cryptography.HashAlgorithmName]::SHA256), ([Security.Cryptography.RSASignaturePadding]::Pkcs1)
    $req.CertificateExtensions.Add((New-Object "$x.X509BasicConstraintsExtension" $Ca, $Ca, $(if ($Ca) { 1 } else { 0 }), $true))
    if ($Ca) { $req.CertificateExtensions.Add((New-Object "$x.X509KeyUsageExtension" ([Security.Cryptography.X509Certificates.X509KeyUsageFlags]'KeyCertSign, CrlSign'), $true)) }
    else {
        $req.CertificateExtensions.Add((New-Object "$x.X509KeyUsageExtension" ([Security.Cryptography.X509Certificates.X509KeyUsageFlags]'DigitalSignature'), $true))
        $eku = New-Object Security.Cryptography.OidCollection; $null = $eku.Add((New-Object Security.Cryptography.Oid '1.3.6.1.5.5.7.3.3'))
        $req.CertificateExtensions.Add((New-Object "$x.X509EnhancedKeyUsageExtension" $eku, $false))
    }
    if ($Url) { $req.CertificateExtensions.Add((Aia-Ext $Url)); $req.CertificateExtensions.Add((Cdp-Ext $Url)) }
    $nb = [DateTimeOffset]::UtcNow.AddDays(-1); $na = [DateTimeOffset]::UtcNow.AddDays($Days)
    if ($Issuer) {
        $serial = [byte[]]@(1, 2, 3, 4, 5, 6, 7, [byte](Get-Random -Minimum 1 -Maximum 250))
        $made = $req.Create($Issuer, $nb, $na, $serial)
        return [Security.Cryptography.X509Certificates.RSACertificateExtensions]::CopyWithPrivateKey($made, $rsa)
    }
    return $req.CreateSelfSigned($nb, $na)
}
# A copy of the test exe signed by `$Cert` (imported with its key into the guest's own store), the signer only embedded: the chain is up to the stores.
function Sign-Copy([string]$Dest, $Cert) {
    Copy-Item "$bin\uni-lab.exe" $Dest -Force
    $pfx = "$script:SigDir\k.pfx"; $pw = ConvertTo-SecureString 'lab' -AsPlainText -Force
    [IO.File]::WriteAllBytes($pfx, $Cert.Export('Pfx', 'lab'))
    $imp = Import-PfxCertificate -FilePath $pfx -CertStoreLocation Cert:\CurrentUser\My -Password $pw
    $sig = Set-AuthenticodeSignature -FilePath $Dest -Certificate $imp[0] -IncludeChain Signer -HashAlgorithm SHA256
    Remove-Item $pfx -Force
    if (-not (Get-AuthenticodeSignature $Dest).SignerCertificate) { throw "not signed: $($sig.StatusMessage)" }
}
function Add-ToStore($Cert, [string]$Store) {
    $s = New-Object Security.Cryptography.X509Certificates.X509Store $Store, 'LocalMachine'
    $s.Open('ReadWrite'); $s.Add((New-Object Security.Cryptography.X509Certificates.X509Certificate2 (, $Cert.RawData))); $s.Close()
}

function Invoke-SigOffline {
    New-Item $script:SigOut -ItemType Directory -Force | Out-Null
    New-Item $script:SigDir -ItemType Directory -Force | Out-Null
    $build = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion')
    $record = [ordered]@{ build = "$($build.CurrentBuildNumber).$($build.UBR)"; edition = $build.ProductName; display = $build.DisplayVersion }
    $script:T0 = (Get-Date).AddSeconds(-2)

    # observers: the hosts names first, then the listeners and the logs
    Sig-Step 'hosts' {
        $hosts = "$env:SystemRoot\System32\drivers\etc\hosts"
        $names = 'ctldl.windowsupdate.com', 'crl.microsoft.com', 'www.microsoft.com', 'oneocsp.microsoft.com', 'aia.lab.test'
        Add-Content -LiteralPath $hosts -Value ($names | ForEach-Object { "127.0.0.1 $_" })
        Clear-DnsClientCache
    }
    Sig-Step 'listeners' { foreach ($p in 80, 8080, 389) { Start-Listener $p }; Start-Sleep 3; foreach ($j in Get-Job) { if ($j.State -ne 'Running') { throw "listener job $($j.Id) is $($j.State): $(Receive-Job $j -ErrorAction SilentlyContinue 2>&1)" } } }
    Sig-Step 'event logs' { foreach ($l in $script:Logs) { & wevtutil.exe sl $l /e:true /ms:67108864; if ($LASTEXITCODE -ne 0) { throw "wevtutil $l -> $LASTEXITCODE" } } }
    Sig-Step 'pktmon' { & pktmon.exe start --capture --comp all --file-name "$script:SigOut\all.etl" | Out-Null; if ($LASTEXITCODE -ne 0) { throw "pktmon start -> $LASTEXITCODE" } }
    # An observer that cannot see a known stimulus proves nothing: connect to each port, query a name that is in no hosts entry, and read a loopback SMB share.
    Sig-Step 'observer self-check' {
        $before = Get-Obs
        foreach ($p in 80, 8080, 389) { $c = New-Object Net.Sockets.TcpClient; $c.Connect('127.0.0.1', $p); $c.Close() }
        try { $null = Resolve-DnsName 'nx.lab.test' -DnsOnly -ErrorAction Stop } catch { }
        try { $null = Test-Path '\\127.0.0.1\c$' } catch { }
        Start-Sleep -Seconds 4
        $d = Diff-Obs $before (Get-Obs)
        $record['selfCheck'] = $d
        foreach ($k in 'tcp80', 'tcp8080', 'tcp389', 'dnsNx') { if ($d[$k] -lt 1) { throw "the observer $k did not see its own stimulus (delta $($d[$k]))" } }
        "smb after a loopback share read: $($d['smb']) (sandbox mapping events apart: $($d['smbVsmb']))"
    }
    # The controls: before the product runs, so a silent observer is known to be a working one only if the control later fires; the order here does not matter.

    # certificates and signed copies
    $classes = [ordered]@{
        httpIp   = 'http://127.0.0.1:8080/'
        httpName = 'http://aia.lab.test/'
        smb      = 'file://\\127.0.0.1\lab\c.crt'
        ldap     = 'ldap://127.0.0.1:389/CN=Lab?cACertificate?base?objectClass=certificationAuthority'
        dnsOnly  = 'http://nx.lab.test/'
    }
    $files = [ordered]@{}
    $root = $null; $inter = $null
    Sig-Step 'make certificates' {
        $script:Root = New-LabCert 'Uni Lab Root' $null $true $null 60
        $script:Inter = New-LabCert 'Uni Lab Intermediate' $script:Root $true $null 40
        foreach ($c in $classes.Keys) {
            $leaf = New-LabCert "Uni Lab Leaf $c" $script:Inter $false $classes[$c] 30
            $dest = "$script:SigDir\leaf-$c.exe"
            Sign-Copy $dest $leaf
            $files[$c] = $dest
        }
        "$($files.Count) signed copies"
    }
    $leaves = @($files.Values)

    # three phases: nothing in a store, root and intermediate in the CA store only, then the root trusted
    $phases = [ordered]@{}
    Sig-Step 'phase 1: no certificate in a store' { $phases['p1'] = Run-Sig 'p1' $leaves; $phases['p1'].files.Count }
    Sig-Step 'control AIA fetch (phase 1)' { $record['controlP1'] = Run-Sig 'control-p1' $leaves -Control; 'done' }
    Sig-Step 'phase 2: root and intermediate in the CA store' {
        Add-ToStore $script:Root 'CA'; Add-ToStore $script:Inter 'CA'
        $phases['p2'] = Run-Sig 'p2' $leaves; $phases['p2'].files.Count
    }
    Sig-Step 'phase 3: root trusted' {
        Add-ToStore $script:Root 'Root'
        $phases['p3'] = Run-Sig 'p3' $leaves; $phases['p3'].files.Count
    }
    Sig-Step 'control CDP and OCSP (phase 3)' { $record['controlP3'] = Run-Sig 'control-p3' $leaves -Control; 'done' }

    # Microsoft files: copies of ntdll.dll and cmd.exe, and a file only Administrators can read
    $ms = @()
    Sig-Step 'copies of ntdll.dll and cmd.exe' {
        Copy-Item "$env:SystemRoot\System32\ntdll.dll" "$script:SigDir\ntdll.dll" -Force
        Copy-Item "$env:SystemRoot\System32\cmd.exe" "$script:SigDir\cmd.exe" -Force
        $r = Run-Sig 'ms' @("$script:SigDir\ntdll.dll", "$script:SigDir\cmd.exe"); $phases['ms'] = $r; 'ok'
    }
    Sig-Step 'file readable only by Administrators' {
        $f = "$script:SigDir\admin-only.exe"
        Copy-Item "$bin\uni-lab.exe" $f -Force
        & icacls.exe $f /inheritance:r /grant:r '*S-1-5-32-544:(F)' '*S-1-5-18:(F)'   # by SID: group names are localized | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "icacls -> $LASTEXITCODE" }
        $null = Get-Content -LiteralPath $f -TotalCount 1 -Encoding Byte   # the elevated guest itself can read it
        $phases['admin'] = Run-Sig 'admin' @($f); 'ok'
    }

    # AuthRoot: a Microsoft file whose root is removed from every store, the root download redirected to the listener. The root is read from the file's own chain: Windows
    # files chain to Microsoft Root Certificate Authority 2010 (through Microsoft Windows Production PCA 2011), store and third-party code to the 2011 root; the 2011 root is
    # preferred when some file in System32 chains to it, else the first file's root is used, and every root found is recorded.
    Sig-Step 'authroot' {
        $roots = @{}
        # ntdll.dll and friends first (they are signed by every Windows build), then the first 600 files; a chain that does not build to the end is retried, and the root is the last
        # element when it is self-issued (Build() can say false on a busy machine, the third run's scan found nothing in 20 s)
        $named = 'ntdll.dll', 'kernel32.dll', 'kernelbase.dll', 'user32.dll' | ForEach-Object { Get-Item "$env:SystemRoot\System32\$_" -ErrorAction SilentlyContinue }
        $cands = @($named) + @(Get-ChildItem "$env:SystemRoot\System32\*.exe", "$env:SystemRoot\System32\*.dll" -ErrorAction SilentlyContinue | Select-Object -First 600)
        foreach ($f in $cands) {
            $s = Get-AuthenticodeSignature $f.FullName
            if (-not $s.SignerCertificate) { continue }
            $root = $null
            foreach ($try in 1..3) {
                $chain = New-Object Security.Cryptography.X509Certificates.X509Chain; $chain.ChainPolicy.RevocationMode = 'NoCheck'
                $null = $chain.Build($s.SignerCertificate)
                $last = $chain.ChainElements[$chain.ChainElements.Count - 1].Certificate
                if ($last.Subject -eq $last.Issuer) { $root = $last; break }
                Start-Sleep -Seconds 2
            }
            if (-not $root) { continue }
            if (-not $roots.ContainsKey($root.Thumbprint)) { $roots[$root.Thumbprint] = [ordered]@{ subject = $root.Subject; file = $f.FullName } }
            if ($roots.Count -ge 1 -and $f.Name -in 'ntdll.dll', 'kernel32.dll', 'kernelbase.dll', 'user32.dll') { break }
        }
        $record['rootsFound'] = @($roots.Values)
        if (-not $roots.Count) { throw 'no System32 file with an embedded signature whose chain builds to a root' }
        $want = @($roots.Keys | Where-Object { $roots[$_].subject -like '*Microsoft Root Certificate Authority 2011*' })
        $thumb = if ($want.Count) { $want[0] } else { @($roots.Keys)[0] }
        $pick = $roots[$thumb].file
        $record['authrootFile'] = $pick; $record['authrootRoot'] = $roots[$thumb].subject
        # Windows services restore a removed root within a minute or so (svchost fetched it again in the first run), so the root is removed again right before each run
        function Remove-Root {
            $n = 0
            foreach ($st in 'Root', 'AuthRoot') {
                $store = New-Object Security.Cryptography.X509Certificates.X509Store $st, 'LocalMachine'; $store.Open('ReadWrite')
                foreach ($c in @($store.Certificates | Where-Object { $_.Thumbprint -eq $thumb })) { $store.Remove($c); $n++ }
                $store.Close()
            }
            return $n
        }
        function Test-Root { foreach ($st in 'Root', 'AuthRoot') { $store = New-Object Security.Cryptography.X509Certificates.X509Store $st, 'LocalMachine'; $store.Open('ReadOnly'); $n = @($store.Certificates | Where-Object { $_.Thumbprint -eq $thumb }).Count; $store.Close(); if ($n) { return $true } }; return $false }
        # Windows keeps a downloaded root in the cryptnet URL cache and the root-update list in the registry: with them in place the root comes back without any request (the
        # first run: the product said valid with the root missing, and the control saw no request). The cold steps clear them, so a request has to be made to get the root.
        function Clear-UrlCaches {
            $dirs = "$env:USERPROFILE\AppData\LocalLow\Microsoft\CryptnetUrlCache", "$env:SystemRoot\System32\config\systemprofile\AppData\LocalLow\Microsoft\CryptnetUrlCache", "$env:SystemRoot\ServiceProfiles\LocalService\AppData\LocalLow\Microsoft\CryptnetUrlCache"
            $count = { @($dirs | Where-Object { Test-Path $_ } | ForEach-Object { Get-ChildItem $_ -Recurse -Force -File -ErrorAction SilentlyContinue }).Count }
            $was = & $count
            & certutil.exe -urlcache '*' delete | Out-Null
            foreach ($d in $dirs) { if (Test-Path $d) { Get-ChildItem $d -Recurse -Force -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue } }
            $k = 'HKLM:\SOFTWARE\Microsoft\SystemCertificates\AuthRoot\AutoUpdate'
            $ctl = [bool](Get-ItemProperty -Path $k -Name EncodedCtl -ErrorAction SilentlyContinue)
            if ($ctl) { Remove-ItemProperty -Path $k -Name EncodedCtl -ErrorAction SilentlyContinue }
            "cache files $was -> $(& $count), root-update list present before: $ctl"
        }
        $removed = Remove-Root
        $record['authrootRemoved'] = $removed
        if (-not $removed) { throw "the root $($roots[$thumb].subject) was in no LocalMachine store to remove" }
        Clear-DnsClientCache
        $record['authrootPresentBeforeProduct'] = Test-Root
        $phases['authroot'] = Run-Sig 'authroot' @($pick)
        $record['authrootPresentAfterProduct'] = Test-Root
        # cold: root missing and nothing cached
        $null = Remove-Root; $record['clearBeforeCold'] = Clear-UrlCaches; Clear-DnsClientCache
        $record['authrootPresentBeforeCold'] = Test-Root
        $phases['authrootcold'] = Run-Sig 'authrootcold' @($pick)
        $record['authrootPresentAfterCold'] = Test-Root
        $null = Remove-Root; $record['clearBeforeControl'] = Clear-UrlCaches; Clear-DnsClientCache
        $record['authrootPresentBeforeControl'] = Test-Root
        $record['controlAuthroot'] = Run-Sig 'control-authroot' @($pick) -Control
        $record['authrootPresentAfterControl'] = Test-Root
        $removed
    }

    # stop the observers and keep the raw logs
    Sig-Step 'collect' {
        & pktmon.exe stop | Out-Null
        foreach ($l in $script:Logs) { & wevtutil.exe epl $l "$script:SigOut\$($l -replace '[/\\]', '_').evtx" }
        foreach ($l in $script:Logs[1], $script:Logs[2]) { Set-Content "$script:SigOut\$($l -replace '[/\\]', '_').txt" (@(Get-WinEvent -FilterHashtable @{ LogName = $l; StartTime = $script:T0 } -ErrorAction SilentlyContinue | ForEach-Object { "$($_.TimeCreated.ToString('o')) $($_.Id) $($_.Message -replace '\s+', ' ')" })) -Encoding UTF8 }
        Get-Job | Stop-Job; Get-Job | Remove-Job -Force
    }

    [ordered]@{ record = $record; classes = $classes; steps = $script:SigSteps; runs = $script:SigRuns; phases = $phases } |
        ConvertTo-Json -Depth 12 | Set-Content "$out\sig-offline.json" -Encoding UTF8
}
