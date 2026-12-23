# Verify File > Move archive to with the native menu and folder chooser.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][ValidatePattern('^ArcForgeCapture-[a-f0-9]{32}$')][string]$ExpectedDesktop
)

. "$PSScriptRoot/windows_desktop_input.ps1"
[ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
$Application = [IO.Path]::GetFullPath($Application)
$null = New-Item -ItemType Directory -Path $Output
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$temp = (New-Item -ItemType Directory -Path (Join-Path $Output 'temp')).FullName
$pinName = 'Pinned destination'
$chosenName = 'Chosen destination'
$pin = (New-Item -ItemType Directory -Path (Join-Path $Output $pinName)).FullName
$chosen = (New-Item -ItemType Directory -Path (Join-Path $pin $chosenName)).FullName
$name = 'Relocation.zip'
$title = "$name - ArcForge"
$dialogTitle = "Move $([char]0x201c)$name$([char]0x201d) To"
$member = 'Archive marker.txt'
$initial = Join-Path $Output $name
$pinned = Join-Path $pin $name
$destination = Join-Path $chosen $name
New-FixtureZip $initial ([ordered]@{ $member = "The same archive survives each move.`n" })
$digest = (Get-FileHash -LiteralPath $initial).Hash.ToLowerInvariant()
$profile = Join-Path $settings 'settings.json'
$pinHex = [Convert]::ToHexString([Text.Encoding]::Unicode.GetBytes($pin)).ToLowerInvariant()
@{
    appearance = 'light'
    window = @{ width = 900; height = 660 }
    pane_sizes = @{ favorites = 245; inspector = 275 }
    favorite_places = @(@{
        label = $pinName
        path = @{ encoding = 'windows-wide-le-hex'; value = $pinHex }
    })
} | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $profile

$app = $null
$workspace = [IntPtr]::Zero
$report = [ordered]@{
    status = 'failed'; product = Get-ProductIdentity $Application; desktop = Get-DesktopIdentity
    fixture_sha256 = $digest; checks = [ordered]@{}; stage = 'Open archive'
}

function Assert-Recent([string]$Path) {
    $null = Wait-For 'Open recent to keep only the current archive path' {
        $current = Get-Content -LiteralPath $profile -Raw | ConvertFrom-Json -AsHashtable
        if (-not $current.Contains('recent_archives')) { return }
        $encoded = @($current['recent_archives'])
        if ($encoded.Count -eq 1 -and $null -ne $encoded[0] -and $encoded[0].encoding -ceq 'windows-wide-le-hex') {
            $decoded = [Text.Encoding]::Unicode.GetString([Convert]::FromHexString($encoded[0].value))
            ($decoded -replace '^\\\\\?\\', '') -ieq $Path
        }
    }
}

function Test-Workspace {
    [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace -and
        [ArcForgeDesktop]::Find($app.Id, $title, $true) -eq $workspace -and
        (Find-Row $workspace $member)
}

function Save-Frame([IntPtr]$Window, [string]$Name) {
    [ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
    $null = [ArcForgeDesktop]::Capture($Window, $app.Id, (Join-Path $Output "$Name.png"))
}

function Invoke-Move([string]$Target) {
    Send-Chord $app.Id 'Alt+F'
    $null = Wait-For 'the open File menu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Open archive') }
    Move-MenuTo $app.Id 'Move archive to'
    Send-Chord $app.Id 'Right'
    $null = Wait-For "the open Move archive to menu with $Target" { [ArcForgeDesktop]::PopupContains($app.Id, $Target) }
    Move-MenuTo $app.Id $Target 'Down' 12
    Send-Chord $app.Id 'Enter'
}

function Wait-OwnedPicker {
    Wait-For 'the focused, owned native folder picker' {
        $window = [ArcForgeDesktop]::Find($app.Id, $dialogTitle, $true)
        if ($window -ne [IntPtr]::Zero -and [ArcForgeDesktop]::ClassOf($window) -eq '#32770' -and
            [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and [ArcForgeDesktop]::Owner($window) -eq $workspace -and
            (Find-Named $window 'Select Folder')) { $window }
    } 20
}

function Assert-Moved([string]$Old, [string]$New, [string]$Folder, [string]$Frame) {
    $status = "Moved $name to $Folder."
    $null = Wait-For $status {
        (Test-Workspace) -and -not (Test-Path -LiteralPath $Old) -and (Test-Path -LiteralPath $New -PathType Leaf) -and
            (@(Find-NamesContaining $workspace $status).Count -gt 0)
    }
    if ((Get-FileHash -LiteralPath $New).Hash.ToLowerInvariant() -cne $digest) { throw 'Archive bytes changed.' }
    Assert-Recent $New
    Save-Frame $workspace $Frame
}

try {
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.WorkingDirectory = $Output
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
    $start.Environment['TEMP'] = $temp
    $start.Environment['TMP'] = $temp
    $start.ArgumentList.Add('--')
    $start.ArgumentList.Add($initial)
    $app = [Diagnostics.Process]::Start($start)
    $workspace = Wait-For 'the open archive with its marker row' {
        $handle = [ArcForgeDesktop]::Find($app.Id, $title, $true)
        if ($handle -ne [IntPtr]::Zero -and (Find-Row $handle $member)) { $handle }
    } 25
    [ArcForgeDesktop]::MoveIntoView($workspace)
    $null = Wait-For 'the original archive window to take focus' {
        [void][ArcForgeDesktop]::SetForegroundWindow($workspace)
        Test-Workspace
    }
    Assert-Recent $initial

    $report.stage = 'Move to the pinned place from the File menu'
    Invoke-Move $pinName
    Assert-Moved $initial $pinned $pinName '01-moved-to-pin'
    $report.checks.pinned_place_reopened_same_window = $true

    $report.stage = 'Cancel the owned Other folder dialog'
    $marker = (Find-Row $workspace $member).Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($workspace, [int]($marker.Left + 62), [int]($marker.Top + $marker.Height / 2), $true)
    $null = Wait-For 'the marker to be selected before the folder picker' { Test-Selected $workspace $member }
    Invoke-Move 'Other folder'
    $picker = Wait-OwnedPicker
    Save-Frame $workspace '02-native-folder-picker'
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'Escape to restore focus to the same archive' {
        [ArcForgeDesktop]::Find($app.Id, $dialogTitle, $true) -eq [IntPtr]::Zero -and
            (Test-Workspace) -and (Test-Selected $workspace $member)
    }
    if ((Get-FileHash -LiteralPath $pinned).Hash.ToLowerInvariant() -cne $digest -or
        (Test-Path -LiteralPath $initial) -or (Test-Path -LiteralPath $destination)) {
        throw 'Cancel changed the archive path or bytes.'
    }
    Assert-Recent $pinned
    $report.checks.picker_cancel_preserved_archive_path_and_focus = $true

    $report.stage = 'Choose a different destination in the reopened folder picker'
    Invoke-Move 'Other folder'
    $picker = Wait-OwnedPicker
    $entered = Enter-DialogPath $app.Id $chosen
    $report.picker_path_verified = $entered.value -ceq $chosen
    Send-Chord $app.Id 'Enter'
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 4 -and [ArcForgeDesktop]::GetForegroundWindow() -eq $picker) {
        Start-Sleep -Milliseconds 100
    }
    if ([ArcForgeDesktop]::GetForegroundWindow() -eq $picker) {
        $null = Move-FocusTo $app.Id @('Select Folder')
        Send-Chord $app.Id 'Enter'
    }
    Assert-Moved $pinned $destination $chosenName '03-moved-to-chosen-folder'
    $report.checks.chosen_folder_reopened_same_window = $true
    if ((Test-Path -LiteralPath $initial) -or (Test-Path -LiteralPath $pinned) -or
        @([IO.Directory]::GetFileSystemEntries($chosen)).Count -ne 1 -or
        @([IO.Directory]::GetFileSystemEntries($pin)).Count -ne 1) { throw 'Unexpected duplicate archive or temporary file.' }
    $report.checks.only_destination_remained_with_original_zip_bytes = $true
    Send-Chord $app.Id 'Ctrl+W'
    $null = Wait-For 'the archive to close before using Open recent' {
        [ArcForgeDesktop]::Find($app.Id, $title, $true) -eq [IntPtr]::Zero
    }
    Send-Chord $app.Id 'Alt+F'
    $null = Wait-For 'the open File menu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Open recent') }
    Move-MenuTo $app.Id 'Open recent'
    Send-Chord $app.Id 'Right'
    $null = Wait-For 'the relocated archive in Open recent' { [ArcForgeDesktop]::PopupContains($app.Id, $name) }
    Move-MenuTo $app.Id $name 'Down' 6
    Send-Chord $app.Id 'Enter'
    $reopened = Wait-For 'Open recent to reopen the archive and show its marker' {
        $handle = [ArcForgeDesktop]::Find($app.Id, $title, $true)
        if ($handle -ne [IntPtr]::Zero -and $handle -eq [ArcForgeDesktop]::GetForegroundWindow() -and
            (Find-Row $handle $member)) { $handle }
    }
    Assert-Recent $destination
    if ((Get-FileHash -LiteralPath $destination).Hash.ToLowerInvariant() -cne $digest) { throw 'Recent open changed the ZIP bytes.' }
    $report.checks.open_recent_reopens_destination = $true
    $report.dpi = [ArcForgeDesktop]::GetDpiForWindow($reopened)
    $report.client_pixels = [ArcForgeDesktop]::ClientSize($reopened)
    $report.status = 'passed'
} catch {
    $report.failure = $_.Exception.Message
    if ($workspace -ne [IntPtr]::Zero) { try { Save-Frame $workspace 'failure' } catch { } }
    throw
} finally {
    try {
        if ($app -and -not $app.HasExited) { $app.Kill(); $app.WaitForExit(5000) | Out-Null }
    } finally {
        $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
    }
}
