# Observe General Settings on an isolated Win32 desktop.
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

    public static void Scroll(IntPtr owner, int x, int y, int delta)
    {
        Move(owner, x, y);
        if (GetForegroundWindow() != owner || WindowFromPoint(new NativePoint(x, y)) != owner)
            throw new InvalidOperationException("The catalog is not under the pointer.");
        mouse_event(0x0800u, 0, 0, unchecked((uint)delta), UIntPtr.Zero);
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

function Visible-Control(
    [IntPtr]$Window,
    [string]$Name,
    [System.Windows.Automation.ControlType]$Type = $null
) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    $any = [System.Windows.Automation.Condition]::TrueCondition
    foreach ($candidate in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $any)) {
        $current = $candidate.Current
        if (($Name -eq '' -or ([string]$current.Name).TrimEnd('…') -eq $Name) -and
            (-not $Type -or $current.ControlType -eq $Type) -and
            -not $current.IsOffscreen -and $current.IsEnabled) {
            return $candidate
        }
    }
}

function Click-Visible([IntPtr]$Window, $Control) {
    $bounds = $Control.Current.BoundingRectangle
    if ($bounds.IsEmpty -or $bounds.Width -lt 2 -or $bounds.Height -lt 2) {
        throw "$($Control.Current.Name) has no visible hit target."
    }
    [ArchiveMenuDesktop]::ClickWorkspace($Window, [int]($bounds.Left + $bounds.Width / 2),
        [int]($bounds.Top + $bounds.Height / 2))
}

