param([string]$Report)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class ProbeKeys {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    public static uint ForegroundProcess() {
        GetWindowThreadProcessId(GetForegroundWindow(), out uint process);
        return process;
    }
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    public static void Chord(byte[] keys) {
        foreach (byte key in keys) keybd_event(key, 0, key == 0x2d ? 1u : 0u, UIntPtr.Zero);
        for (int i = keys.Length - 1; i >= 0; --i) {
            byte key = keys[i];
            keybd_event(key, 0, key == 0x2d ? 3u : 2u, UIntPtr.Zero);
        }
    }
}
'@

if (-not [Environment]::UserInteractive) { throw 'No interactive desktop' }
if (Get-Process -Name Narrator -ErrorAction SilentlyContinue) { throw 'A Narrator session was already running' }
$evidence = [ordered]@{
    os = [Environment]::OSVersion.Version.ToString()
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    started = $false
    foreground_verified = $false
    phrase_from_narrator = $false
}
$form = [Windows.Forms.Form]::new()
$form.Text = 'ArcForge keyboard and speech probe'
$form.TopMost = $true
$form.Width = 430
$form.Height = 180
$button = [Windows.Forms.Button]::new()
$label = 'ArcForge screen reader checkpoint'
$button.Text = $label
$button.Width = 350
$button.Height = 60
$button.Left = 24
$button.Top = 30
$form.Controls.Add($button)
$form.ActiveControl = $button
$started = $null
function Wait-Events([int]$milliseconds) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.ElapsedMilliseconds -lt $milliseconds) {
        [Windows.Forms.Application]::DoEvents()
        Start-Sleep -Milliseconds 20
    }
}
try {
    $form.Show()
    $started = Start-Process -FilePath "$env:WINDIR\System32\Narrator.exe" -PassThru
    Wait-Events 4500
    $evidence.started = [bool](Get-Process -Name Narrator -ErrorAction SilentlyContinue)
    if (-not $evidence.started) { throw 'Narrator did not start' }
    $form.Activate()
    $null = [ProbeKeys]::SetForegroundWindow($form.Handle)
    $null = $button.Focus()
    Wait-Events 500
    $evidence.foreground_verified = [ProbeKeys]::GetForegroundWindow() -eq $form.Handle -and $button.Focused
    if (-not $evidence.foreground_verified) {
        $foreground = Get-Process -Id ([ProbeKeys]::ForegroundProcess()) -ErrorAction SilentlyContinue
        $evidence.foreground_process = if ($foreground) { $foreground.ProcessName } else { '' }
        throw 'The probe button does not own keyboard focus'
    }

    [Windows.Forms.Clipboard]::SetText('ArcForge probe clipboard sentinel')
    # Insert is the documented default Narrator modifier. Route the shortcuts
    # only while the synthetic probe remains the foreground window.
    [ProbeKeys]::Chord([byte[]]@(0x2d, 0x09))
    Wait-Events 1400
    if ([ProbeKeys]::GetForegroundWindow() -ne $form.Handle) { throw 'The probe lost foreground focus' }
    [ProbeKeys]::Chord([byte[]]@(0x2d, 0x11, 0x58))
    Wait-Events 650
    $evidence.phrase_from_narrator = [Windows.Forms.Clipboard]::GetText().Contains($label)
    if (-not $evidence.phrase_from_narrator) { throw 'Narrator did not copy the synthetic button announcement' }
} finally {
    $evidence | ConvertTo-Json | Set-Content -Path $Report -Encoding utf8
    $form.Close()
    if ($started -and -not $started.HasExited) { Stop-Process -Id $started.Id }
}
