# Exercise the packaged WinUI window on a disposable hosted desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [ValidateSet('Menu', 'Start', 'Forms', 'Conflict', 'Preview', 'Drop', 'Clipboard', 'DragOut', 'Documents', 'Settings', 'Edit', 'Create', 'Contrast', 'Fallback', 'Unlock', 'LargeText', 'DarkEdit')]
    [string]$Scene = 'Menu',
    [switch]$Isolated
)
. "$PSScriptRoot/windows_desktop_input.ps1"
. "$PSScriptRoot/windows_drop_source.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The workspace test needs a disposable Windows desktop.'
}
# A first sign-in overlay can cover the entire disposable Windows 11
# desktop. Dismiss its hosts without answering its privacy questions.
if (-not $Isolated -and [Environment]::OSVersion.Version.Build -ge 22000) {
    Get-Process -Name UserOOBEBroker, CloudExperienceHostBroker, CloudExperienceHost, WWAHost -ErrorAction SilentlyContinue |
        Where-Object { $_.SessionId -eq (Get-Process -Id $PID).SessionId } |
        Stop-Process -ErrorAction SilentlyContinue
}
if (-not $Isolated) { (New-Object -ComObject Shell.Application).MinimizeAll() }
$null = New-Item -ItemType Directory -Path $Output
$env:ARCFORGE_PORTABLE_HOME = (New-Item -ItemType Directory -Path "$Output/settings").FullName
if ($Scene -eq 'DarkEdit') {
    [IO.File]::WriteAllText((Join-Path $env:ARCFORGE_PORTABLE_HOME 'settings.json'), '{"appearance":"dark"}')
}
if ($Scene -eq 'Fallback') {
    # Exercise a partially copied portable folder, without changing the
    # staged runtime or installing anything on the test machine.
    $partial = (New-Item -ItemType Directory -Path "$Output/partial").FullName
    Copy-Item -LiteralPath $Application -Destination $partial
    Copy-Item -LiteralPath (Join-Path (Split-Path $Application) 'Microsoft.ui.xaml.dll') -Destination $partial
    # The hosted desktop only exposes OpenGL 1.1. Use the same verified
    # software driver as the compatibility captures in this private copy.
    & "$PSScriptRoot/prepare_windows_capture_driver.ps1" -Target $env:TARGET -ApplicationDirectory $partial
    $Application = Join-Path $partial 'arcforge.exe'
}
$zip = Join-Path $Output 'Field notes.zip'
New-FixtureZip $zip ([ordered]@{
    'Agenda.txt' = "Review the meeting notes and field observations."
    'Itinerary.txt' = "Travel plans."
    'Survey.csv' = "Date,Distance,Time`n2026-07-14,142,93`n"
    'Photos/Notes.txt' = "Summer field trip."
})
$original = (Get-FileHash $zip).Hash
$startup = [Diagnostics.Stopwatch]::StartNew()
$launch = @{
    FilePath = $Application
    RedirectStandardError = "$Output/application.log"
    PassThru = $true
}
if ($Scene -ne 'Start') { $launch.ArgumentList = '"' + $zip + '"' }
$completed = $false
$app = Start-Process @launch
$window = [IntPtr]::Zero

