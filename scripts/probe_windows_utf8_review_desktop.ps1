# Run the native archive workflow on a temporary Win32 desktop on a disposable runner.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][string]$Archive,
    [Parameter(Mandatory)][string]$Destination,
    [string]$ChildDesktop
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The desktop probe requires a disposable interactive GitHub-hosted Windows runner.'
}
if (-not [IO.Path]::IsPathFullyQualified($Application) -or
    -not (Test-Path -LiteralPath $Application -PathType Leaf) -or
    -not [IO.Path]::IsPathFullyQualified($Output) -or
    -not [IO.Path]::IsPathFullyQualified($Destination) -or
    -not [IO.Path]::IsPathFullyQualified($Archive) -or
    -not (Test-Path -LiteralPath $Archive -PathType Leaf)) {
    throw 'Pass an existing application, an archive, and an absolute capture output directory.'
}
New-Item -ItemType Directory -Force -Path $Output | Out-Null
$diagnostic = Join-Path $Output 'desktop-probe.log'

Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class ArcForgeCaptureDesktop
{
    const uint ReadObjects = 0x0001;
    const uint CreateWindow = 0x0002;
    const uint WriteObjects = 0x0080;
    const uint SwitchAccess = 0x0100;
    const uint DesktopName = 2;

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct StartupInfo {
        public uint Size;
        public string Reserved, Desktop, Title;
        public uint X, Y, Width, Height, CharactersX, CharactersY, Fill, Flags;
        public ushort Show, ReservedSize;
        public IntPtr ReservedBytes, Input, Output, Error;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct ProcessInfo {
        public IntPtr Process, Thread;
        public uint ProcessId, ThreadId;
    }

    [DllImport("user32.dll", SetLastError = true)]
    static extern IntPtr OpenInputDesktop(uint flags, bool inherit, uint access);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr CreateDesktop(string name, IntPtr device, IntPtr mode, uint flags, uint access, IntPtr attributes);
    [DllImport("user32.dll", SetLastError = true)]
    static extern bool SwitchDesktop(IntPtr desktop);
    [DllImport("user32.dll")] static extern IntPtr GetThreadDesktop(uint thread);
    [DllImport("user32.dll", SetLastError = true)]
    static extern bool CloseDesktop(IntPtr desktop);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool GetUserObjectInformation(IntPtr handle, uint index, StringBuilder value, uint bytes, out uint needed);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern int GetClassName(IntPtr window, StringBuilder name, int capacity);
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr OpenProcess(uint access, bool inherit, uint id);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    static extern int GetPackageFamilyName(IntPtr process, ref uint count, StringBuilder name);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateProcess(string app, StringBuilder command, IntPtr processAttributes, IntPtr threadAttributes,
        bool inherit, uint flags, IntPtr environment, string directory, ref StartupInfo startup, out ProcessInfo process);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern uint WaitForSingleObject(IntPtr handle, uint milliseconds);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool GetExitCodeProcess(IntPtr process, out uint exitCode);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);

    static Win32Exception Failure(string name) { return new Win32Exception(Marshal.GetLastWin32Error(), name); }

    static string Name(IntPtr desktop)
    {
        var name = new StringBuilder(128);
        if (!GetUserObjectInformation(desktop, DesktopName, name, (uint)name.Capacity * sizeof(char), out uint needed))
            throw Failure("GetUserObjectInformation(UOI_NAME)");
        return name.ToString();
    }

    public static string InputName()
    {
        IntPtr input = OpenInputDesktop(0, false, ReadObjects);
        if (input == IntPtr.Zero) throw Failure("OpenInputDesktop");
        try { return Name(input); }
        finally { CloseDesktop(input); }
    }

    public static void Verify(string expected)
    {
        string thread = Name(GetThreadDesktop(GetCurrentThreadId()));
        string input = InputName();
        if (thread != expected || input != expected)
            throw new InvalidOperationException($"Capture desktop mismatch: thread={thread}, input={input}.");
    }

    public static string Foreground()
    {
        IntPtr window = GetForegroundWindow();
        if (window == IntPtr.Zero) return "none";
        var className = new StringBuilder(128);
        GetClassName(window, className, className.Capacity);
        if (GetWindowThreadProcessId(window, out uint pid) == 0) return className.ToString();
        try
        {
            using (var process = Process.GetProcessById((int)pid))
            {
                string image = process.ProcessName;
                if (!image.Equals("WWAHost", StringComparison.OrdinalIgnoreCase))
                    return $"{className} / {image}";
                IntPtr handle = OpenProcess(0x1000, false, pid);
                if (handle == IntPtr.Zero) return $"{className} / {image}";
                try
                {
                    uint count = 128;
                    var family = new StringBuilder((int)count);
                    int result = GetPackageFamilyName(handle, ref count, family);
                    return result == 0 ? $"{className} / {image} / {family}" : $"{className} / {image} / package status {result}";
                }
                finally { CloseHandle(handle); }
            }
        }
        catch (ArgumentException) { return className.ToString(); }
    }

    public static int Run(string name, string app, string command, string directory)
    {
        IntPtr original = OpenInputDesktop(0, false, ReadObjects | SwitchAccess);
        if (original == IntPtr.Zero) throw Failure("OpenInputDesktop");
        IntPtr temporary = IntPtr.Zero;
        bool switched = false;
        ProcessInfo child = default;
        try
        {
            // CreateDesktop assigns the desktop to its caller's thread.
            // A short-lived worker leaves the runner's main thread on Default.
            int createError = 0;
            var creator = new Thread(() =>
            {
                temporary = CreateDesktop(name, IntPtr.Zero, IntPtr.Zero, 0,
                    ReadObjects | CreateWindow | WriteObjects | SwitchAccess, IntPtr.Zero);
                createError = Marshal.GetLastWin32Error();
            });
            creator.Start();
            creator.Join();
            if (temporary == IntPtr.Zero) throw new Win32Exception(createError, "CreateDesktopW");
            if (!SwitchDesktop(temporary)) throw Failure("SwitchDesktop to test desktop");
            switched = true;
            if (InputName() != name) throw new InvalidOperationException("The test desktop did not receive input.");

            var startup = new StartupInfo { Size = (uint)Marshal.SizeOf<StartupInfo>(), Desktop = "WinSta0\\" + name };
            if (!CreateProcess(app, new StringBuilder(command), IntPtr.Zero, IntPtr.Zero, false,
                    0, IntPtr.Zero, directory, ref startup, out child))
                throw Failure("CreateProcess on test desktop");
            uint result = WaitForSingleObject(child.Process, 720000);
            if (result == 258)
            {
                using (var process = Process.GetProcessById((int)child.ProcessId))
                    process.Kill(entireProcessTree: true);
                throw new TimeoutException("The isolated capture timed out.");
            }
            if (result != 0) throw Failure("WaitForSingleObject");
            if (!GetExitCodeProcess(child.Process, out uint code)) throw Failure("GetExitCodeProcess");
            return unchecked((int)code);
        }
        finally
        {
            if (child.Thread != IntPtr.Zero) CloseHandle(child.Thread);
            if (child.Process != IntPtr.Zero) CloseHandle(child.Process);
            bool originalVisible = !switched || SwitchDesktop(original);
            int restoreError = originalVisible ? 0 : Marshal.GetLastWin32Error();
            bool temporaryClosed = temporary == IntPtr.Zero || CloseDesktop(temporary);
            int closeError = temporaryClosed ? 0 : Marshal.GetLastWin32Error();
            CloseDesktop(original);
            if (restoreError != 0) throw new Win32Exception(restoreError, "SwitchDesktop to original");
            if (closeError != 0) throw new Win32Exception(closeError, "CloseDesktop for test desktop");
        }
    }
}
'@

