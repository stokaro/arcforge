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

# Separate time to first painted change from the original UIA poll.
# The list rectangle is read from UIA. Only read the text of the top
# two rows, away from the mouse and the viewport scroll bar.
Add-Type -ReferencedAssemblies @($script:DesktopReferences | Sort-Object -Unique) -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
public static class FirstRecords
{
    public static byte[] Read(int x, int y)
    {
        const int width = 156, height = 41;
        using var bitmap = new Bitmap(width, height, PixelFormat.Format32bppArgb);
        using var g = Graphics.FromImage(bitmap);
        g.CopyFromScreen(new Point(x, y), Point.Empty, new Size(width, height));
        var data = bitmap.LockBits(new Rectangle(0,0,width,height), ImageLockMode.ReadOnly, bitmap.PixelFormat);
        try {
            var bytes = new byte[width*height*4];
            Marshal.Copy(data.Scan0, bytes, 0, bytes.Length);
            return bytes;
        } finally { bitmap.UnlockBits(data); }
    }

    public static int Changed(byte[] a, byte[] b)
    {
        int count = 0;
        for (int i=0; i<a.Length; i+=4)
            if (Math.Abs(a[i+1]-b[i+1])>32) count++;
        return count;
    }
}
'@

function Measure-ArchiveWindow([string]$Name, [string]$Binary, [string]$Revision) {
    $portable = (New-Item -ItemType Directory -Path (Join-Path $fixture $Name)).FullName
    @{ appearance = 'light'; window = @{ width = 940; height = 660 } } |
        ConvertTo-Json | Set-Content -LiteralPath (Join-Path $portable 'settings.json')
    $start = [Diagnostics.ProcessStartInfo]::new([IO.Path]::GetFullPath($Binary))
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $portable
    $start.ArgumentList.Add($archive)
    $sample = [ordered]@{ revision = $Revision; binary_sha256 = (Get-FileHash -LiteralPath $Binary).Hash }
    $report.runs[$Name] = $sample
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $window = [IntPtr]::Zero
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
        # Select-ArchiveRow starts with Up. In an unselected list that moves
        # to the very last entry, outside the helper's 40-row search range.
        $null = Move-FocusToList $app.Id 'archive'
        $sample.first_pixels = [ArcForgeDesktop]::Capture($window, $app.Id, (Join-Path $Output "$Name-open.png"))
        $bounds = Wait-For 'first record geometry after moving the window' {
            $row = Find-Row $window 'Note 000000.txt'
            if ($row) {
                $rect = $row.Current.BoundingRectangle
                if ($rect -is [Windows.Rect] -and -not $rect.IsEmpty) { $rect }
            }
        }
        $x = [int]($bounds.Left + $bounds.Width / 2)
        $y = [int]($bounds.Top + 85)
        # Compare the same native wheel input on both builds. The original
        # build has no End/Home binding for archive contents.
        foreach ($ticks in @(-8, 8)) {
            $timer.Restart()
            [ArcForgeDesktop]::WheelAt($window, $x, $y, $ticks)
            $null = Wait-For 'archive list scrolled' {
                # The tree can briefly disappear while the app redraws. Require
                # at least one visible numbered record for either observation.
                $rows = @(Get-Rows $window | ForEach-Object { $_.Current.Name } |
                    Where-Object { $_ -match '^Note [0-9]{6}\.txt' })
                if ($rows.Count) {
                    if ($ticks -lt 0) { $rows -notcontains 'Note 000000.txt' }
                    else { $rows -contains 'Note 000000.txt' }
                }
            } 30
            $key = if ($ticks -lt 0) { 'down' } else { 'up' }
            $sample["wheel_${key}_ms"] = $timer.ElapsedMilliseconds
            Start-Sleep -Milliseconds 700
            [ArcForgeDesktop]::MovePointer(4, 4)
            $sample["wheel_${key}_pixels"] = [ArcForgeDesktop]::Capture($window, $app.Id, (Join-Path $Output "$Name-$key.png"))
        }
        $sample.first_record_bounds = @($bounds.Left,$bounds.Top,$bounds.Width,$bounds.Height)
        [ArcForgeDesktop]::MovePointer($x, $y)
        Start-Sleep -Milliseconds 500
        $left = [int]$bounds.Left + 8
        $top = [int]$bounds.Top + 2
        $sample.motion = [Collections.Generic.List[object]]::new()
        $initial = [FirstRecords]::Read($left,$top)
        for ($round=1; $round -le 10; $round++) {
            foreach ($ticks in @(-8,8)) {
                $before = [FirstRecords]::Read($left,$top)
                $timer.Restart()
                [ArcForgeDesktop]::WheelAt($window,$x,$y,$ticks)
                $delivery = $timer.ElapsedMilliseconds
                $first = $null
                $observed = -1
                $changed = 0
                $lastChange = $delivery
                $last = $before
                do {
                    $pixels = [FirstRecords]::Read($left,$top)
                    $time = $timer.ElapsedMilliseconds
                    if ([FirstRecords]::Changed($last,$pixels) -ge 20) {
                        $lastChange = $time
                        $changed += 1
                        if ($null -eq $first) { $first = $time }
                    }
                    $last = $pixels
                    if ($observed -lt 0 -and $ticks -gt 0 -and [FirstRecords]::Changed($initial,$pixels) -lt 20) { $observed=$time }
                    Start-Sleep -Milliseconds 6
                } while ($time -lt 900)
                $rows = @(Get-Rows $window | ForEach-Object { $_.Current.Name } |
                    Where-Object { $_ -match '^Note [0-9]{6}\.txt' })
                $sample.motion.Add([ordered]@{
                    round=$round; ticks=$ticks; delivery=$delivery; first=$first
                    last=$lastChange; frames=$changed; original=$observed
                    endpoint_delta=[FirstRecords]::Changed($initial,$last)
                    first_row=$rows[0]; elapsed=$timer.ElapsedMilliseconds
                })
                if (($rows -contains 'Note 000000.txt') -ne ($ticks -gt 0)) { throw 'Unexpected first visible record' }
            }
        }
        [ArcForgeDesktop]::MovePointer(4,4)
        if ($Name -in @('baseline','candidate')) {
            foreach ($step in @(@('End', 'Note 099999.txt'), @('Home', 'Note 000000.txt'))) {
                $timer.Restart()
                Send-Chord $app.Id $step[0]
                $null = Wait-For "visible selection at $($step[0])" { Test-Selected $window $step[1] } 45
                $sample["$($step[0])_ms"] = $timer.ElapsedMilliseconds
                Start-Sleep -Milliseconds 650
                $sample["$($step[0])_pixels"] = [ArcForgeDesktop]::Capture($window, $app.Id, (Join-Path $Output "$Name-$($step[0]).png"))
            }
        }
        $app.Refresh()
        $sample.peak_working_set_bytes = $app.PeakWorkingSet64
        if ((Get-FileHash -LiteralPath $archive).Hash -cne $report.source_sha256) {
            throw 'Browsing changed the large fixture.'
        }
    } catch {
        $sample.error = $_.Exception.Message
        $sample.trace = $_.ScriptStackTrace
        if ($window -ne [IntPtr]::Zero -and -not $app.HasExited) {
            $sample.focus = Describe-Element (Get-Focused $app.Id)
            $sample.failure = [ArcForgeDesktop]::Capture($window, $app.Id, (Join-Path $Output "$Name-failure.png"))
        }
        throw
    } finally {
        if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
        $app.Dispose()
    }
}
try {
    if ((Get-FileHash -LiteralPath $Baseline).Hash -ceq (Get-FileHash -LiteralPath $Application).Hash) {
        throw 'Identical executables cannot be used for this comparison.'
    }
    # Keep both observations even when the previous build cannot perform a step.
    $failures = [Collections.Generic.List[string]]::new()
    try { Measure-ArchiveWindow 'baseline' $Baseline $BaselineCommit }
    catch { $failures.Add("baseline $($_.Exception.Message)") }
    try { Measure-ArchiveWindow 'candidate' $Application $env:ARCFORGE_PRODUCT_COMMIT }
    catch { $failures.Add("candidate $($_.Exception.Message)") }
    if ($failures.Count) { throw ($failures -join ' / ') }
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.Message
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'large.json')
}
