# These observations only run against disposable fixtures and settings.
param([Parameter(Mandatory)][string]$Application, [Parameter(Mandatory)][string]$Output)
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The checks require a disposable interactive hosted desktop.'
}
. "$PSScriptRoot/windows_desktop_input.ps1"
$Application = [IO.Path]::GetFullPath($Application)
$Output = (New-Item -ItemType Directory -Path $Output).FullName
function Press([string]$Key) { Send-Chord $app.Id $Key }
function Shot([string]$Name) {
    $fg = [ArcForgeDesktop]::GetForegroundWindow()
    if ([ArcForgeDesktop]::ProcessOf($fg) -ne $app.Id) { throw "Window not owned by ArcForge at $Name." }
    $report.frames[$Name] = [ordered]@{
        title = [ArcForgeDesktop]::Title($fg)
        dpi = [ArcForgeDesktop]::GetDpiForWindow($window)
        pixels = [ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output "$Name.png"))
    }
}
function Click-Control([IntPtr]$Hwnd, [string]$Label) {
    $b = Wait-For $Label {
        $el = Find-Named $Hwnd $Label
        if ((Test-Shown $el) -and $el.Current.IsEnabled) { $el.Current.BoundingRectangle }
    } 9
    [ArcForgeDesktop]::ClickAt($Hwnd, ($b.Left + $b.Width/2), ($b.Top + $b.Height/2), $true)
}
function Select-Note {
    $el = Wait-For 'archive list' { Find-Row $window 'Keep.txt' }
    $bounds = $el.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($window, ($bounds.Left + $bounds.Width / 2), ($bounds.Top + $bounds.Height / 2))
    $null = Wait-For 'selected original' { (Test-Selected $window 'Keep.txt') -and (Find-NamesContaining $window 'Data verified') }
}
function Owned-Prompt([string]$Name) {
    Wait-For "owned prompt for $Name" {
        $f = [ArcForgeDesktop]::GetForegroundWindow()
        if ($f -ne $window -and [ArcForgeDesktop]::ProcessOf($f) -eq $app.Id -and
            [ArcForgeDesktop]::Title($f) -ne 'Open archive') { $f }
    } 9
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

function Protected-Field {
    Wait-For 'protected native edit' {
        $p = [ArcForgeDesktop]::GetForegroundWindow()
        if ($p -eq $window -or [ArcForgeDesktop]::ProcessOf($p) -ne $app.Id) {return}
        $edit = [ArcForgeNativeFocus]::FocusedEdit($p)
        if ($edit -ne [IntPtr]::Zero -and [ArcForgeDesktop]::HasPasswordStyle($edit)) {$p}
    } 18
}
function Answer([string]$AnswerText) {
    $p = Protected-Field
    if ([ArcForgeDesktop]::GetForegroundWindow() -ne $p) {throw 'Protected field lost focus.'}
    [ArcForgeDesktop]::TypeText($app.Id,$AnswerText)
    Press 'Enter'
}
function Review-First([string]$name) {
    $activity = Show-Activity
    $null = Wait-For 'Review for the first archive' {
        $button = Find-Named $activity 'Review…'
        $button -and $button.Current.IsEnabled -and ([ArcForgeNativeFocus]::SelectedRow($activity) -like '*Postcards.7z*' -or
            (Find-NamesContaining $activity 'Postcards.7z'))
    } 25
    $report.job += @([ArcForgeNativeFocus]::SelectedRow($activity))
    Shot $name
    Click-Control $activity 'Review…'
    $p = Protected-Field
    Start-Sleep -Milliseconds 550
}
$profileDir = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
@{ appearance = 'light'; window = @{ width = 1260; height = 965 } } |
    ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $profileDir 'settings.json')
