# Host only. Download pinned packages like the managers lab, never load or run their assemblies here.
function Copy-VolumeTools([string]$Root, [string]$Stage) {
    $pins = @{
        Core = '10c97c55cd6704e88f1b48a51cbc1aaff507d8916e98f119d67b2dd38f5eb7e0'
        Ntfs = 'bf02826334cf8564b5ba7d7b34028e335d065295250636adfaca714ef2211430'
        Streams = '0d27ad1c0e7a33f18b83471784c8cb264f063d16b94c089e69749b396adf9f0f'
        Vhd = '94ed665bd5985ee504ce1471c5514c428347b067dda1ae654018ce6ba1aaeb13'
    }
    $cache = Join-Path $Root 'target\lab\tools\discutils'
    New-Item -ItemType Directory -Force -Path $cache | Out-Null
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    foreach ($part in $pins.Keys) {
        $id = "discutils.$($part.ToLowerInvariant())"
        $file = "$id.0.16.13.nupkg"
        $path = Join-Path $cache $file
        if (-not (Test-Path -LiteralPath $path)) {
            Invoke-WebRequest -UseBasicParsing -Uri "https://api.nuget.org/v3-flatcontainer/$id/0.16.13/$file" -OutFile $path -TimeoutSec 60
        }
        if ((Get-FileHash -LiteralPath $path).Hash -ine $pins[$part]) { throw "unexpected package hash for $file" }
        $zip = [IO.Compression.ZipFile]::OpenRead($path)
        try {
            $name = "DiscUtils.$part.dll"
            [IO.Compression.ZipFileExtensions]::ExtractToFile($zip.GetEntry("lib/net45/$name"), (Join-Path $Stage $name))
        } finally { $zip.Dispose() }
    }
}
