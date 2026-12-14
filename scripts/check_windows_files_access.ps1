# Verify Files drops a denied listing and refreshes it after access returns.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][ValidatePattern('^ArcForgeCapture-[a-f0-9]{32}$')][string]$ExpectedDesktop
)

. "$PSScriptRoot/windows_desktop_input.ps1"
[ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
$Application = [IO.Path]::GetFullPath($Application)
$null = New-Item -ItemType Directory -Path $Output
$pinned = (New-Item -ItemType Directory -Path (Join-Path $Output 'pinned')).FullName
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$temp = (New-Item -ItemType Directory -Path (Join-Path $Output 'temp')).FullName
$pinLabel = 'Pinned access folder'
$oldName = 'Before.zip'
$newName = 'After.zip'
$archive = Join-Path $Output 'Access replay.zip'
$member = 'Archive marker.txt'
$oldFile = Join-Path $pinned $oldName
$newFile = Join-Path $pinned $newName
$retired = Join-Path $Output $oldName
$pending = Join-Path $Output $newName
New-FixtureZip $archive ([ordered]@{ $member = "The open archive stays unchanged.`n" })
New-FixtureZip $oldFile ([ordered]@{ $member = "The cached listing initially contains this file.`n" })
New-FixtureZip $pending ([ordered]@{ $member = "The refreshed listing contains this file.`n" })
$hash = (Get-FileHash -LiteralPath $archive).Hash
$oldHash = (Get-FileHash -LiteralPath $oldFile).Hash
$newHash = (Get-FileHash -LiteralPath $pending).Hash
$pathHex = [Convert]::ToHexString([Text.Encoding]::Unicode.GetBytes($pinned)).ToLowerInvariant()
@{
    appearance = 'light'
    window = @{ width = 900; height = 660 }
    pane_sizes = @{ favorites = 245; inspector = 275 }
    favorite_places = @(@{
        label = $pinLabel
        path = @{ encoding = 'windows-wide-le-hex'; value = $pathHex }
    })
} | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $settings 'settings.json')
$originalAcl = Get-Acl -LiteralPath $pinned
$deniedAcl = Get-Acl -LiteralPath $pinned
$token = [Security.Principal.WindowsIdentity]::GetCurrent()
try {
    $rule = [Security.AccessControl.FileSystemAccessRule]::new(
        $token.User, [Security.AccessControl.FileSystemRights]::ListDirectory,
        [Security.AccessControl.InheritanceFlags]::None, [Security.AccessControl.PropagationFlags]::None,
        [Security.AccessControl.AccessControlType]::Deny)
    $deniedAcl.AddAccessRule($rule)
} finally { $token.Dispose() }

$report = [ordered]@{
    status = 'failed'; product = Get-ProductIdentity $Application; desktop = Get-DesktopIdentity
    stage = 'Open the archive'; checks = [ordered]@{}
}
$removedListAccess = $false
$app = $null
$window = [IntPtr]::Zero

function Files-Row([string]$Name) {
    $item = Find-Typed $window $Name ([System.Windows.Automation.ControlType]::TreeItem)
    if ($item -and (Test-Shown $item)) { $item }
}

function Test-ListingDenied {
    try { $null = [IO.Directory]::GetFileSystemEntries($pinned) }
    catch {
        if ($_.Exception.GetBaseException() -is [UnauthorizedAccessException]) { return $true }
        throw
    }
    return $false
}

function Permission-Notice {
    @(Find-NamesContaining $window 'Access is denied' | Where-Object { $_ -match 'os error 5\)' }) |
        Select-Object -First 1
}

function Confirm-DeniedListingStaysVisible {
    # Observe across multiple one-second directory watcher polls.
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 2.5) {
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $window -or -not (Permission-Notice) -or
            (Files-Row $oldName) -or (Files-Row $newName)) {
            throw 'The denied listing changed without the next Refresh folder action.'
        }
        Start-Sleep -Milliseconds 100
    }
}

function Open-RefreshMenu {
    $row = Wait-For 'the pinned Files row' { Files-Row $pinLabel }
    $row.SetFocus()
    $null = Wait-For 'the pinned row to take focus' {
        $focused = Get-FocusedFilesItem $app.Id
        $focused -and $focused.name -ceq $pinLabel
    }
    Send-Chord $app.Id 'Shift+F10'
    Move-MenuTo $app.Id 'Refresh folder' 'Down' 12
}

