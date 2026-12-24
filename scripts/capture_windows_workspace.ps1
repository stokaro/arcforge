# Observe the launched ArcForge window and its native caption controls.
# With -DialogWindow, observe the dialog of the application that has this
# window handle, such as Settings, instead of the archive window.
param(
    [Parameter(Mandatory)][uint32]$AppProcessId,
    [Parameter(Mandatory)][string]$Title,
    [Parameter(Mandatory)][string]$Output,
    [switch]$IntegratedTitleBar,
    [uint64]$DialogWindow = 0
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

    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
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

    static Rectangle Observe(IntPtr window, uint process, string title, bool integrated, IntPtr dialog, out string reason)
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
            GetClassName(window, className, className.Capacity) == 0)
            return Rectangle.Empty;
        if (dialog == IntPtr.Zero
            ? className.ToString() == "#32770" || (GetMenu(window) != IntPtr.Zero) == integrated
            : window != dialog || className.ToString() != "#32770")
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
        var report = new [] { bounds.Width, bounds.Height, dpi, 0, 0, 0, 0, 0, 0 };
        for (int i = 0; i < centers.Length; i++)
        {
            report[3 + i] = CaptionHit(window, centers[i], y);
            report[6 + i] = CaptionHasContrast(bitmap, centers[i] - bounds.Left,
                y - bounds.Top, Math.Max(6, dpi / 12)) ? 1 : 0;
        }
        // DWM highlights the button of the last hit test until the mouse leaves.
        IntPtr ignored;
        SendMessageTimeout(window, 0x02A2, UIntPtr.Zero, IntPtr.Zero, 2, 1000, out ignored);
        return report;
    }

    public static int[] Capture(uint process, string title, string output, bool integrated, ulong dialogHandle)
    {
        if (!Environment.UserInteractive)
            throw new InvalidOperationException("An interactive Windows desktop is required.");
        var dialog = new IntPtr(checked((long)dialogHandle));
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
                while (!app.HasExited && deadline.ElapsedMilliseconds < 5000)
                {
                    var foreground = GetForegroundWindow();
                    var bounds = Observe(foreground, process, title, integrated, dialog, out reason);
                    if (!activationRequested && bounds.IsEmpty)
                    {
                        app.Refresh();
                        var candidate = dialog == IntPtr.Zero ? app.MainWindowHandle : dialog;
                        var candidateTitle = new StringBuilder(1025);
                        uint owner;
                        if (candidate != IntPtr.Zero && candidate != foreground &&
                            GetWindowThreadProcessId(candidate, out owner) != 0 && owner == process &&
                            GetWindowText(candidate, candidateTitle, candidateTitle.Capacity) > 0 &&
                            candidateTitle.ToString() == title)
                        {
                            activationRequested = true;
                            SetForegroundWindow(candidate);
                        }
                    }
                    if (!bounds.IsEmpty && previous == bounds && foreground == window &&
                        DwmFlush() == 0 && Observe(window, process, title, integrated, dialog, out reason) == bounds)
                    {
                        using (var bitmap = new Bitmap(bounds.Width, bounds.Height, PixelFormat.Format24bppRgb))
                        using (var graphics = Graphics.FromImage(bitmap))
                        {
                            graphics.CopyFromScreen(bounds.Location, Point.Empty, bounds.Size, CopyPixelOperation.SourceCopy);
                            if (Observe(window, process, title, integrated, dialog, out reason) != bounds)
                                throw new InvalidOperationException("The window moved or lost focus during capture.");
                            bitmap.Save(output, ImageFormat.Png);
                            if (dialog != IntPtr.Zero)
                                return new [] { bounds.Width, bounds.Height, (int)GetDpiForWindow(window) };
                            return InspectCaptionButtons(window, bounds, bitmap);
                        }
                    }
                    previous = bounds;
                    window = foreground;
                    Thread.Sleep(100);
                }
            }
            throw new TimeoutException("The Windows workspace did not settle: " + reason + ".");
        }
        finally { SetThreadDpiAwarenessContext(previousDpi); }
    }
}
'@
$Capture = [ArcForgeWorkspaceCapture]::Capture(
    $AppProcessId, $Title, $Output, $IntegratedTitleBar.IsPresent, $DialogWindow)
if ($DialogWindow) {
    @{
        status = 'captured'
        os = 'windows'
        capture_kind = 'native-window'
        capture_api = 'System.Drawing.Graphics.CopyFromScreen (SRCCOPY)'
        native_window_chrome = $true
        ownership_verified = $true
        app_process_id = $AppProcessId
        window_title = $Title
        dialog_window = $DialogWindow
        pixel_dimensions = @($Capture[0], $Capture[1])
        dpi = $Capture[2]
    } | ConvertTo-Json -Compress
    return
}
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
    native_caption_hit_tests = @($Capture[3], $Capture[4], $Capture[5])
    native_caption_contrast = @($Capture[6], $Capture[7], $Capture[8])
    native_menu_present = -not $IntegratedTitleBar.IsPresent
    pixel_dimensions = @($Capture[0], $Capture[1])
    dpi = $Capture[2]
} | ConvertTo-Json -Compress
