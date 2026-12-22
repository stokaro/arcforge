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
using System.Text;
public static class FolderVerb {
    [DllImport("shlwapi.dll", CharSet = CharSet.Unicode)]
    static extern int AssocQueryStringW(int flags, int kind, string association, string extra, StringBuilder value, ref uint size);
    public static string Association(string extension, bool program) {
        const int AssocStrCommand = 1, AssocStrProgId = 20;
        uint size = 32768;
        var value = new StringBuilder((int)size);
        int result = AssocQueryStringW(0, program ? AssocStrProgId : AssocStrCommand,
            extension, null, value, ref size);
        if (result == 0 && value.Length != 0) return value.ToString();
        // Delegated Shell verbs can have a ProgID without a command line.
        return string.Format("<0x{0:x8}>", result);
    }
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

function Read-Association([string]$Extension) {
    $program = [FolderVerb]::Association($Extension, $true)
    $command = [FolderVerb]::Association($Extension, $false)
    $hasProgram = $program -notlike '<0x*>'
    $hasCommand = $command -notlike '<0x*>'
    Write-Host "$Extension has a ProgID: $hasProgram, a command line: $hasCommand"
    if (-not ($hasProgram -or $hasCommand)) {
        throw "Cannot verify the default app for $Extension (ProgID $program, command $command)."
    }
    return @{ Program = $program; Command = $command }
}

function Assert-DefaultCommands($Expected) {
    foreach ($extension in $Expected.Keys) {
        $current = Read-Association $extension
        if ($current.Program -cne $Expected[$extension].Program -or
            $current.Command -cne $Expected[$extension].Command) {
            throw "The default app for $extension changed."
        }
    }
}

$defaults = @{}
foreach ($extension in @('.zip', '.7z', '.tar')) {
    $defaults[$extension] = Read-Association $extension
}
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
    Assert-DefaultCommands $defaults
    [FolderVerb]::Check("$sample\Read me.txt", $false)
    [FolderVerb]::Check($archive, $true)
    $shell = New-Object -ComObject Shell.Application
    $deadline = (Get-Date).AddSeconds(50)
    while (-not $browser -and (Get-Date) -lt $deadline) {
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
Assert-DefaultCommands $defaults
Write-Host 'Command, temporary identity, trust and registration removed. Default commands unchanged.'
