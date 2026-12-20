# Read what decides whether a notification is shown on a hosted Windows
# desktop, turn Do Not Disturb off in Settings through UI Automation when it
# is on, and show a test balloon. Probe only: it changes the runner's
# notification settings.
param([Parameter(Mandatory)][string]$Output)

$ErrorActionPreference = 'Continue'
Set-StrictMode -Version Latest
$null = New-Item -ItemType Directory -Force -Path $Output
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing.Common
# As in windows_desktop_input.ps1: the reference assemblies of PowerShell and
# the System.Drawing that it loads.
$framework = @([System.Drawing.Bitmap].Assembly.Location) + @(Get-ChildItem -LiteralPath (
        [IO.Path]::GetDirectoryName([System.Drawing.Bitmap].Assembly.Location)) -Filter 'System.Private.Windows.*.dll' |
        ForEach-Object FullName)
$frameworkNames = @($framework | ForEach-Object { [IO.Path]::GetFileName($_) })
$references = @(Get-ChildItem -LiteralPath (Join-Path $PSHOME 'ref') -Filter '*.dll' |
        Where-Object { $frameworkNames -notcontains $_.Name } | ForEach-Object FullName) + $framework
Add-Type -ReferencedAssemblies @($references | Sort-Object -Unique) -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;

public static class NotificationProbe
{
    delegate bool Visitor(IntPtr hwnd, IntPtr state);
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] static extern bool EnumWindows(Visitor visitor, IntPtr state);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder text, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder text, int size);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("shell32.dll")] static extern int SHQueryUserNotificationState(out int state);
    [DllImport("ntdll.dll")] static extern int NtQueryWnfStateData(ref ulong name, IntPtr type, IntPtr scope, out uint stamp, byte[] buffer, ref uint size);

    // WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED: 0 off, 1 priority only, 2 alarms only.
    public static string QuietHours()
    {
        ulong name = 0x0D83063EA3BF1C75UL;
        uint stamp, size = 16;
        var buffer = new byte[16];
        int status = NtQueryWnfStateData(ref name, IntPtr.Zero, IntPtr.Zero, out stamp, buffer, ref size);
        return String.Format("status=0x{0:x8} size={1} value={2}", status, size, size >= 4 ? BitConverter.ToInt32(buffer, 0).ToString() : "none");
    }

    // QUERY_USER_NOTIFICATION_STATE: 5 accepts notifications, 6 quiet time.
    public static string UserState()
    {
        int state;
        int result = SHQueryUserNotificationState(out state);
        return String.Format("hresult=0x{0:x8} state={1}", result, state);
    }

    public static List<string> Windows()
    {
        var found = new List<string>();
        EnumWindows((hwnd, state) => {
            if (!IsWindowVisible(hwnd)) return true;
            var title = new StringBuilder(512);
            var name = new StringBuilder(256);
            GetWindowText(hwnd, title, title.Capacity);
            GetClassName(hwnd, name, name.Capacity);
            uint pid;
            GetWindowThreadProcessId(hwnd, out pid);
            string process = "";
            try { process = Process.GetProcessById((int)pid).ProcessName; } catch (Exception) { }
            Rect rect;
            GetWindowRect(hwnd, out rect);
            found.Add(String.Format("{0}|{1}|{2}|{3}|{4},{5},{6},{7}", hwnd.ToInt64(), name, title, process,
                rect.Left, rect.Top, rect.Right, rect.Bottom));
            return true;
        }, IntPtr.Zero);
        return found;
    }

    public static void Screen(string file)
    {
        int x = GetSystemMetrics(76), y = GetSystemMetrics(77), width = GetSystemMetrics(78), height = GetSystemMetrics(79);
        using (var bitmap = new Bitmap(width, height))
        using (var graphics = Graphics.FromImage(bitmap))
        {
            graphics.CopyFromScreen(x, y, 0, 0, new Size(width, height));
            bitmap.Save(file, ImageFormat.Png);
        }
    }

    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, int x, int y, uint data, UIntPtr extra);
    [StructLayout(LayoutKind.Sequential)] public struct Pt { public int X, Y; }
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Pt point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr hwnd, int attribute, out int value, int size);
    static string Line(IntPtr hwnd)
    {
        var title = new StringBuilder(512);
        var name = new StringBuilder(256);
        GetWindowText(hwnd, title, title.Capacity);
        GetClassName(hwnd, name, name.Capacity);
        uint pid;
        GetWindowThreadProcessId(hwnd, out pid);
        string process = "";
        try { process = Process.GetProcessById((int)pid).ProcessName; } catch (Exception) { }
        Rect rect;
        GetWindowRect(hwnd, out rect);
        int cloaked;
        DwmGetWindowAttribute(hwnd, 14, out cloaked, 4);
        return String.Format("{0}|{1}|{2}|{3}|{4},{5},{6},{7}|visible={8}|cloaked={9}", hwnd.ToInt64(), name, title, process,
            rect.Left, rect.Top, rect.Right, rect.Bottom, IsWindowVisible(hwnd), cloaked);
    }
    public static string At(int x, int y)
    {
        IntPtr hwnd = WindowFromPoint(new Pt { X = x, Y = y });
        if (hwnd == IntPtr.Zero) return "none";
        return Line(hwnd) + " root " + Line(GetAncestor(hwnd, 2));
    }
    // Every top-level window of the shell hosts, visible or not.
    public static List<string> ShellWindows()
    {
        var found = new List<string>();
        EnumWindows((hwnd, state) => {
            string line = Line(hwnd);
            if (line.Contains("ShellExperienceHost") || line.Contains("CoreWindow") || line.Contains("Xaml") || line.Contains("Toast") || line.Contains("otification"))
                found.Add(line);
            return true;
        }, IntPtr.Zero);
        return found;
    }

    public static void Click(int x, int y, bool right)
    {
        SetCursorPos(x, y);
        System.Threading.Thread.Sleep(80);
        mouse_event(right ? 0x0008u : 0x0002u, 0, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(50);
        mouse_event(right ? 0x0010u : 0x0004u, 0, 0, 0, UIntPtr.Zero);
    }

    public static void Chord(byte modifier, byte key)
    {
        if (modifier != 0) keybd_event(modifier, 0, 0, UIntPtr.Zero);
        keybd_event(key, 0, 0, UIntPtr.Zero);
        keybd_event(key, 0, 2, UIntPtr.Zero);
        if (modifier != 0) keybd_event(modifier, 0, 2, UIntPtr.Zero);
    }
}
'@
[void][NotificationProbe]::SetProcessDPIAware()

