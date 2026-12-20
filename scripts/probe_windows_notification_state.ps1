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
    $icon.ShowBalloonTip(10000, "Probe title $Name", "Probe body $Name", [System.Windows.Forms.ToolTipIcon]::Info)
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
