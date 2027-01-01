param([Parameter(Mandatory)][string]$Application, [Parameter(Mandatory)][string]$Output, [switch]$UnmarkedFolder, [switch]$VirtualFile,
    [switch]$StopDuringWrite, [switch]$ChangeDuringDrag, [long]$PartBytes = 256MB)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_ACTIONS -ne 'true' -or -not [Environment]::UserInteractive) {
    throw 'This replay needs a dedicated interactive GitHub-hosted desktop.'
}
Add-Type -AssemblyName System.Drawing.Common
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName WindowsBase
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class DropDesktop {
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    delegate bool Visit(IntPtr hwnd, IntPtr parameter);
    [DllImport("user32.dll")] static extern bool EnumWindows(Visit visitor, IntPtr parameter);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, StringBuilder name, int capacity);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, StringBuilder name, int capacity);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hwnd, int show);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr dpiContext);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);

    public static IntPtr Find(int process, string title, string windowClass) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, ignored) => {
            if (!IsWindowVisible(window)) return true;
            GetWindowThreadProcessId(window, out uint pid);
            if (process != 0 && pid != process) return true;
            var text = new StringBuilder(240);
            GetWindowText(window, text, text.Capacity);
            if (text.ToString().IndexOf(title, StringComparison.Ordinal) < 0) return true;
            var type = new StringBuilder(60);
            GetClassName(window, type, type.Capacity);
            if (windowClass != "" && type.ToString() != windowClass) return true;
            found = window;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    public static IntPtr RootAt(int x, int y) {
        return GetAncestor(WindowFromPoint(new Point { X = x, Y = y }), 2);
    }

    public static bool Hits(IntPtr window, int x, int y) {
        return RootAt(x, y) == window;
    }

    public static bool IsHostedOverlay(IntPtr window, string title) {
        var name = new StringBuilder(240);
        var kind = new StringBuilder(60);
        GetWindowText(window, name, name.Capacity);
        GetClassName(window, kind, kind.Capacity);
        return kind.ToString() == "Windows.UI.Core.CoreWindow" &&
            name.ToString().Trim().Equals(title, StringComparison.OrdinalIgnoreCase);
    }

    public static string[] Dialogs() {
        var found = new System.Collections.Generic.List<string>();
        EnumWindows((window, ignored) => {
            if (!IsWindowVisible(window)) return true;
            var kind = new StringBuilder(60);
            GetClassName(window, kind, kind.Capacity);
            if (kind.ToString() == "#32770" || kind.ToString() == "OperationStatusWindow") found.Add(Describe(window));
            return true;
        }, IntPtr.Zero);
        return found.ToArray();
    }

    public static string Describe(IntPtr window) {
        var name = new StringBuilder(240);
        var kind = new StringBuilder(60);
        GetWindowText(window, name, name.Capacity);
        GetClassName(window, kind, kind.Capacity);
        return String.Format("0x{0:x} {1} {2}", window.ToInt64(), kind, name);
    }
}
'@

# The probe runs in the scope of Wait-For. Keep the wait description
# distinct from the archive item name in Drag-Row.
function Wait-For([string]$Description, [scriptblock]$Probe) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 25) {
        $result = & $Probe
        if ($result) { return $result }
        Start-Sleep -Milliseconds 100
    }
    throw "Timed out waiting for $Description."
}

function Capture-Desktop([string]$Path) {
    $bitmap = [Drawing.Bitmap]::new($width, $height)
    try {
        $drawing = [Drawing.Graphics]::FromImage($bitmap)
        try {
            $drawing.CopyFromScreen(0, 0, 0, 0, [Drawing.Size]::new($width, $height))
            $bitmap.Save($Path, [Drawing.Imaging.ImageFormat]::Png)
        } finally { $drawing.Dispose() }
    } finally { $bitmap.Dispose() }
}

