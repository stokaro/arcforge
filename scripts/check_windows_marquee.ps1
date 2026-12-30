# Verify selection, pane motion, and native dialogs on a Windows CI desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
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
    public const int FixtureRows = 320;
    const uint LeftDown = 0x0002, LeftUp = 0x0004;
    const uint ExtendedFrameBounds = 9;
    const uint RootWindow = 2;
    const uint GetClientAreaAnimation = 0x1042, SetClientAreaAnimation = 0x1043;
    const uint SendSettingChange = 0x0002;
    const int MotionSampleHeight = 24;

    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    struct MouseInput { public int X, Y; public uint Data, Flags, Time; public UIntPtr ExtraInfo; }
    [StructLayout(LayoutKind.Sequential)]
    struct Input { public uint Type; public MouseInput Mouse; }
    [StructLayout(LayoutKind.Sequential)]
    struct KeyData { public ushort VirtualKey, Scan; public uint Flags, Time; public UIntPtr ExtraInfo; }
    [StructLayout(LayoutKind.Explicit)]
    struct InputData
    {
        [FieldOffset(0)] public MouseInput Mouse;
        [FieldOffset(0)] public KeyData Key;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct KeyInput { public uint Type; public InputData Data; }
    [StructLayout(LayoutKind.Sequential)]
    struct GuiThreadInfo
    {
        public int Size;
        public uint Flags;
        public IntPtr Active, Focus, Capture, MenuOwner, MoveSize, Caret;
        public NativeRect CaretBounds;
    }

    delegate bool EnumWindowProc(IntPtr window, IntPtr parameter);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumWindowProc callback, IntPtr parameter);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern int GetClassNameW(IntPtr window, StringBuilder name, int capacity);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")] static extern bool ShowWindowAsync(IntPtr window, int command);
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
    [DllImport("user32.dll", EntryPoint = "SendInput", SetLastError = true)]
    static extern uint SendKeys(uint count, KeyInput[] inputs, int size);
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint threadId, ref GuiThreadInfo info);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr window, uint command);
    [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr dialog, int id);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string name, string title);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr window, uint message, UIntPtr wparam, IntPtr lparam, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr window);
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
        public string MotionError, PathError;
        public PathEvidence PathPrompt;
        public FindCommandEvidence FindCommand;
        public string FindCommandError;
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
        // Changed readings skipped as a mix of the reads around them; see TrackMotion.
        public int TornReads;
        // Each pair contains elapsed milliseconds and the observed pane width.
        public List<int[]> Samples = new List<int[]>();
    }

    public sealed class PathEvidence
    {
        public int Width, Height, Dpi;
        public bool FocusedEdit, OwnerBlocked, CancelRestoredOwner, DraftRetained, ConfirmOpenedArchive;
    }

    public sealed class FindCommandEvidence
    {
        public int Width, Height, Dpi, Commands, Matches, SelectedByCommand;
        public bool SearchHadFocus, OwnerBlocked, EscapeClearedSearch, EscapeRestoredOwner, EnterRestoredOwner;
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
                // Autoscroll can replace the virtual rows between FindAll and
                // reading their properties. Wait for a readable Outline.
                if (state.Rows.Count > 0 && condition(state)) return state;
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

    bool Capture(string name, int openInspectorWidth = 0)
    {
        VerifyFrame();
        for (int x = frame.Left + 16; x < frame.Right; x += frame.Width / 3)
            for (int y = frame.Top + 16; y < frame.Bottom; y += frame.Height / 3)
                if (!Hit(new Point(x, y))) throw new InvalidOperationException("Another window covers ArcForge.");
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
        // Press at once, as UI automation tools do. The second drag starts with
        // the pointer outside the window, where the first one ended (#731).
        Move(start, true);
        if ((GetAsyncKeyState(1) & 0x8000) != 0 || !Hit(start))
            throw new InvalidOperationException("The mouse is already pressed or does not hit ArcForge.");

        Outline first, outsideState, beforeRelease;
        var ownerThread = GetWindowThreadProcessId(window, out _);
        if (ownerThread == 0) throw new InvalidOperationException("Could not resolve ArcForge's UI thread.");
        Button(LeftDown);
        try
        {
            // SendInput queues the press. Wait until winit has processed it at
            // the start position before queuing the first held movement.
            Until(() => ThreadInfo(ownerThread).Capture == window ? "captured" : null,
                "ArcForge to take mouse capture at the press point");
            VerifyPointer(start);
            Move(inside, true);
            first = WaitFor(s => s.Selected >= 3 && s.Selected < visible, "the first rows to be selected");
            Capture(name + "-01-in-list");
            Move(outside, false);
            // Leave room above the next anchor for two viewports of upward
            // selection and the time it takes to capture the held pointer.
            int minimum = (down ? 5 : 2) * visible;
            outsideState = WaitFor(s => s.Selected >= minimum && (down ? s.First > first.First : s.First >= 0 && s.First < first.First),
                "selection to grow beyond two viewports with the pressed pointer outside the window", 8000);
            VerifyPointer(outside);
            if ((GetAsyncKeyState(1) & 0x8000) == 0)
                throw new InvalidOperationException("The Windows mouse button was released during the test.");
            Capture(name + "-02-outside-window");
            beforeRelease = WaitFor(s => s.Selected >= outsideState.Selected,
                "the selected rows to be readable before mouse-up", 1500);
            VerifyScrollRoom(beforeRelease, down);
        }
        finally { Button(LeftUp); }

        var stopped = WaitFor(s => s.Selected >= outsideState.Selected, "selection to remain after mouse-up");
        var stable = Stopwatch.StartNew();
        while (stable.ElapsedMilliseconds < 800)
        {
            Thread.Sleep(80);
            var latest = WaitFor(s => true, "the Outline after mouse-up", 800);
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
            throw new InvalidOperationException($"No scroll room when dragging {(down ? "down" : "up")}: {state}.");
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

    // Sample one list row's height below the inspector card. Only a divider has
    // its color in every pixel of a column: an icon, text or scroll bar ends.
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
        // Light workspace separator in configure_style, including moving panes.
        const int Divider = unchecked((int)0xffe0e2e7);
        int[] widths = new int[2];
        for (int x = 1; x < bitmap.Width - 1; x++)
        {
            int y = 0;
            while (y < MotionSampleHeight && bitmap.GetPixel(x, row + y).ToArgb() == Divider) y++;
            if (y < MotionSampleHeight) continue;
            if (x < bitmap.Width / 3) widths[0] = x;
            if (x > bitmap.Width / 2 && widths[1] == 0) widths[1] = bitmap.Width - x - 1;
        }
        return widths;
    }

    static byte[] StripPixels(Bitmap strip)
    {
        var data = strip.LockBits(new Rectangle(Point.Empty, strip.Size), ImageLockMode.ReadOnly, PixelFormat.Format24bppRgb);
        try
        {
            var pixels = new byte[data.Stride * strip.Height];
            Marshal.Copy(data.Scan0, pixels, 0, pixels.Length);
            return pixels;
        }
        finally
        {
            strip.UnlockBits(data);
        }
    }

    void SaveStrip(byte[] pixels, string name)
    {
        using (var bitmap = new Bitmap(frame.Width, MotionSampleHeight, PixelFormat.Format24bppRgb))
        {
            var data = bitmap.LockBits(new Rectangle(Point.Empty, bitmap.Size), ImageLockMode.WriteOnly, PixelFormat.Format24bppRgb);
            try
            {
                Marshal.Copy(pixels, 0, data.Scan0, Math.Min(pixels.Length, data.Stride * bitmap.Height));
            }
            finally
            {
                bitmap.UnlockBits(data);
            }
            bitmap.Save(Path.Combine(output, name + ".png"), ImageFormat.Png);
        }
    }

    // True when each row of the read is the row at the same height of one of
    // the two other reads, and the read is neither of them.
    bool MixesReads(byte[] read, byte[] before, byte[] after)
    {
        int stride = read.Length / MotionSampleHeight, length = frame.Width * 3;
        bool allBefore = true, allAfter = true;
        for (int row = 0; row < MotionSampleHeight; row++)
        {
            bool inBefore = SameRow(read, before, row * stride, length);
            bool inAfter = SameRow(read, after, row * stride, length);
            if (!inBefore && !inAfter)
                return false;
            allBefore &= inBefore;
            allAfter &= inAfter;
        }
        return !allBefore && !allAfter;
    }

    static bool SameRow(byte[] a, byte[] b, int offset, int length)
    {
        for (int i = offset; i < offset + length; i++)
            if (a[i] != b[i]) return false;
        return true;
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
        bool needsIntermediateFrame = enabled && closing && pane == 1;
        System.Threading.Tasks.Task<bool> picture = null;
        // The strip still holds the initial read.
        byte[] last = StripPixels(strip);
        while (clock.ElapsedMilliseconds < 550)
        {
            var widths = PaneWidths(strip, graphics);
            var pixels = StripPixels(strip);
            int now = (int)clock.ElapsedMilliseconds;
            // Only a gap before the endpoint can hide a step of the animation;
            // a slow read after it cannot.
            if (endpoint < 0)
                maxGap = Math.Max(maxGap, now - previousTime);
            previousTime = now;
            if (widths[pane] != previous || widths[1 - pane] != other)
            {
                // A read can land while a software-rendered frame is still
                // being copied to the screen. It then holds rows of two
                // frames, no column of the strip is all divider, and the pane
                // reads as closed: ARM64 once read 19 px, then 0, while opening.
                // Read again at once. While the panes move, the second read
                // often shows the next frame already, so a reading it does not
                // repeat is skipped only when each of its rows is the row at
                // the same height of the read before it or of the second read.
                // A frame the window shows for a moment has rows of its own
                // and is checked as any other reading.
                var again = PaneWidths(strip, graphics);
                var againPixels = StripPixels(strip);
                bool repeated = again[0] == widths[0] && again[1] == widths[1];
                bool torn = !repeated && MixesReads(pixels, last, againPixels);
                last = againPixels;
                if (torn)
                {
                    if (transition.TornReads++ == 0)
                        SaveStrip(pixels, label + "-torn-read");
                    continue;
                }
            }
            else
                last = pixels;
            if (widths[1 - pane] != other)
                throw new InvalidOperationException($"The other pane moved during {label}: {string.Join(", ", widths)}.");
            int width = widths[pane];
            if (width != previous)
            {
                if (closing ? width < end || width > previous : width > end || width < previous)
                {
                    SaveStrip(pixels, label + "-reversal");
                    SaveStrip(last, label + "-immediate-repeat");
                    Capture(label + "-unexpected");
                    throw new InvalidOperationException($"The divider reversed or passed its endpoint during {label}: {previous} to {width} at {now} ms, target {end}. Samples: {string.Join("; ", transition.Samples.ConvertAll(s => $"{s[0]} ms = {s[1]} px"))}.");
                }
                transition.Samples.Add(new[] { now, width });
                previous = width;
                if (width == end && endpoint < 0)
                {
                    endpoint = now;
                    if (needsIntermediateFrame)
                        SaveStrip(pixels, label + "-endpoint");
                }
                else if (width != start && width != end)
                {
                    intermediate++;
                    // On software-rendered desktops the second observed width
                    // may already be the last one before the pane disappears.
                    // Start on the first change. Keep measuring the strip while
                    // the separate full-frame bitmap is copied and encoded.
                    if (needsIntermediateFrame && (picture == null ||
                        (picture.IsCompleted && !picture.GetAwaiter().GetResult())))
                        picture = System.Threading.Tasks.Task.Run(() => Capture(label + "-intermediate", open));
                }
            }
            Thread.Sleep(4);
        }
        transition.EndpointMilliseconds = endpoint;
        transition.LargestSampleGapMilliseconds = maxGap;
        // The disabled transition still waits for input processing and the next
        // composition. The first changed width has to be the endpoint, and no
        // gap between samples may hide a step of the 250 ms animation. The time
        // until then is the delay of one software-rendered frame: 48 to 158 ms
        // on hosted runners, and 206 ms once on ARM64 (#779).
        if (previous != end || (enabled ? intermediate < 2 : intermediate != 0 || endpoint > 400 || maxGap > 125))
        {
            Capture(label + "-unexpected");
            throw new InvalidOperationException($"Unexpected motion for {label}. Click at ({toggle.X - frame.X}, {toggle.Y - frame.Y}) in the composed frame. End {previous}/{end} at {endpoint} ms, intermediate widths {intermediate}, largest sample gap {maxGap} ms, torn reads {transition.TornReads}. Samples: {string.Join("; ", transition.Samples.ConvertAll(s => $"{s[0]} ms = {s[1]} px"))}.");
        }
        if (needsIntermediateFrame && (picture == null || !picture.GetAwaiter().GetResult()))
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

    static KeyInput Key(ushort key, uint flags = 0, ushort scan = 0) => new KeyInput
    {
        Type = 1,
        Data = new InputData { Key = new KeyData { VirtualKey = key, Scan = scan, Flags = flags } }
    };

    static void Send(params KeyInput[] inputs)
    {
        if (SendKeys((uint)inputs.Length, inputs, Marshal.SizeOf<KeyInput>()) != inputs.Length)
            throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not deliver the keys.");
    }

    static void Press(ushort key) => Send(Key(key), Key(key, 2));

    static void TypeText(string text)
    {
        var keys = new List<KeyInput>();
        foreach (char unit in text)
        {
            keys.Add(Key(0, 4, unit));
            keys.Add(Key(0, 6, unit));
        }
        Send(keys.ToArray());
    }

    static T Until<T>(Func<T> probe, string description) where T : class
    {
        var clock = Stopwatch.StartNew();
        while (clock.ElapsedMilliseconds < 7000)
        {
            var answer = probe();
            if (answer != null) return answer;
            Thread.Sleep(40);
        }
        throw new TimeoutException("Timed out waiting for " + description + ".");
    }

    static string Title(IntPtr hwnd)
    {
        var text = new StringBuilder(160);
        GetWindowText(hwnd, text, text.Capacity);
        return text.ToString();
    }

    static GuiThreadInfo ThreadInfo(uint thread)
    {
        var info = new GuiThreadInfo { Size = Marshal.SizeOf<GuiThreadInfo>() };
        if (!GetGUIThreadInfo(thread, ref info)) return default;
        return info;
    }

    static string EditValue(IntPtr edit)
    {
        var element = AutomationElement.FromHandle(edit);
        var pattern = (ValuePattern)element.GetCurrentPattern(ValuePattern.Pattern);
        return pattern.Current.Value;
    }

    static bool IsNativePopup(IntPtr candidate, uint ownerThread)
    {
        if (!IsWindowVisible(candidate) || GetWindowThreadProcessId(candidate, out _) != ownerThread)
            return false;
        var name = new StringBuilder(32);
        return GetClassNameW(candidate, name, name.Capacity) != 0 && name.ToString() == "#32768";
    }

    Tuple<IntPtr, AutomationRect> FindNativeMenuItem(uint ownerThread, string title)
    {
        var menus = new List<IntPtr>();
        EnumWindows((candidate, unused) =>
        {
            if (IsNativePopup(candidate, ownerThread)) menus.Add(candidate);
            return true;
        }, IntPtr.Zero);
        foreach (var menu in menus)
        {
            try
            {
                var root = AutomationElement.FromHandle(menu);
                var items = root.FindAll(TreeScope.Descendants,
                    new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.MenuItem));
                foreach (AutomationElement item in items)
                {
                    var info = item.Current;
                    if (info.Name?.TrimEnd('…', '.') == title && info.IsEnabled &&
                        !info.IsOffscreen && !info.BoundingRectangle.IsEmpty)
                        return Tuple.Create(menu, info.BoundingRectangle);
                }
            }
            catch (ElementNotAvailableException) { }
        }
        return null;
    }

    void ClickNativeMenuItem(uint ownerThread, string title)
    {
        var item = Until(() => FindNativeMenuItem(ownerThread, title), $"the native File menu item '{title}'");
        var bounds = item.Item2;
        var point = new Point((int)(bounds.Left + bounds.Width / 2), (int)(bounds.Top + bounds.Height / 2));
        if (!display.Contains(point) || GetAncestor(WindowFromPoint(point), RootWindow) != item.Item1)
            throw new InvalidOperationException($"Another window covers the native File menu item '{title}'.");
        if (!SetCursorPos(point.X, point.Y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        VerifyPointer(point);
        if (GetAncestor(WindowFromPoint(point), RootWindow) != item.Item1)
            throw new InvalidOperationException("The native menu moved before the click.");
        Button(LeftDown);
        Button(LeftUp);
    }

    // The workspace takes the answer of a dialog in its next frame.
    void WaitForWorkspace()
    {
        Until(() =>
        {
            var root = AutomationElement.FromHandle(window);
            var openButton = root.FindFirst(TreeScope.Descendants, new AndCondition(
                new PropertyCondition(AutomationElement.NameProperty, "Open"),
                new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.Button)));
            return openButton != null && openButton.Current.IsEnabled ? new object() : null;
        }, "the workspace to reenable Open");
    }

    PathEvidence VerifyPathPrompt(string target)
    {
        const ushort Alt = 0x12, Enter = 0x0d, Escape = 0x1b;
        var ownerThread = GetWindowThreadProcessId(window, out uint pid);
        var originalTitle = Title(window);
        var proof = new PathEvidence();
        Func<Tuple<IntPtr, IntPtr>> open = () =>
        {
            VerifyFrame();
            Send(Key(Alt), Key((ushort)'F'), Key((ushort)'F', 2), Key(Alt, 2));
            ClickNativeMenuItem(ownerThread, "Open by path");
            return Until(() =>
            {
                var foreground = GetForegroundWindow();
                if (foreground == IntPtr.Zero || Title(foreground) != "Open Archive by Path" ||
                    GetWindowThreadProcessId(foreground, out uint foundPid) == 0 || foundPid != pid ||
                    GetWindow(foreground, 4) != window)
                    return null;
                var edit = GetDlgItem(foreground, 100);
                return edit == IntPtr.Zero ? null : Tuple.Create(foreground, edit);
            }, "the owned system path dialog");
        };
        var first = open();
        var dialogThread = GetWindowThreadProcessId(first.Item1, out _);
        Until(() => ThreadInfo(dialogThread).Focus == first.Item2 ? new object() : null, "focus in the path field");
        proof.FocusedEdit = true;
        if (IsWindowEnabled(window))
            throw new InvalidOperationException("The path dialog left its owner enabled.");
        proof.OwnerBlocked = true;

        // The native dialog selects the existing draft when it gives the field focus.
        TypeText(target);
        string typed = null;
        try
        {
            Until(() => (typed = EditValue(first.Item2)) == target ? new object() : null,
                "the exact native Unicode field value");
        }
        catch (TimeoutException error)
        {
            // Say what the field held, and whether the dialog still had the keyboard.
            CaptureDialog(first.Item1, "open-by-path-wrong-value.png");
            throw new TimeoutException(error.Message + " The field held '" + typed + "' instead of '" + target +
                "'; focus in the field: " + (ThreadInfo(dialogThread).Focus == first.Item2) +
                ", dialog in front: " + (GetForegroundWindow() == first.Item1) + ".");
        }

        var dialogFrame = CaptureDialog(first.Item1, "open-by-path-windows.png");
        proof.Width = dialogFrame.Width;
        proof.Height = dialogFrame.Height;
        proof.Dpi = (int)GetDpiForWindow(first.Item1);

        Press(Escape);
        Until(() => GetForegroundWindow() == window && IsWindowEnabled(window) && Title(window) == originalTitle
            ? new object() : null, "Escape to restore the original archive window");
        proof.CancelRestoredOwner = true;
        // Wait for the workspace to consume the native reply before dispatching again.
        WaitForWorkspace();
        var second = open();
        var secondThread = GetWindowThreadProcessId(second.Item1, out _);
        Until(() => GetForegroundWindow() == second.Item1 &&
            ThreadInfo(secondThread).Focus == second.Item2 && EditValue(second.Item2) == target
            ? new object() : null, "the focused edit with the retained native draft");
        proof.DraftRetained = true;
        var confirm = GetDlgItem(second.Item1, 1); // IDOK
        if (confirm == IntPtr.Zero || !IsWindowEnabled(confirm))
            throw new InvalidOperationException("The retained path left the dialog's Open button unavailable.");
        Press(Enter);
        Until(() => !IsWindowVisible(second.Item1) ? new object() : null, "Enter to dismiss the native path dialog");
        string expectedTitle = Path.GetFileName(target) + " - ArcForge";
        try
        {
            Until(() => Title(window) == expectedTitle ? new object() : null, "the archive title after Enter");
            Until(() => GetForegroundWindow() == window && IsWindowEnabled(window) ? new object() : null,
                "focus to return to the archive after Enter");
        }
        catch (TimeoutException error)
        {
            throw new InvalidOperationException(
                $"{error.Message} Owner title: '{Title(window)}', enabled: {IsWindowEnabled(window)}, " +
                $"foreground: {GetForegroundWindow() == window}.", error);
        }
        Capture("open-by-path-confirmed");
        proof.ConfirmOpenedArchive = true;
        return proof;
    }

    Rectangle CaptureDialog(IntPtr dialog, string filename)
    {
        var bounds = Frame(dialog);
        if (!display.Contains(bounds) || bounds.IsEmpty || DwmFlush() != 0 ||
            GetForegroundWindow() != dialog)
            throw new InvalidOperationException("The attached dialog is outside the capture area.");
        using (var bitmap = new Bitmap(bounds.Width, bounds.Height, PixelFormat.Format24bppRgb))
        using (var graphics = Graphics.FromImage(bitmap))
        {
            graphics.CopyFromScreen(bounds.Location, Point.Empty, bounds.Size, CopyPixelOperation.SourceCopy);
            if (GetForegroundWindow() != dialog)
                throw new InvalidOperationException("The attached dialog lost the foreground during capture.");
            bitmap.Save(Path.Combine(output, filename), ImageFormat.Png);
        }
        return bounds;
    }

    sealed class CommandDialog
    {
        public IntPtr Window, Search, Run, List;
        public uint Thread;

        public int Rows()
        {
            const uint GetItemCount = 0x1004;
            return SendMessageTimeout(List, GetItemCount, UIntPtr.Zero, IntPtr.Zero, 2, 1000, out IntPtr count) == IntPtr.Zero
                ? -1 : count.ToInt32();
        }
    }

    // The window is owned by the archive window, which waits for it, and its
    // search field has the focus.
    CommandDialog WaitForFindCommand()
    {
        GetWindowThreadProcessId(window, out uint pid);
        var dialog = Until(() =>
        {
            var foreground = GetForegroundWindow();
            if (foreground == IntPtr.Zero || Title(foreground) != "Find a Command" ||
                GetWindowThreadProcessId(foreground, out uint found) == 0 || found != pid ||
                GetWindow(foreground, 4) != window)
                return null;
            var pane = FindWindowExW(foreground, IntPtr.Zero, "#32770", null);
            var controls = new CommandDialog {
                Window = foreground, Search = GetDlgItem(foreground, 101), Run = GetDlgItem(foreground, 1),
                List = FindWindowExW(pane, IntPtr.Zero, "SysListView32", null),
                Thread = GetWindowThreadProcessId(foreground, out _)
            };
            return pane == IntPtr.Zero || controls.Search == IntPtr.Zero || controls.Run == IntPtr.Zero ||
                controls.List == IntPtr.Zero ? null : controls;
        }, "the owned Find a Command dialog");
        Until(() => ThreadInfo(dialog.Thread).Focus == dialog.Search ? new object() : null,
            "focus in the search field of Find a Command");
        if (IsWindowEnabled(window))
            throw new InvalidOperationException("Find a Command left its owner enabled.");
        return dialog;
    }

    FindCommandEvidence VerifyFindCommand()
    {
        const ushort Alt = 0x12, Control = 0x11, Shift = 0x10, Enter = 0x0d, Escape = 0x1b;
        VerifyFrame();
        WaitForWorkspace();
        var originalTitle = Title(window);
        var ownerThread = GetWindowThreadProcessId(window, out _);
        Action<string> restored = cause => Until(() =>
            GetForegroundWindow() == window && IsWindowEnabled(window) && Title(window) == originalTitle
                ? new object() : null, cause + " to restore the archive window");

        Send(Key(Alt), Key((ushort)'H'), Key((ushort)'H', 2), Key(Alt, 2));
        ClickNativeMenuItem(ownerThread, "Find a command");
        var dialog = WaitForFindCommand();
        var evidence = new FindCommandEvidence {
            SearchHadFocus = true, OwnerBlocked = true, Commands = dialog.Rows(), Dpi = (int)GetDpiForWindow(dialog.Window)
        };
        Rectangle bounds;
        TypeText("archive");
        try
        {
            evidence.Matches = Until(() =>
            {
                int rows = dialog.Rows();
                return rows > 0 && rows < evidence.Commands && IsWindowEnabled(dialog.Run) ? Tuple.Create(rows) : null;
            }, "typing to narrow the list of commands and enable Run").Item1;
        }
        finally { bounds = CaptureDialog(dialog.Window, "find-a-command-windows.png"); }
        evidence.Width = bounds.Width;
        evidence.Height = bounds.Height;
        Press(Escape);
        Until(() => EditValue(dialog.Search) == "" && dialog.Rows() == evidence.Commands ? new object() : null,
            "Escape to bring every command back");
        evidence.EscapeClearedSearch = true;
        Press(Escape);
        restored("Escape");
        evidence.EscapeRestoredOwner = true;

        // Select all changes nothing in the archive, and the status bar says
        // that it ran.
        WaitForWorkspace();
        Send(Key(Control), Key(Shift), Key((ushort)'P'), Key((ushort)'P', 2), Key(Shift, 2), Key(Control, 2));
        dialog = WaitForFindCommand();
        TypeText("select all");
        Until(() => dialog.Rows() == 1 && IsWindowEnabled(dialog.Run) ? new object() : null,
            "Select all as the only command");
        Press(Enter);
        restored("Enter");
        evidence.EnterRestoredOwner = true;
        evidence.SelectedByCommand = WaitFor(state => state.Selected == FixtureRows, "every entry to be selected").Selected;
        return evidence;
    }

    static bool ClickVisibleCaption(IntPtr window, Rectangle frame, Rectangle display)
    {
        int captionInset = (int)Math.Round(12 * GetDpiForWindow(window) / 96.0);
        var point = new Point(frame.Left + frame.Width / 2, frame.Top + captionInset);
        if (frame.IsEmpty || !display.Contains(point) || GetAncestor(WindowFromPoint(point), RootWindow) != window)
            return false;
        if (!SetCursorPos(point.X, point.Y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        VerifyPointer(point);
        if (GetAncestor(WindowFromPoint(point), RootWindow) != window) return false;
        Button(LeftDown);
        Button(LeftUp);
        return true;
    }

    public static Report Run(Process app, string title, string output, string secondArchive)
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
            bool activationRequested = false, activationClicked = false, centered = false;
            long activationTime = 0;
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
                        var report = new Report {
                            Width = frame.Width, Height = frame.Height, Dpi = (int)GetDpiForWindow(window),
                            VisibleRows = visible, Below = below, Above = above
                        };
                        try { report.Motion = scene.VerifyPaneMotion(); }
                        catch (Exception error) { report.MotionError = $"{error.GetType().FullName} ({error.HResult:X8}) {error.Message}"; }
                        try { report.PathPrompt = scene.VerifyPathPrompt(secondArchive); }
                        catch (Exception error) { report.PathError = $"{error.GetType().FullName} ({error.HResult:X8}) {error.Message}"; }
                        if (report.PathPrompt != null)
                        {
                            try { report.FindCommand = scene.VerifyFindCommand(); }
                            catch (Exception error) { report.FindCommandError = $"{error.GetType().FullName} ({error.HResult:X8}) {error.Message}"; }
                        }
                        return report;
                    }
                    if (!activationRequested)
                    {
                        if (IsIconic(window)) ShowWindowAsync(window, 9); // SW_RESTORE
                        SetForegroundWindow(window);
                        activationRequested = true;
                        activationTime = wait.ElapsedMilliseconds;
                    }
                    else if (!activationClicked && wait.ElapsedMilliseconds - activationTime >= 250)
                    {
                        // A CI runner can lack permission to call SetForegroundWindow.
                        // A click can activate a visible ArcForge window in the usual way.
                        activationClicked = ClickVisibleCaption(window, frame, display);
                    }
                }
                Thread.Sleep(100);
            }
            if (activationRequested && !app.HasExited)
                return new Report { Status = "blocked", Reason = "The named ArcForge window did not gain a usable foreground frame." };
            throw new InvalidOperationException(app.HasExited
                ? $"ArcForge exited with code {app.ExitCode} before opening the synthetic archive."
                : $"No ordinary ArcForge window for the synthetic archive after {wait.ElapsedMilliseconds} ms. Title: {app.MainWindowTitle}");
        }
        catch (Exception error)
        {
            throw new InvalidOperationException($"Failed while {stage}: {error.GetType().FullName} ({error.HResult:X8}) {error.Message}", error);
        }
        finally { SetThreadDpiAwarenessContext(previousDpi); }
    }
}
'@

