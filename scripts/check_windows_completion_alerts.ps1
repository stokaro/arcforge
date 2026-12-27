# Follow the Windows part of the manual test #785 on a disposable hosted
# desktop: turn notifications on in Settings, make a preset that shows a
# notification, create archives with it, click the notification, and check
# the icon in the notification area, once with the portable ZIP and once
# after installing the MSI.
#
# The keys go to ArcForge with SendInput. The notification, the taskbar and
# its jump list are clicked with the pointer, as a person would. Settings
# and the notification area are read through UI Automation, the icon through
# Shell_NotifyIconGetRect. UI Automation does not reach the notification,
# the notification center or the jump list, so the window under the point
# names the notification, and the Windows OCR engine reads the text of all
# three from the screen. Every step gets a result of its own; one that
# fails does not stop the next.
#
# It changes the notification settings and installs ArcForge, so it runs
# only on a GitHub-hosted runner.
param(
    # The CI artifact of the target, with the portable ZIP and the MSI.
    [string]$Package = '',
    [Parameter(Mandatory)][ValidateSet('x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc')][string]$Target,
    [Parameter(Mandatory)][string]$Output,
    [string]$CiRun = '',
    # A program built from source, tested in place of the package.
    [string]$Program = ''
)

. "$PSScriptRoot/windows_desktop_input.ps1"
Add-Type -AssemblyName System.Windows.Forms
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive) {
    throw 'This check changes the notification settings and needs a disposable GitHub-hosted Windows desktop.'
}

Add-Type -ReferencedAssemblies @($script:DesktopReferences | Sort-Object -Unique) -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class AlertDesktop
{
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    struct IconId { public uint Size; public IntPtr Window; public uint Id; public Guid Item; }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string name, string title);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, int x, int y, uint data, UIntPtr extra);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("shell32.dll")] static extern int Shell_NotifyIconGetRect(ref IconId id, out Rect rect);
    [DllImport("shell32.dll")] static extern int SHQueryUserNotificationState(out int state);
    [DllImport("ntdll.dll")] static extern int NtQueryWnfStateData(ref ulong name, IntPtr type, IntPtr scope, out uint stamp, byte[] buffer, ref uint size);

    // The message-only window that holds ArcForge's icon, class
    // ArcForgeNotification in platform-windows. Zero when there is none.
    public static long IconWindow(int pid)
    {
        IntPtr after = IntPtr.Zero;
        while (true)
        {
            after = FindWindowExW(new IntPtr(-3), after, "ArcForgeNotification", null);
            if (after == IntPtr.Zero) return 0;
            uint owner;
            GetWindowThreadProcessId(after, out owner);
            if (owner == (uint)pid) return after.ToInt64();
        }
    }

    // Where the shell keeps the icon of that window, or null when the
    // shell has no such icon. The icon's identifier is 1.
    public static int[] IconRect(long window)
    {
        if (window == 0) return null;
        var id = new IconId { Size = (uint)Marshal.SizeOf<IconId>(), Window = new IntPtr(window), Id = 1 };
        Rect rect;
        int result = Shell_NotifyIconGetRect(ref id, out rect);
        if (result != 0) return null;
        return new[] { rect.Left, rect.Top, rect.Right, rect.Bottom };
    }

    delegate bool Visitor(IntPtr hwnd, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, Visitor visitor, IntPtr state);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr SendMessageTimeoutW(IntPtr hwnd, uint message, IntPtr size, StringBuilder text, uint flags, uint timeout, out IntPtr result);

    // The texts of the visible Win32 controls in a window.
    public static string[] Texts(IntPtr window)
    {
        var texts = new List<string>();
        EnumChildWindows(window, (child, state) => {
            var text = new StringBuilder(2048);
            IntPtr ignored;
            if (IsWindowVisible(child)) SendMessageTimeoutW(child, 0x000D, (IntPtr)text.Capacity, text, 2, 1000, out ignored);
            if (text.Length != 0) texts.Add(text.ToString());
            return true;
        }, IntPtr.Zero);
        return texts.ToArray();
    }

    [DllImport("user32.dll")] static extern bool EnumWindows(Visitor visitor, IntPtr state);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hwnd, uint command);
    [DllImport("user32.dll")] static extern IntPtr GetWindowLongPtrW(IntPtr hwnd, int index);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int InternalGetWindowText(IntPtr hwnd, StringBuilder text, int size);

    // The top-level windows of a process in their order on the screen:
    // handle, class, title, visible, minimized, owned, extended style.
    public static string[] WindowsOf(int pid)
    {
        var found = new List<string>();
        EnumWindows((hwnd, state) => {
            uint process;
            GetWindowThreadProcessId(hwnd, out process);
            if (process != (uint)pid) return true;
            var title = new StringBuilder(512);
            var name = new StringBuilder(256);
            InternalGetWindowText(hwnd, title, title.Capacity);
            GetClassNameW(hwnd, name, name.Capacity);
            found.Add(String.Format("{0} {1} '{2}' visible={3} minimized={4} owned={5} exstyle=0x{6:X8}",
                hwnd.ToInt64(), name, title, IsWindowVisible(hwnd), IsIconic(hwnd), GetWindow(hwnd, 4) != IntPtr.Zero,
                GetWindowLongPtrW(hwnd, -20).ToInt64()));
            return true;
        }, IntPtr.Zero);
        return found.ToArray();
    }

    // Pointer moves as input, in steps, so that the window under the pointer
    // sees it come and go. SetCursorPos alone does not end the hover of a
    // notification.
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
    [DllImport("user32.dll")] static extern bool GetCursorPos(out Point point);

    // Out of the way of the notifications, which stay while the pointer
    // rests on them.
    public static void Park() { Glide(8, 300); }

    public static void Minimize(IntPtr hwnd) { PostMessage(hwnd, 0x0112, new IntPtr(0xF020), IntPtr.Zero); }
    public static void Restore(IntPtr hwnd) { PostMessage(hwnd, 0x0112, new IntPtr(0xF120), IntPtr.Zero); }

    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr hwnd, StringBuilder text, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr hwnd, StringBuilder text, int size);

    // The top-level window under a point of the screen: handle, class,
    // title, process, then its rectangle. The shell's notification and jump
    // list are not among the windows EnumWindows and UI Automation list,
    // but they are found here.
    public static string[] At(int x, int y)
    {
        IntPtr hwnd = GetAncestor(WindowFromPoint(new Point { X = x, Y = y }), 2);
        if (hwnd == IntPtr.Zero) return null;
        var title = new StringBuilder(512);
        var name = new StringBuilder(256);
        GetWindowTextW(hwnd, title, title.Capacity);
        GetClassNameW(hwnd, name, name.Capacity);
        uint pid;
        GetWindowThreadProcessId(hwnd, out pid);
        string process = "";
        try { process = Process.GetProcessById((int)pid).ProcessName; } catch (Exception) { }
        Rect rect;
        GetWindowRect(hwnd, out rect);
        return new[] { hwnd.ToInt64().ToString(), name.ToString(), title.ToString(), process, pid.ToString(),
            rect.Left.ToString(), rect.Top.ToString(), rect.Right.ToString(), rect.Bottom.ToString() };
    }

    // A part of the screen, enlarged for the OCR engine when scale > 1.
    public static void Crop(string file, int x, int y, int width, int height, int scale)
    {
        using (var bitmap = new Bitmap(width, height))
        {
            using (var graphics = Graphics.FromImage(bitmap))
                graphics.CopyFromScreen(x, y, 0, 0, new Size(width, height));
            using (var large = new Bitmap(width * scale, height * scale))
            {
                using (var graphics = Graphics.FromImage(large))
                {
                    graphics.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
                    graphics.DrawImage(bitmap, 0, 0, width * scale, height * scale);
                }
                large.Save(file, ImageFormat.Png);
            }
        }
    }

    // WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED: 0 off, 1 priority only,
    // 2 alarms only. Undocumented; Settings is the documented way.
    public static int QuietHours()
    {
        ulong name = 0x0D83063EA3BF1C75UL;
        uint stamp, size = 16;
        var buffer = new byte[16];
        int status = NtQueryWnfStateData(ref name, IntPtr.Zero, IntPtr.Zero, out stamp, buffer, ref size);
        return status == 0 && size >= 4 ? BitConverter.ToInt32(buffer, 0) : -1;
    }

    // QUERY_USER_NOTIFICATION_STATE: 5 accepts notifications, 6 quiet time.
    public static int UserState()
    {
        int state;
        return SHQueryUserNotificationState(out state) == 0 ? state : -1;
    }

    public static void Screen(string file)
    {
        int width = GetSystemMetrics(0), height = GetSystemMetrics(1);
        using (var bitmap = new Bitmap(width, height))
        using (var graphics = Graphics.FromImage(bitmap))
        {
            graphics.CopyFromScreen(0, 0, 0, 0, new Size(width, height));
            bitmap.Save(file, ImageFormat.Png);
        }
    }

    // A click of the pointer at a point of the screen, whatever window is
    // there: a notification or the taskbar is never in the foreground.
    public static void Click(int x, int y, bool right)
    {
        SetCursorPos(x, y);
        Thread.Sleep(120);
        mouse_event(right ? 0x0008u : 0x0002u, 0, 0, 0, UIntPtr.Zero);
        Thread.Sleep(60);
        mouse_event(right ? 0x0010u : 0x0004u, 0, 0, 0, UIntPtr.Zero);
        Thread.Sleep(120);
    }

    public static void Keys(byte modifier, byte key)
    {
        if (modifier != 0) keybd_event(modifier, 0, 0, UIntPtr.Zero);
        keybd_event(key, 0, 0, UIntPtr.Zero);
        keybd_event(key, 0, 2, UIntPtr.Zero);
        if (modifier != 0) keybd_event(modifier, 0, 2, UIntPtr.Zero);
        Thread.Sleep(100);
    }
}
'@

