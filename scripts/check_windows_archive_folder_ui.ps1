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
$work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ('AF-Folders-' + [guid]::NewGuid().ToString('N')))).FullName
$leaf = 'Field Guide.zip'
$archive = Join-Path $work $leaf
$files = [IO.Directory]::CreateDirectory((Join-Path $work 'contents')).FullName
$photo = Resolve-Path -LiteralPath 'assets/brand/hicolor/512.png'
Copy-Item -LiteralPath $photo -Destination (Join-Path $files 'Pangolin.png')
[IO.File]::WriteAllText((Join-Path $files 'Checklist.txt'), 'ArcForge folder acceptance')
$null = New-Item -ItemType Directory -Path (Join-Path $files 'Maps')
[IO.Compression.ZipFile]::CreateFromDirectory($files, $archive)
$hash = (Get-FileHash -LiteralPath $archive).Hash
$root = Join-Path $env:LOCALAPPDATA 'ArcForge\Archive folders'
$path = Join-Path $root $leaf
if (Test-Path -LiteralPath $root) { throw 'Expected a fresh profile.' }
$start = [Diagnostics.ProcessStartInfo]::new((Resolve-Path -LiteralPath $Application).Path)
$start.UseShellExecute = $false
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
$start.Environment['ARCFORGE_PORTABLE_HOME'] = [IO.Directory]::CreateDirectory((Join-Path $work 'profile')).FullName
foreach ($value in '--open-as-folder', '--', $archive) { $start.ArgumentList.Add($value) }
$app = [Diagnostics.Process]::Start($start)
$logs = @($app.StandardOutput.ReadToEndAsync(), $app.StandardError.ReadToEndAsync())
$main = [IntPtr]::Zero
$opened = $null
$dialog = $null
$report = [ordered]@{
    source = $env:GITHUB_SHA
    platform = (Get-CimInstance Win32_OperatingSystem).Caption
    version = [Environment]::OSVersion.Version.ToString()
    target = $env:TARGET
    display = "$width x $height"
    dpi = [FolderDesktop]::GetDpiForSystem()
    administrator = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}
