# Capture Select by filter, the presets and the actions afterward on Windows,
# with the scenes and names of capture_macos_filters_presets.swift. Every
# action is a SendInput keyboard event. The report names the control that has
# the focus after each step. The script types a filter's value and checks that
# the list follows while the field has the keyboard, and that the archive,
# the sources and the program of a preset do what the windows say.
# -CheckWorkspace stops after selecting the matches and checking both Revert
# decisions with icons only. It never runs preset actions.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [ValidateSet('light', 'dark')][string]$Appearance = 'light',
    [switch]$CheckWorkspace
)

. "$PSScriptRoot/windows_desktop_input.ps1"
Add-Type -AssemblyName System.Windows.Forms
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive) {
    throw 'The captures require a disposable interactive GitHub-hosted Windows desktop.'
}
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class ArcForgeControls
{
    delegate bool Visitor(IntPtr hwnd, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, Visitor visitor, IntPtr state);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr SendMessageTimeoutW(IntPtr hwnd, uint message, IntPtr size, StringBuilder text, uint flags, uint timeout, out IntPtr result);

    // The texts of the visible controls in a window.
    public static string[] Texts(IntPtr window)
    {
        var texts = new List<string>();
        EnumChildWindows(window, (child, state) => {
            var text = new StringBuilder(2048);
            if (IsWindowVisible(child)) SendMessageTimeoutW(child, 0x000D, (IntPtr)text.Capacity, text, 2, 1000, out _);
            if (text.Length != 0) texts.Add(text.ToString());
            return true;
        }, IntPtr.Zero);
        return texts.ToArray();
    }
}
'@
$Application = [IO.Path]::GetFullPath($Application)
$null = New-Item -ItemType Directory -Path $Output
$Output = (Resolve-Path -LiteralPath $Output).Path
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$env:ARCFORGE_PORTABLE_HOME = $settings
# PowerShell reads a curly quote in the code as the end of a string.
$open, $shut = [char]0x201C, [char]0x201D

