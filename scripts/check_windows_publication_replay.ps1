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
@{ appearance = 'light'; window = @{ width = 1150; height = 870 } } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $profileDir 'settings.json')
$work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString('N')))).FullName
if ([IO.DriveInfo]::new([IO.Path]::GetPathRoot($work)).AvailableFreeSpace -lt 3GB) {throw 'Expected free space for test inputs.'}
$source = [IO.Directory]::CreateDirectory((Join-Path $work 'Field notes')).FullName
$code = @'
import pathlib,sys,random
d=pathlib.Path(sys.argv[1])
chunk=random.Random(1200).randbytes(1024*1024)
with (d/'Frames.bin').open('xb') as f:
    for _ in range(103):
        f.write(chunk)
for i in range(8000):
    (d/('note-%05d.txt'%i)).write_text('Notes %05d'%i)
'@
python -I -c $code $source
if ($LASTEXITCODE) {throw 'Test input creation failed.'}
$report = [ordered]@{
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    original = (Get-FileHash -LiteralPath (Join-Path $source 'Frames.bin')).Hash
    frames = [ordered]@{}
    status = 'failed'
    stage = 'launch'
}
function Record-Publication([string]$Name) {
    $fg=[ArcForgeDesktop]::GetForegroundWindow()
    if ([ArcForgeDesktop]::ProcessOf($fg) -ne $app.Id) {throw 'Window owner changed.'}
    $report.frames[$Name]=[ordered]@{
        title=[ArcForgeDesktop]::Title($fg)
        dpi=[ArcForgeDesktop]::GetDpiForWindow($fg)
        pixels=[ArcForgeDesktop]::Capture($fg,$app.Id,(Join-Path $Output "$Name.png"))
    }
    $report[$Name]=@(Find-NamesContaining $fg ' ' | Select-Object -First 17)
}
function Choose([string]$name) {
    $report.stage=$name
    $null=Move-FocusTo $app.Id @($name) -Maximum 64
    Press 'Space'
    Start-Sleep -Milliseconds 570
}
$start = [Diagnostics.ProcessStartInfo]::new($Application)
$start.UseShellExecute = $false
$start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
$start.ArgumentList.Add('--compress')
$start.ArgumentList.Add('--')
$start.ArgumentList.Add($source)
$app = [Diagnostics.Process]::Start($start)
try {
    $window = Wait-For 'creation form' {
        $w = [ArcForgeDesktop]::Find($app.Id,'New archive',$true)
        if ($w -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $w -and (Find-Named $w 'More options')) { $w }
    } 90
    [ArcForgeDesktop]::MovePointer(4,4)
    $null=Wait-For 'input reading finished' {
        $b=Find-Named $window 'More options'
        if ((Test-Shown $b) -and $b.Current.IsEnabled) {$true}
    } 180
    Record-Publication 'source'
    Choose 'More options'
    foreach ($step in 'purpose','compression','protection','parts') { Choose 'Next' }
    $null = Move-FocusTo $app.Id @('One file') -Maximum 55
    Press 'Down'
    $null = Wait-For 'Part size' {Find-NamesContaining $window 'Size of a part'}
    Start-Sleep -Milliseconds 800
    Record-Publication 'parts'
    Choose 'Next'
    Record-Publication 'destination'
    Choose 'Create'
    Start-Sleep -Milliseconds 950
    Record-Publication 'writing'
    $report.stage='wait for both published parts'
    $t=[Diagnostics.Stopwatch]::StartNew()
    do {
        $paths = @([IO.Directory]::GetFiles($work,'Field notes*') | Where-Object {$_ -match '(?i)\.(?:z01|zip|001|002)$'})
        if ($paths.Count -eq 2) {break}
        Start-Sleep -Milliseconds 7
    } while ($t.Elapsed.TotalSeconds -lt 255)
    if ($paths.Count -ne 2) {throw 'Did not see both final paths together.'}
    $report.publishedMs=$t.ElapsedMilliseconds
    Press 'Escape'
    Start-Sleep -Milliseconds 320
    Record-Publication 'opening'
    Start-Sleep -Milliseconds 2200
    Record-Publication 'result'
    $report.partsOnDisk=@($paths | ForEach-Object {[ordered]@{name=[IO.Path]::GetFileName($_);length=(Get-Item -LiteralPath $_).Length;sha256=(Get-FileHash -LiteralPath $_).Hash}})
    if ((Get-FileHash -LiteralPath (Join-Path $source 'Frames.bin')).Hash -cne $report.original) {throw 'Original changed.'}
    if (($report.result -join ' ') -notmatch 'not opened.*canceled') {throw 'Did not catch the opening phase.'}
    $report.stage='show the published set in Explorer'
    $resultDialog=[ArcForgeDesktop]::GetForegroundWindow()
    Click-Control $resultDialog 'Open file location'
    $shell=New-Object -ComObject Shell.Application
    $report.selected = Wait-For 'selected final ZIP in the isolated destination' {
        foreach ($w in @($shell.Windows())) {
            try {
                if ($w.Document.Folder.Self.Path -eq $work) {
                    $names=@($w.Document.SelectedItems() | ForEach-Object {$_.Path} | Where-Object {$_ -in $paths} | ForEach-Object {[IO.Path]::GetFileName($_)})
                    if ($names.Count -ge 1) {return $names[0]}
                }
            } catch {}
        }
    } 14
    $report.stage='independent verification'
    $last = Join-Path $work 'Field notes.zip'
    $report.verified = python -I -c @'
import subprocess,pathlib,sys,hashlib
a=pathlib.Path(sys.argv[1])
subprocess.run(['7z','t',str(a)],check=True,stdout=subprocess.DEVNULL)
d=pathlib.Path(sys.argv[2])
expected=hashlib.sha256((d/'Frames.bin').read_bytes()).digest()
assert hashlib.sha256(subprocess.check_output(['7z','x','-so',str(a),'Field notes/Frames.bin'])).digest()==expected
print('Full set passed 7z t, Frames.bin digest matched')
'@ $last $source
    if ($LASTEXITCODE) {throw 'Independent set verification failed.'}
    $report.stage='activity'
    $main=[ArcForgeDesktop]::Find($app.Id,'ArcForge',$false)
    if ($main -ne [IntPtr]::Zero) {
        [void][ArcForgeDesktop]::SetForegroundWindow($main)
        Start-Sleep -Milliseconds 500
        if ([ArcForgeDesktop]::GetForegroundWindow() -eq $main) {
            Press 'Ctrl+J'
            Start-Sleep -Milliseconds 800
            Record-Publication 'activity'
        }
    }
    $report.status='observed'
} catch {
    $report.error = $_.Exception.Message
    $report.trace = $_.ScriptStackTrace
    try {Record-Publication 'failure'} catch {}
    throw
} finally {
    $report | ConvertTo-Json -Depth 9 | Set-Content -LiteralPath (Join-Path $Output 'publication.json')
    if (!$app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
    $app.Dispose()
}