if ($ChildDesktop) {
    try {
        if ($ChildDesktop -cnotmatch '^ArcForgeCapture-[a-f0-9]{32}$') { throw 'Expected a private capture desktop name.' }
        [ArcForgeCaptureDesktop]::Verify($ChildDesktop)
        Add-Content -LiteralPath $diagnostic -Value "Capture process is on the active test desktop $ChildDesktop."
        & (Join-Path $PSScriptRoot 'check_windows_utf8_review.ps1') -Application $Application -Archive $Archive -Destination $Destination -Output (Join-Path $Output 'capture') -ExpectedDesktop $ChildDesktop *> (Join-Path $Output 'isolated-capture-command.log')
        exit 0
    } catch {
        Add-Content -LiteralPath $diagnostic -Value $_.Exception.Message
        exit 1
    }
}

$previous = [ArcForgeCaptureDesktop]::InputName()
Set-Content -LiteralPath $diagnostic -Value "Initial desktop: $previous. Foreground: $([ArcForgeCaptureDesktop]::Foreground())"
$desktop = "ArcForgeCapture-$([guid]::NewGuid().ToString('N'))"
$app = [Environment]::ProcessPath
$arguments = @($app, '-NoProfile', '-NonInteractive', '-File', $PSCommandPath, '-Application', $Application,
    '-Archive', $Archive, '-Destination', $Destination, '-Output', $Output, '-ChildDesktop', $desktop)
if ($arguments | Where-Object { $_ -match '["\r\n]' -or $_.EndsWith('\') }) {
    throw 'The capture script arguments are not safe to pass to CreateProcess.'
}
$command = ($arguments | ForEach-Object { '"' + $_ + '"' }) -join ' '
try {
    $result = [ArcForgeCaptureDesktop]::Run($desktop, $app, $command, (Get-Location).Path)
    if ([ArcForgeCaptureDesktop]::InputName() -ne $previous) {
        throw 'The original runner desktop was not restored.'
    }
    Add-Content -LiteralPath $diagnostic -Value "Original desktop restored. Capture exit code: $result."
    exit $result
} catch {
    Add-Content -LiteralPath $diagnostic -Value $_.Exception.Message
    throw
}
