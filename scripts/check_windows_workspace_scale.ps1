# Verify the same ArcForge window before and after a live Windows scale change.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive) {
    throw 'The live scale replay requires a disposable interactive GitHub-hosted Windows desktop.'
}
. "$PSScriptRoot/windows_desktop_input.ps1"
$Application = [IO.Path]::GetFullPath($Application)
$Output = [IO.Path]::GetFullPath($Output)
$null = New-Item -ItemType Directory -Path $Output
$portable = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$archiveName = 'Live display scale.zip'
$archive = Join-Path $Output $archiveName
New-FixtureZip $archive ([ordered]@{ 'Guide.txt' = "Open while the Windows display scale changes.`n" })
$originalHash = (Get-FileHash -LiteralPath $archive).Hash
$screen = [ArcForgeDesktop]::Screen()
$settings = [ordered]@{
    appearance = 'light'
    window = @{ width = $screen[0] - 72; height = $screen[1] - 100 }
}
$settings | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $portable 'settings.json')
$report = [ordered]@{
    status = 'failed'
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    fixture = $archiveName
    frames = [ordered]@{}
}
$app = $null
$restoreScale = $false

# Only used on the disposable hosted desktop guarded above. Keep the user's
# configured contrast scheme and always restore the original state.
. "$PSScriptRoot/windows_workspace_display.ps1"

function Set-DisplayScale([int]$Percent, [string]$Step) {
    $scaleReport = Join-Path $Output "$Step-scale.json"
    & powershell.exe -NoProfile -File "$PSScriptRoot/probe_windows_motion_scale.ps1" -Report $scaleReport -Percent $Percent | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "Windows Display Settings did not complete the $Percent% change." }
    Get-Process -Name SystemSettings -ErrorAction SilentlyContinue | ForEach-Object {
        [void]$_.CloseMainWindow()
    }
    Get-Content -LiteralPath $scaleReport -Raw | ConvertFrom-Json
}

function Test-CaptionButtons([string]$Step, [int]$Dpi) {
    $startBounds = [ArcForgeDesktop]::FrameBounds($workspace)
    if ([WorkspaceDisplay]::IsZoomed($workspace)) { throw 'Expected a restored window.' }
    foreach ($action in 'maximize', 'restore') {
        # Sample the centre of each visible glyph from the visible frame.
        # A maximized window's outer resize border extends beyond the monitor.
        $bounds = [ArcForgeDesktop]::FrameBounds($workspace)
        $y = $bounds[1] + [int](15 * $Dpi / 96)
        $hits = @(foreach ($offset in 118, 72, 24) {
            [ArcForgeDesktop]::HitTest($workspace, ($bounds[2] - [int]($offset * $Dpi / 96)), $y)
        })
        $report.frames[$Step][$action] = @{ hits = $hits; bounds = $bounds }
        if (($hits -join ',') -ne '8,9,20') { throw "Caption hit tests before $action returned $hits." }
        $x = $bounds[2] - [int](72 * $Dpi / 96)
        [ArcForgeDesktop]::ClickAt($workspace, $x, $y)
        [ArcForgeDesktop]::MovePointer(3, 3)
        $null = Wait-For "the caption button to $action" {
            [WorkspaceDisplay]::IsZoomed($workspace) -eq ($action -eq 'maximize') -and
                [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace -and (Find-Row $workspace 'Guide.txt')
        }
        $null = [ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output "$Step-$action.png"))
    }
    $null = Wait-For 'the frame to return to its original position and size' {
        ([ArcForgeDesktop]::FrameBounds($workspace) -join ',') -eq ($startBounds -join ',')
    }
}

