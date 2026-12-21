# Observe archive context menus and row dragging on an isolated Win32 desktop.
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
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder name, int capacity);
    [DllImport("user32.dll")] static extern bool GetMenuBarInfo(IntPtr hwnd, int objectId, int item, ref MenuBarInfo info);
    [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr menu);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)] static extern int GetMenuStringW(IntPtr menu, uint position, StringBuilder label, int size, uint flags);
    [DllImport("user32.dll")] static extern bool GetMenuItemRect(IntPtr hwnd, IntPtr menu, uint position, out NativeRect bounds);
    [DllImport("user32.dll")] static extern uint GetMenuState(IntPtr menu, uint position, uint flags);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out NativeRect bounds);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(NativePoint point);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetCursorPos(int x, int y);
    [StructLayout(LayoutKind.Sequential)]
    struct MouseInput { public int X, Y; public uint Data, Flags, Time; public UIntPtr ExtraInfo; }
    [StructLayout(LayoutKind.Sequential)]
    struct Input { public uint Type; public MouseInput Mouse; }
    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint count, ref Input input, int size);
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

    public static string Title(IntPtr hwnd)
    {
        var title = new StringBuilder(240);
        GetWindowText(hwnd, title, title.Capacity);
        return title.ToString();
    }

    public static IntPtr Find(int processId, string title)
    {
        IntPtr found = IntPtr.Zero;
        EnumWindows((hwnd, state) => {
            GetWindowThreadProcessId(hwnd, out uint pid);
            if (pid != processId || !IsWindowVisible(hwnd)) return true;
            if (Title(hwnd).IndexOf(title, StringComparison.Ordinal) < 0) return true;
            found = hwnd;
            return false;
        }, IntPtr.Zero);
        return found;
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

    public static int[] DisplaySize() => new[] { GetSystemMetrics(0), GetSystemMetrics(1) };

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

    public static void Move(IntPtr owner, int x, int y)
    {
        GetWindowThreadProcessId(owner, out uint ownerPid);
        GetWindowThreadProcessId(GetForegroundWindow(), out uint foregroundPid);
        if (ownerPid == 0 || foregroundPid != ownerPid)
            throw new InvalidOperationException("The menu owner lost focus.");
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error(), "SetCursorPos did not move the pointer.");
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
        Button(0x0002u);
        try { Thread.Sleep(45); }
        finally { Button(0x0004u); }
    }

    public static void Button(uint flags)
    {
        var input = new Input { Type = 0, Mouse = new MouseInput { Flags = flags } };
        if (SendInput(1, ref input, Marshal.SizeOf<Input>()) != 1)
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SendInput did not deliver the pointer button.");
    }

    public static void MoveOverProcess(int processId, int x, int y)
    {
        GetWindowThreadProcessId(WindowFromPoint(new NativePoint(x, y)), out uint hit);
        if (hit != processId)
            throw new InvalidOperationException("The drag source or destination is not under the pointer.");
        if (!SetCursorPos(x, y))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SetCursorPos did not move the pointer.");
    }

    public static void RequireWorkspaceHit(IntPtr owner, int x, int y)
    {
        if (GetForegroundWindow() != owner || WindowFromPoint(new NativePoint(x, y)) != owner)
            throw new InvalidOperationException("The archive workspace is no longer under the pointer.");
    }

    public static void ClickWorkspace(IntPtr owner, int x, int y)
    {
        Move(owner, x, y);
        if (GetForegroundWindow() != owner || WindowFromPoint(new NativePoint(x, y)) != owner)
            throw new InvalidOperationException("The app control is not under the pointer.");
        Button(0x0002u);
        try { Thread.Sleep(35); }
        finally { Button(0x0004u); }
    }

    public static void Capture(IntPtr hwnd, string file)
    {
        SaveFrame(Frame(hwnd), file);
    }

    public static void CaptureVisibleFrame(IntPtr hwnd, string file)
    {
        var screen = new Rectangle(0, 0, GetSystemMetrics(0), GetSystemMetrics(1));
        var visible = Rectangle.Intersect(Frame(hwnd), screen);
        if (visible.Width > 0 && visible.Height > 0) SaveFrame(visible, file);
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

# Hashing the ZIP while Save is replacing it can both break the observer
# and deny ArcForge the sharing mode it needs. Keep the handle and name
# fixed across the dirty -> clean title transition.
function Save-ArchiveDrop([IntPtr]$Window, [string]$Path, [string]$OriginalHash) {
    $title = [IO.Path]::GetFileName($Path) + ' - ArcForge'
    $null = Wait-For 'the staged archive title' {
        [ArchiveMenuDesktop]::Title($Window) -ceq "*$title"
    }
    [ArchiveMenuDesktop]::Key($Window, 0x53, 0x11)
    $null = Wait-For 'the saved archive title' {
        [ArchiveMenuDesktop]::Title($Window) -ceq $title
    }
    if ((Get-FileHash -LiteralPath $Path).Hash -ceq $OriginalHash) {
        throw 'Save finished without replacing the archive.'
    }
}

function Wait-DragLabel($Source, [string]$Status, [int]$SourceX, [int]$SourceY) {
    # Shown can arrive before the child handles movement. Keep moving one
    # pixel around its center until MouseMove confirms the hit. No button
    # is down here. The caller starts the OLE drag exactly once.
    $point = @{ offset = 1 }
    $null = Wait-For 'mouse movement on the file label' {
        if ($Source.HasExited) { throw 'The drag fixture exited before the mouse reached its label.' }
        if ('over-label' -cin (Get-Content -LiteralPath $Status)) { return $true }
        [ArchiveMenuDesktop]::MoveOverProcess($Source.Id, $SourceX + $point.offset, $SourceY)
        $point.offset = -$point.offset
    }
}

function Drop-ExternalFile([string]$Path, [string]$Name, [IntPtr]$Target, [int]$TargetProcess) {
    $status = Join-Path $Output "$Name-drag-source.log"
    # Windows PowerShell supplies the WinForms STA source as a separate
    # process on the inherited capture desktop. The shell clipboard is unused.
    $powershell = Join-Path $env:WINDIR 'System32/WindowsPowerShell/v1.0/powershell.exe'
    $start = [Diagnostics.ProcessStartInfo]::new($powershell)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardError = $true
    foreach ($argument in @('-NoProfile', '-NonInteractive', '-STA', '-File',
            (Join-Path $PSScriptRoot 'windows_file_drag_fixture.ps1'),
            '-Source', $Path, '-StatusFile', $status)) {
        $start.ArgumentList.Add($argument)
    }
    $source = [Diagnostics.Process]::Start($start)
    try {
        $form = Wait-For 'the external WinForms drag fixture' {
            if ($source.HasExited) { throw "The drag fixture exited before showing its window. $($source.StandardError.ReadToEnd())" }
            $handle = [ArchiveMenuDesktop]::Find($source.Id, 'ArcForge file drag fixture')
            if ($handle -ne [IntPtr]::Zero -and (Test-Path -LiteralPath $status) -and
                'shown' -cin (Get-Content -LiteralPath $status)) { $handle }
        }
        $from = [ArchiveMenuDesktop]::Frame($form)
        $to = [ArchiveMenuDesktop]::Frame($Target)
        $sourceX = $from.Left + [int]($from.Width / 2)
        $sourceY = $from.Top + [int]($from.Height * 0.7)
        Wait-DragLabel $source $status $sourceX $sourceY
        [ArchiveMenuDesktop]::MoveOverProcess($source.Id, $sourceX, $sourceY)
        [ArchiveMenuDesktop]::Button(0x0002)
        try {
            $null = Wait-For 'the Windows file drag to begin' {
                (Test-Path -LiteralPath $status) -and ('began' -in (Get-Content -LiteralPath $status))
            }
            $x = $to.Left + [int]($to.Width * 0.65)
            $y = $to.Top + [int]($to.Height * 0.55)
            [ArchiveMenuDesktop]::MoveOverProcess($TargetProcess, $x, $y)
            $null = Wait-For 'ArcForge to accept the file with Copy' {
                'accepted-copy' -in (Get-Content -LiteralPath $status)
            }
            [ArchiveMenuDesktop]::MoveOverProcess($TargetProcess, $x, $y)
        } finally {
            [ArchiveMenuDesktop]::Button(0x0004)
        }
        if (-not $source.WaitForExit(5000) -or $source.ExitCode -ne 0 -or
            'ended-copy' -cnotin (Get-Content -LiteralPath $status)) {
            throw 'The Windows drag source did not finish with Copy.'
        }
    } finally {
        if (-not $source.HasExited) {
            $source.Kill()
            if (-not $source.WaitForExit(5000)) { throw 'The verification drag source did not exit.' }
        }
        $source.Dispose()
    }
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

[ArchiveMenuDesktop]::SetNativeScale()
$portableHome = Join-Path $Output 'portable'
$null = New-Item -ItemType Directory -Path $portableHome
# The runner's shared temporary folder can contain a previous ArcForge
# session. Its recovery sheet takes focus even after the archive loads.
$privateTemp = Join-Path ([IO.Path]::GetTempPath()) "arcforge-pointer-$([guid]::NewGuid().ToString('N'))"
$null = New-Item -ItemType Directory -Path $privateTemp
# Keep the fixture within the same hosted work area as the native marquee.
$settings = @{ appearance = 'light'; window = @{ width = 880; height = 540 }
               pane_sizes = @{ favorites = 180; inspector = 300 } }
$settings | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $portableHome 'settings.json')
$name = [IO.Path]::GetFileName($Archive)
$initialHash = (Get-FileHash -LiteralPath $Archive).Hash
$report = [ordered]@{
    status = 'failed'; source = $env:SOURCE; os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    input = 'WinForms OLE file drag, SetCursorPos, SendInput pointer buttons, and Win32 keyboard events'
    appearance = 'light'; archive = $name; stage = 'launch'; steps = [ordered]@{}
}
$process = $null
$workspace = [IntPtr]::Zero
$automation = [System.Windows.Automation.AutomationElement]
# Archive rows are list items in the List view and tree items in the Outline (#688).
$rowTypes = [System.Windows.Automation.OrCondition]::new([System.Windows.Automation.Condition[]]@(
    foreach ($type in 'ListItem', 'TreeItem', 'DataItem') {
        [System.Windows.Automation.PropertyCondition]::new(
            $automation::ControlTypeProperty, [System.Windows.Automation.ControlType]::$type)
    }))
$contentsName = [System.Windows.Automation.PropertyCondition]::new($automation::NameProperty, 'Archive contents')
$alpha = 'Alpha.txt'
$beta = 'Beta.txt'
$folder = 'Docs'
$previewTitle = "$beta $([char]0x2014) Preview"
$previewCommand = 'Preview'
$staged = '1 pending rename or move'
$rightUp = 0x0010
$leftUp = 0x0004

function Archive-Row([IntPtr]$Window, [string]$EntryName) {
    # The element that takes the focus also holds the rows (#703). A second
    # element of that name would hide them from a client that asks by name.
    $named = $automation::FromHandle($Window).FindAll([System.Windows.Automation.TreeScope]::Descendants, $contentsName)
    if ($named.Count -gt 1) { throw "$($named.Count) elements are named 'Archive contents'." }
    if ($named.Count -eq 0) { return $null }
    $named[0].FindAll([System.Windows.Automation.TreeScope]::Descendants, $rowTypes) | Where-Object {
        $_.Current.Name -ceq $EntryName -or $_.Current.Name.StartsWith("$EntryName, ", [StringComparison]::Ordinal)
    } | Select-Object -First 1
}

function Row-Selected([string]$EntryName) {
    $item = Archive-Row $workspace $EntryName
    $pattern = $null
    $item -and $item.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pattern) -and
        $pattern.Current.IsSelected
}

