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
    stage = 'prepare a non-local storage root'
}
$app = $null
try {
    # Never touch an existing application data folder. The new junction
    # targets a separate empty test folder on the disposable hosted VM.
    $base = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'ArcForge'
    if (Test-Path -LiteralPath $base) {throw 'Expected a fresh user on the disposable runner.'}
    $backing = New-Item -ItemType Directory -Path (Join-Path $work 'Redirected')
    $created = New-Item -ItemType Junction -Path $base -Target $backing.FullName -ErrorAction Stop
    if ($created.LinkType -ne 'Junction') {throw 'Expected redirected storage.'}
    $report.stage = 'launch'
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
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
    $report.stage = 'request an archive folder'
    Start-Sleep -Milliseconds 800
    Press 'Alt+F'
    $null = Wait-For 'File menu' { [ArcForgeDesktop]::PopupContains($app.Id,'Open archive') }
    Move-MenuTo $app.Id 'Open as folder'
    Shot 'command'
    Press 'Enter'
    $null = Wait-For 'storage error' { Find-NamesContaining $window 'folder' | Where-Object {$_ -match 'local storage|cannot|could not|NTFS|Cloud Files'} } 40
    Start-Sleep -Milliseconds 1100
    $report.notice = @(Find-NamesContaining $window ' ' |Where-Object {$_ -match 'local storage|cannot|could not|NTFS|Cloud Files'})
    Shot 'storage'
    $report.selected = Test-Selected $window 'North.txt'
    if (!$report.selected) {throw 'Selection changed.'}
    $report.stage='review extraction as an alternative'
    Press 'Alt+A'
    $null=Wait-For 'Archive menu' { [ArcForgeDesktop]::PopupContains($app.Id,'Extract all') }
    Move-MenuTo $app.Id 'Extract all'
    Press 'Enter'
    $null=Wait-For 'normal pending plan' {Find-Named $window 'Browse…'}
    Start-Sleep -Milliseconds 1100
    Shot 'plan'
    Press 'Escape'
    Start-Sleep -Milliseconds 600
    Shot 'cancel'
    $report.selectionRestored = Test-Selected $window 'North.txt'
    if (!$report.selectionRestored -or (Get-FileHash -LiteralPath $archive).Hash -cne $report.original) {throw 'Original archive or selection changed.'}
    $report.status='observed'
} catch {
    $report.error = $_.Exception.Message
    $report.trace = $_.ScriptStackTrace
    if ($app) {try {Shot 'failure';$report.labels=@(Find-NamesContaining $window ' ')} catch {}}
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'storage.json')
    if ($app) {
        if (!$app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
        $app.Dispose()
    }
    if ($created -and $created.LinkType -eq 'Junction' -and (Get-Item -LiteralPath $base).Target -eq $backing.FullName) {
        [IO.Directory]::Delete($base,$false)
    }
}
