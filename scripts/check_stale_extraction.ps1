# Run in a disposable hosted desktop. All archives, values and locations are synthetic.
param([Parameter(Mandatory)][string]$Application,[Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) { throw 'Expected an interactive hosted runner.' }
. "$PSScriptRoot/windows_desktop_input.ps1"
$Application=[IO.Path]::GetFullPath($Application)
$Output=(New-Item -ItemType Directory -Path $Output).FullName
$work=(New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ('Inspector-' + [Guid]::NewGuid().ToString('N')))).FullName
$source=(New-Item -ItemType Directory -Path (Join-Path $work 'source')).FullName
$leaf='Example.bin'
$sample=Join-Path $source $leaf
$old='example2025'
$new='example2026'
$oldZip=Join-Path $work 'first.7z'
$newZip=Join-Path $work 'second.7z'
Push-Location $source
try {
    [IO.File]::WriteAllText($sample,'First revision for this test.')
    7z a -t7z -m0=Copy -mhe=off "-p$old" $oldZip $leaf | Out-Host
    if ($LASTEXITCODE) {throw 'Creating the first fixture failed.'}
    # A stored member below the bounded read limit, with time for the native progress dialog.
    [IO.File]::WriteAllBytes($sample,[byte[]]::new(48MB))
    7z a -t7z -m0=Copy -mhe=off "-p$new" $newZip $leaf | Out-Host
    if ($LASTEXITCODE) {throw 'Creating the second fixture failed.'}
} finally {Pop-Location}
$expected=(Get-FileHash $sample).Hash
$report=[ordered]@{desktop=Get-DesktopIdentity;product=Get-ProductIdentity $Application;expected=$expected;cases=[ordered]@{}}
function Owned-Front {
    $fg=[ArcForgeDesktop]::GetForegroundWindow()
    if ([ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id) { return $fg }
}
function Capture-Step([string]$Name) {
    $fg=Owned-Front
    if (-not $fg) {throw "Focus left the application at $Name."}
    $case.frames[$Name]=[ordered]@{title=[ArcForgeDesktop]::Title($fg);dpi=[ArcForgeDesktop]::GetDpiForWindow($fg);size=[ArcForgeDesktop]::Capture($fg,$app.Id,(Join-Path $Output "$mode-$Name.png"))}
}
function Hit-Control([IntPtr]$owner,[string]$name) {
    $area=Wait-For "$name available" {
        $el=Find-Named $owner $name
        if ((Test-Shown $el) -and $el.Current.IsEnabled) { $el.Current.BoundingRectangle }
    } 40
    [ArcForgeDesktop]::ClickAt($owner,($area.Left+$area.Width/2),($area.Top+$area.Height/2),$true)
}
function Prompt-Field([IntPtr]$dialog) {
    if (!$dialog -or $dialog -eq $window -or [ArcForgeDesktop]::ProcessOf($dialog) -ne $app.Id) { return }
    if ([ArcForgeDesktop]::Title($dialog) -ne 'ArcForge') { return }
    if ([ArcForgeDesktop]::ProtectedEdit($dialog,103)) { return $true }
}
function Wait-Prompt {
    Wait-For 'owned protected archive prompt' {
        $dialog=Owned-Front
        if ($dialog -and (Prompt-Field $dialog)) { return $dialog }
    } 25
}
function Answer-Example([IntPtr]$dialog,[string]$value,[bool]$remember) {
    if ((Owned-Front) -ne $dialog -or !(Prompt-Field $dialog)) {throw 'Expected the test application prompt.'}
    if ($remember) {
        $bounds=[ArcForgeDesktop]::ItemBounds($dialog,109)
        if (![ArcForgeDesktop]::IsDlgButtonChecked($dialog,109)) {
            [ArcForgeDesktop]::ClickAt($dialog,($bounds[0]+7),($bounds[1]+$bounds[3])/2,$true)
        }
        $null=Wait-For 'remember checked' {[ArcForgeDesktop]::IsDlgButtonChecked($dialog,109) -eq 1}
    }
    $bounds=[ArcForgeDesktop]::ItemBounds($dialog,103)
    [ArcForgeDesktop]::ClickAt($dialog,($bounds[0]+$bounds[2])/2,($bounds[1]+$bounds[3])/2,$true)
    $null=Wait-For 'test password field focused' {
        (Owned-Front) -eq $dialog -and (Prompt-Field $dialog) -and [ArcForgeNativeFocus]::HasItemFocus($dialog,103)
    }
    [ArcForgeDesktop]::TypeText($app.Id,$value)
    Send-Chord $app.Id 'Enter'
}
function Open-Example {
    $start=[Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute=$false
    $start.Environment['ARCFORGE_PORTABLE_HOME']=$profileDir
    $start.ArgumentList.Add($archive)
    $script:app=[Diagnostics.Process]::Start($start)
    $script:window=Wait-For 'the example document' {
        if ($app.HasExited) {throw "Application exited $($app.ExitCode)."}
        $w=[ArcForgeDesktop]::Find($app.Id,'Example.7z',$false)
        if ($w -ne [IntPtr]::Zero -and (Find-Row $w $leaf)) {
            if ($w -eq [ArcForgeDesktop]::GetForegroundWindow()) { $w }
            else { [void][ArcForgeDesktop]::SetForegroundWindow($w) }
        }
    } 80
    [ArcForgeDesktop]::MoveIntoView($window)
    Start-Sleep -Milliseconds 650
}
function Assert-Empty([string]$When) {
    $extra=@(Get-ChildItem -LiteralPath $place -Force | Where-Object FullName -ne $archive)
    $case.empty[$When]=($extra.Count -eq 0)
    if ($extra.Count) {throw "Unexpected output at $When."}
}
function Open-Activity {
    $fg=Owned-Front
    if (!$fg -or [ArcForgeDesktop]::Title($fg) -ne 'Activity') {Send-Chord $app.Id 'Ctrl+J'}
    $view=Wait-For 'Activity for the archive' {
        $fg=Owned-Front
        if ($fg -and [ArcForgeDesktop]::Title($fg) -eq 'Activity') {$fg}
    } 30
    for ($i=0; $i -lt 35; $i++) {
        $focus=Get-NativeFocus $view
        if ($focus -and $focus.class -eq 'SysListView32') { break }
        Send-Chord $app.Id 'Tab'
        Start-Sleep -Milliseconds 120
    }
    Send-Chord $app.Id 'Home'
    Start-Sleep -Milliseconds 350
    $null=Wait-For 'review in Activity' {
        $button=Find-Named $view 'Review…'
        $button -and $button.Current.IsEnabled
    } 90
    return $view
}
foreach($mode in 'foreground','background','stop') {
    $place=(New-Item -ItemType Directory -Path (Join-Path $work $mode)).FullName
    $archive=Join-Path $place 'Example.7z'
    $profileDir=(New-Item -ItemType Directory -Path (Join-Path $work "profile-$mode")).FullName
    @{appearance='light';window=@{width=1024;height=614}}|ConvertTo-Json -Depth 4|Set-Content (Join-Path $profileDir 'settings.json')
    $case=[ordered]@{status='failed';stage='first revision';empty=[ordered]@{};frames=[ordered]@{}}
    $report.cases[$mode]=$case
    $app=$null
    try {
        Copy-Item $oldZip $archive
        Open-Example
        Send-Chord $app.Id 'Ctrl+T'
        $dialog=Wait-Prompt
        Capture-Step '01-first'
        Answer-Example $dialog $old $true
        $case.stage='remember first revision'
        $null=Wait-For 'Test succeeded' { (Owned-Front) -eq $window -and (Find-NamesContaining $window 'intact') } 90
        Start-Sleep -Milliseconds 1800
        Capture-Step '02-tested'
        [void]$app.CloseMainWindow()
        if (!$app.WaitForExit(15000)) {throw 'Cannot replace the test archive until it has closed.'}
        $case.stage='replaced archive'
        Copy-Item $newZip $archive -Force
        $case.archive=(Get-FileHash $archive).Hash
        Open-Example
        Hit-Control $window 'Extract all'
        $null=Wait-For 'reviewed output plan' {Find-Named $window 'Output preview'}
        Start-Sleep -Milliseconds 800
        Assert-Empty 'plan'
        Capture-Step '03-plan'
        $case.stage='submit'
        $clock=[Diagnostics.Stopwatch]::StartNew()
        $attempts=0
        $detached=$false
        do {
            $fg=Owned-Front
            if ($fg -eq $window -and $attempts -lt 3) {
                foreach($label in 'Unlock…','Extract') {
                    $button=Find-Typed $window $label ([System.Windows.Automation.ControlType]::Button)
                    if ($button -and $button.Current.IsEnabled -and (Test-Shown $button)) {
                        $rect=$button.Current.BoundingRectangle
                        [ArcForgeDesktop]::ClickAt($window,($rect.Left+$rect.Width/2),($rect.Top+$rect.Height/2),$true)
                        $attempts++
                        Start-Sleep -Milliseconds 180
                        break
                    }
                }
            } elseif ($fg -and $fg -ne $window) {
                if (Prompt-Field $fg) {break}
                if ($mode -ne 'foreground') {
                    $control=if ($mode -eq 'background') {'Continue in background'} else {'Cancel extraction'}
                    $button=Find-Named $fg $control
                    if ($button -and $button.Current.IsEnabled -and (Test-Shown $button)) {
                        $rect=$button.Current.BoundingRectangle
                        [ArcForgeDesktop]::ClickAt($fg,($rect.Left+$rect.Width/2),($rect.Top+$rect.Height/2),$true)
                        $detached=$true
                        break
                    }
                }
            }
            Start-Sleep -Milliseconds 45
        } while ($clock.Elapsed.TotalSeconds -lt 75)
        $case.submissions=$attempts
        if ($mode -ne 'foreground' -and !$detached) {throw 'Missed the progress action before the prompt.'}
        if ($mode -eq 'stop') {
            $case.stage='stop'
            $cancelled=Wait-For 'the terminal cancellation report' {
                $front=Owned-Front
                if (!$front -or $front -eq $window) {return}
                if (Prompt-Field $front) {throw 'Unexpected password question after cancel.'}
                if (Find-NamesContaining $front 'Extraction canceled') {return $front}
            } 45
            if (!(Find-NamesContaining $cancelled 'Nothing was written') -or
                (Find-NamesContaining $cancelled 'filename conflict') -or
                (Find-NamesContaining $cancelled 'Edit destination')) {
                throw 'Expected an acknowledgment with no recovery question.'
            }
            Assert-Empty 'stop'
            Capture-Step '04-stopped'
            Hit-Control $cancelled 'Done'
            $null=Wait-For 'returned to archive' { (Owned-Front) -eq $window }
            Start-Sleep -Seconds 3
            if ((Owned-Front) -ne $window) {throw 'Unexpected question after dismissing cancellation.'}
            Assert-Empty 'archive'
            Capture-Step '05-returned'
        } else {
            if ($mode -eq 'background') {
                $case.stage='Activity after detaching'
                $null=Wait-For 'background' { (Owned-Front) -eq $window }
                $activity=Open-Activity
                Assert-Empty 'waiting'
                Capture-Step '04-waiting'
                Hit-Control $activity 'Review…'
                $dialog=Wait-Prompt
                Send-Chord $app.Id 'Escape'
                Start-Sleep -Milliseconds 700
                $activity=Open-Activity
                Assert-Empty 'cancel'
                Capture-Step '05-cancel'
                Hit-Control $activity 'Review…'
            }
            $case.stage='retry'
            $dialog=Wait-Prompt
            Assert-Empty 'before correction'
            Capture-Step '06-retry'
            if ($mode -eq 'foreground' -and !(Find-NamesContaining $dialog 'remembered')) {throw 'Expected a stale remembered password message.'}
            Answer-Example $dialog $new $false
            if ($mode -eq 'foreground') {
                $case.stage='new plan'
                $null=Wait-For 'plan after correction' {
                    $el=Find-Typed $window 'Extract' ([System.Windows.Automation.ControlType]::Button)
                    (Owned-Front) -eq $window -and $el -and $el.Current.IsEnabled
                } 90
                Assert-Empty 'recheck'
                Capture-Step '07-recheck'
                Hit-Control $window 'Extract'
            }
            $case.stage='verify output'
            $path=Wait-For 'complete output' {
                $f=Get-ChildItem -LiteralPath $place -Recurse -File -Filter $leaf | Where-Object Length -eq 48MB
                if ($f -and (Get-FileHash $f.FullName -ErrorAction SilentlyContinue).Hash -eq $expected) {$f.FullName}
            } 150
            $case.output=(Get-FileHash $path).Hash
            Start-Sleep -Milliseconds 700
            Capture-Step '08-complete'
        }
        if ((Get-FileHash $archive).Hash -ne $case.archive) {throw 'Source changed.'}
        $case.status='passed'
    } catch {
        $case.failure=$_.Exception.Message
        Write-Host "$mode $($case.stage) $($case.failure)"
        if ($app -and !$app.HasExited -and (Owned-Front)) {try { Capture-Step 'failure' } catch {}}
    } finally {
        if ($app -and !$app.HasExited) {
            [void]$app.CloseMainWindow()
            if (!$app.WaitForExit(3500)) {$app.Kill(); $app.WaitForExit()}
        }
        $report|ConvertTo-Json -Depth 8|Set-Content -LiteralPath (Join-Path $Output 'report.json')
    }
}
if ($report.cases.Values.Where({$_.status -ne 'passed'}).Count) {throw 'One or more 7z observations are incomplete.'}