function Point-InRow([string]$EntryName) {
    $item = Wait-For "the $EntryName archive row" { Archive-Row $workspace $EntryName }
    $bounds = $item.Current.BoundingRectangle
    if ($bounds.IsEmpty -or $bounds.Width -lt 30 -or $bounds.Height -lt 8) {
        throw "The row for $EntryName is outside the visible workspace."
    }
    [Drawing.Point]::new([int]($bounds.Left + [Math]::Min(66, $bounds.Width / 2)),
        [int]($bounds.Top + $bounds.Height / 2))
}

function Open-ArchiveMenu([Drawing.Point]$Point, [switch]$VerifyRelease) {
    [ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
    [ArchiveMenuDesktop]::Move($workspace, $Point.X, $Point.Y)
    [ArchiveMenuDesktop]::RequireWorkspaceHit($workspace, $Point.X, $Point.Y)
    [ArchiveMenuDesktop]::Button(0x0008)
    try {
        if ($VerifyRelease) {
            for ($sample = 0; $sample -lt 4; $sample++) {
                Start-Sleep -Milliseconds 60
                if ([ArchiveMenuDesktop]::PopupItem($process.Id, $previewCommand, $false)) {
                    throw 'The Windows menu became visible before the secondary button was released.'
                }
            }
        } else {
            Start-Sleep -Milliseconds 50
        }
    } finally {
        [ArchiveMenuDesktop]::Button($rightUp)
    }
    Wait-For 'the native popup containing Preview after release' {
        [ArchiveMenuDesktop]::PopupItem($process.Id, $previewCommand, $false)
    }
}

try {
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.WorkingDirectory = $Output
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $portableHome
    $start.Environment['TMP'] = $privateTemp
    $start.Environment['TEMP'] = $privateTemp
    $process = [Diagnostics.Process]::Start($start)
    $report.private_temporary_directory = $true
    $workspace = Wait-For 'the empty ArcForge workspace' {
        $handle = [ArchiveMenuDesktop]::Find($process.Id, 'ArcForge')
        if ($handle -ne [IntPtr]::Zero) { $handle }
    }
    [ArchiveMenuDesktop]::MoveWorkspaceIntoCaptureArea($workspace)
    $report.stage = 'external-archive-drop'
    Drop-ExternalFile $Archive 'zip' $workspace $process.Id
    $opened = Wait-For 'the foreground dropped archive and both original rows' {
        $handle = [ArchiveMenuDesktop]::Find($process.Id, $name)
        if ($handle -eq [IntPtr]::Zero) { return }
        if ([ArchiveMenuDesktop]::GetForegroundWindow() -ne $handle) {
            $null = [ArchiveMenuDesktop]::SetForegroundWindow($handle)
        }
        if ([ArchiveMenuDesktop]::GetForegroundWindow() -eq $handle -and
            (Archive-Row $handle $alpha) -and (Archive-Row $handle $beta)) { $handle }
    }
    if ($opened -ne $workspace -or (Get-FileHash -LiteralPath $Archive).Hash -cne $initialHash) {
        throw 'Dropping the ZIP changed the workspace or the source archive.'
    }
    $report.steps.native_zip_drop_opened_in_same_workspace = $true
    $report.stage = 'composition'
    $report.dpi = [ArchiveMenuDesktop]::GetDpiForWindow($workspace)
    $report.client_pixels = [ArchiveMenuDesktop]::ClientSize($workspace)
    $report.display_pixels = [ArchiveMenuDesktop]::DisplaySize()
    $null = Wait-For 'a composed workspace image' { [ArchiveMenuDesktop]::FrameReady($workspace, $false) }

    $report.stage = 'secondary-release'
    $first = Point-InRow $alpha
    [ArchiveMenuDesktop]::ClickWorkspace($workspace, $first.X, $first.Y)
    $null = Wait-For 'initial selection of Alpha only' { (Row-Selected $alpha) -and -not (Row-Selected $beta) }
    $menuItem = Open-ArchiveMenu (Point-InRow $beta) -VerifyRelease
    $report.steps.native_menu_opened_on_release = $true
    [ArchiveMenuDesktop]::Move($workspace, $menuItem.Left + [int]($menuItem.Width / 2),
        $menuItem.Top + [int]($menuItem.Height / 2))
    $highlighted = Wait-For 'the pointer highlights Preview' {
        [ArchiveMenuDesktop]::PopupItem($process.Id, $previewCommand, $true)
    }
    [ArchiveMenuDesktop]::CaptureSettledPopup($workspace, $process.Id, $highlighted, (Join-Path $Output '01-native-context-menu.png'))
    [ArchiveMenuDesktop]::ClickHighlightedPopupItem($workspace, $process.Id, $previewCommand)

    $report.stage = 'preview'
    $preview = Wait-For 'the separate foreground Preview of Beta' {
        $handle = [ArchiveMenuDesktop]::Find($process.Id, $previewTitle)
        if ($handle -ne [IntPtr]::Zero -and $handle -ne $workspace -and
            [ArchiveMenuDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    [ArchiveMenuDesktop]::Capture($preview, (Join-Path $Output '02-detached-preview.png'))
    $report.steps.target_preview_opened = $true
    [ArchiveMenuDesktop]::Key($preview, 0x1B, 0)
    $null = Wait-For 'closed Preview and Beta selected in the foreground archive' {
        [ArchiveMenuDesktop]::Find($process.Id, $previewTitle) -eq [IntPtr]::Zero -and
            [ArchiveMenuDesktop]::GetForegroundWindow() -eq $workspace -and
            (Row-Selected $beta) -and -not (Row-Selected $alpha)
    }
    $report.steps.clicked_row_replaced_selection = $true

    $report.stage = 'dismiss-and-click'
    $null = Open-ArchiveMenu (Point-InRow $beta)
    [ArchiveMenuDesktop]::Key($workspace, 0x1B, 0)
    $null = Wait-For 'menu closes with the archive restored' {
        -not [ArchiveMenuDesktop]::PopupItem($process.Id, $previewCommand, $false) -and
            [ArchiveMenuDesktop]::GetForegroundWindow() -eq $workspace -and (Row-Selected $beta)
    }
    $start = Point-InRow $alpha
    [ArchiveMenuDesktop]::ClickWorkspace($workspace, $start.X, $start.Y)
    $null = Wait-For 'the first primary click selects Alpha' { (Row-Selected $alpha) -and -not (Row-Selected $beta) }
    $report.steps.primary_click_after_escape = $true

    $report.stage = 'drag-and-check-original'
    $end = Point-InRow $folder
    [ArchiveMenuDesktop]::Move($workspace, $start.X, $start.Y)
    [ArchiveMenuDesktop]::RequireWorkspaceHit($workspace, $start.X, $start.Y)
    [ArchiveMenuDesktop]::RequireWorkspaceHit($workspace, $end.X, $end.Y)
    [ArchiveMenuDesktop]::Button(0x0002)
    try {
        Start-Sleep -Milliseconds 100
        for ($step = 1; $step -le 12; $step++) {
            [ArchiveMenuDesktop]::Move($workspace, [int]($start.X + ($end.X - $start.X) * $step / 12),
                [int]($start.Y + ($end.Y - $start.Y) * $step / 12))
        }
        [ArchiveMenuDesktop]::RequireWorkspaceHit($workspace, $end.X, $end.Y)
    } finally {
        [ArchiveMenuDesktop]::Button($leftUp)
    }
    $null = Wait-For 'one staged archive move' { Find-Control $workspace $staged }
    [ArchiveMenuDesktop]::Key($workspace, 0x31, 0x11)
    $null = Wait-For 'the moved entry with its full path' {
        (Archive-Row $workspace "Docs/$alpha") -and -not (Archive-Row $workspace $alpha)
    }
    [ArchiveMenuDesktop]::Capture($workspace, (Join-Path $Output '03-staged-drag-move.png'))
    if ((Get-FileHash -LiteralPath $Archive).Hash -cne $initialHash) {
        throw 'The original ZIP changed during the native pointer replay.'
    }
    $report.steps.staged_path = "Docs/$alpha"
    $report.steps.source_unchanged_during_pointer_replay = $true

    $report.stage = 'external-add-drop'
    [ArchiveMenuDesktop]::Key($workspace, 0x5A, 0x11)
    $null = Wait-For 'Undo to restore the original entry path' {
        (Archive-Row $workspace $alpha) -and -not (Archive-Row $workspace "Docs/$alpha")
    }
    $incoming = Join-Path $Output 'Agenda 日本語.txt'
    [IO.File]::WriteAllText($incoming, "Dropped from a native Windows source.`n")
    $originalIncoming = (Get-FileHash -LiteralPath $incoming).Hash
    Drop-ExternalFile $incoming 'text' $workspace $process.Id
    $dialog = & ([Environment]::ProcessPath) -NoProfile -File "$PSScriptRoot/capture_windows_dialog.ps1" `
        -AppProcessId $process.Id -ExpectedOwner $workspace.ToInt64() -Title 'ArcForge' -Kind 'message-box' `
        -Buttons 'Stage Changes|Cancel' -StageChanges -Output (Join-Path $Output '04-native-drop-add-review.png') |
        ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or -not $dialog.ownership_verified) {
        throw 'The dropped file did not reach the owned native Add review.'
    }
    $report.steps.add_review = $dialog
    $null = Wait-For 'the added file staged in the archive' {
        Archive-Row $workspace ([IO.Path]::GetFileName($incoming))
    }
    if ((Get-FileHash -LiteralPath $Archive).Hash -cne $initialHash) {
        throw 'Dropping and staging an input published the ZIP before Save.'
    }
    $report.steps.open_and_stage_kept_original_zip = $true

    $report.stage = 'validate-saved-drop'
    Save-ArchiveDrop $workspace $Archive $initialHash
    $report.steps.saved_title_and_changed_digest = $true
    & python "$PSScriptRoot/generate_archive_pointer_fixture.py" $Archive --verify-added $incoming
    if ($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $incoming).Hash -cne $originalIncoming) {
        throw 'The independently examined ZIP or dropped input did not match.'
    }
    $report.steps.copy_kept_dropped_file = $true
    $report.steps.saved_payloads_verified_with = 'Python zipfile'
    $report.status = 'passed'
} catch {
    $failure = $_.Exception.GetBaseException()
    if ($failure -is [ComponentModel.Win32Exception] -and
        $failure.Message -match '^(SendInput did not deliver the pointer button|SetCursorPos did not move the pointer)') {
        $report.status = 'blocked'
    }
    $report.reason = $failure.Message
    if ($workspace -ne [IntPtr]::Zero -and $report.stage -eq 'composition') {
        try {
            $frame = [ArchiveMenuDesktop]::Frame($workspace)
            $report.workspace_bounds = @($frame.Left, $frame.Top, $frame.Right, $frame.Bottom)
            $report.workspace_foreground = [ArchiveMenuDesktop]::GetForegroundWindow() -eq $workspace
            [ArchiveMenuDesktop]::CaptureVisibleFrame($workspace, (Join-Path $Output '00-composition-failure.png'))
        } catch {
            $report.composition_capture_error = $_.Exception.Message
        }
    }
    throw
} finally {
    try {
        if ($process) {
            if (-not $process.HasExited) {
                $process.Kill()
                if (-not $process.WaitForExit(5000)) { throw 'The verification app did not exit.' }
            }
            $process.Dispose()
        }
        Remove-Item -LiteralPath $privateTemp -Recurse -Force
    } finally {
        $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
    }
}
