# Manual test #683 on a disposable hosted Windows desktop with two monitors:
# the primary at 100% and a virtual second monitor at 150% to its right
# (add_windows_virtual_display.ps1, set_windows_display_pair.ps1). The
# replay follows the issue's steps with SendInput pointer and keyboard input
# and records, for every step, the window's monitor, DPI, size and a capture.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [switch]$DesktopOnly,
    [switch]$CaptionMenus
)

. "$PSScriptRoot/windows_desktop_input.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive) {
    throw 'The monitor replay requires a disposable interactive GitHub-hosted Windows desktop.'
}

Add-Type -AssemblyName System.Windows.Forms
Add-Type -ReferencedAssemblies @($script:DesktopReferences | Sort-Object -Unique) -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class ArcForgeMonitors
{
    [StructLayout(LayoutKind.Sequential)] public struct NativeRect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] struct MouseInput { public int X, Y; public uint Data, Flags, Time; public IntPtr Extra; }
    [StructLayout(LayoutKind.Sequential, Size = 40)] struct Input { public uint Type; public MouseInput Mouse; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct MonitorInfo { public uint Size; public NativeRect Monitor, Work; public uint Flags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Device; }
    [StructLayout(LayoutKind.Sequential)]
    struct MenuBarInfo { public uint Size; public NativeRect Bounds; public IntPtr Menu, Popup; public uint Focus; }

    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint count, Input[] inputs, int size);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern int GetSystemMetricsForDpi(int index, uint dpi);
    [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr hwnd, uint flags);
    [DllImport("user32.dll")] static extern IntPtr MonitorFromPoint(Point point, uint flags);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool GetMonitorInfoW(IntPtr monitor, ref MonitorInfo info);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern IntPtr GetWindowDpiAwarenessContext(IntPtr hwnd);
    [DllImport("user32.dll")] static extern int GetAwarenessFromDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern bool GetMenuBarInfo(IntPtr hwnd, int objectId, int item, ref MenuBarInfo info);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out NativeRect bounds);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd, out NativeRect bounds);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder name, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder title, int size);
    delegate bool WindowVisitor(IntPtr hwnd, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumWindows(WindowVisitor visitor, IntPtr state);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr hwnd, uint key, out NativeRect bounds, int length);
    [DllImport("dwmapi.dll")] static extern int DwmFlush();
    [DllImport("user32.dll", SetLastError = true)] static extern bool SystemParametersInfo(uint action, uint parameter, ref int value, uint flags);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SystemParametersInfo(uint action, uint parameter, IntPtr value, uint flags);

    // "Show window contents while dragging". Windows 11 turns it on by
    // default; Windows Server may start with outline dragging.
    public static bool DragFullWindows()
    {
        int value = 0;
        if (!SystemParametersInfo(0x0026, 0, ref value, 0)) throw new Win32Exception(Marshal.GetLastWin32Error(), "SPI_GETDRAGFULLWINDOWS");
        return value != 0;
    }

    public static void SetDragFullWindows(bool on)
    {
        if (!SystemParametersInfo(0x0025, on ? 1u : 0u, IntPtr.Zero, 0x02))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SPI_SETDRAGFULLWINDOWS");
    }

    // Every change of the window's DPI or frame during the next milliseconds.
    public static List<Dictionary<string, object>> Watch(IntPtr hwnd, int milliseconds)
    {
        var changes = new List<Dictionary<string, object>>();
        var clock = System.Diagnostics.Stopwatch.StartNew();
        string last = null;
        while (clock.ElapsedMilliseconds < milliseconds)
        {
            int dpi = Dpi(hwnd);
            var frame = Frame(hwnd);
            string key = dpi + ":" + string.Join(",", frame);
            if (key != last)
            {
                changes.Add(new Dictionary<string, object> { ["ms"] = clock.ElapsedMilliseconds, ["dpi"] = dpi, ["frame"] = frame,
                    ["monitor"] = MonitorOf(hwnd) });
                last = key;
            }
            Thread.Sleep(10);
        }
        return changes;
    }

    public static int[] VirtualScreen()
    {
        return new[] { GetSystemMetrics(76), GetSystemMetrics(77), GetSystemMetrics(78), GetSystemMetrics(79) };
    }

    static int[] Box(NativeRect r) { return new[] { r.Left, r.Top, r.Right - r.Left, r.Bottom - r.Top }; }

    // The visible frame in physical pixels, without the invisible resize border.
    public static int[] Frame(IntPtr hwnd)
    {
        int result = DwmGetWindowAttribute(hwnd, 9, out NativeRect bounds, Marshal.SizeOf<NativeRect>());
        if (result != 0) Marshal.ThrowExceptionForHR(result);
        return Box(bounds);
    }

    // The bounds of the caption buttons, relative to the window.
    public static int[] CaptionButtons(IntPtr hwnd)
    {
        int result = DwmGetWindowAttribute(hwnd, 5, out NativeRect bounds, Marshal.SizeOf<NativeRect>());
        return result == 0 ? Box(bounds) : new int[0];
    }

    public static int[] Client(IntPtr hwnd)
    {
        GetClientRect(hwnd, out NativeRect bounds);
        return new[] { bounds.Right, bounds.Bottom };
    }

    public static int Dpi(IntPtr hwnd) { return (int)GetDpiForWindow(hwnd); }

    // 2 is per-monitor aware: Windows does not stretch the window's bitmap.
    public static int Awareness(IntPtr hwnd) { return GetAwarenessFromDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd)); }
    // A plain overlapped window that scales per monitor (v2), the way a
    // standard desktop app's window does, as the reference for the caption.
    delegate IntPtr WindowProcedure(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct WindowClass { public uint Style; public WindowProcedure Procedure; public int ClassExtra, WindowExtra;
        public IntPtr Instance, Icon, Cursor, Background; public string Menu, Name; }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern ushort RegisterClassW(ref WindowClass windowClass);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CreateWindowExW(uint exStyle, string className,
        string title, uint style, int x, int y, int width, int height, IntPtr parent, IntPtr menu, IntPtr instance, IntPtr param);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr DefWindowProcW(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] public static extern bool DestroyWindow(IntPtr hwnd);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern IntPtr GetModuleHandleW(string name);
    static readonly WindowProcedure referenceProcedure = (hwnd, message, wparam, lparam) => DefWindowProcW(hwnd, message, wparam, lparam);
    static bool referenceRegistered;
    public static IntPtr ReferenceWindow(int x, int y)
    {
        if (!referenceRegistered) {
            WindowClass windowClass = new WindowClass { Procedure = referenceProcedure, Instance = GetModuleHandleW(null), Name = "ArcForgeReferenceWindow" };
            if (RegisterClassW(ref windowClass) == 0) throw new Win32Exception(Marshal.GetLastWin32Error());
            referenceRegistered = true;
        }
        IntPtr previous = SetThreadDpiAwarenessContext(new IntPtr(-4));
        try {
            // WS_OVERLAPPEDWINDOW | WS_VISIBLE
            return CreateWindowExW(0, "ArcForgeReferenceWindow", "Reference", 0x00CF0000 | 0x10000000, x, y, 400, 300,
                IntPtr.Zero, IntPtr.Zero, GetModuleHandleW(null), IntPtr.Zero);
        } finally {
            if (previous != IntPtr.Zero) SetThreadDpiAwarenessContext(previous);
        }
    }

    public static string MonitorOf(IntPtr hwnd)
    {
        var info = new MonitorInfo { Size = (uint)Marshal.SizeOf<MonitorInfo>() };
        GetMonitorInfoW(MonitorFromWindow(hwnd, 2), ref info);
        return info.Device;
    }

    public static string MonitorAt(int x, int y)
    {
        var info = new MonitorInfo { Size = (uint)Marshal.SizeOf<MonitorInfo>() };
        GetMonitorInfoW(MonitorFromPoint(new Point(x, y), 2), ref info);
        return info.Device;
    }

    public static int MetricForDpi(int index, int dpi) { return GetSystemMetricsForDpi(index, (uint)dpi); }

    // The menu bar and one of its items (1 is the first), in screen pixels.
    public static int[] MenuBar(IntPtr hwnd, int item)
    {
        var info = new MenuBarInfo { Size = (uint)Marshal.SizeOf<MenuBarInfo>() };
        return GetMenuBarInfo(hwnd, -3, item, ref info) ? Box(info.Bounds) : new int[0];
    }

    // Visible native popup menus of a process with their bounds and DPI.
    public static List<Dictionary<string, object>> Popups(int pid)
    {
        var list = new List<Dictionary<string, object>>();
        EnumWindows((hwnd, state) => {
            GetWindowThreadProcessId(hwnd, out uint owner);
            if (owner != (uint)pid || !IsWindowVisible(hwnd)) return true;
            var name = new StringBuilder(64);
            GetClassName(hwnd, name, name.Capacity);
            if (name.ToString() != "#32768") return true;
            GetWindowRect(hwnd, out NativeRect bounds);
            list.Add(new Dictionary<string, object> { ["bounds"] = Box(bounds), ["dpi"] = (int)GetDpiForWindow(hwnd),
                ["monitor"] = MonitorOf(hwnd) });
            return true;
        }, IntPtr.Zero);
        return list;
    }

    // Visible top-level windows of a process.
    public static List<Dictionary<string, object>> Windows(int pid)
    {
        var list = new List<Dictionary<string, object>>();
        EnumWindows((hwnd, state) => {
            GetWindowThreadProcessId(hwnd, out uint owner);
            if (owner != (uint)pid || !IsWindowVisible(hwnd)) return true;
            var name = new StringBuilder(64);
            GetClassName(hwnd, name, name.Capacity);
            var title = new StringBuilder(512);
            GetWindowText(hwnd, title, title.Capacity);
            list.Add(new Dictionary<string, object> { ["handle"] = hwnd.ToInt64(), ["class"] = name.ToString(),
                ["title"] = title.ToString() });
            return true;
        }, IntPtr.Zero);
        return list;
    }

    static void Send(uint flags, int x, int y, uint data)
    {
        var screen = VirtualScreen();
        var input = new Input { Type = 0, Mouse = new MouseInput {
            X = (int)Math.Round((x - screen[0]) * 65535.0 / (screen[2] - 1)),
            Y = (int)Math.Round((y - screen[1]) * 65535.0 / (screen[3] - 1)),
            Data = data, Flags = flags | 0x8000 | 0x4000 } };
        if (SendInput(1, new[] { input }, Marshal.SizeOf<Input>()) != 1)
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SendInput");
    }

    public static void Move(int x, int y) { Send(0x0001, x, y, 0); Thread.Sleep(40); }

    public static void Wheel(int x, int y, int notches)
    {
        Move(x, y);
        for (int i = 0; i < Math.Abs(notches); i++)
        {
            Send(0x0001 | 0x0800, x, y, unchecked((uint)(notches < 0 ? -120 : 120)));
            Thread.Sleep(60);
        }
    }

    // Press the primary button at one point, move in steps to another and
    // release there. After each step, record the window's DPI and frame.
    public static List<Dictionary<string, object>> Drag(IntPtr hwnd, int x, int y, int endX, int endY, int steps)
    {
        var samples = new List<Dictionary<string, object>>();
        Move(x, y);
        Thread.Sleep(150);
        Send(0x0001 | 0x0002, x, y, 0);
        try
        {
            Thread.Sleep(150);
            for (int step = 1; step <= steps; step++)
            {
                int px = x + (endX - x) * step / steps, py = y + (endY - y) * step / steps;
                Send(0x0001, px, py, 0);
                Thread.Sleep(30);
                samples.Add(new Dictionary<string, object> { ["pointer"] = new[] { px, py }, ["dpi"] = Dpi(hwnd),
                    ["frame"] = Frame(hwnd), ["monitor"] = MonitorOf(hwnd) });
            }
            Thread.Sleep(200);
        }
        finally { Send(0x0001 | 0x0004, endX, endY, 0); }
        foreach (var change in Watch(hwnd, 1500))
        {
            change["after_release"] = true;
            samples.Add(change);
        }
        return samples;
    }

    [DllImport("user32.dll", SetLastError = true)] static extern bool SetCursorPos(int x, int y);

    // Sample the part of the toolbar that both native popups cover. Looking
    // up the popup by name alone misses any intervening blank frames.
    public static int[] Toolbar(int x, int y, int dpi)
    {
        int width = 140 * dpi / 96, height = 28 * dpi / 96;
        using var bitmap = new Bitmap(width, height);
        using var graphics = Graphics.FromImage(bitmap);
        graphics.CopyFromScreen(new Point(x, y), Point.Empty, bitmap.Size);
        var sample = new int[40 * 8];
        for (int i = 0; i < sample.Length; i++)
            sample[i] = bitmap.GetPixel(i % 40 * width / 40, i / 40 * height / 8).ToArgb();
        return sample;
    }

    public static int[] SwitchMenu(int x, int y, int dpi, int[] toolbar, int toX, int toY)
    {
        int Matches()
        {
            var pixels = Toolbar(x, y, dpi);
            int same = 0;
            for (int i = 0; i < pixels.Length; i++)
                if (pixels[i] == toolbar[i]) same++;
            return same;
        }
        DwmFlush();
        int covered = Matches();
        if (covered >= toolbar.Length * 0.9)
            throw new InvalidOperationException("The first menu did not cover the toolbar sample.");
        if (!SetCursorPos(toX, toY)) throw new Win32Exception(Marshal.GetLastWin32Error());
        int run = 0, longest = 0, count = 0;
        var clock = System.Diagnostics.Stopwatch.StartNew();
        do {
            DwmFlush();
            int same = Matches();
            run = same >= toolbar.Length * 0.95 ? run + 1 : 0;
            longest = Math.Max(longest, run);
            count++;
        } while (clock.ElapsedMilliseconds < 250 && count < 60);
        return new[] { longest, count, (int)clock.ElapsedMilliseconds };
    }

    public static int[] CaptureArea(int[] area, string file)
    {
        DwmFlush();
        Thread.Sleep(150);
        DwmFlush();
        using var bitmap = new Bitmap(area[2], area[3]);
        using var graphics = Graphics.FromImage(bitmap);
        graphics.CopyFromScreen(new Point(area[0], area[1]), Point.Empty, new Size(area[2], area[3]));
        // Whole desktops are mostly wallpaper and are written as JPEG.
        bitmap.Save(file, file.EndsWith(".jpg", StringComparison.OrdinalIgnoreCase) ? ImageFormat.Jpeg : ImageFormat.Png);
        return new[] { area[2], area[3] };
    }

    // The window's visible frame together with its open popup menus.
    public static int[] CaptureWindow(IntPtr hwnd, int pid, string file)
    {
        var frame = Frame(hwnd);
        var area = new Rectangle(frame[0], frame[1], frame[2], frame[3]);
        foreach (var popup in Popups(pid))
        {
            var b = (int[])popup["bounds"];
            area = Rectangle.Union(area, new Rectangle(b[0], b[1], b[2], b[3]));
        }
        var screen = VirtualScreen();
        area = Rectangle.Intersect(area, new Rectangle(screen[0], screen[1], screen[2], screen[3]));
        CaptureArea(new[] { area.X, area.Y, area.Width, area.Height }, file);
        return new[] { area.X, area.Y, area.Width, area.Height };
    }
}
'@

