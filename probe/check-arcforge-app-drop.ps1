# Drag an archive file from ArcForge onto a Notepad window, edit it there,
# and update the archive from the question ArcForge asks (#540).
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_ACTIONS -ne 'true' -or
    -not [Environment]::UserInteractive) {
    throw 'This replay needs a dedicated interactive GitHub-hosted desktop.'
}
. "$PSScriptRoot/../scripts/windows_desktop_input.ps1"
Add-Type -AssemblyName System.Drawing.Common
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class AppDropDesktop {
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);

    public static IntPtr RootAt(int x, int y) {
        return GetAncestor(WindowFromPoint(new Point { X = x, Y = y }), 2);
    }

    delegate bool Visitor(IntPtr hwnd, IntPtr state);
    [DllImport("user32.dll")] static extern bool EnumWindows(Visitor visitor, IntPtr state);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr hwnd);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);

    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd, uint message, UIntPtr word, IntPtr value);

    // Every visible top-level window of a process, owned dialogs included.
    public static IntPtr[] Windows(int pid) {
        var found = new System.Collections.Generic.List<IntPtr>();
        EnumWindows((hwnd, state) => {
            uint owner;
            GetWindowThreadProcessId(hwnd, out owner);
            if (owner == (uint)pid && IsWindowVisible(hwnd)) found.Add(hwnd);
            return true;
        }, IntPtr.Zero);
        return found.ToArray();
    }
}
'@

function Capture-Desktop([string]$Name) {
    $width = [AppDropDesktop]::GetSystemMetrics(0)
    $height = [AppDropDesktop]::GetSystemMetrics(1)
    $bitmap = [Drawing.Bitmap]::new($width, $height)
    try {
        $drawing = [Drawing.Graphics]::FromImage($bitmap)
        try {
            $drawing.CopyFromScreen(0, 0, 0, 0, [Drawing.Size]::new($width, $height))
            $bitmap.Save((Join-Path $Output "$Name.png"), [Drawing.Imaging.ImageFormat]::Png)
        } finally { $drawing.Dispose() }
    } finally { $bitmap.Dispose() }
}

# ArcForge's top-level windows, its task dialogs included.
# Win32 lists the owned TaskDialogs that the UI Automation tree of a window
# with its own provider leaves out.
function Get-ProcessWindows([int]$ProcessId) {
    @([AppDropDesktop]::Windows($ProcessId))
}

function Get-Copies {
    @(Get-ChildItem -LiteralPath $private.FullName -Recurse -Filter copy.json -File -ErrorAction SilentlyContinue)
}

# ArcForge reserves folder numbers without touching the disk and writes a
# copy's payload before its record, so a copy-N folder is the first trace.
function Get-CopyFolders {
    @(Get-ChildItem -LiteralPath $private.FullName -Recurse -Directory -Filter 'copy-*' -ErrorAction SilentlyContinue)
}

