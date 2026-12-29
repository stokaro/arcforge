# Verify paged preview preparation with native input on an isolated Windows desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Fixtures,
    [Parameter(Mandatory)][string]$Output
)

if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive) {
    throw 'The preview replay requires a disposable interactive GitHub-hosted Windows desktop.'
}
. "$PSScriptRoot/windows_desktop_input.ps1"
$Application = [IO.Path]::GetFullPath($Application)
$Fixtures = [IO.Path]::GetFullPath($Fixtures)
$Output = [IO.Path]::GetFullPath($Output)
$null = New-Item -ItemType Directory -Path $Output
$button = [System.Windows.Automation.ControlType]::Button
$prepareLabel = 'Prepare Paged Preview'
$report = [ordered]@{
    status = 'failed'
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    cases = [ordered]@{}
}

function Get-ScratchCopies([string]$Scratch) {
    Get-ChildItem -LiteralPath $Scratch -Recurse -File -Filter 'preview' |
        Where-Object { $_.Name -ceq 'preview' }
}

function Focus-Window([IntPtr]$Window) {
    $null = Wait-For 'the expected window to take input' {
        if ([ArcForgeDesktop]::GetForegroundWindow() -eq $Window) { return $true }
        $null = [ArcForgeDesktop]::SetForegroundWindow($Window)
    } 6
}

function Get-ElementCenter($Element) {
    $bounds = $Element.Current.BoundingRectangle
    [int]($bounds.Left + $bounds.Width / 2), [int]($bounds.Top + $bounds.Height / 2)
}

function Click-Element([IntPtr]$Window, $Element) {
    if (-not (Test-Shown $Element) -or -not $Element.Current.IsEnabled) {
        throw 'The control does not accept a pointer click.'
    }
    $point = Get-ElementCenter $Element
    [ArcForgeDesktop]::ClickAt($Window, $point[0], $point[1])
}

function Save-Frame([IntPtr]$Window, [int]$AppId, [string]$Directory, [string]$Name) {
    [ArcForgeDesktop]::Capture($Window, $AppId, (Join-Path $Directory "$Name.png"))
}

function Wait-For-PrepareButton([IntPtr]$PreviewWindow) {
    Wait-For 'the explicit paged preparation button' { Find-Typed $PreviewWindow $prepareLabel $button }
}

