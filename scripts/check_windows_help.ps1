# Verify all seven Help commands through the native Windows menu.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

. "$PSScriptRoot/windows_desktop_input.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The Help replay requires a disposable interactive GitHub-hosted desktop.'
}

$Application = [IO.Path]::GetFullPath($Application)
$bundle = Split-Path -Parent $Application
$build = Get-Content -Raw -LiteralPath (Join-Path $bundle 'BUILD-INFO.json') | ConvertFrom-Json
$null = New-Item -ItemType Directory -Path $Output
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$settingsFile = Join-Path $settings 'settings.json'
[IO.File]::WriteAllText($settingsFile, '{"appearance":"light","window":{"width":930,"height":705}}')
$archive = Join-Path $Output 'ArchiveHelpPrivateSentinel.zip'
New-FixtureZip $archive ([ordered]@{'Notes.txt' = 'Help replay fixture.'})
$sourceHash = (Get-FileHash -LiteralPath $archive).Hash
$shell = New-Object -ComObject Shell.Application
$report = [ordered]@{
    status = 'failed'; product = Get-ProductIdentity $Application; desktop = Get-DesktopIdentity
    fixture_sha256 = $sourceHash.ToLowerInvariant(); actions = [ordered]@{}
}
$app = $null
$workspace = [IntPtr]::Zero

function Capture([string]$Name, [IntPtr]$Window) {
    $pidOfWindow = [int][ArcForgeDesktop]::ProcessOf($Window)
    if ($pidOfWindow -eq 0) { throw 'The observed window closed before capture.' }
    $null = [ArcForgeDesktop]::Capture($Window, $pidOfWindow, (Join-Path $Output "$Name.png"))
}

function Use-Help([string]$Label) {
    $report.stage = $Label
    if ([ArcForgeDesktop]::GetForegroundWindow() -ne $workspace) {
        [void][ArcForgeDesktop]::SetForegroundWindow($workspace)
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $workspace) {
            # Windows may refuse direct activation after another process
            # took focus. Use the same switcher the user would use.
            Send-Chord 0 'Alt+Tab'
        }
    }
    $null = Wait-For 'ArcForge to take foreground focus' {
        [void][ArcForgeDesktop]::SetForegroundWindow($workspace)
        [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace
    }
    Send-Chord $app.Id 'Alt+H'
    $null = Wait-For "the enabled Help command $Label" {
        [ArcForgeDesktop]::PopupEnabled($app.Id, $Label)
    }
    Move-MenuTo $app.Id $Label
    Send-Chord $app.Id 'Enter'
    $null = Wait-For "the menu to close after $Label" {
        -not [ArcForgeDesktop]::PopupContains($app.Id, $Label)
    }
}

function Assert-Redacted([string]$Text) {
    foreach ($private in @($env:COMPUTERNAME, $env:USERNAME, $settings, $Output, [IO.Path]::GetFileName($archive))) {
        if ($private -and $Text.Contains($private, [StringComparison]::OrdinalIgnoreCase)) {
            throw 'The Help output contains an environment or fixture identifier.'
        }
    }
    if ($Text -match '(?im)[A-Z]:[\\/]|\\\\[^\\\s]+\\[^\\\s]+') {
        throw 'The Help output contains a filesystem path.'
    }
}

function Observe-Clipboard([scriptblock]$Matches) {
    $text = Wait-For 'fresh and recognizable clipboard text' {
        $candidate = Get-Clipboard -Raw
        if ($candidate -and (& $Matches $candidate)) { $candidate }
    }
    Assert-Redacted $text
}

function Browser-Address([IntPtr]$Window) {
    $edit = [System.Windows.Automation.ControlType]::Edit
    foreach ($label in @('Address and search bar', 'Search or enter web address', 'Address bar')) {
        $address = Find-Typed $Window $label $edit
        if ($address -and (Test-Shown $address)) { return Get-ElementValue $address }
    }
}

