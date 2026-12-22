# On the disposable Windows desktop, after check_sfx_dialogs.py prepare.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Stage)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. "$PSScriptRoot/windows_desktop_input.ps1"

if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This replay needs a disposable GitHub-hosted desktop.'
}

Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class WorkshopFrame {
    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool MoveWindow(IntPtr window, int x, int y, int width, int height, bool repaint);
}
'@

$folder = (Resolve-Path -LiteralPath $Stage).Path
$answers = Join-Path $folder 'answers.jsonl'
$app = Start-Process -FilePath "$folder/arcforge.exe" -WorkingDirectory $folder -PassThru `
    -ArgumentList @('--show-alerts', 'shown.jsonl', 'answers.jsonl', '--', 'Workshop.zip') `
    -RedirectStandardError "$folder/desktop.log"
$window = [IntPtr]::Zero
$guard = $null
try {
    $window = Wait-For 'Archive workspace' {
        $app.Refresh()
        if ($app.HasExited) { throw "ArcForge exited with $($app.ExitCode)." }
        $handle = [ArcForgeDesktop]::Find($app.Id, 'Workshop.zip - ArcForge', $true)
        if ($handle -ne [IntPtr]::Zero) { $handle }
    } 40
    # Dismiss the hosted Windows 11 first-run overlay without choosing any settings.
    $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
    Get-Process -Name UserOOBEBroker, CloudExperienceHostBroker, WWAHost -ErrorAction SilentlyContinue |
        Where-Object { $_.SessionId -eq $session } | Stop-Process -Force -ErrorAction SilentlyContinue
    function Focus-Workshop {
        $null = Wait-For 'foreground on Workshop.zip' {
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $window) {
                $ownerId = [ArcForgeDesktop]::ProcessOf([ArcForgeDesktop]::GetForegroundWindow())
                $owner = Get-Process -Id $ownerId -ErrorAction SilentlyContinue
                if ($owner -and $owner.ProcessName -in @('StartMenuExperienceHost', 'SearchHost', 'ShellExperienceHost')) {
                    Send-Chord $ownerId 'Escape'
                    Start-Sleep -Milliseconds 400
                } else {
                    Send-Chord 0 'Alt'
                }
                [void][ArcForgeDesktop]::SetForegroundWindow($window)
            }
            [ArcForgeDesktop]::GetForegroundWindow() -eq $window
        } 80
    }
    Focus-Workshop
    $area = [System.Windows.Forms.Screen]::FromHandle($window).WorkingArea
    if (-not [WorkshopFrame]::MoveWindow($window, $area.Left + 8, $area.Top + 8,
        [Math]::Min(1280, $area.Width - 16), [Math]::Min(800, $area.Height - 16), $true)) {
        throw 'Cannot fit the workspace above the taskbar.'
    }
    # Allow the hosted desktop's AutoPlay notification to leave the window.
    Start-Sleep -Seconds 9
    # The hosted Arm image can repeat its WSL update prompt in Windows
    # Terminal. This isolated job does not run Linux commands.
    if ($env:GITHUB_ACTIONS -eq 'true' -and $env:RUNNER_ENVIRONMENT -eq 'github-hosted') {
        $guard = Start-ThreadJob -ArgumentList $session -ScriptBlock {
            param($desktop)
            while ($true) {
                Get-Process -Name wsl -ErrorAction SilentlyContinue |
                    Where-Object { $_.SessionId -eq $desktop -and $_.Path -eq "$env:SystemRoot\System32\wsl.exe" } |
                    Stop-Process -ErrorAction SilentlyContinue
                Start-Sleep -Milliseconds 250
            }
        }
        Start-Sleep -Milliseconds 1800
    }
    Focus-Workshop
    $bounds = [ArcForgeDesktop]::FrameBounds($window)
    Write-Host ([ArcForgeDesktop]::Describe($app.Id) -join ', ')
    $scale = [ArcForgeDesktop]::GetDpiForWindow($window) / 96.0
    Write-Host "Workspace at $([ArcForgeDesktop]::FrameBounds($window) -join ',') scale $scale"
    [ArcForgeDesktop]::ClickAt($window, ($bounds[0] + 370 * $scale), ($bounds[1] + 207 * $scale), $true)
    $count = 0
    foreach ($name in '01-compression','02-processor') {
        foreach ($key in 'Enter','Escape') {
            $dialog = Wait-For "$name TaskDialog" {
                $active = [ArcForgeDesktop]::GetForegroundWindow()
                if ([ArcForgeDesktop]::ForegroundIsProcess($app.Id) -and
                    [ArcForgeDesktop]::ClassOf($active) -eq '#32770') { $active }
            } 25
            Start-Sleep -Milliseconds 650
            if ($dialog -ne [ArcForgeDesktop]::GetForegroundWindow()) { throw 'Dialog lost focus.' }
            Write-Host "$name $key active dialog $dialog"
            if ($key -eq 'Enter') {
                $null = [ArcForgeDesktop]::Capture($window,$app.Id,"$folder/$name.png")
            }
            Send-Chord $app.Id $key
            $count++
            $null = Wait-For 'the chosen action' {
                # The presenter keeps the file open for writing between dialogs.
                $source = [IO.File]::Open($answers, 'Open', 'Read', 'ReadWrite')
                try {
                    $reader = [IO.StreamReader]::new($source)
                    try { ([regex]::Matches($reader.ReadToEnd(), "\n").Count -eq $count) }
                    finally { $reader.Dispose() }
                } finally { $source.Dispose() }
            }
        }
    }
    if (-not $app.WaitForExit(20000) -or $app.ExitCode -ne 0) { throw 'ArcForge did not finish normally.' }
} catch {
    $errorRecord = $_
    Write-Host ([ArcForgeDesktop]::Describe($app.Id) -join ', ')
    Write-Host ([ArcForgeDesktop]::ClassOf([ArcForgeDesktop]::GetForegroundWindow()))
    if ($window -ne [IntPtr]::Zero -and -not $app.HasExited) {
        try { $null = [ArcForgeDesktop]::Capture($window,$app.Id,"$folder/failure.png") }
        catch { Write-Warning $_ }
    }
    throw $errorRecord
} finally {
    if ($guard) { Stop-Job $guard; Remove-Job $guard }
    if (-not $app.HasExited) { $app.Kill(); $app.WaitForExit() }
}
