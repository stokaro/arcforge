# Observe toolbar Settings through real input on an isolated Win32 desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Use an isolated interactive GitHub-hosted desktop.'
}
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
using System.Text;
using System.Threading;

public static class ToolbarDesktop
{
    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }
    delegate bool WindowVisitor(IntPtr hwnd, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumWindows(WindowVisitor visitor, IntPtr state);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder title, int size);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out NativeRect bounds);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd, out NativeRect bounds);
    [DllImport("user32.dll", SetLastError = true)] static extern bool ClientToScreen(IntPtr hwnd, ref Point point);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hwnd, int command);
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
            GetWindowThreadProcessId(hwnd, out uint pid);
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
        int result = DwmGetWindowAttribute(hwnd, 9, out NativeRect bounds, Marshal.SizeOf<NativeRect>());
        if (result != 0) Marshal.ThrowExceptionForHR(result);
        return Rectangle.FromLTRB(bounds.Left, bounds.Top, bounds.Right, bounds.Bottom);
    }

    public static void Compact(IntPtr hwnd)
    {
        if (!GetWindowRect(hwnd, out NativeRect outer) || !GetClientRect(hwnd, out NativeRect client))
            throw new Win32Exception(Marshal.GetLastWin32Error());
        int width = 360 + outer.Right - outer.Left - client.Right;
        int height = 300 + outer.Bottom - outer.Top - client.Bottom;
        if (!SetWindowPos(hwnd, IntPtr.Zero, 0, 0, width, height, 0x0016))
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    public static int[] ClientSize(IntPtr hwnd)
    {
        if (!GetClientRect(hwnd, out NativeRect bounds)) throw new Win32Exception(Marshal.GetLastWin32Error());
        return new[] { bounds.Right, bounds.Bottom };
    }

    public static void Grow(IntPtr hwnd, int width, int height)
    {
        if (!GetWindowRect(hwnd, out NativeRect outer)
            || !SetWindowPos(hwnd, IntPtr.Zero, 0, 0, outer.Right - outer.Left + width,
                             outer.Bottom - outer.Top + height, 0x0016))
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    public static void MoveWorkspaceIntoCaptureArea(IntPtr hwnd)
    {
        if (!SetWindowPos(hwnd, IntPtr.Zero, 12, 12, 0, 0, 0x0015))
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    static Point ScreenPoint(IntPtr hwnd, int x, int y)
    {
        int[] size = ClientSize(hwnd);
        if (x < 0 || y < 0 || x >= size[0] || y >= size[1])
            throw new ArgumentOutOfRangeException(nameof(x), $"Point {x},{y} is outside the Settings client.");
        var point = new Point(x, y);
        if (!ClientToScreen(hwnd, ref point))
            throw new Win32Exception(Marshal.GetLastWin32Error());
        return point;
    }

    public static void ClickClient(IntPtr hwnd, int x, int y)
    {
        var point = ScreenPoint(hwnd, x, y);
        Click(hwnd, point.X, point.Y);
    }

    public static bool SelectionPainted(IntPtr hwnd, int x, int y)
    {
        Color pixel = ClientPixel(hwnd, x, y);
        return pixel.R < 60 && pixel.G >= 60 && pixel.G < 160 && pixel.B > 160;
    }

    public static Color ClientPixel(IntPtr hwnd, int x, int y)
    {
        var point = ScreenPoint(hwnd, x, y);
        DwmFlush();
        using var bitmap = new Bitmap(1, 1);
        using var graphics = Graphics.FromImage(bitmap);
        graphics.CopyFromScreen(point, Point.Empty, bitmap.Size);
        return bitmap.GetPixel(0, 0);
    }

    public static void MoveClient(IntPtr hwnd, int x, int y)
    {
        var point = ScreenPoint(hwnd, x, y);
        if (!SetCursorPos(point.X, point.Y)) throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    public static void Click(IntPtr hwnd, int x, int y)
    {
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        Thread.Sleep(65);
        if (GetAncestor(WindowFromPoint(new Point(x, y)), 2) != hwnd)
            throw new InvalidOperationException($"Click at {x},{y} would hit a different window.");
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
        using var bitmap = new Bitmap(frame.Width, frame.Height);
        using var graphics = Graphics.FromImage(bitmap);
        graphics.CopyFromScreen(frame.Location, Point.Empty, frame.Size);
        bitmap.Save(file, ImageFormat.Png);
    }
}
'@

[ToolbarDesktop]::SetNativeScale()
$env:ARCFORGE_PORTABLE_HOME = Join-Path $Output 'portable'
$null = New-Item -ItemType Directory -Path $env:ARCFORGE_PORTABLE_HOME
$settingsFile = Join-Path $env:ARCFORGE_PORTABLE_HOME 'settings.json'
[IO.File]::WriteAllText($settingsFile, '{"appearance":"light","window":{"width":920,"height":610}}')
$report = [ordered]@{
    status = 'failed'; source = $env:SOURCE; os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    stages = @(); reason = $null; compact_client = $null
}

function Wait-For([string]$Name, [scriptblock]$Probe, [int]$Seconds = 10) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
        try {
            $observed = & $Probe
            if ($observed) { return $observed }
        } catch [System.Windows.Automation.ElementNotAvailableException] { }
        Start-Sleep -Milliseconds 100
    }
    throw "Timed out waiting for $Name."
}

function Find-Control([IntPtr]$Window, [string]$Name, [switch]$Toolbar) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    $frame = [ToolbarDesktop]::Frame($Window)
    foreach ($item in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
        $bounds = $item.Current.BoundingRectangle
        if ($bounds.IsEmpty -or $bounds.Width -le 0 -or $bounds.Height -le 0 -or $item.Current.IsOffscreen) { continue }
        if ($Toolbar -and ($bounds.Top -gt ($frame.Top + 86) -or $bounds.Top -lt ($frame.Top + 25))) { continue }
        return $item
    }
    return $null
}

