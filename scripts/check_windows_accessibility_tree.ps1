# Audit what UI Automation clients, such as Narrator, reach in ArcForge (#41).
# The replay moves between scenes with keyboard input, except in the stage
# that checks what a pointer click does to the focus. In each scene it
# records every element of the window's control view: its control type,
# name, patterns, keyboard focusability and enabled state. Interactive
# elements without a name or without an action pattern are findings; the
# audit reports them and does not stop on them. Broken promises about the
# archive list, the Files tree and the Tab order are problems: the audit
# records every scene first and then fails.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

. "$PSScriptRoot/windows_desktop_input.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive) {
    throw 'The accessibility audit requires a disposable interactive GitHub-hosted Windows desktop.'
}
$Application = [IO.Path]::GetFullPath($Application)
$null = New-Item -ItemType Directory -Path $Output
$work = (New-Item -ItemType Directory -Path (Join-Path $Output 'files')).FullName
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$env:ARCFORGE_PORTABLE_HOME = $settings
[IO.File]::WriteAllText((Join-Path $settings 'settings.json'),
    '{"appearance":"light","window":{"width":1040,"height":680}}')


$guide = "ArcForge accessibility audit fixture.`n"
$fixture = Join-Path $work 'Accessibility audit.zip'
New-FixtureZip $fixture ([ordered]@{ 'Guide.txt' = $guide; 'Docs/Notes.txt' = "Second entry in a folder.`n" })
$originalHash = (Get-FileHash -LiteralPath $fixture).Hash
$destination = (New-Item -ItemType Directory -Path (Join-Path $work 'Extracted')).FullName
$title = 'Accessibility audit.zip - ArcForge'

$report = [ordered]@{
    status = 'failed'
    stage = 'launch'
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    known_issues = [ordered]@{}
    problems = [Collections.Generic.List[string]]::new()
    scenes = [Collections.Generic.List[object]]::new()
    hit_tests = [ordered]@{}
}
$app = $null
$workspace = [IntPtr]::Zero

function Press([string]$Chord) { Send-Chord $app.Id $Chord }

# The direct children of the walked element at $Index.
function Get-Children([object[]]$Elements, [int]$Index) {
    for ($j = $Index + 1; $j -lt $Elements.Count -and $Elements[$j].depth -gt $Elements[$Index].depth; $j++) {
        if ($Elements[$j].depth -eq $Elements[$Index].depth + 1) { $Elements[$j] }
    }
}

