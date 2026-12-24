# Show a large listing and a long read in the actual windows. Run it only on
# a disposable hosted desktop with a fresh profile.
param([Parameter(Mandatory)][string]$Application, [Parameter(Mandatory)][string]$Output)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:GITHUB_ACTIONS -ne 'true' -or -not [Environment]::UserInteractive) {
    throw 'This replay needs a dedicated interactive GitHub-hosted desktop.'
}
. "$PSScriptRoot/windows_desktop_input.ps1"
. "$PSScriptRoot/windows_folder_desktop.ps1"

$null = [FolderDesktop]::SetThreadDpiAwarenessContext([IntPtr](-4))
$width = [FolderDesktop]::GetSystemMetrics(0)
$height = [FolderDesktop]::GetSystemMetrics(1)
$Output = [IO.Directory]::CreateDirectory($Output).FullName
$shell = New-Object -ComObject Shell.Application
$work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ('AF-Progress-' + [guid]::NewGuid().ToString('N')))).FullName
$copies = [IO.Directory]::CreateDirectory((Join-Path $work 'Copies')).FullName
$root = Join-Path $env:LOCALAPPDATA 'ArcForge\Archive folders'
if (Test-Path -LiteralPath $root) { throw 'Expected a fresh profile.' }
$files = 30000
$late = "Written after the recording.`n"

$script = Join-Path $work 'make.py'
@'
import io, pathlib, random, sys, tarfile, zipfile
folder, count, late = pathlib.Path(sys.argv[1]), int(sys.argv[2]), sys.argv[3].encode()
with zipfile.ZipFile(folder / "Survey.zip", "w") as archive:
    for file in range(count):
        archive.writestr(f"Sample {file:05}.txt", b"")
block = random.Random(910).randbytes(1 << 19).hex().encode()

class Repeated:
    at = 0
    def read(self, size):
        part = b""
        while len(part) < size:
            start = self.at % len(block)
            piece = block[start:start + size - len(part)]
            self.at += len(piece)
            part += piece
        return part

# One XZ block has to be decoded from its start for the last file.
with tarfile.open(folder / "Expedition.tar.xz", "w:xz", preset=0) as archive:
    for name, size, data in [("Contents.txt", 9, io.BytesIO(b"One page\n")),
                             ("Recording.wav", 192 << 20, Repeated()),
                             ("Field notes.txt", len(late), io.BytesIO(late))]:
        item = tarfile.TarInfo(name)
        item.size = size
        archive.addfile(item, data)
'@ | Set-Content -LiteralPath $script -Encoding utf8
python.exe -IB $script $work $files $late
if ($LASTEXITCODE) { throw 'Cannot make the archives.' }

$report = [ordered]@{
    source = $env:GITHUB_SHA
    platform = (Get-CimInstance Win32_OperatingSystem).Caption
    version = [Environment]::OSVersion.Version.ToString()
    target = $env:TARGET
    display = "$width x $height"
    dpi = [FolderDesktop]::GetDpiForSystem()
    realTimeProtection = "$((Get-MpComputerStatus -ErrorAction SilentlyContinue).RealTimeProtectionEnabled)"
}
$app = $null
$main = [IntPtr]::Zero

function Start-ArcForge([string]$Archive) {
    $start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Application).Path)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = [IO.Directory]::CreateDirectory((Join-Path $work 'profile')).FullName
    foreach ($value in '--open-as-folder', '--', $Archive) { $start.ArgumentList.Add($value) }
    $script:app = [Diagnostics.Process]::Start($start)
    # Opening a compressed TAR reads all of it once.
    $script:main = Wait-For -Seconds 120 'archive window' {
        if ($app.HasExited) { throw "ArcForge exited with $($app.ExitCode)" }
        $candidate = [FolderDesktop]::Find($app.Id, (Split-Path -Leaf $Archive), '')
        if ($candidate -ne [IntPtr]::Zero) { $candidate }
    }
    $null = [FolderDesktop]::SetWindowPos($main, [IntPtr]::Zero, 20, 20, [Math]::Min(1380, ($width - 40)), [Math]::Min(960, ($height - 84)), 64)
}