$Output = [IO.Path]::GetFullPath($Output)
$null = New-Item -ItemType Directory -Force -Path $Output
if (-not $Package -and -not $Program) { throw 'Give -Package or -Program.' }
if ($Package) { $Package = (Resolve-Path -LiteralPath $Package).Path }
$open, $shut = [char]0x201C, [char]0x201D
$script:PresetName = 'Notify when done'
$UIA = [System.Windows.Automation.AutomationElement]
$Scope = [System.Windows.Automation.TreeScope]
$All = [System.Windows.Automation.Condition]::TrueCondition

$report = [ordered]@{
    issue = 785
    ci_run = $CiRun
    target = $Target
    desktop = Get-DesktopIdentity
    driver_commit = $env:GITHUB_SHA
    input = 'SendInput keys to ArcForge; pointer clicks on the notification, the taskbar and the jump list'
    observation = 'UI Automation for Settings, the notification and the notification area; Shell_NotifyIconGetRect for the icon'
    notifications = [ordered]@{}
    packages = [Collections.Generic.List[object]]::new()
}
$script:log = [Collections.Generic.List[string]]::new()
function Note([string]$Text) {
    $line = "$(Get-Date -Format 'HH:mm:ss.fff') $Text"
    $script:log.Add($line)
    Write-Host $line
}
function Save-Report {
    $report | ConvertTo-Json -Depth 7 | Set-Content -LiteralPath (Join-Path $Output 'report.json') -Encoding utf8
    Set-Content -LiteralPath (Join-Path $Output 'log.txt') -Value $script:log -Encoding utf8
}

$script:frame = 0
# The whole screen, with the system's own windows: the notification, the
# taskbar and its notification area.
function Save-Screen([string]$Name) {
    $script:frame++
    $file = '{0:d2}-{1}.png' -f $script:frame, $Name
    [AlertDesktop]::Screen((Join-Path $Output $file))
    Note "frame $file"
    $file
}

function Get-Children($Element) { @($Element.FindAll($script:Scope::Children, $script:All)) }
function Get-Descendants($Element) { @($Element.FindAll($script:Scope::Descendants, $script:All)) }
function Get-Name($Element) { try { $Element.Current.Name } catch { '' } }
function Get-Center($Element) {
    $r = $Element.Current.BoundingRectangle
    @([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2))
}

# --------------------------------------------------------------- the desktop
# The privacy questions of a first sign-in cover the whole screen of the
# Windows 11 image. Answer them with their own buttons.
function Close-FirstSignIn {
    for ($round = 0; $round -lt 8; $round++) {
        $proxy = @(Get-Children $UIA::RootElement | Where-Object { try { $_.Current.ClassName -eq 'Shell_OOBEProxy' } catch { $false } })
        if (-not $proxy) { return $round }
        $buttons = @(Get-Descendants $UIA::RootElement | Where-Object {
                try { $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::Button -and
                    (Get-Name $_) -in @('Accept', 'Next') -and -not $_.Current.IsOffscreen } catch { $false } })
        $button = @($buttons | Where-Object { (Get-Name $_) -eq 'Accept' }) + @($buttons) | Select-Object -First 1
        if ($button) {
            Note "first sign-in: $(Get-Name $button)"
            $pattern = $null
            if ($button.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) { $pattern.Invoke() }
            else { $at = Get-Center $button; [AlertDesktop]::Click($at[0], $at[1], $false) }
        } else {
            Note 'first sign-in: no button, Enter'
            [AlertDesktop]::Keys(0, 0x0D)
        }
        Start-Sleep -Seconds 3
    }
    throw 'The first sign-in questions stay on the screen.'
}

# The runner's own console windows cover the place of the notification in
# the pictures; minimize them. The Start menu can open after the first
# sign-in; close it.
function Clear-Desktop {
    Close-Intruders
    $minimized = @()
    foreach ($window in Get-Children $UIA::RootElement) {
        try {
            if ($window.Current.ClassName -in @('ConsoleWindowClass', 'CASCADIA_HOSTING_WINDOW_CLASS') -or
                ($window.Current.ClassName -eq '#32770' -and (Get-Name $window) -eq 'System Properties')) {
                [AlertDesktop]::Minimize([IntPtr][long]$window.Current.NativeWindowHandle)
                $minimized += "$($window.Current.ClassName) '$(Get-Name $window)'"
            }
        } catch { }
    }
    $screen = [ArcForgeDesktop]::Screen()
    $middle = [AlertDesktop]::At([int]($screen[0] / 2), [int]($screen[1] / 2))
    if ($middle -and $middle[1] -eq 'Windows.UI.Core.CoreWindow' -and $middle[2] -eq 'Start') {
        [AlertDesktop]::Keys(0, 0x1B)
        $minimized += 'Start menu closed with Escape'
    }
    Start-Sleep -Seconds 1
    $minimized
}

# The Arm image starts wsl.exe from time to time, and its prompt to update
# WSL opens in Windows Terminal and takes the front. Windows Terminal also
# holds the runner's own console, so only wsl.exe is stopped.
function Close-Intruders {
    $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
    $stopped = @(Get-Process -Name wsl -ErrorAction SilentlyContinue | Where-Object { -not $_.HasExited -and $_.SessionId -eq $session })
    foreach ($process in $stopped) {
        Note "stopping wsl.exe $($process.Id), which took the front"
        Stop-Process -InputObject $process -Force -ErrorAction SilentlyContinue
    }
    if ($stopped.Count) { Start-Sleep -Milliseconds 800 }
}

function Restore-Front($App) {
    if ([AlertDesktop]::IsIconic($App.window)) { [AlertDesktop]::Restore($App.window); Start-Sleep -Milliseconds 600 }
    for ($i = 0; $i -lt 20 -and [ArcForgeDesktop]::GetForegroundWindow() -ne $App.window; $i++) {
        [void][ArcForgeDesktop]::SetForegroundWindow($App.window)
        Start-Sleep -Milliseconds 250
    }
    [ArcForgeDesktop]::GetForegroundWindow() -eq $App.window
}

function Find-SettingsWindow {
    Get-Children $UIA::RootElement | Where-Object { (Get-Name $_) -eq 'Settings' -and $_.Current.ClassName -eq 'ApplicationFrameWindow' } |
        Select-Object -First 1
}

