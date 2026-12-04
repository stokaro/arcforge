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
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr window, uint flags);
    delegate bool EnumWindowProc(IntPtr window, IntPtr parameter);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumWindowProc callback, IntPtr parameter);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern bool ShowWindowAsync(IntPtr window, int command);

    public static IntPtr ArchiveWindow(int processId)
    {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, _) => {
            if (GetWindowThreadProcessId(window, out uint owner) != 0 &&
                owner == (uint)processId && IsWindowVisible(window) &&
                DwmGetWindowAttribute(window, 9, out NativeRect bounds, Marshal.SizeOf<NativeRect>()) == 0 &&
                bounds.Right - bounds.Left >= 560 && bounds.Bottom - bounds.Top >= 400) {
                found = window;
                return false;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    public static void Restore(IntPtr window)
    {
        ShowWindowAsync(window, 9);
    }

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

    public static void Key(IntPtr window, ushort code)
    {
        var input = new Input { Type = 1, Data = new InputData {
            Keyboard = new KeyboardInput { Key = code, Flags = 1 },
        }};
        Send(window, input);
        Thread.Sleep(45);
        input.Data.Keyboard.Flags |= 2;
        Send(window, input);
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

    public static bool ActivateByCaption(IntPtr window)
    {
        var frame = Frame(window);
        var caption = new Point(frame.Left + frame.Width / 2, frame.Top + 14);
        if (frame.IsEmpty || GetAncestor(WindowFromPoint(caption), 2) != window)
            return false;
        Move(caption.X, caption.Y);
        if (GetAncestor(WindowFromPoint(caption), 2) != window)
            return false;
        var input = new Input { Type = 0, Data = new InputData {
            Mouse = new MouseInput { Flags = 2 },
        }};
        if (SendInput(1, ref input, Marshal.SizeOf<Input>()) != 1)
            throw new Win32Exception(Marshal.GetLastWin32Error(), "The caption click could not be delivered.");
        input.Data.Mouse.Flags = 4;
        if (SendInput(1, ref input, Marshal.SizeOf<Input>()) != 1)
            throw new Win32Exception(Marshal.GetLastWin32Error(), "The caption click could not be released.");
        return true;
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
                role = $info.ControlType.ProgrammaticName
                left = $bounds.Left - $frame.Left; top = $bounds.Top - $frame.Top
                right = $bounds.Right - $frame.Left; bottom = $bounds.Bottom - $frame.Top
                width = $bounds.Width; height = $bounds.Height
            }
        }
    }
}


[WorkspaceReplay]::SetNativeScale()
$report = [ordered]@{
    source = $env:PRODUCT_SOURCE
    os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    cases = [ordered]@{}
}
foreach ($appearance in @('light', 'dark')) {
    $portable = Join-Path $Output "$appearance-settings"
    $null = New-Item -ItemType Directory -Path $portable
    @{
        appearance = $appearance
        window = @{ width = 900; height = 660 }
        pane_sizes = @{ favorites = 220; inspector = 360 }
    } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $portable 'settings.json')
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.RedirectStandardError = $true
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $portable
    $process = [Diagnostics.Process]::Start($start)
    $stderr = $process.StandardError.ReadToEndAsync()
    $window = [IntPtr]::Zero
    $case = [ordered]@{ status = 'failed' }
    $report.cases[$appearance] = $case
    try {
        $window = Wait-For 'ArcForge to create its main window' {
            $process.Refresh()
            if ($process.HasExited) { throw "ArcForge exited with code $($process.ExitCode). $($stderr.Result)" }
            $visibleWindow = [WorkspaceReplay]::ArchiveWindow($process.Id)
            if ($visibleWindow -ne [IntPtr]::Zero) { $visibleWindow }
        }
        [WorkspaceReplay]::Restore($window)
        [WorkspaceReplay]::Resize($window, 900, 660)
        if ([WorkspaceReplay]::GetForegroundWindow() -ne $window) {
            $null = [WorkspaceReplay]::SetForegroundWindow($window)
            Start-Sleep -Milliseconds 250
        }
        if ([WorkspaceReplay]::GetForegroundWindow() -ne $window) {
            $case.caption_click = [WorkspaceReplay]::ActivateByCaption($window)
        }
        $null = Wait-For 'keyboard focus in the ArcForge window' {
            [WorkspaceReplay]::GetForegroundWindow() -eq $window
        }
        [WorkspaceReplay]::Move(2, 2)
        $frame = [WorkspaceReplay]::Frame($window)
        $case.dpi = [WorkspaceReplay]::GetDpiForWindow($window)
        $case.pixels = @($frame.Width, $frame.Height)
        $wide = Wait-For 'the normal-size empty inspector text' {
            Read-VisibleControls $window | Where-Object {
                $_.x -gt 0.62 -and $_.key -eq 'previewsandfiledetailsappearhere'
            } | Select-Object -First 1
        }
        [WorkspaceReplay]::Capture($window, (Join-Path $Output "$appearance-default.png"))
        for ($count = 0; $count -lt 14; $count++) {
            [WorkspaceReplay]::ControlShortcut($window, 0xBB)
            Start-Sleep -Milliseconds 110
        }
        $compact = Wait-For 'both full words in the very narrow inspector' {
            Read-VisibleControls $window | Where-Object {
                $_.x -gt 0.78 -and $_.key -eq 'noarchive' -and $_.right -le $frame.Width
            } | Select-Object -First 1
        }
        $case.before = $wide
        $case.after = $compact
        [WorkspaceReplay]::Capture($window, (Join-Path $Output "$appearance-compact.png"))
        $case.status = 'passed'
    } catch {
        $case.error = $_.Exception.Message
        if ($window -ne [IntPtr]::Zero -and [WorkspaceReplay]::GetForegroundWindow() -eq $window) {
            [WorkspaceReplay]::Capture($window, (Join-Path $Output "$appearance-failure.png"))
            $case.visible_names = @(Read-VisibleControls $window | ForEach-Object name)
        }
    } finally {
        if (-not $process.HasExited -and (-not $process.CloseMainWindow() -or -not $process.WaitForExit(3000))) {
            $process.Kill()
            $null = $process.WaitForExit(5000)
        }
        $case.application_error = $stderr.GetAwaiter().GetResult()
        $process.Dispose()
    }
}
$report | ConvertTo-Json -Depth 9 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
if ($report.cases.Values | Where-Object status -ne 'passed') { exit 1 }
exit 0