# Press a button of an ArcForge question, found by its name.
function Answer-Question([string]$Text, [string]$Button, [string]$Frame) {
    try {
        $found = Wait-For "the question $Text" {
            foreach ($window in Get-ProcessWindows $process.Id) {
                if ([ArcForgeDesktop]::ClassOf($window) -eq '#32770' -and
                    @(Find-NamesContaining $window $Text).Count -ne 0) {
                    # TaskDialog exposes its buttons as panes named by their
                    # label, with the control ID in the automation ID.
                    $control = Find-Named $window $Button
                    if ($control -and $control.Current.AutomationId -match '^CommandButton_(\d+)$') {
                        return , @($window, [int]$Matches[1])
                    }
                }
            }
        } 25
        if ($Frame) { Capture-Desktop $Frame }

        $dialog = [IntPtr]$found[0]
        # TDM_CLICK_BUTTON presses the verified control. Observe closure
        # through Win32 without reading a disappearing UI Automation tree.
        if (-not [AppDropDesktop]::PostMessage($dialog, 0x466, [UIntPtr][uint32]$found[1], [IntPtr]::Zero)) {
            throw "Could not post $Button to the question $Text."
        }
        $null = Wait-For "the question $Text to close after $Button" {
            @(Get-ProcessWindows $process.Id) -notcontains $dialog
        } 15
    } catch {
        try { Capture-Desktop 'app-drop-question-failed' } catch {
            Write-Warning 'The failure frame could not be captured.'
        }
        foreach ($window in Get-ProcessWindows $process.Id) {
            [Console]::Error.WriteLine("ArcForge window $window $([ArcForgeDesktop]::ClassOf($window)): $([ArcForgeDesktop]::Title($window))")
            if ([ArcForgeDesktop]::ClassOf($window) -eq '#32770') {
                try {
                    foreach ($element in (Get-Root $window).FindAll([System.Windows.Automation.TreeScope]::Descendants,
                            [System.Windows.Automation.Condition]::TrueCondition)) {
                        $name = $element.Current.Name
                        $codes = ($name.ToCharArray() | Where-Object { [int]$_ -gt 127 } | ForEach-Object { 'U+{0:X4}' -f [int]$_ }) -join ' '
                        [Console]::Error.WriteLine("  $($element.Current.ControlType.ProgrammaticName) offscreen=$($element.Current.IsOffscreen): $name $codes")
                    }
                } catch {
                    Write-Warning 'The failure dialog could not be inspected with UI Automation.'
                }
            }
        }
        throw
    }
}

function Read-Entry([string]$Name) {
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        $entry = $zip.GetEntry($Name)
        $reader = [IO.StreamReader]::new($entry.Open(), [Text.UTF8Encoding]::new($false))
        try { $reader.ReadToEnd() } finally { $reader.Dispose() }
    } finally { $zip.Dispose() }
}

function Send-ArchiveChord([IntPtr]$Window, [string]$Chord) {
    $null = [ArcForgeDesktop]::SetForegroundWindow($Window)
    if ([ArcForgeDesktop]::GetForegroundWindow() -ne $Window) {
        # A dialog can return focus to the runner's terminal. Click the
        # exposed ArcForge caption to activate the window as a user would.
        $frame = [AppDropDesktop+Rect]::new()
        if (-not [AppDropDesktop]::GetWindowRect($Window, [ref]$frame)) {
            throw 'The ArcForge window is unavailable.'
        }
        $captionX = [int](($frame.Left + $frame.Right) / 2)
        $captionY = $frame.Top + 16
        if ([AppDropDesktop]::SetCursorPos($captionX, $captionY) -and
            [AppDropDesktop]::RootAt($captionX, $captionY) -eq $Window) {
            [AppDropDesktop]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
            [AppDropDesktop]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
        }
    }
    try {
        $null = Wait-For "the ArcForge window to receive $Chord" {
            [ArcForgeDesktop]::GetForegroundWindow() -eq $Window
        } 5
    } catch {
        Capture-Desktop 'app-drop-archive-focus-failed'
        throw
    }
    Send-Chord $process.Id $Chord
}

$null = New-Item -ItemType Directory -Path $Output
$private = New-Item -ItemType Directory -Path (Join-Path $Output 'private')
$profile = New-Item -ItemType Directory -Path (Join-Path $Output 'profile')
$archive = Join-Path $Output 'App drop.zip'
$entryName = 'Notes.txt'
$tag = 'app-drop-' + [Guid]::NewGuid().ToString('N').Substring(0, 12)
$original = "ZIP acceptance guide.`nReplay $tag.`n"
$suffix = "Edited after the drop.`n"
$zip = [IO.Compression.ZipFile]::Open($archive, [IO.Compression.ZipArchiveMode]::Create)
try {
    $writer = [IO.StreamWriter]::new($zip.CreateEntry($entryName).Open(), [Text.UTF8Encoding]::new($false))
    try { $writer.Write($original) } finally { $writer.Dispose() }
    $writer = [IO.StreamWriter]::new($zip.CreateEntry('Other.txt').Open(), [Text.UTF8Encoding]::new($false))
    try { $writer.Write("outside the selection`n") } finally { $writer.Dispose() }
} finally { $zip.Dispose() }
$originalHash = (Get-FileHash -LiteralPath $archive).Hash

