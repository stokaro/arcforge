<#
CI-only capture of an actual ArcForge-owned Windows Common Item Save dialog.
Usage: pwsh -NoProfile -File capture_windows_dialog.ps1 -AppProcessId 1234 `
  -Title 'Exact native dialog title' -Output 'C:\capture\save-panel.png'

Pixels come from the interactive desktop, including the native window frame.
No client rendering, synthetic image, overwrite, or global keyboard input is used.
Win32 contracts: learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getwindow
learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setthreaddpiawarenesscontext
learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getwindowrect
learn.microsoft.com/windows/win32/api/winuser/nf-winuser-attachthreadinput
learn.microsoft.com/windows/win32/menurc/wm-command
#>
param(
    [uint32]$AppProcessId = 0,
    [string]$Title = '',
    [string]$Output = ''
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

try {
    if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true') {
        throw 'Native Windows dialog capture is restricted to the Windows CI desktop.'
    }
    if ($AppProcessId -eq 0 -or $AppProcessId -gt [int]::MaxValue -or
        [string]::IsNullOrEmpty($Title) -or $Title.Length -gt 4096 -or
        $Title.Contains([char]0) -or [string]::IsNullOrEmpty($Output)) {
        throw 'AppProcessId, exact nonempty Title, and a new absolute PNG Output are required.'
    }
    if (-not [IO.Path]::IsPathFullyQualified($Output) -or
        [IO.Path]::GetExtension($Output) -ine '.png') {
        throw 'Output must be an absolute PNG path.'
    }
    $CapturePath = [IO.Path]::GetFullPath($Output)
    if (-not [IO.Directory]::Exists([IO.Path]::GetDirectoryName($CapturePath))) {
        throw 'The output directory must already exist.'
    }
    if (Test-Path -LiteralPath $CapturePath) {
        throw 'Refusing to overwrite an existing capture path.'
    }

    # Add-Type with explicit references does not retain its default .NET references
    # in PowerShell 7. Use that installation's matching reference set plus Drawing.
    # .NET 10 Drawing types also implement interfaces from its private Windows
    # assemblies; include the installed companions when compiling those types.
    Add-Type -AssemblyName System.Drawing.Common
    $DrawingReferences = @([Drawing.Bitmap].Assembly.Location) + @(
        Get-ChildItem -LiteralPath ([IO.Path]::GetDirectoryName([Drawing.Bitmap].Assembly.Location)) `
            -Filter 'System.Private.Windows.*.dll' |
            ForEach-Object { $_.FullName }
    )
    $DrawingReferenceNames = @(
        $DrawingReferences | ForEach-Object { [IO.Path]::GetFileName($_) }
    )
    $CompilationReferences = @(
        Get-ChildItem -LiteralPath (Join-Path $PSHOME 'ref') -Filter '*.dll' |
            Where-Object { $DrawingReferenceNames -notcontains $_.Name } |
            ForEach-Object { $_.FullName }
    ) + $DrawingReferences
    $CompilationReferences = @($CompilationReferences | Sort-Object -Unique)
    $CaptureSource = @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

namespace ArcForge.Capture
{
    public sealed class DialogCaptureResult
    {
        public ulong WindowId;
        public uint ProcessId;
        public ulong ParentWindowId;
        public uint ParentProcessId;
        public string Title;
        public int X, Y, Width, Height;
        public uint Dpi;
        public string[] ControlClasses;
    }