# The files of the run, in a short path, because some windows show it.
$work = Join-Path ([IO.Path]::GetPathRoot($env:RUNNER_TEMP)) "Work-$Appearance"
foreach ($folder in 'Shelf', 'Inbox', 'Done', 'Reports', 'Tools') {
    $null = New-Item -ItemType Directory -Path (Join-Path $work $folder)
}
$summary = Join-Path $work 'Reports\Summary.txt'
[IO.File]::WriteAllText($summary, "All notes are in.`n" * 30)
# The extraction skips this file, so the archive has to stay.
$kept = Join-Path $work 'Inbox\Plan.txt'
[IO.File]::WriteAllText($kept, "An older plan.`n")
$copier = Join-Path $work 'Tools\Copy to server.ps1'
[IO.File]::WriteAllText($copier, @'
# Copies a new archive to the server, when its folder is connected.
param([string]$Archive)
$server = Join-Path $PSScriptRoot '..\Server'
if (-not (Test-Path -LiteralPath $server)) {
    [Console]::Error.WriteLine('The server is not connected.')
    exit 1
}
Copy-Item -LiteralPath $Archive -Destination $server
'@)
$archive = Join-Path $work 'Field notes.zip'
$python = (Get-Command python, python3 -CommandType Application -ErrorAction SilentlyContinue)[0].Source
$code = @'
import sys, zipfile
with zipfile.ZipFile(sys.argv[1], "x") as archive:
    def add(name, data, month):
        entry = zipfile.ZipInfo(name, (2026, month, 15, 10, 30, 0))
        entry.compress_type = zipfile.ZIP_DEFLATED
        archive.writestr(entry, data)
    noise = bytes((index * index * 7 + index // 3) % 251 for index in range(160000))
    add("Plan.txt", "Harbor, old town, forest.\n", 1)
    for day in range(1, 5):
        add(f"Notes/Day {day}.txt", f"Field notes, day {day}.\n" * 40 * day, 2)
        add(f"Photos/Day {day}/Harbor {day}.jpg", noise[day:][:9000 * day], 3)
        add(f"Photos/Day {day}/Harbor {day}.raw", noise[:40000 * day], 3)
    add("Photos/.DS_Store", bytes(6148), 3)
    add("Drafts/", b"", 4)
'@
& $python -I -c $code $archive
if ($LASTEXITCODE) { throw 'The archive was not made.' }

function New-Saved([string]$Name, $Value) {
    $hash = [Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($Name))
    [ordered]@{ id = [Convert]::ToHexString($hash).ToLowerInvariant().Substring(0, 32); name = $Name; value = $Value }
}
$glob = { param($value) @{ test = 'glob'; value = $value } }
$small = New-Saved 'Small parts' @{ version = 1; kind = 'create'; format = 'rar'; level = 5
    volume_size = 100000000; recovery_record = 3 }
$document = [ordered]@{
    appearance = $Appearance
    window = @{ width = 980; height = 640 }
    filters = @(
        (New-Saved 'Photos without previews' @{ version = 1; include = @{ path = & $glob 'Photos/**' }
            exclude = @{ any = @(@{ name = & $glob '*.jpg' }, @{ name = @{ test = 'is'; value = '.DS_Store' } }) } }),
        (New-Saved 'Large files of this year' @{ version = 1; include = @{ all = @(
                    @{ size = @{ test = 'larger_than'; value = 50000 } },
                    @{ modified = @{ test = 'since'; value = '2026-01-01' } }) } })
    )
    presets = @(
        (New-Saved 'Notes for the Server' @{ version = 1; kind = 'create'; format = '7z'
            destination = @{ place = 'folder'; folder = Join-Path $work 'Shelf' }
            filter = @{ version = 1; include = 'everything'; exclude = @{ name = & $glob '*.log' } }
            after = @{ version = 1
                programs = @(@{ program = "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe"
                        arguments = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $copier, '{archive}') })
                sources = @{ action = 'move'; folder = Join-Path $work 'Done' } } }),
        $small,
        (New-Saved 'Unpack and file away' @{ version = 1; kind = 'extract'
            destination = @{ place = 'folder'; folder = Join-Path $work 'Inbox' }
            placement = 'existing_folder'; existing_files = 'skip'; preserve_metadata = $true
            after = @{ version = 1; sources = @{ action = 'move'; folder = Join-Path $work 'Done' } } })
    )
    default_presets = @{ create = $small.id }
}
if ($CheckWorkspace) {
    $document.desktop_toolbar = @{ labels = 'icons'; items = @() }
    $document.window.width = 1180
    $document.Remove('presets')
    $document.Remove('default_presets')
}
[IO.File]::WriteAllText((Join-Path $settings 'settings.json'), (ConvertTo-Json -Depth 12 -Compress $document))

$report = [ordered]@{
    status = 'failed'
    stage = 'start'
    appearance = $Appearance
    input = 'SendInput keyboard events'
    focus = 'Microsoft Active Accessibility in the Win32 windows, UI Automation in the archive window'
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    steps = [Collections.Generic.List[object]]::new()
    frames = [Collections.Generic.List[object]]::new()
}
$app = $null
$workspace = [IntPtr]::Zero

function Press([string]$Chord) { Send-Chord $app.Id $Chord }

function Add-Step([string]$Name, [string[]]$Keys, $Focus, $Observed = $null) {
    $step = [ordered]@{ step = $Name; keys = $Keys; focus = $Focus }
    if ($Observed) { $step.observed = $Observed }
    $report.steps.Add($step)
}

function Save-Frame([IntPtr]$Window, [string]$Name) {
    Start-Sleep -Milliseconds 500
    $size = [ArcForgeDesktop]::Capture($Window, $app.Id, (Join-Path $Output "$Name.png"))
    $report.frames.Add([ordered]@{ name = "$Name.png"; pixels = $size; title = [ArcForgeDesktop]::Title($Window)
        dpi = [ArcForgeDesktop]::GetDpiForWindow($Window) })
}

# A window of Win32 controls that belongs to the archive window.
function Wait-Window([string]$Title) {
    $found = Wait-For "the $Title window" {
        $handle = [ArcForgeDesktop]::Find($app.Id, $Title, $true)
        if ($handle -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $handle -and
            (Get-NativeFocus $handle)) { $handle }
    }
    Start-Sleep -Milliseconds 800
    $found
}

function Wait-Workspace([string]$Cause) {
    $null = Wait-For "the archive window after $Cause" { [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace }
    Start-Sleep -Milliseconds 500
}

# The value of a key of the focused control, or an empty string.
function Get-FocusPart([IntPtr]$Window, [string]$Part) {
    $focus = Get-NativeFocus $Window
    if ($focus -and $focus.Contains($Part)) { $focus[$Part] } else { '' }
}

# Press Tab until a control with this name, and class if given, has the focus.
function Enter-Control([IntPtr]$Window, [string]$Name, [string]$Class = '') {
    for ($i = 0; $i -lt 60; $i++) {
        if ((Get-FocusPart $Window 'name').TrimEnd('.', [char]0x2026) -ceq $Name -and
            (-not $Class -or (Get-FocusPart $Window 'class') -ceq $Class)) { return }
        Press 'Tab'
        Start-Sleep -Milliseconds 100
    }
    throw "Tab did not reach $Name. The focus is at $(Get-NativeFocus $Window | ConvertTo-Json -Compress)."
}

function Push-Button([IntPtr]$Window, [string]$Name) {
    Enter-Control $Window $Name 'Button'
    Press 'Space'
}

# Choose an option of a combo box, which takes each one it passes.
function Select-Option([IntPtr]$Window, [string]$Name, [string]$Option) {
    Enter-Control $Window $Name 'ComboBox'
    Press 'Home'
    for ($i = 0; $i -lt 20; $i++) {
        Start-Sleep -Milliseconds 250
        if ((Get-FocusPart $Window 'value') -ceq $Option) {
            Add-Step "choose $Option" @('Tab', 'Home', 'Down') (Get-NativeFocus $Window)
            return
        }
        Press 'Down'
    }
    throw "The arrow keys did not choose $Option."
}

# Move to the line of the focused list that matches the pattern.
function Select-Line([IntPtr]$Window, [string]$Pattern) {
    Press 'Home'
    for ($i = 0; $i -lt 40; $i++) {
        Start-Sleep -Milliseconds 150
        if ((Get-FocusPart $Window 'item') -match $Pattern) {
            # The first line can have the focus and no selection yet.
            if ([ArcForgeNativeFocus]::SelectedRow($Window) -notmatch $Pattern) { Press 'Space' }
            Start-Sleep -Milliseconds 300
            Add-Step "select $Pattern" @('Home', 'Down') (Get-NativeFocus $Window)
            return
        }
        Press 'Down'
    }
    throw "The arrow keys did not reach $Pattern. The focus is at $(Get-NativeFocus $Window | ConvertTo-Json -Compress)."
}

# Move down the focused log until the report below it starts with the text.
function Select-Report([IntPtr]$Window, [string]$Pattern) {
    Press 'Home'
    for ($i = 0; $i -lt 12; $i++) {
        Start-Sleep -Milliseconds 400
        $matching = @((Get-Texts $Window) -match "^$Pattern")
        if ($matching) {
            Add-Step "select $Pattern" @('Home', 'Down') (Get-NativeFocus $Window) $matching
            return
        }
        Press 'Down'
    }
    throw "No report starts with $Pattern."
}

function Open-Page([IntPtr]$Window, [string]$Page) {
    Enter-Control $Window 'Pages'
    Select-Line $Window "^$([regex]::Escape($Page))$"
    Start-Sleep -Milliseconds 400
}

# The texts a window shows: of its Win32 controls, and of the parts that a
# task dialog draws itself.
function Get-Texts([IntPtr]$Window) {
    $drawn = (Get-Root $Window).FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition) | Where-Object { -not $_.Current.IsOffscreen } |
        ForEach-Object { $_.Current.Name }
    @(@([ArcForgeControls]::Texts($Window)) + @($drawn) | Where-Object { $_ } | Select-Object -Unique)
}

# Type into the Value field, and wait until the list says how much it takes
# while the field has the focus.
function Step-Value([IntPtr]$Window, [string]$Keys, [scriptblock]$Type, [string]$Text, [string]$Title) {
    & $Type
    $null = Wait-For "the list for $Text" { (Get-Texts $Window) -match "^Affected entries: $Title" }
    Start-Sleep -Milliseconds 500
    $focus = Get-NativeFocus $Window
    Add-Step "type a value: $Keys" @($Keys) $focus @((Get-Texts $Window) -match '^Affected entries')
    if ($focus.name -cne 'Value' -or $focus.value -cne $Text) {
        throw "After $Keys the focus is at $($focus | ConvertTo-Json -Compress) and not in Value with $Text."
    }
}

# The filter window, with its last button in view without scrolling.
function Save-Filter([IntPtr]$Window, [string]$Name) {
    Save-Frame $Window $Name
    $places = foreach ($button in 'Delete', 'Close') {
        $found = @((Get-Root $Window).FindAll([System.Windows.Automation.TreeScope]::Descendants,
                [System.Windows.Automation.PropertyCondition]::new(
                    [System.Windows.Automation.AutomationElement]::NameProperty, $button)) |
            Where-Object { $_.Current.ClassName -ceq 'Button' })
        if ($found.Count -ne 1) { throw "${Name}: $($found.Count) buttons are called $button." }
        $found[0].Current.BoundingRectangle
    }
    if ($places[0].Bottom -gt $places[1].Top) { throw "${Name}: Delete at $($places[0]) is not above Close at $($places[1])." }
}

function Open-Menu([string]$Letter, [string]$Item) {
    Press "Alt+$Letter"
    $null = Wait-For "the open menu with $Item" { [ArcForgeDesktop]::PopupContains($app.Id, $Item) }
    Move-MenuTo $app.Id $Item
}

# Choose a preset in a submenu of File or Archive, with a picture of the open menus.
function Select-Preset([string]$Menu, [string]$Preset, [string]$Picture) {
    $letter = if ($Menu -like 'Extract*') { 'A' } else { 'F' }
    Open-Menu $letter $Menu
    Press 'Right'
    $null = Wait-For "the open $Menu menu" { [ArcForgeDesktop]::PopupContains($app.Id, $Preset) }
    Move-MenuTo $app.Id $Preset
    Add-Step "go to $Preset in $Menu" @("Alt+$letter", 'Down', 'Right', 'Down') $null @([ArcForgeDesktop]::Popups($app.Id))
    Save-Frame $workspace $Picture
    Press 'Enter'
}

# Answer the questions over the archive window with Enter until one has this
# text. The result is its handle.
function Wait-Question([string]$Text) {
    $answered = [Collections.Generic.List[string]]::new()
    for ($i = 0; $i -lt 12; $i++) {
        $window = Wait-For "a question with $Text. Answered: $($answered -join ' / ')" {
            $foreground = [ArcForgeDesktop]::GetForegroundWindow()
            if ($foreground -ne $workspace -and [ArcForgeDesktop]::ProcessOf($foreground) -eq $app.Id) { $foreground }
        } 30
        Start-Sleep -Milliseconds 700
        # A window with the progress of the work can close again at once.
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $window) { $i--; continue }
        $said = (Get-Texts $window) -join ' '
        if ($said.Contains($Text, [StringComparison]::Ordinal)) { return $window }
        $answered.Add("$([ArcForgeDesktop]::Title($window)): $said")
        Add-Step 'answer a question' @('Enter') (Get-NativeFocus $window) @([ArcForgeDesktop]::Title($window), $said)
        Press 'Enter'
        $null = Wait-For 'the next question' { [ArcForgeDesktop]::GetForegroundWindow() -ne $window } 10
    }
    throw "No question has $Text. Answered: $($answered -join ' / ')"
}

try {
    $script:app = Start-Process -FilePath $Application -ArgumentList ('"' + $archive + '"') -PassThru `
        -RedirectStandardError (Join-Path $Output 'application-stderr.log')
    $workspace = Wait-For 'the archive window' {
        $handle = [ArcForgeDesktop]::Find($app.Id, 'Field notes.zip - ArcForge', $true)
        if ($handle -ne [IntPtr]::Zero) {
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $handle) { [void][ArcForgeDesktop]::SetForegroundWindow($handle) }
            if ([ArcForgeDesktop]::GetForegroundWindow() -eq $handle -and (Find-Row $handle 'Plan.txt')) { $handle }
        }
    } 30
    [ArcForgeDesktop]::MoveIntoView($workspace)
    # Away from the windows, where it would highlight a row.
    [System.Windows.Forms.Cursor]::Position = [System.Drawing.Point]::new(0, [ArcForgeDesktop]::Screen()[1] - 1)
    Start-Sleep -Milliseconds 800

    $report.original = (Get-FileHash -LiteralPath $archive).Hash
    if ($CheckWorkspace) { Save-Frame $workspace '00-icons' }
    $report.stage = 'Select by filter'
    Open-Menu 'E' 'Select by filter'
    Save-Frame $workspace '01-edit-menu'
    Press 'Enter'
    $window = Wait-Window 'Select by filter'
    Add-Step 'open Select by filter' @('Alt+E', 'Down', 'Enter') (Get-NativeFocus $window)
    Save-Filter $window '02-filter-new'
    # The answer moves neither the text nor the caret.
    Enter-Control $window 'Value' 'Edit'
    Step-Value $window 'harbr' { [ArcForgeDesktop]::TypeText($app.Id, 'harbr') } 'harbr' 'none'
    Step-Value $window 'Left, o' { Press 'Left'; [ArcForgeDesktop]::TypeText($app.Id, 'o') } 'harbor' '8 files'
    Step-Value $window 'x' { [ArcForgeDesktop]::TypeText($app.Id, 'x') } 'harboxr' 'none'
    Step-Value $window 'Backspace' { Press 'Backspace' } 'harbor' '8 files'
    Save-Filter $window '03-filter-typed'
    Select-Option $window 'Filter' 'Photos without previews'
    Start-Sleep -Milliseconds 800
    Save-Filter $window '04-filter-saved'
    Enter-Control $window 'Value' 'Edit'
    Press 'Ctrl+A'
    Step-Value $window 'Ctrl+A, Photos/Day 1/**' { [ArcForgeDesktop]::TypeText($app.Id, 'Photos/Day 1/**') } 'Photos/Day 1/**' '.*1 file'
    Save-Filter $window '05-filter-changed'
    Push-Button $window 'Start over'
    Select-Option $window 'Filter' 'New filter'
    Enter-Control $window 'Value' 'Edit'
    Press 'Ctrl+A'
    Step-Value $window 'Ctrl+A, nothing like it' { [ArcForgeDesktop]::TypeText($app.Id, 'nothing like it') } 'nothing like it' 'none'
    Save-Filter $window '06-filter-takes-nothing'
    Select-Option $window 'Filter' 'Photos without previews'
    Start-Sleep -Milliseconds 1000
    Push-Button $window 'Select'
    Wait-Workspace 'Select'
    Add-Step 'select the entries' @('Tab', 'Space') (Describe-Element (Get-Focused $app.Id))
    Save-Frame $workspace '07-filter-selected'

    if ($CheckWorkspace) {
        $report.stage = 'icons only, cancel and confirm revert'
        $report.selection = @(Get-Rows $workspace | ForEach-Object { $_.Current.Name })
        $null = Select-ArchiveRow $app.Id 'Plan.txt'
        $null = Wait-For 'Plan.txt alone' { (Test-Selected $workspace 'Plan.txt') -and (Find-Named $workspace 'Extract 1 file') }
        Save-Frame $workspace '08-icons-only'
        Press 'F2'
        $null = Wait-For 'editing the plan name' { (Get-ElementValue (Get-Focused $app.Id)) -ceq 'Plan.txt' }
        Press 'Ctrl+A'
        [ArcForgeDesktop]::TypeText($app.Id, 'Trip.txt')
        $null = Wait-For 'new name in the editor' { (Get-ElementValue (Get-Focused $app.Id)) -ceq 'Trip.txt' }
        Press 'Enter'
        $null = Wait-For 'staged rename' { (Test-Selected $workspace 'Trip.txt') -and (Find-NamesContaining $workspace '1 pending change') }
        Save-Frame $workspace '09-pending'
        foreach ($answer in 'Cancel', 'Revert') {
            Open-Menu 'F' 'Revert to saved'
            Press 'Enter'
            $owned = Wait-For 'the revert question' {
                $front = [ArcForgeDesktop]::GetForegroundWindow()
                if ($front -ne $workspace -and [ArcForgeDesktop]::ProcessOf($front) -eq $app.Id -and
                    ((Get-Texts $front) -join ' ') -match 'revert') { $front }
            }
            Add-Step "revert then $answer" @('Alt+F', 'Down', 'Enter') (Get-NativeFocus $owned) (Get-Texts $owned)
            Save-Frame $owned "10-confirm-$answer"
            if ($answer -eq 'Cancel') {
                Press 'Escape'
                Wait-Workspace 'cancel the revert question'
                $null = Wait-For 'retained pending change' {
                    (Find-Row $workspace 'Trip.txt') -and (Find-NamesContaining $workspace '1 pending change') -and
                    -not (Find-Row $workspace 'Plan.txt')
                }
            } else {
                $null = Move-FocusTo $app.Id @('Revert', 'Yes', 'OK') -Maximum 8
                Press 'Space'
                Wait-Workspace 'revert the change'
                $null = Wait-For 'the original entry and no pending change' {
                    (Find-Row $workspace 'Plan.txt') -and -not (Find-NamesContaining $workspace 'pending change') -and
                    -not (Find-Row $workspace 'Trip.txt')
                }
            }
            $report["hash_$answer"] = (Get-FileHash -LiteralPath $archive).Hash
            if ($report["hash_$answer"] -cne $report.original) { throw 'Revert modified the source.' }
            Save-Frame $workspace "11-result-$answer"
        }
        $report.status = 'passed'
        $report.stage = 'done'
        return
    }

    $report.stage = 'Settings'
    Press 'Ctrl+Comma'
    $window = Wait-Window 'ArcForge Settings'
    Open-Page $window 'Filters'
    Enter-Control $window 'Saved filters' 'SysListView32'
    Select-Line $window '^Photos without previews'
    Save-Frame $window '08-settings-filters'
    Open-Page $window 'Presets'
    Enter-Control $window 'Presets' 'SysListView32'
    Select-Line $window '^Notes for the Server'
    Save-Frame $window '09-settings-presets'
    Push-Button $window 'Edit'
    # The name keeps its capital letters (#790).
    $window = Wait-Window "Preset ${open}Notes for the Server$shut"
    Save-Frame $window '10-preset-general'
    Open-Page $window 'Format'
    Save-Frame $window '11-preset-format'
    Open-Page $window 'Files'
    Save-Frame $window '12-preset-files'
    Open-Page $window 'Afterward'
    Save-Frame $window '13-preset-programs-to-allow'
    Push-Button $window 'Allow these programs'
    Start-Sleep -Milliseconds 800
    Enter-Control $window 'Programs to run' 'SysListView32'
    Select-Line $window 'powershell'
    Save-Frame $window '14-preset-afterward'
    Press 'Escape'
    $window = Wait-Window 'ArcForge Settings'
    Add-Step 'close the preset' @('Escape') (Get-NativeFocus $window)
    Press 'Escape'
    Wait-Workspace 'Escape in Settings'

    $report.stage = 'extraction'
    Select-Preset 'Extract with preset' 'Unpack and file away' '15-extract-with-preset'
    $window = Wait-Question "Preset ${open}Unpack and file away$shut"
    Add-Step 'the extraction form' @('Enter') (Get-NativeFocus $window) (Get-Texts $window)
    Save-Frame $window '16-extraction-form'
    $null = Move-FocusTo $app.Id @('Continue') -Maximum 80
    Press 'Enter'
    # The entries have times without a time zone, so ArcForge shows them first.
    $window = Wait-Question 'Review Extraction Metadata'
    Add-Step 'the times of the files' @('Enter') (Get-NativeFocus $window) (Get-Texts $window)
    $null = Move-FocusTo $app.Id @('Extract with Metadata') -Maximum 10
    Press 'Enter'
    $window = Wait-Question 'was kept'
    Add-Step 'the archive stays' @('Enter') (Get-NativeFocus $window) (Get-Texts $window)
    Save-Frame $window '17-archive-stays'
    Press 'Enter'
    Wait-Workspace 'the extraction'
    if (-not (Test-Path -LiteralPath (Join-Path $work 'Inbox\Notes\Day 4.txt'))) { throw 'The files were not extracted.' }
    if ([IO.File]::ReadAllText($kept) -cne "An older plan.`n") { throw 'A file that exists was replaced.' }
    if (-not (Test-Path -LiteralPath $archive)) { throw 'The archive moved.' }

    $report.stage = 'creation'
    Select-Preset 'New archive with preset' 'Notes for the Server' '18-new-archive-with-preset'
    $window = Wait-Question 'Add files'
    Add-Step 'the new archive' @('Enter') (Get-NativeFocus $window) (Get-Texts $window)
    Save-Frame $window '19-choose-items'
    $null = Move-FocusTo $app.Id @('Add files') -Maximum 25
    Press 'Enter'
    $null = Wait-For 'the panel for files' {
        $dialog = [ArcForgeDesktop]::Find($app.Id, 'Choose Files for New Archive', $true)
        $dialog -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $dialog
    } 20
    $null = Enter-DialogPath $app.Id $summary
    Press 'Enter'
    $null = Wait-For 'the file in New archive' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and
            ((Get-Texts $window) -join ' ').Contains('1 file', [StringComparison]::Ordinal)
    } 30
    Add-Step 'the file for the new archive' @('Enter') (Get-NativeFocus $window) (Get-Texts $window)
    Save-Frame $window '20-new-archive-files'
    $null = Move-FocusTo $app.Id @('Create') -Maximum 25
    Press 'Enter'
    $null = Wait-For 'the end of New archive' { [ArcForgeDesktop]::GetForegroundWindow() -ne $window } 20
    $window = Wait-Question 'Try again'
    Add-Step 'the program failed' @('Enter') (Get-NativeFocus $window) (Get-Texts $window)
    Save-Frame $window '21-action-failed'
    if (-not (Test-Path -LiteralPath $summary)) { throw 'The source moved after the program failed.' }
    $server = (New-Item -ItemType Directory -Path (Join-Path $work 'Server')).FullName
    $null = Move-FocusTo $app.Id @('Try again') -Maximum 10
    Press 'Enter'
    $null = Wait-For 'the source in its folder' { Test-Path -LiteralPath (Join-Path $work 'Done\Summary.txt') } 60
    Wait-Workspace 'Try again'
    Start-Sleep -Milliseconds 1000
    Save-Frame $workspace '22-actions-done'
    $copied = @(Get-ChildItem -LiteralPath $server | ForEach-Object Name)
    Add-Step 'try again' @('Tab', 'Enter') (Describe-Element (Get-Focused $app.Id)) @("the server has $($copied -join ', ')")
    if ($copied.Count -ne 1) { throw "The program did not copy the archive: $($copied -join ', ')" }

    $report.stage = 'Activity'
    Press 'Ctrl+J'
    $window = Wait-Window 'Activity'
    for ($i = 0; $i -lt 40 -and (Get-FocusPart $window 'class') -cne 'SysListView32'; $i++) { Press 'Tab' }
    Select-Report $window 'Afterward.*Completed'
    Save-Frame $window '23-activity-afterward'
    Select-Report $window 'Afterward.*Failed'
    Save-Frame $window '24-activity-afterward-failed'
    Press 'Escape'
    Wait-Workspace 'Escape in Activity'

    $report.status = 'captured'
    $report.stage = 'done'
} catch {
    $report.reason = $_.Exception.GetBaseException().Message
    $report.position = $_.InvocationInfo.PositionMessage
    if ($app -and -not $app.HasExited) {
        $report.visible_windows = [ArcForgeDesktop]::Describe($app.Id)
        $report.popups = [ArcForgeDesktop]::Popups($app.Id)
        try {
            $foreground = [ArcForgeDesktop]::GetForegroundWindow()
            $report.focused = Get-NativeFocus $foreground
            $report.texts = Get-Texts $foreground
            [void][ArcForgeDesktop]::Capture($foreground, $app.Id, (Join-Path $Output 'failure.png'))
        } catch { $report.failure_capture = $_.Exception.Message }
    }
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'replay.json') -Encoding utf8
    if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id }
}
