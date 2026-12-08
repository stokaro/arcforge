# Observe a real ArcForge archive close through Windows UI Automation.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The archive status replay requires a disposable interactive hosted Windows desktop.'
}
$Application = [IO.Path]::GetFullPath($Application)
if (-not [IO.File]::Exists($Application) -or [IO.Path]::GetFileName($Application) -ine 'arcforge.exe') {
    throw 'Pass the actual ArcForge executable.'
}
New-Item -ItemType Directory -Path $Output | Out-Null
$settings = Join-Path $Output 'settings'
New-Item -ItemType Directory -Path $settings | Out-Null
$env:ARCFORGE_PORTABLE_HOME = $settings
[IO.File]::WriteAllText((Join-Path $settings 'settings.json'), '{"appearance":"light","window":{"width":960,"height":620}}')

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName WindowsBase
$framework = @(
    [System.Windows.Automation.AutomationElement].Assembly.Location,
    [System.Windows.Automation.AutomationElementIdentifiers].Assembly.Location,
    [System.Windows.Rect].Assembly.Location
)
$names = $framework | ForEach-Object { [IO.Path]::GetFileName($_) }
$references = @(Get-ChildItem -LiteralPath (Join-Path $PSHOME 'ref') -Filter '*.dll' |
    Where-Object { $names -notcontains $_.Name } | ForEach-Object { $_.FullName }) + $framework
Add-Type -ReferencedAssemblies @($references | Sort-Object -Unique) -TypeDefinition @'
using System;
using System.Collections.Concurrent;
using System.Diagnostics;
using System.Globalization;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Automation;