function Observe-Workspace([string]$Step, [int]$Dpi) {
    $null = Wait-For "the same ArcForge window at $Dpi DPI" {
        if ([ArcForgeDesktop]::Find($app.Id, $archiveName, $false) -ne $workspace) { return }
        if ([ArcForgeDesktop]::GetDpiForWindow($workspace) -ne $Dpi) { return }
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $workspace) {
            $null = [ArcForgeDesktop]::SetForegroundWindow($workspace)
            return
        }
        Find-Row $workspace 'Guide.txt'
    } 25
    $desktop = [ArcForgeDesktop]::Screen()
    $frame = Wait-For 'an ArcForge window inside its display' {
        $bounds = [ArcForgeDesktop]::FrameBounds($workspace)
        if ($bounds[0] -ge 0 -and $bounds[1] -ge 0 -and $bounds[2] -le $desktop[0] -and
            $bounds[3] -le $desktop[1]) { ,$bounds }
    }
    $controls = foreach ($name in @('Open', 'Extract all', 'View')) {
        Wait-For "the enabled and visible $name toolbar button" {
            $element = Find-Typed $workspace $name ([System.Windows.Automation.ControlType]::Button)
            if ($element -and (Test-Shown $element) -and $element.Current.IsEnabled) {
                Describe-Element $element
            }
        }
    }
    $report.frames[$Step] = [ordered]@{
        window = $workspace.ToInt64()
        dpi = $Dpi
        bounds = $frame
        display = $desktop
        client_pixels = [ArcForgeDesktop]::ClientSize($workspace)
        controls = @($controls)
        menus = [ordered]@{}
    }
    $report.frames[$Step].workspace_pixels = [ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output "$Step.png"))
    if (($report.frames[$Step].workspace_pixels -join ',') -ne ([ArcForgeDesktop]::FrameSize($workspace) -join ',')) {
        throw 'A popup or owned window expanded the workspace capture.'
    }
    foreach ($menu in @(@('Alt+F', 'Open archive'), @('Alt+E', 'Select all'), @('Alt+V', 'Sort by'))) {
        Send-Chord $app.Id $menu[0]
        $report.frames[$Step].menus[$menu[0]] = Wait-For "the menu containing $($menu[1])" {
            if ([ArcForgeDesktop]::PopupContains($app.Id, $menu[1])) { [ArcForgeDesktop]::Popups($app.Id) }
        } 5
        if ($menu[0] -eq 'Alt+F') {
            $report.frames[$Step].file_menu_pixels = [ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output "$Step-file-menu.png"))
        }
        Send-Chord $app.Id 'Escape'
        $null = Wait-For 'the native popup to close' { [ArcForgeDesktop]::Popups($app.Id).Count -eq 0 }
    }
}

