# Exercise the command catalog independently of toolbar membership.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The routing check requires a disposable interactive hosted desktop.'
}
. "$PSScriptRoot/windows_desktop_input.ps1"
$Application = [IO.Path]::GetFullPath($Application)
$Output = (New-Item -ItemType Directory -Path $Output).FullName
$work = (New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
$fixture = Join-Path $work 'Command catalog.zip'
New-FixtureZip $fixture ([ordered]@{ 'Guide.txt' = "Open from the keyboard.`n"; 'Notes.txt' = "A second file.`n" })
$report = [ordered]@{
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    original = (Get-FileHash -LiteralPath $fixture).Hash
    frames = [ordered]@{}
    text = [ordered]@{ percent = 175 }
    status = 'failed'
}
function Save-Scene([string]$Step) {
    Start-Sleep -Milliseconds 400
    $report.frames["$mode-$Step"] = [ArcForgeDesktop]::Capture($window, $app.Id, (Join-Path $Output "$mode-$Step.png"))
}
function Measure-TextLayout {
    $row = Wait-For 'archive row bounds' {
        $element = Find-Row $window 'Guide.txt'
        if ($element -and (Test-Shown $element)) { $element.Current.BoundingRectangle }
    }
    $button = Wait-For 'visible Extract all' {
        $item = Find-Typed $window 'Extract all' ([System.Windows.Automation.ControlType]::Button)
        if ($item -and (Test-Shown $item)) { $item.Current.BoundingRectangle }
    }
    Send-Chord $app.Id 'Ctrl+F'
    $field = Wait-For 'focused Search archive' {
        $edit = Get-Focused $app.Id
        if ($edit -and $edit.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit -and
            (Test-Shown $edit)) { $edit.Current.BoundingRectangle }
    }
    $report.text[$mode] = [ordered]@{
        dpi = [ArcForgeDesktop]::GetDpiForWindow($window)
        row_height = $row.Height
        field_height = $field.Height
        field_top = $field.Top
        command_bottom = $button.Bottom
    }
    Save-Scene 'text'
    if ($mode -eq 'large') {
        if ($button.Bottom -gt $field.Top -or $field.Bottom -gt $row.Top) {
            throw 'Enlarged Search overlaps the strip or the first archive row.'
        }
        [ArcForgeDesktop]::TypeText($app.Id, 'Guide')
        $null = Wait-For 'an enlarged, usable Search field' {
            (Get-ElementValue (Get-Focused $app.Id)) -ceq 'Guide' -and (Find-Row $window 'Guide.txt') -and
                -not (Find-Row $window 'Notes.txt') -and (Find-Named $window 'Extract results')
        }
        Save-Scene 'filtered'
    } else {
        if ($report.text.large.dpi -ne $report.text.results.dpi -or
            $report.text.large.row_height -le $row.Height -or $report.text.large.field_height -le $field.Height) {
            throw 'Larger text did not enlarge the field and the row at unchanged DPI.'
        }
        Send-Chord $app.Id 'Escape'
    }
}
# This script only runs on a disposable hosted desktop. Set the current
# user's text preference for one process launch, then restore its exact value
# before continuing with the ordinary search/extraction replay.
function Start-WithLargeText([Diagnostics.ProcessStartInfo]$StartInfo) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Microsoft\Accessibility')
    $name = 'TextScaleFactor'
    $previous = $key.GetValue($name)
    try {
        if ($null -ne $previous -and $key.GetValueKind($name) -ne [Microsoft.Win32.RegistryValueKind]::DWord) {
            throw 'Unexpected Windows text preference type.'
        }
        try {
            $key.SetValue($name, 175, [Microsoft.Win32.RegistryValueKind]::DWord)
            $child = [Diagnostics.Process]::Start($StartInfo)
            try {
                $null = Wait-For 'initial launch with 175 percent text' {
                    [ArcForgeDesktop]::Find($child.Id, 'Command catalog.zip', $false) -ne [IntPtr]::Zero
                } 30
            } catch {
                if (-not $child.HasExited) { $child.Kill() }
                $child.Dispose()
                throw
            }
            return $child
        } finally {
            if ($null -eq $previous) { $key.DeleteValue($name, $false) }
            else { $key.SetValue($name, $previous, [Microsoft.Win32.RegistryValueKind]::DWord) }
            if ($key.GetValue($name) -ne $previous) { throw 'Windows text preference was not restored.' }
            $report.text.restored = $true
        }
    } finally { $key.Dispose() }
}
# Follow the active page reported by UI Automation. A tab title is present
# even on an inactive page, so finding it in the tree alone is insufficient.
function Test-SettingsPages {
    Send-Chord $app.Id 'Ctrl+Comma'
    $null = Wait-For 'Settings search in the archive window' {
        $focus = Get-Focused $app.Id
        (Find-Named $window 'Back to archive') -and $focus -and $focus.Current.Name -eq 'Find a setting'
    }
    [ArcForgeDesktop]::TypeText($app.Id, 'quarantine')
    $null = Wait-For 'the download mark via its search synonym' {
        (Find-NamesContaining $window 'Leave out the download mark') -and
            -not (Find-NamesContaining $window 'Use relative dates')
    }
    Save-Scene 'settings-search'
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'first Escape clears only the query' {
        (Find-Named $window 'Back to archive') -and (Find-NamesContaining $window 'Use relative dates')
    }
    Send-Chord $app.Id 'Ctrl+F'
    $null = Wait-For 'return to settings search' { $focus = Get-Focused $app.Id; $focus -and $focus.Current.Name -eq 'Find a setting' }
    $report.settings_pages = [ordered]@{}
    foreach ($page in 'General', 'Toolbar', 'Columns', 'Extracting', 'Creating and saving', 'Opening files',
            'Formats', 'Places', 'Filters', 'Presets', 'Passwords', 'Advanced') {
        if ($page -eq 'Passwords' -and -not (Find-Named $window $page)) { continue }
        Send-Chord $app.Id 'Down'
        $tab = Wait-For "active Settings tab $page" {
            $focus = Get-Focused $app.Id
            if ($focus -and $focus.Current.Name -eq $page) { $focus }
        }
        $report.settings_pages[$page] = Describe-Element $tab
        Save-Scene ('settings-' + $page.ToLowerInvariant().Replace(' ', '-'))
    }
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'second Escape restores the original list' {
        (Find-Row $window 'Notes.txt') -and (Find-Row $window 'Guide.txt') -and
            -not (Find-Named $window 'Back to archive')
    }
    if ((Get-FileHash -LiteralPath $fixture).Hash -cne $report.original) { throw 'Settings changed the archive.' }
}
function Test-FilteredExtraction {
    Send-Chord $app.Id 'Ctrl+F'
    $null = Wait-For 'archive search edit' {
        $focus = Get-Focused $app.Id
        $focus -and $focus.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit
    }
    [ArcForgeDesktop]::TypeText($app.Id, 'missing')
    $null = Wait-For 'zero hits and a disabled Extract results button' {
        $button = Find-Typed $window 'Extract results' ([System.Windows.Automation.ControlType]::Button)
        $button -and -not $button.Current.IsEnabled -and -not (Find-Row $window 'Guide.txt') -and
            -not (Find-Row $window 'Notes.txt')
    }
    Save-Scene 'empty'
    Send-Chord $app.Id 'Ctrl+A'
    [ArcForgeDesktop]::TypeText($app.Id, 'Guide')
    $null = Wait-For 'one hit with no implicit selection' {
        $button = Find-Typed $window 'Extract results' ([System.Windows.Automation.ControlType]::Button)
        $button -and $button.Current.IsEnabled -and (Find-Row $window 'Guide.txt') -and
            -not (Test-Selected $window 'Guide.txt') -and -not (Find-Row $window 'Notes.txt')
    }
    Save-Scene 'one'
    $null = Move-FocusTo $app.Id @('Extract results') -Maximum 60
    Send-Chord $app.Id 'Enter'
    $expected = Join-Path $work 'Guide.txt'
    $null = Wait-For 'one direct path and the expanded form from settings' {
        (Find-NamesContaining $window $expected) -and (Find-Named $window 'Fewer options')
    }
    Save-Scene 'review'
    if (@(Get-ChildItem -LiteralPath $work -Force).Count -ne 1) { throw 'Preview changed the directory.' }
    $null = Move-FocusTo $app.Id @('Fewer options') -Maximum 60
    Send-Chord $app.Id 'Enter'
    $null = Wait-For 'same path in short form' {
        (Find-NamesContaining $window $expected) -and (Find-Named $window 'More options')
    }
    $null = Move-FocusTo $app.Id @('Extract') -Maximum 60
    Save-Scene 'short'
    Send-Chord $app.Id 'Enter'
    $null = Wait-For 'completion after the explicit command' {
        $front = [ArcForgeDesktop]::GetForegroundWindow()
        [ArcForgeDesktop]::ProcessOf($front) -eq $app.Id -and (Find-Named $front 'Done')
    } 30
    Save-Scene 'complete'
    if (@(Get-ChildItem -LiteralPath $work -Force).Count -ne 2 -or
        [IO.File]::ReadAllText($expected) -cne "Open from the keyboard.`n" -or
        (Get-FileHash -LiteralPath $fixture).Hash -cne $report.original) {
        throw 'Search extraction did not write only the reviewed file.'
    }
    $report.extracted = @{ name = 'Guide.txt'; sha256 = (Get-FileHash -LiteralPath $expected).Hash }
}
try {
    foreach ($mode in 'hidden', 'custom', 'large', 'results') {
        $profileDir = (New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
        $items = foreach ($name in 'inspector', 'search', 'delete', 'open', 'view', 'files', 'save', 'add', 'undo', 'test', 'extract') {
            @{ id = $name; visible = $name -in @('inspector', 'search', 'delete', 'open', 'view') }
        }
        $settings = @{
            appearance = 'light'
            window = @{ width = 1000; height = 640 }
        }
        if ($mode -in 'large', 'results') {
            $settings.extraction_options = $true
        } else {
            $settings.desktop_toolbar_visible = $mode -eq 'custom'
            $settings.desktop_toolbar = @{ labels = 'text'; items = $items }
        }
        $settings | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $profileDir 'settings.json')
        $start = [Diagnostics.ProcessStartInfo]::new($Application)
        $start.UseShellExecute = $false
        $start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
        $start.ArgumentList.Add($fixture)
        $app = if ($mode -eq 'large') { Start-WithLargeText $start }
            else { [Diagnostics.Process]::Start($start) }
        $window = [IntPtr]::Zero
        try {
            $window = Wait-For 'archive list in the foreground' {
                $w = [ArcForgeDesktop]::Find($app.Id, 'Command catalog.zip', $false)
                if ($w -ne [IntPtr]::Zero -and (Find-Row $w 'Guide.txt')) {
                    if ($w -eq [ArcForgeDesktop]::GetForegroundWindow()) { $w }
                    else { [void][ArcForgeDesktop]::SetForegroundWindow($w) }
                }
            } 30
            [ArcForgeDesktop]::MoveIntoView($window)
            [ArcForgeDesktop]::MovePointer(4, 4)
            if ($mode -eq 'results') { Test-SettingsPages }
            if ($mode -in 'large', 'results') {
                Measure-TextLayout
                if ($mode -eq 'large') { continue }
                Test-FilteredExtraction
                continue
            }
            Save-Scene 'open'
            $more = Find-Named $window 'More commands'
            if ([bool]$more -ne ($mode -eq 'custom') -or (Find-Named $window 'Extract all')) {
                throw "Unexpected toolbar configuration in $mode."
            }
            Send-Chord $app.Id 'Ctrl+Shift+P'
            $catalog = Wait-For 'Find a Command' {
                $front = [ArcForgeDesktop]::GetForegroundWindow()
                if ($front -ne $window -and [ArcForgeDesktop]::ProcessOf($front) -eq $app.Id -and
                    [ArcForgeDesktop]::Title($front) -eq 'Find a Command') { $front }
            }
            [ArcForgeDesktop]::TypeText($app.Id, 'unzip')
            $null = Wait-For 'Extract all enabled without a selected file' {
                $run = Find-Named $catalog 'Run'
                $run -and $run.Current.IsEnabled -and [ArcForgeNativeFocus]::SelectedRow($catalog) -match '^Extract all'
            }
            Save-Scene 'synonym'
            Send-Chord $app.Id 'Enter'
            $null = Wait-For 'inline review of both files' {
                [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and
                    (Find-Named $window 'Browse…') -and (Find-NamesContaining $window '2 files')
            }
            Save-Scene 'review'
            Send-Chord $app.Id 'Escape'
            $null = Wait-For 'return to list' { (Find-Row $window 'Notes.txt') -and -not (Find-Named $window 'Browse…') }
            if (@(Get-ChildItem -LiteralPath $work -Force).Count -ne 1 -or
                (Get-FileHash -LiteralPath $fixture).Hash -cne $report.original) { throw 'Cancel modified the archive directory.' }
        } catch {
            if ($window -ne [IntPtr]::Zero -and -not $app.HasExited) { Save-Scene 'failure' }
            throw
        } finally {
            if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
            $app.Dispose()
        }
    }
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.Message
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'routes.json')
}
