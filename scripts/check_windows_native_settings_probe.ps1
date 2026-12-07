# Observe toolbar Settings through real input on an isolated Win32 desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [switch]$CompileOnly
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Use an isolated interactive GitHub-hosted desktop.'
}
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName WindowsBase
# Read the Win32 roles through the desktop .NET Framework's built-in proxies.

Add-Type -ReferencedAssemblies 'System.Drawing.dll', 'Accessibility.dll' -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class ToolbarDesktop
{
    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }
    delegate bool WindowVisitor(IntPtr hwnd, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumWindows(WindowVisitor visitor, IntPtr state);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr hwnd, uint flag);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hwnd, int id);
    [DllImport("oleacc.dll")]
    static extern int AccessibleObjectFromWindow(IntPtr hwnd, uint objectId, ref Guid iid,
        [MarshalAs(UnmanagedType.Interface)] out Accessibility.IAccessible accessible);

    public sealed class AccessibleControl
    {
        public int Result;
        public string Name;
        public string Role;
        public string[] ChildNames;
    }

    public static AccessibleControl ClientAccessibility(IntPtr hwnd)
    {
        var info = new AccessibleControl();
        var iid = typeof(Accessibility.IAccessible).GUID;
        Accessibility.IAccessible client;
        info.Result = AccessibleObjectFromWindow(hwnd, unchecked((uint)-4), ref iid, out client); // OBJID_CLIENT
        if (info.Result >= 0 && client != null)
        {
            try
            {
                info.Name = client.get_accName(0);
                info.Role = Convert.ToString(client.get_accRole(0));
                int count = Math.Min(client.accChildCount, 16);
                info.ChildNames = new string[count];
                for (int child = 1; child <= count; child++)
                    info.ChildNames[child - 1] = client.get_accName(child);
            }
            catch (COMException error)
            {
                info.Result = error.ErrorCode;
            }
        }
        return info;
    }
    [DllImport("user32.dll", SetLastError = true)] static extern IntPtr SendMessageTimeout(IntPtr hwnd, uint message, UIntPtr wparam, IntPtr lparam, uint flags, uint milliseconds, out IntPtr result);

    public static int ControlState(IntPtr hwnd, uint message)
    {
        IntPtr result;
        if (SendMessageTimeout(hwnd, message, UIntPtr.Zero, IntPtr.Zero, 2, 1000, out result) == IntPtr.Zero)
            throw new Win32Exception(Marshal.GetLastWin32Error());
        return result.ToInt32();
    }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder name, int capacity);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder title, int size);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out NativeRect bounds);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd, out NativeRect bounds);
    [DllImport("user32.dll", SetLastError = true)] static extern bool ClientToScreen(IntPtr hwnd, ref Point point);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flag);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetWindowPos(IntPtr hwnd, IntPtr order, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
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
            uint pid;
            GetWindowThreadProcessId(hwnd, out pid);
            if (pid != processId || !IsWindowVisible(hwnd)) return true;
            var text = new StringBuilder(240);
            GetWindowText(hwnd, text, text.Capacity);
            if (text.ToString() != title) return true;
            found = hwnd;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    public static Rectangle Frame(IntPtr hwnd)
    {
        NativeRect bounds;
        int result = DwmGetWindowAttribute(hwnd, 9, out bounds, Marshal.SizeOf(typeof(NativeRect)));
        if (result != 0) Marshal.ThrowExceptionForHR(result);
        return Rectangle.FromLTRB(bounds.Left, bounds.Top, bounds.Right, bounds.Bottom);
    }

    public static void Compact(IntPtr hwnd)
    {
        NativeRect outer;
        if (GetForegroundWindow() != hwnd || !GetWindowRect(hwnd, out outer))
            throw new InvalidOperationException("The Settings dialog is unavailable for resizing.");
        var size = ClientSize(hwnd);
        var corner = new Point();
        bool found = false;
        for (int offset = 1; offset <= 12; offset++)
        {
            var candidate = new Point(outer.Right - offset, outer.Bottom - offset);
            var coordinates = new IntPtr((candidate.Y << 16) | (candidate.X & 0xFFFF));
            IntPtr hit;
            if (GetAncestor(WindowFromPoint(candidate), 2) == hwnd &&
                SendMessageTimeout(hwnd, 0x0084, UIntPtr.Zero, coordinates, 2, 1000, out hit) != IntPtr.Zero &&
                hit.ToInt32() == 17) // WM_NCHITTEST returned HTBOTTOMRIGHT.
            {
                corner = candidate;
                found = true;
                break;
            }
        }
        if (!found || !SetCursorPos(corner.X, corner.Y))
            throw new InvalidOperationException("Could not reach the Settings resize corner.");
        Thread.Sleep(55);
        mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
        try
        {
            for (int step = 1; step <= 12; step++)
            {
                var fraction = step / 12.0;
                if (!SetCursorPos(corner.X - (int)((size[0] - 80) * fraction),
                                  corner.Y - (int)((size[1] - 80) * fraction)))
                    throw new Win32Exception(Marshal.GetLastWin32Error());
                Thread.Sleep(30);
            }
        }
        finally { mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero); }
        Thread.Sleep(250);
        var compact = ClientSize(hwnd);
        if (compact[0] >= size[0] || compact[1] >= size[1] || compact[0] <= 80 || compact[1] <= 80)
            throw new InvalidOperationException("The Settings dialog did not stop at a usable minimum size.");
    }

    public static int[] ClientSize(IntPtr hwnd)
    {
        NativeRect bounds;
        if (!GetClientRect(hwnd, out bounds)) throw new Win32Exception(Marshal.GetLastWin32Error());
        return new[] { bounds.Right, bounds.Bottom };
    }

    public static void MoveWorkspaceIntoCaptureArea(IntPtr hwnd)
    {
        if (!SetWindowPos(hwnd, IntPtr.Zero, 12, 12, 0, 0, 0x0015))
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    public static bool FrameReady(IntPtr hwnd)
    {
        var frame = Frame(hwnd);
        if (GetForegroundWindow() != hwnd || frame.Left < 0 || frame.Top < 0 ||
            frame.Right > GetSystemMetrics(0) || frame.Bottom > GetSystemMetrics(1))
            return false;
        DwmFlush();
        // Sample padding away from the caption buttons and status text.
        using (var bitmap = new Bitmap(2, 1))
        using (var graphics = Graphics.FromImage(bitmap))
        {
            var pixelSize = new Size(1, 1);
            graphics.CopyFromScreen(frame.Right - 15, frame.Top + frame.Height * 3 / 4, 0, 0, pixelSize);
            graphics.CopyFromScreen(frame.Left + frame.Width / 2, frame.Bottom - 9, 1, 0, pixelSize);
            return IsLight(bitmap.GetPixel(0, 0)) && IsLight(bitmap.GetPixel(1, 0));
        }
    }

    static bool IsLight(Color pixel)
    {
        return pixel.R > 175 && pixel.G > 175 && pixel.B > 175;
    }

    public static Rectangle Bounds(IntPtr hwnd)
    {
        NativeRect rect;
        if (!GetWindowRect(hwnd, out rect)) throw new Win32Exception(Marshal.GetLastWin32Error());
        return Rectangle.FromLTRB(rect.Left, rect.Top, rect.Right, rect.Bottom);
    }

    public static string ClassName(IntPtr hwnd)
    {
        var name = new StringBuilder(240);
        GetClassName(hwnd, name, name.Capacity);
        return name.ToString();
    }

    public static void Click(IntPtr hwnd, int x, int y)
    {
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        Thread.Sleep(65);
        if (GetAncestor(WindowFromPoint(new Point(x, y)), 2) != hwnd)
            throw new InvalidOperationException(String.Format("Click at {0},{1} would hit a different window.", x, y));
        mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
        Thread.Sleep(55);
        mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero);
    }

    public static void Key(IntPtr hwnd, int key, int modifier)
    {
        if (GetForegroundWindow() != hwnd) throw new InvalidOperationException("The input window has lost focus.");
        if (modifier != 0) keybd_event((byte)modifier, 0, 0, UIntPtr.Zero);
        keybd_event((byte)key, 0, 0, UIntPtr.Zero);
        Thread.Sleep(45);
        keybd_event((byte)key, 0, 2, UIntPtr.Zero);
        if (modifier != 0) keybd_event((byte)modifier, 0, 2, UIntPtr.Zero);
    }

    public static void Capture(IntPtr hwnd, string file)
    {
        var frame = Frame(hwnd);
        DwmFlush();
        using (var bitmap = new Bitmap(frame.Width, frame.Height))
        using (var graphics = Graphics.FromImage(bitmap))
        {
            graphics.CopyFromScreen(frame.Location, Point.Empty, frame.Size);
            bitmap.Save(file, ImageFormat.Png);
        }
    }
}
'@

