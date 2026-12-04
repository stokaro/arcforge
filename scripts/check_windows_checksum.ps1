param([Parameter(Mandatory)][string]$Application, [Parameter(Mandatory)][string]$Output)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Use an isolated Windows desktop.' }
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, WindowsBase, System.Drawing, System.Windows.Forms
Add-Type -Namespace ArcForge -Name ChecksumPointer -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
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
                $controlName = $element.Current.Name
                $named = if ($Name -eq 'CRC32') {
                    $element.Current.ControlType -eq [System.Windows.Automation.ControlType]::Button -and
                        $controlName.StartsWith('CRC32')
                } else { $controlName -eq $Name }
                if ($named -and -not $element.Current.IsOffscreen -and
                    (-not $Enabled -or $element.Current.IsEnabled)) {
                    return $element
                }
            }
        }
        Start-Sleep -Milliseconds 180
    }
    throw "Control is not ready: $Name"
}

function Click-At([int]$X, [int]$Y) {
    $moved = [ArcForge.ChecksumPointer]::SetCursorPos($X, $Y)
    if (-not $moved) { throw 'Could not position the native pointer.' }
    Start-Sleep -Milliseconds 120
    [ArcForge.ChecksumPointer]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 120
    [ArcForge.ChecksumPointer]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 220
}

function Click-Control([System.Windows.Automation.AutomationElement]$Element) {
    $rect = $Element.Current.BoundingRectangle
    if ($rect.IsEmpty) { throw "Missing control bounds: $($Element.Current.Name)" }
    Write-Host "Clicking $($Element.Current.ControlType.ProgrammaticName) '$($Element.Current.Name)' at $rect"
    Click-At ([int]($rect.X + $rect.Width / 2)) ([int]($rect.Y + $rect.Height / 2))
}

function Save-DiagnosticFrame([string]$Name) {
    $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $frame = [System.Drawing.Bitmap]::new($screen.Width, $screen.Height)
    try {
        $graphics = [System.Drawing.Graphics]::FromImage($frame)
        try { $graphics.CopyFromScreen($screen.Location, [System.Drawing.Point]::Empty, $screen.Size) }
        finally { $graphics.Dispose() }
        $frame.Save((Join-Path $Output "$Name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    } finally { $frame.Dispose() }
}

try {
    $null = Find-Control 'Checksum.txt'
    $area = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    if (-not [ArcForge.ChecksumPointer]::SetWindowPos($process.MainWindowHandle, [IntPtr]::Zero,
            $area.Left + 22, $area.Top + 18, 0, 0, 0x15)) {
        throw 'Could not position ArcForge within the desktop.'
    }
    Start-Sleep -Milliseconds 300
    Click-Control (Find-Control 'Checksum.txt')
    Click-Control (Find-Control 'Info')
    $picker = Find-Control 'CRC32'
    if ([ArcForge.ChecksumPointer]::GetForegroundWindow() -ne $process.MainWindowHandle) {
        throw 'ArcForge is not the foreground window before opening its checksum menu.'
    }
    Save-DiagnosticFrame 'before-picker'
    Click-Control $picker
    Save-DiagnosticFrame 'after-picker'
    $menu = & pwsh -NoProfile -File "$PSScriptRoot/capture_windows_menu.ps1" -AppProcessId $process.Id -Output (Join-Path $Output '00-checksum-menu.png') | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or -not $menu.ownership_verified) { throw 'No owned native checksum menu.' }
    $menu | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8 -LiteralPath (Join-Path $Output 'menu.json')
    if ($menu.menu_items.Count -ne 2 -or $menu.menu_items[0] -ne 'CRC32' -or
        $menu.menu_items[1] -ne 'SHA-256' -or -not $menu.menu_items_enabled[1]) {
        throw "Unexpected native checksum menu: $($menu.menu_items -join ', ')."
    }
    # The observer verified the two menu rows, their states, and screen bounds.
    Click-At ([int]($menu.bounds.x + $menu.bounds.width / 2)) ([int]($menu.bounds.y + 3 * $menu.bounds.height / 4))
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
} catch {
    Save-DiagnosticFrame 'failure-window'
    throw
} finally {
    if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
}
