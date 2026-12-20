# Windows 11 desktop, disposable hosted runner only.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Only use the clean hosted desktop.'
}
$out = (New-Item -ItemType Directory -Path "$env:RUNNER_TEMP\icons").FullName
$kit = Join-Path $env:LOCALAPPDATA 'Programs\ArcForge'
$fixtures = (New-Item -ItemType Directory -Path ([IO.Path]::Combine([Environment]::GetFolderPath('MyDocuments'),'Archives')) -Force).FullName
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
# Windows 11 may have the setup experience pinned over the shell. Hide
# that window in this disposable session without choosing any preferences.
$root=[System.Windows.Automation.AutomationElement]::RootElement
function Clear-Overlays {
    foreach ($u in $root.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition)) {
        try {
            $name=$u.Current.Name
            $type=$u.Current.ClassName
            if ($type -eq 'Shell_OOBEProxy' -or ($name -eq 'Microsoft account' -and $type -in @('Windows.UI.Core.CoreWindow','ApplicationFrameWindow'))) {
                $winId=[IntPtr]$u.Current.NativeWindowHandle
                if ($winId.ToInt64()) { [void][IconView]::ShowWindow($winId,0) }
            }
        } catch { }
    }
}
Clear-Overlays
Start-Sleep -Seconds 1
Send-Chord 0 'Escape'
Send-Chord 0 'Win+Ctrl+D'
Start-Sleep -Seconds 2
Clear-Overlays
Save-View '00-desktop' 500
Send-Chord 0 'Escape'
$shell = New-Object -ComObject Shell.Application
$explorer = [IntPtr]::Zero
Inspect explorer {
    Start-Process explorer.exe -ArgumentList "`"$fixtures`""
    $win = Wait-For 'archive collection' { $shell.Windows() | Where-Object { $_.LocationName -eq 'Archives' } | Select-Object -First 1 }
    $script:explorer = [IntPtr]$win.HWND
    [void][IconView]::ShowWindow($explorer,3)
    Focus-Window $explorer
    Start-Sleep -Milliseconds 800
    Send-Chord 0 'Ctrl+Shift+2'
    Save-View '01-explorer' 2200
    Send-Chord 0 'Ctrl+Shift+1'
    Save-View '02-explorer-large' 1300
    Send-Chord 0 'Ctrl+Shift+6'
    Save-View '03-explorer-details'
}
@{appearance='light';window=@{width=1100;height=710};pane_sizes=@{favorites=215;inspector=310}} |
    ConvertTo-Json -Depth 4 | Set-Content "$settings\settings.json"
$start=[Diagnostics.ProcessStartInfo]::new("$kit\arcforge.exe")
$start.UseShellExecute=$false
$start.Environment['ARCFORGE_PORTABLE_HOME']=$settings
$start.ArgumentList.Add('--')
$start.ArgumentList.Add("$fixtures\Studio Pack.zip")
$app=[Diagnostics.Process]::Start($start)
$prior=[IconView]::HighContrastOn()
try {
    $workspace=Wait-For 'opened ArcForge' {
        $h=[ArcForgeDesktop]::Find($app.Id, ' - ArcForge',$false)
        if ($h -ne [IntPtr]::Zero) { $h }
    } 40
    [void][IconView]::ShowWindow($workspace,3)
    Focus-Window $workspace
    Save-View '04-workspace' 2400
    Inspect 'preview' {
        Press-Element (Wait-For 'loaded file' { Find-Row $workspace 'Pangolin.png' } 14)
        Save-View '05-preview' 2200
    }
    Inspect 'switcher' {
        Focus-Window $workspace
        [IconView]::Key(18,$true)
        try {
            [IconView]::Key(9,$true)
            [IconView]::Key(9,$false)
            Save-View '06-switcher' 1300
            Send-Chord 0 'Escape'
        } finally { [IconView]::Key(18,$false) }
    }
    Inspect 'start' {
        Send-Chord 0 'Ctrl+Escape'
        Save-View '07-start' 1600
        [ArcForgeDesktop]::TypeText(0,'ArcForge')
        Save-View '08-start-search' 3000
        Send-Chord 0 'Escape'
        Start-Sleep -Milliseconds 400
        Send-Chord 0 'Escape'
    }
    Inspect 'inspector' {
        Focus-Window $workspace
        Press-Element (Wait-For 'inspector' { Find-Named $workspace 'Info' } 5)
        Save-View '09-info'
        View-Controls $workspace '09-info'
        Send-Chord $app.Id 'Alt+F'
        Save-View '10-file'
        Send-Chord 0 'Escape'
    }
    foreach ($contrast in @($false,$true)) {
        $tag=if($contrast){'contrast'}else{'normal'}
        Inspect $tag {
            if ($contrast) {
                [IconView]::SetHighContrast($true)
                Start-Sleep -Seconds 4
                Save-View '11-high-contrast'
                if ($explorer -ne [IntPtr]::Zero) {
                    Focus-Window $explorer
                    Send-Chord 0 'Ctrl+Shift+2'
                    Save-View '12-high-contrast-explorer' 1650
                }
            }
            $obs.contrasts[$tag]=[IconView]::HighContrastOn()
            Focus-Window $workspace
            Send-Chord $app.Id 'Ctrl+Comma'
            Save-View "13-settings-$tag" 2700
            $pref=[ArcForgeDesktop]::GetForegroundWindow()
            View-Controls $pref "13-settings-$tag"
            Send-Chord 0 'Ctrl+Tab'
            Save-View "14-toolbar-$tag"
            Send-Chord 0 'Escape'
            Start-Sleep -Milliseconds 480
        }
    }
} finally {
    if ([IconView]::HighContrastOn() -ne $prior) { [IconView]::SetHighContrast($prior); Start-Sleep -Seconds 3 }
    $obs | ConvertTo-Json -Depth 9 | Set-Content "$out\report.json"
}
Inspect favicon {
    $exe = Join-Path ${env:ProgramFiles(x86)} 'Microsoft\Edge\Application\msedge.exe'
    if (!(Test-Path $exe)) { $exe = Join-Path $env:ProgramFiles 'Microsoft\Edge\Application\msedge.exe' }
    $page = [Uri]::new((Resolve-Path assets/brand/guide/index.html).Path).AbsoluteUri
    $edge = Start-Process $exe -ArgumentList "--no-first-run --no-default-browser-check --disable-sync --disable-background-networking --start-maximized --user-data-dir=`"$env:RUNNER_TEMP\edge-art`" $page" -PassThru
    Save-View '15-web' 5200
}
Inspect defaults {
    Start-Process 'ms-settings:defaultapps?registeredAppUser=ArcForge'
    Save-View '16-defaults' 4500
    View-Controls ([ArcForgeDesktop]::GetForegroundWindow()) '16-defaults'
}
$obs|ConvertTo-Json -Depth 10 | Set-Content "$out\report.json"
if ($obs.errors.Count) { throw "$($obs.errors.Count) views need review." }
