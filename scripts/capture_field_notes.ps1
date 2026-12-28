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
        Move-PointerAside $window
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
    foreach ($theme in @('light', 'dark')) {
        $portable = (New-Item -ItemType Directory -Path (Join-Path $fixture $theme)).FullName
        @{ appearance = $theme; window = @{ width = 1100; height = 700 } } |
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
            Save-Scene "$theme-open"
            $null = Select-ArchiveRow $process.Id 'Illustrations'
            if (-not (Find-Row $window 'Alpine lake.png')) {
                Send-Chord $process.Id 'Right'
                $null = Wait-For 'expanded Illustrations' { Find-Row $window 'Alpine lake.png' }
            }
            $null = Select-ArchiveRow $process.Id 'Alpine lake.png'
            $null = Wait-For 'Alpine lake selected' { Test-Selected $window 'Alpine lake.png' }
            $null = Wait-For 'loaded file properties' { Find-NamesContaining $window 'bytes' }
            Save-Scene "$theme-preview"
            Send-Chord $process.Id 'Shift+Down'
            $null = Wait-For 'two files selected' { Test-Selected $window 'Blue hour.png' }
            Send-Chord $process.Id 'Shift+Down'
            $null = Wait-For 'three files selected' { Find-Named $window 'Extract 3 files' }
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
            if ((Test-Path (Join-Path $fixture 'Illustrations')) -or
                (Test-Path (Join-Path $fixture 'Field notes-extracted')) -or
                (Get-FileHash -LiteralPath $archive).Hash -cne $hash) { throw 'Review changed the fixture.' }
            $manifest["$theme-cancel"] = 'unchanged'
        } catch {
            $manifest.error = $_.Exception.Message
            if ($window -ne [IntPtr]::Zero) {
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
