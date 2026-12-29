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
function Owned-Prompt([string]$Name) {
    Wait-For "owned prompt for $Name" {
        $f = [ArcForgeDesktop]::GetForegroundWindow()
        if ($f -ne $window -and [ArcForgeDesktop]::ProcessOf($f) -eq $app.Id -and
            [ArcForgeDesktop]::Title($f) -ne 'Open archive') { $f }
    } 9
}


function Import-File([string]$Path,[string]$Label) {
    $report.stage = $Label
    Click-Control $window 'Import…'
    $picker = Owned-Prompt 'import'
    Start-Sleep -Milliseconds 650
    $null = Enter-DialogPath $app.Id $Path
    Shot "$Label-picker"
    Press 'Enter'
    $null = Wait-For 'archive window after the picker' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window }
    Start-Sleep -Milliseconds 1500
    Shot "$Label-result"
    $report.messages[$Label] = @(Find-NamesContaining $window 'import')
}
function Open-Editor([string]$Name,[string]$Label) {
    $report.stage = "edit $Name"
    $row = Wait-For 'named preset row with summary' {
        Find-NamesContaining $window $Name | Where-Object { $_.StartsWith("$Name,") -or $_ -eq $Name } | Select-Object -First 1
    }
    Click-Control $window $row
    Click-Control $window 'Edit…'
    Start-Sleep -Milliseconds 1200
    $editor = [ArcForgeDesktop]::GetForegroundWindow()
    Shot "$Label-general"
    $report.pages[$Label] = @(Find-NamesContaining $editor ' ')
    Press 'Escape'
    Start-Sleep -Milliseconds 650
    Shot "$Label-back"
}
$profileDir = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
@{ appearance = 'light'; window = @{ width = 1220; height = 922 } } |
    ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $profileDir 'settings.json')
$work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString('N')))).FullName
$settings = Join-Path $profileDir 'settings.json'
$archive = Join-Path $work 'Field notes.zip'
$inputFile = Join-Path $work 'Studio presets.json'
$invalidFile = Join-Path $work 'Rejected.json'
$create = @{name='Release';preset=@{version=2;kind='create';format='zip';name_pattern='Release-{name}'}}
$extract = @{name='Review copies';preset=@{version=1;kind='extract';existing_files='keep_both'}}
$bad = @{name='Later';preset=@{version=1;kind='extract';format='zip'}}
@{version=1;presets=@($create,$extract)} | ConvertTo-Json -Depth 7 | Set-Content -Encoding utf8NoBOM $inputFile
@{version=1;presets=@($create,$bad)} | ConvertTo-Json -Depth 7 | Set-Content -Encoding utf8NoBOM $invalidFile
$code = @'
import sys,zipfile
with zipfile.ZipFile(sys.argv[1],'x') as z:
    z.writestr(zipfile.ZipInfo('Notes.txt',(2025,9,1,10,30,0)),b'Field notes')
'@
python -I -c $code $archive
if ($LASTEXITCODE) { throw 'Fixture creation failed.' }
$report = [ordered]@{
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    original = (Get-FileHash -LiteralPath $archive).Hash
    messages = [ordered]@{}
    pages = [ordered]@{}
    frames = [ordered]@{}
    status = 'failed'
    stage = 'launch'
}
$start = [Diagnostics.ProcessStartInfo]::new($Application)
$start.UseShellExecute = $false
$start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
$start.ArgumentList.Add($archive)
$app = [Diagnostics.Process]::Start($start)
try {
    $window = Wait-For 'opened ZIP' {
        $w = [ArcForgeDesktop]::Find($app.Id,'Field notes.zip',$false)
        if ($w -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $w -and (Find-Named $w 'Test')) { $w }
    } 40
    [ArcForgeDesktop]::MoveIntoView($window)
    [ArcForgeDesktop]::MovePointer(4,4)
    Start-Sleep -Milliseconds 600
    Press 'Ctrl+Comma'
    $null = Wait-For 'settings' { Find-Named $window 'Find a setting' }
    Click-Control $window 'Presets'
    $null = Wait-For 'presets' { Find-Named $window 'Import…' }
    Shot 'empty'
    Import-File $invalidFile 'rejected'
    $current = Get-Content -LiteralPath $settings -Raw
    if ($current.Contains('Release-{name}')) { throw 'Partial import.' }
    Import-File $inputFile 'first'
    $null = Wait-For 'both items in the profile' {
        $current = Get-Content -LiteralPath $settings -Raw
        $current.Contains('Release-{name}') -and $current.Contains('Review copies')
    } 8
    Open-Editor 'Release' 'creation'
    Click-Control $window 'For extracting'
    Shot 'extracting'
    Open-Editor 'Review copies' 'extraction'
    Import-File $inputFile 'again'
    $report.names = @(Find-NamesContaining $window ' ')
    $current = Get-Content -LiteralPath $settings -Raw
    if ([regex]::Matches($current,'Release-\{name\}').Count -ne 2) { throw 'Unexpected preset count.' }
    if ((Get-FileHash -LiteralPath $archive).Hash -cne $report.original) { throw 'ZIP changed.' }
    $report.status = 'passed'
} catch {
    $report.error = $_.Exception.Message
    $report.trace = $_.ScriptStackTrace
    try {
        Shot 'failure'
        $report.names = @(Find-NamesContaining ([ArcForgeDesktop]::GetForegroundWindow()) '')
    } catch { $report.capture_error = $_.Exception.Message }
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'settings.json')
    if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
    $app.Dispose()
}
