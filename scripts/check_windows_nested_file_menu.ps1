# Observe nested File menus on an isolated Win32 desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][ValidatePattern('^ArcForgeCapture-[a-f0-9]{32}$')][string]$ExpectedDesktop
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Use an isolated interactive GitHub-hosted desktop.'
}
[ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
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

public static class ArchiveMenuDesktop
{
    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    struct NativePoint
    {
        public int X, Y;
        public NativePoint(int x, int y) { X = x; Y = y; }
    }
    [StructLayout(LayoutKind.Sequential)]
    struct MenuBarInfo
    {
        public uint Size;
        public NativeRect Bounds;
        public IntPtr Menu, Popup;
        public uint Focus;
    }
    delegate bool WindowVisitor(IntPtr hwnd, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumWindows(WindowVisitor visitor, IntPtr state);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder title, int size);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd, out NativeRect bounds);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hwnd, uint command);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder name, int capacity);
    [DllImport("user32.dll")] static extern bool GetMenuBarInfo(IntPtr hwnd, int objectId, int item, ref MenuBarInfo info);
    [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr menu);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)] static extern int GetMenuStringW(IntPtr menu, uint position, StringBuilder label, int size, uint flags);
    [DllImport("user32.dll")] static extern bool GetMenuItemRect(IntPtr hwnd, IntPtr menu, uint position, out NativeRect bounds);
    [DllImport("user32.dll")] static extern uint GetMenuState(IntPtr menu, uint position, uint flags);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out NativeRect bounds);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(NativePoint point);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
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

    public static string DescribeWindows(int processId)
    {
        var result = new StringBuilder();
        EnumWindows((hwnd, state) => {
            GetWindowThreadProcessId(hwnd, out uint pid);
            if (pid != processId || !IsWindowVisible(hwnd)) return true;
            var title = new StringBuilder(240);
            var name = new StringBuilder(128);
            GetWindowText(hwnd, title, title.Capacity);
            GetClassName(hwnd, name, name.Capacity);
            result.AppendLine($"{name} | {title} | foreground={hwnd == GetForegroundWindow()}");
            return true;
        }, IntPtr.Zero);
        return result.ToString();
    }

    static void ForPopups(int processId, Func<IntPtr, IntPtr, bool> visitor)
    {
        EnumWindows((hwnd, state) => {
            GetWindowThreadProcessId(hwnd, out uint pid);
            if (pid != processId || !IsWindowVisible(hwnd)) return true;
            var name = new StringBuilder(240);
            GetClassName(hwnd, name, name.Capacity);
            if (name.ToString() != "#32768") return true;
            var info = new MenuBarInfo { Size = (uint)Marshal.SizeOf<MenuBarInfo>() };
            return !GetMenuBarInfo(hwnd, -4, 0, ref info) || info.Menu == IntPtr.Zero || visitor(hwnd, info.Menu);
        }, IntPtr.Zero);
    }

    static string PopupLabel(IntPtr menu, uint position)
    {
        var text = new StringBuilder(256);
        GetMenuStringW(menu, position, text, text.Capacity, 0x400);
        return text.ToString().Split('\t')[0].Replace("&", "").TrimEnd('.', '…');
    }

    public static string PopupLabels(int processId)
    {
        var labels = new StringBuilder();
        ForPopups(processId, (hwnd, menu) => {
            for (uint position = 0; position < GetMenuItemCount(menu); position++)
            {
                string text = PopupLabel(menu, position);
                uint flags = GetMenuState(menu, position, 0x400);
                if (text.Length != 0) labels.Append((flags & 0x80) != 0 ? "[" + text + "] " : text + " ");
            }
            labels.AppendLine();
            return true;
        });
        return labels.ToString();
    }

    public static Rectangle? PopupItem(int processId, string label, bool highlighted)
    {
        Rectangle? match = null;
        ForPopups(processId, (hwnd, menu) => {
            int count = GetMenuItemCount(menu);
            for (uint position = 0; position < count; position++)
            {
                string item = PopupLabel(menu, position);
                if (!String.Equals(item, label, StringComparison.OrdinalIgnoreCase)) continue;
                uint flags = GetMenuState(menu, position, 0x400);
                if (flags == uint.MaxValue || (highlighted && (flags & 0x80) == 0)) continue;
                if (!GetMenuItemRect(hwnd, menu, position, out NativeRect rect)) continue;
                match = Rectangle.FromLTRB(rect.Left, rect.Top, rect.Right, rect.Bottom);
                return false;
            }
            return true;
        });
        return match;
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
        return MatchesTheme(bitmap.GetPixel(0, 0), dark) && MatchesTheme(bitmap.GetPixel(1, 0), dark);
    }

    static bool MatchesTheme(Color pixel, bool dark) => dark
        ? pixel.R < 125 && pixel.G < 125 && pixel.B < 125
        : pixel.R > 175 && pixel.G > 175 && pixel.B > 175;

    public static void Key(IntPtr hwnd, int key, int modifier) => Key(hwnd, key, modifier, false);

    public static void Key(IntPtr hwnd, int key, int modifier, bool shift)
    {
        if (GetForegroundWindow() != hwnd) throw new InvalidOperationException("The input window has lost focus.");
        if (modifier != 0) keybd_event((byte)modifier, 0, 0, UIntPtr.Zero);
        if (shift) keybd_event(0x10, 0, 0, UIntPtr.Zero);
        uint flags = key >= 0x25 && key <= 0x28 ? 1u : 0u;
        keybd_event((byte)key, 0, flags, UIntPtr.Zero);
        Thread.Sleep(45);
        keybd_event((byte)key, 0, flags | 2, UIntPtr.Zero);
        if (shift) keybd_event(0x10, 0, 2, UIntPtr.Zero);
        if (modifier != 0) keybd_event((byte)modifier, 0, 2, UIntPtr.Zero);
    }

    public static bool IsOwnedFileDialog(IntPtr dialog, IntPtr owner)
    {
        var name = new StringBuilder(128);
        GetClassName(dialog, name, name.Capacity);
        return GetWindow(dialog, 4) == owner && name.ToString() == "#32770";
    }

    public static void Move(IntPtr owner, int x, int y)
    {
        GetWindowThreadProcessId(owner, out uint ownerPid);
        GetWindowThreadProcessId(GetForegroundWindow(), out uint foregroundPid);
        if (ownerPid == 0 || foregroundPid != ownerPid)
            throw new InvalidOperationException("The menu owner lost focus.");
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        Thread.Sleep(60);
    }

    public static void ClickHighlightedPopupItem(IntPtr owner, int pid, string label)
    {
        var candidate = PopupItem(pid, label, true);
        if (candidate == null) throw new InvalidOperationException("The selected popup row has disappeared.");
        var item = candidate.Value;
        int x = item.Left + item.Width / 2, y = item.Top + item.Height / 2;
        Move(owner, x, y);
        var current = PopupItem(pid, label, true);
        var hit = WindowFromPoint(new NativePoint(x, y));
        var className = new StringBuilder(128);
        GetClassName(hit, className, className.Capacity);
        GetWindowThreadProcessId(hit, out uint hitPid);
        if (GetForegroundWindow() != owner || current != item || hitPid != pid || className.ToString() != "#32768")
            throw new InvalidOperationException("The selected native popup row was no longer under the pointer.");
        mouse_event(0x0002u, 0, 0, 0, UIntPtr.Zero);
        try { Thread.Sleep(45); }
        finally { mouse_event(0x0004u, 0, 0, 0, UIntPtr.Zero); }
    }

    public static void Capture(IntPtr hwnd, string file)
    {
        SaveFrame(Frame(hwnd), file);
    }

    static void SaveFrame(Rectangle frame, string file)
    {
        DwmFlush();
        using var bitmap = new Bitmap(frame.Width, frame.Height);
        using var graphics = Graphics.FromImage(bitmap);
        graphics.CopyFromScreen(frame.Location, Point.Empty, frame.Size);
        bitmap.Save(file, ImageFormat.Png);
    }

    public static void CaptureSettledPopup(IntPtr hwnd, int pid, Rectangle item, string file)
    {
        using var sample = new Bitmap(3, 1);
        using var graphics = Graphics.FromImage(sample);
        var pixel = new Size(1, 1);
        var deadline = DateTime.UtcNow.AddSeconds(3);
        var previous = (0, 0, 0);
        int settled = 0;
        // The native menu bounds are available before DWM finishes its fade.
        // Wait until pixels across the rendered row hold steady.
        while (DateTime.UtcNow < deadline)
        {
            DwmFlush();
            int y = item.Top + item.Height / 2;
            graphics.CopyFromScreen(item.Left + 6, y, 0, 0, pixel);
            graphics.CopyFromScreen(item.Left + item.Width / 2, y, 1, 0, pixel);
            graphics.CopyFromScreen(item.Right - 6, y, 2, 0, pixel);
            var colors = (sample.GetPixel(0, 0).ToArgb(), sample.GetPixel(1, 0).ToArgb(), sample.GetPixel(2, 0).ToArgb());
            settled = colors == previous ? settled + 1 : 0;
            if (settled == 4)
            {
                var frame = Frame(hwnd);
                ForPopups(pid, (popup, menu) => {
                    if (GetWindowRect(popup, out NativeRect bounds))
                        frame = Rectangle.Union(frame, Rectangle.FromLTRB(bounds.Left, bounds.Top, bounds.Right, bounds.Bottom));
                    return true;
                });
                SaveFrame(Rectangle.Intersect(frame, new Rectangle(0, 0, GetSystemMetrics(0), GetSystemMetrics(1))), file);
                return;
            }
            previous = colors;
            Thread.Sleep(50);
        }
        throw new TimeoutException("The composed native popup never settled.");
    }
}
'@

