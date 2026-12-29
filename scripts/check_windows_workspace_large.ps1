# Compare the two real debug builds on one hosted desktop. The samples include
# process startup, UIA polling and display latency. No speed threshold is implied.
param(
    [Parameter(Mandatory)][string]$Baseline,
    [Parameter(Mandatory)][string]$BaselineCommit,
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The comparison needs a disposable interactive hosted desktop.'
}
. "$PSScriptRoot/windows_desktop_input.ps1"
$null = New-Item -ItemType Directory -Path $Output
$fixture = Join-Path $env:RUNNER_TEMP ("large-" + [guid]::NewGuid())
python "$PSScriptRoot/windows_workspace_fixtures.py" $fixture --large
if ($LASTEXITCODE) { throw 'Large.zip generation failed.' }
$archive = Join-Path $fixture 'Large.zip'
$report = [ordered]@{
    desktop = Get-DesktopIdentity
    entries = 100000
    source_sha256 = (Get-FileHash -LiteralPath $archive).Hash
    runs = [ordered]@{}
    status = 'failed'
}

function Measure-ArchiveWindow([string]$Name, [string]$Binary, [string]$Revision) {
    $portable = (New-Item -ItemType Directory -Path (Join-Path $fixture $Name)).FullName
    @{ appearance = 'light'; window = @{ width = 1100; height = 700 } } |
        ConvertTo-Json | Set-Content -LiteralPath (Join-Path $portable 'settings.json')
    $start = [Diagnostics.ProcessStartInfo]::new([IO.Path]::GetFullPath($Binary))
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $portable
    $start.ArgumentList.Add($archive)
    $sample = [ordered]@{ revision = $Revision; binary_sha256 = (Get-FileHash -LiteralPath $Binary).Hash }
    $report.runs[$Name] = $sample
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $app = [Diagnostics.Process]::Start($start)
    try {
        $window = Wait-For 'first visible record in Large.zip' {
            if ($app.HasExited) { throw 'ArcForge closed before the first row.' }
            $w = [ArcForgeDesktop]::Find($app.Id, 'Large.zip', $false)
            if ($w -ne [IntPtr]::Zero -and (Find-Row $w 'Note 000000.txt')) { $w }
        } 150
        $sample.first_row_ms = $timer.ElapsedMilliseconds
        $app.Refresh()
        $sample.open_working_set_bytes = $app.WorkingSet64
        $sample.dpi = [ArcForgeDesktop]::GetDpiForWindow($window)
        [ArcForgeDesktop]::MoveIntoView($window)
        [void][ArcForgeDesktop]::SetForegroundWindow($window)
        $null = Wait-For 'large window foreground' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window }
        $null = Move-FocusToList $app.Id 'archive'
        foreach ($step in @(@('End', 'Note 099999.txt'), @('Home', 'Note 000000.txt'))) {
            $timer.Restart()
            Send-Chord $app.Id $step[0]
            $null = Wait-For "visible selection at $($step[0])" { Test-Selected $window $step[1] } 45
            $sample["$($step[0])_ms"] = $timer.ElapsedMilliseconds
            Start-Sleep -Milliseconds 650
            $sample["$($step[0])_pixels"] = [ArcForgeDesktop]::Capture($window, $app.Id, (Join-Path $Output "$Name-$($step[0]).png"))
        }
        $app.Refresh()
        $sample.peak_working_set_bytes = $app.PeakWorkingSet64
        if ((Get-FileHash -LiteralPath $archive).Hash -cne $report.source_sha256) {
            throw 'Browsing changed the large fixture.'
        }
    } finally {
        if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
        $app.Dispose()
    }
}
try {
    Measure-ArchiveWindow 'baseline' $Baseline $BaselineCommit
    Measure-ArchiveWindow 'candidate' $Application $env:GITHUB_SHA
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.Message
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'large.json')
}
