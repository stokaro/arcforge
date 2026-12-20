# Windows 11 desktop, disposable hosted runner only.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Only use the clean hosted desktop.'
}
$out = (New-Item -ItemType Directory -Path "$env:RUNNER_TEMP\icons").FullName
$kit = Join-Path $env:LOCALAPPDATA 'Programs\ArcForge'
$fixtures = [IO.Path]::Combine($env:SystemDrive+'\','Archives')
$settings = (New-Item -ItemType Directory -Path "$env:RUNNER_TEMP\preferences").FullName
. "$PSScriptRoot\windows_desktop_input.ps1"
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class IconView {
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, int amount, UIntPtr extra);
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hwnd, int action);
    public static void Key(byte key, bool pressed) { keybd_event(key, 0, pressed ? 0u : 2u, UIntPtr.Zero); }
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
}
'@
$display = [ArcForgeDesktop]::Screen()
$obs = [ordered]@{desktop=(Get-DesktopIdentity); pages=[ordered]@{}; contrasts=[ordered]@{}; errors=@()}
function Save-View([string]$name, [int]$ms = 750) {
    Start-Sleep -Milliseconds $ms
    $hwnd = [ArcForgeDesktop]::GetForegroundWindow()
    $obs.pages[$name] = [ordered]@{ title=[ArcForgeDesktop]::Title($hwnd); class=[ArcForgeDesktop]::ClassOf($hwnd); dpi=[IconView]::GetDpiForWindow($hwnd) }
    [ArcForgeDesktop]::MovePointer(3,3)
    Start-Sleep -Milliseconds 180
    $bmp = [Drawing.Bitmap]::new($display[0], $display[1])
    try {
        $draw = [Drawing.Graphics]::FromImage($bmp)
        try { $draw.CopyFromScreen(0,0,0,0,$bmp.Size) } finally { $draw.Dispose() }
        $bmp.Save("$out\$name.png",[Drawing.Imaging.ImageFormat]::Png)
        Write-Host "Recorded $name"
    } finally { $bmp.Dispose() }
    $obs | ConvertTo-Json -Depth 9 | Set-Content -Path "$out\report.json"
}
function Focus-Window([IntPtr]$h) {
    if (!$h.ToInt64()) { throw 'No window' }
    [IconView]::Key(18,$true)
    [IconView]::Key(18,$false)
    [void][ArcForgeDesktop]::SetForegroundWindow($h)
    Start-Sleep -Milliseconds 400
    if ([ArcForgeDesktop]::GetForegroundWindow() -ne $h) { throw 'The target did not come forward.' }
}
function Press-Element($item) {
    if ($null -eq $item -or $item.Current.IsOffscreen -or -not $item.Current.IsEnabled) { throw 'Cannot click the requested element.' }
    $b = $item.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($workspace, [int]($b.Left+$b.Width/2),[int]($b.Top+$b.Height/2),$true)
}
function View-Controls([IntPtr]$h,[string]$name) {
    $controls = (Get-Root $h).FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    $controls | ForEach-Object { "$($_.Current.ControlType.ProgrammaticName) $($_.Current.Name) $($_.Current.BoundingRectangle)" } | Set-Content "$out\$name.txt"
}
python -B ./screenshots/desktop-control-review/fixtures.py "$fixtures"
if ($LASTEXITCODE) {throw 'Failed to build test archives'}
# Same first-sign-in hosts as the monitor replay. Only this disposable
# account is on the image. Never confirm a privacy choice.
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:ImageOS -notmatch 'win11-') { throw 'Expected a hosted Windows 11 desktop' }
if ([ArcForgeDesktop]::Title([ArcForgeDesktop]::GetForegroundWindow()) -eq 'Microsoft account') {
    $hosts = @('WWAHost','CloudExperienceHostBroker','UserOOBEBroker','CloudExperienceHost')
    foreach ($item in @(Get-Process -Name $hosts -ErrorAction SilentlyContinue)) {
        if ($item.SessionId -eq (Get-Process -Id $PID).SessionId) {
            $item.Kill()
            [void]$item.WaitForExit(5000)
        }
    }
}
Start-Sleep -Seconds 3
Send-Chord 0 'Escape'
Start-Sleep -Milliseconds 900
Send-Chord 0 'Win+Ctrl+D'
Start-Sleep -Seconds 2
Save-View '00-desktop' 500
Send-Chord 0 'Escape'
function Select-Tab([string]$name) {
    $b = Find-Typed $workspace $name ([System.Windows.Automation.ControlType]::TabItem)
    Press-Element $b
}
function Save-UI([string]$name, [int]$ms=700) {
    Save-View $name $ms
    $front = [ArcForgeDesktop]::GetForegroundWindow()
    View-Controls $front $name
}
function Close-Sheets {
    foreach ($turn in 1..5) {
        if (![ArcForgeDesktop]::ForegroundIsProcess($app.Id)) { break }
        if ([ArcForgeDesktop]::GetForegroundWindow() -eq $workspace) { break }
        Send-Chord $app.Id 'Escape'
        Start-Sleep -Milliseconds 380
    }
}
function Start-Review([string]$file,[int]$panel=307) {
    $set=New-Item -ItemType Directory -Path (Join-Path $settings ($file.Replace('.','_'))) -Force
    @{appearance='light';window=@{width=1100;height=710};pane_sizes=@{favorites=215;inspector=$panel}} |
        ConvertTo-Json -Depth 4 | Set-Content "$set\settings.json"
    $start=[Diagnostics.ProcessStartInfo]::new("$kit\arcforge.exe")
    $start.UseShellExecute=$false
    $start.Environment['ARCFORGE_PORTABLE_HOME']=$set.FullName
    if($file -ne 'Blank') {
        $start.ArgumentList.Add('--')
        $start.ArgumentList.Add("$fixtures\$file")
    }
    $script:app=[Diagnostics.Process]::Start($start)
    $script:workspace=Wait-For 'ArcForge application' {
        $h=[ArcForgeDesktop]::Find($app.Id,'ArcForge',$false)
        if ($h -ne [IntPtr]::Zero){$h}
    } 40
    [void][IconView]::ShowWindow($workspace,3)
    if($file -notin @('Recovery.zip','Partial.zip')){ Focus-Window $workspace }
    Start-Sleep -Milliseconds 1700
}
function End-Review {
    if ($app.HasExited){return}
    Close-Sheets
    if ([ArcForgeDesktop]::GetForegroundWindow() -eq $workspace) {
        Send-Chord $app.Id 'Alt+F4'
        if($app.WaitForExit(4800)){return}
    }
    throw "Application is still open"
}