[ArchiveMenuDesktop]::SetNativeScale()
$theme = $env:ARCFORGE_REPLAY_APPEARANCE
if ($theme -notin @('light', 'dark')) { throw 'Choose the light or dark replay appearance.' }
$env:ARCFORGE_PORTABLE_HOME = Join-Path $Output 'portable'
$null = New-Item -ItemType Directory -Path $env:ARCFORGE_PORTABLE_HOME
$settings = @{
    appearance = $theme
    window = @{ width = 900; height = 660 }
    pane_sizes = @{ favorites = 220; inspector = 360 }
}
$settings | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $env:ARCFORGE_PORTABLE_HOME 'settings.json')
$archives = @(1..12 | ForEach-Object {
    $name = 'Recent-{0:00}.zip' -f $_
    $path = Join-Path $Output $name
    Copy-Item -LiteralPath $env:ARCFORGE_MENU_FIXTURE -Destination $path
    $path
})
$fixtureHash = (Get-FileHash -LiteralPath $env:ARCFORGE_MENU_FIXTURE).Hash
$exportName = 'Recent-01 full archive listing.csv'
$exportStem = [IO.Path]::GetFileNameWithoutExtension($exportName)
$destination = Join-Path $Output $exportName
$report = [ordered]@{
    status = 'failed'; source = $env:SOURCE; os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    appearance = $theme; stage = 'launch'; steps = [ordered]@{}
}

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
    $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
}

