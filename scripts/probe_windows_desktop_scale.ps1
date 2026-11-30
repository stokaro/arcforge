param([Parameter(Mandatory)][string]$Report)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REF_NAME -ne 'probe/windows-native-dpi') {
    throw 'The scale probe is restricted to the disposable GitHub-hosted probe branch.'
}

Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
Add-Type -Namespace ArcForge.DpiProbe -Name Native -MemberDefinition @'
[DllImport("user32.dll")]
public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
[DllImport("user32.dll")]
public static extern uint GetDpiForWindow(IntPtr window);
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

function Set-LargeDisplayMode($resolution, $evidence) {
    $modes = @(Get-ComboItems $resolution)
    $evidence.resolution_options = @($modes | ForEach-Object { $_.Current.Name })
    $available = foreach ($mode in $modes) {
        if ($mode.Current.Name -match '^\s*(\d+)\s*[x\u00d7]\s*(\d+)\s*(?:\(Recommended\))?\s*$') {
            $width, $height = [int]$Matches[1], [int]$Matches[2]
            if ($width -ge 1920 -and $height -ge 1080 -and $width -le 3840 -and $height -le 2160) {
                @{ element = $mode; area = $width * $height }
            }
        }
    }
    $largest = $available | Sort-Object -Property { $_.area } -Descending | Select-Object -First 1
    if (-not $largest) { throw 'The Display Settings page offered no larger supported resolution for 200%.' }
    $evidence.selected_resolution = $largest.element.Current.Name
    $largest.element.GetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern).Select()
    $deadline = [DateTime]::UtcNow.AddSeconds(10)
    do {
        $settings = Get-SettingsWindow
        if ($settings) {
            $buttons = @(Get-Controls $settings ([Windows.Automation.ControlType]::Button) |
                Where-Object { $_.Current.Name -eq 'Keep changes' })
            if ($buttons.Count -eq 1) {
                $buttons[0].GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
                $evidence.display_mode_confirmed = $true
                return
            }
        }
        Start-Sleep -Milliseconds 200
    } while ([DateTime]::UtcNow -lt $deadline)
    throw 'The resolution confirmation did not appear in the runner Settings window.'
}

$evidence = [ordered]@{
    status = 'started'
    os_build = [Environment]::OSVersion.Version.ToString()
    source_commit = $env:GITHUB_SHA
    before_dpi = $null
    after_dpi = $null
    display_options = @()
    scale_options = @()
}
try {
    $evidence.before_dpi = Get-NativeDpi
    if ($evidence.before_dpi -eq 192) {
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
        $matchingOptions = @($items | Where-Object { $_.Current.Name -match '^200%($|\s*\(Recommended\)$)' })
        if ($matchingOptions.Count -eq 0) {
            $scale.GetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern).Collapse()
            $resolution = @($combos | Where-Object { $_.Current.Name -eq 'Display resolution' })
            if ($resolution.Count -ne 1) { throw 'The Display resolution selector was not uniquely identified.' }
            Set-LargeDisplayMode $resolution[0] $evidence
            $window = Get-SettingsWindow
            $scale = @(Get-Controls $window ([Windows.Automation.ControlType]::ComboBox) |
                Where-Object { $_.Current.AutomationId -eq $evidence.scale_control.automation_id })
            if ($scale.Count -ne 1) { throw 'The Scale selector was not available after the resolution change.' }
            $items = @(Get-ComboItems $scale[0])
            if ($items.Count -eq 0) { throw 'The Scale selector returned no choices at the larger resolution.' }
            $evidence.scale_options_at_larger_resolution = @($items | ForEach-Object { $_.Current.Name })
            $matchingOptions = @($items | Where-Object { $_.Current.Name -match '^200%($|\s*\(Recommended\)$)' })
        }
        if ($matchingOptions.Count -eq 0) {
            $evidence.status = 'unsupported-by-runner'
            $evidence.reason = 'The verified desktop modes did not offer 200%. No 192 DPI comparison was run.'
            return
        }
        if ($matchingOptions.Count -ne 1) { throw 'The system Scale combo box returned ambiguous 200% choices.' }
        $matchingOptions[0].GetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern).Select()

        $deadline = [DateTime]::UtcNow.AddSeconds(20)
        do {
            $evidence.after_dpi = Get-NativeDpi
            if ($evidence.after_dpi -eq 192) { break }
            Start-Sleep -Milliseconds 400
        } while ([DateTime]::UtcNow -lt $deadline)
    }
    if ($evidence.after_dpi -ne 192) { throw 'The system has not applied 192 DPI to a newly created per-monitor window.' }
    $evidence.status = 'observed-192-dpi'
} catch {
    $evidence.status = 'unavailable'
    $evidence.reason = $_.Exception.Message
    throw
} finally {
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $Report))
    $evidence | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Report -Encoding UTF8
    $evidence | ConvertTo-Json -Depth 4
}