$log = [Collections.Generic.List[string]]::new()
function Note([string]$Text) { $line = "$(Get-Date -Format 'HH:mm:ss.fff') $Text"; $log.Add($line); Write-Host $line }

function Read-Values([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { return "$Path`: missing" }
    $item = Get-Item -LiteralPath $Path
    $values = foreach ($name in $item.GetValueNames()) {
        $value = $item.GetValue($name, $null, 'DoNotExpandEnvironmentNames')
        if ($value -is [byte[]]) { $value = 'bytes:' + [Convert]::ToHexString($value) }
        "$name=$value"
    }
    "$Path`: " + ($values -join '; ')
}

function Read-State([string]$When) {
    Note "== state $When"
    Note ("quiet hours (WNF): " + [NotificationProbe]::QuietHours())
    Note ("SHQueryUserNotificationState: " + [NotificationProbe]::UserState())
    foreach ($path in @(
            'HKCU:\Software\Microsoft\Windows\CurrentVersion\PushNotifications',
            'HKCU:\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings',
            'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced',
            'HKCU:\Software\Policies\Microsoft\Windows\Explorer',
            'HKLM:\SOFTWARE\Policies\Microsoft\Windows\Explorer',
            'HKCU:\Software\Policies\Microsoft\Windows\CurrentVersion\PushNotifications',
            'HKLM:\SOFTWARE\Policies\Microsoft\Windows\CurrentVersion\PushNotifications',
            'HKCU:\Software\Microsoft\Windows\CurrentVersion\QuietHours')) {
        Note (Read-Values $path)
    }
    $store = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current'
    if (Test-Path -LiteralPath $store) {
        Get-ChildItem -LiteralPath $store | Where-Object { $_.PSChildName -match 'quiet|notif|donotdisturb' } |
            ForEach-Object { Note "cloudstore: $($_.PSChildName)" }
    }
}

function Find-SettingsWindow {
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, 'Settings')
    foreach ($window in $root.FindAll([System.Windows.Automation.TreeScope]::Children, $condition)) { return $window }
}

