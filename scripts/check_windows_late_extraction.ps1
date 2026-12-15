# Cancel a real extraction during its final member and verify the retained files.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][ValidatePattern('^ArcForgeCapture-[a-f0-9]{32}$')][string]$ExpectedDesktop
)

. "$PSScriptRoot/windows_desktop_input.ps1"
[ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
$Application = [IO.Path]::GetFullPath($Application)
$Output = [IO.Path]::GetFullPath($Output)
$null = New-Item -ItemType Directory -Path $Output
$archive = Join-Path $Output 'Late extraction.zip'
$destination = Join-Path $Output 'Late extraction-extracted'
$verifier = Join-Path $PSScriptRoot 'verify_late_extraction.py'
$generated = & python -B $verifier generate $archive
if ($LASTEXITCODE -ne 0) { throw 'Could not generate the late extraction fixture.' }
$manifest = $generated | ConvertFrom-Json
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$temp = (New-Item -ItemType Directory -Path (Join-Path $Output 'temp')).FullName
@{ appearance = 'light'; window = @{ width = 930; height = 710 } } | ConvertTo-Json -Depth 3 |
    Set-Content -LiteralPath (Join-Path $settings 'settings.json')
$report = [ordered]@{
    status = 'failed'; product = Get-ProductIdentity $Application; desktop = Get-DesktopIdentity
    fixture = $manifest; stage = 'open archive'
}
$app = $null
$workspace = [IntPtr]::Zero

function Press([string]$Chord) { Send-Chord $app.Id $Chord }

function Save-Frame([string]$Name, [IntPtr]$Window = $workspace) {
    [ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
    $null = [ArcForgeDesktop]::Capture($Window, $app.Id, (Join-Path $Output "$Name.png"))
}

function Wait-Dialog([string[]]$Buttons, [string]$Text = '') {
    Wait-For "the foreground extraction dialog with $($Buttons -join ' or ')" {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        if ($foreground -eq [IntPtr]::Zero -or [ArcForgeDesktop]::ProcessOf($foreground) -ne $app.Id) { return }
        foreach ($name in $Buttons) {
            if ((Find-Named $foreground $name) -and (-not $Text -or
                @(Find-NamesContaining $foreground $Text).Count -gt 0 -or
                [ArcForgeDesktop]::Title($foreground).Contains($Text, [StringComparison]::OrdinalIgnoreCase))) {
                return $foreground
            }
        }
    } 25
}

try {
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.WorkingDirectory = $Output
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
    $start.Environment['ARCFORGE_CAPTURE_LATE_EXTRACTION'] = $archive
    $start.Environment['TEMP'] = $temp
    $start.Environment['TMP'] = $temp
    $start.ArgumentList.Add('--')
    $start.ArgumentList.Add($archive)
    $app = [Diagnostics.Process]::Start($start)
    $workspace = Wait-For 'archive window with all fixture members' {
        $handle = [ArcForgeDesktop]::Find($app.Id, 'Late extraction.zip - ArcForge', $true)
        if ($handle -ne [IntPtr]::Zero -and (Find-Row $handle '01-index.bin') -and (Find-Row $handle '04-payload.bin')) { $handle }
    } 25
    [ArcForgeDesktop]::MoveIntoView($workspace)
    $null = Wait-For 'the archive workspace in the foreground' {
        [void][ArcForgeDesktop]::SetForegroundWindow($workspace)
        [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace
    }

    $report.stage = 'choose the folder for Extract all'
    Press 'Alt+F'
    $null = Wait-For 'the native File menu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Open archive') }
    Move-MenuTo $app.Id 'Extract'
    Press 'Right'
    $null = Wait-For 'the native Extract submenu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Extract all') }
    Move-MenuTo $app.Id 'Extract all'
    Press 'Enter'
    $picker = Wait-Dialog @('Select Folder') 'Choose a folder for extraction'
    if ([ArcForgeDesktop]::Owner($picker) -ne $workspace -or [ArcForgeDesktop]::ClassOf($picker) -ne '#32770') {
        throw 'Extraction did not open the owned system folder picker.'
    }
    $null = Enter-DialogPath $app.Id $Output
    Press 'Enter'
    if ([ArcForgeDesktop]::GetForegroundWindow() -eq $picker) {
        $null = Move-FocusTo $app.Id @('Select Folder')
        Press 'Enter'
    }

    $report.stage = 'confirm extraction'
    $null = Wait-Dialog @('Continue…')
    $null = Move-FocusTo $app.Id @('Continue') -Maximum 80
    Press 'Enter'
    $null = Wait-Dialog @('Extract') 'Extract archive entries'
    $null = Move-FocusTo $app.Id @('Extract')
    Press 'Enter'

    $report.stage = 'observe late progress'
    $report.before_cancel = Wait-For 'three completed files and a partial fourth file' {
        $sample = & python -B $verifier sample $destination
        if ($LASTEXITCODE -eq 0) { $sample | ConvertFrom-Json }
    } 30
    $progress = Wait-Dialog @('Cancel extraction', 'Cancel') 'Writing and checking files'
    Save-Frame '01-late-extraction' $progress
    $null = Move-FocusTo $app.Id @('Cancel extraction', 'Cancel')
    # The progress dialog has no default action. Space presses its focused
    # push button, while Enter is reserved for a dialog's default action.
    Press 'Space'

    $report.stage = 'canceled extraction report'
    $terminal = Wait-Dialog @('Done') 'Extraction canceled'
    Save-Frame '02-canceled-report' $terminal
    $verified = & python -B $verifier verify $archive $manifest.archive_sha256 $destination
    if ($LASTEXITCODE -ne 0) { throw 'The retained output did not match the ZIP fixture.' }
    $report.retained = $verified | ConvertFrom-Json
    if ($report.retained.partial_bytes -lt $report.before_cancel.partial_bytes) { throw 'Cancel lost previously written bytes.' }

    $report.stage = 'workspace focus and terminal status'
    $null = Move-FocusTo $app.Id @('Done')
    Press 'Enter'
    $expected = 'Extraction canceled; the new directory retains completed and partial output.'
    $null = Wait-For 'focus and the canceled status back in the archive workspace' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace -and
            @(Find-NamesContaining $workspace $expected).Count -gt 0
    }
    $report.status_text = $expected
    $report.workspace_focused_after_report = $true
    Save-Frame '03-retained-output-status'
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