function Save-Capture([IntPtr]$Window, [string]$Name) {
    $frame = [ToolbarDesktop]::Frame($Window)
    $dpi = [ToolbarDesktop]::GetDpiForWindow($Window)
    if ($dpi -ne 96) { throw "Expected 96 DPI, got $dpi." }
    [ToolbarDesktop]::Capture($Window, (Join-Path $Output "$Name.png"))
    $report.stages += @{ name = $Name; pixels = @($frame.Width, $frame.Height); dpi = $dpi }
}

function Start-Workspace {
    $process = Start-Process -FilePath $Application -PassThru
    try {
        $window = Wait-For 'the launched foreground workspace' {
            $handle = [ToolbarDesktop]::Find($process.Id, 'ArcForge')
            if ($handle -ne [IntPtr]::Zero -and [ToolbarDesktop]::GetForegroundWindow() -eq $handle -and
                (Find-Control $handle 'Open' -Toolbar)) { $handle }
        }
        return $process, $window
    } catch {
        if (-not $process.HasExited) { $process.Kill($true); $process.WaitForExit() }
        throw
    }
}

function Close-Workspace([IntPtr]$Window, $Process) {
    [ToolbarDesktop]::Key($Window, 0x73, 0x12)
    if (-not $Process.WaitForExit(8000) -or $Process.ExitCode -ne 0) {
        throw 'The workspace did not close normally.'
    }
}

function Read-Layout {
    $data = Get-Content -LiteralPath $settingsFile -Raw | ConvertFrom-Json -AsHashtable
    return $data['desktop_toolbar']
}

function Read-RestoredDefaults {
    $value = Read-Layout
    # Restore applies to the current commands. The loader keeps data a newer version can read.
    if ($value -and $value.labels -eq 'automatic' -and
        ($value.items.id -join ',') -eq 'files,open,add,extract,save,delete,view,search,inspector,future-command' -and
        -not ($value.items | Where-Object { -not $_.visible })) { $value }
}

function Wait-Customized([IntPtr]$Main, [double]$DefaultStart) {
    $null = Wait-For 'the command strip starts with Open and has no Files button' {
        $open = Find-Control $Main 'Open' -Toolbar
        $frame = [ToolbarDesktop]::Frame($Main)
        $open -and [Math]::Abs($open.Current.BoundingRectangle.Left - $frame.Left - $DefaultStart) -le 3 -and
            -not (Find-Control $Main 'Files' -Toolbar)
    }
}