function Save-Frame([string]$Name) {
    [ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
    $null = [ArcForgeDesktop]::Capture($window, $app.Id, (Join-Path $Output "$Name.png"))
}

try {
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.WorkingDirectory = $Output
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
    $start.Environment['TEMP'] = $temp
    $start.Environment['TMP'] = $temp
    $start.ArgumentList.Add('--')
    $start.ArgumentList.Add($archive)
    $app = [Diagnostics.Process]::Start($start)
    $window = Wait-For 'the open archive and its marker row' {
        $handle = [ArcForgeDesktop]::Find($app.Id, 'Access replay.zip', $false)
        if ($handle -ne [IntPtr]::Zero -and (Find-Row $handle $member)) { $handle }
    } 25
    [ArcForgeDesktop]::MoveIntoView($window)
    $null = Wait-For 'our workspace to take focus' {
        [void][ArcForgeDesktop]::SetForegroundWindow($window)
        [ArcForgeDesktop]::GetForegroundWindow() -eq $window
    }
    $pin = Wait-For 'the pinned Files row' { Files-Row $pinLabel }
    if (-not (Files-Row $oldName)) {
        $bounds = $pin.Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($window, [int]($bounds.Left + 62), [int]($bounds.Top + $bounds.Height / 2), $true)
    }
    $null = Wait-For 'the initial cached listing' { (Files-Row $oldName) -and -not (Files-Row $newName) }
    # Keep the pinned folder's path tooltip out of the result frames.
    $frame = [ArcForgeDesktop]::FrameBounds($window)
    [ArcForgeDesktop]::MovePointer([int](($frame[0] + $frame[2]) / 2), [int](($frame[1] + $frame[3]) / 2))
    Save-Frame '01-cached-before'
    $report.checks.cached_listing_visible = $true

    $report.stage = 'Deny directory listing and refresh'
    $removedListAccess = $true
    Set-Acl -LiteralPath $pinned -AclObject $deniedAcl
    if (-not (Test-ListingDenied)) { throw 'NTFS still permits listing the fixture folder.' }
    $report.checks.permission_denied_by_os = $true
    Open-RefreshMenu
    Send-Chord $app.Id 'Enter'
    $report.permission_notice = Wait-For 'denial in Files with the old row removed' {
        if (-not (Files-Row $oldName) -and -not (Files-Row $newName)) { Permission-Notice }
    }
    Save-Frame '02-access-denied'
    $report.checks.denied_listing_removed_cached_row = $true

    $report.stage = 'Restore listing access and refresh'
    [IO.File]::Move($oldFile, $retired)
    [IO.File]::Move($pending, $newFile)
    if (-not (Test-ListingDenied)) { throw 'The permission denial disappeared before restoration.' }
    Confirm-DeniedListingStaysVisible
    Set-Acl -LiteralPath $pinned -AclObject $originalAcl
    $removedListAccess = $false
    if (Test-ListingDenied) { throw 'The original ACL did not restore listing access.' }
    Confirm-DeniedListingStaysVisible
    $report.checks.restored_listing_waited_for_manual_refresh = $true
    Open-RefreshMenu
    Save-Frame '03-refresh-command'
    if (-not [ArcForgeDesktop]::PopupHighlighted($app.Id, 'Refresh folder') -or -not (Permission-Notice) -or
        (Files-Row $oldName) -or (Files-Row $newName)) { throw 'The denied listing or Refresh menu changed before Enter.' }
    Send-Chord $app.Id 'Enter'
    $null = Wait-For 'the menu to close and the replacement to appear in Files' {
        -not [ArcForgeDesktop]::PopupContains($app.Id, 'Refresh folder') -and
            (Files-Row $newName) -and -not (Files-Row $oldName) -and -not (Permission-Notice)
    }
    Save-Frame '04-refreshed-listing'
    $report.checks.refresh_showed_replacement_without_stale_row = $true
    if ([ArcForgeDesktop]::GetForegroundWindow() -ne $window -or -not (Find-Row $window $member) -or
        (Get-FileHash -LiteralPath $archive).Hash -cne $hash -or
        (Get-FileHash -LiteralPath $retired).Hash -cne $oldHash -or (Get-FileHash -LiteralPath $newFile).Hash -cne $newHash) {
        throw 'Refresh changed the workspace or fixture contents.'
    }
    $report.checks.archives_unchanged = $true
    $report.client_pixels = [ArcForgeDesktop]::ClientSize($window)
    $report.status = 'passed'
} catch {
    $report.failure = $_.Exception.Message
    if ($window -ne [IntPtr]::Zero) { try { Save-Frame 'failure' } catch { } }
    throw
} finally {
    try {
        if ($removedListAccess) { Set-Acl -LiteralPath $pinned -AclObject $originalAcl }
    } finally {
        try {
            if ($app -and -not $app.HasExited) { $app.Kill(); $app.WaitForExit(5000) | Out-Null }
        } finally {
            $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
        }
    }
}
