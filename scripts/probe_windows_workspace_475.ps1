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

    [StructLayout(LayoutKind.Sequential)]
    struct NativePoint { public int X, Y; }
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(NativePoint position);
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

    public static void Click(IntPtr window, IntPtr hitWindow, int x, int y, bool secondary)
    {
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        Thread.Sleep(85);
        if (WindowFromPoint(new NativePoint { X = x, Y = y }) != hitWindow)
            throw new InvalidOperationException("The requested ArcForge control is obscured.");
        SendMouse(window, secondary ? 0x0008u : 0x0002u);
        Thread.Sleep(45);
        SendMouse(window, secondary ? 0x0010u : 0x0004u);
    }

    static void SendMouse(IntPtr window, uint flags)
    {
        Send(window, new Input { Type = 0, Data = new InputData {
            Mouse = new MouseInput { Flags = flags },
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

function Find-Control([IntPtr]$Window, [string]$Name,
    [System.Windows.Automation.ControlType]$Type = $null, [double]$MinimumX = [double]::NegativeInfinity) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    $property = [System.Windows.Automation.AutomationElement]::NameProperty
    $condition = [System.Windows.Automation.PropertyCondition]::new($property, $Name)
    foreach ($item in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
        $current = $item.Current
        if (-not $current.IsOffscreen -and -not $current.BoundingRectangle.IsEmpty -and
            $current.BoundingRectangle.Left -ge $MinimumX -and
            (-not $Type -or $current.ControlType -eq $Type)) {
            return $item
        }
    }
}

function Click-Control([IntPtr]$Window, $Control, [switch]$Secondary, [IntPtr]$Popup = [IntPtr]::Zero) {
    $hit = if ($Popup -eq [IntPtr]::Zero) { $Window } else { $Popup }
    $rect = $Control.Current.BoundingRectangle
    [WorkspaceReplay]::Click($Window, $hit, [int]($rect.Left + $rect.Width / 2),
        [int]($rect.Top + $rect.Height / 2), $Secondary.IsPresent)
}

function Wait-RowOrder([IntPtr]$Window, [string]$Label, [string[]]$Expected) {
    @(Wait-For $Label {
        $locations = foreach ($name in $Expected) {
            $row = Find-Control $Window $name ([System.Windows.Automation.ControlType]::DataItem)
            if ($row) { [pscustomobject]@{ name = $name; top = $row.Current.BoundingRectangle.Top } }
        }
        $ordered = @($locations | Sort-Object top | ForEach-Object name)
        $Case.last_observed_order = $ordered
        if (($ordered -join '|') -ceq ($Expected -join '|')) { $ordered }
    })
}

function Read-ColumnMenu($Process, [string]$Path) {
    $observer = Join-Path $PSScriptRoot 'capture_windows_menu.ps1'
    $result = & ([Environment]::ProcessPath) -NoProfile -NonInteractive -File $observer -AppProcessId $Process.Id -Output $Path
    if ($LASTEXITCODE -ne 0) { throw 'Win32 popup capture failed.' }
    $menu = $result | ConvertFrom-Json
    $names = @($menu.menu_items | ForEach-Object { $_ -replace '&', '' })
    if (-not $menu.ownership_verified -or $menu.capture_mode -ne 'desktop-copy' -or
        $names[0] -ine 'Folders First' -or 'Auto Size Columns' -notin $names -or 'Delete Selected' -in $names) {
        throw "The popup is not the unobstructed native column menu: $($names -join ', ')."
    }
    $menu
}

function Set-FolderGrouping([IntPtr]$Window, $Process, [string]$Base, [bool]$Enabled) {
    $heading = Wait-For 'Name heading for the column context menu' { Find-Control $Window 'Name' }
    Click-Control $Window $heading -Secondary
    $menu = Read-ColumnMenu $Process "$Base.png"
    $popup = [IntPtr][long]$menu.window_id
    $bounds = $menu.menu_item_bounds[0]
    if (-not $menu.menu_items_enabled[0] -or $bounds.Count -ne 4 -or
        @($bounds | Where-Object { -not [double]::IsFinite($_) }).Count -gt 0 -or
        $bounds[2] -le 0 -or $bounds[3] -le 0) {
        throw 'The verified Folders First menu item does not have enabled, usable screen bounds.'
    }
    $x = [int]($bounds[0] + $bounds[2] / 2)
    $y = [int]($bounds[1] + $bounds[3] / 2)
    [WorkspaceReplay]::Click($Window, $popup, $x, $y, $false)
    $null = Wait-For "Folders First persisted as $Enabled" {
        $preferences = Get-Content -Raw -LiteralPath $settings | ConvertFrom-Json -AsHashtable
        if ($preferences.ContainsKey('folders_first') -and $preferences['folders_first'] -eq $Enabled) { $true }
    }
}

function Start-WorkspaceScene([string]$Appearance, $Case) {
    $folder = Join-Path $Output $Appearance
    $portable = Join-Path $folder 'settings'
    $null = New-Item -ItemType Directory -Path $portable -Force
    $settings = Join-Path $portable 'settings.json'
    @{ appearance = $Appearance; window = @{ width = 940; height = 660 }; pane_sizes = @{ favorites = 180; inspector = 270 } } |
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
        [WorkspaceReplay]::Resize($window, 940, 660)
        $frame = [WorkspaceReplay]::Frame($window)
        $Case.frame = @($frame.Left, $frame.Top, $frame.Width, $frame.Height)
        $Case.dpi = [WorkspaceReplay]::GetDpiForWindow($window)
        if ($Case.dpi -ne 96) { throw "ArcForge reported $($Case.dpi) DPI instead of 96." }
        $Case.orders = [ordered]@{}
        $row = [System.Windows.Automation.ControlType]::DataItem
        $Case.stage = 'expand Maple through the archive keyboard route'
        $folderRow = Wait-For 'visible Maple folder' { Find-Control $window 'Maple' $row }
        Click-Control $window $folderRow
        $null = Wait-For 'Maple selection' { Find-Control $window '1 selected' }
        [WorkspaceReplay]::Press($window, 0x27, 0)
        $file = Wait-For 'visible Willow.txt in the expanded Maple folder' { Find-Control $window 'Willow.txt' $row }
        Click-Control $window $file
        $null = Wait-For 'one selected entry after choosing Willow.txt' { Find-Control $window '1 selected' }

        $ascending = @('Amber.txt', 'Maple', 'Birch.txt', 'Cedar', 'Willow.txt', 'Topaz.txt')
        $descending = @('Topaz.txt', 'Maple', 'Willow.txt', 'Cedar', 'Birch.txt', 'Amber.txt')
        $groupedDescending = @('Maple', 'Cedar', 'Willow.txt', 'Birch.txt', 'Topaz.txt', 'Amber.txt')
        $groupedAscending = @('Maple', 'Cedar', 'Birch.txt', 'Willow.txt', 'Amber.txt', 'Topaz.txt')

        $Case.stage = 'sort by Name ascending'
        Click-Control $window (Wait-For 'Name heading' { Find-Control $window 'Name' })
        $Case.orders.name_ascending = Wait-RowOrder $window $Case.stage $ascending
        [WorkspaceReplay]::Capture($window, (Join-Path $folder '01-name-ascending.png'))

        $Case.stage = 'sort by Name descending'
        Click-Control $window (Wait-For 'Name heading' { Find-Control $window 'Name' })
        $Case.orders.name_descending = Wait-RowOrder $window $Case.stage $descending
        [WorkspaceReplay]::Capture($window, (Join-Path $folder '02-name-descending.png'))

        $Case.stage = 'enable Folders First in the native column menu'
        Set-FolderGrouping $window $process (Join-Path $folder '03-column-menu') $true
        $Case.orders.folders_first_descending = Wait-RowOrder $window $Case.stage $groupedDescending
        [WorkspaceReplay]::Capture($window, (Join-Path $folder '04-folders-first-descending.png'))

        $Case.stage = 'reverse the Name sort with Folders First enabled'
        Click-Control $window (Wait-For 'Name heading' { Find-Control $window 'Name' })
        $Case.orders.folders_first_ascending = Wait-RowOrder $window $Case.stage $groupedAscending
        [WorkspaceReplay]::Capture($window, (Join-Path $folder '05-folders-first-ascending.png'))

        $Case.stage = 'disable Folders First and restore plain sorting'
        Set-FolderGrouping $window $process (Join-Path $folder '06-column-menu') $false
        $Case.orders.restored_name_ascending = Wait-RowOrder $window $Case.stage $ascending
        $Case.stage = 'verify the same file stayed selected after sorting'
        $null = Wait-For 'one selected entry after sorting' { Find-Control $window '1 selected' }
        $selectedRow = Find-Control $window 'Willow.txt' $row
        $inspectorTitle = Wait-For 'Willow.txt Inspector title after sorting' {
            Find-Control $window 'Willow.txt' -MinimumX $selectedRow.Current.BoundingRectangle.Right
        }
        $Case.selected_entry = $inspectorTitle.Current.Name
        $Case.grouping_reversible = $true
        [WorkspaceReplay]::Capture($window, (Join-Path $folder '07-restored-ascending.png'))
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
    requested_outer_window = @(940, 660)
    input = 'Win32 SendInput on an isolated interactive desktop'
    fixture = 'ColumnDemo.zip'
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
if ($failed) { throw 'The native Outline sort or grouping could not be verified.' }
