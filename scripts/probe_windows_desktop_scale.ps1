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
        $expand = $scale.GetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern)
        $expand.Expand()
        $deadline = [DateTime]::UtcNow.AddSeconds(8)
        $option = $null
        do {
            $items = @(Get-Controls $scale ([Windows.Automation.ControlType]::ListItem))
            $evidence.scale_options = @($items | ForEach-Object { $_.Current.Name })
            $matchingOptions = @($items | Where-Object { $_.Current.Name -match '^200%($|\s*\(Recommended\)$)' })
            if ($matchingOptions.Count -eq 1) { $option = $matchingOptions[0]; break }
            Start-Sleep -Milliseconds 200
        } while ([DateTime]::UtcNow -lt $deadline)
        if (-not $option) { throw 'The system Scale combo box did not offer an unambiguous 200% choice.' }
        $option.GetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern).Select()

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
