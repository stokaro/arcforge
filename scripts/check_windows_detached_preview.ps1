# Observe detached Preview through real input on an isolated Win32 desktop.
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

[PreviewDesktop]::SetNativeScale()
$env:ARCFORGE_PORTABLE_HOME = Join-Path $Output 'portable'
$null = New-Item -ItemType Directory -Path $env:ARCFORGE_PORTABLE_HOME
[IO.File]::WriteAllText((Join-Path $env:ARCFORGE_PORTABLE_HOME 'settings.json'),
    '{"appearance":"light","window":{"width":920,"height":610}}')
$payload = "ArcForge detached preview guide.`nUse Space to open Preview.`n"
$fixture = Join-Path $Output 'PreviewDemo.zip'
$archive = [IO.Compression.ZipFile]::Open($fixture, [IO.Compression.ZipArchiveMode]::Create)
try {
    $files = [ordered]@{'Guide.txt' = $payload; 'Notes.txt' = "Next archive row.`n"}
    foreach ($item in $files.GetEnumerator()) {
        $entry = $archive.CreateEntry($item.Key, [IO.Compression.CompressionLevel]::NoCompression)
        $entry.LastWriteTime = [DateTimeOffset]::new(2026, 1, 15, 10, 30, 0, [TimeSpan]::Zero)
        $stream = $entry.Open()
        try {
            $bytes = [Text.Encoding]::UTF8.GetBytes($item.Value)
            $stream.Write($bytes, 0, $bytes.Length)
        } finally { $stream.Dispose() }
    }
} finally { $archive.Dispose() }
$originalHash = (Get-FileHash -LiteralPath $fixture).Hash
$previewTitle = "Guide.txt $([char]0x2014) Preview"
$report = [ordered]@{
    status = 'failed'; source = $env:SOURCE; os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    stages = @(); reason = $null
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

function Activate-Control([System.Windows.Automation.AutomationElement]$Control) {
    $pattern = $null
    $action = if ($Control.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
        $pattern.Invoke()
        'Invoke'
    } elseif ($Control.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pattern)) {
        $pattern.Toggle()
        'Toggle'
    } elseif ($Control.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pattern)) {
        $pattern.Select()
        'Select'
    } else {
        throw "The Preview control $($Control.Current.Name) exposes no action through UI Automation."
    }
    return @{ name = $Control.Current.Name; role = $Control.Current.ControlType.ProgrammaticName; action = $action }
}

function Capture([IntPtr]$Window, [string]$Name) {
    $null = Wait-For 'a foreground DWM frame inside the capture area' { [PreviewDesktop]::FrameReady($Window) }
    $frame = [PreviewDesktop]::Frame($Window)
    [PreviewDesktop]::Capture($Window, (Join-Path $Output "$Name.png"))
    $report.stages += @{ name = $Name; pixels = @($frame.Width, $frame.Height); dpi = [PreviewDesktop]::GetDpiForWindow($Window) }
}

function Get-ClipboardText {
    $text = Get-Clipboard -Raw
    if ($text) { return $text.Replace("`r`n", "`n") }
    return ''
}

function Get-ClipboardHex {
    $text = Get-ClipboardText
    $rows = @($text -split "`n" | Where-Object { $_.Length -ge 58 -and $_ -match '^[0-9a-f]{8}  ' })
    if (-not $rows.Count) { return '' }
    $hex = ($rows | ForEach-Object { $_.Substring(10,48) -replace '\s','' }) -join ''
    if ($hex -notmatch '^(?:[0-9a-f]{2})+$') { return '' }
    return [Text.Encoding]::UTF8.GetString([Convert]::FromHexString($hex))
}

