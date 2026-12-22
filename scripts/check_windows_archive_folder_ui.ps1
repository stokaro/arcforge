param([Parameter(Mandatory)][string]$Application, [Parameter(Mandatory)][string]$Output)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_ACTIONS -ne 'true' -or -not [Environment]::UserInteractive) {
    throw 'This replay needs a dedicated interactive GitHub-hosted desktop.'
}
. "$PSScriptRoot/windows_desktop_input.ps1"
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class FolderDesktop {
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    delegate bool Visit(IntPtr hwnd, IntPtr parameter);
    [DllImport("user32.dll")] static extern bool EnumWindows(Visit visitor, IntPtr parameter);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder name, int capacity);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder name, int capacity);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hwnd, int show);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern uint GetDpiForSystem();
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr dpiContext);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);

    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point pt);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr handle, uint mode);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
    public static bool Click(IntPtr window, int offsetX, int offsetY) {
        Rect rect;
        if (!GetWindowRect(window, out rect)) return false;
        Point pt = new Point { X = offsetX < 0 ? rect.Right + offsetX : rect.Left + offsetX,
                              Y = rect.Top + offsetY };
        if (GetAncestor(WindowFromPoint(pt), 2) != window) return false;
        if (!SetCursorPos(pt.X, pt.Y)) return false;
        mouse_event(2, 0, 0, 0, UIntPtr.Zero);
        mouse_event(4, 0, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(180);
        return true;
    }
    public static void Focus(IntPtr window) {
        if (GetForegroundWindow() == window) return;
        // A transient Alt press lets the desktop return focus to the
        // selected window after another process's file picker exits.
        keybd_event(0x12, 0, 0, UIntPtr.Zero);
        keybd_event(0x12, 0, 2, UIntPtr.Zero);
        SetForegroundWindow(window);
        if (GetForegroundWindow() != window) Click(window, 325, 22);
    }

    public static void Search(IntPtr window) {
        if (GetForegroundWindow() != window) throw new InvalidOperationException("Explorer lost focus.");
        // Both hosted images have a 100% scale Explorer search field.
        if (!Click(window, -106, 65)) throw new InvalidOperationException("Explorer search box is covered.");
        System.Threading.Thread.Sleep(900);
        foreach (char c in "CHECKLIST") {
            if (GetForegroundWindow() != window) throw new InvalidOperationException("Explorer lost focus.");
            Press((byte)c);
        }
        Press(0x0d);
    }
    static void Press(byte key) {
        keybd_event(key, 0, 0, UIntPtr.Zero);
        keybd_event(key, 0, 2, UIntPtr.Zero);
        System.Threading.Thread.Sleep(65);
    }

    // Native menus may extend past the frame on a short desktop.
    public static Rect IncludeMenus(int process, Rect frame) {
        EnumWindows((window, ignored) => {
            if (!IsWindowVisible(window)) return true;
            GetWindowThreadProcessId(window, out uint pid);
            if (pid != process) return true;
            var type = new StringBuilder(60);
            GetClassName(window, type, type.Capacity);
            if (type.ToString() == "#32768" && GetWindowRect(window, out Rect menu)) {
                frame.Left = Math.Min(frame.Left, menu.Left);
                frame.Top = Math.Min(frame.Top, menu.Top);
                frame.Right = Math.Max(frame.Right, menu.Right);
                frame.Bottom = Math.Max(frame.Bottom, menu.Bottom);
            }
            return true;
        }, IntPtr.Zero);
        return frame;
    }

    public static IntPtr Find(int process, string title, string windowClass) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, ignored) => {
            if (!IsWindowVisible(window)) return true;
            GetWindowThreadProcessId(window, out uint pid);
            if (process != 0 && pid != process) return true;
            var text = new StringBuilder(240);
            GetWindowText(window, text, text.Capacity);
            if (text.ToString().IndexOf(title, StringComparison.Ordinal) < 0) return true;
            var type = new StringBuilder(60);
            GetClassName(window, type, type.Capacity);
            if (windowClass != "" && type.ToString() != windowClass) return true;
            found = window;
            return false;
        }, IntPtr.Zero);
        return found;
    }
}
'@


