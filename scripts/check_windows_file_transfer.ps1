# Copy and paste files between ArcForge, File Explorer and a second ArcForge
# window with real keyboard input on Windows (#55).
#
# 1. Explorer copies a file; Ctrl+V in an archive window stages it as Add
#    does, and the save writes it.
# 2. Ctrl+C in an archive window extracts nothing until Explorer comes to the
#    front; then the files are on the clipboard, and Ctrl+V in Explorer
#    pastes the folder with its contents.
# 3. Ctrl+X in one ArcForge window and Ctrl+V in a second one: the first
#    keeps its rows while the paste is only staged, and Cancel in the
#    second window's review stages nothing. Once the second window saves,
#    the first stages the removal, and its own save writes it.
# 4. An archive ArcForge cannot change (a TAR) refuses the paste.
#
# Every action is a SendInput keyboard event to ArcForge or Explorer; window
# titles, the clipboard and the files on disk observe each step.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

. "$PSScriptRoot/windows_desktop_input.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive) {
    throw 'The transfer replay requires a disposable interactive GitHub-hosted Windows desktop.'
}
$Application = [IO.Path]::GetFullPath($Application)
$null = New-Item -ItemType Directory -Path $Output
$work = (New-Item -ItemType Directory -Path (Join-Path $Output 'files')).FullName
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$env:ARCFORGE_PORTABLE_HOME = $settings
[IO.File]::WriteAllText((Join-Path $settings 'settings.json'),
    '{"appearance":"light","window":{"width":1000,"height":640}}')

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class ArcForgeClipboardFiles
{
    [DllImport("user32.dll", SetLastError = true)] static extern bool OpenClipboard(IntPtr owner);
    [DllImport("user32.dll")] static extern bool CloseClipboard();
    [DllImport("user32.dll")] static extern bool EmptyClipboard();
    [DllImport("user32.dll")] static extern bool IsClipboardFormatAvailable(uint format);
    [DllImport("user32.dll")] static extern IntPtr GetClipboardData(uint format);
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)] static extern uint DragQueryFile(IntPtr drop, uint index, StringBuilder file, uint size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern uint RegisterClipboardFormat(string name);
    [DllImport("user32.dll")] static extern uint EnumClipboardFormats(uint format);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClipboardFormatName(uint format, StringBuilder name, int size);

    static bool Open()
    {
        for (int attempt = 0; attempt < 50; attempt++)
        {
            if (OpenClipboard(IntPtr.Zero)) return true;
            System.Threading.Thread.Sleep(20);
        }
        return false;
    }

    // The files of CF_HDROP, empty when there are none.
    public static string[] Files()
    {
        if (!Open()) return null;
        try
        {
            if (!IsClipboardFormatAvailable(15)) return new string[0];
            IntPtr drop = GetClipboardData(15);
            if (drop == IntPtr.Zero) return new string[0];
            uint count = DragQueryFile(drop, 0xFFFFFFFF, null, 0);
            var files = new List<string>();
            for (uint index = 0; index < count; index++)
            {
                var file = new StringBuilder(32768);
                DragQueryFile(drop, index, file, (uint)file.Capacity);
                files.Add(file.ToString());
            }
            return files.ToArray();
        }
        finally { CloseClipboard(); }
    }

    // Whether the clipboard holds the format that keeps an item out of the
    // clipboard history.
    public static bool ExcludedFromHistory()
    {
        uint format = RegisterClipboardFormat("CanIncludeInClipboardHistory");
        if (!Open()) return false;
        try { return IsClipboardFormatAvailable(format); }
        finally { CloseClipboard(); }
    }

    // The formats on the clipboard, by name where they have one.
    public static string[] Formats()
    {
        if (!Open()) return null;
        try
        {
            var names = new List<string>();
            for (uint format = EnumClipboardFormats(0); format != 0; format = EnumClipboardFormats(format))
            {
                var name = new StringBuilder(256);
                names.Add(GetClipboardFormatName(format, name, name.Capacity) > 0 ? name.ToString() : format.ToString());
            }
            return names.ToArray();
        }
        finally { CloseClipboard(); }
    }

    public static bool Clear()
    {
        if (!Open()) return false;
        try { return EmptyClipboard(); }
        finally { CloseClipboard(); }
    }
}

