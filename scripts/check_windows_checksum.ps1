param([Parameter(Mandatory)][string]$Application, [Parameter(Mandatory)][string]$Output)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Use an isolated Windows desktop.' }
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, WindowsBase, System.Windows.Forms
Add-Type -Namespace ArcForge -Name ChecksumPointer -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
'@
$start = [Diagnostics.ProcessStartInfo]::new($Application)
$start.UseShellExecute = $false
$start.ArgumentList.Add((Join-Path $Output 'checksum-demo.zip'))
$process = [Diagnostics.Process]::Start($start)

function Find-Control([string]$Name, [bool]$Enabled = $true) {
    $deadline = [DateTime]::UtcNow.AddSeconds(22)
    while ([DateTime]::UtcNow -lt $deadline) {
        $process.Refresh()
        if ($process.HasExited) { throw 'ArcForge exited during the capture.' }
        if ($process.MainWindowHandle -ne [IntPtr]::Zero) {
            $root = [System.Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
            foreach ($element in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) {
                if ($element.Current.Name -eq $Name -and -not $element.Current.IsOffscreen -and
                    (-not $Enabled -or $element.Current.IsEnabled)) {
                    return $element
                }
            }
        }
        Start-Sleep -Milliseconds 180
    }
    throw "Control is not ready: $Name"
}

function Click-Control([System.Windows.Automation.AutomationElement]$Element) {
    $rect = $Element.Current.BoundingRectangle
    if ($rect.IsEmpty) { throw "Missing control bounds: $($Element.Current.Name)" }
    $moved = [ArcForge.ChecksumPointer]::SetCursorPos([int]($rect.X + $rect.Width / 2), [int]($rect.Y + $rect.Height / 2))
    if (-not $moved) { throw 'Could not position the native pointer.' }
    [ArcForge.ChecksumPointer]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    [ArcForge.ChecksumPointer]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
}

try {
    Click-Control (Find-Control 'Checksum.txt')
    Click-Control (Find-Control 'Info')
    Click-Control (Find-Control 'CRC32 ▾')
    Start-Sleep -Milliseconds 350
    [System.Windows.Forms.SendKeys]::SendWait('{HOME}{DOWN}{ENTER}')
    Click-Control (Find-Control 'Compute')
    Click-Control (Find-Control 'Copy SHA-256')
    $expected = 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad'
    $deadline = [DateTime]::UtcNow.AddSeconds(6)
    do {
        $clipboard = Get-Clipboard -Raw
        if ($clipboard -eq $expected) { break }
        Start-Sleep -Milliseconds 150
    } while ([DateTime]::UtcNow -lt $deadline)
    if ($clipboard -ne $expected) { throw 'The SHA-256 clipboard value did not match the fixture.' }
    $null = [ArcForge.ChecksumPointer]::SetCursorPos(4, 4)
    $process.Refresh()
    & "$PSScriptRoot/capture_windows_workspace.ps1" -AppProcessId $process.Id -Title $process.MainWindowTitle -Output (Join-Path $Output '01-inspector-sha256.png') -IntegratedTitleBar |
        Set-Content -Encoding utf8 -LiteralPath (Join-Path $Output 'capture.json')
} finally {
    if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
}
