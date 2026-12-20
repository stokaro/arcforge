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
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hwnd,IntPtr order,int x,int y,int width,int height,uint flags);
    public static void Key(byte key, bool pressed) { keybd_event(key, 0, pressed ? 0u : 2u, UIntPtr.Zero); }
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
}
'@
$display = [ArcForgeDesktop]::Screen()
$obs = [ordered]@{desktop=(Get-DesktopIdentity); pages=[ordered]@{}; contrasts=[ordered]@{}; errors=@()}
function Save-View([string]$name, [int]$ms = 750,[switch]$Holding) {
    Start-Sleep -Milliseconds $ms
    $hwnd = [ArcForgeDesktop]::GetForegroundWindow()
    $obs.pages[$name] = [ordered]@{ title=[ArcForgeDesktop]::Title($hwnd); class=[ArcForgeDesktop]::ClassOf($hwnd); dpi=[IconView]::GetDpiForWindow($hwnd) }
    if (!$Holding) { [ArcForgeDesktop]::MovePointer(3,3) }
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
    '{"appearance":"light","window":{"width":950,"height":700},"pane_sizes":{"favorites":175,"inspector":250},"favorites_visible":false,"inspector_visible":false,"presets":[{"id":"desk-zip","name":"Make ZIP","value":{"version":1,"kind":"create","format":"zip"}},{"id":"desk-extract","name":"Unpack","value":{"version":1,"kind":"extract"}}],"drop_bar_presets":{"desk-zip":true,"desk-extract":true}}' | Set-Content "$set\settings.json"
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
$shell=New-Object -ComObject Shell.Application

# The File Explorer window that shows the folder, as the shell's own list
# of windows names it, as in the preview handler check. Its title is not
# the folder's name alone ("Inbox - File Explorer").
function Find-ShellWindow([string]$Folder) {
    foreach ($window in @($shell.Windows())) {
        try {
            if ($window.Document -and $window.Document.Folder.Self.Path -eq $Folder) { return $window }
        } catch { }
    }
    $null
}

function Find-FolderWindow([string]$Folder) {
    $window = Find-ShellWindow $Folder
    if ($window) { [IntPtr][long]$window.HWND }
}

# A File Explorer window of the folder, in front.
function Show-Explorer([string]$Folder, [string]$Select = $null) {
    $title = [IO.Path]::GetFileName($Folder)
    $explorerExe = Join-Path $env:SystemRoot 'explorer.exe'
    Start-Process -FilePath $explorerExe -ArgumentList "`"$Folder`""
    $handle = Wait-For "an Explorer window of $title" { Find-FolderWindow $Folder } 30
    if ($Select) {
        # explorer.exe /select left nothing selected on Windows Server 2025.
        # SVSI_SELECT | SVSI_DESELECTOTHERS | SVSI_ENSUREVISIBLE | SVSI_FOCUSED.
        Wait-For "Explorer to select $([IO.Path]::GetFileName($Select))" {
            $view = (Find-ShellWindow $Folder).Document
            $item = $view.Folder.ParseName([IO.Path]::GetFileName($Select))
            if ($item) { $view.SelectItem($item, 29) }
            @($view.SelectedItems()) | Where-Object { $_.Path -eq $Select }
        } 30 | Out-Null
    }
    Wait-For "Explorer in front" {
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $handle) { [void][ArcForgeDesktop]::SetForegroundWindow($handle) }
        [ArcForgeDesktop]::GetForegroundWindow() -eq $handle
    } | Out-Null
    Start-Sleep -Milliseconds 1200
    $handle
}


$folder = (New-Item -ItemType Directory -Path "$env:SystemDrive\Drop Tests").FullName
Copy-Item "$fixtures\Review.zip" "$folder\Review.zip"
[IO.File]::WriteAllText("$folder\Checklist.txt","Update the survey schedule."+[char]10)
$before = @(Get-ChildItem $folder -File | Get-FileHash | ForEach-Object Hash)

function Select-Source([IntPtr] $explorer, [string] $file) {
    $view = (Find-ShellWindow $folder).Document
    $view.SelectItem($view.Folder.ParseName($file),29)
    Start-Sleep -Milliseconds 550
    if (@($view.SelectedItems()).Count -ne 1 -or $view.SelectedItems().Item(0).Path -ne "$folder\$file") {
        throw 'Unexpected selection in File Explorer.'
    }
    $base = [IO.Path]::GetFileNameWithoutExtension($file)
    $items = (Get-Root $explorer).FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    foreach ($item in $items) {
        if (!$item.Current.IsOffscreen -and $item.Current.Name -in @($base,$file) -and $item.Current.ControlType.ProgrammaticName -in @('ControlType.ListItem','ControlType.DataItem')) {
            return $item.Current.BoundingRectangle
        }
    }
    View-Controls $explorer 'explorer'
    throw "File Explorer did not expose $file"
}
function Drag-File([int]$x,[int]$y,[int]$u,[int]$v,[string]$name) {
    [ArcForgeDesktop]::MovePointer($x,$y)
    Start-Sleep -Milliseconds 250
    [IconView]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
    try {
        Start-Sleep -Milliseconds 175
        for ($i=1;$i -le 40;$i++) {
            [ArcForgeDesktop]::MovePointer([int]($x+($u-$x)*$i/40),[int]($y+($v-$y)*$i/40))
            Start-Sleep -Milliseconds 33
        }
        Save-View "$name-hover" 1100 -Holding
    } finally { [IconView]::mouse_event(4,0,0,0,[UIntPtr]::Zero) }
    Save-UI "$name-result" 2700
}
try {
    Start-Review Blank
    Save-View '01-ready'
    $f=[ArcForgeDesktop]::FrameBounds($workspace)
    $xmid=[int](($f[0]+$f[2])/2)
    $ymid=[int](($f[1]+$f[3])/2)
    $explorer=Show-Explorer $folder
    [void][IconView]::ShowWindow($explorer,9)
    [void][IconView]::SetWindowPos($explorer,[IntPtr]::Zero,10,78,632,346,0x0040)
    Start-Sleep -Milliseconds 850
    foreach ($pick in @(
        @{name='02-test';file='Review.zip';dx=-112},
        @{name='03-create';file='Checklist.txt';dx=0},
        @{name='04-extract';file='Review.zip';dx=112}
    )) {
        Focus-Window $explorer
        $b=Select-Source $explorer $pick.file
        $name=$pick.name
        Save-View "$name-source" 320
        Drag-File ([int]($b.Left+43)) ([int]($b.Top+$b.Height/2)) ($xmid+$pick.dx+33) ($ymid+187) $name
        $front = [ArcForgeDesktop]::GetForegroundWindow()
        if ($front -eq $workspace -or $front -eq $explorer) {
            throw "Expected a new window for $name"
        }
        if ($name -eq '02-test') {Send-Chord $app.Id 'Enter'}
        else {Send-Chord $app.Id 'Escape'}
        Start-Sleep -Milliseconds 880
        Save-View "$name-return"
    }
    $after=@(Get-ChildItem $folder -File | Get-FileHash | ForEach-Object Hash)
    if (Compare-Object $before $after) {throw 'Input files changed'}
    $obs['filesUnchanged']=$true
    (Find-ShellWindow $folder).Quit()
    Save-View '05-close'
    Focus-Window $workspace
    End-Review
} catch {
    Save-View 'failure'
    Write-Error $_
    throw
}
