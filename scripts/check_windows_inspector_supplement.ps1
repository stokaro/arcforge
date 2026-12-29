# Focused evidence for #1200 on an isolated hosted Windows desktop.
param([Parameter(Mandatory)][string]$Application, [Parameter(Mandatory)][string]$Output)
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The checks require a disposable interactive hosted desktop.'
}
. "$PSScriptRoot/windows_desktop_input.ps1"
$Application = [IO.Path]::GetFullPath($Application)
$Output = (New-Item -ItemType Directory -Path $Output).FullName
$work = Join-Path $env:RUNNER_TEMP ('Inspector-' + [guid]::NewGuid().ToString('N'))
python "$PSScriptRoot/windows_workspace_fixtures.py" $work --large
if ($LASTEXITCODE) { throw 'Could not create Field notes.zip.' }
$folder = [IO.Directory]::CreateDirectory((Join-Path $work 'Collections/Archives/2026/Expeditions/秋の旅行/Photographs for review/Two different lakes')).FullName
$zip = Join-Path $folder 'Field notes.zip'
$script = @'
import json, hashlib, zipfile, sys
from pathlib import Path
src, target = map(Path,sys.argv[1:])
members = {}
with zipfile.ZipFile(src) as z, zipfile.ZipFile(target,'w') as f:
    for dest, key in [('North/Alpine lake.png','Alpine lake.png'),('South/Alpine lake.png','Blue hour.png')]:
        data=z.read('Illustrations/'+key)
        f.writestr(dest,data)
        members[dest]=hashlib.sha256(data).hexdigest()
    for name in ['Cafe\u0301.txt', '雲の記録.txt', 'دليل الرحلة.txt','A short note.txt']:
        f.writestr(name,name.encode())
    f.writestr('Overview.pdf',z.read('Overview.pdf'))
