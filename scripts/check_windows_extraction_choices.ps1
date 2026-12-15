# Verify extraction scope, destination, conflict and metadata choices on Win32.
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
$verifier = Join-Path $PSScriptRoot 'verify_extraction_choices.py'
$report = [ordered]@{
    status = 'failed'; product = Get-ProductIdentity $Application; desktop = Get-DesktopIdentity
    cases = [ordered]@{}
}
$cases = @('all-here-ask', 'selected-here-newer', 'all-destination-replace',
    'selected-destination-both', 'selected-destination-skip', 'all-here-folder-ask',
    'all-destination-folder-both', 'all-destination-folder-skip', 'selected-destination-metadata')
$fileChoices = @{ ask = 0; replace = 1; newer = 2; both = 3; skip = 4 }
$folderChoices = @{ merge = 0; ask = 1; both = 2; skip = 3 }
$comboType = [System.Windows.Automation.ControlType]::ComboBox
# IDs from the Win32 extraction form and conflict dialog templates.
$comboIds = @{ 'Placement' = 104; 'If a file exists' = 109; 'If a folder exists' = 111; 'For selected item' = 106 }
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class ArcForgeExtractionReplay {
    [DllImport("user32.dll")]
    public static extern IntPtr GetDlgItem(IntPtr dialog, int id);
}
'@

function Fixture([string]$Verb, [string]$Directory, [string]$Case, [string]$Hash = '') {
    $argsForVerifier = @($verifier, $Verb, $Directory, $Case)
    if ($Hash) { $argsForVerifier += $Hash }
    $json = & python -B @argsForVerifier
    if ($LASTEXITCODE -ne 0) { throw "The $Case verifier failed at $Verb." }
    $json | ConvertFrom-Json
}

function Press([string]$Chord) { Send-Chord $app.Id $Chord }

function Save-Frame([string]$Name, [IntPtr]$Window) {
    [ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
    $null = [ArcForgeDesktop]::Capture($Window, $app.Id, (Join-Path $directory "$Name.png"))
}

function Wait-Dialog([string[]]$Buttons, [string]$Text = '') {
    Wait-For "the foreground dialog with $($Buttons -join ' or ')" {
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

function Click-Element([IntPtr]$Window, $Element) {
    if (-not (Test-Shown $Element) -or -not $Element.Current.IsEnabled) {
        throw "The control $($Element.Current.Name) cannot be clicked."
    }
    $rect = $Element.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($Window, [int]($rect.Left + $rect.Width / 2),
        [int]($rect.Top + $rect.Height / 2), $true)
}

function Combo([IntPtr]$Window, [string]$Name, [int]$Index) {
    $control = Wait-For "the $Name combo box" {
        $handle = [ArcForgeExtractionReplay]::GetDlgItem($Window, $comboIds[$Name])
        if ($handle -eq [IntPtr]::Zero) { return }
        $candidate = [System.Windows.Automation.AutomationElement]::FromHandle($handle)
        if ($candidate -and $candidate.Current.ControlType -eq $comboType -and
            (Test-Shown $candidate) -and $candidate.Current.IsEnabled) { $candidate }
    }
    if (-not $Step.Contains('observed_controls')) { $Step.observed_controls = [ordered]@{} }
    $Step.observed_controls[$Name] = $control.Current.Name
    Click-Element $Window $control
    $menu = $control.GetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern)
    if ($menu.Current.ExpandCollapseState -ne [System.Windows.Automation.ExpandCollapseState]::Expanded) {
        Press 'Alt+Down'
    }
    $null = Wait-For "the expanded $Name list" {
        $menu.Current.ExpandCollapseState -eq [System.Windows.Automation.ExpandCollapseState]::Expanded
    }
    Press 'Home'
    for ($i = 0; $i -lt $Index; $i++) { Press 'Down' }
    Press 'Enter'
    if ([ArcForgeDesktop]::GetForegroundWindow() -ne $Window) { throw "$Name did not return focus to its dialog." }
}

function Activate([string]$Name) {
    $null = Move-FocusTo $app.Id @($Name) -Maximum 65
    Press 'Space'
}

function Open-Extraction {
    Press 'Alt+F'
    $null = Wait-For 'the native File menu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Open archive') }
    Move-MenuTo $app.Id 'Extract'
    Press 'Right'
    $null = Wait-For 'the native Extract submenu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Extract all') }
    Move-MenuTo $app.Id "Extract $($manifest.scope)"
    Press 'Enter'
    $picker = Wait-Dialog @('Select Folder') 'Choose a folder for extraction'
    if ([ArcForgeDesktop]::Owner($picker) -ne $workspace -or [ArcForgeDesktop]::ClassOf($picker) -ne '#32770') {
        throw 'Extraction did not open the owned system folder picker.'
    }
    if ($manifest.location -eq 'destination') {
        $null = Enter-DialogPath $app.Id $destination
        Press 'Enter'
        $clock = [Diagnostics.Stopwatch]::StartNew()
        while ($clock.Elapsed.TotalSeconds -lt 4 -and [ArcForgeDesktop]::GetForegroundWindow() -eq $picker) {
            Start-Sleep -Milliseconds 100
        }
    }
    if ([ArcForgeDesktop]::GetForegroundWindow() -eq $picker) { Activate 'Select Folder' }
    $form = Wait-Dialog @('Continue…')
    if ($manifest.scope -eq 'all') { Combo $form 'Placement' 0 }
    if ($manifest.file_policy -ne 'ask') {
        Combo $form 'If a file exists' $fileChoices[$manifest.file_policy]
    }
    if ($manifest.folder_policy -ne 'merge') {
        Combo $form 'If a folder exists' $folderChoices[$manifest.folder_policy]
    }
    Save-Frame '01-extraction-options' $form
    Activate 'Continue'
    $null = Wait-Dialog @('Extract') 'Extract archive entries'
    if ($manifest.metadata) { Activate 'Review metadata' } else { Activate 'Extract' }
}

