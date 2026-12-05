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

    public static void Drag(IntPtr window, int x, int y, int delta)
    {
        Move(x, y);
        Thread.Sleep(150);
        Send(window, new Input { Type = 0, Data = new InputData {
            Mouse = new MouseInput { Flags = 2 },
        }});
        try {
            for (int step = 1; step <= 4; step++) {
                Thread.Sleep(90);
                Move(x + delta * step / 4, y);
            }
            Thread.Sleep(110);
        } finally {
            Send(window, new Input { Type = 0, Data = new InputData {
                Mouse = new MouseInput { Flags = 4 },
            }});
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
        $bounds = $item.Current.BoundingRectangle
        if (-not $item.Current.IsOffscreen -and $bounds -is [Windows.Rect] -and -not $bounds.IsEmpty) {
            return $item
        }
    }
}

function Test-HeaderFocus {
    $focused = [System.Windows.Automation.AutomationElement]::FocusedElement
    return ($null -ne $focused -and $focused.Current.Name -eq 'Name')
}

function Read-ColumnMenu($Process, [string]$Path) {
    $observer = Join-Path $PSScriptRoot 'capture_windows_menu.ps1'
    $result = & ([Environment]::ProcessPath) -NoProfile -NonInteractive -File $observer -AppProcessId $Process.Id -Output $Path
    if ($LASTEXITCODE -ne 0) { throw 'Win32 popup capture failed.' }
    $menu = $result | ConvertFrom-Json
    $names = @($menu.menu_items | ForEach-Object { $_ -replace '&', '' })
    if (-not $menu.ownership_verified -or $menu.capture_mode -ne 'desktop-copy' -or
        'Auto size columns' -cnotin $names -or 'Folders first' -cnotin $names -or
        'Total size' -cnotin $names -or 'Method' -cnotin $names -or 'Delete selected' -in $names) {
        throw "The popup is not the unobstructed native column menu: $($names -join ', ')."
    }
    $menu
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
    $start.ArgumentList.Add($env:ARCFORGE_COLUMN_FIXTURE)
    $before = (Get-FileHash -LiteralPath $env:ARCFORGE_COLUMN_FIXTURE).Hash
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
        $Case.stage = 'zoom and select Guide.txt'
        $initial = Wait-For 'the archive heading' { Find-Control $window 'Name' }
        $initialHeight = $initial.Current.BoundingRectangle.Height
        for ($step = 0; $step -lt 14; $step++) {
            [WorkspaceReplay]::Press($window, 0xBB, 0x11)
            Start-Sleep -Milliseconds 110
        }
        $header = Wait-For 'the zoomed archive heading' {
            $element = Find-Control $window 'Name'
            if ($element -and $element.Current.BoundingRectangle.Height / $initialHeight -gt 2.2) { $element }
        }
        $file = Wait-For 'the visible Guide.txt row' { Find-Control $window 'Guide.txt' }
        $headerRect = $header.Current.BoundingRectangle
        $rowRect = $file.Current.BoundingRectangle
        $Case.pointer = @([int]($headerRect.Left + 120), [int]($rowRect.Top + $rowRect.Height / 2))
        [WorkspaceReplay]::Move($Case.pointer[0], $Case.pointer[1])
        [WorkspaceReplay]::Press($window, 0x41, 0x11)
        $null = Wait-For 'file selected before the column menu' { Find-Control $window '1 selected' }
        $Case.stage = 'Tab to Name'
        for ($tabs = 0; $tabs -lt 50 -and -not (Test-HeaderFocus); $tabs++) {
            [WorkspaceReplay]::Press($window, 0x09, 0)
            Start-Sleep -Milliseconds 80
        }
        if (-not (Test-HeaderFocus)) { throw 'Tab did not reach the Name header.' }
        $Case.tabs_to_header = $tabs
        $Case.stage = 'capture the focused heading'
        [WorkspaceReplay]::Capture($window, (Join-Path $folder '01-column-heading.png'))
        $Case.stage = 'Shift+F10'
        [WorkspaceReplay]::Press($window, 0x79, 0x10)
        $Case.shift_f10 = Read-ColumnMenu $process (Join-Path $folder '02-column-menu.png')
        $Case.stage = 'Escape and dedicated Menu key'
        [WorkspaceReplay]::Press($window, 0x1B, 0)
        $null = Wait-For 'heading focus after Escape' { Test-HeaderFocus }
        [WorkspaceReplay]::Press($window, 0x5D, 0)
        $Case.menu_key = Read-ColumnMenu $process (Join-Path $folder '03-menu-key.png')
        $Case.stage = 'activate Method and retain selection'
        [WorkspaceReplay]::Press($window, 0x26, 0)
        $Case.highlighted_method = Read-ColumnMenu $process (Join-Path $folder '04-method-highlight.png')
        if ($Case.highlighted_method.highlighted_item -ne 'Method') {
            throw "Up highlighted $($Case.highlighted_method.highlighted_item) instead of Method."
        }
        [WorkspaceReplay]::Press($window, 0x0D, 0)
        $null = Wait-For 'heading focus after choosing Method' { Test-HeaderFocus }
        $null = Wait-For 'persisted Method column' {
            $preferences = Get-Content -Raw -LiteralPath $settings | ConvertFrom-Json -AsHashtable
            $Case.persisted_columns = $preferences.archive_columns
            if ($Case.persisted_columns -eq 8239) { $true }
        }
        $null = Wait-For 'file selection retained' { Find-Control $window '1 selected' }
        $Case.method_enabled = $true
        $Case.selection_retained = $true
        $Case.stage = 'drag the Name divider at 120 DPI'
        [WorkspaceReplay]::Press($window, 0x30, 0x11)
        $normal = Wait-For 'Name at the original app zoom' {
            $candidate = Find-Control $window 'Name'
            if ($candidate -and [Math]::Abs($candidate.Current.BoundingRectangle.Height - $initialHeight) -le 2) { $candidate }
        }
        $normalRect = $normal.Current.BoundingRectangle
        $scale = $Case.dpi / 96.0
        $divider = @([int]($normalRect.Right + 4 * $scale), [int]($normalRect.Top + $normalRect.Height / 2))
        $Case.name_divider = $divider
        $Case.name_width_before = $normalRect.Width
        $delta = [int](48 * $scale)
        [WorkspaceReplay]::Drag($window, $divider[0], $divider[1], $delta)
        $null = Wait-For 'saved manual Name width' {
            $preferences = Get-Content -Raw -LiteralPath $settings | ConvertFrom-Json -AsHashtable
            if ($preferences.ContainsKey('archive_column_widths') -and $preferences.auto_size_columns -eq $false) {
                $Case.saved_name_width_points = $preferences.archive_column_widths[0]
                $Case.saved_name_width_points -gt 0
            }
        }
        $manual = Wait-For 'visible Name width changed by the drag' {
            $candidate = Find-Control $window 'Name'
            if ($candidate -and [Math]::Abs($candidate.Current.BoundingRectangle.Width - $normalRect.Width - $delta) -le 5) { $candidate }
        }
        $Case.name_width_after = $manual.Current.BoundingRectangle.Width
        $null = Wait-For 'file selection retained after resizing' { Find-Control $window '1 selected' }
        [WorkspaceReplay]::Capture($window, (Join-Path $folder '05-manual-width.png'))

        $Case.stage = 'relaunch with the saved width'
        if (-not $process.CloseMainWindow() -or -not $process.WaitForExit(5000)) { throw 'ArcForge did not close normally.' }
        $process.Dispose()
        $window = [IntPtr]::Zero
        $process = [Diagnostics.Process]::Start($start)
        $window = Wait-For 'reopened foreground ArcForge' {
            $process.Refresh()
            $handle = $process.MainWindowHandle
            if ($handle -ne [IntPtr]::Zero -and $handle -eq [WorkspaceReplay]::GetForegroundWindow()) { $handle }
        }
        if ([WorkspaceReplay]::GetDpiForWindow($window) -ne $Case.dpi) { throw 'ArcForge changed DPI during relaunch.' }
        [WorkspaceReplay]::Resize($window, 900, 660)
        $restored = Wait-For 'rendered Name width restored' {
            $candidate = Find-Control $window 'Name'
            if ($candidate -and [Math]::Abs($candidate.Current.BoundingRectangle.Width - $Case.name_width_after) -le 2) { $candidate }
        }
        $Case.name_width_restored = $restored.Current.BoundingRectangle.Width
        [WorkspaceReplay]::Capture($window, (Join-Path $folder '06-restored-width.png'))
        $Case.archive_unchanged = $before -eq (Get-FileHash -LiteralPath $env:ARCFORGE_COLUMN_FIXTURE).Hash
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
if ($failed) { throw 'One or more column menus could not be verified.' }
