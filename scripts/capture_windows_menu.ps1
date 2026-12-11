<#
CI-only capture of an ArcForge-owned Win32 popup menu.
Usage: pwsh -NoProfile -File capture_windows_menu.ps1 -AppProcessId 1234 `
  -Output 'C:\capture\menu.png'

The helper waits for the one visible popup menu window (class #32768) of the
application, copies its pixels from the interactive desktop, and reads its
items through UI Automation. When another process's window covers the menu
(a hosted runner can show a system surface on top), it asks DWM for the
menu's own content with PrintWindow(PW_RENDERFULLCONTENT) instead and
records which window covered it. With -OpenWithOutput, it also hovers over
Open with in an unobstructed foreground menu, records its native handles
and reads which items have native bitmaps. The application closes the menu
once the capture driver acknowledges the scene.
Win32 contracts: learn.microsoft.com/windows/win32/menurc/about-menus
learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setthreaddpiawarenesscontext
#>
param(
    [uint32]$AppProcessId = 0,
    [string]$Output = '',
    [string]$OpenWithOutput = ''
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

try {
    if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true') {
        throw 'Native Windows menu capture is restricted to the Windows CI desktop.'
    }
    if ($AppProcessId -eq 0 -or $AppProcessId -gt [int]::MaxValue -or [string]::IsNullOrEmpty($Output)) {
        throw 'AppProcessId and a new absolute PNG Output are required.'
    }
    if (-not [IO.Path]::IsPathFullyQualified($Output) -or
        [IO.Path]::GetExtension($Output) -ine '.png') {
        throw 'Output must be an absolute PNG path.'
    }
    $CapturePath = [IO.Path]::GetFullPath($Output)
    if (-not [IO.Directory]::Exists([IO.Path]::GetDirectoryName($CapturePath))) {
        throw 'The output directory must already exist.'
    }
    if (Test-Path -LiteralPath $CapturePath) {
        throw 'Refusing to overwrite an existing capture path.'
    }
    if ($OpenWithOutput) {
        if (-not [IO.Path]::IsPathFullyQualified($OpenWithOutput) -or
            [IO.Path]::GetExtension($OpenWithOutput) -ine '.png' -or
            [IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($OpenWithOutput)) -ine
                [IO.Path]::GetDirectoryName($CapturePath) -or
            [IO.Path]::GetFullPath($OpenWithOutput) -ieq $CapturePath -or
            (Test-Path -LiteralPath $OpenWithOutput)) {
            throw 'OpenWithOutput must be a new absolute PNG beside Output.'
        }
    }

    # The same reference set as capture_windows_dialog.ps1: PowerShell 7's
    # reference assemblies plus Drawing and UI Automation.
    Add-Type -AssemblyName System.Drawing.Common
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
    Add-Type -AssemblyName WindowsBase
    $AutomationReferences = @(
        [System.Windows.Automation.AutomationElement].Assembly.Location,
        [System.Windows.Automation.ControlType].Assembly.Location,
        [System.Windows.Rect].Assembly.Location
    )
    $DrawingReferences = @([Drawing.Bitmap].Assembly.Location) + @(
        Get-ChildItem -LiteralPath ([IO.Path]::GetDirectoryName([Drawing.Bitmap].Assembly.Location)) `
            -Filter 'System.Private.Windows.*.dll' |
            ForEach-Object { $_.FullName }
    )
    $ReplacedReferenceNames = @(
        ($DrawingReferences + $AutomationReferences) | ForEach-Object { [IO.Path]::GetFileName($_) }
    )
    $CompilationReferences = @(
        Get-ChildItem -LiteralPath (Join-Path $PSHOME 'ref') -Filter '*.dll' |
            Where-Object { $ReplacedReferenceNames -notcontains $_.Name } |
            ForEach-Object { $_.FullName }
    ) + $DrawingReferences + $AutomationReferences
    $CompilationReferences = @($CompilationReferences | Sort-Object -Unique)
    $CaptureSource = @'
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

