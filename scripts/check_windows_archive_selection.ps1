# Verify native archive selection on a disposable Win32 desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][ValidatePattern('^ArcForgeCapture-[a-f0-9]{32}$')][string]$ExpectedDesktop
)

. "$PSScriptRoot/windows_desktop_input.ps1"
[ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
$Application = [IO.Path]::GetFullPath($Application)
$null = New-Item -ItemType Directory -Path $Output
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$temp = (New-Item -ItemType Directory -Path (Join-Path $Output 'temp')).FullName
Set-Content -LiteralPath (Join-Path $settings 'settings.json') -Value `
    '{"appearance":"light","favorites_visible":false,"inspector_visible":true,"window":{"width":880,"height":700}}'
$names = @(1..8 | ForEach-Object { 'Entry {0:00}.txt' -f $_ })
$entries = [ordered]@{}
foreach ($name in $names) { $entries[$name] = "Native selection fixture: $name`n" }
$archive = Join-Path $Output 'Archive selection.zip'
New-FixtureZip $archive $entries
$original = (Get-FileHash -LiteralPath $archive).Hash

function Start-ArchiveProcess([string]$Path) {
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.WorkingDirectory = $Output
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
    $start.Environment['TEMP'] = $temp
    $start.Environment['TMP'] = $temp
    $start.ArgumentList.Add('--')
    $start.ArgumentList.Add($Path)
    [Diagnostics.Process]::Start($start)
}

function Start-FocusProbe {
    $script = @'
Add-Type -AssemblyName System.Windows.Forms
$form = [Windows.Forms.Form]::new()
$form.Text = 'Selection focus probe'
$form.Width = 240
$form.Height = 120
[Windows.Forms.Application]::Run($form)
'@
    $start = [Diagnostics.ProcessStartInfo]::new([Environment]::ProcessPath)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    foreach ($argument in @('-NoProfile', '-NonInteractive', '-STA', '-EncodedCommand',
        [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($script)))) {
        $start.ArgumentList.Add($argument)
    }
    [Diagnostics.Process]::Start($start)
}

$app = $null
$focusProbe = $null
$report = [ordered]@{
    status = 'failed'
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    fixture_sha256 = $original.ToLowerInvariant()
    stage = 'Open the archive and observe all eight rows'
    checks = [Collections.Generic.List[object]]::new()
}

function Activate-Archive([IntPtr]$Window) {
    $null = Wait-For 'the intended archive to take focus' {
        [void][ArcForgeDesktop]::SetForegroundWindow($Window)
        [ArcForgeDesktop]::GetForegroundWindow() -eq $Window
    }
}

function Get-SelectedNames([IntPtr]$Window) {
    @($names | Where-Object { Test-Selected $Window $_ })
}

function Record-Selection([IntPtr]$Window, [string]$Label, [string[]]$Expected = @(), [bool]$Focused = $true) {
    $report.stage = $Label
    $null = Wait-For "$Label to select exactly $($Expected -join ', ')" {
        @(Get-VisibleNames $Window $names).Count -eq $names.Count -and
            ((Get-SelectedNames $Window) -join '|') -ceq ($Expected -join '|')
    }
    $keyboardFocus = [ArcForgeDesktop]::GetForegroundWindow() -eq $Window
    if ($keyboardFocus -ne $Focused) { throw "Unexpected window focus while capturing $Label." }
    $filename = '{0:00}-{1}.png' -f ($report.checks.Count + 1), $Label
    $null = [ArcForgeDesktop]::Capture($Window, $app.Id, (Join-Path $Output $filename))
    $selected = @(Get-SelectedNames $Window)
    $stillFocused = [ArcForgeDesktop]::GetForegroundWindow() -eq $Window
    if (($selected -join '|') -cne ($Expected -join '|') -or $stillFocused -ne $Focused -or
        @(Get-VisibleNames $Window $names).Count -ne $names.Count) {
        throw "The window changed selection or focus during $Label capture."
    }
    $report.checks.Add([ordered]@{ step = $Label; selected = $selected; keyboard_focus = $stillFocused; capture = $filename })
    $filename
}

function Click-Row([IntPtr]$Window, [string]$Name, [uint16]$Modifier = 0) {
    $row = Find-Row $Window $Name
    if (-not $row) { throw "No archive row $Name." }
    $bounds = $row.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($Window, [int]($bounds.Left + 60), [int]($bounds.Top + $bounds.Height / 2), $true, $Modifier)
}

function Read-RowColors([IntPtr]$Window, [string]$File) {
    $origin = [ArcForgeDesktop]::Origin($Window)
    $bitmap = [Drawing.Bitmap]::new((Join-Path $Output $File))
    try {
        $colors = [ordered]@{}
        foreach ($sample in @(@('selected', $names[0]), @('unselected', $names[4]))) {
            $bounds = (Find-Row $Window $sample[1]).Current.BoundingRectangle
            $color = $bitmap.GetPixel([int]($bounds.Left - $origin[0] + 10), [int]($bounds.Top - $origin[1] + $bounds.Height / 2))
            $colors[$sample[0]] = '#{0:x2}{1:x2}{2:x2}' -f $color.R, $color.G, $color.B
        }
        $colors
    } finally { $bitmap.Dispose() }
}

try {
    $app = Start-ArchiveProcess $archive
    $window = Wait-For 'the archive window and eight visible rows' {
        $handle = [ArcForgeDesktop]::Find($app.Id, 'Archive selection.zip', $false)
        if ($handle -ne [IntPtr]::Zero -and @(Get-VisibleNames $handle $names).Count -eq $names.Count) { $handle }
    } 30
    [ArcForgeDesktop]::MoveIntoView($window)
    Activate-Archive $window
    $report.dpi = [ArcForgeDesktop]::GetDpiForWindow($window)
    Click-Row $window $names[0]
    $null = Record-Selection $window 'single' $names[0..0]
    Click-Row $window $names[3] (Get-VirtualKey Shift)
    $null = Record-Selection $window 'shift-range' $names[0..3]
    Click-Row $window $names[5] (Get-VirtualKey Control)
    $null = Record-Selection $window 'ctrl-add' $names[0,1,2,3,5]
    Click-Row $window $names[5] (Get-VirtualKey Control)
    $active = Record-Selection $window 'ctrl-remove' $names[0..3]
    $activeColors = Read-RowColors $window $active

    $report.stage = 'Give the separate native probe window focus'
    $focusProbe = Start-FocusProbe
    $other = Wait-For 'the separate WinForms probe window' {
        if ($focusProbe.HasExited) { throw "The focus probe exited with code $($focusProbe.ExitCode)." }
        $handle = [ArcForgeDesktop]::Find($focusProbe.Id, 'Selection focus probe', $true)
        if ($handle -ne [IntPtr]::Zero) { $handle }
    }
    [ArcForgeDesktop]::MoveIntoView($other, [int]([ArcForgeDesktop]::Screen()[0] * 0.65), 36)
    Activate-Archive $other
    $inactive = Record-Selection $window 'inactive-selection' $names[0..3] $false
    $inactiveColors = Read-RowColors $window $inactive
    $report.selection_colors = [ordered]@{ active = $activeColors; inactive = $inactiveColors }
    if ($activeColors.unselected -cne $inactiveColors.unselected -or $inactiveColors.selected -ceq $inactiveColors.unselected) {
        throw 'The background sample was obscured or the inactive selection was indistinguishable from an unselected row.'
    }
    Activate-Archive $window
    Send-Chord $app.Id 'Ctrl+A'
    $null = Record-Selection $window 'select-all' $names
    $last = (Find-Row $window $names[-1]).Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($window, [int]($last.Left + 60), [int]($last.Top + 3 * $last.Height), $true)
    $report.stage = 'blank-space-deselect'
    $null = Wait-For 'blank space to clear the selection and restore Archive info' {
        @(Get-SelectedNames $window).Count -eq 0 -and @(Find-NamesContaining $window 'Archive info') -ccontains 'Archive info'
    }
    $null = Record-Selection $window $report.stage
    if ((Get-FileHash -LiteralPath $archive).Hash -cne $original) { throw 'Selection modified the fixture.' }
    $report.overview_after_deselection = $true
    $report.status = 'passed'
} catch {
    $report.failure = $_.Exception.Message
    if (Get-Variable -Name window -ErrorAction SilentlyContinue) {
        $null = [ArcForgeDesktop]::Capture($window, $app.Id, (Join-Path $Output 'failure.png'))
    }
    throw
} finally {
    if ($focusProbe) {
        if (-not $focusProbe.HasExited) { $focusProbe.Kill(); $null = $focusProbe.WaitForExit(5000) }
        $focusProbe.Dispose()
    }
    if ($app) {
        if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
        $app.Dispose()
    }
    $report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
}
