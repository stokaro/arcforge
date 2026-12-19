<#
Runs the archive folder probe on a disposable Windows machine with a
desktop session. Writes JSON results, provider logs and window captures to
-Output. Needs administrator rights only to enable ProjFS.

Run with Windows PowerShell 5.1 (STA), which the Shell COM objects need:
  powershell -NoProfile -ExecutionPolicy Bypass -File run.ps1 -Probe archive-folder-probe.exe -Output results
#>
param(
    [Parameter(Mandatory = $true)] [string]$Probe,
    [Parameter(Mandatory = $true)] [string]$Output,
    [string]$Work = (Join-Path $env:SystemDrive 'afp'),
    [int]$ExplorerTimeout = 300
)
# A failed step is recorded and the run goes on to the next scenario.
$ErrorActionPreference = 'Continue'
$Probe = (Resolve-Path $Probe).Path
New-Item -ItemType Directory -Force -Path $Output, $Work | Out-Null
$Output = (Resolve-Path $Output).Path
$fixtures = Join-Path $Work 'fixtures'
$roots = Join-Path $Work 'roots'
New-Item -ItemType Directory -Force -Path $roots | Out-Null

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class Desk {
    public struct RECT { public int Left, Top, Right, Bottom; }
    public delegate bool EnumProc(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc proc, IntPtr data);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr window, StringBuilder text, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out RECT rect);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);
    public static IntPtr[] Find(string kind) {
        var found = new List<IntPtr>();
        EnumWindows((window, data) => {
            var name = new StringBuilder(80);
            GetClassName(window, name, name.Capacity);
            if (name.ToString() == kind && IsWindowVisible(window)) found.Add(window);
            return true;
        }, IntPtr.Zero);
        return found.ToArray();
    }
    public static string Title(IntPtr window) {
        var text = new StringBuilder(512);
        GetWindowText(window, text, text.Capacity);
        return text.ToString();
    }
}
'@

$results = [ordered]@{}
function Save([string]$Name, $Value) {
    $results[$Name] = $Value
    $Value | ConvertTo-Json -Depth 12 | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $Output "$Name.json")
}

# Run a probe command that prints one JSON object.
function Invoke-Probe {
    $text = (& $Probe @args 2>&1 | Out-String).Trim()
    try { return ($text | ConvertFrom-Json) } catch { return [pscustomobject]@{ raw = $text } }
}

function Free-Bytes { (New-Object IO.DriveInfo ($Work.Substring(0, 1))).AvailableFreeSpace }

function Explorer-Memory {
    $all = @(Get-Process explorer -ErrorAction SilentlyContinue)
    [ordered]@{
        processes = $all.Count
        working_set = ($all | Measure-Object WorkingSet64 -Sum).Sum
        private_bytes = ($all | Measure-Object PrivateMemorySize64 -Sum).Sum
    }
}

