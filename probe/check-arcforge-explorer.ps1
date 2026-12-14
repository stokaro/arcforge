param([Parameter(Mandatory)][string]$Application, [Parameter(Mandatory)][string]$Output, [switch]$VirtualFiles)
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
    [DllImport("user32.dll")] static extern bool IsChild(IntPtr parent, IntPtr window);
    [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr dialog, int id);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr wparam, IntPtr lparam, uint flags, uint milliseconds, out UIntPtr result);

    public static bool PressFolderMergeYes(IntPtr dialog) {
        const int idYes = 6;
        var yes = GetDlgItem(dialog, idYes);
        if (PressDialogButton(dialog, yes)) return true;
        // DM_GETDEFID returns the highlighted Yes shown by this shell dialog.
        const uint dmGetDefId = 0x400;
        const uint dcHasDefId = 0x534b;
        var delivered = SendMessageTimeout(dialog, dmGetDefId, IntPtr.Zero, IntPtr.Zero, 2, 1000, out UIntPtr response);
        ulong result = response.ToUInt64();
        return delivered != IntPtr.Zero && (result >> 16) == dcHasDefId &&
            PressDialogButton(dialog, GetDlgItem(dialog, (int)(result & 0xffff)));
    }


    public static bool PressDialogButton(IntPtr dialog, IntPtr button) {
        if (button == IntPtr.Zero || !IsChild(dialog, button)) return false;
        int id = GetDlgCtrlID(button);
        // WM_COMMAND with BN_CLICKED and the button's own window handle.
        return id > 0 && PostMessage(GetAncestor(button, 1), 0x111, new IntPtr(id), button);
    }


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

    public static string Describe(IntPtr window) {
        var name = new StringBuilder(240);
        var kind = new StringBuilder(60);
        GetWindowText(window, name, name.Capacity);
        GetClassName(window, kind, kind.Capacity);
        return String.Format("0x{0:x} {1} {2}", window.ToInt64(), kind, name);
    }
}
'@

function Wait-For([string]$Name, [scriptblock]$Probe) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 25) {
        $result = & $Probe
        if ($result) { return $result }
        Start-Sleep -Milliseconds 100
    }
    throw "Timed out waiting for $Name."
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
    foreach ($record in Get-ChildItem -LiteralPath $private.FullName -Recurse -Filter work.json -File -ErrorAction SilentlyContinue) {
        $contents = Get-Content -LiteralPath $record.FullName -Raw -ErrorAction SilentlyContinue
        if ($contents -match '"purpose"\s*:\s*"(?:archive-drop|virtual-file)"') { return $true }
    }
    return $false
}

function Find-ExplorerConflict([string[]]$Titles) {
    foreach ($title in $Titles) {
        $dialog = [DropDesktop]::Find(0, $title, '')
        if ($dialog -ne [IntPtr]::Zero) {
            return [pscustomobject]@{ Handle = $dialog; Title = $title }
        }
    }
}

function Press-ExplorerChoice([IntPtr]$Window, [string[]]$Labels) {
    $button = Wait-For 'the Explorer conflict button' {
        $dialog = $automation::FromHandle($Window)
        foreach ($label in $Labels) {
            $name = [System.Windows.Automation.PropertyCondition]::new($automation::NameProperty, $label)
            $match = $dialog.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $name)
            if ($null -ne $match) { return $match }
        }
    }
    $invoke = $null
    if ($button.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$invoke)) {
        $invoke.Invoke()
        return
    }
    # The legacy dialog's Win32 button is visible to UIA without Invoke.
    if (-not [DropDesktop]::PressDialogButton($Window, [IntPtr]$button.Current.NativeWindowHandle)) {
        throw 'Explorer did not expose a native button for the conflict choice.'
    }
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

