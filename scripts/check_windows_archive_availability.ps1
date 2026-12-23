# Check command availability and a per-entry method refusal in native Win32.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][ValidatePattern('^ArcForgeCapture-[a-f0-9]{32}$')][string]$ExpectedDesktop
)

. "$PSScriptRoot/windows_desktop_input.ps1"
[ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
$Application = [IO.Path]::GetFullPath($Application)
$null = New-Item -ItemType Directory -Path $Output
$fixtures = Join-Path $Output 'fixtures'
& python -B "$PSScriptRoot/generate_archive_availability_fixture.py" $fixtures
if ($LASTEXITCODE -ne 0) { throw 'Fixture generation failed.' }
$originals = [ordered]@{}
Get-ChildItem -LiteralPath $fixtures -File | ForEach-Object {
    $originals[$_.Name] = (Get-FileHash -LiteralPath $_.FullName).Hash.ToLowerInvariant()
}
$report = [ordered]@{
    status = 'failed'; product = Get-ProductIdentity $Application; desktop = Get-DesktopIdentity
    fixtures = $originals; cases = [ordered]@{}
}
$app = $null
$workspace = [IntPtr]::Zero

function Save-Frame([string]$Name) {
    [ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
    $null = [ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output "$Name.png"))
}

function Click-Element($Element) {
    if ($Element.Current.IsOffscreen -or -not $Element.Current.IsEnabled) {
        throw "$($Element.Current.Name) does not accept a pointer click."
    }
    $bounds = $Element.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($workspace, [int]($bounds.Left + $bounds.Width / 2),
        [int]($bounds.Top + $bounds.Height / 2), $true)
}

function Select-Member([string]$Name) {
    $row = Wait-For "visible row $Name" { Find-Row $workspace $Name }
    Click-Element $row
    $null = Wait-For "selection of $Name" { Test-Selected $workspace $Name }
}

function Assert-Toolbar($Expected) {
    $observed = [ordered]@{}
    foreach ($name in $Expected.Keys) {
        $tool = Wait-For "visible toolbar button $name" {
            $button = Find-Typed $workspace $name ([System.Windows.Automation.ControlType]::Button)
            if ($button -and -not $button.Current.IsOffscreen) { $button }
        }
        $observed[$name] = $tool.Current.IsEnabled
        if ($observed[$name] -ne $Expected[$name]) {
            throw "Toolbar $name enabled: $($observed[$name]); expected $($Expected[$name])."
        }
    }
    $observed
}

function Assert-Menu([string]$Key, $Expected, [string]$Frame, [string]$Selection = "") {
    $first = @($Expected.Keys)[0]
    Send-Chord $app.Id "Alt+$Key"
    $null = Wait-For "open menu containing $first" { [ArcForgeDesktop]::PopupContains($app.Id, $first) }
    $observed = [ordered]@{}
    foreach ($name in $Expected.Keys) {
        $observed[$name] = [ArcForgeDesktop]::PopupEnabled($app.Id, $name)
        if ($null -eq $observed[$name] -or $observed[$name] -ne $Expected[$name]) {
            throw "Menu $name enabled: $($observed[$name]); expected $($Expected[$name])."
        }
    }
    if ($Selection -and -not (Test-Selected $workspace $Selection)) { throw "$Selection lost selection." }
    Save-Frame $Frame
    Send-Chord $app.Id 'Escape'
    $null = Wait-For "$first menu item to close" { -not [ArcForgeDesktop]::PopupContains($app.Id, $first) }
    $observed
}

function Wait-WorkspaceText([string]$Text) {
    $null = Wait-For "visible text $Text" { @(Find-NamesContaining $workspace $Text).Count -gt 0 }
}

try {
    foreach ($scenario in @(
        @{ key = 'split'; files = @('Field.z01', 'Field.z02', 'Field.zip'); member = 'Field Notes'; writable = $false },
        @{ key = 'mixed'; files = @('Mixed methods.zip'); member = 'Unsupported member.txt'; writable = $true }
    )) {
        $case = $scenario.key
        $result = $report.cases[$case] = [ordered]@{}
        $writable = $scenario.writable
        $settings = (New-Item -ItemType Directory -Path (Join-Path $Output "$case-settings")).FullName
        $temp = (New-Item -ItemType Directory -Path (Join-Path $Output "$case-temp")).FullName
        @{ appearance = 'light'; window = @{ width = 930; height = 710 };
            pane_sizes = @{ favorites = 215; inspector = 300 } } | ConvertTo-Json -Depth 4 |
            Set-Content -LiteralPath (Join-Path $settings 'settings.json')
        $start = [Diagnostics.ProcessStartInfo]::new($Application)
        $start.UseShellExecute = $false
        $start.WorkingDirectory = $Output
        $start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
        $start.Environment['TEMP'] = $temp
        $start.Environment['TMP'] = $temp
        $start.ArgumentList.Add('--')
        $start.ArgumentList.Add((Join-Path $fixtures $scenario.files[0]))
        $app = [Diagnostics.Process]::Start($start)
        $workspace = Wait-For "$case workspace" {
            $handle = [ArcForgeDesktop]::Find($app.Id, ' - ArcForge', $false)
            if ($handle -ne [IntPtr]::Zero -and (Find-Row $handle $scenario.member)) { $handle }
        } 25
        [ArcForgeDesktop]::MoveIntoView($workspace)
        $null = Wait-For "$case workspace focus" {
            [void][ArcForgeDesktop]::SetForegroundWindow($workspace)
            [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace
        }

        if (-not $writable) {
            Click-Element (Wait-For 'Info tab' { Find-Named $workspace 'Info' })
            Wait-WorkspaceText 'split into 3 volumes'
            Save-Frame 'split-04-read-only-reason'
            $result.read_only_reason_visible = $true
        }
        $marker = $scenario.member
        Select-Member $marker
        if (-not $writable) {
            Send-Chord $app.Id 'Right'
            $marker = 'log-01.txt'
            Select-Member $marker
        }
        $result.toolbar = Assert-Toolbar ([ordered]@{
            'Add files' = $writable; 'Extract' = $true; 'Save changes' = $false; 'Delete selected' = $writable
        })
        if (-not (Test-Selected $workspace $marker)) { throw "$marker lost selection." }
        Save-Frame "$case-01-toolbar"
        $result.file_menu = Assert-Menu F ([ordered]@{ 'Save' = $false; 'Save as' = $false }) "$case-02-file-menu"
        $result.archive_menu = Assert-Menu A ([ordered]@{
            'Add files' = $writable; 'Test archive' = $true
        }) "$case-02-archive-menu"
        $result.edit_menu = Assert-Menu E ([ordered]@{
            'Delete' = $writable; 'Rename' = $writable; 'Select all' = $true
        }) "$case-03-edit-menu" $marker
        if ($writable) {
            Wait-WorkspaceText 'ZIP method 1; ArcForge reads'
            Save-Frame 'mixed-04-refusal'
            Select-Member 'Stored marker.txt'
            Wait-WorkspaceText 'The stored member can still be previewed.'
            Save-Frame 'mixed-05-readable-member'
            $result.unsupported_method_explained = $true
            $result.preview_of_readable_member = $true

            $renamed = 'Staged marker.txt'
            Send-Chord $app.Id 'F2'
            $null = Wait-For 'the readable member rename editor' {
                (Get-ElementValue (Get-Focused $app.Id)) -ceq 'Stored marker.txt'
            }
            Send-Chord $app.Id 'Ctrl+A'
            [ArcForgeDesktop]::TypeText($app.Id, $renamed)
            $null = Wait-For 'the typed draft' { (Get-ElementValue (Get-Focused $app.Id)) -ceq $renamed }
            Send-Chord $app.Id 'Enter'
            $null = Wait-For 'the staged marker' { Find-Row $workspace $renamed }
            $mixedPath = Join-Path $fixtures 'Mixed methods.zip'
            if ((Get-FileHash -LiteralPath $mixedPath).Hash.ToLowerInvariant() -cne $originals['Mixed methods.zip']) {
                throw 'Staging renamed the member in the source ZIP.'
            }
            $result.staged_toolbar = Assert-Toolbar ([ordered]@{ 'Save changes' = $true })
            $result.staged_file_menu = Assert-Menu F ([ordered]@{ 'Save' = $true; 'Save as' = $true }) 'mixed-06-staged'
            Send-Chord $app.Id 'Ctrl+Z'
            $null = Wait-For 'the restored stored member' {
                (Find-Row $workspace 'Stored marker.txt') -and -not (Find-Row $workspace $renamed)
            }
            $result.toolbar_after_undo = Assert-Toolbar ([ordered]@{ 'Save changes' = $false })
        }
        Send-Chord $app.Id 'Alt+F4'
        if (-not $app.WaitForExit(8000)) { throw "$case did not close normally." }
        $app = $null
        foreach ($name in $scenario.files) {
            if ((Get-FileHash -LiteralPath (Join-Path $fixtures $name)).Hash.ToLowerInvariant() -cne $originals[$name]) {
                throw "$name changed."
            }
        }
        $result.source_bytes_unchanged = $true
    }
    $report.status = 'passed'
}
finally {
    if ($app -and -not $app.HasExited) {
        if ($workspace -ne [IntPtr]::Zero) {
            try { Save-Frame 'failure' } catch { Write-Warning $_ }
        }
        $app.Kill()
        $app.WaitForExit()
    }
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
}