function Get-Tree($Element, [string]$File) {
    $lines = foreach ($item in $Element.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.Condition]::TrueCondition)) {
        try {
            $current = $item.Current
            $toggle = $null
            $state = ''
            if ($item.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$toggle)) {
                $state = " toggle=$($toggle.Current.ToggleState)"
            }
            "$($current.ControlType.ProgrammaticName) name='$($current.Name)' id='$($current.AutomationId)' class='$($current.ClassName)' offscreen=$($current.IsOffscreen)$state"
        } catch { "unreadable: $($_.Exception.Message)" }
    }
    Set-Content -LiteralPath (Join-Path $Output $File) -Value $lines -Encoding utf8
    $lines
}

$version = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
Note "os: $($version.ProductName) $($version.EditionID) $($version.InstallationType) $($version.DisplayVersion) build $($version.CurrentBuild).$($version.UBR)"
Note "image: $env:ImageOS $env:ImageVersion arch $([Runtime.InteropServices.RuntimeInformation]::OSArchitecture)"
Note "interactive: $([Environment]::UserInteractive) session $((Get-Process -Id $PID).SessionId)"
Note ("explorer: " + (@(Get-Process explorer -ErrorAction SilentlyContinue | ForEach-Object { "$($_.Id)/s$($_.SessionId)" }) -join ' '))
function Get-RootWindows {
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    foreach ($window in $root.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition)) {
        try {
            $current = $window.Current
            $process = try { (Get-Process -Id $current.ProcessId).ProcessName } catch { '?' }
            $r = $current.BoundingRectangle
            "$($current.NativeWindowHandle)|$($current.ClassName)|$($current.Name)|$process|$([int]$r.X),$([int]$r.Y),$([int]$r.Width),$([int]$r.Height)|offscreen=$($current.IsOffscreen)"
        } catch { }
    }
}

# The privacy questions of a first sign-in cover the screen of some images.
function Close-Oobe {
    for ($round = 0; $round -lt 8; $round++) {
        $proxy = @([NotificationProbe]::Windows() | Where-Object { $_.Split('|')[1] -eq 'Shell_OOBEProxy' })
        if (-not $proxy) { Note "no first sign-in window after $round rounds"; return }
        Note "first sign-in window: $($proxy -join ' / ')"
        $root = [System.Windows.Automation.AutomationElement]::RootElement
        $buttons = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                [System.Windows.Automation.PropertyCondition]::new(
                    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                    [System.Windows.Automation.ControlType]::Button)) | Where-Object {
                try { $_.Current.Name -in @('Accept', 'Next', 'Skip', 'Not now', 'Skip for now') -and -not $_.Current.IsOffscreen } catch { $false } })
        Note ("buttons: " + (@($buttons | ForEach-Object { "$($_.Current.Name)@$((Get-Process -Id $_.Current.ProcessId).ProcessName)" }) -join ', '))
        $button = @($buttons | Where-Object { $_.Current.Name -eq 'Accept' }) + @($buttons | Where-Object { $_.Current.Name -ne 'Accept' }) | Select-Object -First 1
        if ($button) {
            $pattern = $null
            if ($button.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
                Note "invoke $($button.Current.Name)"
                $pattern.Invoke()
            } else {
                $r = $button.Current.BoundingRectangle
                Note "click $($button.Current.Name) at $r"
                [NotificationProbe]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2), $false)
            }
        } else {
            Note 'no button; Enter'
            [NotificationProbe]::Chord(0, 0x0D)
        }
        Start-Sleep -Seconds 3
        [NotificationProbe]::Screen((Join-Path $Output "00-oobe-$round.png"))
    }
}
Set-Content -LiteralPath (Join-Path $Output 'uia-root-start.txt') -Value (Get-RootWindows) -Encoding utf8
Close-Oobe
Read-State 'at start'
[NotificationProbe]::Screen((Join-Path $Output '01-desktop.png'))
Set-Content -LiteralPath (Join-Path $Output 'windows-start.txt') -Value ([NotificationProbe]::Windows()) -Encoding utf8

