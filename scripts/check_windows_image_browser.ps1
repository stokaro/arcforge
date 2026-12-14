# Observe the detached image browser on a disposable Win32 desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Archive,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][ValidatePattern('^ArcForgeCapture-[a-f0-9]{32}$')][string]$ExpectedDesktop
)
. "$PSScriptRoot/windows_desktop_input.ps1"
[ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
$null = New-Item -ItemType Directory -Path $Output
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$json = '{"appearance":"light","favorites_visible":false,"inspector_visible":false}'
Set-Content -LiteralPath (Join-Path $settings 'settings.json') -Value $json
$before = (Get-FileHash -LiteralPath $Archive).Hash
$red = '01 Gallery Red.png'
$green = '04 Gallery Green.png'
$broken = '05 Gallery Broken.png'
$dash = [char]0x2014
$button = [System.Windows.Automation.ControlType]::Button

function Click-Element([IntPtr]$Window, $Element) {
    if (-not (Test-Shown $Element) -or -not $Element.Current.IsEnabled) { throw 'Target is unavailable.' }
    $box = $Element.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($Window, [int]($box.Left + $box.Width / 2), [int]($box.Top + $box.Height / 2))
}

function Test-FullScreen([IntPtr]$Window) {
    $screen = [ArcForgeDesktop]::Screen()
    $bounds = [ArcForgeDesktop]::FrameBounds($Window)
    -not [ArcForgeDesktop]::HasFrameStyle($Window) -and $bounds[0] -le 2 -and $bounds[1] -le 2 -and
        $bounds[2] -ge ($screen[0] - 2) -and $bounds[3] -ge ($screen[1] - 2)
}

function Get-ImageCoverage([IntPtr]$Window, [string]$Name, [bool]$Green = $false) {
    $file = Join-Path $Output "$Name.png"
    [void][ArcForgeDesktop]::Capture($Window, $app.Id, $file)
    $bitmap = [System.Drawing.Bitmap]::new($file)
    try {
        $colored = 0
        $samples = 0
        for ($y = [int]($bitmap.Height / 10); $y -lt $bitmap.Height; $y += 16) {
            for ($x = 0; $x -lt $bitmap.Width; $x += 16) {
                $pixel = $bitmap.GetPixel($x, $y)
                $samples++
                if (($Green -and $pixel.G -gt 122 -and $pixel.R -lt 64 -and $pixel.B -lt 71) -or
                    (-not $Green -and $pixel.R -gt 170 -and $pixel.G -lt 64 -and $pixel.B -lt 64)) {
                    $colored++
                }
            }
        }
        return $colored / $samples
    } finally { $bitmap.Dispose() }
}

function Find-FocusedPreview([string]$Entry) {
    $window = [ArcForgeDesktop]::Find($app.Id, "$Entry $dash Preview", $true)
    if ($window -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $window) { $window }
}

$start = [Diagnostics.ProcessStartInfo]::new($Application)
$start.UseShellExecute = $false
$start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
$start.ArgumentList.Add('--')
$start.ArgumentList.Add($Archive)
$app = [Diagnostics.Process]::Start($start)
$report = [ordered]@{
    status = 'failed'
    stage = 'Open the filtered archive'
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
}
try {
    $workspace = Wait-For 'the opened archive and its blue image' {
        $window = [ArcForgeDesktop]::Find($app.Id, 'Image Browser.zip', $false)
        if ($window -ne [IntPtr]::Zero -and (Find-Row $window '02 Hidden Blue.png')) { $window }
    } 60
    [ArcForgeDesktop]::MoveIntoView($workspace)
    $null = Wait-For 'the archive to take input' {
        if ([ArcForgeDesktop]::GetForegroundWindow() -eq $workspace) { return $true }
        $null = [ArcForgeDesktop]::SetForegroundWindow($workspace)
    } 6
    Send-Chord $app.Id 'Ctrl+F'
    $null = Wait-For 'keyboard focus in the archive search field' {
        $focused = Get-Focused $app.Id
        $focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit
    }
    [ArcForgeDesktop]::TypeText($app.Id, 'Gallery')
    $row = Wait-For 'filtered rows with the blue image hidden' {
        if (-not (Find-Row $workspace '02 Hidden Blue.png') -and (Find-Row $workspace '03 Gallery Notes.txt')) {
            Find-Row $workspace $red
        }
    }
    Click-Element $workspace $row
    $null = Wait-For 'the selected red image' { Test-Selected $workspace $red }
    Send-Chord $app.Id 'Space'
    $preview = Wait-For 'the detached preview opened with Space' { Find-FocusedPreview $red }
    $report.stage = 'Enter full screen and resize the rendered image'
    Click-Element $preview (Wait-For 'the Full Screen action' { Find-Typed $preview 'Full Screen' $button })
    $null = Wait-For 'the preview to cover the real desktop' { Test-FullScreen $preview }
    $fit = Wait-For 'the fitted red pixels' {
        $area = Get-ImageCoverage $preview '01-fullscreen-fit'
        if ($area -gt 0.4) { $area }
    }
    Click-Element $preview (Find-Typed $preview 'Zoom In' $button)
    $null = Wait-For 'more red pixels after zooming' {
        (Get-ImageCoverage $preview '02-fullscreen-zoom') -gt ($fit + 0.12)
    }
    Click-Element $preview (Find-Typed $preview 'Fit' $button)
    $null = Wait-For 'the fitted area after reset' {
        [Math]::Abs((Get-ImageCoverage $preview '03-fit-restored') - $fit) -lt 0.04
    }
    $report.stage = 'Navigate images and return focus and selection'
    Send-Chord $app.Id 'Right'
    $next = Wait-For 'the green image after the text and filtered rows' { Find-FocusedPreview $green }
    if ($next -ne $preview -or -not (Test-FullScreen $next)) { throw 'Navigation replaced the fullscreen window.' }
    $null = Wait-For 'fitted green pixels in the original window' {
        [Math]::Abs((Get-ImageCoverage $next '04-next-visible-image' $true) - $fit) -lt 0.06
    }
    Send-Chord $app.Id 'Right'
    $null = Wait-For 'the image-named text file in the same full-screen window' {
        (Find-FocusedPreview $broken) -eq $preview -and (Test-FullScreen $preview) -and
            (Find-NamesContaining $preview 'This member has an image name and plain text bytes.') -and
            -not (Find-Named $preview 'Archive image')
    }
    Send-Chord $app.Id 'Left'
    $null = Wait-For 'the original green preview still in full screen' {
        (Find-FocusedPreview $green) -eq $preview -and (Test-FullScreen $preview)
    }
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'the same preview leaving full screen' {
        (Find-FocusedPreview $green) -eq $preview -and [ArcForgeDesktop]::HasFrameStyle($preview)
    }
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'the archive to retain focus and the selected image' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace -and
            (Test-Selected $workspace $green) -and
            [ArcForgeDesktop]::Find($app.Id, "$green $dash Preview", $true) -eq [IntPtr]::Zero
    }
    if ((Get-FileHash -LiteralPath $Archive).Hash -cne $before) { throw 'Browsing changed the archive.' }
    $report.status = 'passed'
} catch {
    $report.error = $_.Exception.Message
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
    if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
    $app.Dispose()
}
