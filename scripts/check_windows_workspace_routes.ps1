# Exercise the command catalog independently of toolbar membership.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The routing check requires a disposable interactive hosted desktop.'
}
. "$PSScriptRoot/windows_desktop_input.ps1"
$Application = [IO.Path]::GetFullPath($Application)
$Output = (New-Item -ItemType Directory -Path $Output).FullName
$work = (New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
$fixture = Join-Path $work 'Command catalog.zip'
New-FixtureZip $fixture ([ordered]@{ 'Guide.txt' = "Open from the keyboard.`n"; 'Notes.txt' = "A second file.`n" })
$report = [ordered]@{
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    original = (Get-FileHash -LiteralPath $fixture).Hash
    frames = [ordered]@{}
    status = 'failed'
}
function Save-Scene([string]$Step) {
    Start-Sleep -Milliseconds 400
    $report.frames["$mode-$Step"] = [ArcForgeDesktop]::Capture($window, $app.Id, (Join-Path $Output "$mode-$Step.png"))
}
try {
    foreach ($mode in 'hidden', 'custom') {
        $profileDir = (New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
        $items = foreach ($name in 'inspector', 'search', 'delete', 'open', 'view', 'files', 'save', 'add', 'undo', 'test', 'extract') {
            @{ id = $name; visible = $name -in @('inspector', 'search', 'delete', 'open', 'view') }
        }
        @{
            appearance = 'light'
            window = @{ width = 1000; height = 640 }
            desktop_toolbar_visible = $mode -eq 'custom'
            desktop_toolbar = @{ labels = 'text'; items = $items }
        } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $profileDir 'settings.json')
        $start = [Diagnostics.ProcessStartInfo]::new($Application)
        $start.UseShellExecute = $false
        $start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
        $start.ArgumentList.Add($fixture)
        $app = [Diagnostics.Process]::Start($start)
        $window = [IntPtr]::Zero
        try {
            $window = Wait-For 'archive list in the foreground' {
                $w = [ArcForgeDesktop]::Find($app.Id, 'Command catalog.zip', $false)
                if ($w -ne [IntPtr]::Zero -and (Find-Row $w 'Guide.txt')) {
                    if ($w -eq [ArcForgeDesktop]::GetForegroundWindow()) { $w }
                    else { [void][ArcForgeDesktop]::SetForegroundWindow($w) }
                }
            } 30
            [ArcForgeDesktop]::MoveIntoView($window)
            [ArcForgeDesktop]::MovePointer(4, 4)
            Save-Scene 'open'
            $more = Find-Named $window 'More commands'
            if ([bool]$more -ne ($mode -eq 'custom') -or (Find-Named $window 'Extract all')) {
                throw "Unexpected toolbar configuration in $mode."
            }
            Send-Chord $app.Id 'Ctrl+Shift+P'
            $catalog = Wait-For 'Find a Command' {
                $front = [ArcForgeDesktop]::GetForegroundWindow()
                if ($front -ne $window -and [ArcForgeDesktop]::ProcessOf($front) -eq $app.Id -and
                    [ArcForgeDesktop]::Title($front) -eq 'Find a Command') { $front }
            }
            [ArcForgeDesktop]::TypeText($app.Id, 'unzip')
            $null = Wait-For 'Extract all enabled without a selected file' {
                $run = Find-Named $catalog 'Run'
                $run -and $run.Current.IsEnabled -and [ArcForgeNativeFocus]::SelectedRow($catalog) -match '^Extract all'
            }
            Save-Scene 'synonym'
            Send-Chord $app.Id 'Enter'
            $null = Wait-For 'inline review of both files' {
                [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and
                    (Find-Named $window 'Browse…') -and (Find-NamesContaining $window '2 files')
            }
            Save-Scene 'review'
            Send-Chord $app.Id 'Escape'
            $null = Wait-For 'return to list' { (Find-Row $window 'Notes.txt') -and -not (Find-Named $window 'Browse…') }
            if (@(Get-ChildItem -LiteralPath $work -Force).Count -ne 1 -or
                (Get-FileHash -LiteralPath $fixture).Hash -cne $report.original) { throw 'Cancel modified the archive directory.' }
        } catch {
            if ($window -ne [IntPtr]::Zero -and -not $app.HasExited) { Save-Scene 'failure' }
            throw
        } finally {
            if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
            $app.Dispose()
        }
    }
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.Message
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'routes.json')
}