function Test-Preview([ValidateSet('stop', 'switch', 'replace', 'gzip')][string]$Mode) {
    $case = [ordered]@{ status = 'failed'; frames = [ordered]@{} }
    $report.cases[$Mode] = $case
    $archiveName = if ($Mode -eq 'gzip') { 'Unknown.txt.gz' } else { 'Solid.7z' }
    $entry = if ($Mode -eq 'gzip') { 'Unknown.txt' } else { 'Preview.txt' }
    $expectedBytes = if ($Mode -eq 'gzip') { 192MB } else { 96MB }
    $title = "$entry $([char]0x2014) Preview"
    $directory = (New-Item -ItemType Directory -Path (Join-Path $Output $Mode)).FullName
    $homeDir = (New-Item -ItemType Directory -Path (Join-Path $directory 'settings')).FullName
    $scratch = (New-Item -ItemType Directory -Path (Join-Path $directory 'scratch')).FullName
    $archive = Join-Path $directory $archiveName
    Copy-Item -LiteralPath (Join-Path $Fixtures $archiveName) -Destination $archive
    $before = (Get-FileHash -LiteralPath $archive).Hash
    $replacement = Join-Path $directory 'Replacement.7z'
    if ($Mode -eq 'replace') { Copy-Item -LiteralPath $archive -Destination $replacement }
    [IO.File]::WriteAllText((Join-Path $homeDir 'settings.json'),
        '{"appearance":"light","window":{"width":890,"height":610}}')
    $applicationProcess = $null
    $workspace = [IntPtr]::Zero
    $preview = [IntPtr]::Zero

    try {
        $start = [Diagnostics.ProcessStartInfo]::new($Application)
        $start.UseShellExecute = $false
        $start.Environment['ARCFORGE_PORTABLE_HOME'] = $homeDir
        $start.Environment['TEMP'] = $scratch
        $start.Environment['TMP'] = $scratch
        $start.ArgumentList.Add($archive)
        $applicationProcess = [Diagnostics.Process]::Start($start)
        $appId = $applicationProcess.Id
        $workspace = Wait-For 'the opened archive workspace' {
            if ($applicationProcess.HasExited) { throw 'ArcForge exited during archive open.' }
            $window = [ArcForgeDesktop]::Find($appId, $archiveName, $false)
            if ($window -ne [IntPtr]::Zero -and (Find-Row $window $entry)) { $window }
        } 75
        $case.dpi = [ArcForgeDesktop]::GetDpiForWindow($workspace)
        [ArcForgeDesktop]::MoveIntoView($workspace)
        Focus-Window $workspace
        Click-Element $workspace (Find-Row $workspace $entry)
        $null = Wait-For 'the target row selection' { Test-Selected $workspace $entry }
        Send-Chord $appId 'Space'
        $preview = Wait-For 'the detached preview' {
            $window = [ArcForgeDesktop]::Find($appId, $title, $true)
            if ($window -ne [IntPtr]::Zero) { $window }
        }
        Focus-Window $preview
        $prepare = Wait-For-PrepareButton $preview
        if (@(Get-ScratchCopies $scratch).Count) { throw 'Opening the preview prepared a copy automatically.' }
        if ($Mode -eq 'gzip' -and -not (Find-Named $preview 'File size: Unknown')) {
            throw 'The preview did not report the unknown decoded gzip length.'
        }
        $case.frames.prepare = Save-Frame $preview $appId $directory '01-prepare'
        Click-Element $preview $prepare
        $observation = Wait-For 'provider progress or a completed unknown-length preview' {
            $copies = @(Get-ScratchCopies $scratch)
            if ($copies.Count -ne 1) { return }
            if ($Mode -eq 'gzip') {
                if ($copies[0].Length -eq 0) { return }
                $reading = @(Find-NamesContaining $preview 'Reading preview')
                if ($reading -match ' of ') { throw 'The preview presented a total for the unknown-length gzip.' }
                if ($reading.Count) { return @{ progress = $reading[0] } }
                if (Find-Named $preview 'Data verified') { return @{ progress = $null } }
            } else {
                $reading = @(Find-NamesContaining $preview 'Reaching the file' | Where-Object { $_ -like '* decoded' })
                if ($reading.Count) { return @{ progress = $reading[0] } }
            }
        } 15
        $case.progress = $observation.progress
        if ($case.progress) { $case.frames.progress = Save-Frame $preview $appId $directory '02-progress' }

        if ($Mode -ne 'gzip') {
            $copies = @(Get-ScratchCopies $scratch)
            if ($copies.Count -ne 1 -or $copies[0].Length -ne 0 -or
                -not (Find-NamesContaining $preview 'Reaching the file')) {
                throw 'The target had started writing before the action.'
            }
            $copyDirectory = $copies[0].DirectoryName
        }
        switch ($Mode) {
            'switch' {
                Focus-Window $workspace
                $earlier = Find-Row $workspace 'Earlier.txt'
                if (@(Get-ScratchCopies $scratch | Where-Object Length -eq 0).Count -ne 1) {
                    throw 'The target started writing before selecting the earlier row.'
                }
                Click-Element $workspace $earlier
                $null = Wait-For 'the earlier row selected and the obsolete preview removed' {
                    [ArcForgeDesktop]::Find($appId, $title, $true) -eq [IntPtr]::Zero -and
                        (Test-Selected $workspace 'Earlier.txt') -and -not [IO.Directory]::Exists($copyDirectory)
                }
                $case.frames.selected = Save-Frame $workspace $appId $directory '03-selection-changed'
            }
            'replace' {
                # Windows allows renaming a file held with delete sharing, but
                # MoveFileEx replacement rejects an open destination.
                [IO.File]::Move($archive, (Join-Path $directory 'Original.7z'))
                [IO.File]::Move($replacement, $archive)
                $null = Wait-For 'the stale preview closed and Reopen offered' {
                    $visible = [ArcForgeDesktop]::Find($appId, $title, $true)
                    if ($visible -ne [IntPtr]::Zero) {
                        if (Find-Named $visible 'Data verified') {
                            throw 'ArcForge published verified data after the archive was replaced.'
                        }
                    } else {
                        (Find-Typed $workspace 'Reopen' $button) -and -not [IO.Directory]::Exists($copyDirectory)
                    }
                } 90
                $case.frames.replaced = Save-Frame $workspace $appId $directory '03-source-replaced'
            }
            'stop' {
                $stop = Find-Typed $preview 'Stop' $button
                if (-not $stop) { throw 'The preparation did not expose Stop.' }
                $clock = [Diagnostics.Stopwatch]::StartNew()
                Click-Element $preview $stop
                $null = Wait-For 'Stop to cancel preparation and remove the private copy' {
                    (Find-Typed $preview $prepareLabel $button) -and
                        (Find-Named $workspace 'Preview canceled.') -and -not [IO.Directory]::Exists($copyDirectory)
                }
                $case.stop_cleanup_upper_bound_ms = $clock.ElapsedMilliseconds
                $case.frames.stopped = Save-Frame $preview $appId $directory '03-stopped'
                Click-Element $preview (Wait-For-PrepareButton $preview)
            }
        }
        if ($Mode -eq 'stop' -or $Mode -eq 'gzip') {
            $null = Wait-For 'the verified original-byte page' { Find-Named $preview 'Data verified' } 90
            $copies = @(Get-ScratchCopies $scratch)
            if ($copies.Count -ne 1 -or $copies[0].Length -ne $expectedBytes) {
                throw 'The verified copy has the wrong length.'
            }
            $copyDirectory = $copies[0].DirectoryName
            $prefix = [byte[]]::new(11)
            $sharing = [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete
            $reader = [IO.File]::Open($copies[0].FullName, 'Open', 'Read', $sharing)
            try { $reader.ReadExactly($prefix, 0, $prefix.Length) } finally { $reader.Dispose() }
            if ([Text.Encoding]::ASCII.GetString($prefix) -cne "Block 0000`n") {
                throw 'The verified copy has the wrong original byte prefix.'
            }
            $case.bytes = $copies[0].Length
            $case.frames.verified = Save-Frame $preview $appId $directory '04-verified'
            Send-Chord $appId 'Escape'
            $null = Wait-For 'the preview closed and the private copy removed' {
                [ArcForgeDesktop]::Find($appId, $title, $true) -eq [IntPtr]::Zero -and
                    -not [IO.Directory]::Exists($copyDirectory)
            }
        }
        if (@(Get-ScratchCopies $scratch).Count -or (Get-FileHash -LiteralPath $archive).Hash -cne $before) {
            throw 'A preview copy survived or the source bytes changed.'
        }
        $case.status = 'passed'
    } catch {
        $case.reason = $_.Exception.Message
        $case.scratch_bytes = @(Get-ScratchCopies $scratch | ForEach-Object Length)
        if ($applicationProcess -and -not $applicationProcess.HasExited) {
            $case.windows = [ArcForgeDesktop]::Describe($applicationProcess.Id)
            $visibleWindow = if ($preview -ne [IntPtr]::Zero -and
                [ArcForgeDesktop]::GetForegroundWindow() -eq $preview) { $preview } else { $workspace }
            if ($visibleWindow -ne [IntPtr]::Zero) {
                try { $case.frames.failed = Save-Frame $visibleWindow $applicationProcess.Id $directory 'failed' }
                catch { $case.capture_error = $_.Exception.Message }
            }
        }
        throw
    } finally {
        if ($applicationProcess) {
            if (-not $applicationProcess.HasExited) {
                $null = $applicationProcess.CloseMainWindow()
                if (-not $applicationProcess.WaitForExit(5000)) {
                    $case.forced_termination = $true
                    $applicationProcess.Kill()
                    $null = $applicationProcess.WaitForExit(5000)
                }
            }
            $applicationProcess.Dispose()
            if ($case.status -eq 'passed' -and $case.Contains('forced_termination')) {
                $case.status = 'failed'
                $case.reason = 'ArcForge did not close normally after the replay.'
                throw $case.reason
            }
        }
    }
}

try {
    $failures = @(foreach ($mode in @('stop', 'switch', 'replace', 'gzip')) {
        try { Test-Preview $mode }
        catch { "${mode}: $($_.Exception.Message)" }
    })
    if ($failures.Count) { throw ($failures -join [Environment]::NewLine) }
    $report.status = 'passed'
} finally {
    $report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
}