$Application = [IO.Path]::GetFullPath($Application)
$Output = [IO.Path]::GetFullPath($Output)
$null = New-Item -ItemType Directory -Force -Path $Output
$settings = (New-Item -ItemType Directory -Force -Path (Join-Path $Output 'settings')).FullName
$env:ARCFORGE_PORTABLE_HOME = $settings

function Get-MonitorLayout {
    $monitors = @([System.Windows.Forms.Screen]::AllScreens | ForEach-Object {
        $point = $_.Bounds.Location
        [ordered]@{ device = $_.DeviceName; primary = $_.Primary
            bounds = @($_.Bounds.X, $_.Bounds.Y, $_.Bounds.Width, $_.Bounds.Height)
            work_area = @($_.WorkingArea.X, $_.WorkingArea.Y, $_.WorkingArea.Width, $_.WorkingArea.Height) }
    })
    $monitors
}

$layout = @(Get-MonitorLayout)
$primary = @($layout | Where-Object { $_.primary })[0]
$second = @($layout | Where-Object { -not $_.primary })[0]
if (-not $primary -or -not $second) { throw 'The replay needs two monitors.' }

$report = [ordered]@{
    status = 'failed'
    stage = 'start'
    problems = [Collections.Generic.List[string]]::new()
    input = 'SendInput pointer drags on the title bar and the frame edge, SendInput keys; UI Automation and Win32 queries observe'
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    monitors = $layout
    steps = [Collections.Generic.List[object]]::new()
    open_retries = [Collections.Generic.List[object]]::new()
}
$app = $null

