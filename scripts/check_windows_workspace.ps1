# Exercise the packaged WinUI window on a disposable hosted desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)
. "$PSScriptRoot/windows_desktop_input.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The workspace test needs a disposable Windows desktop.'
}
# A first sign-in overlay can cover the entire disposable Windows 11
# desktop. Dismiss its hosts without answering its privacy questions.
if ([Environment]::OSVersion.Version.Build -ge 22000) {
    Get-Process -Name UserOOBEBroker, CloudExperienceHostBroker, WWAHost -ErrorAction SilentlyContinue |
        Where-Object { $_.SessionId -eq (Get-Process -Id $PID).SessionId } |
        Stop-Process -ErrorAction SilentlyContinue
}
(New-Object -ComObject Shell.Application).MinimizeAll()
$null = New-Item -ItemType Directory -Path $Output
$env:ARCFORGE_PORTABLE_HOME = (New-Item -ItemType Directory -Path "$Output/settings").FullName
$zip = Join-Path $Output 'Field notes.zip'
New-FixtureZip $zip ([ordered]@{
    'Agenda.txt' = "Review the meeting notes and field observations."
    'Itinerary.txt' = "Travel plans."
    'Survey.csv' = "Date,Distance,Time`n2026-07-14,142,93`n"
    'Photos/Notes.txt' = "Summer field trip."
})
$original = (Get-FileHash $zip).Hash
$app = Start-Process -FilePath $Application -ArgumentList ('"' + $zip + '"') -PassThru `
    -RedirectStandardError "$Output/application.log"
$window = [IntPtr]::Zero
function Save-Window([IntPtr]$Handle, [string]$Name) {
    Start-Sleep -Milliseconds 500
    $null = [ArcForgeDesktop]::Capture($Handle, $app.Id, "$Output/$Name.png")
}
function Click-Control([IntPtr]$Handle, [string]$Name) {
    $button = Wait-For $Name { Find-Named $Handle $Name }
    $box = $button.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($Handle, [int]($box.X + $box.Width / 2), [int]($box.Y + $box.Height / 2), $true)
}
try {
    $window = Wait-For 'a WinUI window with the fixture name' {
        if ($app.HasExited) { throw "ArcForge exited during startup with code $($app.ExitCode)." }
        $handle = [ArcForgeDesktop]::Find($app.Id, 'Field notes.zip - ArcForge', $true)
        if ($handle -ne [IntPtr]::Zero) { $handle }
    } 40
    [ArcForgeDesktop]::MoveIntoView($window)
    $null = Wait-For 'the archive window to get the keyboard' {
        [void][ArcForgeDesktop]::SetForegroundWindow($window)
        [ArcForgeDesktop]::GetForegroundWindow() -eq $window
    }
    $null = Wait-For 'the real archive rows' {
        (Find-NamesContaining $window 'Agenda.txt') -and (Find-NamesContaining $window 'Survey.csv')
    }
    $root = Get-Root $window
    $details = [ordered]@{
        source = $env:GITHUB_SHA
        os = [Environment]::OSVersion.Version.ToString()
        target = $env:TARGET
        dpi = [ArcForgeDesktop]::GetDpiForWindow($window)
        size = [ArcForgeDesktop]::FrameSize($window)
        class = [ArcForgeDesktop]::ClassOf($window)
        names = @(Find-NamesContaining $window '')
    }
    $details | ConvertTo-Json -Depth 4 | Set-Content "$Output/workspace.json"
    if (-not (Find-Named $window 'More commands') -or (Find-Named $window 'File')) {
        throw 'Expected an overflow button and no title menu headings.'
    }
    Save-Window $window '01-archive'
    Click-Control $window 'More commands'
    $null = Wait-For 'the File submenu in More commands' { Find-Named $window 'File' }
    Save-Window $window '02-more'
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'the closed command menu' { -not (Find-Named $window 'File') }
    Click-Control $window 'Size'
    $null = Wait-For 'the archive after sorting' { Find-NamesContaining $window 'Itinerary.txt' }
    Send-Chord $app.Id 'Ctrl+N'
    $form = Wait-For 'the short New Archive form' {
        $handle = [ArcForgeDesktop]::GetForegroundWindow()
        if ($handle -ne $window -and [ArcForgeDesktop]::ProcessOf($handle) -eq $app.Id -and
            (Find-Named $handle 'More options')) { $handle }
    }
    Save-Window $form '03-new-archive'
    Click-Control $form 'More options'
    $null = Wait-For 'the Files step' { Find-NamesContaining $form 'What goes into the archive?' }
    Save-Window $form '04-files'
    Click-Control $form 'Fewer options'
    $null = Wait-For 'the restored short form' { Find-Named $form 'More options' }
    Save-Window $form '05-short-again'
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'the main window after closing the assistant' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $window
    }
    # Use the actual Shell picker and cancel without writing a file.
    $destination = (New-Item -ItemType Directory -Path "$Output/empty").FullName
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
    Save-Window $extract '05b-extract-simple'
    Click-Control $extract 'More options'
    $null = Wait-For 'the full extraction form' { Find-Named $extract 'Continue…' }
    Save-Window $extract '05c-extract-options'
    Click-Control $extract 'Fewer options'
    $null = Wait-For 'Extract after hiding the options' { Find-Named $extract 'Extract' }
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'the canceled extraction' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window }
    if (Get-ChildItem -Force -LiteralPath $destination) { throw 'Cancel wrote to the extraction folder.' }
    $entry = Wait-For 'the Agenda row' {
        Find-NamesContaining $window 'Agenda.txt,' | Select-Object -First 1
    }
    Click-Control $window $entry
    $null = Wait-For 'the selected entry' { Test-Selected $window $entry }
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
    $details.distinctWindows = $true
    $details.aliasRestoredSelection = $true
    $details | ConvertTo-Json -Depth 4 | Set-Content "$Output/workspace.json"
    Click-Control $window 'Settings'
    $combo = [System.Windows.Automation.ControlType]::ComboBox
    $appearance = Wait-For 'Appearance on the Settings page of the archive window' {
        Find-Typed $window 'Appearance' $combo
    }
    if ([ArcForgeDesktop]::GetForegroundWindow() -ne $window) {
        throw 'Settings opened a separate dialog.'
    }
    Save-Window $window '06-settings'
    $appearance.SetFocus()
    Send-Chord $app.Id 'End'
    $null = Wait-For 'the Dark appearance' { Find-NamesContaining $window 'Dark' }
    Save-Window $window '07-dark-settings'
    Click-Control $window 'Done'
    $null = Wait-For 'the selection back in the archive' { Test-Selected $window $entry }
    Save-Window $window '08-dark-archive'
    Send-Chord $app.Id 'F10'
    $null = Wait-For 'Help in the keyboard menu' { Find-Named $window 'Help' }
    Save-Window $window '09-keyboard-menu'
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'closed overflow before the row menu' { -not (Find-Named $window 'Help') }
    (Find-Row $window $entry).SetFocus()
    Send-Chord $app.Id 'Shift+F10'
    $null = Wait-For 'the row command for renaming a file' { Find-NamesContaining $window 'Rename' }
    Save-Window $window '10-row-menu'
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'the dismissed row menu' { -not (Find-NamesContaining $window 'Rename') }
    Click-Control $window 'Delete'
    $null = Wait-For 'a staged deletion' {
        -not (Find-NamesContaining $window 'Agenda.txt') -and (Find-Named $window 'Save').Current.IsEnabled
    }
    [ArcForgeDesktop]::Close($window)
    $null = Wait-For 'the WinUI unsaved changes prompt' { Find-Named $window 'Cancel' }
    Save-Window $window '11-unsaved'
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'the unchanged pending edit after Cancel' {
        -not (Find-Named $window 'Cancel') -and (Find-Named $window 'Save').Current.IsEnabled
    }
    if ((Get-FileHash $zip).Hash -ne $original) { throw 'Opening a dialog changed the original ZIP.' }
} finally {
    if (-not $app.HasExited) {
        try {
            [ArcForgeDesktop]::Describe($app.Id) | Set-Content "$Output/windows.log"
            $active = [ArcForgeDesktop]::GetForegroundWindow()
            if ([ArcForgeDesktop]::ProcessOf($active) -eq $app.Id) { Save-Window $active 'last-window' }
        } finally {
            $null = $app.CloseMainWindow()
            if (-not $app.WaitForExit(5000)) { $app.Kill() }
        }
    }
    if (Test-Path "$Output/application.log") { Get-Content "$Output/application.log" -Tail 30 }
}