function Show-Settings([IntPtr]$Main, [int]$ProcessId) {
    # Ctrl+Comma uses the same workspace command as File > Settings.
    [ToolbarDesktop]::Key($Main, 0xbc, 0x11)
    $window = Wait-For 'a foreground Settings viewport owned by ArcForge' {
        $handle = [ToolbarDesktop]::Find($ProcessId, 'ArcForge Settings')
        if ($handle -ne [IntPtr]::Zero -and [ToolbarDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    if ([ToolbarDesktop]::GetDpiForWindow($window) -ne 96 -or
        ([ToolbarDesktop]::ClientSize($window) -join 'x') -ne '500x500') {
        throw 'The Settings position map requires the default 500×500 client at 96 DPI.'
    }
    # Measured in the original frames from run 47213779184 on both targets.
    [ToolbarDesktop]::ClickClient($window, 100, 19)
    $null = Wait-For 'the selected Toolbar tab to paint' { [ToolbarDesktop]::SelectionPainted($window, 76, 19) }
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($window)
    $children = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    $report.settings_uia = @{
        root_name = $root.Current.Name
        descendant_count = $children.Count
        names = @($children | ForEach-Object { $_.Current.Name })
    }
    return $window
}

function Close-Settings([IntPtr]$Window, [IntPtr]$Main) {
    [ToolbarDesktop]::Key($Window, 0x1b, 0)
    $null = Wait-For 'focus restored to the archive window after Escape' {
        [ToolbarDesktop]::GetForegroundWindow() -eq $Main
    }
}

$first = $null
$second = $null
try {
    $first = Start-Process -FilePath $Application -PassThru
    $main = Wait-For 'the foreground ArcForge workspace' {
        $handle = [ToolbarDesktop]::Find($first.Id, 'ArcForge')
        if ($handle -ne [IntPtr]::Zero -and [ToolbarDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    $null = Wait-For 'the default Open and Files buttons' {
        (Find-Control $main 'Open' -Toolbar) -and (Find-Control $main 'Files' -Toolbar)
    }
    $filesButton = Find-Control $main 'Files' -Toolbar
    $defaultStart = $filesButton.Current.BoundingRectangle.Left - [ToolbarDesktop]::Frame($main).Left
    Save-Capture $main '01-default-toolbar'
    if ($env:VERIFY_WINDOW_SIZE -eq 'true') {
        $report.launches = @()
        $initialClient = [ToolbarDesktop]::ClientSize($main)
        $initialFrame = [ToolbarDesktop]::Frame($main)
        $report.launches += @{ client = $initialClient; frame = @($initialFrame.Width, $initialFrame.Height) }
        if (($initialClient -join 'x') -ne '920x610') {
            throw "Launch from existing settings opened a $($initialClient -join 'x') client instead of 920x610."
        }
        [ToolbarDesktop]::Grow($main, 40, 30)
        $savedSize = Wait-For 'the resized normal window size in portable settings' {
            $data = Get-Content -LiteralPath $settingsFile -Raw | ConvertFrom-Json -AsHashtable
            if ($data.window.width -eq 960 -and $data.window.height -eq 640) { $data.window }
        }
        $report.saved_window = $savedSize
        $expectedClient = [ToolbarDesktop]::ClientSize($main)
        $expectedFrame = [ToolbarDesktop]::Frame($main)
        Save-Capture $main '02-resized-before-relaunch'

        $process = $first
        foreach ($attempt in 1, 2) {
            Close-Workspace $main $process
            $second, $main = Start-Workspace
            $process = $second
            [ToolbarDesktop]::MoveWorkspaceIntoCaptureArea($main)
            $client = [ToolbarDesktop]::ClientSize($main)
            $frame = [ToolbarDesktop]::Frame($main)
            $report.launches += @{ client = $client; frame = @($frame.Width, $frame.Height) }
            Save-Capture $main ('0{0}-after-relaunch' -f ($attempt + 2))
            if (($client -join 'x') -ne ($expectedClient -join 'x') -or
                $frame.Width -ne $expectedFrame.Width -or $frame.Height -ne $expectedFrame.Height) {
                throw "Relaunch $attempt changed client or visible frame geometry."
            }
        }
        Close-Workspace $main $process
        $saved = Get-Content -LiteralPath $settingsFile -Raw | ConvertFrom-Json -AsHashtable
        $saved.window.maximized = $true
        [IO.File]::WriteAllText($settingsFile, ($saved | ConvertTo-Json -Depth 20))
        $second, $main = Start-Workspace
        $null = Wait-For 'the saved maximized startup' { [ToolbarDesktop]::IsZoomed($main) }
        Save-Capture $main '05-maximized-relaunch'
        $null = [ToolbarDesktop]::ShowWindow($main, 9)
        $null = Wait-For 'the window to leave maximized state' { -not [ToolbarDesktop]::IsZoomed($main) }
        [ToolbarDesktop]::MoveWorkspaceIntoCaptureArea($main)
        $client = [ToolbarDesktop]::ClientSize($main)
        $frame = [ToolbarDesktop]::Frame($main)
        $report.restored_from_maximized = @{ client = $client; frame = @($frame.Width, $frame.Height) }
        Save-Capture $main '06-restored-from-maximized'
        if (($client -join 'x') -ne ($expectedClient -join 'x') -or
            $frame.Width -ne $expectedFrame.Width -or $frame.Height -ne $expectedFrame.Height) {
            throw 'Restoring the maximized workspace changed client or visible frame geometry.'
        }
        $report.status = 'captured'
        return
    }
    $settings = Show-Settings $main $first.Id
    Save-Capture $settings '02-toolbar-settings'
    [ToolbarDesktop]::ClickClient($settings, 30, 172)
    $null = Wait-For 'the Open row selection' { [ToolbarDesktop]::SelectionPainted($settings, 12, 172) }
    [ToolbarDesktop]::ClickClient($settings, 40, 480)
    $null = Wait-For 'Open to move ahead of Files' {
        $value = Read-Layout
        $value -and $value.items[0].id -eq 'open' -and [ToolbarDesktop]::SelectionPainted($settings, 12, 143)
    }
    [ToolbarDesktop]::ClickClient($settings, 119, 172)
    $null = Wait-For 'the hidden Files setting' {
        $value = Read-Layout
        $value -and $value.items[1].id -eq 'files' -and -not $value.items[1].visible
    }
    [ToolbarDesktop]::ClickClient($settings, 272, 79)
    $layout = Wait-For 'the saved reordered and hidden Files settings' {
        $value = Read-Layout
        if ($value -and $value.labels -eq 'text' -and $value.items[0].id -eq 'open' -and
            $value.items[1].id -eq 'files' -and -not $value.items[1].visible) { $value }
    }
    $report.custom = $layout
    Save-Capture $settings '03-customized-settings'
    Close-Settings $settings $main
    Wait-Customized $main $defaultStart
    Save-Capture $main '04-customized-live'
    [ToolbarDesktop]::Key($main, 0x73, 0x12)
    if (-not $first.WaitForExit(8000)) { throw 'The first ArcForge process did not close.' }
    if ($first.ExitCode -ne 0) { throw "The first workspace exited $($first.ExitCode)." }

    # Simulate settings from a future build while the application is closed.
    $saved = Get-Content -LiteralPath $settingsFile -Raw | ConvertFrom-Json -AsHashtable
    $saved['desktop_toolbar']['items'] = @(@{ id = 'future-command'; visible = $true }) + @($saved['desktop_toolbar']['items'])
    [IO.File]::WriteAllText($settingsFile, ($saved | ConvertTo-Json -Depth 20))
    $second = Start-Process -FilePath $Application -PassThru
    $main = Wait-For 'the restarted foreground archive window' {
        $handle = [ToolbarDesktop]::Find($second.Id, 'ArcForge')
        if ($handle -ne [IntPtr]::Zero -and [ToolbarDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    Wait-Customized $main $defaultStart
    Save-Capture $main '05-persisted-after-restart'
    $settings = Show-Settings $main $second.Id
    [ToolbarDesktop]::Compact($settings)
    $null = Wait-For 'a 360×300 Settings client with Toolbar selected' {
        ([ToolbarDesktop]::ClientSize($settings) -join 'x') -eq '360x300' -and
            [ToolbarDesktop]::SelectionPainted($settings, 76, 19)
    }
    $report.compact_client = [ToolbarDesktop]::ClientSize($settings)
    Save-Capture $settings '06-compact-settings'
    $idleButton = [ToolbarDesktop]::ClientPixel($settings, 170, 278)
    [ToolbarDesktop]::MoveClient($settings, 214, 280)
    $null = Wait-For 'the compact Restore defaults button to show hover' {
        [ToolbarDesktop]::ClientPixel($settings, 170, 278) -ne $idleButton
    }
    [ToolbarDesktop]::ClickClient($settings, 214, 280)
    $report.reset_attempts = 1
    try {
        $layout = Wait-For 'the saved original toolbar defaults' { Read-RestoredDefaults } 3
    } catch {
        if ((Read-Layout).labels -ne 'text') { throw }
        [ToolbarDesktop]::Capture($settings, (Join-Path $Output 'compact-first-click-diagnostic.png'))
        # Record an unconsumed first click separately. Try once more after the client has settled.
        [ToolbarDesktop]::MoveClient($settings, 214, 255)
        [ToolbarDesktop]::ClickClient($settings, 234, 280)
        $report.reset_attempts = 2
        $layout = Wait-For 'the saved original toolbar defaults after the second click' { Read-RestoredDefaults }
    }
    $report.reset = $layout
    Close-Settings $settings $main
    $null = Wait-For 'the default Files and Open buttons after resetting' {
        $files = Find-Control $main 'Files' -Toolbar
        $open = Find-Control $main 'Open' -Toolbar
        $files -and $open -and $files.Current.BoundingRectangle.Left -lt $open.Current.BoundingRectangle.Left
    }
    Save-Capture $main '07-restored-toolbar'
    $report.status = 'captured'
} catch {
    $report.reason = $_.Exception.Message
    throw
} finally {
    foreach ($process in @($first, $second)) {
        if ($process -and -not $process.HasExited) { $process.Kill($true); $process.WaitForExit() }
    }
    $report | ConvertTo-Json -Depth 20 | Set-Content -LiteralPath (Join-Path $Output 'replay.json') -Encoding utf8
}
