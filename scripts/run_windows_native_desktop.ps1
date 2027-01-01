# Run an existing native GUI check on an isolated hosted Win32 desktop.
param(
    [Parameter(Mandatory)][ValidateSet('WorkspaceRoutes','WaitingJob','StorageTest','LockRetry','ProgramReview','TransferReview','ZoomInspector', 'RadioParts', 'OpenRecovery', 'PlanRecovery', 'FieldNotes', 'Capture', 'Marquee', 'ArchiveOpenScroll', 'ArchivePointer', 'ArchiveSelection', 'FilesAccess', 'ArchiveMove', 'InternalArchiveEdits', 'ArchiveAvailability', 'RasterFormats', 'DocumentWindows', 'ImageBrowser', 'LargePreview', 'KeyboardWorkflow', 'AccessibilityTree', 'NarratorReading', 'DeadKeys', 'InputMethod', 'HeldDivider', 'WinUI')][string]$Check,
    [Parameter(Mandatory)][string]$Output,
    [string]$ChildDesktop,
    [string]$RunDirectory
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The native capture requires a disposable interactive GitHub-hosted Windows runner.'
}
if (-not [IO.Path]::IsPathFullyQualified($Output) -or -not $env:TARGET) {
    throw 'Pass an absolute capture output directory and set TARGET.'
}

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
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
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
            uint result = WaitForSingleObject(child.Process, 2400000);
            if (result == 258)
            {
                using (var process = Process.GetProcessById((int)child.ProcessId))
                    process.Kill(entireProcessTree: true);
                if (WaitForSingleObject(child.Process, 5000) != 0)
                    throw new TimeoutException("The isolated capture timed out and its process did not exit after termination.");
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

function Complete-CaptureDirectory([string]$RunDirectory, [string]$Output, [bool]$Succeeded) {
    try {
        New-Item -ItemType Directory -Force -Path $Output | Out-Null
        Get-ChildItem -LiteralPath $RunDirectory -File | Move-Item -Destination $Output
        # A terminated app may leave its staging directory. Never prompt
        # for recursive removal or hide the original error in finally.
        [IO.Directory]::Delete($RunDirectory, $false)
    } catch {
        if ($Succeeded) { throw }
        Write-Warning "Capture also failed to collect or clean up diagnostics. $($_.Exception.GetBaseException().Message)"
    }
}

function Write-ArchivePointerDesktopBlock([Exception]$Exception) {
    $failure = $Exception.GetBaseException()
    if ($Check -eq 'ArchivePointer' -and $failure -is [ComponentModel.Win32Exception] -and
        $failure.Message -match '^(OpenInputDesktop|CreateDesktopW|SwitchDesktop to test desktop)') {
        New-Item -ItemType Directory -Force -Path $Output | Out-Null
        @{ status = 'blocked'; reason = $failure.Message; source = $env:SOURCE } |
            ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
    }
}

if ($ChildDesktop) {
    $diagnostic = Join-Path $RunDirectory 'capture-desktop.log'
    try {
        [ArcForgeCaptureDesktop]::Verify($ChildDesktop)
        Add-Content -LiteralPath $diagnostic -Value "Capture process is on the active test desktop $ChildDesktop."
        $env:ARCFORGE_CAPTURE_DISPLAY = 'GitHub-hosted isolated native Win32 desktop'
        $application = "target/$env:TARGET/debug/arcforge.exe"
        $commandLog = Join-Path $RunDirectory 'capture-command.log'
        $reportFile = $null
        $expectedStatus = 'captured'
        $global:LASTEXITCODE = 0
        switch ($Check) {
            'WaitingJob' {
                $reportFile = 'check.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/check_windows_waiting_job.ps1" -Application $application -Output $Output *> $commandLog
            }
            'WorkspaceRoutes' {
                $reportFile = 'routes.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/../application/scripts/check_windows_workspace_routes.ps1" -Application $application -Output $Output *> $commandLog
            }
            'LockRetry' {
                & "$PSScriptRoot/check_windows_lock_recovery.ps1" -Application $application -Output $Output *> $commandLog
            }
            'ProgramReview' {
                & "$PSScriptRoot/check_windows_program_review.ps1" -Application $application -Output $Output *> $commandLog
            }
            'TransferReview' {
                & "$PSScriptRoot/check_windows_transfer_supplement.ps1" -Application $application -Output $Output *> $commandLog
            }
            'ZoomInspector' {
                & "$PSScriptRoot/check_windows_zoom_supplement.ps1" -Application $application -Output $Output *> $commandLog
            }
            'RadioParts' {
                & "$PSScriptRoot/check_windows_preset_supplement.ps1" -Application $application -Output $Output *> $commandLog
            }
            'OpenRecovery' {
                if ($env:ARCFORGE_FIELD_NOTES_EXE) { $application = $env:ARCFORGE_FIELD_NOTES_EXE }
                & "$PSScriptRoot/check_windows_open_supplement.ps1" -Application $application -Output $Output *> $commandLog
            }
            'PlanRecovery' {
                if ($env:ARCFORGE_FIELD_NOTES_EXE) { $application = $env:ARCFORGE_FIELD_NOTES_EXE }
                & "$PSScriptRoot/check_windows_plan_supplement.ps1" -Application $application -Output $Output *> $commandLog
            }
            'FieldNotes' {
                if ($env:ARCFORGE_FIELD_NOTES_EXE) { $application = $env:ARCFORGE_FIELD_NOTES_EXE }
                . "$PSScriptRoot/windows_desktop_input.ps1"
                . "$PSScriptRoot/capture_field_notes.ps1"
                $null = New-Item -ItemType Directory -Path $Output
                Save-FieldNotesWorkspace ([IO.Path]::GetFullPath($application)) $Output *> $commandLog
            }
            'Capture' {
                $activation = $null
                if ($env:ARCFORGE_ACTIVATE_GALLERY_DOCUMENT -eq '1' -and $env:TARGET -like 'aarch64-*') {
                    # The editor handoff can leave the document in the background.
                    # Activate only the exact workspace waiting for a native frame
                    # on this isolated desktop. Leave both capture helpers unchanged.
                    $activation = Start-ThreadJob -ArgumentList $Output -ScriptBlock {
                        param($root)
                        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class GalleryWindow {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr window, int command);
}
'@
                        $dir = Join-Path $root 'client'
                        $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
                        $log = Join-Path (Split-Path $root) 'activation.log'
                        $shell = New-Object -ComObject WScript.Shell
                        $handoff = $false
                        while ($true) {
                            Start-Sleep -Milliseconds 250
                            $front = [GalleryWindow]::GetForegroundWindow()
                            [uint32]$owner = 0
                            if (-not [GalleryWindow]::GetWindowThreadProcessId($front,[ref]$owner)) { continue }
                            $editor = Get-Process -Id $owner -ErrorAction SilentlyContinue
                            if (-not $editor -or $editor.SessionId -ne $session -or $editor.ProcessName -ne 'Notepad') { continue }
                            foreach ($entry in @(Get-ChildItem -LiteralPath $dir -Filter '*.ready' -ErrorAction SilentlyContinue)) {
                                $scene = $entry.BaseName
                                if ($scene -notmatch '^(05|08|09|1[5-9]|2[0-5]|2[7-9]|3[0-4]|3[7-9]|4[01]|43|03|65|128|129|47|49|51|109|113|120)-' -or
                                    (Test-Path -LiteralPath "$dir/$scene.continue")) { continue }
                                if ($scene -eq '109-editor-handoff' -and ($handoff -or (Test-Path -LiteralPath "$root/$scene-native-window.png"))) { continue }
                                try {
                                    $meta = Get-Content -LiteralPath "$dir/$scene.json" -Raw | ConvertFrom-Json
                                    $app = Get-Process -Id $meta.process_id -ErrorAction Stop
                                    if ($app.SessionId -ne $session -or $app.ProcessName -ne 'arcforge' -or
                                        $app.MainWindowHandle -eq [IntPtr]::Zero -or $app.MainWindowTitle -cne $meta.window_title) { continue }
                                    if ([GalleryWindow]::GetForegroundWindow() -ne $front -or
                                        (Test-Path -LiteralPath "$dir/$scene.continue")) { continue }
                                    # Minimize only the isolated test editor. Do not close the file.
                                    $minimized = [GalleryWindow]::ShowWindowAsync($front,6)
                                    Start-Sleep -Milliseconds 300
                                    $ok = $shell.AppActivate([int]$app.Id)
                                    Add-Content $log "$scene previous=Notepad minimize=$minimized activate=$ok"
                                    # Notepad must edit the file immediately after this one frame.
                                    # Let the regular Notepad replay validate its own exact tab.
                                    if ($scene -eq '109-editor-handoff') {
                                        $handoff = $true
                                        for ($wait = 0; $wait -lt 65; $wait++) {
                                            if (Test-Path -LiteralPath "$root/$scene-native-window.png") { break }
                                            Start-Sleep -Milliseconds 200
                                        }
                                        if (-not $editor.HasExited) { [void][GalleryWindow]::ShowWindowAsync($front,9) }
                                        Add-Content $log "$scene returned to the editor"
                                    }
                                    break
                                } catch { Add-Content $log "$scene $($_.Exception.Message)" }
                            }
                        }
                    }
                }
                try {
                    & cargo xtask gui-capture --target $env:TARGET --directory $Output *> $commandLog
                } finally {
                    if ($activation) { $activation | Stop-Job -PassThru | Remove-Job }
                }
            }
            'Marquee' {
                $reportFile = 'marquee.json'
                & "$PSScriptRoot/check_windows_marquee.ps1" -Application $application -Output $Output *> $commandLog
            }
            'ArchivePointer' {
                $reportFile = 'replay.json'
                $expectedStatus = 'passed'
                $fixture = Join-Path $RunDirectory 'ArchivePointer.zip'
                & python "$PSScriptRoot/generate_archive_pointer_fixture.py" $fixture
                if ($LASTEXITCODE -ne 0) { throw 'The archive pointer fixture could not be generated.' }
                & "$PSScriptRoot/check_windows_archive_pointer.ps1" -Application $application -Output $Output -Archive $fixture -ExpectedDesktop $ChildDesktop *> $commandLog
            }
            'LargePreview' {
                $reportFile = 'replay.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/check_windows_large_preview.ps1" -Application $application -Output $Output `
                    -Fixtures $env:ARCFORGE_LARGE_PREVIEW_FIXTURES *> $commandLog
            }
            'HeldDivider' {
                $reportFile = 'divider.json'
                & "$PSScriptRoot/check_windows_divider_reversal.ps1" -Application $application -Output $Output *> $commandLog
            }
            'ArchiveOpenScroll' {
                $reportFile = 'replay.json'
                & "$PSScriptRoot/check_windows_archive_open_scroll.ps1" -Application $application -Output $Output *> $commandLog
            }
            'ArchiveSelection' {
                $reportFile = 'replay.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/check_windows_archive_selection.ps1" -Application $application -Output $Output -ExpectedDesktop $ChildDesktop *> $commandLog
            }
            'FilesAccess' {
                $reportFile = 'replay.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/check_windows_files_access.ps1" -Application $application -Output $Output -ExpectedDesktop $ChildDesktop *> $commandLog
            }
            'ArchiveMove' {
                $reportFile = 'replay.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/check_windows_archive_move.ps1" -Application $application -Output $Output -ExpectedDesktop $ChildDesktop *> $commandLog
            }
            'InternalArchiveEdits' {
                $reportFile = 'replay.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/check_windows_internal_archive_edits.ps1" -Application $application -Output $Output -ExpectedDesktop $ChildDesktop *> $commandLog
            }
            'ArchiveAvailability' {
                $reportFile = 'replay.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/check_windows_archive_availability.ps1" -Application $application -Output $Output -ExpectedDesktop $ChildDesktop *> $commandLog
            }
            'RasterFormats' {
                $reportFile = 'replay.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/check_windows_raster_formats.ps1" -Application $application -Output $Output `
                    -Fixtures $env:ARCFORGE_RASTER_FIXTURES -ExpectedDesktop $ChildDesktop *> $commandLog
            }
            'DocumentWindows' {
                if ($env:ARCFORGE_FIELD_NOTES_EXE) { $application = $env:ARCFORGE_FIELD_NOTES_EXE }
                $reportFile = 'replay.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/check_windows_document_windows.ps1" -Application $application -Output $Output -ExpectedDesktop $ChildDesktop *> $commandLog
            }
            'ImageBrowser' {
                $reportFile = 'replay.json'
                $expectedStatus = 'passed'
                $fixture = Join-Path $RunDirectory 'Image Browser.zip'
                & python -B "$PSScriptRoot/generate_image_browser_fixture.py" $fixture
                if ($LASTEXITCODE -ne 0) { throw 'Could not generate the image browser fixture.' }
                $probeArgs = @{ Application = $application; Archive = $fixture; Output = $Output; ExpectedDesktop = $ChildDesktop }
                & "$PSScriptRoot/check_windows_image_browser.ps1" @probeArgs *> $commandLog
            }
            'StorageTest' {
                $reportFile = 'storage.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/check_windows_storage_replay.ps1" -Application $application -Output $Output *> $commandLog
            }
            'KeyboardWorkflow' {
                if ($env:ARCFORGE_FIELD_NOTES_EXE) { $application = $env:ARCFORGE_FIELD_NOTES_EXE }
                $reportFile = 'replay.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/check_windows_keyboard_workflow.ps1" -Application $application -Output $Output *> $commandLog
            }
            'AccessibilityTree' {
                $reportFile = 'accessibility.json'
                $expectedStatus = 'audited'
                & "$PSScriptRoot/check_windows_accessibility_tree.ps1" -Application $application -Output $Output *> $commandLog
            }
            'NarratorReading' {
                if ($env:ARCFORGE_FIELD_NOTES_EXE) { $application = $env:ARCFORGE_FIELD_NOTES_EXE }
                $reportFile = 'narrator.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/check_windows_narrator_reading.ps1" -Application $application -Output $Output *> $commandLog
            }
            'DeadKeys' {
                $reportFile = 'dead-keys.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/check_windows_dead_keys.ps1" -Application $application -Output $Output *> $commandLog
            }
            'WinUI' {
                $reportFile = 'replay.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/../research/winui/check.ps1" -Application $env:ARCFORGE_WINUI_APPLICATION -Output $Output `
                    -ExpectedDesktop $ChildDesktop -Appearance $env:ARCFORGE_WINUI_APPEARANCE -Expected $env:ARCFORGE_WINUI_EXPECTED *> $commandLog
            }
            'InputMethod' {
                $reportFile = 'ime.json'
                $expectedStatus = 'passed'
                & "$PSScriptRoot/check_windows_ime.ps1" -Application $application -Output $Output *> $commandLog
            }
        }
        if ($LASTEXITCODE -eq 0 -and $reportFile) {
            $report = Get-Content -LiteralPath (Join-Path $Output $reportFile) -Raw | ConvertFrom-Json
            if ($report.status -ne $expectedStatus) {
                throw "The $Check check did not capture native input. See $reportFile for $($report.status) details."
            }
        }
        exit $LASTEXITCODE
    } catch {
        Add-Content -LiteralPath $diagnostic -Value $_.Exception.Message
        Write-ArchivePointerDesktopBlock $_.Exception
        exit 1
    }
}

