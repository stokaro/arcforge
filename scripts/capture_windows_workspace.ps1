# Observe the launched ArcForge window, including its native menu and command bar.
param(
    [Parameter(Mandatory)][uint32]$AppProcessId,
    [Parameter(Mandatory)][string]$Title,
    [Parameter(Mandatory)][string]$Output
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
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int length);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder text, int length);
    [DllImport("user32.dll")] static extern IntPtr GetMenu(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr owner, IntPtr previous, string className, IntPtr title);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, uint attribute, out NativeRect bounds, int size);
    [DllImport("dwmapi.dll")] static extern int DwmFlush();

    static Rectangle Observe(IntPtr window, uint process, string title)
    {
        var name = new StringBuilder(1025);
        var className = new StringBuilder(128);
        uint owner;
        if (window == IntPtr.Zero || window != GetForegroundWindow() ||
            GetWindowThreadProcessId(window, out owner) == 0 || owner != process ||
            GetWindowText(window, name, name.Capacity) == 0 || name.ToString() != title ||
            GetClassName(window, className, className.Capacity) == 0 ||
            className.ToString() == "#32770" || GetMenu(window) == IntPtr.Zero ||
            FindWindowEx(window, IntPtr.Zero, "ToolbarWindow32", IntPtr.Zero) == IntPtr.Zero)
            return Rectangle.Empty;
        NativeRect rect;
        if (DwmGetWindowAttribute(window, 9, out rect, Marshal.SizeOf<NativeRect>()) != 0)
            return Rectangle.Empty;
        var bounds = Rectangle.FromLTRB(rect.Left, rect.Top, rect.Right, rect.Bottom);
        var virtualScreen = new Rectangle(GetSystemMetrics(76), GetSystemMetrics(77), GetSystemMetrics(78), GetSystemMetrics(79));
        if (bounds.Width < 320 || bounds.Height < 240 || bounds.Width > 4096 || bounds.Height > 4096 ||
            !virtualScreen.Contains(bounds))
            return Rectangle.Empty;
        return bounds;
    }

    public static int[] Capture(uint process, string title, string output)
    {
        if (!Environment.UserInteractive)
            throw new InvalidOperationException("An interactive Windows desktop is required.");
        var previousDpi = SetThreadDpiAwarenessContext(new IntPtr(-4));
        if (previousDpi == IntPtr.Zero)
            throw new InvalidOperationException("Per-monitor DPI coordinates are unavailable.");
        try
        {
            using (var app = Process.GetProcessById(checked((int)process)))
            using (var helper = Process.GetCurrentProcess())
            {
                if (app.SessionId != helper.SessionId)
                    throw new InvalidOperationException("The launched app is in another session.");
                var previous = Rectangle.Empty;
                var window = IntPtr.Zero;
                var deadline = Stopwatch.StartNew();
                while (!app.HasExited && deadline.ElapsedMilliseconds < 5000)
                {
                    var foreground = GetForegroundWindow();
                    var bounds = Observe(foreground, process, title);
                    if (!bounds.IsEmpty && previous == bounds && foreground == window &&
                        DwmFlush() == 0 && Observe(window, process, title) == bounds)
                    {
                        using (var bitmap = new Bitmap(bounds.Width, bounds.Height, PixelFormat.Format24bppRgb))
                        using (var graphics = Graphics.FromImage(bitmap))
                        {
                            graphics.CopyFromScreen(bounds.Location, Point.Empty, bounds.Size, CopyPixelOperation.SourceCopy);
                            if (Observe(window, process, title) != bounds)
                                throw new InvalidOperationException("The archive window moved or lost focus during capture.");
                            bitmap.Save(output, ImageFormat.Png);
                        }
                        return new [] { bounds.Width, bounds.Height, (int)GetDpiForWindow(window) };
                    }
                    previous = bounds;
                    window = foreground;
                    Thread.Sleep(100);
                }
            }
            throw new TimeoutException("The owned foreground workspace with a menu and toolbar did not settle.");
        }
        finally { SetThreadDpiAwarenessContext(previousDpi); }
    }
}
'@
$Capture = [ArcForgeWorkspaceCapture]::Capture($AppProcessId, $Title, $Output)
@{
    status = 'captured'
    os = 'windows'
    capture_kind = 'native-window'
    capture_api = 'System.Drawing.Graphics.CopyFromScreen (SRCCOPY)'
    native_window_chrome = $true
    ownership_verified = $true
    app_process_id = $AppProcessId
    window_title = $Title
    menu_and_toolbar_present = $true
    pixel_dimensions = @($Capture[0], $Capture[1])
    dpi = $Capture[2]
} | ConvertTo-Json -Compress
