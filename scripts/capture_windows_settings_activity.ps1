# Capture Settings, Activity, Find a Command and the open menus on Windows,
# with the scenes and names of capture_linux_settings_activity.py. Then move
# the archive with File > Move archive to. Every action is a SendInput keyboard
# event. The report names the control that has the focus after each step.
# ARCFORGE_CAPTURE_RUNNING_ACTIVITY points to the ZIP from check_running_activity.py
# for a separate run which uses Stop on the selected test.
# Set ARCFORGE_CAPTURE_CONCURRENCY=1 to choose one worker, restart and choose three.
# Set ARCFORGE_CAPTURE_WRITER to the path of tests/fixtures/7z-writer-settings.json
# to edit a saved 7z preset and verify the saved thread count.
#
# ARCFORGE_CAPTURE_FUTURE_SETTINGS=1 captures only the newer-schema notice.
# -CheckArchiveMoves exercises the workspace Places page and moves the fixture.
# -CheckSettingsRecovery checks Retry, external repair and both Reset decisions.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [ValidateSet('light', 'dark')][string]$Appearance = 'light',
    [switch]$DefaultApps,
    [switch]$CheckArchiveMoves,
    [switch]$CheckSettingsRecovery
)

. "$PSScriptRoot/windows_desktop_input.ps1"
Add-Type -AssemblyName System.Windows.Forms
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive) {
    throw 'The captures require a disposable interactive GitHub-hosted Windows desktop.'
}
$Application = [IO.Path]::GetFullPath($Application)
$null = New-Item -ItemType Directory -Path $Output
$work = (New-Item -ItemType Directory -Path (Join-Path $Output 'files')).FullName
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$env:ARCFORGE_PORTABLE_HOME = $settings
$shelf = (New-Item -ItemType Directory -Path (Join-Path $work 'R&D archives')).FullName
# Two folders of one name. The first has a file with the name of the archive.
$sameName = foreach ($parent in @('Clients', 'Personal')) {
    (New-Item -ItemType Directory -Path (Join-Path $work "$parent/Archive")).FullName
}
$taken = Join-Path $sameName[0] 'Field report.zip'
[IO.File]::WriteAllText($taken, 'Another report')
# The folders of Settings > Places. Old server does not exist.
$places = foreach ($path in @($shelf, (Join-Path $work 'Old server')) + $sameName) {
    $bytes = [Text.Encoding]::Unicode.GetBytes($path)
    [ordered]@{ label = Split-Path -Leaf $path
        path = [ordered]@{ encoding = 'windows-wide-le-hex'; value = [Convert]::ToHexString($bytes).ToLowerInvariant() } }
}
$futureSettings = $env:ARCFORGE_CAPTURE_FUTURE_SETTINGS -eq '1'
$settingsFile = Join-Path $settings 'settings.json'
$preferences = [ordered]@{ appearance = $Appearance; window = [ordered]@{ width = 960; height = 620 }; favorite_places = @($places) }
if ($futureSettings) { $preferences['schema_version'] = 99 }
$originalSettings = ConvertTo-Json -Depth 5 -Compress $preferences
[IO.File]::WriteAllText($settingsFile, $originalSettings)

$files = [ordered]@{
    'Notes.txt' = "Field notes of the first week.`n"
    'Photos/Harbor.txt' = "A caption for the harbor photo.`n"
    'Photos/Market.txt' = "A caption for the market photo.`n"
}
$good = Join-Path $work 'Field report.zip'
New-FixtureZip $good $files
$damaged = Join-Path $work 'Damaged report.zip'
New-FixtureZip $damaged $files
# The entries are stored, so one changed letter breaks one checksum.
$bytes = [IO.File]::ReadAllBytes($damaged)
$text = [Text.Encoding]::Latin1.GetString($bytes)
$bytes[$text.IndexOf('caption for the harbor', [StringComparison]::Ordinal)] = [byte][char]'K'
[IO.File]::WriteAllBytes($damaged, $bytes)
$destination = (New-Item -ItemType Directory -Path (Join-Path $work 'Extracted')).FullName

$report = [ordered]@{
    status = 'failed'
    stage = 'start'
    appearance = $Appearance
    input = 'SendInput keyboard events'
    focus = 'Microsoft Active Accessibility in the Win32 windows, UI Automation in the archive window'
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    fixture_sha256 = [ordered]@{
        'Field report.zip' = (Get-FileHash -LiteralPath $good).Hash.ToLowerInvariant()
        'Damaged report.zip' = (Get-FileHash -LiteralPath $damaged).Hash.ToLowerInvariant()
    }
    steps = [Collections.Generic.List[object]]::new()
    frames = [Collections.Generic.List[object]]::new()
}
$app = $null
$workspace = [IntPtr]::Zero

function Press([string]$Chord) { Send-Chord $app.Id $Chord }

function Add-Step([string]$Name, [string[]]$Keys, $Focus, $Observed = $null) {
    $step = [ordered]@{ step = $Name; keys = $Keys; focus = $Focus }
    if ($Observed) { $step.observed = $Observed }
    $report.steps.Add($step)
}

function Save-Frame([IntPtr]$Window, [string]$Name) {
    $size = [ArcForgeDesktop]::Capture($Window, $app.Id, (Join-Path $Output "$Name.png"))
    $report.frames.Add([ordered]@{ name = "$Name.png"; pixels = $size; title = [ArcForgeDesktop]::Title($Window)
        dpi = [ArcForgeDesktop]::GetDpiForWindow($Window) })
}

function Get-WorkspaceFocus { Describe-Element (Get-Focused $app.Id) }

