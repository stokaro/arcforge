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

    public static void Key(IntPtr hwnd, int key, int modifier)
    {
        if (GetForegroundWindow() != hwnd) throw new InvalidOperationException("The input window has lost focus.");
        if (modifier != 0) keybd_event((byte)modifier, 0, 0, UIntPtr.Zero);
        uint flags = key >= 0x25 && key <= 0x28 ? 1u : 0u;
        keybd_event((byte)key, 0, flags, UIntPtr.Zero);
        Thread.Sleep(45);
        keybd_event((byte)key, 0, flags | 2, UIntPtr.Zero);
        if (modifier != 0) keybd_event((byte)modifier, 0, 2, UIntPtr.Zero);
    }

    public static bool IsOwnedFileDialog(IntPtr dialog, IntPtr owner)
    {
        var name = new StringBuilder(128);
        GetClassName(dialog, name, name.Capacity);
        return GetWindow(dialog, 4) == owner && name.ToString() == "#32770";
    }

    public static void Click(IntPtr owner, int x, int y)
    {
        if (GetForegroundWindow() != owner) throw new InvalidOperationException("The menu owner lost focus.");
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        Thread.Sleep(60);
        mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
        try { Thread.Sleep(45); }
        finally { mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero); }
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
    '{"appearance":"light","window":{"width":920,"height":610}}')

$fixture = Join-Path $Output 'Disk update.zip'
$target = Join-Path $Output 'Disk update edited.zip'
$disk = Join-Path $Output 'DiskSource'
$null = New-Item -ItemType Directory -Path $disk
$files = [ordered]@{
    'Keep.txt' = "Outside the sync scope.`n"
    'Scope/Match.txt' = "Original content.`n"
    'Scope/Stale.txt' = "Only in the archive.`n"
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
$original = (Get-FileHash $fixture).Hash
$report = [ordered]@{
    status = 'failed'; source_commit = $env:SOURCE; os = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    stage = 'launch'; steps = [ordered]@{}; reason = $null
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

function Find-MenuItem([int]$ProcessId, [string]$Label) {
    $desktop = [System.Windows.Automation.AutomationElement]::RootElement
    $owned = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $ProcessId)
    $type = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::MenuItem)
    foreach ($root in $desktop.FindAll([System.Windows.Automation.TreeScope]::Children, $owned)) {
        foreach ($item in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)) {
            $properties = $item.Current
            $caption = (($properties.Name -split "`t")[0] -replace '[&.…]','').Trim()
            if ($caption -ieq $Label -and $properties.IsEnabled -and -not $properties.IsOffscreen -and
                -not $properties.BoundingRectangle.IsEmpty) {
                return $item
            }
        }
    }
}

function Invoke-MenuCommand([IntPtr]$Workspace, [int]$ProcessId, [int]$Heading, [string]$Label, [string]$Capture) {
    [PreviewDesktop]::Key($Workspace, $Heading, 0x12)
    $item = Wait-For "the enabled $Label menu item" { Find-MenuItem $ProcessId $Label }
    $position = $item.Current.BoundingRectangle
    if ($Capture) { [PreviewDesktop]::Capture($Workspace, (Join-Path $Output "$Capture.png")) }
    [PreviewDesktop]::Click($Workspace, [int]($position.X + $position.Width / 2),
        [int]($position.Y + $position.Height / 2))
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
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($Dialog)
    $type = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Edit)
    $names = @(
        foreach ($field in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)) {
            $properties = $field.Current
            $parent = [System.Windows.Automation.TreeWalker]::RawViewWalker.GetParent($field)
            if ($properties.IsOffscreen -or -not $properties.IsEnabled -or
                ($properties.AutomationId -ne '1148' -and $properties.Name -notin @('File name:', 'File name') -and
                 (-not $parent -or $parent.Current.AutomationId -ne '1148'))) { continue }
            $pattern = $null
            if ($field.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern) -and
                -not $pattern.Current.IsReadOnly) { $pattern }
        }
    )
    if ($names.Count -ne 1) { throw 'The native dialog needs one writable File name field.' }
    $names[0].SetValue($Path)
    if ($names[0].Current.Value -cne $Path) { throw 'The native dialog did not retain the fixture path.' }
    $accept = Find-Control $Dialog $Action
    if (-not $accept -or $accept.Current.ControlType -ne [System.Windows.Automation.ControlType]::Button) {
        throw 'The native dialog has no accessible accept button.'
    }
    $accept.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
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
    $arrowCount = @{ 'Update files' = 0; 'Freshen files' = 2; 'Synchronize folder' = 4 }[$Label]
    if ($null -eq $arrowCount) { throw "Unexpected update option $Label." }
    for ($i = 0; $i -lt $arrowCount; $i++) {
        [PreviewDesktop]::Key($workspace, 0x28, 0)
    }
    [PreviewDesktop]::Capture($workspace, (Join-Path $Output "$Name.png"))
    [PreviewDesktop]::Key($workspace, 0x0d, 0)
    Wait-FileDialog $workspace $process.Id $Title $Button
}

