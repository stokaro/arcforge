# Observe grouped archive clipboard actions on an isolated Win32 desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][string]$Archive,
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
        if (shift)
        {
            keybd_event(0x10, 0, 0, UIntPtr.Zero);
            Thread.Sleep(100);
        }
        uint flags = key >= 0x25 && key <= 0x28 ? 1u : 0u;
        keybd_event((byte)key, 0, flags, UIntPtr.Zero);
        Thread.Sleep(shift ? 160 : 45);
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

    public static void ClickWorkspace(IntPtr owner, int x, int y)
    {
        Move(owner, x, y);
        if (GetForegroundWindow() != owner || WindowFromPoint(new NativePoint(x, y)) != owner)
            throw new InvalidOperationException("The app control is not under the pointer.");
        mouse_event(0x0002u, 0, 0, 0, UIntPtr.Zero);
        try { Thread.Sleep(35); }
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
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty, $Type)
        $condition = [System.Windows.Automation.AndCondition]::new(
            [System.Windows.Automation.Condition[]]@($condition, $typeCondition))
    }
    $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
}

function Read-Controls([IntPtr]$Window) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name }
}

function Open-EditMenu {
    [ArchiveMenuDesktop]::Key($workspace, 0x45, 0x12)
    $null = Wait-For 'native Edit menu' { [ArchiveMenuDesktop]::PopupItem($process.Id, 'Paste', $false) }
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


function Click-Control($Control) {
    $bounds = $Control.Current.BoundingRectangle
    if ($bounds.IsEmpty -or $bounds.Width -lt 2 -or $bounds.Height -lt 2) {
        throw "$($Control.Current.Name) has no visible hit target."
    }
    [ArchiveMenuDesktop]::ClickWorkspace($workspace, [int]($bounds.Left + $bounds.Width / 2),
        [int]($bounds.Top + $bounds.Height / 2))
}

[ArchiveMenuDesktop]::SetNativeScale()
$env:ARCFORGE_PORTABLE_HOME = Join-Path $Output 'portable'
$null = New-Item -ItemType Directory -Path $env:ARCFORGE_PORTABLE_HOME
$settings = @{ appearance = 'light'; window = @{ width = 900; height = 660 }
               pane_sizes = @{ favorites = 180; inspector = 300 } }
$settings | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $env:ARCFORGE_PORTABLE_HOME 'settings.json')
$name = [IO.Path]::GetFileName($Archive)
$fixtureHash = (Get-FileHash -LiteralPath $Archive).Hash
$report = [ordered]@{
    status = 'failed'; source = $env:SOURCE; os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    appearance = 'light'; archive = $name; fixture_sha256 = $fixtureHash; stage = 'launch'
    steps = [ordered]@{}
}
$process = $null
$workspace = [IntPtr]::Zero

$sources = @('Amber', 'Bravo')
$folder = 'Target'
$moved = @('Target/Amber', 'Target/Bravo')
$title = "$name - ArcForge"
$rowType = [System.Windows.Automation.ControlType]::DataItem
$toggleType = [System.Windows.Automation.TogglePattern]
$automation = [System.Windows.Automation.AutomationElement]
$moveCount = '2 pending renames or moves'
$copyCount = '2 pending copies'

function Check-Original {
    if ((Get-FileHash -LiteralPath $Archive).Hash -cne $fixtureHash) {
        throw 'The original ZIP changed.'
    }
}

function Workspace-Ready([string]$ExpectedTitle) {
    $root = $automation::FromHandle($workspace)
    [ArchiveMenuDesktop]::GetForegroundWindow() -eq $workspace -and $root.Current.Name -ceq $ExpectedTitle
}

function Archive-Row([string]$EntryName) {
    $root = $automation::FromHandle($workspace)
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        $automation::ControlTypeProperty, $rowType)
    $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition) | Where-Object {
        $_.Current.Name -ceq $EntryName -or $_.Current.Name.StartsWith("$EntryName, ")
    } | Select-Object -First 1
}

function Row-Selected([string]$EntryName) {
    $item = Archive-Row $EntryName
    $pattern = $null
    $item -and $item.TryGetCurrentPattern($toggleType::Pattern, [ref]$pattern) -and
        $pattern.Current.ToggleState -eq [System.Windows.Automation.ToggleState]::On
}

function Group-Selected {
    (Row-Selected $sources[0]) -and (Row-Selected $sources[1]) -and
        (Find-Control $workspace '2 selected')
}

