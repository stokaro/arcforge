# Check what Narrator reads for an archive row in the Outline, the
# Inspector checksum pop-up button, the row in the List view, the row and
# the Inspector after returning to the Outline, and a Settings control (#41).
# Narrator runs on the disposable hosted desktop. Keyboard input moves focus;
# Narrator's Speech recap (Narrator+Alt+X) is read back through UI
# Automation as the record of what Narrator spoke.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

. "$PSScriptRoot/windows_desktop_input.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive) {
    throw 'The Narrator check requires a disposable interactive GitHub-hosted Windows desktop.'
}
$Application = [IO.Path]::GetFullPath($Application)
$null = New-Item -ItemType Directory -Path $Output
$work = (New-Item -ItemType Directory -Path (Join-Path $Output 'files')).FullName
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$env:ARCFORGE_PORTABLE_HOME = $settings
[IO.File]::WriteAllText((Join-Path $settings 'settings.json'),
    '{"appearance":"light","window":{"width":960,"height":620}}')

$rowName = 'Workspace speech proof.txt'
$fixture = Join-Path $work 'Narrator reading.zip'
$popupCheck = $env:ARCFORGE_NARRATOR_POPUPS -eq '1'
$secondName = if ($popupCheck) { 'Zipped-X.txt' } else { 'Zipped notes.txt' }
New-FixtureZip $fixture ([ordered]@{ $rowName = "Public ArcForge accessibility fixture.`n"; $secondName = "Second row, sorted after the first.`n" })
if ($popupCheck) {
    # Give the second entry a CP437/CP850 ambiguity, with exactly the same raw
    # name in both headers and the original ASCII entry's UTF-8 flag clear.
    $encoding = [Text.Encoding]::Latin1
    $contents = $encoding.GetString([IO.File]::ReadAllBytes($fixture))
    if ([regex]::Matches($contents, [regex]::Escape($secondName)).Count -ne 2) {
        throw 'The legacy filename placeholder must occur in both ZIP headers.'
    }
    $legacy = "Zipped-$([char]0x9B).txt"
    [IO.File]::WriteAllBytes($fixture, $encoding.GetBytes($contents.Replace($secondName, $legacy)))
}
$originalHash = (Get-FileHash -LiteralPath $fixture).Hash
$title = 'Narrator reading.zip - ArcForge'

$report = [ordered]@{
    status = 'failed'
    stage = 'start Narrator'
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    expected = [ordered]@{ title = 'Narrator reading'; row = $rowName }
}
$app = $null
$narrator = $null

$script:target = [IntPtr]::Zero
$script:dismissed = [Collections.Generic.List[string]]::new()

# Narrator opens its welcome or "Narrator updates" window on its own
# schedule. Close it and give the foreground back to ArcForge before each
# key press; the Speech recap window is opened only by the last press.
function Clear-NarratorWindows {
    foreach ($process in @(Get-Process -Name Narrator -ErrorAction SilentlyContinue)) {
        foreach ($window in [ArcForgeDesktop]::CloseWindowsOf($process.Id)) { $script:dismissed.Add($window) }
    }
    $foreground = [ArcForgeDesktop]::GetForegroundWindow()
    $caption = [ArcForgeDesktop]::Title($foreground)
    # The initial cleanup runs before the archive process exists. A contrast
    # change may already have put a window in the foreground on that desktop.
    if ($app -and $foreground -ne [IntPtr]::Zero -and [ArcForgeDesktop]::ProcessOf($foreground) -ne $app.Id -and
        $caption -match 'Narrator' -and $caption -notmatch 'Speech recap') {
        $script:dismissed.Add("$([ArcForgeDesktop]::ClassOf($foreground)) | $caption")
        [ArcForgeDesktop]::Close($foreground)
        Start-Sleep -Milliseconds 400
    }
    if ($script:target -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -ne $script:target) {
        $null = Wait-For 'ArcForge back in the foreground' {
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $script:target) {
                [void][ArcForgeDesktop]::SetForegroundWindow($script:target)
            }
            [ArcForgeDesktop]::GetForegroundWindow() -eq $script:target
        } 8
        Start-Sleep -Milliseconds 600
    }
}

function Press([string]$Chord) {
    Clear-NarratorWindows
    Send-Chord $app.Id $Chord
}

. "$PSScriptRoot/read_windows_narrator_recap.ps1"

