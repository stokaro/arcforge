param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][string]$Desktop
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REF_NAME -ne 'probe/windows-open-with-live-scale') {
    throw 'The handoff replay requires the isolated hosted Windows desktop.'
}
[ArcForgeCaptureDesktop]::Verify($Desktop)

Add-Type -AssemblyName System.Windows.Forms, UIAutomationClient, UIAutomationTypes, WindowsBase
Add-Type -Namespace ArcForge.HandoffProbe -Name Native -MemberDefinition @'
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
[DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
[DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
[DllImport("user32.dll")] private static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] private static extern IntPtr WindowFromPoint(Point point);
[DllImport("user32.dll")] private static extern IntPtr GetAncestor(IntPtr window, uint flags);
[DllImport("user32.dll")] private static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);

[StructLayout(LayoutKind.Sequential)] private struct Point {
    public int X, Y;
}

public static void Click(IntPtr window, int x, int y, bool right) {
    var point = new Point { X = x, Y = y };
    if (GetForegroundWindow() != window || !SetCursorPos(x, y) ||
        GetAncestor(WindowFromPoint(point), 2) != window)
        throw new InvalidOperationException("The selected archive row is obscured or not in the owner window.");
    mouse_event(right ? 8u : 2u, 0, 0, 0, UIntPtr.Zero);
    mouse_event(right ? 16u : 4u, 0, 0, 0, UIntPtr.Zero);
}
'@

$native = [ArcForge.HandoffProbe.Native]
$uia = [Windows.Automation.AutomationElement]
$descendants = [Windows.Automation.TreeScope]::Descendants

