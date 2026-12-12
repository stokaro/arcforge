param([Parameter(Mandatory)][string]$Application, [Parameter(Mandatory)][string]$Output)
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

    public static bool Hits(IntPtr window, int x, int y) {
        return GetAncestor(WindowFromPoint(new Point { X = x, Y = y }), 2) == window;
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
Set-Content -LiteralPath $archive -Stream Zone.Identifier -Value $zone -NoNewline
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
    $null = [DropDesktop]::SetWindowPos($source, [IntPtr]::Zero, 0, 40, [int]($width * .71), ($height - 110), 0x40)
    $null = [DropDesktop]::SetWindowPos($explorer, [IntPtr]::Zero, [int]($width * .52), 55, [int]($width * .46), ($height - 130), 0x40)
    $automation = [System.Windows.Automation.AutomationElement]
    $contents = [System.Windows.Automation.PropertyCondition]::new($automation::NameProperty, 'Archive contents')
    for ($trial = 1; $trial -le 3; $trial++) {
        $null = [DropDesktop]::SetForegroundWindow($source)
        $row = Wait-For 'the source archive folder row' {
            $list = $automation::FromHandle($source).FindFirst([System.Windows.Automation.TreeScope]::Descendants, $contents)
            if ($null -eq $list) { return }
            $list.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition) |
                Where-Object { $_.Current.Name -eq $rootName -or $_.Current.Name.StartsWith("$rootName, ", [StringComparison]::Ordinal) } |
                Select-Object -First 1
        }
        $bounds = $row.Current.BoundingRectangle
        $x = [int]($bounds.Left + [Math]::Min(48, $bounds.Width / 2))
        $y = [int]($bounds.Top + $bounds.Height / 2)
        $target = [DropDesktop+Rect]::new()
        $null = [DropDesktop]::GetWindowRect($explorer, [ref]$target)
        $dropX = $target.Right - 50
        $dropY = [int]($target.Top + ($target.Bottom - $target.Top) * .45)
        if (-not [DropDesktop]::Hits($source, $x, $y) -or -not [DropDesktop]::Hits($explorer, $dropX, $dropY)) {
            throw "The source row or Explorer target is obscured at trial $trial."
        }
        Write-Output "Trial $trial from $x,$y to $dropX,$dropY"
        $null = [DropDesktop]::SetCursorPos($x, $y)
        [DropDesktop]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
        try {
            Start-Sleep -Milliseconds 170
            for ($step = 1; $step -le 15; $step++) {
                $null = [DropDesktop]::SetCursorPos([int]($x + ($dropX - $x) * $step / 15), [int]($y + ($dropY - $y) * $step / 15))
                Start-Sleep -Milliseconds 62
            }
            Start-Sleep -Milliseconds 700
            if (-not [DropDesktop]::Hits($explorer, $dropX, $dropY)) { throw 'Explorer lost the held drop point.' }
            if ((Get-ChildItem -LiteralPath $destination.FullName -Force) -or
                (Get-ChildItem -LiteralPath $private.FullName -Recurse -Filter Guide.txt -ErrorAction SilentlyContinue)) {
                throw 'The held gesture wrote a file before release.'
            }
            if ($trial -eq 2) {
                [DropDesktop]::keybd_event(27, 0, 0, [UIntPtr]::Zero)
                Start-Sleep -Milliseconds 180
                [DropDesktop]::keybd_event(27, 0, 2, [UIntPtr]::Zero)
                Start-Sleep -Milliseconds 320
            }
        } finally { [DropDesktop]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero) }
        if ($trial -eq 2) {
            Start-Sleep -Milliseconds 550
            if ((Get-ChildItem -LiteralPath $destination.FullName -Force) -or
                (Get-ChildItem -LiteralPath $private.FullName -Recurse -Filter Guide.txt -ErrorAction SilentlyContinue)) {
                throw 'Escape left output or private staging.'
            }
            Write-Output 'Verified cancellation without staging or destination output.'
        } else {
            $file = Join-Path $destination.FullName $path
            $empty = Join-Path $destination.FullName 'Bundle Notes/Empty'
            $null = Wait-For 'the real Explorer copy' { (Test-Path -LiteralPath $file) -and (Test-Path -LiteralPath $empty -PathType Container) }
            if ([IO.File]::ReadAllText($file) -cne $payload -or
                (Get-Content -LiteralPath $file -Stream Zone.Identifier -Raw) -cne $zone) {
                throw 'Explorer did not preserve the expected bytes and download mark.'
            }
            if (Get-ChildItem -LiteralPath $empty -Force) { throw 'The empty directory received unexpected contents.' }
            $bitmap = [Drawing.Bitmap]::new($width, $height)
            try {
                $drawing = [Drawing.Graphics]::FromImage($bitmap)
                try {
                    $drawing.CopyFromScreen(0, 0, 0, 0, [Drawing.Size]::new($width, $height))
                    $bitmap.Save((Join-Path $Output "explorer-copy-$trial.png"), [Drawing.Imaging.ImageFormat]::Png)
                } finally { $drawing.Dispose() }
            } finally { $bitmap.Dispose() }
            Move-Item -LiteralPath (Join-Path $destination.FullName $rootName) -Destination (Join-Path $Output "Copy $trial")
            Write-Output "Verified copy $trial, including the empty folder and exact Zone.Identifier."
        }
        if ((Get-FileHash -LiteralPath $archive).Hash -cne $original -or
            (Get-Content -LiteralPath $archive -Stream Zone.Identifier -Raw) -cne $zone) {
            throw 'The source archive bytes or download mark changed.'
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
