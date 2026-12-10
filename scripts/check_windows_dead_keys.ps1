# Compose accented text with dead keys in archive Search and Rename (#41).
# The United States-International layout turns the apostrophe key into a
# dead acute accent. Real key presses (virtual key and scan code) for
# c, a, f, apostrophe, e must produce "café" and fire no shortcut.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

. "$PSScriptRoot/windows_desktop_input.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive) {
    throw 'The dead-key check requires a disposable interactive GitHub-hosted Windows desktop.'
}
$Application = [IO.Path]::GetFullPath($Application)
$null = New-Item -ItemType Directory -Path $Output
$work = (New-Item -ItemType Directory -Path (Join-Path $Output 'files')).FullName
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$env:ARCFORGE_PORTABLE_HOME = $settings
[IO.File]::WriteAllText((Join-Path $settings 'settings.json'),
    '{"appearance":"light","window":{"width":920,"height":610}}')

$accented = "caf$([char]0xE9)"
$fixture = Join-Path $work 'Dead keys.zip'
New-FixtureZip $fixture ([ordered]@{ "$accented notes.txt" = "Accented entry.`n"; 'Guide.txt' = "Plain entry.`n" })
$originalHash = (Get-FileHash -LiteralPath $fixture).Hash
$title = 'Dead keys.zip - ArcForge'
$international = '00020409'

$report = [ordered]@{
    status = 'failed'
    stage = 'launch'
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    layout = [ordered]@{ requested = $international }
    keys = @('C', 'A', 'F', 'Apostrophe (dead acute)', 'E')
}
$app = $null
$workspace = [IntPtr]::Zero

function Press([string]$Chord) { Send-Chord $app.Id $Chord }

# Press the keys for "café" one at a time and observe the focused edit,
# the window title and the window list after each one.
function Compose-Cafe([string]$Before) {
    $windows = @([ArcForgeDesktop]::Describe($app.Id)).Count
    $titleBefore = [ArcForgeDesktop]::Title($workspace)
    $trail = [Collections.Generic.List[object]]::new()
    foreach ($key in @('C', 'A', 'F', 'Apostrophe', 'E')) {
        Press $key
        Start-Sleep -Milliseconds 120
        $focused = Get-Focused $app.Id
        $trail.Add([ordered]@{
            key = $key
            value = Get-ElementValue $focused
            focused_edit = [bool]($focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit)
            title = [ArcForgeDesktop]::Title($workspace)
            windows = @([ArcForgeDesktop]::Describe($app.Id)).Count
        })
    }
    $expected = "$Before$accented"
    $final = Wait-For "the composed text $expected" {
        $value = Get-ElementValue (Get-Focused $app.Id)
        if ($value -ceq $expected) { $value }
    } 5
    $fired = @($trail | Where-Object { -not $_.focused_edit -or $_.title -cne $titleBefore -or $_.windows -ne $windows })
    if ($fired.Count -ne 0) { throw 'A dead key or its composition left the field, changed the document, or opened a window.' }
    $afterDead = @($trail | Where-Object { $_.key -eq 'Apostrophe' })[0].value
    [ordered]@{ trail = $trail; value_after_dead_key = $afterDead; committed = $final
        dead_key_produced_no_text = ($afterDead -ceq "$($Before)caf") }
}