function Close-Explorers {
    foreach ($window in [Desk]::Find('CabinetWClass')) { [void][Desk]::PostMessage($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }
    Start-Sleep -Milliseconds 700
}

function Save-Window([IntPtr]$Window, [string]$Path) {
    $rect = New-Object Desk+RECT
    [void][Desk]::GetWindowRect($Window, [ref]$rect)
    $width = $rect.Right - $rect.Left
    $height = $rect.Bottom - $rect.Top
    if ($width -le 0 -or $height -le 0) { return }
    $bitmap = New-Object Drawing.Bitmap $width, $height
    $drawing = [Drawing.Graphics]::FromImage($bitmap)
    try {
        $drawing.CopyFromScreen($rect.Left, $rect.Top, 0, 0, (New-Object Drawing.Size $width, $height))
        $bitmap.Save($Path, [Drawing.Imaging.ImageFormat]::Png)
    } finally { $drawing.Dispose(); $bitmap.Dispose() }
}

# The "N items" text of an Explorer window's status bar.
function Read-ItemCount([IntPtr]$Window) {
    $automation = [Windows.Automation.AutomationElement]
    $element = $automation::FromHandle($Window)
    $bar = $element.FindFirst([Windows.Automation.TreeScope]::Descendants,
        (New-Object Windows.Automation.PropertyCondition ($automation::ControlTypeProperty, [Windows.Automation.ControlType]::StatusBar)))
    $scope = if ($bar) { $bar } else { $element }
    $texts = $scope.FindAll([Windows.Automation.TreeScope]::Descendants,
        (New-Object Windows.Automation.PropertyCondition ($automation::ControlTypeProperty, [Windows.Automation.ControlType]::Text)))
    foreach ($text in $texts) {
        $name = $text.Current.Name
        if ($name -match '^\s*([\d][\d,\.\s\u00a0\u202f]*)\s+items?\s*$') {
            return [pscustomobject]@{ text = $name; count = [long]($Matches[1] -replace '[^\d]', '') }
        }
    }
    return $null
}

# Open a folder in a new Explorer window, wait for its window and for the
# status bar to count at least $Expected items, and capture the window.
function Measure-Explorer([string]$Path, [string]$Shot, [long]$Expected) {
    Close-Explorers
    $before = Explorer-Memory
    $clock = [Diagnostics.Stopwatch]::StartNew()
    Start-Process explorer.exe -ArgumentList ('"' + $Path + '"')
    $window = [IntPtr]::Zero
    while ($clock.Elapsed.TotalSeconds -lt 60 -and $window -eq [IntPtr]::Zero) {
        $found = @([Desk]::Find('CabinetWClass'))
        if ($found.Count -gt 0) { $window = $found[0] } else { Start-Sleep -Milliseconds 25 }
    }
    $windowMs = $clock.ElapsedMilliseconds
    if ($window -eq [IntPtr]::Zero) { return [ordered]@{ path = $Path; error = 'no Explorer window' } }
    [void][Desk]::SetWindowPos($window, [IntPtr](-1), 10, 10, 1180, 740, 0x40)
    [void][Desk]::SetForegroundWindow($window)
    $count = $null; $countMs = $null; $last = $null
    while ($clock.Elapsed.TotalSeconds -lt $ExplorerTimeout) {
        try { $status = Read-ItemCount $window } catch { $status = $null }
        if ($status) {
            $last = $status.text
            if ($status.count -ge $Expected) { $count = $status.count; $countMs = $clock.ElapsedMilliseconds; break }
        }
        Start-Sleep -Milliseconds 200
    }
    Start-Sleep -Milliseconds 1500
    if ($Shot) { Save-Window $window (Join-Path $Output $Shot) }
    $after = Explorer-Memory
    $title = [Desk]::Title($window)
    [void][Desk]::SetWindowPos($window, [IntPtr](-2), 0, 0, 0, 0, 0x3)
    Close-Explorers
    [ordered]@{
        path = $Path; title = $title; window_ms = $windowMs; count_ms = $countMs; count = $count
        last_status = $last; expected = $Expected; explorer_before = $before; explorer_after = $after
    }
}

function Start-Provider([string]$Mode, [string]$Archive, [string]$Name) {
    $root = Join-Path $roots $Name
    $stop = "$root.stop"
    Remove-Item -LiteralPath $stop -ErrorAction SilentlyContinue
    $log = Join-Path $Output "$Name.log"
    $arguments = switch ($Mode) {
        'cfapi-shell' { @('cfapi', $Archive, $root, '--shell') }
        'cfapi' { @('cfapi', $Archive, $root) }
        'projfs' { @('projfs', $Archive, $root) }
    }
    $arguments += @('--stop-file', $stop, '--log', $log)
    $free = Free-Bytes
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-Process -FilePath $Probe -ArgumentList $arguments -PassThru -NoNewWindow `
        -RedirectStandardOutput (Join-Path $Output "$Name.stdout.txt") -RedirectStandardError (Join-Path $Output "$Name.stderr.txt")
    while ($true) {
        if ($process.HasExited) {
            return [pscustomobject]@{ Name = $Name; Error = "provider exited with $($process.ExitCode)"; Process = $process; Root = $root; Stop = $stop; Log = $log }
        }
        if ((Test-Path -LiteralPath $log) -and (Select-String -LiteralPath $log -SimpleMatch '"event":"ready"' -Quiet)) { break }
        if ($clock.Elapsed.TotalSeconds -gt 300) { break }
        Start-Sleep -Milliseconds 20
    }
    [pscustomobject]@{ Name = $Name; Error = $null; Process = $process; Root = $root; Stop = $stop; Log = $log; ReadyMs = $clock.ElapsedMilliseconds; FreeBefore = $free }
}

function Read-Log([string]$Log) {
    if (-not (Test-Path -LiteralPath $Log)) { return @() }
    @(Get-Content -LiteralPath $Log | ForEach-Object { try { $_ | ConvertFrom-Json } catch { } })
}

function Stop-Provider($Session) {
    $freeBeforeStop = Free-Bytes
    New-Item -ItemType File -Force -Path $Session.Stop | Out-Null
    if (-not $Session.Process.WaitForExit(180000)) { $Session.Process.Kill() }
    Remove-Item -LiteralPath $Session.Stop -ErrorAction SilentlyContinue
    $events = Read-Log $Session.Log
    [ordered]@{
        ready_ms = $Session.ReadyMs
        opened = @($events | Where-Object { $_.event -eq 'opened' } | Select-Object -First 1)
        ready = @($events | Where-Object { $_.event -eq 'ready' } | Select-Object -First 1)
        stopped = @($events | Where-Object { $_.event -eq 'stopped' } | Select-Object -First 1)
        data_requests = @($events | Where-Object { $_.event -in 'fetch_data', 'file_data' } | Select-Object path, process, bytes, error, ms, discarded, first_transfer_ms, first_write_ms)
        placeholder_fetches = @($events | Where-Object { $_.event -eq 'fetch_placeholders' } | Select-Object path, count, failed, error, ms, process)
        projfs_placeholders = @($events | Where-Object { $_.event -eq 'placeholder' }).Count
        projfs_placeholder_processes = @($events | Where-Object { $_.event -eq 'placeholder' } | Group-Object process | Select-Object Name, Count)
        denied = @($events | Where-Object { $_.event -in 'deny_delete', 'deny_rename', 'notification' } | Select-Object event, kind, path, denied, process)
        free_used_while_mounted = $Session.FreeBefore - $freeBeforeStop
        free_after_stop_vs_start = $Session.FreeBefore - (Free-Bytes)
        root_left = (Test-Path -LiteralPath $Session.Root)
        exit_code = $Session.Process.ExitCode
    }
}

function Sync-Roots {
    $key = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\SyncRootManager'
    if (Test-Path $key) { @(Get-ChildItem $key | ForEach-Object { $_.PSChildName }) } else { @() }
}

# ---------------------------------------------------------------- system
$os = Get-CimInstance Win32_OperatingSystem
$version = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
Save 'system' ([ordered]@{
    caption = $os.Caption; build = $os.BuildNumber; ubr = $version.UBR; display_version = $version.DisplayVersion
    architecture = $os.OSArchitecture; edition = $version.EditionID; installation = $version.InstallationType
    elevated = (New-Object Security.Principal.WindowsPrincipal $identity).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    screen = "$([Desk]::GetSystemMetrics(0))x$([Desk]::GetSystemMetrics(1))"
    cldflt = (sc.exe query cldflt | Out-String).Trim()
    search_service = (Get-Service WSearch -ErrorAction SilentlyContinue | Select-Object Status, StartType | Out-String).Trim()
    defender = (Get-MpComputerStatus -ErrorAction SilentlyContinue | Select-Object RealTimeProtectionEnabled, AMProductVersion | Out-String).Trim()
    probe_sha256 = (Get-FileHash -Algorithm SHA256 $Probe).Hash
})

# How Explorer is told that a file type is a folder.
$types = [ordered]@{}
foreach ($extension in '.zip', '.7z', '.rar', '.tar', '.tgz', '.gz', '.bz2', '.xz', '.zst', '.cab', '.iso') {
    $entry = [ordered]@{ key = (reg query "HKCR\$extension" /s 2>&1 | Out-String).Trim() }
    $progid = (Get-ItemProperty -LiteralPath "Registry::HKEY_CLASSES_ROOT\$extension" -ErrorAction SilentlyContinue).'(default)'
    if ($progid) {
        $entry.progid = $progid
        $entry.progid_key = (reg query "HKCR\$progid" /s 2>&1 | Out-String).Trim()
        $clsid = (Get-ItemProperty -LiteralPath "Registry::HKEY_CLASSES_ROOT\$progid\CLSID" -ErrorAction SilentlyContinue).'(default)'
        if ($clsid) { $entry.clsid = (reg query "HKCR\CLSID\$clsid" /s 2>&1 | Out-String).Trim() }
    }
    $entry.system_association = (reg query "HKCR\SystemFileAssociations\$extension" /s 2>&1 | Out-String).Trim()
    $types[$extension] = $entry
}
Save 'file-types' $types

# ProjFS is an optional component; enabling it needs administrator rights.
$clock = [Diagnostics.Stopwatch]::StartNew()
try {
    $feature = Enable-WindowsOptionalFeature -Online -FeatureName Client-ProjFS -NoRestart
    $projfsFeature = [ordered]@{ restart_needed = $feature.RestartNeeded; ms = $clock.ElapsedMilliseconds
        state = "$((Get-WindowsOptionalFeature -Online -FeatureName Client-ProjFS).State)" }
} catch { $projfsFeature = [ordered]@{ error = $_.Exception.Message; ms = $clock.ElapsedMilliseconds } }
Save 'projfs-feature' $projfsFeature

# ---------------------------------------------------------------- fixtures
Save 'fixtures' (Invoke-Probe fixtures $fixtures)
$flat = 100000
$zip = Join-Path $fixtures 'flat-100k.zip'
$tar = Join-Path $fixtures 'flat-100k.tar'

# What ArcForge's readers cost on their own, without a file system.
$decode = [ordered]@{}
foreach ($archive in 'big.tar.gz', 'solid.7z', 'solid.rar', 'big.zip') {
    $decode[$archive] = [ordered]@{
        first = Invoke-Probe decode (Join-Path $fixtures $archive) 'big/part00.txt'
        last = Invoke-Probe decode (Join-Path $fixtures $archive) 'big/part15.txt'
    }
}
foreach ($archive in 'flat-100k.zip', 'flat-100k.tar') {
    $summary = Invoke-Probe index (Join-Path $fixtures $archive)
    $decode[$archive] = [ordered]@{ entries = $summary.entries; open_ms = $summary.open_ms; tree_ms = $summary.tree_ms }
}
Save 'decode' $decode

$modes = @('cfapi-shell', 'projfs')
if ($projfsFeature.Contains('error')) { $modes = @('cfapi-shell') }

# ---------------------------------------------------------------- 100,000 files
$listing = [ordered]@{}
foreach ($mode in $modes + @('cfapi')) {
    foreach ($archive in $zip, $tar) {
        if ($mode -eq 'cfapi' -and $archive -eq $tar) { continue }
        $name = "$mode-$([IO.Path]::GetFileName($archive))"
        $session = Start-Provider $mode $archive $name
        $entry = [ordered]@{ mode = $mode; archive = [IO.Path]::GetFileName($archive) }
        if ($session.Error) { $entry.error = $session.Error; $entry.log = @(Read-Log $session.Log); $listing[$name] = $entry; continue }
        $entry.sync_roots_while_mounted = Sync-Roots
        $entry.root_cold = Invoke-Probe list $session.Root
        $entry.files_cold = Invoke-Probe list (Join-Path $session.Root 'files')
        $entry.files_warm = Invoke-Probe list (Join-Path $session.Root 'files')
        $entry.free_used_after_listing = $session.FreeBefore - (Free-Bytes)
        $entry.read_small_cold = Invoke-Probe read (Join-Path $session.Root 'files\f099999.txt')
        $entry.read_small_warm = Invoke-Probe read (Join-Path $session.Root 'files\f099999.txt')
        $entry.try_write = Invoke-Probe try-write (Join-Path $session.Root 'files') (Join-Path $session.Root 'files\f000001.txt')
        $entry.provider = Stop-Provider $session
        $entry.sync_roots_after = Sync-Roots
        $listing[$name] = $entry
    }
}
Save 'listing' $listing

# Explorer itself, on a fresh mount each time.
$explorer = [ordered]@{}
foreach ($mode in $modes) {
    $name = "$mode-explorer-flat"
    $session = Start-Provider $mode $zip $name
    if ($session.Error) { $explorer[$name] = [ordered]@{ error = $session.Error }; continue }
    $measure = Measure-Explorer (Join-Path $session.Root 'files') "$mode-flat-100k.png" $flat
    $explorer[$name] = [ordered]@{ explorer = $measure; provider = (Stop-Provider $session) }
}
$explorer['builtin-zip-flat'] = Measure-Explorer "$zip\files" 'builtin-flat-100k.png' $flat
Save 'explorer-flat' $explorer

# ---------------------------------------------------------------- big files
$big = [ordered]@{}
foreach ($mode in $modes) {
    foreach ($archive in 'big.tar.gz', 'solid.7z', 'solid.rar', 'big.zip') {
        $name = "$mode-$archive"
        $session = Start-Provider $mode (Join-Path $fixtures $archive) $name
        $entry = [ordered]@{}
        if ($session.Error) { $entry.error = $session.Error; $big[$name] = $entry; continue }
        $folder = Join-Path $session.Root 'big'
        $entry.list = Invoke-Probe list $folder
        $entry.last_cold = Invoke-Probe read (Join-Path $folder 'part15.txt')
        $entry.last_warm = Invoke-Probe read (Join-Path $folder 'part15.txt')
        $entry.first_cold = Invoke-Probe read (Join-Path $folder 'part00.txt')
        $entry.free_used_after_reads = $session.FreeBefore - (Free-Bytes)
        $entry.provider = Stop-Provider $session
        $big[$name] = $entry
    }
}
Save 'big-files' $big

# ---------------------------------------------------------------- names
$names = [ordered]@{}
foreach ($mode in $modes) {
    foreach ($archive in 'names.zip', 'names.tar') {
        $name = "$mode-$archive"
        $session = Start-Provider $mode (Join-Path $fixtures $archive) $name
        $entry = [ordered]@{}
        if ($session.Error) { $entry.error = $session.Error; $names[$name] = $entry; continue }
        $entry.tree = @(Get-ChildItem -LiteralPath $session.Root -Recurse -Force -ErrorAction SilentlyContinue |
            ForEach-Object { [ordered]@{ path = $_.FullName.Substring($session.Root.Length + 1); length = $(if ($_.PSIsContainer) { $null } else { $_.Length }); attributes = "$($_.Attributes)" } })
        $entry.read_secret = Invoke-Probe read (Join-Path $session.Root 'secret.txt')
        $entry.read_nested = Invoke-Probe read (Join-Path $session.Root 'nested\inner.zip')
        $entry.read_renamed = Invoke-Probe read (Join-Path $session.Root ('Report' + [char]0xFF1A + ' Q1' + [char]0xFF1F + '.txt'))
        if ($archive -eq 'names.zip') {
            $entry.explorer_root = Measure-Explorer $session.Root "$mode-names-root.png" 1
            $entry.explorer_photos = Measure-Explorer (Join-Path $session.Root 'Photos') "$mode-names-photos.png" 1
        }
        $entry.provider = Stop-Provider $session
        $names[$name] = $entry
    }
}
$names['builtin-names.zip'] = Measure-Explorer (Join-Path $fixtures 'names.zip') 'builtin-names-root.png' 1
Save 'names' $names

# ---------------------------------------------------------------- the provider dies
$crash = [ordered]@{}
foreach ($mode in $modes) {
    $name = "$mode-killed"
    $session = Start-Provider $mode (Join-Path $fixtures 'names.zip') $name
    if ($session.Error) { $crash[$name] = [ordered]@{ error = $session.Error }; continue }
    $entry = [ordered]@{}
    $entry.list_before = Invoke-Probe list $session.Root
    $entry.read_before = Invoke-Probe read (Join-Path $session.Root 'Read me.txt')
    Stop-Process -Id $session.Process.Id -Force
    Start-Sleep -Milliseconds 500
    $entry.list_after = Invoke-Probe list $session.Root
    $entry.read_hydrated_after = Invoke-Probe read (Join-Path $session.Root 'Read me.txt')
    $entry.read_other_after = Invoke-Probe read (Join-Path $session.Root 'Photos\red.bmp')
    $entry.explorer_after = Measure-Explorer $session.Root "$mode-killed.png" 1
    $entry.sync_roots_after_kill = Sync-Roots
    if ($mode -like 'cfapi*') {
        $registered = @(Read-Log $session.Log | Where-Object { $_.event -eq 'registered' } | Select-Object -First 1)
        $id = if ($registered.Count -gt 0) { $registered[0].id } else { $null }
        $entry.cleanup = if ($id) { Invoke-Probe unregister $session.Root '--id' $id } else { Invoke-Probe unregister $session.Root }
    } else {
        $clock = [Diagnostics.Stopwatch]::StartNew()
        try { Remove-Item -LiteralPath $session.Root -Recurse -Force; $entry.cleanup = [ordered]@{ ms = $clock.ElapsedMilliseconds } }
        catch { $entry.cleanup = [ordered]@{ error = $_.Exception.Message } }
    }
    $entry.root_left = (Test-Path -LiteralPath $session.Root)
    $entry.sync_roots_after_cleanup = Sync-Roots
    $crash[$name] = $entry
}
Save 'killed' $crash

# ---------------------------------------------------------------- what Windows does itself
$builtin = [ordered]@{}
$shell = New-Object -ComObject Shell.Application
foreach ($archive in 'flat-100k.zip', 'flat-100k.tar', 'names.zip', 'names.tar', 'big.tar.gz', 'solid.7z', 'solid.rar', 'big.zip') {
    $path = Join-Path $fixtures $archive
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $entry = [ordered]@{}
    try {
        $folder = $shell.NameSpace($path)
        if ($null -eq $folder) { $entry.folder = $false }
        else {
            $entry.folder = $true
            $entry.root_count = $folder.Items().Count
            $entry.root_ms = $clock.ElapsedMilliseconds
            $inner = if ($archive -like 'flat-*') { 'files' } elseif ($archive -like 'names*') { 'Photos' } else { 'big' }
            $clock.Restart()
            $sub = $shell.NameSpace("$path\$inner")
            if ($sub) { $entry.folder_count = $sub.Items().Count; $entry.folder_ms = $clock.ElapsedMilliseconds }
            if ($inner -eq 'big' -and $sub) {
                $target = Join-Path $Work "copy-$archive"
                New-Item -ItemType Directory -Force -Path $target | Out-Null
                $item = $sub.ParseName('part15.txt')
                $clock.Restart()
                $shell.NameSpace($target).CopyHere($item, 4 + 16 + 1024)
                $copied = Join-Path $target 'part15.txt'
                while ($clock.Elapsed.TotalSeconds -lt 300) {
                    if ((Test-Path -LiteralPath $copied) -and (Get-Item -LiteralPath $copied).Length -eq 4194304) {
                        try { [IO.File]::Open($copied, 'Open', 'Read', 'None').Dispose(); break } catch { }
                    }
                    Start-Sleep -Milliseconds 20
                }
                $entry.copy_last_ms = $clock.ElapsedMilliseconds
                $entry.copy_last_sha256 = if (Test-Path -LiteralPath $copied) { (Get-FileHash -Algorithm SHA256 $copied).Hash.ToLowerInvariant() } else { $null }
                Remove-Item -LiteralPath $target -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
    } catch { $entry.error = $_.Exception.Message }
    $builtin[$archive] = $entry
}
foreach ($archive in 'big.tar.gz', 'solid.7z', 'solid.rar') {
    $builtin["explorer-$archive"] = Measure-Explorer (Join-Path $fixtures $archive) "builtin-$archive.png" 1
}
Save 'builtin' $builtin

Save 'sync-roots-at-end' (Sync-Roots)
Remove-Item -LiteralPath $Work -Recurse -Force -ErrorAction SilentlyContinue
Save 'work-left' (Test-Path -LiteralPath $Work)
