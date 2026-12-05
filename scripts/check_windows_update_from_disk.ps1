# Observe Update from Disk on an isolated Win32 desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Use an isolated interactive GitHub-hosted desktop.'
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
    [System.Drawing.Bitmap].Assembly.Location
) + @(Get-ChildItem -LiteralPath ([IO.Path]::GetDirectoryName([System.Drawing.Bitmap].Assembly.Location)) `
    -Filter 'System.Private.Windows.*.dll' | ForEach-Object FullName)
$assemblyNames = @($framework | ForEach-Object { [IO.Path]::GetFileName($_) })
$references = @(Get-ChildItem -LiteralPath (Join-Path $PSHOME 'ref') -Filter '*.dll' |
    Where-Object { $assemblyNames -notcontains $_.Name } | ForEach-Object FullName) + $framework

Add-Type -ReferencedAssemblies @($references | Sort-Object -Unique) -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class PreviewDesktop
{
    [StructLayout(LayoutKind.Sequential)]
    struct NativeRect { public int Left, Top, Right, Bottom; }
    delegate bool WindowVisitor(IntPtr hwnd, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumWindows(WindowVisitor visitor, IntPtr state);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder title, int size);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd, out NativeRect bounds);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hwnd, uint command);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder name, int capacity);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetWindowPos(IntPtr hwnd, IntPtr order, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr hwnd, uint key, out NativeRect bounds, int length);
    [DllImport("dwmapi.dll")] static extern int DwmFlush();

    public static void SetNativeScale()
    {
        if (SetThreadDpiAwarenessContext(new IntPtr(-4)) == IntPtr.Zero)
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    public static IntPtr Find(int processId, string title)
    {
        IntPtr found = IntPtr.Zero;
        EnumWindows((hwnd, state) => {
            GetWindowThreadProcessId(hwnd, out uint pid);
            if (pid != processId || !IsWindowVisible(hwnd)) return true;
            var text = new StringBuilder(240);
            GetWindowText(hwnd, text, text.Capacity);
            if (text.ToString().IndexOf(title, StringComparison.Ordinal) < 0) return true;
            found = hwnd;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    public static IntPtr[] PopupMenus(int processId)
    {
        var menus = new List<IntPtr>();
        EnumWindows((hwnd, state) => {
            GetWindowThreadProcessId(hwnd, out uint pid);
            if (pid != processId || !IsWindowVisible(hwnd)) return true;
            var name = new StringBuilder(240);
            GetClassName(hwnd, name, name.Capacity);
            if (name.ToString() == "#32768") menus.Add(hwnd);
            return true;
        }, IntPtr.Zero);
        return menus.ToArray();
    }

    public static Rectangle Frame(IntPtr hwnd)
    {
        int result = DwmGetWindowAttribute(hwnd, 9, out NativeRect bounds, Marshal.SizeOf<NativeRect>());
        if (result != 0) Marshal.ThrowExceptionForHR(result);
        return Rectangle.FromLTRB(bounds.Left, bounds.Top, bounds.Right, bounds.Bottom);
    }

    public static int[] ClientSize(IntPtr hwnd)
    {
        if (!GetClientRect(hwnd, out NativeRect bounds)) throw new Win32Exception(Marshal.GetLastWin32Error());
        return new[] { bounds.Right, bounds.Bottom };
    }

    public static void MoveWorkspaceIntoCaptureArea(IntPtr hwnd)
    {
        if (!SetWindowPos(hwnd, IntPtr.Zero, 12, 12, 0, 0, 0x0015))
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    public static bool FrameReady(IntPtr hwnd)
    {
        var frame = Frame(hwnd);
        if (GetForegroundWindow() != hwnd || frame.Left < 0 || frame.Top < 0 ||
            frame.Right > GetSystemMetrics(0) || frame.Bottom > GetSystemMetrics(1))
            return false;
        DwmFlush();
        // Sample padding away from the caption buttons and status text.
        using var bitmap = new Bitmap(2, 1);
        using var graphics = Graphics.FromImage(bitmap);
        var pixelSize = new Size(1, 1);
        graphics.CopyFromScreen(frame.Right - 15, frame.Top + frame.Height * 3 / 4, 0, 0, pixelSize);
        graphics.CopyFromScreen(frame.Left + frame.Width / 2, frame.Bottom - 9, 1, 0, pixelSize);
        return IsLight(bitmap.GetPixel(0, 0)) && IsLight(bitmap.GetPixel(1, 0));
    }

    static bool IsLight(Color pixel) => pixel.R > 175 && pixel.G > 175 && pixel.B > 175;

    public static void Key(IntPtr hwnd, int key, int modifier) => Key(hwnd, key, modifier, false);

    public static void Key(IntPtr hwnd, int key, int modifier, bool shift)
    {
        if (GetForegroundWindow() != hwnd) throw new InvalidOperationException("The input window has lost focus.");
        if (modifier != 0) keybd_event((byte)modifier, 0, 0, UIntPtr.Zero);
        if (shift) keybd_event(0x10, 0, 0, UIntPtr.Zero);
        uint flags = key >= 0x25 && key <= 0x28 ? 1u : 0u;
        keybd_event((byte)key, 0, flags, UIntPtr.Zero);
        Thread.Sleep(45);
        keybd_event((byte)key, 0, flags | 2, UIntPtr.Zero);
        if (shift) keybd_event(0x10, 0, 2, UIntPtr.Zero);
        if (modifier != 0) keybd_event((byte)modifier, 0, 2, UIntPtr.Zero);
    }

    public static bool IsOwnedFileDialog(IntPtr dialog, IntPtr owner)
    {
        var name = new StringBuilder(128);
        GetClassName(dialog, name, name.Capacity);
        return GetWindow(dialog, 4) == owner && name.ToString() == "#32770";
    }

    public static void Move(IntPtr owner, int x, int y)
    {
        GetWindowThreadProcessId(owner, out uint ownerPid);
        GetWindowThreadProcessId(GetForegroundWindow(), out uint foregroundPid);
        if (ownerPid == 0 || foregroundPid != ownerPid)
            throw new InvalidOperationException("The menu owner lost focus.");
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        Thread.Sleep(60);
    }

    public static void Click(IntPtr owner, int x, int y) => Click(owner, x, y, false);

    public static void Click(IntPtr owner, int x, int y, bool secondary)
    {
        Move(owner, x, y);
        mouse_event(secondary ? 0x0008u : 0x0002u, 0, 0, 0, UIntPtr.Zero);
        try { Thread.Sleep(45); }
        finally { mouse_event(secondary ? 0x0010u : 0x0004u, 0, 0, 0, UIntPtr.Zero); }
    }

    public static void Capture(IntPtr hwnd, string file)
    {
        var frame = Frame(hwnd);
        DwmFlush();
        using var bitmap = new Bitmap(frame.Width, frame.Height);
        using var graphics = Graphics.FromImage(bitmap);
        graphics.CopyFromScreen(frame.Location, Point.Empty, frame.Size);
        bitmap.Save(file, ImageFormat.Png);
    }
}
'@

[PreviewDesktop]::SetNativeScale()
$env:ARCFORGE_PORTABLE_HOME = Join-Path $Output 'portable'
$null = New-Item -ItemType Directory -Path $env:ARCFORGE_PORTABLE_HOME
[IO.File]::WriteAllText((Join-Path $env:ARCFORGE_PORTABLE_HOME 'settings.json'),
    '{"appearance":"light","window":{"width":980,"height":610},"pane_sizes":{"favorites":170,"inspector":290}}')

$mode = $env:ARCFORGE_UPDATE_MODE
if ($mode -notin @('update', 'freshen')) { throw 'Set the folder replay mode.' }
$verb = (Get-Culture).TextInfo.ToTitleCase($mode)
$update = $mode -eq 'update'
$chooserTitle = "Choose Folder to $verb From"
$reviewTitle = if ($update) { 'Update from Disk' } else { 'Freshen Existing Entries' }
$fixture = Join-Path $Output 'Folder updates.zip'
$target = Join-Path $Output 'Folder updates edited.zip'
$disk = Join-Path $Output 'DiskSource'
$null = New-Item -ItemType Directory -Path $disk
$files = [ordered]@{
    'Keep.txt' = "Outside the sync scope.`n"
    'Scope/DiskSource/Match.txt' = "Original content.`n"
    'Scope/DiskSource/Archive-only.txt' = "Only in the archive.`n"
    'Scope/DiskSource/Keep-newer.txt' = "Newer archive copy.`n"
}
$archive = [IO.Compression.ZipFile]::Open($fixture, [IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($item in $files.GetEnumerator()) {
        $entry = $archive.CreateEntry($item.Key, [IO.Compression.CompressionLevel]::NoCompression)
        $entry.LastWriteTime = [DateTimeOffset]::new(2022, 1, 15, 10, 30, 0, [TimeSpan]::Zero)
        $stream = $entry.Open()
        try {
            $bytes = [Text.Encoding]::UTF8.GetBytes($item.Value)
            $stream.Write($bytes, 0, $bytes.Length)
        } finally { $stream.Dispose() }
    }
} finally { $archive.Dispose() }
$match = Join-Path $disk 'Match.txt'
$new = Join-Path $disk 'New.txt'
[IO.File]::WriteAllText($match, "Newer content from disk.`n")
[IO.File]::WriteAllText($new, "Only on disk.`n")
foreach ($path in @($match, $new)) {
    [IO.File]::SetLastWriteTimeUtc($path, [DateTime]::new(2025, 1, 16, 0, 0, 0, [DateTimeKind]::Utc))
}
$older = Join-Path $disk 'Keep-newer.txt'
[IO.File]::WriteAllText($older, "Older copy on disk.`n")
[IO.File]::SetLastWriteTimeUtc($older, [DateTime]::new(2020, 1, 16, 0, 0, 0, [DateTimeKind]::Utc))
$original = (Get-FileHash $fixture).Hash
$report = [ordered]@{
    status = 'failed'; source_commit = $env:SOURCE; os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    stage = 'launch'; mode = $mode; steps = [ordered]@{}; reason = $null
}

function Wait-For([string]$Name, [scriptblock]$Probe) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 15) {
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
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    return $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
}