namespace ArcForge.Capture
{
    public sealed class MenuCaptureResult
    {
        public ulong WindowId;
        public uint ProcessId;
        public int X, Y, Width, Height;
        public uint Dpi;
        public string[] Items;
        public bool[] Enabled;
        public string Mode;
        public string Occluder;
        public MenuCaptureResult OpenWith;
        public string OpenWithBlocked;
        public string[] BitmapItems;
        public int[] BitmapPositions;
        public ulong MenuHandle, ParentMenuHandle;
    }

    public static class WindowsNativeMenu
    {
        [StructLayout(LayoutKind.Sequential)]
        private struct Rect
        {
            public int Left, Top, Right, Bottom;
            public int Width { get { return Right - Left; } }
            public int Height { get { return Bottom - Top; } }
            public bool Same(Rect other)
            {
                return Left == other.Left && Top == other.Top &&
                    Right == other.Right && Bottom == other.Bottom;
            }
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct NativePoint
        {
            public int X, Y;
            public NativePoint(int x, int y) { X = x; Y = y; }
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct MenuBarInfo
        {
            public uint Size;
            public Rect Bounds;
            public IntPtr Menu, Popup;
            public uint Focus;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct MenuItemInfo
        {
            public uint Size, Mask, Type, State, Id;
            public IntPtr Submenu, Checked, Unchecked, Data, Text;
            public uint TextLength;
            public IntPtr Bitmap;
        }

        private delegate bool EnumWindowProc(IntPtr window, IntPtr parameter);
        [DllImport("user32.dll")]
        private static extern bool EnumWindows(EnumWindowProc callback, IntPtr parameter);
        [DllImport("user32.dll")]
        private static extern bool IsWindow(IntPtr window);
        [DllImport("user32.dll")]
        private static extern bool IsWindowVisible(IntPtr window);
        [DllImport("user32.dll")]
        private static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern int GetClassNameW(IntPtr window, StringBuilder text, int capacity);
        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool GetWindowRect(IntPtr window, out Rect bounds);
        [DllImport("user32.dll")]
        private static extern IntPtr WindowFromPoint(NativePoint point);
        [DllImport("user32.dll")]
        private static extern IntPtr GetAncestor(IntPtr window, uint flags);
        [DllImport("user32.dll")]
        private static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool SetCursorPos(int x, int y);
        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool GetMenuBarInfo(IntPtr window, int objectId, int item, ref MenuBarInfo info);
        [DllImport("user32.dll")]
        private static extern int GetMenuItemCount(IntPtr menu);
        [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
        private static extern int GetMenuStringW(IntPtr menu, uint position, StringBuilder text, int length, uint flags);
        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool GetMenuItemRect(IntPtr window, IntPtr menu, uint position, out Rect bounds);
        [DllImport("user32.dll")]
        private static extern IntPtr GetSubMenu(IntPtr menu, int position);
        [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true, SetLastError = true)]
        private static extern bool GetMenuItemInfoW(IntPtr menu, uint position, bool byPosition, ref MenuItemInfo info);
        [DllImport("user32.dll")]
        private static extern int GetSystemMetrics(int index);
        [DllImport("user32.dll", SetLastError = true)]
        private static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
        [DllImport("user32.dll")]
        private static extern uint GetDpiForWindow(IntPtr window);
        [DllImport("dwmapi.dll")]
        private static extern int DwmFlush();
        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool PrintWindow(IntPtr window, IntPtr target, uint flags);
        private const uint PW_RENDERFULLCONTENT = 2;
        private const int OBJID_CLIENT = -4;
        private const uint MF_BYPOSITION = 0x400;
        private const uint MIIM_BITMAP = 0x80;

        private static string WindowClass(IntPtr window)
        {
            var text = new StringBuilder(256);
            GetClassNameW(window, text, text.Capacity);
            return text.ToString();
        }

        private static uint WindowProcess(IntPtr window)
        {
            uint processId;
            GetWindowThreadProcessId(window, out processId);
            return processId;
        }

        private static List<IntPtr> Menus(uint appProcessId)
        {
            var menus = new List<IntPtr>();
            EnumWindows(delegate(IntPtr window, IntPtr ignored) {
                if (IsWindowVisible(window) && WindowClass(window) == "#32768" &&
                    WindowProcess(window) == appProcessId)
                    menus.Add(window);
                return true;
            }, IntPtr.Zero);
            return menus;
        }

        private static Rect Bounds(IntPtr window)
        {
            Rect bounds;
            if (!GetWindowRect(window, out bounds))
                throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not read the menu bounds.");
            if (bounds.Width < 80 || bounds.Height < 40 || bounds.Width > 4096 || bounds.Height > 4096)
                throw new InvalidOperationException("Menu bounds are empty, too small or excessive.");
            int desktopX = GetSystemMetrics(76), desktopY = GetSystemMetrics(77);
            int desktopWidth = GetSystemMetrics(78), desktopHeight = GetSystemMetrics(79);
            if (bounds.Left < desktopX || bounds.Top < desktopY ||
                bounds.Right > (long)desktopX + desktopWidth || bounds.Bottom > (long)desktopY + desktopHeight)
                throw new InvalidOperationException("The menu is not inside the interactive desktop.");
            return bounds;
        }

        /// The menu is the window under its own interior points, so a desktop
        /// copy shows the menu and nothing on top of it.
        private static string Obscured(IntPtr window, Rect bounds)
        {
            foreach (int x in new int[] { bounds.Left + 12, bounds.Left + bounds.Width / 2, bounds.Right - 12 })
                foreach (int y in new int[] { bounds.Top + 8, bounds.Top + bounds.Height / 2, bounds.Bottom - 8 })
                {
                    IntPtr hit = GetAncestor(WindowFromPoint(new NativePoint(x, y)), 2);
                    if (hit != window)
                        return "The menu is obscured at (" + x + "," + y + ") by class " + WindowClass(hit);
                }
            return null;
        }

        /// Item names and states, top to bottom. Separators are not menu
        /// items in UI Automation.
        private static void Items(IntPtr window, uint appProcessId, out string[] names, out bool[] enabled)
        {
            var found = new List<KeyValuePair<double, AutomationElement>>();
            foreach (AutomationElement item in AutomationElement.FromHandle(window).FindAll(
                TreeScope.Descendants,
                new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.MenuItem)))
            {
                AutomationElement.AutomationElementInformation info = item.Current;
                if (info.ProcessId == appProcessId && !info.IsOffscreen)
                    found.Add(new KeyValuePair<double, AutomationElement>(info.BoundingRectangle.Y, item));
            }
            found.Sort((left, right) => left.Key.CompareTo(right.Key));
            names = found.ConvertAll(item => item.Value.Current.Name).ToArray();
            enabled = found.ConvertAll(item => item.Value.Current.IsEnabled).ToArray();
            if (names.Length == 0)
                throw new InvalidOperationException("UI Automation reports no menu items.");
        }

        private static IntPtr PopupMenu(IntPtr window)
        {
            var info = new MenuBarInfo { Size = (uint)Marshal.SizeOf<MenuBarInfo>() };
            return GetMenuBarInfo(window, OBJID_CLIENT, 0, ref info) ? info.Menu : IntPtr.Zero;
        }

        private static string Title(IntPtr menu, uint position)
        {
            var text = new StringBuilder(512);
            GetMenuStringW(menu, position, text, text.Capacity, MF_BYPOSITION);
            // Strip access-key markers and keep escaped literal ampersands.
            return Regex.Replace(text.ToString(), "&(.)", "$1");
        }

        private static void ReadBitmaps(IntPtr menu, MenuCaptureResult capture)
        {
            var names = new List<string>();
            var positions = new List<int>();
            int count = GetMenuItemCount(menu);
            for (uint position = 0; position < count; position++)
            {
                var info = new MenuItemInfo { Size = (uint)Marshal.SizeOf<MenuItemInfo>(), Mask = MIIM_BITMAP };
                if (!GetMenuItemInfoW(menu, position, true, ref info))
                    throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not read the Open with bitmap.");
                // hbmpItem also accepts small predefined HBMMENU values and
                // the HBMMENU_CALLBACK sentinel. Only count actual HBITMAPs.
                long bitmap = info.Bitmap.ToInt64();
                if (bitmap >= -1 && bitmap <= 11) continue;

                names.Add(Title(menu, position));
                positions.Add((int)position);
            }
            capture.BitmapItems = names.ToArray();
            capture.BitmapPositions = positions.ToArray();
        }

        private static string HoverBlocker(IntPtr parent, uint appProcessId, NativePoint point)
        {
            if (WindowProcess(GetForegroundWindow()) != appProcessId)
                return "ArcForge does not own the foreground window.";
            if (GetAncestor(WindowFromPoint(point), 2) != parent)
                return "The Open with item is covered by another window.";
            return null;
        }

        /// Put the cursor next to the application. Over the list it would give
        /// the row under it a tooltip in the later scenes.
        private static void LeaveApplication(uint appProcessId)
        {
            int left = GetSystemMetrics(76), top = GetSystemMetrics(77);
            int right = left + GetSystemMetrics(78) - 1, bottom = top + GetSystemMetrics(79) - 1;
            int middle = top + (bottom - top) / 2;
            foreach (var point in new[] {
                new NativePoint(right, middle), new NativePoint(left, middle),
                new NativePoint(left, top), new NativePoint(right, top) })
            {
                if (WindowProcess(WindowFromPoint(point)) == appProcessId) continue;
                if (!SetCursorPos(point.X, point.Y))
                    throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not move the cursor off the application.");
                return;
            }
            throw new InvalidOperationException("The application covers every place for the cursor.");
        }

        private static void CaptureOpenWith(IntPtr parent, uint appProcessId, string output, MenuCaptureResult result)
        {
            if (WindowProcess(GetForegroundWindow()) != appProcessId || result.Occluder != null)
            {
                result.OpenWithBlocked = result.Occluder ?? "ArcForge does not own the foreground window.";
                return;
            }
            IntPtr menu = PopupMenu(parent);
            int count = GetMenuItemCount(menu);
            int position = 0;
            for (; position < count; position++)
                if (Title(menu, (uint)position) == "Open with") break;
            IntPtr submenu = GetSubMenu(menu, position);
            if (submenu == IntPtr.Zero || !GetMenuItemRect(parent, menu, (uint)position, out Rect item))
                throw new InvalidOperationException("The visible menu has no native Open with submenu.");
            var point = new NativePoint(item.Left + item.Width / 2, item.Top + item.Height / 2);
            result.OpenWithBlocked = HoverBlocker(parent, appProcessId, point);
            if (result.OpenWithBlocked != null)
                return;
            if (!SetCursorPos(point.X, point.Y))
                throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not hover over Open with.");
            try { CaptureSubmenu(parent, menu, submenu, appProcessId, point, output, result); }
            finally { LeaveApplication(appProcessId); }
        }

        private static void CaptureSubmenu(IntPtr parent, IntPtr menu, IntPtr submenu, uint appProcessId,
            NativePoint point, string output, MenuCaptureResult result)
        {
            var deadline = Stopwatch.StartNew();
            while (deadline.ElapsedMilliseconds < 5000)
            {
                result.OpenWithBlocked = HoverBlocker(parent, appProcessId, point);
                if (result.OpenWithBlocked != null)
                    return;
                foreach (IntPtr window in Menus(appProcessId))
                {
                    if (window == parent || PopupMenu(window) != submenu) continue;
                    Thread.Sleep(200);
                    result.OpenWithBlocked = HoverBlocker(parent, appProcessId, point);
                    if (result.OpenWithBlocked != null)
                        return;
                    var capture = CapturePopup(window, Bounds(window), appProcessId, output);
                    ReadBitmaps(submenu, capture);
                    capture.MenuHandle = unchecked((ulong)submenu.ToInt64());
                    capture.ParentMenuHandle = unchecked((ulong)menu.ToInt64());
                    result.OpenWith = capture;
                    return;
                }
                Thread.Sleep(50);
            }
            throw new TimeoutException("Hovering over Open with did not open its native submenu.");
        }

        public static MenuCaptureResult Capture(uint appProcessId, string output, string openWithOutput)
        {
            if (!Environment.UserInteractive)
                throw new InvalidOperationException("An interactive Windows desktop is required.");
            IntPtr previousDpi = SetThreadDpiAwarenessContext(new IntPtr(-4));
            if (previousDpi == IntPtr.Zero)
                throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not enable per-monitor-v2 DPI coordinates.");
            try
            {
                using (Process application = Process.GetProcessById(checked((int)appProcessId)))
                {
                    var deadline = Stopwatch.StartNew();
                    IntPtr menu = IntPtr.Zero;
                    Rect bounds = new Rect();
                    int stable = 0;
                    string lastReason = "No visible popup menu of the application.";
                    while (stable < 4)
                    {
                        if (deadline.ElapsedMilliseconds > 20000)
                            throw new TimeoutException("The menu did not settle within 20 seconds. " + lastReason);
                        if (application.HasExited)
                            throw new InvalidOperationException("The application exited before its menu was captured.");
                        List<IntPtr> menus = Menus(appProcessId);
                        if (menus.Count > 1)
                            throw new InvalidOperationException("More than one popup menu of the application is visible.");
                        try
                        {
                            if (menus.Count == 0) throw new InvalidOperationException(lastReason);
                            Rect current = Bounds(menus[0]);
                            stable = menus[0] == menu && current.Same(bounds) ? stable + 1 : 1;
                            menu = menus[0];
                            bounds = current;
                        }
                        catch (InvalidOperationException error)
                        {
                            lastReason = error.Message;
                            stable = 0;
                            menu = IntPtr.Zero;
                        }
                        Thread.Sleep(100);
                    }
                    var result = CapturePopup(menu, bounds, appProcessId, output);
                    if (!String.IsNullOrEmpty(openWithOutput))
                        CaptureOpenWith(menu, appProcessId, openWithOutput, result);
                    return result;
                }
            }
            finally { SetThreadDpiAwarenessContext(previousDpi); }
        }

        private static MenuCaptureResult CapturePopup(IntPtr menu, Rect bounds, uint appProcessId, string output)
        {
            string[] items;
            bool[] enabled;
            Items(menu, appProcessId, out items, out enabled);
            if (DwmFlush() != 0 || !IsWindow(menu) || !Bounds(menu).Same(bounds))
                throw new InvalidOperationException("The menu did not remain settled for capture.");
            string occluder = Obscured(menu, bounds);
            bool fromScreen = occluder == null;
            uint dpi = GetDpiForWindow(menu);
            using (var bitmap = new Bitmap(bounds.Width, bounds.Height, PixelFormat.Format24bppRgb))
            {
                using (Graphics graphics = Graphics.FromImage(bitmap))
                {
                    if (fromScreen)
                        graphics.CopyFromScreen(bounds.Left, bounds.Top, 0, 0,
                            new Size(bounds.Width, bounds.Height), CopyPixelOperation.SourceCopy);
                    else
                    {
                        IntPtr target = graphics.GetHdc();
                        try
                        {
                            if (!PrintWindow(menu, target, PW_RENDERFULLCONTENT))
                                throw new Win32Exception(Marshal.GetLastWin32Error(), "PrintWindow could not render the menu.");
                        }
                        finally { graphics.ReleaseHdc(target); }
                    }
                }
                if (!IsWindow(menu) || !Bounds(menu).Same(bounds) ||
                    (fromScreen && Obscured(menu, bounds) != null))
                    throw new InvalidOperationException("The menu changed during capture.");
                var colors = new HashSet<int>();
                for (int y = 0; y < bounds.Height; y += Math.Max(1, bounds.Height / 48))
                    for (int x = 0; x < bounds.Width; x += Math.Max(1, bounds.Width / 32))
                        colors.Add(bitmap.GetPixel(x, y).ToArgb());
                if (colors.Count < 4)
                    throw new InvalidOperationException("The menu capture has too little pixel variation.");
                using (var destination = new FileStream(output, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                {
                    bitmap.Save(destination, ImageFormat.Png);
                    destination.Flush(true);
                }
            }
            return new MenuCaptureResult {
                WindowId = unchecked((ulong)menu.ToInt64()), ProcessId = WindowProcess(menu),
                X = bounds.Left, Y = bounds.Top, Width = bounds.Width, Height = bounds.Height,
                Dpi = dpi, Items = items, Enabled = enabled,
                Mode = fromScreen ? "desktop-copy" : "print-window", Occluder = occluder
            };
        }
    }
}
'@
    Add-Type -TypeDefinition $CaptureSource -ReferencedAssemblies $CompilationReferences
    $Captured = [ArcForge.Capture.WindowsNativeMenu]::Capture($AppProcessId, $CapturePath, $OpenWithOutput)
    $Evidence = [ordered]@{
        status = 'captured'
        os = 'windows'
        capture_kind = 'native-window'
        capture_mode = $Captured.Mode
        capture_api = $(if ($Captured.Mode -eq 'desktop-copy') {
            'System.Drawing.Graphics.CopyFromScreen (SRCCOPY)'
        } else {
            'PrintWindow (PW_RENDERFULLCONTENT)'
        })
        bounds_api = 'GetWindowRect'
        occlusion_check = $(if ($null -eq $Captured.Occluder) { 'verified-nine-points' } else { $Captured.Occluder })
        window_role = 'context-menu'
        window_class = '#32768'
        menu_backend = 'TrackPopupMenuEx'
        menu_items = $Captured.Items
        menu_items_enabled = $Captured.Enabled
        item_inspection = 'UI Automation (ControlType.MenuItem Name, IsEnabled)'
        window_id = $Captured.WindowId
        process_id = $Captured.ProcessId
        app_process_id = $AppProcessId
        ownership_verified = ($Captured.ProcessId -eq $AppProcessId)
        pixel_dimensions = @($Captured.Width, $Captured.Height)
        bounds = [ordered]@{ x = $Captured.X; y = $Captured.Y; width = $Captured.Width; height = $Captured.Height }
        dpi_awareness = 'per-monitor-v2'
        dpi = $Captured.Dpi
        dismissal = 'the application closes the menu with EndMenu after the scene is acknowledged'
    }
    if ($null -ne $Captured.OpenWith) {
        $Submenu = $Captured.OpenWith
        $Evidence['open_with'] = [ordered]@{
            status = 'captured'
            capture_mode = $Submenu.Mode
            occlusion_check = $(if ($null -eq $Submenu.Occluder) { 'verified-nine-points' } else { $Submenu.Occluder })
            input = 'pointer-hover'
            window_class = '#32768'
            window_id = $Submenu.WindowId
            parent_window_id = $Captured.WindowId
            process_id = $Submenu.ProcessId
            menu_items = $Submenu.Items
            bitmap_items = $Submenu.BitmapItems
            bitmap_positions = $Submenu.BitmapPositions
            menu_handle = $Submenu.MenuHandle
            parent_menu_handle = $Submenu.ParentMenuHandle
            item_inspection = 'UI Automation and GetMenuItemInfoW (MIIM_BITMAP)'
            pixel_dimensions = @($Submenu.Width, $Submenu.Height)
            dpi = $Submenu.Dpi
        }
    } elseif ($Captured.OpenWithBlocked) {
        $Evidence['open_with'] = [ordered]@{
            status = 'blocked'
            reason = $Captured.OpenWithBlocked
        }
    }
    [Console]::Out.WriteLine(($Evidence | ConvertTo-Json -Depth 6 -Compress))
    exit 0
} catch {
    [Console]::Error.WriteLine(('Native Windows menu capture failed: ' + $_.Exception.GetBaseException().Message))
    exit 1
}
