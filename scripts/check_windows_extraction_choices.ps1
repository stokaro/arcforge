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
# IDs from the Win32 extraction form and conflict dialog templates.
$comboIds = @{ 'Placement' = 104; 'If a file exists' = 109; 'If a folder exists' = 111; 'For selected item' = 106 }
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class ArcForgeExtractionReplay {
    [DllImport("user32.dll")]
    public static extern IntPtr GetDlgItem(IntPtr dialog, int id);
    [StructLayout(LayoutKind.Sequential)]
    private struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr window, out Rect bounds);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32.dll")] private static extern IntPtr SendMessageW(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);

    public static int[] DropButton(IntPtr window) {
        if (!GetWindowRect(window, out var bounds)) throw new InvalidOperationException("The combo box has no bounds.");
        return new[] { bounds.Right - 8, (bounds.Top + bounds.Bottom) / 2 };
    }

    public static bool IsOpen(IntPtr window) {
        return SendMessageW(window, 0x0157, IntPtr.Zero, IntPtr.Zero) != IntPtr.Zero; // CB_GETDROPPEDSTATE
    }

    public static int SelectedIndex(IntPtr window) {
        return SendMessageW(window, 0x0147, IntPtr.Zero, IntPtr.Zero).ToInt32(); // CB_GETCURSEL
    }

    public static int ChoiceCount(IntPtr window) {
        return SendMessageW(window, 0x0146, IntPtr.Zero, IntPtr.Zero).ToInt32(); // CB_GETCOUNT
    }

    public static int ConflictCount(IntPtr list) {
        return SendMessageW(list, 0x1004, IntPtr.Zero, IntPtr.Zero).ToInt32(); // LVM_GETITEMCOUNT
    }

    public static int SelectedConflict(IntPtr list) {
        return SendMessageW(list, 0x100C, new IntPtr(-1), new IntPtr(2)).ToInt32(); // LVM_GETNEXTITEM, LVNI_SELECTED
    }

    public static int[] FirstConflict(IntPtr list) {
        var header = SendMessageW(list, 0x101F, IntPtr.Zero, IntPtr.Zero); // LVM_GETHEADER
        if (!GetWindowRect(header, out var bounds))
            throw new InvalidOperationException("The conflict list has no header.");
        return new[] { bounds.Left + 12, bounds.Bottom + 8 };
    }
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

function Combo([IntPtr]$Window, [string]$Name, [int]$Index) {
    $handle = Wait-For "the $Name combo box" {
        $child = [ArcForgeExtractionReplay]::GetDlgItem($Window, $comboIds[$Name])
        if ($child -ne [IntPtr]::Zero -and [ArcForgeDesktop]::ClassOf($child) -ceq 'ComboBox' -and
            [ArcForgeExtractionReplay]::IsWindowVisible($child) -and [ArcForgeExtractionReplay]::IsWindowEnabled($child)) {
            $child
        }
    }
    $position = [ArcForgeExtractionReplay]::DropButton($handle)
    $originalCount = [ArcForgeExtractionReplay]::ChoiceCount($handle)
    [ArcForgeDesktop]::ClickAt($Window, $position[0], $position[1], $true)
    $null = Wait-For "the expanded $Name list" { [ArcForgeExtractionReplay]::IsOpen($handle) }
    Press 'Home'
    for ($i = 0; $i -lt $Index; $i++) { Press 'Down' }
    Press 'Enter'
    # The conflict list removes its "Choose an action" entry when the
    # workspace acknowledges the decision. Option combos keep their items.
    $settledIndex = $Index
    $settledCount = $originalCount
    if ($Name -ceq 'For selected item') {
        $settledIndex--
        $settledCount--
    }
    $null = Wait-For "$Name at acknowledged choice $settledIndex" {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $Window -and
            [ArcForgeExtractionReplay]::SelectedIndex($handle) -eq $settledIndex -and
            [ArcForgeExtractionReplay]::ChoiceCount($handle) -eq $settledCount -and
            -not [ArcForgeExtractionReplay]::IsOpen($handle)
    }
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

function Wait-Conflicts([int]$Count) {
    Wait-For "$Count rows in the foreground conflict review" {
        $window = [ArcForgeDesktop]::GetForegroundWindow()
        if ($window -eq [IntPtr]::Zero -or [ArcForgeDesktop]::ProcessOf($window) -ne $app.Id -or
            [ArcForgeDesktop]::Title($window) -cne 'Existing items') { return }
        $list = [ArcForgeExtractionReplay]::GetDlgItem($window, 104)
        if ($list -ne [IntPtr]::Zero -and [ArcForgeDesktop]::ClassOf($list) -ceq 'SysListView32' -and
            [ArcForgeExtractionReplay]::ConflictCount($list) -eq $Count) { $window }
    } 25
}

function Choose-Conflict([IntPtr]$Window, [int]$Row, [string]$Path, [int]$Index) {
    $list = [ArcForgeExtractionReplay]::GetDlgItem($Window, 104)
    $position = [ArcForgeExtractionReplay]::FirstConflict($list)
    [ArcForgeDesktop]::ClickAt($Window, $position[0], $position[1], $true)
    Press 'Home'
    for ($i = 0; $i -lt $Row; $i++) { Press 'Down' }
    $null = Wait-For "the native selection for $Path" { [ArcForgeExtractionReplay]::SelectedConflict($list) -eq $Row }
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
            $null = Fixture 'verify-canceled-review' $directory $Case $manifest.archive_sha256
            if ($manifest.folder_policy -eq 'ask') {
                $review = Wait-Conflicts 1
                Choose-Conflict $review 0 'Reports' 1
                Save-Frame '02-folder-conflict-review' $review
                Activate 'Extract'
                $review = Wait-Conflicts 2
                $Step.before_file_decisions = Fixture 'verify-canceled-review' $directory $Case $manifest.archive_sha256
            } else {
                $review = Wait-Conflicts 2
            }
            # The fixture's conflict paths are in lexical order. The independent
            # verifier checks distinct bytes and names, so swapped choices fail.
            Choose-Conflict $review 0 'Reports/Newer.txt' 3
            Choose-Conflict $review 1 'Reports/Older.txt' 1
            Save-Frame '02-conflict-review' $review
            Activate 'Extract'
        }
        if ($manifest.metadata) {
            $Step.stage = 'review the native metadata plan'
            $review = Wait-Dialog @('Extract with Metadata') 'Review Extraction Metadata'
            Save-Frame '02-metadata-review' $review
            Activate 'Extract with Metadata'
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
