# Verify Outline selection and pane motion on an isolated Windows CI desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [switch]$Startup
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true') {
    throw 'Windows input and animation checks require an isolated, interactive Windows CI desktop.'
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
    const uint GetClientAreaAnimation = 0x1042, SetClientAreaAnimation = 0x1043;
    const uint SendSettingChange = 0x0002;
    const int MotionSampleHeight = 15;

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
    delegate bool EnumWindow(IntPtr window, IntPtr context);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumWindow callback, IntPtr context);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int size);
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
    [DllImport("user32.dll", EntryPoint = "SystemParametersInfoW", SetLastError = true)]
    static extern bool ReadSystemParameter(uint action, uint parameter, out int value, uint flags);
    [DllImport("user32.dll", EntryPoint = "SystemParametersInfoW", SetLastError = true)]
    static extern bool WriteSystemParameter(uint action, uint parameter, IntPtr value, uint flags);

    public sealed class Report
    {
        public string Status = "captured";
        public string Reason;
        public int Width, Height, Dpi, VisibleRows;
        public DragEvidence Below, Above;
        public MotionEvidence Motion;
        public StartupStep[] Startup;
        public string MotionError;
    }

    public sealed class StartupStep
    {
        public string Action;
        public int[] PaneWidths;
    }

    public sealed class DragEvidence
    {
        public int[] Press, Outside;
        public int[] Selected, FirstRow;
    }

    public sealed class MotionEvidence
    {
        public bool OriginalEnabled, RestoredEnabled;
        public int[] OpenWidths;
        public List<PaneTransition> Transitions = new List<PaneTransition>();
    }

    public sealed class PaneTransition
    {
        public string Phase, Pane, Direction;
        public bool AnimationsEnabled;
        public int EndpointMilliseconds, LargestSampleGapMilliseconds;
        // Each pair contains elapsed milliseconds and the observed pane width.
        public List<int[]> Samples = new List<int[]>();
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

    bool Capture(string name, int openInspectorWidth = 0, IntPtr popup = default)
    {
        VerifyFrame();
        for (int x = frame.Left + 16; x < frame.Right; x += frame.Width / 3)
            for (int y = frame.Top + 16; y < frame.Bottom; y += frame.Height / 3)
            {
                IntPtr hit = GetAncestor(WindowFromPoint(new Point(x, y)), RootWindow);
                if (hit != window && (popup == IntPtr.Zero || hit != popup))
                    throw new InvalidOperationException("Another window covers ArcForge.");
            }
        if (openInspectorWidth == 0 && DwmFlush() != 0)
            throw new InvalidOperationException("Could not flush the Windows desktop compositor.");
        using (var bitmap = new Bitmap(frame.Width, frame.Height, PixelFormat.Format24bppRgb))
        using (var graphics = Graphics.FromImage(bitmap))
        {
            graphics.CopyFromScreen(frame.Location, Point.Empty, frame.Size, CopyPixelOperation.SourceCopy);
            VerifyFrame();
            if (openInspectorWidth > 0)
            {
                int width = ReadPaneWidths(bitmap, MotionSampleRow)[1];
                if (width <= 0 || width >= openInspectorWidth) return false;
            }
            bitmap.Save(Path.Combine(output, name + ".png"), ImageFormat.Png);
            return true;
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

    static bool AnimationsEnabled()
    {
        if (!ReadSystemParameter(GetClientAreaAnimation, 0, out int value, 0))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not query the Windows client-area animation setting.");
        return value != 0;
    }

    static void SetAnimations(bool enabled)
    {
        if (!WriteSystemParameter(SetClientAreaAnimation, 0, new IntPtr(enabled ? 1 : 0), SendSettingChange))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not set the session's client-area animation preference.");
        if (AnimationsEnabled() != enabled)
            throw new InvalidOperationException("Windows returned a different client-area animation preference.");
    }

    Point PaneToggle(string name)
    {
        var root = AutomationElement.FromHandle(window);
        var checkbox = new AndCondition(new PropertyCondition(AutomationElement.NameProperty, name),
            new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.CheckBox));
        var toggle = root.FindFirst(TreeScope.Descendants, checkbox);
        if (toggle == null || !toggle.Current.IsEnabled || toggle.Current.BoundingRectangle.IsEmpty)
            throw new InvalidOperationException($"The {name} toolbar toggle was unavailable.");
        var bounds = toggle.Current.BoundingRectangle;
        return new Point((int)(bounds.Left + bounds.Width / 2), (int)(bounds.Top + bounds.Height / 2));
    }

    // Sample two rows below the inspector card. The same one-pixel divider
    // runs through both rows, while scrollbar handles and text do not.
    int MotionSampleRow => frame.Height * 4 / 5;

    int[] PaneWidths(Bitmap strip, Graphics graphics)
    {
        VerifyFrame();
        graphics.CopyFromScreen(frame.Left, frame.Top + MotionSampleRow,
            0, 0, strip.Size, CopyPixelOperation.SourceCopy);
        return ReadPaneWidths(strip, 0);
    }

    static int[] ReadPaneWidths(Bitmap bitmap, int row)
    {
        const int Divider = unchecked((int)0xffbebebe);
        int[] widths = new int[2];
        for (int x = 1; x < bitmap.Width - 1; x++)
        {
            if (bitmap.GetPixel(x, row).ToArgb() != Divider ||
                bitmap.GetPixel(x, row + MotionSampleHeight - 1).ToArgb() != Divider)
                continue;
            if (x < bitmap.Width / 3) widths[0] = x;
            if (x > bitmap.Width / 2 && widths[1] == 0) widths[1] = bitmap.Width - x - 1;
        }
        return widths;
    }

    PaneTransition TrackMotion(Bitmap strip, Graphics graphics, MotionEvidence evidence,
        Point toggle, string phase, int pane, bool closing, bool enabled)
    {
        var transition = new PaneTransition {
            Phase = phase, Pane = pane == 0 ? "Files" : "Inspector",
            Direction = closing ? "close" : "open", AnimationsEnabled = enabled
        };
        string label = $"{phase}-{transition.Pane.ToLowerInvariant()}-{transition.Direction}";
        int open = evidence.OpenWidths[pane];
        int start = closing ? open : 0, end = closing ? 0 : open;
        int other = evidence.OpenWidths[1 - pane];
        var initial = PaneWidths(strip, graphics);
        if (initial[pane] != start || initial[1 - pane] != other)
            throw new InvalidOperationException($"Unexpected pane widths before {label}: {string.Join(", ", initial)}.");
        Move(toggle, true);
        // Let the window process mouse enter/move after the marquee finished
        // outside its frame. Send the down and up as separate input frames.
        Thread.Sleep(60);
        VerifyPointer(toggle);
        Button(LeftDown);
        Thread.Sleep(32);
        var clock = Stopwatch.StartNew();
        Button(LeftUp);
        transition.Samples.Add(new[] { 0, start });
        int previous = start, previousTime = 0, maxGap = 0, intermediate = 0, endpoint = -1;
        bool needsIntermediateFrame = enabled && closing && pane == 1, savedIntermediate = false;
        while (clock.ElapsedMilliseconds < 550)
        {
            var widths = PaneWidths(strip, graphics);
            if (widths[1 - pane] != other)
                throw new InvalidOperationException($"The other pane moved during {label}: {string.Join(", ", widths)}.");
            int now = (int)clock.ElapsedMilliseconds;
            maxGap = Math.Max(maxGap, now - previousTime);
            previousTime = now;
            int width = widths[pane];
            if (width != previous)
            {
                if (closing ? width < end || width > previous : width > end || width < previous)
                    throw new InvalidOperationException($"The divider reversed or passed its endpoint during {label}: {previous} to {width}, target {end}.");
                transition.Samples.Add(new[] { now, width });
                previous = width;
                if (width == end && endpoint < 0)
                    endpoint = now;
                else if (width != start && width != end)
                {
                    intermediate++;
                    if (needsIntermediateFrame && !savedIntermediate && intermediate >= 2)
                        savedIntermediate = Capture(label + "-intermediate", open);
                }
            }
            Thread.Sleep(4);
        }
        transition.EndpointMilliseconds = endpoint;
        transition.LargestSampleGapMilliseconds = maxGap;
        if (previous != end || (enabled ? intermediate < 2 : intermediate != 0 || endpoint > 125 || maxGap > 125))
        {
            Capture(label + "-unexpected");
            throw new InvalidOperationException($"Unexpected motion for {label}. Click at ({toggle.X - frame.X}, {toggle.Y - frame.Y}) in the composed frame. End {previous}/{end} at {endpoint} ms, intermediate widths {intermediate}, largest sample gap {maxGap} ms. Samples: {string.Join("; ", transition.Samples.ConvertAll(s => $"{s[0]} ms = {s[1]} px"))}.");
        }
        if (needsIntermediateFrame && !savedIntermediate)
            throw new InvalidOperationException($"Could not capture an intermediate desktop frame during {label}.");
        if (!enabled && closing && pane == 0)
            Capture(label + "-settled");
        return transition;
    }

    MotionEvidence VerifyPaneMotion()
    {
        var toggles = new[] { PaneToggle("Files"), PaneToggle("Inspector") };
        using (var strip = new Bitmap(frame.Width, MotionSampleHeight, PixelFormat.Format24bppRgb))
        using (var graphics = Graphics.FromImage(strip))
        {
            var evidence = new MotionEvidence { OriginalEnabled = AnimationsEnabled(), OpenWidths = PaneWidths(strip, graphics) };
            if (evidence.OpenWidths[0] < frame.Width / 10 || evidence.OpenWidths[1] < frame.Width / 5)
                throw new InvalidOperationException($"Could not find both open pane dividers: {string.Join(", ", evidence.OpenWidths)}.");
            try
            {
                var phases = new[] { "disabled", "enabled", "disabled-again" };
                for (int phase = 0; phase < phases.Length; phase++)
                {
                    bool enabled = phase == 1;
                    SetAnimations(enabled);
                    for (int pane = 0; pane < toggles.Length; pane++)
                    {
                        evidence.Transitions.Add(TrackMotion(strip, graphics, evidence, toggles[pane], phases[phase], pane, true, enabled));
                        evidence.Transitions.Add(TrackMotion(strip, graphics, evidence, toggles[pane], phases[phase], pane, false, enabled));
                    }
                }
            }
            finally
            {
                SetAnimations(evidence.OriginalEnabled);
                evidence.RestoredEnabled = AnimationsEnabled();
            }
            return evidence;
        }
    }

    static Point Center(AutomationRect bounds) => new Point(
        (int)(bounds.Left + bounds.Width / 2), (int)(bounds.Top + bounds.Height / 2));

    Point ViewHeading()
    {
        var root = AutomationElement.FromHandle(window);
        foreach (AutomationElement heading in root.FindAll(TreeScope.Descendants,
            new PropertyCondition(AutomationElement.NameProperty, "View")))
        {
            var info = heading.Current;
            var bounds = info.BoundingRectangle;
            if (info.IsEnabled && !info.IsOffscreen && !bounds.IsEmpty &&
                bounds.Top >= frame.Top && bounds.Top + bounds.Height / 2 < frame.Top + GetDpiForWindow(window) / 3)
                return Center(bounds);
        }
        throw new InvalidOperationException("The View heading in the title band is unavailable.");
    }

    void Click(Point point, IntPtr target)
    {
        void CheckTarget()
        {
            VerifyFrame();
            if (!display.Contains(point) || GetAncestor(WindowFromPoint(point), RootWindow) != target)
                throw new InvalidOperationException($"The expected ArcForge surface was not at {point}.");
        }
        CheckTarget();
        if (!SetCursorPos(point.X, point.Y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        Thread.Sleep(60);
        VerifyPointer(point);
        CheckTarget();
        Button(LeftDown);
        try { Thread.Sleep(32); }
        finally { Button(LeftUp); }
    }

    void ClickToolbarMenu(string title, string capture = null)
    {
        Click(ViewHeading(), window);
        GetWindowThreadProcessId(window, out uint pid);
        var deadline = Stopwatch.StartNew();
        while (deadline.ElapsedMilliseconds < 3800)
        {
            VerifyFrame();
            IntPtr popup = IntPtr.Zero;
            EnumWindows((candidate, unused) => {
                if (IsWindowVisible(candidate) && GetWindowThreadProcessId(candidate, out uint owner) != 0 && owner == pid)
                {
                    var name = new StringBuilder(32);
                    if (GetClassName(candidate, name, name.Capacity) > 0 && name.ToString() == "#32768")
                    {
                        popup = candidate;
                        return false;
                    }
                }
                return true;
            }, IntPtr.Zero);
            if (popup != IntPtr.Zero)
            {
                var matching = new AndCondition(
                    new PropertyCondition(AutomationElement.NameProperty, title),
                    new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.MenuItem));
                var item = AutomationElement.FromHandle(popup).FindFirst(TreeScope.Descendants, matching);
                if (item != null && item.Current.ProcessId == pid && item.Current.IsEnabled && !item.Current.IsOffscreen)
                {
                    var bounds = item.Current.BoundingRectangle;
                    if (!bounds.IsEmpty)
                    {
                        if (capture != null) Capture(capture, popup: popup);
                        Click(Center(bounds), popup);
                        return;
                    }
                }
            }
            Thread.Sleep(80);
        }
        throw new TimeoutException($"The owned Windows View popup did not offer {title}.");
    }

    StartupStep[] VerifyStartupPane()
    {
        using (var strip = new Bitmap(frame.Width, MotionSampleHeight, PixelFormat.Format24bppRgb))
        using (var graphics = Graphics.FromImage(strip))
        {
            var steps = new List<StartupStep>();
            void Expect(string action, bool shown)
            {
                var deadline = Stopwatch.StartNew();
                int stable = 0;
                while (deadline.ElapsedMilliseconds < 4500)
                {
                    var root = AutomationElement.FromHandle(window);
                    bool Visible(string name, ControlType controlType)
                    {
                        Condition filter = new PropertyCondition(AutomationElement.NameProperty, name);
                        if (controlType != null) filter = new AndCondition(filter,
                            new PropertyCondition(AutomationElement.ControlTypeProperty, controlType));
                        foreach (AutomationElement element in root.FindAll(TreeScope.Descendants, filter))
                        {
                            var info = element.Current;
                            if (!info.IsOffscreen && !info.BoundingRectangle.IsEmpty) return true;
                        }
                        return false;
                    }
                    if (Visible("Files", ControlType.CheckBox) == shown &&
                        Visible("Inspector", ControlType.CheckBox) == shown &&
                        Visible("Drop an archive here to open", null))
                    {
                        if (++stable >= 3)
                        {
                            steps.Add(new StartupStep { Action = action, PaneWidths = PaneWidths(strip, graphics) });
                            return;
                        }
                    }
                    else stable = 0;
                    Thread.Sleep(70);
                }
                throw new TimeoutException($"Empty startup did not reach '{action}'.");
            }

            Expect("initial", true);
            Capture("01-visible-at-startup");
            ClickToolbarMenu("Hide toolbar", "02-hide-toolbar-menu");
            Expect("view-hide", false);
            Capture("03-hidden-at-startup");
            ClickToolbarMenu("Show toolbar", "04-show-toolbar-menu");
            Expect("view-show", true);
            Capture("05-restored-at-startup");
            return steps.ToArray();
        }
    }

    public static Report Run(Process app, string title, string output, bool startup)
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
                        if (startup)
                        {
                            stage = "checking the Files pane on a fresh startup";
                            return new Report { Width = frame.Width, Height = frame.Height, Dpi = (int)GetDpiForWindow(window),
                                Startup = scene.VerifyStartupPane() };
                        }
                        stage = "reading the initial Outline through Windows UI Automation";
                        var initial = scene.WaitFor(s => s.First == 0 && s.Rows.Count >= 12 && s.Selected == 0,
                            "the unselected Outline to finish loading");
                        int visible = initial.Rows.Count;
                        stage = "dragging down and releasing below the native window";
                        var below = scene.Drag(initial, visible, true);
                        stage = "dragging up and releasing above the native window";
                        var above = scene.Drag(scene.Read(), visible, false);
                        var report = new Report {
                            Width = frame.Width, Height = frame.Height, Dpi = (int)GetDpiForWindow(window),
                            VisibleRows = visible, Below = below, Above = above
                        };
                        try { report.Motion = scene.VerifyPaneMotion(); }
                        catch (Exception error) { report.MotionError = $"{error.GetType().FullName} ({error.HResult:X8}) {error.Message}"; }
                        return report;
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
if (-not $Startup) { $Start.ArgumentList.Add($Fixture) }
$App = [Diagnostics.Process]::Start($Start)
try {
    $Title = if ($Startup) { 'ArcForge' } else { 'marquee-demo.zip - ArcForge' }
    $Report = [ArcForgeMarquee]::Run($App, $Title, $Output, $Startup.IsPresent)
    if ((Get-FileHash -LiteralPath $Fixture -Algorithm SHA256).Hash.ToLowerInvariant() -ne $FixtureHash) {
        throw 'The selection gesture changed the original fixture.'
    }
    [ordered]@{
        status = $Report.Status
        reason = $Report.Reason
        source_commit = $env:PRODUCT_SHA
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
        pane_motion = $Report.Motion
        pane_motion_error = $Report.MotionError
        startup_pane = $Report.Startup
        observations = @('in_list', 'outside', 'after_release')
    } | ConvertTo-Json -Depth 7 | Set-Content -LiteralPath (Join-Path $Output 'marquee.json') -Encoding utf8
    if ($Report.Status -eq 'blocked') { Write-Warning $Report.Reason }
} catch {
    [ordered]@{
        status = 'failed'
        reason = $_.Exception.Message
        exception = $_.Exception.GetBaseException().GetType().FullName
        source_commit = $env:PRODUCT_SHA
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
if ($Report.MotionError) {
    throw "Windows pane motion check failed: $($Report.MotionError)"
}
