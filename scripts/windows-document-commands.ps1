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
    $proof.about_title = [ArcForgeDesktop]::Title($dialog)
    $proof.about_text = @((Get-Root $dialog).FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name })
    $proof.about_size = [ArcForgeDesktop]::Capture($dialog, $app.Id, (Join-Path $Output 'About.png'))
    if (($proof.about_text -join ' ') -notmatch 'Version \d+\.\d+\.\d+' -or $proof.about_text -notcontains 'OK') { throw 'The product version or OK was missing.' }
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'return to the archive after About' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window }
    Start-Sleep -Milliseconds 600
    $proof.after_about = Describe-Element (Get-Focused $app.Id)
    $proof.stage = 'passed'
}
