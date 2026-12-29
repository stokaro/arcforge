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
$image = Join-Path $work 'fixtures.vhd'
python -I "$PSScriptRoot/windows_volumes_fixture.py" $image
if ($LASTEXITCODE) {throw 'Could not create volume fixtures.'}
$report = [ordered]@{
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    frames = [ordered]@{}
    status = 'failed'
    stage = 'mount new test file'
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
    $archive = Join-Path $tiny 'Lake photographs.zip'
    python -I -c "import sys,zipfile;z=zipfile.ZipFile(sys.argv[1],'x');z.writestr('North.txt',b'Archive move test');z.writestr('Frames.bin',bytes(40*1024*1024));z.close()" $archive
    if ($LASTEXITCODE) {throw 'Cannot produce test ZIP.'}
    $report.original = (Get-FileHash -LiteralPath $archive).Hash
    $report.length = (Get-Item -LiteralPath $archive).Length
    $report.stage = 'launch'
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
    $start.ArgumentList.Add($archive)
    $app = [Diagnostics.Process]::Start($start)
    $window = Wait-For 'opened test archive' {
        $w = [ArcForgeDesktop]::Find($app.Id,'Lake photographs.zip',$false)
        if ($w -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $w -and (Find-Named $w 'Test')) { $w }
    } 45
    [ArcForgeDesktop]::MoveIntoView($window)
    [ArcForgeDesktop]::MovePointer(4,4)
    Start-Sleep -Milliseconds 600
    $null = Select-ArchiveRow $app.Id 'North.txt'
    $report.stage = 'Recycle Bin capacity for a generated ZIP'
    Start-Sleep -Milliseconds 600
    Shot 'original'
    Press 'Alt+F'
    $null = Wait-For 'File menu' { [ArcForgeDesktop]::PopupContains($app.Id,'Open archive') }
    Move-MenuTo $app.Id 'Move archive to'
    Press 'Right'
    $null = Wait-For 'move options' { [ArcForgeDesktop]::PopupContains($app.Id,'Move to Recycle Bin') }
    Move-MenuTo $app.Id 'Move to Recycle Bin'
    Shot 'command'
    if (![ArcForgeDesktop]::PopupHighlighted($app.Id,'Move to Recycle Bin') -or
        [ArcForgeDesktop]::Title($window) -notlike '*Lake photographs.zip*' -or
        (Get-FileHash -LiteralPath $archive).Hash -cne $report.original) {throw 'Wrong target.'}
    Press 'Enter'
    $report.stage = 'no permanent action'
    Start-Sleep -Seconds 2
    $fg=[ArcForgeDesktop]::GetForegroundWindow()
    if ([ArcForgeDesktop]::ProcessOf($fg) -ne $app.Id) {throw 'No application owner.'}
    if ($fg -ne $window) {
        $report.labels = @(Find-NamesContaining $fg ' ')
        $report.default = (Get-Focused $app.Id).Current.Name
        Shot 'system'
        if ($report.default -cne 'No' -or [ArcForgeDesktop]::GetForegroundWindow() -ne $fg -or
            (Get-Focused $app.Id).Current.Name -cne 'No') {Press 'Escape'; throw 'Expected initial focus on No.'}
        Press 'Enter'
        $null = Wait-For 'back to the original archive' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window }
        Start-Sleep -Milliseconds 900
        $report.kept = (Test-Selected $window 'North.txt') -and (Get-FileHash -LiteralPath $archive).Hash -ceq $report.original
        Shot 'decline'
        if (!$report.kept) {throw 'Decline did not retain the original.'}
    } else {
        $report.kept = (Test-Path -LiteralPath $archive)
        Shot 'automatic'
        throw 'Missing warning'
    }
    $report.stage='ordinary recycle'
    $small = Join-Path $tiny 'Check bin.zip'
    python -I -c "import sys,zipfile;z=zipfile.ZipFile(sys.argv[1],'x');z.writestr('North.txt',b'Keep in the bin');z.close()" $small
    if ($LASTEXITCODE) {throw 'No small ZIP.'}
    $report.small=(Get-FileHash -LiteralPath $small).Hash
    Press 'Ctrl+O'
    $null=Wait-For 'open archive picker' {
        $front = [ArcForgeDesktop]::GetForegroundWindow()
        [ArcForgeDesktop]::Owner($front) -eq $window -and [ArcForgeDesktop]::Title($front) -eq 'Open archive'
    }
    $null = Enter-DialogPath $app.Id $small
    Press 'Enter'
    $null=Wait-For 'small new archive' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and [ArcForgeDesktop]::Title($window) -like '*Check bin.zip*' -and (Find-Row $window 'North.txt') }
    Start-Sleep -Milliseconds 700
    Shot 'small'
    Press 'Alt+F'
    $null = Wait-For 'File menu' { [ArcForgeDesktop]::PopupContains($app.Id,'Open archive') }
    Move-MenuTo $app.Id 'Move archive to'
    Press 'Right'
    $null = Wait-For 'move options' { [ArcForgeDesktop]::PopupContains($app.Id,'Move to Recycle Bin') }
    Move-MenuTo $app.Id 'Move to Recycle Bin'
    Shot 'recycle'
    if (![ArcForgeDesktop]::PopupHighlighted($app.Id,'Move to Recycle Bin') -or
        [ArcForgeDesktop]::Title($window) -notlike '*Check bin.zip*' -or
        (Get-FileHash -LiteralPath $small).Hash -cne $report.small) {throw 'Wrong target.'}
    Press 'Enter'
    $null=Wait-For 'the source path to leave the workspace' {
        !(Test-Path -LiteralPath $small) -and [ArcForgeDesktop]::Title($window) -notlike '*Check bin.zip*'
    } 12
    Start-Sleep -Seconds 1
    Shot 'closed'
    $shell=New-Object -ComObject Shell.Application
    $report.recycled=$false
    foreach($item in $shell.Namespace(10).Items()) {
        if ($item.Name -like 'Check bin*' -and $item.Path.StartsWith($tiny.Substring(0,2)) -and
            (Test-Path -LiteralPath $item.Path -PathType Leaf) -and
            (Get-FileHash -LiteralPath $item.Path).Hash -ceq $report.small) { $report.recycled=$true }
    }
    $report.sourceUnchanged=(Get-FileHash -LiteralPath $archive).Hash -ceq $report.original
    if (!$report.recycled -or !$report.sourceUnchanged) {throw 'Missing a retained file.'}
    $report.status = 'passed'
} catch {
    $report.error = $_.Exception.Message
    $report.trace = $_.ScriptStackTrace
    if ($app) {try {Shot 'failure'} catch {}}
    throw
} finally {
    if ($app) {
        if (!$app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
        $app.Dispose()
    }
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'recycle.json')
    if ($mounted) { Dismount-DiskImage -ImagePath $image -ErrorAction Stop }
}
