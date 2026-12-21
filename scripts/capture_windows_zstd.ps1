# On the disposable Windows desktop, after check_zstd_dialogs.py prepare.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Stage)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. "$PSScriptRoot/windows_desktop_input.ps1"

$folder = (Resolve-Path -LiteralPath $Stage).Path
$answers = Join-Path $folder 'answers.jsonl'
$app = Start-Process -FilePath "$folder/arcforge.exe" -WorkingDirectory $folder -PassThru `
    -ArgumentList @('--show-alerts', 'shown.jsonl', 'answers.jsonl', '--', 'Workshop.zip') `
    -RedirectStandardError "$folder/desktop.log"
$window = [IntPtr]::Zero
try {
    $window = Wait-For 'Archive workspace' {
        $app.Refresh()
        if ($app.HasExited) { throw "ArcForge exited with $($app.ExitCode)." }
        $handle = [ArcForgeDesktop]::Find($app.Id, 'Workshop.zip - ArcForge', $true)
        if ($handle -ne [IntPtr]::Zero) {
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $handle) {
                [void][ArcForgeDesktop]::SetForegroundWindow($handle)
            }
            if ([ArcForgeDesktop]::GetForegroundWindow() -eq $handle -and
                (Find-Row $handle 'Agenda.txt')) { $handle }
        }
    } 40
    [ArcForgeDesktop]::MoveIntoView($window)
    Start-Sleep -Milliseconds 800
    $row = (Find-Row $window 'Agenda.txt').Current.BoundingRectangle
    $scale = [ArcForgeDesktop]::GetDpiForWindow($window) / 96.0
    Write-Host "Workspace at $([ArcForgeDesktop]::FrameBounds($window) -join ',') scale $scale"
    [ArcForgeDesktop]::ClickAt($window, ($row.Left + 50 * $scale), ($row.Top + $row.Height / 2), $true)
    $count = 0
    foreach ($name in '01-level','02-dictionary') {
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
                (Test-Path -LiteralPath $answers) -and ([IO.File]::ReadAllLines($answers).Length -eq $count)
            }
        }
    }
    if (-not $app.WaitForExit(20000) -or $app.ExitCode -ne 0) { throw 'ArcForge did not finish normally.' }
} catch {
    if ($window -and -not $app.HasExited) {
        $null = [ArcForgeDesktop]::Capture($window,$app.Id,"$folder/failure.png")
    }
    throw
} finally {
    if (-not $app.HasExited) { $app.Kill(); $app.WaitForExit() }
}
