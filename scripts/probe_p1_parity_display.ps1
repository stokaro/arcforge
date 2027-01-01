# Select a large display mode for the scaled replay, or restore the recorded one.
param(
    [Parameter(Mandatory)][ValidateSet('Select', 'Restore')][string]$Action,
    [Parameter(Mandatory)][string]$Report
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    ($env:GITHUB_REF_NAME -ne 'probe/p1-parity-replay' -and
        $env:GITHUB_WORKFLOW_REF -notmatch '/[.]github/workflows/(windows-type-scale|probe-windows-folders)[.]yml@')) {
    throw 'The display change requires a disposable GitHub-hosted desktop replay.'
}

Add-Type -Namespace ArcForge.ParityDisplay -Name Native -MemberDefinition @'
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

public static DisplayMode Current() {
    DisplayMode mode;
    if (!ReadMode(-1, out mode)) { throw new InvalidOperationException("The active display mode could not be read."); }
    return mode;
}

public static DisplayMode[] List() {
    var modes = new System.Collections.Generic.List<DisplayMode>();
    for (int i = 0; i < 512; i++) {
        DisplayMode mode;
        if (!ReadMode(i, out mode)) { break; }
        modes.Add(mode);
    }
    return modes.ToArray();
}

public static int Select(DisplayMode mode, bool testOnly) {
    return ChangeDisplaySettings(ref mode, testOnly ? 2u : 0u);
}
'@

function Wait-Mode([uint32]$Width, [uint32]$Height) {
    $deadline = [DateTime]::UtcNow.AddSeconds(10)
    do {
        $current = [ArcForge.ParityDisplay.Native]::Current()
        if ($current.Width -eq $Width -and $current.Height -eq $Height) { return $current }
        Start-Sleep -Milliseconds 150
    } while ([DateTime]::UtcNow -lt $deadline)
    return [ArcForge.ParityDisplay.Native]::Current()
}

if ($Action -eq 'Select') {
    $original = [ArcForge.ParityDisplay.Native]::Current()
    $state = [ordered]@{
        original_size = @($original.Width, $original.Height)
        available_sizes = @()
        attempts = @()
        selected_size = @($original.Width, $original.Height)
    }
    $candidates = @([ArcForge.ParityDisplay.Native]::List() | Where-Object {
        $_.BitsPerPel -eq 32 -and $_.Width -ge 1600 -and $_.Height -ge 1000
    } | Sort-Object -Property @{ Expression = { $_.Width * $_.Height } } -Descending)
    $state.available_sizes = @($candidates | ForEach-Object { "$($_.Width)x$($_.Height)" } | Select-Object -Unique)
    if ($env:VERIFY_200_SCALE -eq '1') {
        # The default 1080p mode only advertises scaling up to 175%.
        $candidates = @($candidates | Sort-Object -Property Height -Descending)
    }
    foreach ($candidate in $candidates) {
        $attempt = [ordered]@{ size = @($candidate.Width, $candidate.Height); test = [ArcForge.ParityDisplay.Native]::Select($candidate, $true) }
        $state.attempts += $attempt
        if ($attempt.test -ne 0) { continue }
        $attempt.apply = [ArcForge.ParityDisplay.Native]::Select($candidate, $false)
        if ($attempt.apply -ne 0) { continue }
        $current = Wait-Mode $candidate.Width $candidate.Height
        $state.selected_size = @($current.Width, $current.Height)
        if ($current.Width -eq $candidate.Width -and $current.Height -eq $candidate.Height) { break }
    }
    $state | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 -LiteralPath $Report
    $state | ConvertTo-Json -Depth 5
} else {
    $state = Get-Content -Raw -LiteralPath $Report | ConvertFrom-Json
    $current = [ArcForge.ParityDisplay.Native]::Current()
    $target = @($state.original_size)
    if ($current.Width -ne $target[0] -or $current.Height -ne $target[1]) {
        $match = @([ArcForge.ParityDisplay.Native]::List() | Where-Object {
            $_.BitsPerPel -eq 32 -and $_.Width -eq $target[0] -and $_.Height -eq $target[1]
        } | Select-Object -First 1)
        if ($match.Count -ne 1) { throw 'The original display mode is no longer advertised.' }
        $result = [ArcForge.ParityDisplay.Native]::Select($match[0], $false)
        $current = Wait-Mode $target[0] $target[1]
        $state | Add-Member -NotePropertyName restore_result -NotePropertyValue $result -Force
    }
    $state | Add-Member -NotePropertyName restored_size -NotePropertyValue @($current.Width, $current.Height) -Force
    $state | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 -LiteralPath $Report
    if ($current.Width -ne $target[0] -or $current.Height -ne $target[1]) { throw 'The original display mode was not restored.' }
}