# Keep only counts for this ArcForge process. A socket sample cannot
# establish whether data was transmitted or which component opened it.
$counts = [Collections.Generic.List[object]]::new()
function Measure-Sockets([string]$Stage) {
    $query = @{
        Namespace = 'root/StandardCimv2'
        Filter = "OwningProcess = $($app.Id)"
        ErrorAction = 'Stop'
    }
    $tcp = @(Get-CimInstance @query -ClassName MSFT_NetTCPConnection -Property State)
    $udp = @(Get-CimInstance @query -ClassName MSFT_NetUDPEndpoint -Property OwningProcess)
    $counts.Add([ordered]@{
        stage = $Stage
        tcp = $tcp.Count
        udp = $udp.Count
    })
    $counts | ConvertTo-Json -AsArray | Set-Content "$Output/socket-counts.json"
}
function Save-Window([IntPtr]$Handle, [string]$Name) {
    Start-Sleep -Milliseconds 500
    $null = [ArcForgeDesktop]::Capture($Handle, $app.Id, "$Output/$Name.png")
    if ($Name -ne 'last-window') { Measure-Sockets $Name }
}
function Click-Control([IntPtr]$Handle, [string]$Name) {
    $button = Wait-For $Name { Find-Named $Handle $Name }
    $box = $button.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($Handle, [int]($box.X + $box.Width / 2), [int]($box.Y + $box.Height / 2), $true)
}
function Open-DeliveryFolder([string]$Folder) {
    $explorer = New-Object -ComObject Shell.Application
    $explorer.Open($folder)
    $target = Wait-For 'a new empty File Explorer folder' {
        foreach ($item in $explorer.Windows()) {
            try { if ($item.Document.Folder.Self.Path -eq $folder) { return [IntPtr]$item.HWND } } catch {}
        }
    }
    return $target
}
function Open-Extraction([string]$Destination) {
    Click-Control $window 'Extract'
    $picker = Wait-For 'the extraction folder picker' {
        $handle = [ArcForgeDesktop]::Find($app.Id, 'Choose a folder for extraction', $true)
        if ($handle -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
    $null = Enter-DialogPath $app.Id $destination
    Send-Chord $app.Id 'Enter'
    Start-Sleep -Milliseconds 1200
    if ([ArcForgeDesktop]::GetForegroundWindow() -eq $picker) {
        $null = Move-FocusTo $app.Id @('Select Folder')
        Send-Chord $app.Id 'Enter'
    }
    $extract = Wait-For 'the short extraction form' {
        $handle = [ArcForgeDesktop]::GetForegroundWindow()
        if ([ArcForgeDesktop]::Owner($handle) -eq $window -and (Find-Named $handle 'More options') -and
            (Find-Named $handle 'Extract')) { $handle }
    }
    if ([ArcForgeDesktop]::ClassOf($extract) -ne 'WinUIDesktopWin32WindowClass') {
        throw 'The short extraction form did not open in WinUI.'
    }
    return $extract
}
try {
    if ($Scene -eq 'Fallback') {
        $window = Wait-For 'the original ZIP in the compatibility window' {
            if ($app.HasExited) { throw "ArcForge exited with code $($app.ExitCode)." }
            $handle = [ArcForgeDesktop]::Find($app.Id, 'Field notes.zip', $false)
            if ($handle -ne [IntPtr]::Zero -and (Find-Row $handle 'Agenda.txt') -and
                (Find-Row $handle 'Survey.csv')) { $handle }
        } 40
        if ([ArcForgeDesktop]::ClassOf($window) -eq 'WinUIDesktopWin32WindowClass' -or
            -not (Select-String -Quiet -LiteralPath "$Output/application.log" -SimpleMatch 'Using the compatibility window.')) {
            throw 'The incomplete runtime did not take the startup failure path.'
        }
        [ArcForgeDesktop]::MoveIntoView($window)
        Save-Window $window '01-fallback'
        $other = Join-Path $Output 'Second.zip'
        New-FixtureZip $other ([ordered]@{ 'Map.txt' = 'Second document' })
        $forward = Start-Process -FilePath $Application -ArgumentList ('"' + $other + '"') -PassThru
        $null = Wait-For 'another Explorer request in the same process' {
            $handle = [ArcForgeDesktop]::Find($app.Id, 'Second.zip', $false)
            $handle -ne [IntPtr]::Zero -and (Find-Row $handle 'Map.txt')
        }
        if (-not $forward.WaitForExit(5000) -or $forward.ExitCode -ne 0) { throw 'The second launch did not forward.' }
        if ((Get-FileHash $zip).Hash -ne $original) { throw 'The original ZIP changed.' }
        $completed = $true
        return
    }
    if ($Scene -eq 'Start') {
        $window = Wait-For 'an empty archive window with both actions' {
            if ($app.HasExited) { throw "ArcForge exited with code $($app.ExitCode)." }
            $handle = [ArcForgeDesktop]::Find($app.Id, 'ArcForge', $true)
            if ($handle -ne [IntPtr]::Zero -and (Find-Named $handle 'Open archive') -and
                (Find-Named $handle 'New archive')) { $handle }
        } 40
        [ArcForgeDesktop]::MoveIntoView($window)
        Focus-HostedArchive $window
        Save-Window $window '00-start'
        Focus-HostedArchive $window
        Click-Control $window 'Open archive'
        $null = Wait-For 'the Shell file picker from Home' {
            $handle = [ArcForgeDesktop]::Find($app.Id, 'Open archive', $true)
            $handle -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $handle
        }
        $null = Enter-DialogPath $app.Id $zip
        Send-Chord $app.Id 'Enter'
    }
    $window = Wait-For 'a WinUI window with the fixture name' {
        if ($app.HasExited) { throw "ArcForge exited during startup with code $($app.ExitCode)." }
        $handle = [ArcForgeDesktop]::Find($app.Id, 'Field notes.zip - ArcForge', $true)
        if ($handle -ne [IntPtr]::Zero) { $handle }
    } 40
    [ArcForgeDesktop]::MoveIntoView($window)
    Focus-HostedArchive $window
    $null = Wait-For 'the real archive rows' {
        (Find-NamesContaining $window 'Agenda.txt') -and (Find-NamesContaining $window 'Survey.csv')
    }
    $startup.Stop()
    $details = [ordered]@{
        scene = $Scene
        source = $env:GITHUB_SHA
        os = [Environment]::OSVersion.Version.ToString()
        target = $env:TARGET
        dpi = [ArcForgeDesktop]::GetDpiForWindow($window)
        size = [ArcForgeDesktop]::FrameSize($window)
        class = [ArcForgeDesktop]::ClassOf($window)
        names = @(Find-NamesContaining $window '')
    }
    $app.Refresh()
    $details['workingSetBytes'] = $app.WorkingSet64
    if ($Scene -in @('Menu', 'LargeText')) {
        $cell = Wait-For 'the name text of the first file' { Find-Named $window 'Agenda.txt' }
        $details['nameHeight'] = $cell.Current.BoundingRectangle.Height
    }
    $details['privateBytes'] = $app.PrivateMemorySize64
    if ($Scene -eq 'Start') {
        $details['openedFromHome'] = $true
    } else {
        $details['launchToRowsMs'] = [int]$startup.Elapsed.TotalMilliseconds
    }
    $details | ConvertTo-Json -Depth 4 | Set-Content "$Output/workspace.json"
    if (-not (Find-Named $window 'More commands') -or (Find-Named $window 'File')) {
        throw 'Expected an overflow button and no title menu headings.'
    }
    $more = @($details.names | Where-Object { $_ -in @('More commands', 'See more', 'More options') })
    if ($more.Count -ne 1 -or $more[0] -ne 'More commands') { throw "Expected one overflow button, saw $more." }
    Save-Window $window '01-archive'
    # The first socket query can take several seconds on a hosted machine.
    # Recheck the target after that pause, before replaying the first key.
    Focus-HostedArchive $window
    if ($Scene -eq 'Contrast') {
        $before = [ArcForgeDesktop]::HighContrastOn()
        $details['contrastBefore'] = $before
        try {
            [ArcForgeDesktop]::SetHighContrast($true)
            $null = Wait-For 'high contrast and the archive contents' {
                [ArcForgeDesktop]::HighContrastOn() -and (Find-NamesContaining $window 'Agenda.txt')
            }
            Start-Sleep -Seconds 2
            $details['contrastOn'] = [ArcForgeDesktop]::HighContrastOn()
            Save-Window $window '02-contrast'
            # Avoid opening a submenu via an unrelated stationary pointer.
            [ArcForgeDesktop]::MovePointer(4, 4)
            Send-Chord $app.Id 'F10'
            $null = Wait-For 'the command menu in high contrast' { Find-Named $window 'Help' }
            Save-Window $window '03-contrast-menu'
            Send-Chord $app.Id 'Escape'
            $null = Wait-For 'focus after Escape' {
                [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and -not (Find-Named $window 'Help')
            }
            Send-Chord $app.Id 'Ctrl+N'
            $form = Wait-For 'New Archive in high contrast' {
                $handle = [ArcForgeDesktop]::GetForegroundWindow()
                if ($handle -ne $window -and [ArcForgeDesktop]::ProcessOf($handle) -eq $app.Id -and
                    (Find-Named $handle 'More options')) { $handle }
            }
            Save-Window $form '04-contrast-form'
            Send-Chord $app.Id 'Escape'
            $null = Wait-For 'focus after closing the form' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window }
            if ((Get-FileHash $zip).Hash -ne $original) { throw 'The original ZIP changed.' }
        } finally {
            [ArcForgeDesktop]::SetHighContrast($before)
            $null = Wait-For 'the previous contrast scheme' { [ArcForgeDesktop]::HighContrastOn() -eq $before }
            $details['contrastAfter'] = [ArcForgeDesktop]::HighContrastOn()
        }
        $details['passed'] = $true
        $details['status'] = 'passed'
        $details | ConvertTo-Json -Depth 4 | Set-Content "$Output/workspace.json"
        $completed = $true
        return
    }
    if ($Scene -eq 'Menu') {
        Send-Chord $app.Id 'Ctrl+F'
        $null = Wait-For 'keyboard focus in the search box' {
            $focus = Get-Focused $app.Id
            $focus -and $focus.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit
        }
        [ArcForgeDesktop]::TypeText($app.Id, 'Survey')
        $null = Wait-For 'only the matching row' {
            (Find-NamesContaining $window 'Survey.csv,') -and -not (Find-NamesContaining $window 'Agenda.txt,')
        }
        Send-Chord $app.Id 'Escape'
        $null = Wait-For 'the unfiltered list after Escape' {
            (Find-NamesContaining $window 'Agenda.txt,') -and (Find-NamesContaining $window 'Survey.csv,')
        }
        $details['search'] = $true
        Click-Control $window 'More commands'
        $null = Wait-For 'the File submenu in More commands' { Find-Named $window 'File' }
        Save-Window $window '02-more'
        foreach ($item in @(@('File', 'New window'), @('Edit', 'Undo'), @('File', 'New window'))) {
            $box = (Find-Named $window $item[0]).Current.BoundingRectangle
            Write-Host "Hover $($item[0]) at $box"
            [ArcForgeDesktop]::Hover($app.Id, [int]($box.X + $box.Width / 2), [int]($box.Y + $box.Height / 2))
            $null = Wait-For "the $($item[0]) flyout on hover" {
                Find-NamesContaining $window $item[1]
            }
        }
        Save-Window $window '02b-file'
        Send-Chord $app.Id 'Escape'
        if (Find-Named $window 'File') { Send-Chord $app.Id 'Escape' }
        $null = Wait-For 'the closed File submenu' { -not (Find-Named $window 'File') }
        Click-Control $window 'More commands'
        $null = Wait-For 'the reopened menu' { Find-Named $window 'File' }
        Send-Chord $app.Id 'Escape'
        $null = Wait-For 'the closed command menu' { -not (Find-Named $window 'File') }
        $details['hover'] = $true
        Click-Control $window 'Size'
        $null = Wait-For 'the archive after sorting' { Find-NamesContaining $window 'Itinerary.txt' }
    }
    if ($Scene -eq 'LargeText') {
        $baseline = Get-Content -Raw -LiteralPath (Join-Path (Split-Path $Output) 'Menu/workspace.json') | ConvertFrom-Json
        $details['standardNameHeight'] = $baseline.nameHeight
        if ($details.dpi -ne $baseline.dpi -or $baseline.nameHeight -le 0 -or
            $details.nameHeight -le $baseline.nameHeight) {
            throw 'The name text did not grow at the same display DPI.'
        }
    }
    if ($Scene -in @('Forms', 'LargeText')) {
        Send-Chord $app.Id 'Ctrl+N'
        $form = Wait-For 'the short New Archive form' {
            $handle = [ArcForgeDesktop]::GetForegroundWindow()
            if ($handle -ne $window -and [ArcForgeDesktop]::ProcessOf($handle) -eq $app.Id -and
                (Find-Named $handle 'More options')) { $handle }
        }
        if ([ArcForgeDesktop]::ClassOf($form) -ne 'WinUIDesktopWin32WindowClass' -or
            [ArcForgeDesktop]::Owner($form) -ne $window) { throw 'New Archive is not a WinUI window owned by the document.' }
        $null = Wait-For 'a prefilled ZIP name with keyboard focus' {
            (Get-ElementValue (Get-Focused $app.Id)) -like '*.zip'
        }
        $null = Wait-For 'Start empty fully visible above the fixed status and buttons' {
            $empty = Find-Named $form 'Start empty'
            $status = Find-Named $form 'Add files or folders first.'
            $empty -and $status -and -not $empty.Current.IsOffscreen -and
                $empty.Current.BoundingRectangle.Bottom -lt $status.Current.BoundingRectangle.Top
        }
        Save-Window $form '03-new-archive'
        Send-Chord $app.Id 'Ctrl+A'
        [ArcForgeDesktop]::TypeText($app.Id, 'Trip notes.zip')
        Click-Control $form 'More options'
        $null = Wait-For 'the Files step' { Find-NamesContaining $form 'What goes into the archive?' }
        Save-Window $form '04-files'
        Click-Control $form 'Fewer options'
        $null = Wait-For 'the restored short form' { Find-Named $form 'More options' }
        $null = Wait-For 'the name after the round trip through Files' {
            (Get-ElementValue (Get-Focused $app.Id)) -ceq 'Trip notes.zip'
        }
        Save-Window $form '05-short-again'
        Send-Chord $app.Id 'Escape'
        $null = Wait-For 'the main window after closing the assistant' {
            [ArcForgeDesktop]::GetForegroundWindow() -eq $window
        }
        # Use the actual Shell picker and cancel without writing a file.
        $destination = (New-Item -ItemType Directory -Path "$env:SystemDrive/Field notes $Scene").FullName
        $extract = Open-Extraction $destination
        if (Find-NamesContaining $extract 'limits') { throw 'The short form exposes limits.' }
        [ArcForgeDesktop]::MoveIntoView($extract)
        Save-Window $extract '05b-extract-simple'
        Click-Control $extract 'More options'
        $null = Wait-For 'the full extraction form' { Find-Named $extract 'Continue…' }
        $limits = Wait-For 'the limits toggle' { Find-Named $extract 'Show extraction limits' }
        $footer = Find-Named $extract 'Fewer options'
        if ($limits.Current.BoundingRectangle.Bottom -ge $footer.Current.BoundingRectangle.Top) {
            throw 'Extraction limits overlap the footer.'
        }
        Save-Window $extract '05c-extract-options'
        Click-Control $extract 'Show extraction limits'
        $null = Wait-For 'visible limit details above the fixed footer' {
            $line = Find-NamesContaining $extract 'Kept free on disk' | Select-Object -First 1
            if ($line) {
                $detail = Find-Named $extract $line
                $footer = Find-Named $extract 'Fewer options'
                $detail -and $footer -and $detail.Current.BoundingRectangle.Bottom -lt $footer.Current.BoundingRectangle.Top
            }
        }
        Save-Window $extract '05d-extraction-limits'
        Click-Control $extract 'Fewer options'
        $null = Wait-For 'Extract after hiding the options' { Find-Named $extract 'Extract' }
        Send-Chord $app.Id 'Escape'
        $null = Wait-For 'the canceled extraction' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window }
        if (Get-ChildItem -Force -LiteralPath $destination) { throw 'Cancel wrote to the extraction folder.' }
        [IO.Directory]::Delete($destination)
    }
    if ($Scene -in @('Conflict', 'Preview', 'Drop', 'Clipboard', 'DragOut', 'Documents', 'Settings', 'Edit', 'DarkEdit')) {
        $entry = Wait-For 'the Agenda row' {
            Find-NamesContaining $window 'Agenda.txt,' | Select-Object -First 1
        }
        Click-Control $window $entry
        $null = Wait-For 'the selected entry' { Test-Selected $window $entry }
    }
    if ($Scene -eq 'Conflict') {
        # The selected entry has the same name as a different document.
        # Neither the initial review nor choosing a policy may write it.
        $destination = (New-Item -ItemType Directory -Path "$env:SystemDrive/Field notes Conflict").FullName
        $existing = Join-Path $destination 'Agenda.txt'
        [IO.File]::WriteAllText($existing, 'Keep the earlier notes')
        $before = (Get-FileHash -LiteralPath $existing).Hash
        function Assert-OriginalDocument {
            if ((Get-FileHash -LiteralPath $existing).Hash -ne $before -or
                @(Get-ChildItem -LiteralPath $destination -Force).Count -ne 1) {
                throw 'Reviewing the conflict changed the destination.'
            }
        }
        $extract = Open-Extraction $destination
        if (Find-Typed $extract 'Folder name' ([System.Windows.Automation.ControlType]::Edit)) {
            $null = Move-FocusTo $app.Id @('Create a new folder')
            Send-Chord $app.Id 'Space'
            $null = Wait-For 'extract directly into the chosen folder' {
                -not (Find-Typed $extract 'Folder name' ([System.Windows.Automation.ControlType]::Edit))
            }
        }
        # The scope box also has the name Extract. Use the footer button.
        $button = [System.Windows.Automation.ControlType]::Button
        $submit = Wait-For 'the Extract button' { Find-Typed $extract 'Extract' $button }
        $box = $submit.Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($extract, [int]($box.X + $box.Width / 2), [int]($box.Y + $box.Height / 2), $true)
        $skip = 'Skip for all applicable items'
        $review = Wait-For 'the WinUI conflict review for Agenda.txt' {
            $handle = [ArcForgeDesktop]::GetForegroundWindow()
            if ([ArcForgeDesktop]::Owner($handle) -eq $window -and
                [ArcForgeDesktop]::ClassOf($handle) -eq 'WinUIDesktopWin32WindowClass' -and
                (Find-NamesContaining $handle 'Agenda.txt') -and (Find-Named $handle $skip)) { $handle }
        }
        Assert-OriginalDocument
        if ((Find-Typed $review 'Extract' $button).Current.IsEnabled) {
            throw 'The unresolved conflict allows extraction.'
        }
        Save-Window $review '14-review'
        $null = Move-FocusTo $app.Id @($skip)
        Send-Chord $app.Id 'Space'
        $null = Wait-For 'an enabled action after choosing Skip' {
            (Find-Typed $review 'Extract' $button).Current.IsEnabled
        }
        Assert-OriginalDocument
        Save-Window $review '15-skip'
        Send-Chord $app.Id 'Escape'
        $null = Wait-For 'the original archive after dismissing the review' {
            [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Test-Selected $window $entry)
        }
        Assert-OriginalDocument
        $details['conflictCanceled'] = $true
    }
    if ($Scene -eq 'Preview') {
        Send-Chord $app.Id 'Space'
        $preview = Wait-For 'a native preview of the selected entry' {
            $handle = [ArcForgeDesktop]::GetForegroundWindow()
            if ($handle -ne $window -and [ArcForgeDesktop]::ProcessOf($handle) -eq $app.Id -and
                (Find-NamesContaining $handle 'Review the meeting notes and field observations.')) { $handle }
        }
        Save-Window $preview '05e-preview'
        Send-Chord $app.Id 'Escape'
        $null = Wait-For 'the selected entry after preview' {
            [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Test-Selected $window $entry)
        }
        $details['preview'] = $true
        if (-not (Find-NamesContaining $window 'Path  Archive root')) {
            Send-Chord $app.Id 'Ctrl+I'
        }
        $null = Wait-For 'properties of the selected entry' {
            (Find-NamesContaining $window 'Path  Archive root') -and (Find-NamesContaining $window 'Size  48 bytes')
        }
        Save-Window $window '05f-inspector'
        Click-Control $window 'Close inspector'
        $null = Wait-For 'the list without an Inspector' { -not (Find-NamesContaining $window 'Path  Archive root') }
        $details['inspector'] = $true
    }
    if ($Scene -eq 'Drop') {
        $incoming = Join-Path $Output 'Field notes 日本語.txt'
        [IO.File]::WriteAllText($incoming, 'Copy from the desktop')
        Drop-ExternalFile ([ArcForgeDesktop]) $Output $incoming 'incoming' $window $app.Id
        $review = Wait-For 'review of the dropped file' {
            $current = [ArcForgeDesktop]::GetForegroundWindow()
            if ([ArcForgeDesktop]::ProcessOf($current) -eq $app.Id -and
                (Find-Named $current 'Stage Changes')) { $current }
        }
        Save-Window $review '05g-drop'
        Send-Chord $app.Id 'Escape'
        $null = Wait-For 'the unmodified list after canceling the drop' {
            [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and
            -not (Find-Named $window 'Stage Changes') -and (Test-Selected $window $entry)
        }
        if ((Get-FileHash $zip).Hash -ne $original -or
            [IO.File]::ReadAllText($incoming) -cne 'Copy from the desktop') {
            throw 'A file changed before the drop was accepted.'
        }
        $details['externalDropCanceled'] = $true
    }
    if ($Scene -eq 'Clipboard') {
        . "$PSScriptRoot/windows_clipboard_files.ps1"
        Focus-HostedArchive $window
        if (-not [ArcForgeClipboardFiles]::Clear()) { throw 'The test clipboard is busy.' }
        Send-Chord $app.Id 'Ctrl+C'
        $null = Wait-For 'the copied entry name on the clipboard' {
            (Get-Clipboard -Raw -ErrorAction SilentlyContinue) -ceq 'Agenda.txt'
        }
        $held = [Diagnostics.Stopwatch]::StartNew()
        while ($held.ElapsedMilliseconds -lt 1200) {
            $active = [ArcForgeDesktop]::GetForegroundWindow()
            if ($active -ne $window) {
                throw "Interrupted clipboard test. Foreground changed to $([ArcForgeDesktop]::ClassOf($active))."
            }
            Start-Sleep -Milliseconds 60
        }
        if (@([ArcForgeClipboardFiles]::Files()).Count -ne 0) { throw 'Copy prepared files before the window lost focus.' }
        $folder = (New-Item -ItemType Directory -Path "$Output/Inbox").FullName
        $target = Open-DeliveryFolder $folder
        try {
            $null = Wait-For 'the destination folder in the foreground' {
                [void][ArcForgeDesktop]::SetForegroundWindow($target)
                [ArcForgeDesktop]::GetForegroundWindow() -eq $target
            }
            $null = Wait-For 'the selected entry as a file after leaving the archive' {
                $files = [ArcForgeClipboardFiles]::Files()
                $files -and $files.Count -eq 1 -and [IO.Path]::GetFileName($files[0]) -ceq 'Agenda.txt'
            } 30
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $target) { throw 'Explorer lost focus before Paste.' }
            Send-Chord ([ArcForgeDesktop]::ProcessOf($target)) 'Ctrl+V'
            $file = Join-Path $folder 'Agenda.txt'
            $null = Wait-For 'the pasted file and its original contents' {
                (Test-Path -LiteralPath $file) -and [IO.File]::ReadAllText($file) -ceq 'Review the meeting notes and field observations.'
            } 30
            if (@(Get-ChildItem -LiteralPath $folder -Force).Count -ne 1) { throw 'Unexpected pasted files.' }
            $details['clipboardToExplorer'] = $true
        } finally { [ArcForgeDesktop]::Close($target) }
    }
    if ($Scene -eq 'DragOut') {
        # Only the disposable empty folder is a valid drop target. A hover
        # and a canceled drag must not publish files there.
        $folder = (New-Item -ItemType Directory -Path "$Output/Delivered").FullName
        $target = Open-DeliveryFolder $folder
        try {
            $screen = [ArcForgeDesktop]::Screen()
            [ArcForgeDesktop]::PlaceWindows($window, $target, $screen[0], $screen[1])
            $null = Wait-For 'the source with the keyboard' {
                [void][ArcForgeDesktop]::SetForegroundWindow($window)
                [ArcForgeDesktop]::GetForegroundWindow() -eq $window
            }
            $file = Join-Path $folder 'Agenda.txt'
            foreach ($cancel in $true, $false) {
                $bounds = (Find-Named $window $entry).Current.BoundingRectangle
                $x = [int]($bounds.Left + 54)
                $y = [int]($bounds.Top + $bounds.Height / 2)
                $toX = $screen[0] - 94
                $toY = [int]($screen[1] / 2)
                [ArcForgeDesktop]::BeginRowDrag($window, $x, $y, $target, $toX, $toY)
                try {
                    Start-Sleep -Milliseconds 950
                    if (Test-Path -LiteralPath $file) { throw 'Hover wrote the entry to the destination.' }
                    Write-Host "Before release (cancel=$cancel) $([ArcForgeNativeFocus]::DescribeDrag($window))"
                    if ($cancel) { Send-Chord $app.Id 'Escape' }
                } finally { [ArcForgeDesktop]::Button(0x0004) }
                Start-Sleep -Milliseconds 250
                Write-Host "After release (cancel=$cancel) $([ArcForgeNativeFocus]::DescribeDrag($window))"
                if ($cancel) {
                    Start-Sleep -Milliseconds 400
                    if (Test-Path -LiteralPath $file) { throw 'Cancel published a file.' }
                }
            }
            $null = Wait-For 'the dropped entry in File Explorer' {
                (Test-Path -LiteralPath $file) -and [IO.File]::ReadAllText($file) -ceq "Review the meeting notes and field observations."
            } 30
            if (@(Get-ChildItem -LiteralPath $folder -File).Count -ne 1) { throw 'Unexpected files in the destination.' }
            $details['deferredCopy'] = $true
        } finally { [ArcForgeDesktop]::Close($target) }
    }
    if ($Scene -eq 'Documents') {
        # Opening another file must not replace the first document. Opening
        # another name for the first file must focus the original window.
        $other = Join-Path $Output 'Field maps.zip'
        New-FixtureZip $other ([ordered]@{ 'Map.txt' = 'Second document' })
        $aliasPath = Join-Path $Output 'Other name.zip'
        $null = New-Item -ItemType HardLink -Path $aliasPath -Target $zip
        $forward = Start-Process -FilePath $Application -ArgumentList ('"' + $other + '"') -PassThru
        $second = Wait-For 'a second archive in the same process' {
            $handle = [ArcForgeDesktop]::Find($app.Id, 'Field maps.zip - ArcForge', $true)
            if ($handle -ne [IntPtr]::Zero -and $handle -ne $window -and
                (Find-NamesContaining $handle 'Map.txt')) { $handle }
        }
        if (-not $forward.WaitForExit(5000) -or $forward.ExitCode -ne 0) { throw 'The second launch did not forward.' }
        $forward = Start-Process -FilePath $Application -ArgumentList ('"' + $aliasPath + '"') -PassThru
        $null = Wait-For 'the original selection after opening an alias' {
            [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Test-Selected $window $entry)
        }
        if (-not $forward.WaitForExit(5000) -or $forward.ExitCode -ne 0) { throw 'The alias launch did not forward.' }
        if ([ArcForgeDesktop]::Find($app.Id, 'Other name.zip - ArcForge', $true) -ne [IntPtr]::Zero) {
            throw 'Two editable windows own the same file.'
        }
        [ArcForgeDesktop]::Close($second)
        $null = Wait-For 'the second window to close independently' {
            [ArcForgeDesktop]::Find($app.Id, 'Field maps.zip - ArcForge', $true) -eq [IntPtr]::Zero
        }
        $details['distinctWindows'] = $true
        $details['aliasRestoredSelection'] = $true
        $details | ConvertTo-Json -Depth 4 | Set-Content "$Output/workspace.json"
    }
    if ($Scene -eq 'Settings') {
        Click-Control $window 'Settings'
        $combo = [System.Windows.Automation.ControlType]::ComboBox
        $null = Wait-For 'Appearance on the Settings page of the archive window' {
            Find-Typed $window 'Appearance' $combo
        }
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $window) {
            throw 'Settings opened a separate dialog.'
        }
        # Formats resolves the default opener for each extension in the
        # background. Replacing the General controls replays every enabled
        # switch animation and can dismiss an open combo box.
        Start-Sleep -Milliseconds 2200
        $builds = @(Select-String -Path "$Output/application.log" -SimpleMatch 'arcforge: rebuilding the WinUI Settings page')
        if ($builds.Count -ne 1) { throw "Idle Settings rendered $($builds.Count) times." }
        $details['idleSettingsBuilds'] = $builds.Count
        Save-Window $window '06-settings'
        # A WinUI ComboBox can rebuild its accessibility peer when its page
        # gains focus. Use its visible placement followed by actual keystrokes.
        $box = (Find-Typed $window 'Appearance' $combo).Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($window, [int]($box.X + $box.Width / 2), [int]($box.Y + $box.Height / 2), $true)
        Start-Sleep -Milliseconds 400
        Send-Chord $app.Id 'End'
        Send-Chord $app.Id 'Enter'
        $null = Wait-For 'the Dark appearance' {
            $choice = Find-Typed $window 'Appearance' $combo
            if ($choice) {
                $pattern = $choice.GetCurrentPattern([System.Windows.Automation.SelectionPattern]::Pattern)
                $pattern.Current.GetSelection().Current.Name -contains 'Dark'
            }
        }
        Save-Window $window '07-dark-settings'
        Click-Control $window 'Done'
        $null = Wait-For 'the selection back in the archive' { Test-Selected $window $entry }
        Save-Window $window '08-dark-archive'
        Send-Chord $app.Id 'F10'
        $null = Wait-For 'Help in the keyboard menu' { Find-Named $window 'Help' }
        Save-Window $window '09-keyboard-menu'
        Send-Chord $app.Id 'Escape'
        $null = Wait-For 'closed overflow before the row menu' { -not (Find-Named $window 'Help') }
    }
    if ($Scene -in @('Edit', 'DarkEdit')) {
        Send-Chord $app.Id 'Shift+F10'
        $null = Wait-For 'the row command for renaming a file' { Find-NamesContaining $window 'Rename' }
        Save-Window $window '10-row-menu'
        Send-Chord $app.Id 'Escape'
        $null = Wait-For 'the dismissed row menu' { -not (Find-NamesContaining $window 'Rename') }
        Click-Control $window $entry
        Send-Chord $app.Id 'F2'
        $null = Wait-For 'keyboard input in the name field' {
            $nameField = Find-Named $window 'New name'
            $nameField -and $nameField.Current.HasKeyboardFocus
        }
        [ArcForgeDesktop]::TypeText($app.Id, 'Draft')
        $null = Wait-For 'the unchanged extension' {
            (Get-ElementValue (Find-Named $window 'New name')) -eq 'Draft.txt'
        }
        Save-Window $window '10b-rename'
        Send-Chord $app.Id 'Escape'
        $null = Wait-For 'the original entry after canceling rename' {
            -not (Find-Named $window 'New name') -and (Test-Selected $window $entry)
        }
        Click-Control $window 'Delete'
        $null = Wait-For 'a staged deletion' {
            -not (Find-NamesContaining $window 'Agenda.txt') -and (Find-Named $window 'Save').Current.IsEnabled
        }
        [ArcForgeDesktop]::Close($window)
        $null = Wait-For 'the WinUI unsaved changes prompt' { Find-Named $window 'Cancel' }
        # Confirm both key tips on the first dialog itself. The Save
        # command on the underlying bar must not satisfy this check.
        foreach ($part in @('PrimaryButton', 'SecondaryButton')) {
            $button = Wait-For "WinUI $part access key" {
                $condition = [System.Windows.Automation.PropertyCondition]::new(
                    [System.Windows.Automation.AutomationElement]::AutomationIdProperty, $part)
                $item = (Get-Root $window).FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
                if ($item -and $item.Current.AccessKey) { $item }
            }
            $details[$part] = $button.Current.AccessKey
        }
        if ($details.PrimaryButton -notmatch 'S$' -or $details.SecondaryButton -notmatch 'N$') {
            throw "Unexpected access keys: $($details.PrimaryButton), $($details.SecondaryButton)"
        }
        Save-Window $window '11-unsaved'
        Send-Chord $app.Id 'Escape'
        $null = Wait-For 'the unchanged pending edit after Cancel' {
            -not (Find-Named $window 'Cancel') -and (Find-Named $window 'Save').Current.IsEnabled
        }
        [ArcForgeDesktop]::Close($window)
        $null = Wait-For 'the unsaved changes prompt again' { Find-Named $window 'Cancel' }
        Send-Chord $app.Id 'Alt+N'
        if (-not $app.WaitForExit(15000) -or $app.ExitCode -ne 0) { throw 'Alt+N did not close without saving.' }
        if ((Get-FileHash $zip).Hash -ne $original) { throw 'Opening a dialog changed the original ZIP.' }
    }
    if ($Scene -eq 'Unlock') {
        # Use the repository fixture and leave the field empty. This checks
        # modal ownership, accessibility and Escape without storing anything.
        $locked = Join-Path $Output 'Field samples.rar'
        Copy-Item -LiteralPath "$PSScriptRoot/../tests/fixtures/rars/rar15_40/encrypted/rar4_header_encrypted.rar" -Destination $locked
        $before = (Get-FileHash $locked).Hash
        $forward = Start-Process -FilePath $Application -ArgumentList ('"' + $locked + '"') -PassThru
        $question = Wait-For 'a protected field in a WinUI question' {
            $handle = [ArcForgeDesktop]::GetForegroundWindow()
            $field = Get-Focused $app.Id
            if ($field -and $field.Current.IsPassword -and $field.Current.Name -eq 'Password' -and
                [ArcForgeDesktop]::ClassOf($handle) -eq 'WinUIDesktopWin32WindowClass' -and
                (Find-NamesContaining $handle 'Enter the password for') -and (Find-Named $handle 'Cancel')) { $handle }
        } 30
        if (-not $forward.WaitForExit(5000) -or $forward.ExitCode -ne 0) { throw 'Opening a protected archive did not forward.' }
        Save-Window $question '13-unlock'
        Send-Chord $app.Id 'Escape'
        $null = Wait-For 'the password question to close' {
            $field = Get-Focused $app.Id
            (-not $field -or -not $field.Current.IsPassword) -and
                ([ArcForgeDesktop]::GetForegroundWindow() -ne $question -or
                -not (Find-NamesContaining $question 'Enter the password for'))
        }
        if ((Get-FileHash $locked).Hash -ne $before) { throw 'The protected archive changed.' }
        $details['unlockCanceled'] = $true
    }
    if ($Scene -eq 'Create') {
        # This is the command Explorer uses with a file already selected.
        # After launch there is just one action, the default Create button.
        $source = (New-Item -ItemType Directory -Path "$env:SystemDrive/Field report").FullName
        $letter = Join-Path $source 'Letter.txt'
        [IO.File]::WriteAllText($letter, 'Ready for review')
        $forward = Start-Process -FilePath $Application -ArgumentList ('--compress -- "' + $letter + '"') -PassThru
        $assistant = Wait-For 'a short New Archive form ready to create' {
            $handle = [ArcForgeDesktop]::Find($app.Id, 'New archive', $true)
            if ($handle -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $handle -and
                (Find-Named $handle 'More options') -and (Find-Named $handle 'Create').Current.IsEnabled) { $handle }
        }
        if (-not $forward.WaitForExit(5000) -or $forward.ExitCode -ne 0) { throw 'Explorer compression did not forward.' }
        $archiveName = Wait-For 'the prefilled archive name with keyboard focus' {
            $value = Get-ElementValue (Get-Focused $app.Id)
            if ($value -like '*.zip') { $value }
        }
        Save-Window $assistant '12-new-from-explorer'
        Send-Chord $app.Id 'Enter'
        $created = Join-Path $source $archiveName
        $null = Wait-For 'a ZIP beside the source' { Test-Path -LiteralPath $created } 30
        $archive = [IO.Compression.ZipFile]::OpenRead($created)
        try {
            if ($archive.Entries.Count -ne 1 -or $archive.Entries[0].FullName -cne 'Letter.txt') {
                throw 'Unexpected content in the new archive.'
            }
            $reader = [IO.StreamReader]::new($archive.Entries[0].Open())
            try {
                if ($reader.ReadToEnd() -cne 'Ready for review') { throw 'The archived letter changed.' }
            } finally { $reader.Dispose() }
        } finally { $archive.Dispose() }
        if ([IO.File]::ReadAllText($letter) -cne 'Ready for review') { throw 'The source letter changed.' }
        $details['defaultCreatedZip'] = $true
    }
    if ($Scene -eq 'DarkEdit' -and $details.dpi -eq 96) {
        # The 96 DPI minimize glyph is in a 46 px caption button, third
        # from the right. Sample inside it, away from the border and title.
        $frame = [Drawing.Bitmap]::new("$Output/01-archive.png")
        try {
            $bright = 0
            $dark = 0
            foreach ($y in 12..35) {
                foreach ($offset in 98..138) {
                    $lightness = $frame.GetPixel($frame.Width - $offset, $y).GetBrightness()
                    if ($lightness -gt 0.6) { $bright++ }
                    if ($lightness -lt 0.35) { $dark++ }
                }
            }
            $details['minimizeGlyphPixels'] = $bright
            if ($bright -lt 4 -or $dark -lt 500) { throw 'The dark window needs a light minimize glyph.' }
        } finally { $frame.Dispose() }
    }
    if ((Get-FileHash $zip).Hash -ne $original) { throw 'The original ZIP changed.' }
    $details['passed'] = $true
    $details['status'] = 'passed'
    $details | ConvertTo-Json -Depth 4 | Set-Content "$Output/workspace.json"
    $completed = $true
} finally {
    if (-not $app.HasExited) {
        try {
            [ArcForgeDesktop]::Describe($app.Id) | Set-Content "$Output/windows.log"
            $active = [ArcForgeDesktop]::GetForegroundWindow()
            # A completed form can close between the foreground check and
            # capture. Keep the required scene captures above strict.
            if (-not $completed -and [ArcForgeDesktop]::ProcessOf($active) -eq $app.Id) {
                try { Save-Window $active 'last-window' }
                catch { Write-Warning "Could not capture the failed scene: $_" }
            }
        } finally {
            $null = $app.CloseMainWindow()
            if (-not $app.WaitForExit(5000)) { $app.Kill() }
        }
    }
    if (Test-Path "$Output/application.log") { Get-Content "$Output/application.log" -Tail 30 }
}
