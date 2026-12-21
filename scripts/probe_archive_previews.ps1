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
$shell = New-Object -ComObject Shell.Application
$explorer = [IntPtr]::Zero
function Folder-Mode([int]$view,[int]$size) {
    $shellFolder = $shell.Windows() | Where-Object { $_.LocationName -eq 'Archives' } | Select-Object -First 1
    try {
        $shellFolder.Document.CurrentViewMode=$view
        if ($view -eq 1) { $shellFolder.Document.IconSize=$size }
        Start-Sleep -Milliseconds 500
        Write-Host "Explorer mode $($shellFolder.Document.CurrentViewMode) size $($shellFolder.Document.IconSize)"
    } catch { Write-Warning $_ }
}
Inspect explorer {
    Start-Process explorer.exe -ArgumentList "`"$fixtures`""
    $win = Wait-For 'archive collection' { $shell.Windows() | Where-Object { $_.LocationName -eq 'Archives' } | Select-Object -First 1 }
    $script:explorer = [IntPtr]$win.HWND
    [void][IconView]::ShowWindow($explorer,3)
    Focus-Window $explorer
    Start-Sleep -Milliseconds 800
    Folder-Mode 1 88
    Save-View '01-explorer' 2200
    Folder-Mode 1 132
    Save-View '02-explorer-large' 1300
    Folder-Mode 4 16
    Save-View '03-explorer-details'
}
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
    if ([ArcForgeDesktop]::ClassOf($popup) -in @('CASCADIA_HOSTING_WINDOW_CLASS','ConsoleWindowClass') -and
        [ArcForgeDesktop]::Title($popup) -eq "$env:SystemRoot\System32\wsl.exe" -and
        $env:RUNNER_ENVIRONMENT -eq 'github-hosted' -and $env:ImageOS -match 'win11-') {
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
    $obs.pages[$name].samples=$areas
    $obs.pages[$name].sample_series=$expected
    Write-Host "Samples $name $($areas|ConvertTo-Json -Compress)"
    if ($areas.Length -ne 3) {throw "Expected three actual SS_ICON controls on $name"}
    $side=[Math]::Round(48*$obs.pages[$name].dpi/96)
    foreach ($r in $areas) {
        if ($r[2] -ne $side -or $r[3] -ne $side) {throw "Expected a $side px sample on $name"}
    }
}
function Pick-Style([string]$name,[int]$offset) {
    $before=100-$offset
    Press 'Alt+Down'
    Save-View ($name+'-choices') 500
    Test-Samples ($name+'-choices') $before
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
    $obs.pages[$name].classes=$classes.Count
    $obs.pages[$name].defaults_checked=$initial.Count
    Press 'Escape'
    Wait-Workspace 'closing settings'
}
function Show-Collection([string]$kind) {
    Focus-Window $explorer
    [ArcForgeDesktop]::MovePointer(3,3)
    Folder-Mode 1 88
    Save-View "$kind-medium" 1500
    Folder-Mode 1 132
    Save-View "$kind-large" 1100
    Folder-Mode 4 16
    Save-View "$kind-details" 850
    Folder-Mode 1 224
    Save-View "$kind-extra-large" 1250
}
function Quit-Review {
    Focus-Window $workspace
    Press 'Alt+F4'
    if (!$app.WaitForExit(15000)) {throw 'ArcForge did not exit'}
}
Inspect defaults {
    Start-Process 'ms-settings:defaultapps?registeredAppUser=ArcForge'
    Save-View '16-defaults' 4500
    View-Controls ([ArcForgeDesktop]::GetForegroundWindow()) '16-defaults'
}
function Find-Showing([IntPtr]$h,[string]$expression,[string]$role) {
    $items=(Get-Root $h).FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    foreach ($item in $items) {
        try {
            if ($item.Current.ControlType.ProgrammaticName -match $role -and $item.Current.Name -match $expression -and !$item.Current.IsOffscreen -and !$item.Current.BoundingRectangle.IsEmpty) {
                return $item
            }
        } catch { }
    }
}
function Choose-Here([IntPtr]$h,$item) {
    if (!$item) { throw 'No item to choose' }
    $b=$item.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($h,[int]($b.Left+$b.Width/2),[int]($b.Top+$b.Height/2),$true)
}
function Set-ArchiveOpener([IntPtr]$h,[string]$ext) {
    $pattern='^\.'+$ext+','
    $row=$null
    for ($i=0; $i -lt 64; $i++) {
        $focused = [System.Windows.Automation.AutomationElement]::FocusedElement
        $foc = if ($focused) { $focused.Current.Name } else { '' }
        if ($foc -match $pattern) {
            Write-Host "Reached the button $foc"
            $row = $focused
            break
        }
        $items=(Get-Root $h).FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
        $wanted = $items | Where-Object { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Button' -and $_.Current.Name -match $pattern } | Select-Object -First 1
        if ($wanted) {
            try {
                $scroll=$null
                if ($wanted.TryGetCurrentPattern([System.Windows.Automation.ScrollItemPattern]::Pattern,[ref]$scroll)) { $scroll.ScrollIntoView() }
                $wanted.SetFocus()
                Start-Sleep -Milliseconds 550
                $focused=[System.Windows.Automation.AutomationElement]::FocusedElement
                if ($focused -and $focused.Current.Name -match $pattern) { $row=$focused;break }
            } catch { Write-Host "Moving focus to .$ext by key instead" }
        }
        Write-Host "Seeking $ext after $foc"
        if ($foc -match '^\.([A-Za-z0-9]+),') {
            if ($Matches[1] -gt $ext) { Send-Chord 0 'Up' } else { Send-Chord 0 'Down' }
        } else { Send-Chord 0 'Tab' }
        Start-Sleep -Milliseconds 380
    }
    if (!$row) { throw "Cannot find .$ext" }
    if ($row.Current.Name -match 'ArcForge') {return}
    Save-View "17-row-$ext" 400
    Send-Chord 0 'Enter'
    Start-Sleep -Milliseconds 1250
    $dialog=[ArcForgeDesktop]::GetForegroundWindow()
    if ($ext -eq '7z') {
        Save-View "17-open-with-$ext"
        View-Controls $dialog "17-open-with-$ext"
    }
    $candidate = Find-Showing $dialog '^ArcForge($|,)' 'ListItem|RadioButton|DataItem'
    if (!$candidate) { $candidate=Find-Showing $dialog '^ArcForge$' 'Text' }
    if ($candidate) {
        Choose-Here $dialog $candidate
    } elseif ([ArcForgeDesktop]::ClassOf($dialog) -eq 'Open With') {
        # The Open With host on 25H2 exposes no descendants to this session.
        # On this fixed size desktop the suggested app follows the current app.
        Save-View "17-empty-tree-$ext" 300
        [ArcForgeDesktop]::ClickAt($dialog,415,302,$true)
    } else { throw "No ArcForge choice for .$ext" }
    Start-Sleep -Milliseconds 420
    $button=Find-Showing $dialog '^(Set default|Always)$' 'Button'
    if ($button) {
        Choose-Here $dialog $button
    } elseif ([ArcForgeDesktop]::ClassOf($dialog) -eq 'Open With') {
        Save-View "17-selection-$ext" 360
        [ArcForgeDesktop]::ClickAt($dialog,640,663,$true)
    } else { throw "The setting for .$ext cannot be confirmed." }
    Start-Sleep -Milliseconds 1030
    $after=Find-Showing $h ('^\.'+$ext+',') 'Button'
    if (!$after) {
        $after=(Get-Root $h).FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) | Where-Object { $_.Current.Name -match $pattern } | Select-Object -First 1
    }
    if (!$after -or $after.Current.Name -notmatch 'ArcForge') { throw "The setting for .$ext did not change." }
    Write-Host "Windows now reports $($after.Current.Name)"
}
Inspect Set-Default-App {
    $properties=[ArcForgeDesktop]::GetForegroundWindow()
    if ([ArcForgeDesktop]::Title($properties) -ne 'Settings') {throw 'Expected application settings'}
    foreach ($ext in @('7z','bz2','cab','gz','tar','xz','zip')) {
        try { Set-ArchiveOpener $properties $ext } catch {
            $obs.errors += "Open .$ext in ArcForge - $($_.Exception.Message)"
            Save-View "17-error-$ext" 220
            if ([ArcForgeDesktop]::ClassOf([ArcForgeDesktop]::GetForegroundWindow()) -eq 'Open With') { Send-Chord 0 'Escape'; Start-Sleep -Milliseconds 400 }
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $properties) {throw}
        }
        Save-View "18-$ext" 300
    }
}

try {
    if (!(Test-Series 100)) {throw 'Missing the default folder series on a clean installation'}
    $initial=@(Choices)
    $initial|Set-Content "$out\before.txt"
    Show-Collection '25-zipped'
    Start-Review
    Open-Icons '26-formats'
    Pick-Style '27-documents' 0
    Quit-Review
    Show-Collection '28-documents'
    Start-Review
    Open-Icons '29-reopened'
    if (!(Test-Series 0)) {throw 'The document style did not survive the restart'}
    Pick-Style '30-folders' 100
    Quit-Review
    Show-Collection '31-restored'
    $obs.confirmed=$true
    Write-Host "Both switches passed with $($classes.Count) icons and $($initial.Count) associations."
} catch {
    $obs.errors+="$($_.InvocationInfo.ScriptLineNumber) - $($_.Exception.Message)"
    Save-View 'error'
    View-Controls ([ArcForgeDesktop]::GetForegroundWindow()) 'error'
    throw
} finally {
    $obs | ConvertTo-Json -Depth 10 | Set-Content "$out\report.json"
}
if ($obs.errors.Count) { throw "$($obs.errors.Count) views need review." }
