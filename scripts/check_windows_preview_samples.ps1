# Verify source colors and binary Hex in an isolated Win32 workspace.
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

public static class PreviewDesktop
{
    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }
    delegate bool WindowVisitor(IntPtr hwnd, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumWindows(WindowVisitor visitor, IntPtr state);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder title, int size);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd, out NativeRect bounds);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern uint GetClipboardSequenceNumber();
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetWindowPos(IntPtr hwnd, IntPtr order, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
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

    public static bool FrameReady(IntPtr hwnd)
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
        return IsLight(bitmap.GetPixel(0, 0)) && IsLight(bitmap.GetPixel(1, 0));
    }

    static bool IsLight(Color pixel) => pixel.R > 175 && pixel.G > 175 && pixel.B > 175;

    public static void Key(IntPtr hwnd, int key, int modifier)
    {
        if (GetForegroundWindow() != hwnd) throw new InvalidOperationException("The input window has lost focus.");
        if (modifier != 0) keybd_event((byte)modifier, 0, 0, UIntPtr.Zero);
        uint flags = key >= 0x25 && key <= 0x28 ? 1u : 0u;
        keybd_event((byte)key, 0, flags, UIntPtr.Zero);
        Thread.Sleep(45);
        keybd_event((byte)key, 0, flags | 2, UIntPtr.Zero);
        if (modifier != 0) keybd_event((byte)modifier, 0, 2, UIntPtr.Zero);
    }

    public static int[] SyntaxColors(IntPtr hwnd)
    {
        using var bitmap = Pixels(Frame(hwnd));
        int keywords = 0, strings = 0;
        for (int y = bitmap.Height / 6; y < bitmap.Height / 2; y++)
        for (int x = bitmap.Width * 5 / 8; x < bitmap.Width; x++)
        {
            var pixel = bitmap.GetPixel(x, y);
            if (Near(pixel, 114, 40, 164)) keywords++;
            if (Near(pixel, 23, 101, 59)) strings++;
        }
        return new[] { keywords, strings };
    }

    static bool Near(Color color, int r, int g, int b) =>
        Math.Abs(color.R - r) <= 18 && Math.Abs(color.G - g) <= 18 && Math.Abs(color.B - b) <= 18;

    static Bitmap Pixels(Rectangle frame)
    {
        DwmFlush();
        var bitmap = new Bitmap(frame.Width, frame.Height);
        using var graphics = Graphics.FromImage(bitmap);
        graphics.CopyFromScreen(frame.Location, Point.Empty, frame.Size);
        return bitmap;
    }

    public static void Capture(IntPtr hwnd, string file)
    {
        using var bitmap = Pixels(Frame(hwnd));
        bitmap.Save(file, ImageFormat.Png);
    }

    public static Point? CapturePage(IntPtr hwnd, string file, int red, int green, int blue, int minimumWidth)
    {
        if (GetForegroundWindow() != hwnd) return null;
        var frame = Frame(hwnd);
        using var bitmap = Pixels(frame);
        int count = 0, left = bitmap.Width, right = 0, top = bitmap.Height, bottom = 0;
        for (int y = 0; y < bitmap.Height; y += 2)
            for (int x = 0; x < bitmap.Width; x += 2)
            {
                var pixel = bitmap.GetPixel(x, y);
                if (Math.Abs(pixel.R - red) > 8 || Math.Abs(pixel.G - green) > 8 ||
                    Math.Abs(pixel.B - blue) > 8) continue;
                count++;
                left = Math.Min(x, left);
                right = Math.Max(x, right);
                top = Math.Min(y, top);
                bottom = Math.Max(y, bottom);
            }
        if (count < 180 || right - left < minimumWidth) return null;
        bitmap.Save(file, ImageFormat.Png);
        return new Point(frame.Left + (left + right) / 2, frame.Top + (top + bottom) / 2);
    }

    static void Move(IntPtr hwnd, int x, int y)
    {
        if (GetForegroundWindow() != hwnd || !Frame(hwnd).Contains(x, y))
            throw new InvalidOperationException("The pointer target is outside the foreground replay window.");
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        Thread.Sleep(125);
    }

    public static void Click(IntPtr hwnd, int x, int y)
    {
        Move(hwnd, x, y);
        mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
        Thread.Sleep(60);
        mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero);
    }

    public static void Scroll(IntPtr hwnd, Point point)
    {
        Move(hwnd, point.X, point.Y);
        for (int index = 0; index < 85; index++)
        {
            if (GetForegroundWindow() != hwnd) throw new InvalidOperationException("The PDF window lost focus.");
            mouse_event(0x0800, 0, 0, unchecked((uint)-120), UIntPtr.Zero);
            Thread.Sleep(30);
        }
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

function Find-Control([IntPtr]$Window, [string]$Name) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    return $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
}

function Capture([IntPtr]$Window, [string]$Name) {
    $null = Wait-For 'a foreground DWM frame inside the capture area' { [PreviewDesktop]::FrameReady($Window) }
    $frame = [PreviewDesktop]::Frame($Window)
    [PreviewDesktop]::Capture($Window, (Join-Path $Output "$Name.png"))
    $report.stages += @{ name = $Name; pixels = @($frame.Width, $frame.Height); dpi = [PreviewDesktop]::GetDpiForWindow($Window) }
}

