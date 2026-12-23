# Use the WinUI surfaces of the trial build on an isolated desktop.
# Each step records what it saw. A failed step does not stop the next one.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][string]$ExpectedDesktop,
    [ValidateSet('light', 'dark')][string]$Appearance = 'light',
    # What the build should show: WinUI, or Win32 without the runtime.
    [ValidateSet('winui', 'win32')][string]$Expected = 'winui'
)

. "$PSScriptRoot/../../scripts/windows_desktop_input.ps1"
[ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
[ArcForgeDesktop]::SetNativeScale()
Add-Type -Namespace ArcForgeTrial -Name Native -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll", SetLastError = true)]
public static extern bool SetWindowPos(System.IntPtr window, System.IntPtr order, int x, int y, int width, int height, uint flags);
[System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)]
public struct GuiThread {
    public int Size; public int Flags; public System.IntPtr Active; public System.IntPtr Focus; public System.IntPtr Capture;
    public System.IntPtr MenuOwner; public System.IntPtr MoveSize; public System.IntPtr Caret; public int Left; public int Top; public int Right; public int Bottom;
}
[System.Runtime.InteropServices.DllImport("user32.dll", SetLastError = true)]
public static extern bool GetGUIThreadInfo(uint thread, ref GuiThread info);
[System.Runtime.InteropServices.DllImport("user32.dll", SetLastError = true)]
public static extern bool SetCursorPos(int x, int y);
[System.Runtime.InteropServices.DllImport("user32.dll")]
public static extern void mouse_event(uint flags, uint x, uint y, uint data, System.UIntPtr extra);
'@
$null = New-Item -ItemType Directory -Force -Path $Output
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$temporary = (New-Item -ItemType Directory -Path (Join-Path $Output 'temp')).FullName
Set-Content -LiteralPath (Join-Path $settings 'settings.json') -Value `
    "{`"appearance`":`"$Appearance`",`"favorites_visible`":false,`"inspector_visible`":false,`"window`":{`"width`":960,`"height`":640}}"
$archive = Join-Path $Output 'Project.zip'
New-FixtureZip $archive ([ordered]@{
        'Notes.txt' = "Notes.`n"; 'Plan.txt' = "Plan.`n"; 'Report.txt' = "Report.`n"; 'Table.csv' = "a,b`n"
    })

$log = [Collections.Concurrent.ConcurrentQueue[string]]::new()
$clock = [Diagnostics.Stopwatch]::new()
function Start-ArcForge {
    $start = [Diagnostics.ProcessStartInfo]::new([IO.Path]::GetFullPath($Application))
    $start.UseShellExecute = $false
    $start.RedirectStandardError = $true
    $start.WorkingDirectory = [IO.Path]::GetFullPath($Output)
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
    $start.Environment['ARCFORGE_WINUI'] = '1'
    $start.Environment['TEMP'] = $temporary
    $start.Environment['TMP'] = $temporary
    $start.ArgumentList.Add('--')
    $start.ArgumentList.Add([IO.Path]::GetFullPath($archive))
    $clock.Restart()
    $script:app = [Diagnostics.Process]::Start($start)
    $null = Register-ObjectEvent -InputObject $app -EventName ErrorDataReceived -MessageData $log -Action {
        if ($EventArgs.Data) { $Event.MessageData.Enqueue($EventArgs.Data) }
    }
    $app.BeginErrorReadLine()
}

function Wait-Archive {
    $script:window = Wait-For 'the archive window and its rows' {
        $found = [ArcForgeDesktop]::Find($app.Id, 'Project.zip', $false)
        if ($found -ne [IntPtr]::Zero -and (Find-Row $found 'Notes.txt')) { $found }
    } 60
}

function Wait-Front {
    $null = Wait-For 'the ArcForge window to be in front' {
        [void][ArcForgeDesktop]::SetForegroundWindow($script:window)
        [ArcForgeDesktop]::GetForegroundWindow() -eq $script:window
    }
}

Start-ArcForge

$report = [ordered]@{
    status = 'passed'
    expected = $Expected
    appearance = $Appearance
    desktop = Get-DesktopIdentity
    steps = [ordered]@{}
}
$script:window = [IntPtr]::Zero