public sealed class ArcForgeStatusObserver : IDisposable
{
    const byte ControlKey = 0x11;
    const byte WKey = 0x57;
    const uint KeyUp = 2;
    static readonly AutomationEvent StatusChanged = AutomationElementIdentifiers.LiveRegionChangedEvent;
    static readonly AutomationProperty LiveSetting = AutomationElementIdentifiers.LiveSettingProperty;

    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder title, int size);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);

    public sealed class Status
    {
        public string Name { get; set; }
        public int Priority { get; set; }
        public int ProcessId { get; set; }
        public bool Focused { get; set; }
        public long ElapsedMs { get; set; }
        public string Error { get; set; }
    }

    readonly AutomationElement root;
    readonly AutomationEventHandler handler;
    readonly ConcurrentQueue<Status> events = new ConcurrentQueue<Status>();
    readonly Stopwatch clock = Stopwatch.StartNew();

    public ArcForgeStatusObserver(IntPtr window)
    {
        root = AutomationElement.FromHandle(window);
        handler = Observe;
        var cache = new CacheRequest();
        cache.Add(AutomationElement.NameProperty);
        cache.Add(AutomationElement.ProcessIdProperty);
        cache.Add(AutomationElement.HasKeyboardFocusProperty);
        cache.Add(LiveSetting);
        using (cache.Activate())
            Automation.AddAutomationEventHandler(StatusChanged, root, TreeScope.Subtree, handler);
    }

    void Observe(object sender, AutomationEventArgs args)
    {
        try
        {
            var element = (AutomationElement)sender;
            var value = element.GetCachedPropertyValue(LiveSetting, true);
            events.Enqueue(new Status {
                Name = element.Cached.Name,
                Priority = value == AutomationElement.NotSupported ? -1 : Convert.ToInt32(value, CultureInfo.InvariantCulture),
                ProcessId = element.Cached.ProcessId,
                Focused = element.Cached.HasKeyboardFocus,
                ElapsedMs = clock.ElapsedMilliseconds
            });
        }
        catch (Exception error)
        {
            events.Enqueue(new Status { Error = error.GetType().Name + ": " + error.Message });
        }
    }

    public Status[] Snapshot() => events.ToArray();

    public void Dispose() => Automation.RemoveAutomationEventHandler(StatusChanged, root, handler);

    public static string Title(IntPtr window)
    {
        var title = new StringBuilder(160);
        GetWindowText(window, title, title.Capacity);
        return title.ToString();
    }

    public static bool FocusedWindow(IntPtr window, int processId) =>
        GetForegroundWindow() == window && GetWindowThreadProcessId(window, out uint owner) != 0 && owner == processId;

    public static IntPtr WaitForArchive(Process app, string archive)
    {
        var time = Stopwatch.StartNew();
        bool activationRequested = false;
        while (time.ElapsedMilliseconds < 15000)
        {
            app.Refresh();
            if (app.HasExited)
                throw new InvalidOperationException("ArcForge exited before opening the synthetic archive.");
            var window = app.MainWindowHandle;
            if (window != IntPtr.Zero && Title(window).Contains(archive, StringComparison.Ordinal))
            {
                if (FocusedWindow(window, app.Id))
                    return window;
                if (!activationRequested && GetWindowThreadProcessId(window, out uint owner) != 0 && owner == app.Id)
                {
                    SetForegroundWindow(window);
                    activationRequested = true;
                }
            }
            Thread.Sleep(80);
        }
        throw new TimeoutException("The ArcForge archive window did not take keyboard focus.");
    }

    public static void CloseArchive(IntPtr window, int processId)
    {
        if (!FocusedWindow(window, processId))
            throw new InvalidOperationException("ArcForge lost keyboard focus before Ctrl+W.");
        keybd_event(ControlKey, 0, 0, UIntPtr.Zero);
        keybd_event(WKey, 0, 0, UIntPtr.Zero);
        keybd_event(WKey, 0, KeyUp, UIntPtr.Zero);
        keybd_event(ControlKey, 0, KeyUp, UIntPtr.Zero);
    }

    public sealed class ArchiveRowFocus
    {
        public string Name { get; set; }
        public string ControlType { get; set; }
        public bool? Selected { get; set; }
        public string ToggleState { get; set; }
    }

    public static ArchiveRowFocus SelectArchiveRow(IntPtr window, int processId, string expectedName)
    {
        if (!FocusedWindow(window, processId))
            throw new InvalidOperationException("ArcForge lost keyboard focus before Down.");
        const byte down = 0x28;
        keybd_event(down, 0, 1, UIntPtr.Zero);
        keybd_event(down, 0, KeyUp | 1, UIntPtr.Zero);
        var time = Stopwatch.StartNew();
        var result = new ArchiveRowFocus();
        while (time.ElapsedMilliseconds < 6000 && FocusedWindow(window, processId))
        {
            var focused = AutomationElement.FocusedElement;
            if (focused != null && focused.Current.ProcessId == processId)
            {
                result = new ArchiveRowFocus {
                    Name = focused.Current.Name,
                    ControlType = focused.Current.ControlType.ProgrammaticName
                };
                if (result.Name == expectedName && focused.Current.HasKeyboardFocus)
                {
                    if (focused.TryGetCurrentPattern(SelectionItemPattern.Pattern, out object selection))
                        result.Selected = ((SelectionItemPattern)selection).Current.IsSelected;
                    if (focused.TryGetCurrentPattern(TogglePattern.Pattern, out object toggle))
                        result.ToggleState = ((TogglePattern)toggle).Current.ToggleState.ToString();
                    if (result.Selected == true || result.ToggleState == "On")
                    {
                        PressNarratorChord(0x09, false);
                        return result;
                    }
                }
            }
            Thread.Sleep(100);
        }
        return result;
    }

    public sealed class NarratorRecap
    {
        public bool NarratorOwnedForeground { get; set; }
        public bool RecapWindowFound { get; set; }
        public bool ArchiveTitleFound { get; set; }
        public bool SelectedRowNameFound { get; set; }
        public bool CloseAnnouncementFound { get; set; }
        public bool ExposesTextPattern { get; set; }
        public bool ExposesValuePattern { get; set; }
        public string Error { get; set; }
    }

    // Insert is the default Narrator key. The extended flag distinguishes
    // it from the numeric keypad key on a hosted Windows keyboard.
    static void PressNarratorChord(byte key, bool withAlt)
    {
        const byte insert = 0x2d;
        const byte alt = 0x12;
        const uint extended = 1;
        keybd_event(insert, 0, extended, UIntPtr.Zero);
        if (withAlt) keybd_event(alt, 0, 0, UIntPtr.Zero);
        keybd_event(key, 0, 0, UIntPtr.Zero);
        keybd_event(key, 0, KeyUp, UIntPtr.Zero);
        if (withAlt) keybd_event(alt, 0, KeyUp, UIntPtr.Zero);
        keybd_event(insert, 0, KeyUp | extended, UIntPtr.Zero);
    }

    public static void ReadArchiveTitle(IntPtr appWindow, int appPid)
    {
        if (!FocusedWindow(appWindow, appPid) || !Title(appWindow).Contains("Archive Status.zip", StringComparison.Ordinal))
            throw new InvalidOperationException("The synthetic archive did not own focus before Narrator read its title.");
        PressNarratorChord(0x54, false);
    }

    public static NarratorRecap ReadNarratorRecap(IntPtr appWindow, int appPid, int narratorPid, bool expectRow)
    {
        if (!FocusedWindow(appWindow, appPid) || Title(appWindow) != "ArcForge")
            throw new InvalidOperationException("ArcForge lost focus before opening Narrator speech recap.");
        PressNarratorChord(0x58, true);

        var time = Stopwatch.StartNew();
        var report = new NarratorRecap();
        while (time.ElapsedMilliseconds < 10000)
        {
            var foreground = GetForegroundWindow();
            if (GetWindowThreadProcessId(foreground, out uint owner) != 0 && owner == narratorPid)
            {
                report.NarratorOwnedForeground = true;
                var title = Title(foreground);
                if (title.Contains("Speech recap", StringComparison.OrdinalIgnoreCase))
                {
                    report.RecapWindowFound = true;
                    try
                    {
                        var root = AutomationElement.FromHandle(foreground);
                        foreach (AutomationElement node in root.FindAll(TreeScope.Descendants, Condition.TrueCondition))
                        {
                            if (node.Current.ProcessId != narratorPid) continue;
                            var text = node.Current.Name ?? "";
                            if (node.TryGetCurrentPattern(TextPattern.Pattern, out object textPattern))
                            {
                                report.ExposesTextPattern = true;
                                text += "\n" + ((TextPattern)textPattern).DocumentRange.GetText(16384);
                            }
                            if (node.TryGetCurrentPattern(ValuePattern.Pattern, out object valuePattern))
                            {
                                report.ExposesValuePattern = true;
                                text += "\n" + ((ValuePattern)valuePattern).Current.Value;
                            }
                            report.ArchiveTitleFound |= text.Contains("Archive Status", StringComparison.OrdinalIgnoreCase);
                            report.CloseAnnouncementFound |= text.Contains("Archive closed", StringComparison.OrdinalIgnoreCase);
                            report.SelectedRowNameFound |= text.Contains("Workspace speech proof", StringComparison.OrdinalIgnoreCase);
                            if (report.ArchiveTitleFound && report.CloseAnnouncementFound && (!expectRow || report.SelectedRowNameFound))
                                return report;
                        }
                    }
                    catch (ElementNotAvailableException) { }
                    catch (InvalidOperationException failure) { report.Error = failure.Message; }
                }
            }
            Thread.Sleep(100);
        }
        return report;
    }

    public void WaitForClose(IntPtr window, int processId)
    {
        var time = Stopwatch.StartNew();
        while (time.ElapsedMilliseconds < 12000)
        {
            if (Title(window) == "ArcForge" &&
                events.Any(item => item.ProcessId == processId && item.Name == "Archive closed."))
                return;
            Thread.Sleep(80);
        }
        throw new TimeoutException("The native close or its UI Automation live-region event did not arrive.");
    }
}
'@

