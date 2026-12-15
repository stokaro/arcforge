# Verify the native Edit menu, text shortcuts, and archive comment staging.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][ValidatePattern('^ArcForgeCapture-[a-f0-9]{32}$')][string]$ExpectedDesktop
)

. "$PSScriptRoot/windows_desktop_input.ps1"
[ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
$Application = [IO.Path]::GetFullPath($Application)
$null = New-Item -ItemType Directory -Path $Output
$archive = Join-Path $Output 'Archive history.zip'
& python -B "$PSScriptRoot/verify_internal_archive_edits.py" generate $archive
if ($LASTEXITCODE -ne 0) { throw 'Could not generate the archive-history fixture.' }
$original = (Get-FileHash -LiteralPath $archive).Hash.ToLowerInvariant()
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$temp = (New-Item -ItemType Directory -Path (Join-Path $Output 'temp')).FullName
@{ appearance = 'light'; window = @{ width = 930; height = 710 };
    pane_sizes = @{ favorites = 215; inspector = 320 } } | ConvertTo-Json -Depth 4 |
    Set-Content -LiteralPath (Join-Path $settings 'settings.json')
$report = [ordered]@{
    status = 'failed'; product = Get-ProductIdentity $Application; desktop = Get-DesktopIdentity
    fixture_sha256 = $original; stage = 'start'; actions = [ordered]@{}
}
$disabled = [Collections.Generic.List[string]]::new()
$app = $null
$workspace = [IntPtr]::Zero

function Save-Frame([string]$Name) {
    [ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
    $null = [ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output "$Name.png"))
}

function Click-Element($Element) {
    if ($Element.Current.IsOffscreen -or -not $Element.Current.IsEnabled) {
        throw "$($Element.Current.Name) does not accept a pointer click."
    }
    $bounds = $Element.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($workspace, [int]($bounds.Left + $bounds.Width / 2),
        [int]($bounds.Top + $bounds.Height / 2), $true)
}

function Select-Member([string]$Name) {
    $null = Select-ArchiveRow $app.Id $Name
    $null = Wait-For "$Name selected" { Test-Selected $workspace $Name }
}

function Test-Status([string]$Text) { @(Find-NamesContaining $workspace $Text).Count -gt 0 }

function Assert-Unchanged {
    if ((Get-FileHash -LiteralPath $archive).Hash.ToLowerInvariant() -cne $original) {
        throw 'Staging modified the source ZIP.'
    }
}

function Wait-Editor([string]$Expected) {
    $null = Wait-For "focused editor with value '$Expected'" {
        $focused = Get-Focused $app.Id
        if ($focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit) {
            $value = Get-ElementValue $focused
            if ($null -eq $value) {
                $pattern = $null
                if ($focused.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$pattern)) {
                    $value = $pattern.DocumentRange.GetText(-1)
                }
            }
            $value -ceq $Expected
        }
    }
}

function Enter-EditorText([string]$Before, [string]$After) {
    Wait-Editor $Before
    Send-Chord $app.Id 'Ctrl+A'
    [ArcForgeDesktop]::TypeText($app.Id, $After)
    Wait-Editor $After
}

function Use-EditMenu([string]$Action) {
    Send-Chord $app.Id 'Alt+E'
    $null = Wait-For "Edit menu containing $Action" { [ArcForgeDesktop]::PopupContains($app.Id, $Action) }
    if (-not [ArcForgeDesktop]::PopupEnabled($app.Id, $Action)) {
        Save-Frame (($report.stage -replace ' ', '-') + '-disabled')
        Send-Chord $app.Id 'Escape'
        return $false
    }
    Move-MenuTo $app.Id $Action
    Send-Chord $app.Id 'Enter'
    $null = Wait-For "Edit menu to close after $Action" { -not [ArcForgeDesktop]::PopupContains($app.Id, $Action) }
    return $true
}

function Verify-TextHistory([string]$Name, [string]$Before, [string]$After) {
    $steps = [Collections.Generic.List[object]]::new()
    $report.actions[$Name] = $steps
    Enter-EditorText $Before $After
    foreach ($step in @(
        @{ label = 'shortcut undo'; keys = 'Ctrl+Z'; value = $Before },
        @{ label = 'shortcut redo'; keys = 'Ctrl+Y'; value = $After },
        @{ label = 'menu undo'; keys = 'Ctrl+Z'; menu = 'Undo'; value = $Before },
        @{ label = 'menu redo'; keys = 'Ctrl+Y'; menu = 'Redo'; value = $After }
    )) {
        $report.stage = "$Name $($step.label)"
        if ($step.ContainsKey('menu')) {
            if (-not (Use-EditMenu $step.menu)) {
                $disabled.Add($report.stage)
                $steps.Add(@{ action = $step.label; enabled = $false })
                Send-Chord $app.Id $step.keys
            }
        } else {
            Send-Chord $app.Id $step.keys
        }
        Wait-Editor $step.value
        if (-not (Test-Status '1 pending new folder')) { throw "$($report.stage) changed archive history." }
        Assert-Unchanged
        $steps.Add(@{ action = $step.label; value = $step.value })
    }
    Save-Frame $Name
}