function Capture-Window([IntPtr]$Window, [string]$Name) {
    [ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
    [ArchiveMenuDesktop]::Capture($Window, (Join-Path $Output "$Name.png"))
}

[ArchiveMenuDesktop]::SetNativeScale()
$env:ARCFORGE_PORTABLE_HOME = Join-Path $Output 'portable'
$null = New-Item -ItemType Directory -Path $env:ARCFORGE_PORTABLE_HOME
$settingsFile = Join-Path $env:ARCFORGE_PORTABLE_HOME 'settings.json'
$settings = @{
    appearance = 'light'; folders_first = $true; window = @{ width = 900; height = 660 }
    settings_probe = @{ keep = $true }
}
$settings | ConvertTo-Json | Set-Content -LiteralPath $settingsFile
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
$button = [System.Windows.Automation.ControlType]::Button
$combo = [System.Windows.Automation.ControlType]::ComboBox
$row = [System.Windows.Automation.ControlType]::DataItem
$toggle = [System.Windows.Automation.TogglePattern]

function Await-Workspace {
    $null = Wait-For 'focus in the original archive' {
        ([ArchiveMenuDesktop]::GetForegroundWindow() -eq $workspace) -and
        (Visible-Control $workspace 'Guide.txt' $row)
    }
}

function Open-Settings {
    Await-Workspace
    [ArchiveMenuDesktop]::Key($workspace, 0xbc, 0x11)
    Wait-For 'focus in the separate General Settings window' {
        $handle = [ArchiveMenuDesktop]::Find($process.Id, 'ArcForge Settings')
        if ($handle -ne [IntPtr]::Zero -and $handle -ne $workspace -and
            [ArchiveMenuDesktop]::GetForegroundWindow() -eq $handle -and
            (Visible-Control $handle 'Archive filename fallback')) { $handle }
    }
}

function Show-FallbackOptions([IntPtr]$Window) {
    $picker = Wait-For 'the enabled filename combo box' { Visible-Control $Window '' $combo }
    Click-Visible $Window $picker
    $automatic = Wait-For 'the Automatic filename fallback option' {
        Visible-Control $Window 'Automatic (use filename evidence)'
    }
    $pattern = $automatic.GetCurrentPattern($toggle::Pattern)
    if ($pattern.Current.ToggleState -ne [System.Windows.Automation.ToggleState]::On) {
        throw 'Automatic is not the selected filename fallback.'
    }
    return $automatic
}

function Read-Settings {
    try { Get-Content -LiteralPath $settingsFile -Raw | ConvertFrom-Json -AsHashtable } catch { @{} }
}

function Kept-Settings {
    $saved = Read-Settings
    $saved['appearance'] -eq 'light' -and $saved['folders_first'] -and
        $saved['settings_probe'] -and $saved['settings_probe']['keep'] -eq $true
}

function Folder-Order([bool]$FolderFirst) {
    $folder = Visible-Control $workspace 'ZFolder' $row
    $guide = Visible-Control $workspace 'Guide.txt' $row
    if (-not $folder -or -not $guide) { return $false }
    $folderY = $folder.Current.BoundingRectangle.Top
    $guideY = $guide.Current.BoundingRectangle.Top
    $folderY -ne $guideY -and ($folderY -lt $guideY) -eq $FolderFirst
}

function Open-Reset([IntPtr]$SettingsWindow = [IntPtr]::Zero) {
    if ($SettingsWindow -eq [IntPtr]::Zero) { $SettingsWindow = Open-Settings }
    $reset = Wait-For 'the Reset Workspace Settings command' {
        Visible-Control $settingsWindow 'Reset Workspace Settings' $button
    }
    Click-Visible $settingsWindow $reset
    Wait-For 'the focused Task Dialog owned by the original archive' {
        $active = [ArchiveMenuDesktop]::GetForegroundWindow()
        if ($active -ne $workspace -and $active -ne [IntPtr]::Zero) {
            $owned = [ArchiveMenuDesktop]::IsOwnedFileDialog($active, $workspace)
            $instruction = Find-Control $active 'Reset ArcForge settings?'
            $action = Find-Control $active 'Reset Settings'
            $report.confirmation = @{
                owns_foreground_dialog = $owned
                instruction_exposed = [bool]$instruction
                reset_action_exposed = [bool]$action
            }
            if ($owned -and $instruction -and $action) { $active }
        }
    }
}

try {
    $process = Start-Process -FilePath $Application -ArgumentList ('"{0}"' -f $Archive) -PassThru
    $workspace = Wait-For 'the foreground archive and fixture' {
        $handle = [ArchiveMenuDesktop]::Find($process.Id, $name)
        if ($handle -eq [IntPtr]::Zero) { return }
        if ([ArchiveMenuDesktop]::GetForegroundWindow() -ne $handle) {
            $null = [ArchiveMenuDesktop]::SetForegroundWindow($handle)
        }
        if ([ArchiveMenuDesktop]::GetForegroundWindow() -eq $handle -and
            (Visible-Control $handle 'Guide.txt' $row)) { $handle }
    }
    [ArchiveMenuDesktop]::MoveWorkspaceIntoCaptureArea($workspace)
    $report.dpi = [ArchiveMenuDesktop]::GetDpiForWindow($workspace)
    $report.client_pixels = [ArchiveMenuDesktop]::ClientSize($workspace)
    $null = Wait-For 'the folders-first order and seeded settings' { (Folder-Order $true) -and (Kept-Settings) }

    $report.stage = 'filename-review'
    $settingsWindow = Open-Settings
    Capture-Window $settingsWindow '01-general'
    $null = Show-FallbackOptions $settingsWindow
    $encoding = Wait-For 'the CP850 encoding option' { Visible-Control $settingsWindow 'CP850 (DOS Latin-1)' }
    Click-Visible $settingsWindow $encoding
    $null = Wait-For 'the CP850 proposal in the archive review' {
        [ArchiveMenuDesktop]::GetForegroundWindow() -eq $workspace -and
            (Visible-Control $workspace 'Proposed: Legacy-Søren.txt') -and
            (Visible-Control $workspace 'Apply' $button)
    }
    Capture-Window $workspace '02-filename-review'
    Click-Visible $workspace (Visible-Control $workspace 'Cancel' $button)
    Await-Workspace
    $null = Wait-For 'the unchanged legacy row after Cancel' {
        (Visible-Control $workspace 'Legacy-S¢ren.txt' $row) -and
            -not (Visible-Control $workspace 'Legacy-Søren.txt' $row)
    }
    $settingsWindow = Open-Settings
    $automatic = Show-FallbackOptions $settingsWindow
    Click-Visible $settingsWindow $automatic
    $report.steps.filename_review_cancel_kept_choice = $true

    $null = Wait-For 'the fallback list to close while Settings keeps focus' {
        ([ArchiveMenuDesktop]::GetForegroundWindow() -eq $settingsWindow) -and
            -not (Visible-Control $settingsWindow 'Automatic (use filename evidence)')
    }

    $report.stage = 'reset-cancel'
    $alert = Open-Reset $settingsWindow
    Capture-Window $alert '04-reset-confirmation'
    [ArchiveMenuDesktop]::Key($alert, 0x1b, 0)
    Await-Workspace
    if (-not (Kept-Settings) -or -not (Folder-Order $true)) {
        throw 'Cancel changed the saved settings or the archive sort order.'
    }
    $report.steps.reset_cancel_kept_settings = $true

    $report.stage = 'reset-confirm'
    $alert = Open-Reset
    if ([ArchiveMenuDesktop]::GetForegroundWindow() -ne $alert -or
        -not [ArchiveMenuDesktop]::IsOwnedFileDialog($alert, $workspace) -or
        -not (Find-Control $alert 'Cancel')) {
        throw 'Reset must be confirmed in the original owned Task Dialog.'
    }
    # The native confirmation initially focuses Cancel. Shift+Tab moves to Reset.
    [ArchiveMenuDesktop]::Key($alert, 0x09, 0, $true)
    Capture-Window $alert '04b-reset-focused'
    [ArchiveMenuDesktop]::Key($alert, 0x0d, 0)
    Await-Workspace
    $null = Wait-For 'the default name order and preserved unknown setting after reset' {
        $saved = Read-Settings
        -not $saved.Contains('appearance') -and -not $saved.Contains('folders_first') -and
            $saved['settings_probe'] -and $saved['settings_probe']['keep'] -eq $true -and (Folder-Order $false)
    }
    Capture-Window $workspace '05-reset-confirmed'
    $report.stage = 'command-catalog'
    function Open-Catalog {
        $settingsWindow = Open-Settings
        $catalog = Wait-For 'the Settings command availability button' {
            Visible-Control $settingsWindow 'Command availability' $button
        }
        Click-Visible $settingsWindow $catalog
        Wait-For 'a separate focused Command Availability window' {
            $handle = [ArchiveMenuDesktop]::Find($process.Id, 'ArcForge Command Availability')
            if ($handle -ne [IntPtr]::Zero -and $handle -ne $workspace -and
                [ArchiveMenuDesktop]::GetForegroundWindow() -eq $handle -and
                (Visible-Control $handle 'GUI and CLI share this command catalogue.')) { $handle }
        }
    }

    $catalog = Open-Catalog
    $first = Wait-For 'the first command and its onscreen hit target' {
        Visible-Control $catalog 'version'
    }
    $point = $first.Current.BoundingRectangle
    Capture-Window $catalog '06-catalog-top'
    [ArchiveMenuDesktop]::Scroll($catalog, [int]($point.Left + $point.Width / 2),
        [int]($point.Top + $point.Height / 2), -3600)
    $null = Wait-For 'the final command description inside the scrolled native window' {
        $last = Visible-Control $catalog 'Compute or check SHA-256 of ZIP entry bytes in the CLI'
        if (-not $last) { return }
        $bounds = $last.Current.BoundingRectangle
        $frame = [ArchiveMenuDesktop]::Frame($catalog)
        $bounds.Width -gt 3 -and $bounds.Height -gt 3 -and
            $bounds.Left -ge $frame.Left -and $bounds.Right -le $frame.Right -and
            $bounds.Top -ge $frame.Top -and $bounds.Bottom -le $frame.Bottom
    }
    Capture-Window $catalog '07-catalog-bottom'
    [ArchiveMenuDesktop]::Key($catalog, 0x1b, 0)
    Await-Workspace
    $null = Wait-For 'Escape to close the catalog' {
        [ArchiveMenuDesktop]::Find($process.Id, 'ArcForge Command Availability') -eq [IntPtr]::Zero
    }

    $catalog = Open-Catalog
    [ArchiveMenuDesktop]::Key($catalog, 0x73, 0x12) # Alt+F4, close the system window.
    Await-Workspace
    $null = Wait-For 'the system close command to dismiss the catalog' {
        [ArchiveMenuDesktop]::Find($process.Id, 'ArcForge Command Availability') -eq [IntPtr]::Zero
    }
    $report.steps.command_catalog_available = $true
    $report.steps.catalog_scroll_and_focus_return = $true
    if ((Get-FileHash -LiteralPath $Archive).Hash -cne $fixtureHash) { throw 'The original ZIP changed.' }
    $report.steps.source_unchanged = $true
    $report.steps.reset_preserved_unknown_setting = $true
    $report.stage = 'completed'
    $report.status = 'passed'
} catch {
    $report.error = $_.Exception.Message
    $report.error_line = $_.InvocationInfo.ScriptLineNumber
    if ($process) { $report.windows_at_failure = [ArchiveMenuDesktop]::DescribeWindows($process.Id).Trim() }
    $active = [ArchiveMenuDesktop]::GetForegroundWindow()
    if ($active -ne [IntPtr]::Zero) {
        try {
            Capture-Window $active '00-replay-failure'
            $report.active_controls = @(Read-Controls $active)
        } catch { }
    }
    throw
} finally {
    $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
    if ($process -and -not $process.HasExited) { $process.Kill($true); $process.WaitForExit() }
}