# Settings > System > Notifications, the documented place for Do Not
# Disturb. The switch is turned with its UI Automation toggle.
function Set-DoNotDisturb([bool]$On, [string]$Frame) {
    Start-Process 'ms-settings:notifications'
    $window = Wait-For 'Settings > Notifications' {
        $found = Find-SettingsWindow
        if ($found -and $found.FindFirst($Scope::Descendants, [System.Windows.Automation.PropertyCondition]::new(
                    $UIA::AutomationIdProperty, 'SystemSettings_Notifications_QuietHours_MuteNotification_Enabled_ToggleSwitch'))) { $found }
    } 40
    $quiet = $window.FindFirst($Scope::Descendants, [System.Windows.Automation.PropertyCondition]::new(
            $UIA::AutomationIdProperty, 'SystemSettings_Notifications_QuietHours_MuteNotification_Enabled_ToggleSwitch'))
    $notifications = $window.FindFirst($Scope::Descendants, [System.Windows.Automation.PropertyCondition]::new(
            $UIA::AutomationIdProperty, 'SystemSettings_Notifications_ShowAppNotifications_ToggleSwitch'))
    $toggle = $quiet.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
    $banners = $notifications.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
    $state = [ordered]@{
        before = [ordered]@{ do_not_disturb = "$($toggle.Current.ToggleState)"; notifications = "$($banners.Current.ToggleState)"
            quiet_hours_profile = [AlertDesktop]::QuietHours(); user_notification_state = [AlertDesktop]::UserState() }
    }
    if ("$($banners.Current.ToggleState)" -ne 'On') { $banners.Toggle() }
    $wanted = if ($On) { 'On' } else { 'Off' }
    if ("$($toggle.Current.ToggleState)" -ne $wanted) { $toggle.Toggle() }
    $null = Wait-For "Do not disturb $wanted" { "$($toggle.Current.ToggleState)" -eq $wanted } 10
    try { $null = Wait-For 'the quiet hours profile' { ([AlertDesktop]::QuietHours() -eq 0) -ne $On } 10 } catch { Note 'the quiet hours profile did not follow' }
    Start-Sleep -Milliseconds 800
    $state.frame = Save-Screen $Frame
    $state.after = [ordered]@{ do_not_disturb = "$($toggle.Current.ToggleState)"; notifications = "$($banners.Current.ToggleState)"
        quiet_hours_profile = [AlertDesktop]::QuietHours(); user_notification_state = [AlertDesktop]::UserState() }
    $window.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern).Close()
    $null = Wait-For 'Settings to close' { -not (Find-SettingsWindow) } 15
    Note "Do not disturb: $($state.before.do_not_disturb) -> $($state.after.do_not_disturb), profile $($state.after.quiet_hours_profile)"
    $state
}

function Get-TrayWindow { [IntPtr][long]((Get-Children $UIA::RootElement | Where-Object { $_.Current.ClassName -eq 'Shell_TrayWnd' } |
            Select-Object -First 1).Current.NativeWindowHandle) }

# The names of the buttons in the notification area and in its overflow,
# which opens and closes again for the reading.
function Get-TrayIcons([string]$Frame = '') {
    $tray = $UIA::FromHandle((Get-TrayWindow))
    $shown = @(Get-Descendants $tray | Where-Object { try { $_.Current.AutomationId -match 'NotifyItemIcon|SystemTrayIcon' } catch { $false } } |
        ForEach-Object { Get-Name $_ })
    $chevron = Get-Descendants $tray | Where-Object { (Get-Name $_) -match 'hidden icons' } | Select-Object -First 1
    $hidden = @()
    $picture = $null
    if ($chevron) {
        $at = Get-Center $chevron
        [AlertDesktop]::Click($at[0], $at[1], $false)
        $overflow = $null
        try {
            $overflow = Wait-For 'the overflow of the notification area' {
                Get-Children $UIA::RootElement | Where-Object { (Get-Name $_) -match 'overflow' } | Select-Object -First 1 } 5
        } catch { Note "no overflow window: $($_.Exception.Message)" }
        Start-Sleep -Milliseconds 700
        if ($Frame) { $picture = Save-Screen $Frame }
        if ($overflow) { $hidden = @(Get-Descendants $overflow | Where-Object { $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::Button } | ForEach-Object { Get-Name $_ }) }
        [AlertDesktop]::Keys(0, 0x1B)
        Start-Sleep -Milliseconds 500
    }
    [ordered]@{ taskbar = $shown; overflow = $hidden; frame = $picture }
}

# --------------------------------------------------------------- notifications
# The Windows OCR engine, through Windows PowerShell, which still projects
# Windows Runtime types. One line of output per line of text: the text, then
# its rectangle on the screen.
$ocrScript = Join-Path $env:RUNNER_TEMP 'read_screen_text.ps1'
Set-Content -LiteralPath $ocrScript -Encoding utf8 -Value @'
param([string]$Path, [string]$Output, [int]$Left, [int]$Top, [int]$Scale)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Storage.StorageFile, Windows.Storage, ContentType = WindowsRuntime]
$null = [Windows.Storage.Streams.IRandomAccessStream, Windows.Storage.Streams, ContentType = WindowsRuntime]
$null = [Windows.Graphics.Imaging.BitmapDecoder, Windows.Graphics, ContentType = WindowsRuntime]
$null = [Windows.Graphics.Imaging.SoftwareBitmap, Windows.Graphics, ContentType = WindowsRuntime]
$null = [Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType = WindowsRuntime]
$null = [Windows.Globalization.Language, Windows.Globalization, ContentType = WindowsRuntime]
$asTask = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and
    $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' } | Select-Object -First 1
function Wait-Operation($Operation, [Type]$Type) {
    $task = $asTask.MakeGenericMethod($Type).Invoke($null, @($Operation))
    $null = $task.Wait(30000)
    $task.Result
}
try {
    $file = Wait-Operation ([Windows.Storage.StorageFile]::GetFileFromPathAsync($Path)) ([Windows.Storage.StorageFile])
    $stream = Wait-Operation ($file.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
    $decoder = Wait-Operation ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder])
    $bitmap = Wait-Operation ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
    $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage([Windows.Globalization.Language]::new('en-US'))
    if (-not $engine) { $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages() }
    if (-not $engine) { throw 'No OCR language is installed.' }
    $result = Wait-Operation ($engine.RecognizeAsync($bitmap)) ([Windows.Media.Ocr.OcrResult])
    $lines = foreach ($line in $result.Lines) {
        $boxes = @($line.Words | ForEach-Object { $_.BoundingRect })
        $x = ($boxes | ForEach-Object { $_.X } | Measure-Object -Minimum).Minimum
        $y = ($boxes | ForEach-Object { $_.Y } | Measure-Object -Minimum).Minimum
        $right = ($boxes | ForEach-Object { $_.X + $_.Width } | Measure-Object -Maximum).Maximum
        $bottom = ($boxes | ForEach-Object { $_.Y + $_.Height } | Measure-Object -Maximum).Maximum
        "{0}`t{1}`t{2}`t{3}`t{4}" -f $line.Text, [int]($Left + $x / $Scale), [int]($Top + $y / $Scale),
            [int](($right - $x) / $Scale), [int](($bottom - $y) / $Scale)
    }
    [IO.File]::WriteAllLines($Output, [string[]]@($lines), [Text.UTF8Encoding]::new($false))
} catch {
    [IO.File]::WriteAllText($Output, "ERROR`t$($_.Exception.GetBaseException().Message)", [Text.UTF8Encoding]::new($false))
}
'@