function Save-View([IntPtr]$Window, [string]$Name) {
    if ($Name -ne 'failure-workspace') {
        $null = Wait-For "$Name foreground" {
            [FolderDesktop]::Focus($Window)
            [FolderDesktop]::GetForegroundWindow() -eq $Window
        }
    }
    Start-Sleep -Milliseconds 800
    $bounds = [FolderDesktop+Rect]::new()
    if (-not [FolderDesktop]::GetWindowRect($Window, [ref]$bounds)) { throw "No frame for $Name" }
    if ($Name -eq '05-folder-menu') { $bounds = [FolderDesktop]::IncludeMenus($app.Id, $bounds) }
    $left = [Math]::Max(0, $bounds.Left)
    $top = [Math]::Max(0, $bounds.Top)
    $size = [Drawing.Size]::new(([Math]::Min($width, $bounds.Right) - $left), ([Math]::Min($height, $bounds.Bottom) - $top))
    $bitmap = [Drawing.Bitmap]::new($size.Width, $size.Height)
    try {
        $draw = [Drawing.Graphics]::FromImage($bitmap)
        try {
            $draw.CopyFromScreen($left, $top, 0, 0, $size)
            $bitmap.Save((Join-Path $Output "$Name.png"), [Drawing.Imaging.ImageFormat]::Png)
        } finally { $draw.Dispose() }
    } finally { $bitmap.Dispose() }
}

function Set-Frame([IntPtr]$Window) {
    $null = [FolderDesktop]::ShowWindow($Window, 9)
    $null = [FolderDesktop]::SetWindowPos($Window, [IntPtr]::Zero, 20, 20, [Math]::Min(1380, ($width - 40)), [Math]::Min(960, ($height - 84)), 64)
    Start-Sleep -Seconds 1
}

function Find-View([string]$Path) {
    foreach ($candidate in @($shell.Windows())) {
        try {
            if ($candidate.Document.Folder.Self.Path -eq $Path) { return $candidate }
        } catch { continue }
    }
}

$null = [FolderDesktop]::SetThreadDpiAwarenessContext([IntPtr](-4))
$width = [FolderDesktop]::GetSystemMetrics(0)
$height = [FolderDesktop]::GetSystemMetrics(1)
$Output = [IO.Directory]::CreateDirectory($Output).FullName
$shell = New-Object -ComObject Shell.Application
$work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ('AF-Folders-' + [guid]::NewGuid().ToString('N')))).FullName
$leaf = 'Field Guide.zip'
$archive = Join-Path $work $leaf
$files = [IO.Directory]::CreateDirectory((Join-Path $work 'contents')).FullName
$photo = Resolve-Path -LiteralPath 'assets/brand/hicolor/512.png'
Copy-Item -LiteralPath $photo -Destination (Join-Path $files 'Pangolin.png')
[IO.File]::WriteAllText((Join-Path $files 'Checklist.txt'), 'ArcForge folder acceptance')
$null = New-Item -ItemType Directory -Path (Join-Path $files 'Maps')
[IO.Compression.ZipFile]::CreateFromDirectory($files, $archive)
$hash = (Get-FileHash -LiteralPath $archive).Hash
$root = Join-Path $env:LOCALAPPDATA 'ArcForge\Archive folders'
$path = Join-Path $root $leaf
if (Test-Path -LiteralPath $root) { throw 'Expected a fresh profile.' }
$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Application).Path)
$start.UseShellExecute = $false
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
$start.Environment['ARCFORGE_PORTABLE_HOME'] = [IO.Directory]::CreateDirectory((Join-Path $work 'profile')).FullName
foreach ($value in '--open-as-folder', '--', $archive) { $start.ArgumentList.Add($value) }
$app = [Diagnostics.Process]::Start($start)
$logs = @($app.StandardOutput.ReadToEndAsync(), $app.StandardError.ReadToEndAsync())
$main = [IntPtr]::Zero
$opened = $null
$dialog = $null
$report = [ordered]@{
    source = $env:GITHUB_SHA
    platform = (Get-CimInstance Win32_OperatingSystem).Caption
    version = [Environment]::OSVersion.Version.ToString()
    target = $env:TARGET
    display = "$width x $height"
    dpi = [FolderDesktop]::GetDpiForSystem()
    administrator = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}