$Fixture = Join-Path $Output 'marquee-demo.zip'
$FixtureRows = [ArcForgeMarquee]::FixtureRows
& python (Join-Path $PSScriptRoot 'generate_ui_fixture.py') $Fixture --long-outline $FixtureRows
if ($LASTEXITCODE -ne 0) { throw 'Could not generate the synthetic Outline archive.' }
$FixtureHash = (Get-FileHash -LiteralPath $Fixture -Algorithm SHA256).Hash.ToLowerInvariant()
$SecondArchive = Join-Path $Output 'Field Notes — Привет.zip'
Copy-Item -LiteralPath $Fixture -Destination $SecondArchive

# Earlier steps of the job run ArcForge's tests in the runner's own
# temporary folder. A session one of them leaves there makes ArcForge ask
# at startup whether to delete it, and that alert covers the window this
# check drives. Give this run a temporary folder of its own; the
# open-scroll check records what the shared folder held.
$PrivateTemp = Join-Path ([IO.Path]::GetTempPath()) "arcforge-marquee-$PID"
$null = New-Item -ItemType Directory -Force -Path $PrivateTemp
$Start = [Diagnostics.ProcessStartInfo]::new($Application)
$Start.UseShellExecute = $false
$Start.WorkingDirectory = $Output
$Start.Environment['ARCFORGE_PORTABLE_HOME'] = $PortableHome
$Start.Environment['TMP'] = $PrivateTemp
$Start.Environment['TEMP'] = $PrivateTemp
# Match the Field notes capture driver. The default Mesa JIT can emit an
# unsupported instruction before the emulated x64 window opens on ARM64.
if ($env:TARGET -eq 'x86_64-pc-windows-msvc' -and
    [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq [Runtime.InteropServices.Architecture]::Arm64) {
    $Start.Environment['GALLIUM_OVERRIDE_CPU_CAPS'] = 'sse2'
    $Start.Environment['LP_NATIVE_VECTOR_WIDTH'] = '128'
}
$Start.ArgumentList.Add($Fixture)
$App = [Diagnostics.Process]::Start($Start)
try {
    $Report = [ArcForgeMarquee]::Run($App, 'marquee-demo.zip - ArcForge', $Output, $SecondArchive)
    if ((Get-FileHash -LiteralPath $Fixture -Algorithm SHA256).Hash.ToLowerInvariant() -ne $FixtureHash -or
        (Get-FileHash -LiteralPath $SecondArchive -Algorithm SHA256).Hash.ToLowerInvariant() -ne $FixtureHash) {
        throw 'The native interaction changed a fixture.'
    }
    [ordered]@{
        status = $Report.Status
        reason = $Report.Reason
        source_commit = $env:GITHUB_SHA
        os_version = [Environment]::OSVersion.Version.ToString()
        fixture_sha256 = $FixtureHash
        fixture_rows = $FixtureRows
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
        open_by_path_status = if ($Report.PathError) { 'failed' }
            elseif ($Report.PathPrompt) { 'verified' }
            else { $Report.Status }
        open_by_path = $Report.PathPrompt
        open_by_path_error = $Report.PathError
        find_command = $Report.FindCommand
        find_command_error = $Report.FindCommandError
        observations = @('in_list', 'outside', 'after_release')
    } | ConvertTo-Json -Depth 7 | Set-Content -LiteralPath (Join-Path $Output 'marquee.json') -Encoding utf8
    if ($Report.Status -eq 'blocked') { Write-Warning $Report.Reason }
} catch {
    [ordered]@{
        status = 'failed'
        reason = $_.Exception.Message
        exception = $_.Exception.GetBaseException().GetType().FullName
        source_commit = $env:GITHUB_SHA
        fixture_sha256 = $FixtureHash
        fixture_rows = $FixtureRows
    } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Output 'marquee.json') -Encoding utf8
    throw
} finally {
    try {
        if (-not $App.HasExited -and (-not $App.CloseMainWindow() -or -not $App.WaitForExit(5000))) {
            $App.Kill()
            if (-not $App.WaitForExit(5000)) { throw 'The verification app did not exit.' }
        }
        $App.Dispose()
    } finally {
        Remove-Item -LiteralPath $PrivateTemp -Recurse -Force -ErrorAction SilentlyContinue
    }
}
if ($Report.MotionError) {
    throw "Windows pane motion check failed: $($Report.MotionError)"
}
if ($Report.PathError) {
    throw "Windows Open by Path check failed: $($Report.PathError)"
}

if ($Report.FindCommandError) {
    throw "Windows Find a Command check failed: $($Report.FindCommandError)"
}