# Start reading the text in a rectangle of the screen: the picture is taken
# at once, the reading takes a few seconds. Keeps the enlarged crop as a file
# of the evidence.
function Start-ScreenText([string]$Name, [int]$X, [int]$Y, [int]$Width, [int]$Height) {
    $screen = [ArcForgeDesktop]::Screen()
    $X = [math]::Max(0, $X); $Y = [math]::Max(0, $Y)
    $Width = [math]::Min($Width, $screen[0] - $X); $Height = [math]::Min($Height, $screen[1] - $Y)
    $crop = Join-Path $Output "ocr-$Name.png"
    [AlertDesktop]::Crop($crop, $X, $Y, $Width, $Height, 2)
    $text = Join-Path $env:RUNNER_TEMP "ocr-$Name.txt"
    $start = [Diagnostics.ProcessStartInfo]::new((Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'))
    foreach ($argument in @('-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', $ocrScript,
            '-Path', $crop, '-Output', $text, '-Left', "$X", '-Top', "$Y", '-Scale', '2')) { $start.ArgumentList.Add($argument) }
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    [ordered]@{ process = [Diagnostics.Process]::Start($start); text = $text }
}

# The lines read, each @{ text; x; y; width; height } in screen pixels.
function Wait-ScreenText($Reading) {
    $process = $Reading.process
    $text = $Reading.text
    if (-not $process.WaitForExit(60000)) { $process.Kill(); return @([ordered]@{ text = 'ERROR: the OCR timed out'; x = 0; y = 0; width = 0; height = 0 }) }
    if (-not (Test-Path -LiteralPath $text)) { return @([ordered]@{ text = "ERROR: no OCR output, exit $($process.ExitCode)"; x = 0; y = 0; width = 0; height = 0 }) }
    @(Get-Content -LiteralPath $text -Encoding utf8 | Where-Object { $_ } | ForEach-Object {
            $parts = $_.Split("`t")
            if ($parts[0] -eq 'ERROR') { [ordered]@{ text = "ERROR: $($parts[1])"; x = 0; y = 0; width = 0; height = 0 } }
            else { [ordered]@{ text = $parts[0]; x = [int]$parts[1]; y = [int]$parts[2]; width = [int]$parts[3]; height = [int]$parts[4] } }
        })
}

function Read-ScreenText([string]$Name, [int]$X, [int]$Y, [int]$Width, [int]$Height) {
    Wait-ScreenText (Start-ScreenText $Name $X $Y $Width $Height)
}

function Join-Text($Lines) { (@($Lines) | ForEach-Object { $_.text }) -join ' | ' }

# The notification shows above the notification area, in a window of
# ShellExperienceHost named "New notification".
function Get-TaskbarTop {
    $screen = [ArcForgeDesktop]::Screen()
    $tray = [AlertDesktop]::At([int]($screen[0] - 30), [int]($screen[1] - 10))
    if ($tray -and $tray[1] -eq 'Shell_TrayWnd') { [int]$tray[6] } else { $screen[1] - 48 }
}

function Get-ToastPoints {
    $screen = [ArcForgeDesktop]::Screen()
    $top = Get-TaskbarTop
    # Parentheses: the comma binds more tightly than the minus.
    @(@([int]($screen[0] - 190), [int]($top - 60)), @([int]($screen[0] - 190), [int]($top - 110)), @([int]($screen[0] - 60), [int]($top - 40)))
}

function Find-Toast {
    foreach ($point in Get-ToastPoints) {
        $at = [AlertDesktop]::At($point[0], $point[1])
        if ($at -and $at[1] -eq 'Windows.UI.Core.CoreWindow' -and $at[2] -eq 'New notification') {
            return [ordered]@{ handle = [long]$at[0]; process = $at[3]; left = [int]$at[5]; top = [int]$at[6]; right = [int]$at[7]; bottom = [int]$at[8] }
        }
    }
}

# A notification under the pointer stays on the screen, also after its icon
# is gone, and would be taken for the next one.
#
# After a click on a notification, the next ones on the runner stayed until
# the pointer had been on them and left again, as if the shell still saw the
# pointer of the click on them.
function Reset-ToastHover($Toast) {
    [AlertDesktop]::Glide([int](($Toast.left + $Toast.right) / 2), [int](($Toast.top + $Toast.bottom) / 2))
    Start-Sleep -Milliseconds 400
    [AlertDesktop]::Park()
}

function Wait-NoToast {
    [AlertDesktop]::Park()
    $script:staleToasts = 0
    for ($round = 0; $round -lt 3; $round++) {
        try { $null = Wait-For 'the last notification to go' { -not (Find-Toast) } 10; return } catch { }
        $toast = Find-Toast
        if (-not $toast) { return }
        $script:staleToasts++
        if ($round -lt 2) {
            Note 'a notification stays on the screen; the pointer goes over it and away'
            Reset-ToastHover $toast
        } else {
            Note 'a notification stays on the screen; closing it'
            [AlertDesktop]::Glide($toast.right - 43, $toast.top + 52)
            [AlertDesktop]::Click($toast.right - 43, $toast.top + 52, $false)
            [AlertDesktop]::Park()
        }
    }
    if (Find-Toast) { Note 'a notification stayed on the screen' }
}

# Watch until a notification shows, or the time runs out. Records when the
# icon came, keeps a picture of the screen and reads the notification.
function Watch-Notification([int]$AppId, [string]$Frame, [double]$Seconds = 25) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $seen = [ordered]@{ icon_window = 0; icon_after = $null; icon_since = $null; toast_after = $null; toast = $null; frame = $null
        frames = @(); reading = $null }
    $shots = 0
    while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
        if (-not $seen.icon_window) {
            $icon = [AlertDesktop]::IconWindow($AppId)
            if ($icon) { $seen.icon_window = $icon; $seen.icon_after = [math]::Round($clock.Elapsed.TotalSeconds, 2); $seen.icon_since = [DateTime]::UtcNow }
        }
        $toast = Find-Toast
        if ($toast) {
            $seen.toast_after = [math]::Round($clock.Elapsed.TotalSeconds, 2)
            # The notification slides in. It stays about 5 s, so it is read
            # while the next step goes on.
            Start-Sleep -Milliseconds 500
            $toast = Find-Toast
            if (-not $toast) { continue }
            $seen.frame = Save-Screen $Frame
            $seen.reading = Start-ScreenText $Frame $toast.left $toast.top ($toast.right - $toast.left) ($toast.bottom - $toast.top)
            $seen.toast = $toast
            Note "notification after $($seen.toast_after) s at $($toast.left),$($toast.top)"
            return $seen
        }
        # Pictures of the screen while nothing was found, a few of them.
        if ($seen.icon_window -and $shots -lt 3 -and $clock.Elapsed.TotalSeconds -gt $seen.icon_after + 1.5 * $shots + 1) {
            $shots++
            $seen.frames += Save-Screen "$Frame-no-notification-$shots"
        }
        Start-Sleep -Milliseconds 100
    }
    $seen
}

# --------------------------------------------------------------- ArcForge
function Find-MainWindow([int]$AppId) {
    [ArcForgeDesktop]::Find($AppId, 'ArcForge', $false)
}

function Start-ArcForge([string]$How, [string]$Path, [string]$Settings) {
    $env:ARCFORGE_PORTABLE_HOME = $Settings
    $before = @(Get-Process arcforge -ErrorAction SilentlyContinue | ForEach-Object Id)
    if ($How -eq 'shortcut') {
        # As from the Start menu: the shell opens the shortcut.
        Start-Process -FilePath $Path
    } else {
        $null = Start-Process -FilePath $Path -PassThru -RedirectStandardError (Join-Path $Output "arcforge-stderr-$($script:frame).log")
    }
    $process = Wait-For 'ArcForge to start' {
        Get-Process arcforge -ErrorAction SilentlyContinue | Where-Object { $before -notcontains $_.Id } | Select-Object -First 1
    } 30
    $window = Wait-For 'the ArcForge window' {
        $handle = Find-MainWindow $process.Id
        if ($handle -ne [IntPtr]::Zero) {
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $handle) { [void][ArcForgeDesktop]::SetForegroundWindow($handle) }
            if ([ArcForgeDesktop]::GetForegroundWindow() -eq $handle) { $handle }
        }
    } 40
    [ArcForgeDesktop]::MoveIntoView($window)
    Start-Sleep -Seconds 1
    [ordered]@{ process = $process; window = $window; id = $process.Id }
}

$script:lastOwn = [IntPtr]::Zero
# A console of the runner, such as the one of wsl.exe on the Arm image, can
# open and take the front. Put it away and give the front back to the
# ArcForge window that had it.
function Press([int]$AppId, [string]$Chord) {
    if (-not [ArcForgeDesktop]::ForegroundIsProcess($AppId)) {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        Note "the front is $([ArcForgeDesktop]::ClassOf($foreground)) '$([ArcForgeDesktop]::Title($foreground))'; taking it back"
        Close-Intruders
        if ([ArcForgeDesktop]::ClassOf($foreground) -in @('ConsoleWindowClass', 'CASCADIA_HOSTING_WINDOW_CLASS')) {
            [AlertDesktop]::Minimize($foreground)
            Start-Sleep -Milliseconds 500
        }
        if ($script:lastOwn -ne [IntPtr]::Zero) { [void][ArcForgeDesktop]::SetForegroundWindow($script:lastOwn) }
        try { $null = Wait-For 'ArcForge in front again' { [ArcForgeDesktop]::ForegroundIsProcess($AppId) } 5 } catch { }
    }
    $script:lastOwn = [ArcForgeDesktop]::GetForegroundWindow()
    Send-Chord $AppId $Chord
}

function Wait-OwnWindow([int]$AppId, [string]$Title) {
    $found = Wait-For "the $Title window" {
        $handle = [ArcForgeDesktop]::Find($AppId, $Title, $true)
        if ($handle -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $handle -and (Get-NativeFocus $handle)) { $handle }
    } 20
    Start-Sleep -Milliseconds 700
    $found
}

function Get-FocusPart([IntPtr]$Window, [string]$Part) {
    $focus = Get-NativeFocus $Window
    if ($focus -and $focus.Contains($Part)) { $focus[$Part] } else { '' }
}

function Enter-Control([int]$AppId, [IntPtr]$Window, [string]$Name, [string]$Class = '') {
    for ($i = 0; $i -lt 60; $i++) {
        if ((Get-FocusPart $Window 'name').TrimEnd('.', [char]0x2026) -ceq $Name -and
            (-not $Class -or (Get-FocusPart $Window 'class') -ceq $Class)) { return }
        Press $AppId 'Tab'
        Start-Sleep -Milliseconds 100
    }
    throw "Tab did not reach $Name. The focus is at $(Get-NativeFocus $Window | ConvertTo-Json -Compress)."
}

