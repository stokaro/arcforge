# Measure archive list sizing in an isolated Win32 desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][ValidateSet('light','dark')][string]$Appearance,
    [ValidateSet(96,120)][int]$ExpectedDpi = 96
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Use an isolated interactive GitHub-hosted desktop.'
}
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
    [StructLayout(LayoutKind.Sequential)] struct NativePoint { public int X, Y; }
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(NativePoint point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr window, uint flags);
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

    public static int[] DesktopSize()
    {
        return new[] { GetSystemMetrics(0), GetSystemMetrics(1) };
    }

    public static bool FrameReady(IntPtr hwnd, bool dark)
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
        return HasAppearance(bitmap.GetPixel(0, 0), dark) && HasAppearance(bitmap.GetPixel(1, 0), dark);
    }

    static bool HasAppearance(Color pixel, bool dark) => dark
        ? pixel.R < 90 && pixel.G < 90 && pixel.B < 90
        : pixel.R > 175 && pixel.G > 175 && pixel.B > 175;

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

    static void Move(IntPtr hwnd, int x, int y)
    {
        if (GetForegroundWindow() != hwnd || !Frame(hwnd).Contains(x, y))
            throw new InvalidOperationException("The pointer target is outside the foreground replay window.");
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        Thread.Sleep(125);
    }

    public static void ClickPopup(IntPtr hwnd, IntPtr popup, int x, int y)
    {
        Move(hwnd, x, y);
        if (GetForegroundWindow() != hwnd || GetAncestor(WindowFromPoint(new NativePoint { X = x, Y = y }), 2) != popup)
            throw new InvalidOperationException("The selected point no longer belongs to the observed native View menu.");
        mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
        Thread.Sleep(60);
        mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero);
    }

    public static void Click(IntPtr hwnd, int x, int y)
    {
        Move(hwnd, x, y);
        if (GetForegroundWindow() != hwnd) throw new InvalidOperationException("The input window has lost focus.");
        mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
        Thread.Sleep(60);
        mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero);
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

function Find-Control([IntPtr]$Window, [string]$Name, [System.Windows.Automation.ControlType]$Type = $null) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    if ($Type) {
        $typeCondition = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
            $Type)
        $condition = [System.Windows.Automation.AndCondition]::new(
            [System.Windows.Automation.Condition[]]@($condition, $typeCondition))
    }
    return $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
}

function Capture([IntPtr]$Window, [string]$Name) {
    $null = Wait-For 'a foreground DWM frame inside the capture area' {
        [PreviewDesktop]::FrameReady($Window, $Appearance -eq 'dark')
    }
    $frame = [PreviewDesktop]::Frame($Window)
    $dpi = [PreviewDesktop]::GetDpiForWindow($Window)
    if ($dpi -ne $ExpectedDpi) { throw "Stage $Name used $dpi DPI instead of $ExpectedDpi DPI." }
    [PreviewDesktop]::Capture($Window, (Join-Path $Output "$Name.png"))
    $report.stages += @{ name = $Name; pixels = @($frame.Width, $frame.Height); dpi = $dpi }
}

function Click-Row([string]$Name, [System.Windows.Automation.ControlType]$Type) {
    $item = Wait-For "the rendered $Name row" { Find-Control $workspace $Name $Type }
    $bounds = $item.Current.BoundingRectangle
    if ($item.Current.IsOffscreen -or $bounds.IsEmpty) { throw "Row $Name is outside the visible workspace." }
    # Keep the input in the name column even if the table scrolls horizontally.
    $point = @([int]($bounds.X + [Math]::Min(56, $bounds.Width / 2)), [int]($bounds.Y + $bounds.Height / 2))
    $report.controls += @{ name = $Name; point = $point; rect = $bounds.ToString(); type = $Type.ProgrammaticName }
    [PreviewDesktop]::Click($workspace, $point[0], $point[1])
    return $point[0]
}

