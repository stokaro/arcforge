# Observe the native archive workflow on an isolated Win32 desktop.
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
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hwnd, uint command);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder name, int capacity);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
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

    public static bool IsOwnedFileDialog(IntPtr dialog, IntPtr owner)
    {
        var name = new StringBuilder(128);
        GetClassName(dialog, name, name.Capacity);
        return GetWindow(dialog, 4) == owner && name.ToString() == "#32770";
    }

    public static void Click(IntPtr owner, int x, int y)
    {
        if (GetForegroundWindow() != owner) throw new InvalidOperationException("The menu owner lost focus.");
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        Thread.Sleep(60);
        mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
        try { Thread.Sleep(45); }
        finally { mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero); }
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

$payload = "ArcForge native desktop smoke test.`n"
$fixture = Join-Path $Output 'Desktop smoke.zip'
$target = Join-Path $Output 'Desktop smoke edited.zip'
$archive = [IO.Compression.ZipFile]::Open($fixture, [IO.Compression.ZipArchiveMode]::Create)
try {
    $files = [ordered]@{'Guide.txt' = $payload; 'Notes.txt' = "Remove this staged entry.`n"}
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
$originalBytes = [Convert]::ToBase64String([IO.File]::ReadAllBytes($fixture))
$report = [ordered]@{
    status = 'failed'; source_commit = $env:SOURCE; os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    stage = 'launch'; steps = [ordered]@{}; reason = $null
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

function Find-MenuItem([int]$ProcessId, [string]$Label) {
    $desktop = [System.Windows.Automation.AutomationElement]::RootElement
    $owned = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcessId)
    $type = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::MenuItem)
    foreach ($root in $desktop.FindAll([System.Windows.Automation.TreeScope]::Children, $owned)) {
        foreach ($item in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)) {
            $properties = $item.Current
            $caption = (($properties.Name -split "`t")[0] -replace '[&.…]','').Trim()
            if ($caption -ieq $Label -and $properties.IsEnabled -and -not $properties.IsOffscreen -and
                -not $properties.BoundingRectangle.IsEmpty) {
                return $item
            }
        }
    }
}

function Invoke-MenuCommand([IntPtr]$Workspace, [int]$ProcessId, [int]$Heading, [string]$Label, [string]$Capture) {
    [PreviewDesktop]::Key($Workspace, $Heading, 0x12)
    $item = Wait-For "the enabled $Label menu item" { Find-MenuItem $ProcessId $Label }
    $position = $item.Current.BoundingRectangle
    if ($Capture) { [PreviewDesktop]::Capture($Workspace, (Join-Path $Output "$Capture.png")) }
    [PreviewDesktop]::Click($Workspace, [int]($position.X + $position.Width / 2),
        [int]($position.Y + $position.Height / 2))
}

function Wait-FileDialog([IntPtr]$Workspace, [int]$ProcessId, [string]$Title, [string]$Action) {
    Wait-For "the owned native $Title dialog" {
        $dialog = [PreviewDesktop]::Find($ProcessId, $Title)
        if ($dialog -ne [IntPtr]::Zero -and [PreviewDesktop]::GetForegroundWindow() -eq $dialog -and
            [PreviewDesktop]::IsOwnedFileDialog($dialog, $Workspace) -and (Find-Control $dialog $Action)) {
            $dialog
        }
    }
}

function Submit-FileDialog([IntPtr]$Dialog, [string]$Action, [string]$Path) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Dialog)
    $type = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Edit)
    $names = @(
        foreach ($field in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)) {
            $properties = $field.Current
            $parent = [System.Windows.Automation.TreeWalker]::RawViewWalker.GetParent($field)
            if ($properties.IsOffscreen -or -not $properties.IsEnabled -or
                ($properties.AutomationId -ne '1148' -and $properties.Name -notin @('File name:', 'File name') -and
                 (-not $parent -or $parent.Current.AutomationId -ne '1148'))) { continue }
            $pattern = $null
            if ($field.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern) -and
                -not $pattern.Current.IsReadOnly) { $pattern }
        }
    )
    if ($names.Count -ne 1) { throw 'The native dialog needs one writable File name field.' }
    $names[0].SetValue($Path)
    if ($names[0].Current.Value -cne $Path) { throw 'The native dialog did not retain the fixture path.' }
    $accept = Find-Control $Dialog $Action
    if (-not $accept -or $accept.Current.ControlType -ne [System.Windows.Automation.ControlType]::Button) {
        throw 'The native dialog has no accessible accept button.'
    }
    $accept.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
}

function Capture([IntPtr]$Window, [string]$Name) {
    $null = Wait-For 'a foreground DWM frame within the display' { [PreviewDesktop]::FrameReady($Window) }
    [PreviewDesktop]::Capture($Window, (Join-Path $Output "$Name.png"))
}

