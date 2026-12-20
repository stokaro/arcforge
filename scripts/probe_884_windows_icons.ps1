# Windows 11 desktop, disposable hosted runner only.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Only use the clean hosted desktop.'
}
$out = (New-Item -ItemType Directory -Path "$env:RUNNER_TEMP\icons").FullName
$kit = Join-Path $env:LOCALAPPDATA 'Programs\ArcForge'
$fixtures = (New-Item -ItemType Directory -Path ([IO.Path]::Combine($env:SystemDrive+'\','Archives')) -Force).FullName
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
        Send-Chord 0 'Escape'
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
@'
from pathlib import Path
import zipfile, zlib, sys, re
target = Path(sys.argv[1])
target.mkdir(parents=True,exist_ok=True)
with zipfile.ZipFile(target/'Review.zip','w',zipfile.ZIP_DEFLATED) as z:
 z.writestr('Notes.txt','Archive notes.\n')
 z.writestr('Drawings/Guide.txt','Illustration guide.\n')
with zipfile.ZipFile(target/'Review.zip') as z:
 (target/'Recovery.zip').write_bytes((target/'Review.zip').read_bytes()[:z.start_dir])
(target/'Extracted/Drawings').mkdir(parents=True,exist_ok=True)
(target/'Extracted/Drawings/Guide.txt').write_text('Existing guide.\n')
(target/'Extracted/Notes.txt').write_text('Existing file.\n')
text = Path('tests/fixtures/split-zip-sets.hex').read_text()
for name in ['Field.z01', 'Field.z02', 'Field.zip']:
 segments = text.split(name+'\n',1)[1]
 enc = re.match(r'[A-Fa-f0-9\n]+(?=\n[A-Za-z]+\.|$)',segments).group()
 (target/name).write_bytes(zlib.decompress(bytes.fromhex(enc),-15))
'@ | python - "$fixtures"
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

Start-Review 'Review.zip'
Save-UI '01-workspace'
Press-Element (Wait-For 'Notes.txt' { Find-Row $workspace 'Notes.txt' } 14)
Save-UI '02-file'
Inspect 'checksum' {
    Select-Tab 'Info'
    Save-UI '03-inspector' 110
    Press-Element (Find-Named $workspace 'Checksum algorithm')
    Save-View '04-checksums'
    Send-Chord $app.Id 'Escape'
    Start-Sleep -Milliseconds 350
    $obs.checksumFocus=[System.Windows.Automation.AutomationElement]::FocusedElement.Current.Name
}
Select-Tab 'File'
Save-UI '05-return' 80
Inspect 'inspector' {
    Page-Inspector -2400
    Save-UI '06-closed'
    if(!(Press-Optional 'Filename and archive metadata')) {throw 'Missing disclosure'}
    Start-Sleep -Milliseconds 500
    Page-Inspector -1440
    Save-UI '07-open'
    if(!(Press-Optional "Override this entry's filename interpretation")) {throw 'Missing checkbox'}
    Save-UI '08-encoding'
    Press-Element (Find-Typed $workspace 'Filename encoding' ([System.Windows.Automation.ControlType]::ComboBox))
    Save-View '09-encoding-menu'
    Send-Chord $app.Id 'Home'
    Start-Sleep -Milliseconds 160
    Send-Chord $app.Id 'Down'
    Send-Chord $app.Id 'Enter'
    Save-UI '09-step' 930
    Press-Element (Find-Typed $workspace 'Apply' ([System.Windows.Automation.ControlType]::Button))
    Save-UI '09-choice' 1250
    Page-Inspector -2300
    Save-UI '09-inspector'
    Press-Element (Find-Typed $workspace 'Filename encoding' ([System.Windows.Automation.ControlType]::ComboBox))
    Save-View '09-inspector-menu'
    Send-Chord $app.Id 'Escape'
    Start-Sleep -Milliseconds 400
    Send-Chord $app.Id 'Space'
    Save-View '09-focus'
    Send-Chord $app.Id 'Escape'
}
Close-Sheets
Inspect 'command-list' {
    Focus-Window $workspace
    Send-Chord $app.Id 'Ctrl+Shift+P'
    Save-UI '10-commands' 1120
    Send-Chord $app.Id 'Tab'
    Send-Chord $app.Id 'End'
    Save-UI '11-commands-last'
    Send-Chord $app.Id 'Escape'
    Save-UI '12-closed'
}
Close-Sheets
Inspect 'review' {
    Open-Command 'Filename encoding'
    Save-UI '13-review'
    $front = [ArcForgeDesktop]::GetForegroundWindow()
    $button = Find-Typed $front 'Filename encoding' ([System.Windows.Automation.ControlType]::ComboBox)
    if($button) {
        $bounds=$button.Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($front, [int]($bounds.Left+$bounds.Width/2),[int]($bounds.Top+$bounds.Height/2),$true)
        Save-View '14-review-menu'
        Send-Chord $app.Id 'Escape'
    }
    Send-Chord $app.Id 'Escape'
}
Close-Sheets

Inspect 'extract' {
    Focus-Window $workspace
    Open-Command 'extract all'
    Save-View '15-folder'
    if([ArcForgeDesktop]::Title([ArcForgeDesktop]::GetForegroundWindow()) -notmatch 'folder'){throw 'Expected directory dialog'}
    Send-Chord $app.Id 'Alt+N'
    Start-Sleep -Milliseconds 220
    Send-Chord $app.Id 'Ctrl+A'
    [ArcForgeDesktop]::TypeText($app.Id, "$fixtures\Extracted")
    Send-Chord $app.Id 'Enter'
    Start-Sleep -Milliseconds 1300
    if([ArcForgeDesktop]::Title([ArcForgeDesktop]::GetForegroundWindow()) -match 'folder'){
        Send-Chord $app.Id 'Enter'
    }
    Save-UI '16-options' 1780
    $front=[ArcForgeDesktop]::GetForegroundWindow()
    if ([ArcForgeDesktop]::Title($front) -match 'Extract' -and (Find-Named $front 'Continue')) {
        Send-Chord $app.Id 'Enter'
        Save-UI '17-conflicts' 1670
    }
    Send-Chord $app.Id 'Escape'
}
Close-Sheets

End-Review
Inspect 'empty' {
    Start-Review 'Blank'
    Save-UI '18-empty'
    End-Review
}
Inspect 'split' {
    Start-Review 'Field.z01' 220
    Save-UI '19-archive'
    Select-Tab 'Info'
    Save-UI '20-volumes'
    Select-Tab 'File'
    Save-UI '21-return'
    End-Review
}
Inspect 'scan' {
    Start-Review 'Recovery.zip'
    Save-UI '22-repair'
    $h=[ArcForgeDesktop]::GetForegroundWindow()
    $b=Find-Named $h 'Scan for entries'
    if ($null -eq $b) { $b=Find-Named $h 'Scan for Entries' }
    if ($b) {
        $r=$b.Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($h,[int]($r.Left+$r.Width/2),[int]($r.Top+$r.Height/2),$true)
        Save-UI '23-recovered' 1550
    }
}
$obs | ConvertTo-Json -Depth 9 | Set-Content "$out\report.json"