$null = [DropDesktop]::SetThreadDpiAwarenessContext([IntPtr](-4))
$null = New-Item -ItemType Directory -Path $Output
$private = New-Item -ItemType Directory -Path (Join-Path $Output 'private')
$profile = New-Item -ItemType Directory -Path (Join-Path $Output 'profile')
$destination = New-Item -ItemType Directory -Path (Join-Path $Output 'Explorer Drop Target')
$archive = Join-Path $Output 'Archive drag.zip'
$rootName = 'Bundle Notes'
$path = 'Bundle Notes/Sub/Guide.txt'
$payload = "ArcForge archive drag fixture`n"
$zone = "[ZoneTransfer]`r`nZoneId=3`r`n"
$zip = [IO.Compression.ZipFile]::Open($archive, [IO.Compression.ZipArchiveMode]::Create)
try {
    $null = $zip.CreateEntry('Bundle Notes/Empty/')
    $entry = $zip.CreateEntry($path)
    $stream = $entry.Open()
    try {
        $bytes = [Text.Encoding]::UTF8.GetBytes($payload)
        $stream.Write($bytes, 0, $bytes.Length)
    } finally { $stream.Dispose() }
} finally { $zip.Dispose() }
if (-not $VirtualFiles) {
    Set-Content -LiteralPath $archive -Stream Zone.Identifier -Value $zone -NoNewline
}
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
    for ($trial = 1; $trial -le 5; $trial++) {
        $conflict = $trial -ge 4
        if ($conflict) {
            $null = [IO.Directory]::CreateDirectory((Split-Path -Parent $file))
            $null = [IO.Directory]::CreateDirectory($empty)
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
        $exposed = [Diagnostics.Stopwatch]::new()
        $dismissed = [Collections.Generic.HashSet[IntPtr]]::new()
        try {
            $dropPoint = Wait-For 'stable ArcForge and Explorer input points' {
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
                if ($exposed.ElapsedMilliseconds -gt 1200) { $point }
            }
        } catch {
            Capture-Desktop (Join-Path $Output "explorer-obscured-$trial.png")
            $hit = [DropDesktop]::Describe([DropDesktop]::RootAt($x, $y))
            $foreground = [DropDesktop]::Describe([DropDesktop]::GetForegroundWindow())
            throw "ArcForge or Explorer did not stay exposed for trial $trial. Source point $x,$y hits $hit. Foreground: $foreground."
        }
        $dropX = $dropPoint.X
        $dropY = $dropPoint.Y
        Write-Output "Trial $trial from $x,$y to $dropX,$dropY"
        Capture-Desktop (Join-Path $Output "explorer-ready-$trial.png")
        $null = [DropDesktop]::SetCursorPos($x, $y)
        if ([DropDesktop]::GetForegroundWindow() -ne $source -or -not [DropDesktop]::Hits($source, $x, $y)) {
            throw 'The ArcForge source lost input immediately before the drag.'
        }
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
            if ($destinationChanged -or (Test-StagedDrop)) {
                throw 'The held gesture wrote a file before release.'
            }
            if ($trial -eq 2) {
                [DropDesktop]::keybd_event(27, 0, 0, [UIntPtr]::Zero)
                Start-Sleep -Milliseconds 180
                [DropDesktop]::keybd_event(27, 0, 2, [UIntPtr]::Zero)
                Start-Sleep -Milliseconds 320
            }
        } finally { [DropDesktop]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero) }
        if ($conflict) {
            try {
                $titles = @('Replace or Skip Files', 'Confirm File Replace', 'Copy File')
                $folderQuestion = 'Confirm Folder Replace'
                $question = Wait-For 'Explorer to ask about the existing destination' {
                    Find-ExplorerConflict ($titles + $folderQuestion)
                }
                $merges = 0
                while ($question.Title -eq $folderQuestion) {
                    # A folder drop can confirm the root and existing child
                    # folders before asking about the same-named file.
                    $merges++
                    if ($merges -gt 3) { throw 'Explorer repeated the folder confirmation.' }
                    Capture-Desktop (Join-Path $Output "explorer-folder-conflict-$trial-$merges.png")
                    if ([IO.File]::ReadAllText($file) -cne $existing) {
                        throw 'Explorer changed the existing file before reviewing the conflict.'
                    }
                    $previous = $question.Handle
                    if (-not [DropDesktop]::PressFolderMergeYes($previous)) {
                        Press-ExplorerChoice $previous @('Yes')
                    }
                    $question = Wait-For 'the next Explorer conflict' {
                        $next = Find-ExplorerConflict ($titles + $folderQuestion)
                        if ($null -ne $next -and $next.Handle -ne $previous) { $next }
                    }
                }
                Capture-Desktop (Join-Path $Output "explorer-conflict-$trial.png")
                if ([IO.File]::ReadAllText($file) -cne $existing) {
                    throw 'Explorer changed the existing file before a decision.'
                }
                if ($trial -eq 4) {
                    $null = [DropDesktop]::PostMessage($question.Handle, 16, [IntPtr]::Zero, [IntPtr]::Zero)
                } else {
                    Press-ExplorerChoice $question.Handle @('Replace the file in the destination', 'Copy and Replace', 'Yes')
                }
                $null = Wait-For 'Explorer to dismiss the conflict question' {
                    [DropDesktop]::Find(0, $question.Title, '') -eq [IntPtr]::Zero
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
            Move-Item -LiteralPath (Join-Path $destination.FullName $rootName) -Destination (Join-Path $Output "Copy $trial")
            Write-Output 'Verified that canceling the Explorer conflict preserved the preexisting file.'
        } else {
            try {
                $null = Wait-For 'the real Explorer copy' {
                    try {
                        [IO.File]::ReadAllText($file) -ceq $payload -and
                            (Test-Path -LiteralPath $empty -PathType Container)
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
            if (-not $VirtualFiles -and (Get-Content -LiteralPath $file -Stream Zone.Identifier -Raw) -cne $zone) {
                throw 'Explorer did not preserve the download mark.'
            }
            if (Get-ChildItem -LiteralPath $empty -Force) { throw 'The empty directory received unexpected contents.' }
            Capture-Desktop (Join-Path $Output "explorer-copy-$trial.png")
            Move-Item -LiteralPath (Join-Path $destination.FullName $rootName) -Destination (Join-Path $Output "Copy $trial")
            $null = Wait-For 'cleanup of private drop staging' { -not (Test-StagedDrop) }
            Write-Output "Verified copy $trial, including the empty folder and staging cleanup."
            if (-not $VirtualFiles) { Write-Output 'Verified the exact Zone.Identifier.' }
        }
        if ((Get-FileHash -LiteralPath $archive).Hash -cne $original) {
            throw 'The source archive bytes changed.'
        }
        if (-not $VirtualFiles -and (Get-Content -LiteralPath $archive -Stream Zone.Identifier -Raw) -cne $zone) {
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
if ($streamed -ne $VirtualFiles.IsPresent) {
    throw 'Explorer did not use the expected transfer format.'
}