if ($CompileOnly) { return }
$null = New-Item -ItemType Directory -Path $Output
[ToolbarDesktop]::SetNativeScale()
$env:ARCFORGE_PORTABLE_HOME = Join-Path $Output 'portable'
$null = New-Item -ItemType Directory -Path $env:ARCFORGE_PORTABLE_HOME
$settingsFile = Join-Path $env:ARCFORGE_PORTABLE_HOME 'settings.json'
[IO.File]::WriteAllText($settingsFile, '{"appearance":"light","window":{"width":920,"height":610}}')
$report = [ordered]@{
    status = 'failed'; source = $env:GITHUB_SHA; os = [Environment]::OSVersion.VersionString
    architecture = $env:PROCESSOR_ARCHITECTURE; accessibility_client = '.NET Framework UI Automation'
    stages = @(); reason = $null; compact_client = $null; settings_actions = @(); settings_trees = @(); direct_accessibility = @()
}

function Wait-For([string]$Description, [scriptblock]$Probe, [int]$Seconds = 10) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
        try {
            $observed = & $Probe
            if ($observed) { return $observed }
        } catch [System.Windows.Automation.ElementNotAvailableException] { }
        Start-Sleep -Milliseconds 100
    }
    throw "Timed out waiting for $Description."
}

function Find-Control([IntPtr]$Window, [string]$Name, [switch]$Toolbar, [switch]$AutomationOnly) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    $frame = [ToolbarDesktop]::Frame($Window)
    foreach ($item in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
        if ($AutomationOnly) { return $item }
        $bounds = $item.Current.BoundingRectangle
        if ($bounds.IsEmpty -or $bounds.Width -le 0 -or $bounds.Height -le 0 -or $item.Current.IsOffscreen) { continue }
        if ($Toolbar -and ($bounds.Top -gt ($frame.Top + 86) -or $bounds.Top -lt ($frame.Top + 25))) { continue }
        return $item
    }
    return $null
}

