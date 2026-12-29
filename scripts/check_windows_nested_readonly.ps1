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
@{ appearance = 'light'; window = @{ width = 1120; height = 715 } } |
    ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $profileDir 'settings.json')
$work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString('N')))).FullName
$outer = Join-Path $work 'Delivery.zip'
$child = Join-Path $work 'Field notes.zip'
$code = @'
import sys,zipfile
with zipfile.ZipFile(sys.argv[1],'x') as z:
    z.writestr(zipfile.ZipInfo('Notes.txt',(2025,9,1,10,30,0)),b'Field notes')
'@
python -I -c $code $child
if ($LASTEXITCODE) {throw 'Could not create child.'}
$fixtureKey = [guid]::NewGuid().ToString('N')
Push-Location $work
try {
    & 7z.exe a -tzip -mem=AES256 "-p$fixtureKey" 'Delivery.zip' 'Field notes.zip' | Out-Null
    if ($LASTEXITCODE) {throw 'Could not create fixture envelope.'}
} finally {Pop-Location}
python -I -c "import zipfile,sys;z=zipfile.ZipFile(sys.argv[1]);assert z.namelist()==['Field notes.zip'] and z.infolist()[0].flag_bits&1" $outer
if ($LASTEXITCODE) {throw 'Outer member needs encryption.'}
$report = [ordered]@{
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    original = (Get-FileHash -LiteralPath $outer).Hash
    child = (Get-FileHash -LiteralPath $child).Hash
    frames = [ordered]@{}
    status = 'failed'
    stage = 'launch'
}
$start = [Diagnostics.ProcessStartInfo]::new($Application)
$start.UseShellExecute = $false
$start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
$start.ArgumentList.Add($outer)
$app = [Diagnostics.Process]::Start($start)
try {
    $window = Wait-For 'opened envelope' {
        $w = [ArcForgeDesktop]::Find($app.Id,'Delivery.zip',$false)
        if ($w -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $w -and (Find-Named $w 'Test')) { $w }
    } 40
    [ArcForgeDesktop]::MoveIntoView($window)
    [ArcForgeDesktop]::MovePointer(4,4)
    Start-Sleep -Milliseconds 700
    $report.stage = 'nested selection'
    $null = Select-ArchiveRow $app.Id 'Field notes.zip'
    Start-Sleep -Milliseconds 900
    Shot 'encrypted-entry'
    Click-Control $window 'Enter password…'
    $report.stage = 'unlock this fixture'
    $prompt = Owned-Prompt 'nested entry'
    Start-Sleep -Milliseconds 750
    Shot 'unlock'
    $report.title = [ArcForgeDesktop]::Title($prompt)
    $protected = (Get-Root $prompt).FindFirst([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::IsPasswordProperty,$true))
    if (!$protected) {throw 'Expected a protected edit.'}
    $protected.SetFocus()
    $null = Wait-For 'protected edit in this process' { (Get-Focused $app.Id).Current.IsPassword }
    if ([ArcForgeDesktop]::GetForegroundWindow() -ne $prompt) {throw 'Lost password owner.'}
    [ArcForgeDesktop]::TypeText($app.Id,$fixtureKey)
    Press 'Enter'
    $fixtureKey = $null
    $null = Wait-For 'encrypted ZIP verified' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and !(Find-Named $window 'Enter password…') }
    Start-Sleep -Milliseconds 1600
    $report.stage = 'enter archive'
    Shot 'verified-entry'
    $null = Select-ArchiveRow $app.Id 'Field notes.zip'
    Press 'Enter'
    Start-Sleep -Milliseconds 1500
    if ([ArcForgeDesktop]::GetForegroundWindow() -ne $window) { Shot 'entry-question' }
    $null = Wait-For 'child archive' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Find-Row $window 'Notes.txt')
    } 22
    $report.stage = 'inner archive'
    Start-Sleep -Milliseconds 600
    Shot 'child'
    Click-Control $window 'Info'
    Start-Sleep -Milliseconds 700
    Shot 'child-info'
    $report.info = @(Find-NamesContaining $window ' ')
    Press 'Alt+F'
    $null = Wait-For 'File menu' { [ArcForgeDesktop]::PopupContains($app.Id,'Open archive') }
    Shot 'child-menu'
    Press 'Escape'
    Start-Sleep -Milliseconds 400
    Click-Control $window 'Preview'
    $null = Select-ArchiveRow $app.Id 'Notes.txt'
    $null = Wait-For 'verified preview' { Find-NamesContaining $window 'Data verified' }
    Shot 'child-preview'
    $report.stage = 'back'
    Press 'Alt+Left'
    $null = Wait-For 'selected original' { Test-Selected $window 'Field notes.zip' }
    Shot 'back'
    $report.stage = 'forward'
    Press 'Alt+Right'
    $null = Wait-For 'return to child' { Find-Row $window 'Notes.txt' }
    Shot 'forward'
    if ((Get-FileHash -LiteralPath $outer).Hash -cne $report.original) {throw 'The original ZIP changed.'}
    $report.status = 'passed'
} catch {
    $report.error = $_.Exception.Message
    $report.trace = $_.ScriptStackTrace
    if ($report.stage -notin 'unlock this fixture','launch' -and [ArcForgeDesktop]::GetForegroundWindow() -eq $window) {
        try {
            Shot 'failure'
            $report.names = @(Find-NamesContaining $window ' ')
        } catch { $report.capture_error = $_.Exception.Message }
    }
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'nested.json')
    if (!$app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
    $app.Dispose()
}