function Start-Workspace([string]$Archive) {
    $script:app = Start-Process -FilePath $Application -ArgumentList ('"' + $Archive + '"') -PassThru `
        -RedirectStandardError (Join-Path $Output 'application-stderr.log')
    $title = "$([IO.Path]::GetFileName($Archive)) - ArcForge"
    $script:workspace = Wait-For "the archive window $title" {
        $handle = [ArcForgeDesktop]::Find($app.Id, $title, $true)
        if ($handle -ne [IntPtr]::Zero) {
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $handle) { [void][ArcForgeDesktop]::SetForegroundWindow($handle) }
            if ([ArcForgeDesktop]::GetForegroundWindow() -eq $handle -and (Find-Row $handle 'Notes.txt')) { $handle }
        }
    } 30
    [ArcForgeDesktop]::MoveIntoView($workspace)
    # Away from the windows, where it would highlight a row.
    $corner = [System.Drawing.Point]::new(0, [ArcForgeDesktop]::Screen()[1] - 1)
    [System.Windows.Forms.Cursor]::Position = $corner
    Start-Sleep -Milliseconds 800
}

# A window of Win32 controls that belongs to the archive window.
function Wait-Window([string]$Title) {
    $found = Wait-For "the $Title window" {
        $handle = [ArcForgeDesktop]::Find($app.Id, $Title, $true)
        if ($handle -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $handle -and
            [ArcForgeDesktop]::Owner($handle) -eq $workspace -and [ArcForgeDesktop]::ClassOf($handle) -eq '#32770' -and
            (Get-NativeFocus $handle)) { $handle }
    }
    Start-Sleep -Milliseconds 400
    $found
}

function Wait-Workspace([string]$Cause) {
    $null = Wait-For "the archive window after $Cause" { [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace }
    Start-Sleep -Milliseconds 400
}

# Press Tab until the focus is back where it started.
function Get-NativeTabCycle([IntPtr]$Window) {
    $stops = [Collections.Generic.List[object]]::new()
    $first = Get-NativeFocus $Window | ConvertTo-Json -Compress
    $stops.Add((Get-NativeFocus $Window))
    for ($i = 0; $i -lt 40; $i++) {
        Press 'Tab'
        Start-Sleep -Milliseconds 120
        $focus = Get-NativeFocus $Window
        if (($focus | ConvertTo-Json -Compress) -ceq $first) { return $stops.ToArray() }
        $stops.Add($focus)
    }
    throw 'Tab did not return to its first control.'
}

# Press a key until the probe accepts what has the focus.
function Move-NativeFocus([IntPtr]$Window, [string]$Chord, [scriptblock]$Probe, [int]$Maximum = 40) {
    for ($i = 0; $i -le $Maximum; $i++) {
        $focus = Get-NativeFocus $Window
        if ($focus -and (& $Probe $focus)) { return $focus }
        if ($i -lt $Maximum) {
            Press $Chord
            Start-Sleep -Milliseconds 120
        }
    }
    throw "$Chord did not reach the control. The focus stayed at $(Get-NativeFocus $Window | ConvertTo-Json -Compress)."
}

function Test-Item($Focus, [string]$Pattern) { $Focus.Contains('item') -and $Focus.item -match $Pattern }

function Open-Page([IntPtr]$Window, [string]$Page) {
    $null = Move-NativeFocus $Window 'Shift+Tab' { param($focus) $focus.Contains('name') -and $focus.name -ceq 'Pages' }
    Press 'Home'
    $focus = Move-NativeFocus $Window 'Down' { param($focus) Test-Item $focus "^$([regex]::Escape($Page))$" } 12
    Start-Sleep -Milliseconds 500
    $focus
}

function Get-ArcForgeDefaultAppsPage {
    $window = [ArcForgeDesktop]::GetForegroundWindow()
    if ($window -eq [IntPtr]::Zero) { return }
    $owner = [ArcForgeDesktop]::ProcessOf($window)
    $provider = Get-Process -Id $owner -ErrorAction SilentlyContinue
    if (-not $provider -or $provider.ProcessName -notin 'SystemSettings', 'ApplicationFrameHost') { return }
    $root = Get-Root $window
    $labels = @($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.Condition]::TrueCondition) | Where-Object {
        Test-Shown $_
    } | ForEach-Object {
        [ordered]@{ name = $_.Current.Name; type = $_.Current.ControlType.ProgrammaticName; id = $_.Current.AutomationId }
    } | Where-Object name)
    $report.system_window = [ordered]@{ title = $root.Current.Name; provider = $provider.ProcessName; labels = $labels }
    $defaultApps = $labels | Where-Object { $_.name -match '\bDefault apps\b' } | Select-Object -First 1
    $application = $labels | Where-Object { $_.name -ceq 'ArcForge' -and $_.type -in 'ControlType.Text', 'ControlType.Header' } |
        Select-Object -First 1
    $association = $labels | Where-Object { $_.name -match '^\.(7z|zip)(?:\s|$)' } | Select-Object -First 1
    if ($defaultApps -and $application -and $association) {
        [ordered]@{ handle = $window; owner = $owner; page = $defaultApps; application = $application; association = $association }
    }
}

function Capture-DefaultApps {
    $report.stage = 'verify the installed ArcForge registration'
    $registered = Get-ItemPropertyValue 'HKCU:\Software\RegisteredApplications' -Name 'ArcForge'
    $capabilities = Join-Path "HKCU:\$registered" 'FileAssociations'
    $zip = Get-ItemPropertyValue -LiteralPath $capabilities -Name '.zip'
    if ($registered -cne 'Software\Stokaro\ArcForge\Capabilities' -or $zip -notlike 'ArcForge.*') {
        throw 'The packaged per-user ArcForge registration for ZIP is missing.'
    }
    $report.registration = [ordered]@{ capabilities = $registered; zip_prog_id = $zip }
    $report.stage = 'press Open default apps settings'
    Start-Workspace $good
    Press 'Ctrl+Comma'
    $window = Wait-Window 'ArcForge Settings'
    $null = Open-Page $window 'Formats'
    $null = Move-NativeFocus $window 'Tab' { param($focus) $focus.Contains('name') -and $focus.name -ceq 'Formats' }
    Press 'Home'
    $row = Move-NativeFocus $window 'Home' { param($focus) Test-Item $focus '^ZIP$|^ZIP[ ,]' } 1
    $focus = Move-NativeFocus $window 'Tab' {
        param($item)
        $item.Contains('name') -and $item.name -like 'Open default apps settings*'
    } 12
    Save-Frame $window '01-zip-default-button'
    Add-Step 'open Windows Default Apps' @('Ctrl+Comma', 'Formats', 'select ZIP', 'Tab', 'Enter') $focus $row
    Press 'Enter'
    $report.stage = 'observe the ArcForge page in Windows Default Apps'
    $page = Wait-For 'Windows Default Apps to show ArcForge and an archive extension' { Get-ArcForgeDefaultAppsPage } 30
    $size = [ArcForgeDesktop]::Capture($page.handle, $page.owner, (Join-Path $Output '02-windows-default-apps.png'))
    $report.frames.Add([ordered]@{ name = '02-windows-default-apps.png'; pixels = $size
        title = [ArcForgeDesktop]::Title($page.handle); dpi = [ArcForgeDesktop]::GetDpiForWindow($page.handle) })
    $report.page = [ordered]@{ heading = $page.page; application = $page.application; extension = $page.association }
    $report.status = 'captured'
    $report.stage = 'done'
}

# The operations in the log.
function Get-Log {
    $file = Join-Path $settings 'activity.jsonl'
    if (-not (Test-Path -LiteralPath $file)) { return @() }
    @(Get-Content -LiteralPath $file | Where-Object { $_ } | ForEach-Object { $_ | ConvertFrom-Json })
}

# Run a command through Find a Command, as Help > Find a command… does.
function Invoke-Found([string]$Query) {
    Press 'Ctrl+Shift+P'
    $window = Wait-Window 'Find a Command'
    [ArcForgeDesktop]::TypeText($app.Id, $Query)
    $null = Wait-For "a command that matches $Query" {
        $run = Find-Named $window 'Run'
        $run -and $run.Current.IsEnabled
    }
    Press 'Enter'
    $null = Wait-For 'Find a Command to close' {
        [ArcForgeDesktop]::Find($app.Id, 'Find a Command', $true) -eq [IntPtr]::Zero
    }
}

# Close what an operation reports, until the archive window is in front.
function Close-Reports {
    $titles = [Collections.Generic.List[string]]::new()
    $quiet = [Diagnostics.Stopwatch]::StartNew()
    while ($quiet.ElapsedMilliseconds -lt 1500) {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        if ($foreground -ne $workspace -and [ArcForgeDesktop]::ProcessOf($foreground) -eq $app.Id) {
            $titles.Add([ArcForgeDesktop]::Title($foreground))
            Press 'Escape'
            $quiet.Restart()
        }
        Start-Sleep -Milliseconds 150
    }
    $titles.ToArray()
}

# Open File > Move archive to.
function Open-MoveMenu {
    Press 'Alt+F'
    $null = Wait-For 'the open File menu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Open archive') }
    Move-MenuTo $app.Id 'Move archive to'
    Press 'Right'
    $null = Wait-For 'the open Move archive to menu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Move to Recycle Bin') }
    Start-Sleep -Milliseconds 300
}

function Close-Menus {
    for ($i = 0; $i -lt 4 -and [ArcForgeDesktop]::Popups($app.Id).Count; $i++) {
        Press 'Escape'
        Start-Sleep -Milliseconds 250
    }
}

function Wait-Dialog([string]$Title) {
    Wait-For "the dialog $Title" {
        $dialog = [ArcForgeDesktop]::Find($app.Id, $Title, $true)
        if ($dialog -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $dialog) { $dialog }
    } 20
}

# Where Explorer says the files in the Recycle Bin came from.
function Get-RecycledFrom([string]$Name) {
    $bin = (New-Object -ComObject Shell.Application).NameSpace(10)
    @($bin.Items() | Where-Object { $_.Name -in @($Name, [IO.Path]::GetFileNameWithoutExtension($Name)) } |
        ForEach-Object { $_.ExtendedProperty('System.Recycle.DeletedFrom') })
}

function Wait-AlertWith([string]$Button, [string]$Text) {
    Wait-For "the alert with $Button" {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        if ($foreground -ne $workspace -and [ArcForgeDesktop]::ProcessOf($foreground) -eq $app.Id -and
            (Find-Named $foreground $Button) -and @(Find-NamesContaining $foreground $Text).Count) { $foreground }
    } 30
}

function Save-TestState([IntPtr]$Window, [string]$Name, [bool]$Running) {
    $null = Move-NativeFocus $Window 'Tab' { param($focus) $focus.class -ceq 'SysListView32' }
    Press 'Home'
    $row = Wait-For 'selected test and matching Stop state' {
        $selection = [ArcForgeNativeFocus]::SelectedRow($Window)
        $button = Find-Named $Window 'Stop'
        if ($selection -and $button -and $button.Current.IsEnabled -eq $Running) { $selection }
    } 6
    Start-Sleep -Milliseconds 300
    Save-Frame $Window $Name
    $button = Find-Named $Window 'Stop'
    if (-not $button -or $button.Current.IsEnabled -ne $Running -or
        [ArcForgeNativeFocus]::SelectedRow($Window) -cne $row -or @(Get-Log).Count -ne [int](-not $Running)) {
        throw "The selection, log or Stop state changed during $Name."
    }
    Add-Step $Name @('Tab', 'Home') (Get-NativeFocus $Window) @{ selected = $row; stop_enabled = $Running }
}

function Capture-RunningTest([string]$Archive) {
    $report.stage = 'test the survey archive'
    $source = [IO.Path]::GetFullPath($Archive)
    $digest = (Get-FileHash -LiteralPath $source).Hash
    $report.fixture_sha256 = @{ ([IO.Path]::GetFileName($source)) = $digest.ToLowerInvariant() }
    Start-Workspace $source
    Press 'Ctrl+T'
    Start-Sleep -Milliseconds 350
    Press 'Ctrl+J'
    $window = Wait-Window 'Activity'
    $report.stage = 'select the running test'
    Save-TestState $window '01-activity-running' $true
    $report.stage = 'stop the selected test'
    $focus = Move-NativeFocus $window 'Tab' { param($focus) $focus.Contains('name') -and $focus.name -ceq 'Stop' }
    Add-Step 'press Stop' @('Tab', 'Space') $focus
    Press 'Space'
    $null = Wait-For 'the canceled test' { @(Get-Log).Count -eq 1 }
    Save-TestState $window '02-activity-canceled' $false
    Press 'Escape'
    Wait-Workspace 'Escape in Activity'
    Press 'Alt+F4'
    if (-not $app.WaitForExit(10000) -or $app.ExitCode -ne 0 -or
        (Get-FileHash -LiteralPath $source).Hash -cne $digest) {
        throw 'ArcForge did not exit normally or the test changed the archive.'
    }
    python -I "$PSScriptRoot/check_running_activity.py" verify $source (Join-Path $settings 'activity.jsonl')
    if ($LASTEXITCODE -ne 0) { throw 'Unexpected activity log.' }
    $report.checked_canceled_test = $true
    $report.status = 'captured'
}

function Test-ArchiveMoves {
    $report.stage = 'Move archive to'
    Open-MoveMenu
    Move-MenuTo $app.Id 'Edit places'
    Press 'Enter'
    $null = Wait-For 'Places in workspace Settings' {
        (Find-Named $workspace 'Back to archive') -and (Find-NamesContaining $workspace 'Folders in Files') -and
            (Find-NamesContaining $workspace 'R&D archives')
    }
    $focus = Get-WorkspaceFocus
    Save-Frame $workspace '09-places'
    Press 'Escape'
    $null = Wait-For 'the original list after leaving Places' {
        (Find-Row $workspace 'Notes.txt') -and -not (Find-Named $workspace 'Back to archive')
    }
    Add-Step 'edit the places' @('Alt+F', 'Move archive to', 'Edit places…', 'Enter', 'Escape') (Get-WorkspaceFocus) @($focus)

    Open-MoveMenu
    Move-MenuTo $app.Id 'R&D archives'
    Start-Sleep -Milliseconds 300
    Add-Step 'go to R&D archives in File > Move archive to' @('Alt+F', 'Down until Move archive to', 'Right', 'Down until R&D archives') `
        $null @([ArcForgeDesktop]::Popups($app.Id))
    Save-Frame $workspace '09-move-archive-to'
    Press 'Enter'
    $moved = Join-Path $shelf 'Field report.zip'
    $null = Wait-For 'the archive in R&D archives' { (Test-Path -LiteralPath $moved) -and -not (Test-Path -LiteralPath $good) }
    $hash = (Get-FileHash -LiteralPath $moved).Hash.ToLowerInvariant()
    if ($hash -cne $report.fixture_sha256['Field report.zip']) { throw 'The moved archive has other bytes.' }
    $null = Wait-For 'the moved archive in its window' { Find-Row $workspace 'Notes.txt' }
    Start-Sleep -Milliseconds 800
    Wait-Workspace 'the move'
    Add-Step 'move the archive to R&D archives' @('Enter') (Get-WorkspaceFocus) @('the file is in the folder with the same bytes')
    Save-Frame $workspace '10-archive-moved'
    $report.moved_sha256 = $hash

    Open-MoveMenu
    Move-MenuTo $app.Id "Archive ($($sameName[0]))"
    $popups = @([ArcForgeDesktop]::Popups($app.Id))
    Press 'Enter'
    # PowerShell reads a curly quote in the code as the end of a string.
    $dialog = Wait-Dialog "Rename $([char]0x201C)Field report.zip$([char]0x201D)"
    $status = @(Find-NamesContaining $workspace 'already has')
    if (-not $status.Count) { throw 'The status bar does not say that the name is taken.' }
    Start-Sleep -Milliseconds 1200
    Add-Step 'move the archive to a folder with a file of the same name' `
        @('Alt+F', 'Move archive to', 'Down until the first Archive', 'Enter') (Get-NativeFocus $dialog) ($popups + $status)
    Save-Frame $dialog '11-name-taken'
    # Explorer hides the suffix unless the user wants to see it, and then the
    # panel does too. The archive keeps it.
    $renamed = Join-Path $sameName[0] 'Field report 2.zip'
    $null = Enter-DialogPath $app.Id 'Field report 2'
    Press 'Enter'
    $null = Wait-For 'the archive with its new name' { (Test-Path -LiteralPath $renamed) -and -not (Test-Path -LiteralPath $moved) }
    if ([IO.File]::ReadAllText($taken) -cne 'Another report') { throw 'The move changed the file that was there.' }
    $null = Wait-For 'the renamed archive in its window' {
        [ArcForgeDesktop]::Title($workspace) -ceq 'Field report 2.zip - ArcForge' -and (Find-Row $workspace 'Notes.txt')
    }
    Wait-Workspace 'the move'
    $report.renamed_sha256 = (Get-FileHash -LiteralPath $renamed).Hash.ToLowerInvariant()
    if ($report.renamed_sha256 -cne $hash) { throw 'Rename changed the archive bytes.' }
    Save-Frame $workspace '12-archive-renamed'
    Add-Step 'give it another name' @('type Field report 2', 'Enter') (Get-WorkspaceFocus) `
        @('the archive is in the folder with the new name, and the file that was there is the same')

    Open-MoveMenu
    Move-MenuTo $app.Id 'Move to Recycle Bin'
    Press 'Enter'
    $null = Wait-For 'the archive to leave its folder' { -not (Test-Path -LiteralPath $renamed) }
    $from = Wait-For 'the archive in the Recycle Bin' { Get-RecycledFrom 'Field report 2.zip' | Where-Object { $_ -eq $sameName[0] } }
    $null = Wait-For 'the empty window' { [ArcForgeDesktop]::Title($workspace) -ceq 'ArcForge' }
    Wait-Workspace 'the move to the Recycle Bin'
    Add-Step 'move the archive to the Recycle Bin' @('Alt+F', 'Move archive to', 'Move to Recycle Bin', 'Enter') `
        (Get-WorkspaceFocus) @("the Recycle Bin has the file from $from")
    $report.status = 'captured'
    $report.stage = 'done'
}

function Test-SettingsRecovery {
    $report.stage = 'damaged preferences'
    [IO.File]::WriteAllText($settingsFile, '{"appearance":')
    $report.damaged_sha256 = (Get-FileHash -LiteralPath $settingsFile).Hash
    Start-Workspace $good
    Press 'Ctrl+Comma'
    $null = Wait-For 'Retry and the file location on the Settings page' {
        (Find-Named $workspace 'Back to archive') -and (Find-Named $workspace 'Retry') -and
            (Find-Named $workspace 'Open settings file location')
    }
    Save-Frame $workspace '01-unreadable'
    $report.stage = 'retry before repairing the file'
    $null = Move-FocusTo $app.Id @('Retry')
    Press 'Space'
    $null = Wait-For 'the read error after Retry' { Find-NamesContaining $workspace 'still cannot read' }
    Save-Frame $workspace '02-unrepaired'
    if ((Get-FileHash -LiteralPath $settingsFile).Hash -cne $report.damaged_sha256 -or
        (Test-Path -LiteralPath (Join-Path $settings 'activity.jsonl'))) {
        throw 'Retry modified the unreadable file or wrote the activity log.'
    }
    $report.failed_retry_unchanged = $true
    $report.stage = 'repair on disk and retry on Advanced'
    Press 'Ctrl+F'
    $null = Wait-For 'settings search after failed retry' { (Get-Focused $app.Id).Current.Name -eq 'Find a setting' }
    foreach ($page in 'General', 'Toolbar', 'Columns', 'Extracting', 'Creating and saving', 'Opening files',
            'Formats', 'Places', 'Filters', 'Presets', 'Passwords', 'Advanced') {
        if ($page -eq 'Passwords' -and -not (Find-Named $workspace $page)) { continue }
        Press 'Down'
        $null = Wait-For "active Settings tab $page" { (Get-Focused $app.Id).Current.Name -eq $page }
    }
    Save-Frame $workspace '03-before-repair'
    [IO.File]::WriteAllText($settingsFile, '{"appearance":"dark"}')
    $report.repaired_sha256 = (Get-FileHash -LiteralPath $settingsFile).Hash
    $null = Move-FocusTo $app.Id @('Retry')
    Press 'Space'
    $null = Wait-For 'Advanced with no read error' {
        -not (Find-Named $workspace 'Retry') -and (Find-NamesContaining $workspace 'Keep the activity log')
    }
    Start-Sleep -Milliseconds 600
    Save-Frame $workspace '04-reloaded'
    foreach ($decision in 'cancel','reset') {
        $report.stage = "$decision at the Reset confirmation"
        $keys = Move-FocusTo $app.Id @('Reset settings')
        Add-Step $report.stage $keys (Get-WorkspaceFocus)
        Press 'Enter'
        $dialog = Wait-For 'the native confirmation with focus on Cancel' {
            $front = [ArcForgeDesktop]::GetForegroundWindow()
            if ($front -ne $workspace -and [ArcForgeDesktop]::ProcessOf($front) -eq $app.Id -and
                (Find-NamesContaining $front 'Reset ArcForge settings') -and
                ((Get-Focused $app.Id).Current.Name -replace '&','') -eq 'Cancel') { $front }
        }
        Start-Sleep -Milliseconds 500
        Save-Frame $dialog "05-$decision"
        if ($decision -eq 'cancel') {
            Press 'Escape'
            $null = Wait-For 'Advanced after canceling the reset' {
                (Find-Named $workspace 'Back to archive') -and (Find-NamesContaining $workspace 'Keep the activity log')
            }
            if ((Get-FileHash -LiteralPath $settingsFile).Hash -cne $report.repaired_sha256) {
                throw 'Cancel changed the repaired preferences.'
            }
            $report.cancel_unchanged = $true
            Save-Frame $workspace '06-canceled'
        } else {
            Press 'Alt+R'
            $null = Wait-For 'General after Reset' {
                (Find-Named $workspace 'Back to archive') -and (Find-NamesContaining $workspace 'Use relative dates')
            }
        }
    }
    $null = Wait-For 'the settings to return to defaults' {
        # Reset removes the owned key. StrictMode rejects access to a
        # missing property, so check the dictionary for the default first.
        $json = [IO.File]::ReadAllText($settingsFile) | ConvertFrom-Json -AsHashtable
        $json -is [Collections.IDictionary] -and
            (-not $json.Contains('appearance') -or $json['appearance'] -eq 'system')
    }
    Save-Frame $workspace '07-defaults'
    Press 'Escape'
    $null = Wait-For 'unchanged archive after resetting preferences' { Find-Row $workspace 'Notes.txt' }
    Save-Frame $workspace '08-return'
    Press 'Alt+F4'
    if (-not $app.WaitForExit(10000) -or $app.ExitCode -ne 0) { throw 'The settings run failed to close.' }
    $report.reset_sha256 = (Get-FileHash -LiteralPath $settingsFile).Hash
    $null = [IO.File]::ReadAllText($settingsFile) | ConvertFrom-Json -ErrorAction Stop
    if ((Get-FileHash -LiteralPath $good).Hash.ToLowerInvariant() -cne $report.fixture_sha256['Field report.zip']) {
        throw 'Resetting preferences changed the input ZIP.'
    }
    $report.status = 'captured'
    $report.stage = 'done'
}

try {
    if ($CheckArchiveMoves) {
        Start-Workspace $good
        # Exercise the same second-process handoff as the installed Shell
        # command. The MSI lifecycle test also checks its registration.
        $report.stage = 'Extract with ArcForge'
        $before = @(Get-ChildItem -LiteralPath $work -Recurse -Force | ForEach-Object FullName)
        $sender = Start-Process -FilePath $Application -ArgumentList ('--extract-archive -- "' + $good + '"') -PassThru
        $picker = Wait-For 'the system folder picker owned by the original archive' {
            $front = [ArcForgeDesktop]::GetForegroundWindow()
            if ([ArcForgeDesktop]::Owner($front) -eq $workspace -and
                [ArcForgeDesktop]::Title($front) -eq 'Choose a folder for extraction') { $front }
        } 30
        Start-Sleep -Milliseconds 700
        Save-Frame $picker '08-explorer-extract'
        Press 'Escape'
        Wait-Workspace 'dismissing the destination picker'
        if (-not $sender.WaitForExit(15000) -or $sender.ExitCode -ne 0) { throw 'The handoff process did not exit cleanly.' }
        $after = @(Get-ChildItem -LiteralPath $work -Recurse -Force | ForEach-Object FullName)
        if ((Compare-Object $before $after) -or
            (Get-FileHash -LiteralPath $good).Hash.ToLowerInvariant() -cne $report.fixture_sha256['Field report.zip']) {
            throw 'Dismissing the Explorer picker changed the fixture.'
        }
        $report.picker_canceled = $true
        Test-ArchiveMoves
        return
    }
    if ($CheckSettingsRecovery) {
        Test-SettingsRecovery
        return
    }
    if ($env:ARCFORGE_CAPTURE_RUNNING_ACTIVITY) {
        Capture-RunningTest $env:ARCFORGE_CAPTURE_RUNNING_ACTIVITY
        return
    }
    if ($env:ARCFORGE_CAPTURE_WRITER) {
        $report.stage = 'edit a 7z preset'
        Copy-Item -LiteralPath $env:ARCFORGE_CAPTURE_WRITER -Destination $settingsFile -Force
        Start-Workspace $good
        Press 'Ctrl+Comma'
        $window = Wait-Window 'ArcForge Settings'
        $null = Open-Page $window 'Presets'
        $null = Move-NativeFocus $window 'Tab' { param($focus) $focus.Contains('name') -and $focus.name -ceq 'Presets' }
        Press 'Home'
        Start-Sleep -Milliseconds 400
        $null = Move-NativeFocus $window 'Tab' { param($focus) $focus.Contains('name') -and $focus.name -like 'Edit*' }
        Save-Frame $window '01-presets'
        Press 'Space'
        $preset = Wait-Window ("Preset " + [char]0x201c + 'Weekly' + [char]0x201d)
        if ($env:ARCFORGE_CAPTURE_NAMING -eq '1') {
            $focus = Move-NativeFocus $preset 'Tab' { param($focus) $focus.Contains('name') -and $focus.name -like 'Name pattern*' }
            Add-Step 'reach name pattern' @('Tab') $focus
            Save-Frame $preset '01-pattern-before'
            # US keyboard on the disposable hosted desktop.
            $script:Keys['Minus'] = 0xBD
            $script:Keys['OpenBracket'] = 0xDB
            $script:Keys['CloseBracket'] = 0xDD
            foreach ($key in @('Ctrl+A','Shift+W','e','e','k','l','y','Minus','Shift+OpenBracket','n','a','m','e','Shift+CloseBracket','Minus','f','i','n','a','l','Tab')) {
                Press $key
            }
            $null = Wait-For 'the saved name pattern' {
                (Get-Content -Raw -LiteralPath $settingsFile | ConvertFrom-Json).presets[0].value.name_pattern -ceq 'Weekly-{name}-final'
            }
            Start-Sleep -Milliseconds 400
            Save-Frame $preset '01-pattern-after'
        }
        $null = Open-Page $preset 'Format'
        Save-Frame $preset '02-writer'
        $focus = Move-NativeFocus $preset 'Tab' { param($focus) $focus.Contains('name') -and $focus.name -like 'Compression threads*' }
        Add-Step 'reach compression threads' @('Tab') $focus
        Save-Frame $preset '03-focused'
        Press 'Alt+Down'
        Start-Sleep -Milliseconds 400
        Press 'Down'
        Press 'Enter'
        $report.writer = Wait-For 'three compression threads' {
            $saved = (Get-Content -Raw -LiteralPath $settingsFile | ConvertFrom-Json).presets[0].value
            if ($saved.threads -eq 3) { $saved }
        }
        Start-Sleep -Milliseconds 500
        Save-Frame $preset '04-chosen'
        Press 'Escape'
        $window = Wait-Window 'ArcForge Settings'
        Add-Step 'close the preset' @('Escape') (Get-NativeFocus $window)
        Press 'Escape'
        Wait-Workspace 'Settings closed'
        Press 'Alt+F4'
        if (-not $app.WaitForExit(10000) -or $app.ExitCode -ne 0) { throw 'ArcForge did not exit normally.' }
        $report.status = 'captured'
        return
    }
    if ($env:ARCFORGE_CAPTURE_CONCURRENCY -eq '1') {
        $report.stage = 'concurrent operations'
        $report.concurrency = @()
        $number = 0
        foreach ($wanted in 1,3) {
            $number++
            Start-Workspace $good
            Press 'Ctrl+Comma'
            $window = Wait-Window 'ArcForge Settings'
            $focus = Open-Page $window 'Advanced'
            Add-Step 'open Advanced' @('Ctrl+Comma', 'Shift+Tab to Pages', 'Home', 'Down to Advanced') $focus
            Save-Frame $window "0$number-advanced"
            $focus = Move-NativeFocus $window 'Tab' { param($focus) $focus.Contains('name') -and $focus.name -like 'Concurrent operations*' }
            Add-Step 'reach the operation limit' @('Tab') $focus
            Save-Frame $window "0$number-focused"
            Press 'Alt+Down'
            Start-Sleep -Milliseconds 400
            Press 'Home'
            foreach ($step in 1..$wanted) { Press 'Down' }
            Press 'Enter'
            $null = Wait-For 'the saved operation count' {
                (Get-Content -Raw -LiteralPath $settingsFile | ConvertFrom-Json).job_concurrency -eq $wanted
            }
            $report.concurrency += $wanted
            Add-Step "choose $wanted" @('Alt+Down', 'Home', "Down x$wanted", 'Enter') (Get-NativeFocus $window)
            Save-Frame $window "0$number-chosen"
            Press 'Escape'
            Wait-Workspace 'Settings closed'
            Press 'Alt+F4'
            if (-not $app.WaitForExit(10000)) { throw 'The archive window did not quit.' }
        }
        $report.status = 'captured'
        return
    }
    if ($futureSettings) {
        $report.stage = 'settings from a newer version'
        $notice = 'A newer ArcForge wrote these settings. Changes last until you quit.'
        $settingsBytes = [Convert]::ToHexString([IO.File]::ReadAllBytes($settingsFile))
        Start-Workspace $good
        $null = Wait-For 'the startup notice' { @(Find-NamesContaining $workspace $notice).Count }
        Save-Frame $workspace '01-status-notice'
        Press 'Ctrl+Comma'
        $null = Wait-For 'the Settings notice' {
            (Find-Named $workspace 'Back to archive') -and @(Find-NamesContaining $workspace $notice).Count
        }
        Save-Frame $workspace '02-settings-notice'
        Press 'Escape'
        Wait-Workspace 'Settings closed'
        Press 'Alt+F4'
        if (-not $app.WaitForExit(10000) -or [Convert]::ToHexString([IO.File]::ReadAllBytes($settingsFile)) -cne $settingsBytes) {
            throw 'The newer settings replay changed the settings file or did not quit.'
        }
        $report.status = 'captured'
        $report.settings_unchanged = $true
        return
    }
    if ($DefaultApps) {
        Capture-DefaultApps
        return
    }
    $report.stage = 'test a damaged archive'
    Start-Workspace $damaged
    $report.archive_window = [ordered]@{
        dpi = [ArcForgeDesktop]::GetDpiForWindow($workspace); client_pixels = [ArcForgeDesktop]::ClientSize($workspace) }
    Press 'Ctrl+T'
    $null = Wait-For 'the failed test in the log' { (Get-Log).Count -eq 1 } 30
    Start-Sleep -Milliseconds 1200
    Save-Frame $workspace '06-test-failed'
    $closed = Close-Reports
    Wait-Workspace 'the failed test'
    Add-Step 'test a damaged archive' @('Ctrl+T', 'Escape') (Get-WorkspaceFocus) $closed
    Press 'Alt+F4'
    if (-not $app.WaitForExit(10000)) { throw 'ArcForge did not exit after Alt+F4.' }

    $report.stage = 'test and extract an archive'
    Start-Workspace $good
    Press 'Ctrl+T'
    $null = Wait-For 'the passed test in the log' { (Get-Log).Count -eq 2 } 30
    Start-Sleep -Milliseconds 1200
    Save-Frame $workspace '01-archive-tested'
    $closed = Close-Reports
    Wait-Workspace 'the test'
    Add-Step 'test an intact archive' @('Ctrl+T') (Get-WorkspaceFocus) $closed
    Invoke-Found 'extract all'
    $null = Wait-Dialog 'Choose a folder for extraction'
    $null = Enter-DialogPath $app.Id $destination
    Press 'Enter'
    Start-Sleep -Milliseconds 1500
    if ([ArcForgeDesktop]::Find($app.Id, 'Choose a folder for extraction', $true) -ne [IntPtr]::Zero) {
        # The dialog went into the folder. Choose it with its own button.
        $null = Move-FocusTo $app.Id @('Select Folder')
        Press 'Enter'
    }
    $null = Wait-For 'simple extraction sheet' {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        [ArcForgeDesktop]::Owner($foreground) -eq $workspace -and (Find-Named $foreground 'More options')
    } 20
    $null = Move-FocusTo $app.Id @('More options') -Maximum 30
    Press 'Space'
    $null = Wait-For 'the extraction options' {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        $foreground -ne $workspace -and [ArcForgeDesktop]::Owner($foreground) -eq $workspace -and
            (Find-Named $foreground 'Continue…')
    } 20
    $null = Move-FocusTo $app.Id @('Continue') -Maximum 80
    Press 'Enter'
    $null = Wait-AlertWith 'Extract' 'Extract archive entries'
    $null = Move-FocusTo $app.Id @('Extract') -Maximum 10
    Press 'Enter'
    $null = Wait-For 'the extraction in the log' { (Get-Log).Count -eq 3 } 30
    $null = Close-Reports
    Wait-Workspace 'the extraction'
    $report.log = @(Get-Log | ForEach-Object { [ordered]@{ kind = $_.kind; outcome = $_.outcome; summary = $_.summary } })
    Add-Step 'extract the archive' @('Ctrl+Shift+P', 'type extract all', 'Enter', 'answer the questions') (Get-WorkspaceFocus)

    $report.stage = 'the menus'
    foreach ($menu in @(@('File', 'F', 'Open archive'), @('Edit', 'E', 'Undo'), @('View', 'V', 'Activity'), @('Go', 'G', 'Back'),
            @('Archive', 'A', 'Test archive'), @('Help', 'H', 'Find a command'))) {
        $name, $letter, $item = $menu
        Press "Alt+$letter"
        $null = Wait-For "the open $name menu" { [ArcForgeDesktop]::PopupContains($app.Id, $item) }
        Start-Sleep -Milliseconds 300
        Add-Step "open the $name menu" @("Alt+$letter") $null @([ArcForgeDesktop]::Popups($app.Id))
        Save-Frame $workspace "02-menu-$($name.ToLowerInvariant())"
        Close-Menus
        Wait-Workspace "Escape in the $name menu"
    }

    $report.stage = 'Settings'
    Press 'Ctrl+Comma'
    $window = Wait-Window 'ArcForge Settings'
    Add-Step 'open Settings' @('Ctrl+Comma') (Get-NativeFocus $window)
    Save-Frame $window '03-settings-0-opened'
    $cycle = Get-NativeTabCycle $window
    Add-Step 'go once around General' @("Tab, $($cycle.Count) times") (Get-NativeFocus $window) $cycle
    $number = 1
    foreach ($page in @('General', 'Toolbar', 'Extracting', 'Creating and saving', 'Opening files', 'Formats', 'Places',
            'Passwords', 'Advanced')) {
        $focus = Open-Page $window $page
        Add-Step "open $page" @('Shift+Tab until Pages', 'Home', "Down until $page") $focus
        switch ($page) {
            'Formats' {
                $null = Move-NativeFocus $window 'Tab' { param($focus) $focus.Contains('name') -and $focus.name -ceq 'Formats' }
                # The first row has the focus and is not selected yet.
                Press 'Down'
                $focus = Move-NativeFocus $window 'Down' { param($focus) Test-Item $focus '^7z\b' } 12
                Start-Sleep -Milliseconds 800
                Add-Step 'select a format' @('Tab until the list', 'Down until 7z') $focus
            }
            'Opening files' {
                $focus = Move-NativeFocus $window 'Tab' { param($focus) $focus.Contains('name') -and $focus.name -ceq 'Not archives' }
                Add-Step 'go to Not archives' @('Tab until Not archives') $focus
            }
        }
        Start-Sleep -Milliseconds 400
        Save-Frame $window "03-settings-$number-$($page.ToLowerInvariant().Replace(' ', '-'))"
        $number++
    }

    Press 'Ctrl+F'
    Add-Step 'go to the search field' @('Ctrl+F') (Get-NativeFocus $window)
    [ArcForgeDesktop]::TypeText($app.Id, 'quarantine')
    Start-Sleep -Milliseconds 500
    Save-Frame $window '04-settings-search'
    Add-Step 'search' @('type quarantine') (Get-NativeFocus $window)
    Press 'Enter'
    Start-Sleep -Milliseconds 200
    Add-Step 'go to the result' @('Enter') (Get-NativeFocus $window)
    Press 'Escape'
    Start-Sleep -Milliseconds 300
    if ([ArcForgeDesktop]::GetForegroundWindow() -ne $window) { throw 'The first Escape closed Settings instead of the search.' }
    Add-Step 'clear the search' @('Escape') (Get-NativeFocus $window)
    Press 'Escape'
    Wait-Workspace 'Escape in Settings'
    Add-Step 'close Settings' @('Escape') (Get-WorkspaceFocus)

    $report.stage = 'Find a Command'
    Press 'Ctrl+Shift+P'
    $window = Wait-Window 'Find a Command'
    Add-Step 'open Find a Command' @('Ctrl+Shift+P') (Get-NativeFocus $window)
    [ArcForgeDesktop]::TypeText($app.Id, 'unzip')
    # Extract selected is above it and off, because no row is selected.
    $selected = Wait-For 'Extract all as the selected command' {
        $row = [ArcForgeNativeFocus]::SelectedRow($window)
        if ($row -match '^Extract all') { $row }
    }
    Start-Sleep -Milliseconds 600
    Add-Step 'search' @('type unzip') (Get-NativeFocus $window) @("the selected command is $selected")
    Save-Frame $window '05-find-a-command'
    Press 'Enter'
    $dialog = Wait-Dialog 'Choose a folder for extraction'
    Add-Step 'run the selected command' @('Enter') (Get-NativeFocus $dialog) @([ArcForgeDesktop]::Title($dialog))
    Press 'Escape'
    Wait-Workspace 'Escape in the folder dialog'
    Press 'Ctrl+Shift+P'
    $window = Wait-Window 'Find a Command'
    [ArcForgeDesktop]::TypeText($app.Id, 'unzip')
    Start-Sleep -Milliseconds 300
    Press 'Escape'
    Start-Sleep -Milliseconds 300
    if ([ArcForgeDesktop]::GetForegroundWindow() -ne $window) { throw 'The first Escape closed Find a Command instead of the search.' }
    Press 'Escape'
    Wait-Workspace 'Escape in Find a Command'
    Add-Step 'search again and close Find a Command' @('Ctrl+Shift+P', 'type unzip', 'Escape', 'Escape') (Get-WorkspaceFocus)

    $report.stage = 'Activity'
    Press 'Ctrl+J'
    $window = Wait-Window 'Activity'
    $selected = [ArcForgeNativeFocus]::SelectedRow($window)
    if (-not $selected) { throw 'Activity opened without a selected operation.' }
    Add-Step 'open Activity' @('Ctrl+J') (Get-NativeFocus $window) @("the selected operation is $selected")
    Start-Sleep -Milliseconds 400
    Save-Frame $window '07-activity'
    $null = Move-NativeFocus $window 'Tab' { param($focus) $focus.class -ceq 'SysListView32' }
    Press 'End'
    Start-Sleep -Milliseconds 800
    Add-Step 'select the failed test' @('End') (Get-NativeFocus $window)
    Save-Frame $window '08-activity-report'
    $cycle = Get-NativeTabCycle $window
    Add-Step 'go once around Activity' @("Tab, $($cycle.Count) times") (Get-NativeFocus $window) $cycle
    Press 'Escape'
    Wait-Workspace 'Escape in Activity'
    Add-Step 'close Activity' @('Escape') (Get-WorkspaceFocus)

    Test-ArchiveMoves
} catch {
    $report.reason = $_.Exception.GetBaseException().Message
    $report.position = $_.InvocationInfo.PositionMessage
    if ($app -and -not $app.HasExited) {
        $report.visible_windows = [ArcForgeDesktop]::Describe($app.Id)
        $report.popups = [ArcForgeDesktop]::Popups($app.Id)
        try {
            $foreground = [ArcForgeDesktop]::GetForegroundWindow()
            $report.focused = Get-NativeFocus $foreground
            [void][ArcForgeDesktop]::Capture($foreground, $app.Id, (Join-Path $Output 'failure.png'))
        } catch { $report.failure_capture = $_.Exception.Message }
    }
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'replay.json') -Encoding utf8
    if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id }
}
