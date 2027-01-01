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
        field_bottom = $field.Bottom
        command_top = $button.Top
        command_bottom = $button.Bottom
        row_top = $row.Top
    }
    Save-Scene 'text'
    # Search lives in the caption, above the command strip. Check both
    # boundaries at ordinary and enlarged text sizes, in desktop pixels.
    if ($field.Bottom -gt $button.Top -or $button.Bottom -gt $row.Top) {
        throw 'Search, the command strip and the first archive row must be vertically separated.'
    }
    if ($mode -eq 'large') {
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
function Test-ViewAndHelpRoutes {
    function Open-Heading([string]$Chord, [string]$Item) {
        Send-Chord $app.Id $Chord
        $null = Wait-For "$Item in the native menu" { [ArcForgeDesktop]::PopupContains($app.Id, $Item) }
    }
    function Close-Heading {
        for ($count = 0; $count -lt 3 -and [ArcForgeDesktop]::Popups($app.Id).Count; $count++) {
            Send-Chord $app.Id 'Escape'
            Start-Sleep -Milliseconds 200
        }
        $null = Wait-For 'no popups' { [ArcForgeDesktop]::Popups($app.Id).Count -eq 0 }
    }
    Open-Heading 'Alt+H' 'Copy diagnostics'
    Move-MenuTo $app.Id 'Copy diagnostics'
    Save-Scene 'help'
    Send-Chord $app.Id 'Enter'
    # Only examine ArcForge's own diagnostics on this disposable runner.
    # Record the checks, never the clipboard text.
    $null = Wait-For 'local ArcForge diagnostics on the clipboard' {
        $summary = Get-Clipboard -Raw
        if ($summary -match 'ArcForge' -and $summary -match 'Renderer: eframe' -and $summary -match 'Providers:') {
            if ($summary -match '(?i)Field notes\.zip|Notes\.txt|[A-Z]:[\\/]' -or $summary.Contains($profileDir)) {
                throw 'Private document or profile information in diagnostics.'
            }
            $true
        }
    }
    $report.diagnostics = 'ArcForge, renderer and providers present. No fixture name, drive path or settings directory.'
    Save-Scene 'diagnostics'
    Open-Heading 'Alt+H' 'Desktop setup'
    Move-MenuTo $app.Id 'Desktop setup'
    Send-Chord $app.Id 'Enter'
    $null = Wait-For 'an owned Desktop Setup report' {
        $front = [ArcForgeDesktop]::GetForegroundWindow()
        [ArcForgeDesktop]::Owner($front) -eq $window -and [ArcForgeDesktop]::ProcessOf($front) -eq $app.Id -and
            ((Find-NamesContaining $front 'Desktop Setup') -or (Find-NamesContaining $front 'Copy Report'))
    } 30
    Save-Scene 'setup'
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'return to the same window' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window }
    Open-Heading 'Alt+V' 'Visible columns'
    Save-Scene 'menu'
    foreach ($item in 'Sort by','Visible columns') {
        Move-MenuTo $app.Id $item
        Send-Chord $app.Id 'Right'
        $null = Wait-For 'secondary column or sort keys' { [ArcForgeDesktop]::PopupContains($app.Id,'Method') }
        Save-Scene ($item.Replace(' ','-').ToLowerInvariant())
        Close-Heading
        if ($item -eq 'Sort by') { Open-Heading 'Alt+V' 'Visible columns' }
    }
    $null = Select-ArchiveRow $app.Id 'Illustrations'
    if (-not (Find-Row $window 'Alpine lake.png')) {
        Send-Chord $app.Id 'Right'
        $null = Wait-For 'expanded image folder' { Find-Row $window 'Alpine lake.png' }
    }
    $null = Select-ArchiveRow $app.Id 'Alpine lake.png'
    $null = Wait-For 'loaded and verified image' { Find-NamesContaining $window 'Data verified' } 30
    Send-Chord $app.Id 'Shift+Down'
    $null = Wait-For 'two image rows' { (Test-Selected $window 'Blue hour.png') -and (Find-Named $window 'Extract 2 files') }
    Send-Chord $app.Id 'Shift+F10'
    $null = Wait-For 'selection menu' { [ArcForgeDesktop]::Popups($app.Id).Count -gt 0 }
    Save-Scene 'context'
    Close-Heading
    Send-Chord $app.Id 'Up'
    $report.views = [ordered]@{}
    foreach ($pair in @(@('Ctrl+1','list'), @('Ctrl+5','flat'), @('Ctrl+3','columns'), @('Ctrl+4','icons'), @('Ctrl+2','outline'))) {
        Send-Chord $app.Id $pair[0]
        $label = if ($pair[1] -eq 'flat') { 'Flat List' } else { [cultureinfo]::InvariantCulture.TextInfo.ToTitleCase($pair[1]) }
        $null = Wait-For 'the original archive after changing views' {
            [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and
                [ArcForgeDesktop]::Title($window) -ceq 'Field notes.zip - ArcForge' -and
                (Find-Named $window $label) -and
                ((Find-NamesContaining $window 'Alpine lake.png') -or (Find-NamesContaining $window 'Illustrations'))
        }
        $report.views[$pair[1]] = @{
            shortcut = $pair[0]
            labels = @(Find-NamesContaining $window '' | Where-Object { $_ -in @('List','Full paths','Flat List','Icons','Columns','Outline','Extract 1 file','Extract all') })
            selected = Test-Selected $window 'Alpine lake.png'
        }
        Save-Scene $pair[1]
        if ($pair[1] -eq 'columns') {
            # The root hides the former selection. Open the folder in the
            # adjacent lane and verify a new selection before switching to Icons.
            foreach ($name in 'Illustrations', 'Alpine lake.png') {
                $row = Wait-For "visible column item $name" {
                    $item = Find-Row $window $name
                    if ($item -and (Test-Shown $item)) { $item.Current.BoundingRectangle }
                }
                [ArcForgeDesktop]::ClickAt($window, ($row.Left + $row.Width / 2), ($row.Top + $row.Height / 2))
            }
            $null = Wait-For 'verified image in the second lane' {
                (Find-NamesContaining $window 'Data verified') -and (Find-Named $window 'Extract 1 file')
            } 30
            Save-Scene 'inside'
            Send-Chord $app.Id 'Space'
            $preview = Wait-For 'detached image preview' {
                $h = [ArcForgeDesktop]::GetForegroundWindow()
                if ($h -ne $window -and [ArcForgeDesktop]::ProcessOf($h) -eq $app.Id -and
                    [ArcForgeDesktop]::Title($h) -ceq 'Alpine lake.png — Preview') { $h }
            }
            Start-Sleep -Milliseconds 900
            $report.frames['views-detached'] = [ArcForgeDesktop]::Capture($preview, $app.Id, (Join-Path $Output 'views-detached.png'))
            $full = Wait-For 'preview full screen control' {
                $button = Find-Named $preview 'Full Screen'
                if ($button -and (Test-Shown $button)) { $button.Current.BoundingRectangle }
            }
            [ArcForgeDesktop]::ClickAt($preview, ($full.Left + $full.Width / 2), ($full.Top + $full.Height / 2))
            $null = Wait-For 'entered full screen' { Find-Named $preview 'Exit Full Screen' }
            foreach ($move in @(@('Right', 'Blue hour.png'), @('Left', 'Alpine lake.png'))) {
                Send-Chord $app.Id $move[0]
                $null = Wait-For "full screen preview of $($move[1])" {
                    [ArcForgeDesktop]::Title($preview) -ceq "$($move[1]) — Preview" -and
                        (Find-Named $preview 'Exit Full Screen') -and (Find-Named $preview 'Fit')
                } 30
                if ($move[0] -eq 'Right') {
                    Start-Sleep -Milliseconds 900
                    $report.frames['views-fullscreen'] = [ArcForgeDesktop]::Capture($preview, $app.Id, (Join-Path $Output 'views-fullscreen.png'))
                }
            }
            Send-Chord $app.Id 'Escape'
            $null = Wait-For 'first Escape left the preview open' {
                [ArcForgeDesktop]::GetForegroundWindow() -eq $preview -and (Find-Named $preview 'Full Screen')
            }
            Send-Chord $app.Id 'Escape'
            $null = Wait-For 'back in the same folder' {
                [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Find-Named $window 'Extract 1 file')
            }
        }
        if ($pair[1] -eq 'icons') {
            $null = Wait-For 'icon view of the same folder and selection' {
                (Find-NamesContaining $window 'First light.png') -and (Find-Named $window 'Extract 1 file')
            }
            Start-Sleep -Seconds 5
            Save-Scene 'thumbnails'
            $tile = (Find-Row $window 'Alpine lake.png').Current.BoundingRectangle
            [ArcForgeDesktop]::ClickAt($window, ($tile.Left + $tile.Width / 2), ($tile.Top + $tile.Height / 2))
            Send-Chord $app.Id 'Shift+Right'
            $null = Wait-For 'two adjacent selected image tiles' {
                (Test-Selected $window 'Alpine lake.png') -and (Test-Selected $window 'Blue hour.png') -and
                    (Find-Named $window 'Extract 2 files')
            }
            Save-Scene 'range'
        }
    }
    if ((Get-FileHash -LiteralPath $views).Hash -cne $report.views_input) { throw 'View commands changed the ZIP.' }
}
try {
    foreach ($mode in 'hidden', 'custom', 'large', 'results', 'views') {
        $profileDir = (New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
        $items = foreach ($name in 'inspector', 'search', 'delete', 'open', 'view', 'files', 'save', 'add', 'undo', 'test', 'extract') {
            @{ id = $name; visible = $name -in @('inspector', 'search', 'delete', 'open', 'view') }
        }
        $settings = @{
            appearance = 'light'
            window = @{ width = 1000; height = 640 }
        }
        if ($mode -eq 'views') {
            $inputDir = Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString())
            python "$PSScriptRoot/windows_workspace_fixtures.py" $inputDir
            if ($LASTEXITCODE) { throw 'Could not create Field notes.zip.' }
            $views = Join-Path $inputDir 'Field notes.zip'
            $report.views_input = (Get-FileHash -LiteralPath $views).Hash
        } elseif ($mode -in 'large', 'results') {
            $settings.extraction_options = $true
        } else {
            $settings.desktop_toolbar_visible = $mode -eq 'custom'
            $settings.desktop_toolbar = @{ labels = 'text'; items = $items }
        }
        $settings | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $profileDir 'settings.json')
        $start = [Diagnostics.ProcessStartInfo]::new($Application)
        $start.UseShellExecute = $false
        $start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
        $inputArchive = if ($mode -eq 'views') { $views } else { $fixture }
        $start.ArgumentList.Add($inputArchive)
        $app = if ($mode -eq 'large') { Start-WithLargeText $start }
            else { [Diagnostics.Process]::Start($start) }
        $window = [IntPtr]::Zero
        try {
            $window = Wait-For 'archive list in the foreground' {
                $w = [ArcForgeDesktop]::Find($app.Id, [IO.Path]::GetFileName($inputArchive), $false)
                $row = if ($mode -eq 'views') { 'Illustrations' } else { 'Guide.txt' }
                if ($w -ne [IntPtr]::Zero -and (Find-Row $w $row)) {
                    if ($w -eq [ArcForgeDesktop]::GetForegroundWindow()) { $w }
                    else { [void][ArcForgeDesktop]::SetForegroundWindow($w) }
                }
            } 30
            [ArcForgeDesktop]::MoveIntoView($window)
            [ArcForgeDesktop]::MovePointer(4, 4)
            if ($mode -eq 'views') { Test-ViewAndHelpRoutes; continue }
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
