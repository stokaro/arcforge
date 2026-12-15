# Drag-move, modifier-drag-copy, and save a new ZIP folder on native Windows.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][ValidatePattern('^ArcForgeCapture-[a-f0-9]{32}$')][string]$ExpectedDesktop
)

. "$PSScriptRoot/windows_desktop_input.ps1"
[ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
$Application = [IO.Path]::GetFullPath($Application)
$null = New-Item -ItemType Directory -Path $Output
$archive = Join-Path $Output 'Internal edits.zip'
$saved = Join-Path $Output 'Internal edits edited.zip'
& python -B "$PSScriptRoot/verify_internal_archive_edits.py" generate $archive
if ($LASTEXITCODE -ne 0) { throw 'Could not generate the internal-edit fixture.' }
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
$app = $null
$workspace = [IntPtr]::Zero

function Save-Frame([string]$Name, [IntPtr]$Window = $workspace) {
    [ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
    $null = [ArcForgeDesktop]::Capture($Window, $app.Id, (Join-Path $Output "$Name.png"))
}

function Row-Point([string]$Name) {
    $row = Wait-For "the visible $Name row" { Find-Row $workspace $Name }
    $bounds = $row.Current.BoundingRectangle
    # Empty horizontal space beside a name starts marquee selection.
    [int]($bounds.Left + [Math]::Min(58, $bounds.Width / 4))
    [int]($bounds.Top + $bounds.Height / 2)
}

function Wait-Staged([string]$Name, [string]$Status) {
    $null = Wait-For "the staged $Name and $Status" {
        (Find-Row $workspace $Name) -and @(Find-NamesContaining $workspace $Status).Count -gt 0
    }
    if ((Get-FileHash -LiteralPath $archive).Hash.ToLowerInvariant() -cne $original) {
        throw 'Staging modified the source ZIP.'
    }
}

function Drag-Entry([string]$Name, [string]$Folder, [bool]$Copy) {
    if (-not (Find-Row $workspace $Name)) { Send-Chord $app.Id 'Alt+Up' }
    $from = @(Row-Point $Name)
    $to = @(Row-Point $Folder)
    [ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
    [ArcForgeDesktop]::ClickAt($workspace, $from[0], $from[1], $true)
    $null = Wait-For "the $Name drag source selected" { Test-Selected $workspace $Name }
    [ArcForgeDesktop]::DragWithin($workspace, $from[0], $from[1], $to[0], $to[1], $Copy)
}

try {
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.WorkingDirectory = $Output
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
    $start.Environment['TEMP'] = $temp
    $start.Environment['TMP'] = $temp
    $start.ArgumentList.Add('--')
    $start.ArgumentList.Add($archive)
    $app = [Diagnostics.Process]::Start($start)
    $workspace = Wait-For 'archive window with the fixture rows' {
        $handle = [ArcForgeDesktop]::Find($app.Id, 'Internal edits.zip - ArcForge', $true)
        if ($handle -ne [IntPtr]::Zero -and (Find-Row $handle 'Documents') -and (Find-Row $handle 'Media')) { $handle }
    } 25
    [ArcForgeDesktop]::MoveIntoView($workspace)
    $null = Wait-For 'the archive workspace to take input focus' {
        [void][ArcForgeDesktop]::SetForegroundWindow($workspace)
        [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace
    }

    $report.stage = 'new folder'
    $documents = @(Row-Point 'Documents')
    [ArcForgeDesktop]::ClickAt($workspace, $documents[0], $documents[1], $true)
    $null = Wait-For 'the Documents row selected' { Test-Selected $workspace 'Documents' }
    Send-Chord $app.Id 'Ctrl+Shift+N'
    $null = Wait-For 'the focused default folder name' {
        (Get-ElementValue (Get-Focused $app.Id)) -ceq 'New folder'
    }
    [ArcForgeDesktop]::TypeText($app.Id, 'Review')
    $null = Wait-For 'the typed folder name' { (Get-ElementValue (Get-Focused $app.Id)) -ceq 'Review' }
    Send-Chord $app.Id 'Enter'
    Wait-Staged 'Review' '1 pending new folder'
    Save-Frame '01-new-folder'
    $report.actions.new_folder = 'Documents/Review/'

    $report.stage = 'move'
    Drag-Entry 'Move me.txt' 'Documents' $false
    Wait-Staged 'Move me.txt' '1 pending rename or move'
    Save-Frame '02-drag-move'
    $report.actions.pointer_move = 'Documents/Move me.txt'

    $report.stage = 'copy'
    Drag-Entry 'Copy me.txt' 'Media' $true
    Wait-Staged 'Copy me.txt' '1 pending copy'
    Save-Frame '03-control-drag-copy'
    $report.actions.control_pointer_copy = 'Media/Copy me.txt'

    $report.stage = 'save as'
    Send-Chord $app.Id 'Ctrl+Shift+S'
    $dialog = Wait-For 'the owned system Save ZIP As dialog' {
        $handle = [ArcForgeDesktop]::GetForegroundWindow()
        if ($handle -ne $workspace -and [ArcForgeDesktop]::Owner($handle) -eq $workspace -and
            [ArcForgeDesktop]::ClassOf($handle) -eq '#32770' -and [ArcForgeDesktop]::Title($handle) -eq 'Save ZIP As' -and
            (Find-Named $handle 'Save')) { $handle }
    }
    $null = Enter-DialogPath $app.Id $saved
    Save-Frame '04-save-chooser' $dialog
    Send-Chord $app.Id 'Enter'
    $null = Wait-For 'the saved copy open in the original window' {
        (Test-Path -LiteralPath $saved -PathType Leaf) -and [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace -and
            [ArcForgeDesktop]::Title($workspace) -ceq 'Internal edits edited.zip - ArcForge'
    } 30
    Save-Frame '05-saved-copy'
    $verification = & python -B "$PSScriptRoot/verify_internal_archive_edits.py" verify $archive $original $saved
    if ($LASTEXITCODE -ne 0) { throw 'The saved copy did not pass independent archive verification.' }
    $report.verification = $verification | ConvertFrom-Json
    $report.save_picker = 'owned Win32 Save ZIP As'
    Send-Chord $app.Id 'Alt+F4'
    if (-not $app.WaitForExit(8000)) { throw 'ArcForge did not close normally.' }
    $report.status = 'passed'
    $report.Remove('stage')
} finally {
    if ($app -and -not $app.HasExited) {
        if ($workspace -ne [IntPtr]::Zero) {
            try { Save-Frame 'failure' } catch { Write-Warning $_ }
        }
        $app.Kill()
        $app.WaitForExit()
    }
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
}