function Review([string]$Title, [string[]]$Expected) {
    $dialog = Wait-For "native review for $Title" {
        $active = [PreviewDesktop]::GetForegroundWindow()
        if ($active -ne $workspace -and [PreviewDesktop]::IsOwnedFileDialog($active, $workspace) -and
            (Find-Control $active 'Stage Changes') -and (Find-Control $active 'Cancel')) { $active }
    }
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($dialog)
    $labels = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name }) -join "`n"
    $report.steps[$Title] = $labels
    foreach ($text in $Expected) {
        if (-not $labels.Contains($text)) { throw "$Title did not present $text." }
    }
    $dialog
}

function Cancel-Review([IntPtr]$Dialog) {
    [PreviewDesktop]::Key($Dialog, 0x1b, 0)
    $null = Wait-For 'archive focus after Cancel' { [PreviewDesktop]::GetForegroundWindow() -eq $workspace }
    if ((Get-FileHash $fixture).Hash -cne $original -or -not (Find-Control $workspace 'Stale.txt')) {
        throw 'Cancel altered the archive or its stage.'
    }
}

$process = $null
$workspace = [IntPtr]::Zero
try {
    $process = Start-Process -FilePath $Application -ArgumentList ('"{0}"' -f $fixture) -PassThru
    $workspace = Wait-For 'the opened archive in the foreground' {
        $handle = [PreviewDesktop]::Find($process.Id, 'Disk update.zip')
        if ($handle -ne [IntPtr]::Zero -and [PreviewDesktop]::GetForegroundWindow() -eq $handle -and
            (Find-Control $handle 'Keep.txt')) { $handle }
    }
    [PreviewDesktop]::MoveWorkspaceIntoCaptureArea($workspace)
    $report.dpi = [PreviewDesktop]::GetDpiForWindow($workspace)
    $report.client = [PreviewDesktop]::ClientSize($workspace)
    Click-Center $workspace (Wait-For 'Scope archive folder' { Find-Control $workspace 'Scope' })
    [PreviewDesktop]::Key($workspace, 0x27, 0)
    $null = Wait-For 'expanded archive folder' { Find-Control $workspace 'Stale.txt' }
    Capture $workspace '00-original-scope'

    $report.stage = 'update add'
    $picker = Open-UpdateCommand 'Update files' 'Choose Files to Update' 'Open' '01-update-menu'
    Capture $picker '02-update-picker'
    Submit-FileDialog $picker 'Open' $new
    $native = Review 'Update from Disk' @('Scope', '1 added', 'New.txt')
    Capture $native '03-update-adds-new'
    Cancel-Review $native

    $report.stage = 'freshen replacement'
    $picker = Open-UpdateCommand 'Freshen files' 'Choose Files to Freshen' 'Open' '04-freshen-menu'
    Submit-FileDialog $picker 'Open' $match
    $native = Review 'Freshen Existing Entries' @('Scope', '1 replaced', 'Match.txt')
    Capture $native '05-freshen-replaces-existing'
    Cancel-Review $native

    $report.stage = 'scoped synchronize'
    foreach ($attempt in @(1, 2)) {
        $picker = Open-UpdateCommand 'Synchronize folder' 'Choose Folder to Synchronize From' 'Select Folder' "06-sync-menu-$attempt"
        if ($attempt -eq 1) { Capture $picker '07-sync-picker' }
        Submit-FileDialog $picker 'Select Folder' $disk
        $native = Review 'Synchronize Folder' @('Scope', '1 added', '1 replaced', '1 removed', 'New.txt', 'Match.txt', 'Stale.txt')
        Capture $native "08-sync-review-$attempt"
        if ($attempt -eq 1) { Cancel-Review $native }
        else { Click-Center $native (Find-Control $native 'Stage Changes') }
    }
    $null = Wait-For 'synchronization staged in the original window' {
        [PreviewDesktop]::GetForegroundWindow() -eq $workspace -and (Find-Control $workspace 'Keep.txt') -and
            ((Find-Control $workspace 'New.txt, Added') -or (Find-Control $workspace 'New.txt')) -and
            -not (Find-Control $workspace 'Stale.txt')
    }
    if ((Get-FileHash $fixture).Hash -cne $original) { throw 'Staging modified the original.' }
    Capture $workspace '09-staged-sync'
    [PreviewDesktop]::Key($workspace, 0x5a, 0x11)
    $null = Wait-For 'Undo restores the original folder' { Find-Control $workspace 'Stale.txt' }
    [PreviewDesktop]::Key($workspace, 0x59, 0x11)
    $null = Wait-For 'Redo reapplies the complete sync' { -not (Find-Control $workspace 'Stale.txt') }

    $report.stage = 'Save As after redo'
    Invoke-MenuCommand $workspace $process.Id 0x46 'Save as' ''
    $picker = Wait-FileDialog $workspace $process.Id 'Save ZIP As' 'Save'
    Submit-FileDialog $picker 'Save' $target
    $null = Wait-For 'the published ZIP open and focused' {
        (Test-Path -LiteralPath $target -PathType Leaf) -and
            [PreviewDesktop]::Find($process.Id, 'Disk update edited.zip') -eq $workspace -and
            [PreviewDesktop]::GetForegroundWindow() -eq $workspace
    }
    if ((Get-FileHash $fixture).Hash -cne $original) { throw 'Save As modified the original.' }
    Capture $workspace '10-saved-copy'
    $report.steps.source_unchanged = $true
    $report.steps.undo_redo_sync = $true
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