function Observe-Web([string]$Label, [string]$Name, [scriptblock]$AcceptAddress) {
    Use-Help $Label
    $window = Wait-For "the browser address opened by $Label" {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        if ($foreground -eq $workspace -or $foreground -eq [IntPtr]::Zero) { return }
        $address = Browser-Address $foreground
        if ($address) {
            # Signed-out GitHub sends the form to sign-in with its original
            # address in return_to. Read the address and leave the page alone.
            if ($address.StartsWith('github.com/')) { $address = "https://$address" }
            if ($address -match '^https://github\.com/login\?return_to=([^&]+)') {
                $address = [Uri]::UnescapeDataString($Matches[1])
                if ($address.StartsWith('/')) { $address = "https://github.com$address" }
            }
            if (& $AcceptAddress $address) { $foreground }
        }
    } 30
    Capture $Name $window
    $report.actions[$Name] = @{ target_verified = $true; foreground = $true }
}

function Click-Visible([IntPtr]$Window, $Element) {
    $rect = $Element.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($Window, [int]($rect.Left + $rect.Width / 2),
        [int]($rect.Top + $rect.Height / 2), $true)
}

function Notepad-Shows([IntPtr]$Window, [string]$Expected) {
    $document = [System.Windows.Automation.ControlType]::Document
    $edit = [System.Windows.Automation.ControlType]::Edit
    foreach ($type in @($document, $edit)) {
        $condition = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::ControlTypeProperty, $type)
        $elements = (Get-Root $Window).FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)
        foreach ($element in $elements) {
            if (-not (Test-Shown $element)) { continue }
            $value = Get-ElementValue $element
            if ($null -eq $value) {
                $pattern = $null
                if ($element.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$pattern)) {
                    $value = $pattern.DocumentRange.GetText($Expected.Length + 4)
                }
            }
            if ($value -and $value.Replace("`r`n", "`n").TrimEnd() -ceq $Expected) { return $true }
        }
    }
    return $false
}

function Observe-Document([string]$Label, [string]$Name, [string]$Relative) {
    $file = [IO.Path]::GetFullPath((Join-Path $bundle $Relative))
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw "The package is missing $Relative." }
    $expected = [IO.File]::ReadAllText($file).Replace("`r`n", "`n").TrimEnd()
    Use-Help $Label
    $usedChooser = [Collections.Generic.List[bool]]::new()
    $window = Wait-For "the document viewer for $Relative" {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        if ($foreground -eq $workspace -or $foreground -eq [IntPtr]::Zero) { return }
        if ([ArcForgeDesktop]::ClassOf($foreground) -ceq 'Open With') {
            if ($usedChooser.Count) { return }
            $notepad = Find-Named $foreground 'Notepad'
            if ($notepad -and (Test-Shown $notepad)) {
                Capture "$Name-open-with" $foreground
                Click-Visible $foreground $notepad
                $once = Wait-For 'the enabled Just once button' {
                    $button = Find-Named $foreground 'Just once'
                    if ($button -and (Test-Shown $button) -and $button.Current.IsEnabled) { $button }
                }
                Click-Visible $foreground $once
                $usedChooser.Add($true)
            }
            return
        }
        $address = Browser-Address $foreground
        if ($address -and $address.StartsWith('file:///') -and ([Uri]$address).LocalPath -eq $file) {
            return $foreground
        }
        $processId = [int][ArcForgeDesktop]::ProcessOf($foreground)
        $process = Get-CimInstance Win32_Process -Filter "ProcessId = $processId"
        $title = [ArcForgeDesktop]::Title($foreground)
        if ($process -and $title.Contains([IO.Path]::GetFileNameWithoutExtension($file), [StringComparison]::OrdinalIgnoreCase)) {
            if (($process.CommandLine -and $process.CommandLine.Contains($file, [StringComparison]::OrdinalIgnoreCase)) -or
                ($process.Name -ieq 'notepad.exe' -and (Notepad-Shows $foreground $expected))) {
                $foreground
            }
        }
    } 25
    Capture $Name $window
    $report.actions[$Name] = @{ document = $Relative; target_verified = $true; foreground = $true
        used_system_chooser = $usedChooser.Count -gt 0 }
}