function Add-Problem([string]$Text) { $report.problems.Add($Text); Write-Host "PROBLEM: $Text" }

function Get-Scale([string]$Device) {
    if ($Device -eq $primary.device) { 'primary' } elseif ($Device -eq $second.device) { 'second' } else { $Device }
}

function Describe-Window([IntPtr]$Window) {
    $frame = [ArcForgeMonitors]::Frame($Window)
    $monitor = [ArcForgeMonitors]::MonitorOf($Window)
    [ordered]@{
        title = [ArcForgeDesktop]::Title($Window)
        monitor = Get-Scale $monitor
        dpi = [ArcForgeMonitors]::Dpi($Window)
        awareness = [ArcForgeMonitors]::Awareness($Window)
        frame = $frame
        client_pixels = [ArcForgeMonitors]::Client($Window)
        caption_buttons = [ArcForgeMonitors]::CaptionButtons($Window)
        menu_bar = [ArcForgeMonitors]::MenuBar($Window, 0)
        on_primary_pixels = Get-Overlap $frame $primary.bounds
        on_second_pixels = Get-Overlap $frame $second.bounds
    }
}

function Get-Overlap([int[]]$Frame, [int[]]$Bounds) {
    $width = [math]::Max(0, [math]::Min($Frame[0] + $Frame[2], $Bounds[0] + $Bounds[2]) - [math]::Max($Frame[0], $Bounds[0]))
    $height = [math]::Max(0, [math]::Min($Frame[1] + $Frame[3], $Bounds[1] + $Bounds[3]) - [math]::Max($Frame[1], $Bounds[1]))
    $width * $height
}

function Expect-Dpi([IntPtr]$Window, [string]$Where, [string]$Step) {
    $dpi = if ($Where -eq 'primary') { 96 } else { 144 }
    try {
        Wait-For "the window on the $Where monitor at $dpi DPI" {
            ([ArcForgeMonitors]::MonitorOf($Window) -eq $(if ($Where -eq 'primary') { $primary.device } else { $second.device })) -and
                [ArcForgeMonitors]::Dpi($Window) -eq $dpi
        } 10 | Out-Null
    } catch {
        Add-Problem "${Step}: the window is not on the $Where monitor at $dpi DPI."
    }
    if ([ArcForgeMonitors]::Awareness($Window) -ne 2) { Add-Problem "${Step}: the window is not per-monitor DPI aware." }
}

function Save-Window([IntPtr]$Window, [string]$Name) {
    Start-Sleep -Milliseconds 700
    $area = [ArcForgeMonitors]::CaptureWindow($Window, $app.Id, (Join-Path $Output "$Name.png"))
    [ordered]@{ file = "$Name.png"; area = $area }
}

function Save-Desktop([string]$Name) {
    [ArcForgeMonitors]::CaptureArea([ArcForgeMonitors]::VirtualScreen(), (Join-Path $Output "$Name.jpg")) | Out-Null
    "$Name.jpg"
}

function Add-Step([string]$Name, $Observed) {
    $report.steps.Add([ordered]@{ step = $Name; observed = $Observed })
    $report | ConvertTo-Json -Depth 7 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
}

# A point on the window's caption: the system answers HTCAPTION there.
function Get-CaptionPoint([IntPtr]$Window) {
    $frame = [ArcForgeMonitors]::Frame($Window)
    $buttons = [ArcForgeMonitors]::CaptionButtons($Window)
    $y = $frame[1] + [math]::Max(8, [int]($(if ($buttons.Count) { $buttons[3] } else { 30 }) / 2))
    foreach ($fraction in @(0.45, 0.35, 0.55, 0.25, 0.65)) {
        $x = $frame[0] + [int]($frame[2] * $fraction)
        if ([ArcForgeDesktop]::HitTest($Window, $x, $y) -eq 2) { return @($x, $y) }
    }
    throw "No caption point found on $([ArcForgeDesktop]::Title($Window))."
}

# A point on the right edge of the frame where the system answers HTRIGHT.
function Get-RightEdgePoint([IntPtr]$Window) {
    $frame = [ArcForgeMonitors]::Frame($Window)
    $y = $frame[1] + [int]($frame[3] / 2)
    foreach ($offset in @(-1, 0, 1, 2, 3, 4, 5, 6, 8, 10)) {
        $x = $frame[0] + $frame[2] + $offset
        if ([ArcForgeDesktop]::HitTest($Window, $x, $y) -eq 11) { return @($x, $y) }
    }
    throw 'No resize edge found on the right of the window.'
}