$restoreContrast = $null
try {
    if ($env:ARCFORGE_NARRATOR_CONTRAST -eq '1') {
        . "$PSScriptRoot/windows_workspace_display.ps1"
        $restoreContrast = [WorkspaceDisplay]::Enabled()
        [WorkspaceDisplay]::Enable($true)
        $report.contrast = Wait-For 'Windows contrast theme' { [WorkspaceDisplay]::Enabled() }
    }
    if (Get-Process -Name Narrator -ErrorAction SilentlyContinue) { throw 'Narrator was already running on the disposable desktop.' }
    $narratorPath = Join-Path $env:WINDIR 'System32/Narrator.exe'
    $report.narrator_version = (Get-Item -LiteralPath $narratorPath).VersionInfo.FileVersion
    $narrator = Start-Process -FilePath $narratorPath -PassThru
    Start-Sleep -Milliseconds 4500
    if ($narrator.HasExited) { throw 'Narrator did not stay running.' }
    $report.narrator_windows = @(Get-Process -Name Narrator -ErrorAction SilentlyContinue |
        ForEach-Object { [ArcForgeDesktop]::Describe($_.Id) })
    Clear-NarratorWindows

    if ($env:ARCFORGE_NARRATOR_FIELD_NOTES -eq '1') {
        . "$PSScriptRoot/capture_field_notes.ps1"
        # Let the unsolicited Narrator updates dialog finish before typing.
        1..12 | ForEach-Object { Start-Sleep -Seconds 1; Clear-NarratorWindows }
        $report.stage = 'keyboard search, extraction, retry, rename and reopening'
        $report.speech = [ordered]@{}
        $selectionCheck = $env:ARCFORGE_NARRATOR_SELECTION -eq '1'
        if ($selectionCheck) {
            $report.stage = 'filter and collapse a selection with Narrator'
            $report.expected = [ordered]@{
                'search-selected' = 'Alpine lake.png, 2 of 5 level 2, selected'
                'search-cleared-selection' = '0 visible rows · 12 archive entries · Search active'
                'collapsed-delete' = 'Illustrations, 2 of 9 level 1, collapsed, non-selected'
                'expanded-after-delete' = 'Illustrations, 2 of 13 level 1, expanded, non-selected'
            }
        }
        $observe = {
            param([string]$SceneName, [int]$AppId)
            if ($selectionCheck) {
                if (-not $report.expected.Contains($SceneName)) { return }
            } elseif ($SceneName -notin @('dark-three', 'dark-options', 'dark-complete', 'conflicts-partial',
                'conflicts-late', 'conflicts-complete', 'keys-sorted', 'keys-redo', 'keys-reopened')) { return }
            $owner = [ArcForgeDesktop]::GetForegroundWindow()
            if ([ArcForgeDesktop]::ProcessOf($owner) -ne $AppId) { throw "Lost the active document at $SceneName." }
            $report.stage = "speech at $SceneName"
            # Repeating focus too soon interrupts the live region after
            # "Extraction complete" and before the count and byte total.
            if ($SceneName -in @('dark-complete', 'conflicts-complete')) {
                Start-Sleep -Milliseconds 6500
                # Ask Narrator to read the owned report as well as the
                # focused button. Its text carries the same output facts.
                Send-Chord $AppId 'Insert+B'
                Start-Sleep -Seconds 18
            } else {
                Start-Sleep -Milliseconds 1800
            }
            Send-Chord $AppId 'Insert+Tab'
            Start-Sleep -Milliseconds 2200
            # A recap window can exist but fail to serve any text through
            # UI Automation. Reopen just that window once in this case.
            # Never repeat an archive action or replace nonempty speech.
            for ($read = 1; $read -le 2; $read++) {
                Send-Chord $AppId 'Insert+Alt+X'
                if ($read -eq 1) {
                    $recap = Read-Recap
                } else {
                    $json = & "$PSHOME/pwsh.exe" -NoLogo -NoProfile -NonInteractive -File `
                        "$PSScriptRoot/read_windows_narrator_recap.ps1" -FreshClient
                    if ($LASTEXITCODE) { throw 'The fresh Speech recap reader failed.' }
                    $recap = $json | ConvertFrom-Json -AsHashtable
                }
                # Diagnostic desktop only. If UIA exposes an empty XAML host,
                # read the focused Speech recap editor via its own Copy command.
                if ($read -eq 2 -and $recap.recap_window -and -not $recap.text.Count -and
                    $env:GITHUB_ACTIONS -eq 'true' -and $env:RUNNER_ENVIRONMENT -eq 'github-hosted') {
                    $window = [ArcForgeDesktop]::GetForegroundWindow()
                    $reader = [ArcForgeDesktop]::ProcessOf($window)
                    if ($reader -eq $narrator.Id -and [ArcForgeDesktop]::Title($window) -eq 'Speech recap') {
                        $token = [Guid]::NewGuid().ToString()
                        Set-Clipboard -Value $token
                        Send-Chord $reader 'Ctrl+A'
                        Start-Sleep -Milliseconds 250
                        if ([ArcForgeDesktop]::GetForegroundWindow() -eq $window) {
                            Send-Chord $reader 'Ctrl+C'
                            Start-Sleep -Milliseconds 700
                            $copy = Get-Clipboard -Raw
                            if ($copy -and $copy -ne $token) {
                                $recap.text = @($copy.Replace("`r`n", "`r"))
                                $recap.source = 'Speech recap editor Copy'
                            }
                        }
                    }
                }
                $recap.attempts = $read
                $report.speech[$SceneName] = $recap
                # Return to the same window, including an owned review,
                # without setting focus on an individual control.
                $script:target = $owner
                Clear-NarratorWindows
                $script:target = [IntPtr]::Zero
                if ($recap.recap_window -and $recap.text.Count) { return }
            }
            throw "Narrator exposed no Speech recap text at $SceneName."
        }
        Save-FieldNotesWorkspace $Application $Output -ObserveSpeech $observe
        if ($selectionCheck) {
            # Speech recap is cumulative. A previous selection must never
            # satisfy the next check, even when both refer to the same folder.
            $report.stage = 'count new speech for each selection change'
            $report.intervals = [ordered]@{}
            $report.counts = [ordered]@{}
            $previous = ''
            foreach ($state in $report.expected.Keys) {
                $lines = ($report.speech[$state].text | Sort-Object Length -Descending | Select-Object -First 1).Trim()
                if (-not $lines.StartsWith($previous, [StringComparison]::Ordinal)) {
                    throw "Narrator history changed at $state."
                }
                $spoken = $lines.Substring($previous.Length).Trim()
                $report.intervals[$state] = $spoken
                $report.counts[$state] = [regex]::Matches($spoken, [regex]::Escape($report.expected[$state])).Count
                if (-not $report.counts[$state]) { throw "Missing speech at $state." }
                $previous = $lines
            }
            if ($report.counts['search-cleared-selection'] -ne 1) {
                throw 'Narrator repeated the zero-row count during a single search.'
            }
            $report.status = 'passed'
            return
        }
        $report.stage = 'check spoken names, scope, conflict, result and edited archive'
        $report.heard = [ordered]@{}
        $expected = [ordered]@{
            'dark-three' = 'First light\.png, 4 of 5 level 2, selected'
            'dark-options' = 'Extract 3 files, button'
            'dark-complete' = 'Extracted 3 files · 7\.6 MiB · Source archive unchanged'
            'conflicts-partial' = '2 items already exist'
            'conflicts-late' = 'First light\.png, 1 of 1, selected'
            'conflicts-complete' = 'Extracted 3 files · 7\.6 MiB · Source archive unchanged'
            'keys-sorted' = 'Braies\.png, Renamed from Alpine lake\.png, 4 of 5 level 2, selected'
            'keys-redo' = 'Braies\.png, Renamed from Alpine lake\.png, 4 of 5 level 2, selected'
            'keys-reopened' = 'Saved Braies\.zip'
        }
        # The recap is cumulative. In particular, speech about the first
        # extraction or rename cannot count for the second one.
        $previous = ''
        foreach ($name in $expected.Keys) {
            $lines = $report.speech[$name].text | Sort-Object Length -Descending | Select-Object -First 1
            $lines = $lines.Trim()
            if (-not $lines.StartsWith($previous, [StringComparison]::Ordinal)) {
                throw "Speech recap history changed at $name."
            }
            $report.heard[$name] = $lines.Substring($previous.Length) -match $expected[$name]
            $previous = $lines
        }
        $missing = @($expected.Keys | Where-Object { -not $report.heard[$_] })
        if ($missing.Count) { throw "Missing speech at $($missing -join ', ')." }
        $report.status = 'passed'
        return
    }

    if ($env:ARCFORGE_NARRATOR_NEW_ARCHIVE -eq '1') {
        # Start from an Explorer selection. Use the actual focused edit and
        # Narrator's recap, rather than accepting a control name from UIA.
        $report.stage = 'open the short form with selected files'
        $sample = Join-Path $work 'Field notes.txt'
        Set-Content -LiteralPath $sample -Value 'Public archive fixture'
        $app = Start-Process -FilePath $Application -ArgumentList ('--compress -- "' + $sample + '"') -PassThru `
            -RedirectStandardError (Join-Path $Output 'application-stderr.log')
        $form = Wait-For 'the New archive window with More options' {
            Clear-NarratorWindows
            $window = [ArcForgeDesktop]::Find($app.Id, 'New archive', $true)
            if ($window -ne [IntPtr]::Zero -and (Find-Named $window 'More options')) { $window }
        } 30
        $script:target = $form
        $clock = [Diagnostics.Stopwatch]::StartNew()
        while ($clock.Elapsed.TotalSeconds -lt 30 -and $script:dismissed.Count -eq 0) {
            Clear-NarratorWindows
            Start-Sleep -Milliseconds 500
        }
        $report.stage = 'read the prefilled name and More options'
        $name = Wait-For 'focus on the prefilled ZIP name' {
            Clear-NarratorWindows
            # On the isolated desktop UIA may see this Win32 Edit as a
            # Pane. Require the focused, visible Edit of the form's own
            # process and read the actual text before asking Narrator.
            $edit = [ArcForgeNativeFocus]::FocusedEdit($form)
            if ($edit -ne [IntPtr]::Zero) {
                $value = [ArcForgeNativeFocus]::EditText($edit)
                if ($value -eq 'Field notes.txt.zip') { $value }
            }
        }
        $report.name_focus = Get-NativeFocus $form
        $report.expected = @{ archive_name = $name; button = 'More options' }
        Press 'Insert+Tab'
        Start-Sleep -Seconds 3
        $report.short_size = [ArcForgeDesktop]::Capture($form, $app.Id, (Join-Path $Output 'short.png'))
        $report.options = Move-FocusTo $app.Id @('More options') -BeforeKey { Clear-NarratorWindows }
        Press 'Insert+Tab'
        Start-Sleep -Seconds 2
        Press 'Space'
        $null = Wait-For 'the full New archive form' { Find-Named $form 'Fewer options' }
        $full = Join-Path $Output 'full.png'
        $report.full_size = [ArcForgeDesktop]::Capture($form, $app.Id, $full)
        $report.stage = 'check the space between the page list and the Files pane'
        # The old name and folder used to show through this uncovered strip.
        # Locate it relative to PAGES in form/session.rs on the hosted desktop.
        $frame = [ArcForgeDesktop]::FrameBounds($form)
        $pages = [ArcForgeDesktop]::ItemBounds($form, 103)
        $left = $pages[2] - $frame[0] + 4
        $top = $pages[1] - $frame[1] + 16
        $end = $pages[3] - $frame[1] - 16
        $image = [System.Drawing.Bitmap]::new($full)
        try {
            $background = $image.GetPixel($left, $top).ToArgb()
            for ($y = $top; $y -lt $end; $y++) {
                for ($x = $left; $x -lt $left + 6; $x++) {
                    if ($image.GetPixel($x, $y).ToArgb() -ne $background) {
                        throw "The previous form still shows beside the Files pane at ($x, $y)."
                    }
                }
            }
        } finally { $image.Dispose() }
        if ($report.short_size[1] -ge $report.full_size[1]) {
            throw 'The short form still occupies the whole six-page window.'
        }
        $report.stage = 'check Narrator speech for the form'
        Press 'Insert+Alt+X'
        $report.recap = Read-Recap
        $said = @($report.recap.text | ForEach-Object { $_ -split '[\r\n]+' })
        $report.heard = @{
            name = [bool]@($said | Where-Object {
                $_.Contains($name, [StringComparison]::OrdinalIgnoreCase) -and $_ -match '\bName, edit\b'
            }).Count
            options = [bool]($said -match '\bMore options, button\b')
        }
        if (-not ($report.recap.recap_window -and $report.heard.name -and $report.heard.options)) {
            throw 'Narrator did not read both the archive name edit and More options button.'
        }
        if (Test-Path -LiteralPath (Join-Path $work $name)) { throw 'Changing forms created a ZIP.' }
        $report.status = 'passed'
        return
    }

    $report.stage = 'open the archive'
    $app = Start-Process -FilePath $Application -ArgumentList ('"' + $fixture + '"') -PassThru `
        -RedirectStandardError (Join-Path $Output 'application-stderr.log')
    $workspace = Wait-For 'the archive workspace in the foreground' {
        $handle = [ArcForgeDesktop]::Find($app.Id, $title, $true)
        if ($handle -ne [IntPtr]::Zero) {
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $handle) { [void][ArcForgeDesktop]::SetForegroundWindow($handle) }
            if ([ArcForgeDesktop]::GetForegroundWindow() -eq $handle -and (Find-Row $handle $rowName)) { $handle }
        }
    } 25
    [ArcForgeDesktop]::MoveIntoView($workspace)
    $script:target = $workspace
    Start-Sleep -Milliseconds 1500

    # Narrator opens "Narrator updates" some seconds after it starts, and in
    # run 48592984829 it spoke nothing for the title, the row or Narrator+Tab
    # before that window came. Wait for the window, or 30 seconds, first.
    $report.stage = 'wait for Narrator'
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 30 -and $script:dismissed.Count -eq 0) {
        Clear-NarratorWindows
        Start-Sleep -Milliseconds 500
    }
    $report.narrator_wait_seconds = [math]::Round($clock.Elapsed.TotalSeconds, 1)
    Start-Sleep -Milliseconds 1500

    $report.stage = 'read the window title'
    Press 'Insert+T'
    Start-Sleep -Milliseconds 2500
    # Narrator consumes Narrator+T. If it did not, T reaches ArcForge.
    $report.after_title_command = [ordered]@{ title = [ArcForgeDesktop]::Title($workspace)
        focused = Describe-Element (Get-Focused $app.Id) }

    $report.stage = 'focus the archive row'
    Press 'Down'
    # A missing row focus is recorded and the check continues, so the
    # Settings control is still read.
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $report.row_selected = $false
    $report.row_focused = $false
    while ($clock.Elapsed.TotalSeconds -lt 6 -and -not $report.row_focused) {
        $focused = Get-Focused $app.Id
        $report.row_selected = Test-Selected $workspace $rowName
        $report.row_focused = [bool]($focused -and (Test-RowName $focused.Current.Name $rowName))
        Start-Sleep -Milliseconds 150
    }
    $report.row_focus = Describe-Element (Get-Focused $app.Id)
    # The row's position among the visible rows is what Narrator should say
    # as "n of m" (#698); UI Automation reports it as PositionInSet and
    # SizeOfSet.
    $rows = @(Get-Rows $workspace)
    $index = 0
    while ($index -lt $rows.Count -and -not (Test-RowName $rows[$index].Current.Name $rowName)) { $index++ }
    $report.expected.row_position = "$($index + 1) of $($rows.Count)"
    $report.row_set = Get-FocusedSet
    $report.rows_set = @($rows | ForEach-Object { Get-RowSet $_ })
    Start-Sleep -Milliseconds 1200
    # Narrator+Tab repeats the focused item in case the focus change was
    # spoken while Narrator was still reading the title.
    Press 'Insert+Tab'
    Start-Sleep -Milliseconds 2500
    [void][ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '01-row-focus.png'))

    # The Inspector checksum pop-up button: its name is its purpose and its
    # value the chosen algorithm (#665). It comes before the view switch,
    # which leaves the Inspector without the selected entry (#701).
    $report.stage = 'focus the checksum algorithm'
    try {
        $report.checksum_trail = Move-FocusTo $app.Id @('Info') -Maximum 120 -BeforeKey { Clear-NarratorWindows }
        Press 'Space'
        Start-Sleep -Milliseconds 800
        $report.checksum_trail += Move-FocusTo $app.Id @('Checksum algorithm', 'Checksum algorithm, CRC32', 'CRC32') -Maximum 40 -BeforeKey { Clear-NarratorWindows }
        $focused = Get-Focused $app.Id
        $report.checksum_focus = Describe-Element $focused
        $pattern = $null
        if ($focused -and $focused.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$pattern)) {
            $report.checksum_focus.expand_state = [string]$pattern.Current.ExpandCollapseState
        }
        Start-Sleep -Milliseconds 1200
        Press 'Insert+Tab'
        Start-Sleep -Milliseconds 2500
        [void][ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '02-checksum-focus.png'))
    } catch {
        $report.checksum_error = $_.Exception.GetBaseException().Message
    }

    if ($popupCheck) {
        . "$PSScriptRoot/check_windows_narrator_popups.ps1"
        return
    }

    # One Tab cycle from the checksum pop-up button: the archive list and the
    # Files tree are one stop each, and the menu headings are none (#703,
    # #707, #710).
    $report.stage = 'Tab around the window'
    try {
        $report.tab_cycle = @(Get-TabCycle $app.Id 80 { Clear-NarratorWindows })
        $report.tab_problems = @(Test-TabCycle $report.tab_cycle 'Narrator reading.zip')
    } catch {
        $report.tab_cycle_error = $_.Exception.GetBaseException().Message
    }

    # The List view (Ctrl+1) reports the same row as a list item. It is
    # recorded, not required, and Ctrl+2 returns to the Outline.
    $report.stage = 'read the row in the List view'
    $list = [ordered]@{}
    try {
        # Tab reaches the list as one stop; UI Automation focus there is the
        # selected row, the list's active descendant (#681, #703).
        $reached = Select-ArchiveRow $app.Id $rowName -Maximum 80 -BeforeKey { Clear-NarratorWindows } -Settle 2500
        $list.trail = $reached.trail
        $report.list_stop = $reached.stop
        $report.list_stop_set = $reached.stop_set
        Press 'Ctrl+1'
        $list.container = Wait-For 'the List view' { if ((Get-ContentsType $workspace) -eq 'List') { 'List' } } 8
        Start-Sleep -Milliseconds 1200
        $list.focus = Describe-Element (Get-Focused $app.Id)
        $list.focus_set = Get-FocusedSet
        $list.rows_set = @(Get-Rows $workspace | ForEach-Object { Get-RowSet $_ })
        if ($list.focus -and (Test-RowName $list.focus.name $rowName)) {
            Press 'Insert+Tab'
            Start-Sleep -Milliseconds 2500
        }
        [void][ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '03-list-row-focus.png'))
    } catch {
        $list.error = $_.Exception.GetBaseException().Message
    } finally {
        $report.list_view = $list
        Press 'Ctrl+2'
        $null = Wait-For 'the Outline again' { (Get-ContentsType $workspace) -eq 'Tree' } 8
        Start-Sleep -Milliseconds 1200
    }

    # After the Ctrl+1 and Ctrl+2 round trip the Inspector keeps the selected
    # file and its tab (#701): Narrator reads the row again, Tab reaches the
    # checksum pop-up button, and the Preview tab shows the file, not "Select an
    # item…".
    $report.stage = 'return to the Outline'
    $trip = [ordered]@{}
    try {
        $trip.row_trail = (Select-ArchiveRow $app.Id $rowName -Maximum 80 -BeforeKey { Clear-NarratorWindows }).trail
        $trip.row_focus = Describe-Element (Get-Focused $app.Id)
        $trip.row_set = Get-FocusedSet
        Start-Sleep -Milliseconds 1200
        Press 'Insert+Tab'
        Start-Sleep -Milliseconds 2500
        $trip.info_checksum = @(Find-NamesContaining $workspace 'Checksum algorithm')
        $trip.checksum_trail = Move-FocusTo $app.Id @('Checksum algorithm') -Maximum 120 -BeforeKey { Clear-NarratorWindows }
        $trip.checksum_focus = Describe-Element (Get-Focused $app.Id)
        $trip.file_trail = Move-FocusTo $app.Id @('Preview') -Chord 'Shift+Tab' -Maximum 20 -BeforeKey { Clear-NarratorWindows }
        Press 'Space'
        Start-Sleep -Milliseconds 800
        $trip.file_tab_placeholder = @(Find-NamesContaining $workspace 'Select an item')
        $trip.file_tab_row_name = @(Find-NamesContaining $workspace $rowName)
        [void][ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '04-round-trip-inspector.png'))
    } catch {
        $trip.error = $_.Exception.GetBaseException().Message
    }
    $report.round_trip = $trip

    $report.stage = 'focus a Settings control'
    Press 'Ctrl+Comma'
    $settingsWindow = $workspace
    $null = Wait-For 'the searchable Settings page in the workspace' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace -and (Find-Named $workspace 'Find a setting')
    }
    Start-Sleep -Milliseconds 1500
    $report.settings_first_focus = Describe-Element (Get-Focused $app.Id)
    Press 'Tab'
    $control = Wait-For 'a focused Settings control with a name' {
        $focused = Describe-Element (Get-Focused $app.Id)
        if ($focused -and $focused.name -and $focused.name -cne $report.settings_first_focus.name -and
            [ArcForgeDesktop]::GetForegroundWindow() -eq $settingsWindow) { $focused }
    }
    $report.settings_focus = $control
    Start-Sleep -Milliseconds 1200
    Press 'Insert+Tab'
    Start-Sleep -Milliseconds 2500
    [void][ArcForgeDesktop]::Capture($settingsWindow, $app.Id, (Join-Path $Output '05-settings-focus.png'))

    $report.stage = 'open Speech recap'
    Press 'Insert+Alt+X'
    $recap = Read-Recap
    $report.recap = $recap
    $joined = ($recap.text -join "`n")
    # The recap document is one text range that separates utterances with
    # carriage returns, so split it before judging a single utterance;
    # otherwise "selected" from the Settings tab would count for the row.
    $utterances = @($recap.text | ForEach-Object { $_ -split '[\r\n]+' } |
        ForEach-Object { $_.Trim(' ', ',') } | Where-Object { $_ })
    $rowLines = @($utterances | Where-Object { $_.Contains($rowName, [StringComparison]::OrdinalIgnoreCase) } |
        Select-Object -Unique)
    $selectedWord = '(?<!\bnot\s|\bnon-)\bselected\b'
    $position = '\b' + [regex]::Escape($report.expected.row_position) + '\b'
    $checksumLines = @($utterances | Where-Object { $_.Contains('Checksum algorithm', [StringComparison]::OrdinalIgnoreCase) } |
        Select-Object -Unique)
    # What Narrator says as Tab leaves the location bar's archive name for
    # the list (#703): the next utterance after that button.
    $listStopLines = @(@(for ($i = 1; $i -lt $utterances.Count; $i++) {
        if ($utterances[$i - 1] -cmatch '^Narrator reading\.zip, button$' -and $utterances[$i] -cne $utterances[$i - 1]) {
            $utterances[$i]
        }
    }) | Select-Object -Unique)
    # The same for the Files tree (#707), after Pin Folder to Sidebar.
    # Recorded, not required.
    $filesStopLines = @(@(for ($i = 1; $i -lt $utterances.Count; $i++) {
        if ($utterances[$i - 1] -ceq 'Pin Folder to Sidebar, button') { $utterances[$i] }
    }) | Select-Object -Unique)
    $report.heard = [ordered]@{
        title = $joined.Contains('Narrator reading', [StringComparison]::OrdinalIgnoreCase)
        row = [bool]$rowLines.Count
        row_lines = $rowLines
        # #688: one utterance names the row and says that it is selected.
        row_selected = [bool]@($rowLines | Where-Object { $_ -match $selectedWord }).Count
        # #698: the Outline row (it has a level) is counted among the rows only.
        row_position = [bool]@($rowLines | Where-Object {
            $_ -match $selectedWord -and $_ -match $position -and $_ -match '\blevel \d+\b' }).Count
        # #701: the last Outline row utterance comes after the round trip.
        round_trip_row = @($utterances | Where-Object {
            $_.Contains($rowName, [StringComparison]::OrdinalIgnoreCase) -and $_ -match '\blevel \d+\b' } |
            Select-Object -Last 1)
        list_row_position = [bool]@($rowLines | Where-Object {
            $_ -match $selectedWord -and $_ -match $position -and $_ -notmatch '\blevel \d+\b' }).Count
        # #703, #681: as Tab enters the list, Narrator reads the selected row
        # with its position.
        list_stop_lines = $listStopLines
        files_stop_lines = $filesStopLines
        list_stop_row = [bool]@($listStopLines | Where-Object {
            $_.Contains($rowName, [StringComparison]::OrdinalIgnoreCase) -and $_ -match $selectedWord -and $_ -match $position }).Count
        # #665: the checksum pop-up button is read with its purpose, its value
        # and its collapsed state, as a native combo box.
        checksum_lines = $checksumLines
        checksum_value = [bool]@($checksumLines | Where-Object { $_ -match '\bCRC32\b' }).Count
        checksum_collapsed = [bool]@($checksumLines | Where-Object { $_ -match '\bCRC32\b' -and $_ -match '\bcollapsed\b' }).Count
        settings_control = $joined.Contains($control.name, [StringComparison]::OrdinalIgnoreCase)
    }
    try {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        [void][ArcForgeDesktop]::Capture($foreground, [int][ArcForgeDesktop]::ProcessOf($foreground), (Join-Path $Output '06-speech-recap.png'))
    } catch { $report.recap_capture = $_.Exception.Message }
    if (-not $recap.recap_window) { throw 'Narrator did not open Speech recap.' }
    if (-not $report.heard.title) { throw 'Speech recap does not contain the calibration title.' }
    if (-not $report.row_selected) { throw 'Down did not select the archive row.' }
    if (-not $report.row_focused) { throw 'Down selected the archive row, but UI Automation focus stayed elsewhere.' }
    if (-not $report.heard.row) { throw 'Speech recap does not contain the archive row name.' }
    if (-not $report.heard.row_selected) { throw 'Speech recap does not say that the archive row is selected.' }
    if (-not $report.heard.row_position) {
        throw "Speech recap does not give the Outline row's position as $($report.expected.row_position)."
    }
    $expectedSet = $report.expected.row_position -split ' of '
    if (-not $report.row_set -or [string]$report.row_set.position_in_set -cne $expectedSet[0] -or
        [string]$report.row_set.size_of_set -cne $expectedSet[1]) {
        throw "UI Automation does not report the row as $($report.expected.row_position) in PositionInSet and SizeOfSet."
    }
    if ($report.Contains('checksum_error')) { throw "The checksum algorithm control was not reached: $($report.checksum_error)" }
    if (-not $report.heard.checksum_value) { throw 'Speech recap does not read the checksum algorithm with its value CRC32.' }
    if (-not $report.heard.checksum_collapsed) { throw 'Speech recap does not read the checksum algorithm as collapsed.' }
    if ($report.Contains('tab_cycle_error')) { throw "The Tab cycle failed: $($report.tab_cycle_error)" }
    if ($report.tab_problems.Count) { throw "The Tab order has problems: $($report.tab_problems -join ' ')" }
    if (-not $report.heard.list_stop_row) {
        throw "As Tab entered the list Narrator did not read the row as $($report.expected.row_position) and selected: '$($listStopLines -join "' / '")'."
    }
    if ($trip.Contains('error')) { throw "The round trip through the List view failed: $($trip.error)" }
    if (-not $trip.info_checksum.Count) { throw 'After the round trip the Info tab has no checksum pop-up button.' }
    if ($trip.file_tab_placeholder.Count) { throw 'After the round trip the Preview tab asks to select an item.' }
    $last = [string]$report.heard.round_trip_row
    if (-not ($last -match $selectedWord -and $last -match $position)) {
        throw "After the round trip Narrator read the row as '$last', not as $($report.expected.row_position) and selected."
    }
    if (-not $report.heard.settings_control) { throw "Speech recap does not contain the Settings control $($control.name)." }
    if ($env:ARCFORGE_NARRATOR_CONTRAST -eq '1') {
        # Read the first recap before this traversal can evict the earlier
        # row utterances. Keep the two records independently inspectable.
        $report.stage = 'return from Settings for keyboard extraction'
        $recapWindow = [ArcForgeDesktop]::GetForegroundWindow()
        if ([ArcForgeDesktop]::Title($recapWindow) -notmatch 'Speech recap') {
            throw 'Lost the Speech recap window.'
        }
        Send-Chord ([int][ArcForgeDesktop]::ProcessOf($recapWindow)) 'Escape'
        Clear-NarratorWindows
        Press 'Escape'
        $null = Wait-For 'archive row still selected after Settings' {
            Test-Selected $workspace $rowName
        }
        $report.stage = 'hear the selection and review its destination'
        $report.scope_trail = @(Move-FocusTo $app.Id @('Extract 1 file') -Maximum 60)
        Press 'Insert+Tab'
        Start-Sleep -Milliseconds 1800
        Press 'Enter'
        $null = Wait-For 'review the output for the selected file' {
            (Find-Named $workspace 'Output preview') -and (Find-NamesContaining $workspace "\$rowName") -and
                (Find-Named $workspace 'Extract')
        }
        if (Test-Path -LiteralPath (Join-Path $work $rowName)) { throw 'Preview wrote a file.' }
        $report.extract_trail = @(Move-FocusTo $app.Id @('Extract') -Maximum 60)
        Press 'Insert+Tab'
        Start-Sleep -Milliseconds 1800
        [void][ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '07-extract.png'))
        $report.stage = 'confirm extraction, check bytes and hear the result'
        Press 'Enter'
        $done = Wait-For 'extraction report with Done' {
            $front = [ArcForgeDesktop]::GetForegroundWindow()
            if ([ArcForgeDesktop]::ProcessOf($front) -eq $app.Id -and (Find-Named $front 'Done')) { $front }
        } 30
        $script:target = $done
        $written = @(Get-ChildItem -LiteralPath $work -Recurse -File | Where-Object FullName -ne $fixture)
        if ($written.Count -ne 1 -or $written[0].FullName -cne (Join-Path $work $rowName) -or
            [IO.File]::ReadAllText($written[0].FullName) -cne "Public ArcForge accessibility fixture.`n") {
            throw 'The extracted file differs from the selected input.'
        }
        $report.written_sha256 = (Get-FileHash -LiteralPath $written[0].FullName).Hash
        Start-Sleep -Milliseconds 3500
        $report.done_trail = @(Move-FocusTo $app.Id @('Done') -Maximum 12)
        Press 'Insert+Tab'
        Start-Sleep -Milliseconds 1700
        [void][ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '08-result.png'))
        Press 'Enter'
        $script:target = $workspace
        $null = Wait-For 'return to the selected archive row' {
            [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace -and (Test-Selected $workspace $rowName)
        }
        $report.return_focus = Describe-Element (Get-Focused $app.Id)
        Press 'Insert+Tab'
        Start-Sleep -Milliseconds 2000
        Press 'Insert+Alt+X'
        $report.extraction_recap = Read-Recap
        $speech = $report.extraction_recap.text -join "`n"
        $report.heard.scope = $speech -match '\bExtract 1 file, button\b'
        $report.heard.extract = $speech -match '\bExtract, button\b'
        $report.heard.done = $speech -match '\bDone, button\b'
        $report.heard.result = $speech -match '\bExtraction complete\b'
        if (-not ($report.heard.scope -and $report.heard.extract -and $report.heard.done -and $report.heard.result)) {
            throw 'Speech recap is missing the scope, final action or completion.'
        }
    }
    if ((Get-FileHash -LiteralPath $fixture).Hash -cne $originalHash) { throw 'The source ZIP changed.' }
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.GetBaseException().Message
    $report.line = $_.InvocationInfo.ScriptLineNumber
    $report.narrator_processes = @(Get-Process -Name Narrator -ErrorAction SilentlyContinue | ForEach-Object { $_.Id })
    if ($app -and -not $app.HasExited) {
        $report.visible_windows = [ArcForgeDesktop]::Describe($app.Id)
        $report.focused = Describe-Element (Get-Focused $app.Id)
        try {
            $foreground = [ArcForgeDesktop]::GetForegroundWindow()
            if ($foreground -ne [IntPtr]::Zero) { [void][ArcForgeDesktop]::Capture($foreground, $app.Id, (Join-Path $Output 'failure.png')) }
        } catch { $report.failure_capture = $_.Exception.Message }
    }
    throw
} finally {
    if ($null -ne $restoreContrast) { [WorkspaceDisplay]::Enable($restoreContrast) }
    $report.dismissed_narrator_windows = $script:dismissed.ToArray()
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'narrator.json') -Encoding utf8
    if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id }
    if ($narrator -and -not $narrator.HasExited) { Stop-Process -Id $narrator.Id }
}
