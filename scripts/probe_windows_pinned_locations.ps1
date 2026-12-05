param([string]$Application, [string]$Fixture, [string]$Output)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Use an isolated hosted desktop.' }

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing.Common
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Threading;
public static class PinInput {
    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, uint attr,
        out NativeRect bounds, int length);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr window, IntPtr insertAfter,
        int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    public static int[] ForegroundBounds(IntPtr window) {
        if (window == IntPtr.Zero || window != GetForegroundWindow() ||
            DwmGetWindowAttribute(window, 9, out NativeRect frame, Marshal.SizeOf<NativeRect>()) != 0)
            return null;
        return new int[] { frame.Left, frame.Top, frame.Right - frame.Left, frame.Bottom - frame.Top };
    }
    public static bool Place(IntPtr window) {
        return SetWindowPos(window, IntPtr.Zero, 42, 64, 0, 0, 0x0015);
    }
    public static void Click(int x, int y, bool context) {
        if (!SetCursorPos(x, y)) throw new InvalidOperationException("Native cursor placement failed.");
        Thread.Sleep(80);
        mouse_event(context ? 8u : 2u, 0, 0, 0, UIntPtr.Zero);
        Thread.Sleep(70);
        mouse_event(context ? 16u : 4u, 0, 0, 0, UIntPtr.Zero);
    }
}
'@

function Wait-For($description, [scriptblock]$condition) {
    $deadline = (Get-Date).AddSeconds(18)
    do {
        $result = & $condition
        if ($result) { return $result }
        Start-Sleep -Milliseconds 100
    } while ((Get-Date) -lt $deadline)
    throw "Timed out waiting for $description"
}
function Nodes($root, [string]$name) {
    $condition = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::NameProperty, $name)
    $found = $root.FindAll([Windows.Automation.TreeScope]::Descendants, $condition)
    foreach ($node in $found) {
        if (-not $node.Current.IsOffscreen -and $node.Current.BoundingRectangle.Width -gt 0) { $node }
    }
}
function Click-Named($root, [string]$name, [switch]$Context) {
    $option = Wait-For "visible, enabled $name" {
        Nodes $root $name | Where-Object { $_.Current.IsEnabled } | Select-Object -First 1
    }
    $bounds = $option.Current.BoundingRectangle
    [PinInput]::Click([int]$bounds.X + [int]($bounds.Width / 2), [int]$bounds.Y + [int]($bounds.Height / 2), $Context.IsPresent)
}

$documents = [Environment]::GetFolderPath('MyDocuments')
if (-not $documents) { throw 'The hosted Documents folder is unavailable.' }
$fixtureRoot = Join-Path $documents 'PinReplay'
if (Test-Path -LiteralPath $fixtureRoot) { throw 'A previous Files fixture already exists.' }
$Folders = [ordered]@{}
foreach ($name in @('Atlas', 'Birch')) {
    $folder = Join-Path $fixtureRoot $name
    New-Item -ItemType Directory -Force $folder | Out-Null
    [IO.File]::WriteAllText((Join-Path $folder 'marker.txt'), "ArcForge $name marker.`n")
    $Folders[$name] = $folder
}
$settings = Join-Path $Output 'settings'
New-Item -ItemType Directory -Force $settings | Out-Null
$settingsFile = Join-Path $settings 'settings.json'
Set-Content $settingsFile '{"appearance":"light","favorites_visible":true,"inspector_visible":true,"window":{"width":880,"height":600},"pane_sizes":{"favorites":220,"inspector":265}}'
$title = [IO.Path]::GetFileName($Fixture) + ' - ArcForge'
$start = [Diagnostics.ProcessStartInfo]::new($Application)
$start.UseShellExecute = $false
$start.WorkingDirectory = $Output
$start.ArgumentList.Add($Fixture)
$start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
$temp = Join-Path $env:RUNNER_TEMP "arcforge-pin-$PID"
New-Item -ItemType Directory -Force $temp | Out-Null
$start.Environment['TEMP'] = $temp
$start.Environment['TMP'] = $temp
$original = (Get-FileHash -LiteralPath $Fixture).Hash