# The Files tree of the main window (#707): its folders are tree items with a
# place in the tree, a disclosure state and a selection, and "No archives",
# the text under the open and empty Downloads folder, is not an item.
function Get-FilesTree([string]$Scene, [object[]]$Elements, [IntPtr]$Window) {
    $named = @(for ($i = 0; $i -lt $Elements.Count; $i++) {
        $node = $Elements[$i]
        if ($node.framework_id -eq 'AccessKit' -and $node.name -ceq 'Files' -and $node.control_type -in @('Tree', 'Pane', 'List')) { $i }
    })
    if ($named.Count -ne 1 -or $Elements[$named[0]].control_type -ne 'Tree') {
        $report.problems.Add("${Scene}: expected one Files tree, found: $(@($named | ForEach-Object { $Elements[$_].control_type }) -join ', ').")
        return $null
    }
    $children = @(Get-Children $Elements $named[0])
    $sets = @(Get-FilesItems $Window | ForEach-Object { Get-RowSet $_ })
    $items = @($children | Where-Object { $_.control_type -eq 'TreeItem' })
    $position = 0
    foreach ($item in $items) {
        $position++
        $set = $sets | Where-Object { $_.row -ceq $item.name } | Select-Object -First 1
        $state = $item.PSObject.Properties['expand_state']
        if (-not $set -or $set.control_type -ne 'TreeItem' -or $set.position_in_set -ne $position -or
            $set.size_of_set -ne $items.Count -or $set.level -lt 1) {
            $report.problems.Add("${Scene}: Files item $($item.name) is not $position of $($items.Count) with a level: $($set | ConvertTo-Json -Compress).")
        }
        if (@($item.patterns) -notcontains 'SelectionItem' -or @($item.patterns) -notcontains 'ExpandCollapse' -or
            -not $state -or $state.Value -notin @('Collapsed', 'Expanded')) {
            $report.problems.Add("${Scene}: Files folder $($item.name) lacks a selection or a disclosure state.")
        }
        if (-not $item.keyboard_focusable) { $report.problems.Add("${Scene}: Files item $($item.name) is not keyboard focusable.") }
    }
    if (-not $items.Count) { $report.problems.Add("${Scene}: the Files tree has no items.") }
    $selected = @($items | Where-Object { $_.PSObject.Properties['selected'] -and $_.selected })
    if ($selected.Count -ne 1) { $report.problems.Add("${Scene}: $($selected.Count) Files items are selected.") }
    # Downloads starts expanded. Clicking Desktop in the focus test opens
    # another empty location. Each empty parent gets its own static notice.
    $notices = @{}
    $parent = $null
    foreach ($child in $children) {
        if ($child.control_type -eq 'TreeItem') { $parent = $child; continue }
        if ($child.name -cne 'No archives') { continue }
        if (-not $parent -or $parent.expand_state -ne 'Expanded' -or
            $child.control_type -ne 'Text' -or @($child.patterns) -contains 'Invoke' -or $child.keyboard_focusable) {
            $report.problems.Add("${Scene}: No archives must be static text under an expanded folder.")
            continue
        }
        if ($notices.ContainsKey($parent.name)) { $report.problems.Add("${Scene}: duplicate notice under $($parent.name).") }
        $notices[$parent.name] = $true
    }
    foreach ($folder in $items) {
        if ($folder.expand_state -eq 'Expanded' -and -not $notices.ContainsKey($folder.name)) {
            $report.problems.Add("${Scene}: missing No archives under $($folder.name).")
        }
    }
    [ordered]@{ control_type = 'Tree'; patterns = $Elements[$named[0]].patterns; items = $sets
        children = @($children | ForEach-Object {
            $state = $_.PSObject.Properties['expand_state']; $chosen = $_.PSObject.Properties['selected']
            [ordered]@{ control_type = $_.control_type; name = $_.name; patterns = $_.patterns; keyboard_focusable = $_.keyboard_focusable
                selected = if ($chosen) { $chosen.Value }; expand_state = if ($state) { $state.Value } } }) }
}

# The walker runs in Windows PowerShell 5.1; see windows_uia_tree.ps1.
$windowsPowerShell = Join-Path $env:WINDIR 'System32/WindowsPowerShell/v1.0/powershell.exe'

