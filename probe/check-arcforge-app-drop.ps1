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

    public static IntPtr RootAt(int x, int y) {
        return GetAncestor(WindowFromPoint(new Point { X = x, Y = y }), 2);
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
function Get-ProcessWindows([int]$ProcessId) {
    $automation = [System.Windows.Automation.AutomationElement]
    $condition = [System.Windows.Automation.PropertyCondition]::new($automation::ProcessIdProperty, $ProcessId)
    @($automation::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $condition) |
        ForEach-Object { [IntPtr]$_.Current.NativeWindowHandle })
}

function Get-Copies {
    @(Get-ChildItem -LiteralPath $private.FullName -Recurse -Filter copy.json -File -ErrorAction SilentlyContinue)
}

function Read-Entry([string]$Name) {
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        $entry = $zip.GetEntry($Name)
        $reader = [IO.StreamReader]::new($entry.Open(), [Text.UTF8Encoding]::new($false))
        try { $reader.ReadToEnd() } finally { $reader.Dispose() }
    } finally { $zip.Dispose() }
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
    $null = Wait-For 'the ArcForge row and the Notepad text area to be exposed' {
        [AppDropDesktop]::RootAt($x, $y) -eq $source -and [AppDropDesktop]::RootAt($dropX, $dropY) -eq $editor
    } 15
    Capture-Desktop 'app-drop-ready'
    $null = [AppDropDesktop]::SetCursorPos($x, $y)
    [AppDropDesktop]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    try {
        Start-Sleep -Milliseconds 170
        for ($step = 1; $step -le 15; $step++) {
            $null = [AppDropDesktop]::SetCursorPos([int]($x + ($dropX - $x) * $step / 15), [int]($y + ($dropY - $y) * $step / 15))
            Start-Sleep -Milliseconds 62
        }
        Start-Sleep -Milliseconds 700
        Capture-Desktop 'app-drop-held'
        if ((Get-Copies).Count -ne 0) { throw 'The held gesture wrote a copy before release.' }
    } finally { [AppDropDesktop]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero) }

    $copy = Wait-For 'the recorded recovery-folder copy' {
        if ((Get-Copies).Count -eq 1) {
            Get-ChildItem -LiteralPath $private.FullName -Recurse -Filter $entryName -File | Select-Object -First 1
        }
    } 25
    if ([IO.File]::ReadAllText($copy.FullName) -cne $original) { throw 'The copy does not hold the entry.' }
    $record = Get-Content -LiteralPath (Get-Copies)[0].FullName -Raw | ConvertFrom-Json
    $dragged = $record.PSObject.Properties['dragged_out_at']
    if ($null -eq $dragged -or $null -eq $dragged.Value) { throw 'The copy is not recorded as dragged out.' }
    Write-Output "Notepad received the recorded copy $($copy.FullName)."

    $replay = & pwsh -NoProfile -NonInteractive -File (Join-Path $PSScriptRoot '../scripts/replay_windows_notepad_save.ps1') `
        -Path $copy.FullName -Suffix $suffix -GuideTag $tag -WorkspaceId $process.Id
    if ($LASTEXITCODE -ne 0) { throw "The Notepad replay failed with $LASTEXITCODE." }
    Write-Output $replay

    # PowerShell reads curly quotes as string delimiters: build them from code points.
    $open = [char]0x201C
    $close = [char]0x201D
    $question = "Do you want to update ${open}${entryName}${close} in ${open}App drop.zip${close}?"
    $dialog = Wait-For 'the update question from ArcForge' {
        foreach ($window in Get-ProcessWindows $process.Id) {
            if (@(Find-NamesContaining $window $question).Count -ne 0 -and
                (Find-Typed $window 'Update' ([System.Windows.Automation.ControlType]::Button))) {
                return $window
            }
        }
    } 25
    Capture-Desktop 'app-drop-update-question'
    # Update is the default button, so Return chooses it.
    $null = [ArcForgeDesktop]::SetForegroundWindow($dialog)
    $null = Wait-For 'the question in the foreground' { [ArcForgeDesktop]::ForegroundHandle() -eq $dialog.ToInt64() } 10
    Send-Chord $process.Id 'Enter'
    $null = Wait-For 'the question to close' { [ArcForgeDesktop]::ProcessOf($dialog) -ne $process.Id } 10
    Start-Sleep -Milliseconds 600
    $null = [ArcForgeDesktop]::SetForegroundWindow($source)
    Send-Chord $process.Id 'Ctrl+S'
    $null = Wait-For 'the archive to hold the edit' {
        try { (Read-Entry $entryName) -ceq ($original + $suffix) } catch { $false }
    } 25
    if ((Read-Entry 'Other.txt') -cne "outside the selection`n") { throw 'Save changed another entry.' }
    Write-Output 'Update staged the edit and Save wrote it into the archive.'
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
Write-Output 'Quitting kept the copy that was given to Notepad.'
