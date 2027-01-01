# Exercise independent archive windows on an isolated Win32 desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][ValidatePattern('^ArcForgeCapture-[a-f0-9]{32}$')][string]$ExpectedDesktop
)

. "$PSScriptRoot/windows_desktop_input.ps1"
[ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
[ArcForgeDesktop]::SetNativeScale()
$null = New-Item -ItemType Directory -Path $Output
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
# A native desktop and a settings profile do not isolate ArcForge's
# recovery scan. Both launches must share only this replay's temporary root.
$privateTemp = (New-Item -ItemType Directory -Path (Join-Path $Output 'temp')).FullName
Set-Content -LiteralPath (Join-Path $settings 'settings.json') -Value `
    '{"appearance":"light","favorites_visible":false,"inspector_visible":false,"window":{"width":880,"height":700}}'
$north = Join-Path $Output 'North archive.zip'
$south = Join-Path $Output 'South archive.zip'
$alias = Join-Path $Output '-Ålias archive.zip'
New-FixtureZip $north ([ordered]@{'North.txt' = "North entry.`n"})
New-FixtureZip $south ([ordered]@{'South.txt' = "South entry.`n"; 'Index.txt' = "An index.`n"})
$null = New-Item -ItemType HardLink -Path $alias -Target $north
$originalNorth = (Get-FileHash -LiteralPath $north).Hash
$originalSouth = (Get-FileHash -LiteralPath $south).Hash

function Start-ArchiveProcess([string[]]$Paths) {
    $start = [Diagnostics.ProcessStartInfo]::new([IO.Path]::GetFullPath($Application))
    $start.UseShellExecute = $false
    $start.WorkingDirectory = [IO.Path]::GetFullPath($Output)
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
    $start.Environment['TEMP'] = $privateTemp
    $start.Environment['TMP'] = $privateTemp
    $start.ArgumentList.Add('--')
    foreach ($path in $Paths) { $start.ArgumentList.Add($path) }
    [Diagnostics.Process]::Start($start)
}

function Send-ArchivePaths([string[]]$Paths) {
    $sender = Start-ArchiveProcess $Paths
    try {
        if (-not $sender.WaitForExit(10000)) { throw 'The second launch kept a separate ArcForge process.' }
        if ($sender.ExitCode -ne 0) { throw "The second launch exited with code $($sender.ExitCode)." }
    } finally {
        if (-not $sender.HasExited) { $sender.Kill(); $null = $sender.WaitForExit(5000) }
        $sender.Dispose()
    }
}

$app = Start-ArchiveProcess @([IO.Path]::GetFullPath($north))
$report = [ordered]@{
    status = 'failed'
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    stage = 'Send a relative hard link and a second archive from another launch'
    steps = [Collections.Generic.List[string]]::new()
}

function Activate-Window([IntPtr]$Window) {
    $null = Wait-For 'the intended archive window to gain focus' {
        [void][ArcForgeDesktop]::SetForegroundWindow($Window)
        [ArcForgeDesktop]::GetForegroundWindow() -eq $Window
    }
}

function Save-Frame([IntPtr]$Window, [string]$Name) {
    $null = [ArcForgeDesktop]::Capture($Window, $app.Id, (Join-Path $Output "$Name.png"))
}

function Stop-Closing([string]$Name) {
    $cancel = Wait-For 'the visible Cancel button in the document-owned close dialog' {
        $active = [ArcForgeDesktop]::GetForegroundWindow()
        if ([ArcForgeDesktop]::ProcessOf($active) -ne $app.Id -or
            [ArcForgeDesktop]::Owner($active) -ne $first -or [ArcForgeDesktop]::ClassOf($active) -ne '#32770') {
            return
        }
        $controls = (Get-Root $active).FindAll([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.Condition]::TrueCondition)
        $item = $controls | Where-Object { $_.Current.Name -ceq 'Cancel' -and (Test-Shown $_) } |
            Select-Object -First 1
        if ($item) { @{ window = $active; bounds = $item.Current.BoundingRectangle } }
    }
    $report.close_dialog = @(Find-NamesContaining $cancel.window '' | Select-Object -First 24)
    Save-Frame $cancel.window $Name
    $bounds = $cancel.bounds
    [ArcForgeDesktop]::ClickAt($cancel.window, [int]($bounds.Left + $bounds.Width / 2),
        [int]($bounds.Top + $bounds.Height / 2), $true)
    $null = Wait-For 'the dirty North document to remain open' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $first -and (Find-Row $first 'North revised.txt')
    }
}