function Select-Line([int]$AppId, [IntPtr]$Window, [string]$Pattern) {
    Press $AppId 'Home'
    for ($i = 0; $i -lt 40; $i++) {
        Start-Sleep -Milliseconds 150
        if ((Get-FocusPart $Window 'item') -match $Pattern) {
            if ([ArcForgeNativeFocus]::SelectedRow($Window) -notmatch $Pattern) { Press $AppId 'Space' }
            Start-Sleep -Milliseconds 300
            return
        }
        Press $AppId 'Down'
    }
    throw "The arrow keys did not reach $Pattern."
}

function Open-Page([int]$AppId, [IntPtr]$Window, [string]$Page) {
    Enter-Control $AppId $Window 'Pages'
    Select-Line $AppId $Window "^$([regex]::Escape($Page))$"
    Start-Sleep -Milliseconds 400
}

function Select-Option([int]$AppId, [IntPtr]$Window, [string]$Name, [string]$Option) {
    Enter-Control $AppId $Window $Name 'ComboBox'
    Press $AppId 'Home'
    for ($i = 0; $i -lt 20; $i++) {
        Start-Sleep -Milliseconds 250
        if ((Get-FocusPart $Window 'value') -ceq $Option) { return }
        Press $AppId 'Down'
    }
    throw "The arrow keys did not choose $Option."
}

# Step 2 of the issue, its first half: Settings > Presets > New…, Destination
# beside the chosen folder, Afterward > Show a notification.
function New-NotifyingPreset($App) {
    $id = $App.id
    Press $id 'Ctrl+Comma'
    $settings = Wait-OwnWindow $id 'ArcForge Settings'
    Open-Page $id $settings 'Presets'
    Enter-Control $id $settings 'New' 'Button'
    Press $id 'Space'
    $preset = Wait-OwnWindow $id "Preset ${open}New archive$shut"
    # A name of its own: "New archive" is also an item of the File menu.
    Enter-Control $id $preset 'Name' 'Edit'
    Press $id 'Ctrl+A'
    [ArcForgeDesktop]::TypeText($id, $script:PresetName)
    Start-Sleep -Milliseconds 600
    Press $id 'Tab'
    Select-Option $id $preset 'Destination' 'Beside the first chosen item'
    Start-Sleep -Milliseconds 600
    Open-Page $id $preset 'Afterward'
    Enter-Control $id $preset 'Show a notification' 'Button'
    Press $id 'Space'
    Start-Sleep -Milliseconds 800
    $state = Get-NativeFocus $preset
    $frame = Save-Screen 'preset-afterward'
    Press $id 'Escape'
    $null = Wait-OwnWindow $id 'ArcForge Settings'
    Press $id 'Escape'
    $null = Wait-For 'the archive window after Settings' { [ArcForgeDesktop]::GetForegroundWindow() -eq $App.window } 15
    $file = Join-Path $env:ARCFORGE_PORTABLE_HOME 'settings.json'
    $saved = if (Test-Path -LiteralPath $file) { Get-Content -LiteralPath $file -Raw } else { '' }
    [ordered]@{ checkbox = $state; frame = $frame; saved_notify = $saved -match '"notify"\s*:\s*true'
        saved_name = $saved.Contains($script:PresetName); saved_destination = $saved -match '"destination"' }
}

# Answer the windows over the archive window with Enter until one has the
# text, and return it.
function Wait-Question([int]$AppId, [IntPtr]$Main, [string]$Text) {
    for ($i = 0; $i -lt 3; $i++) {
        $window = Wait-For "a window with $Text" {
            $foreground = [ArcForgeDesktop]::GetForegroundWindow()
            if ($foreground -ne $Main -and [ArcForgeDesktop]::ProcessOf($foreground) -eq $AppId) { $foreground }
        } 30
        Start-Sleep -Milliseconds 700
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $window) { $i--; continue }
        $texts = @([AlertDesktop]::Texts($window)) + @(Get-Descendants (Get-Root $window) | ForEach-Object { Get-Name $_ })
        if (($texts -join ' ').Contains($Text, [StringComparison]::Ordinal)) { return $window }
        Note "answer $([ArcForgeDesktop]::Title($window)) with Enter: $(($texts | Where-Object { $_ } | Select-Object -First 12) -join ' | ')"
        $null = Save-Screen 'answered-with-enter'
        Press $AppId 'Enter'
        $null = Wait-For 'the next window' { [ArcForgeDesktop]::GetForegroundWindow() -ne $window } 10
    }
    throw "No window has $Text."
}

# File > New archive with preset > New archive, Add folders…, the folder,
# Create. Returns when the archive is being made.
function Start-Creation($App, [string]$Folder) {
    $id = $App.id
    Wait-NoToast
    # A window of the runner that takes the front closes the menu; then the
    # menu is opened again.
    for ($try = 1; ; $try++) {
        try {
            Press $id 'Alt+F'
            $null = Wait-For 'the File menu' { [ArcForgeDesktop]::PopupContains($id, 'New archive with preset') }
            Move-MenuTo $id 'New archive with preset'
            Press $id 'Right'
            $null = Wait-For 'the presets' { [ArcForgeDesktop]::PopupContains($id, $script:PresetName) }
            Move-MenuTo $id $script:PresetName
            Press $id 'Enter'
            break
        } catch {
            if ($try -ge 3) { throw }
            Note "the menu closed ($($_.Exception.Message)); once more"
            [AlertDesktop]::Keys(0, 0x1B)
            [AlertDesktop]::Keys(0, 0x1B)
            Close-Intruders
            $null = Restore-Front $App
        }
    }
    $window = Wait-Question $id $App.window 'Add folders'
    $null = Move-FocusTo $id @('Add folders') -Maximum 25
    Press $id 'Enter'
    $dialog = Wait-For 'the folder panel' {
        $panel = [ArcForgeDesktop]::Find($id, 'Choose Folders for New Archive', $true)
        if ($panel -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $panel) { $panel }
    } 20
    # Explorer's autocomplete can take input halfway through a typed path.
    # Paste it in one action on this disposable desktop, and verify both
    # the foreground and the complete value before accepting the folder.
    $null = Wait-For 'the focused Folder box' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $dialog -and (Get-FileNameBox)
    }
    Set-Clipboard -Value $Folder
    Send-Chord $id 'Ctrl+A'
    Send-Chord $id 'Ctrl+V'
    $null = Wait-For 'the complete folder path' {
        $box = Get-FileNameBox
        [ArcForgeDesktop]::GetForegroundWindow() -eq $dialog -and
            $box -and $box.Contains('value') -and $box.value -ceq $Folder
    }
    Press $id 'Enter'
    Start-Sleep -Seconds 2
    # Enter in the Folder box can open the folder instead of choosing it.
    $dialog = [ArcForgeDesktop]::Find($id, 'Choose Folders for New Archive', $true)
    if ($dialog -ne [IntPtr]::Zero) { Note 'the panel opened the folder; Enter again'; Press $id 'Enter' }
    $null = Wait-For 'the four files in New archive' {
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $window) { return }
        $texts = @([AlertDesktop]::Texts($window)) + @(Get-Descendants (Get-Root $window) | ForEach-Object { Get-Name $_ })
        ($texts -join ' ').Contains('4 files', [StringComparison]::Ordinal)
    } 30
    $null = Move-FocusTo $id @('Create') -Maximum 25
    Press $id 'Enter'
}

# Take the activation observation after 800 ms continuously in front.
# Never restore ArcForge here. The click itself must bring the app forward.
function Test-AlertActivation($Watch, $Front, [long]$Milliseconds) {
    if (-not $Front.foreground_is_arcforge -or $Front.main_minimized) {
        $Watch.since = $null
        return $false
    }
    if ($null -eq $Watch.since) { $Watch.since = $Milliseconds }
    $Milliseconds - $Watch.since -ge 800
}

function Test-Front($App) {
    $foreground = [ArcForgeDesktop]::GetForegroundWindow()
    [ordered]@{
        foreground_is_arcforge = [ArcForgeDesktop]::ProcessOf($foreground) -eq $App.id
        foreground_title = [ArcForgeDesktop]::Title($foreground)
        main_minimized = [AlertDesktop]::IsIconic($App.window)
    }
}