function Prepare-Group([int]$ShortKey, [string]$Verb) {
    Click-Control (Wait-For 'the first source row' { Archive-Row $sources[0] })
    $null = Wait-For 'only the first source is selected' {
        (Row-Selected $sources[0]) -and -not (Row-Selected $sources[1])
    }
    [ArchiveMenuDesktop]::Key($workspace, 0x28, 0, $true)
    $null = Wait-For 'two selected archive rows' { Group-Selected }
    [ArchiveMenuDesktop]::Key($workspace, $ShortKey, 0x11)
    $null = Wait-For 'both archive paths on the system clipboard' {
        (Find-Control $workspace "$Verb 2 items. Select a folder and choose Paste to $(if ($Verb -eq 'Cut') {'move'} else {'copy'}) them.") -and
            (((Get-Clipboard -Raw) -split '\r?\n' | Sort-Object) -join '|') -ceq 'Amber|Bravo'
    }
    Check-Original
}

function Select-Destination {
    Click-Control (Wait-For 'the destination folder' { Archive-Row $folder })
    $null = Wait-For 'the selected destination folder' {
        (Find-Control $workspace '1 selected') -and (Row-Selected $folder) -and
            -not (Row-Selected $sources[0]) -and -not (Row-Selected $sources[1])
    }
}

function Original-Paths {
    (Archive-Row $sources[0]) -and (Archive-Row $sources[1])
}

function Moved-Paths {
    (Archive-Row $moved[0]) -and (Archive-Row $moved[1])
}

function No-Original-Paths {
    -not (Archive-Row $sources[0]) -and -not (Archive-Row $sources[1])
}

function No-Moved-Paths {
    -not (Archive-Row $moved[0]) -and -not (Archive-Row $moved[1])
}

function Search-Edit {
    $editable = [System.Windows.Automation.ControlType]::Edit
    $control = $automation::FocusedElement
    if ($control -and $control.Current.ProcessId -eq $process.Id -and
        $control.Current.ControlType -eq $editable -and $control.Current.HelpText -eq 'Search archive') {
        return $control
    }
}

