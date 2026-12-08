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
    $entry = $archive.CreateEntry('notes.txt')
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
$report = [ordered]@{
    status = 'failed'
    os = [Environment]::OSVersion.Version.ToString()
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    source = (git rev-parse HEAD)
    snapshot = $env:GITHUB_SHA
    input = 'Ctrl+W'
    foreground_before = $false
    foreground_after = $false
    fixture_unchanged = $false
    events = @()
}
try {
    $app = Start-Process -FilePath $Application -ArgumentList ('"' + $fixture + '"') -PassThru
    $window = [ArcForgeStatusObserver]::WaitForArchive($app, [IO.Path]::GetFileName($fixture))
    $report.title_before = [ArcForgeStatusObserver]::Title($window)
    $observer = [ArcForgeStatusObserver]::new($window)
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
}
