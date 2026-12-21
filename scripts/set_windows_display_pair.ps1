# Arrange two monitors side by side on a disposable GitHub-hosted Windows runner
# and give each its own display scale.
#
# Test-only. The first (primary) monitor keeps the origin; the second is
# placed to its right with the top edges aligned. Each gets the requested
# resolution when Windows offers it, and its scale is set per monitor through
# the same display configuration call that Settings > System > Display uses.
param(
    [Parameter(Mandatory)][string]$Report,
    [switch]$SingleDisplay,
    [int]$PrimaryPercent = 100,
    [int]$SecondPercent = 150,
    [int]$Width = 1920,
    [int]$Height = 1080,
    # The second monitor's resolution; the first monitor's by default.
    [int]$SecondWidth = 0,
    [int]$SecondHeight = 0
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'The display layout is changed only on a disposable GitHub-hosted Windows runner.'
}

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class ArcForgeDisplayPair
{
    [StructLayout(LayoutKind.Sequential)] public struct Luid { public uint Low; public int High; }
    [StructLayout(LayoutKind.Sequential)] struct SourceInfo { public Luid Adapter; public uint Id; public uint ModeIndex; public uint Flags; }
    [StructLayout(LayoutKind.Sequential)] struct Rational { public uint Numerator, Denominator; }
    [StructLayout(LayoutKind.Sequential)]
    struct TargetInfo
    {
        public Luid Adapter; public uint Id; public uint ModeIndex; public uint Technology, Rotation, Scaling;
        public Rational Refresh; public uint ScanLine; public int Available; public uint Flags;
    }
    [StructLayout(LayoutKind.Sequential)] struct PathInfo { public SourceInfo Source; public TargetInfo Target; public uint Flags; }
    [StructLayout(LayoutKind.Sequential, Size = 64)] struct ModeInfo { public uint Type; public uint Id; public Luid Adapter; }
    [StructLayout(LayoutKind.Sequential)] struct Header { public int Type; public uint Size; public Luid Adapter; public uint Id; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct SourceName { public Header Header; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Device; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct TargetName
    {
        public Header Header; public uint Flags; public uint Technology; public ushort Manufacturer, Product; public uint Connector;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 64)] public string FriendlyName;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string DevicePath;
    }
    [StructLayout(LayoutKind.Sequential)] struct DpiGet { public Header Header; public int Minimum, Current, Maximum; }
    [StructLayout(LayoutKind.Sequential)] struct DpiSet { public Header Header; public int Relative; }

    [DllImport("user32.dll")] static extern int GetDisplayConfigBufferSizes(uint flags, out uint paths, out uint modes);
    [DllImport("user32.dll")] static extern int QueryDisplayConfig(uint flags, ref uint pathCount, [Out] PathInfo[] paths, ref uint modeCount, [Out] ModeInfo[] modes, IntPtr topology);
    [DllImport("user32.dll")] static extern int SetDisplayConfig(uint paths, IntPtr pathArray, uint modes, IntPtr modeArray, uint flags);
    [DllImport("user32.dll", EntryPoint = "DisplayConfigGetDeviceInfo")] static extern int GetSource(ref SourceName info);
    [DllImport("user32.dll", EntryPoint = "DisplayConfigGetDeviceInfo")] static extern int GetTarget(ref TargetName info);
    [DllImport("user32.dll", EntryPoint = "DisplayConfigGetDeviceInfo")] static extern int GetDpi(ref DpiGet info);
    [DllImport("user32.dll", EntryPoint = "DisplayConfigSetDeviceInfo")] static extern int SetDpi(ref DpiSet info);

    // The steps of Settings > Display > Scale, in percent.
    static readonly int[] Steps = { 100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500 };

    public class Path
    {
        public Luid Adapter; public uint SourceId; public string Device; public string Monitor; public string MonitorPath;
        public int RecommendedPercent; public int CurrentPercent; public int MaximumPercent;
    }

    public static int Extend() { return SetDisplayConfig(0, IntPtr.Zero, 0, IntPtr.Zero, 0x80 | 0x04); }

    public static Path[] Paths()
    {
        int status = GetDisplayConfigBufferSizes(2, out uint pathCount, out uint modeCount);
        if (status != 0) throw new Win32Exception(status, "GetDisplayConfigBufferSizes");
        var paths = new PathInfo[pathCount];
        var modes = new ModeInfo[modeCount];
        status = QueryDisplayConfig(2, ref pathCount, paths, ref modeCount, modes, IntPtr.Zero);
        if (status != 0) throw new Win32Exception(status, "QueryDisplayConfig");
        var result = new List<Path>();
        for (int i = 0; i < pathCount; i++)
        {
            var source = new SourceName { Header = new Header { Type = 1, Size = (uint)Marshal.SizeOf<SourceName>(),
                Adapter = paths[i].Source.Adapter, Id = paths[i].Source.Id } };
            if (GetSource(ref source) != 0) continue;
            var target = new TargetName { Header = new Header { Type = 2, Size = (uint)Marshal.SizeOf<TargetName>(),
                Adapter = paths[i].Target.Adapter, Id = paths[i].Target.Id } };
            GetTarget(ref target);
            var dpi = new DpiGet { Header = new Header { Type = -3, Size = (uint)Marshal.SizeOf<DpiGet>(),
                Adapter = paths[i].Source.Adapter, Id = paths[i].Source.Id } };
            int recommended = -1, current = -1, maximum = -1;
            if (GetDpi(ref dpi) == 0)
            {
                int index = Math.Abs(dpi.Minimum);
                recommended = Steps[Math.Min(index, Steps.Length - 1)];
                current = Steps[Math.Max(0, Math.Min(index + dpi.Current, Steps.Length - 1))];
                maximum = Steps[Math.Max(0, Math.Min(index + dpi.Maximum, Steps.Length - 1))];
            }
            result.Add(new Path { Adapter = paths[i].Source.Adapter, SourceId = paths[i].Source.Id, Device = source.Device,
                Monitor = target.FriendlyName, MonitorPath = target.DevicePath,
                RecommendedPercent = recommended, CurrentPercent = current, MaximumPercent = maximum });
        }
        return result.ToArray();
    }

    // Set the scale of one display source, relative to its recommended step.
    public static void SetPercent(Path path, int percent)
    {
        int target = Array.IndexOf(Steps, percent);
        int recommended = Array.IndexOf(Steps, path.RecommendedPercent);
        if (target < 0 || recommended < 0) throw new ArgumentException("Unsupported scale " + percent);
        var request = new DpiSet { Header = new Header { Type = -4, Size = (uint)Marshal.SizeOf<DpiSet>(),
            Adapter = path.Adapter, Id = path.SourceId }, Relative = target - recommended };
        int status = SetDpi(ref request);
        if (status != 0) throw new Win32Exception(status, "DisplayConfigSetDeviceInfo");
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct DisplayMode
    {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string DeviceName;
        public ushort SpecVersion, DriverVersion, Size, DriverExtra;
        public uint Fields;
        public int PositionX, PositionY;
        public uint DisplayOrientation, DisplayFixedOutput;
        public short Color, Duplex, YResolution, TTOption, Collate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string FormName;
        public ushort LogPixels;
        public uint BitsPerPel, Width, Height, DisplayFlags, DisplayFrequency;
        public uint ICMMethod, ICMIntent, MediaType, DitherType, Reserved1, Reserved2;
        public uint PanningWidth, PanningHeight;
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplaySettingsW(string device, int index, ref DisplayMode mode);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int ChangeDisplaySettingsExW(string device, ref DisplayMode mode, IntPtr window, uint flags, IntPtr parameter);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "ChangeDisplaySettingsExW")] static extern int ApplyDisplaySettings(string device, IntPtr mode, IntPtr window, uint flags, IntPtr parameter);

    public static DisplayMode[] Modes(string device)
    {
        var list = new List<DisplayMode>();
        for (int i = 0; i < 1024; i++)
        {
            var mode = new DisplayMode { Size = (ushort)Marshal.SizeOf<DisplayMode>() };
            if (!EnumDisplaySettingsW(device, i, ref mode)) break;
            list.Add(mode);
        }
        return list.ToArray();
    }

    public static DisplayMode Current(string device)
    {
        var mode = new DisplayMode { Size = (ushort)Marshal.SizeOf<DisplayMode>() };
        if (!EnumDisplaySettingsW(device, -1, ref mode)) throw new InvalidOperationException("No current mode for " + device);
        return mode;
    }

    // Stage a size and position for one device; Apply() makes all staged changes at once.
    public static int Stage(string device, uint width, uint height, int x, int y, bool primary)
    {
        var mode = Current(device);
        mode.Width = width; mode.Height = height; mode.PositionX = x; mode.PositionY = y;
        mode.Fields = 0x00080000 | 0x00100000 | 0x00000020;
        uint flags = 0x00000001 | 0x10000000 | (primary ? 0x00000010u : 0u);
        return ChangeDisplaySettingsExW(device, ref mode, IntPtr.Zero, flags, IntPtr.Zero);
    }

    public static int Apply() { return ApplyDisplaySettings(null, IntPtr.Zero, IntPtr.Zero, 0, IntPtr.Zero); }

    [StructLayout(LayoutKind.Sequential)] struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct MonitorInfo { public uint Size; public Rect Monitor, Work; public uint Flags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Device; }
    delegate bool MonitorVisitor(IntPtr monitor, IntPtr dc, ref Rect bounds, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumDisplayMonitors(IntPtr dc, IntPtr clip, MonitorVisitor visitor, IntPtr data);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool GetMonitorInfoW(IntPtr monitor, ref MonitorInfo info);
    [DllImport("shcore.dll")] static extern int GetDpiForMonitor(IntPtr monitor, int type, out uint x, out uint y);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);

    // Each monitor in physical pixels with its effective DPI, as a
    // per-monitor aware application sees them.
    public static List<Dictionary<string, object>> Monitors()
    {
        IntPtr previous = SetThreadDpiAwarenessContext(new IntPtr(-4));
        var list = new List<Dictionary<string, object>>();
        try
        {
            EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, (IntPtr monitor, IntPtr dc, ref Rect bounds, IntPtr data) => {
                var info = new MonitorInfo { Size = (uint)Marshal.SizeOf<MonitorInfo>() };
                GetMonitorInfoW(monitor, ref info);
                GetDpiForMonitor(monitor, 0, out uint dpi, out uint _);
                list.Add(new Dictionary<string, object> {
                    ["device"] = info.Device, ["primary"] = (info.Flags & 1) != 0, ["dpi"] = (int)dpi,
                    ["bounds"] = new[] { info.Monitor.Left, info.Monitor.Top, info.Monitor.Right - info.Monitor.Left, info.Monitor.Bottom - info.Monitor.Top },
                    ["work_area"] = new[] { info.Work.Left, info.Work.Top, info.Work.Right - info.Work.Left, info.Work.Bottom - info.Work.Top },
                });
                return true;
            }, IntPtr.Zero);
        }
        finally { if (previous != IntPtr.Zero) SetThreadDpiAwarenessContext(previous); }
        return list;
    }
}
'@

