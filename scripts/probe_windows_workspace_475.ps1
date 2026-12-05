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
        if (!SetWindowPos(window, IntPtr.Zero, 12, 12,
                (int)Math.Round(width * scale), (int)Math.Round(height * scale), 0x0014))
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

    static void Send(IntPtr window, Input input)
    {
        if (GetForegroundWindow() != window)
            throw new InvalidOperationException("ArcForge lost focus before the input event.");
        if (SendInput(1, ref input, Marshal.SizeOf<Input>()) != 1)
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SendInput failed.");
    }

    public static void ControlShortcut(IntPtr window, ushort code)
    {
        var control = new Input { Type = 1, Data = new InputData {
            Keyboard = new KeyboardInput { Key = 0x11 },
        }};
        Send(window, control);
        try {
            var key = new Input { Type = 1, Data = new InputData {
                Keyboard = new KeyboardInput { Key = code },
            }};
            Send(window, key);
            Thread.Sleep(45);
            key.Data.Keyboard.Flags = 2;
            Send(window, key);
        } finally {
            control.Data.Keyboard.Flags = 2;
            Send(window, control);
        }
    }

    public static void Capture(IntPtr window, string output)
    {
        Rectangle frame = Frame(window);
        var display = new Rectangle(GetSystemMetrics(76), GetSystemMetrics(77), GetSystemMetrics(78), GetSystemMetrics(79));
        if (GetForegroundWindow() != window || frame.IsEmpty || !display.Contains(frame) || DwmFlush() != 0)
            throw new InvalidOperationException("The whole foreground ArcForge frame is unavailable.");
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

function Read-VisibleControls([IntPtr]$Window) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    $frame = [WorkspaceReplay]::Frame($Window)
    foreach ($item in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                                   [System.Windows.Automation.Condition]::TrueCondition)) {
        $info = $item.Current
        $bounds = $info.BoundingRectangle
        if ($info.Name -and -not $info.IsOffscreen -and -not $bounds.IsEmpty -and
            $bounds.Left -ge ($frame.Left - 2) -and $bounds.Top -ge ($frame.Top - 2) -and $bounds.Left -lt $frame.Right) {
            [pscustomobject]@{
                name = $info.Name; key = ($info.Name.ToLowerInvariant() -replace '[^a-z0-9]', '')
                x = ($bounds.Left + $bounds.Width / 2 - $frame.Left) / $frame.Width
                y = ($bounds.Top + $bounds.Height / 2 - $frame.Top) / $frame.Height
                row = $info.ControlType -eq [System.Windows.Automation.ControlType]::DataItem
                enabled = $info.IsEnabled
                focusable = $info.IsKeyboardFocusable
                role = $info.ControlType.ProgrammaticName
                left = $bounds.Left - $frame.Left; top = $bounds.Top - $frame.Top
                right = $bounds.Right - $frame.Left; bottom = $bounds.Bottom - $frame.Top
                width = $bounds.Width; height = $bounds.Height
            }
        }
    }
}

function Measure-Workspace([IntPtr]$Window) {
    $controls = @(Read-VisibleControls $Window)
    $search = $controls | Where-Object { $_.key -eq 'searchfiles' -and $_.x -lt 0.3 } | Select-Object -First 1
    $version = $controls | Where-Object { $_.key -match '^arcforge010' -and $_.y -gt 0.86 } | Select-Object -First 1
    if ($search -and $version) {
        $central = @($controls | Where-Object { $_.x -gt 0.25 -and $_.x -lt 0.75 })
        @{
            search = $search
            footer = $version
            hint = $central | Where-Object { $_.key -eq 'dropanarchiveheretoopen' } | Select-Object -First 1
            open = $central | Where-Object { $_.key -eq 'openarchive' -and $_.role -eq 'ControlType.Button' } | Select-Object -First 1
            create = $central | Where-Object { $_.key -eq 'newarchive' -and $_.role -eq 'ControlType.Button' } | Select-Object -First 1
        }
    }
}

