param([string]$Application, [string]$Original, [string]$Incoming, [string]$Output)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Use an isolated hosted desktop.' }
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing.Common
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class DropPointer
{
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr other);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr window, int attribute, out Rect rect, int size);
}
'@

$portable = Join-Path $Output 'settings'
New-Item -ItemType Directory -Force $portable | Out-Null
Set-Content (Join-Path $portable 'settings.json') '{"appearance":"light","window":{"width":880,"height":600}}'
$env:ARCFORGE_PORTABLE_HOME = $portable
$originalHash = (Get-FileHash $Original).Hash
$incomingHash = (Get-FileHash $Incoming).Hash
$app = Start-Process $Application -ArgumentList ('"' + $Original + '"') -PassThru
$hostBinary = Join-Path $PSHOME 'pwsh.exe'
$sourceScript = "$PSScriptRoot/probe_archive_drop_windows_source.ps1"
$sender = Start-Process $hostBinary -ArgumentList ('-NoProfile -STA -File "' + $sourceScript + '" "' + $Incoming + '"') -PassThru
$report = @{
    status = 'failed'
    product_commit = $env:ARCFORGE_PROBE_SOURCE
    platform = [Environment]::OSVersion.VersionString
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
}
function Wait-For($description, [scriptblock]$condition) {
    $deadline = (Get-Date).AddSeconds(18)
    do {
        $result = & $condition
        if ($result) { return $result }
        Start-Sleep -Milliseconds 110
    } while ((Get-Date) -lt $deadline)
    throw "Timed out waiting for $description"
}
function Query-Name($root, [string]$name) {
    $condition = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::NameProperty, $name)
    return $root.FindFirst([Windows.Automation.TreeScope]::Descendants, $condition)
}
function Window-For($process, [string]$title) {
    $process.Refresh()
    if ($process.MainWindowHandle -ne 0 -and $process.MainWindowTitle -eq $title) { $process.MainWindowHandle }
}
function Send-Drop([int]$fromX, [int]$fromY, [int]$toX, [int]$toY) {
    $null = [DropPointer]::SetCursorPos($fromX, $fromY)
    [DropPointer]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 120
    foreach ($step in 1..26) {
        $fraction = $step / 26
        $null = [DropPointer]::SetCursorPos(
            [int]($fromX + ($toX - $fromX) * $fraction), [int]($fromY + ($toY - $fromY) * $fraction))
        Start-Sleep -Milliseconds 24
    }
    Start-Sleep -Milliseconds 240
    [DropPointer]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
}
function Capture-Dialog([string]$name) {
    $frame = [DropPointer+Rect]::new()
    if ([DropPointer]::DwmGetWindowAttribute($app.MainWindowHandle, 9, [ref]$frame, 16) -ne 0) {
        throw 'DWM did not report the composed window bounds.'
    }
    $bounds = [Drawing.Rectangle]::FromLTRB($frame.Left, $frame.Top, $frame.Right, $frame.Bottom)
    $bitmap = [Drawing.Bitmap]::new($bounds.Width, $bounds.Height)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.CopyFromScreen($bounds.Location, [Drawing.Point]::Empty, $bounds.Size)
        $bitmap.Save((Join-Path $Output $name), [Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $graphics.Dispose()
        $bitmap.Dispose()
    }
}
function Click-Button($element) {
    $bounds = $element.Current.BoundingRectangle
    if ($bounds.IsEmpty -or $bounds.Width -lt 4) { throw 'The button has no visible hit target.' }
    $null = [DropPointer]::SetCursorPos([int]($bounds.Left + $bounds.Width / 2), [int]($bounds.Top + $bounds.Height / 2))
    Start-Sleep -Milliseconds 80
    [DropPointer]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 70
    [DropPointer]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
}
function Press-Buttons([string]$keys) {
    [Windows.Forms.SendKeys]::SendWait($keys)
    Start-Sleep -Milliseconds 250
}

try {
    $window = Wait-For 'archive window' { Window-For $app 'Original.zip - ArcForge' }
    $sourceWindow = Wait-For 'file drag source' { Window-For $sender 'Disk File' }
    $root = [Windows.Automation.AutomationElement]::FromHandle($window)
    $desktop = [Windows.Automation.AutomationElement]::RootElement
    $null = Wait-For 'Guide.txt' { Query-Name $root 'Guide.txt' }
    $rect = [DropPointer+Rect]::new()
    if (-not [DropPointer]::GetWindowRect($sourceWindow, [ref]$rect)) { throw 'Cannot find the drag source.' }
    $x = ($rect.Left + $rect.Right) / 2
    $y = $rect.Bottom - 23
    $appRect = [DropPointer+Rect]::new()
    if (-not [DropPointer]::GetWindowRect($window, [ref]$appRect)) { throw 'Cannot find ArcForge.' }
    foreach ($scene in @('cancel', 'add', 'open')) {
        $targetX = if ($scene -eq 'cancel') { $appRect.Right - 115 } else { ($appRect.Left + $appRect.Right) / 2 }
        Send-Drop $x $y $targetX (($appRect.Top + $appRect.Bottom) / 2)
        $add = Wait-For 'native Add to Archive button' { Query-Name $desktop 'Add to Archive' }
        $null = Wait-For 'native Open Archive button' { Query-Name $desktop 'Open Archive' }
        Start-Sleep -Milliseconds 180
        Capture-Dialog "$scene-choice.png"
        if ($scene -eq 'cancel') {
            Press-Buttons '{ESC}'
            $null = Wait-For 'archive kept after Escape' { Window-For $app 'Original.zip - ArcForge' }
        } elseif ($scene -eq 'add') {
            Click-Button $add
            $null = Wait-For 'Add review' { Query-Name $desktop 'Stage Changes' }
            Start-Sleep -Milliseconds 180
            Capture-Dialog 'input-review.png'
            Press-Buttons '{ESC}'
            $null = Wait-For 'Add review canceled' { $null -eq (Query-Name $desktop 'Stage Changes') }
        } else {
            Press-Buttons '{ENTER}'
            $null = Wait-For 'incoming archive' { Window-For $app 'Incoming.zip - ArcForge' }
            $null = Wait-For 'Replacement.txt' { Query-Name $root 'Replacement.txt' }
            Capture-Dialog 'incoming-archive.png'
        }
        Start-Sleep -Milliseconds 400
    }
    if ((Get-FileHash $Original).Hash -ne $originalHash -or (Get-FileHash $Incoming).Hash -ne $incomingHash) {
        throw 'A source archive changed.'
    }
    $report.status = 'passed'
    $report.actions = @('escape-keeps-original', 'add-opens-review', 'return-opens-incoming')
} catch {
    $report.reason = $_.Exception.Message
    Capture-Dialog 'failure.png'
    throw
} finally {
    $report | ConvertTo-Json | Set-Content (Join-Path $Output 'replay.json')
    foreach ($process in @($sender, $app)) {
        if (-not $process.HasExited) { Stop-Process -Id $process.Id }
    }
}
