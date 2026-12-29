# These observations only run against disposable fixtures and settings.
param([Parameter(Mandatory)][string]$Application, [Parameter(Mandatory)][string]$Output)
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The checks require a disposable interactive hosted desktop.'
}
. "$PSScriptRoot/windows_desktop_input.ps1"
$Application = [IO.Path]::GetFullPath($Application)
$Output = (New-Item -ItemType Directory -Path $Output).FullName
function Press([string]$Key) { Send-Chord $app.Id $Key }
function Shot([string]$Name) {
    $fg = [ArcForgeDesktop]::GetForegroundWindow()
    if ([ArcForgeDesktop]::ProcessOf($fg) -ne $app.Id) { throw "Window not owned by ArcForge at $Name." }
    $report.frames[$Name] = [ordered]@{
        title = [ArcForgeDesktop]::Title($fg)
        dpi = [ArcForgeDesktop]::GetDpiForWindow($window)
        pixels = [ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output "$Name.png"))
    }
}
function Click-Control([IntPtr]$Hwnd, [string]$Label) {
    $b = Wait-For $Label {
        $el = Find-Named $Hwnd $Label
        if ((Test-Shown $el) -and $el.Current.IsEnabled) { $el.Current.BoundingRectangle }
    } 9
    [ArcForgeDesktop]::ClickAt($Hwnd, ($b.Left + $b.Width/2), ($b.Top + $b.Height/2), $true)
}
function Select-Note {
    $el = Wait-For 'archive list' { Find-Row $window 'Keep.txt' }
    $bounds = $el.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($window, ($bounds.Left + $bounds.Width / 2), ($bounds.Top + $bounds.Height / 2))
    $null = Wait-For 'selected original' { (Test-Selected $window 'Keep.txt') -and (Find-NamesContaining $window 'Data verified') }
}
function Owned-Prompt([string]$Name) {
    Wait-For "owned prompt for $Name" {
        $f = [ArcForgeDesktop]::GetForegroundWindow()
        if ($f -ne $window -and [ArcForgeDesktop]::ProcessOf($f) -eq $app.Id -and
            [ArcForgeDesktop]::Title($f) -ne 'Open archive') { $f }
    } 9
}


$profileDir = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
@{ appearance = 'light'; window = @{ width = 1260; height = 965 } } |
    ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $profileDir 'settings.json')
$work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString('N')))).FullName
$archive = Join-Path $work 'Field notes.zip'
$code = @'
import sys,zipfile
with zipfile.ZipFile(sys.argv[1],"x") as z:
    for name in ('North','South','West'):
        z.writestr(zipfile.ZipInfo(name+'.txt',(2026,1,1,0,0,0)),('Notes from '+name+'.').encode())
'@
python -I -c $code $archive
if ($LASTEXITCODE) {throw 'Could not create ZIP.'}
$report = [ordered]@{
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    original = (Get-FileHash -LiteralPath $archive).Hash
    frames = [ordered]@{}
    status = 'failed'
    stage = 'standard caption'
}
$app = $null
try {
    $report.stage = 'launch'
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
    $trace=Join-Path $work 'standard.log'
    $start.Environment['ARCFORGE_TEST_MENU']=$trace
    $start.ArgumentList.Add($archive)
    $app = [Diagnostics.Process]::Start($start)
    $window = Wait-For 'opened test archive' {
        $w = [ArcForgeDesktop]::Find($app.Id,'Field notes.zip',$false)
        if ($w -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $w -and (Find-Named $w 'Test')) { $w }
    } 45
    [ArcForgeDesktop]::MoveIntoView($window)
    [ArcForgeDesktop]::MovePointer(4,4)
    Start-Sleep -Milliseconds 600
    $null = Select-ArchiveRow $app.Id 'North.txt'
    $report.stage = 'native caption'
    if ([Environment]::OSVersion.Version.Build -ge 22000) {throw 'Expected the system caption on this server.'}
    Start-Sleep -Milliseconds 500
    Shot 'standard'
    Press 'Ctrl+F'
    $null = Wait-For 'archive search' {
        $focus = Get-Focused $app.Id
        $focus -and $focus.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit
    }
    [ArcForgeDesktop]::TypeText($app.Id, 'North')
    $null = Wait-For 'filtered listing' { (Get-ElementValue (Get-Focused $app.Id)) -ceq 'North' -and (Find-Row $window 'North.txt') -and !(Find-Row $window 'West.txt') }
    Start-Sleep -Seconds 1
    Shot 'search'
    $report.stage='system menu'
    Press 'Alt+Space'
    Start-Sleep -Milliseconds 900
    Shot 'menu'
    $report.actionFlags=[ArcForgeNativeFocus]::Describe($window)['flags']
    $report.systemMenu = @(foreach ($label in 'Move','Size','Minimize','Maximize','Close') {
        if ([ArcForgeDesktop]::PopupContains($app.Id,$label)) { $label }
    })
    Press 'Escape'
    Start-Sleep -Milliseconds 550
    Shot 'return'
    $report.before=Get-ElementValue (Get-Focused $app.Id)
    $report.highlight=Describe-Element (Get-Focused $app.Id)
    Start-Sleep -Seconds 2
    $report.after=Get-ElementValue (Get-Focused $app.Id)
    $report.retained = $report.after -ceq 'North'
    Shot 'settled'
    $report.filter=Get-ElementValue (Find-Named $window 'Search archive')
    $report.openMenu=[ArcForgeDesktop]::PopupContains($app.Id,'Move')
    $report.focused=Describe-Element ([System.Windows.Automation.AutomationElement]::FocusedElement)
    $report.win32=[ArcForgeNativeFocus]::Describe($window)
    [ArcForgeDesktop]::TypeText($app.Id,'.txt')
    Start-Sleep -Seconds 1
    $report.finalText=Get-ElementValue (Find-Named $window 'Search archive')
    $report.finalFocus=Describe-Element (Get-Focused $app.Id)
    $report.retained= $report.finalText -ceq 'North.txt' -and !$report.openMenu

    Shot 'typed'
    $report.sourceUnchanged = (Get-FileHash -LiteralPath $archive).Hash -ceq $report.original
    if (!$report.sourceUnchanged) { throw 'Archive changed.' }
    if (!$report.retained) {throw 'Could not continue typing in the exact filter.'}
    $report.status='passed'
} catch {
    $report.error = $_.Exception.Message
    $report.trace = $_.ScriptStackTrace
    if ($app) {try {Shot 'failure';$report.labels=@(Find-NamesContaining $window ' ')} catch {}}
    throw
} finally {
    if(Test-Path $trace) {$report.events=@(Get-Content $trace |Get-Unique |Select-Object -Last 45)}
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'standard.json')
    if ($app) {
        if (!$app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
        $app.Dispose()
    }
}