function Test-StartupBounds($Layout, [Drawing.Rectangle]$Frame) {
    $hint = $Layout.hint
    $open = $Layout.open
    $create = $Layout.create
    if (-not ($hint -and $open -and $create)) { return $false }
    foreach ($control in @($hint, $open, $create)) {
        if ($control.left -lt 0 -or $control.right -gt $Frame.Width -or
            $control.top -lt ($Frame.Height * 0.2) -or $control.bottom -gt $Layout.footer.top) {
            return $false
        }
    }
    return ($hint.bottom -le $open.top -and $open.bottom -le $create.top -and
        $open.enabled -and $open.focusable -and $create.enabled -and $create.focusable)
}

function Start-WorkspaceScene([string]$Appearance, $Case) {
    $folder = Join-Path $Output $Appearance
    $portable = Join-Path $folder 'settings'
    $null = New-Item -ItemType Directory -Path $portable -Force
    [ordered]@{
        appearance = $Appearance
        window = @{ width = 900; height = 660 }
        pane_sizes = @{ favorites = 220; inspector = 360 }
    } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $portable 'settings.json')
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $portable
    $process = [Diagnostics.Process]::Start($start)
    $window = [IntPtr]::Zero
    try {
        $window = Wait-For 'the foreground ArcForge window' {
            $process.Refresh()
            $handle = $process.MainWindowHandle
            if ($handle -ne [IntPtr]::Zero -and $handle -eq [WorkspaceReplay]::GetForegroundWindow()) {
                $handle
            }
        }
        [WorkspaceReplay]::Resize($window, 900, 660)
        [WorkspaceReplay]::Move(2, 2)
        $Case.dpi = [WorkspaceReplay]::GetDpiForWindow($window)
        if ($Case.dpi -ne [int]$env:ARCFORGE_PROBE_DPI) {
            throw "ArcForge reported $($Case.dpi) DPI rather than the requested $env:ARCFORGE_PROBE_DPI."
        }
        $before = Wait-For 'the normal startup layout' {
            $layout = Measure-Workspace $window
            if ($layout -and (Test-StartupBounds $layout ([WorkspaceReplay]::Frame($window)))) { $layout }
        }
        $Case.before = $before
        [WorkspaceReplay]::Capture($window, (Join-Path $folder '01-default-zoom.png'))
        for ($step = 0; $step -lt 14; $step++) {
            [WorkspaceReplay]::ControlShortcut($window, 0xBB)
            Start-Sleep -Milliseconds 110
        }
        $after = Wait-For '2.4× app zoom and the status footer' {
            $layout = Measure-Workspace $window
            if ($layout -and [Math]::Abs($layout.search.height / $before.search.height - 2.4) -lt 0.25) { $layout }
        }
        if ($env:ARCFORGE_PROBE_CASE -eq 'candidate') {
            $after = Wait-For 'both fully visible compact startup buttons' {
                $layout = Measure-Workspace $window
                if ($layout -and (Test-StartupBounds $layout ([WorkspaceReplay]::Frame($window)))) { $layout }
            }
        }
        $frame = [WorkspaceReplay]::Frame($window)
        $Case.pixel_dimensions = @($frame.Width, $frame.Height)
        $Case.after = $after
        $Case.search_height_ratio = [Math]::Round($after.search.height / $before.search.height, 3)
        $Case.startup_controls_fit = Test-StartupBounds $after $frame
        [WorkspaceReplay]::Capture($window, (Join-Path $folder '02-compact-startup.png'))
    } catch {
        if ($window -ne [IntPtr]::Zero -and [WorkspaceReplay]::GetForegroundWindow() -eq $window) {
            $Case.observed = Measure-Workspace $window
            [WorkspaceReplay]::Capture($window, (Join-Path $folder '00-failure.png'))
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
    build_case = $env:ARCFORGE_PROBE_CASE
    os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    requested_outer_window = @(900, 660)
    requested_app_zoom = 2.4
    capture = 'Composed ArcForge window via DWM frame and Desktop CopyFromScreen'
    scenes = [ordered]@{}
}
$failed = $false
foreach ($appearance in @('light', 'dark')) {
    $case = [ordered]@{ status = 'failed' }
    $report.scenes[$appearance] = $case
    try {
        Start-WorkspaceScene $appearance $case
        $case.status = 'captured'
    } catch {
        $case.error = $_.Exception.Message
        Write-Warning "${appearance}: $($case.error)"
        $failed = $true
    }
}
$report | ConvertTo-Json -Depth 9 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
if ($failed) { throw 'One or more startup scenes could not be verified.' }