function Wait-For([string]$Description, [scriptblock]$Query, [int]$Seconds = 20) {
    $deadline = [DateTime]::UtcNow.AddSeconds($Seconds)
    do {
        try {
            $result = & $Query
            if ($result) { return $result }
        } catch [Windows.Automation.ElementNotAvailableException] { }
        Start-Sleep -Milliseconds 125
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "Timed out waiting for $Description."
}

function Find-Name($Root, [string]$Name) {
    $condition = [Windows.Automation.PropertyCondition]::new($uia::NameProperty, $Name)
    $Root.FindFirst($descendants, $condition)
}

function Click-Row($row, [bool]$right) {
    $rect = $row.Current.BoundingRectangle
    if ($row.Current.IsOffscreen -or $rect.IsEmpty -or $rect.Width -lt 2 -or $rect.Height -lt 2) {
        throw 'The archive row is outside the visible table.'
    }
    $native::Click($window, [int]($rect.Left + $rect.Width / 2),
        [int]($rect.Top + $rect.Height / 2), $right)
}

function Normalize-Text([string]$Text) {
    $Text.Replace("`r`n", "`n").Replace("`r", "`n").TrimEnd("`n")
}

function Confirm-Handoff([string]$Scene, [string]$Name, [string]$ExpectedText, [int]$ExpectedDpi, [bool]$LongPath) {
    $case = [ordered]@{
        scene = $Scene
        window_id = $window.ToInt64()
        app_process_id = $appProcess.Id
        dpi = $native::GetDpiForWindow($window)
        result = 'started'
    }
    $report.cases += $case
    if ($case.dpi -ne $ExpectedDpi) { throw "ArcForge reported $($case.dpi) DPI instead of $ExpectedDpi." }
    if (Get-Process -Name Notepad -ErrorAction SilentlyContinue) { throw 'The isolated runner already has Notepad running.' }
    [void]$native::SetForegroundWindow($window)
    $row = Wait-For "$Name in the archive table" { Find-Name $root $Name }
    Click-Row $row $true

    $menuReport = Join-Path $Output "$Scene-menu.json"
    & ([Environment]::ProcessPath) -NoProfile -NonInteractive -File (Join-Path $PSScriptRoot 'probe_windows_capture_open_with.ps1') `
        -AppProcessId $appProcess.Id -Output (Join-Path $Output "$Scene-parent.png") `
        -OpenWithOutput (Join-Path $Output "$Scene-submenu.png") -VerifyNotepadHandoff > $menuReport
    if ($LASTEXITCODE -ne 0) { throw 'The native popup observer did not complete.' }

    $menu = Get-Content -Raw -LiteralPath $menuReport | ConvertFrom-Json
    $submenu = $menu.open_with
    if ($submenu.status -ne 'captured' -or $submenu.capture_mode -ne 'desktop-copy' -or
        $submenu.occlusion_check -ne 'verified-nine-points' -or $submenu.input -ne 'pointer-hover' -or
        $submenu.process_id -ne $appProcess.Id -or $submenu.dpi -ne $ExpectedDpi -or
        'Notepad' -notin $submenu.bitmap_items) {
        throw 'The native Notepad bitmap and unoccluded submenu did not match the application and scale.'
    }
    $case.native_bitmap = $true

    $copy = @(Get-ChildItem -LiteralPath $probeTemp -Filter $Name -Recurse -File)
    if ($copy.Count -eq 1) {
        $case.copy_path_chars = $copy[0].FullName.Length
        $case.member_bytes_match = (Get-FileHash -LiteralPath $copy[0].FullName).Hash -eq
            [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($ExpectedText)))
    }
    $handoff = $submenu.notepad_handoff
    if (-not $handoff.pointer_click -or $handoff.process_id -le 0 -or $handoff.process_id -eq $appProcess.Id -or
        $handoff.window_id -le 0 -or $handoff.reader -notin @('UI Automation TextPattern', 'UI Automation ValuePattern')) {
        $errorLabel = $root.FindAll($descendants, [Windows.Automation.Condition]::TrueCondition) |
            ForEach-Object { $_.Current.Name } |
            Where-Object { $_ -match '(?i)could not be found|could not be handed over|application did not start|temporary copy cannot' } |
            Select-Object -First 1
        throw "The selected Notepad handler did not expose its document. ArcForge status: $errorLabel"
    }
    $case.editor_text_matches = (Normalize-Text $handoff.editor_text) -ceq (Normalize-Text $ExpectedText)
    if ($copy.Count -eq 1) {
        # The PowerShell FileSystem stream provider can fail on long paths.
        # Read the NTFS stream through the filesystem's verbatim path instead.
        $streamPath = '\\?\' + $copy[0].FullName + ':Zone.Identifier'
        $case.zone_matches = [IO.File]::ReadAllText($streamPath, [Text.Encoding]::UTF8) -ceq $zone
    }
    if ($copy.Count -ne 1 -or -not $case.member_bytes_match -or -not $case.zone_matches -or -not $case.editor_text_matches) {
        throw 'The Notepad document, temporary file, and download mark did not match the synthetic ZIP.'
    }
    if (($case.copy_path_chars -gt 259) -ne $LongPath) {
        throw "The temporary file did not cross the intended path threshold ($($case.copy_path_chars) characters)."
    }
    $case.result = 'passed'
    $editor = Get-Process -Id $handoff.process_id
    if (-not $editor.CloseMainWindow() -or -not $editor.WaitForExit(15000)) { throw 'Notepad did not close normally.' }
}

