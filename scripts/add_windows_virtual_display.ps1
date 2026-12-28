# Add a second, virtual monitor to a disposable GitHub-hosted Windows runner.
#
# Test-only. It installs the signed Virtual Display Driver (an Indirect Display
# Driver, MIT license, https://github.com/VirtualDrivers/Virtual-Display-Driver)
# from a pinned release asset, creates its root device and waits until Windows
# reports a second monitor. Nothing is installed outside the runner, and the
# runner is discarded after the job.
param(
    [Parameter(Mandatory)][string]$Report,
    [ValidateSet('x64', 'ARM64')][string]$Architecture = $(if ([Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq 'Arm64') { 'ARM64' } else { 'x64' })
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'The virtual display driver is installed only on a disposable GitHub-hosted Windows runner.'
}

# Release 26.12.3 (IddCx 1.11), driver-only packages.
$Release = '26.12.3'
$Assets = @{
    x64 = @{ Name = 'VirtualDisplayDriver-x64.Driver.Only.zip'; Sha256 = '9238068c6288e05445381e7bfb111d71e1a554d44f5f9293d5156d181c83c066' }
    ARM64 = @{ Name = 'VirtualDisplayDriver-ARM64.Driver.Only.zip'; Sha256 = '7cab01391c58219fd37d04d01114a1f9b55241c321b3b0b074ffbaa3868c2274' }
}
$HardwareId = 'Root\MttVDD'

Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;

public static class ArcForgeDeviceNode
{
    [StructLayout(LayoutKind.Sequential)]
    struct DeviceInfoData { public uint Size; public Guid ClassGuid; public uint DevInst; public IntPtr Reserved; }

    [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool SetupDiGetINFClassW(string inf, out Guid classGuid, StringBuilder className, uint size, out uint required);
    [DllImport("setupapi.dll", SetLastError = true)]
    static extern IntPtr SetupDiCreateDeviceInfoList(ref Guid classGuid, IntPtr parent);
    [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool SetupDiCreateDeviceInfoW(IntPtr set, string name, ref Guid classGuid, string description, IntPtr parent, uint flags, ref DeviceInfoData data);
    [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool SetupDiSetDeviceRegistryPropertyW(IntPtr set, ref DeviceInfoData data, uint property, byte[] buffer, uint size);
    [DllImport("setupapi.dll", SetLastError = true)]
    static extern bool SetupDiCallClassInstaller(uint function, IntPtr set, ref DeviceInfoData data);
    [DllImport("setupapi.dll", SetLastError = true)]
    static extern bool SetupDiDestroyDeviceInfoList(IntPtr set);
    [DllImport("newdev.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool UpdateDriverForPlugAndPlayDevicesW(IntPtr parent, string hardwareId, string inf, uint flags, out bool reboot);

    // Create a root-enumerated device with the hardware id, as devcon install
    // does, and install the INF's driver on it. Returns whether Windows asks
    // for a restart.
    public static bool Create(string inf, string hardwareId)
    {
        var name = new StringBuilder(64);
        if (!SetupDiGetINFClassW(inf, out Guid classGuid, name, (uint)name.Capacity, out uint required))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SetupDiGetINFClass");
        IntPtr set = SetupDiCreateDeviceInfoList(ref classGuid, IntPtr.Zero);
        if (set == new IntPtr(-1)) throw new Win32Exception(Marshal.GetLastWin32Error(), "SetupDiCreateDeviceInfoList");
        try
        {
            var data = new DeviceInfoData { Size = (uint)Marshal.SizeOf<DeviceInfoData>() };
            if (!SetupDiCreateDeviceInfoW(set, name.ToString(), ref classGuid, null, IntPtr.Zero, 1, ref data))
                throw new Win32Exception(Marshal.GetLastWin32Error(), "SetupDiCreateDeviceInfo");
            byte[] ids = Encoding.Unicode.GetBytes(hardwareId + "\0\0");
            if (!SetupDiSetDeviceRegistryPropertyW(set, ref data, 1, ids, (uint)ids.Length))
                throw new Win32Exception(Marshal.GetLastWin32Error(), "SetupDiSetDeviceRegistryProperty");
            if (!SetupDiCallClassInstaller(0x19, set, ref data))
                throw new Win32Exception(Marshal.GetLastWin32Error(), "DIF_REGISTERDEVICE");
        }
        finally { SetupDiDestroyDeviceInfoList(set); }
        if (!UpdateDriverForPlugAndPlayDevicesW(IntPtr.Zero, hardwareId, inf, 1, out bool reboot))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "UpdateDriverForPlugAndPlayDevices");
        return reboot;
    }

    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    public static int Monitors() { return GetSystemMetrics(80); }
}
'@

# Run a program with both streams read asynchronously: the runner's
# ErrorActionPreference of Stop must not stop at a line on standard error,
# and a full pipe must not block the program.
function Invoke-Native([string]$Path, [string[]]$Arguments) {
    $start = [Diagnostics.ProcessStartInfo]::new($Path)
    foreach ($argument in $Arguments) { $start.ArgumentList.Add($argument) }
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $process = [Diagnostics.Process]::Start($start)
    $out = $process.StandardOutput.ReadToEndAsync()
    $err = $process.StandardError.ReadToEndAsync()
    if (-not $process.WaitForExit(180000)) { $process.Kill(); throw "$Path did not finish." }
    $process.WaitForExit()
    [ordered]@{ exit_code = $process.ExitCode; stdout = $out.Result.Trim(); stderr = $err.Result.Trim() }
}

function Describe-Signature([string]$Path) {
    $signature = Get-AuthenticodeSignature -LiteralPath $Path
    [ordered]@{
        file = [IO.Path]::GetFileName($Path)
        status = $signature.Status.ToString()
        signer = if ($signature.SignerCertificate) { $signature.SignerCertificate.Subject } else { $null }
        issuer = if ($signature.SignerCertificate) { $signature.SignerCertificate.Issuer } else { $null }
        thumbprint = if ($signature.SignerCertificate) { $signature.SignerCertificate.Thumbprint } else { $null }
    }
}

function Get-Displays {
    @(Get-CimInstance -ClassName Win32_PnPEntity -Filter "PNPClass = 'Monitor' OR PNPClass = 'Display'" |
        ForEach-Object { [ordered]@{ name = $_.Name; class = $_.PNPClass; status = $_.Status; device = $_.PNPDeviceID } })
}

$state = [ordered]@{
    status = 'started'
    driver = [ordered]@{
        project = 'https://github.com/VirtualDrivers/Virtual-Display-Driver'
        license = 'MIT'
        release = $Release
        asset = $Assets[$Architecture].Name
        sha256 = $Assets[$Architecture].Sha256
        hardware_id = $HardwareId
    }
    monitors_before = [ArcForgeDeviceNode]::Monitors()
    devices_before = Get-Displays
}
try {
    $work = Join-Path $env:RUNNER_TEMP ('virtual-display-' + [Guid]::NewGuid().ToString('N'))
    $null = New-Item -ItemType Directory -Path $work
    $archive = Join-Path $work $Assets[$Architecture].Name
    gh release download $Release --repo VirtualDrivers/Virtual-Display-Driver --pattern $Assets[$Architecture].Name --output $archive
    if ($LASTEXITCODE) { throw "Cannot fetch the pinned display package for $Architecture." }
    $digest = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($digest -ne $Assets[$Architecture].Sha256) { throw "The driver package digest $digest does not match the pinned release asset." }
    $package = Join-Path $work 'driver'
    Expand-Archive -LiteralPath $archive -DestinationPath $package
    $inf = Join-Path $package 'MttVDD.inf'
    $state.signatures = @(
        Describe-Signature (Join-Path $package 'MttVDD.cat')
        Describe-Signature (Join-Path $package 'MttVDD.dll')
    )

    # The driver reads its monitor count and modes from this folder.
    $settings = 'C:\VirtualDisplayDriver'
    if (Test-Path -LiteralPath $settings) { throw "$settings already exists on this runner." }
    $null = New-Item -ItemType Directory -Path $settings
    Copy-Item -LiteralPath (Join-Path $package 'vdd_settings.xml') -Destination $settings

    # Trust the package's publisher so Windows installs it without asking.
    $catalog = Get-AuthenticodeSignature -LiteralPath (Join-Path $package 'MttVDD.cat')
    if ($catalog.Status -ne 'Valid' -or -not $catalog.SignerCertificate) {
        throw "The pinned display catalog did not pass signature verification ($($catalog.Status))."
    }
    $store = [Security.Cryptography.X509Certificates.X509Store]::new('TrustedPublisher', 'LocalMachine')
    $store.Open('ReadWrite')
    try { $store.Add($catalog.SignerCertificate) } finally { $store.Close() }
    $state.trusted_publisher = $catalog.SignerCertificate.Subject

    $state.add_driver = Invoke-Native "$env:SystemRoot\System32\pnputil.exe" @('/add-driver', $inf)
    $state.restart_requested = [ArcForgeDeviceNode]::Create($inf, $HardwareId)

    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ([ArcForgeDeviceNode]::Monitors() -lt 2 -and $clock.Elapsed.TotalSeconds -lt 90) { Start-Sleep -Milliseconds 500 }
    $state.seconds_to_monitor = [math]::Round($clock.Elapsed.TotalSeconds, 1)
    $state.monitors_after = [ArcForgeDeviceNode]::Monitors()
    $state.devices_after = Get-Displays
    $state.device = Invoke-Native "$env:SystemRoot\System32\pnputil.exe" @('/enum-devices', '/class', 'Display', '/drivers')
    if ($state.monitors_after -lt 2) { throw 'Windows did not report a second monitor after the driver started.' }
    $state.status = 'second-monitor'
} catch {
    $state.status = 'failed'
    $state.reason = $_.Exception.Message
    throw
} finally {
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $Report))
    $state | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Report -Encoding utf8
}
