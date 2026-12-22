# Windows and captures shared by the archive folder replays. Dot-source it
# after windows_desktop_input.ps1. The caller sets $app, $width, $height,
# $Output and $shell.

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class FolderDesktop {
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    delegate bool Visit(IntPtr hwnd, IntPtr parameter);
    [DllImport("user32.dll")] static extern bool EnumWindows(Visit visitor, IntPtr parameter);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder name, int capacity);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder name, int capacity);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hwnd, int show);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern uint GetDpiForSystem();
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr dpiContext);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);

    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point pt);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr handle, uint mode);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
    public static bool Click(IntPtr window, int offsetX, int offsetY) {
        Rect rect;
        if (!GetWindowRect(window, out rect)) return false;
        Point pt = new Point { X = offsetX < 0 ? rect.Right + offsetX : rect.Left + offsetX,
                              Y = rect.Top + offsetY };
        if (GetAncestor(WindowFromPoint(pt), 2) != window) return false;
        if (!SetCursorPos(pt.X, pt.Y)) return false;
        mouse_event(2, 0, 0, 0, UIntPtr.Zero);
        mouse_event(4, 0, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(180);
        return true;
    }
    public static void Focus(IntPtr window) {
        if (GetForegroundWindow() == window) return;
        // A transient Alt press lets the desktop return focus to the
        // selected window after another process's file picker exits.
        keybd_event(0x12, 0, 0, UIntPtr.Zero);
        keybd_event(0x12, 0, 2, UIntPtr.Zero);
        SetForegroundWindow(window);
        if (GetForegroundWindow() != window) Click(window, 325, 22);
    }

    public static void Search(IntPtr window) {
        if (GetForegroundWindow() != window) throw new InvalidOperationException("Explorer lost focus.");
        // Both hosted images have a 100% scale Explorer search field.
        if (!Click(window, -106, 65)) throw new InvalidOperationException("Explorer search box is covered.");
        System.Threading.Thread.Sleep(900);
        foreach (char c in "CHECKLIST") {
            if (GetForegroundWindow() != window) throw new InvalidOperationException("Explorer lost focus.");
            Press((byte)c);
        }
        Press(0x0d);
    }
    static void Press(byte key) {
        keybd_event(key, 0, 0, UIntPtr.Zero);
        keybd_event(key, 0, 2, UIntPtr.Zero);
        System.Threading.Thread.Sleep(65);
    }

    // Native menus may extend past the frame on a short desktop.
    public static Rect IncludeMenus(int process, Rect frame) {
        EnumWindows((window, ignored) => {
            if (!IsWindowVisible(window)) return true;
            GetWindowThreadProcessId(window, out uint pid);
            if (pid != process) return true;
            var type = new StringBuilder(60);
            GetClassName(window, type, type.Capacity);
            if (type.ToString() == "#32768" && GetWindowRect(window, out Rect menu)) {
                frame.Left = Math.Min(frame.Left, menu.Left);
                frame.Top = Math.Min(frame.Top, menu.Top);
                frame.Right = Math.Max(frame.Right, menu.Right);
                frame.Bottom = Math.Max(frame.Bottom, menu.Bottom);
            }
            return true;
        }, IntPtr.Zero);
        return frame;
    }

    public static IntPtr Find(int process, string title, string windowClass) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, ignored) => {
            if (!IsWindowVisible(window)) return true;
            GetWindowThreadProcessId(window, out uint pid);
            if (process != 0 && pid != process) return true;
            var text = new StringBuilder(240);
            GetWindowText(window, text, text.Capacity);
            if (text.ToString().IndexOf(title, StringComparison.Ordinal) < 0) return true;
            var type = new StringBuilder(60);
            GetClassName(window, type, type.Capacity);
            if (windowClass != "" && type.ToString() != windowClass) return true;
            found = window;
            return false;
        }, IntPtr.Zero);
        return found;
    }
}
'@


function Save-View([IntPtr]$Window, [string]$Name) {
    if ($Name -ne 'failure-workspace') {
        $null = Wait-For "$Name foreground" {
            [FolderDesktop]::Focus($Window)
            [FolderDesktop]::GetForegroundWindow() -eq $Window
        }
    }
    Start-Sleep -Milliseconds 800
    $bounds = [FolderDesktop+Rect]::new()
    if (-not [FolderDesktop]::GetWindowRect($Window, [ref]$bounds)) { throw "No frame for $Name" }
    if ($Name -eq '05-folder-menu') { $bounds = [FolderDesktop]::IncludeMenus($app.Id, $bounds) }
    $left = [Math]::Max(0, $bounds.Left)
    $top = [Math]::Max(0, $bounds.Top)
    $size = [Drawing.Size]::new(([Math]::Min($width, $bounds.Right) - $left), ([Math]::Min($height, $bounds.Bottom) - $top))
    $bitmap = [Drawing.Bitmap]::new($size.Width, $size.Height)
    try {
        $draw = [Drawing.Graphics]::FromImage($bitmap)
        try {
            $draw.CopyFromScreen($left, $top, 0, 0, $size)
            $bitmap.Save((Join-Path $Output "$Name.png"), [Drawing.Imaging.ImageFormat]::Png)
        } finally { $draw.Dispose() }
    } finally { $bitmap.Dispose() }
}

function Set-Frame([IntPtr]$Window) {
    $null = [FolderDesktop]::ShowWindow($Window, 9)
    $null = [FolderDesktop]::SetWindowPos($Window, [IntPtr]::Zero, 20, 20, [Math]::Min(1380, ($width - 40)), [Math]::Min(960, ($height - 84)), 64)
    Start-Sleep -Seconds 1
}

function Find-View([string]$Path) {
    foreach ($candidate in @($shell.Windows())) {
        try {
            if ($candidate.Document.Folder.Self.Path -eq $Path) { return $candidate }
        } catch { continue }
    }
}
