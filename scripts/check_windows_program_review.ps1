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
    if ($Label -ne 'rejected') {
        $null = Wait-For 'review before writing' { Find-Named $window 'Import 2 presets' }
        $report.pages[$Label] = @(Find-NamesContaining $window '')
        if ($Label -in 'cancel','again') {
            foreach ($target in 'Release 2','Review copies 2') {
                if ($report.pages[$Label] -notcontains $target) { throw "Missing $target" }
            }
        }
        Shot "$Label-review"
        switch ($Label) {
            'escape' { Press 'Escape' }
            'cancel' { Click-Control $window 'Cancel' }
            default { Click-Control $window 'Import 2 presets' }
        }
        $null = Wait-For 'Presets after answering' { Find-Named $window 'Import…' }
        Start-Sleep -Milliseconds 900
    }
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
    if ($Label -in 'creation','confirm') {
        $null = Wait-For 'computed example' { Find-NamesContaining $editor 'Release-Field notes.zip' }
        Click-Control $editor 'Release-{name}'
        Press 'Ctrl+A'
        [ArcForgeDesktop]::TypeText($app.Id,'../{name}')
        Start-Sleep -Milliseconds 950
        Shot "$Label-invalid"
        $save = Find-NamesContaining $editor 'Save pattern' | Where-Object {$_ -ieq 'Save pattern'} | Select-Object -First 1
        if (!$save -or (Find-Named $editor $save).Current.IsEnabled) {throw 'Invalid pattern was not blocked.'}
        Press 'Ctrl+A'
        [ArcForgeDesktop]::TypeText($app.Id,'Published-{name}')
        $null = Wait-For 'updated example while typing' {Find-NamesContaining $editor 'Published-Field notes.zip'}
        Start-Sleep -Milliseconds 450
        Shot "$Label-preview"
        if ((Get-Content -LiteralPath $settings -Raw).Contains('Published-{name}')) {throw 'Preview changed profile.'}
        if ($Label -eq 'confirm') {Click-Control $editor $save} else {Press 'Escape'}
    } else { Press 'Escape' }
    Start-Sleep -Milliseconds 650
    Shot "$Label-back"
}
$profileDir = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
@{ appearance = 'light'; window = @{ width = 996; height = 700 } } |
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
if ($env:TARGET -eq 'x86_64-pc-windows-msvc' -and $report.desktop.architecture -eq 'Arm64') {
    $start.Environment['GALLIUM_OVERRIDE_CPU_CAPS'] = 'sse2'
    $start.Environment['LP_NATIVE_VECTOR_WIDTH'] = '128'
}
$start.UseShellExecute = $false
$start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
$start.ArgumentList.Add($archive)
$app = [Diagnostics.Process]::Start($start)
try {
    $window = Wait-For 'opened ZIP' {
        if ($app.HasExited) {throw "Application exited on launch with code $($app.ExitCode)."}
        $w = [ArcForgeDesktop]::Find($app.Id,'Field notes.zip',$false)
        if ($w -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $w -and (Find-Named $w 'Test')) { $w }
    } 90
    [ArcForgeDesktop]::MoveIntoView($window)
    [ArcForgeDesktop]::MovePointer(4,4)
    Start-Sleep -Milliseconds 600
    Press 'Ctrl+Comma'
    $null = Wait-For 'settings' { Find-Named $window 'Find a setting' }
    Click-Control $window 'Presets'
    $null = Wait-For 'presets' { Find-Named $window 'Import…' }
    Shot 'empty'
    $report.stage = 'program review'
    $program = @{name='Print handoff';preset=@{version=2;kind='create';format='zip';after=@{version=1;programs=@(@{program='C:\Print studio\Preview only.exe';arguments=@('{archive}');time_limit_seconds=120})}}}
    @{version=1;presets=@($program,$extract)} | ConvertTo-Json -Depth 9 | Set-Content -Encoding utf8NoBOM $inputFile
    Import-File $inputFile 'program'
    $null = Wait-For 'imported settings' { (Get-Content -LiteralPath $settings -Raw).Contains('Print handoff') }
    $current = Get-Content -LiteralPath $settings -Raw | ConvertFrom-Json
    if ($current.PSObject.Properties['approved_preset_programs'] -and $current.approved_preset_programs) { throw 'Import approved a program.' }
    $report.stage = 'inspect'
    Click-Control $window 'Edit…'
    Start-Sleep -Milliseconds 1100
    $editor = [ArcForgeDesktop]::GetForegroundWindow()
    Press 'End'
    Start-Sleep -Milliseconds 950
    $report.pages['afterward'] = @(Find-NamesContaining $editor '')
    Shot 'unapproved'
    if (!(Find-NamesContaining $editor 'Allow these programs')) {throw 'Approval action missing.'}
    Press 'Escape'
    Start-Sleep -Milliseconds 1000
    $current = Get-Content -LiteralPath $settings -Raw | ConvertFrom-Json
    if ($current.PSObject.Properties['approved_preset_programs'] -and $current.approved_preset_programs) {throw 'Closing the editor changed program approvals.'}
    $report.noApproval = $true
    Shot 'after-return'
    $report.stage = 'password page'
    Click-Control $window 'Passwords'
    Start-Sleep -Milliseconds 900
    Shot 'passwords'
    $forget = Find-Named $window 'Forget all…'
    if ($forget -and $forget.Current.IsEnabled) {
        Click-Control $window 'Forget all…'
        $confirm = Owned-Prompt 'passwords'
        Start-Sleep -Milliseconds 900
        $report.focus = [System.Windows.Automation.AutomationElement]::FocusedElement.Current.Name
        Shot 'forget-all'
        Press 'Escape'
        Start-Sleep -Milliseconds 1100
        Shot 'forget-cancel'
        $report.afterCancel = @(Find-NamesContaining $window 'password')
        if ($report.focus -cne 'Cancel' -or !(Find-Named $window 'Forget all…') -or !$report.afterCancel) {
            throw 'Dismissing the password prompt lost the Passwords page.'
        }
    } else { throw 'Forget all was unavailable.' }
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