# Drag the window by its caption so that its visible frame's left edge
# lands at $Left (and its top edge at $Top) in physical pixels.
# Drag by the caption so that the window's frame ends at Left, Top. A window
# that takes another scale on the way grows or shrinks around the pointer,
# so with TargetDpi the grab point's offset is scaled to that DPI.
function Move-ByCaption([IntPtr]$Window, [int]$Left, [int]$Top, [int]$TargetDpi = 0) {
    $frame = [ArcForgeMonitors]::Frame($Window)
    $start = Get-CaptionPoint $Window
    $ratio = if ($TargetDpi) { $TargetDpi / [double][ArcForgeMonitors]::Dpi($Window) } else { 1.0 }
    $endX = $Left + [int][math]::Ceiling(($start[0] - $frame[0]) * $ratio)
    $endY = $Top + [int][math]::Ceiling(($start[1] - $frame[1]) * $ratio)
    $samples = [ArcForgeMonitors]::Drag($Window, $start[0], $start[1], $endX, $endY, 40)
    Start-Sleep -Milliseconds 300
    $dpis = @($samples | ForEach-Object { $_['dpi'] })
    $changes = 0
    for ($i = 1; $i -lt $dpis.Count; $i++) { if ($dpis[$i] -ne $dpis[$i - 1]) { $changes++ } }
    $during = @($samples | Where-Object { -not $_.ContainsKey('after_release') })
    $after = @($samples | Where-Object { $_.ContainsKey('after_release') })
    [ordered]@{ from = $start; to = @($endX, $endY); frame_before = $frame; dpi_changes = $changes; dpis = @($dpis | Select-Object -Unique)
        frame_sizes_during_drag = @($during | ForEach-Object { "$($_['frame'][2])x$($_['frame'][3])" } | Select-Object -Unique)
        changes_after_release = $after; frame_after = [ArcForgeMonitors]::Frame($Window); samples = $during }
}

function Get-RowState([IntPtr]$Window) {
    $rows = @(Get-Rows $Window | Sort-Object { $_.Current.BoundingRectangle.Y })
    $selected = @($rows | Where-Object { (Describe-Element $_).selected } | ForEach-Object { $_.Current.Name })
    # The list exposes only the rows on screen. The Inspector's title and
    # the path bar name the selected entry wherever its row is: count the
    # report names shown outside the rows.
    $outside = [System.Collections.Generic.List[string]]::new()
    foreach ($name in @(Find-NamesContaining $Window ' with a long name.txt')) {
        if ($name -match '^Report number \d+ with a long name\.txt$') { $outside.Add($name) }
    }
    foreach ($row in $rows) { $null = $outside.Remove($row.Current.Name) }
    $list = Find-ArchiveContents $Window
    $listTop = if ($list) { $list.Current.BoundingRectangle.Y } else { 0 }
    $first = @($rows | Where-Object { $_.Current.BoundingRectangle.Y -ge $listTop - 1 } | Select-Object -First 1)
    [ordered]@{
        selected = $selected
        named_outside_list = @($outside | Sort-Object -Unique)
        first_visible = if ($first.Count) { $first[0].Current.Name } else { $null }
        visible_rows = $rows.Count
        row_height_pixels = if ($rows.Count -gt 1) { [math]::Round($rows[1].Current.BoundingRectangle.Y - $rows[0].Current.BoundingRectangle.Y, 1) } else { $null }
    }
}

# The selected row when it is on screen; otherwise the Inspector's title.
# A row cut off at the edge of the list can also be named outside it.
function Test-Report2Selected($Rows) {
    if ($Rows.selected.Count) { return ($Rows.selected -join '|') -ceq 'Report number 2 with a long name.txt' }
    $Rows.named_outside_list -ccontains 'Report number 2 with a long name.txt'
}

function Find-NewWindow([int[]]$Known, [string]$Description) {
    Wait-For $Description {
        $found = @([ArcForgeMonitors]::Windows($app.Id) | Where-Object {
            $_['class'] -ne '#32768' -and $_['class'] -ne 'tooltips_class32' -and $Known -notcontains $_['handle'] -and $_['title']
        })
        if ($found.Count -ge 1) { [IntPtr]$found[0]['handle'] }
    } 15
}

function Start-ArcForge {
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-For 'the ArcForge window in the foreground' {
        $handle = [ArcForgeDesktop]::Find($process.Id, 'ArcForge', $false)
        if ($handle -ne [IntPtr]::Zero) {
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $handle) { [void][ArcForgeDesktop]::SetForegroundWindow($handle) }
            if ([ArcForgeDesktop]::GetForegroundWindow() -eq $handle) { $handle }
        }
    } 30
    Start-Sleep -Seconds 2
    @($process, $window)
}

# Expand Documents with the keyboard and select its first report.
function Select-Report([IntPtr]$Window) {
    $null = Select-ArchiveRow $app.Id 'Documents'
    if (-not (Find-Row $Window 'Report number 1 with a long name.txt')) {
        Send-Chord $app.Id 'Right'
        $null = Wait-For 'Documents expanded' { Find-Row $Window 'Report number 1 with a long name.txt' }
    }
    $null = Select-ArchiveRow $app.Id 'Report number 1 with a long name.txt'
    $null = Wait-For 'the first report selected' { Test-Selected $Window 'Report number 1 with a long name.txt' }
}

# Windows 11 shows "Choose privacy settings for your device" at the first
# sign-in of the runner's account, over the desktop and in front of every
# window. Close that screen and turn it off for the rest of the job.
function Close-PrivacyExperience {
    $hosts = @('WWAHost', 'CloudExperienceHostBroker', 'UserOOBEBroker', 'CloudExperienceHost')
    $foreground = [ArcForgeDesktop]::GetForegroundWindow()
    $owner = Get-Process -Id ([ArcForgeDesktop]::ProcessOf($foreground)) -ErrorAction SilentlyContinue
    $before = [ordered]@{ title = [ArcForgeDesktop]::Title($foreground); class = [ArcForgeDesktop]::ClassOf($foreground)
        process = if ($owner) { $owner.ProcessName } else { $null } }
    $closed = @(Get-Process -Name $hosts -ErrorAction SilentlyContinue | ForEach-Object {
        $entry = [ordered]@{ process = $_.ProcessName; id = $_.Id; title = $_.MainWindowTitle }
        try { $_.Kill(); $null = $_.WaitForExit(5000) } catch { $entry.error = $_.Exception.Message }
        $entry
    })
    $policy = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\OOBE'
    $null = New-Item -Path $policy -Force
    $null = New-ItemProperty -Path $policy -Name DisablePrivacyExperience -PropertyType DWord -Value 1 -Force
    # The image also starts a console that offers to install WSL, and Start
    # opens once the privacy screen is gone. Escape closes Start.
    $closed += @(Get-Process -Name 'wsl' -ErrorAction SilentlyContinue | ForEach-Object {
        $entry = [ordered]@{ process = $_.ProcessName; id = $_.Id; title = $_.MainWindowTitle }
        try { $_.Kill($true); $null = $_.WaitForExit(5000) } catch { $entry.error = $_.Exception.Message }
        $entry
    })
    Start-Sleep -Seconds 2
    $escapes = 0
    for ($i = 0; $i -lt 3; $i++) {
        $owner = Get-Process -Id ([ArcForgeDesktop]::ProcessOf([ArcForgeDesktop]::GetForegroundWindow())) -ErrorAction SilentlyContinue
        if (-not $owner -or @('StartMenuExperienceHost', 'SearchHost', 'ShellExperienceHost') -notcontains $owner.ProcessName) { break }
        [ArcForgeDesktop]::Chord(0, 0x1B, [uint16[]]@())
        $escapes++
        Start-Sleep -Milliseconds 700
    }
    $foreground = [ArcForgeDesktop]::GetForegroundWindow()
    [ordered]@{ foreground_before = $before; closed = $closed; escapes = $escapes
        foreground_after = [ordered]@{ title = [ArcForgeDesktop]::Title($foreground); class = [ArcForgeDesktop]::ClassOf($foreground) } }
}

