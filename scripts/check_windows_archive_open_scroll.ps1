# Verify Outline scroll after canceling and confirming the native Open picker.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or -not [Environment]::UserInteractive) {
    throw 'The replay requires an isolated, interactive Windows CI desktop.'
}
$Application = [IO.Path]::GetFullPath($Application)
$Output = [IO.Path]::GetFullPath($Output)
if (-not [IO.File]::Exists($Application) -or [IO.Path]::GetFileName($Application) -ine 'arcforge.exe' -or
    (Test-Path -LiteralPath $Output)) {
    throw 'An ArcForge desktop executable and a new output directory are required.'
}
$null = New-Item -ItemType Directory -Path $Output
$PortableHome = Join-Path $Output 'settings'
$null = New-Item -ItemType Directory -Path $PortableHome
[IO.File]::WriteAllText((Join-Path $PortableHome 'settings.json'), '{"appearance":"light","window":{"width":880,"height":540}}')

Add-Type -AssemblyName System.Drawing.Common
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName WindowsBase
$FrameworkReferences = @(
    [System.Windows.Automation.AutomationElement].Assembly.Location,
    [System.Windows.Automation.ControlType].Assembly.Location,
    [System.Windows.Rect].Assembly.Location,
    [Drawing.Bitmap].Assembly.Location
) + @(Get-ChildItem -LiteralPath ([IO.Path]::GetDirectoryName([Drawing.Bitmap].Assembly.Location)) `
    -Filter 'System.Private.Windows.*.dll' | ForEach-Object { $_.FullName })
$Names = @($FrameworkReferences | ForEach-Object { [IO.Path]::GetFileName($_) })
$References = @(Get-ChildItem -LiteralPath (Join-Path $PSHOME 'ref') -Filter '*.dll' |
    Where-Object { $Names -notcontains $_.Name } | ForEach-Object { $_.FullName }) + $FrameworkReferences
Add-Type -ReferencedAssemblies @($References | Sort-Object -Unique) -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Windows.Automation;

public static class ArcForgeOpenScroll
{
    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    struct MouseInput { public int X, Y; public uint Data, Flags, Time; public UIntPtr ExtraInfo; }
    [StructLayout(LayoutKind.Sequential)]
    struct Input { public uint Type; public MouseInput Mouse; }

    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder title, int size);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr window, uint flags);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr window, uint command);
    [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr window, int id);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out NativeRect bounds);
    [DllImport("user32.dll")] static extern bool GetCursorPos(out Point point);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern int GetClassName(IntPtr window, StringBuilder name, int capacity);
    [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint count, ref Input input, int size);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, uint attribute, out NativeRect bounds, int size);
    [DllImport("dwmapi.dll")] static extern int DwmFlush();

    public sealed class Outline
    {
        public int First = -1;
        public double FirstY;
        public int VisibleRows;
        public Point WheelPoint;
    }

    static string Title(IntPtr window)
    {
        var title = new StringBuilder(160);
        GetWindowText(window, title, title.Capacity);
        return title.ToString();
    }

    public static IntPtr WaitForOwner(Process app, string title)
    {
        var elapsed = Stopwatch.StartNew();
        bool activationRequested = false;
        while (elapsed.ElapsedMilliseconds < 10000)
        {
            app.Refresh();
            if (app.HasExited) throw new InvalidOperationException("ArcForge exited before its archive window opened.");
            var window = app.MainWindowHandle;
            if (window != IntPtr.Zero && Title(window) == title &&
                GetWindowThreadProcessId(window, out uint owner) != 0 && owner == app.Id)
            {
                if (GetForegroundWindow() == window) return window;
                if (!activationRequested) { SetForegroundWindow(window); activationRequested = true; }
            }
            Thread.Sleep(65);
        }
        if (activationRequested) return IntPtr.Zero;
        throw new TimeoutException("The synthetic archive did not open in the native window.");
    }

    static Rectangle Frame(IntPtr window)
    {
        if (DwmGetWindowAttribute(window, 9, out NativeRect bounds, Marshal.SizeOf<NativeRect>()) != 0)
            throw new InvalidOperationException("The archive window has no DWM bounds.");
        return Rectangle.FromLTRB(bounds.Left, bounds.Top, bounds.Right, bounds.Bottom);
    }

    static Outline Read(IntPtr window)
    {
        var frame = Frame(window);
        var snapshot = new Outline();
        var root = AutomationElement.FromHandle(window);
        foreach (AutomationElement node in root.FindAll(TreeScope.Descendants, Condition.TrueCondition))
        {
            try
            {
                var info = node.Current;
                var file = Regex.Match(info.Name ?? "", "^entry-([0-9]{3})[.]txt$");
                if (!file.Success) continue;
                var bounds = info.BoundingRectangle;
                if (bounds.IsEmpty || bounds.Height <= 10 || bounds.Top <= frame.Top || bounds.Bottom >= frame.Bottom - 14)
                    continue;
                snapshot.VisibleRows++;
                int index = int.Parse(file.Groups[1].Value);
                if (snapshot.First == -1 || index < snapshot.First)
                {
                    snapshot.First = index;
                    snapshot.FirstY = bounds.Top - frame.Top;
                    snapshot.WheelPoint = new Point((int)(bounds.Left + bounds.Width * 0.62), (int)(bounds.Top + bounds.Height / 2));
                }
            }
            catch (ElementNotAvailableException) { }
        }
        return snapshot;
    }

    public static Outline WaitForRows(IntPtr window, string title, int first)
    {
        var elapsed = Stopwatch.StartNew();
        var previous = new Outline();
        int settled = 0;
        int reads = 0;
        long slowest = 0;
        string gate = "never checked";
        while (elapsed.ElapsedMilliseconds < 10000)
        {
            bool foreground = GetForegroundWindow() == window;
            bool enabled = IsWindowEnabled(window);
            string shown = Title(window);
            gate = $"foreground {foreground}, enabled {enabled}, title '{shown}'";
            if (foreground && enabled && shown == title)
            {
                try
                {
                    var started = elapsed.ElapsedMilliseconds;
                    var latest = Read(window);
                    reads++;
                    slowest = Math.Max(slowest, elapsed.ElapsedMilliseconds - started);
                    bool expected = latest.VisibleRows >= 8 && (first < 0 ? latest.First > 10 : latest.First == first);
                    settled = expected && latest.First == previous.First && latest.FirstY == previous.FirstY
                        ? settled + 1 : 0;
                    if (settled >= 3) return latest;
                    previous = latest;
                }
                catch (ElementNotAvailableException) { }
            }
            Thread.Sleep(65);
        }
        throw new TimeoutException(
            $"Waiting for {title} at row expectation {first}. Last visible start: {previous.First}, " +
            $"{previous.VisibleRows} visible rows, first row at {previous.FirstY:0.#}; {reads} reads, " +
            $"slowest {slowest} ms; last check: {gate}.");
    }

    static void Move(IntPtr window, Point point)
    {
        if (GetForegroundWindow() != window || GetAncestor(WindowFromPoint(point), 2) != window ||
            !SetCursorPos(point.X, point.Y))
            throw new InvalidOperationException("The pointer did not land on the foreground archive window.");
    }

    static void Mouse(uint flags, uint data = 0)
    {
        var input = new Input { Type = 0, Mouse = new MouseInput { Flags = flags, Data = data } };
        if (SendInput(1, ref input, Marshal.SizeOf<Input>()) != 1)
            throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not deliver the Windows mouse input.");
    }

    public static void Scroll(IntPtr window, Point point)
    {
        Move(window, point);
        for (int tick = 0; tick < 16; tick++)
        {
            if (GetForegroundWindow() != window) throw new InvalidOperationException("ArcForge lost focus during the wheel gesture.");
            Mouse(0x0800, unchecked((uint)-120));
            Thread.Sleep(45);
        }
        var frame = Frame(window);
        Move(window, new Point(frame.Left + frame.Width / 2, frame.Top + 8));
    }

    static bool IsOwnedPicker(IntPtr window, IntPtr owner, uint pid)
    {
        if (window == IntPtr.Zero || !IsWindowVisible(window) || Title(window) != "Open archive" ||
            GetWindowThreadProcessId(window, out uint windowPid) == 0 || windowPid != pid ||
            GetWindow(window, 4) != owner)
            return false;
        var name = new StringBuilder(32);
        return GetClassName(window, name, name.Capacity) != 0 && name.ToString() == "#32770";
    }

    public static void ClickNativeCancel(IntPtr owner, string output)
    {
        GetWindowThreadProcessId(owner, out uint pid);
        var wait = Stopwatch.StartNew();
        while (wait.ElapsedMilliseconds < 10000)
        {
            var dialog = GetForegroundWindow();
            if (IsOwnedPicker(dialog, owner, pid))
            {
                var cancel = GetDlgItem(dialog, 2);
                if (cancel != IntPtr.Zero && IsWindowVisible(cancel) && IsWindowEnabled(cancel) &&
                    GetWindowRect(cancel, out NativeRect box))
                {
                    var point = new Point((box.Left + box.Right) / 2, (box.Top + box.Bottom) / 2);
                    // Wait for the dialog to occupy its final composed bounds and
                    // later verify the Cancel control is under the pointer.
                    var frame = Frame(dialog);
                    Thread.Sleep(350);
                    if (GetForegroundWindow() != dialog || !IsOwnedPicker(dialog, owner, pid) ||
                        Frame(dialog) != frame || WindowFromPoint(point) != cancel ||
                        DwmFlush() != 0)
                        throw new InvalidOperationException("The verified native Cancel target moved or lost foreground.");
                    using (var bitmap = new Bitmap(frame.Width, frame.Height, PixelFormat.Format24bppRgb))
                    using (var graphics = Graphics.FromImage(bitmap))
                    {
                        graphics.CopyFromScreen(frame.Location, Point.Empty, frame.Size, CopyPixelOperation.SourceCopy);
                        bitmap.Save(output, ImageFormat.Png);
                    }
                    if (!SetCursorPos(point.X, point.Y) || !GetCursorPos(out Point actual) || actual != point ||
                        WindowFromPoint(point) != cancel || GetForegroundWindow() != dialog)
                        throw new InvalidOperationException("The pointer did not land on the verified native Cancel button.");
                    Mouse(0x0002);
                    try { Thread.Sleep(60); }
                    finally { Mouse(0x0004); }
                    return;
                }
            }
            Thread.Sleep(65);
        }
        throw new TimeoutException("The foreground owned picker never exposed its native Cancel button.");
    }

    public static void OpenPicker(IntPtr window)
    {
        var condition = new AndCondition(
            new PropertyCondition(AutomationElement.NameProperty, "Open"),
            new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.Button));
        var elapsed = Stopwatch.StartNew();
        while (elapsed.ElapsedMilliseconds < 5000 && GetForegroundWindow() == window)
        {
            try
            {
                var button = AutomationElement.FromHandle(window).FindFirst(TreeScope.Descendants, condition);
                if (button != null)
                {
                    var info = button.Current;
                    var bounds = info.BoundingRectangle;
                    if (info.IsEnabled && !info.IsOffscreen && !bounds.IsEmpty)
                    {
                        // The native dialog can leave the pointer at Open when it closes.
                        // Re-enter the button so egui receives new pointer coordinates.
                        var frame = Frame(window);
                        Move(window, new Point(frame.Left + frame.Width / 2, frame.Top + 8));
                        Thread.Sleep(65);
                        var point = new Point((int)(bounds.Left + bounds.Width / 2), (int)(bounds.Top + bounds.Height / 2));
                        Move(window, point);
                        Thread.Sleep(65);
                        if (!GetCursorPos(out Point actual) || actual != point || GetForegroundWindow() != window ||
                            GetAncestor(WindowFromPoint(point), 2) != window)
                            throw new InvalidOperationException("The Open toolbar click did not target the foreground owner.");
                        Mouse(0x0002);
                        try { Thread.Sleep(60); }
                        finally { Mouse(0x0004); }
                        return;
                    }
                }
            }
            catch (ElementNotAvailableException) { }
            Thread.Sleep(65);
        }
        throw new TimeoutException("The archive toolbar Open button did not become available in the foreground window.");
    }

    public static void Capture(IntPtr window, string output)
    {
        var frame = Frame(window);
        if (GetForegroundWindow() != window || frame.IsEmpty || DwmFlush() != 0)
            throw new InvalidOperationException("The DWM workspace is unavailable.");
        for (int x = frame.Left + 16; x < frame.Right; x += frame.Width / 3)
            for (int y = frame.Top + 16; y < frame.Bottom; y += frame.Height / 3)
                if (GetAncestor(WindowFromPoint(new Point(x, y)), 2) != window)
                    throw new InvalidOperationException("Another window covers ArcForge.");
        using (var bitmap = new Bitmap(frame.Width, frame.Height, PixelFormat.Format24bppRgb))
        using (var graphics = Graphics.FromImage(bitmap))
        {
            graphics.CopyFromScreen(frame.Location, Point.Empty, frame.Size, CopyPixelOperation.SourceCopy);
            if (GetForegroundWindow() != window || Frame(window) != frame)
                throw new InvalidOperationException("ArcForge moved or lost focus during capture.");
            bitmap.Save(output, ImageFormat.Png);
        }
    }
}
'@

function Invoke-VerifiedPickerOpen($Capture) {
    $Helper = Join-Path $PSScriptRoot 'capture_windows_dialog.ps1'
    $CapturePath = Join-Path $Output $Capture
    $Receipt = & (Join-Path $PSHOME 'pwsh.exe') -NoProfile -File $Helper -AppProcessId $App.Id `
        -Title 'Open archive' -Kind open-panel -ArchiveAction Open -Output $CapturePath
    if ($LASTEXITCODE -ne 0) { throw 'The native picker could not confirm the replacement archive.' }
    $Native = $Receipt | ConvertFrom-Json
    if (-not $Native.ownership_verified -or -not $Native.dialog_was_foreground -or
        $Native.parent_window_id -ne $Window.ToInt64() -or -not $Native.cancellation.window_closed -or
        $Native.selected_fixture -ne 'Second.zip') {
        throw 'The native picker receipt did not establish Open under the verified owner.'
    }
    $Receipt | Set-Content -LiteralPath ([IO.Path]::ChangeExtension($CapturePath, '.json')) -Encoding utf8
}

