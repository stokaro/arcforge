# After ArcForge has shown a notification: how Windows names it in
# Settings > System > Notifications, and the Details page of the Properties
# of arcforge.exe and afc.exe. UI Automation finds the elements; the
# pictures are the whole screen.
param(
    [Parameter(Mandatory)][string]$Folder,
    [Parameter(Mandatory)][string]$Output
)

$null = New-Item -ItemType Directory -Force -Path $Output
Add-Type -AssemblyName System.Drawing.Common
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ProbeWindow {
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    // A process that is not in front may bring a window forward after an
    // input event of its own.
    public static bool Front(IntPtr window) {
        if (GetForegroundWindow() == window) return true;
        keybd_event(0x12, 0, 0, UIntPtr.Zero);
        keybd_event(0x12, 0, 2, UIntPtr.Zero);
        SetForegroundWindow(window);
        return GetForegroundWindow() == window;
    }
}
'@

$UIA = [System.Windows.Automation.AutomationElement]
$Scope = [System.Windows.Automation.TreeScope]
$All = [System.Windows.Automation.Condition]::TrueCondition
$report = [ordered]@{}
$log = [Collections.Generic.List[string]]::new()
function Note([string]$Text) { $line = "$(Get-Date -Format 'HH:mm:ss.fff') $Text"; $log.Add($line); Write-Host $line }

function Save-Screen([string]$Name) {
    $bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bitmap = [System.Drawing.Bitmap]::new($bounds.Width, $bounds.Height)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
    $file = Join-Path $Output "$Name.png"
    $bitmap.Save($file, [System.Drawing.Imaging.ImageFormat]::Png)
    $graphics.Dispose()
    $bitmap.Dispose()
    Note "frame $Name.png ($($bounds.Width) x $($bounds.Height))"
    "$Name.png"
}

function Wait-Until([string]$What, [scriptblock]$Probe, [double]$Seconds = 20) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt $Seconds) {
        $result = & $Probe
        if ($result) { return $result }
        Start-Sleep -Milliseconds 250
    }
    throw "Timed out waiting for $What."
}

function Get-Name($Element) { try { $Element.Current.Name } catch { '' } }
function Describe($Element) {
    try { "$($Element.Current.ControlType.ProgrammaticName) '$($Element.Current.Name)' id '$($Element.Current.AutomationId)' class '$($Element.Current.ClassName)'" } catch { '?' }
}
function Top-Window([string]$Title, [string]$Class) {
    $UIA::RootElement.FindAll($Scope::Children, $All) | Where-Object {
        try { $_.Current.Name -eq $Title -and (-not $Class -or $_.Current.ClassName -eq $Class) } catch { $false } } | Select-Object -First 1
}

# ------------------------------------------------ Properties > Details
$shell = New-Object -ComObject Shell.Application
foreach ($name in 'arcforge.exe', 'afc.exe') {
    $key = [IO.Path]::GetFileNameWithoutExtension($name)
    $dialog = $null
    try {
        $shellFolder = $shell.Namespace((Resolve-Path -LiteralPath $Folder).Path)
        $shellFolder.ParseName($name).InvokeVerb('properties')
        $dialog = Wait-Until "the Properties of $name" {
            $props = Top-Window "$name Properties" '#32770'
            if ($props) { return $props }
            Top-Window "$key Properties" '#32770'
        }
        $handle = [IntPtr][long]$dialog.Current.NativeWindowHandle
        $null = [ProbeWindow]::Front($handle)
        # A shell property sheet may expose just the tab strip through UIA.
        # Move through the actual pages and identify Details by its fields.
        # Page order also varies with the installed property extensions.
        $details = $false
        for ($i = 0; $i -lt 9; $i++) {
            if (-not [ProbeWindow]::Front($handle)) { throw 'The file property sheet lost the foreground.' }
            Start-Sleep -Milliseconds 550
            $items = @($dialog.FindAll($Scope::Descendants, $All))
            $texts = @($items | ForEach-Object { Get-Name $_ } | Where-Object { $_ })
            Note "Page $i of $name has $($items.Count) elements. $(($texts | Select-Object -First 38) -join ' | ')"
            if (@($texts -match '(File description|Product version|File version|Original filename|Remove Properties and Personal Information)').Count -gt 0) {
                $details = $true
                break
            }
            if ([ProbeWindow]::GetForegroundWindow() -ne $handle) { throw 'Properties is no longer active.' }
            [System.Windows.Forms.SendKeys]::SendWait('^{TAB}')
        }
        if (-not $details) { throw "The Details fields are missing for $name." }
        $null = [ProbeWindow]::Front($handle)
        Start-Sleep -Milliseconds 450
        $report["properties_$key"] = [ordered]@{ frame = Save-Screen "properties-details-$key"; texts = $texts
            foreground = [ProbeWindow]::GetForegroundWindow() -eq $handle }
        Note "$name details: $($texts -join ' | ')"
        $dialog.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern).Close()
        Start-Sleep -Milliseconds 800
    } catch {
        $report["properties_$key"] = [ordered]@{ error = $_.Exception.GetBaseException().Message }
        Note "properties of $($name): $($_.Exception.GetBaseException().Message)"
        try { $null = Save-Screen "failure-properties-$key" } catch { }
        if ($dialog) { try { $dialog.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern).Close() } catch { } }
    }
}