function Stop-ArcForge {
    $null = [FolderDesktop]::PostMessage($main, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
    if (-not $app.WaitForExit(30000) -or $app.ExitCode -ne 0) { throw 'ArcForge did not close normally.' }
    for ($n = 0; $n -lt 240 -and (Test-Path -LiteralPath $root); $n++) { Start-Sleep -Milliseconds 500 }
    if (Test-Path -LiteralPath $root) { throw 'The archive folder survived ArcForge.' }
}

function Wait-Explorer([string]$Path) {
    $null = Wait-For "Explorer at $Path" { Find-View $Path }
    Wait-For 'visible Explorer frame' {
        $frame = [FolderDesktop]::Find(0, (Split-Path -Leaf $Path), 'CabinetWClass')
        if ($frame -ne [IntPtr]::Zero) { $frame }
    }
}

# Without a message loop of its own, a copy blocks the script that starts it.
$copyScript = Join-Path $work 'copy.ps1'
@'
param([string]$Folder, [string]$Name, [string]$Destination)
$shell = New-Object -ComObject Shell.Application
$item = $shell.NameSpace($Folder).ParseName($Name)
$shell.NameSpace($Destination).CopyHere($item)
'@ | Set-Content -LiteralPath $copyScript -Encoding utf8

function Start-Copy([string]$Folder, [string]$Name) {
    $start = [Diagnostics.ProcessStartInfo]::new((Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'))
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    foreach ($value in '-NoProfile', '-Sta', '-ExecutionPolicy', 'Bypass', '-File', $copyScript, $Folder, $Name, $copies) {
        $start.ArgumentList.Add($value)
    }
    [Diagnostics.Process]::Start($start)
}

function Find-Operation {
    [FolderDesktop]::Find(0, '', 'OperationStatusWindow')
}

try {
    # The runner's first-run overlay would cover every capture.
    $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
    Get-Process -Name UserOOBEBroker, CloudExperienceHostBroker, WWAHost -ErrorAction SilentlyContinue |
        Where-Object { $_.SessionId -eq $session } | Stop-Process -Force -ErrorAction SilentlyContinue

    $clock = [Diagnostics.Stopwatch]::StartNew()
    Start-ArcForge (Join-Path $work 'Survey.zip')
    $path = Join-Path $root 'Survey.zip'
    $null = Wait-For 'the first files of the listing' {
        (Test-Path -LiteralPath $path) -and [IO.Directory]::EnumerateFiles($path).GetEnumerator().MoveNext()
    }
    $report.firstRows = $clock.Elapsed.TotalSeconds
    Save-View $main '07-listing-progress'
    $report.rowsAtCapture = @([IO.Directory]::GetFiles($path)).Count
    if (Find-View $path) { throw 'The listing was complete before the capture.' }
    for ($n = 0; $n -lt 240 -and -not (Find-View $path); $n++) { Start-Sleep -Milliseconds 500 }
    $report.explorer = $clock.Elapsed.TotalSeconds
    $explorer = Wait-Explorer $path
    if (@([IO.Directory]::GetFiles($path)).Count -ne $files) { throw 'Explorer opened an incomplete folder.' }
    Set-Frame $explorer
    Start-Sleep -Seconds 4
    Save-View $explorer '08-large-folder'
    (Find-View $path).Quit()
    $clock.Restart()
    Stop-ArcForge
    $report.removal = $clock.Elapsed.TotalSeconds

    Start-ArcForge (Join-Path $work 'Expedition.tar.xz')
    $path = Join-Path $root 'Expedition.tar.xz'
    for ($n = 0; $n -lt 240 -and -not (Find-View $path); $n++) { Start-Sleep -Milliseconds 500 }
    $explorer = Wait-Explorer $path
    Set-Frame $explorer
    $view = Find-View $path

    # Cancel a copy in its native window, then copy the same file again.
    $clock.Restart()
    $first = Start-Copy $path 'Field notes.txt'
    $operation = Wait-For 'the copy window' {
        $window = Find-Operation
        if ($window -ne [IntPtr]::Zero) { $window }
    }
    $report.copyWindow = $clock.Elapsed.TotalSeconds
    # Keep the window above Explorer without taking the focus from it.
    $null = [FolderDesktop]::SetWindowPos($operation, [IntPtr](-1), 480, 330, 0, 0, 0x11)
    Save-View $explorer '09-late-file'
    $report.captured = $clock.Elapsed.TotalSeconds
    # Another file of the same archive opens while the first one waits.
    $read = [Diagnostics.Stopwatch]::StartNew()
    if ((Get-Content -LiteralPath (Join-Path $path 'Contents.txt') -Raw) -ne "One page`n") { throw 'Wrong contents.' }
    $report.otherFile = $read.Elapsed.TotalSeconds
    Save-View $explorer '10-other-file'
    if ((Find-Operation) -eq [IntPtr]::Zero) { throw 'The long read ended before the other file.' }
    $null = [FolderDesktop]::PostMessage($operation, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
    # Explorer does not cancel a read that it waits for. Its window goes when
    # the decoder reaches the file.
    $stopped = [Diagnostics.Stopwatch]::StartNew()
    $null = Wait-For -Seconds 120 'the canceled copy to close' { (Find-Operation) -eq [IntPtr]::Zero }
    $report.canceledAfter = $stopped.Elapsed.TotalSeconds
    $copy = Join-Path $copies 'Field notes.txt'
    if (-not $first.WaitForExit(30000)) { throw 'The canceled copy still runs.' }
    if (Test-Path -LiteralPath $copy) { throw 'The canceled copy left a file.' }
    $clock.Restart()
    $second = Start-Copy $path 'Field notes.txt'
    for ($n = 0; $n -lt 480 -and -not (Test-Path -LiteralPath $copy); $n++) { Start-Sleep -Milliseconds 250 }
    if (-not $second.WaitForExit(30000)) { throw 'The second copy still runs.' }
    if ((Get-Content -LiteralPath $copy -Raw) -ne $late) { throw 'The second copy is wrong.' }
    $report.secondCopy = $clock.Elapsed.TotalSeconds
    $view.Quit()
    Stop-ArcForge
    $report.complete = $true
} finally {
    $report | ConvertTo-Json | Tee-Object -FilePath (Join-Path $Output 'progress.json')
    if ($null -ne $app -and -not $app.HasExited) {
        try { Save-View $main 'failure-workspace' } catch { Write-Host "No failure frame: $_" }
        $null = $app.CloseMainWindow()
        if (-not $app.WaitForExit(15000)) { $app.Kill() }
    }
}
