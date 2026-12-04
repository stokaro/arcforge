param([Parameter(Mandatory)][string]$Report)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive -or
    $env:GITHUB_REF_NAME -ne 'probe/windows-type-scale') {
    throw 'The scale probe is restricted to the disposable GitHub-hosted probe branch.'
}

Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
Add-Type -Namespace ArcForge.DpiProbe -Name Native -MemberDefinition @'
[DllImport("user32.dll")]
public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
[DllImport("user32.dll")]
public static extern uint GetDpiForWindow(IntPtr window);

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

function Get-NativeDpi {
    $previous = [ArcForge.DpiProbe.Native]::SetThreadDpiAwarenessContext([IntPtr](-4))
    if ($previous -eq [IntPtr]::Zero) { throw 'Per-monitor v2 context is unavailable.' }
    try {
        $form = [Windows.Forms.Form]::new()
        try {
            $form.StartPosition = 'Manual'
            $form.Location = [Drawing.Point]::new(32, 32)
            [ArcForge.DpiProbe.Native]::GetDpiForWindow($form.Handle)
        } finally {
            $form.Dispose()
        }
    } finally {
        [void][ArcForge.DpiProbe.Native]::SetThreadDpiAwarenessContext($previous)
    }
}

function Get-SettingsWindow {
    $process = Get-Process -Name SystemSettings -ErrorAction SilentlyContinue |
        Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
    if ($process) { return [Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle) }
    # Some Settings releases put the native frame in ApplicationFrameHost.
    $root = [Windows.Automation.AutomationElement]::RootElement
    $name = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, 'Settings')
    foreach ($candidate in $root.FindAll([Windows.Automation.TreeScope]::Children, $name)) {
        $provider = Get-Process -Id $candidate.Current.ProcessId -ErrorAction SilentlyContinue
        if ($provider -and $provider.ProcessName -in 'ApplicationFrameHost', 'SystemSettings') { return $candidate }
    }
}

function Get-Controls($parent, $kind) {
    $condition = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::ControlTypeProperty, $kind)
    $parent.FindAll([Windows.Automation.TreeScope]::Descendants, $condition)
}

function Get-ComboItems($combo) {
    $combo.GetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern).Expand()
    $deadline = [DateTime]::UtcNow.AddSeconds(6)
    do {
        $items = @(Get-Controls $combo ([Windows.Automation.ControlType]::ListItem))
        if ($items.Count -gt 0) { return $items }
        Start-Sleep -Milliseconds 200
    } while ([DateTime]::UtcNow -lt $deadline)
}

function Test-SettingsDisplayMode($window, $mode) {
    $controls = @(Get-Controls $window ([Windows.Automation.ControlType]::ComboBox) |
        Where-Object { $_.Current.Name -eq 'Display resolution' })
    if ($controls.Count -ne 1) { return $false }
    $control = $controls[0]
    $items = @(Get-ComboItems $control)
    try {
        $pattern = '^\s*{0}\s*[x\u00d7]\s*{1}\s*(?:\(Recommended\))?\s*$' -f $mode.Width, $mode.Height
        foreach ($item in $items) {
            $selection = $null
            if ($item.Current.Name -match $pattern -and
                $item.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern, [ref]$selection) -and
                $selection.Current.IsSelected) {
                return $true
            }
        }
        return $false
    } finally {
        $control.GetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern).Collapse()
    }
}

function Get-ScaleControl($window) {
    $controls = @(Get-Controls $window ([Windows.Automation.ControlType]::ComboBox) |
        Where-Object {
            $_.Current.AutomationId -match 'display.*scale|scale.*display|dpiscale' -or
                $_.Current.Name -match '^Scale$|change the size of text, apps'
        })
    if ($controls.Count -eq 1) { return $controls[0] }
}

function Wait-ScaleAtMode($mode) {
    $deadline = [DateTime]::UtcNow.AddSeconds(12)
    do {
        $observed = [ArcForge.DpiProbe.Native]::ReadCurrentMode()
        if ($observed.Width -eq $mode.Width -and $observed.Height -eq $mode.Height) {
            $window = Get-SettingsWindow
            if ($window -and (Test-SettingsDisplayMode $window $mode)) {
                $control = Get-ScaleControl $window
                if ($control) { return $control }
            }
        }
        Start-Sleep -Milliseconds 250
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "Settings did not reflect the active $($mode.Width) x $($mode.Height) display mode."
}

function Measure-ScaleChoices($control, $mode) {
    $items = @(Get-ComboItems $control)
    try {
        $labels = @($items | ForEach-Object { $_.Current.Name })
        if ($labels.Count -eq 0) { throw 'The verified Scale selector returned no choices.' }
        $percentages = @($labels | ForEach-Object {
            if ($_ -match '^\s*(125|150|175|200)%($|\s*\(Recommended\)$)') { [int]$Matches[1] }
        })
        [pscustomobject]@{
            mode = $mode
            options = $labels
            percent = if ($percentages.Count -gt 0) { ($percentages | Measure-Object -Maximum).Maximum } else { 100 }
        }
    } finally {
        $control.GetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern).Collapse()
    }
}