[PreviewDesktop]::SetNativeScale()
$portable = Join-Path $Output 'portable'
$privateTemp = Join-Path $Output 'temp'
$null = New-Item -ItemType Directory -Path $portable, $privateTemp
[IO.File]::WriteAllText((Join-Path $portable 'settings.json'),
    (@{ appearance = $Appearance; favorites_visible = $true; inspector_visible = $true; large_list_icons = $false
        window = @{ width = 900; height = 620 }; pane_sizes = @{ favorites = 185; inspector = 300 } } | ConvertTo-Json -Compress))
$fixture = Join-Path (Split-Path -Parent $Output) 'Archive Views.zip'
$originalHash = (Get-FileHash -LiteralPath $fixture).Hash
$report = [ordered]@{
    status = 'failed'; source = $env:SOURCE; os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    appearance = $Appearance; expected_dpi = $ExpectedDpi; desktop_pixels = [PreviewDesktop]::DesktopSize()
    stages = @(); controls = @(); views = [ordered]@{}; reason = $null
}
$row = [System.Windows.Automation.ControlType]::DataItem
$report['measurements'] = [ordered]@{}
$report['menus'] = @()
$settingsPath = Join-Path $portable 'settings.json'

function Get-RowPitch {
    $folder = Find-Control $workspace 'Docs' $row
    $file = Find-Control $workspace 'Top.txt' $row
    if (-not $folder -or -not $file -or $folder.Current.IsOffscreen -or $file.Current.IsOffscreen) { return }
    $pitch = ($file.Current.BoundingRectangle.Y - $folder.Current.BoundingRectangle.Y) * 96 / $ExpectedDpi
    if ($pitch -gt 0) { [Math]::Round($pitch, 2) }
}

