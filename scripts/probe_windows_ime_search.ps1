param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The Search replay requires a disposable, interactive hosted Windows desktop.'
}
$Application = [IO.Path]::GetFullPath($Application)
$appDigest = (Get-FileHash -LiteralPath $Application).Hash
if ($appDigest -ine $env:APPLICATION_SHA256) { throw 'The executable must match the pinned package.' }
$buildPath = Join-Path ([IO.Path]::GetDirectoryName($Application)) 'BUILD-INFO.json'
$build = Get-Content -LiteralPath $buildPath -Raw | ConvertFrom-Json
New-Item -ItemType Directory -Path $Output | Out-Null
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$env:ARCFORGE_PORTABLE_HOME = $settings
[IO.File]::WriteAllText((Join-Path $settings 'settings.json'), '{"appearance":"light","window":{"width":900,"height":660}}')

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName WindowsBase
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class ArcForgeImeInput
{
    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }
    delegate bool WindowVisitor(IntPtr window, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumWindows(WindowVisitor visitor, IntPtr state);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder value, int capacity);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder value, int capacity);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern IntPtr GetKeyboardLayout(uint thread);
    [DllImport("user32.dll")] static extern uint MapVirtualKeyEx(uint key, uint mapType, IntPtr layout);
    [DllImport("user32.dll")] public static extern IntPtr GetMenu(IntPtr window);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out NativeRect bounds);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr window, IntPtr order, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);

    public static uint WindowProcess(IntPtr window)
    {
        GetWindowThreadProcessId(window, out uint owner);
        return owner;
    }

    public static string Title(IntPtr window)
    {
        var title = new StringBuilder(240);
        GetWindowText(window, title, title.Capacity);
        return title.ToString();
    }

    public static IntPtr FindWorkspace(uint process, string title)
    {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, state) => {
            if (WindowProcess(window) != process || !IsWindowVisible(window) || Title(window) != title)
                return true;
            found = window;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    public static string ClassName(IntPtr window)
    {
        var name = new StringBuilder(128);
        GetClassName(window, name, name.Capacity);
        return name.ToString();
    }

    public static string[] VisibleWindows(uint process)
    {
        var windows = new List<string>();
        EnumWindows((window, state) => {
            if (WindowProcess(window) == process && IsWindowVisible(window))
                windows.Add(ClassName(window) + ": " + Title(window));
            return true;
        }, IntPtr.Zero);
        return windows.ToArray();
    }

    public static bool OwnsForeground(IntPtr window, uint process)
    {
        uint owner;
        return window != IntPtr.Zero && window == GetForegroundWindow()
            && GetWindowThreadProcessId(window, out owner) != 0 && owner == process;
    }

    public static void CenterWindow(IntPtr window, uint process)
    {
        if (!OwnsForeground(window, process))
            throw new InvalidOperationException("The owned workspace is not in the foreground.");
        IntPtr previousDpi = SetThreadDpiAwarenessContext(new IntPtr(-4));
        if (previousDpi == IntPtr.Zero)
            throw new InvalidOperationException("Cannot read the physical desktop bounds.");
        try {
            int screenWidth = GetSystemMetrics(78);
            int screenHeight = GetSystemMetrics(79);
            if (!GetWindowRect(window, out NativeRect frame))
                throw new InvalidOperationException("Cannot read the native window bounds.");
            int width = frame.Right - frame.Left;
            int height = frame.Bottom - frame.Top;
            if (width > screenWidth || height > screenHeight)
                throw new InvalidOperationException("The workspace is larger than the hosted display.");
            int x = GetSystemMetrics(76) + (screenWidth - width) / 2;
            int y = GetSystemMetrics(77) + (screenHeight - height) / 2;
            // Keep the current size, stacking order, and foreground state.
            if (!SetWindowPos(window, IntPtr.Zero, x, y, 0, 0, 0x0015))
                throw new InvalidOperationException("Cannot center the owned workspace.");
        } finally {
            SetThreadDpiAwarenessContext(previousDpi);
        }
    }

    static IntPtr Layout(IntPtr window)
    {
        return GetKeyboardLayout(GetWindowThreadProcessId(window, out _));
    }

    public static int Language(IntPtr window)
    {
        return (int)(Layout(window).ToInt64() & 0xFFFF);
    }

    static void PostKey(byte key, IntPtr layout, bool released)
    {
        uint scan = MapVirtualKeyEx(key, 4, layout);
        uint flags = (scan & 0xFF00) != 0 ? 1u : 0u;
        if (released) flags |= 2;
        keybd_event(key, (byte)scan, flags, UIntPtr.Zero);
    }

    public static void Key(IntPtr window, uint process, byte key, byte modifier)
    {
        if (!OwnsForeground(window, process))
            throw new InvalidOperationException("The test window lost the foreground before a native key.");
        IntPtr layout = Layout(window);
        if (modifier != 0) {
            PostKey(modifier, layout, false);
            Thread.Sleep(35);
        }
        try {
            PostKey(key, layout, false);
            Thread.Sleep(45);
            PostKey(key, layout, true);
        } finally {
            if (modifier != 0) {
                Thread.Sleep(35);
                PostKey(modifier, layout, true);
            }
        }
        Thread.Sleep(150);
    }
}
'@

