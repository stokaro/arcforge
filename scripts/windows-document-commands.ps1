# Only invoked from the disposable desktop design replay with its own process.
function Invoke-DocumentCheck {
    $proof = [ordered]@{}
    $report.document_commands = $proof
    Wait-ArchiveForeground
    $proof.start_bounds = [ArcForgeDesktop]::FrameBounds($window)
    $proof.start_focus = Describe-Element (Get-Focused $app.Id)
    $proof.start_selected = @(Get-Rows $window | Where-Object { Test-Selected $window $_.Current.Name } | ForEach-Object { $_.Current.Name })
    if ($proof.start_selected.Count -ne 1 -or $proof.start_selected[0] -ne 'Alpine lake.png') { throw 'Expected the B02 selection.' }
    $proof.stage = 'F11'
    Send-Chord $app.Id 'F11'
    $screen = [ArcForgeDesktop]::Screen()
    $proof.screen = $screen
    $null = Wait-For 'full monitor and no caption' {
        $proof.fullscreen_frame = [ArcForgeDesktop]::HasFrameStyle($window)
        $proof.fullscreen_client = [ArcForgeDesktop]::ClientSize($window)
        -not [ArcForgeDesktop]::HasFrameStyle($window) -and
          ([ArcForgeDesktop]::ClientSize($window) -join ',') -ceq ($screen -join ',')
    } 15
    Start-Sleep -Milliseconds 1250
    Wait-ArchiveForeground
    $proof.fullscreen = [ArcForgeDesktop]::FrameBounds($window)
    $proof.top_hit = [ArcForgeDesktop]::HitTest($window, 310, 3)
    $proof.fullscreen_size = [ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output 'Full-screen.png'))
    $proof.fullscreen_focus = Describe-Element (Get-Focused $app.Id)
    if ($proof.top_hit -ne 1 -or -not (Test-Selected $window 'Alpine lake.png')) { throw 'Unexpected frame hit or file selection in full screen.' }
    foreach ($key in @('Alt','F10')) {
        $proof.stage = "$key on a full-screen window"
        Send-Chord $app.Id $key
        $null = Wait-For "$key opens the heading strip" {
            $item = Describe-Element (Get-Focused $app.Id)
            $item -and $item.name -eq 'File' -and $item.control_type -eq 'Button'
        } 10
        Send-Chord $app.Id 'Down'
        $null = Wait-For 'native File menu' { [ArcForgeDesktop]::PopupContains($app.Id,'Open archive') } 10
        $proof[$key] = [ArcForgeDesktop]::Popups($app.Id)
        Send-Chord $app.Id 'Escape'
        $null = Wait-For 'native File menu dismissed' { -not [ArcForgeDesktop]::Popups($app.Id).Count }
        Start-Sleep -Milliseconds 650
    }
    $proof.stage = 'View menu'
    Send-Chord $app.Id 'Alt+V'
    $null = Wait-For 'Exit full screen in View' { [ArcForgeDesktop]::PopupContains($app.Id,'Exit full screen') } 10
    $proof.view = [ArcForgeDesktop]::Popups($app.Id)
    $proof.view_labels = @([ArcForgeDesktop]::PopupLabels($app.Id))
    if ($proof.view_labels -contains 'Folders first') { throw 'Duplicate sort setting in the View root.' }
    Move-MenuTo $app.Id 'Sort by'
    Start-Sleep -Milliseconds 500
    $proof.view_size = [ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output 'View-root.png'))
    Send-Chord $app.Id 'Right'
    $null = Wait-For 'Folders first inside Sort by' { [ArcForgeDesktop]::PopupContains($app.Id,'Folders first') }
    $proof.sort_choices = [ArcForgeDesktop]::Popups($app.Id)
    $proof.folder_enabled = [ArcForgeDesktop]::PopupEnabled($app.Id,'Folders first')
    if (-not $proof.folder_enabled) { throw 'Disabled folder-order command in Outline.' }
    Move-MenuTo $app.Id 'Folders first'
    Start-Sleep -Milliseconds 500
    $proof.sort_size = [ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output 'View-sort.png'))
    Send-Chord $app.Id 'Left'
    $null = Wait-For 'Back in View' {
        -not [ArcForgeDesktop]::PopupContains($app.Id,'Folders first') -and [ArcForgeDesktop]::PopupContains($app.Id,'Exit full screen')
    }
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'View menu dismissed' { -not [ArcForgeDesktop]::Popups($app.Id).Count }
    Start-Sleep -Milliseconds 500
    $proof.stage = 'restore document'
    Send-Chord $app.Id 'F11'
    $null = Wait-For 'initial bounds and real caption after F11' {
        [ArcForgeDesktop]::HasFrameStyle($window) -and
          ([ArcForgeDesktop]::FrameBounds($window) -join ',') -ceq ($proof.start_bounds -join ',')
    } 15
    Shot 'Restored'
    $proof.end_focus = Describe-Element (Get-Focused $app.Id)
    if (-not (Test-Selected $window 'Alpine lake.png')) { throw 'Lost selection on return.' }
    # Use UI Automation to locate the top and bottom of the selected
    # row. Getting the right node back does not prove that the visual
    # focus indicator came back along with it.
    function Read-Outline([string]$id) {
        $state = $report.frames[$id]
        $item = @($state.rows | Where-Object { $_.name -eq 'Alpine lake.png' })
        if ($item.Count -ne 1) { throw "No unique row to measure at $id." }
        $r = $item[0]
        $x = [int]($r.x - $state.bounds[0] + $r.w * 0.4)
        $y = [int]($r.y - $state.bounds[1])
        $image = [System.Drawing.Bitmap]::new((Join-Path $Output "$id.png"))
        try {
            foreach ($edge in @($y,($y + [int]$r.h))) {
                $ink = 0
                foreach ($dy in -2..2) {
                    $c = $image.GetPixel($x,($edge + $dy))
                    if ($c.R -lt 70 -and $c.G -lt 70 -and $c.B -lt 70) { $ink++ }
                }
                $ink
            }
        } finally { $image.Dispose() }
    }
    $proof.before_outline = @(Read-Outline 'B02')
    $proof.after_outline = @(Read-Outline 'Restored')
    if ($proof.before_outline -contains 0 -or $proof.after_outline -contains 0 -or
        -not $proof.end_focus.keyboard_focus -or $proof.end_focus.name -ne 'Alpine lake.png') {
        throw 'Lost the active row or its visible keyboard focus after F11.'
    }
    $proof.stage = 'native Help menu'
    Send-Chord $app.Id 'Alt+H'
    $null = Wait-For 'About ArcForge in Help' { [ArcForgeDesktop]::PopupContains($app.Id, 'About ArcForge') }
    $proof.help = [ArcForgeDesktop]::Popups($app.Id)
    $proof.about_enabled = [ArcForgeDesktop]::PopupEnabled($app.Id,'About ArcForge')
    if (-not $proof.about_enabled) { throw 'About is disabled.' }
    Move-MenuTo $app.Id 'About ArcForge'
    $proof.about_highlighted = [ArcForgeDesktop]::PopupHighlighted($app.Id,'About ArcForge')
    [void][ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output 'About-menu.png'))
    Start-Sleep -Milliseconds 400
    Send-Chord $app.Id 'Enter'
    $proof.stage = 'owned About dialog'
    $dialog = Wait-For 'About ArcForge' {
        $fg = [ArcForgeDesktop]::GetForegroundWindow()
        $proof.observed_windows = [ArcForgeDesktop]::Describe($app.Id)
        $proof.about_focus = Describe-Element (Get-Focused $app.Id)
        if ($fg -ne $window -and [ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id -and (([ArcForgeDesktop]::Title($fg) -eq 'About ArcForge') -or (Find-NamesContaining $fg 'About ArcForge'))) { $fg }
    } 18
    Start-Sleep -Milliseconds 600
    $proof.owned = [ArcForgeDesktop]::Owner($dialog) -eq $window
    if (-not $proof.owned) { throw 'About does not belong to this document.' }
    $proof.about_title = [ArcForgeDesktop]::Title($dialog)
    $proof.about_text = @((Get-Root $dialog).FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name })
    $proof.about_size = [ArcForgeDesktop]::Capture($dialog, $app.Id, (Join-Path $Output 'About.png'))
    if (($proof.about_text -join ' ') -notmatch 'Version \d+\.\d+\.\d+' -or $proof.about_text -notcontains 'OK') { throw 'The product version or OK was missing.' }
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'return to the archive after About' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window }
    Start-Sleep -Milliseconds 600
    $proof.after_about = Describe-Element (Get-Focused $app.Id)
    # Re-enter through the menu while maximized. Restore must recover
    # both the maximized placement and the underlying normal rectangle.
    . "$PSScriptRoot/windows_workspace_display.ps1"
    foreach ($action in 'maximize', 'restore') {
        $proof.stage = "native $action"
        Wait-ArchiveForeground
        $pos = [ArcForgeDesktop]::FrameBounds($window)
        $y = $pos[1] + 22
        $hits = @(foreach ($offset in 177,108,36) {
            [ArcForgeDesktop]::HitTest($window, ($pos[2] - $offset), $y)
        })
        $proof[$action] = @{ hits = $hits; bounds = $pos }
        if (($hits -join ',') -ne '8,9,20') { throw "Caption hit tests before $action returned $hits." }
        [ArcForgeDesktop]::ClickAt($window, ($pos[2] - 108), $y)
        [ArcForgeDesktop]::MovePointer(3, 3)
        $null = Wait-For "the caption button to $action" {
            [WorkspaceDisplay]::IsZoomed($window) -eq ($action -eq 'maximize') -and
                [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Find-Row $window 'Alpine lake.png')
        }
        Start-Sleep -Milliseconds 800
        if ($action -ne 'maximize') { continue }
        $proof.maximized = [ArcForgeDesktop]::FrameBounds($window)
        foreach ($choice in 'Enter full screen','Exit full screen') {
            $proof.stage = "View > $choice"
            Wait-ArchiveForeground
            Send-Chord $app.Id 'Alt+V'
            $null = Wait-For $choice { [ArcForgeDesktop]::PopupContains($app.Id,$choice) }
            Move-MenuTo $app.Id $choice 'Up'
            $proof[$choice] = [ArcForgeDesktop]::Popups($app.Id)
            Start-Sleep -Milliseconds 300
            Send-Chord $app.Id 'Enter'
            $entering = $choice -eq 'Enter full screen'
            $null = Wait-For "applied $choice" {
                $proof.view_frame = [ArcForgeDesktop]::HasFrameStyle($window)
                $proof.view_bounds = [ArcForgeDesktop]::FrameBounds($window)
                $proof.view_zoomed = [WorkspaceDisplay]::IsZoomed($window)
                if ($entering) {
                    -not $proof.view_frame -and
                      ([ArcForgeDesktop]::ClientSize($window) -join ',') -ceq ($screen -join ',')
                } else {
                    $proof.view_frame -and $proof.view_zoomed -and
                      ($proof.view_bounds -join ',') -ceq ($proof.maximized -join ',')
                }
            } 15
            Start-Sleep -Milliseconds 900
            $id = if ($entering) { 'From-maximized' } else { 'Back-to-maximized' }
            $proof[$id] = [ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output "$id.png"))
        }
    }
    $proof.stage = 'return from maximized'
    $null = Wait-For 'original frame after maximize, View full screen, exit and Restore' {
        ([ArcForgeDesktop]::FrameBounds($window) -join ',') -eq ($proof.start_bounds -join ',')
    }
    Shot 'After-menu'
    if (-not (Test-Selected $window 'Alpine lake.png')) { throw 'Lost selection on return from maximized.' }
    $proof.stage = 'passed'
}

