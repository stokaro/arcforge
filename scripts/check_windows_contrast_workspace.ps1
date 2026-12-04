# Observe workspace contrast themes through real Win32 settings on an isolated Win32 desktop.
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

public static class ContrastDesktop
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
        return true;
    }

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

    public static void Capture(IntPtr hwnd, string file)
    {
        var frame = Frame(hwnd);
        DwmFlush();
        using var bitmap = new Bitmap(frame.Width, frame.Height);
        using var graphics = Graphics.FromImage(bitmap);
        graphics.CopyFromScreen(frame.Location, Point.Empty, frame.Size);
        bitmap.Save(file, ImageFormat.Png);
    }

    [StructLayout(LayoutKind.Sequential)]
    struct HighContrast
    {
        public uint Size, Flags;
        public IntPtr Scheme;
    }

    [DllImport("user32.dll", SetLastError = true, EntryPoint = "SystemParametersInfoW")]
    static extern bool AccessParameters(uint action, uint size, ref HighContrast settings, uint flags);
    [DllImport("user32.dll")] static extern uint GetSysColor(int index);
    [DllImport("user32.dll")] static extern bool RedrawWindow(IntPtr hwnd, IntPtr rect, IntPtr region, uint flags);

    public static void Redraw(IntPtr hwnd)
    {
        RedrawWindow(hwnd, IntPtr.Zero, IntPtr.Zero, 0x0101);
        DwmFlush();
    }

    public static bool Enabled()
    {
        var value = new HighContrast { Size = (uint)Marshal.SizeOf<HighContrast>() };
        if (!AccessParameters(0x42, value.Size, ref value, 0))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SPI_GETHIGHCONTRAST");
        return (value.Flags & 1) != 0;
    }

    public static void SetContrast(bool enabled)
    {
        var value = new HighContrast { Size = (uint)Marshal.SizeOf<HighContrast>() };
        if (!AccessParameters(0x42, value.Size, ref value, 0))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SPI_GETHIGHCONTRAST");
        value.Flags = enabled ? value.Flags | 1u : value.Flags & ~1u;
        value.Scheme = IntPtr.Zero;
        if (!AccessParameters(0x43, value.Size, ref value, 0x02))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SPI_SETHIGHCONTRAST");
    }

    public static string SystemColor(int index)
    {
        uint value = GetSysColor(index);
        return $"#{value & 255:x2}{(value >> 8) & 255:x2}{(value >> 16) & 255:x2}";
    }

    public static string SurfaceColor(IntPtr hwnd)
    {
        var frame = Frame(hwnd);
        DwmFlush();
        using var bitmap = new Bitmap(1, 1);
        using var graphics = Graphics.FromImage(bitmap);
        graphics.CopyFromScreen(frame.Left + frame.Width / 2, frame.Top + frame.Height / 2,
            0, 0, bitmap.Size);
        var color = bitmap.GetPixel(0, 0);
        return $"#{color.R:x2}{color.G:x2}{color.B:x2}";
    }
}
'@

[ContrastDesktop]::SetNativeScale()
$env:ARCFORGE_PORTABLE_HOME = Join-Path $Output 'portable'
$null = New-Item -ItemType Directory -Path $env:ARCFORGE_PORTABLE_HOME
[IO.File]::WriteAllText((Join-Path $env:ARCFORGE_PORTABLE_HOME 'settings.json'),
    '{"window":{"width":920,"height":610}}')
$fixture = Join-Path $Output 'ContrastDemo.zip'
$archive = [IO.Compression.ZipFile]::Open($fixture, [IO.Compression.ZipArchiveMode]::Create)
try {
    $files = [ordered]@{
        'Guide.txt' = "ArcForge detached preview guide.`nUse Space to open Preview.`n"
        'Notes.txt' = "Next archive row.`n"
    }
    foreach ($item in $files.GetEnumerator()) {
        $entry = $archive.CreateEntry($item.Key, [IO.Compression.CompressionLevel]::NoCompression)
        $stream = $entry.Open()
        try {
            $bytes = [Text.Encoding]::UTF8.GetBytes($item.Value)
            $stream.Write($bytes, 0, $bytes.Length)
        } finally { $stream.Dispose() }
    }
} finally { $archive.Dispose() }