# The caption buttons of a standard window of this process on the monitor
# at a point: the size other applications' title bars have there.
function Get-ReferenceCaption([int]$X, [int]$Y) {
    # A plain Win32 window that scales per monitor, as a standard desktop
    # app's window does. A WinForms form stayed at 96 DPI on the 150% monitor.
    $reference = [ArcForgeMonitors]::ReferenceWindow($X, $Y)
    if ($reference -eq [IntPtr]::Zero) { return [ordered]@{ error = 'The reference window was not created.' } }
    try {
        for ($i = 0; $i -lt 10; $i++) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 50 }
        [ordered]@{ dpi = [ArcForgeMonitors]::Dpi($reference); awareness = [ArcForgeMonitors]::Awareness($reference)
            caption_buttons = [ArcForgeMonitors]::CaptionButtons($reference); monitor = Get-Scale ([ArcForgeMonitors]::MonitorOf($reference)) }
    } finally { $null = [ArcForgeMonitors]::DestroyWindow($reference) }
}

function Compare-Caption([IntPtr]$Window, [string]$Step) {
    $monitor = if ([ArcForgeMonitors]::MonitorOf($Window) -eq $second.device) { $second } else { $primary }
    $reference = Get-ReferenceCaption ($monitor.bounds[0] + 200) ($monitor.bounds[1] + 200)
    $own = [ArcForgeMonitors]::CaptionButtons($Window)
    if ($reference.dpi -ne [ArcForgeMonitors]::Dpi($Window)) {
        Add-Problem "${Step}: the reference window has $($reference.dpi) DPI and ArcForge's window $([ArcForgeMonitors]::Dpi($Window)); the captions were not compared."
    } elseif ($reference.caption_buttons.Count -and $own.Count -and
        ([math]::Abs($reference.caption_buttons[3] - $own[3]) -gt 1 -or [math]::Abs($reference.caption_buttons[2] - $own[2]) -gt 2)) {
        Add-Problem "${Step}: the caption buttons are $($own[2]) x $($own[3]) pixels; a standard window there has $($reference.caption_buttons[2]) x $($reference.caption_buttons[3])."
    }
    Focus-Window $Window
    [ordered]@{ arcforge = $own; standard_window = $reference }
}

# The command strip keeps the headings behind F10 while it is visible.
function Show-MenuHeadings([IntPtr]$Window) {
    $type = [System.Windows.Automation.ControlType]::Button
    if (-not (Find-Typed $Window 'Edit' $type)) {
        Send-Chord $app.Id 'F10'
        $null = Wait-For 'Edit beside File after F10' {
            (Find-Typed $Window 'File' $type) -and (Find-Typed $Window 'Edit' $type)
        } 5
    }
}

function Measure-FileHeading([IntPtr]$Window) {
    Show-MenuHeadings $Window
    $heading = Get-FileHeading $Window
    Send-Chord $app.Id 'Escape'
    $heading
}

# The File heading of ArcForge's menu bar in the title bar, from UI Automation.
function Get-FileHeading([IntPtr]$Window) {
    $heading = Find-Typed $Window 'File' ([System.Windows.Automation.ControlType]::Button)
    if (-not $heading) { $heading = Find-Typed $Window 'File' ([System.Windows.Automation.ControlType]::MenuItem) }
    if ($heading) {
        $box = $heading.Current.BoundingRectangle
        @([int]$box.X, [int]$box.Y, [int]$box.Width, [int]$box.Height)
    } else { [ArcForgeMonitors]::MenuBar($Window, 1) }
}

# Type the archive path into the Open dialog. On the Windows 11 image a
# console or sign-in screen can still take the foreground; close it, bring
# the dialog back and type again.
function Enter-OpenPath([int]$AppId, [IntPtr]$Dialog, [string]$Path) {
    for ($attempt = 1; ; $attempt++) {
        try { return Enter-DialogPath $AppId $Path }
        catch {
            if ($attempt -ge 3) { throw }
            $report.open_retries.Add([ordered]@{ error = "$_"; cleanup = Close-PrivacyExperience })
            Focus-Window $Dialog
        }
    }
}

function Focus-Window([IntPtr]$Window) {
    $null = Wait-For 'the window in the foreground' {
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $Window) { [void][ArcForgeDesktop]::SetForegroundWindow($Window) }
        [ArcForgeDesktop]::GetForegroundWindow() -eq $Window
    } 5
}

# The Windows 11 ARM64 image starts a console that offers to install WSL
# at sign-in, and again later; it takes the foreground. Close it whenever
# it appears while the replay runs.
$wslWatch = Start-ThreadJob -ScriptBlock {
    while ($true) { Get-Process -Name 'wsl' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 500 }
}