try {
    $main = Wait-For 'archive window' {
        if ($app.HasExited) { throw "ArcForge exited with $($app.ExitCode)" }
        $candidate = [FolderDesktop]::Find($app.Id, $leaf, '')
        if ($candidate -ne [IntPtr]::Zero) { $candidate }
    }
    # Only on a hosted throwaway desktop. Dismiss its first-run overlay
    # before capturing any application. Do not select any privacy options.
    $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
    Get-Process -Name UserOOBEBroker, CloudExperienceHostBroker, WWAHost -ErrorAction SilentlyContinue |
        Where-Object { $_.SessionId -eq $session } | Stop-Process -Force -ErrorAction SilentlyContinue
    $opened = Wait-For 'Explorer to open the registered directory' { Find-View $path }
    $explorer = Wait-For 'visible Explorer frame' {
        $frame = [FolderDesktop]::Find(0, $leaf, 'CabinetWClass')
        if ($frame -ne [IntPtr]::Zero) { $frame }
    }
    Write-Host "Explorer frame $explorer, COM handle $($opened.HWND)"
    Set-Frame $explorer
    # Hydrate the selected image through the folder before requesting
    # large thumbnails. A listing alone must not read all the data.
    $actual = Get-FileHash -LiteralPath (Join-Path $path 'Pangolin.png')
    if ($actual.Hash -ne (Get-FileHash -LiteralPath $photo).Hash) { throw 'Image contents changed through Explorer.' }
    $opened.Refresh()
    Start-Sleep -Seconds 1
    $opened.Document.CurrentViewMode = 1
    $opened.Document.IconSize = 128
    Start-Sleep -Seconds 5
    Save-View $explorer '01-explorer'
    $report.explorer = @($opened.Document.Folder.Items() | ForEach-Object { $_.Name })
    if ($report.explorer.Count -ne 3) { throw 'Unexpected Explorer listing.' }


    Set-Frame $main
    Save-View $main '02-arcforge'

    $script = Join-Path $work 'choose.py'
    @'
from pathlib import Path
import tkinter
from tkinter import filedialog
import sys

root = tkinter.Tk()
root.withdraw()
path = filedialog.askopenfilename(parent=root, title="Choose a checklist",
                                  initialdir=sys.argv[1], initialfile="Checklist.txt")
if not path or Path(path).read_bytes() != b"ArcForge folder acceptance":
    raise ValueError("The file dialog could not read the file")
'@ | Set-Content -LiteralPath $script -Encoding utf8
    $dialog = Start-Process python.exe -ArgumentList "-IB ""$script"" ""$path""" -PassThru
    $picker = Wait-For 'Python file dialog' {
        if ($dialog.HasExited) { throw "The file dialog exited with $($dialog.ExitCode)" }
        $candidate = [FolderDesktop]::Find($dialog.Id, 'Choose a checklist', '')
        if ($candidate -ne [IntPtr]::Zero) { $candidate }
    }
    $null = [FolderDesktop]::SetWindowPos($picker, [IntPtr]::Zero, 32, 32, [Math]::Min(940, ($width - 72)), [Math]::Min(640, ($height - 110)), 64)
    Save-View $picker '03-file-dialog'
    $null = [FolderDesktop]::PostMessage($picker, 0x0111, [IntPtr]1, [IntPtr]::Zero)
    if (-not $dialog.WaitForExit(20000) -or $dialog.ExitCode -ne 0) { throw 'The file dialog did not return the checked contents.' }
    $report.dialog = 'Python/Tk native open dialog read the exact checklist bytes.'
    # Search in the actual Explorer window. Navigate2 with a search-ms
    # URI can open a different view, leaving the old folder unchanged.
    $report.service = [string](Get-Service WSearch -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Status)
    Set-Frame $explorer
    $null = Wait-For 'Explorer foreground' {
        [FolderDesktop]::Focus($explorer)
        [FolderDesktop]::GetForegroundWindow() -eq $explorer
    }
    [FolderDesktop]::Search($explorer)
    try {
        $null = Wait-For 'Explorer search results' {
            try {
                $folder = $opened.Document.Folder
                if ($folder.Self.Path -eq $path) { return }
                foreach ($item in @($folder.Items())) {
                    if ($item.Path -eq (Join-Path $path 'Checklist.txt')) { return $true }
                }
            } catch { return }
        }
        $report.search = 'Windows Search found the exact document path.'
        # Keep the runner's profile path out of published screenshots.
        $opened.Document.CurrentViewMode = 1
        $opened.Document.IconSize = 96
    } finally {
        Start-Sleep -Seconds 1
        Save-View $explorer '04-search'
        Write-Host "Search location $($opened.Document.Folder.Self.Path)"
        foreach ($item in @($opened.Document.Folder.Items())) { Write-Host "Search member $($item.Path)" }
    }
    $opened.Quit()
    $opened = $null
    # Verify both the actual menu and the keyboard path. Only target this
    # process, and require the current folder's exact name in the submenu.
    Set-Frame $main
    $null = Wait-For 'archive window focus' {
        [FolderDesktop]::Focus($main)
        [FolderDesktop]::GetForegroundWindow() -eq $main
    }
    # The search box was over ArcForge's toolbar on the small desktop.
    $null = [FolderDesktop]::SetCursorPos(4, 4)
    Send-Chord $app.Id 'Alt+F'
    foreach ($label in 'Archive folders', $leaf, 'Close folder') {
        $null = Wait-For "the $label menu item" { [ArcForgeDesktop]::PopupContains($app.Id, $label) }
        Move-MenuTo $app.Id $label
        if ($label -ne 'Close folder') { Send-Chord $app.Id 'Right' }
    }
    if (-not [ArcForgeDesktop]::PopupContains($app.Id, 'Open folder') -or
        -not [ArcForgeDesktop]::PopupContains($app.Id, 'Open as folder')) {
        throw 'Missing folder commands in File.'
    }
    Save-View $main '05-folder-menu'
    Send-Chord $app.Id 'Enter'
    $null = Wait-For 'Close folder to release its directory while the app stays open' {
        -not $app.HasExited -and -not (Test-Path -LiteralPath $path)
    }
    $report.closedByMenu = $true
    $null = [FolderDesktop]::PostMessage($main, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
    if (-not $app.WaitForExit(25000) -or $app.ExitCode -ne 0) { throw 'ArcForge did not close normally.' }
    $null = Wait-For 'the helper to unregister and remove the root' { -not (Test-Path -LiteralPath $root) }
    if ((Get-FileHash -LiteralPath $archive).Hash -ne $hash) { throw 'The archive changed.' }
    $report.closed = $true
} finally {
    $report | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Output 'desktop.json')
    if (-not $app.HasExited) {
        if ($main -ne [IntPtr]::Zero) {
            Write-Host "Foreground $([FolderDesktop]::GetForegroundWindow()), application $main"
            try { Save-View $main 'failure-workspace' } catch { Write-Host "No failure frame: $_" }
        }
        if ($null -ne $opened) { try { $opened.Quit() } catch { Write-Host $_ } }
        if ($dialog -and -not $dialog.HasExited) { $dialog.Kill() }
        $null = $app.CloseMainWindow()
        if (-not $app.WaitForExit(15000)) { $app.Kill() }
    }
    foreach ($log in $logs) {
        if ($log.Wait(1000)) { $log.Result | Write-Host }
    }
}
