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
$child = Join-Path $work 'Guide.txt'
$tempDir = [IO.Directory]::CreateDirectory((Join-Path $work 'private')).FullName
[IO.File]::WriteAllText($child, 'ZIP acceptance guide. ' + [guid]::NewGuid().ToString())
$fixtureKey = [guid]::NewGuid().ToString('N')
Push-Location $work
try {
    & 7z.exe a -tzip -mem=AES256 "-p$fixtureKey" 'Delivery.zip' 'Guide.txt' | Out-Null
    if ($LASTEXITCODE) {throw 'Could not create fixture envelope.'}
} finally {Pop-Location}
python -I -c "import zipfile,sys;z=zipfile.ZipFile(sys.argv[1]);assert z.namelist()==['Guide.txt'] and z.infolist()[0].flag_bits&1" $outer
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
$start.Environment['TEMP'] = $tempDir
$start.Environment['TMP'] = $tempDir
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
    $null = Select-ArchiveRow $app.Id 'Guide.txt'
    Start-Sleep -Milliseconds 900
    Shot 'encrypted-entry'
    Click-Control $window 'Enter password…'
    $report.stage = 'unlock this fixture'
    $prompt = Owned-Prompt 'nested entry'
    Start-Sleep -Milliseconds 750
    Shot 'unlock'
    $report.title = [ArcForgeDesktop]::Title($prompt)
    $null = Wait-For 'native protected edit on this prompt' {
        $control = [ArcForgeNativeFocus]::FocusedEdit($prompt)
        $control -ne [IntPtr]::Zero -and [ArcForgeDesktop]::HasPasswordStyle($control)
    }
    if ([ArcForgeDesktop]::GetForegroundWindow() -ne $prompt) {throw 'Lost password owner.'}
    [ArcForgeDesktop]::TypeText($app.Id,$fixtureKey)
    Press 'Enter'
    $fixtureKey = $null
    $null = Wait-For 'encrypted ZIP verified' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and !(Find-Named $window 'Enter password…') }
    Start-Sleep -Milliseconds 1600
    $report.stage = 'ask before sharing'
    Shot 'verified-entry'
    $null = Select-ArchiveRow $app.Id 'Guide.txt'
    Press 'Enter'
    function Copies { @(Get-ChildItem -LiteralPath $tempDir -Recurse -Force -File -Filter 'Guide.txt') }
    function Check-External {
        $fg = [ArcForgeDesktop]::GetForegroundWindow()
        if ($fg -eq $window -or $fg -eq [IntPtr]::Zero) {return}
        if ([ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id) { return 'confirmation' }
        if ([ArcForgeDesktop]::Title($fg) -like '*Guide.txt*Notepad*' -and @(Copies).Count -eq 1) {return 'external'}
    }
    $report.first = Wait-For 'an explicit decision' {Check-External} 18
    if ($report.first -eq 'external') {throw 'The test document reached Notepad before the confirmation.'}
    $prompt = Owned-Prompt 'handoff'
    Start-Sleep -Milliseconds 400
    Shot 'consent'
    if ([ArcForgeDesktop]::Title($prompt) -match 'Guide\.txt') {throw 'Protected filename in alert.'}
    $report.stage = 'decline'
    Press 'Escape'
    $null = Wait-For 'cancel keeps the selection and releases the private copy' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Test-Selected $window 'Guide.txt') -and @(Copies).Count -eq 0
    }
    Start-Sleep -Milliseconds 700
    Shot 'declined'
    $report.afterDecline = @(Copies).Count
    $report.stage = 'explicit handoff'
    Press 'Enter'
    $prompt = Owned-Prompt 'retry'
    Start-Sleep -Milliseconds 400
    Shot 'retry'
    Click-Control $prompt 'Open'
    $null = Wait-For 'Notepad after Open' {(Check-External) -eq 'external'} 20
    $report.afterOpen = @(Copies).Count
    $report.sameBytes = (Get-FileHash -LiteralPath @(Copies)[0].FullName).Hash -ceq $report.child
    if (!$report.sameBytes) {throw 'Working copy bytes do not match.'}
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
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'external.json')
    if (!$app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
    $app.Dispose()
}
