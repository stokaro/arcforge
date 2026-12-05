param([string]$Application, [string]$Fixture, [string]$Output)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Use an isolated hosted desktop.' }

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System.Runtime.InteropServices;
public static class ProbePointer {
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, System.UIntPtr extra);
}
'@
$settings = Join-Path $Output 'settings'
New-Item -ItemType Directory -Force $settings | Out-Null
Set-Content (Join-Path $settings 'settings.json') '{"appearance":"light","favorites_visible":true,"inspector_visible":true,"window":{"width":880,"height":600}}'
$env:ARCFORGE_PORTABLE_HOME = $settings
$before = (Get-FileHash $Fixture).Hash
$app = Start-Process $Application -ArgumentList ('"' + $Fixture + '"') -PassThru
$title = [IO.Path]::GetFileName($Fixture) + ' - ArcForge'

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
function Desktop-Keys([string]$keys) {
    [Windows.Forms.SendKeys]::SendWait($keys)
    Start-Sleep -Milliseconds 90
}
function Open-View($root) {
    $heading = Wait-For 'View menu heading' {
        $condition = [Windows.Automation.PropertyCondition]::new(
            [Windows.Automation.AutomationElement]::NameProperty, 'View')
        $headings = $root.FindAll([Windows.Automation.TreeScope]::Descendants, $condition)
        $bounds = $null
        for ($i = 0; $i -lt $headings.Count; $i++) {
            $candidate = $headings.Item($i).Current.BoundingRectangle
            if ($candidate.Width -gt 0 -and $candidate.Height -gt 0 -and ($null -eq $bounds -or $candidate.Top -lt $bounds.Top)) {
                $bounds = $candidate
            }
        }
        $bounds
    }
    $x = [int]($heading.X + $heading.Width / 2)
    $y = [int]($heading.Y + $heading.Height / 2)
    if (-not [ProbePointer]::SetCursorPos($x, $y)) { throw 'View heading is not reachable.' }
    [ProbePointer]::mouse_event(2, 0, 0, 0, [System.UIntPtr]::Zero)
    [ProbePointer]::mouse_event(4, 0, 0, 0, [System.UIntPtr]::Zero)
}
try {
    $window = Wait-For 'archive window' {
        $app.Refresh()
        if ($app.MainWindowHandle -ne 0 -and $app.MainWindowTitle -eq $title) { $app.MainWindowHandle }
    }
    $shell = New-Object -ComObject WScript.Shell
    if (-not $shell.AppActivate($app.Id)) { throw 'Could not activate ArcForge' }
    $root = [Windows.Automation.AutomationElement]::FromHandle($window)
    $null = Wait-For 'Guide.txt' { Query-Name $root 'Guide.txt' }
    $null = Wait-For 'Files field' { Query-Name $root 'Search Files' }
    Open-View $root
    $env:ARCFORGE_PROBE_MENU_ITEM = 'Files pane'
    $menu = & (Join-Path $PSHOME 'pwsh.exe') -NoProfile -File "$PSScriptRoot/capture_windows_menu.ps1" -AppProcessId $app.Id -Output (Join-Path $Output '01-view-checked.png')
    if ($LASTEXITCODE -ne 0) { throw 'Could not capture the native View popup' }
    $menu | Set-Content (Join-Path $Output 'menu.json')
    $snapshot = $menu | ConvertFrom-Json
    $entries = $snapshot.menu_items -join ' '
    if ($entries -notmatch 'Files pane' -or $entries -notmatch 'Info and preview' -or $entries -notmatch 'Outline') {
        throw 'View did not expose both pane toggles and the outline mode'
    }
    $center = $snapshot.requested_item_center
    if ($center.Count -ne 2 -or -not [ProbePointer]::SetCursorPos($center[0], $center[1])) {
        throw 'Could not locate Files pane in View.'
    }
    [ProbePointer]::mouse_event(2, 0, 0, 0, [System.UIntPtr]::Zero)
    [ProbePointer]::mouse_event(4, 0, 0, 0, [System.UIntPtr]::Zero)
    $null = Wait-For 'Files pane hidden' { -not (Query-Name $root 'Search Files') }
    Open-View $root
    $menu = & (Join-Path $PSHOME 'pwsh.exe') -NoProfile -File "$PSScriptRoot/capture_windows_menu.ps1" -AppProcessId $app.Id -Output (Join-Path $Output '02-view-files-off.png')
    if ($LASTEXITCODE -ne 0) { throw 'Could not capture the changed View popup' }
    $menu | Set-Content (Join-Path $Output 'menu-files-off.json')
    Desktop-Keys '{ESC}'
    if ((Get-FileHash $Fixture).Hash -ne $before) { throw 'Fixture changed.' }
    @{
        status = 'passed'
        product_commit = $env:ARCFORGE_PROBE_SOURCE
        architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
        platform = [Environment]::OSVersion.VersionString
        view_menu = 'files-pane-hidden'
    } | ConvertTo-Json | Set-Content (Join-Path $Output 'replay.json')
} finally {
    if (-not $app.HasExited) { Stop-Process -Id $app.Id }
}
