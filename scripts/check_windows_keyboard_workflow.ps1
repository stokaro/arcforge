# Replay the primary archive workflow with the keyboard only on Windows (#41).
# Every action is a SendInput keyboard event, except focus requests through UI
# Automation and pointer moves, which show tooltips and highlights. UI
# Automation, Win32 window queries and the files on disk observe each step;
# nothing is clicked or invoked.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

. "$PSScriptRoot/windows_desktop_input.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive) {
    throw 'The keyboard replay requires a disposable interactive GitHub-hosted Windows desktop.'
}
$Application = [IO.Path]::GetFullPath($Application)
$null = New-Item -ItemType Directory -Path $Output
$work = (New-Item -ItemType Directory -Path (Join-Path $Output 'files')).FullName
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$env:ARCFORGE_PORTABLE_HOME = $settings
[IO.File]::WriteAllText((Join-Path $settings 'settings.json'),
    '{"appearance":"light","window":{"width":920,"height":610}}')

$archiveName = 'Desktop smoke.zip'
$copyName = 'Desktop smoke edited.zip'
$guide = "ArcForge native desktop smoke test.`n"
$notes = "Rename this staged entry.`n"
$fixture = Join-Path $work $archiveName
$copy = Join-Path $work $copyName
$destination = (New-Item -ItemType Directory -Path (Join-Path $work 'Extracted')).FullName
$files = [ordered]@{ 'Guide.txt' = $guide; 'Notes.txt' = $notes }
New-FixtureZip $fixture $files
$originalHash = (Get-FileHash -LiteralPath $fixture).Hash
# The Files pane lists the runner's own Documents folder. The replay walks a
# folder there with one subfolder and one archive, and removes it at the end.
$filesFolder = (New-Item -ItemType Directory -Path (
    Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'ArcForge replay')).FullName
$null = New-Item -ItemType Directory -Path (Join-Path $filesFolder 'Inner')
New-FixtureZip (Join-Path $filesFolder 'Files pane.zip') ([ordered]@{ 'From Files.txt' = "Opened from the Files tree.`n"
        'Folder/Inside.txt' = "Reached through the folder.`n" })

$filesOriginal = (Get-FileHash -LiteralPath (Join-Path $filesFolder 'Files pane.zip')).Hash
$report = [ordered]@{
    status = 'failed'
    problems = [Collections.Generic.List[string]]::new()
    stage = 'launch'
    input = 'SendInput keyboard events, UI Automation SetFocus on archive rows, history arrows and one menu heading, and pointer moves without a click'
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    fixture = [ordered]@{ name = $archiveName; entries = @('Guide.txt', 'Notes.txt'); sha256 = $originalHash.ToLowerInvariant() }
    steps = [Collections.Generic.List[object]]::new()
    frames = [Collections.Generic.List[object]]::new()
}
$app = $null
$workspace = [IntPtr]::Zero

function Add-Step([string]$Name, [string[]]$Keys, $Observed) {
    $report.steps.Add([ordered]@{ step = $Name; keys = $Keys; observed = $Observed })
}

function Save-Frame([IntPtr]$Window, [string]$Name) {
    $size = [ArcForgeDesktop]::Capture($Window, $app.Id, (Join-Path $Output "$Name.png"))
    $report.frames.Add([ordered]@{ name = "$Name.png"; pixels = $size; title = [ArcForgeDesktop]::Title($Window) })
}

function Press([string]$Chord) { Send-Chord $app.Id $Chord }

# Move the pointer from a button straight to $Target and compare the color
# beside the button's label: the highlight must end there too (#745).
function Get-HighlightAfter([string]$Name, [int[]]$Target) {
    $rect = (Find-Typed $workspace $Name ([System.Windows.Automation.ControlType]::Button)).Current.BoundingRectangle
    $middle = [int]($rect.Y + $rect.Height / 2)
    $colors = [ordered]@{ button = $Name; target = $Target; target_hit_test = [ArcForgeDesktop]::HitTest($workspace, $Target[0], $Target[1]) }
    Move-PointerAside $workspace
    Start-Sleep -Milliseconds 800
    $colors.at_rest = [ArcForgeDesktop]::PixelAt([int]$rect.X + 4, $middle)
    [ArcForgeDesktop]::MovePointer([int]($rect.X + $rect.Width / 2), $middle)
    Start-Sleep -Milliseconds 1200
    $colors.under_pointer = [ArcForgeDesktop]::PixelAt([int]$rect.X + 4, $middle)
    [ArcForgeDesktop]::MovePointer($Target[0], $Target[1])
    Start-Sleep -Milliseconds 2000
    $colors.after = [ArcForgeDesktop]::PixelAt([int]$rect.X + 4, $middle)
    if ($colors.under_pointer -ceq $colors.at_rest) {
        $report.problems.Add("The button $Name has no highlight under the pointer, so its end cannot be checked.")
    } elseif ($colors.after -cne $colors.at_rest) {
        $report.problems.Add("#745: the highlight of $Name stays after the pointer left it for $($Target -join ', ').")
        Save-Frame $workspace "13-highlight-$($Name.ToLowerInvariant().Replace(' ', '-'))"
    }
    $colors
}

# A heading of the menu bar once it has the focus.
function Wait-Heading([string]$Name) {
    Wait-For "the menu heading $Name focused" {
        $item = Describe-Element (Get-Focused $app.Id)
        if ($item -and $item.control_type -eq 'Button' -and $item.name -ceq $Name) { $item }
    }
}

# The focused Files item once it has this name and, if given, this state.
function Wait-FilesItem([string]$Name, [string]$State = '') {
    Wait-For "$Name focused in the Files tree $State" {
        $item = Get-FocusedFilesItem $app.Id
        if ($item -and (Test-RowName $item.name $Name) -and (-not $State -or $item.expand_state -ceq $State)) { $item }
    }
}

# Press Down in the Files tree until the item has the focus.
function Move-FilesTo([string]$Name) {
    $passed = [Collections.Generic.List[string]]::new()
    for ($i = 0; $i -lt 40; $i++) {
        $item = Get-FocusedFilesItem $app.Id
        if ($item) {
            $passed.Add($item.name)
            if (Test-RowName $item.name $Name) { return }
        }
        Press 'Down'
        Start-Sleep -Milliseconds 150
    }
    throw "Could not reach $Name in the Files tree with Down. Items: $($passed -join ' > ')"
}

# The archive list has the focus with nothing selected, as after Tab into it
# (#728). Records what is wrong as a problem and returns the observation.
function Get-UnselectedList([string]$When) {
    Start-Sleep -Milliseconds 400
    $element = Get-Focused $app.Id
    $seen = [ordered]@{ focused = Describe-Element $element
        selected_rows = @(Get-Rows $workspace | Where-Object { (Describe-Element $_).selected } | ForEach-Object { $_.Current.Name }) }
    if (-not $element -or $seen.focused.name -cne 'Archive contents') {
        $where = if ($element) { "$($seen.focused.control_type) $($seen.focused.name)" } else { 'no element' }
        $report.problems.Add("${When}: the focus is on $where, not on the list Archive contents.")
    }
    if ($seen.selected_rows.Count) { $report.problems.Add("${When}: selected $($seen.selected_rows -join ', '), expected nothing.") }
    $seen
}

# Everything that a key without a meaning must leave as it is.
function Get-ReplayState {
    [ordered]@{
        title = [ArcForgeDesktop]::Title($workspace)
        windows = @([ArcForgeDesktop]::Describe($app.Id)).Count
        popups = [ArcForgeDesktop]::Popups($app.Id).Count
        rows = @(Get-RowOrder)
        focused = Describe-Element (Get-Focused $app.Id)
        source_sha256 = (Get-FileHash -LiteralPath $fixture).Hash.ToLowerInvariant()
    }
}

# Press a key with a modifier it is not meant for (#729).
function Test-NoEffect([string]$Chord) {
    $before = Get-ReplayState
    Press $Chord
    Start-Sleep -Milliseconds 900
    $after = Get-ReplayState
    $changed = @($before.Keys | Where-Object {
        (ConvertTo-Json -Compress -Depth 4 @($before[$_])) -cne (ConvertTo-Json -Compress -Depth 4 @($after[$_])) })
    if ($changed.Count) { $report.problems.Add("$Chord changed the $($changed -join ', ').") }
    [ordered]@{ keys = $Chord; changed = $changed; before = $before; after = $after }
}

