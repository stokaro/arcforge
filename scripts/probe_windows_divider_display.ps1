$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REF_NAME -ne 'probe/windows-arm64-fractional-divider-478') {
    throw 'The display change is restricted to this isolated capture job.'
}

Add-Type -Namespace ArcForge.WideOutline -Name Native -MemberDefinition @'
[StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
public struct DisplayMode {
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
    public string DeviceName;
    public ushort SpecVersion, DriverVersion, Size, DriverExtra;
    public uint Fields;
    public int PositionX, PositionY;
    public uint DisplayOrientation, DisplayFixedOutput;
    public short Color, Duplex, YResolution, TTOption, Collate;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
    public string FormName;
    public ushort LogPixels;
    public uint BitsPerPel, Width, Height, DisplayFlags, DisplayFrequency;
    public uint ICMMethod, ICMIntent, MediaType, DitherType, Reserved1, Reserved2;
    public uint PanningWidth, PanningHeight;
}

[DllImport("user32.dll", CharSet = CharSet.Unicode)]
private static extern bool EnumDisplaySettings(string device, int index, ref DisplayMode mode);
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
private static extern int ChangeDisplaySettings(ref DisplayMode mode, uint flags);

private static bool ReadMode(int index, out DisplayMode mode) {
    mode = new DisplayMode();
    mode.Size = checked((ushort)Marshal.SizeOf(typeof(DisplayMode)));
    return EnumDisplaySettings(null, index, ref mode);
}

public static DisplayMode ReadCurrentMode() {
    DisplayMode mode;
    if (!ReadMode(-1, out mode)) {
        throw new InvalidOperationException("The active display mode could not be read.");
    }
    return mode;
}

public static DisplayMode[] ListModes() {
    var modes = new System.Collections.Generic.List<DisplayMode>();
    for (int i = 0; i < 512; i++) {
        DisplayMode mode;
        if (!ReadMode(i, out mode)) { break; }
        modes.Add(mode);
    }
    return modes.ToArray();
}

// A zero application flag changes only the current screen, without saving a setting.
public static int SelectMode(DisplayMode mode, bool testOnly) {
    return ChangeDisplaySettings(ref mode, testOnly ? 2u : 0u);
}
'@

$original = [ArcForge.WideOutline.Native]::ReadCurrentMode()
$reportPath = Join-Path $env:RUNNER_TEMP 'divider-125-display.json'
$capture = Join-Path $env:RUNNER_TEMP 'divider-125-windows'
$report = [ordered]@{
    source_commit = $env:SOURCE
    original_size = @($original.Width, $original.Height)
    observed_size = @($original.Width, $original.Height)
    attempts = @()
    status = 'unverified'
}
$modeChanged = $false
try {
    if ($original.Width -lt 1680 -or $original.Height -lt 1000) {
        $candidates = @([ArcForge.WideOutline.Native]::ListModes() | Where-Object {
            $_.BitsPerPel -eq 32 -and $_.Width -ge 1600 -and $_.Width -le 1920 -and
                $_.Height -ge 1000 -and $_.Height -le 1200
        } | Sort-Object -Property Width, Height -Descending)
        $report.available_sizes = @($candidates | ForEach-Object { "$( $_.Width )x$( $_.Height )" } | Select-Object -Unique)
        foreach ($candidate in $candidates) {
            $attempt = [ordered]@{
                size = @($candidate.Width, $candidate.Height)
                test = [ArcForge.WideOutline.Native]::SelectMode($candidate, $true)
            }
            $report.attempts += $attempt
            if ($attempt.test -ne 0) { continue }
            $attempt.apply = [ArcForge.WideOutline.Native]::SelectMode($candidate, $false)
            if ($attempt.apply -ne 0) { continue }
            $modeChanged = $true
            $deadline = [DateTime]::UtcNow.AddSeconds(10)
            do {
                $current = [ArcForge.WideOutline.Native]::ReadCurrentMode()
                $report.observed_size = @($current.Width, $current.Height)
                if ($current.Width -eq $candidate.Width -and $current.Height -eq $candidate.Height) { break }
                Start-Sleep -Milliseconds 150
            } while ([DateTime]::UtcNow -lt $deadline)
            if ($current.Width -ge 1600 -and $current.Height -ge 1000) { break }
        }
    }
    if ($report.observed_size[0] -lt 1440 -or $report.observed_size[1] -lt 900) {
        throw 'No advertised display mode provided enough desktop space for the native window.'
    }
    $failures = @()
    foreach ($appearance in @('light', 'dark')) {
        $env:ARCFORGE_PROBE_APPEARANCE = $appearance
        $output = Join-Path $capture $appearance
        & (Get-Process -Id $PID).Path -NoProfile -NonInteractive -File ./scripts/run_windows_native_desktop.ps1 `
            -Check HeldDivider -Output $output
        if ($LASTEXITCODE -ne 0) {
            $failures += $appearance
            continue
        }
        $log = Get-Content -LiteralPath (Join-Path $output 'capture-desktop.log') -Raw
        $proof = Get-Content -LiteralPath (Join-Path $output 'divider.json') -Raw | ConvertFrom-Json
        if ($log -notmatch 'on the active test desktop' -or
            $log -notmatch 'Original desktop restored. Capture exit code: 0' -or
            $proof.source_commit -ne $env:SOURCE -or $proof.harness_commit -ne $env:GITHUB_SHA -or
            $proof.status -ne 'captured' -or $proof.appearance -ne $appearance -or
            $proof.dpi -ne 120 -or $proof.divider_resize.Count -ne 13) {
            $failures += $appearance
            continue
        }
        $stages = @{}
        foreach ($step in $proof.divider_resize) { $stages[$step.Action] = $step }
        foreach ($pane in @('files', 'inspector')) {
            $index = [int]($pane -eq 'inspector')
            $startWidth = $stages.initial.PaneWidths[$index]
            $other = $stages.initial.PaneWidths[1 - $index]
            foreach ($state in @('narrow-while-held', 'closed-while-held', 'reversed-while-held',
                                  'closed-again-while-held', 'released', 'restored')) {
                $step = $stages["$pane-$state"]
                $width = $step.PaneWidths[$index]
                if ($step.PaneWidths[1 - $index] -ne $other -or
                    ($state.EndsWith('while-held') -and $step.Pointer.Count -ne 2) -or
                    ($state -in @('closed-while-held', 'closed-again-while-held', 'released') -and $width -ne 0) -or
                    ($state -in @('narrow-while-held', 'reversed-while-held') -and ($width -le 0 -or $width -ge $startWidth)) -or
                    ($state -eq 'restored' -and [Math]::Abs($width - $startWidth) -gt 3)) {
                    throw "Unexpected divider state for $pane during $state in $appearance appearance."
                }
            }
        }
        Write-Output "Both held divider gestures passed in $appearance appearance at 120 DPI."
    }
    if ($failures.Count -gt 0) { throw "The native 120 DPI replay failed in $($failures -join ', ')." }
    $report.status = 'captured-held-divider'
} finally {
    if ($modeChanged) {
        $report.restore_result = [ArcForge.WideOutline.Native]::SelectMode($original, $false)
    }
    $restored = [ArcForge.WideOutline.Native]::ReadCurrentMode()
    $report.restored_size = @($restored.Width, $restored.Height)
    $report | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8 -LiteralPath $reportPath
    if ($restored.Width -ne $original.Width -or $restored.Height -ne $original.Height) {
        throw 'The original display mode was not restored.'
    }
}
