$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REF_NAME -ne 'probe/workspace-acceptance-475-desktop') {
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
$reportPath = Join-Path $env:RUNNER_TEMP 'workspace-layout-display.json'
$capture = Join-Path $env:RUNNER_TEMP 'workspace-layout-windows'
$report = [ordered]@{
    source_commit = $env:GITHUB_SHA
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
    & (Get-Process -Id $PID).Path -NoProfile -NonInteractive -File ./scripts/probe_windows_workspace_475_desktop.ps1 `
        -Application $env:WORKSPACE_APP -Output $capture
    if ($LASTEXITCODE -ne 0) { throw 'The Windows workspace replay did not pass.' }
    $report.status = 'captured-native-workspace'
} finally {
    if ($modeChanged) {
        $report.restore_result = [ArcForge.WideOutline.Native]::SelectMode($original, $false)
    }
    $report | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8 -LiteralPath $reportPath
}