function Choose-Conflict([IntPtr]$Window, [string]$Name, [int]$Index) {
    $row = Wait-For "the conflict for $Name" {
        $candidate = Find-Named $Window $Name
        if ($candidate -and (Test-Shown $candidate)) { $candidate }
    }
    Click-Element $Window $row
    Combo $Window 'For selected item' $Index
}

function Replay([string]$Case, $Step) {
    $directory = Join-Path $Output $Case
    $Step.stage = 'prepare fixture'
    $manifest = Fixture 'prepare' $directory $Case
    $Step.fixture = $manifest
    $archive = Join-Path $directory 'Source/Extraction choices.zip'
    $destination = if ($manifest.location -eq 'here') {
        Join-Path $directory 'Source'
    } else {
        Join-Path $directory 'Source/Destination'
    }
    $settings = (New-Item -ItemType Directory -Path (Join-Path $directory 'settings')).FullName
    [IO.File]::WriteAllText((Join-Path $settings 'settings.json'),
        '{"appearance":"light","window":{"width":930,"height":710}}')
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
    $start.ArgumentList.Add('--')
    $start.ArgumentList.Add($archive)
    $app = [Diagnostics.Process]::Start($start)
    $workspace = [IntPtr]::Zero
    try {
        $Step.stage = 'select the archive scope'
        $workspace = Wait-For 'the extraction fixture to show Reports and Cover' {
            $handle = [ArcForgeDesktop]::Find($app.Id, 'Extraction choices.zip - ArcForge', $true)
            if ($handle -ne [IntPtr]::Zero -and (Find-Row $handle 'Reports') -and (Find-Row $handle 'Cover.txt')) { $handle }
        } 30
        [ArcForgeDesktop]::MoveIntoView($workspace)
        $null = Wait-For 'the fixture window in the foreground' {
            [void][ArcForgeDesktop]::SetForegroundWindow($workspace)
            [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace
        }
        if ($manifest.scope -eq 'selected') {
            $null = Select-ArchiveRow $app.Id 'Reports'
            $null = Wait-For 'only the Reports folder selected' {
                (Test-Selected $workspace 'Reports') -and -not (Test-Selected $workspace 'Cover.txt')
            }
        }
        $Step.stage = 'choose location and conflict policies'
        Open-Extraction
        if ($Case -ceq 'all-here-ask') {
            $Step.stage = 'dismiss the first conflict review'
            $null = Wait-Dialog @('Cancel') 'Existing items'
            $Step.before_review_acceptance = Fixture 'verify-canceled-review' $directory $Case $manifest.archive_sha256
            Activate 'Cancel'
            $null = Wait-For 'focus after canceling the conflict review' {
                [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace
            }
            $Step.canceled_review = Fixture 'verify-canceled-review' $directory $Case $manifest.archive_sha256
            Open-Extraction
        }
        if ($Case -in @('all-here-ask', 'all-here-folder-ask')) {
            $Step.stage = 'make independent choices in the conflict review'
            $review = Wait-Dialog @('Cancel') 'Existing items'
            $null = Fixture 'verify-canceled-review' $directory $Case $manifest.archive_sha256
            if ($manifest.folder_policy -eq 'ask') {
                Choose-Conflict $review 'Reports' 1
                Save-Frame '02-folder-conflict-review' $review
                Activate 'Extract'
                $review = Wait-For 'the file decisions after choosing Merge for the folder' {
                    $foreground = [ArcForgeDesktop]::GetForegroundWindow()
                    if ($foreground -ne [IntPtr]::Zero -and [ArcForgeDesktop]::ProcessOf($foreground) -eq $app.Id -and
                        (Find-Named $foreground 'Reports/Older.txt')) { $foreground }
                }
                $Step.before_file_decisions = Fixture 'verify-canceled-review' $directory $Case $manifest.archive_sha256
            }
            Choose-Conflict $review 'Reports/Older.txt' 1
            Choose-Conflict $review 'Reports/Newer.txt' 3
            Save-Frame '02-conflict-review' $review
            Activate 'Extract'
        }
        if ($manifest.metadata) {
            $Step.stage = 'review the native metadata plan'
            $review = Wait-Dialog @('Extract with metadata')
            Save-Frame '02-metadata-review' $review
            Activate 'Extract with metadata'
        }
        $Step.stage = 'verify the completion report and persisted output'
        $terminal = Wait-Dialog @('Done') 'Extraction complete'
        Save-Frame '03-extraction-report' $terminal
        $Step.observed = Fixture 'verify' $directory $Case $manifest.archive_sha256
        Activate 'Done'
        $null = Wait-For 'focus back in the archive after Done' { [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace }
        $Step.workspace_focused_after_report = $true
        $Step.Remove('stage')
    } catch {
        $Step.error = $_.Exception.Message
        try {
            $foreground = [ArcForgeDesktop]::GetForegroundWindow()
            if ([ArcForgeDesktop]::ProcessOf($foreground) -eq $app.Id) { Save-Frame 'failure' $foreground }
        } catch { Write-Warning $_ }
    } finally {
        if (-not $app.HasExited) { $app.Kill(); $app.WaitForExit() }
    }
}

try {
    foreach ($case in $cases) {
        $step = [ordered]@{}
        $report.cases[$case] = $step
        Replay $case $step
    }
    if (@($report.cases.Values | Where-Object { $_.Contains('error') }).Count) {
        throw 'One or more extraction choices failed. See replay.json.'
    }
    $report.status = 'passed'
} finally {
    $report | ConvertTo-Json -Depth 9 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
}
