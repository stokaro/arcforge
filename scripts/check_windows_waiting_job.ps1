# Use only a disposable archive and a private destination on a hosted desktop.
param([Parameter(Mandatory)][string]$Application, [Parameter(Mandatory)][string]$Output)
. "$PSScriptRoot/windows_desktop_input.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The check needs an interactive hosted desktop.'
}
$null = New-Item -ItemType Directory -Path $Output
$work = (New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
$env:ARCFORGE_PORTABLE_HOME = (New-Item -ItemType Directory -Path (Join-Path $work 'settings')).FullName
@{ appearance = 'light'; window = @{ width = 980; height = 670 } } |
    ConvertTo-Json | Set-Content -LiteralPath (Join-Path $env:ARCFORGE_PORTABLE_HOME 'settings.json')
$archive = Join-Path $work 'Projects.zip'
$second = Join-Path $work 'Other.zip'
$other = Join-Path $work 'Other'
$dest = (New-Item -ItemType Directory -Path (Join-Path $work 'Project')).FullName
$first = Join-Path $dest 'Note-00000.txt'
$late = Join-Path $dest 'Note-44999.txt'
[IO.File]::WriteAllText($first,'first existing file')
New-FixtureZip $second ([ordered]@{ 'Untouched.txt' = "Keep this document open." })
$code = @'
import sys,zipfile
with zipfile.ZipFile(sys.argv[1],'x') as out:
    for index in range(45000):
        info = zipfile.ZipInfo(f'Project/Note-{index:05}.txt',(2026,1,1,0,0,0))
        out.writestr(info, (f'Public note {index:05}.\n'*96).encode())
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
        $el = Find-Named $Hwnd $Label
        if ((Test-Shown $el) -and $el.Current.IsEnabled) { $el.Current.BoundingRectangle }
    } 90
    [ArcForgeDesktop]::ClickAt($Hwnd, ($b.Left + $b.Width/2), ($b.Top + $b.Height/2), $true)
}
function Press([string]$Chord) { Send-Chord $app.Id $Chord }
function Count-Outputs { [IO.Directory]::GetFiles($dest).Length }
function Assert-Inputs {
    if ((Get-FileHash -LiteralPath $archive).Hash -cne $report.original -or
        (Get-FileHash -LiteralPath $second).Hash -cne $report.second -or
        (Test-Path -LiteralPath $other) -or (Test-Path -LiteralPath (Join-Path $work 'Untouched.txt')) -or
        [IO.File]::ReadAllText($first) -cne 'first existing file' -or [IO.File]::ReadAllText($late) -cne 'late existing file') {
        throw 'A source or existing file changed, or the wrong archive was extracted.'
    }
}
function Wait-Front([string]$Label) {
    Wait-For "owned window with $Label" {
        $fg = [ArcForgeDesktop]::GetForegroundWindow()
        if ($fg -ne $window -and [ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id -and
            (Find-NamesContaining $fg $Label)) { $fg }
    } 100
}
function Choose-Skip([IntPtr]$Dialog) {
    Press 'Alt+A'
    $null = Wait-For 'bulk choices' { [ArcForgeNativeFocus]::FocusedCombo($Dialog,108) }
    Press 'End'
    $null = Wait-For 'skip as the bulk action' { Find-Named $Dialog 'Skip' }
    Press 'Alt+Y'
    $null = Wait-For 'skip the single occupied path' {
        $button = Find-Named $Dialog 'Extract'
        $button -and $button.Current.IsEnabled -and (Find-NamesContaining $Dialog '1 of 1 chosen')
    }
    $null = Move-FocusTo $app.Id @('Extract') -Maximum 15
}
function Show-Activity {
    $fg = [ArcForgeDesktop]::GetForegroundWindow()
    if ([ArcForgeDesktop]::Title($fg) -ne 'Activity') { Press 'Ctrl+J' }
    $activity = Wait-For 'Activity for the first job' {
        $fg = [ArcForgeDesktop]::GetForegroundWindow()
        if ([ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id -and [ArcForgeDesktop]::Title($fg) -eq 'Activity') { $fg }
    }
    for ($i=0; $i -lt 35; $i++) {
        $focus = Get-NativeFocus $activity
        if ($focus -and $focus.class -eq 'SysListView32') { break }
        Press 'Tab'
        Start-Sleep -Milliseconds 120
    }
    Press 'Home'
    Start-Sleep -Milliseconds 350
    $activity
}

$app = Start-Process -FilePath $Application -ArgumentList ('"' + $archive + '"') -PassThru
try {
    $window = Wait-For 'the Projects archive' {
        $w = [ArcForgeDesktop]::Find($app.Id,'Projects.zip',$false)
        if ($w -ne [IntPtr]::Zero -and (Find-Row $w 'Project')) {
            if ($w -eq [ArcForgeDesktop]::GetForegroundWindow()) { $w }
            else { [void][ArcForgeDesktop]::SetForegroundWindow($w) }
        }
    } 90
    [ArcForgeDesktop]::MoveIntoView($window)
    Start-Sleep -Milliseconds 600
    $report.stage = 'first conflict'
    Click-Control $window 'Extract all'
    $null = Wait-For 'one occupied project file in the plan' { Find-NamesContaining $window '1 conflict' } 90
    Save-Observed '01-plan'
    Click-Control $window 'Review conflicts…'
    $dialog = Wait-Front '0 of 1 chosen'
    Choose-Skip $dialog
    Save-Observed '02-first'
    [IO.File]::WriteAllText($late,'late existing file')
    $report.stage = 'background'
    Press 'Enter'
    $null = Wait-For 'enabled Continue in background' {
        $fg = [ArcForgeDesktop]::GetForegroundWindow()
        if ($fg -eq $window -or [ArcForgeDesktop]::ProcessOf($fg) -ne $app.Id) { return }
        $btn = Find-Named $fg 'Continue in background'
        if ((Test-Shown $btn) -and $btn.Current.IsEnabled) {
            $b = $btn.Current.BoundingRectangle
            $report.progress_control = Describe-Element $btn
            [ArcForgeDesktop]::ClickAt($fg, ($b.Left + $b.Width/2), ($b.Top + $b.Height/2), $true)
            return $true
        }
    } 30
    $null = Wait-For 'the unblocked archive' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window }
    Save-Observed '03-background'
    $report.stage = 'switch document'
    Press 'Ctrl+O'
    $null = Wait-For 'owned open dialog' {
        $front = [ArcForgeDesktop]::GetForegroundWindow()
        [ArcForgeDesktop]::Owner($front) -eq $window -and [ArcForgeDesktop]::Title($front) -eq 'Open archive'
    }
    $null = Enter-DialogPath $app.Id $second
    Press 'Enter'
    $window = Wait-For 'the second document' {
        $fg = [ArcForgeDesktop]::GetForegroundWindow()
        if ([ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id -and (Find-Row $fg 'Untouched.txt')) { $fg }
    } 60
    Save-Observed '04-second'
    $report.stage = 'review in Activity'
    $activity = Show-Activity
    $report.waiting = [ArcForgeNativeFocus]::SelectedRow($activity)
    $null = Wait-For 'Review for the first archive' {
        $button = Find-Named $activity 'Review…'
        $button -and $button.Current.IsEnabled -and ([ArcForgeNativeFocus]::SelectedRow($activity) -like '*Projects.zip*' -or
            (Find-NamesContaining $activity 'Projects.zip'))
    } 90
    Save-Observed '05-waiting'
    Click-Control $activity 'Review…'
    $dialog = Wait-Front '0 of 1 chosen'
    $report.before_answer = Count-Outputs
    Assert-Inputs
    if ($report.before_answer -ne 2) { throw 'Output written before reviewing the new name.' }
    Save-Observed '06-late'
    Choose-Skip $dialog
    Save-Observed '07-decided'
    Press 'Enter'
    $report.stage = 'watch original output'
    $null = Wait-For 'resumed first job' { (Count-Outputs) -gt 3 } 120
    $activity = Show-Activity
    $null = Wait-For 'Stop for original job' {
        $button = Find-Named $activity 'Stop'
        $button -and $button.Current.IsEnabled -and (Find-NamesContaining $activity 'Projects.zip')
    }
    Save-Observed '08-running'
    $report.stage = 'stop near completion'
    $null = Wait-For '85 percent of the original entries' { (Count-Outputs) -ge 38250 } 300
    $report.before_stop = Count-Outputs
    if ($report.before_stop -ge 45000) { throw 'All files existed before Stop.' }
    Click-Control $activity 'Stop'
    $null = Wait-For 'the job no longer accepts Stop' {
        $button = Find-Named $activity 'Stop'
        $button -and -not $button.Current.IsEnabled
    } 90
    Start-Sleep -Seconds 2
    # Finishing replaces the running job with a history row. Select it
    # before checking the full report. Never send another Stop.
    $activity = Show-Activity
    Press 'Space'
    Start-Sleep -Milliseconds 500
    $report.terminal = Wait-For 'the terminal report of the original project' {
        $summary = @(Find-NamesContaining $activity 'Extraction canceled')
        if (-not $summary.Count) { $summary = @(Find-NamesContaining $activity 'Extraction completed') }
        if ($summary.Count -and (Find-NamesContaining $activity 'Projects.zip')) { $summary }
    } 25
    $report.after_stop = Count-Outputs
    $report.outcome = [ArcForgeNativeFocus]::SelectedRow($activity)
    Save-Observed '09-terminal'
    Press 'Escape'
    $null = Wait-For 'the other archive still open' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Find-Row $window 'Untouched.txt')
    }
    Save-Observed '10-restored'
    Assert-Inputs
    $message = @($report.terminal) -join "`n"
    if ($message -notmatch 'Extract · Canceled' -or $message -notmatch 'Projects\.zip' -or
        $message -notmatch '([0-9]+) files · [0-9]+ directories') {
        throw 'Activity did not report the completed count for the canceled job.'
    }
    $complete = [int]$Matches[1]
    $partial = '-'
    $written = 0
    if ($message.Contains('Incomplete file:')) {
        if ($message -notmatch 'Incomplete file: Project/(Note-[0-9]{5}\.txt)\s+([0-9]+) bytes written to this file') {
            throw 'The report did not identify a single partial file and its byte count.'
        }
        $partial = $Matches[1]
        $written = [int]$Matches[2]
    }
    $compare = @'
import sys,zipfile,pathlib,json
with zipfile.ZipFile(sys.argv[1]) as z:
    out=pathlib.Path(sys.argv[2])
    partial, count, written = sys.argv[3], int(sys.argv[4]), int(sys.argv[5])
    kept=[f for f in out.iterdir() if f.name not in ('Note-00000.txt','Note-44999.txt')]
    expected = {f'Note-{i:05}.txt' for i in range(1,count+1)}
    if partial != '-':
        assert partial == f'Note-{count+1:05}.txt', (partial,count)
        expected.add(partial)
    assert set(f.name for f in kept)==expected, (len(kept),count,partial)
    bad=[]
    for f in kept:
        data=z.read('Project/'+f.name)
        if f.name==partial:
            assert 0<=written<=len(data)
            data=data[:written]
        if f.read_bytes()!=data:
            bad.append(f.name)
    print(json.dumps(dict(checked=len(kept), complete=count, partial=partial, partial_bytes=written, bad=bad)))
'@
    $report.files = python -I -c $compare $archive $dest $partial $complete $written | ConvertFrom-Json
    if ($LASTEXITCODE -or $report.files.bad.Count -or ($report.files.checked+2) -ne $report.after_stop) {
        throw 'The output set or its bytes did not match the Activity report.'
    }
    $report.status = 'passed'
} catch {
    $report.error = $_.Exception.Message
    $report.trace = $_.ScriptStackTrace
    $report.files_at_error = Count-Outputs
    if (-not $app.HasExited) {
        $report.front = [ArcForgeDesktop]::Title([ArcForgeDesktop]::GetForegroundWindow())
        $report.focus = Describe-Element (Get-Focused $app.Id)
        try { Save-Observed 'failure' } catch { $report.capture_error = $_.Exception.Message }
    }
    throw
} finally {
    $report | ConvertTo-Json -Depth 9 | Set-Content -LiteralPath (Join-Path $Output 'check.json')
    if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
    $app.Dispose()
}