function Read-Controls([IntPtr]$Window) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name }
}

function Wait-Archive([string]$Archive) {
    $archiveTitle = [IO.Path]::GetFileName($Archive)
    Wait-For "$archiveTitle loaded and focused" {
        $handle = [ArchiveMenuDesktop]::Find($process.Id, $archiveTitle)
        if ($handle -eq [IntPtr]::Zero) { return }
        if ($report.stage -eq 'launch' -and [ArchiveMenuDesktop]::GetForegroundWindow() -ne $handle) {
            $null = [ArchiveMenuDesktop]::SetForegroundWindow($handle)
        }
        if ([ArchiveMenuDesktop]::GetForegroundWindow() -eq $handle -and
            ((Find-Control $handle 'README.txt') -or (Find-Control $handle '5 visible rows · 14 archive entries'))) { $handle }
    }
}

function Wait-Dialog([string]$Title, [string]$Action) {
    Wait-For "the owned $Title dialog" {
        $dialog = [ArchiveMenuDesktop]::Find($process.Id, $Title)
        if ($dialog -ne [IntPtr]::Zero -and [ArchiveMenuDesktop]::GetForegroundWindow() -eq $dialog -and
            [ArchiveMenuDesktop]::IsOwnedFileDialog($dialog, $workspace) -and (Find-Control $dialog $Action)) {
            $dialog
        }
    }
}

function Read-Filename([IntPtr]$Dialog) {
    [ArchiveMenuDesktop]::Key($Dialog, 0x4e, 0x12)
    [ArchiveMenuDesktop]::Key($Dialog, 0x41, 0x11)
    Set-Clipboard -Value 'ArcForge synthetic filename control'
    [ArchiveMenuDesktop]::Key($Dialog, 0x43, 0x11)
    Get-Clipboard -Raw
}

function Open-ArchiveThroughPicker([string]$Archive) {
    [ArchiveMenuDesktop]::Key($workspace, 0x4f, 0x11)
    $dialog = Wait-Dialog 'Open archive' 'Open'
    [ArchiveMenuDesktop]::Key($dialog, 0x4e, 0x12)
    [ArchiveMenuDesktop]::Key($dialog, 0x41, 0x11)
    Set-Clipboard -Value $Archive
    [ArchiveMenuDesktop]::Key($dialog, 0x56, 0x11)
    if ((Read-Filename $dialog) -cne $Archive) { throw 'The chooser did not retain the fixture path.' }
    [ArchiveMenuDesktop]::Key($dialog, 0x0d, 0)
    if ((Wait-Archive $Archive) -ne $workspace) { throw 'Opening an archive changed the workspace window.' }
}