# Choose a folder in a folder panel. Returns the typed path and the way out.
function Complete-FolderDialog([string]$Title, [string]$Path, [string]$Frame) {
    $null = Wait-OwnedDialog $Title 'Select Folder'
    $entered = Enter-DialogPath $app.Id $Path
    if ($Frame) { Save-Frame $workspace $Frame }
    Press 'Enter'
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 4) {
        if ([ArcForgeDesktop]::Find($app.Id, $Title, $true) -eq [IntPtr]::Zero) {
            return [ordered]@{ path = $entered; route = 'Enter in the Folder box' }
        }
        Start-Sleep -Milliseconds 100
    }
    # The panel went into the folder; choose it with its own button.
    $null = Move-FocusTo $app.Id @('Select Folder')
    Press 'Enter'
    [ordered]@{ path = $entered; route = 'Tab to Select Folder, Enter' }
}

# Pin a folder from the button below the Files tree, which has the focus. The
# tree then shows the folder once more, at the top level.
function Add-Pin([string]$Path, [string]$Frame) {
    $name = [IO.Path]::GetFileName($Path)
    $shown = @(Get-FilesItems $workspace | Where-Object { Test-RowName $_.Current.Name $name }).Count
    Press 'Enter'
    $panel = Complete-FolderDialog 'Add Folder to Files' $Path $Frame
    $null = Wait-For "$name pinned and selected in the Files tree" {
        $items = @(Get-FilesItems $workspace | Where-Object { Test-RowName $_.Current.Name $name })
        (Title-Is 'Files pane.zip - ArcForge') -and $items.Count -eq $shown + 1 -and
            @($items | Where-Object { (Describe-Element $_).selected }).Count -eq 1
    }
    Start-Sleep -Milliseconds 400
    $panel
}

# Archive row names from top to bottom.
function Get-RowOrder {
    @(Get-Rows $workspace | Sort-Object { $_.Current.BoundingRectangle.Y } | ForEach-Object { $_.Current.Name })
}

function Title-Is([string]$Expected) {
    $handle = [ArcForgeDesktop]::Find($app.Id, $Expected, $true)
    if ($handle -ne [IntPtr]::Zero -and $handle -eq $workspace -and
        [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace) { $handle }
}

function Wait-OwnedDialog([string]$Title, [string]$Button) {
    Wait-For "the owned $Title dialog" {
        $dialog = [ArcForgeDesktop]::Find($app.Id, $Title, $true)
        if ($dialog -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $dialog -and
            [ArcForgeDesktop]::Owner($dialog) -eq $workspace -and [ArcForgeDesktop]::ClassOf($dialog) -eq '#32770' -and
            (Find-Named $dialog $Button)) { $dialog }
    }
}

# A foreground window of the application other than the workspace that
# exposes a button with the given name, such as a TaskDialog.
function Wait-AlertWith([string]$Button, [string]$Text) {
    Wait-For "the native alert with $Button" {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        if ($foreground -ne $workspace -and [ArcForgeDesktop]::ProcessOf($foreground) -eq $app.Id) {
            $root = Get-Root $foreground
            $all = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name })
            if (($all -contains $Button) -and (-not $Text -or ($all | Where-Object { $_ -and $_.Contains($Text) }))) {
                $foreground
            }
        }
    }
}