if (Test-Path -LiteralPath $Output) {
    throw 'The capture output directory must be new.'
}
$desktop = "ArcForgeCapture-$([guid]::NewGuid().ToString('N'))"
$RunDirectory = Join-Path $env:RUNNER_TEMP $desktop
$diagnostic = Join-Path $RunDirectory 'capture-desktop.log'
$app = [Environment]::ProcessPath
$arguments = @($app, '-NoProfile', '-NonInteractive', '-File', $PSCommandPath,
    '-Check', $Check, '-Output', $Output, '-ChildDesktop', $desktop, '-RunDirectory', $RunDirectory)
if ($arguments | Where-Object { $_ -match '["\r\n]' -or $_.EndsWith('\') }) {
    throw 'The capture script arguments are not safe to pass to CreateProcess.'
}
$command = ($arguments | ForEach-Object { '"' + $_ + '"' }) -join ' '
New-Item -ItemType Directory -Path $RunDirectory | Out-Null
$captureSucceeded = $false
try {
    $previous = [ArcForgeCaptureDesktop]::InputName()
    Set-Content -LiteralPath $diagnostic -Value "Starting on input desktop $previous."
    $result = [ArcForgeCaptureDesktop]::Run($desktop, $app, $command, (Get-Location).Path)
    if ([ArcForgeCaptureDesktop]::InputName() -ne $previous) {
        throw 'The original runner desktop was not restored.'
    }
    Add-Content -LiteralPath $diagnostic -Value "Original desktop restored. Capture exit code: $result."
    if ($result -ne 0) {
        $captureLog = Join-Path $RunDirectory 'capture-command.log'
        if (Test-Path -LiteralPath $captureLog) { Get-Content -LiteralPath $captureLog -Tail 35 }
        throw "The isolated native capture exited with code $result."
    }
    $captureSucceeded = $true
} catch {
    Add-Content -LiteralPath $diagnostic -Value $_.Exception.Message
    Write-ArchivePointerDesktopBlock $_.Exception
    throw
} finally {
    # The check creates its output. Collect diagnostics even if startup failed.
    Complete-CaptureDirectory $RunDirectory $Output $captureSucceeded
}