$original = [ContrastDesktop]::Enabled()
$report = [ordered]@{
    status = 'failed'; source = $env:SOURCE; os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    stages = @(); reason = $null; original = $original; restored = $false
}

function Wait-For([string]$Name, [scriptblock]$Probe) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 15) {
        try {
            $observed = & $Probe
            if ($observed) { return $observed }
        } catch [System.Windows.Automation.ElementNotAvailableException] { }
        Start-Sleep -Milliseconds 100
    }
    throw "Timed out waiting for $Name."
}

function Find-Control([IntPtr]$Window, [string]$Name) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    return $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
}

function Capture([IntPtr]$Window, [string]$Name) {
    $null = Wait-For 'a foreground DWM frame inside the capture area' { [ContrastDesktop]::FrameReady($Window) }
    [ContrastDesktop]::Redraw($Window)
    Start-Sleep -Milliseconds 250
    $frame = [ContrastDesktop]::Frame($Window)
    [ContrastDesktop]::Capture($Window, (Join-Path $Output "$Name.png"))
    $report.stages += @{
        name = $Name; enabled = [ContrastDesktop]::Enabled(); pixels = @($frame.Width, $frame.Height)
        dpi = [ContrastDesktop]::GetDpiForWindow($Window); system_window = [ContrastDesktop]::SystemColor(5)
        system_text = [ContrastDesktop]::SystemColor(8); system_highlight = [ContrastDesktop]::SystemColor(13)
        system_highlight_text = [ContrastDesktop]::SystemColor(14); workspace_surface = [ContrastDesktop]::SurfaceColor($Window)
    }
}

$process = $null
$window = [IntPtr]::Zero
try {
    if ($original) { [ContrastDesktop]::SetContrast($false) }
    $process = Start-Process -FilePath $Application -ArgumentList "`"$fixture`"" -PassThru
    $window = Wait-For 'a foreground archive workspace owned by ArcForge' {
        $handle = [ContrastDesktop]::Find($process.Id, 'ContrastDemo.zip')
        if ($handle -ne [IntPtr]::Zero -and [ContrastDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    [ContrastDesktop]::MoveWorkspaceIntoCaptureArea($window)
    $null = Wait-For 'both archive rows' {
        (Find-Control $window 'Guide.txt') -and (Find-Control $window 'Notes.txt')
    }
    [ContrastDesktop]::Key($window, 0x28, 0)
    $null = Wait-For 'one selected row and its preview' {
        (Find-Control $window '1 selected') -and (Find-Control $window 'ArcForge detached preview guide.')
    }
    Capture $window '01-standard'
    [ContrastDesktop]::SetContrast($true)
    $null = Wait-For 'the new native contrast palette' {
        [ContrastDesktop]::Enabled() -and [ContrastDesktop]::SystemColor(5) -ne $report.stages[0].system_window
    }
    $null = Wait-For 'the workspace adopting the system Window color without forced redraw' {
        [ContrastDesktop]::SurfaceColor($window) -eq [ContrastDesktop]::SystemColor(5)
    }
    Capture $window '02-system-contrast'
    if (-not (Find-Control $window '1 selected')) { throw 'The theme change lost the archive selection.' }
    [ContrastDesktop]::SetContrast($false)
    $null = Wait-For 'the restored native palette' {
        -not [ContrastDesktop]::Enabled() -and [ContrastDesktop]::SystemColor(5) -eq $report.stages[0].system_window
    }
    $null = Wait-For 'the workspace restoring its ordinary surface' {
        [ContrastDesktop]::SurfaceColor($window) -eq $report.stages[0].workspace_surface
    }
    Capture $window '03-standard-restored'
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.Message
    if ($window -ne [IntPtr]::Zero -and [ContrastDesktop]::FrameReady($window)) {
        [ContrastDesktop]::Capture($window, (Join-Path $Output 'failure.png'))
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($window)
        $report.names = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name })
    }
    throw
} finally {
    try {
        if ([ContrastDesktop]::Enabled() -ne $original) { [ContrastDesktop]::SetContrast($original) }
        $report.restored = [ContrastDesktop]::Enabled() -eq $original
    } finally {
        $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
        if ($process -and -not $process.HasExited) { Stop-Process -Id $process.Id }
    }
}
