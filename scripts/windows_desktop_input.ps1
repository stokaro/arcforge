# Shared keyboard input and observation for the Windows desktop replays.
# Dot-source it from a check script that runs on a disposable hosted desktop.
# Input uses SendInput keyboard and pointer events. UI Automation and Win32 queries
# observe the result; they never press a control.

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

Add-Type -AssemblyName System.Drawing.Common
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName WindowsBase
$script:DesktopFramework = @(
    [System.Drawing.Bitmap].Assembly.Location
) + @(Get-ChildItem -LiteralPath ([IO.Path]::GetDirectoryName([System.Drawing.Bitmap].Assembly.Location)) `
    -Filter 'System.Private.Windows.*.dll' | ForEach-Object FullName)
$script:DesktopFrameworkNames = @($script:DesktopFramework | ForEach-Object { [IO.Path]::GetFileName($_) })
$script:DesktopReferences = @(Get-ChildItem -LiteralPath (Join-Path $PSHOME 'ref') -Filter '*.dll' |
    Where-Object { $script:DesktopFrameworkNames -notcontains $_.Name } | ForEach-Object FullName) + $script:DesktopFramework

Add-Type -ReferencedAssemblies @($script:DesktopReferences | Sort-Object -Unique) -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class ArcForgeDesktop
{
    [StructLayout(LayoutKind.Sequential)]
    struct HighContrast { public uint Size; public uint Flags; public IntPtr Scheme; }

    [DllImport("user32.dll", SetLastError = true)]
    static extern bool SystemParametersInfo(uint action, uint parameter, ref HighContrast value, uint update);

    public static bool HighContrastOn()
    {
        var value = new HighContrast { Size = (uint)Marshal.SizeOf<HighContrast>() };
        if (!SystemParametersInfo(0x0042, value.Size, ref value, 0))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SPI_GETHIGHCONTRAST");
        return (value.Flags & 1) != 0;
    }

    /// Turn high contrast on or off with the user's scheme, and tell
    /// every window.
    public static void SetHighContrast(bool on)
    {
        var value = new HighContrast { Size = (uint)Marshal.SizeOf<HighContrast>() };
        if (!SystemParametersInfo(0x0042, value.Size, ref value, 0))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SPI_GETHIGHCONTRAST");
        value.Flags = on ? value.Flags | 1u : value.Flags & ~1u;
        value.Scheme = IntPtr.Zero;
        if (!SystemParametersInfo(0x0043, value.Size, ref value, 0x0003))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SPI_SETHIGHCONTRAST");
    }

    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }

    [StructLayout(LayoutKind.Sequential)]
    struct MouseInput { public int X, Y; public uint Data, Flags, Time; public IntPtr Extra; }

    [StructLayout(LayoutKind.Sequential)]
    struct KeyboardInput { public ushort Key, Scan; public uint Flags, Time; public IntPtr Extra; }

    [StructLayout(LayoutKind.Explicit)]
    struct InputUnion
    {
        [FieldOffset(0)] public MouseInput Mouse;
        [FieldOffset(0)] public KeyboardInput Keyboard;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct Input { public uint Type; public InputUnion Data; }

    [StructLayout(LayoutKind.Sequential)]
    struct MenuBarInfo
    {
        public uint Size;
        public NativeRect Bounds;
        public IntPtr Menu, Popup;
        public uint Focus;
    }

    delegate bool WindowVisitor(IntPtr hwnd, IntPtr state);
    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint count, Input[] inputs, int size);
    [DllImport("user32.dll")] static extern bool EnumWindows(WindowVisitor visitor, IntPtr state);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder title, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder name, int size);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hwnd, uint command);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd, out NativeRect bounds);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out NativeRect bounds);
    [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")]
    static extern IntPtr GetWindowLongPtr(IntPtr hwnd, int index);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetWindowPos(IntPtr hwnd, IntPtr order, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] static extern IntPtr GetKeyboardLayout(uint thread);
    [DllImport("user32.dll")] static extern uint MapVirtualKeyEx(uint key, uint mapType, IntPtr layout);
    [DllImport("user32.dll")] static extern bool GetMenuBarInfo(IntPtr hwnd, int objectId, int item, ref MenuBarInfo info);
    [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr menu);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)] static extern int GetMenuStringW(IntPtr menu, uint position, StringBuilder label, int size, uint flags);
    [DllImport("user32.dll")] static extern uint GetMenuState(IntPtr menu, uint position, uint flags);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr LoadKeyboardLayout(string id, uint flags);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr hwnd, uint key, out NativeRect bounds, int length);
    [DllImport("dwmapi.dll")] static extern int DwmFlush();

    public static void SetNativeScale()
    {
        if (SetThreadDpiAwarenessContext(new IntPtr(-4)) == IntPtr.Zero)
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    public static uint ProcessOf(IntPtr hwnd)
    {
        GetWindowThreadProcessId(hwnd, out uint pid);
        return pid;
    }

    public static string Title(IntPtr hwnd)
    {
        var text = new StringBuilder(512);
        GetWindowText(hwnd, text, text.Capacity);
        return text.ToString();
    }

    public static string ClassOf(IntPtr hwnd)
    {
        var text = new StringBuilder(256);
        GetClassName(hwnd, text, text.Capacity);
        return text.ToString();
    }

    public static IntPtr Owner(IntPtr hwnd) { return GetWindow(hwnd, 4); }

    public static long ForegroundHandle() { return GetForegroundWindow().ToInt64(); }

    public static bool ForegroundIsProcess(int pid)
    {
        return ProcessOf(GetForegroundWindow()) == (uint)pid;
    }

    // A visible top-level window of the process whose title matches exactly,
    // or contains the text when exact is false.
    public static IntPtr Find(int pid, string title, bool exact)
    {
        IntPtr found = IntPtr.Zero;
        EnumWindows((hwnd, state) => {
            if (ProcessOf(hwnd) != (uint)pid || !IsWindowVisible(hwnd)) return true;
            string text = Title(hwnd);
            bool match = exact ? text == title : text.IndexOf(title, StringComparison.Ordinal) >= 0;
            if (!match) return true;
            found = hwnd;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    public static string[] Describe(int pid)
    {
        var lines = new List<string>();
        IntPtr foreground = GetForegroundWindow();
        EnumWindows((hwnd, state) => {
            if (ProcessOf(hwnd) != (uint)pid || !IsWindowVisible(hwnd)) return true;
            lines.Add(ClassOf(hwnd) + " | " + Title(hwnd) + " | owner=" + Owner(hwnd).ToInt64() +
                " | handle=" + hwnd.ToInt64() + (hwnd == foreground ? " | foreground" : ""));
            return true;
        }, IntPtr.Zero);
        return lines.ToArray();
    }

    // Close the visible top-level windows of a process, such as the
    // Narrator welcome or updates window, with WM_CLOSE. Returns their titles.
    public static string[] CloseWindowsOf(int pid)
    {
        var closed = new List<string>();
        EnumWindows((hwnd, state) => {
            // Untitled windows, such as Narrator's focus highlight, stay.
            if (ProcessOf(hwnd) != (uint)pid || !IsWindowVisible(hwnd) || Title(hwnd).Length == 0) return true;
            closed.Add(ClassOf(hwnd) + " | " + Title(hwnd));
            PostMessage(hwnd, 0x0010, IntPtr.Zero, IntPtr.Zero);
            return true;
        }, IntPtr.Zero);
        return closed.ToArray();
    }

    public static void Close(IntPtr hwnd) { PostMessage(hwnd, 0x0010, IntPtr.Zero, IntPtr.Zero); }

    // The Minimize command of the window, as its caption button sends it.
    public static void Minimize(IntPtr hwnd) { PostMessage(hwnd, 0x0112, new IntPtr(0xF020), IntPtr.Zero); }

    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hwnd);

    static IntPtr Layout(IntPtr hwnd)
    {
        return GetKeyboardLayout(GetWindowThreadProcessId(hwnd, out _));
    }

    public static long LayoutHandle(IntPtr hwnd) { return Layout(hwnd).ToInt64(); }

    // Ask the window's thread to switch to a keyboard layout, such as
    // 00020409 for United States-International.
    public static long RequestLayout(IntPtr hwnd, string id)
    {
        IntPtr layout = LoadKeyboardLayout(id, 1);
        if (layout == IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error(), "LoadKeyboardLayout " + id);
        PostMessage(hwnd, 0x0050, IntPtr.Zero, layout);
        return layout.ToInt64();
    }

    [DllImport("user32.dll")] static extern int GetKeyboardLayoutList(int count, IntPtr[] layouts);
    [DllImport("user32.dll", SetLastError = true)] static extern bool UnloadKeyboardLayout(IntPtr layout);

    // The keyboard layouts loaded for the session.
    public static string[] Layouts()
    {
        var layouts = new IntPtr[64];
        int count = GetKeyboardLayoutList(layouts.Length, layouts);
        var names = new List<string>();
        for (int i = 0; i < count; i++) names.Add(((uint)layouts[i].ToInt64()).ToString("X8"));
        return names.ToArray();
    }

    public static void ReturnToLayout(IntPtr hwnd, long layout) { PostMessage(hwnd, 0x0050, IntPtr.Zero, new IntPtr(layout)); }

    public static bool UnloadLayout(long layout) { return UnloadKeyboardLayout(new IntPtr(layout)); }

    static bool Extended(ushort key)
    {
        return (key >= 0x21 && key <= 0x28) || key == 0x2D || key == 0x2E || key == 0x5B || key == 0x5C;
    }

    static Input KeyEvent(ushort key, bool released, IntPtr layout)
    {
        uint scan = MapVirtualKeyEx(key, 4, layout);
        uint flags = Extended(key) || (scan & 0xFF00) != 0 ? 1u : 0u;
        if (released) flags |= 2;
        return new Input { Type = 1, Data = new InputUnion { Keyboard = new KeyboardInput {
            Key = key, Scan = (ushort)(scan & 0xFF), Flags = flags } } };
    }

    static void Send(Input[] inputs)
    {
        uint sent = SendInput((uint)inputs.Length, inputs, Marshal.SizeOf<Input>());
        if (sent != inputs.Length) throw new Win32Exception(Marshal.GetLastWin32Error(), "SendInput");
    }

    // Press one key with modifiers held, after checking that the expected
    // process owns the foreground window. Pass pid 0 to skip the check.
    public static void Chord(int pid, ushort key, ushort[] modifiers)
    {
        IntPtr foreground = GetForegroundWindow();
        if (pid != 0 && ProcessOf(foreground) != (uint)pid)
            throw new InvalidOperationException("The replayed application lost the foreground before a key press: " +
                ClassOf(foreground) + " | " + Title(foreground));
        IntPtr layout = Layout(foreground);
        foreach (var modifier in modifiers) { Send(new[] { KeyEvent(modifier, false, layout) }); Thread.Sleep(25); }
        try
        {
            Send(new[] { KeyEvent(key, false, layout) });
            Thread.Sleep(40);
            Send(new[] { KeyEvent(key, true, layout) });
        }
        finally
        {
            for (int i = modifiers.Length - 1; i >= 0; i--) { Thread.Sleep(25); Send(new[] { KeyEvent(modifiers[i], true, layout) }); }
        }
        Thread.Sleep(90);
    }

    // Type text as Unicode keyboard events, one UTF-16 unit at a time.
    public static void TypeText(int pid, string text)
    {
        foreach (char unit in text)
        {
            IntPtr foreground = GetForegroundWindow();
            if (pid != 0 && ProcessOf(foreground) != (uint)pid)
                throw new InvalidOperationException("The replayed application lost the foreground while typing.");
            Send(new[] {
                new Input { Type = 1, Data = new InputUnion { Keyboard = new KeyboardInput { Scan = unit, Flags = 4 } } },
                new Input { Type = 1, Data = new InputUnion { Keyboard = new KeyboardInput { Scan = unit, Flags = 6 } } },
            });
            Thread.Sleep(20);
        }
        Thread.Sleep(90);
    }

    [DllImport("user32.dll", SetLastError = true)] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flag);

    public static void Button(uint flags)
    {
        Send(new[] { new Input { Type = 0, Data = new InputUnion { Mouse = new MouseInput { Flags = flags } } } });
    }

    public static IntPtr Find(int pid, string title) => Find(pid, title, true);

    public static void MoveOverProcess(int processId, int x, int y)
    {
        if (ProcessOf(WindowFromPoint(new Point(x, y))) != (uint)processId)
            throw new InvalidOperationException("The drag source or destination is not under the pointer.");
        MovePointer(x, y);
    }

    // A native flyout can open its own popup window. Exercise the pointer
    // input path across its items, including moves inside a single item.
    public static void Hover(int pid, int x, int y)
    {
        int width = GetSystemMetrics(0), height = GetSystemMetrics(1);
        for (int step = -6; step <= 0; step++)
        {
            if (x + step < 0 || x + step >= width || y < 0 || y >= height ||
                ProcessOf(WindowFromPoint(new Point(x + step, y))) != (uint)pid)
                throw new InvalidOperationException($"Expected the menu at ({x + step},{y}) on the primary display.");
            SendMove(x + step, y, width, height);
            Thread.Sleep(25);
        }
    }

    static void SendMove(int x, int y, int width, int height)
    {
        if (x < 0 || x >= width || y < 0 || y >= height)
            throw new InvalidOperationException("Expected a point on the primary display.");
        var mouse = new MouseInput {
            X = (int)(((long)x * 65536 + 32768) / width),
            Y = (int)(((long)y * 65536 + 32768) / height),
            Flags = 0x8001 // MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_MOVE
        };
        Send(new[] { new Input { Type = 0, Data = new InputUnion { Mouse = mouse } } });
    }

    public static void MovePointer(int x, int y)
    {
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error(), "SetCursorPos");
        Thread.Sleep(60);
    }

    // Click the primary button at a screen point that the window must own.
    public static void ClickAt(IntPtr hwnd, int x, int y) { ClickAt(hwnd, x, y, false); }

    public static void ClickAt(IntPtr hwnd, int x, int y, bool allowChild)
    {
        ClickAt(hwnd, x, y, allowChild, 0);
    }

    public static void ClickAt(IntPtr hwnd, int x, int y, bool allowChild, ushort modifier)
    {
        MovePointer(x, y);
        RequirePointerWindow(hwnd, x, y, allowChild);
        IntPtr layout = Layout(hwnd);
        if (modifier != 0) { Send(new[] { KeyEvent(modifier, false, layout) }); Thread.Sleep(25); }
        try
        {
            Button(0x0002);
            try { Thread.Sleep(45); }
            finally { Button(0x0004); }
        }
        finally
        {
            if (modifier != 0) { Thread.Sleep(25); Send(new[] { KeyEvent(modifier, true, layout) }); }
        }
        Thread.Sleep(90);
    }

    static void RequirePointerWindow(IntPtr hwnd, int x, int y, bool allowChild)
    {
        var target = WindowFromPoint(new Point(x, y));
        const uint root = 2; // GA_ROOT excludes other top-level owned windows.
        if (GetForegroundWindow() != hwnd ||
            (target != hwnd && (!allowChild || GetAncestor(target, root) != hwnd)))
            throw new InvalidOperationException("The window is not in the foreground under the pointer.");
    }

    public static void PlaceWindows(IntPtr app, IntPtr folder, int width, int height)
    {
        if (ClassOf(folder) != "CabinetWClass" ||
            !SetWindowPos(folder, IntPtr.Zero, width / 3, 10, width * 2 / 3 - 10, height - 90, 0x0040) ||
            !SetWindowPos(app, IntPtr.Zero, 10, 10, width * 3 / 5, height - 90, 0x0040))
            throw new InvalidOperationException("Could not place the two windows.");
        Thread.Sleep(650);
    }

    public static void BeginRowDrag(IntPtr app, int x, int y, IntPtr folder, int endX, int endY)
    {
        MovePointer(x, y);
        RequirePointerWindow(app, x, y, true);
        Button(0x0002);
        try {
            Thread.Sleep(80);
            // Keep the entire gesture in the input stream. SetCursorPos
            // warps the cursor without supplying a pointer event to XAML.
            int width = GetSystemMetrics(0), height = GetSystemMetrics(1);
            for (int step = 1; step <= 12; step++)
            {
                SendMove(x + (endX - x) * step / 12, y + (endY - y) * step / 12, width, height);
                Thread.Sleep(60);
            }
            if (GetAncestor(WindowFromPoint(new Point(endX, endY)), 2) != folder)
                throw new InvalidOperationException("The selected File Explorer folder did not receive the drag.");
        }
        catch { Button(0x0004); throw; }
    }

    public static void DragWithin(IntPtr hwnd, int x, int y, int endX, int endY, bool copy)
    {
        MovePointer(x, y);
        RequirePointerWindow(hwnd, x, y, true);
        IntPtr layout = Layout(hwnd);
        const ushort control = 0x11;
        if (copy) { Send(new[] { KeyEvent(control, false, layout) }); Thread.Sleep(25); }
        try
        {
            Button(0x0002);
            try
            {
                Thread.Sleep(45);
                for (int step = 1; step <= 4; step++)
                    MovePointer(x + (endX - x) * step / 4, y + (endY - y) * step / 4);
                RequirePointerWindow(hwnd, endX, endY, true);
            }
            finally { Button(0x0004); }
        }
        finally
        {
            if (copy) { Thread.Sleep(90); Send(new[] { KeyEvent(control, true, layout) }); }
        }
        Thread.Sleep(90);
    }

    // The top left corner of the window's capture on the screen.
    public static int[] Origin(IntPtr hwnd)
    {
        var area = Frame(hwnd);
        return new[] { area.X, area.Y };
    }

    [DllImport("user32.dll", EntryPoint = "SendMessageW")]
    static extern IntPtr SendMessage(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);

    // What the window answers to WM_NCHITTEST at a screen point: 1 is the
    // client area, 2 the caption, 8 the Minimize button.
    public static int HitTest(IntPtr hwnd, int x, int y)
    {
        return (int)SendMessage(hwnd, 0x0084, IntPtr.Zero, (IntPtr)((y << 16) | (x & 0xFFFF)));
    }

    // The color of one pixel on the screen, as #RRGGBB.
    public static string PixelAt(int x, int y)
    {
        using var bitmap = new Bitmap(1, 1);
        using var graphics = Graphics.FromImage(bitmap);
        graphics.CopyFromScreen(new Point(x, y), Point.Empty, new Size(1, 1));
        var color = bitmap.GetPixel(0, 0);
        return $"#{color.R:X2}{color.G:X2}{color.B:X2}";
    }

    // Pixels on the screen in the accent blue of selections and focus rings.
    public static int BluePixels(int x, int y, int width, int height)
    {
        DwmFlush();
        Thread.Sleep(120);
        DwmFlush();
        using var bitmap = new Bitmap(width, height);
        using var graphics = Graphics.FromImage(bitmap);
        graphics.CopyFromScreen(new Point(x, y), Point.Empty, new Size(width, height));
        int count = 0;
        for (int row = 0; row < height; row++)
            for (int column = 0; column < width; column++)
            {
                var color = bitmap.GetPixel(column, row);
                if (color.B - color.R > 70) count++;
            }
        return count;
    }

    // OBJID_MENU positions are one-based. These are screen coordinates.
    public static int[] MenuPoint(IntPtr hwnd, int item)
    {
        var info = new MenuBarInfo { Size = (uint)Marshal.SizeOf<MenuBarInfo>() };
        if (!GetMenuBarInfo(hwnd, -3, item, ref info) || info.Menu == IntPtr.Zero)
            throw new InvalidOperationException("The compatibility window has no system menu heading " + item);
        return new[] { (info.Bounds.Left + info.Bounds.Right) / 2, (info.Bounds.Top + info.Bounds.Bottom) / 2 };
    }

    static void ForPopups(int pid, Func<IntPtr, IntPtr, bool> visitor)
    {
        EnumWindows((hwnd, state) => {
            if (ProcessOf(hwnd) != (uint)pid || !IsWindowVisible(hwnd) || ClassOf(hwnd) != "#32768") return true;
            var info = new MenuBarInfo { Size = (uint)Marshal.SizeOf<MenuBarInfo>() };
            return !GetMenuBarInfo(hwnd, -4, 0, ref info) || info.Menu == IntPtr.Zero || visitor(hwnd, info.Menu);
        }, IntPtr.Zero);
    }

    static string PopupLabel(IntPtr menu, uint position)
    {
        var text = new StringBuilder(256);
        GetMenuStringW(menu, position, text, text.Capacity, 0x400);
        // A doubled ampersand is a literal one; a single one marks the access key.
        string title = text.ToString().Split('\t')[0].Replace("&&", "\0").Replace("&", "").Replace("\0", "&");
        return title.TrimEnd('.', '…').Trim();
    }

    // Each open native popup as one line; the highlighted item in brackets
    // and a disabled item with a leading minus.
    public static string[] Popups(int pid)
    {
        var lines = new List<string>();
        ForPopups(pid, (hwnd, menu) => {
            var line = new StringBuilder();
            for (uint position = 0; position < GetMenuItemCount(menu); position++)
            {
                string text = PopupLabel(menu, position);
                if (text.Length == 0) continue;
                uint flags = GetMenuState(menu, position, 0x400);
                if ((flags & 0x3) != 0) text = "-" + text;
                line.Append((flags & 0x80) != 0 ? "[" + text + "] " : text + " ");
            }
            lines.Add(line.ToString().TrimEnd());
            return true;
        });
        return lines.ToArray();
    }

    // The item titles of the open native popups, without access keys.
    public static string[] PopupLabels(int pid)
    {
        var labels = new List<string>();
        ForPopups(pid, (hwnd, menu) => {
            for (uint position = 0; position < GetMenuItemCount(menu); position++)
            {
                string text = PopupLabel(menu, position);
                if (text.Length != 0) labels.Add(text);
            }
            return true;
        });
        return labels.ToArray();
    }

    public static bool PopupHighlighted(int pid, string label)
    {
        bool found = false;
        ForPopups(pid, (hwnd, menu) => {
            for (uint position = 0; position < GetMenuItemCount(menu); position++)
            {
                if (!String.Equals(PopupLabel(menu, position), label, StringComparison.OrdinalIgnoreCase)) continue;
                uint flags = GetMenuState(menu, position, 0x400);
                if (flags != uint.MaxValue && (flags & 0x80) != 0 && (flags & 0x3) == 0) { found = true; return false; }
            }
            return true;
        });
        return found;
    }

    public static bool? PopupEnabled(int pid, string label)
    {
        bool? enabled = null;
        ForPopups(pid, (hwnd, menu) => {
            for (uint position = 0; position < GetMenuItemCount(menu); position++)
            {
                if (!String.Equals(PopupLabel(menu, position), label, StringComparison.OrdinalIgnoreCase)) continue;
                uint flags = GetMenuState(menu, position, 0x400);
                if (flags != uint.MaxValue) { enabled = (flags & 0x3) == 0; return false; }
            }
            return true;
        });
        return enabled;
    }

    public static bool PopupContains(int pid, string label)
    {
        bool found = false;
        ForPopups(pid, (hwnd, menu) => {
            for (uint position = 0; position < GetMenuItemCount(menu); position++)
                if (String.Equals(PopupLabel(menu, position), label, StringComparison.OrdinalIgnoreCase)) { found = true; return false; }
            return true;
        });
        return found;
    }

    public static Rectangle Frame(IntPtr hwnd)
    {
        int result = DwmGetWindowAttribute(hwnd, 9, out NativeRect bounds, Marshal.SizeOf<NativeRect>());
        if (result != 0) Marshal.ThrowExceptionForHR(result);
        return Rectangle.FromLTRB(bounds.Left, bounds.Top, bounds.Right, bounds.Bottom);
    }

    public static int[] FrameSize(IntPtr hwnd)
    {
        var frame = Frame(hwnd);
        return new[] { frame.Width, frame.Height };
    }

    public static int[] FrameBounds(IntPtr hwnd)
    {
        var frame = Frame(hwnd);
        return new[] { frame.Left, frame.Top, frame.Right, frame.Bottom };
    }

    public static bool HasFrameStyle(IntPtr hwnd)
    {
        const int styleIndex = -16; // GWL_STYLE
        const long captionOrResizeBorder = 0x00c40000; // WS_CAPTION | WS_THICKFRAME
        return (GetWindowLongPtr(hwnd, styleIndex).ToInt64() & captionOrResizeBorder) != 0;
    }

    public static int[] ClientSize(IntPtr hwnd)
    {
        if (!GetClientRect(hwnd, out NativeRect bounds)) throw new Win32Exception(Marshal.GetLastWin32Error());
        return new[] { bounds.Right, bounds.Bottom };
    }

    public static int[] Screen() { return new[] { GetSystemMetrics(0), GetSystemMetrics(1) }; }

    public static void MoveIntoView(IntPtr hwnd) { MoveIntoView(hwnd, 24, 24); }

    public static void MoveIntoView(IntPtr hwnd, int x, int y)
    {
        if (!SetWindowPos(hwnd, IntPtr.Zero, x, y, 0, 0, 0x0015))
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    // Capture the window frame together with any visible popups and owned
    // windows of the same process that overlap it.
    public static int[] Capture(IntPtr hwnd, int pid, string file)
    {
        var area = Frame(hwnd);
        EnumWindows((other, state) => {
            if (other == hwnd || ProcessOf(other) != (uint)pid || !IsWindowVisible(other)) return true;
            string name = ClassOf(other);
            if (name == "#32768" || Owner(other) == hwnd || Owner(other) == Owner(hwnd) && Owner(hwnd) != IntPtr.Zero)
            {
                if (GetWindowRect(other, out NativeRect bounds))
                {
                    var rect = Rectangle.FromLTRB(bounds.Left, bounds.Top, bounds.Right, bounds.Bottom);
                    if (rect.Width > 0 && rect.Height > 0 && rect.IntersectsWith(Rectangle.Inflate(area, 200, 200)))
                        area = Rectangle.Union(area, rect);
                }
            }
            return true;
        }, IntPtr.Zero);
        area = Rectangle.Intersect(area, new Rectangle(0, 0, GetSystemMetrics(0), GetSystemMetrics(1)));
        DwmFlush();
        Thread.Sleep(120);
        DwmFlush();
        using var bitmap = new Bitmap(area.Width, area.Height);
        using var graphics = Graphics.FromImage(bitmap);
        graphics.CopyFromScreen(area.Location, Point.Empty, area.Size);
        bitmap.Save(file, ImageFormat.Png);
        return new[] { area.Width, area.Height };
    }
}
'@

[ArcForgeDesktop]::SetNativeScale()

# The .NET UI Automation client has no PositionInSet, SizeOfSet, Level or
# FullDescription property, so these come from the UIAutomationCore COM
# interface (#698). Only the vtable slots up to the methods called here are
# declared.
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class ArcForgeUiaSet
{
    [StructLayout(LayoutKind.Sequential)]
    public struct NativePoint { public int X; public int Y; }

    [ComImport, Guid("30cbe57d-d9d0-452a-ab13-7ac5ac4825ee"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IUIAutomation
    {
        int CompareElements(IUIAutomationElement first, IUIAutomationElement second);
        void CompareRuntimeIds();
        void GetRootElement();
        [return: MarshalAs(UnmanagedType.Interface)] IUIAutomationElement ElementFromHandle(IntPtr hwnd);
        [return: MarshalAs(UnmanagedType.Interface)] IUIAutomationElement ElementFromPoint(NativePoint point);
        [return: MarshalAs(UnmanagedType.Interface)] IUIAutomationElement GetFocusedElement();
        void GetRootElementBuildCache();
        void ElementFromHandleBuildCache();
        void ElementFromPointBuildCache();
        void GetFocusedElementBuildCache();
        void CreateTreeWalker();
        void ControlViewWalker();
        void ContentViewWalker();
        [return: MarshalAs(UnmanagedType.Interface)] IUIAutomationTreeWalker RawViewWalker();
        void RawViewCondition();
        void ControlViewCondition();
        void ContentViewCondition();
        void CreateCacheRequest();
        void CreateTrueCondition();
        void CreateFalseCondition();
        [return: MarshalAs(UnmanagedType.Interface)] IUIAutomationCondition CreatePropertyCondition(
            int propertyId, [MarshalAs(UnmanagedType.Struct)] object value);
    }

    [ComImport, Guid("352ffba8-0973-437c-a61f-f64cafd81df9"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IUIAutomationCondition { }

    [ComImport, Guid("4042c624-389c-4afc-a630-9df854a541fc"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IUIAutomationTreeWalker
    {
        [return: MarshalAs(UnmanagedType.Interface)] IUIAutomationElement GetParentElement(IUIAutomationElement element);
    }

    [ComImport, Guid("14314595-b4bc-4055-95f2-58f2e42c9855"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IUIAutomationElementArray
    {
        int Length();
        [return: MarshalAs(UnmanagedType.Interface)] IUIAutomationElement GetElement(int index);
    }

    [ComImport, Guid("d22108aa-8ac5-49a5-837b-37bbb3d7591e"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IUIAutomationElement
    {
        void SetFocus();
        void GetRuntimeId();
        void FindFirst();
        [return: MarshalAs(UnmanagedType.Interface)] IUIAutomationElementArray FindAll(int scope, IUIAutomationCondition condition);
        void FindFirstBuildCache();
        void FindAllBuildCache();
        void BuildUpdatedCache();
        [return: MarshalAs(UnmanagedType.Struct)] object GetCurrentPropertyValue(int propertyId);
    }

    static IUIAutomation automation;

    static IUIAutomation Automation
    {
        get
        {
            if (automation == null)
                automation = (IUIAutomation)Activator.CreateInstance(
                    Type.GetTypeFromCLSID(new Guid("ff48dba4-60ef-4201-aa87-54103eef594e"), true));
            return automation;
        }
    }

    // Left, top, width and height on the screen.
    static double[] Bounds(IUIAutomationElement element)
    {
        var bounds = element.GetCurrentPropertyValue(30001) as double[];
        return bounds != null && bounds.Length == 4 ? bounds : null;
    }

    static List<IUIAutomationElement> Find(IntPtr hwnd, string name, int controlType)
    {
        var all = Automation.ElementFromHandle(hwnd).FindAll(4, Automation.CreatePropertyCondition(30005, name));
        var found = new List<IUIAutomationElement>();
        for (int i = 0; i < all.Length(); i++)
            if ((int)all.GetElement(i).GetCurrentPropertyValue(30003) == controlType) found.Add(all.GetElement(i));
        return found;
    }

    // The elements of a window with this name and control type.
    public static Dictionary<string, object>[] Named(IntPtr hwnd, string name, int controlType)
    {
        return Find(hwnd, name, controlType).ConvertAll(Describe).ToArray();
    }

    // The point at the center of each element, the element UI Automation finds
    // there, and whether that is the element itself or inside it. An element
    // that scrolled out of view keeps a line at the edge, which is left out.
    static Dictionary<string, object>[] HitTests(List<IUIAutomationElement> elements)
    {
        var tests = new List<Dictionary<string, object>>();
        foreach (var element in elements)
        {
            var bounds = Bounds(element);
            if (bounds == null || bounds[2] <= 2 || bounds[3] <= 2) continue;
            var test = new Dictionary<string, object>();
            test["control"] = Describe(element);
            test["hit"] = false;
            tests.Add(test);
            var point = new NativePoint();
            point.X = (int)(bounds[0] + bounds[2] / 2);
            point.Y = (int)(bounds[1] + bounds[3] / 2);
            test["point"] = new[] { point.X, point.Y };
            var found = Automation.ElementFromPoint(point);
            test["found"] = Describe(found);
            var walker = Automation.RawViewWalker();
            for (int depth = 0; found != null && depth < 32; depth++)
            {
                if (Automation.CompareElements(found, element) != 0) { test["hit"] = true; break; }
                found = walker.GetParentElement(found);
            }
        }
        return tests.ToArray();
    }

    public static Dictionary<string, object>[] HitTests(IntPtr hwnd, string name, int controlType)
    {
        return HitTests(Find(hwnd, name, controlType));
    }

    // The same for every control of these types that ArcForge draws.
    public static Dictionary<string, object>[] DrawnHitTests(IntPtr hwnd, int[] controlTypes)
    {
        var all = Automation.ElementFromHandle(hwnd).FindAll(4, Automation.CreatePropertyCondition(30024, "AccessKit"));
        var found = new List<IUIAutomationElement>();
        for (int i = 0; i < all.Length(); i++)
        {
            var element = all.GetElement(i);
            if (Array.IndexOf(controlTypes, (int)element.GetCurrentPropertyValue(30003)) >= 0 &&
                !(bool)element.GetCurrentPropertyValue(30022)) found.Add(element);
        }
        return HitTests(found);
    }

    static Dictionary<string, object> Describe(IUIAutomationElement element)
    {
        if (element == null) return null;
        var result = new Dictionary<string, object>();
        result["name"] = element.GetCurrentPropertyValue(30005);
        result["control_type_id"] = element.GetCurrentPropertyValue(30003);
        result["position_in_set"] = element.GetCurrentPropertyValue(30152);
        result["size_of_set"] = element.GetCurrentPropertyValue(30153);
        result["level"] = element.GetCurrentPropertyValue(30154);
        result["help_text"] = element.GetCurrentPropertyValue(30013);
        result["full_description"] = element.GetCurrentPropertyValue(30159);
        result["enabled"] = element.GetCurrentPropertyValue(30010);
        var bounds = Bounds(element);
        result["bounds"] = bounds == null ? null : new[] {
            (int)bounds[0], (int)bounds[1], (int)bounds[2], (int)bounds[3] };
        return result;
    }

    public static Dictionary<string, object> Focused() { return Describe(Automation.GetFocusedElement()); }

    public static Dictionary<string, object> AtPoint(int x, int y)
    {
        var point = new NativePoint();
        point.X = x;
        point.Y = y;
        return Describe(Automation.ElementFromPoint(point));
    }
}
'@

# The managed UI Automation client calls the controls of a Win32 dialog panes
# without a name. Microsoft Active Accessibility has the name, role and value
# that a screen reader gets for them. IAccessible is used through IDispatch.
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;

public static class ArcForgeNativeFocus
{
    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }

    [StructLayout(LayoutKind.Sequential)]
    struct GuiThreadInfo
    {
        public int Size;
        public uint Flags;
        public IntPtr Active, Focus, Capture, MenuOwner, MoveSize, Caret;
        public NativeRect CaretBounds;
    }

    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread, ref GuiThreadInfo info);
    [DllImport("user32.dll")] static extern bool IsChild(IntPtr parent, IntPtr child);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder name, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr SendMessageTimeoutW(IntPtr hwnd, uint message, IntPtr size, StringBuilder text, uint flags, uint timeout, out IntPtr result);
    delegate bool EnumProc(IntPtr hwnd, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EnumProc callback, IntPtr data);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("oleacc.dll")]
    static extern int AccessibleObjectFromWindow(IntPtr hwnd, uint id, ref Guid type,
        [MarshalAs(UnmanagedType.IDispatch)] out object accessible);
    [DllImport("oleacc.dll", CharSet = CharSet.Unicode)] static extern uint GetRoleTextW(uint role, StringBuilder text, uint size);

    [DllImport("user32.dll")] static extern short GetAsyncKeyState(int key);

    public static string DescribeDrag(IntPtr window)
    {
        string state = "primary down=" + (GetAsyncKeyState(1) < 0);
        uint thread = GetWindowThreadProcessId(window, out uint process);
        var info = new GuiThreadInfo { Size = Marshal.SizeOf<GuiThreadInfo>() };
        if (thread == 0 || !GetGUIThreadInfo(thread, ref info)) return state + ", thread unavailable";
        if (info.Capture == IntPtr.Zero) return state + ", no capture";
        if (GetWindowThreadProcessId(info.Capture, out uint owner) != thread || owner != process)
            return state + ", capture on another thread";
        return state + ", capture=" + ClassOf(info.Capture) + ", visible=" + IsWindowVisible(info.Capture);
    }

    static object Read(object accessible, string property, params object[] child)
    {
        try { return accessible.GetType().InvokeMember(property, BindingFlags.GetProperty, null, accessible, child); }
        // A control without the property answers with an error.
        catch (TargetInvocationException) { return null; }
        catch (COMException) { return null; }
        catch (MissingMemberException) { return null; }
    }

    static string Role(object role)
    {
        if (role == null) return null;
        if (role is string) return (string)role;
        var text = new StringBuilder(128);
        GetRoleTextW(Convert.ToUInt32(role), text, (uint)text.Capacity);
        return text.ToString();
    }

    static string ClassOf(IntPtr hwnd)
    {
        var name = new StringBuilder(128);
        GetClassName(hwnd, name, name.Capacity);
        return name.ToString();
    }

    static object Accessible(IntPtr hwnd)
    {
        var dispatch = new Guid("00020400-0000-0000-C000-000000000046");
        return AccessibleObjectFromWindow(hwnd, 0xFFFFFFFC, ref dispatch, out object accessible) == 0 ? accessible : null;
    }

    // Classic Notepad's edit control is a child HWND even when UI Automation
    // does not expose a document provider on the isolated desktop.
    public static IntPtr FocusedEdit(IntPtr window)
    {
        uint thread = GetWindowThreadProcessId(window, out uint process);
        var info = new GuiThreadInfo { Size = Marshal.SizeOf<GuiThreadInfo>() };
        if (thread == 0 || !GetGUIThreadInfo(thread, ref info) || !IsChild(window, info.Focus) ||
            GetWindowThreadProcessId(info.Focus, out uint owner) != thread || owner != process ||
            !IsWindowVisible(info.Focus) || !string.Equals(ClassOf(info.Focus), "Edit", StringComparison.OrdinalIgnoreCase))
            return IntPtr.Zero;
        return info.Focus;
    }

    public static string EditText(IntPtr control)
    {
        var text = new StringBuilder(4096);
        const uint getText = 0x000D;
        const uint abortIfHung = 0x0002;
        if (SendMessageTimeoutW(control, getText, (IntPtr)text.Capacity, text, abortIfHung, 250, out IntPtr length) == IntPtr.Zero ||
            length.ToInt64() >= text.Capacity - 1)
            return null;
        return text.ToString();
    }

    // The selected row of the first visible list in the window.
    public static string SelectedRow(IntPtr window)
    {
        IntPtr list = IntPtr.Zero;
        EnumChildWindows(window, (child, data) => {
            if (IsWindowVisible(child) && ClassOf(child) == "SysListView32") list = child;
            return list == IntPtr.Zero;
        }, IntPtr.Zero);
        object accessible = list == IntPtr.Zero ? null : Accessible(list);
        // A number is one row. Several rows come as an enumerator.
        object row = accessible == null ? null : Read(accessible, "accSelection");
        return row is int && (int)row != 0 ? Read(accessible, "accName", row) as string : null;
    }

    // The control of this window's thread that has the keyboard focus, and
    // the focused item when it is a list.
    public static Dictionary<string, object> Describe(IntPtr window)
    {
        var info = new GuiThreadInfo { Size = Marshal.SizeOf<GuiThreadInfo>() };
        if (!GetGUIThreadInfo(GetWindowThreadProcessId(window, out _), ref info) || info.Focus == IntPtr.Zero) return null;
        var result = new Dictionary<string, object>();
        result["class"] = ClassOf(info.Focus);
        object accessible = Accessible(info.Focus);
        if (accessible == null) return result;
        result["role"] = Role(Read(accessible, "accRole", 0));
        result["name"] = Read(accessible, "accName", 0) as string;
        result["value"] = Read(accessible, "accValue", 0) as string;
        object item = Read(accessible, "accFocus");
        if (item is int && (int)item != 0)
            result["item"] = Read(accessible, "accName", item) as string;
        return result;
    }
}
'@

# What has the focus in a window of Win32 controls, such as Settings.
function Get-NativeFocus([IntPtr]$Window) {
    $focus = [ArcForgeNativeFocus]::Describe($Window)
    if (-not $focus) { return $null }
    $result = [ordered]@{}
    foreach ($key in 'class', 'role', 'name', 'value', 'item') {
        if ($focus.ContainsKey($key) -and $focus[$key]) { $result[$key] = $focus[$key] }
    }
    $result
}

function ConvertFrom-UiaSet($Set) {
    if (-not $Set) { return $null }
    $type = [System.Windows.Automation.ControlType]::LookupById([int]$Set['control_type_id'])
    [ordered]@{
        name = $Set['name']
        control_type = if ($type) { $type.ProgrammaticName -replace '^ControlType\.', '' } else { $Set['control_type_id'] }
        position_in_set = $Set['position_in_set']
        size_of_set = $Set['size_of_set']
        level = $Set['level']
    }
}

# PositionInSet, SizeOfSet and Level of the focused element, or of the
# element at the center of an archive row ($row names the row it probed).
function Get-FocusedSet { ConvertFrom-UiaSet ([ArcForgeUiaSet]::Focused()) }
function Get-RowSet($Row) {
    $rect = $Row.Current.BoundingRectangle
    $set = ConvertFrom-UiaSet ([ArcForgeUiaSet]::AtPoint([int]($rect.X + $rect.Width / 2), [int]($rect.Y + $rect.Height / 2)))
    if ($set) { $set.row = $Row.Current.Name }
    $set
}

# What UI Automation says about the row at a point besides its name. The Files
# tree can show two rows of the same name, so the point tells them apart.
function Get-UiaTexts([int]$X, [int]$Y, [string]$Name) {
    $found = [ArcForgeUiaSet]::AtPoint($X, $Y)
    $same = $found -and $found['name'] -ceq $Name
    [ordered]@{
        full_description = if ($same) { [string]$found['full_description'] }
        help_text = if ($same) { [string]$found['help_text'] }
    }
}

# The "Archive contents" element, which takes the focus and holds the rows:
# a Tree in the Outline, a List in the List view, a Pane in Icons and
# Columns (#688, #703). A second element of that name would hide the rows
# from a client that asks by name, so it is an error.
function Find-ArchiveContents([IntPtr]$Window) {
    $named = (Get-Root $Window).FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::NameProperty, 'Archive contents'))
    if ($named.Count -gt 1) {
        $types = @($named | ForEach-Object { $_.Current.ControlType.ProgrammaticName -replace '^ControlType\.', '' })
        throw "$($named.Count) elements are named 'Archive contents': $($types -join ', ')."
    }
    if ($named.Count) { $named[0] }
}

function Get-ContentsType([IntPtr]$Window) {
    $list = Find-ArchiveContents $Window
    if ($list) { $list.Current.ControlType.ProgrammaticName -replace '^ControlType\.', '' }
}

$script:Keys = @{
    Backspace = 0x08; Tab = 0x09; Enter = 0x0D; Shift = 0x10; Control = 0x11; Alt = 0x12; CapsLock = 0x14; Escape = 0x1B
    Space = 0x20; End = 0x23; Home = 0x24; Left = 0x25; Up = 0x26; Right = 0x27; Down = 0x28
    Insert = 0x2D; Delete = 0x2E; Apostrophe = 0xDE; Comma = 0xBC
}
foreach ($number in 1..12) { $script:Keys["F$number"] = 0x6F + $number }

function Get-VirtualKey([string]$Name) {
    if ($script:Keys.ContainsKey($Name)) { return [uint16]$script:Keys[$Name] }
    if ($Name.Length -eq 1 -and $Name -match '^[A-Za-z0-9]$') { return [uint16][char]$Name.ToUpperInvariant() }
    throw "Unknown key $Name."
}

# Send one chord such as 'Ctrl+Shift+S', 'Alt+F', 'Down' or 'F2' to the
# foreground window, which must belong to process $AppId (0 skips the check).
# AltGr is the right Alt key. Windows adds Ctrl to it on layouts that have it.
function Send-Chord([int]$AppId, [string]$Chord) {
    $parts = @($Chord -split '\+')
    $modifiers = [Collections.Generic.List[uint16]]::new()
    $held = if ($parts.Count -gt 1) { $parts[0..($parts.Count - 2)] } else { @() }
    foreach ($part in $held) {
        switch ($part) {
            'Ctrl' { $modifiers.Add(0x11) }
            'Shift' { $modifiers.Add(0x10) }
            'Alt' { $modifiers.Add(0x12) }
            'AltGr' { $modifiers.Add(0xA5) }
            'Win' { $modifiers.Add(0x5B) }
            'Insert' { $modifiers.Add(0x2D) }
            default { throw "Unknown modifier $part." }
        }
    }
    [ArcForgeDesktop]::Chord($AppId, (Get-VirtualKey $parts[-1]), $modifiers.ToArray())
}

function Wait-For([string]$Description, [scriptblock]$Probe, [double]$Seconds = 15) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        try {
            $observed = & $Probe
            if ($observed) { return $observed }
        } catch [System.Windows.Automation.ElementNotAvailableException] {
        } catch [System.Runtime.InteropServices.COMException] { }
        Start-Sleep -Milliseconds 100
    } while ($clock.Elapsed.TotalSeconds -lt $Seconds)
    throw "Timed out waiting for $Description."
}

# Only for initial activation on the disposable hosted desktops. A later
# keyboard or mouse assertion must keep its own focus.
function Focus-HostedArchive([IntPtr]$Window) {
    if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
        throw 'Initial activation requires the disposable hosted desktop.'
    }
    $null = Wait-For 'the archive window to get the keyboard' {
        $front = [ArcForgeDesktop]::GetForegroundWindow()
        if ($front -ne $Window) {
            $processId = [ArcForgeDesktop]::ProcessOf($front)
            $frontApp = Get-Process -Id $processId -ErrorAction SilentlyContinue
            if ($frontApp) {
                Write-Host "Foreground is $($frontApp.ProcessName) [$([ArcForgeDesktop]::ClassOf($front))]"
                if ($frontApp.ProcessName -in @('StartMenuExperienceHost', 'SearchHost', 'ShellExperienceHost')) {
                    Send-Chord $processId 'Escape'
                } elseif ($frontApp.ProcessName -in @('UserOOBEBroker','CloudExperienceHostBroker','CloudExperienceHost','WWAHost')) {
                    $null = [ArcForgeDesktop]::CloseWindowsOf($processId)
                } else {
                    Send-Chord 0 'Alt'
                }
                Start-Sleep -Milliseconds 400
            }
            [void][ArcForgeDesktop]::SetForegroundWindow($Window)
        }
        [ArcForgeDesktop]::GetForegroundWindow() -eq $Window
    }
}

function Get-Root([IntPtr]$Window) { [System.Windows.Automation.AutomationElement]::FromHandle($Window) }

function Get-Focused([int]$AppId) {
    $element = [System.Windows.Automation.AutomationElement]::FocusedElement
    if ($element -and $element.Current.ProcessId -eq $AppId) { return $element }
}

function Get-ElementValue($Element) {
    if (-not $Element) { return $null }
    $pattern = $null
    if ($Element.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
        return $pattern.Current.Value
    }
}

function Describe-Element($Element) {
    if (-not $Element) { return $null }
    $current = $Element.Current
    $selected = $null
    $pattern = $null
    if ($Element.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pattern)) {
        $selected = $pattern.Current.IsSelected
    }
    [ordered]@{
        name = $current.Name
        control_type = $current.ControlType.ProgrammaticName -replace '^ControlType\.', ''
        automation_id = $current.AutomationId
        value = Get-ElementValue $Element
        selected = $selected
        keyboard_focus = $current.HasKeyboardFocus
    }
}

function Find-Named([IntPtr]$Window, [string]$Name) {
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    (Get-Root $Window).FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
}

function Find-Typed([IntPtr]$Window, [string]$Name, [System.Windows.Automation.ControlType]$Type) {
    $automation = [System.Windows.Automation.AutomationElement]
    (Get-Root $Window).FindFirst([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.AndCondition]::new(
            [System.Windows.Automation.PropertyCondition]::new($automation::NameProperty, $Name),
            [System.Windows.Automation.PropertyCondition]::new($automation::ControlTypeProperty, $Type)))
}

# Names of the on-screen elements whose name contains $Text. An element can
# have no name, or go away while the list is read.
function Find-NamesContaining([IntPtr]$Window, [string]$Text) {
    @((Get-Root $Window).FindAll([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object {
        try {
            $name = $_.Current.Name
            if ($name -and -not $_.Current.IsOffscreen -and
                $name.Contains($Text, [StringComparison]::OrdinalIgnoreCase)) {
                $name
            }
        } catch [System.Windows.Automation.ElementNotAvailableException] {
        }
    })
}

# A row that scrolled out of view keeps a line of one point at the edge (#738).
function Test-Shown($Element) {
    -not $Element.Current.IsOffscreen -and $Element.Current.BoundingRectangle.Height -gt 2 -and
        $Element.Current.BoundingRectangle.Width -gt 2
}

# Put the pointer over the empty part of the archive list, where it shows no
# tooltip and no highlight.
function Move-PointerAside([IntPtr]$Window) {
    $corner = [ArcForgeDesktop]::Origin($Window)
    [ArcForgeDesktop]::MovePointer($corner[0] + 488, $corner[1] + 360)
}

# The visible archive rows: the items of the list (List view) or tree
# (Outline) named "Archive contents" (#688). A staged row appends its change,
# as in "Notes renamed.txt, renamed".
function Get-Rows([IntPtr]$Window) {
    $automation = [System.Windows.Automation.AutomationElement]
    $list = Find-ArchiveContents $Window
    if (-not $list) { return @() }
    # The column headers are data items in the same container, so data
    # items count as rows only when there are no list or tree items, as in
    # builds before #688.
    foreach ($kinds in @(@('ListItem', 'TreeItem'), @('DataItem'))) {
        $types = [System.Windows.Automation.Condition[]]@(foreach ($type in $kinds) {
            [System.Windows.Automation.PropertyCondition]::new(
                $automation::ControlTypeProperty, [System.Windows.Automation.ControlType]::$type)
        })
        $condition = if ($types.Count -eq 1) { $types[0] } else { [System.Windows.Automation.OrCondition]::new($types) }
        $rows = @($list.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition) |
            Where-Object { Test-Shown $_ })
        if ($rows.Count) { return $rows }
    }
    @()
}

function Test-RowName([string]$Label, [string]$Name) {
    $Label -ceq $Name -or $Label.StartsWith("$Name, ", [StringComparison]::Ordinal)
}

function Find-Row([IntPtr]$Window, [string]$Name) {
    Get-Rows $Window | Where-Object { Test-RowName $_.Current.Name $Name } | Select-Object -First 1
}

# Which of the given names have a visible row.
function Get-VisibleNames([IntPtr]$Window, [string[]]$Names) {
    $labels = @(Get-Rows $Window | ForEach-Object { $_.Current.Name })
    @($Names | Where-Object { $name = $_; $labels | Where-Object { Test-RowName $_ $name } })
}

function Test-Selected([IntPtr]$Window, [string]$Name) {
    $element = Find-Row $Window $Name
    if (-not $element) { return $false }
    $pattern = $null
    if ($element.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pattern)) {
        if ($pattern.Current.IsSelected) { return $true }
    }
    $pattern = $null
    if ($element.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pattern)) {
        return $pattern.Current.ToggleState -eq [System.Windows.Automation.ToggleState]::On
    }
    return $false
}

# Move keyboard focus with Tab (or another chord) until the focused element
# of $AppId has one of the given names. Never activates anything.
# $BeforeKey runs before each key, for example to close a window that took
# the foreground.
function Move-FocusTo([int]$AppId, [string[]]$Names, [string]$Chord = 'Tab', [int]$Maximum = 30,
    [scriptblock]$BeforeKey = $null) {
    $trail = [Collections.Generic.List[string]]::new()
    for ($i = 0; $i -le $Maximum; $i++) {
        $focused = Get-Focused $AppId
        $name = if ($focused) { ($focused.Current.Name -replace '[&…]', '').Trim().TrimEnd('.') } else { '' }
        $trail.Add($name)
        foreach ($candidate in $Names) {
            if ($name -ieq $candidate) { return $trail.ToArray() }
        }
        if ($i -lt $Maximum) {
            if ($BeforeKey) { & $BeforeKey }
            Send-Chord $AppId $Chord
            Start-Sleep -Milliseconds 120
        }
    }
    throw "Could not reach $($Names -join ' or ') with $Chord. Focus trail: $($trail -join ' > ')"
}

# The list an element is or belongs to: 'archive' for "Archive contents",
# 'files' for the Files pane's tree (#707), otherwise ''.
function Get-ListContainer($Element) {
    $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
    $node = $Element
    for ($depth = 0; $node -and $depth -lt 12; $depth++) {
        $name = $node.Current.Name
        if ($name -ceq 'Archive contents') { return 'archive' }
        if ($name -ceq 'Files' -and $node.Current.ControlType -in @([System.Windows.Automation.ControlType]::Tree,
                [System.Windows.Automation.ControlType]::Pane)) { return 'files' }
        $node = $walker.GetParent($node)
    }
    ''
}

# Press Tab until the focus is in the given list. Returns the focus trail and
# the element at the stop.
function Move-FocusToList([int]$AppId, [ValidateSet('archive', 'files')][string]$List, [int]$Maximum = 80,
    [scriptblock]$BeforeKey = $null) {
    $result = [ordered]@{ trail = [Collections.Generic.List[string]]::new(); stop = $null; stop_set = $null }
    for ($i = 0; ; $i++) {
        $focused = Get-Focused $AppId
        $result.trail.Add($(if ($focused) { $focused.Current.Name } else { '' }))
        if ($focused -and (Get-ListContainer $focused) -eq $List) {
            $result.stop = Describe-Element $focused
            $result.stop_set = Get-FocusedSet
            return $result
        }
        if ($i -ge $Maximum) { throw "Could not reach the $List list with Tab. Focus trail: $($result.trail -join ' > ')" }
        if ($BeforeKey) { & $BeforeKey }
        Send-Chord $AppId 'Tab'
        Start-Sleep -Milliseconds 150
    }
}

# Tab to the archive list, one stop since #703, then move to the row with
# the arrow keys: Up to the top first, then Down. UI Automation focus at the
# stop is the selected row (the list's active descendant), or the list itself
# when nothing is selected.
function Select-ArchiveRow([int]$AppId, [string]$Row, [int]$Maximum = 80, [scriptblock]$BeforeKey = $null,
    [int]$Settle = 0) {
    $result = Move-FocusToList $AppId 'archive' -Maximum $Maximum -BeforeKey $BeforeKey
    if ($Settle) { Start-Sleep -Milliseconds $Settle }
    foreach ($chord in @('Up', 'Down')) {
        $previous = $null
        for ($i = 0; $i -lt 40; $i++) {
            $focused = Get-Focused $AppId
            $name = if ($focused) { $focused.Current.Name } else { '' }
            if (Test-RowName $name $Row) { return $result }
            if ($i -gt 0 -and $name -ceq $previous) { break }
            $previous = $name
            if ($BeforeKey) { & $BeforeKey }
            Send-Chord $AppId $chord
            Start-Sleep -Milliseconds 250
            $result.trail.Add($chord)
        }
    }
    throw "Could not reach the archive row $Row with the arrow keys. Focus trail: $($result.trail -join ' > ')"
}

# The expanded state, or $null without the ExpandCollapse pattern.
function Get-ExpandState($Element) {
    $pattern = $null
    if ($Element -and $Element.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$pattern)) {
        [string]$pattern.Current.ExpandCollapseState
    }
}

# The on-screen folders and archives of the Files tree, from top to bottom.
function Get-FilesItems([IntPtr]$Window) {
    $automation = [System.Windows.Automation.AutomationElement]
    $types = [System.Windows.Automation.ControlType]
    $tree = (Get-Root $Window).FindFirst([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.AndCondition]::new(
            [System.Windows.Automation.PropertyCondition]::new($automation::NameProperty, 'Files'),
            [System.Windows.Automation.PropertyCondition]::new($automation::ControlTypeProperty, $types::Tree)))
    if (-not $tree) { return @() }
    @($tree.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.PropertyCondition]::new($automation::ControlTypeProperty, $types::TreeItem)) |
        Where-Object { Test-Shown $_ } | Sort-Object { $_.Current.BoundingRectangle.Y })
}

# The focused item of the Files tree with its place and state, if any.
function Get-FocusedFilesItem([int]$AppId) {
    $focused = Get-Focused $AppId
    if (-not $focused -or (Get-ListContainer $focused) -ne 'files') { return $null }
    $item = Describe-Element $focused
    $set = Get-FocusedSet
    foreach ($key in 'position_in_set', 'size_of_set', 'level') { $item[$key] = if ($set) { $set[$key] } }
    $item.expand_state = Get-ExpandState $focused
    $item
}

# What UI Automation reports for each on-screen Files item, next to what the
# screen shows: the fill at the row's left edge and the pixels of the focus
# ring. Rectangles are x, y, width, height in the window's capture.
function Get-FilesRaw([IntPtr]$Window, [int]$AppId) {
    $origin = [ArcForgeDesktop]::Origin($Window)
    # In a deep tree an item is wider than the pane. The part outside it would
    # count the selected archive row next to it.
    $edge = (Find-Typed $Window 'Files' ([System.Windows.Automation.ControlType]::Tree)).Current.BoundingRectangle.Right
    $rows = foreach ($item in Get-FilesItems $Window) {
        $current = $item.Current
        $rect = $current.BoundingRectangle
        $shown = [int]([Math]::Min($rect.Right, $edge) - $rect.X)
        $texts = Get-UiaTexts ([int]($rect.X + $shown / 2)) ([int]($rect.Y + $rect.Height / 2)) $current.Name
        [ordered]@{
            name = $current.Name
            is_selected = (Describe-Element $item).selected
            has_keyboard_focus = $current.HasKeyboardFocus
            is_keyboard_focusable = $current.IsKeyboardFocusable
            expand_state = Get-ExpandState $item
            rectangle = "$([int]$rect.X - $origin[0]), $([int]$rect.Y - $origin[1]), $([int]$rect.Width), $([int]$rect.Height)"
            ring_pixels = [ArcForgeDesktop]::BluePixels([int]$rect.X, [int]$rect.Y, $shown, [int]$rect.Height)
            fill = [ArcForgeDesktop]::PixelAt([int]$rect.X + 4, [int]($rect.Y + $rect.Height / 2))
            full_description = $texts.full_description
            help_text = $texts.help_text
        }
    }
    [ordered]@{ focused = Describe-Element (Get-Focused $AppId); rows = @($rows) }
}

# The Files tree selects one item at a time, the one the keyboard is on
# (#727): only $Name has the focus, IsSelected and the highlight, and with
# $Ring only $Name has the focus ring. Returns what is wrong.
function Test-FilesRaw($Raw, [string]$Name, [bool]$Ring = $true) {
    $rows = @($Raw.rows)
    $item = $rows | Where-Object { Test-RowName $_.name $Name } | Select-Object -First 1
    if (-not $item) { return "$Name is not in the Files tree." }
    $others = @($rows | Where-Object { $_.name -cne $item.name })
    if (-not $Raw.focused -or $Raw.focused.name -cne $item.name -or -not $item.has_keyboard_focus) {
        "the focus is on $(if ($Raw.focused) { $Raw.focused.name } else { 'no element' }), not on $Name."
    }
    $selected = @($rows | Where-Object { $_.is_selected } | ForEach-Object { $_.name })
    if ($selected.Count -ne 1 -or $selected[0] -cne $item.name) { "selected: $($selected -join ', '), expected only $Name." }
    $plain = @($others | ForEach-Object { $_.fill } | Sort-Object -Unique)
    if ($plain.Count -ne 1 -or $plain[0] -ceq $item.fill) {
        "the highlight is not only on ${Name}: $(@($rows | ForEach-Object { "$($_.name) $($_.fill)" }) -join ', ')."
    }
    if ($Ring) {
        $ringed = @($rows | Where-Object { $_.ring_pixels -ge 150 } | ForEach-Object { $_.name })
        if ($ringed.Count -ne 1 -or $ringed[0] -cne $item.name) { "focus ring on: $($ringed -join ', '), expected only $Name." }
    }
}

# The archive that is open in the window has the text "Open in this window",
# selected or not, and no other item has it (#727). $Name is empty when the
# tree does not show the open archive. Returns what is wrong.
function Test-OpenMark($Raw, [string]$Name) {
    foreach ($row in @($Raw.rows)) {
        $marked = @($row.full_description, $row.help_text) -ccontains 'Open in this window'
        $open = $Name -and (Test-RowName $row.name $Name)
        if ($open -and -not $marked) {
            "$($row.name) is open in the window, but its texts are '$($row.full_description)' and '$($row.help_text)'."
        }
        if ($marked -and -not $open) { "$($row.name) is marked as open in this window." }
    }
}

# The buttons below the Files tree that work on the selected pinned folder,
# found by name.
function Get-FilesCommands([IntPtr]$Window) {
    foreach ($name in 'Unpin Folder', 'Rename Pinned Folder', 'Move Location Up', 'Move Location Down') {
        $buttons = @([ArcForgeUiaSet]::Named($Window, $name, [System.Windows.Automation.ControlType]::Button.Id))
        if ($buttons.Count -ne 1) {
            [ordered]@{ name = $name; enabled = $null; full_description = $null; help_text = $null }
            continue
        }
        [ordered]@{ name = $name; enabled = [bool]$buttons[0]['enabled']
            full_description = [string]$buttons[0]['full_description']; help_text = [string]$buttons[0]['help_text'] }
    }
}

function ConvertFrom-UiaElement($Element) {
    if (-not $Element) { return $null }
    $type = [System.Windows.Automation.ControlType]::LookupById([int]$Element['control_type_id'])
    [ordered]@{
        name = $Element['name']
        control_type = if ($type) { $type.ProgrammaticName -replace '^ControlType\.', '' } else { $Element['control_type_id'] }
        bounds = $Element['bounds']
    }
}

function ConvertFrom-HitTest($Test) {
    [ordered]@{ control = ConvertFrom-UiaElement $Test['control']; point = $Test['point']
        found = ConvertFrom-UiaElement $Test['found']; hit = $Test['hit'] }
}

# What UI Automation finds at the center of each control, which is what a
# screen reader asks for when it follows the pointer or a finger (#738).
# $Controls are pairs of a control type and a name. Bounds are left, top,
# width and height on the screen.
function Get-HitTests([IntPtr]$Window, [object[]]$Controls) {
    foreach ($control in $Controls) {
        $type = [System.Windows.Automation.ControlType]::($control[0])
        $tests = @([ArcForgeUiaSet]::HitTests($Window, $control[1], $type.Id))
        if (-not $tests.Count) {
            [ordered]@{ control = [ordered]@{ name = $control[1]; control_type = $control[0]; bounds = $null }
                point = $null; found = $null; hit = $false }
        }
        foreach ($test in $tests) { ConvertFrom-HitTest $test }
    }
}

# The same for every control that ArcForge draws in the window: how many there
# are and which of them belong to another element at their center.
function Get-DrawnHitTests([IntPtr]$Window) {
    $types = [int[]]@('Button', 'CheckBox', 'ComboBox', 'Edit', 'ListItem', 'TabItem', 'TreeItem', 'DataItem', 'Separator' |
        ForEach-Object { [System.Windows.Automation.ControlType]::$_.Id })
    $tests = @([ArcForgeUiaSet]::DrawnHitTests($Window, $types))
    [ordered]@{ tested = $tests.Count; misses = @($tests | Where-Object { -not $_['hit'] } | ForEach-Object { ConvertFrom-HitTest $_ }) }
}

# The controls whose center belongs to another element.
function Test-HitTests($Tests) {
    foreach ($test in @($Tests)) {
        if ($test.hit) { continue }
        $name = "$($test.control.control_type) $($test.control.name)"
        if (-not $test.control.bounds) { "there is no $name on the screen."; continue }
        $found = if ($test.found) { "$($test.found.control_type) '$($test.found.name)' [$($test.found.bounds -join ', ')]" } else { 'nothing' }
        "a hit test at the center of $name ($($test.point -join ', ')) finds $found."
    }
}

# Only the buttons in $Enabled are on. With $NeedsPin no pinned folder is
# selected, and the others say so (#727). Returns what is wrong.
function Test-FilesCommands($Commands, [string[]]$Enabled = @(), [bool]$NeedsPin = $false) {
    foreach ($command in @($Commands)) {
        if ($null -eq $command.enabled) { "there is no button $($command.name)."; continue }
        $expected = $command.name -cin $Enabled
        if ($command.enabled -ne $expected) { "$($command.name) is $(if ($expected) { 'off' } else { 'on' })." }
        $texts = @($command.full_description, $command.help_text)
        $says = $texts -ccontains 'Select a pinned folder first.'
        if ($says -ne ($NeedsPin -and -not $expected)) { "the texts of $($command.name) are '$($texts -join "', '")'." }
    }
}

# Tab once around the window from the focused element, until that element
# has focus again or $Maximum keys, and record each stop's name, control
# type and list. Start from an element whose name and type are unique.
function Get-TabCycle([int]$AppId, [int]$Maximum = 80, [scriptblock]$BeforeKey = $null) {
    $stops = [Collections.Generic.List[object]]::new()
    $first = $null
    for ($i = 0; $i -le $Maximum; $i++) {
        $focused = Get-Focused $AppId
        $stop = [ordered]@{ name = ''; control_type = ''; list = '' }
        if ($focused) {
            $stop.name = $focused.Current.Name
            $stop.control_type = $focused.Current.ControlType.ProgrammaticName -replace '^ControlType\.', ''
            $stop.list = Get-ListContainer $focused
        }
        $key = "$($stop.control_type)|$($stop.name)"
        if ($i -eq 0) { $first = $key } elseif ($key -ceq $first) { return $stops.ToArray() }
        $stops.Add($stop)
        if ($i -lt $Maximum) {
            if ($BeforeKey) { & $BeforeKey }
            Send-Chord $AppId 'Tab'
            Start-Sleep -Milliseconds 150
        }
    }
    throw "Tab did not return to $first within $Maximum keys."
}

# Problems in a Tab cycle of the main window:
# - the archive list is one stop right after the location bar's archive
#   name, itself one stop, without column headers or disclosure buttons (#703);
# - the Files tree is one stop, a tree item, right after Pin Folder to
#   Sidebar (#707);
# - the headings of the menu bar are not stops (#710). The toolbar has its
#   own View button, so one View button is expected.
function Test-TabCycle([object[]]$Stops, [string]$ArchiveName) {
    $problems = [Collections.Generic.List[string]]::new()
    $at = { param($test) @(for ($i = 0; $i -lt $Stops.Count; $i++) { if (& $test $Stops[$i]) { $i } }) }
    $list = @(& $at { param($stop) $stop.list -eq 'archive' })
    $archive = @(& $at { param($stop) $stop.name -ceq $ArchiveName })
    $files = @(& $at { param($stop) $stop.list -eq 'files' })
    if ($list.Count -ne 1) { $problems.Add("The archive list is $($list.Count) Tab stops.") }
    if ($archive.Count -ne 1) { $problems.Add("$ArchiveName is $($archive.Count) Tab stops.") }
    if ($list.Count -ge 1 -and $archive.Count -ge 1 -and $list[0] -ne $archive[0] + 1) {
        $problems.Add("The archive list does not follow $ArchiveName in the Tab order.")
    }
    if ($files.Count -ne 1) { $problems.Add("The Files tree is $($files.Count) Tab stops.") }
    if ($files.Count -ge 1) {
        $stop = $Stops[$files[0]]
        $before = $Stops[($files[0] + $Stops.Count - 1) % $Stops.Count]
        if ($stop.control_type -ne 'TreeItem') { $problems.Add("The Files stop $($stop.name) is a $($stop.control_type), not a TreeItem.") }
        if ($before.name -cne 'Pin Folder to Sidebar') { $problems.Add("The Files tree follows $($before.name) in the Tab order.") }
    }
    foreach ($stop in $Stops) {
        if ($stop.control_type -eq 'DataItem') { $problems.Add("The column header or data item $($stop.name) is a Tab stop.") }
        if ($stop.name -match '^(Expand|Collapse) ') { $problems.Add("The disclosure button $($stop.name) is a Tab stop.") }
        if ($stop.name -ceq 'No archives') { $problems.Add('The notice No archives is a Tab stop.') }
        if ($stop.control_type -eq 'Button' -and $stop.name -cin @('File', 'Edit', 'Go', 'Help', 'Menu')) {
            $problems.Add("The menu heading $($stop.name) is a Tab stop.")
        }
    }
    $views = @(& $at { param($stop) $stop.control_type -eq 'Button' -and $stop.name -ceq 'View' })
    if ($views.Count -gt 1) { $problems.Add('The menu heading View is a Tab stop.') }
    $problems.ToArray()
}

# The File name or Folder box of a system file dialog, when it has the focus.
function Get-FileNameBox {
    $focus = Get-NativeFocus ([ArcForgeDesktop]::GetForegroundWindow())
    if ($focus -and $focus.class -ceq 'Edit' -and $focus.Contains('name') -and $focus.name -in @('File name:', 'Folder:')) { $focus }
}

# Put the path in the dialog's File name or Folder box with the keyboard.
function Enter-DialogPath([int]$AppId, [string]$Path) {
    $trail = [Collections.Generic.List[object]]::new()
    for ($i = 0; $i -lt 16 -and -not (Get-FileNameBox); $i++) {
        $trail.Add((Get-NativeFocus ([ArcForgeDesktop]::GetForegroundWindow())))
        Send-Chord $AppId 'Tab'
        Start-Sleep -Milliseconds 120
    }
    $field = Get-FileNameBox
    if (-not $field) { throw "The dialog name box never took focus. Trail: $($trail | ConvertTo-Json -Compress)" }
    Send-Chord $AppId 'Ctrl+A'
    [ArcForgeDesktop]::TypeText($AppId, $Path)
    $typed = Wait-For 'the typed path in the dialog' {
        $box = Get-FileNameBox
        if ($box -and $box.Contains('value') -and $box.value -ceq $Path) { $box.value }
    } 6
    [ordered]@{ focus_trail = $trail.ToArray(); field = $field.name; value = $typed }
}

# Open popup items with the arrow keys until the label is highlighted.
function Move-MenuTo([int]$AppId, [string]$Label, [string]$Chord = 'Down', [int]$Maximum = 40) {
    for ($i = 0; $i -lt $Maximum; $i++) {
        if ([ArcForgeDesktop]::PopupHighlighted($AppId, $Label)) { return }
        Send-Chord $AppId $Chord
        Start-Sleep -Milliseconds 80
    }
    if ([ArcForgeDesktop]::PopupHighlighted($AppId, $Label)) { return }
    throw "Could not reach $Label by keyboard. Open popups: $([ArcForgeDesktop]::Popups($AppId) -join ' / ')"
}

function Read-ZipEntries([string]$Path) {
    # Python's zipfile reads the archive independently of ArcForge's reader.
    $python = @(Get-Command python, python3 -CommandType Application -ErrorAction SilentlyContinue)
    if ($python.Count -eq 0) { throw 'Python is required to read the saved ZIP independently.' }
    $python = $python[0].Source
    $code = 'import base64,json,sys,zipfile' + "`n" +
        'with zipfile.ZipFile(sys.argv[1]) as z:' + "`n" +
        '    bad = z.testzip()' + "`n" +
        '    print(json.dumps({"bad": bad, "entries": [[i.filename, base64.b64encode(z.read(i)).decode(), i.CRC] for i in z.infolist()]}))'
    $json = & $python -I -c $code $Path
    if ($LASTEXITCODE -ne 0) { throw "Python could not read $Path." }
    $json | ConvertFrom-Json
}