# The ArcForge session folders and old spool folders in a temporary folder,
# with what each holds. A session that another process left there makes
# ArcForge ask at startup whether to delete it. The records name no file.
function Get-ArcForgeLeftovers([string] $Temporary) {
    foreach ($Spool in Get-ChildItem -LiteralPath $Temporary -Directory -Filter 'arcforge-spool-*' -Force -ErrorAction SilentlyContinue) {
        [ordered]@{ name = $Spool.Name; written = $Spool.LastWriteTimeUtc.ToString('o') }
    }
    $Root = Join-Path $Temporary 'arcforge-sessions'
    if (-not (Test-Path -LiteralPath $Root -PathType Container)) { return }
    foreach ($Session in Get-ChildItem -LiteralPath $Root -Force -ErrorAction SilentlyContinue) {
        $Entry = [ordered]@{ name = $Session.Name; written = $Session.LastWriteTimeUtc.ToString('o') }
        if ($Session.PSIsContainer) {
            $Entry.items = @(Get-ChildItem -LiteralPath $Session.FullName -Force -ErrorAction SilentlyContinue |
                ForEach-Object { $_.Name })
            try {
                $Marker = Get-Content -LiteralPath (Join-Path $Session.FullName 'session.json') -Raw | ConvertFrom-Json
                $Entry.pid = $Marker.pid
                $Entry.started = [DateTimeOffset]::FromUnixTimeMilliseconds($Marker.started).ToString('o')
            } catch { $Entry.marker = 'unreadable' }
            $Entry.work = @(Get-ChildItem -LiteralPath $Session.FullName -Directory -Filter 'work-*' -Force -ErrorAction SilentlyContinue |
                ForEach-Object {
                    try { (Get-Content -LiteralPath (Join-Path $_.FullName 'work.json') -Raw | ConvertFrom-Json).purpose }
                    catch { 'unreadable' }
                })
        }
        $Entry
    }
}

