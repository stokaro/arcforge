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
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hwnd, int action);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hwnd, int x, int y, int w, int h, bool redraw);
    delegate bool EachChild(IntPtr window, IntPtr value);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EachChild callback, IntPtr arg);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, System.Text.StringBuilder buf, int size);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowLong(IntPtr hwnd, int index);
    [StructLayout(LayoutKind.Sequential)] struct Bounds { public int Left,Top,Right,Bottom; }
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out Bounds r);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr hwnd, uint what, IntPtr w, IntPtr l);
    [StructLayout(LayoutKind.Sequential)] struct ComboInfo {
        public uint Size;
        public Bounds Item, Button;
        public uint State;
        public IntPtr Combo, Edit, List;
    }
    [DllImport("user32.dll")] static extern bool GetComboBoxInfo(IntPtr combo, ref ComboInfo details);
    [StructLayout(LayoutKind.Sequential)]
    struct GuiThreadInfo {
        public int Size;
        public uint Flags;
        public IntPtr Active,Focus,Capture,MenuOwner,MoveSize,Caret;
        public Bounds CaretBounds;
    }
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread, ref GuiThreadInfo info);
    [DllImport("user32.dll")] static extern bool IsChild(IntPtr parent, IntPtr child);
    public static int[] Picker(IntPtr window) {
        uint t=GetWindowThreadProcessId(window, out uint pid);
        var info=new GuiThreadInfo{ Size=Marshal.SizeOf<GuiThreadInfo>() };
        var name=new System.Text.StringBuilder(256);
        if(t==0 || !GetGUIThreadInfo(t,ref info) || !IsChild(window,info.Focus)
           || GetWindowThreadProcessId(info.Focus,out uint who)!=t || who!=pid
           || !IsWindowVisible(info.Focus) || GetClassName(info.Focus,name,256)==0
           || !name.ToString().Equals("ComboBox",StringComparison.OrdinalIgnoreCase)
           || !GetWindowRect(info.Focus, out var r)) throw new InvalidOperationException("Expected a visible native combo box with keyboard focus.");
        return new[]{r.Right-10,(r.Top+r.Bottom)/2};
    }
    public static int[] OpenStyle(IntPtr window, int index) {
        IntPtr combo=IntPtr.Zero;
        EnumChildWindows(window, (hwnd,_) => {
            var name=new System.Text.StringBuilder(256);
            GetClassName(hwnd,name,256);
            if (IsWindowVisible(hwnd) && name.ToString().Equals("ComboBox",StringComparison.OrdinalIgnoreCase)
                && SendMessage(hwnd,0x157,IntPtr.Zero,IntPtr.Zero)!=IntPtr.Zero) {
                combo=hwnd;
                return false;
            }
            return true;
        },IntPtr.Zero);
        var ci=new ComboInfo{ Size=(uint)Marshal.SizeOf<ComboInfo>() };
        if (combo==IntPtr.Zero || !GetComboBoxInfo(combo,ref ci) || !IsWindowVisible(ci.List)
            || !GetWindowRect(ci.List,out var r)) throw new InvalidOperationException("The native list is closed");
        int Query(IntPtr w,uint m) => (int)SendMessage(w,m,IntPtr.Zero,IntPtr.Zero);
        int height=Query(ci.List,0x1A1), count=Query(ci.List,0x18B);
        if (count < 2 || count > 3 || index>=count || height<8 || r.Bottom-r.Top<height*count)
            throw new InvalidOperationException("Unexpected combo list size "+count+" x "+height);
        return new[]{(r.Left+r.Right)/2, r.Top+height*index+height/2, Query(combo,0x147),
                     Query(ci.List,0x188),Query(ci.List,0x19F),height,count};
    }
    public static int[][] Samples(IntPtr window) {
        var items=new System.Collections.Generic.List<int[]>();
        EnumChildWindows(window, (hwnd,_) => {
            var name=new System.Text.StringBuilder(256);
            GetClassName(hwnd,name,256);
            if (IsWindowVisible(hwnd) && string.Equals(name.ToString(),"Static",StringComparison.OrdinalIgnoreCase)
                && (GetWindowLong(hwnd,-16) & 31)==3 && GetWindowRect(hwnd,out var r)
                && SendMessage(hwnd,0x0171,IntPtr.Zero,IntPtr.Zero)!=IntPtr.Zero) {
                items.Add(new[]{r.Left,r.Top,r.Right-r.Left,r.Bottom-r.Top});
            }
            return true;
        },IntPtr.Zero);
        items.Sort((a,b)=>a[0].CompareTo(b[0]));
        return items.ToArray();
    }
    public static void Key(byte key, bool pressed) { keybd_event(key, 0, pressed ? 0u : 2u, UIntPtr.Zero); }
}
'@
$display = [ArcForgeDesktop]::Screen()
$obs = [ordered]@{desktop=(Get-DesktopIdentity); pages=[ordered]@{}; contrasts=[ordered]@{}; errors=@()}
function Save-View([string]$name, [int]$ms = 750) {
    Start-Sleep -Milliseconds $ms
    if ($name -match '^(26|27|29|30)-') { Resume-View $script:window }
    if ($name -match '^(25|28|31)-') { Resume-View $script:explorer }
    $hwnd = [ArcForgeDesktop]::GetForegroundWindow()
    $obs.pages[$name] = [ordered]@{ title=[ArcForgeDesktop]::Title($hwnd); class=[ArcForgeDesktop]::ClassOf($hwnd); dpi=[IconView]::GetDpiForWindow($hwnd) }
    if (!$name.EndsWith('-mouse')) { [ArcForgeDesktop]::MovePointer(3,3) }
    Start-Sleep -Milliseconds 180
    $x=0; $y=0; $w=$display[0]; $h=$display[1]
    if ($name -match '^(26|27|29|30)-') {
        if ($hwnd -ne $script:window) { throw "Window not active" }
        $b=[ArcForgeDesktop]::FrameBounds($hwnd)
        $x=$b[0]; $y=$b[1]; $w=$b[2]-$x; $h=$b[3]-$y
        if ($x -lt 0 -or $y -lt 0 -or $b[2] -gt $display[0] -or $b[3] -gt $display[1]) { throw "Frame out of bounds" }
    }
    $obs.pages[$name].capture=@($x,$y,$w,$h)
    $bmp = [Drawing.Bitmap]::new($w,$h)
    try {
        $draw = [Drawing.Graphics]::FromImage($bmp)
        try { $draw.CopyFromScreen($x,$y,0,0,$bmp.Size) } finally { $draw.Dispose() }
        if ($name -match '^(26|27|29|30)-' -and [ArcForgeDesktop]::GetForegroundWindow() -ne $script:window) { throw "Window lost focus during $name" }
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
function View-Controls([IntPtr]$h,[string]$name) {
    $controls = (Get-Root $h).FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    $controls | ForEach-Object { "$($_.Current.ControlType.ProgrammaticName) $($_.Current.Name) $($_.Current.BoundingRectangle)" } | Set-Content "$out\$name.txt"
}
@'
from pathlib import Path
import bz2, gzip, lzma, zlib, tarfile, zipfile, sys
a = Path(sys.argv[1])
payload = b"ArcForge test file.\n"*15
with zipfile.ZipFile(a/"Studio Pack.zip","w",zipfile.ZIP_DEFLATED) as z:
 z.write("assets/brand/macos/ArcForge.icon/Assets/Pangolin.png","Pangolin.png")
 z.writestr("Notes.txt",payload)
 z.writestr("Drawings/Archive.txt",payload)
with tarfile.open(a/"Drawings.tar","w") as t:
 t.add("assets/brand/arcforge.svg","ArcForge.svg")
for name, encode in [("Guide.bz2",bz2.compress),("Notes.gz",gzip.compress),("Banners.xz",lzma.compress),("Type.zz",zlib.compress)]:
 (a/name).write_bytes(encode(payload))
(a/"Model.lzma").write_bytes(lzma.compress(payload,format=lzma.FORMAT_ALONE))
'@ | python - "$fixtures"
if ($LASTEXITCODE) { throw 'Fixture failed.' }
& 7z a -t7z "$fixtures\Logos.7z" assets/brand/arcforge.svg | Out-Null
& makecab.exe assets\brand\arcforge.svg "$fixtures\Website.cab" | Out-Null
$obs.icons = [ordered]@{}
foreach ($ext in @('zip','7z','tar','xz','lzma','gz','bz2','cab','zz')) {
    $p = Get-Item -LiteralPath 'HKCU:\Software\Stokaro\ArcForge\Capabilities\FileAssociations'
    $prog = $p.GetValue(".$ext")
    $obs.icons[$ext]=[ordered]@{ class=$prog; resource=if($prog){(Get-Item -LiteralPath "HKCU:\Software\Classes\$prog\DefaultIcon").GetValue('')} }
}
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

@{appearance='light';window=@{width=1100;height=710};pane_sizes=@{favorites=215;inspector=310}} |
    ConvertTo-Json -Depth 4 | Set-Content "$settings\settings.json"
$start=[Diagnostics.ProcessStartInfo]::new("$kit\arcforge.exe")
$start.UseShellExecute=$false
$start.Environment['ARCFORGE_PORTABLE_HOME']=$settings
$start.ArgumentList.Add('--')
$start.ArgumentList.Add("$fixtures\Studio Pack.zip")
# Windows 11 ARM64 may bring its WSL setup console forward a few
# minutes after sign-in. Only minimize that exact runner prompt.
# Never send a key to another app or repeat a delivered key.
function Resume-View([IntPtr]$expected) {
    $popup = [ArcForgeDesktop]::GetForegroundWindow()
    if ([ArcForgeDesktop]::ClassOf($popup) -notin @('CASCADIA_HOSTING_WINDOW_CLASS','ConsoleWindowClass') -or
        $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:ImageOS -notmatch 'win11-') { return }
    $wsl="$env:SystemRoot\System32\wsl.exe"
    $caption=[ArcForgeDesktop]::Title($popup)
    $tabs=@((Get-Root $popup).FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) | Where-Object { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.TabItem' })
    if ($caption -eq $wsl -or ($caption -eq 'Windows Terminal' -and $tabs.Count -eq 1 -and $tabs[0].Current.Name -eq $wsl)) {
        Write-Host "Restoring the replay after WSL setup took focus."
        [void][IconView]::ShowWindow($popup,6)
        Start-Sleep -Milliseconds 500
        [void][ArcForgeDesktop]::SetForegroundWindow($expected)
        $null = Wait-For 'previous foreground window' { [ArcForgeDesktop]::GetForegroundWindow() -eq $expected } 6
        Start-Sleep -Milliseconds 600
    }
}
function Press([string]$Chord) {
    $currentSettings = [ArcForgeDesktop]::Find($app.Id, 'ArcForge Settings', $true)
    if ($currentSettings -ne [IntPtr]::Zero) { Resume-View $currentSettings } else { Resume-View $workspace }
    Send-Chord $app.Id $Chord
}
function Wait-Window([string]$Title) {
    $found = Wait-For "the $Title window" {
        $handle = [ArcForgeDesktop]::Find($app.Id, $Title, $true)
        if ($handle -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $handle -and
            [ArcForgeDesktop]::Owner($handle) -eq $workspace -and [ArcForgeDesktop]::ClassOf($handle) -eq '#32770' -and
            (Get-NativeFocus $handle)) { $handle }
    }
    Start-Sleep -Milliseconds 400
    $found
}

function Wait-Workspace([string]$Cause) {
    $null = Wait-For "the archive window after $Cause" { [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace }
    Start-Sleep -Milliseconds 400
}

function Move-NativeFocus([IntPtr]$Window, [string]$Chord, [scriptblock]$Probe, [int]$Maximum = 40) {
    for ($i = 0; $i -le $Maximum; $i++) {
        $focus = Get-NativeFocus $Window
        if ($focus -and (& $Probe $focus)) { return $focus }
        if ($i -lt $Maximum) {
            Press $Chord
            Start-Sleep -Milliseconds 120
        }
    }
    throw "$Chord did not reach the control. The focus stayed at $(Get-NativeFocus $Window | ConvertTo-Json -Compress)."
}

function Test-Item($Focus, [string]$Pattern) { $Focus.Contains('item') -and $Focus.item -match $Pattern }

function Open-Page([IntPtr]$Window, [string]$Page) {
    $null = Move-NativeFocus $Window 'Shift+Tab' { param($focus) $focus.Contains('name') -and $focus.name -ceq 'Pages' }
    Press 'Home'
    $focus = Move-NativeFocus $Window 'Down' { param($focus) Test-Item $focus "^$([regex]::Escape($Page))$" } 12
    Start-Sleep -Milliseconds 500
    $focus
}

$classes = @{}
foreach ($line in (Get-Content 'assets/brand/documents.txt')) {
    if (!$line -or $line.StartsWith('#')) { continue }
    $parts=$line -split '\s+'
    $classes['ArcForge.'+($parts[1] -replace '[^a-zA-Z0-9]','')]=[int]$parts[0]
}
function Test-Series([int]$offset) {
    $count=0
    foreach ($class in $classes.Keys) {
        $base="HKCU:\Software\Classes\$class"
        if (!(Test-Path -LiteralPath "$base\shell\open\command")) { continue }
        $count++
        $command=(Get-Item -LiteralPath "$base\shell\open\command").GetValue('')
        $icon=(Get-Item -LiteralPath "$base\DefaultIcon").GetValue('')
        if ($command -ne ('"'+$kit+'\arcforge.exe" -- "%1"')){throw "Unexpected command for $class"}
        if ($icon -ne ('"'+$kit+'\arcforge.exe",-'+($offset+$classes[$class]))) {return $false}
    }
    if ($count -ne $classes.Count) { throw "$count of $($classes.Count) classes registered." }
    $true
}
function Choices {
    $cap=(Get-Item -LiteralPath 'HKCU:\Software\Stokaro\ArcForge\Capabilities\FileAssociations')
    foreach ($ext in ($cap.GetValueNames()|Sort-Object)) {
        $choice = Get-ItemPropertyValue -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\$ext\UserChoice" -Name ProgId -ErrorAction SilentlyContinue
        $prog=(Get-Item -LiteralPath "Registry::HKEY_CLASSES_ROOT\$ext" -ErrorAction SilentlyContinue)
        $handler=if ($prog) {$prog.GetValue('')}
        "$ext $($cap.GetValue($ext)) $choice $handler"
    }
}
function Start-Review {
    $script:app=[Diagnostics.Process]::Start($start)
    $script:workspace=Wait-For 'opened ArcForge' {
        $h=[ArcForgeDesktop]::Find($app.Id, ' - ArcForge',$false)
        if ($h -ne [IntPtr]::Zero) { $h }
    } 40
    Focus-Window $workspace
    Start-Sleep -Milliseconds 1400
}
function Open-Icons([string]$name) {
    Focus-Window $workspace
    Press 'Ctrl+Comma'
    $script:window = Wait-Window 'ArcForge Settings'
    $null = Open-Page $window 'Formats'
    Start-Sleep -Milliseconds 700
    Save-View $name
    View-Controls $window $name
    $focus = Move-NativeFocus $window 'Tab' { param($focus) $focus.Contains('class') -and $focus.class -eq 'ComboBox' } 12
    $obs.pages[$name].focus=$focus
    Write-Host "Icon menu focus $($focus|ConvertTo-Json -Compress)"
    if (!$focus.Contains('name') -or $focus.name -notlike 'File Explorer icons*') { throw 'Expected the named file icon control' }
    $expectedStyle = if ($name -eq '26-formats') { 'Zipped folders' } else { 'Documents' }
    if (!$focus.Contains('value') -or $focus.value -cne $expectedStyle) { throw "Expected $expectedStyle in the settings window" }
}
function Test-Samples([string]$name,[int]$expected) {
    $areas=[IconView]::Samples($window)
    foreach ($r in $areas) {
        $r[0] -= $obs.pages[$name].capture[0]
        $r[1] -= $obs.pages[$name].capture[1]
    }
    $obs.pages[$name].samples=$areas
    $obs.pages[$name].sample_series=$expected
    Write-Host "Samples $name $($areas|ConvertTo-Json -Compress)"
    if ($areas.Length -ne 3) {throw "Expected three actual SS_ICON controls on $name"}
    $side=[Math]::Round(48*$obs.pages[$name].dpi/96)
    foreach ($r in $areas) {
        if ($r[2] -ne $side -or $r[3] -ne $side) {throw "Expected a $side px sample on $name"}
    }
}
function Test-PreviewMatch([string]$a,[string]$b) {
    $first=[Drawing.Bitmap]::new("$out\$a.png")
    $second=[Drawing.Bitmap]::new("$out\$b.png")
    try {
        for ($i=0;$i -lt 3;$i++) {
            $r=$obs.pages[$a].samples[$i]
            $s=$obs.pages[$b].samples[$i]
            for ($x=0;$x -lt $r[2];$x++) {
                for ($y=0;$y -lt $r[3];$y++) {
                    if ($first.GetPixel(($r[0]+$x),($r[1]+$y)).ToArgb() -ne $second.GetPixel(($s[0]+$x),($s[1]+$y)).ToArgb()) {throw "The pixels in sample $i differ between $a and $b at $x,$y"}
                }
            }
        }
        Write-Host "All three native samples match in $a and $b"
    } finally { $first.Dispose(); $second.Dispose() }
}
function Pick-Style([string]$name,[int]$offset) {
    $before=100-$offset
    $focus = Get-NativeFocus $window
    if ($focus.class -ne 'ComboBox' -or $focus.name -notlike 'File Explorer icons*') { throw 'Expected native picker focus' }
    $point=[IconView]::Picker($window)
    [ArcForgeDesktop]::ClickAt($window,$point[0],$point[1],$true)
    Save-View ($name+'-choices') 500
    Test-Samples ($name+'-choices') $before
    $target = [int]($offset -eq 100)
    $position=[IconView]::OpenStyle($window,$target)
    [ArcForgeDesktop]::MovePointer($position[0],$position[1])
    Save-View ($name+'-mouse') 650
    Test-Samples ($name+'-mouse') $offset
    $state=[IconView]::OpenStyle($window,$target)
    $obs.pages[$name+'-mouse'].hover=@{before=$position;after=$state}
    Write-Host "Pointer $name $($position -join ',') -> $($state -join ',')"
    if (!(Test-Series $before)) {throw 'Hover changed the installed icon set'}
    Press 'Escape'
    Save-View ($name+'-mouse-revert') 450
    Test-Samples ($name+'-mouse-revert') $before
    if (!(Test-Series $before)) {throw 'Canceling pointer selection changed installed icons'}
    Press 'Alt+Down'
    if ($offset -eq 100) {Press 'End'} else {Press 'Home'}
    Save-View ($name+'-highlight') 500
    Test-Samples ($name+'-highlight') $offset
    if (!(Test-Series $before)) {throw 'Preview modified the registered icons before confirmation'}
    Press 'Escape'
    Save-View ($name+'-canceled') 500
    Test-Samples ($name+'-canceled') $before
    if (!(Test-Series $before)) {throw 'Canceling the choice modified the registered icons'}
    Press 'Alt+Down'
    if ($offset -eq 100) {Press 'End'} else {Press 'Home'}
    Press 'Enter'
    $null=Wait-For 'all installed icons to switch and commands to stay intact' {Test-Series $offset} 15
    $changes=@(Compare-Object -ReferenceObject $initial -DifferenceObject @(Choices))
    if ($changes.Count) {throw "The style setting changed file associations."}
    Save-View $name 1300
    Test-Samples $name $offset
    View-Controls $window $name
    if ($offset -eq 100) {
        if (![IconView]::MoveWindow($window,48,42,[int](536 * $obs.pages[$name].dpi / 96),[int](578 * $obs.pages[$name].dpi / 96),$true)) {throw "Cannot resize the settings window"}
        Save-View '30-compact' 950
        Test-Samples '30-compact' 100
    }
    $obs.pages[$name].classes=$classes.Count
    $obs.pages[$name].defaults_checked=$initial.Count
    Press 'Escape'
    Wait-Workspace 'closing settings'
}
function Quit-Review {
    Focus-Window $workspace
    Press 'Alt+F4'
    if (!$app.WaitForExit(15000)) {throw 'ArcForge did not exit'}
}

try {
    if (!(Test-Series 100)) {throw 'Missing the default folder series on a clean installation'}
    $initial=@(Choices)
    $initial|Set-Content "$out\before.txt"
    Start-Review
    Open-Icons '26-formats'
    Test-Samples '26-formats' 100
    Pick-Style '27-documents' 0
    Quit-Review
    Start-Review
    Open-Icons '29-reopened'
    Test-Samples '29-reopened' 0
    if (!(Test-Series 0)) {throw 'The document style did not survive the restart'}
    Pick-Style '30-folders' 100
    Quit-Review
    foreach ($n in '27-documents','30-folders') {
        Test-PreviewMatch ($n+'-mouse') $n
        Test-PreviewMatch ($n+'-highlight') $n
        Test-PreviewMatch ($n+'-choices') ($n+'-mouse-revert')
        Test-PreviewMatch ($n+'-choices') ($n+'-canceled')
    }
    $obs.confirmed=$true
    Write-Host "Both switches passed with $($classes.Count) icons and $($initial.Count) associations."
} catch {
    Write-Host $_.ScriptStackTrace
    $obs.errors+="$($_.InvocationInfo.ScriptLineNumber) - $($_.Exception.Message)"
    Save-View 'error'
    View-Controls ([ArcForgeDesktop]::GetForegroundWindow()) 'error'
    throw
} finally {
    $obs | ConvertTo-Json -Depth 10 | Set-Content "$out\report.json"
}
if ($obs.errors.Count) { throw "$($obs.errors.Count) views need review." }
