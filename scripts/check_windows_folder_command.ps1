# Windows 11 acceptance only, on a fresh, disposable GitHub runner.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Application, [Parameter(Mandatory)][string]$Library)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive -or [Environment]::OSVersion.Version.Build -lt 22000) {
    throw 'The packaged Explorer command replay needs a dedicated hosted Windows desktop.'
}
if (-not (Test-Path -LiteralPath $env:ARCFORGE_CAPTURE_GL_LIBRARY_PATH) -or
    (Get-FileHash -LiteralPath $env:ARCFORGE_CAPTURE_GL_LIBRARY_PATH).Hash -ne $env:ARCFORGE_CAPTURE_GL_LIBRARY_SHA256) {
    throw 'Prepare the capture driver first.'
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FolderVerb {
    [ComImport, Guid("a08ce4d0-fa25-44ab-b57c-c7b1c323e0b9"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface ICommand {
        void GetTitle(IntPtr items, [MarshalAs(UnmanagedType.LPWStr)] out string title);
        void GetIcon(IntPtr items, [MarshalAs(UnmanagedType.LPWStr)] out string icon);
        void GetToolTip(IntPtr items, [MarshalAs(UnmanagedType.LPWStr)] out string help);
        void GetCanonicalName(out Guid guid);
        void GetState(IntPtr items, int slow, out uint state);
        void Invoke(IntPtr items, IntPtr context);
    }
    [DllImport("ole32.dll", PreserveSig=false)]
    static extern void CoCreateInstance(ref Guid clsid, IntPtr outer, uint mode, ref Guid iid,
        [MarshalAs(UnmanagedType.Interface)] out ICommand command);
    [DllImport("shell32.dll", CharSet=CharSet.Unicode, PreserveSig=false)]
    static extern void SHCreateItemFromParsingName(string path, IntPtr context, ref Guid iid, out IntPtr item);
    [DllImport("shell32.dll", PreserveSig=false)]
    static extern void SHCreateShellItemArrayFromShellItem(IntPtr item, ref Guid iid, out IntPtr items);
    public static void Check(string path, bool invoke) {
        Guid clsid = new Guid("65a49a27-c5fb-4743-94ae-a462345d876f");
        Guid iid = typeof(ICommand).GUID;
        Guid shellItem = new Guid("43826d1e-e718-42ee-bc55-a1e261c37bfe");
        Guid array = new Guid("b63ea76d-1f85-456f-a19c-48159efa858b");
        IntPtr item = IntPtr.Zero, items = IntPtr.Zero;
        ICommand command;
        // The class must be resolved from the registered package by COM.
        // Never load the DLL by path or register it as an in-process server.
        CoCreateInstance(ref clsid, IntPtr.Zero, 4, ref iid, out command);
        try {
            SHCreateItemFromParsingName(path, IntPtr.Zero, ref shellItem, out item);
            SHCreateShellItemArrayFromShellItem(item, ref array, out items);
            uint state;
            command.GetState(items, 0, out state);
            if (state != (invoke ? 0u : 2u)) throw new InvalidOperationException("Unexpected selection state " + state);
            if (!invoke) return;
            string title, icon;
            Guid key;
            command.GetTitle(items, out title);
            command.GetIcon(items, out icon);
            command.GetCanonicalName(out key);
            if (key != clsid || title != "Open as folder with ArcForge" ||
                !icon.EndsWith("arcforge.exe,0", StringComparison.OrdinalIgnoreCase))
                throw new InvalidOperationException("The selected command has the wrong identity.");
            Console.WriteLine("Invoking the package command on one Shell item.");
            command.Invoke(items, IntPtr.Zero);
        } finally {
            if (items != IntPtr.Zero) Marshal.Release(items);
            if (item != IntPtr.Zero) Marshal.Release(item);
            Marshal.ReleaseComObject(command);
        }
    }
}
'@

$nonce = [guid]::NewGuid().ToString('N')
$work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP "ArcForge-shell-$nonce")).FullName
$subject = "CN=ArcForge Folder Test $nonce"
$build = & "$PSScriptRoot\build_windows_folder_command.ps1" -Application $Application -Library $Library -Publisher $subject -Version '0.2.0.0' -Output "$work\stage"
if (Get-AppxPackage -Name $build.Name) { throw 'Refusing to replace an installed package.' }
$root = Join-Path $env:LOCALAPPDATA 'ArcForge\Archive folders'
if (Test-Path -LiteralPath $root) { throw 'Only run on a fresh profile.' }
$exe = Join-Path $build.ExternalLocation 'arcforge.exe'
$driver = Join-Path $build.ExternalLocation 'opengl32.dll'
Copy-Item -LiteralPath $env:ARCFORGE_CAPTURE_GL_LIBRARY_PATH -Destination $driver
$sample = [IO.Directory]::CreateDirectory((Join-Path $work 'sample')).FullName
[IO.File]::WriteAllText("$sample\Read me.txt", 'Read-only content.')
$archive = Join-Path $work '-Guide & Notes.zip'
[IO.Compression.ZipFile]::CreateFromDirectory($sample, $archive)
$before = (Get-FileHash -LiteralPath $archive).Hash
$view = Join-Path $root ([IO.Path]::GetFileName($archive))
$package = $null
$cert = $null
$trust = $null
$browser = $null
try {
    # A unique, non-exportable key signs only this disposable identity.
    $cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject $subject -KeyExportPolicy NonExportable -NotAfter (Get-Date).AddDays(1) -CertStoreLocation Cert:\CurrentUser\My
    $public = Export-Certificate -Cert $cert -FilePath "$work\test.cer"
    # On a disposable runner AppX validates the signing leaf against the
    # machine store. Trust only this short-lived leaf, never a root CA.
    $trust = Import-Certificate -FilePath $public.FullName -CertStoreLocation Cert:\LocalMachine\TrustedPeople
    & $build.SignTool sign /fd SHA256 /sha1 $cert.Thumbprint $build.Package
    if ($LASTEXITCODE) { throw 'Test identity signing failed.' }
    Add-AppxPackage -Path $build.Package -ExternalLocation $build.ExternalLocation
    $package = Get-AppxPackage -Name $build.Name
    if ($package.Publisher -ne $subject) { throw 'Unexpected package publisher.' }
    Write-Host "Registered the Windows command on $((Get-CimInstance Win32_OperatingSystem).Caption)."
    # Use the same binary pipe as the desktop. Windows PowerShell can
    # prepend a BOM to the stream when it initializes a StreamWriter.
    $client = Join-Path $work 'helper.py'
    @'
import json
import subprocess
import sys
import threading

def inspect(executable, label):
    proc = subprocess.Popen([executable, "--archive-folder-helper"],
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    timer = threading.Timer(25, proc.kill)
    timer.start()
    try:
        for record in ({"list": True}, {"open": sys.argv[3]}):
            proc.stdin.write(json.dumps(record).encode("utf-8") + b"\n")
            proc.stdin.flush()
            reply = proc.stdout.readline()
            if not reply:
                print(label, "no reply")
                break
            print(label, "helper reply", reply.decode("utf-8").strip())
        proc.stdin.close()
        proc.wait(timeout=30)
        print(label, "helper exit code", proc.returncode, proc.stderr.read().decode("utf-8", "replace"))
    finally:
        timer.cancel()
        if proc.poll() is None:
            proc.kill()
        proc.wait()

inspect(sys.argv[1], "Plain")
inspect(sys.argv[2], "Packaged")
'@ | Set-Content -LiteralPath $client -Encoding UTF8
    & python.exe -IBu $client (Resolve-Path -LiteralPath $Application).Path $exe $archive
    if ($LASTEXITCODE) { throw 'The packaged helper check failed.' }
    [FolderVerb]::Check("$sample\Read me.txt", $false)
    [FolderVerb]::Check($archive, $true)
    $shell = New-Object -ComObject Shell.Application
    $seen = @{}
    $rootSeen = $false
    $start = Get-Date
    $deadline = (Get-Date).AddSeconds(50)
    while (-not $browser -and (Get-Date) -lt $deadline) {
        if (-not $rootSeen -and (Test-Path -LiteralPath $root)) {
            $rootSeen = $true
            Write-Host 'The desktop registered its folder root.'
        }
        foreach ($proc in @(Get-Process -Name arcforge -ErrorAction SilentlyContinue)) {
            $key = "$($proc.Id) $($proc.MainWindowTitle)"
            if (-not $seen.ContainsKey($key)) {
                $seen[$key] = $true
                $process = Get-CimInstance Win32_Process -Filter "ProcessId=$($proc.Id)"
                Write-Host "Explorer verb passed: $($process.CommandLine -match '--open-as-folder --'). Helper: $($process.CommandLine -match '--archive-folder-helper')."
                Write-Host "Staged process $key, session $($proc.SessionId), staged path $($proc.Path -eq $exe)."
            }
        }
        foreach ($candidate in @($shell.Windows())) {
            try {
                if ($candidate.Document.Folder.Self.Path -eq $view) {
                    $browser = $candidate
                    break
                }
            } catch { continue }
        }
        Start-Sleep -Milliseconds 250
    }
    if (-not $browser) {
        if (Test-Path -LiteralPath "$env:LOCALAPPDATA\Packages\$($package.PackageFamilyName)") {
            $paths = @(Get-ChildItem -LiteralPath "$env:LOCALAPPDATA\Packages\$($package.PackageFamilyName)" -Recurse -Filter 'ArcForge' -Directory)
            Write-Host "Package-specific application folders: $($paths.Count)."
            foreach ($path in $paths) {
                Write-Host "Package-local folder: $($path.FullName)"
                Get-ChildItem -LiteralPath $path.FullName -Recurse -Depth 2 -Force -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "Package relative: $($_.FullName.Substring($path.FullName.Length))" }
            }
        }
        $parent = Split-Path -Parent $root
        if (Test-Path -LiteralPath $parent) {
            Get-ChildItem -LiteralPath $parent -Depth 2 -Recurse -Force -ErrorAction SilentlyContinue |
                Where-Object { $_.FullName -like '*Archive folders*' } |
                ForEach-Object { Write-Host "Desktop relative: $($_.FullName.Substring($parent.Length))" }
        }
        Write-Host "Root exists $(Test-Path -LiteralPath $root), view exists $(Test-Path -LiteralPath $view)."
        foreach ($candidate in @($shell.Windows())) {
            try { Write-Host "Shell window: $($candidate.LocationName)" } catch { continue }
        }
        $arc = Get-Process -Name arcforge -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -eq $exe -and $_.MainWindowHandle -ne [IntPtr]::Zero } |
            Select-Object -First 1
        if ($arc) {
            Add-Type -AssemblyName System.Drawing
            Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FolderFrame {
    [StructLayout(LayoutKind.Sequential)] public struct Bounds { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Bounds bounds);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr window, int x, int y, int width, int height, bool repaint);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr window, IntPtr bitmap, uint flags);
}
'@
            $null = [FolderFrame]::MoveWindow($arc.MainWindowHandle,10,10,1460,900,$true)
            Start-Sleep -Seconds 2
            $bounds = New-Object FolderFrame+Bounds
            if ([FolderFrame]::GetWindowRect($arc.MainWindowHandle,[ref]$bounds)) {
                $bitmap = New-Object System.Drawing.Bitmap(($bounds.Right - $bounds.Left), ($bounds.Bottom - $bounds.Top))
                try {
                    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
                    try {
                        $hdc = $graphics.GetHdc()
                        try { $saved = [FolderFrame]::PrintWindow($arc.MainWindowHandle,$hdc,2) }
                        finally { $graphics.ReleaseHdc($hdc) }
                    } finally { $graphics.Dispose() }
                    if ($saved) {
                        $null = [IO.Directory]::CreateDirectory("$env:RUNNER_TEMP\folder-ui")
                        $bitmap.Save("$env:RUNNER_TEMP\folder-ui\command-failed.png", [Drawing.Imaging.ImageFormat]::Png)
                    }
                } finally { $bitmap.Dispose() }
            }
        }
        Get-WinEvent -FilterHashtable @{LogName='Application'; StartTime=$start.AddSeconds(-5)} -ErrorAction SilentlyContinue |
            Where-Object { $_.Id -in 1000,1001 -and $_.Message -match 'arcforge.exe' } |
            ForEach-Object { Write-Host ($_.Message.Split([char]10)[0..5] -join ' ') }
        throw 'No Explorer window opened on the selected folder.'
    }
    if ([IO.File]::ReadAllText("$view\Read me.txt") -cne 'Read-only content.') { throw 'The projected file differs.' }
    if ((Get-FileHash -LiteralPath $archive).Hash -ne $before) { throw 'Archive changed.' }
    Write-Host 'Read the expected member in the folder opened by the registered command.'
} finally {
    if ($browser) { try { $browser.Quit() } catch { Write-Host $_ } }
    try {
        $desktop = @(Get-Process -Name arcforge -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe -and $_.MainWindowHandle -ne [IntPtr]::Zero })
        foreach ($app in $desktop) {
            $null = $app.CloseMainWindow()
            if (-not $app.WaitForExit(30000)) { throw 'The staged application did not close.' }
        }
    } finally {
        try {
            if ($package -and $package.Publisher -eq $subject) { Remove-AppxPackage -Package $package.PackageFullName }
        } finally {
            try {
                if ($trust) { Remove-Item -LiteralPath "Cert:\LocalMachine\TrustedPeople\$($cert.Thumbprint)" }
            } finally {
                if ($cert) { Remove-Item -LiteralPath "Cert:\CurrentUser\My\$($cert.Thumbprint)" -DeleteKey }
            }
        }
    }
}
if (Get-AppxPackage -Name $build.Name) { throw 'The optional command was not removed.' }
if (Test-Path -LiteralPath "Cert:\LocalMachine\TrustedPeople\$($cert.Thumbprint)") { throw 'The test certificate remains.' }
if (Test-Path -LiteralPath $root) { throw 'The folder was not removed.' }
Write-Host 'Command, temporary identity, trust and registration removed.'