public static class ArcForgeWindowClose
{
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")] static extern bool IsWindow(IntPtr window);

    public static bool Exists(IntPtr window) { return IsWindow(window); }

    // WM_CLOSE, as the title bar's close button sends it.
    public static bool Close(IntPtr window) { return PostMessage(window, 0x0010, IntPtr.Zero, IntPtr.Zero); }
}
'@

$report = [ordered]@{
    status = 'failed'
    problems = [Collections.Generic.List[string]]::new()
    input = 'SendInput keyboard events to ArcForge and File Explorer'
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    steps = [Collections.Generic.List[object]]::new()
    frames = [Collections.Generic.List[object]]::new()
}

# The window with its owned dialogs, as the screen shows it.
function Save-Frame([IntPtr]$Window, [string]$Name) {
    $size = [ArcForgeDesktop]::Capture($Window, [ArcForgeDesktop]::ProcessOf($Window), (Join-Path $Output "$Name.png"))
    $report.frames.Add([ordered]@{ name = "$Name.png"; pixels = $size; title = [ArcForgeDesktop]::Title($Window) })
}

$explorer = (New-Item -ItemType Directory -Path (Join-Path $work 'Explorer')).FullName
$inbox = (New-Item -ItemType Directory -Path (Join-Path $explorer 'Inbox')).FullName
$outside = Join-Path $explorer 'Outside.txt'
[IO.File]::WriteAllText($outside, "from Explorer`n")
$target = Join-Path $work 'Target.zip'
New-FixtureZip $target ([ordered]@{ 'target.txt' = "target`n" })
$out = Join-Path $work 'Out.zip'
New-FixtureZip $out ([ordered]@{ 'Docs/guide.txt' = "guide`n"; 'Docs/Images/logo.png' = "logo`n" })
$move = Join-Path $work 'Move.zip'
New-FixtureZip $move ([ordered]@{ 'notes.txt' = "notes`n" })
$locked = Join-Path $work 'Locked.tar'
[IO.File]::WriteAllText((Join-Path $work 'kept.txt'), "kept`n")
& tar.exe -cf $locked -C $work kept.txt
if ($LASTEXITCODE -ne 0) { throw 'tar.exe did not make the TAR.' }

$started = [Collections.Generic.List[object]]::new()

function Start-ArcForge([string]$Archive) {
    $name = [IO.Path]::GetFileName($Archive)
    $app = Start-Process -FilePath $Application -ArgumentList "`"$Archive`"" -PassThru `
        -RedirectStandardError (Join-Path $Output "stderr-$name-$($started.Count).log")
    $started.Add($app)
    $instance = Wait-For "the window of $name" {
        # A second launch can hand the path to a process we already started.
        foreach ($owner in $started) {
            if ($owner.HasExited) { continue }
            $handle = [ArcForgeDesktop]::Find($owner.Id, $name, $false)
            if ($handle -ne [IntPtr]::Zero) {
                return [pscustomobject]@{ App = $owner; Window = $handle; Name = $name }
            }
        }
    } 30
    [ArcForgeDesktop]::MoveIntoView($instance.Window)
    # The title names the archive before its rows are listed; keys sent
    # then select nothing.
    Start-Sleep -Milliseconds 1500
    $instance
}

function Show-Window($Instance) {
    Wait-For "$($Instance.Name) in front" {
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $Instance.Window) {
            [void][ArcForgeDesktop]::SetForegroundWindow($Instance.Window)
        }
        [ArcForgeDesktop]::GetForegroundWindow() -eq $Instance.Window
    } | Out-Null
    Start-Sleep -Milliseconds 500
}

