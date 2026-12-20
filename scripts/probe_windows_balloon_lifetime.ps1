<#
Probe for #785: how long a notification-area balloon stays on a hosted
Windows desktop after its icon is deleted, with and without an earlier click
on another balloon. It repeats what ArcForge does: a message-only window per
notification, icon id 1, NOTIFYICON_VERSION_4, NIM_DELETE after 10 seconds.
Run it only on a disposable runner, after Do Not Disturb is off.
#>
param([Parameter(Mandatory)][string]$Output)

$ErrorActionPreference = 'Continue'
Set-StrictMode -Version Latest
New-Item -ItemType Directory -Force -Path $Output | Out-Null
$logFile = Join-Path $Output 'balloon-log.txt'
function Note([string]$Text) {
    $line = "$([DateTime]::Now.ToString('HH:mm:ss.fff')) $Text"
    Add-Content -LiteralPath $logFile -Value $line
    Write-Host $line
}

# The same references as scripts/windows_desktop_input.ps1.
Add-Type -AssemblyName System.Drawing.Common
$framework = @([System.Drawing.Bitmap].Assembly.Location) + @(Get-ChildItem -LiteralPath ([IO.Path]::GetDirectoryName([System.Drawing.Bitmap].Assembly.Location)) `
    -Filter 'System.Private.Windows.*.dll' | ForEach-Object FullName)
$names = @($framework | ForEach-Object { [IO.Path]::GetFileName($_) })
$references = @(Get-ChildItem -LiteralPath (Join-Path $PSHOME 'ref') -Filter '*.dll' |
    Where-Object { $names -notcontains $_.Name } | ForEach-Object FullName) + $framework
Add-Type -ReferencedAssemblies @($references | Sort-Object -Unique) -TypeDefinition @'
using System;
using System.Collections.Concurrent;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public class Balloon
{
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct NotifyIconData
    {
        public uint cbSize; public IntPtr hWnd; public uint uID; public uint uFlags; public uint uCallbackMessage; public IntPtr hIcon;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string szTip;
        public uint dwState; public uint dwStateMask;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string szInfo;
        public uint uVersion;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 64)] public string szInfoTitle;
        public uint dwInfoFlags; public Guid guidItem; public IntPtr hBalloonIcon;
    }

    delegate IntPtr WindowProcedure(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct WindowClass
    {
        public uint cbSize; public uint style; public WindowProcedure lpfnWndProc; public int cbClsExtra; public int cbWndExtra;
        public IntPtr hInstance; public IntPtr hIcon; public IntPtr hCursor; public IntPtr hbrBackground;
        public string lpszMenuName; public string lpszClassName; public IntPtr hIconSm;
    }

    [StructLayout(LayoutKind.Sequential)] struct Message { public IntPtr hwnd; public uint message; public IntPtr wParam; public IntPtr lParam; public uint time; public int x; public int y; }
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)] static extern bool Shell_NotifyIconW(uint message, ref NotifyIconData data);
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)] static extern uint ExtractIconExW(string file, int index, out IntPtr large, out IntPtr small, uint count);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern ushort RegisterClassExW(ref WindowClass description);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CreateWindowExW(uint extended, string name, string title, uint style, int x, int y, int width, int height, IntPtr parent, IntPtr menu, IntPtr instance, IntPtr data);
    [DllImport("user32.dll")] static extern IntPtr DefWindowProcW(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] static extern int GetMessageW(out Message message, IntPtr hwnd, uint first, uint last);
    [DllImport("user32.dll")] static extern IntPtr DispatchMessageW(ref Message message);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] static extern void PostQuitMessage(int code);
    [DllImport("user32.dll")] static extern bool DestroyWindow(IntPtr hwnd);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern IntPtr GetModuleHandleW(string name);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr hwnd, StringBuilder text, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr hwnd, StringBuilder text, int size);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, int x, int y, uint data, UIntPtr extra);

    const uint WM_APP = 0x8000;
    const uint WM_ICON = WM_APP + 1;
    const uint WM_REMOVE = WM_APP + 2;
    static readonly WindowProcedure procedure = Procedure;
    static bool registered;
    public static readonly ConcurrentQueue<string> Log = new ConcurrentQueue<string>();
    public static readonly Stopwatch Clock = Stopwatch.StartNew();
    static readonly ConcurrentDictionary<long, Balloon> live = new ConcurrentDictionary<long, Balloon>();

    public string Name;
    public uint Id;
    public bool DeleteOnClick = true;
    public bool DeleteOnHide;
    public IntPtr Window;
    public bool Ended;
    NotifyIconData data;
    readonly ManualResetEvent ready = new ManualResetEvent(false);

    static void Note(string text) { Log.Enqueue(String.Format("{0,8:F2} {1}", Clock.Elapsed.TotalSeconds, text)); }

    static string Event(int code)
    {
        switch (code)
        {
            case 0x0400: return "NIN_SELECT";
            case 0x0402: return "NIN_BALLOONSHOW";
            case 0x0403: return "NIN_BALLOONHIDE";
            case 0x0404: return "NIN_BALLOONTIMEOUT";
            case 0x0405: return "NIN_BALLOONUSERCLICK";
            case 0x0406: return "NIN_POPUPOPEN";
            case 0x0407: return "NIN_POPUPCLOSE";
            case 0x0200: return "WM_MOUSEMOVE";
            case 0x0201: return "WM_LBUTTONDOWN";
            case 0x0202: return "WM_LBUTTONUP";
            default: return "0x" + code.ToString("X4");
        }
    }

    static IntPtr Procedure(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam)
    {
        Balloon balloon;
        live.TryGetValue(hwnd.ToInt64(), out balloon);
        if (message == WM_ICON && balloon != null)
        {
            int code = (int)(lparam.ToInt64() & 0xFFFF);
            if (code != 0x0200) Note(balloon.Name + " " + Event(code));
            if ((code == 0x0405 && balloon.DeleteOnClick) || ((code == 0x0403 || code == 0x0404) && balloon.DeleteOnHide)) balloon.Remove();
            return IntPtr.Zero;
        }
        if (message == WM_REMOVE && balloon != null) { balloon.Remove(); return IntPtr.Zero; }
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }

    void Remove()
    {
        if (Ended) return;
        Ended = true;
        bool removed = Shell_NotifyIconW(2, ref data);
        Note(Name + " NIM_DELETE " + removed);
        PostQuitMessage(0);
    }

    public static Balloon Show(string name, uint id, string title, string text)
    {
        var balloon = new Balloon { Name = name, Id = id };
        var thread = new Thread(balloon.Run) { IsBackground = true };
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        balloon.ready.WaitOne(10000);
        return balloon;
    }

    void Run()
    {
        IntPtr instance = GetModuleHandleW(null);
        if (!registered)
        {
            var description = new WindowClass { cbSize = (uint)Marshal.SizeOf<WindowClass>(), lpfnWndProc = procedure, hInstance = instance, lpszClassName = "BalloonProbe" };
            RegisterClassExW(ref description);
            registered = true;
        }
        Window = CreateWindowExW(0, "BalloonProbe", null, 0, 0, 0, 0, 0, new IntPtr(-3), IntPtr.Zero, instance, IntPtr.Zero);
        live[Window.ToInt64()] = this;
        IntPtr large, small;
        ExtractIconExW(Environment.ExpandEnvironmentVariables(@"%SystemRoot%\System32\shell32.dll"), 3, out large, out small, 1);
        data = new NotifyIconData
        {
            cbSize = (uint)Marshal.SizeOf<NotifyIconData>(), hWnd = Window, uID = Id,
            uFlags = 0x01 | 0x02 | 0x04 | 0x10 | 0x80, uCallbackMessage = WM_ICON, hIcon = small,
            szTip = "Probe", szInfo = "\u201c" + Name + ".zip\u201d is ready.", szInfoTitle = "Archive created",
            dwInfoFlags = 0x04 | 0x20, hBalloonIcon = large,
        };
        bool added = Shell_NotifyIconW(0, ref data);
        data.uVersion = 4;
        Shell_NotifyIconW(4, ref data);
        Note(Name + " NIM_ADD " + added + " id " + Id + " window " + Window.ToInt64());
        ready.Set();
        Message message;
        while (GetMessageW(out message, IntPtr.Zero, 0, 0) > 0) DispatchMessageW(ref message);
        DestroyWindow(Window);
        Balloon ignored;
        live.TryRemove(Window.ToInt64(), out ignored);
    }

    public void Delete() { PostMessageW(Window, WM_REMOVE, IntPtr.Zero, IntPtr.Zero); }

    // The toast on the screen: handle and rectangle, or null.
    public static int[] Toast()
    {
        int width = GetSystemMetrics(0), height = GetSystemMetrics(1);
        foreach (var point in new[] { new Point { X = width - 190, Y = height - 108 }, new Point { X = width - 190, Y = height - 158 }, new Point { X = width - 60, Y = height - 88 } })
        {
            IntPtr hwnd = GetAncestor(WindowFromPoint(point), 2);
            if (hwnd == IntPtr.Zero) continue;
            var title = new StringBuilder(256);
            var name = new StringBuilder(256);
            GetWindowTextW(hwnd, title, title.Capacity);
            GetClassNameW(hwnd, name, name.Capacity);
            if (name.ToString() == "Windows.UI.Core.CoreWindow" && title.ToString() == "New notification")
            {
                Rect rect;
                GetWindowRect(hwnd, out rect);
                return new[] { (int)hwnd.ToInt64(), rect.Left, rect.Top, rect.Right, rect.Bottom };
            }
        }
        return null;
    }

    public static void Click(int x, int y)
    {
        SetCursorPos(x, y);
        Thread.Sleep(120);
        mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
        Thread.Sleep(60);
        mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero);
        Thread.Sleep(120);
        SetCursorPos(8, 300);
    }

    public static void Park() { SetCursorPos(8, 300); }

    [DllImport("user32.dll")] static extern bool GetCursorPos(out Point point);

    // Pointer moves as input, in steps.
    public static void Glide(int x, int y)
    {
        int width = GetSystemMetrics(0), height = GetSystemMetrics(1);
        Point from;
        GetCursorPos(out from);
        for (int i = 1; i <= 12; i++)
        {
            int px = from.X + (x - from.X) * i / 12, py = from.Y + (y - from.Y) * i / 12;
            mouse_event(0x0001 | 0x8000, px * 65535 / (width - 1), py * 65535 / (height - 1), 0, UIntPtr.Zero);
            Thread.Sleep(25);
        }
        Thread.Sleep(150);
    }

    public static void Save(string file)
    {
        int width = GetSystemMetrics(0), height = GetSystemMetrics(1);
        using (var bitmap = new Bitmap(width, height))
        using (var graphics = Graphics.FromImage(bitmap))
        {
            graphics.CopyFromScreen(0, 0, 0, 0, bitmap.Size);
            bitmap.Save(file, ImageFormat.Png);
        }
    }
}
'@

$shots = 0
function Flush { $line = $null; while ([Balloon]::Log.TryDequeue([ref]$line)) { Note "  $line" } }
function Shot([string]$Name) {
    $script:shots++
    $file = Join-Path $Output ('{0:D2}-{1}.png' -f $script:shots, $Name)
    [Balloon]::Save($file)
}
function Wait-Toast([double]$Seconds) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
        $toast = [Balloon]::Toast()
        if ($toast) { return $toast }
        Start-Sleep -Milliseconds 100
    }
    $null
}
# Whether a toast is on the screen each second for a while.
function Watch-Screen([string]$Name, [double]$Seconds) {
    $seen = @()
    for ($i = 0; $i -lt $Seconds; $i++) {
        $seen += if ([Balloon]::Toast()) { '1' } else { '0' }
        Start-Sleep -Seconds 1
    }
    Flush
    Note "$Name toast on screen per second: $($seen -join '')"
}
function Wait-Clear([string]$Name) {
    [Balloon]::Park()
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ([Balloon]::Toast() -and $clock.Elapsed.TotalSeconds -lt 60) { Start-Sleep -Milliseconds 500 }
    Note "$Name screen clear after $([math]::Round($clock.Elapsed.TotalSeconds, 1)) s: $(-not [Balloon]::Toast())"
}

# Deleted after 10 s, as ArcForge in front does.
function Test-Deleted([string]$Name, [uint32]$Id, [double]$After = 10) {
    Wait-Clear "before $Name"
    $balloon = [Balloon]::Show($Name, $Id, 'Archive created', "$Name is ready.")
    $toast = Wait-Toast 15
    Flush
    Note "$Name toast: $(if ($toast) { $toast -join ',' } else { 'none' })"
    Start-Sleep -Seconds $After
    $balloon.Delete()
    Start-Sleep -Milliseconds 1500
    Shot "$Name-after-delete"
    Watch-Screen $Name 30
}

# Clicked, as in step 3 of the issue.
function Test-Clicked([string]$Name, [uint32]$Id) {
    Wait-Clear "before $Name"
    $balloon = [Balloon]::Show($Name, $Id, 'Archive created', "$Name is ready.")
    $toast = Wait-Toast 15
    if (-not $toast) { Flush; Note "$Name toast: none"; $balloon.Delete(); return }
    Start-Sleep -Milliseconds 700
    [Balloon]::Click([int](($toast[1] + $toast[3]) / 2), [int](($toast[2] + $toast[4]) / 2))
    Start-Sleep -Seconds 2
    Flush
    Note "$Name clicked; ended $($balloon.Ended)"
    if (-not $balloon.Ended) { $balloon.Delete() }
    Watch-Screen $Name 10
}

# The icon stays until the shell hides the balloon.
function Test-UntilHidden([string]$Name, [uint32]$Id) {
    Wait-Clear "before $Name"
    $balloon = [Balloon]::Show($Name, $Id, 'Archive created', "$Name is ready.")
    $balloon.DeleteOnHide = $true
    $toast = Wait-Toast 15
    Flush
    Note "$Name toast: $(if ($toast) { $toast -join ',' } else { 'none' })"
    Watch-Screen $Name 40
    Note "$Name ended $($balloon.Ended)"
    if (-not $balloon.Ended) { $balloon.Delete(); Start-Sleep -Seconds 1; Flush }
}

# The pointer goes over the toast and away as input.
function Reset-Hover([string]$Name) {
    $toast = [Balloon]::Toast()
    if (-not $toast) { Note "$Name no toast to hover"; return }
    [Balloon]::Glide([int](($toast[1] + $toast[3]) / 2), [int](($toast[2] + $toast[4]) / 2))
    Start-Sleep -Milliseconds 400
    [Balloon]::Glide(8, 300)
    Note "$Name pointer went over the toast and away"
}

# Shown and left alone: when does the shell take it away?
function Test-Alone([string]$Name, [double]$Seconds = 25) {
    $balloon = [Balloon]::Show($Name, 1, 'Archive created', "$Name is ready.")
    $toast = Wait-Toast 15
    Note "$Name toast: $(if ($toast) { $toast -join ',' } else { 'none' })"
    Watch-Screen $Name $Seconds
    $balloon.Delete()
    Start-Sleep -Seconds 1
    Flush
}

# Clicked; the pointer then jumps away or glides away.
function Test-Click([string]$Name, [bool]$GlideAway) {
    $balloon = [Balloon]::Show($Name, 1, 'Archive created', "$Name is ready.")
    $toast = Wait-Toast 15
    if (-not $toast) { Note "$Name toast: none"; $balloon.Delete(); return }
    Start-Sleep -Milliseconds 700
    $x = [int](($toast[1] + $toast[3]) / 2); $y = [int](($toast[2] + $toast[4]) / 2)
    [Balloon]::Glide($x, $y)
    [Balloon]::Click($x, $y)
    if ($GlideAway) { [Balloon]::Glide(8, 300) } else { [Balloon]::Park() }
    Start-Sleep -Seconds 2
    Flush
    Note "$Name clicked, pointer $(if ($GlideAway) { 'glided' } else { 'jumped' }) away; ended $($balloon.Ended)"
    if (-not $balloon.Ended) { $balloon.Delete() }
    Watch-Screen $Name 8
}

$os = Get-CimInstance Win32_OperatingSystem
Note "system: $($os.Caption) $($os.Version) build $($os.BuildNumber); image $env:ImageOS $env:ImageVersion"
Shot 'start'
Note "toast at the start: $([bool][Balloon]::Toast())"
Reset-Hover 'start'
Watch-Screen 'start' 10
Test-Alone 'alone-1'
Test-Click 'click-jump' $false
Test-Alone 'after-jump'
Shot 'after-jump'
Reset-Hover 'after-jump'
Watch-Screen 'after-jump-reset' 15
Test-Alone 'after-reset'
Test-Click 'click-glide' $true
Test-Alone 'after-glide'
Shot 'end'
Flush
