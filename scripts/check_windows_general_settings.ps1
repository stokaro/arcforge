# Exercise Files row actions on an isolated Win32 desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][string]$Archive,
    [Parameter(Mandatory)][ValidatePattern('^(ArcForgeCapture-[a-f0-9]{32}|Default)$')][string]$ExpectedDesktop
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Use an isolated interactive GitHub-hosted desktop.'
}
[ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
$null = New-Item -ItemType Directory -Path $Output
Add-Type -AssemblyName System.Drawing.Common
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName WindowsBase
$framework = @(
    [System.Windows.Automation.AutomationElement].Assembly.Location,
    [System.Windows.Automation.ControlType].Assembly.Location,
    [System.Windows.Rect].Assembly.Location,
    [System.Drawing.Bitmap].Assembly.Location
) + @(Get-ChildItem -LiteralPath ([IO.Path]::GetDirectoryName([System.Drawing.Bitmap].Assembly.Location)) `
    -Filter 'System.Private.Windows.*.dll' | ForEach-Object FullName)
$assemblyNames = @($framework | ForEach-Object { [IO.Path]::GetFileName($_) })
$references = @(Get-ChildItem -LiteralPath (Join-Path $PSHOME 'ref') -Filter '*.dll' |
    Where-Object { $assemblyNames -notcontains $_.Name } | ForEach-Object FullName) + $framework

Add-Type -ReferencedAssemblies @($references | Sort-Object -Unique) -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Threading;
using System.Windows.Automation;

public static class ArchiveMenuDesktop
{
    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    struct NativePoint
    {
        public int X, Y;
        public NativePoint(int x, int y) { X = x; Y = y; }
    }
    [StructLayout(LayoutKind.Sequential)]
    struct MenuBarInfo
    {
        public uint Size;
        public NativeRect Bounds;
        public IntPtr Menu, Popup;
        public uint Focus;
    }
    delegate bool WindowVisitor(IntPtr hwnd, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumWindows(WindowVisitor visitor, IntPtr state);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder title, int size);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd, out NativeRect bounds);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hwnd, uint command);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder name, int capacity);
    [DllImport("user32.dll")] static extern bool GetMenuBarInfo(IntPtr hwnd, int objectId, int item, ref MenuBarInfo info);
    [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr menu);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)] static extern int GetMenuStringW(IntPtr menu, uint position, StringBuilder label, int size, uint flags);
    [DllImport("user32.dll")] static extern bool GetMenuItemRect(IntPtr hwnd, IntPtr menu, uint position, out NativeRect bounds);
    [DllImport("user32.dll")] static extern uint GetMenuState(IntPtr menu, uint position, uint flags);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out NativeRect bounds);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(NativePoint point);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetWindowPos(IntPtr hwnd, IntPtr order, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr hwnd, uint key, out NativeRect bounds, int length);
    [DllImport("dwmapi.dll")] static extern int DwmFlush();

    public static void SetNativeScale()
    {
        if (SetThreadDpiAwarenessContext(new IntPtr(-4)) == IntPtr.Zero)
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    public static IntPtr Find(int processId, string title)
    {
        IntPtr found = IntPtr.Zero;
        EnumWindows((hwnd, state) => {
            GetWindowThreadProcessId(hwnd, out uint pid);
            if (pid != processId || !IsWindowVisible(hwnd)) return true;
            var text = new StringBuilder(240);
            GetWindowText(hwnd, text, text.Capacity);
            if (text.ToString().IndexOf(title, StringComparison.Ordinal) < 0) return true;
            found = hwnd;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    public static string DescribeWindows(int processId)
    {
        var result = new StringBuilder();
        EnumWindows((hwnd, state) => {
            GetWindowThreadProcessId(hwnd, out uint pid);
            if (pid != processId || !IsWindowVisible(hwnd)) return true;
            var title = new StringBuilder(240);
            var name = new StringBuilder(128);
            GetWindowText(hwnd, title, title.Capacity);
            GetClassName(hwnd, name, name.Capacity);
            result.AppendLine($"{name} | {title} | foreground={hwnd == GetForegroundWindow()}");
            return true;
        }, IntPtr.Zero);
        return result.ToString();
    }

    static void ForPopups(int processId, Func<IntPtr, IntPtr, bool> visitor)
    {
        EnumWindows((hwnd, state) => {
            GetWindowThreadProcessId(hwnd, out uint pid);
            if (pid != processId || !IsWindowVisible(hwnd)) return true;
            var name = new StringBuilder(240);
            GetClassName(hwnd, name, name.Capacity);
            if (name.ToString() != "#32768") return true;
            var info = new MenuBarInfo { Size = (uint)Marshal.SizeOf<MenuBarInfo>() };
            return !GetMenuBarInfo(hwnd, -4, 0, ref info) || info.Menu == IntPtr.Zero || visitor(hwnd, info.Menu);
        }, IntPtr.Zero);
    }

    static string PopupLabel(IntPtr menu, uint position)
    {
        var text = new StringBuilder(256);
        GetMenuStringW(menu, position, text, text.Capacity, 0x400);
        return text.ToString().Split('\t')[0].Replace("&", "").TrimEnd('.', '…');
    }

    public static string PopupLabels(int processId)
    {
        var labels = new StringBuilder();
        ForPopups(processId, (hwnd, menu) => {
            for (uint position = 0; position < GetMenuItemCount(menu); position++)
            {
                string text = PopupLabel(menu, position);
                uint flags = GetMenuState(menu, position, 0x400);
                if (text.Length != 0) labels.Append((flags & 0x80) != 0 ? "[" + text + "] " : text + " ");
            }
            labels.AppendLine();
            return true;
        });
        return labels.ToString();
    }

    public static Rectangle? PopupItem(int processId, string label, bool highlighted)
    {
        Rectangle? match = null;
        ForPopups(processId, (hwnd, menu) => {
            int count = GetMenuItemCount(menu);
            for (uint position = 0; position < count; position++)
            {
                string item = PopupLabel(menu, position);
                if (!String.Equals(item, label, StringComparison.OrdinalIgnoreCase)) continue;
                uint flags = GetMenuState(menu, position, 0x400);
                if (flags == uint.MaxValue || (flags & 3) != 0 || (highlighted && (flags & 0x80) == 0)) continue;
                if (!GetMenuItemRect(hwnd, menu, position, out NativeRect rect)) continue;
                match = Rectangle.FromLTRB(rect.Left, rect.Top, rect.Right, rect.Bottom);
                return false;
            }
            return true;
        });
        return match;
    }

    public static Rectangle Frame(IntPtr hwnd)
    {
        int result = DwmGetWindowAttribute(hwnd, 9, out NativeRect bounds, Marshal.SizeOf<NativeRect>());
        if (result != 0) Marshal.ThrowExceptionForHR(result);
        return Rectangle.FromLTRB(bounds.Left, bounds.Top, bounds.Right, bounds.Bottom);
    }

    public static int[] ClientSize(IntPtr hwnd)
    {
        if (!GetClientRect(hwnd, out NativeRect bounds)) throw new Win32Exception(Marshal.GetLastWin32Error());
        return new[] { bounds.Right, bounds.Bottom };
    }

    public static void MoveWorkspaceIntoCaptureArea(IntPtr hwnd)
    {
        if (!SetWindowPos(hwnd, IntPtr.Zero, 12, 12, 0, 0, 0x0015))
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    static string WindowClass(IntPtr handle)
    {
        var name = new StringBuilder(128);
        GetClassName(handle, name, name.Capacity);
        return name.ToString();
    }

    public static string ClickVisibleCaption(IntPtr owner)
    {
        // Raise this test's own workspace above the runner overlay only for a
        // real hit-tested click. Restore its normal z-order before observation.
        var previousClass = WindowClass(GetForegroundWindow());
        var topmost = new IntPtr(-1);
        var normal = new IntPtr(-2);
        const uint preserveGeometryWithoutActivation = 0x0013;
        if (!SetWindowPos(owner, topmost, 0, 0, 0, 0, preserveGeometryWithoutActivation))
            throw new Win32Exception(Marshal.GetLastWin32Error());
        try {
            DwmFlush();
            var frame = Frame(owner);
            int x = frame.Left + frame.Width / 2;
            int y = frame.Top + 12;
            var hit = WindowFromPoint(new NativePoint(x, y));
            if (hit != owner)
                return $"Temporary topmost caption is covered by {WindowClass(hit)}; foreground was {previousClass}.";
            if (!SetCursorPos(x, y))
                throw new Win32Exception(Marshal.GetLastWin32Error());
            if (WindowFromPoint(new NativePoint(x, y)) != owner) return "Caption moved before click.";
            mouse_event(0x0002u, 0, 0, 0, UIntPtr.Zero);
            try { Thread.Sleep(35); }
            finally { mouse_event(0x0004u, 0, 0, 0, UIntPtr.Zero); }
            return $"Clicked the visible workspace caption; foreground was {previousClass}.";
        } finally {
            if (!SetWindowPos(owner, normal, 0, 0, 0, 0, preserveGeometryWithoutActivation))
                throw new Win32Exception(Marshal.GetLastWin32Error());
        }
    }

    public static bool FrameReady(IntPtr hwnd, bool dark)
    {
        var frame = Frame(hwnd);
        if (GetForegroundWindow() != hwnd || frame.Left < 0 || frame.Top < 0 ||
            frame.Right > GetSystemMetrics(0) || frame.Bottom > GetSystemMetrics(1))
            return false;
        DwmFlush();
        // Sample padding away from the caption buttons and status text.
        using var bitmap = new Bitmap(2, 1);
        using var graphics = Graphics.FromImage(bitmap);
        var pixelSize = new Size(1, 1);
        graphics.CopyFromScreen(frame.Right - 15, frame.Top + frame.Height * 3 / 4, 0, 0, pixelSize);
        graphics.CopyFromScreen(frame.Left + frame.Width / 2, frame.Bottom - 9, 1, 0, pixelSize);
        return MatchesTheme(bitmap.GetPixel(0, 0), dark) && MatchesTheme(bitmap.GetPixel(1, 0), dark);
    }

    static bool MatchesTheme(Color pixel, bool dark) => dark
        ? pixel.R < 125 && pixel.G < 125 && pixel.B < 125
        : pixel.R > 175 && pixel.G > 175 && pixel.B > 175;

    public static void Key(IntPtr hwnd, int key, int modifier) => Key(hwnd, key, modifier, false);

    public static void Key(IntPtr hwnd, int key, int modifier, bool shift)
    {
        if (GetForegroundWindow() != hwnd) throw new InvalidOperationException("The input window has lost focus.");
        if (modifier != 0) keybd_event((byte)modifier, 0, 0, UIntPtr.Zero);
        if (shift)
        {
            keybd_event(0x10, 0, 0, UIntPtr.Zero);
            Thread.Sleep(100);
        }
        uint flags = key >= 0x25 && key <= 0x28 ? 1u : 0u;
        keybd_event((byte)key, 0, flags, UIntPtr.Zero);
        Thread.Sleep(shift ? 160 : 45);
        keybd_event((byte)key, 0, flags | 2, UIntPtr.Zero);
        if (shift) keybd_event(0x10, 0, 2, UIntPtr.Zero);
        if (modifier != 0) keybd_event((byte)modifier, 0, 2, UIntPtr.Zero);
    }

    public static string FocusedSaveFileName(IntPtr dialog)
    {
        if (GetForegroundWindow() != dialog) return null;
        var root = AutomationElement.FromHandle(dialog);
        // The Common Item Dialog exposes its focused file-name editor as a Pane.
        var fields = root.FindAll(TreeScope.Descendants,
            new PropertyCondition(AutomationElement.AutomationIdProperty, "1001"));
        foreach (AutomationElement field in fields)
        {
            var info = field.Current;
            if (info.HasKeyboardFocus && info.IsEnabled && !info.IsOffscreen)
                return info.Name;
        }
        return null;
    }

    public static void TypeFileName(IntPtr dialog, string originalName, string originalStem, string value)
    {
        var current = FocusedSaveFileName(dialog);
        if (current != originalName && current != originalStem)
            throw new InvalidOperationException("The native file-name editor lost focus.");
        foreach (char character in value)
            if (!((character >= 'A' && character <= 'Z') || (character >= 'a' && character <= 'z') ||
                character == ' ' || character == '.'))
                throw new ArgumentException("The synthetic filename must contain only ASCII letters, spaces, and periods.");
        Key(dialog, 0x41, 0x11);
        foreach (char character in value)
        {
            int key = character == ' ' ? 0x20 : character == '.' ? 0xbe : char.ToUpperInvariant(character);
            Key(dialog, key, 0, char.IsUpper(character));
        }
    }

    public static string DescribeValueControls(IntPtr dialog)
    {
        var root = AutomationElement.FromHandle(dialog);
        var result = new StringBuilder();
        foreach (AutomationElement field in root.FindAll(TreeScope.Descendants, Condition.TrueCondition))
        {
            var info = field.Current;
            var type = info.ControlType;
            bool hasValue = field.TryGetCurrentPattern(ValuePattern.Pattern, out object pattern);
            if (!hasValue && type != ControlType.Edit && type != ControlType.ComboBox && !info.HasKeyboardFocus)
                continue;
            string value = hasValue ? ((ValuePattern)pattern).Current.Value : "<no ValuePattern>";
            result.AppendLine($"{type.ProgrammaticName} | {info.AutomationId} | {info.Name} | {value} | focused={info.HasKeyboardFocus}");
        }
        return result.ToString();
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    static extern IntPtr ILCreateFromPathW(string path);
    [DllImport("shell32.dll")] static extern IntPtr ILFindLastID(IntPtr item);
    [DllImport("shell32.dll")] static extern void ILFree(IntPtr item);
    [DllImport("shell32.dll")]
    static extern int SHOpenFolderAndSelectItems(IntPtr folder, uint count, IntPtr[] children, uint flags);
    [DllImport("ole32.dll")] static extern int CoInitializeEx(IntPtr reserved, uint apartment);
    [DllImport("ole32.dll")] static extern void CoUninitialize();

    public static int NativeRevealControl(string path, bool explicitChild)
    {
        int result = unchecked((int)0x80004005);
        var worker = new Thread(() => {
            int initialized = CoInitializeEx(IntPtr.Zero, 2);
            if (initialized < 0) { result = initialized; return; }
            var item = ILCreateFromPathW(path);
            IntPtr parent = IntPtr.Zero;
            try
            {
                if (item == IntPtr.Zero) return;
                if (!explicitChild) result = SHOpenFolderAndSelectItems(item, 0, null, 0);
                else
                {
                    parent = ILCreateFromPathW(System.IO.Path.GetDirectoryName(path));
                    if (parent != IntPtr.Zero)
                        result = SHOpenFolderAndSelectItems(parent, 1, new[] { ILFindLastID(item) }, 0);
                }
            }
            finally
            {
                if (parent != IntPtr.Zero) ILFree(parent);
                if (item != IntPtr.Zero) ILFree(item);
                CoUninitialize();
            }
        });
        worker.SetApartmentState(ApartmentState.STA);
        worker.Start();
        worker.Join();
        return result;
    }

    public static string[] ExplorerSelection(IntPtr window, string uniqueAncestor, string folder)
    {
        if (window == IntPtr.Zero) return null;
        var name = new StringBuilder(128);
        GetClassName(window, name, name.Capacity);
        if (name.ToString() != "CabinetWClass" && name.ToString() != "ExploreWClass") return null;
        var root = AutomationElement.FromHandle(window);
        var files = root.FindFirst(TreeScope.Descendants,
            new PropertyCondition(AutomationElement.NameProperty, "Items View"));
        if (files == null || root.FindFirst(TreeScope.Descendants,
                new PropertyCondition(AutomationElement.NameProperty, uniqueAncestor)) == null ||
            root.FindFirst(TreeScope.Descendants,
                new PropertyCondition(AutomationElement.NameProperty, folder)) == null)
            return null;

        var result = new System.Collections.Generic.List<string>();
        foreach (AutomationElement item in files.FindAll(TreeScope.Descendants,
            new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.ListItem)))
        {
            if (item.TryGetCurrentPattern(SelectionItemPattern.Pattern, out object pattern))
            {
                var selection = (SelectionItemPattern)pattern;
                result.Add(item.Current.Name + "|" + selection.Current.IsSelected);
            }
        }
        return result.ToArray();
    }

    public static bool IsOwnedFileDialog(IntPtr dialog, IntPtr owner)
    {
        var name = new StringBuilder(128);
        GetClassName(dialog, name, name.Capacity);
        return GetWindow(dialog, 4) == owner && name.ToString() == "#32770";
    }

    public static void Move(IntPtr owner, int x, int y)
    {
        GetWindowThreadProcessId(owner, out uint ownerPid);
        GetWindowThreadProcessId(GetForegroundWindow(), out uint foregroundPid);
        if (ownerPid == 0 || foregroundPid != ownerPid)
            throw new InvalidOperationException("The menu owner lost focus.");
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        Thread.Sleep(60);
    }

    public static void ClickHighlightedPopupItem(IntPtr owner, int pid, string label)
    {
        var candidate = PopupItem(pid, label, true);
        if (candidate == null) throw new InvalidOperationException("The selected popup row has disappeared.");
        var item = candidate.Value;
        int x = item.Left + item.Width / 2, y = item.Top + item.Height / 2;
        Move(owner, x, y);
        var current = PopupItem(pid, label, true);
        var hit = WindowFromPoint(new NativePoint(x, y));
        var className = new StringBuilder(128);
        GetClassName(hit, className, className.Capacity);
        GetWindowThreadProcessId(hit, out uint hitPid);
        if (GetForegroundWindow() != owner || current != item || hitPid != pid || className.ToString() != "#32768")
            throw new InvalidOperationException("The selected native popup row was no longer under the pointer.");
        mouse_event(0x0002u, 0, 0, 0, UIntPtr.Zero);
        try { Thread.Sleep(45); }
        finally { mouse_event(0x0004u, 0, 0, 0, UIntPtr.Zero); }
    }

    public static void ClickWorkspace(IntPtr owner, int x, int y, bool secondary)
    {
        Move(owner, x, y);
        if (GetForegroundWindow() != owner || WindowFromPoint(new NativePoint(x, y)) != owner)
            throw new InvalidOperationException("The app control is not under the pointer.");
        mouse_event(secondary ? 0x0008u : 0x0002u, 0, 0, 0, UIntPtr.Zero);
        try { Thread.Sleep(35); }
        finally { mouse_event(secondary ? 0x0010u : 0x0004u, 0, 0, 0, UIntPtr.Zero); }
    }

    public static void Scroll(IntPtr owner, int x, int y, int delta)
    {
        Move(owner, x, y);
        if (GetForegroundWindow() != owner || WindowFromPoint(new NativePoint(x, y)) != owner)
            throw new InvalidOperationException("The catalog is not under the pointer.");
        mouse_event(0x0800u, 0, 0, unchecked((uint)delta), UIntPtr.Zero);
    }

    public static void Capture(IntPtr hwnd, string file)
    {
        SaveFrame(Frame(hwnd), file);
    }

    static void SaveFrame(Rectangle frame, string file)
    {
        DwmFlush();
        using var bitmap = new Bitmap(frame.Width, frame.Height);
        using var graphics = Graphics.FromImage(bitmap);
        graphics.CopyFromScreen(frame.Location, Point.Empty, frame.Size);
        bitmap.Save(file, ImageFormat.Png);
    }

    static string PrivacyTextMask(Bitmap capture, Rectangle area, bool light = false)
    {
        // Match glyphs across the runner's changing background gradient.
        var mask = new byte[area.Width * area.Height];
        for (int y = 0; y < area.Height; y++)
            for (int x = 0; x < area.Width; x++)
            {
                var green = capture.GetPixel(area.X + x, area.Y + y).G;
                var text = light ? green > 150 : green <= 76;
                mask[y * area.Width + x] = text ? (byte)0 : (byte)255;
            }
        return Convert.ToHexString(SHA256.HashData(mask)).ToLowerInvariant();
    }

    public static int[] ReadHostedPrivacySwitches(string screenshot, bool finalPage)
    {
        using var bitmap = new Bitmap(screenshot);
        if (bitmap.Width != 1024 || bitmap.Height != 768
            || PrivacyTextMask(bitmap, new Rectangle(545, 107, 370, 55))
                != "379e0c40b5a5cad3223b9db322ed537ca7e070f11476697889b76e297e6c13fb")
            throw new InvalidOperationException("The hosted Windows privacy page changed.");
        var button = PrivacyTextMask(bitmap, new Rectangle(832, 646, 73, 22), light: true);
        bool expected = finalPage
            ? button == "bd4d6af05e48000cd90d2a602d44e548b0f6f9149d64a504b68b04f31c82ce22"
                || button == "7a9ed5180c43c0da2906286afbc428b1c31ba590c8596d4a5079b10e81f543ef"
            : button == "443a258e4297db9ad5bd1e460769a0560bb32a605bfa5d5d0e8996ff31545782";
        if (!expected)
            throw new InvalidOperationException("The hosted Windows privacy action changed.");

        var switches = new System.Collections.Generic.List<int>();
        // The text around a switch can reflow after a setting changes. Match
        // both the track and its Yes/No label before trusting its current row.
        for (int y = 250; y < 625; y++)
        {
            bool on = bitmap.GetPixel(555, y).ToArgb() == Color.FromArgb(0, 120, 215).ToArgb()
                && bitmap.GetPixel(582, y).ToArgb() == Color.White.ToArgb();
            bool off = bitmap.GetPixel(560, y).G <= 76 && bitmap.GetPixel(574, y).G >= 180;
            if (!on && !off) continue;
            var label = PrivacyTextMask(bitmap, new Rectangle(599, y - 8, 30, 17));
            if (on && label == "529f8f6ad65958b53f60dce54b30ab056f012d95452c6f4f243cbc1e039cb4f1")
                switches.Add(y);
            else if (off && label == "cb6f76ab83fdf4c60603e7fcb63f613f40c014fb69930858f6427eb6b9e5b673")
                switches.Add(-y);
        }
        return switches.ToArray();
    }

    public static void CaptureSettledPopup(IntPtr hwnd, int pid, Rectangle item, string file)
    {
        using var sample = new Bitmap(3, 1);
        using var graphics = Graphics.FromImage(sample);
        var pixel = new Size(1, 1);
        var deadline = DateTime.UtcNow.AddSeconds(3);
        var previous = (0, 0, 0);
        int settled = 0;
        // The native menu bounds are available before DWM finishes its fade.
        // Wait until pixels across the rendered row hold steady.
        while (DateTime.UtcNow < deadline)
        {
            DwmFlush();
            int y = item.Top + item.Height / 2;
            graphics.CopyFromScreen(item.Left + 6, y, 0, 0, pixel);
            graphics.CopyFromScreen(item.Left + item.Width / 2, y, 1, 0, pixel);
            graphics.CopyFromScreen(item.Right - 6, y, 2, 0, pixel);
            var colors = (sample.GetPixel(0, 0).ToArgb(), sample.GetPixel(1, 0).ToArgb(), sample.GetPixel(2, 0).ToArgb());
            settled = colors == previous ? settled + 1 : 0;
            if (settled == 4)
            {
                var frame = Frame(hwnd);
                ForPopups(pid, (popup, menu) => {
                    if (GetWindowRect(popup, out NativeRect bounds))
                        frame = Rectangle.Union(frame, Rectangle.FromLTRB(bounds.Left, bounds.Top, bounds.Right, bounds.Bottom));
                    return true;
                });
                SaveFrame(Rectangle.Intersect(frame, new Rectangle(0, 0, GetSystemMetrics(0), GetSystemMetrics(1))), file);
                return;
            }
            previous = colors;
            Thread.Sleep(50);
        }
        throw new TimeoutException("The composed native popup never settled.");
    }
}
'@

function Wait-For([string]$Description, [scriptblock]$Probe) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 15) {
        try {
            $observed = & $Probe
            if ($observed) { return $observed }
        } catch [System.Windows.Automation.ElementNotAvailableException] { }
        Start-Sleep -Milliseconds 100
    }
    throw "Timed out waiting for $Description."
}

function Find-Control([IntPtr]$Window, [string]$Name, [System.Windows.Automation.ControlType]$Type = $null) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    if ($Type) {
        $typeCondition = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty, $Type)
        $condition = [System.Windows.Automation.AndCondition]::new(
            [System.Windows.Automation.Condition[]]@($condition, $typeCondition))
    }
    $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
}

function Read-Controls([IntPtr]$Window) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name }
}

function Visible-Control(
    [IntPtr]$Window,
    [string]$Name,
    [System.Windows.Automation.ControlType]$Type = $null
) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    $any = [System.Windows.Automation.Condition]::TrueCondition
    foreach ($candidate in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $any)) {
        $current = $candidate.Current
        if (($Name -eq '' -or ([string]$current.Name).TrimEnd('…') -eq $Name) -and
            (-not $Type -or $current.ControlType -eq $Type) -and
            -not $current.IsOffscreen -and $current.IsEnabled) {
            return $candidate
        }
    }
}

function Dismiss-HostedRunnerSetup {
    $before = [ArcForgeCaptureDesktop]::Foreground()
    $setup = 'Windows.UI.Core.CoreWindow / WWAHost / Microsoft.Windows.CloudExperienceHost_cw5n1h2txyewy'
    $observation = [ordered]@{ before = $before; outcome = 'setup-not-foreground' }
    if ($before -ine $setup) { return $observation }

    $window = [ArchiveMenuDesktop]::GetForegroundWindow()
    if ([ArcForgeCaptureDesktop]::Foreground() -ine $setup -or
        [ArchiveMenuDesktop]::GetForegroundWindow() -ne $window) {
        $observation.outcome = 'setup-lost-foreground-before-observation'
        return $observation
    }
    try {
        Capture-Window $window 'runner-setup-before'
    } catch {
        $observation.capture_error_type = $_.Exception.GetType().Name
    }

    $root = [System.Windows.Automation.AutomationElement]::FromHandle($window)
    $safeLabels = @('Skip for now', 'Remind me later', 'Maybe later', 'Not now')
    $types = @([System.Windows.Automation.ControlType]::Button, [System.Windows.Automation.ControlType]::Hyperlink)
    $visibleActions = @(foreach ($control in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition)) {
        $current = $control.Current
        if ($current.ProcessId -eq $root.Current.ProcessId -and $current.ControlType -in $types -and
            $current.IsEnabled -and -not $current.IsOffscreen) {
            $control
        }
    })
    $observation.visible_actions = @($visibleActions | ForEach-Object {
        @{ name = $_.Current.Name; role = $_.Current.ControlType.ProgrammaticName }
    })
    $choices = @($visibleActions | Where-Object { $_.Current.Name.Trim() -iin $safeLabels })
    $observation.skip_controls = $choices.Count
    $observation.outcome = 'no-unique-safe-dismissal'
    if ($choices.Count -ne 1 -or [ArchiveMenuDesktop]::GetForegroundWindow() -ne $window -or
        [ArcForgeCaptureDesktop]::Foreground() -ine $setup) {
        return $observation
    }

    $invoke = $null
    $observation.control = $choices[0].Current.Name.Trim()
    if (-not $choices[0].TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$invoke)) {
        $observation.outcome = 'dismissal-does-not-expose-invoke'
        return $observation
    }
    $invoke.Invoke()
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 125
        $observation.after = [ArcForgeCaptureDesktop]::Foreground()
    } while ($observation.after -ieq $setup -and $clock.Elapsed.TotalSeconds -lt 6)
    $observation.outcome = if ($observation.after -ieq $setup) { 'setup-still-foreground' } else { 'foreground-changed' }
    return $observation
}

function Get-HostedPrivacyFrame([IntPtr]$Window, [string]$Setup) {
    if ([ArchiveMenuDesktop]::GetForegroundWindow() -ne $Window -or [ArcForgeCaptureDesktop]::Foreground() -ine $Setup) {
        throw 'The verified Windows setup window lost the foreground.'
    }
    $frame = [ArchiveMenuDesktop]::Frame($Window)
    if ($frame.Width -ne 1024 -or $frame.Height -ne 768) {
        throw 'The verified Windows setup window changed size.'
    }
    return $frame
}

function Disable-HostedPrivacyOptions([IntPtr]$Window, [string]$Setup, [int]$Count, [bool]$FinalPage, $PageReport) {
    $previousEnabled = $null
    for ($index = 0; $index -le $Count; $index++) {
        $frame = Get-HostedPrivacyFrame $Window $Setup
        # The final button mask includes the focused blue background. Reproduce
        # the same hover as after Next. Keep the pointer off Next on page one.
        if ($FinalPage) {
            [ArchiveMenuDesktop]::Move($Window, ($frame.Left + 867), ($frame.Top + 657))
        } else {
            [ArchiveMenuDesktop]::Move($Window, ($frame.Left + 513), ($frame.Top + 80))
        }
        $scene = "runner-privacy-$($PageReport.name)-$index"
        Capture-Window $Window $scene
        $positions = @([ArchiveMenuDesktop]::ReadHostedPrivacySwitches((Join-Path $Output "$scene.png"), $FinalPage))
        $enabled = @($positions | Where-Object { $_ -gt 0 })
        $PageReport.observed += ,$positions
        # Turning off Personalized offers shortens its explanation and
        # exposes a third switch that was already disabled on the first page.
        $visible = if ($FinalPage -and $enabled.Count -eq 0) { 3 } else { $Count }
        if ($positions.Count -ne $visible -or ($FinalPage -and $enabled.Count -gt 1) -or
            ($null -ne $previousEnabled -and $enabled.Count -ne ($previousEnabled - 1))) {
            throw 'The known privacy switches did not change from Yes to No one at a time.'
        }
        if ($enabled.Count -eq 0) { return }
        $previousEnabled = $enabled.Count
        $frame = Get-HostedPrivacyFrame $Window $Setup
        [ArchiveMenuDesktop]::ClickWorkspace($Window, ($frame.Left + 572), ($frame.Top + $enabled[-1]), $false)
        Start-Sleep -Milliseconds 350
    }
    throw 'Some optional privacy settings were still on.'
}

function Complete-HostedPrivacySetup($Observation) {
    $setup = 'Windows.UI.Core.CoreWindow / WWAHost / Microsoft.Windows.CloudExperienceHost_cw5n1h2txyewy'
    $window = [ArchiveMenuDesktop]::GetForegroundWindow()
    $Observation.before = [ArcForgeCaptureDesktop]::Foreground()
    if ($Observation.before -ine $setup) { return }

    # This branch runs only on a disposable GitHub-hosted Windows desktop.
    # Require the known groups of switches and a visible No for every
    # optional setting before choosing Accept.
    $Observation.outcome = 'checking-first-page'
    $Observation.first = [ordered]@{ name = 'first'; observed = @() }
    Disable-HostedPrivacyOptions $window $setup 3 $false $Observation.first
    $frame = Get-HostedPrivacyFrame $window $setup
    [ArchiveMenuDesktop]::ClickWorkspace($window, ($frame.Left + 867), ($frame.Top + 657), $false)
    Start-Sleep -Seconds 2

    $Observation.outcome = 'checking-final-page'
    $Observation.final = [ordered]@{ name = 'final'; observed = @() }
    Disable-HostedPrivacyOptions $window $setup 2 $true $Observation.final
    $frame = Get-HostedPrivacyFrame $window $setup
    [ArchiveMenuDesktop]::ClickWorkspace($window, ($frame.Left + 867), ($frame.Top + 657), $false)
    $Observation.outcome = 'all-optional-settings-off-accepted'
    $Observation.after = Wait-For 'Windows to leave the verified privacy setup' {
        $active = [ArcForgeCaptureDesktop]::Foreground()
        if ($active -and $active -ine $setup) { return $active }
    }
}

function Click-Visible([IntPtr]$Window, $Control, [switch]$Secondary) {
    $bounds = $Control.Current.BoundingRectangle
    if ($bounds.IsEmpty -or $bounds.Width -lt 2 -or $bounds.Height -lt 2) {
        throw "$($Control.Current.Name) has no visible hit target."
    }
    [ArchiveMenuDesktop]::ClickWorkspace($Window, [int]($bounds.Left + $bounds.Width / 2),
        [int]($bounds.Top + $bounds.Height / 2), $Secondary.IsPresent)
}

function Capture-Window([IntPtr]$Window, [string]$Name) {
    [ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
    [ArchiveMenuDesktop]::Capture($Window, (Join-Path $Output "$Name.png"))
}

[ArchiveMenuDesktop]::SetNativeScale()
$env:ARCFORGE_PORTABLE_HOME = Join-Path $Output 'portable'
$null = New-Item -ItemType Directory -Path $env:ARCFORGE_PORTABLE_HOME
$target = [IO.Path]::GetDirectoryName($Archive)
$fixtureRoot = [IO.Path]::GetDirectoryName($target)
$pinnedLabel = 'Replay files'
$targetLabel = [IO.Path]::GetFileName($target)
$newSibling = 'Refreshed.zip'
$siblingPath = Join-Path $target $newSibling
$pathHex = [Convert]::ToHexString([Text.Encoding]::Unicode.GetBytes($fixtureRoot)).ToLowerInvariant()
$settings = @{
    appearance = 'light'
    window = @{ width = 900; height = 660 }
    pane_sizes = @{ favorites = 205; inspector = 275 }
    favorite_places = @(@{
        label = $pinnedLabel
        path = @{ encoding = 'windows-wide-le-hex'; value = $pathHex }
    })
}
$settings | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $env:ARCFORGE_PORTABLE_HOME 'settings.json')
$originalName = [IO.Path]::GetFileName($Archive)
$originalStem = [IO.Path]::GetFileNameWithoutExtension($Archive)
$newName = 'Renamed Archive.zip'
$destination = Join-Path ([IO.Path]::GetDirectoryName($Archive)) $newName
$fixtureHash = (Get-FileHash -LiteralPath $Archive).Hash
$report = [ordered]@{
    status = 'failed'; source = $env:SOURCE; os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    stage = 'launch'; desktop = $ExpectedDesktop; steps = [ordered]@{}
}
$process = $null
$workspace = [IntPtr]::Zero
$renameLabel = 'Rename archive'
$entry = 'KeepMarker.txt'
$row = [System.Windows.Automation.ControlType]::DataItem
$listItem = [System.Windows.Automation.ControlType]::ListItem

function Files-Row([string]$Name) {
    Visible-Control $workspace $Name $listItem
}

function Invoke-FilesRowCommand([string]$RowName, [string]$Label, [string]$Frame) {
    $rowControl = Wait-For "visible Files row: $RowName" { Files-Row $RowName }
    Click-Visible $workspace $rowControl -Secondary
    $menuItem = Wait-For "enabled native Files action: $Label" {
        [ArchiveMenuDesktop]::PopupItem($process.Id, $Label, $false)
    }
    $itemX = $menuItem.Left + [int]($menuItem.Width / 2)
    [ArchiveMenuDesktop]::Move($workspace, $itemX, $menuItem.Top - 2)
    [ArchiveMenuDesktop]::Move($workspace, $itemX, $menuItem.Top + [int]($menuItem.Height / 2))
    $null = Wait-For "highlighted native Files action: $Label" {
        [ArchiveMenuDesktop]::PopupItem($process.Id, $Label, $true)
    }
    if ($Frame) {
        [ArchiveMenuDesktop]::CaptureSettledPopup($workspace, $process.Id, $menuItem,
            (Join-Path $Output "$Frame.png"))
    }
    [ArchiveMenuDesktop]::ClickHighlightedPopupItem($workspace, $process.Id, $Label)
}

function Open-NativeRename {
    Invoke-FilesRowCommand $originalName $renameLabel ''
    Wait-For 'the focused, owned Rename file picker' {
        $active = [ArchiveMenuDesktop]::GetForegroundWindow()
        $title = "Rename $([char]0x201c)$originalName$([char]0x201d)"
        $handle = [ArchiveMenuDesktop]::Find($process.Id, $title)
        if ($active -ne $workspace -and $active -eq $handle -and
            [ArchiveMenuDesktop]::IsOwnedFileDialog($active, $workspace)) { $active }
    }
}

function Find-RecycledFixture($Shell, [string]$Path) {
    $bin = $Shell.NameSpace(10)
    if (-not $bin) { return }
    $folder = [IO.Path]::GetDirectoryName($Path)
    $name = [IO.Path]::GetFileName($Path)
    $stem = [IO.Path]::GetFileNameWithoutExtension($Path)
    foreach ($item in $bin.Items()) {
        $origin = $item.ExtendedProperty('System.Recycle.DeletedFrom')
        if ($origin -ieq $folder -and $item.Name -iin @($name, $stem)) {
            return $item
        }
    }
}

try {
    if ($ExpectedDesktop -ceq 'Default') {
        $report.stage = 'check runner setup'
        $report.runner_setup = Dismiss-HostedRunnerSetup
        $report.runner_privacy = [ordered]@{ outcome = 'setup-not-foreground' }
        Complete-HostedPrivacySetup $report.runner_privacy
        $report.stage = 'launch'
    }
    if (Test-Path -LiteralPath $destination) { throw 'The synthetic rename target must be vacant.' }
    $privateTemp = (New-Item -ItemType Directory -Path (Join-Path $Output 'arcforge-temp')).FullName
    $process = Start-Process -FilePath $Application -ArgumentList ('"{0}"' -f $Archive) -PassThru `
        -Environment @{ TEMP = $privateTemp; TMP = $privateTemp }
    $report.private_temporary_directory = $true
    $workspace = Wait-For 'the original archive workspace and row' {
        $window = [ArchiveMenuDesktop]::Find($process.Id, $originalName)
        if ($window -ne [IntPtr]::Zero -and (Find-Control $window $entry $row)) { $window }
    }
    [ArchiveMenuDesktop]::MoveWorkspaceIntoCaptureArea($workspace)
    if ([ArchiveMenuDesktop]::GetForegroundWindow() -ne $workspace) {
        $null = [ArchiveMenuDesktop]::SetForegroundWindow($workspace)
        if ([ArchiveMenuDesktop]::GetForegroundWindow() -ne $workspace) {
            $report.startup_activation = [ArchiveMenuDesktop]::ClickVisibleCaption($workspace)
        }
    }
    $null = Wait-For 'foreground focus after activating the original archive' {
        [ArchiveMenuDesktop]::GetForegroundWindow() -eq $workspace
    }
    $null = Wait-For 'the composed archive workspace' { [ArchiveMenuDesktop]::FrameReady($workspace, $false) }
    $report.dpi = [ArchiveMenuDesktop]::GetDpiForWindow($workspace)
    $report.client_pixels = [ArchiveMenuDesktop]::ClientSize($workspace)

    $report.stage = 'refresh'
    $pinned = Wait-For 'the synthetic pinned root' { Files-Row $pinnedLabel }
    $targetRow = Files-Row $targetLabel
    if (-not $targetRow) {
        Click-Visible $workspace $pinned
        $targetRow = Wait-For 'the nested directory row' { Files-Row $targetLabel }
    }
    if (-not (Files-Row $originalName)) {
        Click-Visible $workspace $targetRow
        $null = Wait-For 'the initially indexed archive' { Files-Row $originalName }
    }
    Click-Visible $workspace (Files-Row $targetLabel)
    $null = Wait-For 'that the collapsed directory hides its original archive' { -not (Files-Row $originalName) }
    if (Test-Path -LiteralPath $siblingPath) { throw 'The refreshed fixture must start vacant.' }
    Copy-Item -LiteralPath $Archive -Destination $siblingPath
    Click-Visible $workspace (Files-Row $targetLabel)
    $null = Wait-For 'the original archive after reopening the cached folder' { Files-Row $originalName }
    if (Files-Row $newSibling) { throw 'The sibling was already discovered before manual Refresh.' }
    Capture-Window $workspace '01-cached-files'
    Invoke-FilesRowCommand $targetLabel 'Refresh folder' '02-native-refresh-menu'
    $null = Wait-For 'the new sibling after the explicit native Refresh Folder action' { Files-Row $newSibling }
    if ([ArchiveMenuDesktop]::Find($process.Id, "$originalName - ArcForge") -ne $workspace -or
        (Get-FileHash -LiteralPath $Archive).Hash -cne $fixtureHash -or
        (Get-FileHash -LiteralPath $siblingPath).Hash -cne $fixtureHash) {
        throw 'Refresh changed the open workspace or synthetic ZIP bytes.'
    }
    Capture-Window $workspace '03-refreshed-files'
    $report.steps.native_row_refresh_observed_new_archive = $true

    if ($env:ARCFORGE_REVEAL_CASE -cnotin @('stable', 'restored')) { throw 'Expected an explicit Reveal case.' }
    $report.reveal_case = $env:ARCFORGE_REVEAL_CASE
    $siblingName = $originalName
    $revealName = $newSibling
    $revealPath = $siblingPath
    if ($env:ARCFORGE_REVEAL_CASE -eq 'restored') {
        $report.stage = 'cancel'
        $dialog = Open-NativeRename
        Capture-Window $dialog '04-native-rename-picker'
        [ArchiveMenuDesktop]::Key($dialog, 0x1B, 0)
        $null = Wait-For 'the original archive after Escape' {
            [ArchiveMenuDesktop]::GetForegroundWindow() -eq $workspace -and
                [ArchiveMenuDesktop]::Find($process.Id, "$originalName - ArcForge") -eq $workspace
        }
        if ((Get-FileHash -LiteralPath $Archive).Hash -cne $fixtureHash -or (Test-Path -LiteralPath $destination)) {
            throw 'Cancel changed the synthetic archive or destination.'
        }
        Capture-Window $workspace '05-canceled-rename'
        $report.steps.cancel_preserved_path_and_focus = $true

        $report.stage = 'rename'
        $dialog = Open-NativeRename
        $report.initial_file_name = Wait-For 'the focused editor with the current archive filename' {
            $observed = [ArchiveMenuDesktop]::FocusedSaveFileName($dialog)
            if ($observed -cin @($originalName, $originalStem)) { $observed }
        }
        [ArchiveMenuDesktop]::TypeFileName($dialog, $originalName, $originalStem, $newName)
        $null = Wait-For 'the exact new name in the native chooser' {
            [ArchiveMenuDesktop]::FocusedSaveFileName($dialog) -ceq $newName
        }
        Capture-Window $dialog '06-new-archive-name'
        [ArchiveMenuDesktop]::Key($dialog, 0x0D, 0)
        $null = Wait-For 'the renamed archive reopens in the same archive workspace' {
            (Test-Path -LiteralPath $destination -PathType Leaf) -and -not (Test-Path -LiteralPath $Archive) -and
                [ArchiveMenuDesktop]::GetForegroundWindow() -eq $workspace -and
                [ArchiveMenuDesktop]::Find($process.Id, "$newName - ArcForge") -eq $workspace -and
                (Find-Control $workspace $entry $row)
        }
        if ((Get-FileHash -LiteralPath $destination).Hash -cne $fixtureHash -or
            (Get-FileHash -LiteralPath $siblingPath).Hash -cne $fixtureHash) {
            throw 'The renamed ZIP bytes differ from the original.'
        }
        Capture-Window $workspace '07-renamed-archive'
        $report.steps.renamed_on_same_surface = $true
        $report.steps.archive_bytes_unchanged = $true
        $report.stage = 'recycle'
        $shell = New-Object -ComObject Shell.Application
        if (Find-RecycledFixture $shell $destination) { throw 'The Recycle Bin already contains the synthetic fixture.' }
        $null = Wait-For 'the relocated archive row in Files' { Files-Row $newName }
        Invoke-FilesRowCommand $newName 'Move to Recycle Bin' '08-native-recycle-menu'
        $null = Wait-For 'the recycled source to close and leave the original folder' {
            -not (Test-Path -LiteralPath $destination) -and
                -not (Find-Control $workspace $entry $row) -and
                [ArchiveMenuDesktop]::GetForegroundWindow() -eq $workspace
        }
        $recycled = Wait-For 'the exact original path in the Windows Recycle Bin' {
            Find-RecycledFixture $shell $destination
        }
        Capture-Window $workspace '09-recycled-archive-closed'
        # Restore only this freshly generated fixture and verify the full payload.
        $restore = @($recycled.Verbs() | Where-Object { $_.Name.Replace('&', '') -eq 'Restore' })
        if ($restore.Count -ne 1 -or (Test-Path -LiteralPath $destination)) {
            throw 'The exact recycled fixture could not be safely restored to its vacant destination.'
        }
        $restore[0].DoIt()
        $null = Wait-For 'the restored synthetic ZIP' { Test-Path -LiteralPath $destination -PathType Leaf }
        if ((Get-FileHash -LiteralPath $destination).Hash -cne $fixtureHash -or
            (Get-FileHash -LiteralPath $siblingPath).Hash -cne $fixtureHash) {
            throw 'The independently restored ZIP or the untouched sibling differs from the original.'
        }
        $report.steps.recycle_bin_restored_bytes_after_workspace_closed = $true
        $siblingName = $newSibling
        $revealName = $newName
        $revealPath = $destination
    }

    $report.stage = 'reveal'
    $null = [ArchiveMenuDesktop]::SetForegroundWindow($workspace)
    $null = Wait-For 'the expected archive in the focused workspace' {
        [ArchiveMenuDesktop]::GetForegroundWindow() -eq $workspace -and (Files-Row $revealName)
    }
    $folder = [IO.Path]::GetDirectoryName($revealPath)
    $fixtureLabel = [IO.Path]::GetFileName([IO.Path]::GetDirectoryName($folder))
    $folderLabel = [IO.Path]::GetFileName($folder)
    $revealStem = [IO.Path]::GetFileNameWithoutExtension($revealPath)
    $siblingStem = [IO.Path]::GetFileNameWithoutExtension($siblingName)
    $report.explorer_controls = [ordered]@{}
    $explorer = [IntPtr]::Zero
    foreach ($method in @('app', 'native_full_path', 'native_explicit_child')) {
        if ($method -eq 'app') {
            # No Explorer command has opened this fixture folder yet.
            Invoke-FilesRowCommand $revealName 'Show in File Explorer' '10-native-reveal-menu'
            $result = $null
        } else {
            $result = [ArchiveMenuDesktop]::NativeRevealControl($revealPath, $method -eq 'native_explicit_child')
        }
        $report.explorer_controls[$method] = @{ result = $result }
        $explorer = Wait-For 'the correct Explorer folder and archive list' {
            foreach ($handle in @([ArchiveMenuDesktop]::GetForegroundWindow(), $explorer)) {
                $items = @([ArchiveMenuDesktop]::ExplorerSelection($handle, $fixtureLabel, $folderLabel))
                $itemNames = @($items | ForEach-Object { ($_ -split '\|', 2)[0] })
                if (($itemNames -contains $revealStem -or $itemNames -contains $revealName) -and
                    ($itemNames -contains $siblingStem -or $itemNames -contains $siblingName)) { return $handle }
            }
        }
        # The list can become accessible before Explorer processes selection.
        $observed = @()
        for ($i = 0; $i -lt 25; $i++) {
            $observed = @([ArchiveMenuDesktop]::ExplorerSelection($explorer, $fixtureLabel, $folderLabel))
            if ($observed -contains "$revealStem|True" -or $observed -contains "$revealName|True") { break }
            Start-Sleep -Milliseconds 120
        }
        $selected = $observed -contains "$revealStem|True" -or $observed -contains "$revealName|True"
        $report.explorer_controls[$method] = @{ selected = $selected; result = $result; items = $observed }
        if ([ArchiveMenuDesktop]::GetForegroundWindow() -eq $explorer) {
            Capture-Window $explorer "11-file-explorer-$method"
        }
    }
    $report.ready_view_control = @{ status = 'not-run'; registered_window_count = 0; matching_handle = $false }
    if (-not $report.explorer_controls.app.selected -and [ArchiveMenuDesktop]::GetForegroundWindow() -eq $explorer) {
        $ready = $report.ready_view_control
        try {
            $controlShell = New-Object -ComObject Shell.Application
            $shellWindows = $controlShell.Windows()
            $ready.registered_window_count = $shellWindows.Count
            $ready.status = 'foreground-view-not-registered'
            foreach ($shellWindow in $shellWindows) {
                if ([long]$shellWindow.HWND -ne $explorer.ToInt64()) { continue }
                $ready.matching_handle = $true
                $view = $shellWindow.Document
                if ($view.Folder.Self.Path -ine $folder) { $ready.status = 'registered-folder-mismatch'; continue }
                $item = $view.Folder.ParseName($revealName)
                if (-not $item -or $item.Path -ine $revealPath) { $ready.status = 'registered-item-mismatch'; continue }
                if ([ArchiveMenuDesktop]::GetForegroundWindow() -ne $explorer -or $view.SelectedItems().Count -ne 0) {
                    $ready.status = 'foreground-or-selection-changed'; break
                }
                # Select only the validated synthetic file in this still-focused folder.
                $view.SelectItem($item, 0x19)
                $ready.status = 'native-control-returned'
                for ($i = 0; $i -lt 15; $i++) {
                    $items = @([ArchiveMenuDesktop]::ExplorerSelection($explorer, $fixtureLabel, $folderLabel))
                    if ($items -contains "$revealStem|True" -or $items -contains "$revealName|True") {
                        $ready.status = 'selected-exact-file'; break
                    }
                    Start-Sleep -Milliseconds 100
                }
                break
            }
        } catch {
            $ready.status = 'com-error'
            $ready.hresult = $_.Exception.HResult
        }
    }
    if ([ArchiveMenuDesktop]::GetForegroundWindow() -eq $explorer) {
        [ArchiveMenuDesktop]::Key($explorer, 0x73, 0x12)
    }
    if ((Get-FileHash -LiteralPath $revealPath).Hash -cne $fixtureHash -or
        (Get-FileHash -LiteralPath (Join-Path $folder $siblingName)).Hash -cne $fixtureHash) {
        throw 'Reveal changed the bytes of a synthetic ZIP.'
    }
    $report.steps.explorer_selected_the_exact_revealed_path = $report.explorer_controls.app.selected
    if (-not $report.steps.explorer_selected_the_exact_revealed_path) {
        throw 'ArcForge opened the correct Explorer folder without selecting the archive; see the native controls.'
    }
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.Message
    if ($process) {
        $active = [ArchiveMenuDesktop]::GetForegroundWindow()
        $report.windows = [ArchiveMenuDesktop]::DescribeWindows($process.Id)
        if ($active -ne [IntPtr]::Zero) {
            $report.active_controls = @(Read-Controls $active)
            $report.value_controls = [ArchiveMenuDesktop]::DescribeValueControls($active)
            $report.popup_labels = [ArchiveMenuDesktop]::PopupLabels($process.Id)
            if ($report.stage -eq 'reveal') {
                $report.explorer_items = @([ArchiveMenuDesktop]::ExplorerSelection($active, $fixtureLabel, $folderLabel))
                if ($report.explorer_items.Count -gt 0 -and $report.explorer_items[0]) {
                    Capture-Window $active '11-file-explorer-observed'
                }
            }
        }
    }
    throw
} finally {
    $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
    if ($process -and -not $process.HasExited) { Stop-Process -Id $process.Id }
}