function Find-StagedFile([IntPtr]$Window, [string]$Name) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Window)
    foreach ($item in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.Condition]::TrueCondition)) {
        $display = $item.Current.Name
        if ($display -eq $Name -or $display.StartsWith("$Name,")) { return $item }
    }
}

function Find-ArchiveFolder([string]$Name) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($workspace)
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    foreach ($node in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
        # A breadcrumb or selection heading may share the name. The archive
        # row spans the table, and the other controls are compact.
        if (-not $node.Current.IsOffscreen -and $node.Current.BoundingRectangle.Width -ge 300) {
            return $node
        }
    }
}

function Find-SelectableFolder([IntPtr]$Dialog, [string]$Name) {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Dialog)
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    foreach ($node in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
        $pattern = $null
        if ($node.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pattern)) {
            return @{ node = $node; selection = $pattern }
        }
    }
}

function Find-PopupItem([string]$Label) {
    $name = $Label -replace '[^a-z]', ''
    foreach ($handle in [PreviewDesktop]::PopupMenus($process.Id)) {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($handle)
        $items = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.Condition]::TrueCondition)
        foreach ($item in $items) {
            if ($item.Current.ControlType -eq [System.Windows.Automation.ControlType]::MenuItem -and
                $item.Current.IsEnabled -and -not $item.Current.IsOffscreen -and
                ($item.Current.Name -replace '[^a-z]', '') -eq $name) {
                return $item
            }
        }
    }
}