function Test-Staged($Instance) { [ArcForgeDesktop]::Title($Instance.Window).StartsWith('*') }

function Send-To($Instance, [string]$Chord) {
    Send-Chord $Instance.App.Id $Chord
    Start-Sleep -Milliseconds 400
}

# The review dialog that ArcForge shows over the window.
function Get-Review($Instance) {
    $found = $null
    foreach ($line in [ArcForgeDesktop]::Describe($Instance.App.Id)) {
        $parts = $line -split ' \| '
        if ($parts[0] -eq '#32770' -and $line -match "owner=$($Instance.Window.ToInt64())") {
            $found = [IntPtr][long](($parts | Where-Object { $_ -like 'handle=*' }) -replace 'handle=', '')
        }
    }
    $found
}

function Complete-Review($Instance, [bool]$Accept, [string]$Title) {
    $dialog = Wait-For "$Title review" { Get-Review $Instance } 30
    Wait-For "$Title review in front" {
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $dialog) { [void][ArcForgeDesktop]::SetForegroundWindow($dialog) }
        [ArcForgeDesktop]::GetForegroundWindow() -eq $dialog
    } | Out-Null
    Start-Sleep -Milliseconds 400
    Save-Frame $Instance.Window "$($Title.ToLowerInvariant())-review"
    Send-Chord $Instance.App.Id ($(if ($Accept) { 'Enter' } else { 'Escape' }))
    Wait-For "$Title review to close" { -not [ArcForgeWindowClose]::Exists($dialog) } 10 | Out-Null
    Start-Sleep -Milliseconds 800
    if (Get-Review $Instance) { throw "Another review opened after $Title closed the first: one key opened two." }
}

function Save-Archive($Instance, [string]$Title) {
    Show-Window $Instance
    Send-To $Instance 'Ctrl+S'
    Wait-For "$Title to finish" { -not (Test-Staged $Instance) } 30 | Out-Null
}

$sessionRoot = Join-Path ([IO.Path]::GetTempPath()) 'arcforge-sessions'
# Windows that did not close when asked and were stopped.
$killed = [Collections.Generic.List[string]]::new()

function Get-Sessions {
    if (-not (Test-Path -LiteralPath $sessionRoot)) { return @() }
    @(Get-ChildItem -LiteralPath $sessionRoot -Directory -Filter 'session-*' | ForEach-Object Name)
}