function Confirm-Workspace {
    if ($app.HasExited -or [ArcForgeDesktop]::GetForegroundWindow() -ne $workspace) {
        throw 'The scan result was not in the foreground.'
    }
}
foreach ($case in @(
    @{archive='Recovery.zip';result='recovered';record='full-info'},
    @{archive='Partial.zip';result='partial';record='partial-info'}
)) {
    $file = $case.archive
    $path = Join-Path $fixtures $file
    $hash = (Get-FileHash $path).Hash
    try {
        Start-Review $file
        Save-UI ($case.result+'-offer')
        $button = Wait-For 'Scan for entries' {
            $h = [ArcForgeDesktop]::GetForegroundWindow()
            if ([ArcForgeDesktop]::ForegroundIsProcess($app.Id)) {
                $b = Find-Named $h 'Scan for entries'
                if ($null -eq $b) { $b = Find-Named $h 'Scan for Entries' }
                if ($b) { $b }
            }
        } 14
        $r = $button.Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt([ArcForgeDesktop]::GetForegroundWindow(),[int]($r.Left+$r.Width/2),[int]($r.Top+$r.Height/2),$true)
        [void](Wait-For 'Scan results' { Find-Row $workspace 'Notes.txt' } 20)
        Confirm-Workspace
        Save-UI $case.result 1050
        Confirm-Workspace
        Select-Tab 'Info'
        Save-UI $case.record 1050
        Confirm-Workspace
        End-Review
        if ((Get-FileHash $path).Hash -ne $hash) { throw 'Input archive changed' }
        $obs[$case.result] = 'Input unchanged'
    } catch {
        Save-View 'failure'
        throw
    } finally {
        $obs | ConvertTo-Json -Depth 9 | Set-Content "$out\report.json"
    }
}

$path = Join-Path $fixtures 'Survey.zip'
python -B ./screenshots/formatted-preview/field.py "$path"
if ($LASTEXITCODE) {throw 'Failed to build survey fixture'}
$hash = (Get-FileHash $path).Hash
try {
    Start-Review 'Survey.zip' 372
    Press-Element (Wait-For 'Schedule.html' { Find-Row $workspace 'Schedule.html' } 14)
    Save-UI '01-rendered' 1850
    Confirm-Workspace
    $button = Wait-For 'Text view' { Find-Named $workspace 'Text (UTF-8)' } 8
    Press-Element $button
    Save-UI '02-text' 900
    Confirm-Workspace
    Press-Element (Find-Named $workspace 'Rendered')
    Save-UI '03-restored' 1300
    Confirm-Workspace
    $r = (Find-Named $workspace 'Text (UTF-8)').Current.BoundingRectangle
    [ArcForgeDesktop]::MovePointer([int]($r.Left + 26),[int]($r.Bottom + 76))
    [IconView]::mouse_event(0x0800,0,0,-240,[UIntPtr]::Zero)
    Save-UI '04-table' 1300
    Confirm-Workspace
    End-Review
    if ((Get-FileHash $path).Hash -ne $hash) { throw 'Input archive changed' }
    $obs.survey = 'Input unchanged'
} catch {
    Save-View 'failure-html'
    throw
} finally {
    $obs | ConvertTo-Json -Depth 9 | Set-Content "$out\report.json"
}