try {
    $main = Wait-For 'archive window' {
        if ($app.HasExited) { throw "ArcForge exited with $($app.ExitCode)" }
        $candidate = [FolderDesktop]::Find($app.Id, $leaf, '')
        if ($candidate -ne [IntPtr]::Zero) { $candidate }
    }
    # Only on a hosted throwaway desktop. Dismiss its first-run overlay
    # before capturing any application. Do not select any privacy options.
    $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
    Get-Process -Name UserOOBEBroker, CloudExperienceHostBroker, WWAHost -ErrorAction SilentlyContinue |
        Where-Object { $_.SessionId -eq $session } | Stop-Process -Force -ErrorAction SilentlyContinue
    $opened = Wait-For 'Explorer to open the registered directory' { Find-View $path }
    $explorer = Wait-For 'visible Explorer frame' {
        $frame = [FolderDesktop]::Find(0, $leaf, 'CabinetWClass')
        if ($frame -ne [IntPtr]::Zero) { $frame }
    }
    Write-Host "Explorer frame $explorer, COM handle $($opened.HWND)"
    Set-Frame $explorer
    # Hydrate the selected image through the folder before requesting
    # large thumbnails. A listing alone must not read all the data.
    $actual = Get-FileHash -LiteralPath (Join-Path $path 'Pangolin.png')
    if ($actual.Hash -ne (Get-FileHash -LiteralPath $photo).Hash) { throw 'Image contents changed through Explorer.' }
    $opened.Refresh()
    Start-Sleep -Seconds 1
    $opened.Document.CurrentViewMode = 1
    $opened.Document.IconSize = 128
    Start-Sleep -Seconds 5
    Save-View $explorer '01-explorer'
    $report.explorer = @($opened.Document.Folder.Items() | ForEach-Object { $_.Name })
    if ($report.explorer.Count -ne 3) { throw 'Unexpected Explorer listing.' }


    Set-Frame $main
    Save-View $main '02-arcforge'

    $script = Join-Path $work 'choose.py'
    @'
from pathlib import Path
import tkinter
from tkinter import filedialog
import sys

root = tkinter.Tk()
root.withdraw()
path = filedialog.askopenfilename(parent=root, title="Choose a checklist",
                                  initialdir=sys.argv[1], initialfile="Checklist.txt")
if not path or Path(path).read_bytes() != b"ArcForge folder acceptance":
    raise ValueError("The file dialog could not read the file")
'@ | Set-Content -LiteralPath $script -Encoding utf8
    $dialog = Start-Process python.exe -ArgumentList "-IB ""$script"" ""$path""" -PassThru
    $picker = Wait-For 'Python file dialog' {
        if ($dialog.HasExited) { throw "The file dialog exited with $($dialog.ExitCode)" }
        $candidate = [FolderDesktop]::Find($dialog.Id, 'Choose a checklist', '')
        if ($candidate -ne [IntPtr]::Zero) { $candidate }
    }
    $null = [FolderDesktop]::SetWindowPos($picker, [IntPtr]::Zero, 32, 32, [Math]::Min(940, ($width - 72)), [Math]::Min(640, ($height - 110)), 64)
    Save-View $picker '03-file-dialog'
    $null = [FolderDesktop]::PostMessage($picker, 0x0111, [IntPtr]1, [IntPtr]::Zero)
    if (-not $dialog.WaitForExit(20000) -or $dialog.ExitCode -ne 0) { throw 'The file dialog did not return the checked contents.' }
    $report.dialog = 'Python/Tk native open dialog read the exact checklist bytes.'
    # Search in the actual Explorer window. Navigate2 with a search-ms
    # URI can open a different view, leaving the old folder unchanged.
    $report.service = [string](Get-Service WSearch -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Status)
    Set-Frame $explorer
    $null = Wait-For 'Explorer foreground' {
        [FolderDesktop]::Focus($explorer)
        [FolderDesktop]::GetForegroundWindow() -eq $explorer
    }
    [FolderDesktop]::Search($explorer)
    try {
        $null = Wait-For 'Explorer search results' {
            try {
                $folder = $opened.Document.Folder
                if ($folder.Self.Path -eq $path) { return }
                foreach ($item in @($folder.Items())) {
                    if ($item.Path -eq (Join-Path $path 'Checklist.txt')) { return $true }
                }
            } catch { return }
        }
        $report.search = 'Windows Search found the exact document path.'
        # Keep the runner's profile path out of published screenshots.
        $opened.Document.CurrentViewMode = 1
        $opened.Document.IconSize = 96
    } finally {
        Start-Sleep -Seconds 1
        Save-View $explorer '04-search'
        Write-Host "Search location $($opened.Document.Folder.Self.Path)"
        foreach ($item in @($opened.Document.Folder.Items())) { Write-Host "Search member $($item.Path)" }
    }
    $opened.Quit()
    $opened = $null
    # Verify both the actual menu and the keyboard path. Only target this
    # process, and require the current folder's exact name in the submenu.
    Set-Frame $main
    $null = Wait-For 'archive window focus' {
        [FolderDesktop]::Focus($main)
        [FolderDesktop]::GetForegroundWindow() -eq $main
    }
    # The search box was over ArcForge's toolbar on the small desktop.
    $null = [FolderDesktop]::SetCursorPos(4, 4)
    Send-Chord $app.Id 'Alt+F'
    foreach ($label in 'Archive folders', $leaf, 'Close folder') {
        $null = Wait-For "the $label menu item" { [ArcForgeDesktop]::PopupContains($app.Id, $label) }
        Move-MenuTo $app.Id $label
        if ($label -ne 'Close folder') { Send-Chord $app.Id 'Right' }
    }
    if (-not [ArcForgeDesktop]::PopupContains($app.Id, 'Open folder') -or
        -not [ArcForgeDesktop]::PopupContains($app.Id, 'Open as folder')) {
        throw 'Missing folder commands in File.'
    }
    Save-View $main '05-folder-menu'
    Send-Chord $app.Id 'Enter'
    $null = Wait-For 'Close folder to release its directory while the app stays open' {
        -not $app.HasExited -and -not (Test-Path -LiteralPath $path)
    }
    $report.closedByMenu = $true
    $null = [FolderDesktop]::PostMessage($main, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
    if (-not $app.WaitForExit(25000) -or $app.ExitCode -ne 0) { throw 'ArcForge did not close normally.' }
    $null = Wait-For 'the helper to unregister and remove the root' { -not (Test-Path -LiteralPath $root) }
    if ((Get-FileHash -LiteralPath $archive).Hash -ne $hash) { throw 'The archive changed.' }
    $report.closed = $true
} finally {
    $report | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Output 'desktop.json')
    if (-not $app.HasExited) {
        if ($main -ne [IntPtr]::Zero) {
            Write-Host "Foreground $([FolderDesktop]::GetForegroundWindow()), application $main"
            try { Save-View $main 'failure-workspace' } catch { Write-Host "No failure frame: $_" }
        }
        if ($null -ne $opened) { try { $opened.Quit() } catch { Write-Host $_ } }
        if ($dialog -and -not $dialog.HasExited) { $dialog.Kill() }
        $null = $app.CloseMainWindow()
        if (-not $app.WaitForExit(15000)) { $app.Kill() }
    }
    foreach ($log in $logs) {
        if ($log.Wait(1000)) { $log.Result | Write-Host }
    }
}