# Close the window as its close button does. A stopped process leaves its
# temporary session, and the next ArcForge would first ask to delete it.
function Stop-ArcForge($Instance, [switch]$KeepProcess) {
    if (-not $Instance -or $Instance.App.HasExited) { return }
    # A review left open would hold the close.
    $review = Get-Review $Instance
    if ($review) {
        [void][ArcForgeDesktop]::SetForegroundWindow($review)
        try { Send-Chord $Instance.App.Id 'Escape' } catch { }
        Start-Sleep -Milliseconds 500
    }
    [void][ArcForgeWindowClose]::Close($Instance.Window)
    if ($KeepProcess) {
        Wait-For "$($Instance.Name) to close" { -not [ArcForgeWindowClose]::Exists($Instance.Window) } 10 | Out-Null
        if ($Instance.App.HasExited) { throw 'Closing the target also exited the process owning the source.' }
        return
    }
    if ($Instance.App.WaitForExit(10000)) { return }
    $killed.Add($Instance.Name)
    Stop-Process -Id $Instance.App.Id -Force -ErrorAction SilentlyContinue
    $Instance.App.WaitForExit(10000) | Out-Null
    # Only this check's ArcForge runs here, so with none left the sessions
    # are its own.
    if (-not @($started | Where-Object { -not $_.HasExited }).Count) {
        foreach ($session in Get-Sessions) {
            Remove-Item -LiteralPath (Join-Path $sessionRoot $session) -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

$shell = New-Object -ComObject Shell.Application

# The File Explorer window that shows the folder, as the shell's own list
# of windows names it, as in the preview handler check. Its title is not
# the folder's name alone ("Inbox - File Explorer").
function Find-ShellWindow([string]$Folder) {
    foreach ($window in @($shell.Windows())) {
        try {
            if ($window.Document -and $window.Document.Folder.Self.Path -eq $Folder) { return $window }
        } catch { }
    }
    $null
}

function Find-FolderWindow([string]$Folder) {
    $window = Find-ShellWindow $Folder
    if ($window) { [IntPtr][long]$window.HWND }
}

# A File Explorer window of the folder, in front.
function Show-Explorer([string]$Folder, [string]$Select = $null) {
    $title = [IO.Path]::GetFileName($Folder)
    $explorerExe = Join-Path $env:SystemRoot 'explorer.exe'
    Start-Process -FilePath $explorerExe -ArgumentList "`"$Folder`""
    $handle = Wait-For "an Explorer window of $title" { Find-FolderWindow $Folder } 30
    if ($Select) {
        # explorer.exe /select left nothing selected on Windows Server 2025.
        # SVSI_SELECT | SVSI_DESELECTOTHERS | SVSI_ENSUREVISIBLE | SVSI_FOCUSED.
        Wait-For "Explorer to select $([IO.Path]::GetFileName($Select))" {
            $view = (Find-ShellWindow $Folder).Document
            $item = $view.Folder.ParseName([IO.Path]::GetFileName($Select))
            if ($item) { $view.SelectItem($item, 29) }
            @($view.SelectedItems()) | Where-Object { $_.Path -eq $Select }
        } 30 | Out-Null
    }
    Wait-For "Explorer in front" {
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $handle) { [void][ArcForgeDesktop]::SetForegroundWindow($handle) }
        [ArcForgeDesktop]::GetForegroundWindow() -eq $handle
    } | Out-Null
    Start-Sleep -Milliseconds 1200
    $handle
}

# Select the file in Explorer and copy it. Explorer selects it a moment
# after its window shows, and Ctrl+C before that copies nothing.
function Copy-InExplorer([string]$Folder, [string]$File) {
    $window = Show-Explorer $Folder $File
    Wait-For 'Explorer to put the file on the clipboard' {
        $files = @([ArcForgeClipboardFiles]::Files())
        if ($files -contains $File) { return , $files }
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $window) { [void][ArcForgeDesktop]::SetForegroundWindow($window) }
        Send-Chord 0 'Ctrl+C'
        Start-Sleep -Milliseconds 700
    } 30
}

function Get-Entries([string]$Archive) { @((Read-ZipEntries $Archive).entries | ForEach-Object { $_[0] } | Sort-Object) }

$failures = 0

# What the screen, the windows and the clipboard hold when a step fails,
# before its windows are stopped.
function Get-FailureState {
    $script:failures += 1
    $frames = [Collections.Generic.List[string]]::new()
    $windows = [Collections.Generic.List[string]]::new()
    $foreground = [ArcForgeDesktop]::GetForegroundWindow()
    foreach ($app in $started) {
        if ($app.HasExited) { continue }
        foreach ($line in [ArcForgeDesktop]::Describe($app.Id)) { $windows.Add("$($app.Id): $line") }
    }
    if ($foreground -ne [IntPtr]::Zero) {
        $name = "failed-$($script:failures)"
        try { Save-Frame $foreground $name; $frames.Add("$name.png") } catch { }
    }
    [ordered]@{
        foreground = [ArcForgeDesktop]::Title($foreground)
        windows = $windows
        clipboard_formats = [ArcForgeClipboardFiles]::Formats()
        clipboard_files = [ArcForgeClipboardFiles]::Files()
        transfers = @(Get-Sessions | ForEach-Object {
            $sessionPath = Join-Path $sessionRoot $_
            Get-ChildItem -LiteralPath $sessionPath -Directory | ForEach-Object {
                if (Test-Path -LiteralPath (Join-Path $_.FullName 'transfer.json')) {
                    [ordered]@{
                        session = [IO.Path]::GetFileName($sessionPath)
                        directory = $_.Name
                        records = @(Get-ChildItem -LiteralPath $_.FullName -Name)
                    }
                }
            }
        })
        frames = $frames
    }
}

# A step whose windows run records its state here as it fails, before
# they are stopped.
$lastFailure = $null

function Invoke-Step([string]$Name, [scriptblock]$Body) {
    $script:lastFailure = $null
    $stopped = $killed.Count
    try {
        $observed = & $Body
        if ($killed.Count -gt $stopped) {
            throw "ArcForge did not close when asked: $(@($killed)[$stopped..($killed.Count - 1)] -join ', ')."
        }
        $report.steps.Add([ordered]@{ step = $Name; result = 'passed'; observed = $observed; sessions_after = @(Get-Sessions) })
    } catch {
        $state = if ($script:lastFailure) { $script:lastFailure } else { Get-FailureState }
        $report.problems.Add("${Name}: $($_.Exception.Message)")
        $report.steps.Add([ordered]@{ step = $Name; result = 'failed'; error = $_.Exception.Message; state = $state })
    }
}

# The checks that ran before this one in the job may have stopped an
# ArcForge, whose session the first window here would offer to delete,
# and that question is not the review this check answers. With no ArcForge
# running, every session left is stale.
if (@(Get-Process -Name arcforge -ErrorAction SilentlyContinue).Count) {
    throw 'Another ArcForge is running; this check needs the desktop to itself.'
}
$report['stale_sessions_removed'] = @(Get-Sessions)
foreach ($session in $report['stale_sessions_removed']) {
    Remove-Item -LiteralPath (Join-Path $sessionRoot $session) -Recurse -Force
}

try {
    Invoke-Step 'Explorer copies a file and ArcForge pastes it as Add' {
        $copied = @(Copy-InExplorer $explorer $outside)
        $window = Start-ArcForge $target
        try {
            Show-Window $window
            Send-To $window 'Ctrl+V'
            Complete-Review $window $true 'Paste'
            Wait-For 'the paste to be staged' { Test-Staged $window } | Out-Null
            Save-Archive $window 'Paste save'
            $entries = Get-Entries $target
            if (($entries -join ',') -ne 'Outside.txt,target.txt') { throw "Target.zip holds $($entries -join ', ')." }
            [ordered]@{ clipboard = $copied; archive = $entries }
        } catch { $script:lastFailure = Get-FailureState; throw } finally { Stop-ArcForge $window }
    }

    Invoke-Step 'ArcForge copies a folder and Explorer pastes it' {
        $window = Start-ArcForge $out
        try {
            Show-Window $window
            [void][ArcForgeClipboardFiles]::Clear()
            Send-To $window 'Ctrl+A'
            Send-To $window 'Ctrl+C'
            Start-Sleep -Milliseconds 1500
            Save-Frame $window.Window 'copy-source'
            if (@([ArcForgeClipboardFiles]::Files()).Count -ne 0) { throw 'Files went on the clipboard before Explorer came to the front.' }
            $inboxWindow = Show-Explorer $inbox
            $offered = @(Wait-For 'ArcForge to put the files on the clipboard' {
                $files = [ArcForgeClipboardFiles]::Files()
                if ($files -and $files.Count -gt 0) { , $files }
            } 30)
            if ($offered.Count -ne 1 -or [IO.Path]::GetFileName($offered[0]) -ne 'Docs') { throw "The clipboard holds $($offered -join ', ')." }
            Send-Chord 0 'Ctrl+V'
            $pasted = Join-Path $inbox 'Docs'
            Wait-For 'Explorer to paste the folder' {
                $logo = Join-Path $pasted 'Images/logo.png'
                (Test-Path -LiteralPath $logo) -and ([IO.File]::ReadAllText($logo) -eq "logo`n")
            } 30 | Out-Null
            if ([IO.File]::ReadAllText((Join-Path $pasted 'guide.txt')) -ne "guide`n") { throw 'guide.txt differs.' }
            Start-Sleep -Milliseconds 800
            Save-Frame $inboxWindow 'pasted-in-explorer'
            [ordered]@{ clipboard = $offered; history_excluded = [ArcForgeClipboardFiles]::ExcludedFromHistory() }
        } catch { $script:lastFailure = Get-FailureState; throw } finally { Stop-ArcForge $window }
    }

    Invoke-Step 'A cut moves between ArcForge windows only after the save' {
        $original = (Get-FileHash -LiteralPath $move).Hash
        $source = Start-ArcForge $move
        $other = $null
        try {
            Show-Window $source
            Send-To $source 'Ctrl+A'
            Send-To $source 'Ctrl+X'
            Save-Frame $source.Window 'cut-source'
            # Another ArcForge window can request the items by their clipboard
            # text. The file list is prepared when focus leaves the app.
            Wait-For 'the cut entry name on the clipboard' {
                (Get-Clipboard -Raw -ErrorAction SilentlyContinue) -ceq 'notes.txt'
            } 30 | Out-Null
            $other = Start-ArcForge $target
            Show-Window $other
            Send-To $other 'Ctrl+V'
            Complete-Review $other $false 'Cancel'
            if (Test-Staged $other) { throw 'Cancel staged the paste.' }
            Show-Window $other
            Send-To $other 'Ctrl+V'
            Complete-Review $other $true 'Move'
            Wait-For 'the paste to be staged' { Test-Staged $other } | Out-Null
            Start-Sleep -Seconds 2
            if (Test-Staged $source) { throw 'The source staged the removal before the target saved.' }
            if ((Get-FileHash -LiteralPath $move).Hash -ne $original) { throw 'Move.zip changed.' }
            Save-Archive $other 'Target save'
            if ((Get-Entries $target) -notcontains 'notes.txt') { throw 'Target.zip lacks notes.txt.' }
            Wait-For 'the source to stage the removal' { Test-Staged $source } 30 | Out-Null
            Show-Window $source
            Save-Frame $source.Window 'cut-removal-staged'
            if ((Get-FileHash -LiteralPath $move).Hash -ne $original) { throw 'Move.zip changed before its own save.' }
            Save-Archive $source 'Source save'
            $left = @(Get-Entries $move)
            if ($left.Count -ne 0) { throw "Move.zip still holds $($left -join ', ')." }
            [ordered]@{ target = Get-Entries $target; source = $left }
        } catch { $script:lastFailure = Get-FailureState; throw } finally {
            try { Stop-ArcForge $other -KeepProcess:($other -and $other.App.Id -eq $source.App.Id) }
            finally { Stop-ArcForge $source }
        }
    }

    Invoke-Step 'An archive that cannot be changed refuses the paste' {
        $original = (Get-FileHash -LiteralPath $locked).Hash
        $null = Copy-InExplorer $explorer $outside
        $window = Start-ArcForge $locked
        try {
            Show-Window $window
            Send-To $window 'Ctrl+V'
            Start-Sleep -Seconds 2
            if ((Get-Review $window) -or (Test-Staged $window)) { throw 'The TAR took the paste.' }
            if ((Get-FileHash -LiteralPath $locked).Hash -ne $original) { throw 'Locked.tar changed.' }
            Save-Frame $window.Window 'tar-refuses-paste'
            [ordered]@{ title = [ArcForgeDesktop]::Title($window.Window) }
        } catch { $script:lastFailure = Get-FailureState; throw } finally { Stop-ArcForge $window }
    }

    if ($report.problems.Count -eq 0) { $report.status = 'passed' }
} catch {
    $report.problems.Add($_.Exception.Message)
} finally {
    foreach ($app in $started) {
        if (-not $app.HasExited) { Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue }
    }
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'report.json') -Encoding utf8
    $report | ConvertTo-Json -Depth 8
}
if ($report.status -ne 'passed') { exit 1 }
