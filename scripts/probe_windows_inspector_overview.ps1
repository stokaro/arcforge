param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The workspace replay requires an isolated interactive GitHub-hosted desktop.'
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
    [Drawing.Bitmap].Assembly.Location
) + @(Get-ChildItem -LiteralPath ([IO.Path]::GetDirectoryName([Drawing.Bitmap].Assembly.Location)) `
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
using System.Threading;

public static class WorkspaceReplay
{
    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    struct MouseInput { public int X, Y; public uint Data, Flags, Time; public UIntPtr ExtraInfo; }
    [StructLayout(LayoutKind.Sequential)]
    struct KeyboardInput { public ushort Key, Scan; public uint Flags, Time; public UIntPtr ExtraInfo; }
    [StructLayout(LayoutKind.Explicit)]
    struct InputData
    {
        [FieldOffset(0)] public MouseInput Mouse;
        [FieldOffset(0)] public KeyboardInput Keyboard;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Input { public uint Type; public InputData Data; }

    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll", SetLastError = true)] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint count, ref Input input, int size);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, uint attribute, out NativeRect bounds, int size);
    [DllImport("dwmapi.dll")] static extern int DwmFlush();

    public static void SetNativeScale()
    {
        if (SetThreadDpiAwarenessContext(new IntPtr(-4)) == IntPtr.Zero)
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    public static void Resize(IntPtr window, int width, int height)
    {
        double scale = GetDpiForWindow(window) / 96.0;
        Rectangle display = Display();
        int fitWidth = Math.Min((int)Math.Round(width * scale), display.Width - 24);
        int fitHeight = Math.Min((int)Math.Round(height * scale), display.Height - 24);
        if (!SetWindowPos(window, IntPtr.Zero, display.Left + 12, display.Top + 12,
                fitWidth, fitHeight, 0x0014))
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    public static Rectangle Frame(IntPtr window)
    {
        int result = DwmGetWindowAttribute(window, 9, out NativeRect bounds, Marshal.SizeOf<NativeRect>());
        if (result != 0) Marshal.ThrowExceptionForHR(result);
        return Rectangle.FromLTRB(bounds.Left, bounds.Top, bounds.Right, bounds.Bottom);
    }

    public static void Move(int x, int y)
    {
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    public static void Scroll(IntPtr window, int delta)
    {
        Send(window, new Input { Type = 0, Data = new InputData {
            Mouse = new MouseInput { Data = unchecked((uint)delta), Flags = 0x0800 },
        }});
    }

    static void Send(IntPtr window, Input input)
    {
        IntPtr foreground = GetForegroundWindow();
        GetWindowThreadProcessId(window, out uint owner);
        GetWindowThreadProcessId(foreground, out uint active);
        if (owner == 0 || owner != active)
            throw new InvalidOperationException("ArcForge lost focus before the input event.");
        if (SendInput(1, ref input, Marshal.SizeOf<Input>()) != 1)
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SendInput failed.");
    }

    static void SendKey(IntPtr window, ushort code, uint flags)
    {
        Send(window, new Input { Type = 1, Data = new InputData {
            Keyboard = new KeyboardInput { Key = code, Flags = flags },
        }});
    }

    public static void Press(IntPtr window, ushort code, ushort modifier)
    {
        if (modifier != 0) SendKey(window, modifier, 0);
        try {
            SendKey(window, code, 0);
            Thread.Sleep(45);
            SendKey(window, code, 2);
        } finally {
            if (modifier != 0) SendKey(window, modifier, 2);
        }
    }

    public static Rectangle Display()
    {
        return new Rectangle(GetSystemMetrics(76), GetSystemMetrics(77),
            GetSystemMetrics(78), GetSystemMetrics(79));
    }

    public static void Capture(IntPtr window, string output)
    {
        Rectangle frame = Frame(window);
        Rectangle display = Display();
        if (GetForegroundWindow() != window)
            throw new InvalidOperationException("ArcForge is not in the foreground before capture.");
        if (frame.IsEmpty || !display.Contains(frame))
            throw new InvalidOperationException($"ArcForge frame {frame} is outside display {display}.");
        int syncResult = DwmFlush();
        if (syncResult != 0) Marshal.ThrowExceptionForHR(syncResult);
        using (var bitmap = new Bitmap(frame.Width, frame.Height))
        using (var graphics = Graphics.FromImage(bitmap))
        {
            graphics.CopyFromScreen(frame.Location, Point.Empty, frame.Size);
            if (GetForegroundWindow() != window || Frame(window) != frame)
                throw new InvalidOperationException("ArcForge lost its foreground frame during capture.");
            bitmap.Save(output, ImageFormat.Png);
        }
    }
}
'@

function Wait-For([string]$Name, [scriptblock]$Probe) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 12) {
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
    $property = [System.Windows.Automation.AutomationElement]::NameProperty
    $condition = [System.Windows.Automation.PropertyCondition]::new($property, $Name)
    foreach ($item in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
        try {
            $info = $item.Current
            $bounds = $info.BoundingRectangle
            if ($bounds -is [System.Windows.Rect] -and -not $bounds.IsEmpty -and -not $info.IsOffscreen) {
                return $item
            }
        } catch [System.Windows.Automation.ElementNotAvailableException] { }
    }
}

function Find-EntriesRow([IntPtr]$Window, [bool]$Stacked) {
    $label = Find-Control $Window 'Entries'
    $value = Find-Control $Window '3'
    if (-not $label -or -not $value) { return }
    $name = $label.Current.BoundingRectangle
    $count = $value.Current.BoundingRectangle
    if ($name -isnot [System.Windows.Rect] -or $count -isnot [System.Windows.Rect]) { return }
    $matches = if ($Stacked) {
        [Math]::Abs($name.Left - $count.Left) -lt 4 -and $name.Bottom -le $count.Top + 1
    } else {
        [Math]::Abs($name.Top - $count.Top) -lt 4 -and $name.Right -lt $count.Left
    }
    if ($matches) {
        return @{
            label = @($name.Left, $name.Top, $name.Width, $name.Height)
            value = @($count.Left, $count.Top, $count.Width, $count.Height)
        }
    }
}

function Reveal-Property([IntPtr]$Window, [string]$Name, [int]$MaximumOffset) {
    $frame = [WorkspaceReplay]::Frame($Window)
    [WorkspaceReplay]::Move($frame.Right - 105, $frame.Top + 544)
    for ($step = 0; $step -lt 12; $step++) {
        $delta = -60
        try {
            $item = Find-Control $Window $Name
            if ($item) {
                $bounds = $item.Current.BoundingRectangle
                if ($bounds -is [System.Windows.Rect]) {
                    $top = $bounds.Top - $frame.Top
                    if ($top -ge 400 -and $top -le $MaximumOffset) {
                        return @($bounds.Left, $bounds.Top, $bounds.Width, $bounds.Height)
                    }
                    if ($top -lt 400) { $delta = 60 }
                }
            }
        } catch [System.Windows.Automation.ElementNotAvailableException] { }
        [WorkspaceReplay]::Scroll($Window, $delta)
        Start-Sleep -Milliseconds 180
    }
    throw "Could not scroll $Name into the visible Inspector."
}

function Start-WorkspaceScene([string]$Appearance, $Case) {
    $folder = Join-Path $Output $Appearance
    $portable = Join-Path $folder 'settings'
    $null = New-Item -ItemType Directory -Path $portable -Force
    $settings = Join-Path $portable 'settings.json'
    @{ appearance = $Appearance; window = @{ width = 900; height = 660 }; pane_sizes = @{ favorites = 220; inspector = 360 } } |
        ConvertTo-Json | Set-Content -LiteralPath $settings
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $portable
    $start.ArgumentList.Add($env:ARCFORGE_INSPECTOR_FIXTURE)
    $before = (Get-FileHash -LiteralPath $env:ARCFORGE_INSPECTOR_FIXTURE).Hash
    $process = [Diagnostics.Process]::Start($start)
    $window = [IntPtr]::Zero
    try {
        $window = Wait-For 'foreground ArcForge' {
            $process.Refresh()
            $handle = $process.MainWindowHandle
            if ($handle -ne [IntPtr]::Zero -and $handle -eq [WorkspaceReplay]::GetForegroundWindow()) { $handle }
        }
        $Case.stage = 'initial geometry'
        [WorkspaceReplay]::Resize($window, 900, 660)
        $frame = [WorkspaceReplay]::Frame($window)
        $display = [WorkspaceReplay]::Display()
        $Case.frame = @($frame.Left, $frame.Top, $frame.Width, $frame.Height)
        $Case.display = @($display.Left, $display.Top, $display.Width, $display.Height)
        $Case.dpi = [WorkspaceReplay]::GetDpiForWindow($window)
        if ($Case.dpi -ne 120) { throw "ArcForge reported $($Case.dpi) DPI instead of 120." }
        $Case.stage = 'normal archive overview'
        $initial = Wait-For 'archive table header' { Find-Control $window 'Name' }
        $null = Wait-For 'archive overview before zoom' { Find-Control $window 'Archive info' }
        $Case.normal_entries_row = Wait-For 'side-by-side Entries and count' { Find-EntriesRow $window $false }
        $initialHeight = $initial.Current.BoundingRectangle.Height
        [WorkspaceReplay]::Capture($window, (Join-Path $folder '01-overview.png'))
        $Case.stage = 'compact archive overview'
        for ($step = 0; $step -lt 14; $step++) {
            [WorkspaceReplay]::Press($window, 0xBB, 0x11)
            Start-Sleep -Milliseconds 110
        }
        $header = Wait-For 'the zoomed archive heading' {
            $element = Find-Control $window 'Name'
            if ($element -and $element.Current.BoundingRectangle.Height / $initialHeight -gt 2.2) { $element }
        }
        $Case.header_height_ratio = $header.Current.BoundingRectangle.Height / $initialHeight
        $overview = Wait-For 'accessible archive overview after zoom' { Find-Control $window 'Archive info' }
        $bounds = $overview.Current.BoundingRectangle
        $Case.overview_bounds = @($bounds.Left, $bounds.Top, $bounds.Width, $bounds.Height)
        $Case.stacked_entries_row = Wait-For 'Entries above the count' { Find-EntriesRow $window $true }
        $Case.revealed_entries_label = Reveal-Property $window 'Entries' 522
        [WorkspaceReplay]::Capture($window, (Join-Path $folder '02-compact-overview.png'))
        $Case.revealed_compressed_label = Reveal-Property $window 'Compressed' 488
        [WorkspaceReplay]::Capture($window, (Join-Path $folder '03-compact-compressed.png'))
        [WorkspaceReplay]::Move($frame.Left + 40, $frame.Bottom - 15)
        $Case.stage = 'restore the original app zoom'
        for ($step = 0; $step -lt 14; $step++) {
            [WorkspaceReplay]::Press($window, 0xBD, 0x11)
            Start-Sleep -Milliseconds 110
        }
        $null = Wait-For 'restored standard table scale' {
            $element = Find-Control $window 'Name'
            if ($element -and [Math]::Abs($element.Current.BoundingRectangle.Height / $initialHeight - 1.0) -lt 0.1) { $element }
        }
        $Case.restored_entries_row = Wait-For 'restored side-by-side Entries and count' { Find-EntriesRow $window $false }
        [WorkspaceReplay]::Capture($window, (Join-Path $folder '04-restored-overview.png'))
        $Case.archive_unchanged = $before -eq (Get-FileHash -LiteralPath $env:ARCFORGE_INSPECTOR_FIXTURE).Hash
        if (-not $Case.archive_unchanged) { throw 'The ZIP fixture changed.' }
    } catch {
        if ($window -ne [IntPtr]::Zero -and [WorkspaceReplay]::GetForegroundWindow() -eq $window) {
            try {
                [WorkspaceReplay]::Capture($window, (Join-Path $folder '00-failure.png'))
            } catch {
                $Case.failure_capture_error = $_.Exception.Message
            }
        }
        throw
    } finally {
        if (-not $process.HasExited -and (-not $process.CloseMainWindow() -or -not $process.WaitForExit(3000))) {
            $process.Kill()
            $null = $process.WaitForExit(5000)
        }
        $process.Dispose()
    }
}

[WorkspaceReplay]::SetNativeScale()
$report = [ordered]@{
    source_commit = $env:SOURCE
    binary_sha256 = (Get-FileHash -LiteralPath $Application).Hash.ToLowerInvariant()
    os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    requested_outer_window = @(900, 660)
    requested_app_zoom = 2.4
    scenes = [ordered]@{}
}
$failed = $false
foreach ($appearance in @('light', 'dark')) {
    $scene = [ordered]@{ status = 'failed' }
    $report.scenes[$appearance] = $scene
    try {
        Start-WorkspaceScene $appearance $scene
        $scene.status = 'captured'
    } catch {
        $scene.error = $_.Exception.Message
        Write-Warning "${appearance}: $($scene.error)"
        $failed = $true
    }
}
$report | ConvertTo-Json -Depth 9 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
if ($failed) { throw 'One or more inspector scenes could not be verified.' }