function Test-StagedDrop {
    if (Get-ChildItem -LiteralPath $private.FullName -Recurse -Filter 'copy-*' -Directory -ErrorAction SilentlyContinue) {
        return $true
    }
    foreach ($record in Get-ChildItem -LiteralPath $private.FullName -Recurse -Filter work.json -File -ErrorAction SilentlyContinue) {
        $contents = Get-Content -LiteralPath $record.FullName -Raw -ErrorAction SilentlyContinue
        if ($contents -match '"purpose"\s*:\s*"(?:archive-drop|virtual-file)"') { return $true }
    }
    return $false
}

function Find-DropPoint([IntPtr]$Window) {
    $rect = [DropDesktop+Rect]::new()
    if (-not [DropDesktop]::GetWindowRect($Window, [ref]$rect)) { return }
    foreach ($vertical in .4, .55, .7) {
        foreach ($horizontal in .91, .81, .71) {
            $px = [int]($rect.Left + ($rect.Right - $rect.Left) * $horizontal)
            $py = [int]($rect.Top + ($rect.Bottom - $rect.Top) * $vertical)
            if ([DropDesktop]::Hits($Window, $px, $py)) { return [Drawing.Point]::new($px, $py) }
        }
    }
}

# Wait until the source row and an Explorer drop point stay exposed. Close
# the hosted runner's first-run prompts that can cover them.
function Wait-DropPoint([int]$x, [int]$y, [string]$trial, [switch]$Capture) {
    # Check exposure with the pointer already hovering over the source.
    # Moving from Explorer can activate a different window on these hosts.
    if (-not [DropDesktop]::SetCursorPos($x, $y)) { throw 'Could not move to the archive row.' }
    $exposed = [Diagnostics.Stopwatch]::new()
    $dismissed = [Collections.Generic.HashSet[IntPtr]]::new()
    try {
        Wait-For 'stable ArcForge and Explorer input points' {
            $covering = [DropDesktop]::RootAt($x, $y)
            $foreground = [DropDesktop]::GetForegroundWindow()
            if ($covering -eq $source -and $foreground -ne $source) {
                $covering = $foreground
            }
            if ([DropDesktop]::IsHostedOverlay($covering, 'Microsoft account')) {
                $exposed.Reset()
                if ($dismissed.Add($covering)) {
                    Write-Output 'Closing the hosted Explorer first-run account prompt.' | Out-Host
                    $null = [DropDesktop]::PostMessage($covering, 16, [IntPtr]::Zero, [IntPtr]::Zero)
                }
                return
            }
            if ([DropDesktop]::IsHostedOverlay($covering, 'Start')) {
                $exposed.Reset()
                if ($dismissed.Add($covering)) {
                    Write-Output 'Dismissing the hosted Start menu.' | Out-Host
                    $null = [DropDesktop]::SetForegroundWindow($covering)
                    [DropDesktop]::keybd_event(27, 0, 0, [UIntPtr]::Zero)
                    [DropDesktop]::keybd_event(27, 0, 2, [UIntPtr]::Zero)
                }
                return
            }
            if ($foreground -ne $source) {
                $exposed.Reset()
                $null = [DropDesktop]::SetForegroundWindow($source)
                return
            }
            $point = Find-DropPoint $explorer
            if ($covering -ne $source -or $null -eq $point) {
                $exposed.Reset()
                return
            }
            if (-not $exposed.IsRunning) { $exposed.Start() }
            if ($exposed.ElapsedMilliseconds -le 1200) { return }
            if ($Capture) { Capture-Desktop (Join-Path $Output "explorer-ready-$trial.png") }
            # A popup during capture invalidates readiness, not a gesture.
            # Mouse down occurs exactly once after this bounded wait.
            if ([DropDesktop]::GetForegroundWindow() -ne $source -or
                -not [DropDesktop]::Hits($source, $x, $y) -or
                -not [DropDesktop]::Hits($explorer, $point.X, $point.Y)) {
                $exposed.Reset()
                return
            }
            $point
        }
    } catch {
        Capture-Desktop (Join-Path $Output "explorer-obscured-$trial.png")
        $hit = [DropDesktop]::Describe([DropDesktop]::RootAt($x, $y))
        $foreground = [DropDesktop]::Describe([DropDesktop]::GetForegroundWindow())
        throw "ArcForge or Explorer did not stay exposed for trial $trial. Source point $x,$y hits $hit. Foreground: $foreground."
    }
}