function Wait-FileDialog([IntPtr]$Workspace, [int]$ProcessId, [string]$Title, [string]$Action) {
    Wait-For "the owned native $Title dialog" {
        $dialog = [PreviewDesktop]::Find($ProcessId, $Title)
        if ($dialog -ne [IntPtr]::Zero -and [PreviewDesktop]::GetForegroundWindow() -eq $dialog -and
            [PreviewDesktop]::IsOwnedFileDialog($dialog, $Workspace) -and (Find-Control $dialog $Action)) {
            $dialog
        }
    }
}

function Submit-FileDialog([IntPtr]$Dialog, [string]$Action, [string]$Path) {
    if ($Action -eq 'Select Folder') {
        $name = [IO.Path]::GetFileName($Path)
        $folder = Wait-For 'the fixture directory item in the native chooser' {
            Find-SelectableFolder $Dialog $name
        }
        Click-Center $Dialog $folder.node
        $null = Wait-For 'the fixture directory becomes selected' { $folder.selection.Current.IsSelected }
        $accept = Wait-For 'Select Folder in the native chooser' { Find-Control $Dialog $Action }
        Click-Center $Dialog $accept
    } else {
        Set-Clipboard -Value $Path
        [PreviewDesktop]::Key($Dialog, 0x4e, 0x12)
        [PreviewDesktop]::Key($Dialog, 0x41, 0x11)
        [PreviewDesktop]::Key($Dialog, 0x56, 0x11)
        Set-Clipboard -Value 'ArcForge synthetic chooser clipboard control'
        [PreviewDesktop]::Key($Dialog, 0x41, 0x11)
        [PreviewDesktop]::Key($Dialog, 0x43, 0x11)
        if ((Get-Clipboard -Raw) -cne $Path) { throw 'The native dialog did not retain the fixture path.' }
        [PreviewDesktop]::Key($Dialog, 0x0d, 0)
    }
}