try {
    . "$PSScriptRoot/capture_field_notes.ps1"
    if ($env:VERIFY_200_SCALE -ne '1') { Save-FieldNotesWorkspace $Application $Output }
    if ($env:VERIFY_200_SCALE -eq '1' -and $env:TARGET -like 'aarch64-*') {
        # Confirm both the interactive desktop and the initial DPI before launch.
        $restoreScale = $true
        $pre = Set-DisplayScale 125 '00-precheck'
        if ($pre.after_dpi -ne 120) { throw 'Precheck did not reach 125%.' }
        $back = Set-DisplayScale 100 '00-initial'
        if ($back.after_dpi -ne 96) { throw 'Precheck did not return to 100%.' }
        $restoreScale = $false
        Start-Sleep -Seconds 2
    }
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $portable
    $start.ArgumentList.Add($archive)
    $app = [Diagnostics.Process]::Start($start)
    $workspace = Wait-For 'the archive on the original 100% desktop' {
        $window = [ArcForgeDesktop]::Find($app.Id, $archiveName, $false)
        if ($window -ne [IntPtr]::Zero) {
            if ([ArcForgeDesktop]::GetDpiForWindow($window) -ne 96) {
                throw 'The live scale replay starts on a 100% desktop.'
            }
            $window
        }
    }
    [ArcForgeDesktop]::MoveIntoView($workspace)
    Observe-Workspace '01-original-100' 96
    Test-CaptionButtons '01-original-100' 96

    $restoreScale = $true
    $scale = Set-DisplayScale 150 '02-150'
    if ($scale.status -eq 'unsupported-by-runner') {
        $scale = Set-DisplayScale 125 '02-125'
    }
    if ($scale.status -ne 'observed-target-dpi' -or $scale.before_dpi -ne 96 -or $scale.after_dpi -le 96) {
        throw 'Windows did not apply a higher display scale to the running desktop.'
    }
    $report.target_percent = $scale.target_percent
    $scaledDisplay = [ArcForgeDesktop]::Screen()
    $originalClient = $report.frames['01-original-100'].client_pixels
    if ($originalClient[0] * $scale.after_dpi / 96 -le $scaledDisplay[0] -and
        $originalClient[1] * $scale.after_dpi / 96 -le $scaledDisplay[1]) {
        throw 'The original window would still fit at the higher scale. This desktop did not exercise refitting an oversized window.'
    }
    Observe-Workspace "02-scaled-$($scale.target_percent)" $scale.after_dpi
    Test-CaptionButtons "02-scaled-$($scale.target_percent)" $scale.after_dpi

    $restored = Set-DisplayScale 100 '03-restored'
    if ($restored.after_dpi -ne 96) { throw 'Windows did not restore 100% scaling.' }
    $restoreScale = $false
    Observe-Workspace '03-restored-100' 96
    if ($scale.target_percent -ne 125 -and ($scale.scale_options -match '^125%')) {
        $restoreScale = $true
        $intermediate = Set-DisplayScale 125 '04-125'
        if ($intermediate.after_dpi -ne 120) { throw 'The 125% change was not applied.' }
        Observe-Workspace '04-scaled-125' 120
        $restored = Set-DisplayScale 100 '05-restored'
        if ($restored.after_dpi -ne 96) { throw 'Windows did not restore 100% after 125%.' }
        $restoreScale = $false
        Observe-Workspace '05-restored-100' 96
    }
    if ($env:VERIFY_200_SCALE -eq '1') {
        $restoreScale = $true
        $double = Set-DisplayScale 200 '06-200'
        $report.scale200 = $double.status
        if ($double.status -eq 'observed-target-dpi') {
            if ($double.after_dpi -ne 192) { throw 'Expected 192 DPI at 200%.' }
            Observe-Workspace '06-scaled-200' 192
            Test-CaptionButtons '06-scaled-200' 192
        } elseif ($double.status -ne 'unsupported-by-runner') {
            throw 'Windows could not apply the 200% scale option.'
        }
        $restored = Set-DisplayScale 100 '06-return'
        if ($restored.after_dpi -ne 96) { throw 'Windows did not restore 100% after 200%.' }
        $restoreScale = $false
        Observe-Workspace '06-returned-100' 96
    }
    [WorkspaceDisplay]::Narrow($workspace)
    $null = Wait-For 'compact window' { ([ArcForgeDesktop]::ClientSize($workspace))[0] -lt 820 }
    Start-Sleep -Milliseconds 600
    Observe-Workspace '06-narrow' 96
    $previous = [WorkspaceDisplay]::Enabled()
    try {
        [WorkspaceDisplay]::Enable($true)
        $null = Wait-For 'Windows contrast theme' { [WorkspaceDisplay]::Enabled() }
        Start-Sleep -Milliseconds 900
        Observe-Workspace '07-contrast' 96
    } finally {
        [WorkspaceDisplay]::Enable($previous)
        $null = Wait-For 'original contrast mode' { [WorkspaceDisplay]::Enabled() -eq $previous }
    }
    Start-Sleep -Milliseconds 700
    $null = Select-ArchiveRow $app.Id 'Guide.txt'
    Send-Chord $app.Id 'F2'
    $null = Wait-For 'original member name' { (Get-ElementValue (Get-Focused $app.Id)) -ceq 'Guide.txt' }
    Send-Chord $app.Id 'Ctrl+A'
    [ArcForgeDesktop]::TypeText($app.Id, 'Trip.txt')
    $null = Wait-For 'new name in the editor' { (Get-ElementValue (Get-Focused $app.Id)) -ceq 'Trip.txt' }
    Send-Chord $app.Id 'Enter'
    $null = Wait-For 'pending change and renamed selection' {
        (Test-Selected $workspace 'Trip.txt') -and (Find-NamesContaining $workspace '1 pending change')
    }
    $report.edit = [ordered]@{}
    $report.edit.pending = [ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '08-pending.png'))
    foreach ($pair in @(@('Ctrl+Z', 'Guide.txt'), @('Ctrl+Y', 'Trip.txt'), @('Ctrl+Z', 'Guide.txt'))) {
        Send-Chord $app.Id $pair[0]
        $null = Wait-For "selection follows $($pair[0])" { Test-Selected $workspace $pair[1] }
    }
    $report.edit.undone = [ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '09-undone.png'))
    if ((Get-FileHash -LiteralPath $archive).Hash -cne $originalHash) {
        throw 'The source ZIP changed during the scale replay.'
    }
    # Make a different edit after Undo. Save a copy, then verify its directory
    # and bytes with Python, independently of the product's ZIP reader.
    Send-Chord $app.Id 'F2'
    $null = Wait-For 'editing the restored name' { (Get-ElementValue (Get-Focused $app.Id)) -ceq 'Guide.txt' }
    Send-Chord $app.Id 'Ctrl+A'
    [ArcForgeDesktop]::TypeText($app.Id, 'Notes.txt')
    $null = Wait-For 'replacement name' { (Get-ElementValue (Get-Focused $app.Id)) -ceq 'Notes.txt' }
    Send-Chord $app.Id 'Enter'
    $null = Wait-For 'new pending rename' { Test-Selected $workspace 'Notes.txt' }
    $copy = Join-Path $Output 'Saved notes.zip'
    Send-Chord $app.Id 'Ctrl+Shift+S'
    $dialog = Wait-For 'the system Save ZIP As dialog' {
        $front = [ArcForgeDesktop]::GetForegroundWindow()
        if ([ArcForgeDesktop]::Owner($front) -eq $workspace -and
            [ArcForgeDesktop]::Title($front) -eq 'Save ZIP As' -and (Find-Named $front 'Save')) { $front }
    }
    # The disposable ARM desktop can bring a Windows Terminal wsl.exe
    # startup window forward while Explorer initializes the file picker.
    # Only return to this exact app-owned picker. Never type in Terminal.
    if ($env:RUNNER_ARCH -eq 'ARM64') {
        Start-Sleep -Seconds 5
        $front = [ArcForgeDesktop]::GetForegroundWindow()
        if ($front -ne $dialog -and [ArcForgeDesktop]::ClassOf($front) -eq 'CASCADIA_HOSTING_WINDOW_CLASS' -and
            [ArcForgeDesktop]::ProcessOf($dialog) -eq $app.Id -and [ArcForgeDesktop]::Owner($dialog) -eq $workspace) {
            $report.edit.terminal_interruption = $true
            [void][ArcForgeDesktop]::SetForegroundWindow($dialog)
        }
    }
    $null = Wait-For 'the original picker in the foreground before pasting' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $dialog -and [ArcForgeDesktop]::Owner($dialog) -eq $workspace -and
        [ArcForgeDesktop]::ProcessOf($dialog) -eq $app.Id -and [ArcForgeDesktop]::Title($dialog) -eq 'Save ZIP As'
    }
    $report.edit.path_input='Ctrl+V'
    $null = Enter-DialogPath $app.Id $copy -PastePath
    $report.edit.picker = [ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '10-save-as.png'))
    Send-Chord $app.Id 'Enter'
    $null = Wait-For 'the saved copy open without the pending marker' {
        (Test-Path -LiteralPath $copy -PathType Leaf) -and
        [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace -and
        [ArcForgeDesktop]::Title($workspace) -eq 'Saved notes.zip - ArcForge' -and
        (Find-Row $workspace 'Notes.txt') -and -not (Find-NamesContaining $workspace '1 pending change')
    } 30
    $saved = Read-ZipEntries $copy
    if ($saved.bad -or $saved.entries.Count -ne 1 -or $saved.entries[0][0] -cne 'Notes.txt' -or
        [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($saved.entries[0][1])) -cne "Open while the Windows display scale changes.`n" -or
        (Get-FileHash -LiteralPath $archive).Hash -cne $originalHash) { throw 'Save As verification failed.' }
    $report.edit.saved_sha256 = (Get-FileHash -LiteralPath $copy).Hash
    $report.edit.original_sha256 = $originalHash
    $report.edit.saved = [ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '11-saved.png'))
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.Message
    if ($app -and -not $app.HasExited) {
        $report.windows = [ArcForgeDesktop]::Describe($app.Id)
        $report.active = [ArcForgeDesktop]::ForegroundIsProcess($app.Id)
        if ($workspace -and $report.active) {
            [void][ArcForgeDesktop]::Capture($workspace,$app.Id,(Join-Path $Output 'interrupted.png'))
        }
    }
    throw
} finally {
    try {
        if ($restoreScale) { $null = Set-DisplayScale 100 'cleanup' }
    } finally {
        if ($app) {
            if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
            $app.Dispose()
        }
        $report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
    }
}