function Invoke-SearchRoundTrip {
    Wait-ArchiveForeground
    $state = [ordered]@{ original = [ArcForgeDesktop]::FrameBounds($window) }
    $report.typed_search = $state
    $state.stage = 'Ctrl+F'
    Send-Chord $app.Id 'Ctrl+F'
    $null = Wait-For 'archive search' {
        $focus = Get-Focused $app.Id
        $focus -and $focus.Current.Name -eq 'Search archive' -and
            $focus.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit
    }
    [ArcForgeDesktop]::TypeText($app.Id, 'notes')
    foreach ($phase in 'filtered','fullscreen','returned','about') {
        $state.stage = $phase
        if ($phase -eq 'fullscreen' -or $phase -eq 'returned') {
            Send-Chord $app.Id 'F11'
            $null = Wait-For "search window placement at $phase" {
                $framed = [ArcForgeDesktop]::HasFrameStyle($window)
                $current = [ArcForgeDesktop]::FrameBounds($window)
                if ($phase -eq 'fullscreen') {
                    -not $framed -and ([ArcForgeDesktop]::ClientSize($window) -join ',') -ceq ([ArcForgeDesktop]::Screen() -join ',')
                } else {
                    $framed -and ($current -join ',') -ceq ($state.original -join ',')
                }
            }
        }
        if ($phase -eq 'about') {
            Send-Chord $app.Id 'Alt+H'
            $null = Wait-For 'About menu in a search' { [ArcForgeDesktop]::PopupContains($app.Id, 'About ArcForge') }
            Move-MenuTo $app.Id 'About ArcForge'
            Send-Chord $app.Id 'Enter'
            $dialog = Wait-For 'owned About with OK focused' {
                $front = [ArcForgeDesktop]::GetForegroundWindow()
                if ($front -ne $window -and [ArcForgeDesktop]::Owner($front) -eq $window -and
                     [ArcForgeDesktop]::ProcessOf($front) -eq $app.Id -and
                     (Find-NamesContaining $front 'About ArcForge') -and (Get-Focused $app.Id).Current.Name -eq 'OK') { $front }
            }
            $state.about_size = [ArcForgeDesktop]::Capture($dialog, $app.Id, (Join-Path $Output 'About-OK.png'))
            Send-Chord $app.Id 'Enter'
            $null = Wait-For 'owner after OK' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window }
        }
        $null = Wait-For "one Notes.txt and focused query at $phase" {
            $focus = Get-Focused $app.Id
            $names = @(Get-Rows $window | ForEach-Object { $_.Current.Name })
            $focus -and $focus.Current.Name -eq 'Search archive' -and
                (Get-ElementValue $focus) -ceq 'notes' -and $names.Count -eq 1 -and $names[0] -ceq 'Notes.txt'
        }
        Start-Sleep -Milliseconds 650
        $state[$phase] = [ordered]@{
            focus = Describe-Element (Get-Focused $app.Id)
            rows = @(Get-Rows $window | ForEach-Object { $_.Current.Name })
            bounds = [ArcForgeDesktop]::FrameBounds($window)
            captured = [ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output "Search-$phase.png"))
        }
    }
    $state.stage = 'passed'
    Invoke-SearchMenus
}