function Set-LargeIcons([bool]$Large, [double]$Pitch, [string]$Scene) {
    [PreviewDesktop]::Key($workspace, 0x56, 0x12)
    $png = Join-Path $Output "$Scene-menu.png"
    $capture = & (Join-Path $PSHOME 'pwsh.exe') -NoProfile -File (Join-Path $PSScriptRoot 'capture_windows_menu.ps1') `
        -AppProcessId $process.Id -Output $png
    if ($LASTEXITCODE -ne 0) { throw 'The View popup did not produce native menu evidence.' }
    $menu = $capture | ConvertFrom-Json
    if ($menu.status -ne 'captured' -or -not $menu.ownership_verified -or $menu.app_process_id -ne $process.Id) {
        throw 'The captured menu does not belong to ArcForge.'
    }
    $commandIndex = -1
    for ($index = 0; $index -lt $menu.menu_items.Count; $index++) {
        if ($menu.menu_items[$index] -ieq 'Large list icons') { $commandIndex = $index; break }
    }
    if ($commandIndex -lt 0 -or -not $menu.menu_items_enabled[$commandIndex] -or $menu.capture_mode -ne 'desktop-copy') {
        throw 'The verified and unobstructed native View menu does not expose an enabled Large list icons item.'
    }
    $bounds = @($menu.menu_item_bounds[$commandIndex])
    if ($bounds.Count -ne 4 -or $bounds[2] -le 0 -or $bounds[3] -le 0) {
        throw 'Large list icons has no visible menu item rectangle.'
    }
    $report.menus += @{ name = $Scene; window_class = $menu.window_class; ownership_verified = $true
                        display_name = $menu.menu_items[$commandIndex]; item_bounds = $bounds
                        dpi = $menu.dpi; capture_mode = $menu.capture_mode }
    [PreviewDesktop]::ClickPopup($workspace, [IntPtr][long]$menu.window_id,
        [int]($bounds[0] + $bounds[2] / 2), [int]($bounds[1] + $bounds[3] / 2))
    $null = Wait-For "persisted large list icons setting $Large" {
        $current = Get-Content -Raw -LiteralPath $settingsPath | ConvertFrom-Json -AsHashtable
        $current.Contains('large_list_icons') -and $current['large_list_icons'] -eq $Large
    }
    Wait-For "$Pitch-point rows, selected Top.txt, and unchanged workspace focus" {
        $actual = Get-RowPitch
        if ($actual -and [Math]::Abs($actual - $Pitch) -le 1 -and
            [PreviewDesktop]::GetForegroundWindow() -eq $workspace -and
            (Find-Control $workspace '1 selected') -and (Find-Control $workspace $previewStatus)) { $actual }
    }
}

$process = $null
$workspace = [IntPtr]::Zero
try {
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.ArgumentList.Add($fixture)
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $portable
    $start.Environment['TEMP'] = $privateTemp
    $start.Environment['TMP'] = $privateTemp
    $process = [Diagnostics.Process]::Start($start)
    $workspace = Wait-For 'the foreground archive workspace' {
        $handle = [PreviewDesktop]::Find($process.Id, 'Archive Views.zip')
        if ($handle -ne [IntPtr]::Zero -and [PreviewDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    [PreviewDesktop]::MoveWorkspaceIntoCaptureArea($workspace)
    $report.workspace_client = [PreviewDesktop]::ClientSize($workspace)
    $report.workspace_dpi = [PreviewDesktop]::GetDpiForWindow($workspace)
    if ($report.workspace_dpi -ne $ExpectedDpi) {
        throw "The workspace did not open at the required $ExpectedDpi DPI."
    }
    $report.workspace_client_points = @($report.workspace_client | ForEach-Object {
        [Math]::Round($_ * 96 / $report.workspace_dpi)
    })
    if ($report.workspace_client_points[0] -lt 890 -or $report.workspace_client_points[0] -gt 940) {
        throw 'The replay did not open a compact archive window.'
    }
    $null = Click-Row 'Top.txt' $row
    $zip = [IO.Compression.ZipFile]::OpenRead($fixture)
    try { $previewStatus = "$($zip.GetEntry('Top.txt').Length) bytes · CRC32 verified" }
    finally { $zip.Dispose() }
    $null = Wait-For 'the selected archive member and its verified preview' {
        (Find-Control $workspace '1 selected') -and (Find-Control $workspace $previewStatus)
    }
    $before = Wait-For 'the standard archive row pitch' { Get-RowPitch }
    if ($before -ge 35) { throw "The replay did not start with standard list icons ($before points)." }
    $report.measurements['standard_row_pitch_points'] = $before
    Capture $workspace '01-standard-icons'

    $enlarged = Set-LargeIcons -Large $true -Pitch 36 -Scene '02-turn-on'
    $report.measurements['large_row_pitch_points'] = $enlarged
    Capture $workspace '03-large-icons'

    $restored = Set-LargeIcons -Large $false -Pitch $before -Scene '04-turn-off'
    $report.measurements['restored_row_pitch_points'] = $restored
    if (([PreviewDesktop]::ClientSize($workspace) -join ',') -ne ($report.workspace_client -join ',') -or
        [PreviewDesktop]::GetDpiForWindow($workspace) -ne $ExpectedDpi) {
        throw 'Changing list icon size changed the window size or display scale.'
    }
    Capture $workspace '05-restored-standard-icons'
    if ((Get-FileHash -LiteralPath $fixture).Hash -ne $originalHash) { throw 'The archive changed during the replay.' }
    $report.archive_unchanged = $true
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.Message
    if ($workspace -ne [IntPtr]::Zero -and [PreviewDesktop]::GetForegroundWindow() -eq $workspace) {
        try { Capture $workspace 'failure' } catch { Write-Warning $_ }
        try {
            $root = [System.Windows.Automation.AutomationElement]::FromHandle($workspace)
            $report['visible_controls'] = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                [System.Windows.Automation.Condition]::TrueCondition) |
                Select-Object -First 120 | ForEach-Object { @{ name = $_.Current.Name; type = $_.Current.ControlType.ProgrammaticName } })
        } catch { Write-Warning $_ }
    }
    throw
} finally {
    if ($null -ne $process -and -not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
    $report | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
}