print(json.dumps(members))
'@
$members = python -I -c $script (Join-Path $work 'Field notes.zip') $zip | ConvertFrom-Json -AsHashtable
if ($LASTEXITCODE) { throw 'Could not create the multilingual archive.' }
function Press([string]$Key) { Send-Chord $app.Id $Key }
function Focus-Command([string]$Name) {
    $null = Move-FocusTo $app.Id @($Name) -Maximum 100
    Press 'Space'
}
function Shot([string]$Name) {
    $front = [ArcForgeDesktop]::GetForegroundWindow()
    if ([ArcForgeDesktop]::ProcessOf($front) -ne $app.Id) { throw "Window not owned by ArcForge at $Name." }
    $report.frames[$Name] = [ordered]@{
        title = [ArcForgeDesktop]::Title($front)
        dpi = [ArcForgeDesktop]::GetDpiForWindow($front)
        pixels = [ArcForgeDesktop]::Capture($front, $app.Id, (Join-Path $Output "$Name.png"))
    }
}
function Click-Named([string]$Name) {
    $bounds = Wait-For $Name {
        $el = Find-Named $window $Name
        if ($el -and (Test-Shown $el) -and $el.Current.IsEnabled) { $el.Current.BoundingRectangle }
    } 12
    [ArcForgeDesktop]::ClickAt($window, ($bounds.Left + $bounds.Width / 2), ($bounds.Top + $bounds.Height / 2))
}
function Select-Row([string]$Name) {
    $el = Wait-For $Name { Find-Row $window $Name }
    $bounds = $el.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($window, ($bounds.Left + $bounds.Width / 2), ($bounds.Top + $bounds.Height / 2))
    $null = Wait-For "selection of $Name" { Test-Selected $window $Name }
}
function Test-Hash {
    foreach ($side in 'North','South') {
        $report.stage = "expand $side"
        Click-Named "Expand $side"
        Select-Row 'Alpine lake.png'
        $null = Wait-For "the image in $side" { Find-NamesContaining $window 'Data verified' } 30
        if (-not (Find-Named $window 'Checksum algorithm')) { Focus-Command 'Info' }
        $report.stage = "Info in $side"
        $null = Wait-For 'checksum in Info' { Find-Named $window 'Checksum algorithm' }
        Start-Sleep -Milliseconds 500
        Shot "$side-info"
        $report["info-$side"] = @((Find-NamesContaining $window 'Alpine lake.png') + @(Find-NamesContaining $window 'Field notes.zip'))
        if (-not (Find-Named $window 'Compute')) {
            $report.stage = 'checksum menu'
            Focus-Command 'Checksum algorithm'
            $null = Wait-For 'Win32 checksum menu' { [ArcForgeDesktop]::PopupContains($app.Id, 'SHA-256') }
            Move-MenuTo $app.Id 'SHA-256'
            Shot 'checksum-menu'
            Press 'Enter'
        }
        $report.stage = "compute in $side"
        $null = Wait-For 'Compute button' { Find-Named $window 'Compute' }
        Focus-Command 'Compute'
        $null = Wait-For 'copy enabled' {
            $el = Find-Named $window 'Copy SHA-256'
            $el -and $el.Current.IsEnabled
        }
        Set-Clipboard -Value 'not copied'
        Focus-Command 'Copy SHA-256'
        $expected = $members["$side/Alpine lake.png"]
        $null = Wait-For 'complete digest on clipboard' { (Get-Clipboard -Raw) -eq $expected }
        $report["copied-$side"] = Get-Clipboard -Raw
        $report["focus-$side"] = Describe-Element (Get-Focused $app.Id)
        Shot "$side-copy"
        if ($side -eq 'North') { Click-Named 'Collapse North'; $null = Wait-For 'closed North' { -not (Find-Row $window 'Alpine lake.png') } }
    }
    if ($report['copied-North'] -eq $report['copied-South']) { throw 'Ambiguous duplicate display name.' }
}
function Test-Plan([bool]$Large) {
    if (-not $Large) { Select-Row 'A short note.txt' }
    $title = if ($Large) { 'Extract all' } else { 'Extract 1 file' }
    $report.stage = $title
    $clock = [Diagnostics.Stopwatch]::StartNew()
    Click-Named $title
    $null = Wait-For 'review in this window' { Find-NamesContaining $window 'Output preview' } 30
    $report.review_ms = $clock.ElapsedMilliseconds
    if (Find-NamesContaining $window 'Checking paths') {
        $button = Find-Typed $window 'Extract' ([System.Windows.Automation.ControlType]::Button)
        if ($button -and $button.Current.IsEnabled) { throw 'Extract enabled during the path check.' }
        $report.extract_disabled = [bool]$button
        Shot "$mode-checking"
    }
    $name = if ($Large) { '100000 files' } else { '1 file ·' }
    $report.summary = Wait-For "summary of $name" { Find-NamesContaining $window $name } 120
    $report.ready_ms = $clock.ElapsedMilliseconds
    $report.enabled = [bool](Find-Typed $window 'Extract' ([System.Windows.Automation.ControlType]::Button)).Current.IsEnabled
    $fragment = if ($Large) { 'Note 000000.txt' } else { 'A short note.txt' }
    $report.output = @(Find-NamesContaining $window $fragment)
    Shot "$mode-plan"
    if (-not $report.enabled -or -not $report.output.Count) { throw 'No ready plan or output sample.' }
    Click-Named 'Cancel'
    $null = Wait-For 'the original list after cancel' {
        -not (Find-Named $window 'Output preview') -and (Find-Row $window $fragment)
    }
    if (-not $Large -and -not (Test-Selected $window $fragment)) { throw 'Lost selection on cancel.' }
    Shot "$mode-return"
}
function Test-Pdf {
    Select-Row 'Overview.pdf'
    $report.stage = 'PDF preview'
    $null = Wait-For 'PDF preview data' { Find-NamesContaining $window 'Data verified' } 30
    Start-Sleep -Milliseconds 1400
    Shot 'pdf-preview'
    Focus-Command 'Hex'
    $null = Wait-For 'PDF in Hex' { (Test-Selected $window 'Overview.pdf') -and (Find-NamesContaining $window 'Data verified') }
    Start-Sleep -Milliseconds 600
    Shot 'pdf-hex'
}
$failed = @()
foreach ($mode in 'hash','narrow','large','pdf') {
    $profileDir = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
    $width = if ($mode -eq 'narrow') { 620 } else { 1240 }
    @{ appearance = 'light'; window = @{ width = $width; height = 860 } } |
        ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $profileDir 'settings.json')
    $archive = if ($mode -eq 'large') { Join-Path $work 'Large.zip' } else { $zip }
    $first = if ($mode -eq 'large') { 'Note 000000.txt' } else { 'North' }
    $report = [ordered]@{
        product = Get-ProductIdentity $Application
        desktop = Get-DesktopIdentity
        original = (Get-FileHash -LiteralPath $archive).Hash
        expected = $members
        frames = [ordered]@{}
        status = 'failed'
        stage = 'launch'
    }
    $before = @(Get-ChildItem -LiteralPath $work -Recurse -Force | ForEach-Object FullName)
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
    $start.ArgumentList.Add($archive)
    $app = [Diagnostics.Process]::Start($start)
    try {
        $window = Wait-For 'the archive' {
            $w = [ArcForgeDesktop]::Find($app.Id, [IO.Path]::GetFileName($archive), $false)
            if ($w -ne [IntPtr]::Zero -and (Find-Row $w $first)) {
                if ($w -eq [ArcForgeDesktop]::GetForegroundWindow()) { $w }
                else { [void][ArcForgeDesktop]::SetForegroundWindow($w) }
            }
        } 90
        [ArcForgeDesktop]::MoveIntoView($window)
        [ArcForgeDesktop]::MovePointer(4,4)
        Start-Sleep -Milliseconds 700
        Shot "$mode-open"
        switch ($mode) {
            hash { Test-Hash }
            narrow { Test-Plan $false }
            large { Test-Plan $true }
            pdf { Test-Pdf }
        }
        $after = @(Get-ChildItem -LiteralPath $work -Recurse -Force | ForEach-Object FullName)
        if ((Compare-Object $before $after) -or (Get-FileHash -LiteralPath $archive).Hash -cne $report.original) {
            throw 'The input or contents of the fixture directory changed.'
        }
        $report.status = 'passed'
    } catch {
        $report.error = $_.Exception.Message
        $report.trace = $_.ScriptStackTrace
        $failed += $mode
        try {
            Shot "$mode-failed"
            $report.focus = Describe-Element (Get-Focused $app.Id)
            $report.names = @(Find-NamesContaining $window ' ')
        } catch { $report.capture_error = $_.Exception.Message }
    } finally {
        $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output "$mode.json")
        if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
        $app.Dispose()
    }
}
if ($failed.Count) { throw "Failed observations: $($failed -join ', ')" }
