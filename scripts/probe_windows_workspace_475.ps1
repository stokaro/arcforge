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

    public static void ScrollRight(IntPtr window)
    {
        var input = new Input { Type = 0, Data = new InputData {
            Mouse = new MouseInput { Flags = 0x01000, Data = 120 },
        }};
        Send(window, input);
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
            }
        }
    }
}

function Test-CompactCommands([IntPtr]$Window, [int]$ProcessId, [string]$Scene, [string]$Folder, $Case) {
    $keys = @('files', 'open', 'addfiles', 'extract', 'savechanges', 'deleteselected', 'view', 'searcharchive', 'inspector')
    $toolbar = @(Wait-For 'all nine default command-strip controls' {
        $candidates = @(Read-VisibleControls $Window | Where-Object {
            $_.key -in $keys -and $_.y -lt 0.18 -and $_.role -in @('ControlType.Button', 'ControlType.CheckBox')
        })
        $files = $candidates | Where-Object key -eq 'files' | Select-Object -First 1
        if ($null -ne $files) {
            # The separate menu bar exposes another View button above this row.
            $found = @($candidates | Where-Object { [Math]::Abs($_.y - $files.y) -lt 0.015 })
            if (($found.Count -eq $keys.Count) -and
                (@($found | ForEach-Object key | Sort-Object -Unique).Count -eq $keys.Count)) { $found }
        }
    })
    $Case.toolbar = @($toolbar | Select-Object name, enabled, role, x, y)
    foreach ($control in $toolbar) {
        $offAtStartup = $control.key -in @('addfiles', 'extract', 'savechanges', 'deleteselected', 'searcharchive')
        if ($Scene -eq 'empty' -and $control.enabled -eq $offAtStartup) {
            throw "Unexpected startup state for $($control.name)."
        }
    }

    $menus = [ordered]@{
        extract = @('Extract selected…', 'Extract all…')
        view = @('Outline', 'Full paths', 'Flat list', 'Columns', 'Icons', 'Files pane', 'Info and preview')
    }
    $Case.native_menus = [ordered]@{}
    foreach ($name in $menus.Keys) {
        $control = $toolbar | Where-Object key -eq $name | Select-Object -First 1
        if (-not $control.enabled) { continue }
        $frame = [WorkspaceReplay]::Frame($Window)
        [WorkspaceReplay]::Click($Window, [int]($frame.Left + $control.x * $frame.Width),
            [int]($frame.Top + $control.y * $frame.Height))
        try {
            $captureScript = Join-Path $PSScriptRoot 'capture_windows_menu.ps1'
            $popup = Join-Path $Folder "$name-menu.png"
            $output = & (Get-Process -Id $PID).Path -NoProfile -NonInteractive -File $captureScript `
                -AppProcessId $ProcessId -Output $popup
            if ($LASTEXITCODE -ne 0) { throw "Could not capture ArcForge's $name menu: $output" }
            $menu = $output | ConvertFrom-Json
            $Case.native_menus[$name] = $menu
            if (-not $menu.ownership_verified -or $menu.capture_mode -ne 'desktop-copy') {
                throw "The $name menu was not an unobscured, ArcForge-owned native popup."
            }
            for ($index = 0; $index -lt $menus[$name].Count; $index++) {
                $label = $menus[$name][$index]
                $position = [Array]::IndexOf($menu.menu_items, $label)
                $enabled = $Scene -eq 'archive' -or $label -in @('Files pane', 'Info and preview')
                if ($position -lt 0 -or $menu.menu_items_enabled[$position] -ne $enabled) {
                    throw "Unexpected $name menu state for $label."
                }
            }
        } finally {
            [WorkspaceReplay]::Key($Window, 0x1B)
        }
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
            [WorkspaceReplay]::Capture($window, (Join-Path $folder '01-empty-workspace.png'))
            Test-CompactCommands $window $process.Id $Scene $folder $Case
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
        $controls = @(Wait-For 'the verified PNG preview' {
            $observed = @(Read-VisibleControls $window)
            if (($observed | Where-Object { $_.key -match '7782bytes.*crc32verified' }) -and
                ($observed | Where-Object { $_.key -eq 'colorstudypng' -and $_.x -gt 0.6 -and -not $_.row })) {
                $observed
            }
        })
        [WorkspaceReplay]::Capture($window, (Join-Path $folder '02-image-inspector.png'))
        $Case.metadata_disclosure_visible = $controls.key -contains 'filenameandarchivemetadata'
        $Case.initial_columns = @($controls | Where-Object {
            $_.x -lt 0.72 -and $_.y -lt ($photos.y - 0.05) -and $_.key -in @('name', 'modified', 'size', 'kind', 'ratio')
        } | ForEach-Object name)
        if ($Width -eq 900 -and $Case.initial_columns -notcontains 'Ratio') {
            $x = $frame.Left + [int]($frame.Width * 0.37)
            $y = $frame.Top + [int]($frame.Height * 0.55)
            [WorkspaceReplay]::Move($x, $y)
            Start-Sleep -Milliseconds 100
            for ($tick = 0; $tick -lt 12; $tick++) {
                [WorkspaceReplay]::ScrollRight($window)
                Start-Sleep -Milliseconds 55
            }
            [WorkspaceReplay]::Move(2, 2)
            $trailing = Wait-For 'the Ratio header after horizontal wheel input' {
                Read-VisibleControls $window | Where-Object {
                    $_.key -eq 'ratio' -and $_.x -lt 0.65 -and $_.y -lt ($photos.y - 0.05)
                } | Select-Object -First 1
            }
            $Case.ratio_after_horizontal_input = @($trailing.x, $trailing.y)
            [WorkspaceReplay]::Capture($window, (Join-Path $folder '03-trailing-column.png'))
        }
        Test-CompactCommands $window $process.Id $Scene $folder $Case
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