$report = [ordered]@{
    status = 'failed'
    source_commit = $env:SOURCE
    platform = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    order = [Collections.Generic.List[object]]::new()
    frames = [Collections.Generic.List[string]]::new()
}

function Save-StartupFrames($process) {
    $directory = Join-Path $Output 'startup'
    New-Item -ItemType Directory -Force $directory | Out-Null
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $sample = 0
    while ($clock.Elapsed.TotalSeconds -lt 3 -and $sample -lt 32) {
        $process.Refresh()
        $handle = $process.MainWindowHandle
        $bounds = [PinInput]::ForegroundBounds($handle)
        if ($bounds -and $bounds[2] -gt 0 -and $bounds[3] -gt 0) {
            $snapshot = [Drawing.Bitmap]::new($bounds[2], $bounds[3])
            try {
                $graphics = [Drawing.Graphics]::FromImage($snapshot)
                try {
                    $graphics.CopyFromScreen($bounds[0], $bounds[1], 0, 0, $snapshot.Size)
                } finally { $graphics.Dispose() }
                if ([PinInput]::GetForegroundWindow() -eq $handle) {
                    $file = Join-Path $directory ('{0:d2}.png' -f $sample)
                    $snapshot.Save($file, [Drawing.Imaging.ImageFormat]::Png)
                    $sample++
                }
            } finally { $snapshot.Dispose() }
        }
        Start-Sleep -Milliseconds 25
    }
    $report.startup_frames = $sample
}

function Start-Workspace([switch]$SampleStartup) {
    if ($SampleStartup) {
        $ready = Join-Path $Output 'watch-observer-ready'
        $start.Environment['ARCFORGE_PROBE_WATCH_GATE'] = $ready
    }
    $process = [Diagnostics.Process]::Start($start)
    if ($SampleStartup) {
        try { Save-StartupFrames $process }
        finally {
            [void](New-Item -ItemType File -Path $ready)
            [void]$start.Environment.Remove('ARCFORGE_PROBE_WATCH_GATE')
            $report.watch_gate_released = $true
        }
    }
    $window = Wait-For 'archive window' {
        $process.Refresh()
        if ($process.MainWindowHandle -ne 0 -and $process.MainWindowTitle -eq $title) { $process.MainWindowHandle }
    }
    $null = [PinInput]::Place($window)
    $shell = New-Object -ComObject WScript.Shell
    $null = $shell.AppActivate($process.Id)
    $null = [PinInput]::SetForegroundWindow($window)
    $null = Wait-For 'archive workspace foreground' { [PinInput]::GetForegroundWindow() -eq $window }
    $root = [Windows.Automation.AutomationElement]::FromHandle($window)
    $null = Wait-For 'Files toolbar and archive row' { (Nodes $root 'Documents') -and (Nodes $root 'Guide.txt') }
    return @{process = $process; root = $root}
}

function Saved-Order {
    $profile = Get-Content -Raw -LiteralPath $settingsFile | ConvertFrom-Json
    foreach ($place in $profile.favorite_places) {
        if ($place.path.encoding -ne 'windows-wide-le-hex') { throw 'Wrong native path encoding.' }
        $decoded = [Text.Encoding]::Unicode.GetString([Convert]::FromHexString($place.path.value))
        if ($decoded -ne $Folders[$place.label]) { throw 'Saved folder does not match the pinned directory.' }
        $place.label
    }
}
function Visible-Order($root) {
    @(@('Atlas', 'Birch') | ForEach-Object { Nodes $root $_ } |
        Sort-Object { $_.Current.BoundingRectangle.Top } |
        ForEach-Object { $_.Current.Name })
}
function Expect-Order($root, [string[]]$expected, [switch]$PersistedOnly) {
    $key = $expected -join ','
    $null = Wait-For "persisted order $key" { ((Saved-Order) -join ',') -eq $key }
    if (-not $PersistedOnly) {
        $null = Wait-For "visible order $key" { ((Visible-Order $root) -join ',') -eq $key }
    }
    $report.order.Add($expected)
}
function Save-Workspace($app, [string]$name) {
    $result = & (Join-Path $PSHOME 'pwsh.exe') -NoProfile -File "$PSScriptRoot/capture_windows_workspace.ps1" -AppProcessId $app.Id -Title $title -IntegratedTitleBar -Output (Join-Path $Output "$name.png")
    if ($LASTEXITCODE -ne 0) { throw "Workspace capture $name failed." }
    $result | Set-Content (Join-Path $Output "$name.json")
    $report.frames.Add("$name.png")
}
function Pin-Folder($app, $root, [string]$name) {
    Click-Named $root $name -Context
    $env:ARCFORGE_PROBE_MENU_ITEM = 'Pin folder to sidebar'
    $capture = & (Join-Path $PSHOME 'pwsh.exe') -NoProfile -File "$PSScriptRoot/capture_windows_menu.ps1" -AppProcessId $app.Id -Output (Join-Path $Output "pin-$name.png")
    if ($LASTEXITCODE -ne 0) { throw "The native $name menu failed." }
    $menu = $capture | ConvertFrom-Json
    $center = $menu.requested_item_center
    if ($center.Count -ne 2) { throw "The $name menu does not expose a reachable Pin action." }
    $report.frames.Add("pin-$name.png")
    [PinInput]::Click($center[0], $center[1], $false)
    Save-Workspace $app "00-pinning-$name"
}