# Keep the typed filter alive across both native menu routes. Use the actual
# heading's UIA rectangle before opening the Win32 popup and leave the cursor
# still while the arrow key selects the next popup.
function Invoke-SearchMenus {
    $record = [ordered]@{}
    $report.search_menus = $record
    function Read-NativeMenu([string]$name, [string]$label) {
        $record.stage = $name
        $null = Wait-For $name {
            [ArcForgeDesktop]::Popups($app.Id).Count -eq 1 -and
                [ArcForgeDesktop]::PopupContains($app.Id, $label)
        } 10
        Start-Sleep -Milliseconds 500
        $menus = @([ArcForgeDesktop]::Popups($app.Id))
        $record[$name] = [ordered]@{
            menus = $menus
            labels = @([ArcForgeDesktop]::PopupLabels($app.Id))
            dimensions = [ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output "$name.png"))
        }
        if ($menus.Count -ne 1 -or $record[$name].labels -notcontains $label) {
            throw "Wrong popup at $name."
        }
    }
    # Get-Rows falls back to DataItem in pre-688 archives. These release
    # builds expose the column headers as DataItem even with zero entries.
    function Get-MenuSearchRows {
        Get-Rows $window | Where-Object {
            $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::TreeItem -or
            $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::ListItem
        } | ForEach-Object { $_.Current.Name }
    }
    function Read-Query([string]$name,[string]$text,[int]$count) {
        $record.stage = $name
        $null = Wait-For "focused $text at $name" {
            $f = Describe-Element (Get-Focused $app.Id)
            $rows = @(Get-MenuSearchRows)
            if ($count -eq 0) {
                $button = Find-Typed $window 'Extract results' ([System.Windows.Automation.ControlType]::Button)
                $headers = @(Get-Rows $window | ForEach-Object { $_.Current.Name })
                if (-not $button -or $button.Current.IsEnabled -or
                    ($headers -join ',') -cne 'Name,Size,Packed,Modified' -or
                    (Find-Typed $window 'Extract all' ([System.Windows.Automation.ControlType]::Button))) { return $false }
            }
            -not [ArcForgeDesktop]::Popups($app.Id).Count -and $f -and $f.keyboard_focus -and
                $f.name -eq 'Search archive' -and $f.value -ceq $text -and
                $rows.Count -eq $count -and ($count -eq 0 -or $rows[0] -ceq 'Notes.txt')
        } 10
        Start-Sleep -Milliseconds 500
        $record[$name] = [ordered]@{
            focus = Describe-Element (Get-Focused $app.Id)
            rows = @(Get-MenuSearchRows)
            commands = @(foreach ($label in 'Extract results','Extract all') {
                $button = Find-Typed $window $label ([System.Windows.Automation.ControlType]::Button)
                if ($button) { [ordered]@{ label=$label; enabled=$button.Current.IsEnabled } }
            })
            all_items = @(Get-Rows $window | ForEach-Object { $_.Current.Name })
            popups = @([ArcForgeDesktop]::Popups($app.Id))
            dimensions = [ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output "$name.png"))
        }
    }
    foreach ($entry in 'Alt','F10') {
        Wait-ArchiveForeground
        [ArcForgeDesktop]::MovePointer(3,3)
        Read-Query "$entry-start" 'notes' 1
        $record.stage = "$entry headings"
        Send-Chord $app.Id $entry
        $null = Wait-For 'focus on File with Edit visible' {
            $f = Describe-Element (Get-Focused $app.Id)
            $f -and $f.name -ceq 'File' -and $f.control_type -eq 'Button' -and
                (Find-Typed $window 'Edit' ([System.Windows.Automation.ControlType]::Button))
        }
        $r = (Find-Typed $window 'Edit' ([System.Windows.Automation.ControlType]::Button)).Current.BoundingRectangle
        $x = [int]($r.Left + $r.Width/2)
        $y = [int]($r.Top + $r.Height/2)
        $record["$entry-pointer"] = @($x,$y)
        Send-Chord $app.Id 'Down'
        Read-NativeMenu "$entry-File" 'Open archive'
        [ArcForgeDesktop]::MovePointer($x,$y)
        Read-NativeMenu "$entry-Edit" 'Select all'
        Send-Chord $app.Id 'Right'
        Read-NativeMenu "$entry-View" 'Sort by'
        Send-Chord $app.Id 'Left'
        Read-NativeMenu "$entry-Left" 'Select all'
        Send-Chord $app.Id 'Escape'
        Read-Query "$entry-escape" 'notes' 1
        [ArcForgeDesktop]::TypeText($app.Id,'x')
        Read-Query "$entry-empty" 'notesx' 0
        Send-Chord $app.Id 'Backspace'
        Read-Query "$entry-returned" 'notes' 1
    }
    $record.stage = 'passed'
}