function Step([string]$Name, [scriptblock]$Work) {
    $entry = [ordered]@{}
    try {
        if ($app.HasExited) { throw "ArcForge has ended with code $($app.ExitCode)." }
        $seen = & $Work
        $entry.result = 'passed'
        if ($null -ne $seen) { $entry.seen = $seen }
    } catch {
        $entry.result = 'failed'
        $entry.error = $_.Exception.Message
        $entry.at = $_.InvocationInfo.PositionMessage
        $report.status = 'failed'
        if (-not $app.HasExited) {
            $entry.windows = @([ArcForgeDesktop]::Describe($app.Id))
            $entry.key_window = Key-Window
            try { $entry.focused = Describe-Element (Get-Focused $app.Id) } catch { }
            Picture "failed-$Name"
        }
    }
    $report.steps[$Name] = $entry
    "$Name : $($entry.result) $($entry['error'])"
}

function Picture([string]$Name) {
    try { $null = [ArcForgeDesktop]::Capture($script:window, $app.Id, (Join-Path $Output "$Name.png")) }
    catch { "No picture $Name : $($_.Exception.Message)" }
}

function Focused-Name { $focused = Get-Focused $app.Id; if ($focused) { $focused.Current.Name } }

# The class of the window that gets the keys.
function Key-Window {
    $info = [ArcForgeTrial.Native+GuiThread]::new()
    $info.Size = [Runtime.InteropServices.Marshal]::SizeOf([type][ArcForgeTrial.Native+GuiThread])
    if (-not [ArcForgeTrial.Native]::GetGUIThreadInfo(0, [ref]$info)) { return 'none' }
    if ($info.Focus -eq $script:window) { return 'ArcForge' }
    [ArcForgeDesktop]::ClassOf($info.Focus)
}

function Memory { $app.Refresh(); [math]::Round($app.PrivateMemorySize64 / 1MB, 1) }

# The question: a WinUI dialog inside the window, or a task dialog.
function Find-Question {
    if ($Expected -eq 'win32') {
        $active = [ArcForgeDesktop]::GetForegroundWindow()
        if ([ArcForgeDesktop]::ClassOf($active) -eq '#32770') { return Get-Root $active }
        return
    }
    $cancel = Find-Typed $script:window 'Cancel' ([System.Windows.Automation.ControlType]::Button)
    if ($cancel -and (Test-Shown $cancel)) { $cancel }
}

function Open-Question {
    $begun = [Diagnostics.Stopwatch]::StartNew()
    [ArcForgeDesktop]::Close($script:window)
    $null = Wait-For 'the question about unsaved changes' { Find-Question } 20
    [math]::Round($begun.Elapsed.TotalMilliseconds)
}

# Where the program failed, from the event log.
function Get-Fault {
    Start-Sleep -Milliseconds 1500
    $event = Get-WinEvent -FilterHashtable @{ LogName = 'Application'; Id = 1000 } -MaxEvents 1 -ErrorAction SilentlyContinue
    if ($event) { ($event.Message -split "`n" | Select-Object -First 5) -join ' ' } else { 'no event' }
}

function Wait-NoQuestion { $null = Wait-For 'the question to close' { -not (Find-Question) } }