$report = [ordered]@{
    result = 'started'
    product_commit = $env:ARCFORGE_PROBE_SOURCE
    os = (Get-CimInstance Win32_OperatingSystem).Caption
    build = [Environment]::OSVersion.Version.ToString()
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    cases = @()
}
$appProcess = $null
$previousDpi = $native::SetThreadDpiAwarenessContext([IntPtr](-4))
try {
    if ($previousDpi -eq [IntPtr]::Zero) { throw 'Per-monitor DPI mode unavailable.' }
    $probeTemp = Join-Path $Output 'temporary'
    $portable = Join-Path $Output 'settings'
    foreach ($directory in @($probeTemp, $portable)) {
        New-Item -ItemType Directory -Path $directory | Out-Null
    }
    Set-Content -LiteralPath (Join-Path $portable 'settings.json') -Value '{"appearance":"light"}' -Encoding utf8

    $fixture = Join-Path $Output 'open-with-fixture.zip'
    $folder = 'Nested úložiště ' + ('x' * 145)
    $guide = "ArcForge workspace guide`nShort path edition.`n"
    $longGuide = "ArcForge workspace guide`nExtended Unicode path edition.`n"
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::Open($fixture, [IO.Compression.ZipArchiveMode]::Create)
    try {
        $members = [ordered]@{'Guide.txt' = $guide; "$folder/Guide-Long.txt" = $longGuide}
        foreach ($member in $members.GetEnumerator()) {
            $stream = $archive.CreateEntry($member.Key).Open()
            try { $stream.Write([Text.Encoding]::UTF8.GetBytes($member.Value)) }
            finally { $stream.Dispose() }
        }
    } finally { $archive.Dispose() }
    $zone = "[ZoneTransfer]`r`nZoneId=3`r`n"
    Set-Content -LiteralPath $fixture -Stream Zone.Identifier -Value $zone -NoNewline -Encoding utf8
    $sourceHash = (Get-FileHash -LiteralPath $fixture).Hash
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.ArgumentList.Add($fixture)
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $portable
    $start.Environment['TMP'] = $probeTemp
    $start.Environment['TEMP'] = $probeTemp
    $appProcess = [Diagnostics.Process]::Start($start)
    $window = Wait-For 'opened ArcForge archive window' {
        $appProcess.Refresh()
        if ($appProcess.HasExited) { throw "ArcForge exited with code $($appProcess.ExitCode)." }
        if ($appProcess.MainWindowHandle -ne 0 -and $appProcess.MainWindowTitle -like 'open-with-fixture.zip*') {
            $appProcess.MainWindowHandle
        }
    } 40
    $root = $uia::FromHandle($window)
    [void]$native::ShowWindow($window, 3)
    Confirm-Handoff '01-dpi-96' 'Guide.txt' $guide 96 $false

    Set-Content -LiteralPath (Join-Path $Output 'scale-requested') -Value 'ready'
    $null = Wait-For 'return to the test desktop at 120 DPI' {
        if ((Test-Path -LiteralPath (Join-Path $Output 'scale-applied')) -and $native::GetDpiForWindow($window) -eq 120) {
            [ArcForgeCaptureDesktop]::Verify($Desktop)
            $true
        }
    } 65
    $appProcess.Refresh()
    if ($appProcess.MainWindowHandle -ne $window) { throw 'The original ArcForge window did not survive the scale change.' }
    $report.same_window_at_120 = $true
    [void]$native::SetForegroundWindow($window)
    $folderRow = Wait-For 'the long archive-folder row' { Find-Name $root $folder }
    Click-Row $folderRow $false
    [Windows.Forms.SendKeys]::SendWait('{RIGHT}')
    Confirm-Handoff '02-dpi-120-long' 'Guide-Long.txt' $longGuide 120 $true

    $report.fixture_unchanged = (Get-FileHash -LiteralPath $fixture).Hash -eq $sourceHash -and
        (Get-Content -LiteralPath $fixture -Stream Zone.Identifier -Raw) -ceq $zone
    if (-not $report.fixture_unchanged) { throw 'The ZIP bytes or its download mark changed.' }
    if (-not $appProcess.CloseMainWindow() -or -not $appProcess.WaitForExit(15000)) {
        throw 'The ArcForge window did not exit normally.'
    }
    $report.temporary_files_removed = @(Get-ChildItem -LiteralPath $probeTemp -Filter 'Guide*.txt' -Recurse -File).Count -eq 0
    if (-not $report.temporary_files_removed) { throw 'The two temporary copies remained after normal exit.' }
    $report.result = 'passed'
} catch {
    $report.failure = $_.Exception.Message
    throw
} finally {
    $report | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Output 'replay.json') -Encoding utf8
    if ($appProcess -and -not $appProcess.HasExited) { Stop-Process -Id $appProcess.Id }
    if ($previousDpi -ne [IntPtr]::Zero) { [void]$native::SetThreadDpiAwarenessContext($previousDpi) }
}