$process = $null
$workspace = [IntPtr]::Zero
try {
    Set-Clipboard -Value 'ArcForge synthetic Preview clipboard control'
    $process = Start-Process -FilePath $Application -PassThru
    $workspace = Wait-For 'a foreground workspace owned by ArcForge' {
        $handle = [PreviewDesktop]::Find($process.Id, 'ArcForge')
        if ($handle -ne [IntPtr]::Zero -and [PreviewDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    [PreviewDesktop]::MoveWorkspaceIntoCaptureArea($workspace)
    $report.dpi = [PreviewDesktop]::GetDpiForWindow($workspace)
    $report.client = [PreviewDesktop]::ClientSize($workspace)

    $report.stage = 'file menu and system open'
    Invoke-MenuCommand $workspace $process.Id 0x46 'Open archive' '01-file-menu'
    $dialog = Wait-FileDialog $workspace $process.Id 'Open archive' 'Open'
    Capture $dialog '02-system-open'
    Submit-FileDialog $dialog 'Open' $fixture
    $null = Wait-For 'the opened archive and both rows' {
        [PreviewDesktop]::GetForegroundWindow() -eq $workspace -and
            (Find-Control $workspace 'Guide.txt') -and (Find-Control $workspace 'Notes.txt')
    }
    $report.steps.file_menu_and_owned_open_panel = $true

    $report.stage = 'keyboard selection and detached preview'
    [PreviewDesktop]::Key($workspace, 0x28, 0)
    $null = Wait-For 'Guide.txt selected and previewed' {
        (Find-Control $workspace '1 selected') -and (Find-Control $workspace 'ArcForge native desktop smoke test.')
    }
    [PreviewDesktop]::Key($workspace, 0x20, 0)
    $previewTitle = "Guide.txt $([char]0x2014) Preview"
    $preview = Wait-For 'the focused detached Guide.txt Preview' {
        $handle = [PreviewDesktop]::Find($process.Id, $previewTitle)
        if ($handle -ne [IntPtr]::Zero -and $handle -ne $workspace -and
            [PreviewDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    [PreviewDesktop]::Key($preview, 0x41, 0x11)
    [PreviewDesktop]::Key($preview, 0x43, 0x11)
    $null = Wait-For 'the Guide.txt clipboard payload' {
        $text = Get-Clipboard -Raw
        $text -and $text.Replace("`r`n", "`n") -ceq $payload
    }
    $report.steps.preview_clipboard_bytes = [Text.Encoding]::UTF8.GetByteCount($payload)
    Capture $preview '03-detached-preview'
    [PreviewDesktop]::Key($preview, 0x1b, 0)
    $null = Wait-For 'archive focus and unchanged Guide.txt selection' {
        [PreviewDesktop]::Find($process.Id, $previewTitle) -eq [IntPtr]::Zero -and
            [PreviewDesktop]::GetForegroundWindow() -eq $workspace -and
            (Find-Control $workspace '1 selected') -and (Find-Control $workspace 'ArcForge native desktop smoke test.')
    }
    $report.steps.preview_focus_and_selection_restored = $true
    Capture $workspace '04-workspace-focus'

    $report.stage = 'stage deletion'
    [PreviewDesktop]::Key($workspace, 0x28, 0)
    $null = Wait-For 'Notes.txt selected and previewed' {
        (Find-Control $workspace '1 selected') -and (Find-Control $workspace 'Remove this staged entry.')
    }
    [PreviewDesktop]::Key($workspace, 0x2e, 0)
    $null = Wait-For 'Notes.txt removed from the staged list' {
        (Find-Control $workspace 'Guide.txt') -and -not (Find-Control $workspace 'Notes.txt')
    }

    $report.stage = 'cancel save as'
    Invoke-MenuCommand $workspace $process.Id 0x46 'Save as' ''
    $dialog = Wait-FileDialog $workspace $process.Id 'Save ZIP As' 'Save'
    Capture $dialog '05-system-save-as'
    [PreviewDesktop]::Key($dialog, 0x1b, 0)
    $null = Wait-For 'the archive focused with the deletion still staged' {
        [PreviewDesktop]::GetForegroundWindow() -eq $workspace -and
            (Find-Control $workspace 'Guide.txt') -and -not (Find-Control $workspace 'Notes.txt')
    }
    if ((Test-Path -LiteralPath $target) -or [Convert]::ToBase64String([IO.File]::ReadAllBytes($fixture)) -cne $originalBytes) {
        throw 'Cancel created the destination or changed the source ZIP.'
    }
    Capture $workspace '06-save-cancel-preserves-stage'
    $report.steps.cancel_preserved_edit_and_source = $true

    $report.stage = 'complete save as'
    Invoke-MenuCommand $workspace $process.Id 0x46 'Save as' ''
    $dialog = Wait-FileDialog $workspace $process.Id 'Save ZIP As' 'Save'
    Submit-FileDialog $dialog 'Save' $target
    $null = Wait-For 'the published ZIP open and focused' {
        (Test-Path -LiteralPath $target -PathType Leaf) -and [PreviewDesktop]::Find($process.Id, 'Desktop smoke edited.zip') -eq $workspace -and
            [PreviewDesktop]::GetForegroundWindow() -eq $workspace -and
            (Find-Control $workspace 'Guide.txt') -and -not (Find-Control $workspace 'Notes.txt')
    }
    if ([Convert]::ToBase64String([IO.File]::ReadAllBytes($fixture)) -cne $originalBytes) {
        throw 'The original ZIP changed on Save As.'
    }
    $report.steps.source_unchanged = $true
    $report.steps.successful_save_as = $true
    Capture $workspace '07-saved-copy'
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.Message
    try {
        $active = [PreviewDesktop]::GetForegroundWindow()
        if ($active -ne [IntPtr]::Zero) { [PreviewDesktop]::Capture($active, (Join-Path $Output 'failure.png')) }
    } catch { }
    throw
} finally {
    $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
    if ($process -and -not $process.HasExited) { Stop-Process -Id $process.Id }
}
