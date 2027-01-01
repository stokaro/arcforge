param([Parameter(Mandatory)][string]$Application,[Parameter(Mandatory)][string]$Output,[switch]$ShellCommands)
$ErrorActionPreference='Stop'
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {throw 'Expected an interactive hosted runner.'}
. "$PSScriptRoot/windows_desktop_input.ps1"
# Follow check_windows_archive_folder_ui.ps1 on this disposable VM only.
# Dismiss the first-run overlay without selecting any privacy options.
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
Get-Process -Name UserOOBEBroker, CloudExperienceHostBroker, WWAHost -ErrorAction SilentlyContinue |
    Where-Object { $_.SessionId -eq $session } | Stop-Process -Force -ErrorAction SilentlyContinue
$Application = [IO.Path]::GetFullPath($Application)
$Output=[IO.Path]::GetFullPath($Output)
$null=New-Item -ItemType Directory -Path $Output
$fixture=Join-Path $env:RUNNER_TEMP 'Projects'
$archive=Join-Path $fixture 'Field notes.zip'
python -B "$PSScriptRoot/design_fixture.py" $fixture
if ($LASTEXITCODE) {throw 'Failed to prepare archive.'}
7z a -t7z (Join-Path $fixture 'Postcards.7z') (Join-Path $fixture 'Drafts.zip') | Out-Host
if ($LASTEXITCODE) {throw 'Failed to prepare 7-Zip source.'}
$portable=(New-Item -ItemType Directory -Path (Join-Path $fixture 'portable')).FullName
function Path-Record([string]$name) {
    @{encoding='windows-wide-le-hex';value=[Convert]::ToHexString([Text.Encoding]::Unicode.GetBytes((Join-Path $fixture $name))).ToLowerInvariant()}
}
$settings=@{
    appearance='light'; window=@{width=1024;height=614}
    folders_first=$true
    favorite_places=@(foreach($dir in 'Pictures','Projects'){@{label=$dir;path=(Path-Record $dir)}})
    recent_archives=@(foreach($name in 'Postcards.7z','Trail maps.zip','Portfolio.zip','Drafts.zip'){Path-Record $name})
}
$settings|ConvertTo-Json -Depth 6|Set-Content -LiteralPath (Join-Path $portable 'settings.json')
if ($ShellCommands) { $settings.appearance="dark" }
$hash=(Get-FileHash -LiteralPath $archive).Hash
$report=[ordered]@{desktop=Get-DesktopIdentity; product=Get-ProductIdentity $Application;fixture=$hash; frames=[ordered]@{};status='failed'}
function Set-DisplayScale([int]$Percent) {
    $record=Join-Path $Output "scale-$Percent.json"
    & powershell.exe -NoProfile -File "$PSScriptRoot/probe_windows_motion_scale.ps1" -Report $record -Percent $Percent|Out-Host
    if ($LASTEXITCODE) {throw "Cannot set scale $Percent."}
    Get-Process -Name SystemSettings -ErrorAction SilentlyContinue|ForEach-Object {[void]$_.CloseMainWindow()}
    $r=Get-Content -LiteralPath $record -Raw|ConvertFrom-Json
    if ($r.after_dpi -ne ($Percent*96/100)) {throw "Expected $Percent%, got $($r.after_dpi) DPI."}
}
function Fit-Frame([int]$h) {
    for ($i=0;$i -lt 6;$i++){
        [ArcForgeDesktop]::FitFrame($window,1536,$h)
        Start-Sleep -Milliseconds 480
        $size=[ArcForgeDesktop]::FrameSize($window)
        if ($size[0] -eq 1536 -and $size[1] -eq $h) {return}
    }
    throw "DWM returned $size, expected 1536 by $h."
}
function Press-Label([string]$text) {
    $element=Wait-For $text {Find-Named $window $text} 15
    $bounds=$element.Current.BoundingRectangle
    Write-Host "UIA $text at $bounds"
    if ($bounds.IsEmpty -or $bounds.Width -lt 2){ throw "No bounds for $text."}
    [ArcForgeDesktop]::ClickAt($window,($bounds.Left+$bounds.Width/2),($bounds.Top+$bounds.Height/2))
    Start-Sleep -Milliseconds 520
}
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FrameMetrics {
    [StructLayout(LayoutKind.Sequential)] public struct Title {
        public int size;
        public Box title;
        [MarshalAs(UnmanagedType.ByValArray,SizeConst=6)] public int[] state;
        [MarshalAs(UnmanagedType.ByValArray,SizeConst=6)] public Box[] buttons;
    }
    [DllImport("user32.dll", EntryPoint="SendMessageW")] static extern IntPtr Query(IntPtr w,int msg,IntPtr wp,ref Title info);
    public static string Describe(IntPtr w) {
        Title info=new Title { size = Marshal.SizeOf(typeof(Title)), state=new int[6],buttons=new Box[6] };
        Query(w,0x33f,IntPtr.Zero,ref info);
        string text="";
        foreach (int i in new int[]{2,3,5}){
            Box b=info.buttons[i];
            text+=String.Format(" ({0},{1},{2},{3} s={4})",b.x1,b.y1,b.x2,b.y2,info.state[i]);
        }
        return text;
    }
    [StructLayout(LayoutKind.Sequential)] public struct Box { public int x1,y1,x2,y2; }
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int attr, out Box b, int length);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h,out Box r);
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr window,int command);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
    public static int[] Buttons(IntPtr window,int x,int y) {
        if (!GetWindowRect(window,out var r)) throw new InvalidOperationException();
        int hr = DwmGetWindowAttribute(window,5,out var b,16);
        if(hr<0) Marshal.ThrowExceptionForHR(hr);
        return new[]{r.x1+b.x1-x,r.y1+b.y1-y,r.x1+b.x2-x,r.y1+b.y2-y};
    }
}
'@
function Snap-Window([string]$key,[int]$wait=400) {
    Start-Sleep -Milliseconds $wait
    $bounds=[ArcForgeDesktop]::FrameBounds($window)
    $state=[ordered]@{
        bounds=$bounds
        dpi=[ArcForgeDesktop]::GetDpiForWindow($window)
        buttons=[FrameMetrics]::Buttons($window,$bounds[0],$bounds[1])
        zoomed=[FrameMetrics]::IsZoomed($window)
        uia=[FrameMetrics]::Describe($window)
    }
    $state.pixels=[ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output "$key.png"))
    $state.tests=@()
    foreach ($x in 177,108,37) {
        $targets=@(foreach($i in 0..79){[ArcForgeDesktop]::HitTest($window,($bounds[2]-$x),($bounds[1]+$i))})
        $state.tests+=@{x=$bounds[2]-$bounds[0]-$x;hit=$targets}
    }
    $report.frames[$key]=$state
    Write-Host "Measured $key at $($state.bounds), buttons $($state.buttons) $($state.uia)"
}
function Original-Button([int]$expected) {
    $bounds=[ArcForgeDesktop]::FrameBounds($window)
    $buttons=[FrameMetrics]::Buttons($window,$bounds[0],$bounds[1])
    $x=$bounds[2]-108
    $y=$bounds[1]+57
    [ArcForgeDesktop]::MovePointer($x,$y)
    $hit=[ArcForgeDesktop]::HitTest($window,$x,$y)
    Write-Host "Caption click at $x $y hit $hit"
    if ($hit -ne $expected -and -not [FrameMetrics]::IsZoomed($window)){throw "Missing HTMAXBUTTON at $x $y"}
    [ArcForgeDesktop]::ClickAt($window,$x,$y,$true)
    Start-Sleep -Milliseconds 650
    [ArcForgeDesktop]::MovePointer(3,3)
}
function Measure-Layouts([IntPtr]$Hwnd,[string]$name,[int[]]$rows) {
    $bounds=[ArcForgeDesktop]::FrameBounds($Hwnd)
    $processId=[ArcForgeDesktop]::ProcessOf($Hwnd)
    $record=[ordered]@{bounds=$bounds; dpi=[ArcForgeDesktop]::GetDpiForWindow($Hwnd); probes=@()}
    $session[$name]=$record
    foreach ($row in $rows) {
        [ArcForgeDesktop]::MovePointer(10,10)
        Start-Sleep -Milliseconds 1200
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $Hwnd) {throw "Foreground changed before $name hover"}
        $x=$bounds[2]-110
        $y=$bounds[1]+$row
        $hit=[ArcForgeDesktop]::HitTest($Hwnd,$x,$y)
        $probe=[ordered]@{x=$x; y=$y; hit=$hit}
        $record.probes+=$probe
        foreach ($dx in 160,90,64,46,32,12,5,0) {
            [ArcForgeDesktop]::SendMove(($x-$dx),$y)
        }
        foreach ($delay in 10,2600) {
            Start-Sleep -Milliseconds $delay
            $key="$name-$row-$delay"
            $probe[$key]=[ArcForgeDesktop]::Capture($Hwnd,$processId,(Join-Path $Output "$key.png"))
        }
    }
    [ArcForgeDesktop]::MovePointer(10,10)
    Start-Sleep -Milliseconds 1400
}
$report.sessions=[ordered]@{}
try {
 Set-DisplayScale 150
 # A hosted ARM runner can start Terminal after the display change.
 # Wait before starting the document. Keep the foreground checks strict
 # during capture and never click through a competing window.
 if ($env:RUNNER_ARCH -eq 'ARM64') {
     Start-Sleep -Seconds 60
 } else {
     Start-Sleep -Seconds 10
 }
 foreach($variant in 'base') {
    $app=$null
    $window=[IntPtr]::Zero
    $session=[ordered]@{status='failed'}
    $report.sessions[$variant]=$session
    try {
    $settings|ConvertTo-Json -Depth 6|Set-Content -LiteralPath (Join-Path $portable 'settings.json')
    $start=[Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute=$false
    $start.Environment['ARC_PROBE_FRAME']=$variant
    $start.Environment['ARCFORGE_PORTABLE_HOME']=$portable
    $start.ArgumentList.Add($archive)
    $app=[Diagnostics.Process]::Start($start)
    $window=Wait-For 'archive rows at 150%' {
        if ($app.HasExited){throw "Application exited $($app.ExitCode)."}
        $w=[ArcForgeDesktop]::Find($app.Id,'Field notes.zip',$false)
        if ($w -ne [IntPtr]::Zero){
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $w){[void][ArcForgeDesktop]::SetForegroundWindow($w)}
            elseif (Find-Row $w 'Illustrations'){$w}
        }
    } 80
    Fit-Frame 921
    [ArcForgeDesktop]::MovePointer(3,3)
    Snap-Window "$variant-root" 1600
    if ($ShellCommands) {
        # Verify the system menu on a real keyboard route. Never send its
        # accelerator unless that command is present in the owned popup.
        foreach ($command in 'Maximize','Restore') {
            Send-Chord $app.Id 'Alt+Space'
            $session[$command] = Wait-For "the system menu with $command" {
                if ([ArcForgeDesktop]::PopupLabels($app.Id) -contains $command) {
                    [ArcForgeDesktop]::Popups($app.Id)
                }
            } 8
            Snap-Window "menu-$command"
            if ($command -eq 'Maximize') {
                Send-Chord $app.Id 'X'
                $null=Wait-For 'zoomed state' { [FrameMetrics]::IsZoomed($window) } 8
            } else {
                Send-Chord $app.Id 'R'
                $null=Wait-For 'restored state' { -not [FrameMetrics]::IsZoomed($window) } 8
            }
            Snap-Window "after-$command" 900
        }
        $b=[ArcForgeDesktop]::FrameBounds($window)
        $sx=$b[0]+435
        $sy=$b[1]+37
        if ([ArcForgeDesktop]::HitTest($window,$sx,$sy) -ne 2) {throw 'Expected HTCAPTION.'}
        [ArcForgeDesktop]::DragWithin($window,$sx,$sy,$sx,($sy+80),$false)
        Snap-Window 'after-drag' 600
        $after=[ArcForgeDesktop]::FrameBounds($window)
        $session.moved=$after[1]-$b[1]
        if ($session.moved -le 55) {throw 'Drag did not move the document.'}
        # Approach the centre through adjacent title points without querying
        # other screen coordinates until after the hover timeout.
        $x=$after[2]-110
        $y=$after[1]+37
        $session.hit=[ArcForgeDesktop]::HitTest($window,$x,$y)
        foreach ($dx in 95,65,41,23,11,5,0) {
            [ArcForgeDesktop]::MovePointer(($x-$dx),$y)
        }
        Snap-Window 'mouse-layouts' 2200
        [ArcForgeDesktop]::MovePointer(3,3)
        Start-Sleep -Milliseconds 1000
        Measure-Layouts $window 'ArcForge' @(22,37,57)
        Send-Chord $app.Id 'Win+Z'
        Snap-Window 'keyboard-layouts' 1500
        $session.shell=[ArcForgeDesktop]::ClassOf([ArcForgeDesktop]::GetForegroundWindow())
        if ([ArcForgeDesktop]::GetForegroundWindow() -eq $window) { Send-Chord $app.Id 'Escape' }
        Start-Process notepad.exe
        $sample=Wait-For 'a foreground instance of Notepad on the disposable desktop' {
            $active=[ArcForgeDesktop]::GetForegroundWindow()
            $name=(Get-Process -Id ([ArcForgeDesktop]::ProcessOf($active)) -ErrorAction SilentlyContinue).ProcessName
            if ($name -eq 'notepad') { $active }
        } 30
        Start-Sleep -Seconds 3
        foreach ($iteration in 1..3) {
            [ArcForgeDesktop]::FitFrame($sample,1536,921)
            Start-Sleep -Milliseconds 500
        }
        Measure-Layouts $sample 'Notepad' @(22,37)
        $session.status='passed'
        continue
    }
    $b=[ArcForgeDesktop]::FrameBounds($window)
    $buttons=[FrameMetrics]::Buttons($window,$b[0],$b[1])
    $x=$b[2]-108
    $y=$b[1]+37
    $session.grip=[ArcForgeDesktop]::HitTest($window,($b[0]+435),($b[1]+1))
    $session.drag=[ArcForgeDesktop]::HitTest($window,($b[0]+435),$y)
    [ArcForgeDesktop]::BeginHold($window,$x,($b[1]+57))
    try {
        Snap-Window "$variant-held" 500
        [ArcForgeDesktop]::MovePointer(($b[2]-37),$y)
        Snap-Window "$variant-outside" 450
    } finally { [ArcForgeDesktop]::EndHold() }
    Start-Sleep -Milliseconds 500
    if ($app.HasExited -or [FrameMetrics]::IsZoomed($window)) {throw 'Moving from Maximize to Close must cancel.'}
    $session.cancelledMaximize=$true
    [ArcForgeDesktop]::DragWithin($window,($b[2]-37),$y,($b[2]-177),$y,$false)
    Start-Sleep -Milliseconds 400
    if ($app.HasExited -or [FrameMetrics]::IsZoomed($window) -or [ArcForgeDesktop]::GetForegroundWindow() -ne $window) { throw 'Cancel on a different button failed.' }
    $session.cancelledClose=$true
    [ArcForgeDesktop]::MovePointer(3,3)
    Snap-Window "$variant-cancel" 600
    if ([ArcForgeDesktop]::HitTest($window,$x,$y) -ne 9){throw 'Unrecognised native maximize target'}
    [ArcForgeDesktop]::MovePointer($x,$y)
    Snap-Window "$variant-hover" 100
    Snap-Window "$variant-flyout" 1700
    [ArcForgeDesktop]::MovePointer(3,3)
    Start-Sleep -Milliseconds 750
    Original-Button 9
    Snap-Window "$variant-max"
    if (-not [FrameMetrics]::IsZoomed($window)) {throw 'Expected maximized'}
    Original-Button 9
    Snap-Window "$variant-restore"
    $session.restoreByClick=-not [FrameMetrics]::IsZoomed($window)
    if (-not $session.restoreByClick) {
        Send-Chord $app.Id 'Win+Down'
        Snap-Window "$variant-keyrestore" 950
    }
    $r=[ArcForgeDesktop]::FrameBounds($window)
    $session.restored=(($r -join ',') -eq ($b -join ','))
    [ArcForgeDesktop]::ClickAt($window,($b[2]-177),($b[1]+57),$true)
    $null=Wait-For 'physical click to minimize' { [FrameMetrics]::IsIconic($window) } 10
    $session.minimized=$true
    [void][FrameMetrics]::ShowWindowAsync($window,9)
    $null=Wait-For 'restored foreground window' {
       [void][ArcForgeDesktop]::SetForegroundWindow($window)
       -not [FrameMetrics]::IsIconic($window) -and [ArcForgeDesktop]::GetForegroundWindow() -eq $window
    } 10
    [ArcForgeDesktop]::MovePointer(3,3)
    Snap-Window "$variant-from-min" 850
    Send-Chord $app.Id 'Win+Left'
    Snap-Window "$variant-left" 1300
    $after=[ArcForgeDesktop]::FrameBounds($window)
    $session.halfLeft=(($after[0] -lt 12) -and ($after[2] -lt 1050))
    if (-not $session.restoreByClick -or -not $session.restored) {throw 'Restore failed'}
    $session.status='passed'
    } catch {
        $session.error=$_.Exception.Message
        if ($app -and -not $app.HasExited) {
            $session.windows=[ArcForgeDesktop]::Describe($app.Id)
            $active=[ArcForgeDesktop]::GetForegroundWindow()
            $session.foreground=[ArcForgeDesktop]::ClassOf($active)
            if ([ArcForgeDesktop]::ProcessOf($active) -eq $app.Id) {
                $session.names=@(Find-NamesContaining $active '' | Select-Object -First 48)
            }
        }
        if ($window -ne [IntPtr]::Zero -and -not $app.HasExited -and [ArcForgeDesktop]::GetForegroundWindow() -eq $window) {
            [void][ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output "$variant-stop.png"))
        }
        $session.at=$_.ScriptStackTrace
        Write-Host "Stopped $variant $($session.error)"
    } finally {
        if ($app -and -not $app.HasExited){[void]$app.CloseMainWindow();if (-not $app.WaitForExit(5000)){$app.Kill()}}
        Start-Sleep -Milliseconds 300
    }
 }
 if ((Get-FileHash -LiteralPath $archive).Hash -cne $hash) {throw 'Input changed.'}
 if ($report.sessions.base.status -ne 'passed'){throw 'Base session failed.'}
 $report.status='passed'
} finally {
 $report|ConvertTo-Json -Depth 10|Set-Content -LiteralPath (Join-Path $Output 'measurement.json')
 Set-DisplayScale 100
}