try {
    $process = Start-Process -FilePath $Application -ArgumentList ('"{0}"' -f $Archive) -PassThru
    $workspace = Wait-For 'the foreground archive and both original rows' {
        $handle = [ArchiveMenuDesktop]::Find($process.Id, $name)
        if ($handle -eq [IntPtr]::Zero) { return }
        if ([ArchiveMenuDesktop]::GetForegroundWindow() -ne $handle) {
            $null = [ArchiveMenuDesktop]::SetForegroundWindow($handle)
        }
        if ([ArchiveMenuDesktop]::GetForegroundWindow() -eq $handle -and
            (Find-Control $handle $sources[0] $rowType) -and (Find-Control $handle $sources[1] $rowType)) { $handle }
    }
    [ArchiveMenuDesktop]::MoveWorkspaceIntoCaptureArea($workspace)
    $null = Wait-For 'a composed workspace image' { [ArchiveMenuDesktop]::FrameReady($workspace, $false) }
    $report.dpi = [ArchiveMenuDesktop]::GetDpiForWindow($workspace)
    $report.client_pixels = [ArchiveMenuDesktop]::ClientSize($workspace)
    $report.stage = 'search-focus'
    Prepare-Group 0x58 'Cut'
    [ArchiveMenuDesktop]::Key($workspace, 0x46, 0x11)
    $searchEdit = Wait-For 'the focused archive search editor' { Search-Edit }
    $expectedSearch = ((Get-Clipboard -Raw) -split '\r?\n') -join ' '
    [ArchiveMenuDesktop]::Key($workspace, 0x56, 0x11)
    $null = Wait-For 'the exact search value in the filtered but unstaged archive' {
        $pattern = $searchEdit.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
        $report.observed_search_text = $pattern.Current.Value
        ($pattern.Current.Value -ceq $expectedSearch) -and (Workspace-Ready $title) -and
            (Find-Control $workspace '0 visible rows · 3 archive entries · Search active') -and
            (Find-Control $workspace '2 selected') -and -not (Find-Control $workspace $moveCount)
    }
    [ArchiveMenuDesktop]::Capture($workspace, (Join-Path $Output '01-search-received-paste.png'))
    Click-Control (Find-Control $workspace 'Close search')
    $null = Wait-For 'archive rows return' { Original-Paths }
    $report.steps.paste_respected_text_focus = $true

    $report.stage = 'external-clipboard'
    Set-Clipboard -Value 'A different clipboard owner'
    $null = Wait-For 'external clipboard text' { (Get-Clipboard -Raw) -eq 'A different clipboard owner' }
    Select-Destination
    [ArchiveMenuDesktop]::Key($workspace, 0x56, 0x11)
    $null = Wait-For 'stale archive Paste rejected' {
        (Workspace-Ready $title) -and
            (Find-Control $workspace 'Clipboard changed. Cut or copy archive items to paste them.') -and
            (Original-Paths) -and -not (Find-Control $workspace $moveCount)
    }
    Check-Original
    [ArchiveMenuDesktop]::Capture($workspace, (Join-Path $Output '02-stale-paste-refused.png'))
    $report.steps.stale_paste_refused = $true

    $report.stage = 'group-move'
    Prepare-Group 0x58 'Cut'
    Select-Destination
    Open-EditMenu
    $paste = Navigate-Menu 'Paste'
    [ArchiveMenuDesktop]::CaptureSettledPopup($workspace, $process.Id, $paste, (Join-Path $Output '03-edit-paste.png'))
    [ArchiveMenuDesktop]::Key($workspace, 0x0d, 0)
    $null = Wait-For 'two staged moves' {
        (Workspace-Ready "*$title") -and (Find-Control $workspace $moveCount)
    }
    [ArchiveMenuDesktop]::Key($workspace, 0x31, 0x11)
    $null = Wait-For 'both moved full paths' { (Moved-Paths) -and (No-Original-Paths) }
    [ArchiveMenuDesktop]::Capture($workspace, (Join-Path $Output '04-group-moved.png'))
    [ArchiveMenuDesktop]::Key($workspace, 0x5a, 0x11)
    $null = Wait-For 'one Undo returns both original paths' {
        (Workspace-Ready $title) -and (Original-Paths) -and (No-Moved-Paths)
    }
    [ArchiveMenuDesktop]::Key($workspace, 0x59, 0x11)
    $null = Wait-For 'one Redo returns both moved paths' {
        (Workspace-Ready "*$title") -and (Moved-Paths) -and (No-Original-Paths) -and
            (Find-Control $workspace $moveCount)
    }
    [ArchiveMenuDesktop]::Key($workspace, 0x5a, 0x11)
    $null = Wait-For 'clean archive before copy' { (Workspace-Ready $title) -and (Original-Paths) }
    [ArchiveMenuDesktop]::Key($workspace, 0x32, 0x11)
    $null = Wait-For 'Outline folder and source rows' { (Archive-Row $folder) -and (Original-Paths) }
    $report.steps.group_move_undo_redo = $true

    $report.stage = 'group-copy'
    Prepare-Group 0x43 'Copied'
    Select-Destination
    [ArchiveMenuDesktop]::Key($workspace, 0x56, 0x11)
    $null = Wait-For 'two staged copies' {
        (Workspace-Ready "*$title") -and (Find-Control $workspace $copyCount)
    }
    [ArchiveMenuDesktop]::Key($workspace, 0x31, 0x11)
    $null = Wait-For 'both originals and both copied full paths' { (Original-Paths) -and (Moved-Paths) }
    [ArchiveMenuDesktop]::Capture($workspace, (Join-Path $Output '05-group-copied.png'))
    [ArchiveMenuDesktop]::Key($workspace, 0x5a, 0x11)
    $null = Wait-For 'one Undo removes both copies' {
        (Workspace-Ready $title) -and (Original-Paths) -and (No-Moved-Paths)
    }
    [ArchiveMenuDesktop]::Key($workspace, 0x59, 0x11)
    $null = Wait-For 'one Redo restores both copies' {
        (Workspace-Ready "*$title") -and (Original-Paths) -and (Moved-Paths) -and
            (Find-Control $workspace $copyCount)
    }
    [ArchiveMenuDesktop]::Key($workspace, 0x5a, 0x11)
    $null = Wait-For 'clean archive after the final Undo' {
        (Workspace-Ready $title) -and (Original-Paths) -and (No-Moved-Paths)
    }
    Check-Original
    [ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
    $report.steps.group_copy_undo_redo = $true
    $report.steps.source_unchanged = $true
    $report.stage = 'completed'
    $report.status = 'passed'
} catch {
    $report.error = $_.Exception.Message
    if ($process) {
        $report.windows_at_failure = [ArchiveMenuDesktop]::DescribeWindows($process.Id).Trim()
        $report.popup_labels_at_failure = [ArchiveMenuDesktop]::PopupLabels($process.Id)
    }
    if ($workspace -ne [IntPtr]::Zero) {
        $active = [ArchiveMenuDesktop]::GetForegroundWindow()
        if ($active -eq $workspace -or [ArchiveMenuDesktop]::IsOwnedFileDialog($active, $workspace)) {
            try {
                [ArchiveMenuDesktop]::Capture($active, (Join-Path $Output '00-replay-failure.png'))
                $report.active_controls = @(Read-Controls $active)
            } catch { }
        }
    }
    throw
} finally {
    $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
    if ($process -and -not $process.HasExited) { $process.Kill($true); $process.WaitForExit() }
}