function Add-Step($Run, [string]$Number, [string]$Expected, [scriptblock]$Body) {
    $step = [ordered]@{ step = $Number; expected = $Expected; result = 'failed' }
    $Run.steps.Add($step)
    Note "== $($Run.package) step $Number"
    try {
        & $Body $step
        if ($step.result -eq 'failed' -and -not $step.Contains('reason')) { $step.result = 'passed' }
    } catch {
        $step.result = 'failed'
        $step.reason = $_.Exception.GetBaseException().Message
        $step.position = $_.InvocationInfo.PositionMessage
        try { $step.failure_frame = Save-Screen "failure-$($Run.package)-$Number" } catch { }
        Note "step $Number failed: $($step.reason)"
    }
    Save-Report
}

function Fail($Step, [string]$Why) { $Step.result = 'failed'; $Step.reason = $Why; Note "step $($Step.step): $Why" }

# --------------------------------------------------------------- the sources
$work = Join-Path ([IO.Path]::GetPathRoot($env:RUNNER_TEMP)) 'Alerts'
$null = New-Item -ItemType Directory -Force -Path $work
$sources = foreach ($name in 'Survey photos', 'Survey scans', 'Survey drafts', 'Survey quiet') {
    $folder = Join-Path $work $name
    $null = New-Item -ItemType Directory -Force -Path $folder
    $buffer = [byte[]]::new(25MB)
    foreach ($index in 1..4) {
        [Security.Cryptography.RandomNumberGenerator]::Fill($buffer)
        [IO.File]::WriteAllBytes((Join-Path $folder "Part $index.raw"), $buffer)
    }
    $folder
}
$report.sources = "four folders of 100 MiB each, four files of random bytes, under $work"

# --------------------------------------------------------------- OpenGL
# The hosted desktops have no OpenGL driver for ArcForge's window. The pinned
# Mesa llvmpipe library of prepare_windows_capture_driver.ps1 goes beside
# arcforge.exe; it is not part of the package.
$mesa = switch ($Target) {
    'x86_64-pc-windows-msvc' { @('x64', '08145a3717e0c1be0d97b74b53070f14eb39cb2f7de22f84fe20d1a581299c12') }
    'aarch64-pc-windows-msvc' { @('arm64', 'c74c960c0416f3fa7f55dd877c34bbb1408f097cdf20a5638cd10ac1c90ae3c5') }
}
$mesaFolder = Join-Path $env:RUNNER_TEMP 'mesa'
$null = New-Item -ItemType Directory -Force -Path $mesaFolder
$mesaArchive = Join-Path $mesaFolder 'mesa.7z'
Invoke-WebRequest -Uri "https://github.com/mmozeiko/build-mesa/releases/download/26.3.1/mesa-llvmpipe-$($mesa[0])-26.3.1.7z" -OutFile $mesaArchive -TimeoutSec 120
if ((Get-FileHash -LiteralPath $mesaArchive -Algorithm SHA256).Hash.ToLowerInvariant() -ne $mesa[1]) { throw 'The Mesa archive is not the pinned one.' }
$sevenZip = Join-Path $env:ProgramFiles '7-Zip/7z.exe'
if (-not (Test-Path -LiteralPath $sevenZip)) { $sevenZip = (Get-Command 7z.exe).Source }
& $sevenZip e $mesaArchive 'opengl32.dll' "-o$mesaFolder" -y -bso0 -bsp0
if ($LASTEXITCODE) { throw 'Could not extract opengl32.dll.' }
$openGl = Join-Path $mesaFolder 'opengl32.dll'
$report.opengl = "Mesa 26.3.1 llvmpipe opengl32.dll ($($mesa[0])), archive SHA-256 $($mesa[1]), copied beside arcforge.exe"

# --------------------------------------------------------------- notifications on
try {
    $report.notifications.first_sign_in_rounds = Close-FirstSignIn
    $report.notifications.desktop = Clear-Desktop
    $report.notifications.start_frame = Save-Screen 'desktop'
    $report.notifications.turned_off = Set-DoNotDisturb $false 'settings-do-not-disturb-off'
} catch {
    $report.notifications.error = $_.Exception.GetBaseException().Message
    $null = Save-Screen 'failure-settings'
}
Save-Report

# --------------------------------------------------------------- one package
function Test-Listed($Tray) { @(@($Tray.taskbar) + @($Tray.overflow) | Where-Object { $_ -match '^ArcForge' }).Count -gt 0 }

# Windows 11 centers the taskbar again when the hosted WSL prompt appears.
# Locate the button after the overflow closes and let the positions settle.
function Get-AlertTaskbarButton {
    $location = @{ last = ''; since = 0 }
    $positionClock = [Diagnostics.Stopwatch]::StartNew()
    Wait-For 'a stationary ArcForge taskbar button' {
        Close-Intruders
        $tray = $UIA::FromHandle((Get-TrayWindow))
        $button = Get-Descendants $tray | Where-Object { (Get-Name $_) -match '^ArcForge\b' -and
            $_.Current.AutomationId -notmatch 'NotifyItemIcon|SystemTrayIcon' -and $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::Button } |
            Select-Object -First 1
        $center = if ($button) { (Get-Center $button) -join ',' } else { '' }
        if ($center -ne $location.last) {
            $location.last = $center
            $location.since = $positionClock.ElapsedMilliseconds
        } elseif ($center -and $positionClock.ElapsedMilliseconds - $location.since -ge 500) {
            $button
        }
    } 10
}

# A right-click can still land on a neighbor as the taskbar moves.
# A generic Close window command alone is never permission to click it.
function Get-ArcForgeCloseCommand($Items) {
    if (-not ($Items | Where-Object { $_.text.Trim() -eq 'ArcForge' })) { return }
    $close = @($Items | Where-Object { $_.text -match '(^|\s)Close (window|all windows)$' })
    if ($close.Count -eq 1) { $close[0] }
}

# Right-click the settled button and identify the new window above it.
function Open-JumpList($Button) {
    $at = Get-Center $Button
    $top = Get-TaskbarTop
    $before = @{}
    foreach ($y in @(40, 90, 140)) { $before[$y] = ([AlertDesktop]::At($at[0], $top - $y) -join '|') }
    [AlertDesktop]::Click($at[0], $at[1], $true)
    $list = Wait-For 'the jump list' {
        foreach ($y in @(40, 90, 140)) {
            $window = [AlertDesktop]::At($at[0], $top - $y)
            if ($window -and ($window -join '|') -ne $before[$y] -and $window[1] -notin @('Shell_TrayWnd', 'Progman') -and
                $window[3] -ne 'arcforge') { return $window }
        }
    } 10
    Start-Sleep -Milliseconds 700
    [ordered]@{ handle = $list[0]; class = $list[1]; title = $list[2]; process = $list[3]
        left = [int]$list[5]; top = [int]$list[6]; right = [int]$list[7]; bottom = [int]$list[8] }
}

# The text of a notification that Watch-Notification found.
function Get-ToastText($Seen) {
    if (-not $Seen -or -not $Seen.reading) { return '' }
    if (-not $Seen.toast.Contains('text')) {
        $Seen.toast.text = @(Wait-ScreenText $Seen.reading)
        $Seen.toast.text_joined = Join-Text $Seen.toast.text
        Note "notification text: $($Seen.toast.text_joined)"
    }
    $Seen.toast.text_joined
}

# Title and archive name in the text of a notification.
function Test-ToastText($Step, $Seen, [string]$Archive) {
    $text = Get-ToastText $Seen
    $Step.notification = $Seen.toast
    if ($text -notmatch 'Archive created') { Fail $Step "The notification has no title: $text" }
    elseif ($text -notmatch "$([regex]::Escape($Archive)).{0,3} is ready") { Fail $Step "The notification does not name the archive: $text" }
}

