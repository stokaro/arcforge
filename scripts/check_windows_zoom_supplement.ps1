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
function Choose-Record([string]$Name) {
    $el = Wait-For $Name { Find-Row $window $Name }
    $bounds = $el.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($window, ($bounds.Left + $bounds.Width / 2), ($bounds.Top + $bounds.Height / 2))
    $null = Wait-For 'selected record' { Test-Selected $window $Name }
}

function Inspect-Zoom {
    $record = 'Alpine lake.png'
    Press 'Ctrl+F'
    $null = Wait-For 'archive search' { (Get-Focused $app.Id).Current.Name -eq 'Search archive' }
    [ArcForgeDesktop]::TypeText($app.Id,'.png')
    Choose-Record $record
    $null = Wait-For 'verified data' { Find-NamesContaining $window 'Data verified' }
    Shot 'zoom-selected'
    $report.widths = @()
    foreach ($n in 1..10) {
        [ArcForgeDesktop]::Chord($app.Id,0xbb,[uint16[]]@(0x11))
        Start-Sleep -Milliseconds 400
        $list = Find-ArchiveContents $window
        if ($list) { $report.widths += $list.Current.BoundingRectangle.Width }
    }
    Start-Sleep -Milliseconds 600
    $report.position_before = (Find-Row $window $record).Current.BoundingRectangle.Top
    Shot 'zoom-narrow'
    $report.stage = 'open Inspector on a small window'
    Press 'Alt+V'
    $null = Wait-For 'View menu' { [ArcForgeDesktop]::PopupContains($app.Id,'Inspector tab') }
    Move-MenuTo $app.Id 'Inspector tab'
    Press 'Right'
    $null = Wait-For 'Inspector tabs' { [ArcForgeDesktop]::PopupContains($app.Id,'Hex') }
    Move-MenuTo $app.Id 'Info'
    Press 'Enter'
    Start-Sleep -Milliseconds 850
    Shot 'zoom-info'
    $report.back = [bool](Find-Named $window 'Back')
    if (-not $report.back) { throw 'No separate Inspector with Back at 2x zoom.' }
    if (Find-ArchiveContents $window) { throw 'List remains exposed.' }
    Click-Control $window 'Hex'
    Start-Sleep -Milliseconds 700
    Shot 'zoom-hex'
    Click-Control $window 'Preview'
    $null = Wait-For 'verified data' { Find-NamesContaining $window 'Data verified' }
    Shot 'zoom-preview'
    Click-Control $window 'Back'
    $null = Wait-For 'same selection and filter' {
        $search = Find-Typed $window 'Search archive' ([System.Windows.Automation.ControlType]::Edit)
        (Test-Selected $window $record) -and $search -and (Get-ElementValue $search) -eq '.png' -and
            (Find-Row $window 'Illustrations') -and (Find-Row $window 'Pine valley.png') -and
            (Find-Row $window 'Blue hour.png') -and (Find-Row $window 'First light.png')
    }
    $report.position_after = (Find-Row $window $record).Current.BoundingRectangle.Top
    $report.focus_after = Describe-Element (Get-Focused $app.Id)
    if ($report.position_before -ne $report.position_after) { throw 'The position changed.' }
    Shot 'zoom-back'
    if (-not $report.focus_after.keyboard_focus -or $report.focus_after.name -ne $record) { throw 'The row lost focus.' }
    $report.stage = 'expand and Escape'
    Click-Control $window 'Expand'
    $null = Wait-For 'expanded view from button' { -not (Find-ArchiveContents $window) -and (Find-Named $window 'Back') }
    Shot 'zoom-expand'
    Press 'Escape'
    $null = Wait-For 'same selection after Escape' { Test-Selected $window $record }
    Shot 'zoom-escape'
    Click-Control $window 'Expand'
    $null = Wait-For 'expanded view before Ctrl+0' { -not (Find-ArchiveContents $window) -and (Find-Named $window 'Back') }
    Press 'Ctrl+0'
    Start-Sleep -Milliseconds 800
    $null = Wait-For 'original split' {
        (Test-Selected $window $record) -and (Find-Named $window 'Hex') -and (Find-Named $window 'Preview')
    }
    Shot 'zoom-restored'
}
$screen = [ArcForgeDesktop]::Screen()
$failed = @()
foreach ($mode in 'inspect') {
    $profileDir = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
    @{ appearance = 'light'; window = @{ width = 900; height = [Math]::Min(980, $screen[1]-80) } } |
        ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $profileDir 'settings.json')
    $work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString('N')))).FullName

    $fixture = Join-Path $work 'fixture'
    python "$PSScriptRoot/windows_workspace_fixtures.py" $fixture
    if ($LASTEXITCODE) { throw 'Fixture creation failed.' }
    $archive = Join-Path $fixture 'Field notes.zip'
    $report = [ordered]@{
        product = Get-ProductIdentity $Application
        desktop = Get-DesktopIdentity
        original = (Get-FileHash -LiteralPath $archive).Hash
        frames = [ordered]@{}
        status = 'failed'
        stage = 'launch'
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
            $w = [ArcForgeDesktop]::Find($app.Id, 'Field notes.zip', $false)
            if ($w -ne [IntPtr]::Zero -and (Find-Row $w 'Illustrations')) {
                if ($w -eq [ArcForgeDesktop]::GetForegroundWindow()) { $w }
                else { [void][ArcForgeDesktop]::SetForegroundWindow($w) }
            }
        } 90
        [ArcForgeDesktop]::MoveIntoView($window)
        [ArcForgeDesktop]::MovePointer(4,4)
        Start-Sleep -Milliseconds 500
        Shot "$mode-start"
        Inspect-Zoom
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