function Audit-Window([string]$Scene, [IntPtr]$Window, [string]$Note) {
    $raw = Join-Path $Output "$Scene.elements.json"
    & $windowsPowerShell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PSScriptRoot/windows_uia_tree.ps1" `
        -Handle $Window.ToInt64() -Output $raw
    if ($LASTEXITCODE -ne 0) { throw "The UI Automation walker failed for $Scene." }
    $elements = @(Get-Content -LiteralPath $raw -Raw -Encoding utf8 | ConvertFrom-Json)
    Remove-Item -LiteralPath $raw
    # AccessKit elements are ArcForge's own; Win32 and DirectUI elements
    # are drawn by Windows (title bar, TaskDialog, common dialogs).
    $findings = @($elements | Where-Object { @($_.findings).Count -gt 0 } | ForEach-Object {
        [ordered]@{ owner = $(if ($_.framework_id -eq 'AccessKit') { 'ArcForge' } else { 'Windows' })
            control_type = $_.control_type; name = $_.name; patterns = $_.patterns
            bounds = $_.bounds; framework_id = $_.framework_id; class_name = $_.class_name; path = $_.path; findings = $_.findings }
    })
    $interactive = @($elements | Where-Object { $_.interactive -and -not $_.offscreen })
    $invokableText = @($elements | Where-Object {
        $_.control_type -eq 'Text' -and -not $_.offscreen -and @($_.patterns) -contains 'Invoke' })
    # The archive rows' container and its direct children (#688): the rows,
    # and whatever else shares their sibling set.
    $contents = $null
    $files = $null
    $named = @(for ($i = 0; $i -lt $elements.Count; $i++) {
        if ($elements[$i].framework_id -eq 'AccessKit' -and $elements[$i].name -ceq 'Archive contents') { $i }
    })
    # The element that takes the focus also holds the rows, so the main
    # window has exactly one of that name (#703).
    $settingsPage = $Scene -ceq '03-settings'
    if ($settingsPage) {
        # The Settings page replaces the archive workspace in the same HWND.
        if ($named.Count -or @($elements | Where-Object { $_.name -ceq 'Files' -and $_.control_type -eq 'Tree' }).Count) {
            $report.problems.Add("${Scene}: hidden archive or Files tree exposed on the Settings page.")
        }
        foreach ($expected in @(@('Edit', 'Find a setting', 'Value'), @('Button', 'Back to archive', 'Invoke'))) {
            $controls = @($elements | Where-Object {
                $_.name -ceq $expected[1] -and $_.control_type -eq $expected[0] -and $_.keyboard_focusable -and
                    @($_.patterns) -contains $expected[2]
            })
            if ($controls.Count -ne 1) { $report.problems.Add("${Scene}: expected one keyboard-accessible $($expected[1]).") }
        }
        $pages = @($elements | Where-Object { $_.control_type -eq 'TabItem' -and $_.keyboard_focusable -and
            @($_.patterns) -contains 'SelectionItem' })
        $expectedPages = @('General', 'Toolbar', 'Columns', 'Extracting', 'Creating and saving', 'Opening files',
            'Formats', 'Places', 'Filters', 'Presets', 'Passwords', 'Advanced')
        if (($pages.name -join '|') -cne ($expectedPages -join '|') -or
            (@($pages | Where-Object { $_.selected } | ForEach-Object name) -join '|') -cne 'General') {
            $report.problems.Add("${Scene}: Settings must expose each page and select only General on first open.")
        }
    } elseif ($Window -eq $workspace -and $named.Count -ne 1) {
        $types = @($named | ForEach-Object { $elements[$_].control_type })
        $report.problems.Add("${Scene}: $($named.Count) elements are named 'Archive contents': $($types -join ', ').")
    }
    if ($named.Count -eq 1) {
        $node = $elements[$named[0]]
        $children = @(Get-Children $elements $named[0] | ForEach-Object {
            [ordered]@{ control_type = $_.control_type; name = $_.name; patterns = $_.patterns; keyboard_focusable = $_.keyboard_focusable }
        })
        # PositionInSet, SizeOfSet and Level of each visible row (#698).
        $contents = [ordered]@{ control_type = $node.control_type; patterns = $node.patterns
            keyboard_focusable = $node.keyboard_focusable; children = $children
            rows = @(Get-Rows $Window | ForEach-Object { Get-RowSet $_ }) }
        $blocked = @($children | Where-Object { $_.control_type -in @('TreeItem', 'ListItem') -and -not $_.keyboard_focusable })
        # The rows are not Tab stops, but a client can focus them (#712).
        if ($blocked.Count) {
            $report.problems.Add("${Scene}: archive rows are not keyboard focusable: $(@($blocked | ForEach-Object { $_.name }) -join ', ').")
        }
    }
    if ($Window -eq $workspace -and -not $settingsPage) { $files = Get-FilesTree $Scene $elements $Window }
    $file = "$Scene.json"
    [ordered]@{ scene = $Scene; window_title = [ArcForgeDesktop]::Title($Window)
        window_class = [ArcForgeDesktop]::ClassOf($Window); client = 'Windows PowerShell 5.1 System.Windows.Automation'
        elements = $elements } |
        ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output $file) -Encoding utf8
    $size = [ArcForgeDesktop]::Capture($Window, $app.Id, (Join-Path $Output "$Scene.png"))
    $types = [ordered]@{}
    foreach ($element in $interactive) {
        $key = $element.control_type
        $types[$key] = 1 + $(if ($types.Contains($key)) { $types[$key] } else { 0 })
    }
    $report.scenes.Add([ordered]@{
        scene = $Scene; note = $Note; window_title = [ArcForgeDesktop]::Title($Window)
        window_class = [ArcForgeDesktop]::ClassOf($Window); capture = "$Scene.png"; capture_pixels = $size
        tree = $file; elements = $elements.Count; interactive_on_screen = $interactive.Count
        interactive_by_type = $types; text_with_invoke = $invokableText.Count
        arcforge_findings = @($findings | Where-Object { $_.owner -eq 'ArcForge' }).Count; findings = $findings
        archive_contents = $contents
        files_tree = $files
        focused = Describe-Element (Get-Focused $app.Id)
    })
}