function Click-WorkspaceControl([string]$Name) {
    $control = Wait-For $Name { Find-Control $workspace $Name }
    $info = $control.Current
    $bounds = $info.BoundingRectangle
    $report.controls += @{
        name = $Name
        is_enabled = $info.IsEnabled
        is_offscreen = $info.IsOffscreen
        control_type = $info.ControlType.ProgrammaticName
        uia_bounds = $bounds.ToString()
    }
    if (-not $info.IsEnabled -or $info.IsOffscreen -or $bounds.IsEmpty) {
        throw "The replay control $Name is outside the visible workspace or disabled."
    }
    [PreviewDesktop]::Click($workspace, [int]($bounds.X + $bounds.Width / 2),
        [int]($bounds.Y + $bounds.Height / 2))
}

$portable = Join-Path $Output 'portable'
$privateTemp = Join-Path $Output 'temp'
$null = New-Item -ItemType Directory -Path $portable, $privateTemp
[IO.File]::WriteAllText((Join-Path $portable 'settings.json'),
    '{"appearance":"light","favorites_visible":true,"inspector_visible":true,"window":{"width":900,"height":620},"pane_sizes":{"favorites":185,"inspector":350}}')

$fixture = Join-Path $Output 'Preview Samples.zip'
@'
import sys
from zipfile import ZipFile

with ZipFile(sys.argv[1], "x") as archive:
    archive.writestr("Sample.go", 'package preview\n\nfunc message() string {\n    return "ArcForge preview"\n}\n')
    archive.writestr("Payload.bin", bytes(range(128, 256)))
'@ | python - $fixture
if ($LASTEXITCODE -ne 0) { throw 'The preview fixture generator failed.' }
$originalHash = (Get-FileHash -LiteralPath $fixture).Hash

$report = [ordered]@{
    status = 'failed'; source = $env:SOURCE; os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    appearance = 'light'; stages = @(); controls = @(); reason = $null
}

$process = $null
$stage = 'archive startup'
try {
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.ArgumentList.Add($fixture)
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $portable
    $start.Environment['TEMP'] = $privateTemp
    $start.Environment['TMP'] = $privateTemp
    $process = [Diagnostics.Process]::Start($start)
    $workspace = Wait-For 'the foreground archive workspace' {
        $handle = [PreviewDesktop]::Find($process.Id, 'Preview Samples.zip')
        if ($handle -ne [IntPtr]::Zero -and [PreviewDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    [PreviewDesktop]::MoveWorkspaceIntoCaptureArea($workspace)
    $report.workspace_client = [PreviewDesktop]::ClientSize($workspace)
    $stage = 'syntax colors'
    Click-WorkspaceControl 'Sample.go'
    $null = Wait-For 'visible colors for keywords and a string in Go source' {
        if (-not [PreviewDesktop]::FrameReady($workspace)) { return }
        $colors = [PreviewDesktop]::SyntaxColors($workspace)
        $report.syntax_color_pixels = $colors
        $colors[0] -ge 8 -and $colors[1] -ge 8
    }
    Capture $workspace '01-syntax'

    $stage = 'unsupported file'
    Click-WorkspaceControl 'Payload.bin'
    $null = Wait-For 'the unavailable preview message and the Hex link' {
        (Find-Control $workspace 'Preview unavailable for this file.') -and (Find-Control $workspace 'View in Hex')
    }
    Capture $workspace '02-unsupported-file'
    Click-WorkspaceControl 'View in Hex'

    $stage = 'hex bytes'
    $null = Wait-For 'the checked bytes in the selected Hex tab' {
        $tree = [System.Windows.Automation.AutomationElement]::FromHandle($workspace)
        $nodes = $tree.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
        foreach ($node in $nodes) {
            if ($node.Current.Name -match '80 81 82 83') { return $true }
            $pattern = $null
            if ($node.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$pattern) -and
                $pattern.DocumentRange.GetText(800) -match '80 81 82 83') { return $true }
        }
    }
    Capture $workspace '03-hex'
    $report.hex_matched_binary_fixture = $true

    $stage = 'source validation'
    if ((Get-FileHash -LiteralPath $fixture).Hash -cne $originalHash) { throw 'The source archive changed during the replay.' }
    $report.archive_unchanged = $true
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.Message
    if ($process -and -not $process.HasExited) {
        try {
            $window = [PreviewDesktop]::GetForegroundWindow()
            if ($window -ne [IntPtr]::Zero) {
                [PreviewDesktop]::Capture($window, (Join-Path $Output 'failure.png'))
            }
        } catch { }
    }
    throw
} finally {
    $report.stage = $stage
    $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
    if ($process -and -not $process.HasExited) {
        if (-not $process.CloseMainWindow() -or -not $process.WaitForExit(3500)) { Stop-Process -Id $process.Id }
    }
}