try {
    $app = Start-Process -FilePath $Application -PassThru -RedirectStandardError (Join-Path $Output 'application-stderr.log')
    $report.stage = 'empty start'
    $workspace = Wait-For 'the empty ArcForge workspace in the foreground' {
        $handle = [ArcForgeDesktop]::Find($app.Id, 'ArcForge', $true)
        if ($handle -ne [IntPtr]::Zero) {
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $handle) { [void][ArcForgeDesktop]::SetForegroundWindow($handle) }
            if ([ArcForgeDesktop]::GetForegroundWindow() -eq $handle) { $handle }
        }
    }
    [ArcForgeDesktop]::MoveIntoView($workspace)
    Start-Sleep -Milliseconds 400
    $report.dpi = [ArcForgeDesktop]::GetDpiForWindow($workspace)
    $report.client_pixels = [ArcForgeDesktop]::ClientSize($workspace)
    $report.frame_pixels = [ArcForgeDesktop]::FrameSize($workspace)
    Add-Step 'empty start' @() ([ordered]@{ title = [ArcForgeDesktop]::Title($workspace); focused = Describe-Element (Get-Focused $app.Id) })
    Save-Frame $workspace '00-empty-start'

    $report.stage = 'open with Ctrl+O'
    Press 'Ctrl+O'
    $dialog = Wait-OwnedDialog 'Open archive' 'Open'
    $entered = Enter-DialogPath $app.Id $fixture
    Save-Frame $workspace '01-system-open'
    Press 'Enter'
    $title = "$archiveName - ArcForge"
    $null = Wait-For 'the opened archive with both rows' {
        (Title-Is $title) -and (Find-Row $workspace 'Guide.txt') -and (Find-Row $workspace 'Notes.txt')
    }
    $afterOpen = Get-UnselectedList 'Archive opened'
    Add-Step 'open archive' @('Ctrl+O', 'Tab until File name', 'Ctrl+A', 'type path', 'Enter') ([ordered]@{
        dialog = 'Open archive'; owner_is_workspace = $true; path = $entered; title = $title; after_open = $afterOpen })

    $report.stage = 'browse with arrows'
    Press 'Down'
    $null = Wait-For 'Guide.txt selected' { (Test-Selected $workspace 'Guide.txt') -and -not (Test-Selected $workspace 'Notes.txt') }
    $first = Describe-Element (Get-Focused $app.Id)
    Press 'Down'
    $null = Wait-For 'Notes.txt selected' { (Test-Selected $workspace 'Notes.txt') -and -not (Test-Selected $workspace 'Guide.txt') }
    $second = Describe-Element (Get-Focused $app.Id)
    Press 'Up'
    $null = Wait-For 'Guide.txt selected again' { (Test-Selected $workspace 'Guide.txt') -and -not (Test-Selected $workspace 'Notes.txt') }
    Add-Step 'browse' @('Down', 'Down', 'Up') ([ordered]@{ after_first_down = $first; after_second_down = $second
        focused = Describe-Element (Get-Focused $app.Id) })
    Save-Frame $workspace '02-keyboard-browse'

    $report.stage = 'search with Ctrl+F'
    Press 'Ctrl+F'
    $search = Wait-For 'the focused Search field' {
        $focused = Get-Focused $app.Id
        if ($focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit) { $focused }
    }
    # Alt+Space belongs to Windows. One Escape must give the first
    # character back to the editor without inserting the menu's space.
    Press 'Alt+Space'
    $null = Wait-For 'the system menu' {
        [ArcForgeDesktop]::PopupContains($app.Id, 'Move') -and
            [ArcForgeDesktop]::PopupContains($app.Id, 'Size')
    }
    Save-Frame $workspace '03-system-menu'
    Press 'Escape'
    $null = Wait-For 'focus back on the unchanged archive search' {
        $focus = Get-Focused $app.Id
        $focus -and $focus.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit -and
            $focus.Current.Name -eq 'Search archive' -and (Get-ElementValue $focus) -ceq ''
    }
    [ArcForgeDesktop]::TypeText($app.Id, 'notes')
    $filtered = Wait-For 'only Notes.txt in the filtered rows' {
        $names = @(Get-VisibleNames $workspace @('Guide.txt', 'Notes.txt'))
        if ((Get-ElementValue (Get-Focused $app.Id)) -ceq 'notes' -and $names.Count -eq 1 -and $names[0] -ceq 'Notes.txt') { $names }
    }
    Save-Frame $workspace '03-search'

    # ArcForge handles the three clipboard keys itself. Each text set here is
    # different from the field's, so an old clipboard cannot pass for a copy.
    $report.stage = 'copy, cut and paste in Search'
    $clipboard = [ordered]@{}
    Set-Clipboard -Value 'before copy'
    Press 'Ctrl+A'
    Press 'Ctrl+C'
    $clipboard.after_copy = Wait-For 'the Search text on the clipboard after Ctrl+C' {
        $text = Get-Clipboard -Raw
        if ($text -ceq 'notes') { $text }
    }
    if ((Get-ElementValue (Get-Focused $app.Id)) -cne 'notes') { throw 'Ctrl+C changed the Search field.' }
    Set-Clipboard -Value 'before cut'
    Press 'Ctrl+X'
    $clipboard.after_cut = Wait-For 'the Search text on the clipboard and an empty field after Ctrl+X' {
        $text = Get-Clipboard -Raw
        if ($text -ceq 'notes' -and -not (Get-ElementValue (Get-Focused $app.Id)) -and
            (Get-VisibleNames $workspace @('Guide.txt', 'Notes.txt')).Count -eq 2) { $text }
    }
    Press 'Ctrl+V'
    $clipboard.pasted_back = Wait-For 'the cut text back in Search after Ctrl+V' {
        $names = @(Get-VisibleNames $workspace @('Guide.txt', 'Notes.txt'))
        if ((Get-ElementValue (Get-Focused $app.Id)) -ceq 'notes' -and $names.Count -eq 1 -and $names[0] -ceq 'Notes.txt') { $names }
    }
    Set-Clipboard -Value 'guide'
    Press 'Ctrl+A'
    Press 'Ctrl+V'
    $clipboard.pasted_over = Wait-For 'text from another process in Search after Ctrl+V' {
        $names = @(Get-VisibleNames $workspace @('Guide.txt', 'Notes.txt'))
        if ((Get-ElementValue (Get-Focused $app.Id)) -ceq 'guide' -and $names.Count -eq 1 -and $names[0] -ceq 'Guide.txt') { $names }
    }
    Press 'Ctrl+A'
    Press 'Backspace'
    $null = Wait-For 'both rows after clearing Search' { (Get-VisibleNames $workspace @('Guide.txt', 'Notes.txt')).Count -eq 2 }
    Press 'Escape'
    $null = Wait-For 'focus leaving the Search field' {
        $focused = Get-Focused $app.Id
        $focused -and $focused.Current.ControlType -ne [System.Windows.Automation.ControlType]::Edit
    }
    # The two searches hid each row once, so nothing is selected (#701).
    $afterEscape = Get-UnselectedList 'Escape in Search'
    Add-Step 'search' @('Ctrl+F', 'Alt+Space', 'Escape', 'type notes', 'Ctrl+A', 'Ctrl+C', 'Ctrl+X', 'Ctrl+V', 'Ctrl+A', 'Ctrl+V', 'Ctrl+A',
        'Backspace', 'Escape') ([ordered]@{ search_field = $search.Current.Name; filtered_rows = $filtered
        clipboard = $clipboard; after_escape = $afterEscape })

    # Enter in Search goes to the list too, and the text stays (#728).
    $report.stage = 'leave Search with Enter'
    $searchName = $search.Current.Name
    Press 'Ctrl+F'
    $null = Wait-For 'the focused Search field again' {
        $focused = Get-Focused $app.Id
        $focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit
    }
    [ArcForgeDesktop]::TypeText($app.Id, 'notes')
    $null = Wait-For 'only Notes.txt before Enter' {
        $names = @(Get-VisibleNames $workspace @('Guide.txt', 'Notes.txt'))
        $names.Count -eq 1 -and $names[0] -ceq 'Notes.txt'
    }
    Press 'Enter'
    $afterEnter = Get-UnselectedList 'Enter in Search'
    $kept = Get-ElementValue (Find-Typed $workspace $searchName ([System.Windows.Automation.ControlType]::Edit))
    if ($kept -cne 'notes') { $report.problems.Add("Enter in Search: the field holds '$kept', not notes.") }
    Save-Frame $workspace '03-search-left'
    Press 'Ctrl+F'
    $null = Wait-For 'the Search field with its text' { (Get-ElementValue (Get-Focused $app.Id)) -ceq 'notes' }
    Press 'Ctrl+A'
    Press 'Backspace'
    $null = Wait-For 'both rows after clearing Search again' { (Get-VisibleNames $workspace @('Guide.txt', 'Notes.txt')).Count -eq 2 }
    Press 'Escape'
    $null = Wait-For 'focus leaving the Search field again' {
        $focused = Get-Focused $app.Id
        $focused -and $focused.Current.ControlType -ne [System.Windows.Automation.ControlType]::Edit
    }
    Add-Step 'leave search with Enter' @('Ctrl+F', 'type notes', 'Enter', 'Ctrl+F', 'Ctrl+A', 'Backspace', 'Escape') ([ordered]@{
        after_enter = $afterEnter; kept_text = $kept })

    $report.stage = 'rename with F2'
    for ($i = 0; $i -lt 3 -and -not (Test-Selected $workspace 'Notes.txt'); $i++) {
        Press 'Down'
        Start-Sleep -Milliseconds 200
    }
    if (-not (Test-Selected $workspace 'Notes.txt') -or (Test-Selected $workspace 'Guide.txt')) {
        throw 'Expected only Notes.txt selected before Rename.'
    }
    Press 'F2'
    $editor = Wait-For 'the Rename editor for Notes.txt' {
        $focused = Get-Focused $app.Id
        if ($focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit -and
            (Get-ElementValue $focused) -ceq 'Notes.txt') { Describe-Element $focused }
    }
    Press 'Ctrl+A'
    [ArcForgeDesktop]::TypeText($app.Id, 'Notes renamed.txt')
    $draft = Wait-For 'the typed name in the Rename editor' {
        $value = Get-ElementValue (Get-Focused $app.Id)
        if ($value -ceq 'Notes renamed.txt') { $value }
    }
    Press 'Enter'
    $null = Wait-For 'the staged rename and the dirty title' {
        (Title-Is "*$title") -and (Find-Row $workspace 'Notes renamed.txt') -and -not (Find-Row $workspace 'Notes.txt')
    }
    if ((Get-FileHash -LiteralPath $fixture).Hash -cne $originalHash) { throw 'Staging the rename changed the source ZIP.' }
    Add-Step 'rename' @('Down', 'F2', 'Ctrl+A', 'type Notes renamed.txt', 'Enter') ([ordered]@{
        editor = $editor; draft = $draft; title = [ArcForgeDesktop]::Title($workspace); source_unchanged = $true })
    Save-Frame $workspace '04-rename-staged'

    # The renamed row has the keyboard and a change is staged, so each of
    # these keys would act if it ignored its extra Alt (#729).
    $report.stage = 'keys with an extra Alt'
    Start-Sleep -Milliseconds 400
    $renamed = Describe-Element (Get-Focused $app.Id)
    if (-not $renamed -or -not (Test-RowName $renamed.name 'Notes renamed.txt') -or -not $renamed.selected) {
        $report.problems.Add("After the rename the focus is on $(if ($renamed) { $renamed.name } else { 'no element' }), not on the renamed row.")
    }
    $extra = @('Alt+Delete', 'Alt+Backspace', 'Alt+F2', 'Ctrl+Alt+S' | ForEach-Object { Test-NoEffect $_ })
    Add-Step 'keys with an extra Alt' @('Alt+Delete', 'Alt+Backspace', 'Alt+F2', 'Ctrl+Alt+S') ([ordered]@{ keys = $extra })

    $report.stage = 'save as with Ctrl+Shift+S'
    Press 'Ctrl+Shift+S'
    $dialog = Wait-OwnedDialog 'Save ZIP As' 'Save'
    $entered = Enter-DialogPath $app.Id $copy
    Save-Frame $workspace '05-system-save-as'
    Press 'Enter'
    $copyTitle = "$copyName - ArcForge"
    $null = Wait-For 'the saved copy open in the same workspace' {
        (Test-Path -LiteralPath $copy -PathType Leaf) -and (Title-Is $copyTitle) -and (Find-Row $workspace 'Notes renamed.txt')
    } 30
    $read = Read-ZipEntries $copy
    $names = @($read.entries | ForEach-Object { $_[0] })
    $payloads = @{}
    foreach ($entry in $read.entries) { $payloads[$entry[0]] = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($entry[1])) }
    if ($null -ne $read.bad -or ($names -join '|') -cne 'Guide.txt|Notes renamed.txt' -or
        $payloads['Guide.txt'] -cne $guide -or $payloads['Notes renamed.txt'] -cne $notes) {
        throw "The saved copy does not hold the renamed entries: $($names -join ', ')"
    }
    if ((Get-FileHash -LiteralPath $fixture).Hash -cne $originalHash) { throw 'Save As changed the source ZIP.' }
    $copyHash = (Get-FileHash -LiteralPath $copy).Hash
    Add-Step 'save as' @('Ctrl+Shift+S', 'Tab until File name', 'Ctrl+A', 'type path', 'Enter') ([ordered]@{
        dialog = 'Save ZIP As'; path = $entered; title = $copyTitle; independent_reader = 'Python zipfile'
        entries = $names; crc_checked = $true; source_unchanged = $true })
    Save-Frame $workspace '06-saved-copy'

    $report.stage = 'extract all from the Archive menu'
    Press 'Alt+A'
    $null = Wait-For 'the native Archive menu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Extract all') }
    Move-MenuTo $app.Id 'Extract all'
    $menus = [ArcForgeDesktop]::Popups($app.Id)
    Save-Frame $workspace '07-extract-menu'
    Press 'Enter'
    $null = Wait-For 'destination review beside the list' { Find-Named $workspace 'Browse…' }
    $null = Move-FocusTo $app.Id @('Browse') -Maximum 80
    Press 'Space'
    $panel = Complete-FolderDialog 'Choose a folder for extraction' $destination '08-extraction-folder'
    Add-Step 'extract menu and folder' @('Alt+A', 'Down until Extract all', 'Enter', 'Tab until Browse', 'Space',
        'Tab until Folder', 'Ctrl+A', 'type path', 'Enter') ([ordered]@{ popups = $menus; path = $panel.path; route = $panel.route })

    $report.stage = 'extraction options by keyboard'
    # Browse returns to the same draft, keeping the list in view.
    $null = Wait-For 'simple extraction sheet' {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        $foreground -eq $workspace -and (Find-Named $workspace 'More options')
    } 20
    $null = Move-FocusTo $app.Id @('More options') -Maximum 30
    Press 'Space'
    $options = Wait-For 'the extraction options with Continue' {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        if ($foreground -ne $workspace -and [ArcForgeDesktop]::ProcessOf($foreground) -eq $app.Id -and
            [ArcForgeDesktop]::Owner($foreground) -eq $workspace -and (Find-Named $foreground 'Continue…')) {
            [ordered]@{ kind = 'native dialog'; handle = $foreground }
        } elseif ($foreground -eq $workspace -and (Find-Named $workspace 'Continue…')) {
            [ordered]@{ kind = 'drawn window'; handle = $workspace }
        }
    } 20
    $optionsFocus = Describe-Element (Get-Focused $app.Id)
    $trail = Move-FocusTo $app.Id @('Continue') -Maximum 80
    Save-Frame $workspace '09-extraction-options'
    Press 'Enter'
    Add-Step 'extraction options' @('Tab until Continue…', 'Enter') ([ordered]@{
        window = $options.kind; title = [ArcForgeDesktop]::Title($options.handle)
        class = [ArcForgeDesktop]::ClassOf($options.handle); focused_on_open = $optionsFocus; focus_trail = $trail })

    $report.stage = 'confirm extraction'
    $confirm = Wait-AlertWith 'Extract' 'Extract archive entries'
    $trail = Move-FocusTo $app.Id @('Extract') -Maximum 10
    Save-Frame $workspace '10-extract-confirmation'
    Press 'Enter'
    $written = Wait-For 'the extracted files with the saved bytes' {
        $found = @(Get-ChildItem -LiteralPath $destination -Recurse -File)
        $byName = @{}
        foreach ($file in $found) { $byName[$file.Name] = [IO.File]::ReadAllText($file.FullName) }
        if ($found.Count -eq 2 -and $byName['Guide.txt'] -ceq $guide -and $byName['Notes renamed.txt'] -ceq $notes) {
            @($found | ForEach-Object { [IO.Path]::GetRelativePath($destination, $_.FullName) })
        }
    } 30
    $report.stage = 'dismiss the extraction report'
    $done = Wait-AlertWith 'Done' 'Extraction complete'
    $reportTrail = Move-FocusTo $app.Id @('Done') -Maximum 10
    Save-Frame $workspace '11-extraction-complete'
    Press 'Enter'
    $null = Wait-For 'the workspace focused after the report' { Title-Is $copyTitle }
    Add-Step 'extract' @('Tab until Extract', 'Enter', 'Tab until Done', 'Enter') ([ordered]@{
        confirmation_focus_trail = $trail; written = $written; report_focus_trail = $reportTrail })

    # The column headers are not Tab stops (#703), so the keyboard sorts
    # from View > Sort by in the native menu.
    $report.stage = 'sort by size from the View menu'
    $sort = [ordered]@{ rows_before = @(Get-RowOrder) }
    try {
        Press 'Alt+V'
        $null = Wait-For 'the native View menu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Sort by') }
        $sort.view_menu = [ArcForgeDesktop]::Popups($app.Id)
        Move-MenuTo $app.Id 'Sort by'
        Press 'Right'
        $null = Wait-For 'the Sort by submenu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Archive order') }
        Move-MenuTo $app.Id 'Size'
        $sort.popups = [ArcForgeDesktop]::Popups($app.Id)
        Save-Frame $workspace '11-sort-by-size-menu'
        Press 'Enter'
        # Notes renamed.txt (26 bytes) comes before Guide.txt (36 bytes).
        $null = Wait-For 'the rows in size order' {
            $names = @(Get-RowOrder)
            $names.Count -eq 2 -and (Test-RowName $names[0] 'Notes renamed.txt') -and (Test-RowName $names[1] 'Guide.txt')
        } 8
        $sort.rows_after = @(Get-RowOrder)
        $sort.reordered = $true
        Save-Frame $workspace '11-sorted-by-size'
    } catch {
        $sort.error = $_.Exception.GetBaseException().Message
        $sort.rows_after = @(Get-RowOrder)
        $sort.popups_on_error = [ArcForgeDesktop]::Popups($app.Id)
        for ($i = 0; $i -lt 3 -and [ArcForgeDesktop]::Popups($app.Id).Count; $i++) {
            Press 'Escape'
            Start-Sleep -Milliseconds 200
        }
    }
    Add-Step 'sort by size' @('Alt+V', 'Down until Sort by', 'Right', 'Down until Size', 'Enter') $sort
    if ($sort.Contains('error')) { throw "View > Sort by > Size failed: $($sort.error)" }

    # Columns is the view, Visible columns its neighbor with the list's
    # columns (#708). Inspector tab opens a page without Tab (#705).
    $report.stage = 'inspector tab from the View menu'
    Press 'Alt+V'
    $null = Wait-For 'the native View menu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Sort by') }
    $labels = [ArcForgeDesktop]::PopupLabels($app.Id)
    foreach ($label in 'Columns', 'Visible columns', 'Inspector tab') {
        $count = @($labels | Where-Object { $_ -ceq $label }).Count
        if ($count -ne 1) { throw "The View menu has $count items titled $label. Items: $($labels -join ', ')" }
    }
    Move-MenuTo $app.Id 'Inspector tab'
    Press 'Right'
    $null = Wait-For 'the Inspector tab submenu' {
        -not @('Preview', 'Info', 'Hex' | Where-Object { -not [ArcForgeDesktop]::PopupContains($app.Id, $_) }).Count
    }
    Move-MenuTo $app.Id 'Info'
    $menus = [ArcForgeDesktop]::Popups($app.Id)
    Save-Frame $workspace '12-inspector-tab-menu'
    Press 'Enter'
    $null = Wait-For 'the Inspector Info tab' {
        $tab = Find-Typed $workspace 'Info' ([System.Windows.Automation.ControlType]::TabItem)
        $tab -and (Describe-Element $tab).selected
    }
    Add-Step 'inspector tab' @('Alt+V', 'Down until Inspector tab', 'Right', 'Down until Info', 'Enter') ([ordered]@{
        view_menu = $labels; popups = $menus; info_selected = $true })

    # A UI Automation client can focus an archive row, which selects it (#712).
    $report.stage = 'focus a row through UI Automation'
    if (Test-Selected $workspace 'Guide.txt') { throw 'Guide.txt is selected before the focus request.' }
    (Find-Row $workspace 'Guide.txt').SetFocus()
    $row = Wait-For 'Guide.txt focused and selected' {
        $item = Describe-Element (Get-Focused $app.Id)
        if ($item -and (Test-RowName $item.name 'Guide.txt') -and $item.selected) { $item }
    }
    Add-Step 'focus a row' @('UI Automation SetFocus on Guide.txt') ([ordered]@{ focused = $row })

    # With both rows selected, the one a client focuses gets the keyboard and
    # both stay selected. The arrow keys go on from it (#733).
    $report.stage = 'focus a row of a larger selection'
    Press 'Ctrl+A'
    $null = Wait-For 'both rows selected' { (Test-Selected $workspace 'Guide.txt') -and (Test-Selected $workspace 'Notes renamed.txt') }
    $several = [Collections.Generic.List[object]]::new()
    foreach ($name in 'Notes renamed.txt', 'Guide.txt', 'Notes renamed.txt') {
        (Find-Row $workspace $name).SetFocus()
        Start-Sleep -Milliseconds 600
        $seen = [ordered]@{ requested = $name; focused = Describe-Element (Get-Focused $app.Id)
            selected_rows = @(Get-Rows $workspace | Where-Object { (Describe-Element $_).selected } | ForEach-Object { $_.Current.Name }) }
        $several.Add($seen)
        if (-not $seen.focused -or -not (Test-RowName $seen.focused.name $name)) {
            $report.problems.Add("With both rows selected, a focus request on $name left the focus on $(if ($seen.focused) { $seen.focused.name } else { 'no element' }).")
        }
        if ($seen.selected_rows.Count -ne 2) {
            $report.problems.Add("With both rows selected, a focus request on $name left $($seen.selected_rows.Count) selected: $($seen.selected_rows -join ', ').")
        }
    }
    Save-Frame $workspace '12-several-selected'
    Press 'Down'
    $next = Wait-For 'only Guide.txt selected after Down' {
        $item = Describe-Element (Get-Focused $app.Id)
        if ($item -and (Test-RowName $item.name 'Guide.txt') -and $item.selected -and -not (Test-Selected $workspace 'Notes renamed.txt')) { $item }
    }
    Add-Step 'focus a row of a larger selection' @('Ctrl+A', 'UI Automation SetFocus on Notes renamed.txt, Guide.txt, Notes renamed.txt',
        'Down') ([ordered]@{ requests = $several; after_down = $next })

    # The menu headings are not Tab stops (#710), but F10 and a UI Automation
    # client still focus them, and the arrow keys move between them.
    $report.stage = 'menu bar with F10'
    # A wrong heading is a problem of its own: the check records it and goes
    # on, so the Files tree is still replayed.
    $headings = [Collections.Generic.List[object]]::new()
    # A second F10 hides the headings and restores the original list focus.
    # Check that return explicitly before traversing the headings again.
    foreach ($move in @(@('F10', 'File'), @('Right', 'Edit'), @('F10', 'Guide.txt'),
                        @('F10', 'File'), @('Left', 'Help'), @('', 'Go'), @('F10', 'Guide.txt'), @('F10', 'File'))) {
        if ($move[0]) { Press $move[0] } else {
            $heading = Wait-For 'visible Go heading' {
                Find-Typed $workspace 'Go' ([System.Windows.Automation.ControlType]::Button)
            }
            $heading.SetFocus()
        }
        if ($move[1] -eq 'Guide.txt') {
            $reached = Wait-For 'F10 returns from the headings to Guide.txt' {
                $item = Describe-Element (Get-Focused $app.Id)
                if ($item -and (Test-RowName $item.name 'Guide.txt') -and $item.selected -and
                    -not (Find-Typed $workspace 'File' ([System.Windows.Automation.ControlType]::Button))) { $item }
            }
            $headings.Add([ordered]@{ keys = 'F10'; expected = 'Guide.txt'; reached = $reached })
            continue
        }
        $pressed = if ($move[0]) { $move[0] } else { "UI Automation SetFocus on $($move[1])" }
        $reached = try { Wait-Heading $move[1] } catch { Describe-Element (Get-Focused $app.Id) }
        $headings.Add([ordered]@{ keys = $pressed; expected = $move[1]; reached = $reached })
        if ($move[0] -eq 'Right') {
            # Check the transition off Help while F10 has exposed the headings.
            # The later Files check exercises a different target in the toolbar.
            Save-Frame $workspace '12-menu-bar'
            $heading = (Find-Typed $workspace 'Help' ([System.Windows.Automation.ControlType]::Button)).Current.BoundingRectangle
            $helpHighlight = Get-HighlightAfter 'Help' @([int]($heading.Right + 20), [int]($heading.Y + $heading.Height / 2))
            Move-PointerAside $workspace
            $null = Wait-Heading 'Edit'
        }
        if (-not $reached -or $reached.name -cne $move[1]) {
            $where = if ($reached) { "$($reached.control_type) $($reached.name)" } else { 'no element' }
            $report.problems.Add("Menu bar: $pressed reached $where, not the heading $($move[1]).")
        }
    }
    # Down opens the menu of the heading, and the archive list keeps its row.
    Press 'Down'
    $fileMenu = try {
        Wait-For 'the File menu after Down' { if ([ArcForgeDesktop]::PopupContains($app.Id, 'Open archive')) { [ArcForgeDesktop]::Popups($app.Id) } } 5
    } catch { $null }
    if ($fileMenu) {
        Press 'Escape'
        $null = Wait-For 'the File menu closed' { -not [ArcForgeDesktop]::Popups($app.Id).Count }
    } else { $report.problems.Add('Menu bar: Down on File did not open the File menu.') }
    Start-Sleep -Milliseconds 300
    $afterMenu = Describe-Element (Get-Focused $app.Id)
    Save-Frame $workspace '12-menu-closed'
    if ($fileMenu -and (-not $afterMenu -or -not (Test-RowName $afterMenu.name 'Guide.txt') -or
        (Find-Typed $workspace 'File' ([System.Windows.Automation.ControlType]::Button)))) {
        $where = if ($afterMenu) { "$($afterMenu.control_type) $($afterMenu.name)" } else { 'no element' }
        $report.problems.Add("Menu bar: Escape did not hide the headings and return to Guide.txt. Focus reached $where.")
    }
    if (-not (Test-Selected $workspace 'Guide.txt')) { $report.problems.Add('Menu bar: Down on File moved the selection in the archive list.') }
    Add-Step 'menu bar' @('F10', 'Right', 'F10', 'F10', 'Left', 'UI Automation SetFocus on Go', 'F10', 'F10', 'Down', 'Escape') ([ordered]@{
        focused = $headings; file_menu = $fileMenu; focused_after_escape = $afterMenu })

    # Alt with a letter opens each menu (#729).
    $report.stage = 'menu access keys'
    $access = [ordered]@{}
    foreach ($menu in @(@('Alt+F', 'Open archive'), @('Alt+E', 'Select all'), @('Alt+V', 'Sort by'),
            @('Alt+G', 'Enclosing folder'), @('Alt+A', 'Test archive'), @('Alt+H', 'Find a command'))) {
        Press $menu[0]
        $seen = try {
            Wait-For "the menu with $($menu[1])" { if ([ArcForgeDesktop]::PopupContains($app.Id, $menu[1])) { [ArcForgeDesktop]::Popups($app.Id) } } 5
        } catch { $null }
        $access[$menu[0]] = $seen
        if (-not $seen) { $report.problems.Add("$($menu[0]) did not open the menu with $($menu[1]).") }
        for ($i = 0; $i -lt 3 -and [ArcForgeDesktop]::Popups($app.Id).Count; $i++) {
            Press 'Escape'
            Start-Sleep -Milliseconds 250
        }
    }
    Add-Step 'menu access keys' @('Alt+F', 'Alt+E', 'Alt+V', 'Alt+G', 'Alt+A', 'Alt+H', 'Escape after each') ([ordered]@{ menus = $access })

    # The Files pane is one Tab stop, a tree as in File Explorer (#707).
    $report.stage = 'walk the Files tree'
    $tree = [ordered]@{}
    $reached = Move-FocusToList $app.Id 'files' -Maximum 40
    $tree.trail = $reached.trail
    $tree.stop = Wait-FilesItem 'Downloads'
    if ($tree.stop.control_type -ne 'TreeItem' -or -not $tree.stop.selected) { throw 'Tab did not enter the Files tree at the selected folder.' }
    # Test F10 from a focused tree before opening a document from it. Keep
    # reporting the remaining checks even if the native heading is missing.
    Press 'F10'
    Start-Sleep -Milliseconds 600
    $tree.heading = Describe-Element (Get-Focused $app.Id)
    if ($tree.heading -and $tree.heading.name -ceq 'File' -and $tree.heading.control_type -eq 'Button') {
        Press 'F10'
        $tree.returned = Wait-FilesItem 'Downloads'
    } else {
        $report.problems.Add('F10 did not reach File from the Downloads tree item.')
        Save-Frame $workspace '13-files-f10'
    }
    Press 'Home'
    $tree.home = Wait-FilesItem 'Downloads' 'Collapsed'
    Press 'End'
    $tree.end = Wait-For 'the last Files item' {
        $item = Get-FocusedFilesItem $app.Id
        if ($item -and $item.position_in_set -eq $item.size_of_set) { $item }
    }
    if ($tree.home.position_in_set -ne 1 -or $tree.home.level -ne 1) { throw 'Home did not reach the first Files item at level 1.' }
    Press 'Home'
    $null = Wait-FilesItem 'Downloads' 'Collapsed'
    Press 'Down'
    $tree.desktop = Wait-FilesItem 'Desktop' 'Collapsed'
    if (-not $tree.desktop.selected -or $tree.desktop.position_in_set -ne 2) {
        throw 'Down did not select Desktop immediately after Downloads.'
    }
    # Moving selects a folder and opens nothing.
    Press 'Down'
    $tree.moved = Wait-FilesItem 'Documents' 'Collapsed'
    if (-not $tree.moved.selected -or $tree.moved.size_of_set -ne $tree.home.size_of_set) {
        throw 'Moving to Documents did not only select it.'
    }
    $tree.raw_folder = Get-FilesRaw $workspace $app.Id
    foreach ($problem in Test-FilesRaw $tree.raw_folder 'Documents') { $report.problems.Add("Files, on a folder: $problem") }
    Save-Frame $workspace '13-files-folder'
    Press 'Right'
    $tree.opened = Wait-For 'Documents open with its folders' {
        $item = Get-FocusedFilesItem $app.Id
        if ($item -and (Test-RowName $item.name 'Documents') -and $item.expand_state -ceq 'Expanded' -and
            $item.size_of_set -gt $tree.moved.size_of_set) { $item }
    }
    Press 'Right'
    $tree.child = Wait-For 'the first item in Documents' {
        $item = Get-FocusedFilesItem $app.Id
        if ($item -and $item.level -eq 2) { $item }
    }
    Move-FilesTo 'ArcForge replay'
    $closed = Wait-FilesItem 'ArcForge replay' 'Collapsed'
    Press 'Enter'
    $tree.entered = Wait-For 'ArcForge replay open with its items' {
        $item = Get-FocusedFilesItem $app.Id
        if ($item -and (Test-RowName $item.name 'ArcForge replay') -and $item.expand_state -ceq 'Expanded' -and
            $item.size_of_set -eq $closed.size_of_set + 2) { $item }
    }
    Move-FilesTo 'Files pane.zip'
    $tree.archive = Wait-FilesItem 'Files pane.zip'
    if ($tree.archive.control_type -ne 'TreeItem' -or $tree.archive.level -ne 3) { throw 'The archive is not a tree item at level 3.' }
    $tree.raw_archive = Get-FilesRaw $workspace $app.Id
    foreach ($problem in @(Test-FilesRaw $tree.raw_archive 'Files pane.zip') + @(Test-OpenMark $tree.raw_archive '')) {
        $report.problems.Add("Files, on an archive: $problem")
    }
    Save-Frame $workspace '13-files-tree'
    Press 'Shift+F10'
    $null = Wait-For 'the menu of the archive item' { [ArcForgeDesktop]::PopupContains($app.Id, 'Open archive') }
    $tree.item_menu = [ArcForgeDesktop]::Popups($app.Id)
    Save-Frame $workspace '13-files-item-menu'
    Press 'Escape'
    $null = Wait-For 'the item menu closed' { -not [ArcForgeDesktop]::Popups($app.Id).Count }
    $null = Wait-FilesItem 'Files pane.zip'
    # TrackPopupMenuEx owns the Shift+F10 release. The next F10 must still
    # be a fresh press, with focus returning to the same file afterwards.
    Press 'F10'
    $tree.after_context = Wait-Heading 'File'
    Save-Frame $workspace '13-heading-after-context'
    Press 'F10'
    $tree.restored_item = Wait-FilesItem 'Files pane.zip'
    Press 'Left'
    $tree.parent = Wait-FilesItem 'ArcForge replay' 'Expanded'
    Press 'Left'
    $tree.closed = Wait-FilesItem 'ArcForge replay' 'Collapsed'
    Press 'Left'
    $tree.root = Wait-FilesItem 'Documents' 'Expanded'
    if ([ArcForgeDesktop]::Title($workspace) -cne $copyTitle) { throw 'Moving in the Files tree changed the open archive.' }
    Move-FilesTo 'ArcForge replay'
    Press 'Right'
    $null = Wait-FilesItem 'ArcForge replay' 'Expanded'
    $null = Wait-For 'the items of ArcForge replay' {
        (Get-FocusedFilesItem $app.Id).size_of_set -eq $closed.size_of_set + 2
    }
    Move-FilesTo 'Files pane.zip'
    Press 'Enter'
    $null = Wait-For 'the archive opened from the Files tree' {
        (Title-Is 'Files pane.zip - ArcForge') -and (Find-Row $workspace 'From Files.txt')
    }
    $tree.raw_opened = Get-FilesRaw $workspace $app.Id
    foreach ($problem in @(Test-FilesRaw $tree.raw_opened 'Files pane.zip') + @(Test-OpenMark $tree.raw_opened 'Files pane.zip')) {
        $report.problems.Add("Files, archive opened: $problem")
    }
    Save-Frame $workspace '13-files-opened'
    # The open archive keeps its mark, but only the keyboard's item is selected.
    Press 'Up'
    $null = Wait-FilesItem 'Inner'
    $tree.raw_moved_on = Get-FilesRaw $workspace $app.Id
    foreach ($problem in @(Test-FilesRaw $tree.raw_moved_on 'Inner') + @(Test-OpenMark $tree.raw_moved_on 'Files pane.zip')) {
        $report.problems.Add("Files, moved off the open archive: $problem")
    }
    Save-Frame $workspace '13-files-moved-on'
    Add-Step 'files tree' @('Tab until the Files tree', 'F10', 'F10 to restore Downloads', 'Home', 'End', 'Home', 'Down', 'Right', 'Right',
        'Down until ArcForge replay', 'Enter', 'Down until Files pane.zip', 'Shift+F10', 'Escape', 'F10', 'F10', 'Left', 'Left', 'Left',
        'Down until ArcForge replay', 'Right', 'Down until Files pane.zip', 'Enter', 'Up') $tree

    # Unpin, Rename and Move work on a selected pinned folder only (#727).
    $report.stage = 'pin folders'
    # Closed, the folder leaves room for the pinned ones.
    Press 'Left'
    $null = Wait-FilesItem 'ArcForge replay' 'Expanded'
    Press 'Left'
    $null = Wait-FilesItem 'ArcForge replay' 'Collapsed'
    $reason = 'Select a pinned folder first.'
    $off = [ordered]@{ commands = @(Get-FilesCommands $workspace); reason_in = [ordered]@{}; tooltips = [ordered]@{} }
    foreach ($problem in Test-FilesCommands $off.commands @() $true) { $report.problems.Add("A folder that is not pinned is selected: $problem") }
    foreach ($command in $off.commands) {
        $off.reason_in[$command.name] = @(if ($command.full_description -ceq $reason) { 'FullDescription' }
            if ($command.help_text -ceq $reason) { 'HelpText' })
    }
    # A pointer user reads the reason in the tooltip of the disabled button.
    foreach ($name in 'Unpin Folder', 'Rename Pinned Folder', 'Move Location Up', 'Move Location Down') {
        $rect = (Find-Typed $workspace $name ([System.Windows.Automation.ControlType]::Button)).Current.BoundingRectangle
        [ArcForgeDesktop]::MovePointer([int]($rect.X + $rect.Width / 2), [int]($rect.Y + $rect.Height / 2))
        $tip = try {
            Wait-For "the tooltip of $name" {
                $texts = @(Find-NamesContaining $workspace $reason)
                if (@($texts | Where-Object { $_.Contains($name) }).Count) { $texts }
            } 5
        } catch { @(Find-NamesContaining $workspace $name) }
        $off.tooltips[$name] = @($tip)
        if (-not @($tip | Where-Object { $_.Contains($name) -and $_.Contains($reason) }).Count) {
            $report.problems.Add("The tooltip of $name does not say to select a pinned folder. Texts: $(@($tip) -join ' / ').")
        }
        if ($name -eq 'Unpin Folder') { Save-Frame $workspace '13-unpin-reason' }
    }
    # In one step to the title bar, over no other control: the tooltip must
    # close there as well as over the list (#745).
    $corner = [ArcForgeDesktop]::Origin($workspace)
    $caption = @(($corner[0] + 300), ($corner[1] + 16))
    [ArcForgeDesktop]::MovePointer($caption[0], $caption[1])
    $closed = try {
        Wait-For 'the tooltip closed over the title bar' { -not @(Find-NamesContaining $workspace $reason).Count } 5
    } catch { $false }
    $off.title_bar = [ordered]@{ point = $caption; hit_test = [ArcForgeDesktop]::HitTest($workspace, $caption[0], $caption[1])
        tooltip_closed = [bool]$closed; texts = @(Find-NamesContaining $workspace $reason) }
    if (-not $closed) {
        $report.problems.Add('#745: the tooltip of Move Location Down stays after the pointer left it for the title bar.')
        Save-Frame $workspace '13-tooltip-title-bar'
    }
    Move-PointerAside $workspace
    $null = Wait-For 'the tooltip closed over the list' { -not @(Find-NamesContaining $workspace $reason).Count }
    $off.highlights = @(
        $helpHighlight
        (Get-HighlightAfter 'Add files' @(($corner[0] + $report.frame_pixels[0] - 115), ($corner[1] + 16)))
    )
    Move-PointerAside $workspace
    Start-Sleep -Milliseconds 800
    Add-Step 'folder that is not pinned' @('Left', 'Left', 'pointer over the four buttons, then straight to the title bar',
        'pointer from Help to the title bar', 'pointer from Add files to Minimize') $off
    $pins = [ordered]@{}
    $pins.trail = Move-FocusTo $app.Id @('Pin Folder to Sidebar') -Chord 'Shift+Tab' -Maximum 6
    # Enter presses this button, Alt+Enter does not (#729).
    $pins.alt_enter = Test-NoEffect 'Alt+Enter'
    $pins.first_panel = Add-Pin $filesFolder '13-pin-folder'
    $pins.on_one_pin = @(Get-FilesCommands $workspace)
    foreach ($problem in Test-FilesCommands $pins.on_one_pin @('Unpin Folder', 'Rename Pinned Folder')) {
        $report.problems.Add("The only pinned folder is selected: $problem")
    }
    $null = Move-FocusTo $app.Id @('Pin Folder to Sidebar') -Maximum 60
    $pins.second_panel = Add-Pin (Join-Path $filesFolder 'Inner') ''
    $pins.on_last_pin = @(Get-FilesCommands $workspace)
    foreach ($problem in Test-FilesCommands $pins.on_last_pin @('Unpin Folder', 'Rename Pinned Folder', 'Move Location Up')) {
        $report.problems.Add("The second of two pinned folders is selected: $problem")
    }
    Save-Frame $workspace '13-pinned-folders'
    $pins.stop = (Move-FocusToList $app.Id 'files' -Maximum 60).stop
    Press 'Home'
    $null = Wait-FilesItem 'Downloads'
    Move-FilesTo 'ArcForge replay'
    Press 'Right'
    $null = Wait-For 'the archive in ArcForge replay' {
        @(Get-FilesItems $workspace | Where-Object { Test-RowName $_.Current.Name 'Files pane.zip' }).Count
    }
    Move-FilesTo 'Files pane.zip'
    Start-Sleep -Milliseconds 300
    $pins.on_archive = @(Get-FilesCommands $workspace)
    foreach ($problem in Test-FilesCommands $pins.on_archive @() $true) { $report.problems.Add("An archive is selected, with folders pinned: $problem") }
    Save-Frame $workspace '13-archive-with-pins'
    Add-Step 'pin folders' @('Shift+Tab until Pin Folder to Sidebar', 'Alt+Enter', 'Enter', 'choose ArcForge replay',
        'Tab until Pin Folder to Sidebar', 'Enter', 'choose Inner', 'Tab until the Files tree', 'Home',
        'Down until ArcForge replay', 'Right', 'Down until Files pane.zip') $pins

    # Escape in Search Files goes to the tree, at the item it was on (#728).
    $report.stage = 'leave Search Files with Escape'
    Press 'Ctrl+Shift+F'
    $field = Wait-For 'the focused Search Files field' {
        $item = Describe-Element (Get-Focused $app.Id)
        if ($item -and $item.control_type -eq 'Edit' -and $item.name -ceq 'Search Files') { $item }
    }
    Press 'Escape'
    Start-Sleep -Milliseconds 500
    $afterField = Get-FocusedFilesItem $app.Id
    if (-not $afterField -or -not (Test-RowName $afterField.name 'Files pane.zip')) {
        $where = Describe-Element (Get-Focused $app.Id)
        $report.problems.Add("Escape in Search Files: the focus is on $(if ($where) { "$($where.control_type) $($where.name)" } else { 'no element' }), not on Files pane.zip.")
    }
    Add-Step 'leave search files' @('Ctrl+Shift+F', 'Escape') ([ordered]@{ field = $field; after_escape = $afterField })

    # Alt with the arrow keys goes through the history and to the enclosing
    # folder (#729).
    $report.stage = 'history with Alt and the arrow keys'
    $history = [Collections.Generic.List[object]]::new()
    $null = Select-ArchiveRow $app.Id 'Folder'
    foreach ($move in @(@('Enter', 'Inside.txt', 'From Files.txt'), @('Alt+Up', 'From Files.txt', 'Inside.txt'),
            @('Alt+Left', 'Inside.txt', 'From Files.txt'), @('Alt+Right', 'From Files.txt', 'Inside.txt'))) {
        Press $move[0]
        $arrived = try {
            Wait-For "$($move[1]) after $($move[0])" { (Find-Row $workspace $move[1]) -and -not (Find-Row $workspace $move[2]) } 6
        } catch { $false }
        if ($arrived) {
            Save-Frame $workspace ('13-history-' + ($move[0] -replace '\+', '-').ToLowerInvariant())
        }
        $history.Add([ordered]@{ keys = $move[0]; rows = @(Get-RowOrder) })
        if (-not $arrived) { $report.problems.Add("$($move[0]) did not show $($move[1]). Rows: $(@(Get-RowOrder) -join ', ').") }
    }
    Add-Step 'history' @('Tab until the archive list', 'Enter on Folder', 'Alt+Up', 'Alt+Left', 'Alt+Right') ([ordered]@{ moves = $history })

    # B13. The open ZIP has From Files.txt. The disk tree contains
    # Inner and Files pane.zip. There is deliberately no shared match.
    $report.stage = 'keep the Files and archive searches independent'
    function Get-DiskLabels {
        @(Get-FilesItems $workspace | ForEach-Object { $_.Current.Name })
    }
    function Wait-Search([string]$Name, [string]$Query) {
        Wait-For "$Name with the text '$Query'" {
            $edit = Get-Focused $app.Id
            if ($edit -and $edit.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit -and
                    $edit.Current.Name -ceq $Name -and (Get-ElementValue $edit) -ceq $Query) {
                Describe-Element $edit
            }
        }
    }
    $both = [ordered]@{ before = @(Get-DiskLabels) }
    if (-not ($both.before -match '^Files pane[.]zip(, |$)')) { throw 'The ZIP was not visible before filtering.' }
    Press 'Ctrl+F'
    $null = Wait-Search 'Search archive' ''
    [ArcForgeDesktop]::TypeText($app.Id, 'from')
    $both.archive = Wait-Search 'Search archive' 'from'
    $null = Wait-For 'archive filtered to From Files.txt' {
        (Find-Row $workspace 'From Files.txt') -and -not (Find-Row $workspace 'Folder')
    }
    Press 'Ctrl+Shift+F'
    $null = Wait-Search 'Search Files' ''
    [ArcForgeDesktop]::TypeText($app.Id, 'inner')
    $both.disk = Wait-Search 'Search Files' 'inner'
    $null = Wait-For 'hide the ZIP on disk, keep its matching member in the archive' {
        $items = @(Get-DiskLabels)
        ($items -match '^Inner(, |$)') -and -not ($items -match '^Files pane[.]zip(, |$)') -and
            (Find-Row $workspace 'From Files.txt') -and -not (Find-Row $workspace 'Folder')
    }
    $both.filtered = @(Get-DiskLabels)
    $both.rows = @(Get-RowOrder)
    Save-Frame $workspace '13-files-query'
    Press 'Ctrl+F'
    $both.returned_archive = Wait-Search 'Search archive' 'from'
    Save-Frame $workspace '13-archive-query'
    Press 'Ctrl+Shift+F'
    $both.returned_disk = Wait-Search 'Search Files' 'inner'
    Press 'Ctrl+A'
    Press 'Backspace'
    $null = Wait-Search 'Search Files' ''
    $null = Wait-For 'restore the expanded path, leave the archive filtered' {
        (@(Get-DiskLabels) -match '^Files pane[.]zip(, |$)') -and
            (Find-Row $workspace 'From Files.txt') -and -not (Find-Row $workspace 'Folder')
    }
    $both.cleared = @(Get-DiskLabels)
    Save-Frame $workspace '13-files-restored'
    Press 'Ctrl+F'
    $null = Wait-Search 'Search archive' 'from'
    Press 'Ctrl+A'
    Press 'Backspace'
    $null = Wait-For 'both archive rows' { (Find-Row $workspace 'From Files.txt') -and (Find-Row $workspace 'Folder') }
    Press 'Escape'
    $both.restored = @(Get-RowOrder)
    $both.source = (Get-FileHash -LiteralPath (Join-Path $filesFolder 'Files pane.zip')).Hash
    if ($both.source -ne $filesOriginal) { throw 'Browsing changed the archive.' }
    Save-Frame $workspace '13-both-restored'
    Add-Step 'independent searches' @('Ctrl+F', 'from', 'Ctrl+Shift+F', 'inner', 'Ctrl+F', 'Ctrl+Shift+F',
        'Ctrl+A', 'Backspace', 'Ctrl+F', 'Ctrl+A', 'Backspace', 'Escape') $both

    # B24. Two visits to root enclose the visit to Folder. Choosing the
    # first root must allow Forward to go into Folder, then leave it again.
    $report.stage = 'choose a visit from the native Back menu'
    function Open-HistoryList([string]$Name, [bool]$Capture) {
        $button = Wait-For "$Name button" {
            $candidate = Find-Typed $workspace $Name ([System.Windows.Automation.ControlType]::Button)
            if ($candidate -and $candidate.Current.IsEnabled) { $candidate }
        }
        $button.SetFocus()
        $null = Wait-For "keyboard focus on $Name" {
            $focus = Get-Focused $app.Id
            $focus -and $focus.Current.Name -ceq $Name -and $focus.Current.HasKeyboardFocus
        }
        Press 'Shift+F10'
        $null = Wait-For "both visits in the $Name menu" {
            [ArcForgeDesktop]::PopupContains($app.Id, 'Folder') -and
                [ArcForgeDesktop]::PopupContains($app.Id, 'Files pane.zip')
        }
        $labels = [ArcForgeDesktop]::PopupLabels($app.Id)
        if ($labels.Count -ne 2 -or $labels[0] -cne 'Folder' -or $labels[1] -cne 'Files pane.zip') {
            throw "$Name list in unexpected order: $($labels -join ', ')"
        }
        Start-Sleep -Milliseconds 250
        if ($Capture) { Save-Frame $workspace "13-visits-$Name" }
        $labels
    }
    $visits = [ordered]@{ back = @(Open-HistoryList 'Back' $true) }
    Press 'Escape'
    $null = Wait-For 'Back dismissed without changing the root' {
        -not [ArcForgeDesktop]::Popups($app.Id).Count -and (Find-Row $workspace 'From Files.txt')
    }
    $visits.after_escape = @(Get-RowOrder)
    $null = Open-HistoryList 'Back' $false
    Move-MenuTo $app.Id 'Files pane.zip' -Maximum 3
    $null = Wait-For 'first visit to root' { [ArcForgeDesktop]::PopupHighlighted($app.Id, 'Files pane.zip') }
    Save-Frame $workspace '13-visits-first-root'
    Press 'Enter'
    $null = Wait-For 'earlier root selected' {
        -not [ArcForgeDesktop]::Popups($app.Id).Count -and (Find-Row $workspace 'From Files.txt') -and
            (Find-Typed $workspace 'Forward' ([System.Windows.Automation.ControlType]::Button)).Current.IsEnabled
    }
    $visits.forward = @(Open-HistoryList 'Forward' $true)
    Move-MenuTo $app.Id 'Folder' -Maximum 3
    $null = Wait-For 'earlier visit to Folder' { [ArcForgeDesktop]::PopupHighlighted($app.Id, 'Folder') }
    Press 'Enter'
    $null = Wait-For 'folder restored through the Forward list' {
        -not [ArcForgeDesktop]::Popups($app.Id).Count -and (Find-Row $workspace 'Inside.txt') -and -not (Find-Row $workspace 'From Files.txt')
    }
    Save-Frame $workspace '13-visits-folder'
    $visits.inside = @(Get-RowOrder)
    Press 'Alt+Right'
    $null = Wait-For 'last visit still reachable' { (Find-Row $workspace 'From Files.txt') -and -not (Find-Row $workspace 'Inside.txt') }
    $visits.after_right = @(Get-RowOrder)
    if ((Get-FileHash -LiteralPath (Join-Path $filesFolder 'Files pane.zip')).Hash -ne $filesOriginal) { throw 'History changed the archive.' }
    Add-Step 'visit a folder from the native history list' @('Back', 'Shift+F10', 'Escape', 'Shift+F10', 'Down to Files pane.zip', 'Enter',
        'Forward', 'Shift+F10', 'Down to Folder', 'Enter', 'Alt+Right') $visits

    $report.stage = 'close with Ctrl+W'
    Press 'Ctrl+W'
    $null = Wait-For 'the empty workspace' {
        (Title-Is 'ArcForge') -and -not (Find-Row $workspace 'From Files.txt')
    }
    if ((Get-FileHash -LiteralPath $fixture).Hash -cne $originalHash) { throw 'The source ZIP changed.' }
    if ((Get-FileHash -LiteralPath $copy).Hash -cne $copyHash) { throw 'The saved copy changed after Save As.' }
    Add-Step 'close' @('Ctrl+W') ([ordered]@{ title = [ArcForgeDesktop]::Title($workspace)
        focused = Describe-Element (Get-Focused $app.Id); source_unchanged = $true; copy_unchanged = $true })
    Save-Frame $workspace '14-closed'
    if ($report.problems.Count) { throw "The replay found $($report.problems.Count) problems: $($report.problems -join ' ')" }
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.GetBaseException().Message
    $report.line = $_.InvocationInfo.ScriptLineNumber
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
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'replay.json') -Encoding utf8
    if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id }
    if ($filesFolder) { Remove-Item -LiteralPath $filesFolder -Recurse -Force -ErrorAction SilentlyContinue }
}