try {
    $app = Start-Process -FilePath $Application -ArgumentList ('"' + $fixture + '"') -PassThru `
        -RedirectStandardError (Join-Path $Output 'application-stderr.log')
    $workspace = Wait-For 'the archive workspace in the foreground' {
        $handle = [ArcForgeDesktop]::Find($app.Id, $title, $true)
        if ($handle -ne [IntPtr]::Zero) {
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $handle) { [void][ArcForgeDesktop]::SetForegroundWindow($handle) }
            if ([ArcForgeDesktop]::GetForegroundWindow() -eq $handle -and (Find-Row $handle 'Guide.txt')) { $handle }
        }
    }
    [ArcForgeDesktop]::MoveIntoView($workspace)
    $report.dpi = [ArcForgeDesktop]::GetDpiForWindow($workspace)
    $report.client_pixels = [ArcForgeDesktop]::ClientSize($workspace)

    $report.stage = 'select the United States-International layout'
    $report.layout.initial = '{0:X8}' -f [ArcForgeDesktop]::LayoutHandle($workspace)
    $report.layout.loaded = '{0:X8}' -f [ArcForgeDesktop]::RequestLayout($workspace, $international)
    $active = Wait-For 'the international layout in the ArcForge thread' {
        $layout = [ArcForgeDesktop]::LayoutHandle($workspace)
        if ($layout -eq [ArcForgeDesktop]::RequestLayout($workspace, $international)) { '{0:X8}' -f $layout }
    } 8
    $report.layout.active = $active

    $report.stage = 'compose in Search'
    Press 'Ctrl+F'
    $null = Wait-For 'the focused Search field' {
        $focused = Get-Focused $app.Id
        $focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit
    }
    $report.search = Compose-Cafe ''
    $report.search.rows = @(Wait-For 'only the accented entry in the results' {
        $rows = @(Get-VisibleNames $workspace @("$accented notes.txt", 'Guide.txt'))
        if ($rows.Count -eq 1 -and $rows[0] -ceq "$accented notes.txt") { $rows }
    })
    [void][ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '01-search-composed.png'))
    Press 'Ctrl+A'
    Press 'Backspace'
    Press 'Escape'
    $null = Wait-For 'both rows and focus out of Search' {
        $focused = Get-Focused $app.Id
        (Get-VisibleNames $workspace @("$accented notes.txt", 'Guide.txt')).Count -eq 2 -and
            $focused -and $focused.Current.ControlType -ne [System.Windows.Automation.ControlType]::Edit
    }

    $report.stage = 'compose in Rename'
    for ($i = 0; $i -lt 4 -and -not (Test-Selected $workspace 'Guide.txt'); $i++) { Press 'Down'; Start-Sleep -Milliseconds 250 }
    if (-not (Test-Selected $workspace 'Guide.txt')) { throw 'Guide.txt did not become the selected row.' }
    Press 'F2'
    $null = Wait-For 'the Rename editor for Guide.txt' {
        $focused = Get-Focused $app.Id
        $focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit -and
            (Get-ElementValue $focused) -ceq 'Guide.txt'
    }
    Press 'Ctrl+A'
    $report.rename = Compose-Cafe ''
    [ArcForgeDesktop]::TypeText($app.Id, '.txt')
    $null = Wait-For 'the complete name in the Rename editor' { (Get-ElementValue (Get-Focused $app.Id)) -ceq "$accented.txt" }
    [void][ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '02-rename-composed.png'))
    Press 'Enter'
    $report.rename.rows = @(Wait-For 'the staged accented name' {
        $rows = @(Get-VisibleNames $workspace @("$accented.txt", "$accented notes.txt", 'Guide.txt'))
        if ([ArcForgeDesktop]::Title($workspace) -ceq "*$title" -and $rows.Count -eq 2 -and
            $rows -ccontains "$accented.txt" -and $rows -cnotcontains 'Guide.txt') { $rows }
    })
    [void][ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '03-rename-staged.png'))
    if ((Get-FileHash -LiteralPath $fixture).Hash -cne $originalHash) { throw 'Staging the rename changed the source ZIP.' }
    $report.source_unchanged = $true
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.GetBaseException().Message
    if ($app -and -not $app.HasExited) {
        $report.visible_windows = [ArcForgeDesktop]::Describe($app.Id)
        $report.focused = Describe-Element (Get-Focused $app.Id)
        try {
            $foreground = [ArcForgeDesktop]::GetForegroundWindow()
            if ($foreground -ne [IntPtr]::Zero) { [void][ArcForgeDesktop]::Capture($foreground, $app.Id, (Join-Path $Output 'failure.png')) }
        } catch { $report.failure_capture = $_.Exception.Message }
    }
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'dead-keys.json') -Encoding utf8
    if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id }
}