$work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString('N')))).FullName
$outer = Join-Path $work 'Postcards.7z'
$second = Join-Path $work 'Local.zip'
$fixtureKey = [guid]::NewGuid().ToString('N')
Push-Location $work
try {
    [IO.File]::WriteAllText(''+(Join-Path $work 'North.txt'),'The lake is frozen.')
    $expected=(Get-FileHash -LiteralPath (Join-Path $work 'North.txt')).Hash
    & 7z.exe a -t7z -mhe=off "-p$fixtureKey" 'Postcards.7z' 'North.txt' | Out-Null
    if ($LASTEXITCODE) {throw 'No test archive.'}
    Move-Item 'North.txt' (Join-Path $profileDir 'fixture-source.txt')
    python -I -c "import zipfile,sys;z=zipfile.ZipFile(sys.argv[1],'x');z.writestr('Untouched.txt',b'Only for browsing');z.close()" $second
    if ($LASTEXITCODE) {throw 'No second archive.'}
} finally {Pop-Location}
$report = [ordered]@{
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    original = (Get-FileHash -LiteralPath $outer).Hash
    expected = $expected
    frames = [ordered]@{}
    job = @()
    status = 'failed'
    stage = 'launch'
}
$start = [Diagnostics.ProcessStartInfo]::new($Application)
$start.UseShellExecute = $false
$start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
$start.Environment['ARCFORGE_TEST_1200_POSTCARDS'] = $outer
$start.ArgumentList.Add($outer)
$app = [Diagnostics.Process]::Start($start)
try {
    $window = Wait-For 'opened envelope' {
        $w = [ArcForgeDesktop]::Find($app.Id,'Postcards.7z',$false)
        if ($w -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $w -and (Find-Named $w 'Test')) { $w }
    } 40
    [ArcForgeDesktop]::MoveIntoView($window)
    [ArcForgeDesktop]::MovePointer(4,4)
    Start-Sleep -Milliseconds 600
    $report.stage = 'verify initial selection'
    $null = Select-ArchiveRow $app.Id 'North.txt'
    Start-Sleep -Milliseconds 700
    Click-Control $window 'Enter password…'
    Answer $fixtureKey
    $null = Wait-For 'unlocked' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and !(Find-Named $window 'Enter password…') }
    Start-Sleep -Milliseconds 1500
    $report.stage = 'confirm extraction'
    Click-Control $window 'Extract 1 file'
    Start-Sleep -Milliseconds 1300
    Shot 'plan'
    Click-Control $window 'Extract'
    $report.stage = 'background'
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
    Shot '03-background'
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
    Shot '04-second'

    $report.stage='release'
    [IO.File]::WriteAllText((Join-Path $work 'Postcards.release'),'continue')
    Start-Sleep -Milliseconds 1900
    $report.stage='review'
    Review-First 'waiting'
    Shot 'password'
    Press 'Escape'
    Start-Sleep -Milliseconds 1100
    $report.stage='second review after cancel'
    Review-First 'cancelled'
    if (Get-ChildItem -LiteralPath $work -Recurse -Filter North.txt) {throw 'Premature write.'}
    $report.stage='retry'
    Answer 'invalid-test-answer'
    Start-Sleep -Milliseconds 1900
    if (Get-ChildItem -LiteralPath $work -Recurse -Filter North.txt) {throw 'Write on invalid answer.'}
    Review-First 'refused'
    Shot 'retry'
    $report.stage='verify job'
    Answer $fixtureKey
    $fixtureKey=$null
    $outputFile=Wait-For 'the first output file' {
        Get-ChildItem -LiteralPath $work -Recurse -Filter North.txt
    } 30
    Start-Sleep -Milliseconds 900
    $report.outputHash=(Get-FileHash -LiteralPath $outputFile.FullName).Hash
    if ($report.outputHash -cne $expected) { throw 'Output mismatch.' }
    $report.sourceUnchanged=(Get-FileHash -LiteralPath $outer).Hash -ceq $report.original
    if (!$report.sourceUnchanged) { throw 'Source mismatch.' }
    $activity=Show-Activity
    Shot 'completed'
    Press 'Escape'
    Start-Sleep -Milliseconds 500
    $null=Wait-For 'second document still current' {Find-Row $window 'Untouched.txt'}
    Shot 'second'
    $report.status='passed'
} catch {
    $report.error = $_.Exception.Message
    $report.trace = $_.ScriptStackTrace
    if ([ArcForgeDesktop]::GetForegroundWindow() -eq $window) { try {Shot 'failure'} catch {} }
    throw
} finally {
    if (!$app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
    $app.Dispose()
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'expired.json')
}
