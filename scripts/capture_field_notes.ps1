# Runs inside check_windows_workspace_scale.ps1's disposable interactive session.
# Use the product EXE, Windows UI Automation and actual keyboard/pointer input.
function Save-FieldNotesWorkspace([string]$Application, [string]$Output, [scriptblock]$ObserveSpeech) {
    $fixture = Join-Path $env:RUNNER_TEMP ("notes-" + [guid]::NewGuid())
    python "$PSScriptRoot/windows_workspace_fixtures.py" $fixture
    if ($LASTEXITCODE) { throw 'Field notes generation failed.' }
    $archive = Join-Path $fixture 'Field notes.zip'
    $hash = (Get-FileHash -LiteralPath $archive).Hash
    $manifest = [ordered]@{
        product = Get-ProductIdentity $Application
        desktop = Get-DesktopIdentity
        input_sha256 = $hash
        frames = [ordered]@{}
    }
    $hiddenSelection = $ObserveSpeech -and $env:ARCFORGE_NARRATOR_SELECTION -eq '1'
    if ($hiddenSelection) { $manifest.selection = [ordered]@{} }
    function Focus-ConflictChoice([string]$Chord, [string]$ControlId) {
        # A visible summary can precede WM_INITDIALOG finishing. With Narrator
        # running, wait for the intended Win32 combo before typing a choice.
        # Retry only the focus mnemonic, never Apply or Extract.
        for ($attemptIndex = 0; $attemptIndex -lt 2; $attemptIndex++) {
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $review) { throw 'Conflict dialog lost focus.' }
            Send-Chord $process.Id $Chord
            for ($tick = 0; $tick -lt 15; $tick++) {
                Start-Sleep -Milliseconds 100
                $focused = Get-Focused $process.Id
                if ($focused -and $focused.Current.HasKeyboardFocus -and
                    [ArcForgeNativeFocus]::FocusedCombo($review, [int]$ControlId)) {
                    $manifest["focus-$attempt-$ControlId-$($manifest.frames.Count)"] = Describe-Element $focused
                    return
                }
            }
        }
        throw "Expected conflict choice $ControlId after $Chord. Focus: $(Describe-Element $focused | ConvertTo-Json -Compress)"
    }
    # The x64 build can run under Windows 11's emulation on an ARM host.
    # Record both identities. Confirm the compiled image matches the target.
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($Application))
    try {
        $reader.BaseStream.Position = 0x3c
        $reader.BaseStream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550) { throw 'Expected a Windows executable.' }
        $machine = $reader.ReadUInt16()
        $target = switch ($machine) {
            0x8664 { 'x86_64-pc-windows-msvc' }
            0xaa64 { 'aarch64-pc-windows-msvc' }
            default { throw "Unexpected Windows image machine $machine." }
        }
        if ($target -ne $env:TARGET) { throw "Built $target for $env:TARGET." }
        $manifest.product.target = $target
    } finally { $reader.Dispose() }
    function Save-Scene([string]$Scene) {
        if ($theme -ne 'dark') {
            $origin = [ArcForgeDesktop]::Origin($window)
            [ArcForgeDesktop]::MovePointer($origin[0] + 450, $origin[1] + 18)
        }
        Start-Sleep -Milliseconds 350
        $manifest.frames[$Scene] = @{
            dpi = [ArcForgeDesktop]::GetDpiForWindow($window)
            pixels = [ArcForgeDesktop]::Capture($window, $process.Id, (Join-Path $Output "$Scene.png"))
        }
        if ($hiddenSelection) {
            $manifest.selection[$Scene] = [ordered]@{
                title = [ArcForgeDesktop]::Title($window)
                focus = Describe-Element (Get-Focused $process.Id)
                images = @(Get-VisibleNames $window @('Alpine lake.png', 'Blue hour.png', 'First light.png', 'Pine valley.png'))
                selected = @(Get-Rows $window | Where-Object { Test-Selected $window $_.Current.Name } |
                    ForEach-Object { $_.Current.Name })
                buttons = @(foreach ($label in @('Extract all', 'Extract 1 file', 'Extract results')) {
                    $button = Find-Typed $window $label ([System.Windows.Automation.ControlType]::Button)
                    if ($button) { @{ name = $label; enabled = $button.Current.IsEnabled } }
                })
            }
        }
        if ($ObserveSpeech) { & $ObserveSpeech $Scene $process.Id }
    }
    function Select-InspectorTab([string]$Label) {
        $element = Wait-For $Label { Find-Named $window $Label } 15
        $bounds = $element.Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($window, ($bounds.Left + $bounds.Width / 2), ($bounds.Top + $bounds.Height / 2))
        Start-Sleep -Milliseconds 500
    }
    # Long paths can push controls past either edge of a short review.
    # Let the keyboard reveal them before measuring the pointer target.
    function Reveal-ReviewControl([string]$Name, $Type) {
        $target = Find-Typed $window $Name $Type
        if (-not (Test-Shown $target)) {
            $null = Move-FocusTo $process.Id @($Name.TrimEnd('…')) -Maximum 90
            Start-Sleep -Milliseconds 400
        }
    }
    function Press-Control([string]$Name) {
        # In a short review the control can start below the fold. Tab
        # reveals it. Verify the visible, enabled button before pressing it.
        $keyboard = $theme -eq 'dark' -and -not $hiddenSelection
        if ($keyboard) {
            $trail = Move-FocusTo $process.Id @($Name.TrimEnd('…')) -Maximum 90
            $manifest.dark_keys.Add(@{ button = $Name; focus = @($trail) })
        }
        if (-not $keyboard -and $Name -in @('More options', 'Fewer options', 'Filters…')) {
            Reveal-ReviewControl $Name ([System.Windows.Automation.ControlType]::Button)
        }
        $control = Wait-For $Name {
            $button = Find-Typed $window $Name ([System.Windows.Automation.ControlType]::Button)
            if ($button -and (Test-Shown $button) -and $button.Current.IsEnabled) { $button }
        }
        if ($keyboard) {
            Send-Chord $process.Id 'Space'
            return
        }
        $bounds = $control.Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($window, ($bounds.Left + $bounds.Width / 2), ($bounds.Top + $bounds.Height / 2))
    }
    function Test-ProjectsDrop {
        $names = @('Alpine lake.png', 'Blue hour.png', 'First light.png')
        $manifest.projects = [ordered]@{}
        function Assert-Originals([int]$Entries) {
            # Include directories so an empty wrapper is also a premature write.
            if (@(Get-ChildItem -LiteralPath $projects -Recurse -Force).Count -ne $Entries) {
                throw 'Unexpected entries under Projects.'
            }
            foreach ($name in $names[0..1]) {
                if ([IO.File]::ReadAllText((Join-Path $projects "Illustrations\$name")) -cne "existing file`n") {
                    throw "Review changed the original $name."
                }
            }
            if ((Get-FileHash -LiteralPath $archive).Hash -cne $hash) { throw 'Input ZIP changed.' }
        }
        function Toggle-Option([string]$Label) {
            Reveal-ReviewControl $Label ([System.Windows.Automation.ControlType]::CheckBox)
            $bounds = Wait-For $Label {
                $item = Find-Typed $window $Label ([System.Windows.Automation.ControlType]::CheckBox)
                if ((Test-Shown $item) -and $item.Current.IsEnabled) { $item.Current.BoundingRectangle }
            }
            [ArcForgeDesktop]::ClickAt($window, ($bounds.Left + 7), ($bounds.Top + $bounds.Height / 2))
        }
        function Confirm-Plan([string]$Stage, [string]$Folder, [switch]$Conflicts) {
            $paths = @($names | ForEach-Object { Join-Path $Folder $_ })
            $labels = Wait-For "three planned paths at $Stage" {
                $visible = @(Find-NamesContaining $window $projects)
                foreach ($path in $paths) {
                    if (-not ($visible | Where-Object { $_ -ceq $path -or $_.StartsWith("$path · ") })) { return }
                }
                if ($Conflicts) {
                    if (-not (Find-Named $window '2 conflicts')) { return }
                } else {
                    $name = if ($Stage -eq 'more') { 'Continue…' } else { 'Extract' }
                    $button = Find-Typed $window $name ([System.Windows.Automation.ControlType]::Button)
                    if (-not (Test-Shown $button) -or -not $button.Current.IsEnabled) { return }
                }
                if (Find-NamesContaining $window '3 files · 7.6 MiB') { $visible }
            } 30
            Assert-Originals 3
            $manifest.projects[$Stage] = @($labels)
            Save-Scene "projects-$Stage"
        }
        $from = (Find-Row $window 'First light.png').Current.BoundingRectangle
        $to = Wait-For 'Projects pin' {
            $item = Get-FilesItems $window | Where-Object { Test-RowName $_.Current.Name 'Projects' } | Select-Object -First 1
            if ($item) { $item.Current.BoundingRectangle }
        }
        [ArcForgeDesktop]::DragWithin($window, ($from.Left + 108), ($from.Top + $from.Height / 2),
            ($to.Left + 70), ($to.Top + $to.Height / 2), $false)
        # The existing Illustrations directory has its own Merge row.
        # The short sample fits only two of the three file paths.
        $all = Wait-For 'two conflicts and the merge row' {
            $link = Find-Named $window 'Show all'
            if ((Test-Shown $link) -and (Find-NamesContaining $window 'Illustrations · Merge') -and
                (Find-Named $window '2 conflicts')) { $link.Current.BoundingRectangle }
        } 30
        Assert-Originals 3
        Save-Scene 'projects-sample'
        [ArcForgeDesktop]::ClickAt($window, ($all.Left + 12), ($all.Top + $all.Height / 2))
        $null = Wait-For 'full list of changes' { Find-Named $window 'Show fewer' }
        Confirm-Plan 'drop' (Join-Path $projects 'Illustrations') -Conflicts
        Toggle-Option 'Create a subfolder'
        $wrapper = Wait-For 'suggested subfolder name' {
            $edit = Find-Typed $window 'Folder name' ([System.Windows.Automation.ControlType]::Edit)
            if ($edit) { Get-ElementValue $edit }
        }
        $wrapped = Join-Path $projects $wrapper
        Confirm-Plan 'nested' (Join-Path $wrapped 'Illustrations')
        Toggle-Option 'Keep folder structure'
        Confirm-Plan 'wrapped' $wrapped
        Press-Control 'More options'
        $null = Wait-For 'expanded plan' { Find-Named $window 'Fewer options' }
        Confirm-Plan 'more' $wrapped
        function Set-FilterEdit([string]$Label, [string]$Value) {
            $rect = Wait-For "$Label name filter" {
                $edit = Find-Typed $window $Label ([System.Windows.Automation.ControlType]::Edit)
                if (Test-Shown $edit) { $edit.Current.BoundingRectangle }
            }
            [ArcForgeDesktop]::ClickAt($window, ($rect.Left + 18), ($rect.Top + $rect.Height / 2))
            Send-Chord $process.Id 'Ctrl+A'
            if ($Value) { [ArcForgeDesktop]::TypeText($process.Id, $Value) }
            else { Send-Chord $process.Id 'Backspace' }
            $null = Wait-For "$Label pattern accepted" {
                (Get-ElementValue (Get-Focused $process.Id)) -ceq $Value
            }
        }
        foreach ($choice in 'cancel','apply') {
            Press-Control 'Filters…'
            Set-FilterEdit 'Include' '*.png'
            Set-FilterEdit 'Exclude' 'First light.png'
            $null = Wait-For 'two matching files before Apply' {
                (Find-NamesContaining $window '2 files to extract') -and (Find-NamesContaining $window '5.1 MiB')
            } 30
            Assert-Originals 3
            if ($choice -eq 'cancel') {
                Send-Chord $process.Id 'Escape'
                Confirm-Plan 'more' $wrapped
            } else {
                Save-Scene 'filter-draft'
                Press-Control 'Apply'
            }
        }
        Press-Control 'Fewer options'
        $null = Wait-For 'two-output preview with all three originals still selected' {
            $visible = @(Find-NamesContaining $window $wrapped)
            if (-not (Find-NamesContaining $window '2 files · 5.1 MiB') -or
                -not (Find-NamesContaining $window 'Exclude: First light.png')) { return }
            foreach ($name in $names) {
                if (-not (Test-Selected $window $name)) { return }
                if (($visible -contains (Join-Path $wrapped $name)) -ne ($name -ne 'First light.png')) { return }
            }
            $manifest.projects.filtered = $visible
            $true
        }
        Assert-Originals 3
        Save-Scene 'filter-applied'
        Press-Control 'More options'
        Press-Control 'Filters…'
        Set-FilterEdit 'Include' ''
        Set-FilterEdit 'Exclude' ''
        $null = Wait-For 'all files after clearing the filter' { Find-NamesContaining $window '3 files to extract' }
        Press-Control 'Apply'
        Confirm-Plan 'more' $wrapped
        if ($height -ge 950) {
            # The output plan can wrap to several lines per member. Scroll
            # inside the review, above its fixed action row, both before
            # opening the limits and after the new rows have been laid out.
            function Show-ReviewEnd {
                $action = Wait-For 'review action' {
                    $button = Find-Typed $window 'Continue…' ([System.Windows.Automation.ControlType]::Button)
                    if (Test-Shown $button) { $button.Current.BoundingRectangle }
                }
                [ArcForgeDesktop]::WheelAt($window, ($action.Left + $action.Width / 2),
                    ($action.Top - 3 * $action.Height), -8)
                Start-Sleep -Milliseconds 450
            }
            Show-ReviewEnd
            $limits = Wait-For 'effective download policy and output limits' {
                $item = Find-Named $window 'Output limits'
                if ((Test-Shown $item) -and (Find-NamesContaining $window 'Keep the download mark')) {
                    $item.Current.BoundingRectangle
                }
            }
            [ArcForgeDesktop]::ClickAt($window, ($limits.Left + 8), ($limits.Top + $limits.Height / 2))
            Start-Sleep -Milliseconds 250
            Show-ReviewEnd
            $null = Wait-For 'disk reserve and path limits' {
                (Find-NamesContaining $window '256.0 MiB') -and (Find-NamesContaining $window '4096')
            }
            Assert-Originals 3
            Save-Scene 'projects-limits'
        }
        Press-Control 'Fewer options'
        $null = Wait-For 'short plan' { Find-Named $window 'More options' }
        Confirm-Plan 'short' $wrapped
        Toggle-Option 'Create a subfolder'
        Confirm-Plan 'flat' $projects
        Press-Control 'Extract'
        $null = Wait-For 'three flattened files in Projects' {
            $front = [ArcForgeDesktop]::GetForegroundWindow()
            [ArcForgeDesktop]::ProcessOf($front) -eq $process.Id -and (Find-Named $front 'Done')
        } 60
        Save-Scene 'projects-done'
        Assert-Originals 6
        $manifest.projects.written = [ordered]@{}
        foreach ($name in $names) {
            $actual = (Get-FileHash -LiteralPath (Join-Path $projects $name)).Hash
            if ($manifest.written[$name] -cne $actual) { throw "Projects output differs from the ZIP for $name." }
            $manifest.projects.written[$name] = $actual
        }
        $null = Move-FocusTo $process.Id @('Done') -Maximum 10
        Send-Chord $process.Id 'Enter'
        $null = Wait-For 'same selection after Projects' {
            [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Find-Named $window 'Extract 3 files')
        }
    }
    function Test-NestedSave {
        $outer = Join-Path $fixture 'Nested.zip'
        $child = Join-Path $fixture 'Revised.zip'
        $occupied = Join-Path $fixture 'Previous.zip'
        Copy-Item -LiteralPath $outer -Destination $occupied
        $original = (Get-FileHash -LiteralPath $outer).Hash
        $manifest.nested = [ordered]@{ original = $original }
        function Enter-ArchivePath([string]$Title, [string]$Path) {
            $null = Wait-For "owned $Title dialog" {
                $front = [ArcForgeDesktop]::GetForegroundWindow()
                [ArcForgeDesktop]::Owner($front) -eq $window -and [ArcForgeDesktop]::Title($front) -eq $Title
            }
            $null = Enter-DialogPath $process.Id $Path
            Send-Chord $process.Id 'Enter'
        }
        Send-Chord $process.Id 'Ctrl+O'
        Enter-ArchivePath 'Open archive' $outer
        $window = Wait-For 'Child.zip in the parent window' {
            $front = [ArcForgeDesktop]::GetForegroundWindow()
            if ([ArcForgeDesktop]::ProcessOf($front) -eq $process.Id -and
                [ArcForgeDesktop]::Title($front) -ceq 'Nested.zip - ArcForge' -and (Find-Row $front 'Child.zip')) { $front }
        } 30
        [ArcForgeDesktop]::MoveIntoView($window)
        $null = Select-ArchiveRow $process.Id 'Child.zip'
        Send-Chord $process.Id 'Enter'
        $null = Wait-For 'the editable child in its parent' {
            [ArcForgeDesktop]::Title($window) -ceq 'Child.zip - Nested.zip - ArcForge' -and (Find-Row $window 'Lake.txt')
        }
        $null = Select-ArchiveRow $process.Id 'Lake.txt'
        Send-Chord $process.Id 'F2'
        $null = Wait-For 'active child name editor' { (Get-ElementValue (Get-Focused $process.Id)) -ceq 'Lake.txt' }
        Send-Chord $process.Id 'Ctrl+A'
        [ArcForgeDesktop]::TypeText($process.Id, 'Shore.txt')
        $null = Wait-For 'edited child entry' { (Get-ElementValue (Get-Focused $process.Id)) -ceq 'Shore.txt' }
        Send-Chord $process.Id 'Enter'
        $null = Wait-For 'one pending rename inside Child.zip' {
            (Test-Selected $window 'Shore.txt') -and (Find-NamesContaining $window '1 pending change')
        }
        Save-Scene 'nested-child'
        Send-Chord $process.Id 'Ctrl+Shift+S'
        Enter-ArchivePath 'Save Edited Child Copy' $child
        $null = Wait-For 'a staged replacement in the parent' {
            (Test-Selected $window 'Child.zip') -and (Find-NamesContaining $window '1 pending change') -and (Test-Path -LiteralPath $child)
        } 60
        Save-Scene 'nested-parent'
        $manifest.nested.child = (Get-FileHash -LiteralPath $child).Hash
        $check = @'
import io, sys, zipfile
with zipfile.ZipFile(sys.argv[1]) as outer, zipfile.ZipFile(sys.argv[2]) as copy:
    with zipfile.ZipFile(io.BytesIO(outer.read('Child.zip'))) as inner:
        assert inner.namelist() == ['Lake.txt'] and copy.namelist() == ['Shore.txt']
        assert inner.read('Lake.txt') == copy.read('Shore.txt') == b'Initial version\n'
'@
        python -c $check $outer $child
        if ($LASTEXITCODE) { throw 'Saved child contents differ from the original.' }
        Send-Chord $process.Id 'Ctrl+Shift+S'
        Enter-ArchivePath 'Save ZIP As' $occupied
        $prompt = Wait-For 'the occupied parent destination' {
            $front = [ArcForgeDesktop]::GetForegroundWindow()
            if ($front -ne $window -and [ArcForgeDesktop]::Title($front) -ne 'Save ZIP As' -and
                [ArcForgeDesktop]::ProcessOf($front) -eq $process.Id -and
                ((Find-NamesContaining $front 'Previous.zip') -or (Find-NamesContaining $front 'Replace this file'))) { $front }
        }
        $manifest.nested.prompt = [ArcForgeDesktop]::Title($prompt)
        Save-Scene 'nested-confirm'
        # The Shell can leave this confirmation open after Escape. Decline
        # explicitly on its own HWND, without relying on the default button.
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $prompt -or
            $manifest.nested.prompt -cne 'Confirm Save As') { throw 'Unexpected replacement question.' }
        # The common item dialog exposes IDNO, even on desktops where UIA
        # only exposes the message text. Some versions use a windowless button.
        try { $bounds = [ArcForgeDesktop]::ItemBounds($prompt, 7) }
        catch { $bounds = $null }
        if ($bounds) {
            $manifest.nested.decline = 'IDNO'
            [ArcForgeDesktop]::ClickAt($prompt, (($bounds[0]+$bounds[2])/2), (($bounds[1]+$bounds[3])/2), $true)
        } else {
            $manifest.nested.decline = 'Alt+N'
            Send-Chord $process.Id 'Alt+N'
        }
        $null = Wait-For 'the save panel or archive after declining replacement' {
            $front = [ArcForgeDesktop]::GetForegroundWindow()
            $front -eq $window -or [ArcForgeDesktop]::Title($front) -eq 'Save ZIP As'
        }
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $window) { Send-Chord $process.Id 'Escape' }
        $null = Wait-For 'the pending child after cancellation' {
            [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Test-Selected $window 'Child.zip') -and
                (Find-NamesContaining $window '1 pending change')
        }
        Save-Scene 'nested-cancelled'
        Send-Chord $process.Id 'Ctrl+Z'
        $null = Wait-For 'undo of only the parent replacement' {
            [ArcForgeDesktop]::Title($window) -ceq 'Nested.zip - ArcForge' -and
                (Find-Row $window 'Child.zip') -and -not (Find-NamesContaining $window 'pending change')
        }
        Save-Scene 'nested-undo'
        if ((Get-FileHash -LiteralPath $outer).Hash -cne $original -or
            (Get-FileHash -LiteralPath $occupied).Hash -cne $original -or
            (Get-FileHash -LiteralPath $child).Hash -cne $manifest.nested.child) { throw 'Cancel or Undo modified an archive.' }
        $manifest.nested.result = 'Lake.txt renamed to Shore.txt, saved child verified, both parent files unchanged after cancel and undo'
    }
    function Test-FieldNotesEdits {
        # The light run ends in the .png search edit. Verify a selected match
        # cannot survive a query that hides it or a disclosure that hides it.
        $images = @('Alpine lake.png', 'Blue hour.png', 'First light.png', 'Pine valley.png')
        $null = Wait-For 'four PNG results' { @(Get-VisibleNames $window $images).Count -eq 4 }
        # Returning focus to a selected match leaves the three-file range
        # intact. Select the sole parent first, then move to its first child.
        $null = Move-FocusToList $process.Id 'archive'
        Send-Chord $process.Id 'Home'
        $null = Wait-For 'parent at the start of the search results' { Test-Selected $window 'Illustrations' }
        Send-Chord $process.Id 'Down'
        $null = Wait-For 'a single selected result' {
            (Test-Selected $window 'Alpine lake.png') -and (Find-Named $window 'Extract 1 file')
        }
        $field = Wait-For 'enabled query after the automatic preview' {
            $edit = Find-Typed $window 'Search archive' ([System.Windows.Automation.ControlType]::Edit)
            if ($edit -and $edit.Current.IsEnabled -and (Find-NamesContaining $window 'Data verified')) {
                $edit.Current.BoundingRectangle
            }
        } 30
        Save-Scene 'search-selected'
        [ArcForgeDesktop]::ClickAt($window, ($field.Left + 22), ($field.Top + $field.Height / 2))
        $null = Wait-For 'search query ready to edit' { (Get-ElementValue (Get-Focused $process.Id)) -ceq '.png' }
        Send-Chord $process.Id 'Ctrl+A'
        [ArcForgeDesktop]::TypeText($process.Id, 'missing.png')
        $null = Wait-For 'no result and no actionable selection' {
            $button = Find-Typed $window 'Extract results' ([System.Windows.Automation.ControlType]::Button)
            $button -and -not $button.Current.IsEnabled -and @(Get-VisibleNames $window $images).Count -eq 0
        }
        Save-Scene 'search-cleared-selection'
        Send-Chord $process.Id 'Ctrl+A'
        Send-Chord $process.Id 'Backspace'
        $null = Wait-For 'the unfiltered archive' { (Find-Row $window 'Notes.txt') -and (Find-Named $window 'Extract all') }
        Send-Chord $process.Id 'Escape'
        if (-not (Find-Row $window 'Alpine lake.png')) { Press-Control 'Expand Illustrations' }
        $null = Wait-For 'expanded archive after search' { Find-Row $window 'Alpine lake.png' }
        $rect = (Find-Row $window 'Alpine lake.png').Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($window, ($rect.Left + 108), ($rect.Top + $rect.Height / 2))
        $null = Wait-For 'first image selected' { (Test-Selected $window 'Alpine lake.png') -and (Find-NamesContaining $window 'Data verified') } 30
        Press-Control 'Collapse Illustrations'
        $null = Wait-For 'a collapsed parent without an implicit selection' {
            (Find-Named $window 'Expand Illustrations') -and -not (Find-Row $window 'Alpine lake.png') -and
                -not (Test-Selected $window 'Illustrations') -and (Find-Named $window 'Extract all')
        }
        $manifest.after_collapse = Describe-Element (Get-Focused $process.Id)
        Send-Chord $process.Id 'Delete'
        Save-Scene 'collapsed-delete'
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $window -or [ArcForgeDesktop]::Title($window).StartsWith('*')) {
            throw 'Delete was actionable with all selected rows hidden.'
        }
        Press-Control 'Expand Illustrations'
        $null = Wait-For 'four children, no selection and no staged change' {
            @(Get-VisibleNames $window $images).Count -eq 4 -and (Find-Named $window 'Extract all') -and
                -not (Test-Selected $window 'Alpine lake.png') -and -not (Find-NamesContaining $window 'pending change')
        }
        Save-Scene 'expanded-after-delete'
        if ($hiddenSelection) {
            $manifest.final_sha256 = (Get-FileHash -LiteralPath $archive).Hash
            if ($manifest.final_sha256 -cne $hash -or [ArcForgeDesktop]::Title($window).StartsWith('*')) {
                throw 'The selection run changed the archive or staged a change.'
            }
            foreach ($state in 'search-cleared-selection', 'collapsed-delete', 'expanded-after-delete') {
                if ($manifest.selection[$state].selected.Count) { throw "A selection survived at $state." }
            }
            return
        }
        $rect = (Find-Row $window 'Alpine lake.png').Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($window, ($rect.Left + 108), ($rect.Top + $rect.Height / 2))
        Test-ImageRename 'image'
    }
    function Test-ImageRename([string]$Prefix) {
        $null = Wait-For 'image ready for inspection' { (Test-Selected $window 'Alpine lake.png') -and (Find-NamesContaining $window 'Data verified') } 30
        foreach ($tab in 'Info','Hex','Preview') {
            $chord = if ($tab -eq 'Preview') { 'Shift+Tab' } else { 'Tab' }
            $null = Move-FocusTo $process.Id @($tab) -Chord $chord -Maximum 120
            Send-Chord $process.Id 'Space'
            Start-Sleep -Milliseconds 600
            $null = Wait-For "$tab for Alpine lake.png" {
                (Test-Selected $window 'Alpine lake.png') -and (Find-NamesContaining $window 'Alpine lake.png') -and
                    -not (Find-NamesContaining $window 'Loading preview') -and
                    -not (Find-NamesContaining $window 'Reading and checking preview')
            } 30
            Save-Scene "$Prefix-$tab"
        }
        $null = Move-FocusToList $process.Id 'archive'
        Send-Chord $process.Id 'F2'
        $null = Wait-For 'editing the image name' { (Get-ElementValue (Get-Focused $process.Id)) -ceq 'Alpine lake.png' }
        Send-Chord $process.Id 'Ctrl+A'
        [ArcForgeDesktop]::TypeText($process.Id, 'Braies.png')
        $null = Wait-For 'new image name ready' { (Get-ElementValue (Get-Focused $process.Id)) -ceq 'Braies.png' }
        Send-Chord $process.Id 'Enter'
        $null = Wait-For 'staged image rename' { (Test-Selected $window 'Braies.png') -and (Find-NamesContaining $window '1 pending change') }
        Send-Chord $process.Id 'Alt+V'
        $null = Wait-For 'View menu' { [ArcForgeDesktop]::PopupContains($process.Id, 'Sort by') }
        Move-MenuTo $process.Id 'Sort by'
        Send-Chord $process.Id 'Right'
        $null = Wait-For 'Sort by submenu' { [ArcForgeDesktop]::PopupContains($process.Id, 'Archive order') }
        Move-MenuTo $process.Id 'Size'
        Send-Chord $process.Id 'Enter'
        $null = Wait-For 'sorted renamed row' {
            -not [ArcForgeDesktop]::PopupContains($process.Id, 'Archive order') -and (Test-Selected $window 'Braies.png')
        }
        Save-Scene "$Prefix-sorted"
        foreach ($pair in @(@('Ctrl+Z', 'Alpine lake.png', 'undo'), @('Ctrl+Y', 'Braies.png', 'redo'))) {
            Send-Chord $process.Id $pair[0]
            $null = Wait-For "selection on $($pair[1])" { Test-Selected $window $pair[1] }
            Save-Scene "$Prefix-$($pair[2])"
        }
        $copy = Join-Path $scene 'Braies.zip'
        Send-Chord $process.Id 'Ctrl+Shift+S'
        $null = Wait-For 'owned Save ZIP As dialog' {
            $front = [ArcForgeDesktop]::GetForegroundWindow()
            [ArcForgeDesktop]::Owner($front) -eq $window -and [ArcForgeDesktop]::Title($front) -eq 'Save ZIP As'
        }
        $null = Enter-DialogPath $process.Id $copy -PastePath:($null -ne $ObserveSpeech)
        $manifest.save_path_input = if ($ObserveSpeech) { 'Ctrl+V' } else { 'typed' }
        Send-Chord $process.Id 'Enter'
        $null = Wait-For 'clean title after opening the saved archive' {
            [ArcForgeDesktop]::Title($window) -ceq 'Braies.zip - ArcForge' -and
                (Find-Row $window 'Illustrations') -and -not (Find-NamesContaining $window 'pending change')
        } 60
        # Expanding Illustrations replaces the save announcement with a new
        # row count. Let Narrator finish speaking before navigating the list.
        if ($ObserveSpeech) {
            Save-Scene "$Prefix-saved"
            Start-Sleep -Seconds 8
        }
        if (-not (Find-Row $window 'Braies.png')) {
            $null = Select-ArchiveRow $process.Id 'Illustrations'
            Send-Chord $process.Id 'Right'
        }
        $null = Wait-For 'renamed member in the reopened document' { (Find-Row $window 'Braies.png') -and -not (Find-Row $window 'Alpine lake.png') }
        Save-Scene "$Prefix-reopened"
        # Compare every decoded member with an independent ZIP reader.
        $verify = @'
import hashlib, json, sys, zipfile
def hashes(path):
    with zipfile.ZipFile(path) as z:
        assert len(z.namelist()) == len(set(z.namelist()))
        return {name: hashlib.sha256(z.read(name)).hexdigest() for name in z.namelist()}
expected = hashes(sys.argv[1])
expected['Illustrations/Braies.png'] = expected.pop('Illustrations/Alpine lake.png')
assert hashes(sys.argv[2]) == expected
print(json.dumps(expected, ensure_ascii=True))
'@
        $members = python -c $verify $archive $copy
        if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $archive).Hash -cne $hash) { throw 'Rename changed archive data.' }
        $savedHash = (Get-FileHash -LiteralPath $copy).Hash
        if ($theme -eq 'dark') {
            $manifest.keyboard_sha256 = $savedHash
            if ($ObserveSpeech) { Copy-Item -LiteralPath $copy -Destination (Join-Path $Output 'Braies.zip') }
        } else {
            if ($savedHash -cne $manifest.keyboard_sha256) { throw 'The two Save As routes produced different ZIP files.' }
            $manifest.saved_members = $members | ConvertFrom-Json -AsHashtable
            $manifest.saved_sha256 = $savedHash
        }
    }
    $cases = if ($ObserveSpeech -or $hiddenSelection) { @('dark', 'light') } else { @('sample', 'dark', 'light') }
    foreach ($theme in $cases) {
        # The dark run writes real files. Give each run its own empty parent.
        $scene = (New-Item -ItemType Directory -Path (Join-Path $fixture "$theme-input")).FullName
        $archive = Join-Path $scene 'Field notes.zip'
        Copy-Item -LiteralPath (Join-Path $fixture 'Field notes.zip') -Destination $archive
        $portable = (New-Item -ItemType Directory -Path (Join-Path $fixture $theme)).FullName
        $screen = [ArcForgeDesktop]::Screen()
        $width = [Math]::Min(1100, $screen[0] - 80)
        # Keep a short window and, when space permits, also check the
        # lower policy controls in the expanded Inspector without scrolling.
        $height = [Math]::Min(700, $screen[1] - 90)
        if ($theme -eq 'light' -and $screen[1] -ge 1050) { $height = 950 }
        $settings = @{ appearance = $theme; window = @{ width = $width; height = $height } }
        if ($theme -eq 'light') {
            $projects = Join-Path $fixture 'Projects'
            $settings.favorite_places = @(@{ label = 'Projects'; path = @{
                encoding = 'windows-wide-le-hex'
                value = [Convert]::ToHexString([Text.Encoding]::Unicode.GetBytes($projects)).ToLowerInvariant()
            } })
        }
        $name = 'Field notes.zip'
        $firstRow = 'Illustrations'
        if ($theme -eq 'sample') {
            # Mirror the file name and the exact 31 text bytes in the installer fixture.
            $name = '-Second open café.zip'
            $firstRow = 'Заметки notes.txt'
            $archive = Join-Path $scene $name
            $sample = Join-Path $scene $firstRow
            Set-Content -LiteralPath $sample -Value 'Kept by every installer step.' -Encoding utf8
            python -c "import zipfile,sys,pathlib; p=pathlib.Path(sys.argv[2]); assert p.stat().st_size==31; z=zipfile.ZipFile(sys.argv[1],'w',zipfile.ZIP_DEFLATED); z.write(p,p.name); z.close()" $archive $sample
            if ($LASTEXITCODE) { throw 'Could not create the one-member archive.' }
            $settings.appearance = 'light'
            $settings.window.width = [Math]::Min(1008, $screen[0]-16)
            $settings.window.height = [Math]::Min(708, $screen[1]-60)
        }
        $settings | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $portable 'settings.json')
        $start = [Diagnostics.ProcessStartInfo]::new($Application)
        $start.UseShellExecute = $false
        $start.RedirectStandardError = $true
        $start.Environment['ARCFORGE_PORTABLE_HOME'] = $portable
        # The x64 Mesa JIT can request instructions unavailable to the ARM64
        # emulator. Restrict only this capture process to the x64 baseline.
        if ($target -eq 'x86_64-pc-windows-msvc' -and $manifest.desktop.architecture -eq 'Arm64') {
            $start.Environment['GALLIUM_OVERRIDE_CPU_CAPS'] = 'sse2'
            $start.Environment['LP_NATIVE_VECTOR_WIDTH'] = '128'
            $manifest.capture_driver = 'Mesa x64, SSE2 and 128-bit vectors requested under emulation'
        }
        $start.ArgumentList.Add($archive)
        $process = [Diagnostics.Process]::Start($start)
        $log = $process.StandardError.ReadToEndAsync()
        $launch = [Diagnostics.Stopwatch]::StartNew()
        $window = [IntPtr]::Zero
        try {
            $window = Wait-For "$name in the foreground" {
                if ($process.HasExited) { throw "ArcForge exited on launch with code $($process.ExitCode)." }
                $w = [ArcForgeDesktop]::Find($process.Id, $name, $false)
                if ($w -ne [IntPtr]::Zero) {
                    if ([ArcForgeDesktop]::GetForegroundWindow() -ne $w) {
                        [void][ArcForgeDesktop]::SetForegroundWindow($w)
                    } elseif (Find-Row $w $firstRow) { $w }
                }
            } 90
            $manifest["$theme-launch-ms"] = $launch.ElapsedMilliseconds
            if ($theme -eq 'sample') { [ArcForgeDesktop]::MoveIntoView($window,0,0) }
            else { [ArcForgeDesktop]::MoveIntoView($window) }
            $bounds = [ArcForgeDesktop]::FrameBounds($window)
            if ($bounds[0] -lt 0 -or $bounds[1] -lt 0 -or $bounds[2] -gt $screen[0] -or $bounds[3] -gt $screen[1]) {
                throw 'The workspace frame does not fit on the test desktop.'
            }
            if ($theme -eq 'sample') {
                Send-Chord $process.Id 'Ctrl+T'
                $null = Wait-For 'Verified Test result' { Find-NamesContaining $window 'intact' } 30
                Save-Scene 'sample-test'
                $null = Select-ArchiveRow $process.Id $firstRow
                $null = Wait-For 'verified plain text' {
                    (Test-Selected $window $firstRow) -and (Find-NamesContaining $window 'Text (UTF-8)') -and (Find-NamesContaining $window 'CRC32 verified')
                } 30
                Save-Scene 'sample-text'
                continue
            }
            Save-Scene "$theme-open"
            if ($theme -eq 'light' -and -not $ObserveSpeech) {
                Select-InspectorTab 'Info'
                Save-Scene 'light-overview'
                Select-InspectorTab 'Preview'
                Send-Chord $process.Id 'Ctrl+T'
                $null = Wait-For 'Archive test in the Inspector' { Find-NamesContaining $window 'intact' } 30
                Save-Scene 'light-test'
            }

            # The dark keyboard run uses Tab, arrows, shortcuts and typed text.
            # The separate hidden selection check also clicks disclosure buttons.
            if ($theme -eq 'dark') {
                $manifest.dark_keys = [Collections.Generic.List[object]]::new()
                Send-Chord $process.Id 'Ctrl+F'
                $null = Wait-For 'keyboard search field' {
                    $focus = Get-Focused $process.Id
                    $focus -and $focus.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit
                }
                [ArcForgeDesktop]::TypeText($process.Id, '.png')
                $null = Wait-For 'four filtered images' {
                    (Find-Row $window 'Pine valley.png') -and -not (Find-Row $window 'Notes.txt')
                }
                Save-Scene 'keys-search'
                if ($hiddenSelection) {
                    Test-FieldNotesEdits
                    break
                }
            }
            $null = Select-ArchiveRow $process.Id 'Illustrations'
            if (-not (Find-Row $window 'Alpine lake.png')) {
                Send-Chord $process.Id 'Right'
                $null = Wait-For 'expanded Illustrations' { Find-Row $window 'Alpine lake.png' }
            }
            $null = Select-ArchiveRow $process.Id 'Alpine lake.png'
            $null = Wait-For 'Alpine lake selected' { Test-Selected $window 'Alpine lake.png' }
            $null = Wait-For 'PNG decode and verification complete' {
                (Find-NamesContaining $window 'bytes') -and
                    -not (Find-NamesContaining $window 'Loading preview') -and
                    -not (Find-NamesContaining $window 'Reading and checking preview')
            } 60
            Save-Scene "$theme-preview"
            if ($theme -eq 'light' -and -not $ObserveSpeech) {
                Select-InspectorTab 'Info'
                $null = Wait-For 'Verified member in Info' { Find-NamesContaining $window 'This file is intact' } 20
                Save-Scene 'light-member-info'
                Select-InspectorTab 'Hex'
                Save-Scene 'light-member-hex'
                Select-InspectorTab 'Preview'
                $null = Select-ArchiveRow $process.Id 'Alpine lake.png'
            }
            Send-Chord $process.Id 'Shift+Down'
            $null = Wait-For 'two files selected' { Test-Selected $window 'Blue hour.png' }
            Send-Chord $process.Id 'Shift+Down'
            $null = Wait-For 'three files selected and aggregated' {
                (Find-Named $window 'Extract 3 files') -and (Find-Named $window '3 items selected') -and
                    (Find-NamesContaining $window '8,004,321 bytes')
            }
            Save-Scene "$theme-three"
            Press-Control 'Extract 3 files'
            $null = Wait-For 'verified output preview' {
                (Find-NamesContaining $window 'Illustrations\Alpine lake.png') -or
                (Find-NamesContaining $window 'Illustrations/Alpine lake.png')
            } 30
            Save-Scene "$theme-output"
            Press-Control 'More options'
            $null = Wait-For 'expanded extraction form' { Find-Named $window 'Fewer options' }
            Save-Scene "$theme-options"
            Send-Chord $process.Id 'Escape'
            $null = Wait-For 'return to the same selection' {
                -not (Find-Named $window 'Fewer options') -and (Test-Selected $window 'First light.png')
            }
            if ((Test-Path (Join-Path $scene 'Illustrations')) -or
                (Test-Path (Join-Path $scene 'Field notes-extracted')) -or
                (Get-FileHash -LiteralPath $archive).Hash -cne $hash) { throw 'Review changed the fixture.' }
            $manifest["$theme-cancel"] = 'unchanged'
            Save-Scene "$theme-cancel"
            if ($theme -eq 'light') {
                Test-ProjectsDrop
                Send-Chord $process.Id 'Ctrl+Comma'
                $null = Wait-For 'Settings inside the archive window' {
                    (Find-Named $window 'Back to archive') -and (Find-Named $window 'Find a setting')
                }
                Save-Scene "$theme-settings"
                Send-Chord $process.Id 'Escape'
                $null = Wait-For 'archive restored after Settings' {
                    (Test-Selected $window 'First light.png') -and (Find-Named $window 'Extract 3 files')
                }
                Send-Chord $process.Id 'Ctrl+F'
                $null = Wait-For 'archive search has keyboard focus' {
                    $focus = Get-Focused $process.Id
                    $focus -and $focus.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit
                }
                [ArcForgeDesktop]::TypeText($process.Id, '.png')
                $null = Wait-For 'filtered archive' {
                    (Find-Row $window 'Pine valley.png') -and -not (Find-Row $window 'Notes.txt')
                }
                Save-Scene "$theme-search"
                Send-Chord $process.Id 'Alt+F'
                $null = Wait-For 'File menu from archive search' {
                    [ArcForgeDesktop]::PopupContains($process.Id, 'Open archive')
                }
                Save-Scene "$theme-menu"
                Send-Chord $process.Id 'Escape'
                $null = Wait-For 'menu returns to the intact query' {
                    (Get-ElementValue (Get-Focused $process.Id)) -ceq '.png'
                }
                Test-FieldNotesEdits
                Test-NestedSave
            } else {
                Press-Control 'Extract 3 files'
                # The grouped preview shows two names and a count. Ask
                # for the complete plan before checking the last path.
                $null = Wait-For 'grouped output preview' { Find-Named $window 'Show all' } 30
                $trail = Move-FocusTo $process.Id @('Show all') -Maximum 90
                $manifest.dark_keys.Add(@{ button = 'Show all'; focus = @($trail) })
                Send-Chord $process.Id 'Enter'
                $null = Wait-For 'all three paths prepared' {
                    (Find-Named $window 'Show fewer') -and
                        (Find-NamesContaining $window 'Illustrations\Alpine lake.png') -and
                        (Find-NamesContaining $window 'Illustrations\Blue hour.png') -and
                        (Find-NamesContaining $window 'Illustrations\First light.png')
                } 30
                Press-Control 'Extract'
                $null = Wait-For 'completed extraction' {
                    $dialog = [ArcForgeDesktop]::GetForegroundWindow()
                    if ([ArcForgeDesktop]::ProcessOf($dialog) -eq $process.Id -and
                        (Find-Named $dialog 'Done')) { $dialog }
                } 60
                Save-Scene "$theme-complete"
                $written = Join-Path $scene 'Illustrations'
                if (@(Get-ChildItem -LiteralPath $written -Recurse -File).Count -ne 3) {
                    throw 'Wrong output count.'
                }
                $manifest.written = [ordered]@{}
                $zip = [IO.Compression.ZipFile]::OpenRead($archive)
                try {
                    foreach ($name in @('Alpine lake.png', 'Blue hour.png', 'First light.png')) {
                        $member = $zip.GetEntry("Illustrations/$name").Open()
                        try { $expected = (Get-FileHash -InputStream $member).Hash }
                        finally { $member.Dispose() }
                        $actual = (Get-FileHash -LiteralPath (Join-Path $written $name)).Hash
                        if ($expected -cne $actual) { throw "Different bytes for $name" }
                        $manifest.written[$name] = $actual
                    }
                } finally { $zip.Dispose() }
                if ((Get-FileHash -LiteralPath $archive).Hash -cne $hash) { throw 'Input ZIP changed.' }
                # Both reviews start with exactly two occupied paths. The
                # third file arrives only after the second review is complete.
                $null = Move-FocusTo $process.Id @('Done') -Maximum 10
                Send-Chord $process.Id 'Enter'
                $last = Join-Path $written 'First light.png'
                $parked = Join-Path $scene 'Arriving.png'
                Move-Item -LiteralPath $last -Destination $parked
                foreach ($attempt in @('cancel', 'resolve')) {
                    $null = Wait-For 'three photos still selected after review' {
                        [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and
                            (Test-Selected $window 'First light.png') -and (Find-Named $window 'Extract 3 files')
                    }
                    Press-Control 'Extract 3 files'
                    $null = Wait-For 'two existing files in the plan' {
                        Find-NamesContaining $window '2 conflicts'
                    } 30
                    Save-Scene "conflicts-$attempt-plan"
                    Press-Control 'Review conflicts…'
                    $review = Wait-For 'the owned conflict dialog with no decisions' {
                        $front = [ArcForgeDesktop]::GetForegroundWindow()
                        if ($front -ne $window -and [ArcForgeDesktop]::ProcessOf($front) -eq $process.Id -and
                            (Find-NamesContaining $front '0 of 2 chosen')) { $front }
                    } 30
                    if ($attempt -eq 'cancel') {
                        Focus-ConflictChoice 'Alt+I' '106'
                        Send-Chord $process.Id 'End'
                        $null = Wait-For 'one choice, extraction disabled' {
                            $action = Find-Named $review 'Extract'
                            $action -and -not $action.Current.IsEnabled -and
                                (Find-NamesContaining $review '1 of 2 chosen')
                        }
                        Save-Scene 'conflicts-partial'
                        Send-Chord $process.Id 'Escape'
                        $null = Wait-For 'dismissed conflict sheet' {
                            [ArcForgeDesktop]::GetForegroundWindow() -eq $window
                        }
                        if ((Test-Path -LiteralPath $last) -or @(Get-ChildItem -LiteralPath $written -Recurse -File).Count -ne 2) {
                            throw 'Cancel during review changed the output files.'
                        }
                        $manifest.partial_conflict = '1 of 2 chosen, extraction disabled, third path still absent after cancel'
                    } else {
                        foreach ($remaining in @(2, 1)) {
                            Focus-ConflictChoice 'Alt+A' '108'
                            # Narrator scan mode can consume a single letter as
                            # navigation. Use the same End route as the first
                            # review and check both labels before applying.
                            Send-Chord $process.Id 'End'
                            if ($ObserveSpeech) {
                                # End is idempotent. Only repeat the navigation
                                # key if the same untouched combo still owns focus.
                                Start-Sleep -Milliseconds 1400
                                # UIA may expose a Win32 combo as a Pane with
                                # its current choice in Name and no ValuePattern.
                                $choice = Describe-Element (Get-Focused $process.Id)
                                $manifest["after-end-$remaining"] = $choice
                                if ($choice -and $choice.automation_id -eq '108' -and $choice.keyboard_focus -and
                                    ($choice.value -eq 'Choose an action' -or
                                        (-not $choice.value -and $choice.name -eq 'Choose an action')) -and
                                    [ArcForgeDesktop]::GetForegroundWindow() -eq $review -and
                                    [ArcForgeNativeFocus]::FocusedCombo($review, 108)) {
                                    $manifest["repeat-end-$remaining"] = $true
                                    Send-Chord $process.Id 'End'
                                }
                            }
                            $null = Wait-For 'Skip at the end of the bulk choices' {
                                [ArcForgeNativeFocus]::FocusedCombo($review, 108) -and (Find-Named $review 'Skip')
                            }
                            Send-Chord $process.Id 'Up'
                            $null = Wait-For 'Keep both as the bulk action' { Find-NamesContaining $review 'Keep both' }
                            Send-Chord $process.Id 'Alt+Y'
                            $null = Wait-For 'all visible choices made and extraction enabled' {
                                $action = Find-Named $review 'Extract'
                                $action -and $action.Current.IsEnabled -and
                                    (Find-NamesContaining $review "$remaining of $remaining chosen")
                            }
                            Save-Scene "conflicts-ready-$remaining"
                            $null = Move-FocusTo $process.Id @('Extract') -Maximum 12
                            if ($remaining -eq 2) { Move-Item -LiteralPath $parked -Destination $last }
                            Send-Chord $process.Id 'Enter'
                            if ($remaining -eq 2) {
                                $review = Wait-For 'only the new collision needs another decision' {
                                    $front = [ArcForgeDesktop]::GetForegroundWindow()
                                    if ($front -ne $window -and [ArcForgeDesktop]::ProcessOf($front) -eq $process.Id -and
                                        (Find-NamesContaining $front '0 of 1 chosen') -and
                                        (Find-NamesContaining $front '2 kept with a new name')) { $front }
                                } 30
                                if (@(Get-ChildItem -LiteralPath $written -Recurse -File).Count -ne 3) {
                                    throw 'A file was written before the new conflict was resolved.'
                                }
                                foreach ($name in $manifest.written.Keys) {
                                    if ((Get-FileHash -LiteralPath (Join-Path $written $name)).Hash -cne $manifest.written[$name]) {
                                        throw "First confirmation changed $name."
                                    }
                                }
                                Save-Scene 'conflicts-late'
                                $manifest.late_conflict = 'First light.png, 0 of 1 chosen, three unchanged files'
                            }
                        }
                        $null = Wait-For 'second extraction report' {
                            $front = [ArcForgeDesktop]::GetForegroundWindow()
                            [ArcForgeDesktop]::ProcessOf($front) -eq $process.Id -and (Find-Named $front 'Done')
                        } 60
                        Save-Scene 'conflicts-complete'
                        if (@(Get-ChildItem -LiteralPath $written -Recurse -File).Count -ne 6) {
                            throw 'Keep both did not produce exactly three more files.'
                        }
                    }
                    foreach ($name in $manifest.written.Keys) {
                        $path = Join-Path $written $name
                        if ($attempt -eq 'cancel' -and $path -eq $last) { $path = $parked }
                        if ((Get-FileHash -LiteralPath $path).Hash -cne $manifest.written[$name]) {
                            throw "Conflict review modified $name."
                        }
                        if ($attempt -eq 'resolve') {
                            $copy = Join-Path $written ([IO.Path]::GetFileNameWithoutExtension($name) + ' (2).png')
                            if ((Get-FileHash -LiteralPath $copy).Hash -cne $manifest.written[$name]) {
                                throw "Wrong Keep both content for $name."
                            }
                        }
                    }
                    if ((Get-FileHash -LiteralPath $archive).Hash -cne $hash) { throw 'Input ZIP changed.' }
                    $manifest["conflicts-$attempt"] = 'verified'
                }
                $null = Move-FocusTo $process.Id @('Done') -Maximum 10
                Send-Chord $process.Id 'Enter'
                $null = Wait-For 'return to filtered images after Keep both' {
                    [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Find-Row $window 'Alpine lake.png')
                }
                $null = Move-FocusToList $process.Id 'archive'
                Send-Chord $process.Id 'Home'
                $null = Wait-For 'first result parent' { Test-Selected $window 'Illustrations' }
                Send-Chord $process.Id 'Down'
                Test-ImageRename 'keys'
            }
        } catch {
            $manifest.error = $_.Exception.Message
            if ($process.HasExited) {
                $manifest.exit_code = '0x{0:x8}' -f $process.ExitCode
                $event = Get-WinEvent -FilterHashtable @{LogName='Application'; Id=1000; StartTime=$process.StartTime} -MaxEvents 8 -ErrorAction SilentlyContinue |
                    Where-Object { $_.Properties[0].Value -eq 'arcforge.exe' } | Select-Object -First 1
                if ($event) { $manifest.fault_module = $event.Properties[3].Value }
            }
            if ($window -ne [IntPtr]::Zero -and -not $process.HasExited) {
                Save-Scene "$theme-failure"
                $manifest.visible = @(Find-NamesContaining $window '')
            }
            throw
        } finally {
            if (-not $process.HasExited) { $process.Kill(); $null = $process.WaitForExit(5000) }
            if ($log.Wait(5000)) { $log.Result | Set-Content -LiteralPath (Join-Path $Output "$theme-application.log") }
            $process.Dispose()
            $manifest | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $Output 'field-notes.json')
        }
        if ($ObserveSpeech) { break } # Narrator runs a single contrast scenario.
    }
}