function New-FixtureZip([string]$Path, [System.Collections.Specialized.OrderedDictionary]$Files) {
    $stream = [IO.File]::Open($Path, [IO.FileMode]::CreateNew)
    $archive = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($item in $Files.GetEnumerator()) {
            $entry = $archive.CreateEntry($item.Key, [IO.Compression.CompressionLevel]::NoCompression)
            $entry.LastWriteTime = [DateTimeOffset]::new(2026, 1, 15, 10, 30, 0, [TimeSpan]::Zero)
            $entryStream = $entry.Open()
            try {
                $bytes = [Text.Encoding]::UTF8.GetBytes($item.Value)
                $entryStream.Write($bytes, 0, $bytes.Length)
            } finally { $entryStream.Dispose() }
        }
    } finally { $archive.Dispose() }
}

function Get-ProductIdentity([string]$Application) {
    $build = Join-Path ([IO.Path]::GetDirectoryName($Application)) 'BUILD-INFO.json'
    $identity = [ordered]@{
        application_sha256 = (Get-FileHash -LiteralPath $Application).Hash.ToLowerInvariant()
        driver_commit = $env:GITHUB_SHA
        product_commit = $env:ARCFORGE_PRODUCT_COMMIT
    }
    if (Test-Path -LiteralPath $build) {
        $info = Get-Content -LiteralPath $build -Raw | ConvertFrom-Json
        $identity.product_commit = $info.source_commit
        $identity.source_dirty = $info.source_dirty
        $identity.target = $info.target
    }
    $identity
}

function Get-DesktopIdentity {
    $version = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
    [ordered]@{
        product = $version.ProductName
        display_version = $version.DisplayVersion
        build = "$($version.CurrentBuild).$($version.UBR)"
        architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
        runner_image = $env:ImageOS
        runner_image_version = $env:ImageVersion
        screen = [ArcForgeDesktop]::Screen()
    }
}