# The controls next to the two lists, one row of each list and the disclosure
# button over the Docs row: the center of each must belong to it (#738). The
# archive's name is a button in the location bar and, with a row selected, in
# the path bar. The other controls of the window are recorded only.
function Add-HitTests([string]$View, [object[]]$Rows) {
    $tests = @(Get-HitTests $workspace (@(@('Edit', 'Search Files'), @('Button', 'Refresh folder'),
        @('Button', 'Pin Folder to Sidebar'), @('Button', 'Unpin Folder'), @('Button', 'Rename Pinned Folder'),
        @('Button', 'Move Location Up'), @('Button', 'Move Location Down'), @('Button', 'Back'), @('Button', 'Forward'),
        @('Button', 'Accessibility audit.zip'), @('TreeItem', 'Documents')) + $Rows))
    $report.hit_tests[$View] = [ordered]@{ listed = $tests; all_drawn = Get-DrawnHitTests $workspace }
    foreach ($problem in Test-HitTests $tests) { $report.problems.Add("${View}: $problem") }
}

function Wait-Workspace([string]$Expected) {
    Wait-For "$Expected in the foreground" {
        $handle = [ArcForgeDesktop]::Find($app.Id, $Expected, $true)
        if ($handle -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
}

function Wait-Alert([string]$Button) {
    Wait-For "a native alert with $Button" {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        if ($foreground -ne $workspace -and [ArcForgeDesktop]::ProcessOf($foreground) -eq $app.Id -and
            (Find-Named $foreground $Button)) { $foreground }
    }
}

try {
    $app = Start-Process -FilePath $Application -ArgumentList ('"' + $fixture + '"') -PassThru `
        -RedirectStandardError (Join-Path $Output 'application-stderr.log')
    $workspace = Wait-For 'the archive workspace in the foreground' {
        $handle = [ArcForgeDesktop]::Find($app.Id, $title, $true)
        if ($handle -ne [IntPtr]::Zero) {
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $handle) { [void][ArcForgeDesktop]::SetForegroundWindow($handle) }
            if ([ArcForgeDesktop]::GetForegroundWindow() -eq $handle -and (Find-Row $handle 'Guide.txt')) { $handle }
        }
    }
    [ArcForgeDesktop]::MoveIntoView($workspace)
    # An earlier check leaves the pointer over the first row.
    Move-PointerAside $workspace
    $report.dpi = [ArcForgeDesktop]::GetDpiForWindow($workspace)
    $report.client_pixels = [ArcForgeDesktop]::ClientSize($workspace)

    $report.stage = 'main window'
    for ($i = 0; $i -lt 4 -and -not (Test-Selected $workspace 'Guide.txt'); $i++) { Press 'Down'; Start-Sleep -Milliseconds 250 }
    if (-not (Test-Selected $workspace 'Guide.txt')) { throw 'Guide.txt did not become the selected row.' }
    Press 'Ctrl+F'
    $null = Wait-For 'the Search field' {
        $focused = Get-Focused $app.Id
        $focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit
    }
    Press 'Escape'
    Start-Sleep -Milliseconds 500
    Audit-Window '01-main-window' $workspace 'Archive open, Guide.txt selected, Search shown, Inspector Preview tab'
    Add-HitTests 'Outline' @(@('TreeItem', 'Guide.txt'), @('TreeItem', 'Docs'), @('Button', 'Expand Docs'))

    $report.stage = 'rename editor'
    Press 'F2'
    $null = Wait-For 'the Rename editor for Guide.txt' {
        $focused = Get-Focused $app.Id
        $focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit -and
            (Get-ElementValue $focused) -ceq 'Guide.txt'
    }
    Audit-Window '01-rename-editor' $workspace 'Inline Rename editor opened with F2'
    Press 'Escape'
    $null = Wait-For 'Rename canceled without a staged change' {
        $focused = Get-Focused $app.Id
        [ArcForgeDesktop]::Title($workspace) -ceq $title -and
            -not ($focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit)
    }

    $report.stage = 'inspector tabs'
    foreach ($tab in @('Info', 'Hex')) {
        $trail = Move-FocusTo $app.Id @($tab) -Maximum 120
        Press 'Space'
        Start-Sleep -Milliseconds 600
        Audit-Window "02-inspector-$($tab.ToLowerInvariant())" $workspace "Inspector $tab tab reached with Tab and chosen with Space"
        $report.scenes[$report.scenes.Count - 1].focus_trail = $trail
    }
    $trail = Move-FocusTo $app.Id @('Preview') -Maximum 10 -Chord 'Shift+Tab'
    Press 'Space'
    Start-Sleep -Milliseconds 400

    # After the Inspector scenes: a view switch leaves the Inspector without
    # the selected entry (#701).
    $report.stage = 'list view'
    Press 'Ctrl+1'
    $null = Wait-For 'the List view' { (Get-ContentsType $workspace) -eq 'List' }
    Start-Sleep -Milliseconds 600
    Audit-Window '02-list-view' $workspace 'List view chosen with Ctrl+1'
    Add-HitTests 'List view' @(@('ListItem', 'Guide.txt'), @('ListItem', 'Docs/Notes.txt'))
    Press 'Ctrl+2'
    $null = Wait-For 'the Outline again' { (Get-ContentsType $workspace) -eq 'Tree' }
    Start-Sleep -Milliseconds 600
    # The round trip keeps the Inspector on Guide.txt (#701): the Preview tab
    # does not ask for a selection, and Tab reaches the Info tab's checksum
    # pop-up button.
    $trip = [ordered]@{ file_tab_placeholder = @(Find-NamesContaining $workspace 'Select an item') }
    $trip.info_trail = Move-FocusTo $app.Id @('Info') -Maximum 120
    Press 'Space'
    Start-Sleep -Milliseconds 600
    # One Tab cycle from the Info tab: the archive list and the Files tree are
    # one stop each, and the menu headings are none (#703, #707, #710).
    $trip.tab_cycle = @(Get-TabCycle $app.Id 80)
    $trip.tab_problems = @(Test-TabCycle $trip.tab_cycle 'Accessibility audit.zip')
    $trip.info_checksum = @(Find-NamesContaining $workspace 'Checksum algorithm')
    $trip.checksum_trail = Move-FocusTo $app.Id @('Checksum algorithm') -Maximum 40
    $trip.file_trail = Move-FocusTo $app.Id @('Preview') -Maximum 20 -Chord 'Shift+Tab'
    Press 'Space'
    Start-Sleep -Milliseconds 400
    $report.round_trip = $trip
    foreach ($problem in $trip.tab_problems) { $report.problems.Add("Tab cycle: $problem") }
    if ($trip.file_tab_placeholder.Count) { throw 'After the view round trip the Preview tab asks to select an item.' }
    if (-not $trip.info_checksum.Count) { throw 'After the view round trip the Info tab has no checksum pop-up button.' }

    # After a click on a row no control has the focus, yet Tab and Shift+Tab
    # leave from the list (#703): one Shift+Tab reaches the archive name and
    # one Tab the stop that follows the list in the Tab cycle.
    $report.stage = 'focus after a click'
    $click = [ordered]@{}
    $report.pointer_focus = $click
    $cycle = @($trip.tab_cycle)
    $after = $null
    for ($i = 0; $i -lt $cycle.Count; $i++) {
        if ($cycle[$i].list -eq 'archive') { $after = $cycle[($i + 1) % $cycle.Count] }
    }
    $rect = (Find-Row $workspace 'Guide.txt').Current.BoundingRectangle
    $rowX = [int]($rect.X + $rect.Width / 2)
    $rowY = [int]($rect.Y + $rect.Height / 2)
    foreach ($step in @(@('Shift+Tab', 'Button', 'Accessibility audit.zip'), @('Tab', $after.control_type, $after.name))) {
        [ArcForgeDesktop]::ClickAt($workspace, $rowX, $rowY)
        # Longer than a double click, which would open the preview.
        Start-Sleep -Milliseconds 1200
        $clicked = Describe-Element (Get-Focused $app.Id)
        if (-not (Test-Selected $workspace 'Guide.txt')) { $report.problems.Add('A click on Guide.txt did not select it.') }
        Press $step[0]
        Start-Sleep -Milliseconds 400
        $reached = Describe-Element (Get-Focused $app.Id)
        $click["after_click_$($step[0])"] = [ordered]@{ focus_after_click = $clicked; expected = "$($step[1]) $($step[2])"; reached = $reached }
        if (-not $reached -or $reached.control_type -ne $step[1] -or $reached.name -cne $step[2]) {
            $report.problems.Add("After a click on a row, $($step[0]) reached $($reached.control_type) $($reached.name), not $($step[1]) $($step[2]).")
        }
    }

    # A click gives the Files tree the focus without a focus ring, and the
    # next key press shows it. Home keeps the first item, so both readings
    # compare the same row. The pointer moves off it, away from its tooltip.
    $first = Get-FilesItems $workspace | Select-Object -First 1
    $rect = $first.Current.BoundingRectangle
    $click.files_item = $first.Current.Name
    [ArcForgeDesktop]::ClickAt($workspace, [int]($rect.X + $rect.Width / 2), [int]($rect.Y + $rect.Height / 2))
    [ArcForgeDesktop]::MovePointer($rowX, $rowY + 150)
    Start-Sleep -Milliseconds 1500
    $click.focus_after_files_click = Describe-Element (Get-Focused $app.Id)
    $click.files_after_click = Get-FocusedFilesItem $app.Id
    $click.files_rows_after_click = Get-FilesRaw $workspace $app.Id
    foreach ($problem in Test-FilesRaw $click.files_rows_after_click $click.files_item $false) { $report.problems.Add("Files, after a click: $problem") }
    $click.ring_pixels_after_click = [ArcForgeDesktop]::BluePixels([int]$rect.X, [int]$rect.Y, [int]$rect.Width, [int]$rect.Height)
    $click.frame_after_click = [ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '02-files-clicked.png'))
    Press 'Home'
    Start-Sleep -Milliseconds 500
    $click.focus_after_files_key = Describe-Element (Get-Focused $app.Id)
    $click.files_after_key = Get-FocusedFilesItem $app.Id
    $click.ring_pixels_after_key = [ArcForgeDesktop]::BluePixels([int]$rect.X, [int]$rect.Y, [int]$rect.Width, [int]$rect.Height)
    $click.frame_after_key = [ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '02-files-key.png'))
    foreach ($key in 'files_after_click', 'files_after_key') {
        if (-not $click[$key] -or $click[$key].name -cne $click.files_item) {
            $report.problems.Add("${key}: the focus is not on the Files item $($click.files_item).")
        }
    }
    # The ring is one pixel wide around a row of about 160 x 26 pixels.
    if ($click.ring_pixels_after_click -gt 20) { $report.problems.Add("A click on a Files item shows a focus ring ($($click.ring_pixels_after_click) blue pixels).") }
    if ($click.ring_pixels_after_key -lt 150) { $report.problems.Add("A key press after the click shows no focus ring ($($click.ring_pixels_after_key) blue pixels).") }

    # From the Files tree, a click on a row also gives the archive list the
    # arrow keys (#720). Docs is the row before Guide.txt.
    $rect = (Find-Row $workspace 'Docs').Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($workspace, [int]($rect.X + $rect.Width / 2), [int]($rect.Y + $rect.Height / 2))
    Start-Sleep -Milliseconds 1200
    $click.folder_click_from_files = [ordered]@{ docs_selected = Test-Selected $workspace 'Docs'
        focused = Describe-Element (Get-Focused $app.Id) }
    Press 'Down'
    Start-Sleep -Milliseconds 400
    $click.down_after_folder_click = [ordered]@{ guide_selected = Test-Selected $workspace 'Guide.txt'
        docs_selected = Test-Selected $workspace 'Docs'; focused = Describe-Element (Get-Focused $app.Id) }
    if (-not $click.folder_click_from_files.docs_selected) { $report.problems.Add('A click on Docs from the Files tree did not select it.') }
    if (-not $click.down_after_folder_click.guide_selected -or $click.down_after_folder_click.docs_selected) {
        $report.problems.Add('After a click on Docs from the Files tree, Down did not move the selection to Guide.txt.')
    }

    $report.stage = 'settings'
    Press 'Ctrl+Comma'
    $null = Wait-For 'Settings in the workspace' { Find-Named $workspace 'Find a setting' }
    Audit-Window '03-settings' $workspace 'Settings opened with Ctrl+Comma'
    Press 'Escape'
    $null = Wait-For 'Settings closed and the workspace focused' {
        (Find-Row $workspace 'Guide.txt') -and -not (Find-Named $workspace 'Find a setting') -and
            [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace
    }

    $report.stage = 'extract window'
    Press 'Alt+A'
    $null = Wait-For 'the native Archive menu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Extract all') }
    Move-MenuTo $app.Id 'Extract all'
    Press 'Enter'
    $null = Wait-For 'the extraction pane' { Find-Named $workspace 'Browse…' }
    Audit-Window '04-extraction-pane' $workspace 'Current scope and destination beside the list'
    $null = Move-FocusTo $app.Id @('Browse') -Maximum 80
    Press 'Space'
    $picker = Wait-For 'the extraction folder picker' {
        $dialog = [ArcForgeDesktop]::Find($app.Id, 'Choose a folder for extraction', $true)
        if ($dialog -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $dialog) { $dialog }
    }
    Audit-Window '04-extraction-folder-picker' $picker 'System folder picker owned by the workspace'
    # Verify both the actual edit (not the dialog's search field) and its
    # value before committing. A dismissed picker alone proves neither.
    $report.folder_input = Enter-DialogPath $app.Id $destination
    Press 'Enter'
    Start-Sleep -Milliseconds 1500
    if ([ArcForgeDesktop]::Find($app.Id, 'Choose a folder for extraction', $true) -ne [IntPtr]::Zero) {
        $null = Move-FocusTo $app.Id @('Select Folder')
        Press 'Enter'
    }
    $reviewed = Join-Path $destination 'Accessibility audit-extracted'
    $null = Wait-For 'both output paths under the chosen folder' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace -and (Find-Named $workspace 'More options') -and
            (Find-NamesContaining $workspace (Join-Path $reviewed 'Guide.txt')) -and
            (Find-NamesContaining $workspace (Join-Path $reviewed 'Docs/Notes.txt'))
    } 20
    if (@(Get-ChildItem -LiteralPath $destination -Force).Count) { throw 'Review changed the destination.' }
    $null = Move-FocusTo $app.Id @('More options') -Maximum 80
    Press 'Space'
    $null = Wait-For 'the advanced extraction pane' {
        (Find-Named $workspace 'Fewer options') -and (Find-Named $workspace 'Continue…')
    } 20
    Audit-Window '05-extract-window' $workspace 'Advanced options for the whole archive'

    $report.stage = 'extraction alerts'
    $null = Move-FocusTo $app.Id @('Continue') -Maximum 80
    Press 'Enter'
    $confirm = Wait-Alert 'Extract'
    Audit-Window '06-alert-extract-confirmation' $confirm 'Native confirmation before writing'
    $null = Move-FocusTo $app.Id @('Extract') -Maximum 10
    Press 'Enter'
    $done = Wait-Alert 'Done'
    Audit-Window '07-alert-extraction-report' $done 'Native extraction report'
    $null = Move-FocusTo $app.Id @('Done') -Maximum 10
    Press 'Enter'
    $null = Wait-Workspace $title

    $report.stage = 'unsaved changes alert'
    # Delete acts in the pane that last had keyboard focus. The Inspector
    # tabs had it, so Tab to the archive row first.
    # The list is one Tab stop whose focus is the selected row (#703).
    $rowTrail = (Select-ArchiveRow $app.Id 'Guide.txt' -Maximum 120).trail
    if (-not (Test-Selected $workspace 'Guide.txt')) { throw 'Guide.txt is not selected before Delete.' }
    Press 'Delete'
    $null = Wait-Workspace "*$title"
    Press 'Ctrl+W'
    $alert = Wait-Alert 'Cancel'
    Audit-Window '08-alert-unsaved-changes' $alert 'Close Archive with a staged deletion'
    $report.scenes[$report.scenes.Count - 1].row_focus_trail = $rowTrail
    Press 'Escape'
    $null = Wait-For 'the archive kept open with the staged deletion' {
        [ArcForgeDesktop]::Find($app.Id, "*$title", $true) -eq $workspace -and
            [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace
    }
    if ((Get-FileHash -LiteralPath $fixture).Hash -cne $originalHash) { throw 'The audit changed the source ZIP.' }
    $report.source_unchanged = $true
    $report.extracted = @(Get-ChildItem -LiteralPath $destination -Recurse -File |
        ForEach-Object { [IO.Path]::GetRelativePath($destination, $_.FullName) })
    if ($report.extracted.Count -ne 2 -or
        [IO.File]::ReadAllText((Join-Path $reviewed 'Guide.txt')) -cne $guide -or
        [IO.File]::ReadAllText((Join-Path $reviewed 'Docs/Notes.txt')) -cne "Second entry in a folder.`n" -or
        @(Get-ChildItem -LiteralPath $work -Recurse -File).Count -ne 3) {
        throw 'Files on disk differ from the two reviewed paths and fixture bytes.'
    }
    # #665: the Inspector checksum control is a collapsed pop-up button
    # whose name is its purpose and whose value is the chosen algorithm.
    # Record what it is; list the issue while it is anything else.
    $info = Get-Content -LiteralPath (Join-Path $Output '02-inspector-info.json') -Raw -Encoding utf8 | ConvertFrom-Json
    $checksum = @($info.elements | Where-Object {
        $_.framework_id -eq 'AccessKit' -and -not $_.offscreen -and
            ($_.name -ceq 'CRC32' -or $_.name -clike 'Checksum algorithm*')
    }) | Select-Object -First 1
    $report.checksum_control = if ($checksum) {
        $value = $checksum.PSObject.Properties['value']
        $state = $checksum.PSObject.Properties['expand_state']
        [ordered]@{ control_type = $checksum.control_type; name = $checksum.name
            value = if ($value) { $value.Value }; expand_state = if ($state) { $state.Value }; patterns = $checksum.patterns }
    }
    $control = $report.checksum_control
    if (-not ($control -and $control.control_type -eq 'ComboBox' -and $control.name -ceq 'Checksum algorithm' -and
            $control.value -ceq 'CRC32' -and @($control.patterns) -contains 'ExpandCollapse' -and
            $control.expand_state -ceq 'Collapsed')) {
        $report.known_issues['665'] = 'The Inspector checksum pop-up button does not report its purpose as its name, the algorithm as its value and a collapsed state.'
    }
    if ($report.problems.Count) { throw "The audit found $($report.problems.Count) problems: $($report.problems -join ' ')" }
    $report.status = 'audited'
} catch {
    $report.reason = $_.Exception.GetBaseException().Message
    if ($app -and -not $app.HasExited) {
        $report.visible_windows = [ArcForgeDesktop]::Describe($app.Id)
        $report.popups = [ArcForgeDesktop]::Popups($app.Id)
        $report.focused = Describe-Element (Get-Focused $app.Id)
        try {
            $foreground = [ArcForgeDesktop]::GetForegroundWindow()
            if ($foreground -ne [IntPtr]::Zero) { [void][ArcForgeDesktop]::Capture($foreground, $app.Id, (Join-Path $Output 'failure.png')) }
        } catch { $report.failure_capture = $_.Exception.Message }
    }
    throw
} finally {
    $all = @($report.scenes | ForEach-Object { $_.findings } | Where-Object { $_ })
    $report.finding_count = $all.Count
    $report.arcforge_finding_count = @($all | Where-Object { $_.owner -eq 'ArcForge' }).Count
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'accessibility.json') -Encoding utf8
    if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id }
}
