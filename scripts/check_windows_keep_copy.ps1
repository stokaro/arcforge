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


$profile = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
@{ appearance = 'light'; window = @{ width = 1120; height = 715 } } |
    ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $profile 'settings.json')
$work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString('N')))).FullName
$tempDir = [IO.Directory]::CreateDirectory((Join-Path $work 'private')).FullName
$zip = Join-Path $work 'Field notes.zip'
$replacement = Join-Path $work 'New version.zip'
$kept = Join-Path $work 'Keep my changes.txt'
$guide = [guid]::NewGuid().ToString('N')
$suffix = 'Edited separately.'
$code = @'
import sys,zipfile
with zipfile.ZipFile(sys.argv[1],'x') as z:
    z.writestr(zipfile.ZipInfo('Guide.txt',(2025,9,1,10,30,0)),('ZIP acceptance guide.\nReplay '+sys.argv[3]+'.\n').encode())
with zipfile.ZipFile(sys.argv[2],'x') as z:
    z.writestr(zipfile.ZipInfo('Changed.txt',(2025,9,2,10,30,0)),b'New version on disk')
'@
python -I -c $code $zip $replacement $guide
if ($LASTEXITCODE) {throw 'Cannot create disposable archives.'}
$report = [ordered]@{
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    original = (Get-FileHash -LiteralPath $zip).Hash
    replacement = (Get-FileHash -LiteralPath $replacement).Hash
    frames = [ordered]@{}
    status = 'failed'
    stage = 'launch'
}
$start = [Diagnostics.ProcessStartInfo]::new($Application)
$start.UseShellExecute = $false
$start.Environment['ARCFORGE_PORTABLE_HOME'] = $profile
$start.Environment['TEMP'] = $tempDir
$start.Environment['TMP'] = $tempDir
$start.ArgumentList.Add($zip)
$app = [Diagnostics.Process]::Start($start)
try {
    $window = Wait-For 'opened ZIP' {
        $w = [ArcForgeDesktop]::Find($app.Id,'Field notes.zip',$false)
        if ($w -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $w -and (Find-Named $w 'Test')) { $w }
    } 40
    [ArcForgeDesktop]::MoveIntoView($window)
    [ArcForgeDesktop]::MovePointer(4,4)
    Start-Sleep -Milliseconds 650
    $report.stage = 'open Guide.txt'
    $null = Select-ArchiveRow $app.Id 'Guide.txt'
    $null = Wait-For 'verified selection' { Find-NamesContaining $window 'Data verified' }
    Shot 'selected'
    Press 'Enter'
    $copy = Wait-For 'working copy of the selected fixture' {
        $matches = @(Get-ChildItem -LiteralPath $tempDir -Recurse -Force -File -Filter 'Guide.txt')
        if ($matches.Count -eq 1) { $matches[0].FullName }
    }
    $report.stage = 'edit only the unique fixture in Notepad'
    $result = & pwsh -NoLogo -NoProfile -File "$PSScriptRoot/replay_windows_notepad_save.ps1" -Path $copy -Suffix $suffix -GuideTag $guide -WorkspaceId $app.Id
    if ($LASTEXITCODE) {throw 'Notepad handoff did not complete.'}
    $report.editor = $result | ConvertFrom-Json
    $report.stage = 'pending update'
    $question = Owned-Prompt 'update'
    $null = Wait-For 'Update button' {Find-Named $question 'Update'}
    Start-Sleep -Milliseconds 400
    Shot 'update'
    if ((Get-FileHash -LiteralPath $zip).Hash -cne $report.original) {throw 'Early modification.'}
    $report.stage = 'replace only the test input ZIP'
    [IO.File]::WriteAllBytes($zip,[IO.File]::ReadAllBytes($replacement))
    if ((Get-FileHash -LiteralPath $zip).Hash -cne $report.replacement) {throw 'Expected updated test ZIP bytes.'}
    Click-Control $question 'Update'
    $report.stage = 'conflict'
    $warning = Wait-For 'Keep after disk change' {
        $fg = [ArcForgeDesktop]::GetForegroundWindow()
        if ($fg -ne $window -and [ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id -and (Find-NamesContaining $fg 'Keep')) {$fg}
    }
    Start-Sleep -Milliseconds 700
    Shot 'keep'
    $report.reason = @(Find-NamesContaining $warning ' ')
    $action = Find-NamesContaining $warning 'Keep' | Where-Object { $_ -match '^Keep(…|\.\.\.)?$' } | Select-Object -First 1
    Click-Control $warning $action
    $report.stage = 'save to separate file'
    Start-Sleep -Milliseconds 1000
    $null = Enter-DialogPath $app.Id $kept
    Shot 'save-as'
    Press 'Enter'
    $null = Wait-For 'kept output' { (Test-Path -LiteralPath $kept) -and [ArcForgeDesktop]::GetForegroundWindow() -eq $window }
    Start-Sleep -Milliseconds 900
    Shot 'saved'
    $report.working = (Get-FileHash -LiteralPath $copy).Hash
    $report.kept = (Get-FileHash -LiteralPath $kept).Hash
    $report.final = (Get-FileHash -LiteralPath $zip).Hash
    if ($report.kept -cne $report.working -or $report.replacement -cne $report.final -or $report.final -ceq $report.original) { throw 'Output digest mismatch.' }
    $report.status = 'passed'
} catch {
    $report.error = $_.Exception.Message
    $report.trace = $_.ScriptStackTrace
    try {
        Shot 'failure'
        $report.names = @(Find-NamesContaining ([ArcForgeDesktop]::GetForegroundWindow()) ' ')
    } catch { $report.capture_error = $_.Exception.Message }
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'keep.json')
    if (!$app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
    $app.Dispose()
}