$Generator = Join-Path $PSScriptRoot 'generate_ui_fixture.py'
$Original = Join-Path $Output 'Original.zip'
$Second = Join-Path $Output 'Second.zip'
& python $Generator $Original --long-outline 120
if ($LASTEXITCODE -ne 0) { throw 'Could not generate the first archive.' }
& python $Generator $Second --long-outline 160
if ($LASTEXITCODE -ne 0) { throw 'Could not generate the second archive.' }
$InputHashes = Get-FileHash -LiteralPath $Original, $Second
# Earlier steps of the job run ArcForge and its tests in the runner's own
# temporary folder. Record what they left there, and give this check a
# folder of its own, so that a recovery question about their sessions
# cannot cover the window this check reads.
$SharedLeftovers = @(Get-ArcForgeLeftovers ([IO.Path]::GetTempPath()))
$PrivateTemp = Join-Path ([IO.Path]::GetTempPath()) "arcforge-open-scroll-$PID"
$null = New-Item -ItemType Directory -Force -Path $PrivateTemp
$Start = [Diagnostics.ProcessStartInfo]::new($Application)
$Start.UseShellExecute = $false
$Start.Environment['ARCFORGE_PORTABLE_HOME'] = $PortableHome
$Start.Environment['TMP'] = $PrivateTemp
$Start.Environment['TEMP'] = $PrivateTemp
$Start.ArgumentList.Add($Original)
$App = [Diagnostics.Process]::Start($Start)
$Dpi = [ArcForgeOpenScroll]::SetThreadDpiAwarenessContext([IntPtr](-4))
$Window = [IntPtr]::Zero
$Report = [ordered]@{
    status = 'failed'
    source_commit = $env:GITHUB_SHA
    os_version = [Environment]::OSVersion.Version.ToString()
    input = 'SendInput wheel, toolbar clicks and native Cancel click, verified native picker Open command'
    observation = 'Windows UI Automation and DWM workspace captures'
    shared_temp_leftovers = $SharedLeftovers
}
try {
    if ($Dpi -eq [IntPtr]::Zero) { throw 'Could not enable native per-monitor coordinates.' }
    $Window = [ArcForgeOpenScroll]::WaitForOwner($App, 'Original.zip - ArcForge')
    if ($Window -eq [IntPtr]::Zero) {
        $Report.status = 'blocked'
        $Report.reason = 'The native archive window did not gain the foreground.'
        Write-Warning $Report.reason
        return
    }
    $Report.dpi = [ArcForgeOpenScroll]::GetDpiForWindow($Window)
    $Initial = [ArcForgeOpenScroll]::WaitForRows($Window, 'Original.zip - ArcForge', 0)
    $Report.initial_row_y = $Initial.FirstY
    [ArcForgeOpenScroll]::Scroll($Window, $Initial.WheelPoint)
    $Scrolled = [ArcForgeOpenScroll]::WaitForRows($Window, 'Original.zip - ArcForge', -1)
    $Report.row_before_cancel = $Scrolled.First
    $Report.row_y_before_cancel = $Scrolled.FirstY
    [ArcForgeOpenScroll]::Capture($Window, (Join-Path $Output '01-scrolled-original.png'))
    [ArcForgeOpenScroll]::OpenPicker($Window)
    [ArcForgeOpenScroll]::ClickNativeCancel($Window, (Join-Path $Output '02-open-picker-before-cancel.png'))
    $Canceled = [ArcForgeOpenScroll]::WaitForRows($Window, 'Original.zip - ArcForge', $Scrolled.First)
    if ($Canceled.FirstY -ne $Scrolled.FirstY) { throw 'Cancel shifted the first visible row.' }
    $Report.row_after_cancel = $Canceled.First
    $Report.row_y_after_cancel = $Canceled.FirstY
    [ArcForgeOpenScroll]::Capture($Window, (Join-Path $Output '03-cancel-keeps-position.png'))

    [ArcForgeOpenScroll]::OpenPicker($Window)
    Invoke-VerifiedPickerOpen '04-open-picker-before-open.png'
    $Opened = [ArcForgeOpenScroll]::WaitForRows($Window, 'Second.zip - ArcForge', 0)
    if ($Opened.FirstY -ne $Initial.FirstY) { throw 'The first row of the new archive did not start at the top.' }
    $Report.row_after_open = $Opened.First
    $Report.row_y_after_open = $Opened.FirstY
    [ArcForgeOpenScroll]::Capture($Window, (Join-Path $Output '05-replacement-starts-at-first-entry.png'))
    foreach ($Fixture in $InputHashes) {
        if ((Get-FileHash -LiteralPath $Fixture.Path).Hash -ne $Fixture.Hash) {
            throw 'The replay changed a synthetic input archive.'
        }
    }
    $Report.source_fixtures_unchanged = $true
    $Report.status = 'captured'
} catch {
    $Report.reason = $_.Exception.GetBaseException().Message
    # Keep the window as it was when the check gave up.
    if ($Window -ne [IntPtr]::Zero) {
        try { [ArcForgeOpenScroll]::Capture($Window, (Join-Path $Output 'failure.png')) } catch { }
    }
    throw
} finally {
    if ($Dpi -ne [IntPtr]::Zero) { $null = [ArcForgeOpenScroll]::SetThreadDpiAwarenessContext($Dpi) }
    try {
        if (-not $App.HasExited -and (-not $App.CloseMainWindow() -or -not $App.WaitForExit(5000))) {
            $App.Kill()
            if (-not $App.WaitForExit(5000)) { throw 'The verification app did not exit.' }
        }
        $App.Dispose()
    } finally {
        # What this check's own ArcForge left after it quit.
        $Report.own_temp_leftovers = @(Get-ArcForgeLeftovers $PrivateTemp)
        $Report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'replay.json') -Encoding utf8
        Remove-Item -LiteralPath $PrivateTemp -Recurse -Force -ErrorAction SilentlyContinue
    }
}
