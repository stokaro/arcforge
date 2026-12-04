# Exercise native mouse Back and Forward on the isolated Windows CI desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'Use an isolated interactive GitHub-hosted Windows desktop.'
}
$Application = [IO.Path]::GetFullPath($Application)
$Output = [IO.Path]::GetFullPath($Output)
if (-not [IO.File]::Exists($Application) -or [IO.Path]::GetFileName($Application) -ine 'arcforge.exe' -or
    (Test-Path -LiteralPath $Output)) {
    throw 'Pass an ArcForge desktop executable and a new output directory.'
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
    [Drawing.Bitmap].Assembly.Location
) + @(Get-ChildItem -LiteralPath ([IO.Path]::GetDirectoryName([Drawing.Bitmap].Assembly.Location)) `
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
using System.Threading;

public static class ArcForgeHistoryMouse
{
    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    struct MouseInput { public int X, Y; public uint Data, Flags, Time; public UIntPtr ExtraInfo; }
    [StructLayout(LayoutKind.Sequential)]
    struct Input { public uint Type; public MouseInput Mouse; }
    [StructLayout(LayoutKind.Sequential)]
    struct GuiThreadInfo
    {
        public uint Size, Flags;
        public IntPtr Active, Focus, Capture, MenuOwner, MoveSize, Caret;
        public NativeRect CaretRect;
    }

    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern uint GetDoubleClickTime();
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr window, uint kind);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll", SetLastError = true)] static extern bool GetGUIThreadInfo(uint thread, ref GuiThreadInfo info);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern short GetAsyncKeyState(int key);
    [DllImport("user32.dll", SetLastError = true)] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint count, ref Input input, int size);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, uint attribute, out NativeRect bounds, int size);
    [DllImport("dwmapi.dll")] static extern int DwmFlush();

    public static void SetNativeScale()
    {
        if (SetThreadDpiAwarenessContext(new IntPtr(-4)) == IntPtr.Zero)
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    public static void PositionWindow(IntPtr window)
    {
        if (!SetWindowPos(window, IntPtr.Zero, 12, 12, 0, 0, 0x0015))
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    public static Rectangle Frame(IntPtr window)
    {
        int result = DwmGetWindowAttribute(window, 9, out NativeRect bounds, Marshal.SizeOf<NativeRect>());
        if (result != 0) Marshal.ThrowExceptionForHR(result);
        return Rectangle.FromLTRB(bounds.Left, bounds.Top, bounds.Right, bounds.Bottom);
    }

    public static void Move(IntPtr window, int x, int y)
    {
        if (GetForegroundWindow() != window || GetAncestor(WindowFromPoint(new Point(x, y)), 2) != window)
            throw new InvalidOperationException("The mouse target is outside the foreground ArcForge window.");
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    static void Press(uint flags, uint data)
    {
        var input = new Input { Type = 0, Mouse = new MouseInput { Flags = flags, Data = data } };
        if (SendInput(1, ref input, Marshal.SizeOf<Input>()) != 1)
            throw new Win32Exception(Marshal.GetLastWin32Error(), "Mouse SendInput failed.");
    }

    public static void DoubleClick(IntPtr window, int x, int y)
    {
        Move(window, x, y);
        Thread.Sleep(60);
        Press(0x0002, 0);
        Press(0x0004, 0);
        Thread.Sleep(90);
        Move(window, x, y);
        Press(0x0002, 0);
        Press(0x0004, 0);
    }

    public static void ExtraButton(uint button, bool down)
    {
        Press(down ? 0x0080u : 0x0100u, button);
    }

    public static bool IsExtraButtonDown(uint button)
    {
        return (GetAsyncKeyState(button == 1 ? 0x05 : 0x06) & 0x8000) != 0;
    }

    public static bool HasMouseCapture(IntPtr window)
    {
        uint thread = GetWindowThreadProcessId(window, out uint process);
        var info = new GuiThreadInfo { Size = (uint)Marshal.SizeOf<GuiThreadInfo>() };
        if (thread == 0 || !GetGUIThreadInfo(thread, ref info))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not query the ArcForge UI thread.");
        return info.Capture == window;
    }

    public static void Capture(IntPtr window, string output)
    {
        Rectangle frame = Frame(window);
        var display = new Rectangle(GetSystemMetrics(76), GetSystemMetrics(77), GetSystemMetrics(78), GetSystemMetrics(79));
        if (GetForegroundWindow() != window || frame.IsEmpty || !display.Contains(frame) || DwmFlush() != 0)
            throw new InvalidOperationException("The foreground ArcForge frame is unavailable.");
        using (var bitmap = new Bitmap(frame.Width, frame.Height))
        using (var graphics = Graphics.FromImage(bitmap))
        {
            graphics.CopyFromScreen(frame.Location, Point.Empty, frame.Size);
            if (GetForegroundWindow() != window || Frame(window) != frame)
                throw new InvalidOperationException("ArcForge lost its foreground frame during capture.");
            bitmap.Save(output, ImageFormat.Png);
        }
    }
}
'@

function Wait-For([string]$Name, [scriptblock]$Probe) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 12) {
        try {
            $observed = & $Probe
            if ($observed) { return $observed }
        } catch [System.Windows.Automation.ElementNotAvailableException] { }
        Start-Sleep -Milliseconds 70
    }
    throw "Timed out waiting for $Name."
}

function Find-VisibleRow([IntPtr]$Window, [string]$Name) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    $frame = [ArcForgeHistoryMouse]::Frame($Window)
    foreach ($item in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
        $info = $item.Current
        $bounds = $info.BoundingRectangle
        if ($info.ProcessId -eq $process.Id -and $info.ControlType -eq [System.Windows.Automation.ControlType]::DataItem -and
            -not $info.IsOffscreen -and -not $bounds.IsEmpty -and $bounds.Top -gt $frame.Top -and
            $bounds.Bottom -lt $frame.Bottom) {
            return $bounds
        }
    }
    return $null
}

function Test-VisibleFolder([IntPtr]$Window, [string]$Marker) {
    $visible = @($markers | Where-Object { Find-VisibleRow $Window $_ })
    return $visible.Count -eq 1 -and $visible[0] -ceq $Marker
}

function Open-Folder([IntPtr]$Window, [string]$Folder, [string]$Marker) {
    $row = Wait-For "the $Folder folder row" { Find-VisibleRow $Window $Folder }
    $x = [int]($row.Left + [Math]::Min(75.0, $row.Width / 2))
    $y = [int]($row.Top + $row.Height / 2)
    [ArcForgeHistoryMouse]::DoubleClick($Window, $x, $y)
    $null = Wait-For "the $Marker row" { Test-VisibleFolder $Window $Marker }
}

function Replay-Button([IntPtr]$Window, [uint32]$Button, [string]$Before, [string]$After, [string]$Label) {
    $row = Wait-For "the $Before row" { Find-VisibleRow $Window $Before }
    [ArcForgeHistoryMouse]::Move($Window, [int]($row.Left + [Math]::Min(75.0, $row.Width / 2)),
        [int]($row.Top + $row.Height / 2))
    [ArcForgeHistoryMouse]::ExtraButton($Button, $true)
    try {
        $null = Wait-For "$Label captured by ArcForge" {
            [ArcForgeHistoryMouse]::IsExtraButtonDown($Button) -and [ArcForgeHistoryMouse]::HasMouseCapture($Window)
        }
        $held = [Diagnostics.Stopwatch]::StartNew()
        do {
            if ([ArcForgeHistoryMouse]::GetForegroundWindow() -ne $Window -or
                -not [ArcForgeHistoryMouse]::IsExtraButtonDown($Button) -or
                -not [ArcForgeHistoryMouse]::HasMouseCapture($Window) -or
                -not (Test-VisibleFolder $Window $Before)) {
                throw "Unexpected folder or focus while holding $Label."
            }
            Start-Sleep -Milliseconds 45
        } while ($held.ElapsedMilliseconds -lt 600)
        $held.Stop()
    } finally {
        [ArcForgeHistoryMouse]::ExtraButton($Button, $false)
    }
    $null = Wait-For "$After after releasing $Label" { Test-VisibleFolder $Window $After }
    $settled = [Diagnostics.Stopwatch]::StartNew()
    do {
        if ([ArcForgeHistoryMouse]::IsExtraButtonDown($Button) -or
            -not (Test-VisibleFolder $Window $After)) { throw "$Label did not settle on $After." }
        Start-Sleep -Milliseconds 45
    } while ($settled.ElapsedMilliseconds -lt 350)
    [ArcForgeHistoryMouse]::Capture($Window, (Join-Path $Output "$Label.png"))
    $report.stages += @{ input = $Label; button = $Button; before = $Before; after = $After;
        held_with_window_capture_ms = $held.ElapsedMilliseconds }
    Write-Output "$Label moved $Before to $After."
}

[ArcForgeHistoryMouse]::SetNativeScale()
$portable = Join-Path $Output 'portable'
$null = New-Item -ItemType Directory -Path $portable
[IO.File]::WriteAllText((Join-Path $portable 'settings.json'), '{"appearance":"light","window":{"width":920,"height":610}}')
$fixture = Join-Path $Output 'HistoryDemo.zip'
$markers = @('Root-Marker.txt', 'Alpha-Marker.txt', 'Beta-Marker.txt')
$archive = [IO.Compression.ZipFile]::Open($fixture, [IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($name in @($markers[0], "Alpha/$($markers[1])", "Alpha/Beta/$($markers[2])")) {
        $entry = $archive.CreateEntry($name, [IO.Compression.CompressionLevel]::NoCompression)
        $entry.LastWriteTime = [DateTimeOffset]::new(2026, 1, 15, 10, 30, 0, [TimeSpan]::Zero)
        $writer = [IO.StreamWriter]::new($entry.Open())
        try { $writer.WriteLine('ArcForge archive history fixture.') } finally { $writer.Dispose() }
    }
} finally { $archive.Dispose() }
$originalHash = (Get-FileHash -LiteralPath $fixture).Hash
$report = [ordered]@{
    status = 'failed'; source = $env:SOURCE; os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    input = 'Win32 SendInput MOUSEEVENTF_XDOWN and MOUSEEVENTF_XUP'
    binary_sha256 = (Get-FileHash -LiteralPath $Application).Hash; fixture_sha256 = $originalHash
    stages = @(); reason = $null
}
$process = $null
$window = [IntPtr]::Zero
try {
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $portable
    $start.ArgumentList.Add($fixture)
    $process = [Diagnostics.Process]::Start($start)
    $window = Wait-For 'the foreground ArcForge fixture window' {
        $process.Refresh()
        if ($process.MainWindowTitle -eq 'HistoryDemo.zip - ArcForge' -and
            $process.MainWindowHandle -ne [IntPtr]::Zero -and
            $process.MainWindowHandle -eq [ArcForgeHistoryMouse]::GetForegroundWindow()) {
            $process.MainWindowHandle
        }
    }
    [ArcForgeHistoryMouse]::PositionWindow($window)
    $null = Wait-For 'the root archive folder' { Test-VisibleFolder $window $markers[0] }
    Open-Folder $window 'Alpha' $markers[1]
    # Alpha and Beta can occupy the same first-row coordinates.
    Start-Sleep -Milliseconds ([ArcForgeHistoryMouse]::GetDoubleClickTime() + 40)
    Open-Folder $window 'Beta' $markers[2]
    $frame = [ArcForgeHistoryMouse]::Frame($window)
    $report.pixel_dimensions = @($frame.Width, $frame.Height)
    $report.dpi = [ArcForgeHistoryMouse]::GetDpiForWindow($window)
    [ArcForgeHistoryMouse]::Capture($window, (Join-Path $Output '01-beta-start.png'))
    Replay-Button $window 1 $markers[2] $markers[1] '02-back-to-alpha'
    Replay-Button $window 1 $markers[1] $markers[0] '03-back-to-root'
    Replay-Button $window 2 $markers[0] $markers[1] '04-forward-to-alpha'
    Replay-Button $window 2 $markers[1] $markers[2] '05-forward-to-beta'
    if ((Get-FileHash -LiteralPath $fixture).Hash -cne $originalHash) { throw 'The replay changed the source fixture.' }
    $report.archive_unchanged = $true
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.Message
    if ($window -ne [IntPtr]::Zero -and [ArcForgeHistoryMouse]::GetForegroundWindow() -eq $window) {
        try { [ArcForgeHistoryMouse]::Capture($window, (Join-Path $Output 'failure.png')) }
        catch { $report.capture_error = $_.Exception.Message }
    }
    throw
} finally {
    $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
    if ($process -and -not $process.HasExited -and
        (-not $process.CloseMainWindow() -or -not $process.WaitForExit(5000))) {
        $process.Kill()
        $null = $process.WaitForExit(5000)
    }
    if ($process) { $process.Dispose() }
}