function Capture([IntPtr]$Window, [string]$Name) {
    $null = Wait-For 'a foreground DWM frame within the display' { [PreviewDesktop]::FrameReady($Window) }
    [PreviewDesktop]::Capture($Window, (Join-Path $Output "$Name.png"))
}

function Click-Center([IntPtr]$Owner, $Element) {
    $rect = $Element.Current.BoundingRectangle
    [PreviewDesktop]::Click($Owner, [int]($rect.X + $rect.Width / 2), [int]($rect.Y + $rect.Height / 2))
}

function Open-UpdateCommand([string]$Label, [string]$Title, [string]$Button, [string]$Name) {
    [PreviewDesktop]::Key($workspace, 0x46, 0x12)
    # The Win32 parent popup uses the underlined U for Update from disk.
    [PreviewDesktop]::Key($workspace, 0x55, 0)
    $arrowCount = @{ 'Update folder' = 1; 'Freshen folder' = 3 }[$Label]
    if ($null -eq $arrowCount) { throw "Unexpected update option $Label." }
    for ($i = 0; $i -lt $arrowCount; $i++) {
        [PreviewDesktop]::Key($workspace, 0x28, 0)
    }
    [PreviewDesktop]::Capture($workspace, (Join-Path $Output "$Name.png"))
    [PreviewDesktop]::Key($workspace, 0x0d, 0)
    Wait-FileDialog $workspace $process.Id $Title $Button
}

function Review([string]$Title, [string]$Scene, [string[]]$Expected) {
    $dialog = Wait-For "native review for $Title" {
        $active = [PreviewDesktop]::GetForegroundWindow()
        if ($active -ne $workspace -and [PreviewDesktop]::IsOwnedFileDialog($active, $workspace) -and
            (Find-Control $active 'Stage Changes') -and (Find-Control $active 'Cancel')) { $active }
    }
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($dialog)
    $labels = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name }) -join "`n"
    $report.steps[$Scene] = $labels
    if ($labels -notmatch '(?m)^Archive folder · Scope\r?$') {
        throw 'The native review did not use the exact selected archive scope.'
    }
    foreach ($text in $Expected) {
        if (-not $labels.Contains($text)) { throw "$Title did not present $text." }
    }
    $dialog
}

function Cancel-Review([IntPtr]$Dialog) {
    [PreviewDesktop]::Key($Dialog, 0x1b, 0)
    $null = Wait-For 'archive focus after Cancel' { [PreviewDesktop]::GetForegroundWindow() -eq $workspace }
    if ((Get-FileHash $fixture).Hash -cne $original -or -not (Find-Control $workspace 'Archive-only.txt') -or
        -not (Find-Control $workspace 'Match.txt') -or (Find-StagedFile $workspace 'New.txt')) {
        throw 'Cancel altered the archive or its stage.'
    }
}