try {
    $report.desktop_before = Save-Desktop '00-desktop'
    $report.privacy_experience = Close-PrivacyExperience
    $report.drag_full_windows_before = [ArcForgeMonitors]::DragFullWindows()
    if (-not $report.drag_full_windows_before) { [ArcForgeMonitors]::SetDragFullWindows($true) }
    $report.drag_full_windows = [ArcForgeMonitors]::DragFullWindows()
    $report.desktop_ready = Save-Desktop '00-desktop-ready'
    if ($CaptionMenus) {
        # Use a narrow client and actual UI Automation bounds on each display.
        Set-Content -LiteralPath (Join-Path $settings 'settings.json') -Value `
            '{"appearance":"light","window":{"width":640,"height":520}}'
        $started = Start-ArcForge
        $app = $started[0]
        $workspace = $started[1]
        foreach ($step in @('primary', 'second', 'edge', 'back')) {
            $report.stage = "Switch menus on $step"
            $where = if ($step -in @('primary', 'back')) { 'primary' } else { 'second' }
            $monitor = if ($where -eq 'primary') { $primary } else { $second }
            $dpi = if ($where -eq 'primary') { 96 } else { 144 }
            $area = $monitor.work_area
            $top = if ($step -eq 'edge') { $area[1] + $area[3] - 110 } else { $area[1] + 50 }
            Focus-Window $workspace
            $null = Move-ByCaption $workspace ($area[0] + 40) $top $dpi
            Expect-Dpi $workspace $where $step
            Show-MenuHeadings $workspace
            $file = Get-FileHeading $workspace
            $edit = (Find-Typed $workspace 'Edit' ([System.Windows.Automation.ControlType]::Button)).Current.BoundingRectangle
            if (-not $edit.Width) { throw 'Edit is missing from the title bar.' }
            $x = [int]($edit.Right + 4)
            $y = [int]($edit.Bottom + 9 * $dpi / 96)
            $samples = [Collections.Generic.List[object]]::new()
            if ($step -ne 'edge') { $toolbar = [ArcForgeMonitors]::Toolbar($x, $y, $dpi) }
            [ArcForgeDesktop]::ClickAt($workspace, [int]($file[0] + $file[2]/2), [int]($file[1] + $file[3]/2))
            $null = Wait-For 'File commands' { [ArcForgeDesktop]::PopupContains($app.Id, 'Open archive') } 5
            if ($step -eq 'edge') {
                [ArcForgeDesktop]::MovePointer([int]($edit.Left + $edit.Width/2), [int]($edit.Top + $edit.Height/2))
            } else {
                foreach ($toEdit in @($true, $false, $true)) {
                    if ($toEdit) {
                        $toX = [int]($edit.Left + $edit.Width/2)
                        $toY = [int]($edit.Top + $edit.Height/2)
                        $label = 'Undo'
                    } else {
                        $toX = [int]($file[0] + $file[2]/2)
                        $toY = [int]($file[1] + $file[3]/2)
                        $label = 'Open archive'
                    }
                    $gap, $count, $ms = [ArcForgeMonitors]::SwitchMenu($x, $y, $dpi, $toolbar, $toX, $toY)
                    $samples.Add(@{ exposed_frames = $gap; samples = $count; elapsed_ms = $ms })
                    $null = Wait-For $label { [ArcForgeDesktop]::PopupContains($app.Id, $label) } 5
                }
            }
            $popup = Wait-For 'Edit commands' {
                $menus = [ArcForgeMonitors]::Popups($app.Id)
                if ($menus.Count -eq 1 -and [ArcForgeDesktop]::PopupContains($app.Id, 'Undo')) { $menus[0] }
            } 5
            $box = $popup['bounds']
            if ($popup['dpi'] -ne $dpi -or $popup['monitor'] -ne $monitor.device -or
                $box[0] -lt $area[0] -or $box[1] -lt $area[1] -or
                $box[0] + $box[2] -gt $area[0] + $area[2] -or $box[1] + $box[3] -gt $area[1] + $area[3]) {
                Add-Problem "Edit at $step has the wrong scale or falls outside the work area."
            }
            $shot = if ($step -ne 'edge') { Save-Window $workspace "edit-$step" }
            Add-Step $step ([ordered]@{ window = Describe-Window $workspace; popup = $popup; frame = $shot; switches = $samples })
            Send-Chord $app.Id 'Escape'
            $null = Wait-For 'Edit to close' { [ArcForgeDesktop]::Popups($app.Id).Count -eq 0 } 5
        }
        if ($report.problems.Count) { throw ($report.problems -join ' ') }
        $report.status = 'passed'
        return
    }
    if ($DesktopOnly) {
        $started = Start-ArcForge
        $app = $started[0]
        $workspace = $started[1]
        Add-Step 'start' ([ordered]@{ window = Describe-Window $workspace; frame = Save-Window $workspace '01-start' })
        $report.desktop_after_start = Save-Desktop '02-desktop-with-arcforge'
        $report.status = 'desktop-only'
        return
    }

    # The issue's fixture, plus 30 short entries at the top level so that the
    # list has something to scroll at the window sizes of the replay.
    $report.stage = 'fixture'
    $root = Join-Path $HOME 'Desktop\monitor-test'
    New-Item -ItemType Directory -Force "$root\files\Documents" | Out-Null
    1..8 | ForEach-Object { "Entry $_" | Set-Content "$root\files\Documents\Report number $_ with a long name.txt" }
    1..30 | ForEach-Object { "Note $_" | Set-Content ("$root\files\Note {0:D2}.txt" -f $_) }
    $archive = "$root\Monitor test archive with a long name.zip"
    Compress-Archive -Path "$root\files\*" -DestinationPath $archive -Force
    $archiveHash = (Get-FileHash -LiteralPath $archive).Hash
    $report.fixture = [ordered]@{ name = [IO.Path]::GetFileName($archive); entries = 39; sha256 = $archiveHash.ToLowerInvariant() }

    # 1. Start on the 100% monitor and open the archive with Ctrl+O.
    $report.stage = '1 start and open'
    $started = Start-ArcForge
    $app = $started[0]
    $workspace = $started[1]
    $atStart = Describe-Window $workspace
    if ($atStart.monitor -ne 'primary') { Add-Problem "1: ArcForge started on the $($atStart.monitor) monitor." }
    Send-Chord $app.Id 'Ctrl+O'
    $dialog = Wait-For 'the Open archive dialog' {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        if ([ArcForgeDesktop]::ProcessOf($foreground) -eq $app.Id -and [ArcForgeDesktop]::ClassOf($foreground) -eq '#32770') { $foreground }
    }
    $dialogState = [ordered]@{ title = [ArcForgeDesktop]::Title($dialog); dpi = [ArcForgeMonitors]::Dpi($dialog)
        monitor = Get-Scale ([ArcForgeMonitors]::MonitorOf($dialog)) }
    $entered = Enter-OpenPath $app.Id $dialog $archive
    Send-Chord $app.Id 'Enter'
    $title = 'Monitor test archive with a long name.zip'
    $null = Wait-For 'the opened archive' { (Find-Row $workspace 'Documents') -and [ArcForgeDesktop]::Title($workspace).Contains($title) } 20
    Add-Step '1 start on the 100% monitor and open with Ctrl+O' ([ordered]@{ window = $atStart; dialog = $dialogState; path = $entered.value })

    # 2. Expand Documents, select a text entry, show the Inspector.
    $report.stage = '2 select a text entry'
    Focus-Window $workspace
    Select-Report $workspace
    # A fresh profile shows the Inspector; the capture shows its Preview.
    Start-Sleep -Milliseconds 800
    $preview = @(Find-NamesContaining $workspace 'Entry 1')
    $rowsOn100 = Get-RowState $workspace
    Add-Step '2 expand, select, Inspector' ([ordered]@{ rows = $rowsOn100; preview_text_found = $preview.Count -gt 0 })

    # 3. Capture on the 100% monitor.
    $report.stage = '3 capture on 100%'
    Expect-Dpi $workspace 'primary' '3'
    $heading100 = Measure-FileHeading $workspace
    Add-Step '3 window on the 100% monitor' ([ordered]@{ window = Describe-Window $workspace; caption = Compare-Caption $workspace '3'
        file_heading = $heading100; rows = Get-RowState $workspace; frame = Save-Window $workspace '03-main-on-100' })

    # 4. Drag the window by its title bar completely onto the 150% monitor.
    $report.stage = '4 drag to 150%'
    $move = Move-ByCaption $workspace ($second.bounds[0] + 60) ($second.bounds[1] + 40) 144
    Expect-Dpi $workspace 'second' '4'
    $settled = @(1..6 | ForEach-Object { Start-Sleep -Milliseconds 400; "$(([ArcForgeMonitors]::Frame($workspace))[2])x$(([ArcForgeMonitors]::Frame($workspace))[3])" })
    if ($move.dpi_changes -ne 1) { Add-Problem "4: the DPI changed $($move.dpi_changes) times during and after the drag." }
    $dropped = Describe-Window $workspace
    # The window fits on the 150% monitor unless it is wider than it; a
    # window that does not fit is made smaller, where it is.
    $fits = $move.frame_after[2] -le ($second.bounds[2] - 60)
    if ($fits -and $dropped.on_primary_pixels -gt 0) { Add-Problem "4: after the drop, $($dropped.on_primary_pixels) pixels of the window are on the 100% monitor; the drag ended with the window clear of it." }
    if (@($settled | Select-Object -Unique).Count -ne 1) { Add-Problem "4: the window size kept changing after the drop: $($settled -join ', ')." }
    Add-Step '4 drag by the title bar onto the 150% monitor' ([ordered]@{ drag = $move; sizes_after_drop = $settled; window = $dropped; fits_on_150 = $fits })

    # 5. Capture on the 150% monitor.
    $report.stage = '5 capture on 150%'
    $rowsOn150 = Get-RowState $workspace
    $heading150 = Measure-FileHeading $workspace
    if ($heading100.Count -eq 4 -and $heading150.Count -eq 4 -and [math]::Abs($heading150[3] - $heading100[3] * 1.5) -gt 2) {
        Add-Problem "5: the File heading is $($heading150[3]) pixels high at 150% and $($heading100[3]) at 100%."
    }
    if ($rowsOn100.row_height_pixels -and $rowsOn150.row_height_pixels -and
        [math]::Abs($rowsOn150.row_height_pixels - $rowsOn100.row_height_pixels * 1.5) -gt 2) {
        Add-Problem "5: rows are $($rowsOn150.row_height_pixels) pixels apart at 150% and $($rowsOn100.row_height_pixels) at 100%."
    }
    Add-Step '5 window on the 150% monitor' ([ordered]@{ window = Describe-Window $workspace; caption = Compare-Caption $workspace '5'
        file_heading = $heading150; rows = $rowsOn150; frame = Save-Window $workspace '05-main-on-150' })

    # 6. Resize narrower and wider, select another row, scroll, File menu.
    $report.stage = '6 resize, select, scroll, menu'
    $before = Describe-Window $workspace
    $edge = Get-RightEdgePoint $workspace
    $narrow = [ArcForgeMonitors]::Drag($workspace, $edge[0], $edge[1], $edge[0] - 300, $edge[1], 20)
    Start-Sleep -Milliseconds 800
    $narrowed = Describe-Window $workspace
    $narrowFrame = Save-Window $workspace '06a-main-narrower-on-150'
    $edge = Get-RightEdgePoint $workspace
    $wide = [ArcForgeMonitors]::Drag($workspace, $edge[0], $edge[1], $edge[0] + 300, $edge[1], 20)
    Start-Sleep -Milliseconds 800
    $widened = Describe-Window $workspace
    Focus-Window $workspace
    Send-Chord $app.Id 'Down'
    $null = Wait-For 'the second report selected' { Test-Selected $workspace 'Report number 2 with a long name.txt' }
    $list = Find-ArchiveContents $workspace
    $box = $list.Current.BoundingRectangle
    $beforeScroll = Get-RowState $workspace
    [ArcForgeMonitors]::Wheel([int]($box.X + $box.Width / 2), [int]($box.Y + $box.Height / 2), -3)
    Start-Sleep -Milliseconds 800
    $afterScroll = Get-RowState $workspace
    if ($afterScroll.first_visible -ceq $beforeScroll.first_visible) { Add-Problem '6: the list did not scroll with the wheel.' }
    # Resize once more with the list scrolled and the selection made.
    $edge = Get-RightEdgePoint $workspace
    $null = [ArcForgeMonitors]::Drag($workspace, $edge[0], $edge[1], $edge[0] - 120, $edge[1], 10)
    Start-Sleep -Milliseconds 600
    $edge = Get-RightEdgePoint $workspace
    $null = [ArcForgeMonitors]::Drag($workspace, $edge[0], $edge[1], $edge[0] + 120, $edge[1], 10)
    Start-Sleep -Milliseconds 800
    $afterResize = Get-RowState $workspace
    if ($afterResize.first_visible -cne $afterScroll.first_visible) { Add-Problem "6: the scroll position changed on resize: $($afterScroll.first_visible) to $($afterResize.first_visible)." }
    if (-not (Test-Report2Selected $afterResize)) { Add-Problem "6: the selection changed on resize: $($afterResize.selected -join ', ') $($afterResize.named_outside_list -join ', ')." }
    Focus-Window $workspace
    Send-Chord $app.Id 'Alt+F'
    $popup = Wait-For 'the File menu' {
        $open = [ArcForgeMonitors]::Popups($app.Id)
        if ($open.Count -and [ArcForgeDesktop]::PopupContains($app.Id, 'Open archive')) { $open[0] }
    } 5
    $fileItem = Get-FileHeading $workspace
    $menuFrame = Save-Window $workspace '06b-file-menu-on-150'
    $menuGap = @(($popup['bounds'][0] - $fileItem[0]), ($popup['bounds'][1] - ($fileItem[1] + $fileItem[3])))
    $headingMonitor = Get-Scale ([ArcForgeMonitors]::MonitorAt($fileItem[0] + [int]($fileItem[2] / 2), $fileItem[1] + [int]($fileItem[3] / 2)))
    $menuDpi = if ($headingMonitor -eq 'second') { 144 } else { 96 }
    if ($popup['dpi'] -ne $menuDpi -or (Get-Scale $popup['monitor']) -ne $headingMonitor) { Add-Problem "6: the File menu opened at $($popup['dpi']) DPI on the $(Get-Scale $popup['monitor']) monitor; its caption is on the $headingMonitor monitor." }
    # A menu taller than the room below its caption is moved up to fit the
    # monitor, with scroll arrows, as every Win32 menu is.
    $menuMonitor = if ($headingMonitor -eq 'second') { $second } else { $primary }
    $clamped = ($popup['bounds'][1] + $popup['bounds'][3]) -ge ($menuMonitor.bounds[1] + $menuMonitor.bounds[3] - 80)
    if ([math]::Abs($menuGap[0]) -gt 12 -or ([math]::Abs($menuGap[1]) -gt 12 -and -not $clamped)) { Add-Problem "6: the File menu opened $($menuGap -join ', ') pixels away from its caption." }
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'the File menu closed' { [ArcForgeDesktop]::Popups($app.Id).Count -eq 0 } 5
    Send-Chord $app.Id 'Escape'
    $afterMenu = Get-RowState $workspace
    Add-Step '6 resize, select another row, scroll, File menu' ([ordered]@{
        before = $before; narrow_drag_samples = $narrow.Count; narrowed = $narrowed; narrowed_frame = $narrowFrame; widened = $widened
        rows_before_scroll = $beforeScroll; rows_after_scroll = $afterScroll; rows_after_resize = $afterResize; rows_after_menu = $afterMenu
        file_menu = [ordered]@{ caption = $fileItem; caption_monitor = $headingMonitor; popup = $popup; offset_from_caption = $menuGap; moved_up_to_fit = $clamped; frame = $menuFrame }
        menu_bar_height = if ($widened.menu_bar.Count) { $widened.menu_bar[3] } else { $null }
        system_menu_height_at_144 = [ArcForgeMonitors]::MetricForDpi(15, 144)
    })

    # 7. Win+Shift+Left moves the window back to the 100% monitor.
    $report.stage = '7 keyboard move to 100%'
    Focus-Window $workspace
    $beforeKey = Describe-Window $workspace
    Send-Chord $app.Id 'Win+Shift+Left'
    $keyMove = [ArcForgeMonitors]::Watch($workspace, 1500)
    Expect-Dpi $workspace 'primary' '7'
    Start-Sleep -Milliseconds 300
    $rowsBack = Get-RowState $workspace
    if (-not (Test-Report2Selected $rowsBack)) { Add-Problem "7: the selection changed: $($rowsBack.selected -join ', ') $($rowsBack.named_outside_list -join ', ')." }
    if ($rowsBack.first_visible -cne $afterScroll.first_visible) { Add-Problem "7: the scroll position changed: $($rowsBack.first_visible)." }
    Add-Step '7 Win+Shift+Left back to the 100% monitor' ([ordered]@{ before = $beforeKey; changes = $keyMove; window = Describe-Window $workspace; rows = $rowsBack
        caption = Compare-Caption $workspace '7'; file_heading = Measure-FileHeading $workspace; frame = Save-Window $workspace '07-main-back-on-100' })

    # 8. Straddle both monitors.
    $report.stage = '8 straddle'
    # Release the pointer 300 pixels inside the 150% monitor and well below
    # the top of the screen. Near an edge between monitors or at the top,
    # Snap would fit the window into half or a quarter of one monitor. Most
    # of the window, grown to 150% around the pointer, is then on the 150%
    # monitor and the rest on the 100% one.
    $frame = [ArcForgeMonitors]::Frame($workspace)
    $grab = Get-CaptionPoint $workspace
    $left = $second.bounds[0] + 300 - [int][math]::Ceiling(($grab[0] - $frame[0]) * 1.5)
    $straddle = Move-ByCaption $workspace $left ($primary.bounds[1] + 200) 144
    Start-Sleep -Milliseconds 800
    $straddled = Describe-Window $workspace
    if ($straddled.on_primary_pixels -eq 0 -or $straddled.on_second_pixels -eq 0) {
        Add-Problem "8: the window is not on both monitors after the drop: $($straddled.frame -join ' ')."
    }
    $majority = if ($straddled.on_second_pixels -gt $straddled.on_primary_pixels) { 'second' } else { 'primary' }
    if ($straddled.monitor -ne $majority) { Add-Problem "8: the window follows the $($straddled.monitor) monitor, but most of it is on the $majority monitor." }
    if (($majority -eq 'second' -and $straddled.dpi -ne 144) -or ($majority -eq 'primary' -and $straddled.dpi -ne 96)) {
        Add-Problem "8: the straddling window has $($straddled.dpi) DPI."
    }
    Add-Step '8 straddle both monitors' ([ordered]@{ drag = $straddle; window = $straddled; majority = $majority
        frame = Save-Window $workspace '08-main-straddling'; desktop = Save-Desktop '08-desktop-straddling' })

    # 9. Close on the 150% monitor and start again.
    $report.stage = '9 restart'
    $null = Move-ByCaption $workspace ($second.bounds[0] + 60) ($second.bounds[1] + 40) 144
    Expect-Dpi $workspace 'second' '9'
    $beforeClose = Describe-Window $workspace
    Focus-Window $workspace
    Send-Chord $app.Id 'Alt+F4'
    if (-not $app.WaitForExit(15000)) { Add-Problem '9: ArcForge did not close with Alt+F4.' }
    $started = Start-ArcForge
    $app = $started[0]
    $workspace = $started[1]
    $restarted = Describe-Window $workspace
    $expected = if ($restarted.monitor -eq 'second') { 144 } else { 96 }
    if ($restarted.dpi -ne $expected) { Add-Problem "9: the restarted window has $($restarted.dpi) DPI on the $($restarted.monitor) monitor." }
    Add-Step '9 close on the 150% monitor and start again' ([ordered]@{ before_close = $beforeClose; restarted = $restarted
        frame = Save-Window $workspace '09-main-after-restart'; desktop = Save-Desktop '09-desktop-after-restart' })

    # 10. Settings and the detached Preview window.
    $report.stage = '10 secondary windows'
    if ($restarted.monitor -ne 'primary') {
        Focus-Window $workspace
        Send-Chord $app.Id 'Win+Shift+Left'
        Expect-Dpi $workspace 'primary' '10'
    }
    Focus-Window $workspace
    $report.reopened_archive_at_start = [ArcForgeDesktop]::Title($workspace).Contains($title)
    if (-not $report.reopened_archive_at_start) {
        Send-Chord $app.Id 'Ctrl+O'
        $reopen = Wait-For 'the Open archive dialog' {
            $foreground = [ArcForgeDesktop]::GetForegroundWindow()
            if ([ArcForgeDesktop]::ProcessOf($foreground) -eq $app.Id -and [ArcForgeDesktop]::ClassOf($foreground) -eq '#32770') { $foreground }
        }
        $null = Enter-OpenPath $app.Id $reopen $archive
        Send-Chord $app.Id 'Enter'
    }
    $null = Wait-For 'the archive' { (Find-Row $workspace 'Documents') -and [ArcForgeDesktop]::Title($workspace).Contains($title) } 20

    $secondary = [ordered]@{}
    foreach ($kind in @('settings', 'preview')) {
        Focus-Window $workspace
        $known = @([ArcForgeMonitors]::Windows($app.Id) | ForEach-Object { $_['handle'] })
        if ($kind -eq 'settings') {
            Send-Chord $app.Id 'Ctrl+Comma'
        } else {
            Select-Report $workspace
            Send-Chord $app.Id 'Space'
        }
        $window = if ($kind -eq 'settings') {
            $null = Wait-For 'Settings in the archive window' { Find-Named $workspace 'Back to archive' }
            $workspace
        } else { Find-NewWindow $known "the $kind window" }
        Focus-Window $window
        Start-Sleep -Milliseconds 800
        $first = Describe-Window $window
        $firstFrame = Save-Window $window "10-$kind-1-start"
        $drag = Move-ByCaption $window ($second.bounds[0] + 80) ($second.bounds[1] + 60) 144
        Expect-Dpi $window 'second' "10 $kind"
        $on150 = Describe-Window $window
        $frame150 = Save-Window $window "10-$kind-2-on-150"
        Focus-Window $window
        Send-Chord $app.Id 'Win+Shift+Left'
        $keyChanges = [ArcForgeMonitors]::Watch($window, 1500)
        Expect-Dpi $window 'primary' "10 $kind"
        Start-Sleep -Milliseconds 300
        $back = Describe-Window $window
        $frameBack = Save-Window $window "10-$kind-3-back-on-100"
        $secondary[$kind] = [ordered]@{ start = $first; start_frame = $firstFrame; drag = $drag; on_150 = $on150; on_150_frame = $frame150
            key_changes = $keyChanges; back = $back; back_frame = $frameBack }
        Focus-Window $window
        if ($kind -eq 'settings') {
            Send-Chord $app.Id 'Escape'
            $null = Wait-For 'return to archive rows' { Find-Row $workspace 'Documents' }
        } else {
            Send-Chord $app.Id 'Alt+F4'
            $null = Wait-For 'the preview window closed' { -not (@([ArcForgeMonitors]::Windows($app.Id) | Where-Object { $_['handle'] -eq $window.ToInt64() }).Count) } 10
        }
    }
    Add-Step '10 Settings and the Preview window' $secondary

    if ((Get-FileHash -LiteralPath $archive).Hash -cne $archiveHash) { Add-Problem 'The test archive changed during the replay.' }
    $report.stage = 'done'
    $report.status = if ($report.problems.Count) { 'problems' } else { 'passed' }
} catch {
    $report.reason = "$($_.Exception.Message) at $($_.InvocationInfo.ScriptLineNumber)"
    try { $report.failure_desktop = Save-Desktop 'failure-desktop' } catch { }
    throw
} finally {
    Stop-Job $wslWatch -ErrorAction SilentlyContinue
    Remove-Job $wslWatch -Force -ErrorAction SilentlyContinue
    if ($app -and -not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
    $report | ConvertTo-Json -Depth 7 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
}

# Save the full report even when an observation failed. A completed
# gesture alone cannot establish that the window followed the pointer.
if ($report.status -ne 'passed' -or $report.steps.Count -ne 10) {
    throw "Monitor replay failed. See replay.json. $($report.problems -join ' ')"
}