$fixture = Join-Path $Output 'Archive Status.zip'
$stream = [IO.File]::Open($fixture, [IO.FileMode]::CreateNew)
$archive = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Create)
try {
    $entry = $archive.CreateEntry('Workspace speech proof.txt')
    $entry.LastWriteTime = [DateTimeOffset]::Parse('2026-01-15T10:30:00Z')
    $entryStream = $entry.Open()
    try {
        $payload = [Text.Encoding]::UTF8.GetBytes("Public ArcForge accessibility fixture.`n")
        $entryStream.Write($payload, 0, $payload.Length)
    } finally { $entryStream.Dispose() }
} finally { $archive.Dispose() }

$hash = (Get-FileHash -LiteralPath $fixture).Hash
$app = $null
$observer = $null
$narrator = $null
$report = [ordered]@{
    status = 'failed'
    os = [Environment]::OSVersion.Version.ToString()
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    source = (git rev-parse HEAD)
    snapshot = $env:GITHUB_SHA
    input = 'Ctrl+W'
    narrator_speech_requested = $env:ARCFORGE_PROBE_NARRATOR_SPEECH -eq '1'
    row_speech_requested = $env:ARCFORGE_PROBE_NARRATOR_ROW -eq '1'
    foreground_before = $false
    foreground_after = $false
    fixture_unchanged = $false
    events = @()
}
try {
    if ($report.narrator_speech_requested) {
        if (Get-Process -Name Narrator -ErrorAction SilentlyContinue) {
            throw 'The disposable Windows desktop already had Narrator running.'
        }
        $narratorPath = Join-Path $env:WINDIR 'System32/Narrator.exe'
        $report.narrator_version = (Get-Item -LiteralPath $narratorPath).VersionInfo.FileVersion
        $narrator = Start-Process -FilePath $narratorPath -PassThru
        Start-Sleep -Milliseconds 4200
        if ($narrator.HasExited) { throw 'Narrator did not stay running.' }
    }
    $app = Start-Process -FilePath $Application -ArgumentList ('"' + $fixture + '"') -PassThru
    $window = [ArcForgeStatusObserver]::WaitForArchive($app, [IO.Path]::GetFileName($fixture))
    $report.title_before = [ArcForgeStatusObserver]::Title($window)
    $observer = [ArcForgeStatusObserver]::new($window)
    if ($narrator) {
        [ArcForgeStatusObserver]::ReadArchiveTitle($window, $app.Id)
        Start-Sleep -Milliseconds 2500
        if ($report.row_speech_requested) {
            $report.row_focus = [ArcForgeStatusObserver]::SelectArchiveRow($window, $app.Id, 'Workspace speech proof.txt')
            if ($report.row_focus.Name -cne 'Workspace speech proof.txt' -or
                ($report.row_focus.Selected -ne $true -and $report.row_focus.ToggleState -cne 'On')) {
                throw 'The Down key did not focus the selected archive row in UI Automation.'
            }
            Start-Sleep -Milliseconds 1600
        }
    }
    $report.foreground_before = [ArcForgeStatusObserver]::FocusedWindow($window, $app.Id)
    [ArcForgeStatusObserver]::CloseArchive($window, $app.Id)
    [void]$observer.WaitForClose($window, $app.Id)
    Start-Sleep -Milliseconds 250
    $report.title_after = [ArcForgeStatusObserver]::Title($window)
    $report.foreground_after = [ArcForgeStatusObserver]::FocusedWindow($window, $app.Id)
    $matching = @($observer.Snapshot() | Where-Object { $_.ProcessId -eq $app.Id -and $_.Name -ceq 'Archive closed.' })
    $report.fixture_unchanged = (Get-FileHash -LiteralPath $fixture).Hash -ceq $hash
    if ($matching.Count -ne 1 -or $matching[0].Priority -ne 1 -or $matching[0].Focused -or
        -not $report.foreground_before -or -not $report.foreground_after -or -not $report.fixture_unchanged) {
        throw 'Close Archive did not emit exactly one polite, unfocused live-region event while preserving the original fixture.'
    }
    if ($narrator) {
        Start-Sleep -Milliseconds 900
        $report.narrator_recap = [ArcForgeStatusObserver]::ReadNarratorRecap($window, $app.Id, $narrator.Id, $report.row_speech_requested)
        if (-not $report.narrator_recap.ArchiveTitleFound) {
            throw 'Narrator speech recap did not contain the calibration title of the synthetic archive.'
        }
        if (-not $report.narrator_recap.CloseAnnouncementFound) {
            throw 'Narrator read the archive title, but its speech recap did not contain the automatic close announcement.'
        }
        if ($report.row_speech_requested -and -not $report.narrator_recap.SelectedRowNameFound) {
            throw 'Narrator speech recap did not contain the selected fixture row name.'
        }
    }
    $report.status = 'passed'
} catch {
    $report.error = $_.Exception.GetBaseException().Message
    throw
} finally {
    if ($observer) {
        $report.events = $observer.Snapshot()
        $observer.Dispose()
    }
    $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'archive-status.json')
    if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id }
    if ($narrator -and -not $narrator.HasExited) { Stop-Process -Id $narrator.Id }
}