try {
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.WorkingDirectory = $Output
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
    $start.Environment['RUST_BACKTRACE'] = '1'
    $start.Environment['TEMP'] = $temp
    $start.Environment['TMP'] = $temp
    $start.ArgumentList.Add('--')
    $start.ArgumentList.Add($archive)
    $app = [Diagnostics.Process]::Start($start)
    $workspace = Wait-For 'archive window with the fixture rows' {
        $handle = [ArcForgeDesktop]::Find($app.Id, 'Archive history.zip - ArcForge', $true)
        if ($handle -ne [IntPtr]::Zero -and (Find-Row $handle 'Documents') -and (Find-Row $handle 'Move me.txt')) { $handle }
    } 25
    [ArcForgeDesktop]::MoveIntoView($workspace)
    $null = Wait-For 'the archive workspace to take input focus' {
        [void][ArcForgeDesktop]::SetForegroundWindow($workspace)
        [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace
    }

    $report.stage = 'stage a folder'
    Select-Member 'Documents'
    Send-Chord $app.Id 'Ctrl+Shift+N'
    Enter-EditorText 'New folder' 'Review'
    Send-Chord $app.Id 'Enter'
    $null = Wait-For 'the staged Review folder' { (Find-Row $workspace 'Review') -and (Test-Status '1 pending new folder') }

    $report.stage = 'search'
    Send-Chord $app.Id 'Ctrl+F'
    Verify-TextHistory 'search' '' 'Copy'
    $report.stage = 'close search'
    Send-Chord $app.Id 'Ctrl+A'
    Send-Chord $app.Id 'Backspace'
    Wait-Editor ''
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'the archive workspace after closing Search' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace -and (Find-Row $workspace 'Move me.txt')
    }
    Select-Member 'Move me.txt'
    $report.stage = 'rename'
    Send-Chord $app.Id 'F2'
    Verify-TextHistory 'rename' 'Move me.txt' 'Edited name.txt'
    Send-Chord $app.Id 'Escape'

    $report.stage = 'clear archive selection'
    $null = Wait-For 'original name after canceling Rename' { Find-Row $workspace 'Move me.txt' }
    if (-not (Test-Status 'Archive info')) {
        if (-not (Use-EditMenu 'Select none')) { throw 'Edit > Select none is unavailable.' }
    }
    $null = Wait-For 'the archive inspector' { Test-Status 'Archive info' }
    $report.stage = 'find the archive comment'
    $comment = Wait-For 'the archive comment editor' {
        Find-Typed $workspace 'Comment' ([System.Windows.Automation.ControlType]::Edit)
    }
    Save-Frame 'comment-before-focus'
    $report.stage = 'focus the archive comment'
    Click-Element $comment
    Wait-Editor ''
    Save-Frame 'comment-focused'
    $report.stage = 'comment'
    Verify-TextHistory 'comment' '' 'Delivery note'
    $save = Wait-For 'the inspector Save button' {
        $button = Find-Typed $workspace 'Save' ([System.Windows.Automation.ControlType]::Button)
        if ($button -and (Test-Shown $button)) { $button }
    }
    Click-Element $save
    $null = Wait-For 'the staged archive comment' { Test-Status 'Comment changed' }
    Assert-Unchanged
    $report.actions.comment_staged_source_unchanged = $true
    Save-Frame 'comment-staged'

    $report.stage = 'archive undo and redo'
    Select-Member 'Move me.txt'
    Send-Chord $app.Id 'Ctrl+Z'
    $null = Wait-For 'the comment unstaged and folder still staged' {
        -not (Test-Status 'Comment changed') -and (Test-Status '1 pending new folder')
    }
    Send-Chord $app.Id 'Ctrl+Y'
    $null = Wait-For 'the comment and folder staged again' {
        (Test-Status 'Comment changed') -and (Test-Status '1 pending new folder')
    }
    Assert-Unchanged
    $report.actions.archive_undo_and_redo = $true
    Save-Frame 'archive-redo'
    if ($disabled.Count -gt 0) { throw "Disabled text history actions: $($disabled -join ', ')." }
    $report.status = 'passed'
    $report.Remove('stage')
} finally {
    if ($app -and -not $app.HasExited) {
        if ($report.status -eq 'failed' -and $workspace -ne [IntPtr]::Zero) {
            try { Save-Frame 'failure' } catch { Write-Warning $_ }
        }
        $app.Kill()
        $app.WaitForExit()
    }
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
}