function Test-Package([string]$Kind, [string]$How, [string]$Path) {
    $run = [ordered]@{ package = $Kind; launch = $How; path = $Path; steps = [Collections.Generic.List[object]]::new() }
    $report.packages.Add($run)
    $settings = Join-Path $work "Settings $Kind"
    $null = New-Item -ItemType Directory -Force -Path $settings
    $run.settings = $settings
    Get-ChildItem -LiteralPath $work -Filter '*.zip' | Remove-Item
    $script:app = $null
    $script:first = $null

    Add-Step $run '2' 'A notification with ArcForge''s icon, a title and a line that names the archive' {
        param($step)
        $script:app = Start-ArcForge $How $Path $settings
        $step.started = Save-Screen "$Kind-started"
        $step.preset = New-NotifyingPreset $script:app
        if (-not $step.preset.saved_notify) { throw 'The preset was not saved with a notification.' }
        Start-Creation $script:app $sources[0]
        [AlertDesktop]::Minimize($script:app.window)
        $null = Wait-For 'the minimized window' { [AlertDesktop]::IsIconic($script:app.window) } 5
        $step.minimized_before_the_notification = -not [AlertDesktop]::IconWindow($script:app.id)
        $seen = Watch-Notification $script:app.id "$Kind-step2-notification"
        $script:first = $seen
        $step.icon_after_seconds = $seen.icon_after
        $step.notification_after_seconds = $seen.toast_after
        $step.notification = $seen.toast
        $step.frame = $seen.frame
        $step.frames_without_notification = $seen.frames
        $step.archives = @(Get-ChildItem -LiteralPath $work -Filter '*.zip' | ForEach-Object { "$($_.Name) $($_.Length)" })
        if (-not $seen.toast) { Fail $step 'No notification showed.' }
        # The text is read after the click of step 3, while the notification
        # is still there for it.
    }
    $two = $run.steps[$run.steps.Count - 1]

    Add-Step $run '3' 'ArcForge comes to the front, and its icon disappears from the notification area' {
        param($step)
        $toast = if ($script:first) { $script:first.toast }
        if (-not $toast) { $step.result = 'blocked'; $step.reason = 'No notification to click.'; return }
        if (-not (Find-Toast)) {
            $step.result = 'blocked'
            $step.reason = 'The notification was gone before the click.'
            $step.frame = Save-Screen "$Kind-step3-no-notification"
            return
        }
        $x = [int](($toast.left + $toast.right) / 2)
        $y = [int](($toast.top + $toast.bottom) / 2)
        $step.clicked_at = @($x, $y)
        $step.under_the_pointer = [AlertDesktop]::At($x, $y)
        $step.windows_before_click = [AlertDesktop]::WindowsOf($script:app.id)
        [AlertDesktop]::Glide($x, $y)
        [AlertDesktop]::Click($x, $y, $false)
        [AlertDesktop]::Park()
        $watch = @{ since = $null }
        $activationClock = [Diagnostics.Stopwatch]::StartNew()
        $activated = $false
        try {
            $activated = Wait-For 'ArcForge in front' {
                $front = Test-Front $script:app
                if (-not $front.foreground_is_arcforge) { Close-Intruders }
                Test-AlertActivation $watch $front $activationClock.ElapsedMilliseconds
            } 8
        } catch { Note $_.Exception.Message }
        $step.stable_activation = $activated
        $step.front = Test-Front $script:app
        $step.foreground_after_click = "$([ArcForgeDesktop]::ClassOf([ArcForgeDesktop]::GetForegroundWindow())) $([ArcForgeDesktop]::GetForegroundWindow().ToInt64())"
        $step.windows_after_click = [AlertDesktop]::WindowsOf($script:app.id)
        $step.frame = Save-Screen "$Kind-step3-after-click"
        $gone = $false
        try { $gone = Wait-For 'the icon to go' { -not [AlertDesktop]::IconWindow($script:app.id) } 5 } catch { }
        $step.icon_window_left = [AlertDesktop]::IconWindow($script:app.id)
        $step.shell_icon_rect = [AlertDesktop]::IconRect($script:first.icon_window)
        $step.tray = Get-TrayIcons "$Kind-step3-notification-area"
        if ($two.result -eq 'passed') {
            Test-ToastText $two $script:first 'Survey photos.zip'
            $two.tray_while_shown = 'read in step 3, before the click: see the frame of step 2'
            Save-Report
        }
        if (-not $activated -or -not $step.front.foreground_is_arcforge -or $step.front.main_minimized) { Fail $step "ArcForge is not in front: $($step.front | ConvertTo-Json -Compress)" }
        elseif (-not $gone) { Fail $step 'The icon stayed in the notification area.' }
        elseif ($step.shell_icon_rect) { Fail $step 'The shell still has the icon.' }
        elseif (Test-Listed $step.tray) { Fail $step 'The notification area still lists ArcForge.' }
        # The overflow took the foreground; give it back for step 4.
        $null = Restore-Front $script:app
    }

    Add-Step $run '4' 'With ArcForge in front, the icon disappears after about 10 seconds' {
        param($step)
        if (-not (Restore-Front $script:app)) { throw 'ArcForge does not come to the front.' }
        Start-Creation $script:app $sources[1]
        $seen = Watch-Notification $script:app.id "$Kind-step4-notification-in-front"
        $step.frame = $seen.frame
        $icon = $seen.icon_window
        if (-not $icon) { throw 'No icon came.' }
        if (-not $seen.toast) { throw 'No notification showed.' }
        $since = $seen.icon_since
        $shown = [DateTime]::UtcNow.AddSeconds(-0.5)
        $step.front_while_shown = Test-Front $script:app
        # The overflow of the notification area would take the front, which
        # holds the icon; the shell says where the icon is instead.
        $step.shell_icon_rect_while_shown = [AlertDesktop]::IconRect($icon)
        # Something else in the front holds the icon, as it should; take
        # the front back as a user would, and say so.
        $step.front_taken_back = @()
        $null = Wait-For 'the icon to go' {
            if (-not [ArcForgeDesktop]::ForegroundIsProcess($script:app.id)) {
                $foreground = [ArcForgeDesktop]::GetForegroundWindow()
                $step.front_taken_back += "$([ArcForgeDesktop]::ClassOf($foreground)) '$([ArcForgeDesktop]::Title($foreground))'"
                Close-Intruders
                $null = Restore-Front $script:app
            }
            -not [AlertDesktop]::IconWindow($script:app.id)
        } 40
        $gone = [DateTime]::UtcNow
        # The shell takes the icon and shows the notification together, a
        # few seconds after ArcForge made its window; ArcForge counts the 10
        # seconds from then.
        $step.icon_window_seconds = [math]::Round(($gone - $since).TotalSeconds, 1)
        $step.icon_seconds = [math]::Round(($gone - $shown).TotalSeconds, 1)
        $step.front = Test-Front $script:app
        $null = Get-ToastText $seen
        $step.notification = $seen.toast
        $step.shell_icon_rect = [AlertDesktop]::IconRect($icon)
        $step.frame_after = Save-Screen "$Kind-step4-icon-gone"
        $step.tray_after = Get-TrayIcons
        $null = Restore-Front $script:app
        if (-not $step.front.foreground_is_arcforge) { Fail $step 'ArcForge left the front.' }
        elseif ($step.icon_seconds -lt 9 -or $step.icon_seconds -gt 13) { Fail $step "The icon stayed $($step.icon_seconds) s after the notification." }
        elseif ($step.shell_icon_rect) { Fail $step 'The shell still has the icon.' }
        elseif (Test-Listed $step.tray_after) { Fail $step 'The notification area still lists ArcForge.' }
    }

    Add-Step $run '5' 'After quitting from the taskbar, no icon stays in the notification area' {
        param($step)
        if (-not (Restore-Front $script:app)) { throw 'ArcForge does not come to the front.' }
        Start-Creation $script:app $sources[2]
        [AlertDesktop]::Minimize($script:app.window)
        $seen = Watch-Notification $script:app.id "$Kind-step5-notification"
        $step.frame = $seen.frame
        if ($seen.toast) { $null = Get-ToastText $seen; $step.notification = $seen.toast }
        $icon = $seen.icon_window
        if (-not $icon) { throw 'No icon came.' }
        if ($seen.toast -and $seen.toast.text_joined -notmatch 'Survey drafts\.zip') { throw "Another notification was on the screen: $($seen.toast.text_joined)" }
        # Let the notification go to the notification center first.
        $null = Wait-For 'the notification to go' { -not (Find-Toast) } 20
        $step.tray_before = Get-TrayIcons "$Kind-step5-notification-area-before"
        $button = Get-AlertTaskbarButton
        $step.taskbar_button = Get-Name $button
        $list = Open-JumpList $button
        $step.jump_list = $list
        $step.jump_list_frame = Save-Screen "$Kind-step5-jump-list"
        $items = @(Read-ScreenText "$Kind-step5-jump-list" $list.left $list.top ($list.right - $list.left) ($list.bottom - $list.top))
        $step.jump_list_items = Join-Text $items
        $close = Get-ArcForgeCloseCommand $items
        if (-not $close) { throw "Cannot identify ArcForge's Close window command: $($step.jump_list_items)" }
        $x = [int]($close.x + $close.width / 2)
        $y = [int]($close.y + $close.height / 2)
        $current = [AlertDesktop]::At($x, $y)
        if (-not $current -or $current[0] -ne $list.handle) { throw 'The jump list moved or closed during OCR.' }
        [AlertDesktop]::Click($x, $y, $false)
        $exited = $false
        try { $exited = Wait-For 'ArcForge to quit' { $script:app.process.HasExited } 30 } catch { }
        $step.exited = $exited
        Start-Sleep -Seconds 1
        $step.shell_icon_rect = [AlertDesktop]::IconRect($icon)
        $step.tray = Get-TrayIcons "$Kind-step5-notification-area-after"
        if (-not $exited) { Fail $step 'ArcForge did not quit.' }
        elseif ($step.shell_icon_rect) { Fail $step "The shell still has the icon at $($step.shell_icon_rect -join ',')." }
        elseif (Test-Listed $step.tray) { Fail $step 'The notification area still lists ArcForge.' }
    }

    Add-Step $run '6' 'With Do Not Disturb on, no banner; note whether the text is in the notification center' {
        param($step)
        if ($script:app -and -not $script:app.process.HasExited) {
            [ArcForgeDesktop]::Close($script:app.window)
            try { $null = Wait-For 'ArcForge to quit' { $script:app.process.HasExited } 20 } catch { Stop-Process -Id $script:app.id }
        }
        $step.do_not_disturb = Set-DoNotDisturb $true "$Kind-settings-do-not-disturb-on"
        try {
            $script:app = Start-ArcForge $How $Path $settings
            Start-Creation $script:app $sources[3]
            [AlertDesktop]::Minimize($script:app.window)
            $seen = Watch-Notification $script:app.id "$Kind-step6-banner" 15
            $step.icon_after_seconds = $seen.icon_after
            $step.banner = [bool]$seen.toast
            if ($seen.toast) {
                $null = Get-ToastText $seen
                $step.banner_text = $seen.toast.text_joined
                $step.banner_names_this_archive = $seen.toast.text_joined -match 'Survey quiet\.zip'
            }
            $step.banner_frame = $seen.frame
            $step.frames_without_banner = $seen.frames
            $step.tray = Get-TrayIcons "$Kind-step6-notification-area"
            # The notification center, Windows+N.
            [AlertDesktop]::Keys(0x5B, 0x4E)
            Start-Sleep -Seconds 2
            $screen = [ArcForgeDesktop]::Screen()
            $center = [AlertDesktop]::At($screen[0] - 120, 200)
            $step.notification_center_window = $center
            $step.notification_center_frame = Save-Screen "$Kind-step6-notification-center"
            $left = if ($center) { [math]::Max([int]$center[5], 0) } else { $screen[0] - 420 }
            $step.notification_center_text = Join-Text (Read-ScreenText "$Kind-step6-notification-center" $left 0 ($screen[0] - $left) (Get-TaskbarTop))
            $step.notification_center_has_text = $step.notification_center_text -match 'Archive created'
            [AlertDesktop]::Keys(0, 0x1B)
            Start-Sleep -Milliseconds 700
            if (-not $seen.icon_window) { Fail $step 'ArcForge did not show its icon.' }
            elseif ($seen.toast) { Fail $step 'A banner showed with Do Not Disturb on.' }
        } finally {
            $step.do_not_disturb_off_again = Set-DoNotDisturb $false "$Kind-settings-do-not-disturb-off-again"
            if ($script:app -and -not $script:app.process.HasExited) {
                [ArcForgeDesktop]::Close($script:app.window)
                try { $null = Wait-For 'ArcForge to quit' { $script:app.process.HasExited } 20 } catch { Stop-Process -Id $script:app.id }
            }
        }
    }
}