$fixture = Join-Path $Output 'IME Search.zip'
$inputStream = [IO.File]::Open($fixture, [IO.FileMode]::CreateNew)
$archive = [IO.Compression.ZipArchive]::new($inputStream, [IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($name in @('日本-guide.txt', 'Canada.txt')) {
        $entry = $archive.CreateEntry($name)
        $stream = $entry.Open()
        try {
            $bytes = [Text.Encoding]::UTF8.GetBytes("Public ArcForge IME fixture.`n")
            $stream.Write($bytes, 0, $bytes.Length)
        } finally { $stream.Dispose() }
    }
} finally { $archive.Dispose() }
$archiveDigest = (Get-FileHash -LiteralPath $fixture).Hash

$record = [ordered]@{
    status = 'failed'
    stage = 'Open fixture'
    os = [Environment]::OSVersion.Version.ToString()
    architecture = $env:RUNNER_ARCH
    source_commit = $build.source_commit
    target = $build.target
    driver_commit = $env:GITHUB_SHA
}
$app = $null
$window = [IntPtr]::Zero
$workspaceTitle = "IME Search.zip - ArcForge"
function Wait-For([string]$Description, [scriptblock]$Ready) {
    $end = [DateTime]::UtcNow.AddSeconds(12)
    do {
        $value = & $Ready
        if ($value) { return $value }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $end)
    throw "Timed out: $Description."
}
function Get-FocusedEdit([uint32]$ProcessId) {
    $element = [System.Windows.Automation.AutomationElement]::FocusedElement
    if ($element -and $element.Current.ProcessId -eq $ProcessId -and
        $element.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit) {
        return $element
    }
}
function Get-EditValue([System.Windows.Automation.AutomationElement]$Element) {
    if ($Element) {
        $pattern = $null
        if ($Element.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
            return $pattern.Current.Value
        }
    }
}
function Capture-Workspace([string]$Name, [string]$Title = $workspaceTitle) {
    $outputPath = Join-Path $Output "$Name.png"
    $menuMode = @()
    if ([ArcForgeImeInput]::GetMenu($window) -eq [IntPtr]::Zero) {
        $menuMode += '-IntegratedTitleBar'
    }
    & (Get-Command pwsh).Source -NoProfile -File "$PSScriptRoot/capture_windows_workspace.ps1" `
        -AppProcessId $app.Id -Title $Title -Output $outputPath -Passive `
        -ObservedWindow $window.ToInt64() @menuMode *> (Join-Path $Output "$Name.log")
    if ($LASTEXITCODE -ne 0) { throw "The workspace capture failed for $Name." }
}

function Wait-ForegroundWindow($Process, [string]$Title, $Observation) {
    Wait-For $Title {
        if ($Process.HasExited) { throw "The window process exited with code $($Process.ExitCode)." }
        $candidate = [ArcForgeImeInput]::FindWorkspace($Process.Id, $Title)
        $foreground = [ArcForgeImeInput]::GetForegroundWindow()
        $Observation.observed_foreground_title = [ArcForgeImeInput]::Title($foreground)
        $Observation.foreground_owned_by_app = [ArcForgeImeInput]::WindowProcess($foreground) -eq $Process.Id
        if ($candidate -ne [IntPtr]::Zero) {
            if (-not [ArcForgeImeInput]::OwnsForeground($candidate, $Process.Id)) {
                [void][ArcForgeImeInput]::SetForegroundWindow($candidate)
            }
            if ([ArcForgeImeInput]::OwnsForeground($candidate, $Process.Id)) { $candidate }
        }
    }
}

function Enter-Composition([IntPtr]$TargetWindow, [uint32]$ProcessId, $Observation) {
    $Observation.stage = 'Activate Japanese input'
    $Observation.initial_input_language = [ArcForgeImeInput]::Language($TargetWindow)
    for ($i = 0; $i -lt 3 -and [ArcForgeImeInput]::Language($TargetWindow) -ne 0x0411; $i++) {
        [ArcForgeImeInput]::Key($TargetWindow, $ProcessId, 0x20, 0x5B)
        Start-Sleep -Milliseconds 250
    }
    $Observation.active_input_language = [ArcForgeImeInput]::Language($TargetWindow)
    $edit = Get-FocusedEdit $ProcessId
    if ($Observation.active_input_language -ne 0x0411 -or -not $edit) {
        throw 'Japanese input did not activate in the focused edit.'
    }

    $Observation.stage = 'Compose and open conversion candidates'
    # Ctrl+Caps Lock selects Hiragana. Doubling the final n completes ん.
    $modePause = if ($env:ARCFORGE_PROBE_IME_MODE_PAUSE_MS -eq '750') { 750 } else { 0 }
    $Observation.hiragana_switch_pause_ms = $modePause
    $Observation.romaji_key_trace = @()
    $traceKeys = $env:ARCFORGE_PROBE_IME_KEY_TRACE -eq '1'
    $clock = [Diagnostics.Stopwatch]::StartNew()
    [ArcForgeImeInput]::Key($TargetWindow, $ProcessId, 0x14, 0x11)
    if ($modePause) { Start-Sleep -Milliseconds $modePause }
    foreach ($key in @(0x4E, 0x49, 0x48, 0x4F, 0x4E, 0x4E)) {
        $before = $clock.ElapsedMilliseconds
        [ArcForgeImeInput]::Key($TargetWindow, $ProcessId, $key, 0)
        if ($traceKeys) {
            $value = Get-EditValue $edit
            $Observation.romaji_key_trace += [ordered]@{
                key = [string][char]$key
                sent_ms_from_mode_switch = $before
                value_read_ms_from_mode_switch = $clock.ElapsedMilliseconds
                focused_edit_value = $value
            }
        }
    }
    $Observation.preedit_value = Get-EditValue $edit
    [ArcForgeImeInput]::Key($TargetWindow, $ProcessId, 0x20, 0)
    $Observation.first_candidate_value = Get-EditValue $edit
    [ArcForgeImeInput]::Key($TargetWindow, $ProcessId, 0x20, 0)
    $Observation.candidate_value = Get-EditValue $edit
}

function Confirm-Composition([IntPtr]$TargetWindow, [uint32]$ProcessId, $Observation, [string[]]$Expected) {
    [ArcForgeImeInput]::Key($TargetWindow, $ProcessId, 0x0D, 0)
    Wait-For 'the exact committed Japanese text' {
        $value = Get-EditValue (Get-FocusedEdit $ProcessId)
        $Observation.last_observed_value = $value
        if ($value -cin $Expected) { $value }
    }
}

function Measure-NativeEdit {
    $sample = [ordered]@{ status = 'failed'; stage = 'Open native edit' }
    $reference = $null
    try {
        $referenceScript = Join-Path $PSScriptRoot 'probe_windows_ime_edit_control.ps1'
        $reference = Start-Process -FilePath (Get-Command pwsh).Source `
            -ArgumentList "-NoProfile -NonInteractive -STA -File `"$referenceScript`"" `
            -RedirectStandardError (Join-Path $Output 'native-edit-stderr.log') -PassThru
        $referenceWindow = Wait-ForegroundWindow $reference 'Windows IME reference edit' $sample
        $referenceEdit = Wait-For 'the focused native edit' { Get-FocusedEdit $reference.Id }
        $sample.edit_class = [ArcForgeImeInput]::ClassName([IntPtr]$referenceEdit.Current.NativeWindowHandle)
        $sample.edit_name = $referenceEdit.Current.Name
        if ($sample.edit_class -notmatch 'EDIT') { throw 'The reference must be the native EDIT control.' }
        Enter-Composition $referenceWindow $reference.Id $sample
        $sample.stage = 'Confirm native edit composition'
        # Either dictionary homophone demonstrates a confirmed native conversion.
        $sample.committed_text = Confirm-Composition $referenceWindow $reference.Id $sample @('日本', '二本')
        $sample.status = 'passed'
    } catch {
        $sample.error = $_.Exception.GetBaseException().Message
    } finally {
        if ($reference -and -not $reference.HasExited) {
            Stop-Process -Id $reference.Id
            [void]$reference.WaitForExit(3000)
        }
    }
    return $sample
}

function Select-JapanCandidate([IntPtr]$TargetWindow, [uint32]$ProcessId, $Edit, $Observation) {
    $Observation.stage = 'Select the Japan conversion candidate'
    $candidateTrail = @($Observation.candidate_value)
    for ($i = 0; $i -lt 6 -and $candidateTrail[-1] -cne '日本'; $i++) {
        [ArcForgeImeInput]::Key($TargetWindow, $ProcessId, 0x26, 0)
        $candidateTrail += Get-EditValue $Edit
    }
    $Observation.candidate_trail = $candidateTrail
    if ($candidateTrail[-1] -cne '日本') { throw 'The Japan candidate was not selected.' }
}

function Get-FixtureRows(
    [System.Windows.Automation.AutomationElement]$Root,
    [string[]]$Names = @('日本-guide.txt', 'Canada.txt')
) {
    $condition = [System.Windows.Automation.Condition]::TrueCondition
    @($Root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition) |
        Where-Object { -not $_.Current.IsOffscreen -and $_.Current.Name -cin $Names } |
        ForEach-Object { $_.Current.Name } | Sort-Object -Unique)
}