$null = [DropDesktop]::SetThreadDpiAwarenessContext([IntPtr](-4))
$null = New-Item -ItemType Directory -Path $Output
$private = New-Item -ItemType Directory -Path (Join-Path $Output 'private')
$profile = New-Item -ItemType Directory -Path (Join-Path $Output 'profile')
$destination = New-Item -ItemType Directory -Path (Join-Path $Output 'Explorer Drop Target')
$archive = Join-Path $Output 'Archive drag.zip'
$rootName = if ($StopDuringWrite) { 'Large Payload' } elseif ($VirtualFile) { 'Guide.txt' } else { 'Bundle Notes' }
$path = if ($VirtualFile -or $StopDuringWrite) { 'Guide.txt' } else { 'Bundle Notes/Sub/Guide.txt' }
$marked = -not ($VirtualFile -or $UnmarkedFolder -or $StopDuringWrite)
$payload = "ArcForge archive drag fixture`n"
$zone = "[ZoneTransfer]`r`nZoneId=3`r`n"
$zip = [IO.Compression.ZipFile]::Open($archive, [IO.Compression.ZipArchiveMode]::Create)
try {
    if ($StopDuringWrite) {
        # Parts of zeros: a small ZIP whose drop takes seconds to write.
        $zeros = [byte[]]::new(8MB)
        for ($part = 1; $part -le 4; $part++) {
            $stream = $zip.CreateEntry("Large Payload/Part $part.bin").Open()
            try {
                for ($written = 0; $written -lt $PartBytes; $written += $zeros.Length) {
                    $stream.Write($zeros, 0, $zeros.Length)
                }
            } finally { $stream.Dispose() }
        }
    } elseif (-not $VirtualFile) { $null = $zip.CreateEntry('Bundle Notes/Empty/') }
    $entry = $zip.CreateEntry($path)
    $stream = $entry.Open()
    try {
        $bytes = [Text.Encoding]::UTF8.GetBytes($payload)
        $stream.Write($bytes, 0, $bytes.Length)
    } finally { $stream.Dispose() }
} finally { $zip.Dispose() }
if ($marked) { Set-Content -LiteralPath $archive -Stream Zone.Identifier -Value $zone -NoNewline }
$original = (Get-FileHash -LiteralPath $archive).Hash
$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Application).Path)
$start.UseShellExecute = $false
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
$start.Environment['ARCFORGE_TRACE_EXPLORER_COPY'] = '1'
$start.Environment['ARCFORGE_PORTABLE_HOME'] = $profile.FullName
$start.Environment['TMP'] = $private.FullName
$start.Environment['TEMP'] = $private.FullName
$start.ArgumentList.Add($archive)
$process = [Diagnostics.Process]::Start($start)
$diagnostics = @($process.StandardOutput.ReadToEndAsync(), $process.StandardError.ReadToEndAsync())
$explorer = [IntPtr]::Zero
try {
    $source = Wait-For 'the ArcForge window' {
        if ($process.HasExited) { throw "ArcForge exited during launch with $($process.ExitCode)." }
        $found = [DropDesktop]::Find($process.Id, 'Archive drag.zip', '')
        if ($found -ne [IntPtr]::Zero) { $found }
    }
    Start-Process explorer.exe -ArgumentList ('/n,"' + $destination.FullName + '"')
    $explorer = Wait-For 'the visible Explorer fixture folder' {
        $found = [DropDesktop]::Find(0, $destination.Name, 'CabinetWClass')
        if ($found -ne [IntPtr]::Zero) { $found }
    }
    $width = [DropDesktop]::GetSystemMetrics(0)
    $height = [DropDesktop]::GetSystemMetrics(1)
    $null = [DropDesktop]::ShowWindow($source, 9)
    $null = [DropDesktop]::ShowWindow($explorer, 9)
    # A hosted runner can open a WSL update console after Explorer starts.
    # Keep both fixture windows above it without closing an unrelated process.
    $topmost = [IntPtr](-1)
    $null = [DropDesktop]::SetWindowPos($explorer, $topmost, [int]($width * .52), 55, [int]($width * .46), ($height - 130), 0x50)
    $null = [DropDesktop]::SetWindowPos($source, $topmost, 0, 40, [int]($width * .71), ($height - 110), 0x50)
    $automation = [System.Windows.Automation.AutomationElement]
    $contents = [System.Windows.Automation.PropertyCondition]::new($automation::NameProperty, 'Archive contents')
    $file = Join-Path $destination.FullName $path
    $empty = Join-Path $destination.FullName 'Bundle Notes/Empty'
    $existing = "Original destination file`n"
    if ($StopDuringWrite) {
        # Drop a folder of large parts, press Esc while ArcForge still writes
        # them for Explorer, and record what the destination keeps.
        $texts = [System.Windows.Automation.PropertyCondition]::new($automation::ControlTypeProperty,
            [System.Windows.Automation.ControlType]::Text)
        function Read-Texts {
            @($automation::FromHandle($source).FindAll([System.Windows.Automation.TreeScope]::Descendants, $texts) |
                ForEach-Object { $_.Current.Name })
        }
        function Drag-Row([string]$Name, [string]$Scene) {
            $null = [DropDesktop]::SetForegroundWindow($source)
            $row = Wait-For "the $Name row" {
                $list = $automation::FromHandle($source).FindFirst([System.Windows.Automation.TreeScope]::Descendants, $contents)
                if ($null -eq $list) { return }
                $list.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) |
                    Where-Object { $_.Current.Name -eq $Name -or $_.Current.Name.StartsWith("$Name, ", [StringComparison]::Ordinal) } |
                    Select-Object -First 1
            }
            $bounds = $row.Current.BoundingRectangle
            $x = [int]($bounds.Left + [Math]::Min(66, $bounds.Width / 2))
            $y = [int]($bounds.Top + $bounds.Height / 2)
            $point = Wait-DropPoint $x $y $Scene
            Write-Output "Dragging $Name from $x,$y to $($point.X),$($point.Y)" | Out-Host
            [DropDesktop]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
            try {
                Start-Sleep -Milliseconds 170
                for ($step = 1; $step -le 15; $step++) {
                    $null = [DropDesktop]::SetCursorPos([int]($x + ($point.X - $x) * $step / 15), [int]($y + ($point.Y - $y) * $step / 15))
                    Start-Sleep -Milliseconds 62
                }
                Start-Sleep -Milliseconds 700
                if (-not [DropDesktop]::Hits($explorer, $point.X, $point.Y)) { throw 'Explorer lost the held drop point.' }
            } finally { [DropDesktop]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero) }
        }

        Drag-Row $rootName 'stop'
        $writing = '^Extracting dropped items · (\d+) of 4$'
        $reading = $null
        $clock = [Diagnostics.Stopwatch]::StartNew()
        while ($null -eq $reading -and $clock.Elapsed.TotalSeconds -lt 90) {
            # Stop once a part is complete and the next one is still written.
            foreach ($text in Read-Texts) {
                if ($text -match $writing -and [int]$Matches[1] -in 1..3) { $reading = $text }
            }
            if ($null -eq $reading) { Start-Sleep -Milliseconds 100 }
        }
        if ($null -eq $reading) {
            Capture-Desktop (Join-Path $Output 'explorer-stop-not-reached.png')
            throw "ArcForge did not show the drop writing its second part. Texts: $((Read-Texts) -join ' | ')"
        }
        if (-not (Read-Texts | Where-Object { $_ -eq 'Esc to stop' })) { throw 'The status row did not offer Esc to stop.' }
        Capture-Desktop (Join-Path $Output 'explorer-stop-writing.png')
        $null = [DropDesktop]::SetForegroundWindow($source)
        [DropDesktop]::keybd_event(27, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 180
        [DropDesktop]::keybd_event(27, 0, 2, [UIntPtr]::Zero)
        Write-Output "Pressed Esc while the status row read: $reading"
        try {
            $null = Wait-For 'the drop to end and its private copy to go after Esc' {
                -not (Read-Texts | Where-Object { $_ -match $writing -or $_ -eq 'Esc to stop' }) -and -not (Test-StagedDrop)
            }
        } catch {
            Capture-Desktop (Join-Path $Output 'explorer-stop-did-not-end.png')
            throw
        }
        Start-Sleep -Milliseconds 1500
        $kept = @(Get-ChildItem -LiteralPath $destination.FullName -Recurse -Force | ForEach-Object {
            [ordered]@{
                path = [IO.Path]::GetRelativePath($destination.FullName, $_.FullName)
                size = if ($_.PSIsContainer) { $null } else { $_.Length }
            }
        })
        $dialogs = @([DropDesktop]::Dialogs())
        # The visible text is hidden from UIA to avoid duplicate speech.
        # AccessKit exposes the announcement as a status bar.
        $statusBars = [System.Windows.Automation.PropertyCondition]::new(
            $automation::ControlTypeProperty, [System.Windows.Automation.ControlType]::StatusBar)
        $status = @($automation::FromHandle($source).FindAll(
            [System.Windows.Automation.TreeScope]::Descendants, $statusBars) |
            ForEach-Object { $_.Current.Name })
        Capture-Desktop (Join-Path $Output 'explorer-after-stop.png')
        foreach ($item in $kept) { Write-Output "Kept $($item.path) $($item.size)" }
        Write-Output "Status after Esc: $($status -join ' | ')"
        Write-Output "Shell dialogs after Esc: $($dialogs -join ' | ')"
        if ($status -cnotcontains 'Canceled the drop') { throw 'ArcForge did not confirm the stopped write.' }
        if ($kept.Count -ne 0) { throw 'Explorer received files after Esc interrupted staging.' }
        if ((Get-FileHash -LiteralPath $archive).Hash -cne $original) { throw 'Esc changed the source archive.' }
        if ($process.HasExited) { throw "ArcForge exited with $($process.ExitCode)." }
        # The workspace stays usable: a second, small drop still arrives.
        Drag-Row 'Guide.txt' 'second'
        $file = Join-Path $destination.FullName 'Guide.txt'
        try {
            $null = Wait-For 'the small drop after Esc' {
                try { [IO.File]::ReadAllText($file) -ceq $payload } catch { $false }
            }
            # Explorer can publish the bytes before updating its file list.
            # Do not capture an empty destination or an active progress row.
            $items = [System.Windows.Automation.PropertyCondition]::new(
                $automation::ControlTypeProperty, [System.Windows.Automation.ControlType]::ListItem)
            $null = Wait-For 'Guide in the destination window and the end of the second drag' {
                if (Read-Texts | Where-Object { $_ -eq 'Esc to stop' }) { return }
                # UI Automation can invalidate Explorer's list during a refresh.
                # Ask for a fresh root on the next poll. The same 25-second
                # deadline and visible list item are still required.
                try {
                    $root = $automation::FromHandle($explorer)
                    $visible = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $items)
                } catch [System.Management.Automation.MethodInvocationException] {
                    Write-Warning "Explorer list unavailable during refresh: $($_.Exception.GetBaseException().Message)"
                    return
                }
                $visible |
                    Where-Object { -not $_.Current.IsOffscreen -and $_.Current.Name -cin 'Guide', 'Guide.txt' } |
                    Select-Object -First 1
            }
        } catch {
            Capture-Desktop (Join-Path $Output 'explorer-second-drop-failed.png')
            throw
        }
        if ((Get-FileHash -LiteralPath $archive).Hash -cne $original) { throw 'The second drop changed the source archive.' }
        Capture-Desktop (Join-Path $Output 'explorer-after-second-drop.png')
        $arrived = @(Get-ChildItem -LiteralPath $destination.FullName -Force -ErrorAction Stop)
        if ($arrived.Count -ne 1 -or $arrived[0].Name -cne 'Guide.txt' -or $arrived[0].PSIsContainer) {
            throw "Unexpected destination after second drop: $($arrived.Name -join ', ')"
        }
        [ordered]@{
            part_bytes = $PartBytes
            status_row_before_esc = $reading
            status_after_esc = $status
            shell_dialogs_after_esc = $dialogs
            kept = $kept
            after_second_drop = @($arrived[0].Name)
        } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $Output 'stop-result.json')
        Write-Output 'Esc ended the write, the ZIP is unchanged, and a second drop delivered Guide.txt.'
        return
    }
    if ($ChangeDuringDrag) {
        # A second valid ZIP with the same member path but different bytes.
        # Replace only the test ZIP created in this run's private output.
        $replacement = Join-Path $Output 'replacement.zip'
        $backup = Join-Path $Output 'original.zip'
        $next = [IO.Compression.ZipFile]::Open($replacement, [IO.Compression.ZipArchiveMode]::Create)
        try {
            $writer = [IO.StreamWriter]::new($next.CreateEntry($path).Open())
            try { $writer.Write('A different document with the same name.') }
            finally { $writer.Dispose() }
        } finally { $next.Dispose() }
        $replacementHash = (Get-FileHash -LiteralPath $replacement).Hash
    }
    for ($trial = 1; $trial -le 5; $trial++) {
        $conflict = $trial -ge 4
        if ($trial -eq 4) {
            $null = [IO.Directory]::CreateDirectory((Split-Path -Parent $file))
            if (-not $VirtualFile) { $null = [IO.Directory]::CreateDirectory($empty) }
            [IO.File]::WriteAllText($file, $existing)
        }
        $null = [DropDesktop]::SetForegroundWindow($source)
        $row = Wait-For 'the source archive folder row' {
            $list = $automation::FromHandle($source).FindFirst([System.Windows.Automation.TreeScope]::Descendants, $contents)
            if ($null -eq $list) { return }
            $list.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) |
                Where-Object { $_.Current.Name -eq $rootName -or $_.Current.Name.StartsWith("$rootName, ", [StringComparison]::Ordinal) } |
                Select-Object -First 1
        }
        $bounds = $row.Current.BoundingRectangle
        $x = [int]($bounds.Left + [Math]::Min(66, $bounds.Width / 2))
        $y = [int]($bounds.Top + $bounds.Height / 2)
        $dropPoint = Wait-DropPoint $x $y $trial -Capture
        $dropX = $dropPoint.X
        $dropY = $dropPoint.Y
        Write-Output "Trial $trial from $x,$y to $dropX,$dropY"
        [DropDesktop]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
        try {
            Start-Sleep -Milliseconds 170
            for ($step = 1; $step -le 15; $step++) {
                $null = [DropDesktop]::SetCursorPos([int]($x + ($dropX - $x) * $step / 15), [int]($y + ($dropY - $y) * $step / 15))
                Start-Sleep -Milliseconds 62
            }
            Start-Sleep -Milliseconds 700
            if (-not [DropDesktop]::Hits($explorer, $dropX, $dropY)) {
                $dropPoint = Find-DropPoint $explorer
                if ($null -eq $dropPoint) { throw 'Explorer lost the held drop point.' }
                $dropX = $dropPoint.X
                $dropY = $dropPoint.Y
                $null = [DropDesktop]::SetCursorPos($dropX, $dropY)
                Start-Sleep -Milliseconds 250
                if (-not [DropDesktop]::Hits($explorer, $dropX, $dropY)) { throw 'The covered Explorer file area did not stay exposed.' }
            }
            $destinationChanged = if ($conflict) {
                [IO.File]::ReadAllText($file) -cne $existing
            } else {
                [bool](Get-ChildItem -LiteralPath $destination.FullName -Force)
            }
            Capture-Desktop (Join-Path $Output "explorer-held-$trial.png")
            if ($destinationChanged -or (Test-StagedDrop)) {
                throw 'The held gesture wrote a file before release.'
            }
            if ($ChangeDuringDrag) {
                [IO.File]::Replace($replacement, $archive, $backup)
            } elseif ($trial -eq 2) {
                [DropDesktop]::keybd_event(27, 0, 0, [UIntPtr]::Zero)
                Start-Sleep -Milliseconds 180
                [DropDesktop]::keybd_event(27, 0, 2, [UIntPtr]::Zero)
                Start-Sleep -Milliseconds 320
            }
        } finally { [DropDesktop]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero) }
        if ($ChangeDuringDrag) {
            $record = [ordered]@{
                status = 'failed'
                original = $original
                replacement = $replacementHash
                notice = @()
            }
            try {
                $record.notice = @(Wait-For 'a rejection from the original ArcForge window' {
                    $dialog = [DropDesktop]::Find($process.Id, '', '#32770')
                    foreach ($handle in @($dialog, $source)) {
                        if ($handle -eq [IntPtr]::Zero) { continue }
                        $automation::FromHandle($handle).FindAll(
                            [System.Windows.Automation.TreeScope]::Descendants,
                            [System.Windows.Automation.Condition]::TrueCondition) |
                            ForEach-Object { $_.Current.Name } |
                            Where-Object { $_ -match 'changed|reopen|could not be extracted' }
                    }
                })
                $null = Wait-For 'the failed drop to release its private files' { -not (Test-StagedDrop) }
                Start-Sleep -Milliseconds 1500
                $record.destination_items = @(Get-ChildItem -LiteralPath $destination.FullName -Recurse -Force |
                    ForEach-Object { [IO.Path]::GetRelativePath($destination.FullName, $_.FullName) })
                if ($record.destination_items.Count -or (Test-StagedDrop)) { throw 'A stale drop left output or private staging.' }
                if ($process.HasExited -or (Get-FileHash -LiteralPath $archive).Hash -cne $replacementHash -or
                    (Get-FileHash -LiteralPath $backup).Hash -cne $original) {
                    throw 'The source change did not preserve both ZIP files and the live window.'
                }
                $record.status = 'passed'
            } finally {
                $record.shell_dialogs = @([DropDesktop]::Dialogs())
                $record.staging_present = Test-StagedDrop
                $record.observed_paths = @(Get-ChildItem -LiteralPath $destination.FullName -Recurse -Force |
                    ForEach-Object { [IO.Path]::GetRelativePath($destination.FullName, $_.FullName) })
                Capture-Desktop (Join-Path $Output 'explorer-after-source-change.png')
                $record | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $Output 'changed-source.json')
            }
            break
        }
        if ($conflict) {
            try {
                $question = Wait-For 'Explorer to ask about the preexisting file' {
                    $title = if ($VirtualFile) { 'Copy File' } else { 'Replace or Skip Files' }
                    $dialog = [DropDesktop]::Find(0, $title, '')
                    if ($dialog -ne [IntPtr]::Zero) { $dialog }
                }
                if ([IO.File]::ReadAllText($file) -cne $existing) {
                    throw 'Explorer replaced the destination before it asked about the file.'
                }
                Capture-Desktop (Join-Path $Output "explorer-conflict-$trial.png")
                if ($trial -eq 4) {
                    $null = [DropDesktop]::PostMessage($question, 16, [IntPtr]::Zero, [IntPtr]::Zero)
                } else {
                    $action = Wait-For 'the Replace choice' {
                        $dialog = $automation::FromHandle($question)
                        foreach ($choice in $dialog.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                                [System.Windows.Automation.Condition]::TrueCondition)) {
                            if ($choice.Current.Name -notmatch '^(Replace the file in the destination|Copy and Replace)(?:$|\s)') {
                                continue
                            }
                            $invoke = $null
                            if ($choice.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$invoke)) {
                                return $invoke
                            }
                        }
                    }
                    $action.Invoke()
                }
                $null = Wait-For 'Explorer to dismiss the conflict question' {
                    $title = if ($VirtualFile) { 'Copy File' } else { 'Replace or Skip Files' }
                    [DropDesktop]::Find(0, $title, '') -eq [IntPtr]::Zero
                }
            } catch {
                Capture-Desktop (Join-Path $Output "explorer-conflict-failed-$trial.png")
                throw
            }
        }
        if ($trial -eq 2) {
            Start-Sleep -Milliseconds 550
            if ((Get-ChildItem -LiteralPath $destination.FullName -Force) -or
                (Test-StagedDrop)) {
                throw 'Escape left output or private staging.'
            }
            Write-Output 'Verified cancellation without staging or destination output.'
        } elseif ($trial -eq 4) {
            $null = Wait-For 'cleanup of private staging after canceling the conflict' { -not (Test-StagedDrop) }
            if ([IO.File]::ReadAllText($file) -cne $existing) { throw 'Cancel changed the preexisting file.' }
            # Drag again to the very file whose replacement we just canceled.
            # Moving it away and recreating it can race Explorer's folder refresh.
            Capture-Desktop (Join-Path $Output "explorer-after-cancel.png")
            Write-Output 'Verified that canceling the Explorer conflict preserved the preexisting file.'
        } else {
            try {
                $null = Wait-For 'the real Explorer copy' {
                    try {
                        [IO.File]::ReadAllText($file) -ceq $payload -and
                            ($VirtualFile -or (Test-Path -LiteralPath $empty -PathType Container))
                    } catch { $false }
                }
            } catch {
                Get-ChildItem -LiteralPath $destination.FullName -Recurse -Force |
                    ForEach-Object { 'Destination contains ' + [IO.Path]::GetRelativePath($destination.FullName, $_.FullName) }
                Capture-Desktop (Join-Path $Output "explorer-failed-$trial.png")
                throw
            }
            if ([IO.File]::ReadAllText($file) -cne $payload) {
                throw 'Explorer did not preserve the expected bytes.'
            }
            if ($marked -and (Get-Content -LiteralPath $file -Stream Zone.Identifier -Raw) -cne $zone) {
                throw 'Explorer did not preserve the download mark.'
            }
            if (-not $VirtualFile -and (Get-ChildItem -LiteralPath $empty -Force)) { throw 'The empty directory received unexpected contents.' }
            Capture-Desktop (Join-Path $Output "explorer-copy-$trial.png")
            Move-Item -LiteralPath (Join-Path $destination.FullName $rootName) -Destination (Join-Path $Output "Copy $trial")
            $null = Wait-For 'cleanup of private drop staging' { -not (Test-StagedDrop) }
            Write-Output "Verified copy $trial and staging cleanup."
            if ($marked) { Write-Output 'Verified the exact Zone.Identifier.' }
        }
        if ((Get-FileHash -LiteralPath $archive).Hash -cne $original) {
            throw 'The source archive bytes changed.'
        }
        if ($marked -and (Get-Content -LiteralPath $archive -Stream Zone.Identifier -Raw) -cne $zone) {
            throw 'The source archive download mark changed.'
        }
        if ($process.HasExited) { throw "ArcForge exited with $($process.ExitCode)." }
    }
} finally {
    if ($explorer -ne [IntPtr]::Zero) { $null = [DropDesktop]::PostMessage($explorer, 16, [IntPtr]::Zero, [IntPtr]::Zero) }
    if (-not $process.HasExited) {
        $null = $process.CloseMainWindow()
        if (-not $process.WaitForExit(3000)) { $process.Kill() }
    }
    if ($process.WaitForExit(3000)) {
        $diagnostics | ForEach-Object { $_.GetAwaiter().GetResult() } |
            Tee-Object -FilePath (Join-Path $Output 'application.log')
    }
}

$log = Get-Content -LiteralPath (Join-Path $Output 'application.log') -Raw
$streamed = $log -match 'archive drop: streamed a virtual file at index'
if ($streamed -ne $VirtualFile.IsPresent) {
    throw 'Explorer did not use the safe transfer format for this selection.'
}