function Invoke-WithTestDriver([string]$Driver, [string]$Folder, [scriptblock]$Test) {
    # This file is outside the MSI inventory. Leave no test DLL behind
    # to keep the installation folder alive after uninstall.
    $library = Join-Path $Folder 'opengl32.dll'
    [IO.File]::Copy($Driver, $library, $false)
    try { & $Test } finally { [IO.File]::Delete($library) }
}

function Test-Packages {
    $report.package_files = @(Get-ChildItem -LiteralPath $Package -Recurse -File | ForEach-Object { "$($_.Name) $($_.Length)" })
    $zip = Get-ChildItem -LiteralPath $Package -Recurse -Filter "arcforge-*$Target*.zip" | Where-Object { $_.Name -notmatch 'library|symbols|debug' } |
        Select-Object -First 1
    if (-not $zip) { throw 'The package has no portable ZIP.' }
    $portable = Join-Path ([IO.Path]::GetPathRoot($env:RUNNER_TEMP)) 'ArcForge portable'
    Expand-Archive -LiteralPath $zip.FullName -DestinationPath $portable
    $exe = Get-ChildItem -LiteralPath $portable -Recurse -Filter 'arcforge.exe' | Select-Object -First 1
    Copy-Item -LiteralPath $openGl -Destination $exe.DirectoryName
    $report.portable = [ordered]@{ file = $zip.Name; sha256 = (Get-FileHash -LiteralPath $zip.FullName).Hash.ToLowerInvariant()
        product = Get-ProductIdentity $exe.FullName }
    Test-Package 'portable' 'program' $exe.FullName

    # The MSI, installed for the user as by a double click, started from its
    # Start menu shortcut.
    $msi = Get-ChildItem -LiteralPath $Package -Recurse -Filter '*.msi' | Select-Object -First 1
    if (-not $msi) { throw 'The package has no MSI.' }
    $msiLog = Join-Path $Output 'msi-install.log'
    $install = Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\msiexec.exe') -ArgumentList "/i `"$($msi.FullName)`" /qn /l*v `"$msiLog`"" -Wait -PassThru
    if ($install.ExitCode -ne 0) { throw "Installing ArcForge failed with exit code $($install.ExitCode)." }
    try {
        $installed = Get-ChildItem -LiteralPath (Join-Path $env:LOCALAPPDATA 'Programs\ArcForge') -Recurse -Filter 'arcforge.exe' | Select-Object -First 1
        $shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'ArcForge.lnk'
        $report.msi = [ordered]@{ file = $msi.Name; sha256 = (Get-FileHash -LiteralPath $msi.FullName).Hash.ToLowerInvariant()
            install_exit_code = $install.ExitCode; program = $installed.FullName; shortcut = (Test-Path -LiteralPath $shortcut) }
        if (-not $installed -or -not $report.msi.shortcut) { throw 'The program or its Start menu shortcut is missing.' }
        Invoke-WithTestDriver $openGl $installed.DirectoryName {
            try {
                Test-Package 'msi' 'shortcut' $shortcut
            } finally {
                foreach ($process in @(Get-Process arcforge -ErrorAction SilentlyContinue)) {
                    if ($process.Path -eq $installed.FullName) {
                        $process | Stop-Process -ErrorAction SilentlyContinue
                        if (-not $process.WaitForExit(15000)) { throw 'The installed app did not quit.' }
                    }
                }
            }
        }
    } finally {
        $remove = Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\msiexec.exe') -ArgumentList "/x `"$($msi.FullName)`" /qn" -Wait -PassThru
        if ($report.Contains('msi')) { $report.msi.uninstall_exit_code = $remove.ExitCode }
    }
    if ($remove.ExitCode -ne 0) { throw "Removing ArcForge failed with exit code $($remove.ExitCode)." }
}

try {
    if ($Program) {
        $exe = Get-Item -LiteralPath $Program
        Copy-Item -LiteralPath $openGl -Destination $exe.DirectoryName
        $report.build = [ordered]@{ program = $exe.FullName; product = Get-ProductIdentity $exe.FullName }
        Test-Package 'build' 'program' $exe.FullName
    } else {
        Test-Packages
    }
} catch {
    $report.error = $_.Exception.GetBaseException().Message
    $report.position = $_.InvocationInfo.PositionMessage
    try { $null = Save-Screen 'failure' } catch { }
} finally {
    Get-Process arcforge -ErrorAction SilentlyContinue | Stop-Process -ErrorAction SilentlyContinue
    Save-Report
}
function Assert-CompletionReport($Report, [switch]$FromBuild) {
    $failed = @($Report.packages | ForEach-Object { $_.steps } | Where-Object { $_.result -ne 'passed' })
    Write-Host "$($failed.Count) steps did not pass."
    if ($Report['error']) { throw $Report['error'] }
    if ($Report.notifications['error']) { throw $Report.notifications['error'] }
    $expected = if ($FromBuild) { 'build' } else { 'portable,msi' }
    if (($Report.packages.package -join ',') -ne $expected) {
        throw "Incomplete notification check. Expected $expected."
    }
    foreach ($run in $Report.packages) {
        if (($run.steps.step -join ',') -ne '2,3,4,5,6') { throw "Incomplete steps for $($run.package)." }
    }
    if ($failed.Count) { throw 'Some notification checks failed or were blocked. See report.json.' }
}

Assert-CompletionReport $report -FromBuild:([bool]$Program)
