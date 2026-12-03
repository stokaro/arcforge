# Observe the launched ArcForge window and its native caption controls.
param(
    [Parameter(Mandatory)][uint32]$AppProcessId,
    [Parameter(Mandatory)][string]$Title,
    [Parameter(Mandatory)][string]$Output,
    [switch]$IntegratedTitleBar,
    [switch]$ActivateOwnedCaption
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true') {
    throw 'Windows workspace capture requires the interactive Windows CI desktop.'
}
if ($Title.Length -gt 1024 -or $Title.Contains([char]0) -or
    -not [IO.Path]::IsPathFullyQualified($Output) -or
    [IO.Path]::GetExtension($Output) -ine '.png' -or [IO.File]::Exists($Output)) {
    throw 'An exact title and a new absolute PNG output are required.'
}
Add-Type -AssemblyName System.Drawing.Common
$DrawingReferences = @([Drawing.Bitmap].Assembly.Location) + @(
    Get-ChildItem -LiteralPath ([IO.Path]::GetDirectoryName([Drawing.Bitmap].Assembly.Location)) `
        -Filter 'System.Private.Windows.*.dll' | ForEach-Object { $_.FullName }
)
$DrawingNames = @($DrawingReferences | ForEach-Object { [IO.Path]::GetFileName($_) })
$References = @(
    Get-ChildItem -LiteralPath (Join-Path $PSHOME 'ref') -Filter '*.dll' |
        Where-Object { $DrawingNames -notcontains $_.Name } | ForEach-Object { $_.FullName }
) + $DrawingReferences
Add-Type -ReferencedAssemblies $References -TypeDefinition @'
using System;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class ArcForgeWorkspaceCapture
{
    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }

    [StructLayout(LayoutKind.Sequential)]
    struct NativePoint { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)]
    struct MouseInput { public int X, Y; public uint Data, Flags, Time; public UIntPtr ExtraInfo; }
    [StructLayout(LayoutKind.Sequential)]
    struct Input { public uint Type; public MouseInput Mouse; }

    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(NativePoint point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr window, uint flags);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern bool GetCursorPos(out NativePoint point);
    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint count, Input[] events, int size);

    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll", SetLastError = true)]
    static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")]
    static extern IntPtr GetWindowLongPtr(IntPtr window, int index);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int length);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder text, int length);
    [DllImport("user32.dll")] static extern IntPtr GetMenu(IntPtr window);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out NativeRect bounds);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr window, uint message, UIntPtr wparam, IntPtr lparam, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, uint attribute, out NativeRect bounds, int size);
    [DllImport("dwmapi.dll")] static extern int DwmFlush();

    static Rectangle Observe(IntPtr window, uint process, string title, bool integrated, out string reason)
    {
        var name = new StringBuilder(1025);
        var className = new StringBuilder(128);
        uint owner;
        reason = "foreground window does not belong to ArcForge";
        if (window == IntPtr.Zero || window != GetForegroundWindow() ||
            GetWindowThreadProcessId(window, out owner) == 0 || owner != process)
            return Rectangle.Empty;
        reason = "foreground ArcForge window did not match the scene title and menu mode";
        if (GetWindowText(window, name, name.Capacity) == 0 || name.ToString() != title ||
            GetClassName(window, className, className.Capacity) == 0 ||
            className.ToString() == "#32770" || (GetMenu(window) != IntPtr.Zero) == integrated)
            return Rectangle.Empty;
        reason = "DWM did not report caption button bounds";
        NativeRect buttons;
        if (DwmGetWindowAttribute(window, 5, out buttons, Marshal.SizeOf<NativeRect>()) != 0 ||
            buttons.Right <= buttons.Left || buttons.Bottom <= buttons.Top)
            return Rectangle.Empty;
        reason = "DWM did not report visible frame bounds";
        NativeRect rect;
        if (DwmGetWindowAttribute(window, 9, out rect, Marshal.SizeOf<NativeRect>()) != 0)
            return Rectangle.Empty;
        var bounds = Rectangle.FromLTRB(rect.Left, rect.Top, rect.Right, rect.Bottom);
        var virtualScreen = new Rectangle(GetSystemMetrics(76), GetSystemMetrics(77), GetSystemMetrics(78), GetSystemMetrics(79));
        if (bounds.Width < 320 || bounds.Height < 240 || bounds.Width > 4096 || bounds.Height > 4096 ||
            !virtualScreen.Contains(bounds))
        {
            reason = "window frame " + bounds + " does not fit the screen " + virtualScreen;
            return Rectangle.Empty;
        }
        reason = "frame geometry or activation is changing";
        return bounds;
    }

    static int CaptionHit(IntPtr window, int x, int y)
    {
        var location = new IntPtr((y << 16) | (x & 0xFFFF));
        IntPtr hit;
        return SendMessageTimeout(window, 0x0084, UIntPtr.Zero, location, 2, 1000, out hit) == IntPtr.Zero
            ? 0 : hit.ToInt32();
    }

    static bool IsOwnedCaption(IntPtr window, uint process, NativePoint point)
    {
        return GetAncestor(WindowFromPoint(point), 2) == window &&
            GetWindowThreadProcessId(window, out uint owner) != 0 && owner == process &&
            CaptionHit(window, point.X, point.Y) == 2;
    }

    static bool IsTopmost(IntPtr window)
    {
        const int ExtendedStyle = -20;
        const long Topmost = 0x00000008;
        return (GetWindowLongPtr(window, ExtendedStyle).ToInt64() & Topmost) != 0;
    }

    static void SetTopmost(IntPtr window, bool topmost)
    {
        const uint PreserveGeometryAndActivation = 0x0001 | 0x0002 | 0x0010;
        if (!SetWindowPos(window, new IntPtr(topmost ? -1 : -2), 0, 0, 0, 0, PreserveGeometryAndActivation))
            throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
    }

    static bool ActivateOwnedCaption(IntPtr window, uint process)
    {
        if (ClickOwnedCaption(window, process))
            return true;
        if (GetForegroundWindow() == window || IsTopmost(window))
            return false;

        // A hosted shell window can cover the fixture. Raise only the fixture,
        // click its verified caption, then restore its original z-order band.
        SetTopmost(window, true);
        try
        {
            DwmFlush();
            bool clicked = ClickOwnedCaption(window, process);
            var deadline = Stopwatch.StartNew();
            while (clicked && GetForegroundWindow() != window && deadline.ElapsedMilliseconds < 500)
                Thread.Sleep(20);
            return clicked;
        }
        finally
        {
            SetTopmost(window, false);
        }
    }

    static string DescribeWindow(IntPtr window)
    {
        if (window == IntPtr.Zero)
            return "no foreground window";
        var className = new StringBuilder(128);
        GetClassName(window, className, className.Capacity);
        GetWindowThreadProcessId(window, out uint pid);
        string image = "unknown";
        try
        {
            using (var owner = Process.GetProcessById((int)pid))
                image = owner.ProcessName;
        }
        catch (ArgumentException) { }
        GetWindowRect(window, out NativeRect bounds);
        return $"{className} ({image}, topmost={IsTopmost(window)}, " +
            $"bounds={bounds.Left},{bounds.Top},{bounds.Right},{bounds.Bottom})";
    }

    static bool ClickOwnedCaption(IntPtr window, uint process)
    {
        if (GetForegroundWindow() == window || !GetWindowRect(window, out NativeRect frame) ||
            DwmGetWindowAttribute(window, 5, out NativeRect buttons, Marshal.SizeOf<NativeRect>()) != 0)
            return false;
        int y = frame.Top + (buttons.Top + buttons.Bottom) / 2;
        int left = frame.Left + (frame.Right - frame.Left) / 4;
        int right = frame.Left + buttons.Left - 16;
        for (int x = left; x < right; x += 24)
        {
            var candidate = new NativePoint { X = x, Y = y };
            if (!IsOwnedCaption(window, process, candidate))
                continue;
            if (!SetCursorPos(x, y) || !GetCursorPos(out NativePoint pointer) ||
                pointer.X != x || pointer.Y != y || !IsOwnedCaption(window, process, pointer))
                continue;
            var input = new[] {
                new Input { Mouse = new MouseInput { Flags = 0x0002 } },
                new Input { Mouse = new MouseInput { Flags = 0x0004 } }
            };
            int size = Marshal.SizeOf<Input>();
            uint sent = SendInput(2, input, size);
            if (sent == 1) SendInput(1, new[] { input[1] }, size);
            if (sent != 2)
                throw new InvalidOperationException("Could not send both caption activation events.");
            return true;
        }
        return false;
    }

    static bool CaptionHasContrast(Bitmap bitmap, int x, int y, int radius)
    {
        if (x - radius < 0 || y - radius < 0 ||
            x + radius >= bitmap.Width || y + radius >= bitmap.Height)
            return false;
        int low = 255, high = 0;
        for (int dy = -radius; dy <= radius; dy++)
            for (int dx = -radius; dx <= radius; dx++)
            {
                Color pixel = bitmap.GetPixel(x + dx, y + dy);
                int level = (pixel.R + pixel.G + pixel.B) / 3;
                low = Math.Min(low, level);
                high = Math.Max(high, level);
            }
        return high - low >= 40;
    }

    static int[] InspectCaptionButtons(IntPtr window, Rectangle bounds, Bitmap bitmap)
    {
        NativeRect frame;
        NativeRect buttons;
        if (!GetWindowRect(window, out frame) ||
            DwmGetWindowAttribute(window, 5, out buttons, Marshal.SizeOf<NativeRect>()) != 0)
            throw new InvalidOperationException("The caption button bounds disappeared after capture.");
        int x = frame.Left + buttons.Left;
        int y = frame.Top + (buttons.Top + buttons.Bottom) / 2;
        int width = buttons.Right - buttons.Left;
        int dpi = (int)GetDpiForWindow(window);
        var centers = new [] { x + width / 6, x + width / 2, x + 5 * width / 6 };
        var report = new [] { bounds.Width, bounds.Height, dpi, 0, 0, 0, 0, 0, 0, 0 };
        for (int i = 0; i < centers.Length; i++)
        {
            report[3 + i] = CaptionHit(window, centers[i], y);
            report[6 + i] = CaptionHasContrast(bitmap, centers[i] - bounds.Left,
                y - bounds.Top, Math.Max(6, dpi / 12)) ? 1 : 0;
        }
        return report;
    }

    public static int[] Capture(uint process, string title, string output, bool integrated, bool activateOwnedCaption)
    {
        if (!Environment.UserInteractive)
            throw new InvalidOperationException("An interactive Windows desktop is required.");
        var previousDpi = SetThreadDpiAwarenessContext(new IntPtr(-4));
        if (previousDpi == IntPtr.Zero)
            throw new InvalidOperationException("Per-monitor DPI coordinates are unavailable.");
        try
        {
            var reason = "application exited before the observer could inspect it";
            using (var app = Process.GetProcessById(checked((int)process)))
            using (var helper = Process.GetCurrentProcess())
            {
                if (app.SessionId != helper.SessionId)
                    throw new InvalidOperationException("The launched app is in another session.");
                var previous = Rectangle.Empty;
                var window = IntPtr.Zero;
                var deadline = Stopwatch.StartNew();
                var activationRequested = false;
                var captionClicked = false;
                var captionAttempted = false;
                var requestedWindow = IntPtr.Zero;
                while (!app.HasExited && deadline.ElapsedMilliseconds < 5000)
                {
                    var foreground = GetForegroundWindow();
                    var bounds = Observe(foreground, process, title, integrated, out reason);
                    if (!activationRequested && bounds.IsEmpty)
                    {
                        app.Refresh();
                        var candidate = app.MainWindowHandle;
                        var candidateTitle = new StringBuilder(1025);
                        uint owner;
                        if (candidate != IntPtr.Zero && candidate != foreground &&
                            GetWindowThreadProcessId(candidate, out owner) != 0 && owner == process &&
                            GetWindowText(candidate, candidateTitle, candidateTitle.Capacity) > 0 &&
                            candidateTitle.ToString() == title)
                        {
                            activationRequested = true;
                            requestedWindow = candidate;
                            SetForegroundWindow(candidate);
                        }
                    }
                    if (activateOwnedCaption && activationRequested && !captionAttempted &&
                        bounds.IsEmpty && requestedWindow != IntPtr.Zero && deadline.ElapsedMilliseconds >= 350)
                    {
                        captionAttempted = true;
                        Console.Error.WriteLine("Before activation: " + DescribeWindow(GetForegroundWindow()));
                        captionClicked = ActivateOwnedCaption(requestedWindow, process);
                        Console.Error.WriteLine("After activation: " + DescribeWindow(GetForegroundWindow()) +
                            $"; owned caption clicked={captionClicked}; fixture topmost={IsTopmost(requestedWindow)}");
                        if (IsTopmost(requestedWindow))
                            throw new InvalidOperationException("The capture fixture is still topmost after activation.");
                    }
                    if (!bounds.IsEmpty && previous == bounds && foreground == window &&
                        DwmFlush() == 0 && Observe(window, process, title, integrated, out reason) == bounds)
                    {
                        using (var bitmap = new Bitmap(bounds.Width, bounds.Height, PixelFormat.Format24bppRgb))
                        using (var graphics = Graphics.FromImage(bitmap))
                        {
                            graphics.CopyFromScreen(bounds.Location, Point.Empty, bounds.Size, CopyPixelOperation.SourceCopy);
                            if (Observe(window, process, title, integrated, out reason) != bounds)
                                throw new InvalidOperationException("The archive window moved or lost focus during capture.");
                            bitmap.Save(output, ImageFormat.Png);
                            var report = InspectCaptionButtons(window, bounds, bitmap);
                            report[9] = captionClicked ? 1 : 0;
                            return report;
                        }
                    }
                    previous = bounds;
                    window = foreground;
                    Thread.Sleep(100);
                }
            }
            throw new TimeoutException("The Windows workspace did not settle: " + reason +
                ". Foreground: " + DescribeWindow(GetForegroundWindow()) + ".");
        }
        finally { SetThreadDpiAwarenessContext(previousDpi); }
    }
}
'@
$Capture = [ArcForgeWorkspaceCapture]::Capture($AppProcessId, $Title, $Output, $IntegratedTitleBar.IsPresent, $ActivateOwnedCaption.IsPresent)
@{
    status = 'captured'
    os = 'windows'
    capture_kind = 'native-window'
    capture_api = 'System.Drawing.Graphics.CopyFromScreen (SRCCOPY)'
    native_window_chrome = $true
    ownership_verified = $true
    app_process_id = $AppProcessId
    window_title = $Title
    integrated_title_bar = $IntegratedTitleBar.IsPresent
    native_caption_bounds_verified = $true
    activated_by_owned_caption_click = ($Capture[9] -eq 1)
    native_caption_hit_tests = @($Capture[3], $Capture[4], $Capture[5])
    native_caption_contrast = @($Capture[6], $Capture[7], $Capture[8])
    native_menu_present = -not $IntegratedTitleBar.IsPresent
    pixel_dimensions = @($Capture[0], $Capture[1])
    dpi = $Capture[2]
} | ConvertTo-Json -Compress
