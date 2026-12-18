# Write the Windows part of the cabinet corpus (#86) with makecab.exe, sign
# one cabinet with a self-signed certificate, and extract every cabinet with
# expand.exe. Run it in a throwaway Windows container, as docs/cab.md
# records: it makes a certificate in the container's own store.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File generate_cab_fixtures.ps1 IN OUT
#
# IN holds the files that `generate_cab_fixtures.py inputs` wrote. OUT gets
# the cabinets, tools.txt with the tool versions and makecab's answers, and
# expand.txt with what expand.exe extracted: one line per file, the
# cabinet, the SHA-256, the size and the path. With -ExpandOnly the
# cabinets are already in OUT (the Quantum corpus, #828), and only
# tools.txt and expand.txt are written.

param(
    [Parameter(Mandatory = $true)][string]$In,
    [Parameter(Mandatory = $true)][string]$Out,
    [switch]$ExpandOnly
)

$ErrorActionPreference = 'Stop'
$work = Join-Path $Out 'work'
New-Item -ItemType Directory -Force -Path $Out, $work | Out-Null
$tools = Join-Path $Out 'tools.txt'

function Note([string]$Text) {
    Add-Content -Path $tools -Value $Text -Encoding UTF8
}

$system = Join-Path $env:SystemRoot 'System32'
Note ('os ' + (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').BuildLabEx)
foreach ($name in 'makecab.exe', 'expand.exe') {
    Note ("$name " + (Get-Item (Join-Path $system $name)).VersionInfo.FileVersion)
}

# What expand.exe makes of each cabinet. It does not read a set: it
# answers 0x80070032 for its first cabinet, which tools.txt records, and
# docs/cab.md says which readers the sets are compared with instead.
function Report {
    $report = Join-Path $Out 'expand.txt'
    Set-Content -Path $report -Value @() -Encoding UTF8
    Get-ChildItem -File $Out | Where-Object { $_.Extension -in '.cab', '.tx_' } | Sort-Object Name | ForEach-Object {
        if ($_.Name -match '-set[2-9]\.cab$') { return }
        $target = Join-Path (Join-Path $Out 'expand') $_.BaseName
        New-Item -ItemType Directory -Force -Path $target | Out-Null
        $answer = & (Join-Path $system 'expand.exe') -R -F:* $_.FullName $target 2>&1
        Note ("expand " + $_.Name + " exit $LASTEXITCODE")
        $answer | Where-Object { $_ -match 'error|ERROR|Cannot|cannot' } | ForEach-Object { Note "  $_" }
        $cabinet = $_.Name
        # Hidden files are listed too.
        Get-ChildItem -Recurse -File -Force $target | Sort-Object FullName | ForEach-Object {
            $hash = (Get-FileHash -Algorithm SHA256 $_.FullName).Hash.ToLowerInvariant()
            $path = $_.FullName.Substring($target.Length + 1).Replace('\', '/')
            Add-Content -Path $report -Value "$cabinet $hash $($_.Length) $path" -Encoding UTF8
        }
    }
}

if ($ExpandOnly) {
    Report
    Note 'done'
    return
}

# docker cp keeps neither times nor attributes: set both here.
$time = [DateTime]::new(2024, 2, 29, 13, 37, 42, [DateTimeKind]::Utc)
Get-ChildItem -Recurse -File $In | ForEach-Object { $_.LastWriteTimeUtc = $time }
(Get-Item (Join-Path $In 'hello.txt')).Attributes = 'ReadOnly, Archive'
(Get-Item (Join-Path $In 'docs\readme.txt')).Attributes = 'Hidden, Archive'
(Get-Item (Join-Path $In 'empty.txt')).Attributes = 'System'

function Source([string]$Path, [string]$Name) {
    '"' + (Join-Path $In $Path) + '" "' + $Name + '"'
}

$all = @(
    (Source 'hello.txt' 'hello.txt'),
    (Source 'docs\readme.txt' 'docs\readme.txt'),
    (Source 'empty.txt' 'empty.txt'),
    '.New Folder',
    (Source 'data\zeros.bin' 'data\zeros.bin'),
    (Source 'data\random.bin' 'data\random.bin')
)
$spanning = @(
    (Source 'hello.txt' 'hello.txt'),
    (Source 'data\random.bin' 'data\random.bin'),
    (Source 'docs\readme.txt' 'docs\readme.txt'),
    (Source 'data\zeros.bin' 'data\zeros.bin')
)

function MakeCab([string]$Name, [string[]]$Settings, [string[]]$Files) {
    $ddf = Join-Path $work "$Name.ddf"
    $lines = @(
        '.OPTION EXPLICIT',
        ".Set DiskDirectoryTemplate=$Out",
        '.Set RptFileName=NUL',
        '.Set InfFileName=NUL',
        '.Set Cabinet=on'
    ) + $Settings + $Files
    Set-Content -Path $ddf -Value $lines -Encoding ASCII
    $answer = & (Join-Path $system 'makecab.exe') /F $ddf 2>&1
    Note "makecab $Name exit $LASTEXITCODE"
    $answer | Where-Object { $_ -match 'error|ERROR' } | ForEach-Object { Note "  $_" }
}

MakeCab 'none' @('.Set CabinetNameTemplate=none.cab', '.Set Compress=off', '.Set MaxDiskSize=0') @(
    (Source 'hello.txt' 'hello.txt'),
    (Source 'docs\readme.txt' 'docs\readme.txt'),
    (Source 'empty.txt' 'empty.txt'),
    (Source 'data\random.bin' 'data\random.bin')
)
MakeCab 'mszip' @('.Set CabinetNameTemplate=mszip.cab', '.Set CompressionType=MSZIP', '.Set MaxDiskSize=0') $all
MakeCab 'lzx15' @('.Set CabinetNameTemplate=lzx15.cab', '.Set CompressionType=LZX', '.Set CompressionMemory=15', '.Set MaxDiskSize=0') $all
MakeCab 'lzx21' @('.Set CabinetNameTemplate=lzx21.cab', '.Set CompressionType=LZX', '.Set CompressionMemory=21', '.Set MaxDiskSize=0') $all
MakeCab 'quantum' @('.Set CabinetNameTemplate=quantum.cab', '.Set CompressionType=QUANTUM', '.Set MaxDiskSize=0') $all
MakeCab 'reserve' @(
    '.Set CabinetNameTemplate=reserve.cab', '.Set CompressionType=MSZIP', '.Set MaxDiskSize=0',
    '.Set ReservePerCabinetSize=16', '.Set ReservePerFolderSize=8', '.Set ReservePerDataBlockSize=4'
) $all
MakeCab 'signed' @(
    '.Set CabinetNameTemplate=signed.cab', '.Set CompressionType=MSZIP', '.Set MaxDiskSize=0',
    '.Set ReservePerCabinetSize=6144'
) @((Source 'hello.txt' 'hello.txt'), (Source 'docs\readme.txt' 'docs\readme.txt'))
MakeCab 'mszip-set' @('.Set CabinetNameTemplate=mszip-set*.cab', '.Set CompressionType=MSZIP', '.Set MaxDiskSize=6144') $spanning
MakeCab 'lzx-set' @('.Set CabinetNameTemplate=lzx-set*.cab', '.Set CompressionType=LZX', '.Set CompressionMemory=21', '.Set MaxDiskSize=6144') $spanning
MakeCab 'none-set' @('.Set CabinetNameTemplate=none-set*.cab', '.Set Compress=off', '.Set MaxDiskSize=9216') @(
    (Source 'hello.txt' 'hello.txt'),
    (Source 'data\random.bin' 'data\random.bin'),
    (Source 'docs\readme.txt' 'docs\readme.txt')
)
MakeCab 'duplicates' @('.Set CabinetNameTemplate=duplicates.cab', '.Set CompressionType=MSZIP', '.Set MaxDiskSize=0', '.Set UniqueFiles=OFF') @(
    (Source 'hello.txt' 'same.txt'),
    (Source 'other\same.txt' 'same.txt')
)

# makecab's single-file form, as setup programs ship compressed files.
& (Join-Path $system 'makecab.exe') (Join-Path $In 'hello.txt') (Join-Path $Out 'hello.tx_') 2>&1 | Out-Null
Note "makecab hello.tx_ exit $LASTEXITCODE"

# A self-signed Authenticode signature in the reserve that signing needs.
# The container trusts the certificate, so the signature is a valid one.
$certificate = New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=ArcForge cabinet fixture' `
    -CertStoreLocation 'Cert:\CurrentUser\My' -NotAfter ([DateTime]::new(2030, 1, 1))
$public = Join-Path $work 'fixture.cer'
Export-Certificate -Cert $certificate -FilePath $public | Out-Null
Import-Certificate -FilePath $public -CertStoreLocation 'Cert:\LocalMachine\Root' | Out-Null
$signature = Set-AuthenticodeSignature -FilePath (Join-Path $Out 'signed.cab') -Certificate $certificate -HashAlgorithm SHA256
Note ('sign signed.cab ' + $signature.Status + ' ' + $signature.StatusMessage)

Report
Note 'done'
