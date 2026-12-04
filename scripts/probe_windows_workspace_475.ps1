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

    public static void Click(IntPtr window, int x, int y)
    {
        Move(x, y);
        var input = new Input { Type = 0, Data = new InputData {
            Mouse = new MouseInput { Flags = 2 },
        }};
        Send(window, input);
        Thread.Sleep(45);
        input.Data.Mouse.Flags = 4;
        Send(window, input);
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

function Test-CompactFilesFooter([IntPtr]$Window, [int]$ProcessId, [string]$Scene, [string]$Folder, $Case) {
    $before = Wait-For 'the regular Files controls and status strip' {
        $controls = @(Read-VisibleControls $Window)
        $refresh = $controls | Where-Object { $_.key -eq 'refreshfolder' -and $_.x -lt 0.3 } | Select-Object -First 1
        $search = $controls | Where-Object { $_.key -eq 'searchfiles' -and $_.x -lt 0.3 } | Select-Object -First 1
        $version = $controls | Where-Object { $_.key -match '^arcforge010' -and $_.y -gt 0.86 } | Select-Object -First 1
        if ($refresh -and $search -and $version) { @{refresh = $refresh; search = $search; version = $version} }
    }
    [WorkspaceReplay]::Capture($Window, (Join-Path $Folder '01-default-zoom.png'))
    for ($step = 0; $step -lt 14; $step++) {
        # Ctrl+= is egui's standard secondary Zoom In shortcut on Windows.
        [WorkspaceReplay]::ControlShortcut($Window, 0xBB)
        Start-Sleep -Milliseconds 110
    }

    $statusPattern = if ($Scene -eq 'archive') { '^previewed7782bytes' } else { '^openanarchiveordroponefile' }
    $after = Wait-For 'the visible Files menu, first location, and status labels' {
        $controls = @(Read-VisibleControls $Window)
        $actions = $controls | Where-Object { $_.key -eq 'filesactions' -and $_.x -lt 0.25 } | Select-Object -First 1
        $search = $controls | Where-Object { $_.key -eq 'searchfiles' -and $_.x -lt 0.25 } | Select-Object -First 1
        $location = $controls | Where-Object { $_.key -match '^(home|desktop)([0-9]+)?$' -and $_.x -lt 0.25 } |
            Sort-Object top | Select-Object -First 1
        $status = $controls | Where-Object { $_.key -match $statusPattern -and $_.x -lt 0.7 -and $_.y -gt 0.86 } | Select-Object -First 1
        $version = $controls | Where-Object { $_.key -match '^arcforge010' -and $_.y -gt 0.86 } | Select-Object -First 1
        if ($actions -and $search -and $location -and $status -and $version) {
            @{actions = $actions; search = $search; location = $location; status = $status; version = $version}
        }
    }
    $frame = [WorkspaceReplay]::Frame($Window)
    $Case.bounds = $after
    $Case.default_refresh_enabled = $before.refresh.enabled
    $Case.search_height_ratio = [Math]::Round($after.search.height / $before.search.height, 3)
    if ([Math]::Abs($Case.search_height_ratio - 2.4) -gt 0.25) {
        throw "The Files editor height ratio was $($Case.search_height_ratio), expected about 2.4."
    }
    if ($after.location.bottom -gt ($after.search.top + 2) -or $after.search.bottom -gt ($after.actions.top + 2) -or
        $after.actions.bottom -gt $after.status.top -or [Math]::Abs($after.status.top - $after.version.top) -gt 4 -or
        $after.status.right -gt ($after.version.left + 2) -or $after.version.right -gt $frame.Width -or
        $after.status.bottom -gt $frame.Height -or ($frame.Height - $after.status.bottom) -gt 50) {
        throw 'Files and the status strip overlap, or one of them extends outside the window.'
    }
    [WorkspaceReplay]::Capture($Window, (Join-Path $Folder '02-compact-files-and-status.png'))
    $expected = [ordered]@{
        'Refresh Folder' = $before.refresh.enabled
        'Pin Folder to Sidebar' = $true
        'Unpin Folder' = $false
        'Rename Pinned Folder' = $false
        'Move Location Up' = $false
        'Move Location Down' = $false
    }
    $x = [int]($frame.Left + $after.actions.x * $frame.Width)
    $y = [int]($frame.Top + $after.actions.y * $frame.Height)
    $Case.files_actions_click = @($x, $y)
    [WorkspaceReplay]::Click($Window, $x, $y)
    try {
        $captureScript = Join-Path $PSScriptRoot 'capture_windows_menu.ps1'
        $popup = Join-Path $Folder '03-files-actions.png'
        $output = & (Get-Process -Id $PID).Path -NoProfile -NonInteractive -File $captureScript `
            -AppProcessId $ProcessId -Output $popup
        if ($LASTEXITCODE -ne 0) { throw "Could not capture ArcForge's Files actions menu: $output" }
        $menu = $output | ConvertFrom-Json
        $Case.native_menu = $menu
        if (-not $menu.ownership_verified -or $menu.capture_mode -ne 'desktop-copy') {
            throw 'The Files actions popup was not an unobscured, ArcForge-owned native menu.'
        }
        foreach ($label in $expected.Keys) {
            $position = [Array]::IndexOf($menu.menu_items, $label)
            if ($position -lt 0 -or $menu.menu_items_enabled[$position] -ne $expected[$label]) {
                throw "Unexpected Files menu state for $label."
            }
        }
    } finally {
        [WorkspaceReplay]::Key($Window, 0x1B)
    }
}

function Start-WorkspaceScene([string]$Appearance, [int]$Width, [int]$Height,
                              [string]$Scene, [string]$Fixture, $Case) {
    $folder = Join-Path $Output "$Appearance-$Width-$Scene"
    $portable = Join-Path $folder 'settings'
    $null = New-Item -ItemType Directory -Path $portable -Force
    [ordered]@{
        appearance = $Appearance
        window = @{ width = $Width; height = $Height }
        pane_sizes = @{ favorites = 220; inspector = 360 }
    } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $portable 'settings.json')
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $portable
    if ($Scene -eq 'archive') { $start.ArgumentList.Add($Fixture) }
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
        [WorkspaceReplay]::Resize($window, $Width, $Height)
        [WorkspaceReplay]::Move(2, 2)
        Start-Sleep -Milliseconds 500
        $frame = [WorkspaceReplay]::Frame($window)
        $Case.dpi = [WorkspaceReplay]::GetDpiForWindow($window)
        if ($Case.dpi -ne [int]$env:ARCFORGE_PROBE_DPI) {
            throw "ArcForge reported $($Case.dpi) DPI rather than the requested $env:ARCFORGE_PROBE_DPI."
        }
        $Case.pixel_dimensions = @($frame.Width, $frame.Height)
        if ($Scene -eq 'empty') {
            $null = Wait-For 'Open archive and New Archive controls' {
                $names = @(Read-VisibleControls $window | ForEach-Object key)
                $names -contains 'openarchive' -and $names -contains 'newarchive'
            }
            Test-CompactFilesFooter $window $process.Id $Scene $folder $Case
            return
        }
        $photos = Wait-For 'the Photos outline row' {
            Read-VisibleControls $window | Where-Object { $_.row -and $_.key -eq 'photos' } | Select-Object -First 1
        }
        # Data, Documents, Photos, then expand Photos and select its first file.
        foreach ($code in @(0x28, 0x28, 0x28, 0x27, 0x28)) {
            [WorkspaceReplay]::Key($window, $code)
            Start-Sleep -Milliseconds 240
        }
        $null = Wait-For 'the verified PNG preview' {
            $observed = @(Read-VisibleControls $window)
            if (($observed | Where-Object { $_.key -match '7782bytes.*crc32verified' }) -and
                ($observed | Where-Object { $_.key -eq 'colorstudypng' -and $_.x -gt 0.6 -and -not $_.row })) {
                $observed
            }
        }
        Test-CompactFilesFooter $window $process.Id $Scene $folder $Case
    } catch {
        if ($window -ne [IntPtr]::Zero -and [WorkspaceReplay]::GetForegroundWindow() -eq $window) {
            [WorkspaceReplay]::Capture($window, (Join-Path $folder 'failure.png'))
            $Case.visible_names = @(Read-VisibleControls $window | ForEach-Object name)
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
$fixture = Join-Path $env:RUNNER_TEMP 'workspace-demo.zip'
$original = (Get-FileHash -LiteralPath $fixture).Hash
$report = [ordered]@{
    source = $env:SOURCE; os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    requested_app_zoom = 2.4
    capture = 'Composed ArcForge window via DWM frame and Desktop CopyFromScreen'
    cases = [ordered]@{}
}
$failed = $false
foreach ($appearance in @('light', 'dark')) {
    foreach ($scene in @('empty', 'archive')) {
        $case = [ordered]@{ status = 'failed' }
        $report.cases["$appearance-900-$scene"] = $case
        try {
            Start-WorkspaceScene $appearance 900 660 $scene $fixture $case
            $case.status = 'passed'
        } catch {
            $case.error = $_.Exception.Message
            $failed = $true
        }
    }
}
$report.archive_unchanged = (Get-FileHash -LiteralPath $fixture).Hash -ceq $original
$report | ConvertTo-Json -Depth 9 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
if ($failed -or -not $report.archive_unchanged) { throw 'One or more workspace scenes did not pass.' }