    public static class WindowsSaveDialog
    {
        [StructLayout(LayoutKind.Sequential)]
        private struct Rect
        {
            public int Left, Top, Right, Bottom;
            public int Width { get { return Right - Left; } }
            public int Height { get { return Bottom - Top; } }
            public bool Same(Rect other)
            {
                return Left == other.Left && Top == other.Top &&
                    Right == other.Right && Bottom == other.Bottom;
            }
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct NativePoint
        {
            public int X, Y;
            public NativePoint(int x, int y) { X = x; Y = y; }
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct NativeMessage
        {
            public IntPtr Window;
            public uint Message;
            public UIntPtr WParam;
            public IntPtr LParam;
            public uint Time;
            public NativePoint Point;
            public uint Private;
        }

        private sealed class Dialog
        {
            public IntPtr Window, Owner, CancelButton;
            public uint ProcessId, OwnerProcessId, ThreadId;
            public string[] ControlClasses;
        }

        private delegate bool EnumWindowProc(IntPtr window, IntPtr parameter);
        [DllImport("user32.dll")]
        private static extern bool EnumWindows(EnumWindowProc callback, IntPtr parameter);
        [DllImport("user32.dll")]
        private static extern bool EnumChildWindows(IntPtr window, EnumWindowProc callback, IntPtr parameter);
        [DllImport("user32.dll")]
        private static extern bool IsWindow(IntPtr window);
        [DllImport("user32.dll")]
        private static extern bool IsWindowVisible(IntPtr window);
        [DllImport("user32.dll")]
        private static extern bool IsWindowEnabled(IntPtr window);
        [DllImport("user32.dll")]
        private static extern bool IsIconic(IntPtr window);
        [DllImport("user32.dll")]
        private static extern IntPtr GetWindow(IntPtr window, uint command);
        [DllImport("user32.dll")]
        private static extern IntPtr GetAncestor(IntPtr window, uint flags);
        [DllImport("user32.dll")]
        private static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern int GetWindowTextW(IntPtr window, StringBuilder text, int capacity);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern int GetClassNameW(IntPtr window, StringBuilder text, int capacity);
        [DllImport("user32.dll")]
        private static extern int GetDlgCtrlID(IntPtr window);
        [DllImport("user32.dll")]
        private static extern bool ShowWindowAsync(IntPtr window, int command);
        [DllImport("user32.dll")]
        private static extern bool BringWindowToTop(IntPtr window);
        [DllImport("user32.dll")]
        private static extern bool SetForegroundWindow(IntPtr window);
        [DllImport("user32.dll")]
        private static extern IntPtr GetForegroundWindow();
        [DllImport("kernel32.dll")]
        private static extern uint GetCurrentThreadId();
        [DllImport("user32.dll")]
        private static extern bool PeekMessageW(out NativeMessage message, IntPtr window,
            uint first, uint last, uint remove);
        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool AttachThreadInput(uint thread, uint otherThread, bool attach);
        [DllImport("user32.dll")]
        private static extern IntPtr WindowFromPoint(NativePoint point);
        [DllImport("user32.dll")]
        private static extern int GetSystemMetrics(int index);
        [DllImport("user32.dll", SetLastError = true)]
        private static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
        [DllImport("user32.dll")]
        private static extern uint GetDpiForWindow(IntPtr window);
        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool PostMessageW(IntPtr window, uint message, UIntPtr word, IntPtr value);
        [DllImport("dwmapi.dll", EntryPoint = "DwmGetWindowAttribute")]
        private static extern int GetFrameBounds(IntPtr window, uint attribute, out Rect value, int size);
        [DllImport("dwmapi.dll", EntryPoint = "DwmGetWindowAttribute")]
        private static extern int GetCloaked(IntPtr window, uint attribute, out int value, int size);
        [DllImport("dwmapi.dll")]
        private static extern int DwmFlush();

        private static string WindowText(IntPtr window)
        {
            var text = new StringBuilder(4097);
            GetWindowTextW(window, text, text.Capacity);
            return text.ToString();
        }

        private static string WindowClass(IntPtr window)
        {
            var text = new StringBuilder(256);
            GetClassNameW(window, text, text.Capacity);
            return text.ToString();
        }

        private static uint WindowProcess(IntPtr window)
        {
            uint processId;
            GetWindowThreadProcessId(window, out processId);
            return processId;
        }

        private static ulong HandleValue(IntPtr handle)
        {
            return unchecked((ulong)handle.ToInt64());
        }

        private static Dialog Inspect(IntPtr window, uint appProcessId, string title)
        {
            uint processId;
            uint threadId = GetWindowThreadProcessId(window, out processId);
            if (threadId == 0 || processId != appProcessId || !IsWindowVisible(window) ||
                WindowClass(window) != "#32770" ||
                !String.Equals(WindowText(window), title, StringComparison.Ordinal))
                throw new InvalidOperationException("Dialog identity, visibility, class or title changed.");
            int cloaked;
            if (GetCloaked(window, 14, out cloaked, sizeof(int)) != 0 || cloaked != 0)
                throw new InvalidOperationException("The native dialog is cloaked or has no DWM visibility evidence.");

            // GW_OWNER is the ownership relationship; GetParent is not used.
            IntPtr owner = GetWindow(window, 4);
            if (owner == IntPtr.Zero || owner == window)
                throw new InvalidOperationException("Native dialog has no application owner.");
            var owners = new HashSet<IntPtr>();
            owners.Add(window);
            IntPtr current = owner;
            while (current != IntPtr.Zero)
            {
                if (owners.Count >= 32 || !owners.Add(current) || !IsWindow(current) ||
                    WindowProcess(current) != appProcessId)
                    throw new InvalidOperationException("Native dialog owner chain is invalid or belongs to another process.");
                current = GetWindow(current, 4);
            }
            if (!IsWindowVisible(owner))
                throw new InvalidOperationException("Native dialog owner is not a visible application window.");

            var classes = new HashSet<string>(StringComparer.Ordinal);
            var cancelButtons = new List<IntPtr>();
            bool saveButton = false;
            bool foreignControl = false;
            int childCount = 0;
            EnumChildWindows(window, delegate(IntPtr child, IntPtr ignored) {
                if (++childCount > 1024) return false;
                string childClass = WindowClass(child);
                classes.Add(childClass);
                if (childClass == "DirectUIHWND" || childClass == "DUIViewWndClassName" ||
                    childClass == "SHELLDLL_DefView" || childClass == "Button")
                {
                    if (WindowProcess(child) != appProcessId) foreignControl = true;
                }
                if (childClass == "Button" && IsWindowVisible(child) &&
                    GetAncestor(child, 2) == window)
                {
                    int id = GetDlgCtrlID(child);
                    if (id == 1) saveButton = true;
                    if (id == 2 && IsWindowEnabled(child)) cancelButtons.Add(child);
                }
                return true;
            }, IntPtr.Zero);
            if (childCount > 1024 || foreignControl || !classes.Contains("DirectUIHWND") ||
                !(classes.Contains("DUIViewWndClassName") || classes.Contains("SHELLDLL_DefView")) ||
                !classes.Contains("Edit") || !saveButton || cancelButtons.Count != 1)
                throw new InvalidOperationException("Common Item Dialog controls are not ready or verified: " +
                    String.Join(",", classes));
            var sortedClasses = new List<string>(classes);
            sortedClasses.Sort(StringComparer.Ordinal);
            return new Dialog {
                Window = window, Owner = owner, CancelButton = cancelButtons[0],
                ProcessId = processId, OwnerProcessId = WindowProcess(owner),
                ThreadId = threadId, ControlClasses = sortedClasses.ToArray()
            };
        }

        private static Rect Bounds(IntPtr window)
        {
            Rect bounds;
            // DWM frame bounds are physical pixels, include native chrome, and
            // omit only the invisible resize borders from GetWindowRect.
            if (GetFrameBounds(window, 9, out bounds, Marshal.SizeOf<Rect>()) != 0)
                throw new InvalidOperationException("Could not read physical DWM window bounds.");
            if (bounds.Width < 240 || bounds.Height < 180 || bounds.Width > 8192 ||
                bounds.Height > 8192 || (long)bounds.Width * bounds.Height > 32L * 1024 * 1024)
                throw new InvalidOperationException("Native dialog bounds are empty, too small or excessive.");
            int desktopX = GetSystemMetrics(76), desktopY = GetSystemMetrics(77);
            int desktopWidth = GetSystemMetrics(78), desktopHeight = GetSystemMetrics(79);
            if (desktopWidth <= 0 || desktopHeight <= 0 || bounds.Left < desktopX ||
                bounds.Top < desktopY || bounds.Right > (long)desktopX + desktopWidth ||
                bounds.Bottom > (long)desktopY + desktopHeight)
                throw new InvalidOperationException("The full native dialog is not inside the interactive desktop.");
            return bounds;
        }

        private static string WindowIdentity(IntPtr window)
        {
            uint processId = WindowProcess(window);
            string identity = "HWND=" + HandleValue(window) + ", PID=" + processId +
                ", class=" + WindowClass(window);
            try
            {
                using (var process = Process.GetProcessById(checked((int)processId)))
                    identity += ", process=" + process.ProcessName + ", session=" + process.SessionId;
            }
            catch (Exception error)
            {
                identity += ", process-query=" + error.GetType().Name;
            }
            string title = WindowText(window).Replace('\r', ' ').Replace('\n', ' ');
            return identity + ", title=" + title.Substring(0, Math.Min(title.Length, 160));
        }

        private static void Activate(Dialog dialog, uint appProcessId, string title)
        {
            BringWindowToTop(dialog.Window);
            SetForegroundWindow(dialog.Window);
            if (GetForegroundWindow() == dialog.Window) return;

            // A CI desktop can retain another process's foreground input queue.
            // Share that state only while activating the verified native dialog.
            // PM_NOREMOVE ensures this helper has a queue without consuming input.
            NativeMessage pending;
            PeekMessageW(out pending, IntPtr.Zero, 0, 0, 0);
            uint currentThread = GetCurrentThreadId();
            IntPtr foreground = GetForegroundWindow();
            uint foregroundProcess;
            uint foregroundThread = GetWindowThreadProcessId(foreground, out foregroundProcess);
            var attachedThreads = new List<uint>();
            try
            {
                foreach (uint thread in new uint[] { foregroundThread, dialog.ThreadId })
                {
                    if (thread == 0 || thread == currentThread || attachedThreads.Contains(thread))
                        continue;
                    if (!AttachThreadInput(currentThread, thread, true))
                        throw new InvalidOperationException("Native foreground input attachment failed for thread " +
                            thread + " (Win32 " + Marshal.GetLastWin32Error() + "); foreground " +
                            WindowIdentity(GetForegroundWindow()));
                    attachedThreads.Add(thread);
                }
                Revalidate(dialog, appProcessId, title);
                BringWindowToTop(dialog.Window);
                SetForegroundWindow(dialog.Window);
            }
            finally
            {
                bool detachFailed = false;
                int detachError = 0;
                for (int index = attachedThreads.Count - 1; index >= 0; index--)
                    if (!AttachThreadInput(currentThread, attachedThreads[index], false))
                    {
                        detachFailed = true;
                        detachError = Marshal.GetLastWin32Error();
                    }
                // A failed detach ends this helper instead of retrying with shared
                // queues still attached. Process exit releases its thread state.
                if (detachFailed)
                    throw new Win32Exception(detachError, "Could not detach the native capture input queue.");
            }
        }

        private static string VisibilityFailure(IntPtr window, Rect bounds)
        {
            IntPtr foreground = GetForegroundWindow();
            if (foreground != window)
                return "Native dialog is not foreground; expected " + WindowIdentity(window) +
                    "; foreground " + WindowIdentity(foreground);
            if (IsIconic(window)) return "The verified native dialog is minimized.";
            // Check interior points, avoiding rounded DWM corners and shadows.
            foreach (int x in new int[] { bounds.Left + 32, bounds.Left + bounds.Width / 2, bounds.Right - 32 })
                foreach (int y in new int[] { bounds.Top + 16, bounds.Top + bounds.Height / 2, bounds.Bottom - 24 })
                {
                    IntPtr hit = WindowFromPoint(new NativePoint(x, y));
                    IntPtr root = GetAncestor(hit, 2);
                    if (root != window)
                        return "Native dialog is obscured at (" + x + "," + y + ") by " +
                            WindowIdentity(root) + "; hit " + WindowIdentity(hit);
                }
            return null;
        }

        private static bool Unobscured(IntPtr window, Rect bounds)
        {
            return VisibilityFailure(window, bounds) == null;
        }

        private static Dialog WaitForDialog(Process application, uint appProcessId, string title,
            out Rect settledBounds)
        {
            var deadline = Stopwatch.StartNew();
            Dialog previous = null;
            Rect previousBounds = new Rect();
            int stableObservations = 0;
            string lastReason = "No visible dialog with the requested process, class and exact title.";
            while (deadline.ElapsedMilliseconds < 20000)
            {
                if (application.HasExited)
                    throw new InvalidOperationException("The application exited before its native Save dialog was captured.");
                var candidates = new List<IntPtr>();
                EnumWindows(delegate(IntPtr window, IntPtr ignored) {
                    if (IsWindowVisible(window) && WindowProcess(window) == appProcessId &&
                        WindowClass(window) == "#32770" &&
                        String.Equals(WindowText(window), title, StringComparison.Ordinal))
                        candidates.Add(window);
                    return true;
                }, IntPtr.Zero);
                if (candidates.Count > 1)
                    throw new InvalidOperationException("More than one native dialog matches the exact capture identity.");
                if (candidates.Count == 1)
                {
                    try
                    {
                        Dialog dialog = Inspect(candidates[0], appProcessId, title);
                        if (IsIconic(dialog.Owner)) ShowWindowAsync(dialog.Owner, 9);
                        if (IsIconic(dialog.Window)) ShowWindowAsync(dialog.Window, 9);
                        if (GetForegroundWindow() != dialog.Window)
                            Activate(dialog, appProcessId, title);
                        Rect bounds = Bounds(dialog.Window);
                        string visibilityFailure = VisibilityFailure(dialog.Window, bounds);
                        if (visibilityFailure != null)
                            throw new InvalidOperationException(visibilityFailure);
                        if (previous != null && previous.Window == dialog.Window &&
                            previous.Owner == dialog.Owner && previousBounds.Same(bounds))
                            stableObservations++;
                        else
                            stableObservations = 1;
                        previous = dialog;
                        previousBounds = bounds;
                        // Four successive observed frames, not a fixed readiness delay.
                        if (stableObservations >= 4)
                        {
                            settledBounds = bounds;
                            return dialog;
                        }
                    }
                    catch (InvalidOperationException error)
                    {
                        previous = null;
                        stableObservations = 0;
                        lastReason = error.Message;
                    }
                }
                else
                {
                    previous = null;
                    stableObservations = 0;
                }
                Thread.Sleep(100);
            }
            throw new TimeoutException("Native Save dialog did not become ready within 20 seconds. " + lastReason);
        }

        private static void Revalidate(Dialog expected, uint appProcessId, string title)
        {
            Dialog current = Inspect(expected.Window, appProcessId, title);
            if (current.Owner != expected.Owner || current.CancelButton != expected.CancelButton ||
                current.ThreadId != expected.ThreadId || current.ProcessId != expected.ProcessId)
                throw new InvalidOperationException("Native dialog handles or ownership changed during capture.");
        }

        public static DialogCaptureResult Capture(uint appProcessId, string title, string output)
        {
            if (!Environment.UserInteractive)
                throw new InvalidOperationException("An interactive Windows desktop is required.");
            IntPtr previousDpi = SetThreadDpiAwarenessContext(new IntPtr(-4));
            if (previousDpi == IntPtr.Zero)
                throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not enable per-monitor-v2 DPI coordinates.");
            try
            {
                using (Process application = Process.GetProcessById(checked((int)appProcessId)))
                using (Process helper = Process.GetCurrentProcess())
                {
                    if (application.SessionId != helper.SessionId)
                        throw new InvalidOperationException("The application is not in the helper's interactive session.");
                    Rect bounds;
                    Dialog dialog = WaitForDialog(application, appProcessId, title, out bounds);
                    Revalidate(dialog, appProcessId, title);
                    if (DwmFlush() != 0 || !Bounds(dialog.Window).Same(bounds) ||
                        !Unobscured(dialog.Window, bounds))
                        throw new InvalidOperationException("Native dialog did not remain settled for screen capture.");
                    uint dpi = GetDpiForWindow(dialog.Window);
                    if (dpi == 0) throw new InvalidOperationException("Native dialog DPI is unavailable.");
                    using (var bitmap = new Bitmap(bounds.Width, bounds.Height, PixelFormat.Format24bppRgb))
                    {
                        using (Graphics graphics = Graphics.FromImage(bitmap))
                            graphics.CopyFromScreen(bounds.Left, bounds.Top, 0, 0,
                                new Size(bounds.Width, bounds.Height),
                                CopyPixelOperation.SourceCopy);
                        Revalidate(dialog, appProcessId, title);
                        if (!Bounds(dialog.Window).Same(bounds) || !Unobscured(dialog.Window, bounds))
                            throw new InvalidOperationException("Native dialog moved or became obscured during screen capture.");
                        var colors = new HashSet<int>();
                        for (int y = 0; y < bounds.Height; y += Math.Max(1, bounds.Height / 48))
                            for (int x = 0; x < bounds.Width; x += Math.Max(1, bounds.Width / 64))
                                colors.Add(bitmap.GetPixel(x, y).ToArgb());
                        if (colors.Count < 8)
                            throw new InvalidOperationException("Screen capture has insufficient pixel variation for a real file dialog.");
                        // CreateNew refuses every existing leaf, including links. It
                        // cannot overwrite a competitor between preflight and save.
                        using (var destination = new FileStream(output, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                        {
                            bitmap.Save(destination, ImageFormat.Png);
                            destination.Flush(true);
                        }
                    }

                    if (application.HasExited)
                        throw new InvalidOperationException("The application exited during screen capture.");
                    Revalidate(dialog, appProcessId, title);
                    // BN_CLICKED is zero; the low word is the inspected IDCANCEL=2.
                    // Target only this verified dialog and its native Cancel control.
                    if (!PostMessageW(dialog.Window, 0x0111, new UIntPtr(2), dialog.CancelButton))
                        throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not request native dialog cancellation.");
                    var closing = Stopwatch.StartNew();
                    while (IsWindow(dialog.Window) && closing.ElapsedMilliseconds < 5000)
                    {
                        if (WindowProcess(dialog.Window) != appProcessId)
                            throw new InvalidOperationException("Dialog handle was reassigned before closure was observed.");
                        Thread.Sleep(50);
                    }
                    if (IsWindow(dialog.Window))
                        throw new TimeoutException("The verified native Save dialog did not close after cancellation.");
                    if (application.HasExited || !IsWindow(dialog.Owner) ||
                        WindowProcess(dialog.Owner) != appProcessId)
                        throw new InvalidOperationException("The owner application did not remain open after cancellation.");
                    return new DialogCaptureResult {
                        WindowId = HandleValue(dialog.Window), ProcessId = dialog.ProcessId,
                        ParentWindowId = HandleValue(dialog.Owner), ParentProcessId = dialog.OwnerProcessId,
                        Title = title, X = bounds.Left, Y = bounds.Top,
                        Width = bounds.Width, Height = bounds.Height, Dpi = dpi,
                        ControlClasses = dialog.ControlClasses
                    };
                }
            }
            finally { SetThreadDpiAwarenessContext(previousDpi); }
        }
    }
}
'@
    Add-Type -TypeDefinition $CaptureSource -ReferencedAssemblies $CompilationReferences
    $Captured = [ArcForge.Capture.WindowsSaveDialog]::Capture($AppProcessId, $Title, $CapturePath)
    $Evidence = [ordered]@{
        status = 'captured'
        os = 'windows'
        capture_kind = 'native-window'
        capture_api = 'System.Drawing.Graphics.CopyFromScreen (SRCCOPY); DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)'
        native_window_chrome = $true
        native_controls_verified = $true
        window_role = 'save-panel'
        window_id = $Captured.WindowId
        process_id = $Captured.ProcessId
        parent_window_id = $Captured.ParentWindowId
        parent_process_id = $Captured.ParentProcessId
        app_process_id = $AppProcessId
        ownership_verified = $true
        title = $Captured.Title
        window_class = '#32770'
        pixel_dimensions = @($Captured.Width, $Captured.Height)
        bounds = [ordered]@{ x = $Captured.X; y = $Captured.Y; width = $Captured.Width; height = $Captured.Height }
        dpi_awareness = 'per-monitor-v2'
        dpi = $Captured.Dpi
        native_control_classes = $Captured.ControlClasses
        cancellation = [ordered]@{ method = 'WM_COMMAND/IDCANCEL (verified native Cancel button)'; window_closed = $true }
    }
    [Console]::Out.WriteLine(($Evidence | ConvertTo-Json -Depth 6 -Compress))
    exit 0
} catch {
    [Console]::Error.WriteLine(('Native Windows Save dialog capture failed: ' + $_.Exception.GetBaseException().Message))
    exit 1
}