$process = $null
$workspace = [IntPtr]::Zero
try {
    $process = Start-Process -FilePath $Application -ArgumentList ('"{0}"' -f $fixture) -PassThru
    $workspace = Wait-For 'the opened archive in the foreground' {
        $handle = [PreviewDesktop]::Find($process.Id, 'Folder updates.zip')
        if ($handle -ne [IntPtr]::Zero -and [PreviewDesktop]::GetForegroundWindow() -eq $handle -and
            (Find-Control $handle 'Keep.txt')) { $handle }
    }
    [PreviewDesktop]::MoveWorkspaceIntoCaptureArea($workspace)
    $report.dpi = [PreviewDesktop]::GetDpiForWindow($workspace)
    $report.client = [PreviewDesktop]::ClientSize($workspace)
    Click-Center $workspace (Wait-For 'Scope archive folder' { Find-ArchiveFolder 'Scope' })
    [PreviewDesktop]::Key($workspace, 0x27, 0)
    Click-Center $workspace (Wait-For 'DiskSource under Scope' { Find-ArchiveFolder 'DiskSource' })
    [PreviewDesktop]::Key($workspace, 0x27, 0)
    $null = Wait-For 'nested folder contents' { Find-Control $workspace 'Archive-only.txt' }
    $scope = Wait-For 'Scope archive folder' { Find-ArchiveFolder 'Scope' }
    Click-Center $workspace $scope
    Capture $workspace '00-original-scope'

    $report.stage = 'file menu'
    $expectedCount = if ($update) { '1 added' } else { '1 skipped' }
    $expected = @($reviewTitle, 'Scope', '1 replaced', $expectedCount, 'Match.txt', 'New.txt', 'Keep-newer.txt')
    $picker = Open-UpdateCommand "$verb folder" $chooserTitle 'Select Folder' '01-file-submenu'
    Capture $picker '02-folder-picker'
    Submit-FileDialog $picker 'Select Folder' $disk
    $native = Review $reviewTitle 'file_menu_review' $expected
    Capture $native '03-file-review'
    Cancel-Review $native
    $report.steps.cancel_restored_focus = $true

    $report.stage = 'row menu'
    $scopeRect = (Wait-For 'Scope after cancellation' { Find-ArchiveFolder 'Scope' }).Current.BoundingRectangle
    [PreviewDesktop]::Click($workspace, [int]($scopeRect.X + $scopeRect.Width / 2),
        [int]($scopeRect.Y + $scopeRect.Height / 2), $true)
    $entry = Wait-For 'Update from Disk in the native row popup' { Find-PopupItem 'Update from Disk' }
    [PreviewDesktop]::Capture($workspace, (Join-Path $Output '04-row-menu.png'))
    $rect = $entry.Current.BoundingRectangle
    [PreviewDesktop]::Move($workspace, [int]($rect.X + $rect.Width / 2), [int]($rect.Y + $rect.Height / 2))
    $variant = Wait-For "$verb Folder in the row submenu" { Find-PopupItem "$verb Folder" }
    [PreviewDesktop]::Capture($workspace, (Join-Path $Output '05-row-submenu.png'))
    Click-Center $workspace $variant
    $picker = Wait-FileDialog $workspace $process.Id $chooserTitle 'Select Folder'
    Submit-FileDialog $picker 'Select Folder' $disk
    $native = Review $reviewTitle 'row_menu_review' $expected
    Capture $native '06-row-review'
    Click-Center $native (Find-Control $native 'Stage Changes')

    $staged = {
        [PreviewDesktop]::GetForegroundWindow() -eq $workspace -and
            (Find-StagedFile $workspace 'Match.txt') -and -not (Find-Control $workspace 'Match.txt') -and
            ([bool](Find-StagedFile $workspace 'New.txt') -eq $update) -and
            (Find-Control $workspace 'Archive-only.txt') -and (Find-Control $workspace 'Keep.txt')
    }
    $null = Wait-For 'folder plan staged in the original window' $staged
    if ((Get-FileHash $fixture).Hash -cne $original) { throw 'Staging modified the original.' }
    [PreviewDesktop]::Key($workspace, 0x5a, 0x11)
    $null = Wait-For 'Undo restores the original folder' { (Find-Control $workspace 'Match.txt') -and -not (Find-StagedFile $workspace 'New.txt') }
    [PreviewDesktop]::Key($workspace, 0x59, 0x11)
    $null = Wait-For 'Redo reapplies the complete folder plan' $staged

    $report.stage = 'Save As after redo'
    [PreviewDesktop]::Key($workspace, 0x53, 0x11, $true)
    $picker = Wait-FileDialog $workspace $process.Id 'Save ZIP As' 'Save'
    Submit-FileDialog $picker 'Save' $target
    $null = Wait-For 'the published ZIP open and focused' {
        (Test-Path -LiteralPath $target -PathType Leaf) -and
            [PreviewDesktop]::Find($process.Id, 'Folder updates edited.zip') -eq $workspace -and
            [PreviewDesktop]::GetForegroundWindow() -eq $workspace
    }
    if ((Get-FileHash $fixture).Hash -cne $original) { throw 'Save As modified the original.' }
    Capture $workspace '07-saved-copy'
    $report.steps.source_unchanged = $true
    $report.steps.undo_redo = $true
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.Message
    try {
        $active = [PreviewDesktop]::GetForegroundWindow()
        if ($active -ne [IntPtr]::Zero) { [PreviewDesktop]::Capture($active, (Join-Path $Output 'failure.png')) }
    } catch { }
    throw
} finally {
    $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
    if ($process -and -not $process.HasExited) { Stop-Process -Id $process.Id }
}