try {
    Step 'start' {
        Wait-Archive
        $elapsed = [math]::Round($clock.Elapsed.TotalMilliseconds)
        [ArcForgeDesktop]::MoveIntoView($script:window, 8, 8)
        Start-Sleep -Milliseconds 1500
        Picture '01-window'
        [ordered]@{ first_rows_ms = $elapsed; private_mb = Memory }
    }
    Wait-Front

    Step 'tab-order' {
        $names = foreach ($turn in 1..24) {
            Send-Chord $app.Id 'Tab'
            Start-Sleep -Milliseconds 200
            "$(Focused-Name) [$(Key-Window)]"
            if ($turn -eq 12) { Picture '02-tab-order' }
        }
        $back = foreach ($turn in 1..8) {
            Send-Chord $app.Id 'Shift+Tab'
            Start-Sleep -Milliseconds 200
            "$(Focused-Name) [$(Key-Window)]"
        }
        [ordered]@{ forward = @($names); back = @($back) }
    }

    Step 'strip' {
        if ($Expected -eq 'win32') { return 'no strip without the runtime' }
        $search = Find-Typed $script:window 'Search' ([System.Windows.Automation.ControlType]::Button)
        if (-not $search) { throw 'The strip has no Search button.' }
        $place = $search.Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($script:window, [int]($place.Left + $place.Width / 2),
            [int]($place.Top + $place.Height / 2), $true)
        $null = Wait-For 'the search field to have the keyboard' {
            $focused = Get-Focused $app.Id
            $focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit
        }
        Send-Chord $app.Id 'Escape'
        "$place"
    }

    Step 'menu' {
        $null = Select-ArchiveRow $app.Id 'Plan.txt'
        $begun = [Diagnostics.Stopwatch]::StartNew()
        Send-Chord $app.Id 'Shift+F10'
        if ($Expected -eq 'win32') {
            $null = Wait-For 'the Win32 menu' { [ArcForgeDesktop]::Popups($app.Id) }
            $shown = [math]::Round($begun.Elapsed.TotalMilliseconds)
            Picture '03-menu'
            Send-Chord $app.Id 'Escape'
            return [ordered]@{ shown_ms = $shown }
        }
        $item = Wait-For 'the WinUI menu' {
            $condition = [System.Windows.Automation.AndCondition]::new(
                [System.Windows.Automation.PropertyCondition]::new(
                    [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $app.Id),
                [System.Windows.Automation.PropertyCondition]::new(
                    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                    [System.Windows.Automation.ControlType]::MenuItem),
                [System.Windows.Automation.PropertyCondition]::new(
                    [System.Windows.Automation.AutomationElement]::ClassNameProperty, 'MenuFlyoutItem'))
            [System.Windows.Automation.AutomationElement]::RootElement.FindFirst(
                [System.Windows.Automation.TreeScope]::Descendants, $condition)
        }
        $shown = [math]::Round($begun.Elapsed.TotalMilliseconds)
        Start-Sleep -Milliseconds 500
        Picture '03-menu'
        $trail = foreach ($turn in 1..4) {
            Send-Chord $app.Id 'Down'
            Start-Sleep -Milliseconds 150
            Focused-Name
        }
        Picture '04-menu-keys'
        $windows = @([ArcForgeDesktop]::Describe($app.Id))
        Send-Chord $app.Id 'Escape'
        Start-Sleep -Milliseconds 600
        [ordered]@{
            shown_ms = $shown; first = $item.Current.Name; trail = @($trail); windows = $windows
            after_escape = Focused-Name
        }
    }

    Step 'menu-click-outside' {
        if ($Expected -eq 'win32') { return 'WinUI only' }
        Send-Chord $app.Id 'Shift+F10'
        Start-Sleep -Milliseconds 900
        $before = @([ArcForgeDesktop]::Describe($app.Id)).Count
        $corner = [ArcForgeDesktop]::Origin($script:window)
        [ArcForgeDesktop]::ClickAt($script:window, $corner[0] + 700, $corner[1] + 480, $true)
        Start-Sleep -Milliseconds 900
        $after = @([ArcForgeDesktop]::Describe($app.Id)).Count
        Picture '05-menu-dismissed'
        if ($after -ge $before) { throw "The click left the menu open: $before windows, then $after." }
        if ((Key-Window) -ne 'ArcForge') { throw "The keyboard went to $(Key-Window)." }
        [ordered]@{ windows_open = $before; windows_after = $after; focused = Focused-Name }
    }

    # WinUI changes how Windows reports the mouse to the whole process.
    Step 'mouse' {
        $place = (Find-Row $script:window 'Report.txt').Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($script:window, [int]($place.Left + 120), [int]($place.Top + $place.Height / 2), $true)
        $null = Wait-For 'Report.txt selected by a click' { Test-Selected $script:window 'Report.txt' }
        $place = (Find-Row $script:window 'Notes.txt').Current.BoundingRectangle
        $null = [ArcForgeTrial.Native]::SetCursorPos([int]($place.Left + 120), [int]($place.Top + $place.Height / 2))
        Start-Sleep -Milliseconds 100
        foreach ($button in 0x0008, 0x0010) {
            [ArcForgeTrial.Native]::mouse_event($button, 0, 0, 0, [UIntPtr]::Zero)
            Start-Sleep -Milliseconds 50
        }
        $null = Wait-For 'the menu of a right click' {
            if ($Expected -eq 'win32') { [ArcForgeDesktop]::Popups($app.Id) }
            else { @([ArcForgeDesktop]::Describe($app.Id)) -match 'PopupWindowSiteBridge' }
        }
        Start-Sleep -Milliseconds 400
        Picture '05-right-click'
        Send-Chord $app.Id 'Escape'
        Start-Sleep -Milliseconds 500
        if (-not (Test-Selected $script:window 'Notes.txt')) { throw 'The right click did not select Notes.txt.' }
    }

    Step 'stage-a-change' {
        $null = Select-ArchiveRow $app.Id 'Table.csv'
        Send-Chord $app.Id 'F2'
        $null = Wait-For 'the Rename field' { (Get-ElementValue (Get-Focused $app.Id)) -ceq 'Table.csv' }
        Send-Chord $app.Id 'Ctrl+A'
        [ArcForgeDesktop]::TypeText($app.Id, 'Figures.csv')
        Send-Chord $app.Id 'Enter'
        $null = Wait-For 'the staged rename' { [ArcForgeDesktop]::Title($script:window).StartsWith('*') }
    }

    Step 'question' {
        $shown = Open-Question
        Start-Sleep -Milliseconds 800
        Picture '06-question'
        $first = Describe-Element (Get-Focused $app.Id)
        $names = @(Find-NamesContaining $script:window '' | Select-Object -First 60)
        $walk = foreach ($turn in 1..4) {
            Send-Chord $app.Id 'Tab'
            Start-Sleep -Milliseconds 200
            "$(Focused-Name) [$(Key-Window)]"
        }
        $walk_back = foreach ($turn in 1..4) {
            Send-Chord $app.Id 'Shift+Tab'
            Start-Sleep -Milliseconds 200
            "$(Focused-Name) [$(Key-Window)]"
        }
        [ordered]@{ shown_ms = $shown; focused = $first; tab = @($walk); shift_tab = @($walk_back); names = $names }
    }

    Step 'question-tree' {
        $handle = $script:window
        if ($Expected -eq 'win32') { $handle = [ArcForgeDesktop]::GetForegroundWindow() }
        & "$env:SystemRoot/System32/WindowsPowerShell/v1.0/powershell.exe" -NoProfile -NonInteractive -File `
            "$PSScriptRoot/../../scripts/windows_uia_tree.ps1" -Handle $handle.ToInt64() -Output (Join-Path $Output 'question-tree.json') |
            Out-Null
        if ($LASTEXITCODE -ne 0) { throw "The tree walker ended with code $LASTEXITCODE." }
    }

    Step 'question-blocks-arcforge' {
        if ($Expected -eq 'win32') { return 'Windows disables the owner' }
        $title = [ArcForgeDesktop]::Title($script:window)
        # None of these may reach the archive: undo, search, the menu bar.
        foreach ($chord in 'Ctrl+Z', 'Ctrl+F', 'F10', 'Delete') {
            Send-Chord $app.Id $chord
            Start-Sleep -Milliseconds 250
        }
        $popups = @([ArcForgeDesktop]::Popups($app.Id))
        $corner = [ArcForgeDesktop]::Origin($script:window)
        [ArcForgeDesktop]::ClickAt($script:window, $corner[0] + 60, $corner[1] + 16, $true)
        Start-Sleep -Milliseconds 500
        $popups += @([ArcForgeDesktop]::Popups($app.Id))
        [ArcForgeDesktop]::Close($script:window)
        Start-Sleep -Milliseconds 500
        Picture '07-question-after-keys'
        if ($popups) { throw "A menu opened behind the question: $popups" }
        if (-not (Find-Question)) { throw 'The question went away.' }
        if ([ArcForgeDesktop]::Title($script:window) -cne $title) { throw 'A key changed the archive.' }
        Focused-Name
    }

    Step 'question-resize' {
        if ($Expected -eq 'win32') { return 'WinUI only' }
        $null = [ArcForgeTrial.Native]::SetWindowPos($script:window, [IntPtr]::Zero, 0, 0, 1100, 760, 0x0016)
        Start-Sleep -Milliseconds 900
        Picture '08-question-larger'
        $null = [ArcForgeTrial.Native]::SetWindowPos($script:window, [IntPtr]::Zero, 0, 0, 720, 520, 0x0016)
        Start-Sleep -Milliseconds 900
        Picture '09-question-smaller'
        $null = [ArcForgeTrial.Native]::SetWindowPos($script:window, [IntPtr]::Zero, 0, 0, 980, 680, 0x0016)
        Start-Sleep -Milliseconds 500
    }

    Step 'question-escape' {
        Send-Chord $app.Id 'Escape'
        Wait-NoQuestion
        Start-Sleep -Milliseconds 400
        Picture '10-after-escape'
        if (-not [ArcForgeDesktop]::Title($script:window).StartsWith('*')) { throw 'Escape lost the change.' }
        Focused-Name
    }

    Step 'question-again' {
        $before = Memory
        $times = foreach ($turn in 1..20) {
            Open-Question
            Start-Sleep -Milliseconds 400
            Send-Chord $app.Id 'Escape'
            Wait-NoQuestion
            Start-Sleep -Milliseconds 200
        }
        [ordered]@{ shown_ms = @($times); private_mb_before = $before; private_mb_after = Memory }
    }

    Step 'keyboard-returns' {
        $null = Select-ArchiveRow $app.Id 'Notes.txt'
        Focused-Name
    }

    Step 'modules' {
        $app.Refresh()
        $folder = [IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($Application))
        @($app.Modules | Where-Object {
                $_.FileName.StartsWith($folder) -or $_.FileName -match 'WindowsAppRuntime|WindowsApps'
            } | ForEach-Object { "$($_.ModuleName) $((Get-Item -LiteralPath $_.FileName).Length)" })
    }

    Step 'discard-and-close' {
        $null = Open-Question
        Start-Sleep -Milliseconds 400
        $button = Find-Question
        $root = if ($Expected -eq 'win32') { $button } else { Get-Root $script:window }
        $discard = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.Condition]::TrueCondition) |
            Where-Object { $_.Current.Name -match "^Do(n't| not) save" -and (Test-Shown $_) } | Select-Object -First 1
        if (-not $discard) { throw 'The question has no button to discard the changes.' }
        $place = $discard.Current.BoundingRectangle
        $target = if ($Expected -eq 'win32') { [ArcForgeDesktop]::GetForegroundWindow() } else { $script:window }
        [ArcForgeDesktop]::ClickAt($target, [int]($place.Left + $place.Width / 2), [int]($place.Top + $place.Height / 2), $true)
        if (-not $app.WaitForExit(20000)) { throw 'ArcForge did not end.' }
        if ($app.ExitCode -ne 0) { throw "ArcForge ended with code $($app.ExitCode)." }
    }

    # The window goes away under an open menu, at a different moment each time.
    if ($app.HasExited) { Start-ArcForge }
    Step 'close-with-menu' {
        $waits = 0, 60, 120, 200, 300, 450, 600, 900, 1200, 2000
        $starts = [Collections.Generic.List[double]]::new()
        $ends = foreach ($wait in $waits * 3) {
            if ($app.HasExited) { Start-ArcForge }
            Wait-Archive
            $starts.Add([math]::Round($clock.Elapsed.TotalMilliseconds))
            Wait-Front
            $null = Select-ArchiveRow $app.Id 'Plan.txt'
            Send-Chord $app.Id 'Shift+F10'
            Start-Sleep -Milliseconds $wait
            [ArcForgeDesktop]::Close($script:window)
            if (-not $app.WaitForExit(20000)) { throw "ArcForge did not end after $wait ms." }
            "$wait ms: $($app.ExitCode)"
            if ($app.ExitCode -ne 0) { "  $(Get-Fault)" }
        }
        if ($ends -match ': -') { throw "ArcForge failed: $($ends -join '; ')" }
        $sorted = @($starts | Sort-Object)
        [ordered]@{ ends = @($ends); start_ms = @($sorted[0], $sorted[$sorted.Count / 2], $sorted[-1]) }
    }
} finally {
    if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
    Start-Sleep -Milliseconds 300
    $report.exit_code = $app.ExitCode
    $report.log = @($log.ToArray())
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
}
if ($report.status -ne 'passed') { exit 1 }
