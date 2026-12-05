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
function Save-Workspace([string]$file) {
    & (Join-Path $PSHOME 'pwsh.exe') -NoProfile -File "$PSScriptRoot/capture_windows_workspace.ps1" `
        -AppProcessId $app.Id -Title $title -IntegratedTitleBar -Output (Join-Path $Output $file)
    if ($LASTEXITCODE -ne 0) { throw "Could not capture $file" }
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
    Desktop-Keys '{F6}'
    $null = Wait-For 'focused Inspector' {
        $focused = [Windows.Automation.AutomationElement]::FocusedElement
        $focused.Current.Name -eq 'Inspector'
    }
    Save-Workspace '01-inspector.png'
    Desktop-Keys '{DOWN}'
    Desktop-Keys '{F6}'
    Desktop-Keys 'needle'
    $field = Wait-For 'Files field' { Query-Name $root 'Search Files' }
    $pattern = $field.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
    if ($pattern.Current.Value -ne 'needle' -or -not $field.Current.HasKeyboardFocus) {
        throw "Files search did not get the typed query (value: $($pattern.Current.Value))"
    }
    if ((-not (Query-Name $root 'Guide.txt')) -or (-not (Query-Name $root 'Notes.txt'))) {
        throw 'Files changed the archive table.'
    }
    Save-Workspace '02-files.png'
    if (-not $shell.AppActivate($app.Id)) { throw 'Could not reactivate ArcForge after capture' }
    Desktop-Keys '+{F6}'
    $null = Wait-For 'focused Inspector after leaving Files' {
        ([Windows.Automation.AutomationElement]::FocusedElement).Current.Name -eq 'Inspector'
    }
    Desktop-Keys '+{F6}'
    $null = Wait-For 'focused archive contents' {
        $focused = [Windows.Automation.AutomationElement]::FocusedElement
        $focused.Current.Name -eq 'Archive contents'
    }
    Desktop-Keys '{DOWN}'
    Save-Workspace '03-archive.png'
    if (-not $shell.AppActivate($app.Id)) { throw 'Could not reactivate ArcForge before View' }
    Desktop-Keys '%v'
    $menu = & (Join-Path $PSHOME 'pwsh.exe') -NoProfile -File "$PSScriptRoot/capture_windows_menu.ps1" -AppProcessId $app.Id -Output (Join-Path $Output '04-view-menu.png')
    if ($LASTEXITCODE -ne 0) { throw 'Could not capture the native View popup' }
    $menu | Set-Content (Join-Path $Output 'menu.json')
    $snapshot = $menu | ConvertFrom-Json
    $entries = $snapshot.menu_items -join ' '
    if ($entries -notmatch 'Focus Previous Pane' -or $entries -notmatch 'Focus Next Pane') {
        throw 'The View popup did not offer both pane commands'
    }
    $popup = [Windows.Automation.AutomationElement]::FromHandle([IntPtr][Int64]$snapshot.window_id)
    $type = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::MenuItem)
    $item = $popup.FindAll([Windows.Automation.TreeScope]::Descendants, $type) |
        Where-Object { $_.Current.Name -like 'Focus Previous Pane*' } | Select-Object -First 1
    if (-not $item) { throw 'Could not resolve the pane menu item bounds.' }
    $bounds = $item.Current.BoundingRectangle
    if (-not [ProbePointer]::SetCursorPos([int]($bounds.Left + $bounds.Width / 2), [int]($bounds.Top + $bounds.Height / 2))) {
        throw 'Could not move the pointer to Focus Previous Pane.'
    }
    [ProbePointer]::mouse_event(2, 0, 0, 0, [System.UIntPtr]::Zero)
    [ProbePointer]::mouse_event(4, 0, 0, 0, [System.UIntPtr]::Zero)
    $null = Wait-For 'Files focus after the View command' {
        (Query-Name $root 'Search Files').Current.HasKeyboardFocus
    }
    if ((Get-FileHash $Fixture).Hash -ne $before) { throw 'Fixture changed.' }
    @{
        status = 'passed'
        product_commit = $env:ARCFORGE_PROBE_SOURCE
        architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
        platform = [Environment]::OSVersion.VersionString
        query = $pattern.Current.Value
        view_menu = 'previous-pane-focuses-files'
    } | ConvertTo-Json | Set-Content (Join-Path $Output 'replay.json')
} finally {
    if (-not $app.HasExited) { Stop-Process -Id $app.Id }
}
