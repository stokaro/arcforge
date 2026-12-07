param([uint32]$AppProcessId, [uint64]$ExpectedWindow, [uint64]$ExpectedOwner, [string]$Report)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive) {
    throw 'The Narrator probe requires a disposable interactive hosted desktop.'
}
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class ArcForgeNarratorKeys {
    [StructLayout(LayoutKind.Sequential)] struct Bounds { int left, top, right, bottom; }
    [StructLayout(LayoutKind.Sequential)] struct GuiThreadInfo {
        public uint Size, Flags;
        public IntPtr Active, Focus, Capture, MenuOwner, MoveSize, Caret;
        public Bounds CaretBounds;
    }
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr window, int id);
    [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr window, uint command);
    [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread, ref GuiThreadInfo current);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    public static uint OwnerProcess(IntPtr window) {
        GetWindowThreadProcessId(window, out uint process);
        return process;
    }
    public static IntPtr Focus(IntPtr window) {
        var current = new GuiThreadInfo { Size = (uint)Marshal.SizeOf<GuiThreadInfo>() };
        return GetGUIThreadInfo(GetWindowThreadProcessId(window, out _), ref current)
            ? current.Focus : IntPtr.Zero;
    }
    public static void Chord(byte[] keys) {
        foreach (byte key in keys) keybd_event(key, 0, key == 0x2d ? 1u : 0u, UIntPtr.Zero);
        for (int i = keys.Length - 1; i >= 0; --i) {
            byte key = keys[i];
            keybd_event(key, 0, key == 0x2d ? 3u : 2u, UIntPtr.Zero);
        }
    }
}
'@

if (Get-Process -Name Narrator -ErrorAction SilentlyContinue) { throw 'Narrator was already running' }
$dialog = [IntPtr][long]$ExpectedWindow
$owner = [IntPtr][long]$ExpectedOwner
$button = [ArcForgeNarratorKeys]::GetDlgItem($dialog, 2)
$proof = [ordered]@{
    os = [Environment]::OSVersion.Version.ToString()
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    app_process_id = $AppProcessId
    window_id = $ExpectedWindow
    owner_window_id = $ExpectedOwner
    started = $false
    foreground_verified = $false
    phrase_from_narrator = $false
}

function Confirm-Ownership {
    if ($button -eq [IntPtr]::Zero -or
        [ArcForgeNarratorKeys]::OwnerProcess($owner) -ne $AppProcessId -or
        [ArcForgeNarratorKeys]::OwnerProcess($dialog) -ne $AppProcessId -or
        [ArcForgeNarratorKeys]::OwnerProcess($button) -ne $AppProcessId -or
        [ArcForgeNarratorKeys]::GetWindow($dialog, 4) -ne $owner -or
        -not [ArcForgeNarratorKeys]::IsWindowVisible($dialog) -or
        -not [ArcForgeNarratorKeys]::IsWindowEnabled($button)) {
        throw 'The ArcForge progress dialog and Cancel button were not verified.'
    }
}
function Confirm-Focus {
    Confirm-Ownership
    [ArcForgeNarratorKeys]::GetForegroundWindow() -eq $dialog -and
        [ArcForgeNarratorKeys]::Focus($dialog) -eq $button
}

$started = $null
try {
    Confirm-Ownership
    $started = Start-Process -FilePath "$env:WINDIR\System32\Narrator.exe" -PassThru
    Start-Sleep -Milliseconds 4200
    $proof.started = [bool](Get-Process -Name Narrator -ErrorAction SilentlyContinue)
    if (-not $proof.started) { throw 'Narrator did not start' }
    $null = [ArcForgeNarratorKeys]::BringWindowToTop($dialog)
    $null = [ArcForgeNarratorKeys]::SetForegroundWindow($dialog)
    Start-Sleep -Milliseconds 500
    $proof.foreground_verified = Confirm-Focus
    if (-not $proof.foreground_verified) { throw 'Cancel extraction did not retain keyboard focus' }

    [Windows.Forms.Clipboard]::SetText('ArcForge progress speech sentinel')
    # The verified ArcForge Cancel button remains focused for both
    # documented Narrator shortcuts.
    [ArcForgeNarratorKeys]::Chord([byte[]]@(0x2d, 0x09))
    Start-Sleep -Milliseconds 1500
    if (-not (Confirm-Focus)) { throw 'ArcForge lost foreground focus during the speech replay' }
    [ArcForgeNarratorKeys]::Chord([byte[]]@(0x2d, 0x11, 0x58))
    Start-Sleep -Milliseconds 650
    $spoken = [Windows.Forms.Clipboard]::GetText()
    if ($spoken -match '(?i)\bCancel extraction[ ,.;:-]{0,8}button\b') {
        $proof.phrase_from_narrator = $true
        $proof.announcement = $Matches[0]
    }
    if (-not $proof.phrase_from_narrator) { throw 'Narrator did not copy the ArcForge cancel-button announcement' }
} finally {
    $proof | ConvertTo-Json | Set-Content -Path $Report -Encoding utf8
    if ($started -and -not $started.HasExited) { Stop-Process -Id $started.Id }
}