try {
    $record.native_edit = Measure-NativeEdit
    $app = Start-Process -FilePath $Application -ArgumentList ('-- "' + $fixture + '"') -PassThru `
        -RedirectStandardError (Join-Path $Output 'application-stderr.log')
    $window = Wait-ForegroundWindow $app $workspaceTitle $record
    [ArcForgeImeInput]::CenterWindow($window, $app.Id)
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($window)
    $record.visible_before_search = @(Wait-For 'both original ZIP rows' {
        $names = @(Get-FixtureRows $root)
        if ($names.Count -eq 2) { $names }
    })
    $record.stage = 'Focus Search'
    [ArcForgeImeInput]::Key($window, $app.Id, 0x46, 0x11)
    $searchEdit = Wait-For 'the focused Search edit' { Get-FocusedEdit $app.Id }
    Enter-Composition $window $app.Id $record
    Select-JapanCandidate $window $app.Id $searchEdit $record
    $record.visible_during_composition = @(Get-FixtureRows $root)
    Capture-Workspace '01-conversion-candidates'

    $record.stage = 'Confirm candidate and filter'
    $record.committed_text = Confirm-Composition $window $app.Id $record @("日本")
    $record.visible_matches = @(Wait-For 'only the matching ZIP row' {
        $names = @(Get-FixtureRows $root)
        if ($names.Count -eq 1 -and $names[0] -ceq '日本-guide.txt') { $names }
    })
    Capture-Workspace '02-confirmed-search'
    $record.stage = 'Verify committed text survives Escape'
    [ArcForgeImeInput]::Key($window, $app.Id, 0x1B, 0)
    $record.text_after_escape = Wait-For 'the committed query remains after Escape' {
        $value = Get-EditValue $searchEdit
        $matchingRows = @(Get-FixtureRows $root)
        if ($value -ceq '日本' -and $matchingRows.Count -eq 1 -and $matchingRows[0] -ceq '日本-guide.txt') { $value }
    }
    $record.search_status = 'passed'

    if ($env:ARCFORGE_PROBE_IME_RENAME -eq '1') {
        $record.stage = 'Open a fresh workspace for Rename'
        $renaming = [ordered]@{ status = 'failed'; stage = 'Open fixture' }
        $record.rename = $renaming
        Stop-Process -Id $app.Id
        if (-not $app.WaitForExit(3000)) { throw 'The Search instance did not exit.' }

        $profile = (New-Item -ItemType Directory -Path (Join-Path $Output 'rename-settings')).FullName
        $env:ARCFORGE_PORTABLE_HOME = $profile
        [IO.File]::WriteAllText((Join-Path $profile 'settings.json'), '{"appearance":"light","window":{"width":900,"height":660}}')
        $app = Start-Process -FilePath $Application -ArgumentList ('-- "' + $fixture + '"') -PassThru `
            -RedirectStandardError (Join-Path $Output 'rename-application-stderr.log')
        $window = Wait-ForegroundWindow $app $workspaceTitle $renaming
        [ArcForgeImeInput]::CenterWindow($window, $app.Id)
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($window)
        $renaming.visible_before_rename = @(Wait-For 'both original ZIP rows before Rename' {
            $names = @(Get-FixtureRows $root)
            if ($names.Count -eq 2) { $names }
        })

        $record.stage = 'Compose a new name in the Rename editor'
        $renaming.stage = 'Focus the native-input Rename editor'
        [ArcForgeImeInput]::Key($window, $app.Id, 0x28, 0)
        [ArcForgeImeInput]::Key($window, $app.Id, 0x71, 0)
        $renameEdit = Wait-For 'the editor for Canada.txt' {
            $edit = Get-FocusedEdit $app.Id
            $renaming.observed_rename_value = Get-EditValue $edit
            if ($renaming.observed_rename_value -ceq 'Canada.txt') { $edit }
        }
        [ArcForgeImeInput]::Key($window, $app.Id, 0x41, 0x11)
        Enter-Composition $window $app.Id $renaming
        Select-JapanCandidate $window $app.Id $renameEdit $renaming
        Capture-Workspace '03-rename-conversion-candidates'
        $renaming.stage = 'Confirm the candidate without staging the rename'
        $renaming.committed_text = Confirm-Composition $window $app.Id $renaming @('日本')
        if ([ArcForgeImeInput]::Title($window) -cne $workspaceTitle) {
            throw 'The first Return changed the document before the rename was submitted.'
        }
        Capture-Workspace '04-rename-confirmed-draft'

        $renaming.stage = 'Stage the confirmed name with a second Return'
        [ArcForgeImeInput]::Key($window, $app.Id, 0x0D, 0)
        $renaming.visible_after_rename = @(Wait-For 'the staged name and the unchanged sibling' {
            $names = @(Get-FixtureRows $root @('Canada.txt', '日本-guide.txt', '日本'))
            if ($names.Count -eq 2 -and 'Canada.txt' -cnotin $names -and '日本' -cin $names -and
                '日本-guide.txt' -cin $names -and [ArcForgeImeInput]::Title($window) -ceq "*$workspaceTitle") {
                $names
            }
        })
        Capture-Workspace '05-rename-staged' "*$workspaceTitle"
        $renaming.status = 'passed'
    }
    $record.status = 'passed'
} catch {
    $record.error = $_.Exception.GetBaseException().Message
    if ($app -and -not $app.HasExited) {
        $record.visible_app_windows = @([ArcForgeImeInput]::VisibleWindows($app.Id))
    }
    if ($window -and $window -ne [IntPtr]::Zero -and
        [ArcForgeImeInput]::OwnsForeground($window, $app.Id)) {
        try { Capture-Workspace 'failed-state' } catch { $record.failure_capture_error = $_.Exception.Message }
    }
    throw
} finally {
    $record.archive_unchanged = (Get-FileHash -LiteralPath $fixture).Hash -ceq $archiveDigest
    $record.application_unchanged = (Get-FileHash -LiteralPath $Application).Hash -ceq $appDigest
    if (-not $record.archive_unchanged -or -not $record.application_unchanged) {
        $record.status = 'failed'
    }
    $record | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'ime-replay.json')
    if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id }
}
if ($record.status -ne 'passed') { throw 'IME replay did not preserve the package and fixture.' }
