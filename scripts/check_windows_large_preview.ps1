# Capture a 100,000-entry document with three non-automatic preview paths.
param([Parameter(Mandatory)][string]$Application, [Parameter(Mandatory)][string]$Output)
. "$PSScriptRoot/windows_desktop_input.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The check needs an interactive hosted desktop.'
}
$null = New-Item -ItemType Directory -Path $Output
$work = (New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
$env:ARCFORGE_PORTABLE_HOME = (New-Item -ItemType Directory -Path (Join-Path $work 'settings')).FullName
@{ appearance = 'light'; window = @{ width = 1120; height = 718 } } |
    ConvertTo-Json | Set-Content -LiteralPath (Join-Path $env:ARCFORGE_PORTABLE_HOME 'settings.json')
$archive = Join-Path $work 'Survey.zip'
$second = Join-Path $work 'Itinerary.zip'
New-FixtureZip $second ([ordered]@{ 'Agenda.txt' = "Meet by the lake at noon." })
$code = @'
import sys,zipfile,random
r = random.Random(1200)
with zipfile.ZipFile(sys.argv[1],'x') as out:
    def add(name,data,deflate=False):
        info = zipfile.ZipInfo(name,(2026,1,1,0,0,0))
        out.writestr(info, data, compress_type=zipfile.ZIP_DEFLATED if deflate else zipfile.ZIP_STORED)
    for name,mib,compressed in [('A stored.bin',65,False),('B compressed.bin',65,True),('C manual.bin',63,True)]:
        add(name,b''.join(r.randbytes(16384)*64 for _ in range(mib)),compressed)
    for index in range(99997):
        add(f'Note {index:06}.txt', str(index))
'@
python -I -c $code $archive
if ($LASTEXITCODE) { throw 'Fixture creation failed.' }
$report = [ordered]@{
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    original = (Get-FileHash -LiteralPath $archive).Hash
    second = (Get-FileHash -LiteralPath $second).Hash
    frames = [ordered]@{}
    status = 'failed'
    stage = 'opening'
}
$watch = [Diagnostics.Stopwatch]::StartNew()
function Save-Observed([string]$Name) {
    $fg = [ArcForgeDesktop]::GetForegroundWindow()
    if ([ArcForgeDesktop]::ProcessOf($fg) -ne $app.Id) { throw "Foreground changed at $Name." }
    $report.frames[$Name] = [ordered]@{
        title = [ArcForgeDesktop]::Title($fg)
        dpi = [ArcForgeDesktop]::GetDpiForWindow($fg)
        elapsed_ms = $watch.ElapsedMilliseconds
        pixels = [ArcForgeDesktop]::Capture($fg,$app.Id,(Join-Path $Output "$Name.png"))
    }
}
function Click-Control([IntPtr]$Hwnd, [string]$Label) {
    $b = Wait-For $Label {
        $el = Find-Typed $Hwnd $Label ([System.Windows.Automation.ControlType]::Button)
        if ((Test-Shown $el) -and $el.Current.IsEnabled) { $el.Current.BoundingRectangle }
    } 30
    [ArcForgeDesktop]::ClickAt($Hwnd, ($b.Left + $b.Width/2), ($b.Top + $b.Height/2), $true)
}
function Press([string]$Chord) { Send-Chord $app.Id $Chord }
function Choose-Record([string]$Label) {
    $rect = Wait-For "$Label geometry" {
        $item = Find-Row $window $Label
        if (Test-Shown $item) { $item.Current.BoundingRectangle }
    }
    [ArcForgeDesktop]::ClickAt($window, ($rect.Left + $rect.Width/2), ($rect.Top + $rect.Height/2))
    $null = Wait-For "selection on $Label" { Test-Selected $window $Label }
    [ArcForgeDesktop]::MovePointer(4,4)
}
function Show-LargeEntry([string]$Name) {
    Choose-Record $Name
    $null = Wait-For 'paged preview button' { Find-Named $window 'Open Paged Preview' }
    Save-Observed "$Name-inspector"
    Click-Control $window 'Open Paged Preview'
    Wait-For 'detached large preview' {
        $fg = [ArcForgeDesktop]::GetForegroundWindow()
        if ($fg -ne $window -and [ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id -and
            [ArcForgeDesktop]::Title($fg) -eq "$Name — Preview") { $fg }
    } 30
}
function Close-LargeEntry {
    Press 'Escape'
    $null = Wait-For 'the Survey workspace' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window }
}
$app = Start-Process -FilePath $Application -ArgumentList ('"' + $archive + '"') -PassThru
try {
    $window = Wait-For 'the first large record' {
        $w = [ArcForgeDesktop]::Find($app.Id,'Survey.zip',$false)
        if ($w -ne [IntPtr]::Zero -and (Find-Row $w 'A stored.bin')) {
            if ($w -eq [ArcForgeDesktop]::GetForegroundWindow()) { $w }
            else { [void][ArcForgeDesktop]::SetForegroundWindow($w) }
        }
    } 150
    $report.first_row_ms = $watch.ElapsedMilliseconds
    [ArcForgeDesktop]::MoveIntoView($window)
    Start-Sleep -Milliseconds 650
    $report.stage = 'direct'
    $preview = Show-LargeEntry 'A stored.bin'
    $null = Wait-For 'partial page without integrity claim' {
        (Find-NamesContaining $preview 'Checksum unchecked') -and -not (Find-NamesContaining $preview 'Data verified')
    } 45
    Save-Observed '01-partial'
    Click-Control $preview 'Next'
    $null = Wait-For 'partial second page' {
        $previous = Find-Named $preview 'Previous'
        $previous -and $previous.Current.IsEnabled -and (Find-NamesContaining $preview 'Checksum unchecked') -and
            -not (Find-NamesContaining $preview 'Data verified')
    }
    Save-Observed '02-second'
    Close-LargeEntry
    $report.stage = 'compressed'
    $preview = Show-LargeEntry 'B compressed.bin'
    $null = Wait-For 'preparation uses disk space' { Find-NamesContaining $preview 'temporary disk space' }
    Save-Observed '03-before-preparing'
    Click-Control $preview 'Prepare Paged Preview'
    $null = Wait-For 'verified compressed member' {
        (Find-NamesContaining $preview 'Data verified') -and (Find-Named $preview 'Next')
    } 120
    Save-Observed '04-prepared'
    Close-LargeEntry
    $report.stage = 'full preview and switch'
    Choose-Record 'C manual.bin'
    $null = Wait-For 'explicit full preview' { Find-Named $window 'Load Full Preview' }
    Save-Observed '05-on-demand'
    Click-Control $window 'Load Full Preview'
    $null = Wait-For 'read in progress' { Find-Named $window 'Stop' }
    Save-Observed '06-reading'
    $report.stop_available_before_open = [bool](Find-Named $window 'Stop')
    Press 'Ctrl+O'
    $null = Wait-For 'Open archive dialog' {
        $front = [ArcForgeDesktop]::GetForegroundWindow()
        [ArcForgeDesktop]::Owner($front) -eq $window -and [ArcForgeDesktop]::Title($front) -eq 'Open archive'
    }
    $null = Enter-DialogPath $app.Id $second
    Press 'Enter'
    $window = Wait-For 'the other archive' {
        $w = [ArcForgeDesktop]::GetForegroundWindow()
        if ([ArcForgeDesktop]::ProcessOf($w) -eq $app.Id -and (Find-Row $w 'Agenda.txt')) { $w }
    } 45
    $report.changed_window_title = [ArcForgeDesktop]::Title($window)
    Choose-Record 'Agenda.txt'
    $null = Wait-For 'only the replacement document preview' {
        (Find-NamesContaining $window 'Data verified') -and -not (Find-NamesContaining $window 'C manual.bin') -and
            -not (Find-Named $window 'Stop')
    }
    Start-Sleep -Seconds 5
    if (-not (Test-Selected $window 'Agenda.txt') -or (Find-NamesContaining $window 'C manual.bin') -or
        (Find-Named $window 'Stop') -or -not (Find-NamesContaining $window 'Data verified')) {
        throw 'A stale preview replaced the new selection.'
    }
    Save-Observed '07-other'
    if ((Get-FileHash -LiteralPath $archive).Hash -cne $report.original -or
        (Get-FileHash -LiteralPath $second).Hash -cne $report.second) { throw 'A source changed.' }
    if (-not $report.stop_available_before_open) { throw 'Preview completed before Ctrl+O.' }
    $report.status = 'passed'
} catch {
    $report.error = $_.Exception.Message
    $report.trace = $_.ScriptStackTrace
    if (-not $app.HasExited) {
        $report.front = [ArcForgeDesktop]::Title([ArcForgeDesktop]::GetForegroundWindow())
        $report.focus = Describe-Element (Get-Focused $app.Id)
        try { Save-Observed 'failure' } catch { $report.capture_error = $_.Exception.Message }
    }
    throw
} finally {
    $app.Refresh()
    $report.peak_working_set_bytes = $app.PeakWorkingSet64
    $report | ConvertTo-Json -Depth 9 | Set-Content -LiteralPath (Join-Path $Output 'check.json')
    if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
    $app.Dispose()
}
