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
using System.ComponentModel;

public static class IconView {
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, int amount, UIntPtr extra);
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hwnd, int action);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hwnd, int x, int y, int w, int h, bool redraw);
    public static void Key(byte key, bool pressed) { keybd_event(key, 0, pressed ? 0u : 2u, UIntPtr.Zero); }
    [StructLayout(LayoutKind.Sequential)]
    struct HighContrast { public uint Size; public uint Flags; public IntPtr Scheme; }

    [DllImport("user32.dll", SetLastError = true)]
    static extern bool SystemParametersInfo(uint action, uint parameter, ref HighContrast value, uint update);
    public static bool HighContrastOn()
    {
        var value = new HighContrast { Size = (uint)Marshal.SizeOf<HighContrast>() };
        return SystemParametersInfo(0x0042, value.Size, ref value, 0) && (value.Flags & 1) != 0;
    }

    /// Turn high contrast on or off with the user's scheme, and tell
    /// every window.
    public static void SetHighContrast(bool on)
    {
        var value = new HighContrast { Size = (uint)Marshal.SizeOf<HighContrast>() };
        if (!SystemParametersInfo(0x0042, value.Size, ref value, 0))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SPI_GETHIGHCONTRAST");
        value.Flags = on ? value.Flags | 1u : value.Flags & ~1u;
        value.Scheme = IntPtr.Zero;
        if (!SystemParametersInfo(0x0043, value.Size, ref value, 0x0003))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SPI_SETHIGHCONTRAST");
    }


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
function Inspect([string]$name, [scriptblock]$body) {
    try { & $body } catch {
        $msg = "$name at $($_.InvocationInfo.ScriptLineNumber) - $($_.Exception.Message)"
        Write-Warning $msg
        $obs.errors += $msg
        Save-View "problem-$name"
        if ([ArcForgeDesktop]::ForegroundIsProcess($app.Id)) { Send-Chord 0 'Escape' }
    }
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

function Page-Inspector([int]$amount){
    [ArcForgeDesktop]::MovePointer(901,472)
    [IconView]::mouse_event(0x0800,0,0,$amount,[UIntPtr]::Zero)
    Start-Sleep -Milliseconds 750
}
function Select-Tab([string]$name) {
    $b = Find-Typed $workspace $name ([System.Windows.Automation.ControlType]::TabItem)
    Press-Element $b
}
function Save-UI([string]$name, [int]$ms=700) {
    Save-View $name $ms
    $front = [ArcForgeDesktop]::GetForegroundWindow()
    View-Controls $front $name
}
function Press-Optional([string]$name){
    $item=Find-Named $workspace $name
    if($null -eq $item -or $item.Current.IsOffscreen -or $item.Current.BoundingRectangle.Height -lt 3) { return $false }
    Press-Element $item
    return $true
}
function Open-Command([string]$query) {
    Send-Chord $app.Id 'Ctrl+Shift+P'
    $window = Wait-For 'Find a Command' { $w=[ArcForgeDesktop]::GetForegroundWindow(); if ($w -ne $workspace -and [ArcForgeDesktop]::ForegroundIsProcess($app.Id)) { $w } } 6
    Start-Sleep -Milliseconds 500
    [ArcForgeDesktop]::TypeText($app.Id, $query)
    Start-Sleep -Milliseconds 450
    Send-Chord $app.Id 'Enter'
    Start-Sleep -Milliseconds 850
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
    if($file -ne 'Recovery.zip'){ Focus-Window $workspace }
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

function Click-PanelItem([IntPtr]$h, $b){
    if (!$b) { throw 'Target on the active panel was missing' }
    $r=$b.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($h,[int]($r.Left+$r.Width/2),[int]($r.Top+$r.Height/2),$true)
    Start-Sleep -Milliseconds 400
}
$targets=@("$fixtures\Review.zip","$fixtures\Extracted\Notes.txt","$fixtures\Extracted\Drawings\Guide.txt")
$originalHashes = @(Get-FileHash -LiteralPath $targets | ForEach-Object Hash)
Start-Review 'Review.zip'
Save-View '01'
Inspect 'extract' {
    Focus-Window $workspace
    Open-Command 'extract all'
    $pick=Wait-For 'opened picker' {
        $p=[ArcForgeDesktop]::Find($app.Id,'Choose a folder for extraction',$true)
        if ($p -ne [IntPtr]::Zero) { $p }
    } 9
    # The disposable ARM image can put its WSL update offer in front of
    # the shell picker. Leave it alone until its countdown has elapsed.
    Start-Sleep -Seconds 5
    $until = [DateTime]::UtcNow.AddSeconds(88)
    while (Get-Process -Name wsl -ErrorAction SilentlyContinue) {
        if ([DateTime]::UtcNow -gt $until) { throw 'WSL prompt did not time out' }
        Start-Sleep -Milliseconds 750
    }
    Focus-Window $pick
    Save-UI '15-folder'
    $h=[ArcForgeDesktop]::GetForegroundWindow()
    if ([ArcForgeDesktop]::Title($h) -notmatch 'folder'){throw 'Expected directory dialog'}
    $item=Find-Named $h 'Extracted'
    Click-PanelItem $h $item
    Send-Chord 0 'Enter'
    Save-View '15-enter' 1250
    if([ArcForgeDesktop]::Title([ArcForgeDesktop]::GetForegroundWindow()) -match 'folder'){
        $h=[ArcForgeDesktop]::GetForegroundWindow()
        Click-PanelItem $h (Find-Named $h 'Select Folder')
    }
    Save-UI '16-options' 1950
    $front=[ArcForgeDesktop]::GetForegroundWindow()
    if ([ArcForgeDesktop]::Title($front) -notmatch 'Extract' -or $front -eq $workspace) {throw 'Expected extraction options'}
    $combo = Find-Named $front 'In a new folder'
    if ($combo) {
        $r = $combo.Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($front,[int]($r.Right-8),[int]($r.Top+$r.Height/2),$true)
    } else {throw 'Expected placement'}
    Start-Sleep -Milliseconds 420
    Save-View '16-placement' 350
    Send-Chord 0 'Home'
    Send-Chord 0 'Enter'
    Save-UI '16-direct' 850
    $continue = Find-Named $front 'Continue…'
    if(!$continue){ $continue = Find-Named $front 'Next' }
    if ($continue) {Click-PanelItem $front $continue} else { Send-Chord $app.Id 'Enter' }
    Save-UI '17-confirm' 1500
    $prompt = [ArcForgeDesktop]::GetForegroundWindow()
    $extract = Find-Named $prompt 'Extract'
    if($extract -and !$extract.Current.IsEnabled){ Save-UI '17-conflicts' 650 }
    elseif($extract -and $prompt -ne $workspace -and [ArcForgeDesktop]::Title($prompt) -notmatch 'Existing'){
        Click-PanelItem $prompt $extract
        Save-UI '17-conflicts' 1800
    }
    $last = [ArcForgeDesktop]::GetForegroundWindow()
    if ([ArcForgeDesktop]::Title($last) -match 'Existing') {
        Save-UI '18-existing'
        $zero = Get-Content -Raw -LiteralPath "$out\18-existing.txt"
        if ($zero -notmatch '0 of 2 chosen' -or ($zero -split 'Choose an action').Length -lt 3) {
            throw 'Both selections should still be pending'
        }
        $pending = (Find-Named $last 'Choose an action').Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($last,[int]($pending.Right-10),[int]($pending.Top+$pending.Height/2),$true)
        Start-Sleep -Milliseconds 425
        Send-Chord 0 'Down'
        Send-Chord 0 'Enter'
        Save-UI '19-chosen' 1250
        $one = Get-Content -Raw -LiteralPath "$out\19-chosen.txt"
        if ($one -notmatch '1 of 2 chosen' -or $one -notmatch 'Choose an action' -or $one -notmatch 'Replace') {
            throw 'Expected Replace on one file and one pending choice'
        }
    } else { throw 'Expected the existing items window' }
    Send-Chord 0 'Escape'
}
Close-Sheets
$original = Get-Content -Raw -LiteralPath "$fixtures\Extracted\Notes.txt"
if($original.Trim() -ne 'Existing file.' -or (Get-Content -Raw -LiteralPath "$fixtures\Extracted\Drawings\Guide.txt").Trim() -ne 'Existing guide.') {
    throw 'The target files changed'
}
$kept = @(Get-FileHash -LiteralPath $targets | ForEach-Object Hash)
if (Compare-Object $originalHashes $kept) { throw 'Input or destination changed after Cancel' }
$obs['originals']='Archive and both files unchanged'
End-Review
$obs | ConvertTo-Json -Depth 9 | Set-Content "$out\report.json"
if ($obs.errors.Count -gt 0){ throw "Incomplete review" }