function Open-FileMenu {
    [ArchiveMenuDesktop]::Key($workspace, 0x46, 0x12)
    $null = Wait-For 'native File menu' { [ArchiveMenuDesktop]::PopupItem($process.Id, 'Open recent', $false) }
}

function Navigate-Menu([string]$Label, [int]$Direction = 0x28, [int]$Maximum = 35) {
    for ($index = 0; $index -le $Maximum; $index++) {
        $bounds = [ArchiveMenuDesktop]::PopupItem($process.Id, $Label, $true)
        if ($null -ne $bounds -and -not $bounds.IsEmpty) { return $bounds }
        if ($index -lt $Maximum) {
            [ArchiveMenuDesktop]::Key($workspace, $Direction, 0)
            Start-Sleep -Milliseconds 70
        }
    }
    throw "Could not reach $Label by keyboard. $([ArchiveMenuDesktop]::PopupLabels($process.Id))"
}

function Find-CsvMenu([switch]$CaptureFileAfterCancel) {
    Open-FileMenu
    $export = Navigate-Menu 'Export listing'
    if ($CaptureFileAfterCancel) {
        [ArchiveMenuDesktop]::CaptureSettledPopup($workspace, $process.Id, $export, (Join-Path $Output '05-file-after-cancel.png'))
    }
    [ArchiveMenuDesktop]::Key($workspace, 0x27, 0)
    $null = Wait-For 'the export scope menu' { [ArchiveMenuDesktop]::PopupItem($process.Id, 'Full archive', $false) }
    $null = Navigate-Menu 'Full archive' -Maximum 4
    [ArchiveMenuDesktop]::Key($workspace, 0x27, 0)
    $null = Wait-For 'the sibling Text format' { [ArchiveMenuDesktop]::PopupItem($process.Id, 'Text', $false) }
    Navigate-Menu 'CSV' -Maximum 4
}