function Show-Balloon([string]$Name) {
    Note "== balloon $Name"
    $before = @{}
    foreach ($line in [NotificationProbe]::Windows()) { $before[$line.Split('|')[0]] = $true }
    $icon = [System.Windows.Forms.NotifyIcon]::new()
    $icon.Icon = [System.Drawing.SystemIcons]::Information
    $icon.Text = 'Probe'
    $icon.Visible = $true
    $script:clicked = $false
    $icon.add_BalloonTipClicked({ $script:clicked = $true })
    $icon.ShowBalloonTip(10000, "Probe title $Name", "Probe body $Name", [System.Windows.Forms.ToolTipIcon]::Info)
    $rootBefore = @{}
    foreach ($line in Get-RootWindows) { $rootBefore[$line] = $true }
    Set-Content -LiteralPath (Join-Path $Output "shell-windows-$Name-before.txt") -Value ([NotificationProbe]::ShellWindows()) -Encoding utf8
    $shellSeen = @{}
    $pointSeen = @{}
    $clickedAt = $null
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $shot = 0
    $seen = @{}
    while ($clock.Elapsed.TotalSeconds -lt 9) {
        [System.Windows.Forms.Application]::DoEvents()
        foreach ($line in [NotificationProbe]::Windows()) {
            $handle = $line.Split('|')[0]
            if (-not $before.ContainsKey($handle) -and -not $seen.ContainsKey($handle)) {
                $seen[$handle] = $true
                Note ("new window after {0:n1} s: {1}" -f $clock.Elapsed.TotalSeconds, $line)
            }
        }
        foreach ($line in Get-RootWindows) {
            if (-not $rootBefore.ContainsKey($line)) {
                $rootBefore[$line] = $true
                Note ("new UIA root child after {0:n1} s: {1}" -f $clock.Elapsed.TotalSeconds, $line)
            }
        }
        foreach ($line in [NotificationProbe]::ShellWindows()) {
            if (-not $shellSeen.ContainsKey($line)) { $shellSeen[$line] = $true; Note ("shell window after {0:n1} s: {1}" -f $clock.Elapsed.TotalSeconds, $line) }
        }
        foreach ($point in @(@(834, 650), @(700, 600), @(980, 700))) {
            $at = [NotificationProbe]::At($point[0], $point[1])
            $key = "$($point -join ',') $at"
            if (-not $pointSeen.ContainsKey($key)) {
                $pointSeen[$key] = $true
                Note ("window at {0} after {1:n1} s: {2}" -f ($point -join ','), $clock.Elapsed.TotalSeconds, $at)
                try {
                    $element = [System.Windows.Automation.AutomationElement]::FromPoint([System.Windows.Point]::new($point[0], $point[1]))
                    $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
                    $chain = @()
                    for ($depth = 0; $element -and $depth -lt 8; $depth++) {
                        $chain += "$($element.Current.ControlType.ProgrammaticName) '$($element.Current.Name)' class '$($element.Current.ClassName)' id '$($element.Current.AutomationId)' pid $($element.Current.ProcessId)"
                        $element = $walker.GetParent($element)
                    }
                    Note ("  UIA at point: " + ($chain -join ' < '))
                } catch { Note "  UIA at point failed: $($_.Exception.Message)" }
            }
        }
        if (-not $clickedAt -and $Name -eq 'after' -and $clock.Elapsed.TotalSeconds -gt 2.5) {
            # The body of the notification, where the screenshots show it.
            [NotificationProbe]::Click(834, 655, $false)
            $clickedAt = $clock.Elapsed.TotalSeconds
            Note 'clicked at 834,655'
        }
        if (-not $clickedAt) {
            $root = [System.Windows.Automation.AutomationElement]::RootElement
            $text = @($root.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition) |
                Where-Object { try { $_.Current.Name -match 'notification' } catch { $false } } | ForEach-Object {
                    $window = $_
                    @($window.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                        [System.Windows.Automation.Condition]::TrueCondition)) | Where-Object { try { $_.Current.Name -match "Probe title $Name" } catch { $false } }
                }) | Select-Object -First 1
            if ($text) {
                $r = $text.Current.BoundingRectangle
                Note ("toast element after {0:n1} s: {1} '{2}' at {3}" -f $clock.Elapsed.TotalSeconds, $text.Current.ControlType.ProgrammaticName, $text.Current.Name, $r)
                [NotificationProbe]::Screen((Join-Path $Output "balloon-$Name-toast.png"))
                if ($Name -eq 'after') {
                    [NotificationProbe]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2), $false)
                    $clickedAt = $clock.Elapsed.TotalSeconds
                    Note "clicked the toast"
                } else { $clickedAt = -1 }
            }
        }
        if ($clock.Elapsed.TotalSeconds -ge $shot * 1.5 + 1) {
            $shot++
            [NotificationProbe]::Screen((Join-Path $Output "balloon-$Name-$shot.png"))
        }
        Start-Sleep -Milliseconds 200
    }
    $toast = $null
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    foreach ($window in $root.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition)) {
        try {
            if ($window.Current.Name -match 'notification') {
                Note "top-level UIA: '$($window.Current.Name)' class '$($window.Current.ClassName)'"
                $null = Get-Tree $window "toast-$Name-tree.txt"
            }
        } catch { }
    }
    Note "BalloonTipClicked: $script:clicked"
    # The icon in the notification area: the taskbar, then its overflow.
    $tray = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr][long](@([NotificationProbe]::Windows() | Where-Object { $_.Split('|')[1] -eq 'Shell_TrayWnd' })[0].Split('|')[0]))
    $names = @($tray.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) |
        ForEach-Object { try { "$($_.Current.ControlType.ProgrammaticName) '$($_.Current.Name)' id '$($_.Current.AutomationId)' class '$($_.Current.ClassName)'" } catch { } })
    Set-Content -LiteralPath (Join-Path $Output "tray-$Name.txt") -Value $names -Encoding utf8
    $chevron = @($tray.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) |
        Where-Object { try { $_.Current.Name -match 'hidden icons' } catch { $false } }) | Select-Object -First 1
    if ($chevron) {
        $r = $chevron.Current.BoundingRectangle
        [NotificationProbe]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2), $false)
        Start-Sleep -Seconds 2
        [NotificationProbe]::Screen((Join-Path $Output "tray-$Name-overflow.png"))
        Set-Content -LiteralPath (Join-Path $Output "uia-root-overflow-$Name.txt") -Value (Get-RootWindows) -Encoding utf8
        $root = [System.Windows.Automation.AutomationElement]::RootElement
        $overflow = @($root.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition) |
            Where-Object { try { $_.Current.Name -match 'overflow' } catch { $false } }) | Select-Object -First 1
        if ($overflow) {
            $names = @($overflow.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) |
                ForEach-Object { try { "$($_.Current.ControlType.ProgrammaticName) '$($_.Current.Name)' id '$($_.Current.AutomationId)'" } catch { } })
            Set-Content -LiteralPath (Join-Path $Output "tray-$Name-overflow.txt") -Value $names -Encoding utf8
        }
        [NotificationProbe]::Chord(0, 0x1B)
        Start-Sleep -Seconds 1
    } else { Note 'no hidden icons button' }
    $icon.Visible = $false
    $icon.Dispose()
}

