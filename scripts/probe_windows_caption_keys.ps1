param([string]$Application, [string]$Fixture, [string]$Output)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Use an isolated hosted desktop.' }

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Threading;
public static class ProbeKeys {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    public static string DescribeFocus(IntPtr expected) {
        IntPtr actual = GetForegroundWindow();
        if (actual == IntPtr.Zero) return "no foreground window";
        if (actual == expected) return "expected window";
        GetWindowThreadProcessId(expected, out uint expectedOwner);
        GetWindowThreadProcessId(actual, out uint actualOwner);
        return actualOwner == expectedOwner ? "different ArcForge window" : "another process owns foreground";
    }
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
    [StructLayout(LayoutKind.Sequential)] struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Rect bounds);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr window, uint flags);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    public static bool FocusCaption(IntPtr window) {
        if (GetForegroundWindow() == window) return true;
        SetForegroundWindow(window);
        if (GetForegroundWindow() == window) return true;
        if (!GetWindowRect(window, out var bounds)) return false;
        var point = new Point { X = (bounds.Left + bounds.Right) / 2, Y = bounds.Top + 22 };
        const uint Root = 2;
        if (GetAncestor(WindowFromPoint(point), Root) != window || !SetCursorPos(point.X, point.Y))
            return false;
        mouse_event(2, 0, 0, 0, UIntPtr.Zero);
        mouse_event(4, 0, 0, 0, UIntPtr.Zero);
        return GetForegroundWindow() == window;
    }
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr window, IntPtr insertAfter,
        int x, int y, int width, int height, uint flags);
    public static bool PlaceForCapture(IntPtr window) {
        const uint NoSize = 1, NoZOrder = 4, NoActivate = 16;
        return SetWindowPos(window, IntPtr.Zero, 42, 64, 0, 0, NoSize | NoZOrder | NoActivate);
    }
    [DllImport("user32.dll")] static extern uint MapVirtualKey(uint key, uint mapType);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    static void Key(byte key, uint flags) {
        keybd_event(key, (byte)MapVirtualKey(key, 0), flags, UIntPtr.Zero);
        Thread.Sleep(45);
    }
    public static void Press(byte key) {
        Key(key, 0); Key(key, 2);
    }
    public static void Alt(byte key) {
        const byte LeftAlt = 0xA4;
        Key(LeftAlt, 0);
        Press(key);
        Key(LeftAlt, 2);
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
function Query-Name($root, [string]$name) {
    $condition = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::NameProperty, $name)
    return $root.FindFirst([Windows.Automation.TreeScope]::Descendants, $condition)
}
function Save-Popup($app, [string]$scene, [string]$name) {
    $data = & (Join-Path $PSHOME 'pwsh.exe') -NoProfile -File "$PSScriptRoot/capture_windows_menu.ps1" -AppProcessId $app.Id -Output (Join-Path $scene "$name.png")
    if ($LASTEXITCODE -ne 0) { throw "$name did not produce the native popup." }
    $data | Set-Content (Join-Path $scene "$name.json")
    return $data | ConvertFrom-Json
}
function Foreground-After-Escape($window) {
    [ProbeKeys]::Press(0x1B)
    $null = Wait-For 'archive window foreground after Escape' {
        [ProbeKeys]::GetForegroundWindow() -eq $window
    }
}
function Replay([string]$state) {
    $scene = Join-Path $Output $state
    $settings = Join-Path $scene 'settings'
    New-Item -ItemType Directory -Force $settings | Out-Null
    Set-Content (Join-Path $settings 'settings.json') '{"appearance":"light","favorites_visible":true,"inspector_visible":true,"window":{"width":880,"height":600}}'
    $privateTemp = Join-Path $env:RUNNER_TEMP "arcforge-caption-$PID-$state"
    New-Item -ItemType Directory -Force $privateTemp | Out-Null
    $launch = [Diagnostics.ProcessStartInfo]::new($Application)
    $launch.UseShellExecute = $false
    $launch.WorkingDirectory = $scene
    $launch.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
    $launch.Environment['TMP'] = $privateTemp
    $launch.Environment['TEMP'] = $privateTemp
    $title = 'ArcForge'
    if ($state -eq 'archive-open') {
        $launch.ArgumentList.Add($Fixture)
        $title = [IO.Path]::GetFileName($Fixture) + ' - ArcForge'
    }
    $app = [Diagnostics.Process]::Start($launch)
    $window = [IntPtr]::Zero
    $result = [ordered]@{
        source = $env:SOURCE
        workspace = $state
        platform = [Environment]::OSVersion.VersionString
        architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
        input = 'Win32 virtual-key down/up to the foreground window'
        status = 'failed'
    }
    try {
        $window = Wait-For 'exact main window title' {
            $app.Refresh()
            if ($app.MainWindowHandle -ne 0 -and $app.MainWindowTitle -eq $title) { $app.MainWindowHandle }
        }
        $shell = New-Object -ComObject WScript.Shell
        $null = $shell.AppActivate($app.Id)
        $null = Wait-For 'ArcForge activation from its own caption' {
            [ProbeKeys]::FocusCaption($window)
        }
        $root = [Windows.Automation.AutomationElement]::FromHandle($window)
        $null = Wait-For 'visible View heading' { Query-Name $root 'View' }
        $null = Wait-For 'Files search' { Query-Name $root 'Search Files' }
        if ($state -eq 'archive-open') {
            $null = Wait-For 'Guide.txt and archive-level Inspector' {
                (Query-Name $root 'Guide.txt') -and (Query-Name $root 'Archive info')
            }
        }
        $result.dpi = [ProbeKeys]::GetDpiForWindow($window)
        $result.activation = 'foreground window verified before the first chord; owned-caption click available'
        # Exercise the first open directly from the startup workspace.
        [ProbeKeys]::Alt(0x56)
        $view = Save-Popup $app $scene '01-alt-v-view'
        $viewItems = $view.menu_items -join ' '
        if ($viewItems -notmatch 'Files pane' -or $viewItems -notmatch 'Info and preview' -or $viewItems -notmatch 'Outline') {
            throw 'Alt+V did not expose View commands.'
        }
        $result.view = 'native popup with Outline, Files pane, and Info and preview'
        Foreground-After-Escape $window
        [ProbeKeys]::Alt(0x46)
        $file = Save-Popup $app $scene '02-alt-f-file'
        if (($file.menu_items -join ' ') -notmatch 'Open (archive|by path)') {
            throw 'Alt+F did not expose File commands.'
        }
        $result.file = 'native popup with archive opening commands'
        Foreground-After-Escape $window
        if ($state -eq 'archive-open' -and -not (Query-Name $root 'Archive info')) {
            throw 'The archive-level Inspector did not survive popup dismissal.'
        }
        $result.focus_after_escape = 'owned workspace'
        # Windows offsets the second fresh window. Keep the original size
        # and place it fully on the 1024 x 768 desktop for the screenshot.
        if (-not [ProbeKeys]::PlaceForCapture($window)) { throw 'Could not position the restored workspace.' }
        $workspace = & (Join-Path $PSHOME 'pwsh.exe') -NoProfile -File "$PSScriptRoot/capture_windows_workspace.ps1" -AppProcessId $app.Id -Title $title -IntegratedTitleBar -Output (Join-Path $scene '03-workspace.png')
        if ($LASTEXITCODE -ne 0) { throw 'Could not capture the restored workspace.' }
        $workspace | Set-Content (Join-Path $scene 'workspace.json')
        $result.status = 'passed'
    } catch {
        $result.reason = $_.Exception.Message
        if ($window -ne [IntPtr]::Zero) {
            $result.window_enabled = [ProbeKeys]::IsWindowEnabled($window)
            $result.foreground_owner = [ProbeKeys]::DescribeFocus($window)
            $result.same_session = $app.SessionId -eq (Get-Process -Id $PID).SessionId
        }
        Write-Host "$state failed with $($result.reason)"
    } finally {
        if (-not $app.HasExited) { Stop-Process -Id $app.Id }
        $result | ConvertTo-Json | Set-Content (Join-Path $scene 'replay.json')
    }
    return $result.status -eq 'passed'
}
$ref = (Get-FileHash $Fixture).Hash
$empty = Replay 'empty-startup'
$archive = Replay 'archive-open'
if ((Get-FileHash $Fixture).Hash -ne $ref) { throw 'The input archive changed.' }
if (-not $empty -or -not $archive) { throw 'At least one startup scenario failed.' }
