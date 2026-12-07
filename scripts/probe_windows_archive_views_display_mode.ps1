# Display-mode interop adapted from ArcForge's isolated Windows typography probe.
param(
    [Parameter(Mandatory)][string]$Report,
    [switch]$Restore
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive -or $env:GITHUB_REF_NAME -ne 'probe/windows-list-icon-size-473') {
    throw 'Changing display modes is restricted to this disposable hosted replay.'
}

Add-Type -Namespace ArcForge.ArchiveViewProbe -Name Native -MemberDefinition @'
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

$native = [ArcForge.ArchiveViewProbe.Native]
$current = $native::ReadCurrentMode()
if ($Restore) {
    $record = Get-Content -LiteralPath $Report -Raw | ConvertFrom-Json
    $desired = $record.original
    $output = Join-Path (Split-Path -Parent $Report) 'display-mode-restored.json'
} else {
    $desired = $null
    $output = $Report
}

function Mode-Record($Mode) {
    @{
        width = $Mode.Width
        height = $Mode.Height
        bits_per_pixel = $Mode.BitsPerPel
        refresh_hz = $Mode.DisplayFrequency
    }
}

$result = [ordered]@{
    status = 'failed'
    original = Mode-Record $current
    active = $null
}
try {
    if ($Restore) {
        $matches = {
            $_.Width -eq $desired.width -and $_.Height -eq $desired.height -and
                $_.BitsPerPel -eq $desired.bits_per_pixel -and $_.DisplayFrequency -eq $desired.refresh_hz
        }
    } else {
        # The compact 900 by 620 point workspace needs room for its
        # 1125 by 775 pixel client, title bar, and caption controls.
        $matches = { $_.Width -ge 1200 -and $_.Height -ge 850 -and $_.BitsPerPel -eq 32 }
    }
    if (-not (@($current | Where-Object $matches).Count)) {
        $options = @($native::ListModes() | Where-Object $matches |
            Sort-Object -Property Width, Height, DisplayFrequency)
        $selected = $null
        foreach ($mode in $options) {
            if ($native::SelectMode($mode, $true) -eq 0) { $selected = $mode; break }
        }
        if ($null -eq $selected -or $native::SelectMode($selected, $false) -ne 0) {
            throw 'The requested display mode is unavailable.'
        }
    }
    $actual = $native::ReadCurrentMode()
    $result.active = Mode-Record $actual
    if (-not (@($actual | Where-Object $matches).Count)) {
        throw 'The desktop did not apply the requested display mode.'
    }
    $result.status = if ($Restore) { 'restored' } else { 'prepared' }
} finally {
    $result | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $output -Encoding UTF8
}