function Describe-Paths {
    @([ArcForgeDisplayPair]::Paths() | ForEach-Object {
        [ordered]@{ device = $_.Device; monitor = $_.Monitor; monitor_path = $_.MonitorPath
            recommended_percent = $_.RecommendedPercent; current_percent = $_.CurrentPercent; maximum_percent = $_.MaximumPercent }
    })
}

if (-not $SecondWidth) { $SecondWidth = $Width }
if (-not $SecondHeight) { $SecondHeight = $Height }

function Pick-Mode([string]$Device, [int]$Width, [int]$Height) {
    $modes = @([ArcForgeDisplayPair]::Modes($Device) | Where-Object { $_.BitsPerPel -eq 32 })
    $exact = @($modes | Where-Object { $_.Width -eq $Width -and $_.Height -eq $Height })
    if ($exact.Count) { return @($Width, $Height) }
    # The largest mode that is not larger than requested.
    $smaller = @($modes | Where-Object { $_.Width -le $Width -and $_.Height -le $Height } |
        Sort-Object -Property @{ Expression = { $_.Width * $_.Height } } -Descending)
    if ($smaller.Count) { return @([int]$smaller[0].Width, [int]$smaller[0].Height) }
    throw "$Device offers no mode up to $Width x $Height."
}

if ($SingleDisplay) {
    $monitors = @([ArcForgeDisplayPair]::Monitors())
    $primary = @($monitors | Where-Object { $_['primary'] })[0]['device']
    $size = Pick-Mode $primary $Width $Height
    $change=[ArcForgeDisplayPair]::Stage($primary, $size[0], $size[1], 0, 0, $true)
    $applied=[ArcForgeDisplayPair]::Apply()
    Start-Sleep -Seconds 2
    $paths = @([ArcForgeDisplayPair]::Paths() | Where-Object { $_.Device -eq $primary })
    if ($paths.Count -ne 1) { throw 'Expected the active primary screen' }
    $p=$paths[0]
    Write-Host "Primary mode $($size -join 'x') ($change, $applied), $($p.CurrentPercent)% up to $($p.MaximumPercent)%"
    if ($p.MaximumPercent -ge $PrimaryPercent) {
        [ArcForgeDisplayPair]::SetPercent($p, $PrimaryPercent)
        Start-Sleep -Seconds 3
    }
    Describe-Paths | Select-Object recommended_percent,current_percent,maximum_percent | ConvertTo-Json | Set-Content $Report
    Get-Content $Report
    return
}

