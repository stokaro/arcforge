param(
    [Parameter(Mandatory)][string]$Report,
    [Parameter(Mandatory)][ValidateSet(200, 175, 150, 125)][int]$Percent
)

$TargetDpi = [int](96 * $Percent / 100)
$TargetOption = ('^{0}%($|\s*\(Recommended\)$)' -f $Percent)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REF_NAME -ne 'probe/windows-open-with-actual-scale') {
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

function Get-ScaleOptionsAtSupportedModes($evidence) {
    $available = @([ArcForge.DpiProbe.Native]::ListModes() | Where-Object {
        $_.BitsPerPel -eq 32 -and $_.Width -ge 1600 -and $_.Height -ge 1080 -and
            $_.Width -le 3840 -and $_.Height -le 2160
    } | Sort-Object -Property Height, Width, DisplayFrequency -Descending)
    $evidence.available_modes = @($available | ForEach-Object { "$($_.Width) x $($_.Height)" } |
        Select-Object -Unique)
    $measured = @{}
    foreach ($mode in $available) {
        $size = "$($mode.Width) x $($mode.Height)"
        if ($measured.ContainsKey($size)) { continue }
        $trial = [ordered]@{
            resolution = $size
            refresh_hz = $mode.DisplayFrequency
            test_result = [ArcForge.DpiProbe.Native]::SelectMode($mode, $true)
        }
        $evidence.mode_trials += $trial
        if ($trial.test_result -ne 0) { continue }
        $trial.apply_result = [ArcForge.DpiProbe.Native]::SelectMode($mode, $false)
        if ($trial.apply_result -ne 0) { continue }
        $deadline = [DateTime]::UtcNow.AddSeconds(12)
        do {
            $observed = [ArcForge.DpiProbe.Native]::ReadCurrentMode()
            if ($observed.Width -eq $mode.Width -and $observed.Height -eq $mode.Height) {
                $window = Get-SettingsWindow
                if ($window -and (Test-SettingsDisplayMode $window $mode)) {
                    $trial.settings_mode_observed = $true
                    $scale = @(Get-Controls $window ([Windows.Automation.ControlType]::ComboBox) |
                        Where-Object { $_.Current.AutomationId -eq $evidence.scale_control.automation_id })
                    if ($scale.Count -eq 1) {
                        $items = @(Get-ComboItems $scale[0])
                        if ($items.Count -eq 0) { throw 'The Scale selector returned no choices after changing the display mode.' }
                        $trial.scale_options = @($items | ForEach-Object { $_.Current.Name })
                        $measured[$size] = $true
                        $matchingOptions = @($items | Where-Object { $_.Current.Name -match $TargetOption })
                        if ($matchingOptions.Count -gt 0) {
                            $evidence.selected_resolution = $trial.resolution
                            return $matchingOptions
                        }
                        $scale[0].GetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern).Collapse()
                        break
                    }
                }
            }
            Start-Sleep -Milliseconds 300
        } while ([DateTime]::UtcNow -lt $deadline)
        if (-not $trial.Contains('scale_options')) { throw 'The new mode or its Scale selector was not observed.' }
    }
}

$evidence = [ordered]@{
    status = 'started'
    os_build = [Environment]::OSVersion.Version.ToString()
    source_commit = $env:GITHUB_SHA
    target_percent = $Percent
    target_dpi = $TargetDpi
    before_dpi = $null
    after_dpi = $null
    display_options = @()
    scale_options = @()
    mode_trials = @()
}
try {
    $evidence.before_dpi = Get-NativeDpi
    if ($evidence.before_dpi -eq $TargetDpi) {
        $evidence.after_dpi = $evidence.before_dpi
    } else {
        Start-Process 'ms-settings:display'
        $deadline = [DateTime]::UtcNow.AddSeconds(25)
        $scale = $null
        do {
            $window = Get-SettingsWindow
            if ($window) {
                $combos = @(Get-Controls $window ([Windows.Automation.ControlType]::ComboBox))
                $evidence.display_options = @($combos | ForEach-Object {
                    @{ name = $_.Current.Name; automation_id = $_.Current.AutomationId }
                })
                $matchingControls = @($combos | Where-Object {
                    $_.Current.AutomationId -match 'display.*scale|scale.*display|dpiscale' -or
                    $_.Current.Name -match '^Scale$|change the size of text, apps'
                })
                if ($matchingControls.Count -eq 1) { $scale = $matchingControls[0]; break }
            }
            Start-Sleep -Milliseconds 400
        } while ([DateTime]::UtcNow -lt $deadline)
        if (-not $scale) { throw 'The Windows Display Settings Scale combo box was not uniquely identified.' }

        $evidence.scale_control = @{ name = $scale.Current.Name; automation_id = $scale.Current.AutomationId }
        $items = @(Get-ComboItems $scale)
        if ($items.Count -eq 0) { throw 'The Scale selector returned no choices.' }
        $evidence.scale_options = @($items | ForEach-Object { $_.Current.Name })
        $matchingOptions = @($items | Where-Object { $_.Current.Name -match $TargetOption })
        if ($matchingOptions.Count -eq 0) {
            $scale.GetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern).Collapse()
            $matchingOptions = @(Get-ScaleOptionsAtSupportedModes $evidence)
        }
        if ($matchingOptions.Count -eq 0) {
            $evidence.status = 'unsupported-by-runner'
            $evidence.reason = "The verified desktop modes did not offer $Percent%. No $TargetDpi DPI capture was run."
            return
        }
        if ($matchingOptions.Count -ne 1) { throw "The Scale combo box returned ambiguous $Percent% choices." }
        $matchingOptions[0].GetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern).Select()

        $deadline = [DateTime]::UtcNow.AddSeconds(20)
        do {
            $evidence.after_dpi = Get-NativeDpi
            if ($evidence.after_dpi -eq $TargetDpi) { break }
            Start-Sleep -Milliseconds 400
        } while ([DateTime]::UtcNow -lt $deadline)
    }
    if ($evidence.after_dpi -ne $TargetDpi) { throw "The system has not applied $TargetDpi DPI to a new per-monitor window." }
    $evidence.status = 'observed-target-dpi'
} catch {
    $evidence.status = 'unavailable'
    $evidence.reason = $_.Exception.Message
    throw
} finally {
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $Report))
    $evidence | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Report -Encoding UTF8
    $evidence | ConvertTo-Json -Depth 4
}