function Read-ControlById([IntPtr]$Window, [int]$Id, [string]$ExpectedClass) {
    $control = [ToolbarDesktop]::GetDlgItem($Window, $Id)
    if ($control -eq [IntPtr]::Zero -or [ToolbarDesktop]::ClassName($control) -ne $ExpectedClass) {
        throw "Expected a native $ExpectedClass control at Settings item $Id."
    }
    return $control
}

function Click-NativeButton([IntPtr]$Window, [int]$Id) {
    $handle = Read-ControlById $Window $Id 'Button'
    if (-not [ToolbarDesktop]::IsWindowVisible($handle) -or -not [ToolbarDesktop]::IsWindowEnabled($handle)) {
        throw "Settings button $Id is hidden or disabled."
    }
    $bounds = [ToolbarDesktop]::Bounds($handle)
    [ToolbarDesktop]::Click($Window, [int]($bounds.Left + $bounds.Width / 2), [int]($bounds.Top + $bounds.Height / 2))
    $report.settings_actions += @{ id = $Id; pattern = 'Pointer input' }
}

function Select-SecondToolbarCommand([IntPtr]$Window) {
    $list = Read-ControlById $Window 116 'ListBox'
    if (-not [ToolbarDesktop]::IsWindowVisible($list) -or -not [ToolbarDesktop]::IsWindowEnabled($list)) {
        throw 'The native toolbar command list is hidden or disabled.'
    }
    $bounds = [ToolbarDesktop]::Bounds($list)
    [ToolbarDesktop]::Click($Window, $bounds.Left + 12, $bounds.Top + 9)
    [ToolbarDesktop]::Key($Window, 0x24, 0) # Home
    [ToolbarDesktop]::Key($Window, 0x28, 0) # Down
    $null = Wait-For 'the second toolbar command to be selected by keyboard' {
        [ToolbarDesktop]::ControlState($list, 0x188) -eq 1 # LB_GETCURSEL
    }
    $report.settings_actions += @{ id = 116; selection = 1; pattern = 'Keyboard input' }
}

function Record-DirectAccessibility([string]$Name, [IntPtr]$Handle) {
    $item = [System.Windows.Automation.AutomationElement]::FromHandle($Handle)
    $report.direct_accessibility += @{
        control = $Name; role = $item.Current.ControlType.ProgrammaticName; name = $item.Current.Name
        patterns = @($item.GetSupportedPatterns() | ForEach-Object ProgrammaticName)
        children = @(Read-UiaTree $Handle)
        msaa_client = [ToolbarDesktop]::ClientAccessibility($Handle)
    }
}

function Save-Capture([IntPtr]$Window, [string]$Name) {
    $null = Wait-For 'a foreground DWM frame inside the capture area' { [ToolbarDesktop]::FrameReady($Window) }
    $frame = [ToolbarDesktop]::Frame($Window)
    $dpi = [ToolbarDesktop]::GetDpiForWindow($Window)
    if ($dpi -ne 96) { throw "Expected 96 DPI, got $dpi." }
    [ToolbarDesktop]::Capture($Window, (Join-Path $Output "$Name.png"))
    $report.stages += @{ name = $Name; pixels = @($frame.Width, $frame.Height); dpi = $dpi }
}

