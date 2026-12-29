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
if ([IO.DriveInfo]::new([IO.Path]::GetPathRoot($work)).AvailableFreeSpace -lt 3GB) {throw 'Not enough room for the test.'}
$archive = Join-Path $work 'Field notes.bin.gz'
$code = @'
import sys,gzip,hashlib,random
target=hashlib.sha256()
with gzip.GzipFile(sys.argv[1],"xb",compresslevel=2,mtime=0) as f:
    data=random.Random(1200).randbytes(24576)
    for _ in range(12288):
        f.write(data)
        target.update(data)
print(target.hexdigest())
'@
$expected = python -I -c $code $archive
if ($LASTEXITCODE) {throw 'Could not produce gzip fixture.'}
$report = [ordered]@{
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    original = (Get-FileHash -LiteralPath $archive).Hash
    expected = $expected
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
    $window = Wait-For 'gzip in ArcForge' {
        $w = [ArcForgeDesktop]::Find($app.Id,'Field notes.bin.gz',$false)
        if ($w -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $w -and (Find-Named $w 'Test')) { $w }
    } 45
    [ArcForgeDesktop]::MoveIntoView($window)
    [ArcForgeDesktop]::MovePointer(4,4)
    Start-Sleep -Milliseconds 800
    $report.stage = 'plan'
    Shot 'input'
    Click-Control $window 'Extract all'
    $null = Wait-For 'plan enabled' {
        $b=Find-Typed $window 'Extract' ([System.Windows.Automation.ControlType]::Button)
        if ((Test-Shown $b) -and $b.Current.IsEnabled) {$true}
    } 15
    Start-Sleep -Milliseconds 400
    Shot 'plan'
    $report.stage = 'progress'
    Click-Control $window 'Extract'
    $deadline = [Diagnostics.Stopwatch]::StartNew()
    $previous = ''
    $count = 0
    while ($deadline.Elapsed.TotalSeconds -lt 85 -and $count -lt 3) {
        $fg = [ArcForgeDesktop]::GetForegroundWindow()
        if ($fg -ne $window -and [ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id) {
            $btn = Find-Named $fg 'Continue in background'
            if ((Test-Shown $btn) -and $btn.Current.IsEnabled) {
                $names = @(Find-NamesContaining $fg ' ')
                $value = @($names | Where-Object {$_ -match '[1-9].*(ki?b|mi?b|gi?b)'}) -join ' '
                if ($value -and $value -cne $previous) {
                    $count++
                    $previous = $value
                    $report["sample$count"] = $names
                    Shot "progress-$count"
                }
            } elseif (Find-NamesContaining $fg 'Extraction complete') {break}
        }
        Start-Sleep -Milliseconds 130
    }
    $report.stage = 'verify'
    $complete=Wait-For 'successful output report' {
        $fg = [ArcForgeDesktop]::GetForegroundWindow()
        if ($fg -ne $window -and [ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id -and (Find-NamesContaining $fg 'Extraction complete')) {$fg}
    } 125
    Shot 'result'
    $files = @(Get-ChildItem -LiteralPath $work -Recurse -File | Where-Object {$_.FullName -ne $archive})
    if ($files.Count -ne 1) {throw 'Expected exactly one output file.'}
    $report.outputBytes = $files[0].Length
    $report.outputHash = (Get-FileHash -LiteralPath $files[0].FullName).Hash
    if ($report.outputHash -ne $expected -or (Get-FileHash -LiteralPath $archive).Hash -cne $report.original) {throw 'Incorrect output or changed source.'}
    if ($count -lt 1) {throw 'No writing sample captured.'}
    $report.status = 'observed'
} catch {
    $report.error = $_.Exception.Message
    $report.trace = $_.ScriptStackTrace
    try {
        Shot 'failure'
        $fg=[ArcForgeDesktop]::GetForegroundWindow()
        $report.labels = @(Find-NamesContaining $fg ' ')
    } catch {}
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'stream.json')
    if (!$app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
    $app.Dispose()
}
