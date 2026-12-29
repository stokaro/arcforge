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
    $env:ARCFORGE_RECYCLE_FIXTURE=$tiny
    cargo test --locked --target $env:TARGET -p arcforge-platform-windows --lib probe_recycle_flags -- --ignored --nocapture
    if ($LASTEXITCODE) {throw 'Could not verify shell flags.'}
    $report.status='observed'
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
