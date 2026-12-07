param([string]$Application, [string]$Fixture, [string]$Output, [switch]$StandardMenu)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Use an isolated hosted desktop.'
}

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type @'
using System.Runtime.InteropServices;
public static class ProbePointer {
    [DllImport("user32.dll")] public static extern System.IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern System.IntPtr GetMenu(System.IntPtr window);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, System.UIntPtr extra);
}
'@
$settings = Join-Path $Output 'settings'
New-Item -ItemType Directory -Force $settings | Out-Null
Set-Content (Join-Path $settings 'settings.json') '{"appearance":"light","favorites_visible":true,"inspector_visible":true,"window":{"width":880,"height":600}}'
$env:ARCFORGE_PORTABLE_HOME = $settings
$env:ARCFORGE_PROBE_STANDARD_WINDOWS_MENU = if ($StandardMenu) { '1' } else { '0' }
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
    $null = Wait-For 'foreground ArcForge' {
        [ProbePointer]::GetForegroundWindow() -eq $window
    }
    $menuAttached = [ProbePointer]::GetMenu($window) -ne [IntPtr]::Zero
    if ($menuAttached -ne [bool]$StandardMenu) { throw 'Unexpected Win32 menu attachment mode.' }
    $observer = Join-Path $PSHOME 'pwsh.exe'
    $workspaceArguments = @{
        AppProcessId = [uint32]$app.Id
        Title = $title
        Output = (Join-Path $Output '01-workspace.png')
        IntegratedTitleBar = (-not $StandardMenu)
    }
    & "$PSScriptRoot/capture_windows_workspace.ps1" @workspaceArguments |
        Set-Content (Join-Path $Output 'workspace.json')
    if ($LASTEXITCODE -ne 0) { throw 'The DWM workspace could not be captured.' }
    if ([ProbePointer]::GetForegroundWindow() -ne $window) { throw 'ArcForge lost focus before View.' }
    Open-View $root
    $menu = & $observer -NoProfile -File "$PSScriptRoot/capture_windows_appearance_probe.ps1" `
        -AppProcessId $app.Id -Output (Join-Path $Output '02-view.png') `
        -AppearanceOutput (Join-Path $Output '03-appearance-submenu.png')
    if ($LASTEXITCODE -ne 0) { throw 'The native Appearance submenu could not be captured.' }
    $snapshot = $menu | ConvertFrom-Json
    if ($snapshot.appearance.status -ne 'captured' -or $snapshot.appearance.process_id -ne $app.Id -or
        $snapshot.appearance.menu_handle -eq $snapshot.appearance.parent_menu_handle) {
        throw 'Appearance does not belong to the observed Win32 menu.'
    }
    $snapshot.menu_backend = if ($StandardMenu) { 'Win32 attached HMENU' } else { 'TrackPopupMenuEx' }
    $snapshot | ConvertTo-Json -Depth 7 | Set-Content (Join-Path $Output 'menu.json')
    $expectedChoices = @('Use system setting', 'Light', 'Dark')
    foreach ($choice in $expectedChoices) {
        if ($choice -cnotin $snapshot.appearance.menu_items) { throw "Appearance lacks $choice." }
    }
    if ([ProbePointer]::GetForegroundWindow() -ne $window) { throw 'ArcForge lost focus before Escape.' }
    Desktop-Keys '{ESC}'
    Desktop-Keys '{ESC}'
    if ((Get-FileHash $Fixture).Hash -ne $before) { throw 'Fixture changed.' }
    @{
        status = 'passed'
        product_commit = $env:ARCFORGE_PROBE_SOURCE
        architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
        platform = [Environment]::OSVersion.VersionString
        theme = 'Light'
        native_menu_bar_attached = $menuAttached
        appearance = $expectedChoices
        archive_unchanged = $true
    } | ConvertTo-Json | Set-Content (Join-Path $Output 'replay.json')
} finally {
    if (-not $app.HasExited) { Stop-Process -Id $app.Id }
}
