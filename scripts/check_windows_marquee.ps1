# Verify Outline selection using the real Windows input stream on an isolated CI desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true') {
    throw 'The Windows drag check requires an isolated, interactive Windows CI desktop.'
}
$Application = [IO.Path]::GetFullPath($Application)
$Output = [IO.Path]::GetFullPath($Output)
if (-not [IO.File]::Exists($Application) -or [IO.Path]::GetFileName($Application) -ine 'arcforge.exe' -or
    (Test-Path -LiteralPath $Output)) {
    throw 'An ArcForge desktop executable and a new output directory are required.'
}
$null = New-Item -ItemType Directory -Path $Output
$Fixture = Join-Path $Output 'marquee-demo.zip'
& python (Join-Path $PSScriptRoot 'generate_ui_fixture.py') $Fixture --long-outline
if ($LASTEXITCODE -ne 0) { throw 'Could not generate the synthetic Outline archive.' }
$FixtureHash = (Get-FileHash -LiteralPath $Fixture -Algorithm SHA256).Hash.ToLowerInvariant()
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
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Windows.Automation;
using AutomationRect = System.Windows.Rect;

public sealed class ArcForgeMarquee
{
    const int FixtureRows = 100;
    const uint LeftDown = 0x0002, LeftUp = 0x0004;
    const uint ExtendedFrameBounds = 9;
    const uint RootWindow = 2;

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
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out NativeRect bounds);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern short GetAsyncKeyState(int key);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern bool GetCursorPos(out Point point);
    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint count, ref Input input, int size);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, uint attribute, out NativeRect bounds, int size);
    [DllImport("dwmapi.dll")] static extern int DwmFlush();

    public sealed class Report
    {
        public string Status = "captured";
        public string Reason;
        public int Width, Height, Dpi, VisibleRows;
        public DragEvidence Below, Above;
    }

    public sealed class DragEvidence
    {
        public int[] Press, Outside;
        public int[] Selected, FirstRow;
    }

    sealed class Row
    {
        public int Index;
        public AutomationRect Bounds;
        public Point Midpoint => new Point((int)(Bounds.Left + Bounds.Width * 0.62), (int)(Bounds.Top + Bounds.Height / 2));
    }

    sealed class Outline
    {
        public int Selected;
        public List<Row> Rows = new List<Row>();
        public int First => Rows.Count == 0 ? -1 : Rows[0].Index;
        public override string ToString() => $"{Selected} selected, first visible row {First}, {Rows.Count} visible rows";
    }

    readonly IntPtr window;
    readonly Rectangle frame, display;
    readonly string output;

    static Rectangle Frame(IntPtr window)
    {
        if (DwmGetWindowAttribute(window, ExtendedFrameBounds, out NativeRect bounds, Marshal.SizeOf<NativeRect>()) != 0)
            return Rectangle.Empty;
        return Rectangle.FromLTRB(bounds.Left, bounds.Top, bounds.Right, bounds.Bottom);
    }

    ArcForgeMarquee(IntPtr window, Rectangle frame, Rectangle display, string output)
    {
        this.window = window;
        this.frame = frame;
        this.display = display;
        this.output = output;
    }

    void VerifyFrame()
    {
        if (GetForegroundWindow() != window || Frame(window) != frame)
            throw new InvalidOperationException("ArcForge lost the foreground or moved during the gesture.");
    }

    bool Hit(Point point) => GetAncestor(WindowFromPoint(point), RootWindow) == window;

    Outline Read()
    {
        VerifyFrame();
        var snapshot = new Outline();
        var root = AutomationElement.FromHandle(window);
        foreach (AutomationElement node in root.FindAll(TreeScope.Descendants, Condition.TrueCondition))
        {
            try
            {
                var info = node.Current;
                string name = info.Name ?? "";
                Match selected = Regex.Match(name, "^([0-9]+) selected$");
                if (selected.Success) snapshot.Selected = int.Parse(selected.Groups[1].Value);
                Match file = Regex.Match(name, "^entry-([0-9]{3})[.]txt$");
                if (!file.Success) continue;
                var bounds = info.BoundingRectangle;
                if (!bounds.IsEmpty && bounds.Height > 10 && bounds.Top > frame.Top && bounds.Bottom < frame.Bottom - 14)
                    snapshot.Rows.Add(new Row { Index = int.Parse(file.Groups[1].Value), Bounds = bounds });
            }
            // A virtual row can leave the viewport after FindAll.
            catch (ElementNotAvailableException) { }
        }
        snapshot.Rows.Sort((left, right) => left.Index.CompareTo(right.Index));
        return snapshot;
    }

    Outline WaitFor(Func<Outline, bool> condition, string expected, int milliseconds = 6000)
    {
        var deadline = Stopwatch.StartNew();
        Outline state = new Outline();
        string lastUnavailable = "";
        while (deadline.ElapsedMilliseconds < milliseconds)
        {
            try
            {
                state = Read();
                if (condition(state)) return state;
            }
            catch (ElementNotAvailableException error)
            {
                lastUnavailable = $" UI Automation provider unavailable ({error.HResult:X8}).";
            }
            Thread.Sleep(65);
        }
        throw new TimeoutException($"Waiting for {expected}. Windows UI Automation last read {state}.{lastUnavailable}");
    }

    void Move(Point point, bool inside)
    {
        VerifyFrame();
        if (!display.Contains(point) || Hit(point) != inside)
            throw new InvalidOperationException($"The requested pointer position {point} is outside the verified surface.");
        if (!SetCursorPos(point.X, point.Y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        VerifyPointer(point);
    }

    static void VerifyPointer(Point point)
    {
        if (!GetCursorPos(out Point actual) || actual != point)
            throw new InvalidOperationException($"Windows did not place the pointer at {point}. Actual position: {actual}.");
    }

    static void Button(uint flags)
    {
        var input = new Input { Type = 0, Mouse = new MouseInput { Flags = flags } };
        if (SendInput(1, ref input, Marshal.SizeOf<Input>()) != 1)
            throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not deliver the left button through SendInput.");
    }

    void Capture(string name)
    {
        VerifyFrame();
        for (int x = frame.Left + 16; x < frame.Right; x += frame.Width / 3)
            for (int y = frame.Top + 16; y < frame.Bottom; y += frame.Height / 3)
                if (!Hit(new Point(x, y))) throw new InvalidOperationException("Another window covers ArcForge.");
        if (DwmFlush() != 0) throw new InvalidOperationException("Could not flush the Windows desktop compositor.");
        using (var bitmap = new Bitmap(frame.Width, frame.Height, PixelFormat.Format24bppRgb))
        using (var graphics = Graphics.FromImage(bitmap))
        {
            graphics.CopyFromScreen(frame.Location, Point.Empty, frame.Size, CopyPixelOperation.SourceCopy);
            VerifyFrame();
            bitmap.Save(Path.Combine(output, name + ".png"), ImageFormat.Png);
        }
    }

    DragEvidence Drag(Outline initial, int visible, bool down)
    {
        int last = initial.Rows.Count - 1;
        // The virtual table can register a clipped last row for layout.
        Point start = initial.Rows[down ? 0 : last - 3].Midpoint;
        Point inside = initial.Rows[last / 2].Midpoint;
        inside.X -= 20;
        if (!GetWindowRect(window, out NativeRect outer))
            throw new InvalidOperationException("Could not read the full ArcForge window bounds.");
        Point outside = new Point(inside.X, down ? outer.Bottom + 12 : outer.Top - 12);
        string name = down ? "down" : "up";
        Move(start, true);
        if ((GetAsyncKeyState(1) & 0x8000) != 0 || !Hit(start))
            throw new InvalidOperationException("The mouse is already pressed or does not hit ArcForge.");

        Outline first, outsideState, beforeRelease;
        Button(LeftDown);
        try
        {
            Move(inside, true);
            first = WaitFor(s => s.Selected >= 3 && s.Selected < visible, "the first rows to be selected");
            Capture(name + "-01-in-list");
            Move(outside, false);
            // Leave enough rows above the second anchor to verify two
            // viewports on the return drag.
            int minimum = (down ? 3 : 2) * visible;
            outsideState = WaitFor(s => s.Selected >= minimum && (down ? s.First > first.First : s.First >= 0 && s.First < first.First),
                "selection to grow beyond two viewports with the pressed pointer outside the window", 8000);
            VerifyPointer(outside);
            if ((GetAsyncKeyState(1) & 0x8000) == 0)
                throw new InvalidOperationException("The Windows mouse button was released during the test.");
            Capture(name + "-02-outside-window");
            beforeRelease = Read();
            VerifyScrollRoom(beforeRelease, down);
        }
        finally { Button(LeftUp); }

        var stopped = WaitFor(s => s.Selected >= outsideState.Selected, "selection to remain after mouse-up");
        var stable = Stopwatch.StartNew();
        while (stable.ElapsedMilliseconds < 800)
        {
            Thread.Sleep(80);
            var latest = Read();
            if (latest.Selected != stopped.Selected || latest.First != stopped.First)
                throw new InvalidOperationException($"Selection or scrolling continued after release. Was {stopped}, now {latest}.");
        }
        if (stopped.Selected > beforeRelease.Selected + Math.Max(3, visible / 3))
            throw new InvalidOperationException("Too many rows were added after mouse-up.");
        VerifyScrollRoom(stopped, down);
        VerifyPointer(outside);
        Capture(name + "-03-released");
        return new DragEvidence {
            Press = new[] { start.X, start.Y }, Outside = new[] { outside.X, outside.Y },
            Selected = new[] { first.Selected, outsideState.Selected, stopped.Selected },
            FirstRow = new[] { first.First, outsideState.First, stopped.First }
        };
    }

    static void VerifyScrollRoom(Outline state, bool down)
    {
        if (state.Rows.Count == 0 ||
            (down ? state.Rows[state.Rows.Count - 1].Index >= FixtureRows - 2 : state.First <= 1))
            throw new InvalidOperationException("The drag reached the end of the range before the release could be tested.");
    }

    public static Report Run(Process app, string title, string output)
    {
        if (!Environment.UserInteractive || app.SessionId != Process.GetCurrentProcess().SessionId)
            throw new InvalidOperationException("An isolated interactive desktop session is required.");
        var previousDpi = SetThreadDpiAwarenessContext(new IntPtr(-4));
        if (previousDpi == IntPtr.Zero) throw new InvalidOperationException("Cannot read per-monitor coordinates.");
        string stage = "locating the foreground window";
        try
        {
            var display = new Rectangle(GetSystemMetrics(76), GetSystemMetrics(77), GetSystemMetrics(78), GetSystemMetrics(79));
            var wait = Stopwatch.StartNew();
            bool activationRequested = false, centered = false;
            while (wait.ElapsedMilliseconds < 7000 && !app.HasExited)
            {
                app.Refresh();
                IntPtr window = app.MainWindowHandle;
                var text = new StringBuilder(160);
                if (window != IntPtr.Zero && GetWindowThreadProcessId(window, out uint owner) != 0 &&
                    owner == app.Id && GetWindowText(window, text, text.Capacity) > 0 && text.ToString() == title)
                {
                    var frame = Frame(window);
                    if (!frame.IsEmpty && GetForegroundWindow() == window)
                    {
                        if (frame.Height + 48 > display.Height || frame.Width + 24 > display.Width)
                            return new Report { Status = "blocked", Reason = "The desktop is too small to hold the test window and its outside pointer positions." };
                        if (!centered)
                        {
                            stage = "centering the native window";
                            centered = true;
                            if (!GetWindowRect(window, out NativeRect outer) ||
                                !SetWindowPos(window, IntPtr.Zero,
                                    outer.Left + display.Left + (display.Width - frame.Width) / 2 - frame.Left,
                                    outer.Top + display.Top + (display.Height - frame.Height) / 2 - frame.Top,
                                    0, 0, 0x0015)) // NOSIZE | NOZORDER | NOACTIVATE
                                throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not position ArcForge within the desktop.");
                            Thread.Sleep(150);
                            continue;
                        }
                        if (!GetWindowRect(window, out NativeRect outsideBounds) || !display.Contains(frame) ||
                            outsideBounds.Top - 12 < display.Top || outsideBounds.Bottom + 12 >= display.Bottom)
                            return new Report { Status = "blocked", Reason = "The desktop has no pointer travel outside both vertical window edges." };
                        var scene = new ArcForgeMarquee(window, frame, display, output);
                        stage = "reading the initial Outline through Windows UI Automation";
                        var initial = scene.WaitFor(s => s.First == 0 && s.Rows.Count >= 12 && s.Selected == 0,
                            "the unselected Outline to finish loading");
                        int visible = initial.Rows.Count;
                        stage = "dragging down and releasing below the native window";
                        var below = scene.Drag(initial, visible, true);
                        stage = "dragging up and releasing above the native window";
                        var above = scene.Drag(scene.Read(), visible, false);
                        return new Report {
                            Width = frame.Width, Height = frame.Height, Dpi = (int)GetDpiForWindow(window),
                            VisibleRows = visible, Below = below, Above = above
                        };
                    }
                    if (!activationRequested) { SetForegroundWindow(window); activationRequested = true; }
                }
                Thread.Sleep(100);
            }
            if (activationRequested && !app.HasExited)
                return new Report { Status = "blocked", Reason = "The named ArcForge window did not gain a usable foreground frame." };
            throw new InvalidOperationException("The app did not open the synthetic archive in an ordinary ArcForge window.");
        }
        catch (Exception error)
        {
            throw new InvalidOperationException($"Failed while {stage}: {error.GetType().FullName} ({error.HResult:X8}) {error.Message}", error);
        }
        finally { SetThreadDpiAwarenessContext(previousDpi); }
    }
}
'@

$Start = [Diagnostics.ProcessStartInfo]::new($Application)
$Start.UseShellExecute = $false
$Start.Environment['ARCFORGE_PORTABLE_HOME'] = $PortableHome
$Start.ArgumentList.Add($Fixture)
$App = [Diagnostics.Process]::Start($Start)
try {
    $Report = [ArcForgeMarquee]::Run($App, 'marquee-demo.zip - ArcForge', $Output)
    if ((Get-FileHash -LiteralPath $Fixture -Algorithm SHA256).Hash.ToLowerInvariant() -ne $FixtureHash) {
        throw 'The selection gesture changed the original fixture.'
    }
    [ordered]@{
        status = $Report.Status
        reason = $Report.Reason
        source_commit = $env:GITHUB_SHA
        os_version = [Environment]::OSVersion.Version.ToString()
        fixture_sha256 = $FixtureHash
        input = 'SetCursorPos and SendInput on the interactive Windows desktop'
        observation = 'Windows UI Automation names, row bounds, and selection count'
        capture = 'Composed ArcForge window using Desktop CopyFromScreen'
        pixel_dimensions = @($Report.Width, $Report.Height)
        dpi = $Report.Dpi
        rows_in_view = $Report.VisibleRows
        down = $Report.Below
        up = $Report.Above
        observations = @('in_list', 'outside', 'after_release')
    } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $Output 'marquee.json') -Encoding utf8
    if ($Report.Status -eq 'blocked') { Write-Warning $Report.Reason }
} catch {
    [ordered]@{
        status = 'failed'
        reason = $_.Exception.Message
        exception = $_.Exception.GetBaseException().GetType().FullName
        source_commit = $env:GITHUB_SHA
        fixture_sha256 = $FixtureHash
    } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Output 'marquee.json') -Encoding utf8
    throw
} finally {
    if (-not $App.HasExited -and (-not $App.CloseMainWindow() -or -not $App.WaitForExit(5000))) {
        $App.Kill()
        if (-not $App.WaitForExit(5000)) { throw 'The verification app did not exit.' }
    }
    $App.Dispose()
}