function Read-Layout {
    $data = Get-Content -LiteralPath $settingsFile -Raw | ConvertFrom-Json
    $layout = $data.PSObject.Properties['desktop_toolbar']
    if ($layout) { return $layout.Value }
}


function Show-Settings([IntPtr]$Main, [int]$ProcessId) {
    [ToolbarDesktop]::Key($Main, 0xbc, 0x11)
    $window = Wait-For 'a foreground Settings dialog' {
        $handle = [ToolbarDesktop]::Find($ProcessId, 'ArcForge Settings')
        if ($handle -ne [IntPtr]::Zero -and [ToolbarDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    if ([ToolbarDesktop]::ClassName($window) -ne '#32770' -or
        [ToolbarDesktop]::GetWindow($window, 4) -ne $Main -or [ToolbarDesktop]::IsWindowEnabled($Main)) {
        throw 'Settings did not open a native dialog owned by the disabled archive window.'
    }
    [ToolbarDesktop]::MoveWorkspaceIntoCaptureArea($window)
    return $window
}

function Click-SettingsControl([IntPtr]$Window, [string]$Name) {
    $item = Wait-For "an enabled visible Settings control named $Name" {
        $control = Find-Control $Window $Name
        if ($control -and $control.Current.IsEnabled) { $control }
    }
    $bounds = $item.Current.BoundingRectangle
    $role = $item.Current.ControlType.ProgrammaticName
    [ToolbarDesktop]::Click($Window, [int]($bounds.Left + $bounds.Width / 2), [int]($bounds.Top + $bounds.Height / 2))
    $report.settings_actions += @{ name = $Name; role = $role; pattern = 'Pointer input' }
}

function Read-UiaTree([IntPtr]$Window) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    $children = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    return @($children | ForEach-Object {
        $current = $_.Current
        @{ name = $current.Name; role = $current.ControlType.ProgrammaticName; offscreen = $current.IsOffscreen }
    })
}

function Show-ToolbarPage([IntPtr]$Window) {
    $tabs = [ToolbarDesktop]::GetDlgItem($Window, 100)
    $report.settings_trees += @{ page = 'General'; window = @(Read-UiaTree $Window); tabs = @(Read-UiaTree $tabs) }
    # The General tab takes focus when Settings opens. Right selects Toolbar
    # through the tab control's normal native keyboard behavior.
    [ToolbarDesktop]::Key($Window, 0x27, 0)
    $null = Wait-For 'the Toolbar page after Right arrow' {
        Find-Control $Window 'Restore defaults'
    }
    $report.settings_trees += @{ page = 'Toolbar'; window = @(Read-UiaTree $Window); tabs = @(Read-UiaTree $tabs) }
}

function Await-Owner([IntPtr]$Main) {
    $null = Wait-For 'enabled foreground archive window' {
        [ToolbarDesktop]::GetForegroundWindow() -eq $Main -and [ToolbarDesktop]::IsWindowEnabled($Main)
    }
}

$fixture = Join-Path $Output 'filename-evidence.zip'
& python (Join-Path $PSScriptRoot 'generate_name_evidence_fixture.py') $fixture
if ($LASTEXITCODE -ne 0) { throw 'Could not create the filename review fixture.' }
$hash = (Get-FileHash -LiteralPath $fixture -Algorithm SHA256).Hash
$privateTemp = Join-Path $Output 'tmp'
$null = New-Item -ItemType Directory -Path $privateTemp
$env:TMP = $privateTemp
$env:TEMP = $privateTemp
$app = $null
try {
    $app = Start-Process -FilePath $Application -ArgumentList ('"' + $fixture + '"') -PassThru
    $main = Wait-For 'the foreground archive workspace' {
        $handle = [ToolbarDesktop]::Find($app.Id, 'filename-evidence.zip - ArcForge')
        if ($handle -ne [IntPtr]::Zero -and [ToolbarDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    } 25
    $settings = Show-Settings $main $app.Id
    $combo = [ToolbarDesktop]::GetDlgItem($settings, 102)
    if ([ToolbarDesktop]::ClassName($combo) -ne 'ComboBox' -or -not [ToolbarDesktop]::IsWindowEnabled($combo)) {
        throw 'The archive encoding chooser is missing or disabled.'
    }
    Save-Capture $settings '01-general'

    Show-ToolbarPage $settings
    $null = Wait-For 'the toolbar checkbox named Show Files' { Find-Control $settings 'Show Files' }
    Save-Capture $settings '02-toolbar'
    Record-DirectAccessibility 'Settings tabs' (Read-ControlById $settings 100 'SysTabControl32')
    Record-DirectAccessibility 'Command order' (Read-ControlById $settings 116 'ListBox')
    Record-DirectAccessibility 'Show selected command' (Read-ControlById $settings 117 'Button')
    Record-DirectAccessibility 'Restore defaults' (Read-ControlById $settings 120 'Button')
    Select-SecondToolbarCommand $settings
    Click-NativeButton $settings 118 # Move up
    Select-SecondToolbarCommand $settings
    Click-NativeButton $settings 117 # Show Files
    Click-NativeButton $settings 114 # Text only
    $layout = Wait-For 'the saved Toolbar preferences while Settings is open' {
        $value = Read-Layout
        if ($value -and $value.labels -eq 'text' -and $value.items[0].id -eq 'open' -and
            $value.items[1].id -eq 'files' -and -not $value.items[1].visible) { $value }
    }
    $report.custom = $layout
    [ToolbarDesktop]::Key($settings, 0x1b, 0)
    Await-Owner $main

    $settings = Show-Settings $main $app.Id
    Show-ToolbarPage $settings
    Select-SecondToolbarCommand $settings
    $show = Read-ControlById $settings 117 'Button'
    $null = Wait-For 'the hidden Files command after reopening Settings' {
        [ToolbarDesktop]::ControlState($show, 0x00f0) -eq 0 # BM_GETCHECK
    }
    [ToolbarDesktop]::Compact($settings)
    $tabs = [ToolbarDesktop]::Bounds([ToolbarDesktop]::GetDlgItem($settings, 100))
    $restore = [ToolbarDesktop]::Bounds([ToolbarDesktop]::GetDlgItem($settings, 120))
    $close = [ToolbarDesktop]::Bounds([ToolbarDesktop]::GetDlgItem($settings, 1))
    if (-not $tabs.Contains($restore) -or $restore.IntersectsWith($close)) {
        throw 'The Restore defaults button is clipped or overlaps Close in compact Settings.'
    }
    $report.compact_client = [ToolbarDesktop]::ClientSize($settings)
    Save-Capture $settings '03-compact-toolbar'
    Click-NativeButton $settings 120 # Restore defaults
    $report.reset = Wait-For 'the saved default toolbar layout' {
        $value = Read-Layout
        if ($value -and $value.labels -eq 'automatic' -and $value.items[0].id -eq 'files' -and
            -not ($value.items | Where-Object { -not $_.visible })) { $value }
    }

    $tabs = [ToolbarDesktop]::Bounds([ToolbarDesktop]::GetDlgItem($settings, 100))
    [ToolbarDesktop]::Click($settings, $tabs.Left + 26, $tabs.Top + 11)
    Click-SettingsControl $settings 'Command availability…'
    $catalog = Wait-For 'the separate command catalog after closing Settings' {
        $handle = [ToolbarDesktop]::Find($app.Id, 'Command availability')
        if ($handle -ne [IntPtr]::Zero -and [ToolbarDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    Record-DirectAccessibility 'Command catalog Close' (Read-ControlById $catalog 1 'Button')
    Record-DirectAccessibility 'Command catalog content' (Read-ControlById $catalog 100 'Edit')
    [ToolbarDesktop]::Key($catalog, 0x1b, 0)
    Await-Owner $main

    $settings = Show-Settings $main $app.Id
    [ToolbarDesktop]::Key($settings, [int][char]'F', 0x12)
    [ToolbarDesktop]::Key($settings, 0x24, 0)
    foreach ($index in 1..3) { [ToolbarDesktop]::Key($settings, 0x28, 0) }
    $null = Wait-For 'the Recovery checkbox to enable after selecting an encoding' {
        $control = Find-Control $settings 'Recovery: ignore filename metadata'
        $control -and $control.Current.IsEnabled
    }
    Click-SettingsControl $settings 'Review…'
    Await-Owner $main
    $null = Wait-For 'the filename review Cancel button in the archive window' {
        Find-Control $main 'Cancel'
    }
    $report.filename_review = $true
    if ((Get-FileHash -LiteralPath $fixture -Algorithm SHA256).Hash -ne $hash) { throw 'The archive fixture changed.' }
    $report.status = 'captured'
} catch {
    $report.reason = $_.Exception.Message
    throw
} finally {
    if ($app -and -not $app.HasExited) { $app.Kill(); $app.WaitForExit() }
    $report | ConvertTo-Json -Depth 20 | Set-Content -LiteralPath (Join-Path $Output 'replay.json') -Encoding utf8
}