function Close-Workspace($app) {
    if (-not $app.CloseMainWindow() -or -not $app.WaitForExit(10000)) {
        throw 'ArcForge did not close the archive workspace.'
    }
}

$app = $null
try {
    $scene = Start-Workspace
    $app = $scene.process
    $root = $scene.root
    Click-Named $root 'Documents'
    Click-Named $root 'PinReplay'
    Pin-Folder $app $root 'Atlas'
    Expect-Order $root @('Atlas') -PersistedOnly
    Pin-Folder $app $root 'Birch'
    Expect-Order $root @('Atlas','Birch') -PersistedOnly
    Click-Named $root 'Documents'
    Expect-Order $root @('Atlas','Birch')
    Save-Workspace $app '01-pinned'
    Click-Named $root 'Birch'
    Click-Named $root 'Move Location Up'
    Expect-Order $root @('Birch','Atlas')
    Click-Named $root 'Move Location Down'
    Expect-Order $root @('Atlas','Birch')
    Click-Named $root 'Move Location Up'
    Expect-Order $root @('Birch','Atlas')
    Save-Workspace $app '02-reordered'

    Close-Workspace $app
    $scene = Start-Workspace
    $app = $scene.process
    $root = $scene.root
    Expect-Order $root @('Birch','Atlas')
    Save-Workspace $app '03-after-relaunch'
    Click-Named $root 'Birch'
    Click-Named $root 'Unpin Folder'
    Expect-Order $root @('Atlas')
    Save-Workspace $app '04-unpinned'

    Close-Workspace $app
    $scene = Start-Workspace
    $app = $scene.process
    Expect-Order $scene.root @('Atlas')
    Close-Workspace $app
    # Temporarily move only the synthetic Atlas directory. Its saved pin now has a real unavailable status.
    $atlas = $Folders['Atlas']
    $moved = Join-Path $fixtureRoot 'Atlas-temporarily-moved'
    Move-Item -LiteralPath $atlas -Destination $moved
    try {
        $scene = Start-Workspace -SampleStartup
        $app = $scene.process
        Expect-Order $scene.root @('Atlas')
        Start-Sleep -Milliseconds 300
        Save-Workspace $app '05-unavailable'
        $report.pinned_path_unavailable = -not (Test-Path -LiteralPath $atlas)
        Close-Workspace $app
    } finally {
        Move-Item -LiteralPath $moved -Destination $atlas
    }
    foreach ($name in @('Atlas', 'Birch')) {
        if ([IO.File]::ReadAllText((Join-Path $Folders[$name] 'marker.txt')) -ne "ArcForge $name marker.`n") {
            throw "$name folder contents changed."
        }
    }
    if ((Get-FileHash -LiteralPath $Fixture).Hash -ne $original) { throw 'The archive changed.' }
    $report.fixture_preserved = $true
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.Message
    throw
} finally {
    if ($null -ne $app -and -not $app.HasExited) { Stop-Process -Id $app.Id }
    $report | ConvertTo-Json -Depth 6 | Set-Content (Join-Path $Output 'replay.json')
}