function Set-Minimized([IntPtr]$Window) {
    [ArcForgeDesktop]::Minimize($Window)
    $null = Wait-For 'the minimized window' { [ArcForgeDesktop]::IsIconic($Window) }
    # ArcForge learns of it with its next messages.
    Start-Sleep -Milliseconds 500
}

try {
    $first = Wait-For 'the North archive window and its row' {
        $window = [ArcForgeDesktop]::Find($app.Id, 'North archive.zip', $false)
        if ($window -ne [IntPtr]::Zero -and (Find-Row $window 'North.txt')) { $window }
    } 30
    Send-ArchivePaths @((Split-Path -Leaf $alias), (Split-Path -Leaf $south))
    $second = Wait-For 'the South archive window and its rows' {
        $window = [ArcForgeDesktop]::Find($app.Id, 'South archive.zip', $false)
        if ($window -ne [IntPtr]::Zero -and (Find-Row $window 'South.txt') -and (Find-Row $window 'Index.txt')) { $window }
    } 30
    $documents = @([ArcForgeDesktop]::Describe($app.Id) | Where-Object { $_ -match '\.zip [—-] ArcForge \|' })
    if ($first -eq $second -or $documents.Count -ne 2 -or $documents -match 'Ålias archive\.zip') {
        throw "The hard link must reuse its archive window. Found: $($documents -join ' / ')"
    }
    $report.steps.Add($report.stage)

    Activate-Window $second
    $bounds=[ArcForgeDesktop]::FrameBounds($second)
    $dpi=[ArcForgeDesktop]::GetDpiForWindow($second)
    $x=$bounds[2]-[int](24*$dpi/96)
    $y=$bounds[1]+[int](36*$dpi/96)
    [ArcForgeDesktop]::MovePointer(3,3)
    Start-Sleep -Milliseconds 400
    Save-Frame $second '00-second-idle'
    [ArcForgeDesktop]::MovePointer($x,$y)
    Start-Sleep -Milliseconds 550
    Save-Frame $second '00-second-hover'
    [ArcForgeDesktop]::BeginHold($second,$x,$y)
    try{
        Start-Sleep -Milliseconds 400
        Save-Frame $second '00-second-press'
        [ArcForgeDesktop]::MovePointer(($x-140),($y+80))
    }finally{ [ArcForgeDesktop]::EndHold() }
    Start-Sleep -Milliseconds 400
    Save-Frame $second '00-second-cancel'

    $report.stage = 'Stage a rename only in the North window'
    Activate-Window $first
    $null = Select-ArchiveRow $app.Id 'North.txt'
    Send-Chord $app.Id 'F2'
    $null = Wait-For 'the first window Rename field' { (Get-ElementValue (Get-Focused $app.Id)) -ceq 'North.txt' }
    Send-Chord $app.Id 'Ctrl+A'
    [ArcForgeDesktop]::TypeText($app.Id, 'North revised.txt')
    $null = Wait-For 'the completed rename draft' { (Get-ElementValue (Get-Focused $app.Id)) -ceq 'North revised.txt' }
    Send-Chord $app.Id 'Enter'
    $null = Wait-For 'the staged North rename' {
        [ArcForgeDesktop]::Title($first).StartsWith('*') -and (Find-Row $first 'North revised.txt')
    }
    if ([ArcForgeDesktop]::Title($second).StartsWith('*') -or -not (Find-Row $second 'Index.txt')) {
        throw 'The first archive rename changed the second document.'
    }
    Save-Frame $first '01-first-document-staged'
    $report.steps.Add($report.stage)

    $report.stage = 'Filter the South archive independently'
    Activate-Window $second
    Send-Chord $app.Id 'Ctrl+F'
    $null = Wait-For 'the focused Search field in South' {
        $focused = Get-Focused $app.Id
        $focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit
    }
    [ArcForgeDesktop]::TypeText($app.Id, 'South')
    $null = Wait-For 'only South.txt in the second archive' {
        (Find-Row $second 'South.txt') -and -not (Find-Row $second 'Index.txt')
    }
    Save-Frame $second '02-second-document-filtered'
    $report.steps.Add($report.stage)

    $report.stage = 'Reopening the hard link raises the existing dirty document'
    Send-ArchivePaths @((Split-Path -Leaf $alias))
    $null = Wait-For 'the existing North window to gain focus' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $first
    }
    if (-not (Find-Row $first 'North revised.txt') -or -not (Find-Row $second 'South.txt') -or (Find-Row $second 'Index.txt')) {
        throw 'Reopening the hard link lost the staged rename or the other archive search.'
    }
    Save-Frame $first '02b-raised-by-second-launch'
    $report.steps.Add($report.stage)

    $report.stage = 'Cancel closing a dirty document'
    Activate-Window $first
    $bounds=[ArcForgeDesktop]::FrameBounds($first)
    $x=$bounds[2]-[int](24*$dpi/96)
    $y=$bounds[1]+[int](36*$dpi/96)
    if ([ArcForgeDesktop]::HitTest($first,$x,$y) -ne 20) {throw 'Missing full-height Close button.'}
    [ArcForgeDesktop]::ClickAt($first,$x,$y,$true)
    Stop-Closing '03a-owned-close-question'
    $report.steps.Add($report.stage)

    $report.stage = 'A minimized dirty document comes back to ask before it closes'
    Set-Minimized $first
    [ArcForgeDesktop]::Close($first)
    Stop-Closing '03b-minimized-close-question'
    if (-not [ArcForgeDesktop]::Title($first).StartsWith('*')) {
        throw 'Closing the minimized window lost the staged rename.'
    }
    $report.steps.Add($report.stage)

    $report.stage = 'Reopening the archive of a minimized second window restores it'
    Set-Minimized $second
    Send-ArchivePaths @((Split-Path -Leaf $south))
    $null = Wait-For 'the restored South window to gain focus' {
        -not [ArcForgeDesktop]::IsIconic($second) -and [ArcForgeDesktop]::GetForegroundWindow() -eq $second
    }
    $report.steps.Add($report.stage)

    $report.stage = 'Close a minimized clean window beside a minimized dirty one'
    $west = Join-Path $Output 'West archive.zip'
    New-FixtureZip $west ([ordered]@{'West.txt' = "West entry.`n"})
    Send-ArchivePaths @((Split-Path -Leaf $west))
    $third = Wait-For 'the West archive window and its row' {
        $window = [ArcForgeDesktop]::Find($app.Id, 'West archive.zip', $false)
        if ($window -ne [IntPtr]::Zero -and (Find-Row $window 'West.txt')) { $window }
    } 30
    Set-Minimized $first
    Set-Minimized $third
    [ArcForgeDesktop]::Close($third)
    $null = Wait-For 'the West window to close' {
        [ArcForgeDesktop]::Find($app.Id, 'West archive.zip', $false) -eq [IntPtr]::Zero
    }
    if ($app.HasExited -or -not [ArcForgeDesktop]::Title($first).StartsWith('*')) {
        throw 'Closing the West window lost the staged rename of another one.'
    }
    Send-ArchivePaths @((Split-Path -Leaf $alias))
    $null = Wait-For 'the restored North window with its staged rename' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $first -and (Find-Row $first 'North revised.txt')
    }
    $report.steps.Add($report.stage)

    $report.stage = 'Undo and close the first archive without clearing the second'
    Send-Chord $app.Id 'Ctrl+Z'
    $null = Wait-For 'the first archive to undo its staged rename' {
        -not [ArcForgeDesktop]::Title($first).StartsWith('*') -and (Find-Row $first 'North.txt')
    }
    [ArcForgeDesktop]::Close($first)
    $null = Wait-For 'only the second archive to remain visible' {
        [ArcForgeDesktop]::Find($app.Id, 'North archive.zip', $false) -eq [IntPtr]::Zero -and
            [ArcForgeDesktop]::Find($app.Id, 'South archive.zip', $false) -eq $second
    }
    Activate-Window $second
    if (-not (Find-Row $second 'South.txt') -or (Find-Row $second 'Index.txt')) {
        throw 'Closing the first window cleared the second archive search.'
    }
    Send-Chord $app.Id 'Ctrl+F'
    $null = Wait-For 'the preserved search value in the second archive' {
        (Get-ElementValue (Get-Focused $app.Id)) -ceq 'South'
    }
    Send-Chord $app.Id 'Ctrl+A'
    Send-Chord $app.Id 'Backspace'
    $null = Wait-For 'both rows in the still-active second archive' {
        (Find-Row $second 'South.txt') -and (Find-Row $second 'Index.txt')
    }
    Save-Frame $second '03-second-document-after-closing-first'
    $report.steps.Add($report.stage)

    # Resolve the actual caption geometry through UI Automation before the
    # native menu starts its modal loop. Observe the popup, not hover paint.
    $report.stage = 'Track the File and Edit headings in the Windows title bar'
    Activate-Window $second
    function Get-HeadingPoint([string]$Name) {
        $element = Wait-For "the $Name heading" {
            Find-Typed $second $Name ([System.Windows.Automation.ControlType]::Button)
        }
        $bounds = $element.Current.BoundingRectangle
        return @([int]($bounds.Left + $bounds.Width / 2), [int]($bounds.Top + $bounds.Height / 2))
    }
    function Wait-Menu([string]$Item) {
        $null = Wait-For "the menu containing $Item" {
            [ArcForgeDesktop]::PopupLabels($app.Id) -contains $Item
        } 5
    }
    function Wait-Dismissed {
        $null = Wait-For 'no open menu' { [ArcForgeDesktop]::PopupLabels($app.Id).Length -eq 0 } 5
    }
    Send-Chord $app.Id 'F10'
    $file = Get-HeadingPoint 'File'
    $edit = Get-HeadingPoint 'Edit'
    $report.headings = @{ file = $file; edit = $edit }
    [ArcForgeDesktop]::ClickAt($second, $file[0], $file[1])
    Wait-Menu 'New window'
    foreach ($pause in @(400, 0)) {
        [ArcForgeDesktop]::MovePointer($edit[0], $edit[1])
        Wait-Menu 'Undo'
        if ($pause) { Save-Frame $second '04-edit-hover' }
        Start-Sleep -Milliseconds $pause
        [ArcForgeDesktop]::MovePointer($file[0], $file[1])
        Wait-Menu 'New window'
    }
    $report.steps.Add($report.stage)

    $report.stage = 'Change a menu by key, then click another heading once and again'
    Send-Chord $app.Id 'Right'
    Wait-Menu 'Undo'
    Save-Frame $second '05-edit-by-key'
    # The pointer is still on File. A click must work without a preceding hover.
    [ArcForgeDesktop]::ClickAt($second, $file[0], $file[1])
    Wait-Menu 'New window'
    [ArcForgeDesktop]::ClickAt($second, $file[0], $file[1])
    Wait-Dismissed
    $report.steps.Add($report.stage)

    $report.stage = 'Open File with Alt+F'
    [ArcForgeDesktop]::MovePointer($file[0], $file[1] + 240)
    Send-Chord $app.Id 'Alt+F'
    Wait-Menu 'New window'
    $report.steps.Add($report.stage)
    $report.stage = 'Move from File to Edit and back with arrows'
    Send-Chord $app.Id 'Right'
    Wait-Menu 'Undo'
    Send-Chord $app.Id 'Left'
    Wait-Menu 'New window'
    Send-Chord $app.Id 'Escape'
    Wait-Dismissed
    $report.steps.Add($report.stage)
    foreach ($key in @('F10', 'Alt', 'F10')) {
        $report.stage = "Use $key then Down to reopen File"
        Send-Chord $app.Id $key
        $null = Wait-For "$key to focus File" { (Get-Focused $app.Id).Current.Name -eq 'File' } 5
        Send-Chord $app.Id 'Down'
        Wait-Menu 'New window'
        Send-Chord $app.Id 'Escape'
        Wait-Dismissed
        $report.steps.Add($report.stage)
    }

    # Exercising a command after crossing the end of the bar catches a
    # local popup index being interpreted as a different File command.
    $report.stage = 'Wrap through Help to Archive and choose Extract all'
    Send-Chord $app.Id 'Alt+F'
    Wait-Menu 'New window'
    Send-Chord $app.Id 'Left'
    Wait-Menu 'Find a command'
    Send-Chord $app.Id 'Left'
    Wait-Menu 'Extract all'
    Move-MenuTo $app.Id 'Extract all'
    Send-Chord $app.Id 'Enter'
    $folder = (New-Item -ItemType Directory -Path (Join-Path $Output 'Extract here')).FullName
    $null = Wait-For 'the South extraction pane' { Find-Named $second 'Browse…' }
    $null = Move-FocusTo $app.Id @('Browse') -Maximum 80
    Send-Chord $app.Id 'Space'
    $picker = Wait-For 'the extraction folder picker' {
        $handle = [ArcForgeDesktop]::Find($app.Id, 'Choose a folder for extraction', $true)
        if ($handle -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    $null = Enter-DialogPath $app.Id $folder
    Send-Chord $app.Id 'Enter'
    Start-Sleep -Milliseconds 1200
    if ([ArcForgeDesktop]::GetForegroundWindow() -eq $picker) {
        $null = Move-FocusTo $app.Id @('Select Folder')
        Send-Chord $app.Id 'Enter'
    }
    $form = Wait-For 'the short extraction pane in South' {
        if ([ArcForgeDesktop]::GetForegroundWindow() -eq $second -and
            (Find-Named $second 'More options') -and (Find-Named $second 'Extract')) { $second }
    }
    Save-Frame $form '06-extract'
    $report.steps.Add($report.stage)
    $report.stage = 'Expand and collapse the extraction form and cancel without writing'
    foreach ($button in @('More options', 'Fewer options')) {
        $null = Move-FocusTo $app.Id @($button) -Maximum 80
        Send-Chord $app.Id 'Space'
        if ($button -eq 'More options') {
            $null = Wait-For 'the full form' { (Find-Named $form 'Fewer options') -and (Find-Named $form 'Continue…') }
            Save-Frame $form '07-extract-options'
        } else {
            $null = Wait-For 'the short form again' { (Find-Named $form 'More options') -and (Find-Named $form 'Extract') }
        }
    }
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'return to the South archive' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $second -and
            (Find-Row $second 'South.txt') -and -not (Find-Named $second 'Browse…')
    }
    if (Get-ChildItem -LiteralPath $folder -Force) { throw 'Cancel wrote to the extraction destination.' }
    $report.steps.Add($report.stage)

    $report.stage = 'Close the last archive and exit cleanly'
    [ArcForgeDesktop]::Close($second)
    if (-not $app.WaitForExit(15000) -or $app.ExitCode -ne 0) { throw 'ArcForge did not exit cleanly.' }
    if ((Get-FileHash -LiteralPath $north).Hash -cne $originalNorth -or
        (Get-FileHash -LiteralPath $alias).Hash -cne $originalNorth -or
        (Get-FileHash -LiteralPath $south).Hash -cne $originalSouth) {
        throw 'Opening, editing, and closing the windows changed an archive on disk.'
    }
    $report.steps.Add($report.stage)
    $report.status = 'passed'
} catch {
    $report.error = $_.Exception.Message
    $report.popups = [ArcForgeDesktop]::Popups($app.Id)
    $report.failed_at = $_.InvocationInfo.ScriptLineNumber
    $report.windows = [ArcForgeDesktop]::Describe($app.Id)
    $foreground = [ArcForgeDesktop]::GetForegroundWindow()
    if ($foreground -ne [IntPtr]::Zero -and [ArcForgeDesktop]::ProcessOf($foreground) -eq $app.Id) {
        try {
            $report.foreground = @(Find-NamesContaining $foreground '' | Select-Object -First 36)
            Save-Frame $foreground 'failure'
        } catch { $report.capture_error = $_.Exception.Message }
    }
    throw
} finally {
    $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
    if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
    $app.Dispose()
}