$process = $null
$workspace = [IntPtr]::Zero
try {
    $process = Start-Process -FilePath $Application -ArgumentList ('"{0}"' -f $archives[0]) -PassThru
    $workspace = Wait-Archive $archives[0]
    [ArchiveMenuDesktop]::MoveWorkspaceIntoCaptureArea($workspace)
    $null = Wait-For 'the requested composed workspace appearance' {
        [ArchiveMenuDesktop]::FrameReady($workspace, $theme -eq 'dark')
    }
    $report.dpi = [ArchiveMenuDesktop]::GetDpiForWindow($workspace)
    $report.client_pixels = [ArchiveMenuDesktop]::ClientSize($workspace)

    $report.stage = 'seed recent archives'
    foreach ($archive in $archives[1..11]) { Open-ArchiveThroughPicker $archive }
    $report.steps.archives_opened_at_launch = 1
    $report.steps.archives_opened_through_owned_pickers = $archives.Count - 1

    $report.stage = 'compact toolbar'
    $initial = (Wait-For 'the accessible Name header before zoom' { Find-Control $workspace 'Name' }).Current.BoundingRectangle.Height
    if ($initial -le 0) { throw 'The original Name header was outside the capture area.' }
    $report.steps.initial_name_header_height = $initial
    $report.steps.zoom_input_count = 0
    $compact = $false
    for ($step = 0; $step -lt 24; $step++) {
        [ArchiveMenuDesktop]::Key($workspace, 0xbb, 0x11)
        $report.steps.zoom_input_count++
        Start-Sleep -Milliseconds 180
        $header = Find-Control $workspace 'Name'
        if ($header) {
            $height = $header.Current.BoundingRectangle.Height
            $report.steps.enlarged_name_header_height = $height
            if ($height -ge $initial * 1.8 -and (Find-Control $workspace 'More commands')) {
                $compact = $true
                break
            }
        }
    }
    if (-not $compact) { throw 'The enlarged Name header and compact command overflow did not appear.' }

    $report.stage = 'open oldest recent archive'
    Open-FileMenu
    $null = Navigate-Menu 'Open recent'
    [ArchiveMenuDesktop]::Key($workspace, 0x27, 0)
    $null = Wait-For 'the recent archive submenu' { [ArchiveMenuDesktop]::PopupItem($process.Id, 'Recent-12.zip', $false) }
    $report.steps.recent_menu = [ArchiveMenuDesktop]::PopupLabels($process.Id).Trim()
    $oldest = Navigate-Menu 'Recent-01.zip' -Direction 0x26 -Maximum 13
    [ArchiveMenuDesktop]::CaptureSettledPopup($workspace, $process.Id, $oldest, (Join-Path $Output '01-oldest-recent.png'))
    [ArchiveMenuDesktop]::Key($workspace, 0x0d, 0)
    if ((Wait-Archive $archives[0]) -ne $workspace) { throw 'The recent archive opened in a different window.' }
    $report.steps.reopened_oldest_in_same_window = $true

    $report.stage = 'cancel CSV export from keyboard'
    $csv = Find-CsvMenu
    [ArchiveMenuDesktop]::CaptureSettledPopup($workspace, $process.Id, $csv, (Join-Path $Output '02-export-formats.png'))
    [ArchiveMenuDesktop]::Key($workspace, 0x0d, 0)
    $saveDialog = Wait-Dialog 'full archive (CSV)' 'Save'
    $suggestion = Read-Filename $saveDialog
    if ($suggestion -cnotin @($exportName, $exportStem)) { throw "The native Save dialog proposed '$suggestion'." }
    $report.steps.native_displayed_file_name = $suggestion
    Start-Sleep -Milliseconds 350
    [ArchiveMenuDesktop]::Capture($saveDialog, (Join-Path $Output '03-native-save.png'))
    [ArchiveMenuDesktop]::Key($saveDialog, 0x1b, 0)
    $null = Wait-For 'archive focus after cancelling CSV export' { [ArchiveMenuDesktop]::GetForegroundWindow() -eq $workspace }
    $report.stage = 'reopen File immediately after the native Save dialog returns focus'
    $null = Find-CsvMenu -CaptureFileAfterCancel
    $report.steps.reopened_file_menu_before_waiting_for_export_cancellation = $true
    if (@(Get-ChildItem -LiteralPath $Output -Filter '*.csv').Count -ne 0) { throw 'Cancel wrote a CSV file.' }
    $report.steps.cancel_restored_focus_with_no_output = $true

    $report.stage = 'save CSV using pointer activation'
    [ArchiveMenuDesktop]::ClickHighlightedPopupItem($workspace, $process.Id, 'CSV')
    $saveDialog = Wait-Dialog 'full archive (CSV)' 'Save'
    if ((Read-Filename $saveDialog) -cne $suggestion) { throw 'Pointer activation proposed a different file name.' }
    [ArchiveMenuDesktop]::Key($saveDialog, 0x0d, 0)
    $report.steps.export_completion_status = Wait-For 'a completed CSV export and restored archive focus' {
        if ((Test-Path -LiteralPath $destination -PathType Leaf) -and [ArchiveMenuDesktop]::GetForegroundWindow() -eq $workspace) {
            Read-Controls $workspace | Where-Object { $_ -like 'Exported 14 records *' } | Select-Object -First 1
        }
    }
    foreach ($archive in $archives) {
        if ((Get-FileHash -LiteralPath $archive).Hash -cne $fixtureHash) { throw 'The replay changed an input archive.' }
    }
    $report.steps.original_archives_unchanged = $true
    $report.steps.saved_with_archive_focus = $true
    $report.steps.saved_file_name = [IO.Path]::GetFileName($destination)
    $null = Wait-For 'settled archive frame after saving' { [ArchiveMenuDesktop]::FrameReady($workspace, $theme -eq 'dark') }
    [ArchiveMenuDesktop]::Capture($workspace, (Join-Path $Output '04-export-completed.png'))
    $report.status = 'passed'
} catch {
    $report.error = $_.Exception.Message
    if ($process) {
        $report.windows_at_failure = [ArchiveMenuDesktop]::DescribeWindows($process.Id).Trim()
        $report.popup_labels_at_failure = [ArchiveMenuDesktop]::PopupLabels($process.Id)
        if ($workspace -eq [IntPtr]::Zero) { $workspace = [ArchiveMenuDesktop]::Find($process.Id, '') }
        if ($workspace -ne [IntPtr]::Zero) {
            try {
                $report.accessible_names_at_failure = @(Read-Controls $workspace | Where-Object { $_ } | Select-Object -First 100)
            } catch { }
        }
    }
    if ($workspace -ne [IntPtr]::Zero) {
        $active = [ArchiveMenuDesktop]::GetForegroundWindow()
        if ($active -eq $workspace -or [ArchiveMenuDesktop]::IsOwnedFileDialog($active, $workspace)) {
            try { [ArchiveMenuDesktop]::Capture($active, (Join-Path $Output '00-replay-failure.png')) } catch { }
        }
    }
    throw
} finally {
    $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
    if ($process -and -not $process.HasExited) { $process.Kill($true); $process.WaitForExit() }
}
