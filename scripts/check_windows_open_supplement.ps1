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
function Open-Path([string]$Path) {
    Press 'Ctrl+O'
    $null = Wait-For 'file picker' {
        $f = [ArcForgeDesktop]::GetForegroundWindow()
        [ArcForgeDesktop]::Owner($f) -eq $window -and [ArcForgeDesktop]::Title($f) -eq 'Open archive'
    }
    $null = Enter-DialogPath $app.Id $Path
    Press 'Enter'
}
function Check-Return {
    $null = Wait-For 'original selection' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and
        (Test-Selected $window 'Keep.txt') -and ([ArcForgeDesktop]::Title($window) -like '*Current.zip*')
    } 8
    Start-Sleep -Milliseconds 800
    if (-not (Test-Selected $window 'Keep.txt') -or (Find-Row $window 'Other.txt')) { throw 'Unexpected replacement of the first archive.' }
    Shot "$mode-return"
}
function Close-Failure {
    $report.stage = 'failure prompt'
    $dialog = Owned-Prompt $mode
    $reason = switch ($mode) {
        'missing' { 'os error 2)' }
        'locked' { 'os error 32)' }
        'damaged' { 'is incomplete' }
        'unsupported' { 'is not an archive' }
    }
    $null = Wait-For "specific message for $mode" { Find-NamesContaining $dialog $reason } 10
    $report.alert = @(Find-NamesContaining $dialog ' ')
    Shot "$mode-prompt"
    Press 'Escape'
    $report.stage = 'cancel'
    Check-Return
}
function Test-Recent {
    $report.stage = 'opening another document'
    foreach ($pair in @(@($north,'North.txt'),@($south,'South.txt'),@($archive,'Keep.txt'))) {
        Open-Path $pair[0]
        $null = Wait-For "visible $($pair[1])" { Find-Row $window $pair[1] }
    }
    Select-Note
    $report.stage = 'two recent archives'
    if ($mode -eq 'locked') { $lock = [IO.File]::Open($south,'Open','Read','None') }
    else { [IO.File]::Move($south,$south+'.moved') }
    try {
        Click-Control $window 'Recent archives…'
        $report.labels = @(Wait-For 'two paths' {
            $paths = @([ArcForgeDesktop]::PopupLabels($app.Id) | Where-Object { $_ -like '*Field notes.zip' })
            if ($paths.Count -eq 2) { $paths }
        } 9)
        $item = $report.labels | Where-Object { $_ -like '*South*' }
        if (-not $item -or -not ($report.labels -like '*North*')) { throw 'Indistinguishable recent paths.' }
        Move-MenuTo $app.Id $item
        Shot "$mode-recent"
        Press 'Enter'
        Close-Failure
        $report.stage = 'same recent entry after Escape'
        Click-Control $window 'Recent archives…'
        $null = Wait-For 'both recents still available' { [ArcForgeDesktop]::PopupContains($app.Id, $item) }
        Move-MenuTo $app.Id $item
        Press 'Enter'
        $prompt = Owned-Prompt 'recovery options'
        $null = Wait-For 'recovery choices' {
            (Find-Named $prompt 'Retry') -and (Find-Named $prompt 'Remove from recents') -and
                (Find-Named $prompt 'Choose file…')
        } 10
        if ($mode -eq 'missing') {
            $report.stage = 'forget only South'
            Click-Control $prompt 'Remove from recents'
            $null = Wait-For 'the previous selection' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Test-Selected $window 'Keep.txt') }
            Click-Control $window 'Recent archives…'
            $null = Wait-For 'only the other path remains, with a unique basename' {
                [ArcForgeDesktop]::PopupContains($app.Id, 'Field notes.zip') -and
                    -not [ArcForgeDesktop]::PopupContains($app.Id, $item)
            }
            Shot 'missing-removed'
            Move-MenuTo $app.Id 'Field notes.zip'
            Press 'Enter'
            $null = Wait-For 'open North after removing South' { Find-Row $window 'North.txt' }
            Shot 'missing-north'
        } else {
            $report.stage = 'another file picker'
            Click-Control $prompt 'Choose file…'
            $null = Wait-For 'native Open from the diagnostic' {
                $f = [ArcForgeDesktop]::GetForegroundWindow()
                [ArcForgeDesktop]::Owner($f) -eq $window -and [ArcForgeDesktop]::Title($f) -eq 'Open archive'
            }
            $picker = [ArcForgeDesktop]::GetForegroundWindow()
            $null = Wait-For 'loaded file picker' { (Find-Named $picker 'Cancel') -and (Find-Named $picker 'Open') }
            Start-Sleep -Milliseconds 700
            Shot 'locked-picker'
            Click-Control $picker 'Cancel'
            $null = Wait-For 'selection after picker cancel' {
                [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Test-Selected $window 'Keep.txt')
            }
            Click-Control $window 'Recent archives…'
            $null = Wait-For 'the unavailable path' { [ArcForgeDesktop]::PopupContains($app.Id, $item) }
            Move-MenuTo $app.Id $item
            Press 'Enter'
            $prompt = Owned-Prompt 'retry'
            $null = Wait-For 'retry action' { Find-Named $prompt 'Retry' }
        }
    } finally {
        if ($mode -eq 'locked') { $lock.Dispose() }
        else { [IO.File]::Move($south+'.moved',$south) }
    }
    $report.stage = 'retry restored path'
    if ($mode -eq 'locked') { Click-Control $prompt 'Retry' } else { Open-Path $south }
    $null = Wait-For 'correct re-opened path after restoration' { Find-Row $window 'South.txt' }
    Shot "$mode-restored"
}
function Test-Log {
    $report.stage = 'extract'
    $expected = Join-Path $work 'Keep.txt'
    Click-Control $window 'Extract 1 file'
    $null = Wait-For 'output in the disposable directory' { Find-NamesContaining $window $expected }
    $null = Move-FocusTo $app.Id @('Extract') -Maximum 60
    Press 'Enter'
    $done = Wait-For 'completed extraction' {
        $f = [ArcForgeDesktop]::GetForegroundWindow()
        if ([ArcForgeDesktop]::ProcessOf($f) -eq $app.Id -and (Find-Named $f 'Done')) { $f }
    } 30
    $report.extracted = (Get-FileHash -LiteralPath $expected).Hash
    if ([IO.File]::ReadAllText($expected) -cne "This document stays open.") { throw 'Wrong output.' }
    Shot 'log-result'
    Click-Control $done 'Done'
    $null = Wait-For 'original window' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window }
    # The owned dialog is gone before the document processes the focus change.
    Start-Sleep -Milliseconds 900
    $report.stage = 'open Activity'
    Press 'Ctrl+J'
    $activity = Owned-Prompt 'Activity'
    if ([ArcForgeDesktop]::Title($activity) -ne 'Activity') { throw 'Unexpected prompt.' }
    Shot 'log-before'
    foreach ($decision in 'cancel','confirm') {
        $report.stage = "clear log and $decision"
        Click-Control $activity 'Clear log…'
        $dialog = Wait-For 'clear confirmation' {
            $f = [ArcForgeDesktop]::GetForegroundWindow()
            if ($f -ne $activity -and [ArcForgeDesktop]::ProcessOf($f) -eq $app.Id -and (Find-Named $f 'Clear log')) { $f }
        } 9
        Shot "log-$decision"
        if ($decision -eq 'cancel') { Press 'Escape' } else { Click-Control $dialog 'Clear log' }
        $null = Wait-For "activity after $decision" {
            $button = Find-Named $activity 'Clear log…'
            [ArcForgeDesktop]::GetForegroundWindow() -eq $activity -and $button -and
                ($button.Current.IsEnabled -eq ($decision -eq 'cancel'))
        } 9
        Shot "log-after-$decision"
        if ((Get-FileHash -LiteralPath $expected).Hash -cne $report.extracted) { throw 'Clearing the log affected output bytes.' }
    }
}
$screen = [ArcForgeDesktop]::Screen()
$failed = @()
foreach ($mode in 'damaged','unsupported','missing','locked','log') {
    $profileDir = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
    @{ appearance = 'light'; window = @{ width = [Math]::Min(1120, $screen[0]-80); height = [Math]::Min(715, $screen[1]-80) } } |
        ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $profileDir 'settings.json')
    $work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString('N')))).FullName
    $archive = Join-Path $work 'Current.zip'
    $north = Join-Path $work 'North/Field notes.zip'
    $south = Join-Path $work 'South/Field notes.zip'
    $damaged = Join-Path $work 'Incomplete.zip'
    $unsupported = Join-Path $work 'Unknown.dat'
    foreach ($path in $north,$south) { $null = [IO.Directory]::CreateDirectory((Split-Path $path)) }
    New-FixtureZip $archive ([ordered]@{ 'Keep.txt' = 'This document stays open.'; 'Second.txt' = 'Unrelated.' })
    New-FixtureZip $north ([ordered]@{ 'North.txt' = 'Trip to the mountains' })
    New-FixtureZip $south ([ordered]@{ 'South.txt' = 'Walk by the lake' })
    New-FixtureZip $damaged ([ordered]@{ 'Other.txt' = 'First file'; 'Next.txt' = 'Second file' })
    $stream = [IO.File]::Open($damaged,'Open','Write')
    try { $stream.SetLength($stream.Length - 22) } finally { $stream.Dispose() }
    [IO.File]::WriteAllBytes($unsupported,[byte[]]@(173,119,38,172,3,242,22,157,31,45,41,20,109,173,225,164,50,24,16,5,39,69,235,0,196,12,214,11,101,103,54,10))
    $report = [ordered]@{
        product = Get-ProductIdentity $Application
        desktop = Get-DesktopIdentity
        original = (Get-FileHash -LiteralPath $archive).Hash
        sources = @{}
        frames = [ordered]@{}
        status = 'failed'
        stage = 'launch'
    }
    foreach ($path in $north,$south,$damaged,$unsupported) {
        $report.sources[[IO.Path]::GetRelativePath($work,$path)] = (Get-FileHash -LiteralPath $path).Hash
    }
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    if ($env:TARGET -eq 'x86_64-pc-windows-msvc' -and $report.desktop.architecture -eq 'Arm64') {
        $start.Environment['GALLIUM_OVERRIDE_CPU_CAPS'] = 'sse2'
        $start.Environment['LP_NATIVE_VECTOR_WIDTH'] = '128'
    }
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
    $start.ArgumentList.Add($archive)
    $app = [Diagnostics.Process]::Start($start)
    try {
        $window = Wait-For 'the archive' {
            $w = [ArcForgeDesktop]::Find($app.Id, 'Current.zip', $false)
            if ($w -ne [IntPtr]::Zero -and (Find-Row $w 'Keep.txt')) {
                if ($w -eq [ArcForgeDesktop]::GetForegroundWindow()) { $w }
                else { [void][ArcForgeDesktop]::SetForegroundWindow($w) }
            }
        } 90
        [ArcForgeDesktop]::MoveIntoView($window)
        [ArcForgeDesktop]::MovePointer(4,4)
        Start-Sleep -Milliseconds 500
        Select-Note
        Shot "$mode-start"
        switch ($mode) {
            damaged { Open-Path $damaged; Close-Failure }
            unsupported { Open-Path $unsupported; Close-Failure }
            missing { Test-Recent }
            locked { Test-Recent }
            log { Test-Log }
        }
        foreach ($name in $report.sources.Keys) {
            if ((Get-FileHash -LiteralPath (Join-Path $work $name)).Hash -cne $report.sources[$name]) {
                throw "Changed $name"
            }
        }
        if ((Get-FileHash -LiteralPath $archive).Hash -cne $report.original) { throw 'Input changed.' }
        $report.status = 'passed'
    } catch {
        $report.error = $_.Exception.Message
        $report.trace = $_.ScriptStackTrace
        $failed += $mode
        try {
            Shot "$mode-failed"
            $report.focus = Describe-Element (Get-Focused $app.Id)
            $report.names = @(Find-NamesContaining ([ArcForgeDesktop]::GetForegroundWindow()) '')
            $report.popup = [ArcForgeDesktop]::PopupLabels($app.Id)
        } catch { $report.capture_error = $_.Exception.Message }
    } finally {
        $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output "$mode.json")
        if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
        $app.Dispose()
    }
}
if ($failed.Count) { throw "Failed observations: $($failed -join ', ')" }
