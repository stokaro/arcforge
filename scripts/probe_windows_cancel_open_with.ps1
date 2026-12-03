param(
    [Parameter(Mandatory)][string]$App,
    [Parameter(Mandatory)][string]$Fixture,
    [Parameter(Mandatory)][string]$Output
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REF_NAME -ne 'probe/windows-open-with-cancel') {
    throw 'The input replay requires the isolated hosted Windows desktop.'
}

Add-Type -AssemblyName System.Windows.Forms, System.Drawing.Common, UIAutomationClient, UIAutomationTypes, WindowsBase
Add-Type -Namespace ArcForge.CancelProbe -Name Native -MemberDefinition @'
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
[DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
[DllImport("dwmapi.dll")] public static extern int DwmFlush();

[StructLayout(LayoutKind.Sequential)] private struct Rect { public int Left, Top, Right, Bottom; }
[StructLayout(LayoutKind.Sequential)] private struct Point {
    public int X, Y;
    public Point(int x, int y) { X = x; Y = y; }
}
[StructLayout(LayoutKind.Sequential)] private struct MenuBarInfo {
    public uint Size;
    public Rect Bounds;
    public IntPtr Menu, Popup;
    public uint Focus;
}
private delegate bool WindowVisitor(IntPtr window, IntPtr context);
[DllImport("user32.dll")] private static extern bool EnumWindows(WindowVisitor visitor, IntPtr context);
[DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr window);
[DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetClassNameW(IntPtr window, System.Text.StringBuilder value, int capacity);
[DllImport("user32.dll")] private static extern bool GetMenuBarInfo(IntPtr window, int id, int item, ref MenuBarInfo info);
[DllImport("user32.dll")] private static extern int GetMenuItemCount(IntPtr menu);
[DllImport("user32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
private static extern int GetMenuStringW(IntPtr menu, uint position, System.Text.StringBuilder value, int capacity, uint flags);
[DllImport("user32.dll")] private static extern bool GetMenuItemRect(IntPtr window, IntPtr menu, uint position, out Rect bounds);
[DllImport("user32.dll")] private static extern IntPtr WindowFromPoint(Point point);

public static int[] PopupItemPoint(int pid, string title) {
    int[] result = null;
    EnumWindows(delegate(IntPtr window, IntPtr context) {
        uint owner;
        GetWindowThreadProcessId(window, out owner);
        if (owner != pid || !IsWindowVisible(window)) return true;
        var name = new System.Text.StringBuilder(256);
        GetClassNameW(window, name, name.Capacity);
        if (name.ToString() != "#32768") return true;
        var info = new MenuBarInfo { Size = (uint)Marshal.SizeOf<MenuBarInfo>() };
        if (!GetMenuBarInfo(window, -4, 0, ref info)) return true;
        int count = GetMenuItemCount(info.Menu);
        for (uint index = 0; index < count; index++) {
            var label = new System.Text.StringBuilder(256);
            GetMenuStringW(info.Menu, index, label, label.Capacity, 0x400);
            string item = label.ToString().Split('\t')[0].Replace("&", "").Trim();
            if (item != title || !GetMenuItemRect(window, info.Menu, index, out Rect rect)) continue;
            var point = new Point((rect.Left + rect.Right) / 2, (rect.Top + rect.Bottom) / 2);
            if (WindowFromPoint(point) != window) continue;
            result = new[] { point.X, point.Y };
            return false;
        }
        return true;
    }, IntPtr.Zero);
    return result;
}
'@

$native = [ArcForge.CancelProbe.Native]
$uia = [Windows.Automation.AutomationElement]
$descendants = [Windows.Automation.TreeScope]::Descendants

function Wait-For([string]$Description, [scriptblock]$Query, [int]$Seconds = 15) {
    $deadline = [DateTime]::UtcNow.AddSeconds($Seconds)
    do {
        try {
            $result = & $Query
            if ($result) { return $result }
        } catch [Windows.Automation.ElementNotAvailableException] { }
        Start-Sleep -Milliseconds 150
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "Timed out waiting for $Description."
}

function Find-Name($Root, [string]$Name) {
    if ($Root) {
        $condition = [Windows.Automation.PropertyCondition]::new($uia::NameProperty, $Name)
        $Root.FindFirst($descendants, $condition)
    }
}

function Move-To($Element) {
    $bounds = $Element.Current.BoundingRectangle
    if ($bounds.IsEmpty -or $bounds.Width -lt 2 -or $bounds.Height -lt 2 -or
        -not $native::SetCursorPos([int]($bounds.Left + $bounds.Width / 2),
                                   [int]($bounds.Top + $bounds.Height / 2))) {
        throw 'Could not target the observed control.'
    }
}

function Capture-Window($Element, [string]$Name) {
    $bounds = $Element.Current.BoundingRectangle
    $display = [Windows.Forms.SystemInformation]::VirtualScreen
    $rect = [Drawing.Rectangle]::FromLTRB([int]$bounds.Left, [int]$bounds.Top, [int]$bounds.Right, [int]$bounds.Bottom)
    $crop = [Drawing.Rectangle]::Intersect($display, $rect)
    if ($crop.IsEmpty) { throw 'The observed window is off screen.' }
    [void]$native::DwmFlush()
    $bitmap = [Drawing.Bitmap]::new($crop.Width, $crop.Height)
    try {
        $graphics = [Drawing.Graphics]::FromImage($bitmap)
        try { $graphics.CopyFromScreen($crop.Location, [Drawing.Point]::Empty, $crop.Size) }
        finally { $graphics.Dispose() }
        $bitmap.Save((Join-Path $Output $Name), [Drawing.Imaging.ImageFormat]::Png)
    } finally { $bitmap.Dispose() }
}

$report = [ordered]@{
    result = 'started'
    product_commit = '59b8c9aa6c10152112e221b3cedea55cf14e9700'
    os = (Get-CimInstance Win32_OperatingSystem).Caption
    build = [Environment]::OSVersion.Version.ToString()
}
$probeTemp = Join-Path $Output 'temporary'
New-Item -ItemType Directory -Path $probeTemp | Out-Null
$env:TMP = $probeTemp
$env:TEMP = $probeTemp
$hash = (Get-FileHash -LiteralPath $Fixture).Hash
$appProcess = $null
$previousDpi = $native::SetThreadDpiAwarenessContext([IntPtr](-4))
try {
    if ($previousDpi -eq [IntPtr]::Zero) { throw 'Per-monitor DPI mode unavailable.' }
    $appProcess = Start-Process -FilePath (Resolve-Path $App).Path -ArgumentList ('"' + $Fixture + '"') -PassThru
    $appWindow = Wait-For 'archive window' {
        $appProcess.Refresh()
        if ($appProcess.HasExited) { throw "ArcForge exited with code $($appProcess.ExitCode)." }
        if ($appProcess.MainWindowHandle -ne 0 -and $appProcess.MainWindowTitle -like 'open-with-fixture.zip*') {
            $appProcess.MainWindowHandle
        }
    } 35
    [void]$native::ShowWindow($appWindow, 3)
    [void]$native::SetForegroundWindow($appWindow)
    $appRoot = $uia::FromHandle($appWindow)
    $report.dpi = $native::GetDpiForWindow($appWindow)
    $row = Wait-For 'README.txt in the archive table' { Find-Name $appRoot 'README.txt' }
    if ($native::GetForegroundWindow() -ne $appWindow) { throw 'ArcForge is not in the foreground.' }
    Move-To $row
    $native::mouse_event(8, 0, 0, 0, [UIntPtr]::Zero)
    $native::mouse_event(16, 0, 0, 0, [UIntPtr]::Zero)
    $openWith = Wait-For 'Open with in the native file menu' { $native::PopupItemPoint($appProcess.Id, 'Open with') }
    if (-not $native::SetCursorPos($openWith[0], $openWith[1])) { throw 'Could not hover Open with.' }
    $other = Wait-For 'Choose another app in the native submenu' {
        $native::PopupItemPoint($appProcess.Id, 'Choose another app')
    }
    if (-not $native::SetCursorPos($other[0], $other[1])) { throw 'Could not target Choose another app.' }
    $native::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    $native::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    $dialog = Wait-For 'foreground Windows application picker' {
        $foreground = $native::GetForegroundWindow()
        if ($foreground -eq [IntPtr]::Zero -or $foreground -eq $appWindow) { return }
        $candidate = $uia::FromHandle($foreground)
        $provider = Get-Process -Id $candidate.Current.ProcessId -ErrorAction SilentlyContinue
        if ($provider -and ($provider.ProcessName -eq 'OpenWith' -or
            $candidate.Current.Name -match '^(Open [Ww]ith|Choose an app|Select an app)')) {
            return $candidate
        }
    } 30
    $report.chooser_title = $dialog.Current.Name
    $report.chooser_provider = (Get-Process -Id $dialog.Current.ProcessId).ProcessName
    $copy = @(Get-ChildItem -LiteralPath $probeTemp -Filter README.txt -File -Recurse)
    if ($copy.Count -ne 1) { throw 'Expected one temporary copy while the chooser is open.' }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead($Fixture)
    try {
        $zipStream = $archive.GetEntry('README.txt').Open()
        try {
            $report.copy_matches_member = (Get-FileHash -InputStream $zipStream).Hash -eq (Get-FileHash -LiteralPath $copy[0].FullName).Hash
        } finally { $zipStream.Dispose() }
    } finally { $archive.Dispose() }
    if (-not $report.copy_matches_member) { throw 'The temporary copy does not match the ZIP member.' }
    Capture-Window $dialog '01-native-chooser.png'
    if ($native::GetForegroundWindow().ToInt64() -ne $dialog.Current.NativeWindowHandle) {
        throw 'The chooser lost the foreground before Escape.'
    }
    [Windows.Forms.SendKeys]::SendWait('{ESC}')
    $status = Wait-For 'explicit cancellation and restored foreground' {
        if ($native::GetForegroundWindow() -eq $appWindow) {
            Find-Name $appRoot 'File open cancelled.'
        }
    }
    $report.cancel_status = $status.Current.Name
    $report.selection_preserved = [bool](Find-Name $appRoot '1 selected')
    $report.temporary_copy_released = -not (Test-Path -LiteralPath $copy[0].FullName)
    $report.fixture_unchanged = (Get-FileHash -LiteralPath $Fixture).Hash -eq $hash
    if (-not ($report.selection_preserved -and $report.temporary_copy_released -and $report.fixture_unchanged)) {
        throw 'Cancellation failed the selection, cleanup, or source preservation check.'
    }
    Capture-Window $appRoot '02-canceled.png'
    $report.result = 'passed'
} catch {
    $report.failure = $_.Exception.Message
    if ($appProcess -and -not $appProcess.HasExited) {
        try { Capture-Window ($uia::FromHandle($native::GetForegroundWindow())) 'failure.png' } catch { }
    }
    throw
} finally {
    $report | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Output 'replay.json') -Encoding utf8
    if ($appProcess -and -not $appProcess.HasExited) { Stop-Process -Id $appProcess.Id }
    if ($previousDpi -ne [IntPtr]::Zero) { [void]$native::SetThreadDpiAwarenessContext($previousDpi) }
}