$state = [ordered]@{
    status = 'started'
    requested = [ordered]@{ primary_percent = $PrimaryPercent; second_percent = $SecondPercent; size = @($Width, $Height); second_size = @($SecondWidth, $SecondHeight) }
    before = [ordered]@{ paths = Describe-Paths; monitors = [ArcForgeDisplayPair]::Monitors() }
}
try {
    $state.extend_result = [ArcForgeDisplayPair]::Extend()
    Start-Sleep -Seconds 2
    $monitors = @([ArcForgeDisplayPair]::Monitors())
    if ($monitors.Count -lt 2) { throw 'Windows shows fewer than two monitors after extending the desktop.' }
    $primary = @($monitors | Where-Object { $_['primary'] })[0]['device']
    $second = @($monitors | Where-Object { -not $_['primary'] })[0]['device']
    $state.devices = [ordered]@{ primary = $primary; second = $second }
    $state.modes = [ordered]@{
        primary = @([ArcForgeDisplayPair]::Modes($primary) | ForEach-Object { "$($_.Width)x$($_.Height)" } | Select-Object -Unique)
        second = @([ArcForgeDisplayPair]::Modes($second) | ForEach-Object { "$($_.Width)x$($_.Height)" } | Select-Object -Unique)
    }
    $primarySize = Pick-Mode $primary $Width $Height
    $secondSize = Pick-Mode $second $SecondWidth $SecondHeight
    $state.stage = [ordered]@{
        primary = [ArcForgeDisplayPair]::Stage($primary, $primarySize[0], $primarySize[1], 0, 0, $true)
        second = [ArcForgeDisplayPair]::Stage($second, $secondSize[0], $secondSize[1], $primarySize[0], 0, $false)
    }
    $state.apply = [ArcForgeDisplayPair]::Apply()
    Start-Sleep -Seconds 2

    $paths = @([ArcForgeDisplayPair]::Paths())
    foreach ($entry in @(@($primary, $PrimaryPercent), @($second, $SecondPercent))) {
        $path = @($paths | Where-Object { $_.Device -eq $entry[0] })
        if ($path.Count -ne 1) { throw "No single display path for $($entry[0])." }
        [ArcForgeDisplayPair]::SetPercent($path[0], $entry[1])
    }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 500
        $monitors = @([ArcForgeDisplayPair]::Monitors())
        $first = @($monitors | Where-Object { $_['device'] -eq $primary })[0]
        $other = @($monitors | Where-Object { $_['device'] -eq $second })[0]
        $ready = $first['dpi'] -eq [int](96 * $PrimaryPercent / 100) -and $other['dpi'] -eq [int](96 * $SecondPercent / 100) -and
            $other['bounds'][0] -eq $first['bounds'][2] -and $other['bounds'][1] -eq 0
    } while (-not $ready -and $clock.Elapsed.TotalSeconds -lt 20)
    $state.after = [ordered]@{ paths = Describe-Paths; monitors = $monitors }
    if (-not $ready) { throw 'Windows did not apply the requested layout and scales.' }
    $state.status = 'arranged'
} catch {
    $state.status = 'failed'
    $state.reason = $_.Exception.Message
    throw
} finally {
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $Report))
    $state | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Report -Encoding utf8
}
