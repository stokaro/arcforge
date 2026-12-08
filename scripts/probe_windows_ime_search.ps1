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

    public static string[] VisibleWindows(uint process)
    {
        var windows = new List<string>();
        EnumWindows((window, state) => {
            if (WindowProcess(window) == process && IsWindowVisible(window)) {
                var name = new StringBuilder(128);
                GetClassName(window, name, name.Capacity);
                windows.Add(name + ": " + Title(window));
            }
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
            throw new InvalidOperationException("ArcForge lost the foreground before a native key.");
        IntPtr layout = Layout(window);
        if (modifier != 0) PostKey(modifier, layout, false);
        try {
            PostKey(key, layout, false);
            PostKey(key, layout, true);
        } finally {
            if (modifier != 0) PostKey(modifier, layout, true);
        }
        Thread.Sleep(110);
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
function Get-FocusedEdit {
    $element = [System.Windows.Automation.AutomationElement]::FocusedElement
    if ($element -and $element.Current.ProcessId -eq $app.Id -and
        $element.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit) {
        return $element
    }
}
function Get-EditValue([System.Windows.Automation.AutomationElement]$Element = (Get-FocusedEdit)) {
    if ($Element) {
        $pattern = $null
        if ($Element.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
            return $pattern.Current.Value
        }
    }
}
function Capture-Workspace([string]$Name) {
    $outputPath = Join-Path $Output "$Name.png"
    $menuMode = @()
    if ([ArcForgeImeInput]::GetMenu($window) -eq [IntPtr]::Zero) {
        $menuMode += '-IntegratedTitleBar'
    }
    & (Get-Command pwsh).Source -NoProfile -File "$PSScriptRoot/capture_windows_workspace.ps1" `
        -AppProcessId $app.Id -Title $workspaceTitle -Output $outputPath -Passive `
        -ObservedWindow $window.ToInt64() @menuMode *> (Join-Path $Output "$Name.log")
    if ($LASTEXITCODE -ne 0) { throw "The workspace capture failed for $Name." }
}

function Enter-Romaji {
    foreach ($key in @(0x4E, 0x49, 0x48, 0x4F, 0x4E)) {
        [ArcForgeImeInput]::Key($window, $app.Id, $key, 0)
    }
}

function Get-FixtureRows([System.Windows.Automation.AutomationElement]$Root) {
    $condition = [System.Windows.Automation.Condition]::TrueCondition
    @($Root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition) |
        Where-Object { -not $_.Current.IsOffscreen -and $_.Current.Name -cin @('日本-guide.txt', 'Canada.txt') } |
        ForEach-Object { $_.Current.Name } | Sort-Object -Unique)
}

try {
    $app = Start-Process -FilePath $Application -ArgumentList ('-- "' + $fixture + '"') -PassThru `
        -RedirectStandardError (Join-Path $Output 'application-stderr.log')
    $window = Wait-For 'the exact archive workspace' {
        if ($app.HasExited) { throw "ArcForge exited with code $($app.ExitCode) before opening the fixture." }
        $candidate = [ArcForgeImeInput]::FindWorkspace($app.Id, $workspaceTitle)
        $foreground = [ArcForgeImeInput]::GetForegroundWindow()
        $record.observed_foreground_title = [ArcForgeImeInput]::Title($foreground)
        $record.foreground_owned_by_app = [ArcForgeImeInput]::WindowProcess($foreground) -eq $app.Id
        if ($candidate -ne [IntPtr]::Zero) {
            if (-not [ArcForgeImeInput]::OwnsForeground($candidate, $app.Id)) {
                [void][ArcForgeImeInput]::SetForegroundWindow($candidate)
            }
            if ([ArcForgeImeInput]::OwnsForeground($candidate, $app.Id)) { $candidate }
        }
    }
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($window)
    $record.visible_before_search = @(Wait-For 'both original ZIP rows' {
        $names = @(Get-FixtureRows $root)
        if ($names.Count -eq 2) { $names }
    })
    $record.stage = 'Focus Search'
    [ArcForgeImeInput]::Key($window, $app.Id, 0x46, 0x11)
    $searchEdit = Wait-For 'the focused Search edit' { Get-FocusedEdit }

    $record.stage = 'Activate Japanese input'
    $record.initial_input_language = [ArcForgeImeInput]::Language($window)
    for ($i = 0; $i -lt 3 -and [ArcForgeImeInput]::Language($window) -ne 0x0411; $i++) {
        [ArcForgeImeInput]::Key($window, $app.Id, 0x20, 0x5B)
        Start-Sleep -Milliseconds 250
    }
    $record.active_input_language = [ArcForgeImeInput]::Language($window)
    if ($record.active_input_language -ne 0x0411 -or -not (Get-FocusedEdit)) {
        throw 'Japanese input did not activate in the focused Search edit.'
    }

    $record.stage = 'Compose and open conversion candidates'
    # On a US keyboard, Ctrl+Caps Lock selects Japanese Hiragana input.
    [ArcForgeImeInput]::Key($window, $app.Id, 0x14, 0x11)
    Enter-Romaji
    $record.after_hiragana_key = Get-EditValue
    if ($record.after_hiragana_key -notmatch '[ぁ-ゖ一-龯]') {
        # The Microsoft IME also supports Alt+Backquote to enable Japanese input.
        [ArcForgeImeInput]::Key($window, $app.Id, 0x41, 0x11)
        [ArcForgeImeInput]::Key($window, $app.Id, 0x08, 0)
        [ArcForgeImeInput]::Key($window, $app.Id, 0xC0, 0x12)
        Enter-Romaji
    }
    $record.preedit_value = Get-EditValue
    [ArcForgeImeInput]::Key($window, $app.Id, 0x20, 0)
    [ArcForgeImeInput]::Key($window, $app.Id, 0x20, 0)
    $record.candidate_value = Get-EditValue
    $record.visible_during_composition = @(Get-FixtureRows $root)
    Capture-Workspace '01-conversion-candidates'

    $record.stage = 'Confirm candidate and filter'
    [ArcForgeImeInput]::Key($window, $app.Id, 0x0D, 0)
    $record.committed_text = Wait-For 'the exact committed Japanese query' {
        $value = Get-EditValue
        if ($value -ceq '日本') { $value }
    }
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
