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

function Send-PhysicalDrop([string]$Case, [int]$AtY, [bool]$Batch) {
    $status = Join-Path $profileDir ($Case+'-source.txt')
    $powershell = Join-Path $env:WINDIR 'System32/WindowsPowerShell/v1.0/powershell.exe'
    $start = [Diagnostics.ProcessStartInfo]::new($powershell)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardError = $true
    foreach ($arg in @('-NoProfile','-NonInteractive','-STA','-File',
        (Join-Path $PSScriptRoot 'windows_file_drag_fixture.ps1'),'-Source',$other,'-StatusFile',$status)) {
        $start.ArgumentList.Add($arg)
    }
    if ($Batch) { $start.Environment['ARCFORGE_FIXTURE_SECOND_ZIP'] = $archive }
    $source = [Diagnostics.Process]::Start($start)
    try {
        $form = Wait-For 'physical file source' {
            if ($source.HasExited) { throw "File source exited before showing a window. $($source.StandardError.ReadToEnd())" }
            $h = [ArcForgeDesktop]::Find($source.Id,'ArcForge file drag fixture',$false)
            if ($h -ne [IntPtr]::Zero -and (Test-Path -LiteralPath $status) -and 'shown' -cin (Get-Content -LiteralPath $status)) { $h }
        } 30
        [ArcForgeDesktop]::MoveIntoView($form,1500,240)
        $from = [ArcForgeDesktop]::FrameBounds($form)
        $to = [ArcForgeDesktop]::Origin($window)
        $x = $to[0]+493
        $y = $to[1]+$AtY
        [ArcForgeDesktop]::MovePointer($from[0]+102,$from[1]+67)
        $null = Wait-For 'source label' { 'over-label' -in (Get-Content -LiteralPath $status) }
        [ArcForgeDesktop]::Button(0x0002)
        try {
            $null = Wait-For 'physical file drag' { 'began' -in (Get-Content -LiteralPath $status) }
            [ArcForgeDesktop]::MovePointer($x+35,$y)
            $null = Wait-For 'ArcForge accepts Copy' { 'accepted-copy' -in (Get-Content -LiteralPath $status) }
            [ArcForgeDesktop]::MovePointer($x,$y)
            Start-Sleep -Milliseconds 500
            $report.frames["$Case-hover"] = [ordered]@{
                title = [ArcForgeDesktop]::Title($window)
                dpi = [ArcForgeDesktop]::GetDpiForWindow($window)
                pixels = [ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output "$Case-hover.png"))
            }
        } finally { [ArcForgeDesktop]::Button(0x0004) }
        if (-not $source.WaitForExit(6000) -or $source.ExitCode -ne 0 -or
            'ended-copy' -cnotin (Get-Content -LiteralPath $status)) { throw 'Drop did not finish with Copy.' }
        $report["$Case-source"] = @(Get-Content -LiteralPath $status)
    } finally {
        if (-not $source.HasExited) { $source.Kill() }
        $source.Dispose()
    }
}
function Choice([string]$Name) {
    $report.stage = $Name
    Send-PhysicalDrop $Name 391 $false
    $dialog = Wait-For 'open or add' {
        $fg = [ArcForgeDesktop]::GetForegroundWindow()
        if ($fg -ne $window -and [ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id -and
            (Find-NamesContaining $fg 'would you like to do')) { $fg }
    } 12
    $report["$Name-options"] = @(Find-NamesContaining $dialog '')
    Shot "$Name-choice"
    if ($Name -eq 'cancel') {
        Press 'Escape'
        $null = Wait-For 'same selection' {
            [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Test-Selected $window 'Keep.txt') -and
                -not (Find-NamesContaining $window 'pending change')
        }
        Shot 'cancel-return'
    } elseif ($Name -eq 'open') {
        Press 'Alt+O'
        $null = Wait-For 'dropped archive opened' { Find-Row $window 'Other.txt' }
        Shot 'open-return'
    } else {
        Press 'Alt+A'
        $null = Wait-For 'the add review or a staged ZIP' {
            $fg = [ArcForgeDesktop]::GetForegroundWindow()
            ($fg -ne $dialog -and $fg -ne $window -and [ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id) -or
                ((Find-Row $window 'Other.zip') -and (Find-NamesContaining $window 'pending change'))
        } 12
        Start-Sleep -Milliseconds 500
        $report.add_details = @(Find-NamesContaining ([ArcForgeDesktop]::GetForegroundWindow()) ' ')
        Shot 'add-result'
    }
}
$failed = @()
foreach ($mode in 'batch','choice') {
    $profileDir = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
    @{ appearance = 'light'; window = @{ width = 1120; height = 715 } } |
        ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $profileDir 'settings.json')
    $work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString('N')))).FullName
    $archive = Join-Path $work 'Current.zip'
    $other = Join-Path $work 'Other.zip'
    New-FixtureZip $archive ([ordered]@{ 'Keep.txt' = 'This document stays open.' })
    New-FixtureZip $other ([ordered]@{ 'Other.txt' = 'Another archive.' })
    $report = [ordered]@{
        product = Get-ProductIdentity $Application
        desktop = Get-DesktopIdentity
        original = (Get-FileHash -LiteralPath $archive).Hash
        other = (Get-FileHash -LiteralPath $other).Hash
        frames = [ordered]@{}
        status = 'failed'
        stage = 'launch'
    }
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
    if ($mode -eq 'choice') { $start.ArgumentList.Add($archive) }
    $app = [Diagnostics.Process]::Start($start)
    try {
        $window = Wait-For 'workspace in foreground' {
            $fg = [ArcForgeDesktop]::GetForegroundWindow()
            if ([ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id -and (Find-Named $fg 'Search archive')) { $fg }
        } 50
        [ArcForgeDesktop]::MoveIntoView($window)
        [ArcForgeDesktop]::MovePointer(4,4)
        Start-Sleep -Milliseconds 800
        Shot "$mode-start"
        if ($mode -eq 'batch') {
            $report.stage = 'test target'
            Send-PhysicalDrop 'batch' 530 $true
            $report.stage = 'batch report'
            $dialog = Wait-For 'both test results' {
                $fg = [ArcForgeDesktop]::GetForegroundWindow()
                if ([ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id -and (Find-NamesContaining $fg 'All 2 archives are intact')) { $fg }
            } 17
            $report.alert = @(Find-NamesContaining $dialog '')
            Shot 'batch-report'
            Press 'Enter'
            $null = Wait-For 'workspace after report' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window }
            Shot 'batch-return'
        } else {
            Select-Note
            Choice 'cancel'
            Choice 'open'
            Open-Path $archive
            Select-Note
            Choice 'add'
        }
        if ((Get-FileHash -LiteralPath $other).Hash -cne $report.other -or @(Get-ChildItem -LiteralPath $work -Recurse -Force).Count -ne 2) {
            throw 'Unexpected write.'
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
