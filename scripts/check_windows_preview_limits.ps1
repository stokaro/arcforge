# Replay archive preview size limits and PDF scrolling in isolated Win32 windows.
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

function Capture-PdfPage([IntPtr]$Window, [string]$Name, [int[]]$Color, [int]$MinimumWidth) {
    $marker = Wait-For "rendered PDF marker in ${Name}" {
        [PreviewDesktop]::CapturePage($Window, (Join-Path $Output "$Name.png"),
            $Color[0], $Color[1], $Color[2], $MinimumWidth)
    }
    $frame = [PreviewDesktop]::Frame($Window)
    $report.stages += @{ name = $Name; pixels = @($frame.Width, $frame.Height); dpi = [PreviewDesktop]::GetDpiForWindow($Window) }
    return $marker
}

function Open-Preview([string]$FileName) {
    Click-WorkspaceControl 'Open Preview Window (Space)'
    return Wait-For "the separately focused ${FileName} Preview window" {
        $title = "$FileName $([char]0x2014) Preview"
        $handle = [PreviewDesktop]::Find($process.Id, $title)
        if ($handle -ne [IntPtr]::Zero -and $handle -ne $workspace -and [PreviewDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
}

function Close-Preview([IntPtr]$Preview, [string]$FileName) {
    [PreviewDesktop]::Key($Preview, 0x1b, 0)
    $null = Wait-For 'Escape closes Preview and restores the original workspace selection' {
        $title = "$FileName $([char]0x2014) Preview"
        [PreviewDesktop]::Find($process.Id, $title) -eq [IntPtr]::Zero -and
            [PreviewDesktop]::GetForegroundWindow() -eq $workspace -and (Find-Control $workspace '1 selected')
    }
}

[PreviewDesktop]::SetNativeScale()
$portable = Join-Path $Output 'portable'
$privateTemp = Join-Path $Output 'temp'
$null = New-Item -ItemType Directory -Path $portable, $privateTemp
[IO.File]::WriteAllText((Join-Path $portable 'settings.json'),
    '{"appearance":"light","favorites_visible":true,"inspector_visible":true,"window":{"width":900,"height":620},"pane_sizes":{"favorites":185,"inspector":300}}')

$fixture = Join-Path $Output 'Preview Limits.zip'
& python (Join-Path $PSScriptRoot 'make_native_preview_limits_fixture.py') $fixture
if ($LASTEXITCODE -ne 0) { throw 'The preview fixture generator failed.' }
$originalHash = (Get-FileHash -LiteralPath $fixture).Hash
$expected = $null
$sourceArchive = [IO.Compression.ZipFile]::OpenRead($fixture)
try {
    $stream = [IO.StreamReader]::new($sourceArchive.GetEntry('Over 25 MiB.txt').Open(), [Text.Encoding]::UTF8)
    try { $expected = $stream.ReadToEnd() } finally { $stream.Dispose() }
} finally { $sourceArchive.Dispose() }

$report = [ordered]@{
    status = 'failed'; source = $env:SOURCE; os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    appearance = 'light'; stages = @(); controls = @(); reason = $null
}

$process = $null
$stage = 'archive startup'
try {
    Set-Clipboard -Value 'ArcForge synthetic Preview clipboard control'
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.ArgumentList.Add($fixture)
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $portable
    $start.Environment['TEMP'] = $privateTemp
    $start.Environment['TMP'] = $privateTemp
    $process = [Diagnostics.Process]::Start($start)
    $workspace = Wait-For 'the foreground archive workspace' {
        $handle = [PreviewDesktop]::Find($process.Id, 'Preview Limits.zip')
        if ($handle -ne [IntPtr]::Zero -and [PreviewDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    [PreviewDesktop]::MoveWorkspaceIntoCaptureArea($workspace)
    $report.workspace_client = [PreviewDesktop]::ClientSize($workspace)
    $bullet = [char]0x00b7

    $stage = '25 MiB automatic preview'
    [PreviewDesktop]::Key($workspace, 0x28, 0)
    $null = Wait-For 'the 25 MiB CRC32-verified preview' {
        (Find-Control $workspace "26214400 bytes $bullet CRC32 verified") -and (Find-Control $workspace '1 selected')
    }
    Capture $workspace '01-automatic-preview'

    $stage = 'explicit load over 25 MiB'
    [PreviewDesktop]::Key($workspace, 0x28, 0)
    $null = Wait-For 'the size notice and load button before opt-in' {
        (Find-Control $workspace 'Load Full Preview') -and (Find-Control $workspace 'Load this large file on demand.')
    }
    if (Find-Control $workspace "26214401 bytes $bullet CRC32 verified") { throw 'The large file loaded without opt-in.' }
    Capture $workspace '02-load-full-preview'
    Click-WorkspaceControl 'Load Full Preview'
    $null = Wait-For 'the complete CRC32-verified preview after opt-in' { Find-Control $workspace "26214401 bytes $bullet CRC32 verified" }
    Capture $workspace '03-verified-full-preview'

    $stage = 'copy the entire detached Text preview'
    $preview = Open-Preview 'Over 25 MiB.txt'
    $null = Wait-For 'verified Text in the detached Preview' {
        (Find-Control $preview 'Text (UTF-8)') -and (Find-Control $preview "26214401 bytes $bullet CRC32 verified")
    }
    [PreviewDesktop]::Key($preview, 0x41, 0x11)
    $selectionFrame = Join-Path $Output 'detached-text-selected.png'
    $null = Wait-For 'visible selection of detached Text before copying' {
        # The same system-blue marker must occupy much of the rendered Text
        # viewport. A small selected Preview tab cannot satisfy this width.
        [PreviewDesktop]::CapturePage($preview, $selectionFrame, 24, 112, 232, 500)
    }
    $sequence = [PreviewDesktop]::GetClipboardSequenceNumber()
    [PreviewDesktop]::Key($preview, 0x43, 0x11)
    $null = Wait-For 'a new Windows clipboard sequence after copying' {
        [PreviewDesktop]::GetClipboardSequenceNumber() -ne $sequence
    }
    $null = Wait-For 'all UTF-8 bytes from the original member via the Windows clipboard' {
        $clipboard = Get-Clipboard -Raw
        if ($clipboard) {
            $normalized = $clipboard.Replace("`r`n", "`n")
            $report.observed_clipboard_bytes = [Text.Encoding]::UTF8.GetByteCount($normalized)
            $report.clipboard_ends_with_fixture_tail = $normalized.EndsWith("Final verified caf$([char]0x00e9) line.`n")
            $normalized -ceq $expected -and [PreviewDesktop]::GetForegroundWindow() -eq $preview -and
                (Find-Control $workspace '1 selected')
        }
    }
    $report.copied_bytes = [Text.Encoding]::UTF8.GetByteCount($expected)
    $report.copied_sha256 = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($expected))).ToLowerInvariant()
    Close-Preview $preview 'Over 25 MiB.txt'

    $stage = 'scroll to the fourth PDF page in the Inspector'
    Click-WorkspaceControl 'Preview pages.pdf'
    $first = Capture-PdfPage $workspace '04-inspector-pdf-first' @(29, 61, 126) 180
    [PreviewDesktop]::Scroll($workspace, $first)
    $null = Capture-PdfPage $workspace '05-inspector-pdf-fourth' @(112, 32, 118) 180
    $report.inspector_pdf_fourth = $true

    $stage = 'scroll to the fourth PDF page in the detached Preview'
    $preview = Open-Preview 'Preview pages.pdf'
    $report.detached_pdf_client = [PreviewDesktop]::ClientSize($preview)
    $first = Capture-PdfPage $preview '06-detached-pdf-first' @(29, 61, 126) 500
    [PreviewDesktop]::Scroll($preview, $first)
    $null = Capture-PdfPage $preview '07-detached-pdf-fourth' @(112, 32, 118) 500
    $report.detached_pdf_fourth = $true
    Close-Preview $preview 'Preview pages.pdf'

    $stage = 'refuse a file above the explicit limit'
    Click-WorkspaceControl 'Too large.bin'
    $null = Wait-For 'the explanation for a file above the explicit preview limit' { Find-Control $workspace 'This file is too large to preview.' }
    if (Find-Control $workspace 'Load Full Preview') { throw 'The above-limit file exposes an opt-in button.' }
    Capture $workspace '08-preview-unavailable'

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
    Set-Clipboard -Value 'ArcForge synthetic Preview clipboard control'
}
