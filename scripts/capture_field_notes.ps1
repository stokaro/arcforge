# Runs inside check_windows_workspace_scale.ps1's disposable interactive session.
# Use the product EXE, Windows UI Automation and actual keyboard/pointer input.
function Save-FieldNotesWorkspace([string]$Application, [string]$Output) {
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
    function Save-Scene([string]$Scene) {
        $origin = [ArcForgeDesktop]::Origin($window)
        [ArcForgeDesktop]::MovePointer($origin[0] + 450, $origin[1] + 18)
        Start-Sleep -Milliseconds 350
        $manifest.frames[$Scene] = @{
            dpi = [ArcForgeDesktop]::GetDpiForWindow($window)
            pixels = [ArcForgeDesktop]::Capture($window, $process.Id, (Join-Path $Output "$Scene.png"))
        }
    }
    function Press-Control([string]$Name) {
        $control = Wait-For $Name {
            $button = Find-Typed $window $Name ([System.Windows.Automation.ControlType]::Button)
            if ($button -and (Test-Shown $button) -and $button.Current.IsEnabled) { $button }
        }
        $bounds = $control.Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($window, ($bounds.Left + $bounds.Width / 2), ($bounds.Top + $bounds.Height / 2))
    }
    foreach ($theme in @('dark', 'light')) {
        # The dark run writes real files. Give each run its own empty parent.
        $scene = (New-Item -ItemType Directory -Path (Join-Path $fixture "$theme-input")).FullName
        $archive = Join-Path $scene 'Field notes.zip'
        Copy-Item -LiteralPath (Join-Path $fixture 'Field notes.zip') -Destination $archive
        $portable = (New-Item -ItemType Directory -Path (Join-Path $fixture $theme)).FullName
        $screen = [ArcForgeDesktop]::Screen()
        $width = [Math]::Min(1100, $screen[0] - 80)
        $height = [Math]::Min(700, $screen[1] - 90)
        @{ appearance = $theme; window = @{ width = $width; height = $height } } |
            ConvertTo-Json | Set-Content -LiteralPath (Join-Path $portable 'settings.json')
        $start = [Diagnostics.ProcessStartInfo]::new($Application)
        $start.UseShellExecute = $false
        $start.Environment['ARCFORGE_PORTABLE_HOME'] = $portable
        $start.ArgumentList.Add($archive)
        $process = [Diagnostics.Process]::Start($start)
        $window = [IntPtr]::Zero
        try {
            $window = Wait-For 'Field notes.zip in the foreground' {
                $w = [ArcForgeDesktop]::Find($process.Id, 'Field notes.zip', $false)
                if ($w -ne [IntPtr]::Zero) {
                    if ([ArcForgeDesktop]::GetForegroundWindow() -ne $w) {
                        [void][ArcForgeDesktop]::SetForegroundWindow($w)
                    } elseif (Find-Row $w 'Illustrations') { $w }
                }
            } 30
            [ArcForgeDesktop]::MoveIntoView($window)
            $bounds = [ArcForgeDesktop]::FrameBounds($window)
            if ($bounds[0] -lt 0 -or $bounds[1] -lt 0 -or $bounds[2] -gt $screen[0] -or $bounds[3] -gt $screen[1]) {
                throw 'The workspace frame does not fit on the test desktop.'
            }
            Save-Scene "$theme-open"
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
            } else {
                Press-Control 'Extract 3 files'
                $null = Wait-For 'all three paths prepared' {
                    Find-NamesContaining $window 'Illustrations\First light.png'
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
                # Repeat the same selection over the three just-written outputs.
                # Exercise a partial decision, cancel, then retry from scratch.
                $null = Move-FocusTo $process.Id @('Done') -Maximum 10
                Send-Chord $process.Id 'Enter'
                foreach ($attempt in @('cancel', 'resolve')) {
                    $null = Wait-For 'three photos still selected after review' {
                        [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and
                            (Test-Selected $window 'First light.png') -and (Find-Named $window 'Extract 3 files')
                    }
                    $count = 3
                    if ($attempt -eq 'resolve') {
                        # Model a third file arriving from another application
                        # after the two existing outputs have been reviewed.
                        $last = Join-Path $written 'First light.png'
                        $parked = Join-Path $scene 'Arriving.png'
                        Move-Item -LiteralPath $last -Destination $parked
                        $count = 2
                    }
                    Press-Control 'Extract 3 files'
                    $null = Wait-For "$count existing files in the plan" {
                        Find-NamesContaining $window "$count conflicts"
                    } 30
                    Save-Scene "conflicts-$attempt-plan"
                    Press-Control 'Review conflicts…'
                    $review = Wait-For 'the owned conflict dialog with no decisions' {
                        $front = [ArcForgeDesktop]::GetForegroundWindow()
                        if ($front -ne $window -and [ArcForgeDesktop]::ProcessOf($front) -eq $process.Id -and
                            (Find-NamesContaining $front "0 of $count chosen")) { $front }
                    } 30
                    if ($attempt -eq 'cancel') {
                        Send-Chord $process.Id 'Alt+I'
                        Send-Chord $process.Id 'End'
                        $null = Wait-For 'one choice, extraction disabled' {
                            $action = Find-Named $review 'Extract'
                            $action -and -not $action.Current.IsEnabled -and
                                (Find-NamesContaining $review '1 of 3 chosen')
                        }
                        Save-Scene 'conflicts-partial'
                        Send-Chord $process.Id 'Escape'
                        $null = Wait-For 'dismissed conflict sheet' {
                            [ArcForgeDesktop]::GetForegroundWindow() -eq $window
                        }
                        if (@(Get-ChildItem -LiteralPath $written -Recurse -File).Count -ne 3) {
                            throw 'Cancel during review changed the output count.'
                        }
                    } else {
                        foreach ($remaining in @(2, 1)) {
                            Send-Chord $process.Id 'Alt+A'
                            Send-Chord $process.Id 'K'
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
            }
        } catch {
            $manifest.error = $_.Exception.Message
            if ($window -ne [IntPtr]::Zero -and -not $process.HasExited) {
                Save-Scene "$theme-failure"
                $manifest.visible = @(Find-NamesContaining $window '')
            }
            throw
        } finally {
            if (-not $process.HasExited) { $process.Kill(); $null = $process.WaitForExit(5000) }
            $process.Dispose()
            $manifest | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $Output 'field-notes.json')
        }
    }
}