# ------------------------------------------------ Settings > Notifications
function Find-Sender($Window) {
    @($Window.FindAll($Scope::Descendants, $All) | Where-Object { (Get-Name $_) -match 'arcforge' })
}
try {
    Start-Process 'ms-settings:notifications'
    $window = Wait-Until 'Settings' { Top-Window 'Settings' 'ApplicationFrameWindow' } 40
    $handle = [IntPtr][long]$window.Current.NativeWindowHandle
    try { $window.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern).SetWindowVisualState('Maximized') } catch { }
    $null = [ProbeWindow]::Front($handle)
    Start-Sleep -Seconds 3
    $found = @()
    for ($round = 0; $round -lt 30 -and -not $found; $round++) {
        $found = Find-Sender $window
        if ($found) { break }
        # Scroll the page down, in case the list makes its rows only when
        # they come into view.
        $scrollers = @($window.FindAll($Scope::Descendants, $All) | Where-Object {
                try { $p = $null; $_.TryGetCurrentPattern([System.Windows.Automation.ScrollPattern]::Pattern, [ref]$p) -and $p.Current.VerticallyScrollable } catch { $false } })
        foreach ($scroller in $scrollers) {
            try { $scroller.GetCurrentPattern([System.Windows.Automation.ScrollPattern]::Pattern).ScrollVertical([System.Windows.Automation.ScrollAmount]::LargeIncrement) } catch { }
        }
        Start-Sleep -Milliseconds 700
    }
    $report.settings = [ordered]@{ matches = @($found | ForEach-Object { Describe $_ }) }
    Note "Settings elements naming ArcForge: $($report.settings.matches -join ' ; ')"
    $entry = $found | Where-Object { (Get-Name $_) -match '^ArcForge' } | Select-Object -First 1
    if (-not $entry) { $entry = $found | Select-Object -First 1 }
    if ($entry) {
        $pattern = $null
        if ($entry.TryGetCurrentPattern([System.Windows.Automation.ScrollItemPattern]::Pattern, [ref]$pattern)) { $pattern.ScrollIntoView() }
        Start-Sleep -Milliseconds 1000
        # The neighbors in the list of senders.
        $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
        $parent = $walker.GetParent($entry)
        $report.settings.siblings = @($parent.FindAll($Scope::Children, $All) | ForEach-Object { Get-Name $_ } | Where-Object { $_ } | Select-Object -First 20)
        $null = [ProbeWindow]::Front($handle)
        $report.settings.frame = Save-Screen 'settings-notifications-senders'
        # The page of the sender itself.
        $target = $entry
        for ($up = 0; $up -lt 3 -and $target; $up++) {
            $invoke = $null
            if ($target.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$invoke)) {
                $invoke.Invoke()
                Start-Sleep -Seconds 2
                $null = [ProbeWindow]::Front($handle)
                $report.settings.sender_page = Save-Screen 'settings-notifications-sender-page'
                $report.settings.sender_page_texts = @($window.FindAll($Scope::Descendants, $All) | ForEach-Object { Get-Name $_ } |
                        Where-Object { $_ } | Select-Object -First 40)
                break
            }
            $target = $walker.GetParent($target)
        }
    } else {
        $report.settings.frame = Save-Screen 'settings-notifications-no-sender'
    }
    $window.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern).Close()
} catch {
    $report.settings_error = $_.Exception.GetBaseException().Message
    Note "settings: $($report.settings_error)"
    try { $null = Save-Screen 'failure-settings' } catch { }
}

$report | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $Output 'sender.json') -Encoding utf8
$log | Set-Content -LiteralPath (Join-Path $Output 'log.txt') -Encoding utf8
if ($report.properties_arcforge.error -or $report.properties_afc.error -or
    $report.settings_error -or -not $report.settings.matches) {
    throw 'Windows did not show all the expected properties and notification settings. See sender.json.'
}
