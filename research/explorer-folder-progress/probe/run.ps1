# Only for a disposable GitHub-hosted runner. Turns real-time protection
# on where the image has it off, and records what the host really is.
param([Parameter(Mandatory)][string]$Probe, [Parameter(Mandatory)][string]$Part, [Parameter(Mandatory)][string]$Output)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Hosted runners only.' }
New-Item -ItemType Directory -Force $Output | Out-Null
function Status {
    try { Get-MpComputerStatus | Select-Object AMRunningMode, RealTimeProtectionEnabled, OnAccessProtectionEnabled, AntivirusSignatureVersion }
    catch { "$_" }
}
$before = Status
if ($Part -ne 'reads') {
    try {
        Set-MpPreference -DisableRealtimeMonitoring $false
        Get-MpPreference | ForEach-Object { $_.ExclusionPath } | Where-Object { $_ } | ForEach-Object { Remove-MpPreference -ExclusionPath $_ }
        Start-Sleep -Seconds 10
    } catch { "Defender: $_" }
}
@{
    os = (Get-CimInstance Win32_OperatingSystem | Select-Object Caption, BuildNumber, TotalVisibleMemorySize)
    cpu = (Get-CimInstance Win32_Processor | Select-Object Name, NumberOfLogicalProcessors)
    disks = @(Get-PhysicalDisk | Select-Object FriendlyName, MediaType, BusType, Size)
    volumes = @(Get-Volume | Where-Object DriveLetter | Select-Object DriveLetter, FileSystem, Size, SizeRemaining)
    defender_before = $before
    defender = (Status)
    exclusions = @(Get-MpPreference | ForEach-Object { $_.ExclusionPath })
    search = "$((Get-Service WSearch -ErrorAction SilentlyContinue).Status)"
} | ConvertTo-Json -Depth 4 | Tee-Object "$Output\host.json"
if ($Part -eq 'reads') {
    # Waiting dominates. Every scenario has its own process and root.
    $jobs = foreach ($name in 'cancel', 'kill', 'shared', 'ranges', 'crowd-blocking', 'crowd-async', 'silent', 'steady') {
        $file = "$Output\$name.json"
        @{ file = $file; process = (Start-Process $Probe -ArgumentList 'reads', 'C:\probe-reads', $name -PassThru -NoNewWindow -RedirectStandardOutput $file) }
    }
    foreach ($name in 'empty', 'refuse') {
        $file = "$Output\$name.json"
        $jobs += @{ file = $file; process = (Start-Process $Probe -ArgumentList $name, "C:\probe-$name" -PassThru -NoNewWindow -RedirectStandardOutput $file) }
    }
    foreach ($job in $jobs) {
        if (-not $job.process.WaitForExit(150000)) { "$($job.file) did not finish"; $job.process.Kill() }
        "== $($job.file)"; Get-Content $job.file
    }
    exit 0
}
$drives = @('C') + @(Get-Volume | Where-Object { $_.DriveLetter -eq 'D' -and $_.FileSystem -eq 'NTFS' } | ForEach-Object { 'D' })
if ($Part -eq 'batches') {
    $plan = foreach ($round in 1..2) { foreach ($layout in 'flat', 'nested') {
        foreach ($shape in 'eager 128 1', 'eager 1024 1', 'eager 8192 1', 'eager 1024 4', 'demand 128 1', 'demand 1024 1', 'demand 8192 1', 'demand 1024 4') { "$layout 20000 $shape" }
    } }
} else {
    $plan = foreach ($layout in 'flat', 'nested') { foreach ($shape in 'eager 1024 1', 'eager 1024 4', 'demand 1024 1', 'demand 1024 4') { "$layout 100000 $shape" } }
}
foreach ($drive in $drives) {
    foreach ($item in $plan) {
        $words = $item.Split(' ')
        $line = & $Probe populate "${drive}:\probe-populate" @words
        $line = $line -replace '^\{', "{`"drive`":`"$drive`","
        $line | Tee-Object -Append "$Output\$Part.jsonl"
    }
}
exit 0