Show-Balloon 'before'

# The notification center with Win+N.
[NotificationProbe]::Chord(0x5B, 0x4E)
Start-Sleep -Seconds 2
[NotificationProbe]::Screen((Join-Path $Output '02-notification-center-before.png'))
Set-Content -LiteralPath (Join-Path $Output 'windows-center.txt') -Value ([NotificationProbe]::Windows()) -Encoding utf8
[NotificationProbe]::Chord(0, 0x1B)
Start-Sleep -Seconds 1

# Settings > System > Notifications.
Start-Process 'ms-settings:notifications'
$settings = $null
for ($i = 0; $i -lt 60 -and -not $settings; $i++) { Start-Sleep -Milliseconds 500; $settings = Find-SettingsWindow }
if ($settings) {
    Start-Sleep -Seconds 3
    [NotificationProbe]::Screen((Join-Path $Output '03-settings-notifications.png'))
    $tree = Get-Tree $settings 'settings-tree-before.txt'
    $toggles = @($settings.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::IsTogglePatternAvailableProperty, $true)))
    foreach ($toggle in $toggles) {
        $pattern = $toggle.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
        Note "toggle '$($toggle.Current.Name)' id '$($toggle.Current.AutomationId)': $($pattern.Current.ToggleState)"
    }
    foreach ($toggle in $toggles) {
        $name = $toggle.Current.Name
        $pattern = $toggle.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
        if ($name -match 'Do not disturb' -and $pattern.Current.ToggleState -eq 'On') {
            Note "turning '$name' off"
            $pattern.Toggle()
            Start-Sleep -Seconds 2
            Note "now: $($pattern.Current.ToggleState)"
        }
        if ($name -match '^Notifications' -and $pattern.Current.ToggleState -eq 'Off') {
            Note "turning '$name' on"
            $pattern.Toggle()
            Start-Sleep -Seconds 2
            Note "now: $($pattern.Current.ToggleState)"
        }
    }
    $group = @($settings.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::NameProperty, 'Turn on do not disturb automatically')) |
        Where-Object { $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::Group }) | Select-Object -First 1
    if ($group) {
        $expander = $group.FindFirst([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty, 'EntityItemButton'))
        $pattern = $null
        if ($expander -and $expander.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$pattern)) {
            $pattern.Expand(); Note 'expanded the automatic rules'
        } elseif ($expander -and $expander.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
            $pattern.Invoke(); Note 'invoked the automatic rules'
        } elseif ($expander -and $expander.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pattern)) {
            $pattern.Toggle(); Note 'toggled the automatic rules'
        } else { Note 'the automatic rules do not expand' }
        Start-Sleep -Seconds 2
        foreach ($box in @($settings.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                    [System.Windows.Automation.PropertyCondition]::new(
                        [System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::CheckBox)))) {
            $toggle = $null
            if ($box.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$toggle)) {
                Note "rule '$($box.Current.Name)': $($toggle.Current.ToggleState)"
            }
        }
    }
    [NotificationProbe]::Screen((Join-Path $Output '04-settings-notifications-after.png'))
    $null = Get-Tree $settings 'settings-tree-after.txt'
    $pattern = $settings.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern)
    $pattern.Close()
} else {
    Note 'no Settings window'
    [NotificationProbe]::Screen((Join-Path $Output '03-no-settings.png'))
}
Start-Sleep -Seconds 2
Read-State 'after Settings'
Show-Balloon 'after'
[NotificationProbe]::Chord(0x5B, 0x4E)
Start-Sleep -Seconds 2
[NotificationProbe]::Screen((Join-Path $Output '05-notification-center-after.png'))
[NotificationProbe]::Chord(0, 0x1B)
Set-Content -LiteralPath (Join-Path $Output 'log.txt') -Value $log -Encoding utf8
