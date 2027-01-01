param([Parameter(Mandatory)][string]$Application,[Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {throw 'Expected an interactive hosted runner.'}
. "$PSScriptRoot/windows_desktop_input.ps1"
# Follow check_windows_archive_folder_ui.ps1 on this disposable VM only.
# Dismiss the first-run overlay without selecting any privacy options.
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
Get-Process -Name UserOOBEBroker, CloudExperienceHostBroker, WWAHost -ErrorAction SilentlyContinue |
    Where-Object { $_.SessionId -eq $session } | Stop-Process -Force -ErrorAction SilentlyContinue
$Application = [IO.Path]::GetFullPath($Application)
$Output=[IO.Path]::GetFullPath($Output)
$null=New-Item -ItemType Directory -Path $Output
$fixture=Join-Path $env:RUNNER_TEMP 'Projects'
$archive=Join-Path $fixture 'Field notes.zip'
python -B "$PSScriptRoot/design_fixture.py" $fixture
if ($LASTEXITCODE) {throw 'Failed to prepare archive.'}
7z a -t7z (Join-Path $fixture 'Postcards.7z') (Join-Path $fixture 'Drafts.zip') | Out-Host
if ($LASTEXITCODE) {throw 'Failed to prepare 7-Zip source.'}
$portable=(New-Item -ItemType Directory -Path (Join-Path $fixture 'portable')).FullName
function Path-Record([string]$name) {
    @{encoding='windows-wide-le-hex';value=[Convert]::ToHexString([Text.Encoding]::Unicode.GetBytes((Join-Path $fixture $name))).ToLowerInvariant()}
}
$settings=@{
    appearance='light'; window=@{width=1024;height=614}
    folders_first=$true
    favorite_places=@(foreach($dir in 'Pictures','Projects'){@{label=$dir;path=(Path-Record $dir)}})
    recent_archives=@(foreach($name in 'Postcards.7z','Trail maps.zip','Portfolio.zip','Drafts.zip'){Path-Record $name})
}
$settings|ConvertTo-Json -Depth 6|Set-Content -LiteralPath (Join-Path $portable 'settings.json')
$hash=(Get-FileHash -LiteralPath $archive).Hash
$report=[ordered]@{desktop=Get-DesktopIdentity; product=Get-ProductIdentity $Application;fixture=$hash; frames=[ordered]@{};status='failed'}
function Set-DisplayScale([int]$Percent) {
    $record=Join-Path $Output "scale-$Percent.json"
    & powershell.exe -NoProfile -File "$PSScriptRoot/probe_windows_motion_scale.ps1" -Report $record -Percent $Percent|Out-Host
    if ($LASTEXITCODE) {throw "Cannot set scale $Percent."}
    Get-Process -Name SystemSettings -ErrorAction SilentlyContinue|ForEach-Object {[void]$_.CloseMainWindow()}
    $r=Get-Content -LiteralPath $record -Raw|ConvertFrom-Json
    if ($r.after_dpi -ne ($Percent*96/100)) {throw "Expected $Percent%, got $($r.after_dpi) DPI."}
}
function Fit-Frame([int]$h) {
    for ($i=0;$i -lt 6;$i++){
        [ArcForgeDesktop]::FitFrame($window,1536,$h)
        Start-Sleep -Milliseconds 480
        $size=[ArcForgeDesktop]::FrameSize($window)
        if ($size[0] -eq 1536 -and $size[1] -eq $h) {return}
    }
    throw "DWM returned $size, expected 1536 by $h."
}
function Wait-ArchiveForeground {
    if ([ArcForgeDesktop]::GetForegroundWindow() -eq $script:window) {return}
    Write-Host "Another window has the foreground. Pausing the replay."
    $null=Wait-For 'archive window before desktop input' {
        if ($script:app.HasExited) {throw 'The archive window exited.'}
        if ([ArcForgeDesktop]::GetForegroundWindow() -eq $script:window) {return $true}
        [void][ArcForgeDesktop]::SetForegroundWindow($script:window)
    } 85
    Start-Sleep -Milliseconds 400
}
function Press-Label([string]$text) {
    $element=Wait-For $text {Find-Named $window $text} 15
    $bounds=$element.Current.BoundingRectangle
    Wait-ArchiveForeground
    [ArcForgeDesktop]::ClickAt($window,($bounds.Left+$bounds.Width/2),($bounds.Top+$bounds.Height/2))
    Start-Sleep -Milliseconds 520
}
function Shot([string]$id) {
    [ArcForgeDesktop]::MovePointer(3,3)
    Start-Sleep -Milliseconds 780
    # A runner notification can steal focus between frames. Wait for
    # the actual client before measuring DWM. Do not send input elsewhere.
    Wait-ArchiveForeground
    Start-Sleep -Milliseconds 450
    $dims=[ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output "$id.png"))
    $dpi=[ArcForgeDesktop]::GetDpiForWindow($window)
    $state=[ordered]@{dpi=$dpi;pixels=$dims;selected=@(Get-Rows $window|Where-Object { Test-Selected $window $_.Current.Name }|ForEach-Object {$_.Current.Name})}
    $state.rows=@(Get-Rows $window|ForEach-Object {$r=$_.Current.BoundingRectangle;@{name=$_.Current.Name;x=$r.Left;y=$r.Top;w=$r.Width;h=$r.Height}})
    $state.bounds=[ArcForgeDesktop]::FrameBounds($window)
    $report.frames[$id]=$state
    $state.caption=@()
    $bitmap = [System.Drawing.Bitmap]::new((Join-Path $Output "$id.png"))
    try {
        foreach ($target in @(@(1359,8),@(1428,9),@(1499,20))) {
            $count=0
            $cx=$target[0]
            $sumY=0
            for($y=8;$y -lt 65;$y++) {
                for($x=$cx-22;$x -le $cx+22;$x++) {
                    $rgb=$bitmap.GetPixel($x,$y)
                    if ($rgb.R -lt 130 -and $rgb.G -lt 130 -and $rgb.B -lt 130){ $count++; $sumY+=$y }
                }
            }
            $cy=[int][Math]::Round($sumY/[Math]::Max(1,$count))
            $hit=[ArcForgeDesktop]::HitTest($window,($state.bounds[0]+$cx),($state.bounds[1]+$cy))
            $state.caption+=@{x=$cx;y=$cy;ink=$count;hit=$hit}
            if($count -lt 8 -or $hit -ne $target[1]){throw "Caption at $cx has $count dark pixels and hit-test $hit, expected $($target[1])."}
        }
    } finally { $bitmap.Dispose() }
    Write-Host "Captured $id at $dpi DPI, $dims pixels."
    if ($dpi -ne 144 -or $dims[0] -ne 1536 -or $dims[1] -ne $(if ($id -eq 'D03') {936} else {921})){throw "Incorrect frame at $id."}
}
$app=$null
$window=[IntPtr]::Zero
try{
    Set-DisplayScale 150
    $start=[Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute=$false
    $start.Environment['ARCFORGE_PORTABLE_HOME']=$portable
    $start.ArgumentList.Add($archive)
    $app=[Diagnostics.Process]::Start($start)
    $window=Wait-For 'archive rows at 150%' {
        if ($app.HasExited){throw "Application exited $($app.ExitCode)."}
        $w=[ArcForgeDesktop]::Find($app.Id,'Field notes.zip',$false)
        if ($w -ne [IntPtr]::Zero){
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $w){[void][ArcForgeDesktop]::SetForegroundWindow($w)}
            elseif (Find-Row $w 'Illustrations'){$w}
        }
    } 80
    Fit-Frame 921
    Shot 'root'
    if(Find-Named $window 'Name'){Press-Label 'Name'}
    Press-Label 'Info'
    if (Find-Named $window 'Expand Illustrations') {Press-Label 'Expand Illustrations'}
    if (-not (Find-Row $window 'Alpine lake.png')){
        Wait-ArchiveForeground
        $null=Select-ArchiveRow $app.Id 'Illustrations' -BeforeKey {Wait-ArchiveForeground}
        Wait-ArchiveForeground
        Send-Chord $app.Id 'Right'
        $null=Wait-For 'illustrations expanded' {Find-Row $window 'Alpine lake.png'}
    }
    if (@(Get-Rows $window|Where-Object {Test-Selected $window $_.Current.Name}).Count){
        $r=(Find-Row $window 'Illustrations').Current.BoundingRectangle
        Wait-ArchiveForeground
        [ArcForgeDesktop]::ClickAt($window,($r.Right-50),($r.Top+$r.Height/2),$false,0x11)
    }
    Shot 'B01'
    Press-Label 'Preview'
    Wait-ArchiveForeground
    $null=Select-ArchiveRow $app.Id 'Alpine lake.png' -BeforeKey {Wait-ArchiveForeground}
    $null=Wait-For 'image ready' {(Test-Selected $window 'Alpine lake.png') -and ((Find-NamesContaining $window '2400') -or (Find-NamesContaining $window 'CRC32 verified'))} 60
    Shot 'B02'
    if ($env:CHECK_DOCUMENT_COMMANDS -eq '1') {
        . "$PSScriptRoot/windows-document-commands.ps1"
        Invoke-DocumentCheck
    }
    Wait-ArchiveForeground
    $null=Select-ArchiveRow $app.Id 'Notes.txt' -BeforeKey {Wait-ArchiveForeground}
    $null=Wait-For 'text ready' {Find-NamesContaining $window 'Text (UTF-8)'} 30
    Shot 'C05'
    Wait-ArchiveForeground
    $null=Select-ArchiveRow $app.Id 'Alpine lake.png' -BeforeKey {Wait-ArchiveForeground}
    $null=Wait-For 'preview before test' {Find-NamesContaining $window 'CRC32 verified'} 30
    Wait-ArchiveForeground
    Send-Chord $app.Id 'Ctrl+T'
    $null=Wait-For 'archive tested' {Find-NamesContaining $window 'intact'} 60
    Press-Label 'Info'
    $null=Wait-For 'member verification' {Find-NamesContaining $window 'This file is intact'} 30
    Shot 'H01'
    Press-Label 'Preview'
    Wait-ArchiveForeground
    $null=Select-ArchiveRow $app.Id 'Alpine lake.png' -BeforeKey {Wait-ArchiveForeground}
    $null=Wait-For 'image ready again' {Find-NamesContaining $window 'CRC32 verified'} 30
    Wait-ArchiveForeground
    Send-Chord $app.Id 'Shift+Down'
    $null=Wait-For 'second selected' {Test-Selected $window 'Blue hour.png'}
    Wait-ArchiveForeground
    Send-Chord $app.Id 'Shift+Down'
    $null=Wait-For 'third selected' {Test-Selected $window 'First light.png'}
    Fit-Frame 936
    Press-Label 'Extract 3 files'
    $null=Wait-For 'extraction review' {Find-NamesContaining $window 'Alpine lake.png'}
    Shot 'D03'
    Wait-ArchiveForeground
    Send-Chord $app.Id 'Escape'
    if ($env:VERIFY_SEARCH_RETURN -eq '1') {
        $null=Wait-For 'close extraction' { -not (Find-Named $window 'Keep folder structure') }
        Invoke-SearchRoundTrip
    }
    if ((Get-FileHash -LiteralPath $archive).Hash -cne $hash){throw 'Input changed.'}
    $report.status='passed'
} catch{
    $report.reason=$_.Exception.Message
    try {
        $report.front=[ArcForgeDesktop]::Title([ArcForgeDesktop]::GetForegroundWindow())
        $report.last_focus=Describe-Element (Get-Focused $app.Id)
        $report.last_rows=@(Get-Rows $window | ForEach-Object { $_.Current.Name })
    } catch { $report.diagnostic=$_.Exception.Message }
    if ($window -ne [IntPtr]::Zero){try{[void][ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output 'failure.png'))}catch{}}
    throw
} finally {
    $report|ConvertTo-Json -Depth 8|Set-Content -LiteralPath (Join-Path $Output 'measurement.json')
    if ($app -and -not $app.HasExited){[void]$app.CloseMainWindow();if (-not $app.WaitForExit(5000)){$app.Kill()}}
    Set-DisplayScale 100
}