$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Application).Path)
$start.UseShellExecute = $false
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
$start.Environment['ARCFORGE_PORTABLE_HOME'] = $profile.FullName
$start.Environment['TMP'] = $private.FullName
$start.Environment['TEMP'] = $private.FullName
$start.ArgumentList.Add($archive)
$process = [Diagnostics.Process]::Start($start)
$diagnostics = @($process.StandardOutput.ReadToEndAsync(), $process.StandardError.ReadToEndAsync())
$notepad = $null
try {
    $source = Wait-For 'the ArcForge window' {
        if ($process.HasExited) { throw "ArcForge exited during launch with $($process.ExitCode)." }
        $found = [ArcForgeDesktop]::Find($process.Id, 'App drop.zip', $false)
        if ($found -ne [IntPtr]::Zero) { $found }
    } 25
    # Some hosted Windows 11 images show the first-run privacy screen over
    # the desktop. It belongs to the disposable runner's setup, not to the
    # replay, so it is closed before the windows are placed.
    # The screen itself is a WWAHost window.
    Get-Process -Name UserOOBEBroker, CloudExperienceHostBroker, WWAHost -ErrorAction SilentlyContinue |
        ForEach-Object { Write-Output "Closing the first-run setup process $($_.ProcessName)."; Stop-Process -Id $_.Id -Force }
    $notepad = Start-Process notepad.exe -PassThru
    $editor = Wait-For 'an empty Notepad window' {
        foreach ($candidate in @(Get-Process -Name Notepad -ErrorAction SilentlyContinue)) {
            if ($candidate.MainWindowHandle -ne [IntPtr]::Zero) { return $candidate.MainWindowHandle }
        }
    } 25
    $width = [AppDropDesktop]::GetSystemMetrics(0)
    $height = [AppDropDesktop]::GetSystemMetrics(1)
    $topmost = [IntPtr](-1)
    $null = [AppDropDesktop]::SetWindowPos($editor, $topmost, [int]($width * .55), 60, [int]($width * .42), ($height - 160), 0x50)
    $null = [AppDropDesktop]::SetWindowPos($source, $topmost, 0, 40, [int]($width * .53), ($height - 110), 0x50)
    $null = [ArcForgeDesktop]::SetForegroundWindow($source)
    $row = Wait-For 'the Notes.txt row' { Find-Row $source $entryName } 25
    $bounds = $row.Current.BoundingRectangle
    $x = [int]($bounds.Left + [Math]::Min(66, $bounds.Width / 2))
    $y = [int]($bounds.Top + $bounds.Height / 2)
    $rect = [AppDropDesktop+Rect]::new()
    $null = [AppDropDesktop]::GetWindowRect($editor, [ref]$rect)
    $dropX = [int](($rect.Left + $rect.Right) / 2)
    $dropY = [int]($rect.Top + ($rect.Bottom - $rect.Top) * .6)
    # The Store Notepad on Windows 11 can show its text in a window other than
    # the process's main window, so the drop point counts by its process.
    try {
        $null = Wait-For 'the ArcForge row and the Notepad text area to be exposed' {
            $cover = Get-Process -Id ([ArcForgeDesktop]::ProcessOf([AppDropDesktop]::RootAt($dropX, $dropY))) -ErrorAction SilentlyContinue
            if ($cover.ProcessName -in @('StartMenuExperienceHost', 'SearchHost', 'ShellExperienceHost')) {
                # A Start menu or search pane that opened on its own covers
                # the windows; Escape closes it.
                [AppDropDesktop]::keybd_event(0x1B, 0, 0, [UIntPtr]::Zero)
                [AppDropDesktop]::keybd_event(0x1B, 0, 2, [UIntPtr]::Zero)
                Start-Sleep -Milliseconds 400
                $null = [AppDropDesktop]::SetWindowPos($editor, $topmost, [int]($width * .55), 60, [int]($width * .42), ($height - 160), 0x50)
                $null = [AppDropDesktop]::SetWindowPos($source, $topmost, 0, 40, [int]($width * .53), ($height - 110), 0x50)
            }
            $target = [ArcForgeDesktop]::ProcessOf([AppDropDesktop]::RootAt($dropX, $dropY))
            [AppDropDesktop]::RootAt($x, $y) -eq $source -and
                @(Get-Process -Name Notepad -ErrorAction SilentlyContinue | Where-Object Id -eq $target).Count -ne 0
        } 15
    } catch {
        Capture-Desktop 'app-drop-layout-failed'
        foreach ($point in @(@($x, $y), @($dropX, $dropY))) {
            $root = [AppDropDesktop]::RootAt($point[0], $point[1])
            $owner = Get-Process -Id ([ArcForgeDesktop]::ProcessOf($root)) -ErrorAction SilentlyContinue
            [Console]::Error.WriteLine("At ($($point[0]), $($point[1])): $([ArcForgeDesktop]::ClassOf($root)) of $($owner.ProcessName).")
        }
        throw
    }
    Capture-Desktop 'app-drop-ready'
    if (@(Get-CopyFolders).Count -ne 0) { throw 'The recovery folder already holds copies.' }
    function Drag-FromArchive([bool]$Cancel, [string]$Frame, [IntPtr]$Explorer = [IntPtr]::Zero) {
        $existing = @(Get-CopyFolders).Count
        $null = [ArcForgeDesktop]::SetForegroundWindow($source)
        $null = [AppDropDesktop]::SetCursorPos($x, $y)
        if ([AppDropDesktop]::RootAt($x, $y) -ne $source -or
            ($Explorer -ne [IntPtr]::Zero -and [AppDropDesktop]::RootAt($dropX, $dropY) -ne $Explorer)) {
            Capture-Desktop $Frame
            throw 'The archive row or drop target is covered.'
        }
        [AppDropDesktop]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
        $escapeDown = $false
        try {
            Start-Sleep -Milliseconds 170
            for ($step = 1; $step -le 15; $step++) {
                $null = [AppDropDesktop]::SetCursorPos([int]($x + ($dropX - $x) * $step / 15), [int]($y + ($dropY - $y) * $step / 15))
                Start-Sleep -Milliseconds 62
            }
            Start-Sleep -Milliseconds 700
            Capture-Desktop $Frame
            if (@(Get-CopyFolders).Count -ne $existing) { throw 'The held gesture wrote a copy before release.' }
            if ($Cancel) {
                # Hold Escape while releasing the button so both input states
                # are visible to OLE on a busy hosted desktop.
                [AppDropDesktop]::keybd_event(0x1B, 0, 0, [UIntPtr]::Zero)
                $escapeDown = $true
                Start-Sleep -Milliseconds 300
            }
        } finally {
            [AppDropDesktop]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
            if ($escapeDown) {
                Start-Sleep -Milliseconds 300
                [AppDropDesktop]::keybd_event(0x1B, 0, 2, [UIntPtr]::Zero)
            }
        }
    }

    Drag-FromArchive $true 'app-drop-held-before-escape'
    Start-Sleep -Seconds 2
    if (@(Get-CopyFolders).Count -ne 0) { throw 'A canceled drag wrote a recovery-folder copy.' }
    if (@(Find-NamesContaining $editor $entryName).Count -ne 0) { throw 'Notepad opened the file after a canceled drag.' }
    Write-Output 'Escape over Notepad wrote no copy, and Notepad opened nothing.'

    Drag-FromArchive $false 'app-drop-held'

    $copy = Wait-For 'the recorded recovery-folder copy' {
        if (@(Get-Copies).Count -eq 1 -and @(Get-CopyFolders).Count -eq 1) {
            Get-ChildItem -LiteralPath $private.FullName -Recurse -Filter $entryName -File | Select-Object -First 1
        }
    } 25
    if ([IO.File]::ReadAllText($copy.FullName) -cne $original) { throw 'The copy does not hold the entry.' }
    $record = Get-Content -LiteralPath (Get-Copies)[0].FullName -Raw | ConvertFrom-Json
    $dragged = $record.PSObject.Properties['dragged_out_at']
    if ($null -eq $dragged -or $null -eq $dragged.Value) { throw 'The copy is not recorded as dragged out.' }
    Write-Output "Notepad received the recorded copy $($copy.FullName)."

    # The drop leaves ArcForge in front. Click Notepad's title bar, as a
    # user would, before typing there.
    $null = [AppDropDesktop]::GetWindowRect($editor, [ref]$rect)
    $null = [AppDropDesktop]::SetCursorPos([int](($rect.Left + $rect.Right) / 2), $rect.Top + 12)
    [AppDropDesktop]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    [AppDropDesktop]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    $null = Wait-For 'Notepad in front with Notes.txt' {
        $front = [IntPtr]([ArcForgeDesktop]::ForegroundHandle())
        $owner = [ArcForgeDesktop]::ProcessOf($front)
        @(Get-Process -Name Notepad -ErrorAction SilentlyContinue | Where-Object Id -eq $owner).Count -ne 0 -and
            [ArcForgeDesktop]::Title($front).Contains('Notes', [StringComparison]::OrdinalIgnoreCase)
    } 10

    $replay = & pwsh -NoProfile -NonInteractive -File (Join-Path $PSScriptRoot '../scripts/replay_windows_notepad_save.ps1') `
        -Path $copy.FullName -Suffix $suffix -GuideTag $tag -WorkspaceId $process.Id
    if ($LASTEXITCODE -ne 0) {
        $replayExit = $LASTEXITCODE
        try {
            Capture-Desktop 'app-drop-notepad-replay-failure'
        } catch {
            Write-Warning 'The failure frame could not be captured.'
        }
        throw "The Notepad replay failed with $replayExit."
    }
    Write-Output $replay

    # PowerShell reads curly quotes as string delimiters: build them from code points.
    $open = [char]0x201C
    $close = [char]0x201D
    $question = "Do you want to update ${open}${entryName}${close} in ${open}App drop.zip${close}?"
    # A change answered with Not Now is asked about again when quitting:
    # Update in Archive stops quitting and stages it.
    Answer-Question $question 'Not Now' 'app-drop-update-question'
    # The owned TaskDialog can disappear before it re-enables its owner.
    # Wait for the archive window and send its ordinary close message.
    $null = Wait-For 'the archive window to accept the close request' {
        [AppDropDesktop]::IsWindowEnabled($source)
    } 10
    if (-not [AppDropDesktop]::PostMessage($source, 0x0010, [UIntPtr]::Zero, [IntPtr]::Zero)) {
        throw 'Could not post the close request to the archive window.'
    }
    $keepChanges = "Do you want to keep the changes made to ${open}${entryName}${close}?"
    Answer-Question $keepChanges 'Update in Archive' 'app-drop-quit-question'
    Start-Sleep -Seconds 1
    if ($process.HasExited) { throw 'Update in Archive did not stop quitting.' }
    if ((Read-Entry $entryName) -cne $original) { throw 'The archive changed before Save.' }
    Write-Output 'Update in Archive when quitting kept ArcForge open and staged the edit.'

    # A newer change answered with Not Now is asked about again before the
    # archive closes, and Update in Archive keeps it open.
    $second = "Second edit.`n"
    [IO.File]::AppendAllText($copy.FullName, $second, [Text.UTF8Encoding]::new($false))
    Answer-Question $question 'Not Now' $null
    Send-ArchiveChord $source 'Ctrl+W'
    $beforeClosing = "Do you want to update ${open}${entryName}${close} in ${open}App drop.zip${close} before closing it?"
    Answer-Question $beforeClosing 'Update in Archive' 'app-drop-before-closing-question'
    Start-Sleep -Milliseconds 600
    if ([ArcForgeDesktop]::Find($process.Id, 'App drop.zip', $false) -eq [IntPtr]::Zero) {
        throw 'The archive closed after Update in Archive.'
    }
    Send-ArchiveChord $source 'Ctrl+S'
    $null = Wait-For 'the archive to hold the edits' {
        try { (Read-Entry $entryName) -ceq ($original + $suffix + $second) } catch { $false }
    } 25
    if ((Read-Entry 'Other.txt') -cne "outside the selection`n") { throw 'Save changed another entry.' }
    Write-Output 'Update in Archive before closing staged the newer edit, and Save wrote it.'

    # A shortcut in a File Explorer window starts its app with the paths
    # Explorer got, so that app opens a recorded copy that stays, while a
    # drop on the folder itself leaves no copy behind.
    $saved = Read-Entry $entryName
    $savedHash = (Get-FileHash -LiteralPath $archive).Hash
    if (-not $notepad.HasExited) { $notepad.Kill(); $notepad.WaitForExit() }
    $folder = New-Item -ItemType Directory -Path (Join-Path $Output 'shortcuts')
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut((Join-Path $folder.FullName 'Notepad.lnk'))
    $link.TargetPath = Join-Path $env:WINDIR 'System32\notepad.exe'
    $link.Save()
    Start-Process explorer.exe -ArgumentList ('/n,"' + $folder.FullName + '"')
    $desktop = [System.Windows.Automation.AutomationElement]::RootElement
    $explorer = Wait-For 'the Explorer window of the shortcut folder' {
        @($desktop.FindAll([System.Windows.Automation.TreeScope]::Children,
            [System.Windows.Automation.PropertyCondition]::new(
                [System.Windows.Automation.AutomationElement]::ClassNameProperty, 'CabinetWClass'))) |
            Where-Object { $_.Current.Name -like 'shortcuts*' } | Select-Object -First 1
    } 25
    $explorerHandle = [IntPtr]$explorer.Current.NativeWindowHandle
    $null = [AppDropDesktop]::SetWindowPos($explorerHandle, $topmost, [int]($width * .55), 60, [int]($width * .42), ($height - 160), 0x50)
    $shortcut = Wait-For 'the Notepad shortcut in Explorer' {
        $explorer.FindFirst([System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.AndCondition]::new(
                [System.Windows.Automation.PropertyCondition]::new(
                    [System.Windows.Automation.AutomationElement]::NameProperty, 'Notepad'),
                [System.Windows.Automation.PropertyCondition]::new(
                    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
                    [System.Windows.Automation.ControlType]::ListItem)))
    } 25
    $row = Wait-For 'the Notes.txt row after Save' { Find-Row $source $entryName } 25
    $bounds = $row.Current.BoundingRectangle
    $x = [int]($bounds.Left + [Math]::Min(66, $bounds.Width / 2))
    $y = [int]($bounds.Top + $bounds.Height / 2)
    $target = $shortcut.Current.BoundingRectangle
    $dropX = [int]($target.Left + [Math]::Min(24, $target.Width / 2))
    $dropY = [int]($target.Top + $target.Height / 2)
    $known = @(Get-Copies | ForEach-Object FullName)
    Drag-FromArchive $false 'app-drop-held-over-explorer-shortcut' $explorerHandle
    $record = Wait-For 'a new copy recorded as dragged out for the shortcut' {
        foreach ($candidate in Get-Copies) {
            if ($known -contains $candidate.FullName) { continue }
            $state = Get-Content -LiteralPath $candidate.FullName -Raw | ConvertFrom-Json
            $dragged = $state.PSObject.Properties['dragged_out_at']
            if ($null -ne $dragged -and $null -ne $dragged.Value) { return $candidate }
        }
    } 25
    $given = Get-ChildItem -LiteralPath $record.Directory.FullName -Recurse -Filter $entryName -File | Select-Object -First 1
    $started = Wait-For 'Notepad started from the shortcut with the recorded copy' {
        @(Get-CimInstance Win32_Process -Filter "Name='notepad.exe'") |
            Where-Object { $_.CommandLine -and $_.CommandLine.Contains($given.FullName, [StringComparison]::OrdinalIgnoreCase) } |
            Select-Object -First 1
    } 25
    $null = Wait-For 'Notepad showing Notes.txt from the shortcut' {
        $opened = Get-Process -Id $started.ProcessId -ErrorAction SilentlyContinue
        $opened -and $opened.MainWindowTitle.Contains('Notes', [StringComparison]::OrdinalIgnoreCase)
    } 25
    Start-Sleep -Seconds 3
    if (-not (Test-Path -LiteralPath $given.FullName)) { throw 'The copy given through the shortcut was removed.' }
    if ([IO.File]::ReadAllText($given.FullName) -cne $saved) { throw 'The shortcut copy does not hold the entry.' }
    Capture-Desktop 'app-drop-explorer-shortcut-opened'
    Stop-Process -Id $started.ProcessId -Force
    Write-Output "The Notepad shortcut in Explorer opened the recorded copy $($given.FullName)."

    $copies = @(Get-CopyFolders).Count
    $null = [AppDropDesktop]::SetWindowPos($explorerHandle, $topmost, [int]($width * .55), 60, [int]($width * .42), ($height - 160), 0x50)
    $area = $explorer.Current.BoundingRectangle
    $dropX = [int]($area.Left + $area.Width * .6)
    $dropY = [int]($area.Top + $area.Height * .75)
    $otherRow = Wait-For 'the Other.txt row after Save' { Find-Row $source 'Other.txt' } 25
    $bounds = $otherRow.Current.BoundingRectangle
    $x = [int]($bounds.Left + [Math]::Min(66, $bounds.Width / 2))
    $y = [int]($bounds.Top + $bounds.Height / 2)
    Drag-FromArchive $false 'app-drop-held-over-explorer-folder' $explorerHandle
    $placed = Join-Path $folder.FullName 'Other.txt'
    $null = Wait-For 'the copy in the Explorer folder' {
        (Test-Path -LiteralPath $placed) -and [IO.File]::ReadAllText($placed) -ceq "outside the selection`n"
    } 25
    if ((Get-FileHash -LiteralPath $archive).Hash -cne $savedHash) { throw 'The drops changed the ZIP.' }
    $null = Wait-For 'the copy for Explorer to go after the drop' { @(Get-CopyFolders).Count -eq $copies } 15
    if (@(Get-Copies | Where-Object { $known -notcontains $_.FullName }).Count -ne 1) {
        throw 'The folder drop left a recorded copy.'
    }
    Write-Output 'A drop on the Explorer folder copied the file there and left no copy behind.'
} finally {
    if ($notepad -and -not $notepad.HasExited) { $notepad.Kill() }
    if (-not $process.HasExited) {
        $null = $process.CloseMainWindow()
        if (-not $process.WaitForExit(8000)) { $process.Kill() }
    }
    if ($process.WaitForExit(3000)) {
        $diagnostics | ForEach-Object { $_.GetAwaiter().GetResult() } |
            Tee-Object -FilePath (Join-Path $Output 'application.log')
    }
}
if ($process.ExitCode -ne 0) { throw "ArcForge exited with $($process.ExitCode)." }
if (-not (Test-Path -LiteralPath $copy.FullName)) { throw 'Quitting removed the copy Notepad was given.' }
if ((Get-FileHash -LiteralPath $archive).Hash -ceq $originalHash) { throw 'The archive was not updated.' }
if (-not (Test-Path -LiteralPath $given.FullName)) { throw 'Quitting removed the copy opened through the Explorer shortcut.' }
Write-Output 'Quitting kept both copies that were given to Notepad.'