$process = $null
try {
    Set-Clipboard -Value 'ArcForge synthetic Preview clipboard control'
    $process = Start-Process -FilePath $Application -ArgumentList "`"$fixture`"" -PassThru
    $workspace = Wait-For 'a foreground archive workspace owned by ArcForge' {
        $handle = [PreviewDesktop]::Find($process.Id, 'PreviewDemo.zip')
        if ($handle -ne [IntPtr]::Zero -and [PreviewDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    [PreviewDesktop]::MoveWorkspaceIntoCaptureArea($workspace)
    $null = Wait-For 'both archive rows' {
        (Find-Control $workspace 'Guide.txt') -and (Find-Control $workspace 'Notes.txt')
    }
    [PreviewDesktop]::Key($workspace, 0x28, 0)
    $null = Wait-For 'one selected Guide.txt row and inline preview' {
        (Find-Control $workspace '1 selected') -and (Find-Control $workspace 'ArcForge detached preview guide.')
    }
    Capture $workspace '01-guide-selected'

    [PreviewDesktop]::Key($workspace, 0x20, 0)
    $preview = Wait-For 'the separately focused Guide.txt Preview window' {
        $handle = [PreviewDesktop]::Find($process.Id, $previewTitle)
        if ($handle -ne [IntPtr]::Zero -and $handle -ne $workspace -and [PreviewDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    $report.preview_title = $previewTitle
    $report.preview_client = [PreviewDesktop]::ClientSize($preview)
    $null = Wait-For 'the Text and Hex controls exposed through UI Automation' {
        (Find-Control $preview 'Text (UTF-8)') -and (Find-Control $preview 'Hex')
    }
    Capture $preview '02-detached-text'
    [PreviewDesktop]::Key($preview, 0x41, 0x11)
    [PreviewDesktop]::Key($preview, 0x43, 0x11)
    $null = Wait-For 'the full Text clipboard and unchanged archive selection' {
        (Get-ClipboardText) -ceq $payload -and [PreviewDesktop]::GetForegroundWindow() -eq $preview -and
            (Find-Control $workspace '1 selected')
    }
    $report.text_clipboard_bytes = [Text.Encoding]::UTF8.GetByteCount($payload)

    $report.hex_control = Activate-Control (Find-Control $preview 'Hex')
    $null = Wait-For 'the first Hex row exposed through UI Automation' {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($preview)
        $children = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.Condition]::TrueCondition)
        @($children | Where-Object { $_.Current.Name -match '^00000000  ' }).Count -gt 0
    }
    [PreviewDesktop]::Key($preview, 0x41, 0x11)
    [PreviewDesktop]::Key($preview, 0x43, 0x11)
    $null = Wait-For 'the full Hex clipboard and unchanged archive selection' {
        (Get-ClipboardHex) -ceq $payload -and [PreviewDesktop]::GetForegroundWindow() -eq $preview -and
            (Find-Control $workspace '1 selected')
    }
    $report.hex_clipboard_bytes = [Text.Encoding]::UTF8.GetByteCount($payload)
    Capture $preview '03-detached-hex'
    $report.text_control = Activate-Control (Find-Control $preview 'Text (UTF-8)')

    [PreviewDesktop]::Key($preview, 0x1b, 0)
    $null = Wait-For 'Preview closed and keyboard focus returned to the original archive' {
        [PreviewDesktop]::Find($process.Id, $previewTitle) -eq [IntPtr]::Zero -and
            [PreviewDesktop]::GetForegroundWindow() -eq $workspace -and (Find-Control $workspace '1 selected')
    }
    [PreviewDesktop]::Key($workspace, 0x28, 0)
    $null = Wait-For 'the next selected archive row and its preview' {
        (Find-Control $workspace '1 selected') -and (Find-Control $workspace 'Next archive row.')
    }
    Capture $workspace '04-workspace-focus-restored'
    if ((Get-FileHash -LiteralPath $fixture).Hash -cne $originalHash) { throw 'The preview changed the source fixture.' }
    $report.selected_after_down = 'Notes.txt'
    $report.archive_unchanged = $true
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.Message
    throw
} finally {
    $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
    if ($process -and -not $process.HasExited) { Stop-Process -Id $process.Id }
}
