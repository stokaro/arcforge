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


function Set-Name([string]$Value) {
    $rect = Wait-For 'folder name' {
        $el = Find-Typed $window 'Folder name' ([System.Windows.Automation.ControlType]::Edit)
        if (Test-Shown $el) { $el.Current.BoundingRectangle }
    } 10
    [ArcForgeDesktop]::ClickAt($window, ($rect.Left + 18), ($rect.Top + $rect.Height / 2))
    Press 'Ctrl+A'
    [ArcForgeDesktop]::TypeText($app.Id, $Value)
    $null = Wait-For "edit $Value" { (Get-ElementValue (Get-Focused $app.Id)) -ceq $Value }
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
Set-Content -LiteralPath $archive -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3`r`n" -Encoding ASCII -NoNewline
$image = Join-Path $work 'fixtures.vhd'
python -I "$PSScriptRoot/windows_volumes_fixture.py" $image
if ($LASTEXITCODE) {throw 'Could not create volume fixtures.'}
$report = [ordered]@{
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    original = (Get-FileHash -LiteralPath $archive).Hash
    mark = (Get-Content -Raw -LiteralPath $archive -Stream Zone.Identifier)
    frames = [ordered]@{}
    status = 'failed'
    stage = 'mount new test file'
}
function Choose-Output([string]$Path) {
    Click-Control $window 'Browse…'
    $title = 'Choose a folder for extraction'
    $null = Wait-For 'native folder dialog' { [ArcForgeDesktop]::Find($app.Id,$title,$true) -ne [IntPtr]::Zero }
    $null = Enter-DialogPath $app.Id $Path
    Press 'Enter'
    Start-Sleep -Milliseconds 1700
    if ([ArcForgeDesktop]::Find($app.Id,$title,$true) -ne [IntPtr]::Zero) {
        $null = Move-FocusTo $app.Id @('Select Folder')
        Press 'Enter'
    }
    $null = Wait-For 'return to the plan' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Find-Named $window 'Browse…') }
    Start-Sleep -Milliseconds 1100
}
function Start-Plan {
    Press 'Alt+A'
    $null = Wait-For 'the native Archive menu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Extract all') }
    Move-MenuTo $app.Id 'Extract all'
    Press 'Enter'
    $null = Wait-For 'draft' { Find-Named $window 'Browse…' }
}
function Start-Extract {
    $b = Find-Typed $window 'Extract' ([System.Windows.Automation.ControlType]::Button)
    if (!$b -or !$b.Current.IsEnabled) {return $false}
    $r = $b.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($window, ($r.Left + $r.Width/2), ($r.Top + $r.Height/2))
    Start-Sleep -Milliseconds 1800
    return $true
}
function Record-State([string]$Name) {
    $fg = [ArcForgeDesktop]::GetForegroundWindow()
    Shot $Name
    $report[$Name]=@(Find-NamesContaining $fg ' ' | Where-Object {$_ -match 'space|bytes|mark|disk|extrac|fail|support|storage|room|free|warning|available|destination|folder|cannot|access|not '})
}
$app = $null
$mounted = $false
try {
    $attached = Mount-DiskImage -ImagePath $image -StorageType VHD -PassThru -ErrorAction Stop
    $mounted = $true
    $vols = @(Wait-For 'the two test volumes' {
        $v = @($attached | Get-Disk | Get-Partition | Get-Volume | Where-Object {$_.DriveLetter -and $_.FileSystemLabel -in 'TINY','PROJECTS'})
        if ($v.Count -eq 2) {$v}
    } 20)
    $report.volumes=@($vols | Select-Object DriveLetter,FileSystemLabel,FileSystemType,Size,SizeRemaining)
    foreach ($v in $vols) {
        if ($v.FileSystemType -ne 'FAT' -or $v.Size -gt 385MB) {throw 'Unexpected filesystem.'}
        $d = (New-Item -ItemType Directory -Path "$($v.DriveLetter):\Review" -ErrorAction Stop).FullName
        if ($v.FileSystemLabel -eq 'TINY' -and $v.SizeRemaining -lt 256MB) {$tiny = $d}
        if ($v.FileSystemLabel -eq 'PROJECTS' -and $v.SizeRemaining -gt 256MB) {$large = $d}
    }
    if (!$tiny -or !$large) {throw 'Both output paths must belong to the test image.'}
    # Small volumes reserve 5 percent. Keep two MiB free on the disposable
    # 64 MiB image partition before planning, without touching Review.
    $ballast = Join-Path (Split-Path -Parent $tiny) 'Reserved.bin'
    $file = [IO.File]::Open($ballast, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
    try { $file.SetLength(62MB) } finally { $file.Dispose() }
    $after = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($tiny))
    $report.freeBefore = $after.AvailableFreeSpace
    $report.reserve = [Math]::Floor($after.TotalSize / 20)
    if ($report.freeBefore -ge $report.reserve) {throw 'Expected free space below the reserve.'}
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
    $report.stage = 'inspect small volume'
    Start-Plan
    Choose-Output $tiny
    Set-Name 'Field notes test'
    Start-Sleep -Milliseconds 600
    Record-State 'small-plan'
    if (!(Find-NamesContaining $window $tiny)) { throw 'Small volume was not selected.' }
    $report.startedSmall = Start-Extract
    Record-State 'small-result'
    $report.smallOutput = @(Get-ChildItem -LiteralPath $tiny -Recurse -Force).Count
    if ($report.smallOutput) {throw 'Output on undersized volume.'}
    $dialog = [ArcForgeDesktop]::GetForegroundWindow()
    Click-Control $dialog 'Edit destination'
    $report.stage = 'restore the plan'
    $null = Wait-For 'original plan' {Find-Named $window 'Browse…'}
    $edit = Find-Typed $window 'Folder name' ([System.Windows.Automation.ControlType]::Edit)
    $report.sameDraft = (Get-ElementValue $edit) -ceq 'Field notes test' -and [bool](Find-NamesContaining $window $tiny)
    Record-State 'restored'
    if (!$report.sameDraft) {throw 'Draft changed.'}
    $report.stage = 'recheck the new destination'
    $collision = New-Item -ItemType Directory -Path (Join-Path $large 'Field notes test')
    [IO.File]::WriteAllText((Join-Path $collision.FullName 'North.txt'),'from before')
    Choose-Output $large
    Record-State 'rechecked'
    $report.occupiedIntact = [IO.File]::ReadAllText((Join-Path $collision.FullName 'North.txt')) -ceq 'from before'
    if (!$report.occupiedIntact) {throw 'Changed file during review.'}
    Set-Name 'Final notes'
    Start-Sleep -Milliseconds 700
    Record-State 'other-plan'
    if (!(Find-NamesContaining $window $large)) {throw 'Larger volume was not selected.'}
    if (!(Start-Extract)) {throw 'Extract was unavailable.'}
    Record-State 'other-result'
    $report.files=@(Get-ChildItem -LiteralPath (Join-Path $large 'Final notes') -File -Recurse|ForEach-Object {
        [ordered]@{name=$_.Name;length=$_.Length;sha256=(Get-FileHash -LiteralPath $_.FullName).Hash}
    })
    if ($report.files.Count -ne 3) {throw 'Expected all three outputs.'}
    foreach ($item in $report.files) {
        $text = 'Notes from ' + [IO.Path]::GetFileNameWithoutExtension($item.name) + '.'
        if ($item.sha256 -cne [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::ASCII.GetBytes($text)))) {throw 'Wrong output content.'}
    }
    if ([ArcForgeDesktop]::GetForegroundWindow() -ne $window) {
        Press 'Escape'
        Start-Sleep -Milliseconds 800
    }
    Record-State 'after-report'
    if ((Get-FileHash -LiteralPath $archive).Hash -cne $report.original) {throw 'Input bytes changed.'}
    $report.status = 'observed'
} catch {
    $report.error = $_.Exception.Message
    $report.trace = $_.ScriptStackTrace
    if ($app) {try {Record-State 'failure'} catch {}}
    throw
} finally {
    if ($app) {
        if (!$app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
        $app.Dispose()
    }
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'volumes.json')
    if ($mounted) { Dismount-DiskImage -ImagePath $image -ErrorAction Stop }
}