$evidence = [ordered]@{
    status = 'started'
    os_build = [Environment]::OSVersion.Version.ToString()
    source_commit = $env:GITHUB_SHA
    before_dpi = $null
    after_dpi = $null
    selected_percent = $null
    selected_resolution = $null
    available_modes = @()
    mode_trials = @()
}
try {
    $evidence.before_dpi = Get-NativeDpi
    $currentMode = [ArcForge.DpiProbe.Native]::ReadCurrentMode()
    $evidence.initial_resolution = "$($currentMode.Width) x $($currentMode.Height)"
    if ($evidence.before_dpi -eq 192) {
        $evidence.status = 'observed-192-dpi'
        $evidence.after_dpi = 192
        $evidence.selected_percent = 200
        $evidence.selected_resolution = $evidence.initial_resolution
        return
    }

    Start-Process 'ms-settings:display'
    $deadline = [DateTime]::UtcNow.AddSeconds(25)
    $scale = $null
    do {
        $window = Get-SettingsWindow
        if ($window) {
            $scale = Get-ScaleControl $window
            if ($scale) { break }
        }
        Start-Sleep -Milliseconds 300
    } while ([DateTime]::UtcNow -lt $deadline)
    if (-not $scale) { throw 'The Windows Display Settings Scale combo box was not uniquely identified.' }
    $best = Measure-ScaleChoices $scale $currentMode
    $evidence.initial_scale_options = $best.options

    $available = @([ArcForge.DpiProbe.Native]::ListModes() | Where-Object {
        $_.BitsPerPel -eq 32 -and $_.Width -ge 1600 -and $_.Height -ge 1080 -and
            $_.Width -le 3840 -and $_.Height -le 2160
    } | Sort-Object -Property Height, Width, DisplayFrequency -Descending)
    $evidence.available_modes = @($available | ForEach-Object { "$($_.Width) x $($_.Height)" } |
        Select-Object -Unique)

    $seen = @{}
    $seen[$evidence.initial_resolution] = $true
    foreach ($mode in $available) {
        if ($best.percent -eq 200) { break }
        $size = "$($mode.Width) x $($mode.Height)"
        if ($seen.ContainsKey($size)) { continue }
        $test = [ArcForge.DpiProbe.Native]::SelectMode($mode, $true)
        if ($test -ne 0) { continue }
        $apply = [ArcForge.DpiProbe.Native]::SelectMode($mode, $false)
        if ($apply -ne 0) { continue }
        $seen[$size] = $true
        $control = Wait-ScaleAtMode $mode
        $candidate = Measure-ScaleChoices $control $mode
        $evidence.mode_trials += [ordered]@{
            resolution = $size
            refresh_hz = $mode.DisplayFrequency
            scale_options = $candidate.options
        }
        if ($candidate.percent -gt $best.percent) { $best = $candidate }
    }

    $evidence.selected_percent = $best.percent
    $evidence.selected_resolution = "$($best.mode.Width) x $($best.mode.Height)"
    if ($best.percent -le 100) {
        $evidence.status = 'only-96-dpi'
        return
    }
    $actual = [ArcForge.DpiProbe.Native]::ReadCurrentMode()
    if ($actual.Width -ne $best.mode.Width -or $actual.Height -ne $best.mode.Height) {
        if ([ArcForge.DpiProbe.Native]::SelectMode($best.mode, $false) -ne 0) {
            throw 'The measured display mode could not be restored.'
        }
    }
    $control = Wait-ScaleAtMode $best.mode
    $items = @(Get-ComboItems $control)
    $prefix = '^{0}%($|\s*\(Recommended\)$)' -f $best.percent
    $chosen = @($items | Where-Object { $_.Current.Name -match $prefix })
    if ($chosen.Count -ne 1) { throw 'The measured system-scale option is no longer available and unique.' }
    $chosen[0].GetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern).Select()

    $expectedDpi = [int](96 * $best.percent / 100)
    $deadline = [DateTime]::UtcNow.AddSeconds(20)
    do {
        $evidence.after_dpi = Get-NativeDpi
        if ($evidence.after_dpi -eq $expectedDpi) { break }
        Start-Sleep -Milliseconds 350
    } while ([DateTime]::UtcNow -lt $deadline)
    if ($evidence.after_dpi -ne $expectedDpi) {
        throw 'A new per-monitor-aware window did not inherit the selected monitor DPI.'
    }
    $evidence.status = if ($expectedDpi -eq 192) { 'observed-192-dpi' } else { 'observed-below-192-dpi' }
} catch {
    $evidence.status = 'unavailable'
    $evidence.reason = $_.Exception.Message
    throw
} finally {
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $Report))
    $evidence | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Report -Encoding UTF8
}