try {
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
    $start.ArgumentList.Add('--')
    $start.ArgumentList.Add($archive)
    $app = [Diagnostics.Process]::Start($start)
    $workspace = Wait-For 'the ArcForge workspace with the Help fixture' {
        $handle = [ArcForgeDesktop]::Find($app.Id, 'ArchiveHelpPrivateSentinel.zip - ArcForge', $true)
        if ($handle -ne [IntPtr]::Zero -and (Find-Row $handle 'Notes.txt')) { $handle }
    } 35
    [ArcForgeDesktop]::MoveIntoView($workspace)

    Set-Clipboard -Value 'before Help diagnostics'
    Use-Help 'Copy diagnostics'
    Observe-Clipboard { param($text) $text.Contains('Providers:') -and $text.Contains('Settings changed from the defaults:') }
    Capture '01-copy-diagnostics' $workspace
    $report.actions.diagnostics = @{ copied = $true; redacted = $true }

    Set-Clipboard -Value 'before Desktop Setup report'
    Use-Help 'Desktop setup'
    $dialog = Wait-For 'the native Desktop Setup report' {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        if ($foreground -ne [IntPtr]::Zero -and [ArcForgeDesktop]::Owner($foreground) -eq $workspace -and
            [ArcForgeDesktop]::ClassOf($foreground) -eq '#32770' -and
            (Find-Named $foreground 'Desktop Setup')) { $foreground }
    }
    Capture '02-desktop-setup' $dialog
    $null = Move-FocusTo $app.Id @('Copy Report', 'Copy report')
    Send-Chord $app.Id 'Enter'
    Observe-Clipboard { param($text) $text -cne 'before Desktop Setup report' }
    $null = Wait-For 'focus to return after closing Desktop Setup' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace
    }
    $report.actions.desktop_setup = @{ reported = $true; copied_report_redacted = $true; returned_focus = $true }

    Use-Help 'Open settings file location'
    $explorer = Wait-For 'File Explorer with settings.json selected' {
        foreach ($window in @($shell.Windows())) {
            try {
                $handle = [IntPtr][long]$window.HWND
                if ($handle -ne [ArcForgeDesktop]::GetForegroundWindow() -or
                    $window.Document.Folder.Self.Path -ne $settings) { continue }
                foreach ($item in @($window.Document.SelectedItems())) {
                    if ($item.Path -eq $settingsFile) { return $handle }
                }
            } catch [System.Runtime.InteropServices.COMException] { }
        }
    } 25
    Capture '03-reveal-settings' $explorer
    $report.actions.reveal_settings = @{ selected = 'settings.json'; foreground = $true }

    $helpUrl = "https://github.com/stokaro/arcforge/blob/$($build.source_commit)/docs/zip-browser.md"
    Observe-Web 'View help' '04-help' { param($address) $address.TrimEnd('/') -ceq $helpUrl }
    Observe-Document 'Release notes' '05-release-notes' 'docs/release-notes.md'
    Observe-Document 'License and notices' '06-license-and-notices' 'THIRD_PARTY_NOTICES.md'
    Observe-Web 'Report an issue' '07-report-an-issue' {
        param($address)
        if ($address -notmatch '^https://github\.com/stokaro/arcforge/issues/new\?body=(.+)$') { return $false }
        $body = [Uri]::UnescapeDataString($Matches[1])
        Assert-Redacted $body
        $body.Contains('What happened') -and $body.Contains('Steps to reproduce') -and $body.Contains('ArcForge')
    }

    if ((Get-FileHash -LiteralPath $archive).Hash -cne $sourceHash) { throw 'The Help commands changed the source ZIP.' }
    $report.fixture_unchanged = $true
    $report.status = 'passed'
    $report.Remove('stage')
} finally {
    if ($app -and -not $app.HasExited) {
        if ($report.status -eq 'failed') {
            $foreground = [ArcForgeDesktop]::GetForegroundWindow()
            $report.foreground = @{
                title = [ArcForgeDesktop]::Title($foreground)
                class = [ArcForgeDesktop]::ClassOf($foreground)
            }
            $report.popups = [ArcForgeDesktop]::Popups($app.Id)
            try { Capture 'failure' $foreground } catch { Write-Warning $_ }
        }
        $app.Kill()
        $app.WaitForExit()
    }
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
}
