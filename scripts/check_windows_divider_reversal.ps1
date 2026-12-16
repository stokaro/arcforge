# Verify inward divider drag on an isolated Windows CI desktop.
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
$Appearance = $env:ARCFORGE_PROBE_APPEARANCE
if ($Appearance -notin @('light', 'dark')) { throw 'Set the capture appearance to light or dark.' }
@{
    appearance = $Appearance
    window = @{ width = 944; height = 590 }
    pane_sizes = @{ favorites = 220; inspector = 330 }
} | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $PortableHome 'settings.json') -Encoding utf8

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
using System.Threading;
using System.Windows.Automation;

public sealed class ArcForgeDividers
{
    const uint LeftDown = 0x0002, LeftUp = 0x0004;
    const uint ExtendedFrameBounds = 9;
    const uint RootWindow = 2;
    const int MotionSampleHeight = 24;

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
        public int Width, Height, Dpi;
        public DividerStep[] Dividers;
    }

    public sealed class DividerStep
    {
        public string Action;
        public int[] PaneWidths, Pointer;
    }

    readonly IntPtr window;
    readonly Rectangle frame, display;
    readonly string output;
    readonly int dpi, dividerColor;
    int Scale(int points) => (int)Math.Round(points * dpi / 96.0);

    static Rectangle Frame(IntPtr window)
    {
        if (DwmGetWindowAttribute(window, ExtendedFrameBounds, out NativeRect bounds, Marshal.SizeOf<NativeRect>()) != 0)
            return Rectangle.Empty;
        return Rectangle.FromLTRB(bounds.Left, bounds.Top, bounds.Right, bounds.Bottom);
    }

    ArcForgeDividers(IntPtr window, Rectangle frame, Rectangle display, string output, int dpi, bool dark)
    {
        this.window = window;
        this.frame = frame;
        this.display = display;
        this.output = output;
        this.dpi = dpi;
        dividerColor = dark ? unchecked((int)0xff3c3c3c) : unchecked((int)0xffbebebe);
    }

    void VerifyFrame()
    {
        if (GetForegroundWindow() != window || Frame(window) != frame)
            throw new InvalidOperationException("ArcForge lost the foreground or moved during the gesture.");
    }

    bool Hit(Point point) => GetAncestor(WindowFromPoint(point), RootWindow) == window;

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
            {
                IntPtr hit = GetAncestor(WindowFromPoint(new Point(x, y)), RootWindow);
                if (hit != window)
                    throw new InvalidOperationException("Another window covers ArcForge.");
            }
        if (DwmFlush() != 0)
            throw new InvalidOperationException("Could not flush the Windows desktop compositor.");
        using (var bitmap = new Bitmap(frame.Width, frame.Height, PixelFormat.Format24bppRgb))
        using (var graphics = Graphics.FromImage(bitmap))
        {
            graphics.CopyFromScreen(frame.Location, Point.Empty, frame.Size, CopyPixelOperation.SourceCopy);
            VerifyFrame();
            bitmap.Save(Path.Combine(output, name + ".png"), ImageFormat.Png);
        }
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

    int[] ReadPaneWidths(Bitmap bitmap, int row)
    {
        int[] widths = new int[2];
        for (int x = 1; x < bitmap.Width - 1; x++)
        {
            int y = 0;
            while (y < MotionSampleHeight && bitmap.GetPixel(x, row + y).ToArgb() == dividerColor) y++;
            if (y < MotionSampleHeight) continue;
            if (x <= bitmap.Width / 2) widths[0] = x;
            if (x > bitmap.Width / 2 && widths[1] == 0) widths[1] = bitmap.Width - x - 1;
        }
        return widths;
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

    DividerStep[] VerifyDividers()
    {
        using (var strip = new Bitmap(frame.Width, MotionSampleHeight, PixelFormat.Format24bppRgb))
        using (var graphics = Graphics.FromImage(strip))
        {
            var steps = new List<DividerStep>();
            var y = frame.Top + frame.Height * 3 / 5;
            int[] ReadWidths() => PaneWidths(strip, graphics);
            int[] Check(string action, Func<int[], bool> condition, Point? held = null)
            {
                var deadline = Stopwatch.StartNew();
                int[] widths = new int[2];
                int stable = 0;
                while (deadline.ElapsedMilliseconds < 3500)
                {
                    widths = ReadWidths();
                    if (condition(widths))
                    {
                        if (++stable >= 4)
                        {
                            if (held.HasValue)
                            {
                                VerifyPointer(held.Value);
                                if (GetAsyncKeyState(1) >= 0) throw new InvalidOperationException("The mouse button is not held.");
                            }
                            else if (GetAsyncKeyState(1) < 0)
                                throw new InvalidOperationException("The mouse button is still held.");
                            steps.Add(new DividerStep {
                                Action = action, PaneWidths = widths, Pointer = held.HasValue
                                    ? new [] { held.Value.X - frame.Left, held.Value.Y - frame.Top } : null
                            });
                            return widths;
                        }
                    }
                    else stable = 0;
                    Thread.Sleep(45);
                }
                Capture(action + "-unexpected");
                throw new TimeoutException($"'{action}' did not settle. Last divider widths: {string.Join(", ", widths)}.");
            }
            Check("initial", w => w[0] > Scale(200) && w[0] < Scale(235) && w[1] > Scale(315) && w[1] < Scale(345));
            Capture("01-open");
            for (int pane = 0; pane < 2; pane++)
            {
                string name = pane == 0 ? "files" : "inspector";
                int other = ReadWidths()[1 - pane], open = ReadWidths()[pane];
                var start = new Point(pane == 0 ? frame.Left + open : frame.Right - open - 1, y);
                int expectedUsable = Scale(pane == 0 ? 190 : 305);
                int collapse = Scale(pane == 0 ? 120 : 225);
                var usable = new Point(pane == 0 ? frame.Left + expectedUsable : frame.Right - expectedUsable, y);
                var past = new Point(pane == 0 ? frame.Left + collapse : frame.Right - collapse, y);
                int restored = open;
                Move(start, true);
                Thread.Sleep(90);
                VerifyPointer(start);
                Button(LeftDown);
                try
                {
                    Thread.Sleep(55);
                    Move(usable, true);
                    Check(name + "-narrow-while-held", w => w[1 - pane] == other && Math.Abs(w[pane] - expectedUsable) <= 3, usable);
                    Move(past, true);
                    Check(name + "-closed-while-held", w => w[1 - pane] == other && w[pane] == 0, past);
                    Capture(pane == 0 ? "02-files-closed-while-held" : "03-inspector-closed-while-held");
                    int expectedReversed = Scale(pane == 0 ? 320 : 319);
                    var reversed = new Point(pane == 0 ? frame.Left + expectedReversed : frame.Right - expectedReversed, y);
                    Move(reversed, true);
                    Check(name + "-reversed-while-held", w => w[1 - pane] == other && Math.Abs(w[pane] - expectedReversed) <= 3, reversed);
                    Capture(pane == 0 ? "04-files-reversed-while-held" : "05-inspector-reversed-while-held");
                    Move(past, true);
                    Check(name + "-closed-again-while-held", w => w[1 - pane] == other && w[pane] == 0, past);
                }
                finally { Button(LeftUp); }
                Check(name + "-released", w => w[1 - pane] == other && w[pane] == 0);
                Click(PaneToggle(pane == 0 ? "Files" : "Inspector"), window);
                Check(name + "-restored", w => w[1 - pane] == other && Math.Abs(w[pane] - restored) <= 3);
            }
            Capture("06-restored");
            return steps.ToArray();
        }
    }

    public static Report Run(Process app, string output, bool dark)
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
                    owner == app.Id && GetWindowText(window, text, text.Capacity) > 0 && text.ToString() == "ArcForge")
                {
                    var frame = Frame(window);
                    if (!frame.IsEmpty && GetForegroundWindow() == window)
                    {
                        int dpi = (int)GetDpiForWindow(window);
                        int expectedDpi = int.TryParse(Environment.GetEnvironmentVariable("ARCFORGE_PROBE_DPI"), out int requested) ? requested : 120;
                        if (dpi != expectedDpi)
                            return new Report { Status = "blocked", Reason = $"Expected {expectedDpi} DPI, observed {dpi}." };
                        if (frame.Height > display.Height || frame.Width > display.Width)
                            return new Report { Status = "blocked", Reason = "The desktop is too small for the test window." };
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
                        if (!display.Contains(frame)) throw new InvalidOperationException("The test window is partly offscreen.");
                        var scene = new ArcForgeDividers(window, frame, display, output, dpi, dark);
                        stage = "dragging the two dividers in the empty workspace";
                        return new Report { Width = frame.Width, Height = frame.Height, Dpi = (int)GetDpiForWindow(window),
                            Dividers = scene.VerifyDividers() };
                    }
                    if (!activationRequested) { SetForegroundWindow(window); activationRequested = true; }
                }
                Thread.Sleep(100);
            }
            if (activationRequested && !app.HasExited)
                return new Report { Status = "blocked", Reason = "The named ArcForge window did not gain a usable foreground frame." };
            throw new InvalidOperationException("The app did not open its ordinary empty workspace.");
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
$App = [Diagnostics.Process]::Start($Start)
try {
    $Report = [ArcForgeDividers]::Run($App, $Output, ($Appearance -eq 'dark'))
    [ordered]@{
        status = $Report.Status
        reason = $Report.Reason
        source_commit = $env:SOURCE
        harness_commit = $env:GITHUB_SHA
        appearance = $Appearance
        os_version = [Environment]::OSVersion.Version.ToString()
        input = 'SetCursorPos and SendInput on the interactive Windows desktop'
        observation = 'composed divider pixels, verified pointer coordinate, and toolbar checkbox bounds'
        capture = 'Composed ArcForge window using Desktop CopyFromScreen'
        pixel_dimensions = @($Report.Width, $Report.Height)
        dpi = $Report.Dpi
        divider_resize = $Report.Dividers
    } | ConvertTo-Json -Depth 7 | Set-Content -LiteralPath (Join-Path $Output 'divider.json') -Encoding utf8
    if ($Report.Status -eq 'blocked') { Write-Warning $Report.Reason }
} catch {
    [ordered]@{
        status = 'failed'
        reason = $_.Exception.Message
        exception = $_.Exception.GetBaseException().GetType().FullName
        source_commit = $env:SOURCE
        harness_commit = $env:GITHUB_SHA
        appearance = $Appearance
    } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Output 'divider.json') -Encoding utf8
    throw
} finally {
    if (-not $App.HasExited -and (-not $App.CloseMainWindow() -or -not $App.WaitForExit(5000))) {
        $App.Kill()
        if (-not $App.WaitForExit(5000)) { throw 'The verification app did not exit.' }
    }
    $App.Dispose()
}
if ($Report.Status -ne 'captured') {
    throw "Windows divider scene did not run: $($Report.Reason)"
}
