# Exercise the ArcForge preview handler in File Explorer's real preview pane.
#
# Registers arcforge_preview.dll for the current user with regsvr32, opens a
# folder of archives in File Explorer with the preview pane on, and selects
# each archive through the Shell's own folder view. It reads what the
# handler shows from Explorer's window (the list rows, glyph states and
# texts of the handler's controls inside prevhost.exe), checks which module
# prevhost.exe loaded, drives the outline with keyboard input, toggles Show
# hidden items, resizes the pane, selects files in quick succession, and
# unregisters. It writes preview-handler.json and unaltered PNG captures of
# Explorer's window to -Output. File name extensions are on, so each
# capture names the selected file. It fails when Explorer selected another
# file, when the preview's rows are not as tall as Explorer's own, when a
# column of the preview lies outside its list, or when the summary overlaps
# the Show hidden items check box. It also fails when an archive of the
# shared corpus (tests/fixtures/native-preview-corpus.json, #99) shows
# other rows, totals or another state than the corpus says, when a selected
# file changed, or when the preview host keeps handles of past previews.
#
# With -Installed the handler is already registered by the installer, for
# the user or the machine. The script then registers and removes nothing
# and checks three archives in Explorer; -Upgrade runs msiexec with these
# arguments while a preview is on the screen, and previews again.
#
# It changes the user's registry and Explorer settings, so it runs only on a
# disposable GitHub-hosted runner.
param(
    [Parameter(Mandatory)][string]$Dll,
    [Parameter(Mandatory)][string]$Output,
    [ValidateSet('', 'user', 'machine')][string]$Installed = '',
    [string]$Upgrade = ''
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The preview handler check changes Explorer settings and requires a disposable interactive GitHub-hosted Windows runner.'
}
if (-not [IO.Path]::IsPathFullyQualified($Output) -or (Test-Path -LiteralPath $Output)) {
    throw 'Pass a new absolute output directory.'
}
$Dll = (Resolve-Path -LiteralPath $Dll).Path
$null = New-Item -ItemType Directory -Path $Output

$Clsid = '{204aa67f-c8c6-40db-b501-418ea1aa8498}'
$PreviewShellex = '{8895b1c6-b41f-4c1c-a562-0d564250836f}'
$Folder = Join-Path $env:RUNNER_TEMP 'ArcForge Preview Check'
$Started = Get-Date

Add-Type -AssemblyName System.Drawing.Common
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName WindowsBase
$FrameworkReferences = @(
    [System.Windows.Automation.AutomationElement].Assembly.Location,
    [System.Windows.Automation.ControlType].Assembly.Location,
    [System.Windows.Rect].Assembly.Location,
    [Drawing.Bitmap].Assembly.Location
) + @(Get-ChildItem -LiteralPath ([IO.Path]::GetDirectoryName([Drawing.Bitmap].Assembly.Location)) `
    -Filter 'System.Private.Windows.*.dll' | ForEach-Object { $_.FullName })
$Names = @($FrameworkReferences | ForEach-Object { [IO.Path]::GetFileName($_) })
$References = @(Get-ChildItem -LiteralPath (Join-Path $PSHOME 'ref') -Filter '*.dll' |
    Where-Object { $Names -notcontains $_.Name } | ForEach-Object { $_.FullName }) + $FrameworkReferences
Add-Type -ReferencedAssemblies @($References | Sort-Object -Unique) -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Automation;

// One cell of the list beside Name: its text and the text's width in the
// list's own font.
public sealed class ListCell
{
    public int Row, Column, Width;
    public string Text = "";
}

public sealed class PreviewControls
{
    public long Window;
    public uint ProcessId;
    public bool Visible;
    public int Left, Top, Width, Height;
    public uint Dpi;
    public string DpiAwareness = "";
    public long List;
    public bool ListVisible;
    public int Rows;
    public int Focused = -1;
    public int Columns;
    public List<string> Names = new List<string>();
    public List<int> Glyphs = new List<int>();
    public string Status = "";
    public bool StatusVisible;
    // The message's semibold title and its plain body; Status is both, as
    // the message reads.
    public string Title = "";
    public string Body = "";
    public List<int> ColumnWidths = new List<int>();
    public int ListClientWidth;
    public ArcForgePreviewPane.NativeRect SummaryRect;
    public ArcForgePreviewPane.NativeRect HiddenRect;
    public string Summary = "";
    public bool SummaryVisible;
    public long Hidden;
    public bool HiddenVisible;
    public bool HiddenChecked;
    public string ReadError = "";
}

[ComImport, Guid("8895b1c6-b41f-4c1c-a562-0d564250836f"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IPreviewHandlerProbe
{
    void SetWindow(IntPtr parent, ref ArcForgePreviewPane.NativeRect rect);
    void SetRect(ref ArcForgePreviewPane.NativeRect rect);
    void DoPreview();
    void Unload();
    void SetFocus();
    void QueryFocus(out IntPtr window);
    [PreserveSig] int TranslateAccelerator(IntPtr message);
}

[ComImport, Guid("b824b49d-22ac-4161-ac8a-9916e8fa3f7f"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IInitializeWithStreamProbe
{
    void Initialize([MarshalAs(UnmanagedType.Interface)] object stream, uint mode);
}

public static class ArcForgePreviewPane
{
    delegate bool EnumProc(IntPtr window, IntPtr parameter);

    [StructLayout(LayoutKind.Sequential)]
    public struct NativeRect { public int Left, Top, Right, Bottom; }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct MetricsFont
    {
        public int Height, Width, Escapement, Orientation, Weight;
        public byte Italic, Underline, StrikeOut, CharacterSet, OutPrecision, ClipPrecision, Quality, PitchAndFamily;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string FaceName;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct ClientMetrics
    {
        public uint Size;
        public int BorderWidth, ScrollWidth, ScrollHeight, CaptionWidth, CaptionHeight;
        public MetricsFont CaptionFont;
        public int SmallCaptionWidth, SmallCaptionHeight;
        public MetricsFont SmallCaptionFont;
        public int MenuWidth, MenuHeight;
        public MetricsFont MenuFont, StatusFont, MessageFont;
        public int PaddedBorderWidth;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct FontMetric
    {
        public int Height, Ascent, Descent, InternalLeading, ExternalLeading, AverageWidth, MaximumWidth, Weight, Overhang, AspectX, AspectY;
        public char FirstChar, LastChar, DefaultChar, BreakChar;
        public byte Italic, Underlined, StruckOut, PitchAndFamily, CharacterSet;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct ShellState
    {
        public uint Flags;
        public uint Win95Unused;
        public uint Win95Unused2;
        public int ParamSort;
        public int SortDirection;
        public uint Version;
        public uint NotUsed;
        public uint Flags2;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct GuiThreadInfo
    {
        public uint Size, Flags;
        public IntPtr Active, Focus, Capture, MenuOwner, MoveSize, Caret;
        public NativeRect CaretRect;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct KeyboardInput { public ushort Key, Scan; public uint Flags, Time; public IntPtr Extra; }

    [StructLayout(LayoutKind.Sequential)]
    struct MouseInput { public int X, Y; public uint Data, Flags, Time; public IntPtr Extra; }

    [StructLayout(LayoutKind.Explicit)]
    struct InputUnion
    {
        [FieldOffset(0)] public MouseInput Mouse;
        [FieldOffset(0)] public KeyboardInput Keyboard;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct Input { public uint Type; public InputUnion Data; }

    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc callback, IntPtr parameter);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EnumProc callback, IntPtr parameter);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int capacity);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int capacity);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern bool IsWindow(IntPtr window);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out NativeRect rect);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr window, out NativeRect rect);
    [DllImport("shell32.dll")] static extern void SHGetSetSettings(ref ShellState state, uint mask, bool set);
    [DllImport("user32.dll")] static extern bool SystemParametersInfoForDpi(uint action, uint parameter, ref ClientMetrics value, uint update, uint dpi);
    [DllImport("gdi32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CreateFontIndirect(ref MetricsFont font);
    [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
    [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr dc, IntPtr value);
    [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr value);
    [DllImport("gdi32.dll")] static extern bool DeleteDC(IntPtr dc);
    [DllImport("gdi32.dll", CharSet = CharSet.Unicode)] static extern bool GetTextMetrics(IntPtr dc, out FontMetric metric);
    [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr wparam, StringBuilder lparam, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll")]
    static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr wparam, IntPtr lparam, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr wparam, string lparam, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] static extern uint MapVirtualKey(uint code, uint type);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);
    [DllImport("user32.dll")] static extern IntPtr GetWindowDpiAwarenessContext(IntPtr window);
    [DllImport("user32.dll")] static extern int GetAwarenessFromDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern bool AreDpiAwarenessContextsEqual(IntPtr a, IntPtr b);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr window, int command);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread, ref GuiThreadInfo info);
    [DllImport("user32.dll")] static extern uint SendInput(uint count, Input[] inputs, int size);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern bool SystemParametersInfo(uint action, uint parameter, out NativeRect value, uint update);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, uint attribute, out NativeRect value, int size);
    [DllImport("kernel32.dll", SetLastError = true)] static extern IntPtr OpenProcess(uint access, bool inherit, uint process);
    [DllImport("user32.dll")] private static extern uint GetGuiResources(IntPtr process, uint kind);
    [DllImport("kernel32.dll")] public static extern uint GetACP();
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr VirtualAllocEx(IntPtr process, IntPtr address, UIntPtr size, uint type, uint protect);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool VirtualFreeEx(IntPtr process, IntPtr address, UIntPtr size, uint type);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool WriteProcessMemory(IntPtr process, IntPtr address, byte[] buffer, UIntPtr size, out UIntPtr written);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool ReadProcessMemory(IntPtr process, IntPtr address, byte[] buffer, UIntPtr size, out UIntPtr read);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool QueryFullProcessImageName(IntPtr process, uint flags, StringBuilder name, ref uint size);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool IsWow64Process2(IntPtr process, out ushort processMachine, out ushort nativeMachine);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool GetProcessInformation(IntPtr process, int kind, out ProcessMachineInformation info, uint size);
    [DllImport("psapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool EnumProcessModulesEx(IntPtr process, [Out] IntPtr[] modules, uint size, out uint needed, uint filter);
    [DllImport("psapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern uint GetModuleFileNameEx(IntPtr process, IntPtr module, StringBuilder name, uint size);
    [DllImport("advapi32.dll", SetLastError = true)]
    static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
    [DllImport("advapi32.dll", SetLastError = true)]
    static extern bool GetTokenInformation(IntPtr token, int kind, IntPtr buffer, uint size, out uint needed);
    [DllImport("advapi32.dll")] static extern IntPtr GetSidSubAuthorityCount(IntPtr sid);
    [DllImport("advapi32.dll")] static extern IntPtr GetSidSubAuthority(IntPtr sid, uint index);

    [StructLayout(LayoutKind.Sequential)]
    struct ProcessMachineInformation { public ushort Machine; public ushort Reserved; public uint Attributes; }

    const uint WM_GETTEXT = 0x000D, WM_KEYDOWN = 0x0100, WM_KEYUP = 0x0101, BM_GETCHECK = 0x00F0, BM_CLICK = 0x00F5;
    const uint LVM_GETITEMCOUNT = 0x1004, LVM_GETNEXTITEM = 0x100C, LVM_GETHEADER = 0x101F, LVM_GETITEMSTATE = 0x102C;
    const uint LVM_GETCOLUMNWIDTH = 0x101D;
    const uint LVM_GETITEMTEXTW = 0x1073, LVM_GETSTRINGWIDTHW = 0x1057, HDM_GETITEMCOUNT = 0x1200;
    const uint SMTO_ABORTIFHUNG = 0x0002;
    static readonly IntPtr PerMonitorAwareV2 = new IntPtr(-4);

    public static void UsePerMonitorCoordinates() { SetThreadDpiAwarenessContext(PerMonitorAwareV2); }

    // The system message font at `dpi`, which the preview and Explorer's
    // items view use: its face, LOGFONT height and text height.
    public static Dictionary<string, object> MessageFont(uint dpi)
    {
        var metrics = new ClientMetrics();
        metrics.Size = (uint)Marshal.SizeOf(typeof(ClientMetrics));
        if (!SystemParametersInfoForDpi(0x29, metrics.Size, ref metrics, 0, dpi))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SystemParametersInfoForDpi");
        var font = metrics.MessageFont;
        IntPtr handle = CreateFontIndirect(ref font);
        IntPtr dc = CreateCompatibleDC(IntPtr.Zero);
        try
        {
            IntPtr old = SelectObject(dc, handle);
            GetTextMetrics(dc, out FontMetric metric);
            SelectObject(dc, old);
            return new Dictionary<string, object> {
                ["dpi"] = dpi, ["face"] = font.FaceName, ["logfontHeight"] = font.Height,
                ["textHeight"] = metric.Height, ["ascent"] = metric.Ascent, ["descent"] = metric.Descent };
        }
        finally { DeleteDC(dc); DeleteObject(handle); }
    }

    // SSF_SHOWEXTENSIONS: Explorer's "File name extensions", through the
    // Shell, which saves the setting and tells open windows.
    public static bool ShowExtensions(bool show)
    {
        var state = new ShellState();
        SHGetSetSettings(ref state, 0x2, false);
        bool before = (state.Flags & 0x2) != 0;
        state.Flags = show ? state.Flags | 0x2 : state.Flags & ~0x2u;
        SHGetSetSettings(ref state, 0x2, true);
        return before;
    }

    static string ClassOf(IntPtr window)
    {
        var name = new StringBuilder(256);
        GetClassName(window, name, name.Capacity);
        return name.ToString();
    }

    public static string Title(long window)
    {
        var text = new StringBuilder(512);
        GetWindowText(new IntPtr(window), text, text.Capacity);
        return text.ToString();
    }

    public static string ClassName(long window) { return ClassOf(new IntPtr(window)); }

    public static bool Exists(long window) { return IsWindow(new IntPtr(window)); }

    public static uint ProcessOf(long window)
    {
        GetWindowThreadProcessId(new IntPtr(window), out uint process);
        return process;
    }

    public static List<string> VisibleTopWindows()
    {
        var found = new List<string>();
        EnumWindows((window, _) =>
        {
            if (IsWindowVisible(window))
            {
                GetWindowRect(window, out NativeRect rect);
                GetWindowThreadProcessId(window, out uint process);
                string name = "";
                try { name = System.Diagnostics.Process.GetProcessById((int)process).ProcessName; } catch { }
                found.Add($"{ClassOf(window)} | {Title(window.ToInt64())} | {name} | {rect.Left},{rect.Top},{rect.Right - rect.Left}x{rect.Bottom - rect.Top}");
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    public static List<string> Descendants(long parent)
    {
        var found = new List<string>();
        EnumChildWindows(new IntPtr(parent), (window, _) =>
        {
            GetWindowRect(window, out NativeRect rect);
            GetWindowThreadProcessId(window, out uint process);
            found.Add($"{window.ToInt64():X} parent={GetParent(window).ToInt64():X} {ClassOf(window)} id={GetDlgCtrlID(window)} visible={IsWindowVisible(window)} pid={process} {rect.Left},{rect.Top},{rect.Right - rect.Left}x{rect.Bottom - rect.Top}");
            return true;
        }, IntPtr.Zero);
        return found;
    }

    /// The visible descendant of `parent` with `className`, else any.
    static long FindPreferVisible(long parent, string className)
    {
        IntPtr visible = IntPtr.Zero, any = IntPtr.Zero;
        EnumChildWindows(new IntPtr(parent), (window, _) =>
        {
            if (ClassOf(window) == className)
            {
                if (any == IntPtr.Zero) any = window;
                if (visible == IntPtr.Zero && IsWindowVisible(window)) visible = window;
            }
            return true;
        }, IntPtr.Zero);
        return (visible != IntPtr.Zero ? visible : any).ToInt64();
    }

    public static long FindDescendant(long parent, string className)
    {
        IntPtr result = IntPtr.Zero;
        EnumChildWindows(new IntPtr(parent), (window, _) =>
        {
            if (ClassOf(window) == className) { result = window; return false; }
            return true;
        }, IntPtr.Zero);
        return result.ToInt64();
    }

    static string Text(IntPtr window)
    {
        var text = new StringBuilder(4096);
        if (SendMessageTimeout(window, WM_GETTEXT, new IntPtr(text.Capacity), text, SMTO_ABORTIFHUNG, 2000, out IntPtr _) == IntPtr.Zero)
            return "";
        return text.ToString();
    }

    static long Send(IntPtr window, uint message, long wparam, long lparam)
    {
        if (SendMessageTimeout(window, message, new IntPtr(wparam), new IntPtr(lparam), SMTO_ABORTIFHUNG, 2000, out IntPtr result) == IntPtr.Zero)
            throw new TimeoutException($"Message 0x{message:X} to {window.ToInt64():X} timed out.");
        return result.ToInt64();
    }

    /// The text of a list item, read through memory in the list's process.
    /// The LVITEMW offsets are those of 64-bit Windows, x64 and ARM64 alike.
    static string ItemText(IntPtr process, IntPtr list, int item, int column)
    {
        const int structure = 128, characters = 520;
        IntPtr remote = VirtualAllocEx(process, IntPtr.Zero, new UIntPtr((uint)(structure + characters * 2)), 0x3000, 0x04);
        if (remote == IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error(), "VirtualAllocEx");
        try
        {
            var item_ = new byte[structure];
            BitConverter.GetBytes(column).CopyTo(item_, 8);
            BitConverter.GetBytes(remote.ToInt64() + structure).CopyTo(item_, 24);
            BitConverter.GetBytes(characters).CopyTo(item_, 32);
            if (!WriteProcessMemory(process, remote, item_, new UIntPtr((uint)structure), out UIntPtr _))
                throw new Win32Exception(Marshal.GetLastWin32Error(), "WriteProcessMemory");
            long length = Send(list, LVM_GETITEMTEXTW, item, remote.ToInt64());
            var text = new byte[characters * 2];
            if (!ReadProcessMemory(process, new IntPtr(remote.ToInt64() + structure), text, new UIntPtr((uint)text.Length), out UIntPtr _))
                throw new Win32Exception(Marshal.GetLastWin32Error(), "ReadProcessMemory");
            return Encoding.Unicode.GetString(text, 0, (int)Math.Min(length, characters - 1) * 2);
        }
        finally { VirtualFreeEx(process, remote, UIntPtr.Zero, 0x8000); }
    }

    /// The size of the largest file below `root`, read from the file rather
    /// than its directory entry, which lags while the file is written; -1
    /// when there is none.
    public static long LargestFile(string root)
    {
        long largest = -1;
        try
        {
            foreach (var path in System.IO.Directory.EnumerateFiles(root, "*", System.IO.SearchOption.AllDirectories))
            {
                try { largest = Math.Max(largest, new System.IO.FileInfo(path).Length); }
                catch (System.IO.IOException) { }
                catch (UnauthorizedAccessException) { }
            }
        }
        catch (System.IO.IOException) { }
        catch (UnauthorizedAccessException) { }
        return largest;
    }

    /// Wait until a file below `root` holds at least `bytes`, polling every
    /// 5 ms for at most `milliseconds`. Returns the largest size seen.
    public static long WaitForCopy(string root, long bytes, int milliseconds)
    {
        var watch = System.Diagnostics.Stopwatch.StartNew();
        long largest = -1;
        while (watch.ElapsedMilliseconds < milliseconds)
        {
            largest = Math.Max(largest, LargestFile(root));
            if (largest >= bytes) break;
            Thread.Sleep(5);
        }
        return largest;
    }

    /// Overwrite `target` in place with the bytes of `source`, which has
    /// the same length, sharing it with Explorer's readers. Returns the
    /// milliseconds it took.
    public static long Overwrite(string target, string source)
    {
        var watch = System.Diagnostics.Stopwatch.StartNew();
        using (var input = new System.IO.FileStream(source, System.IO.FileMode.Open, System.IO.FileAccess.Read, System.IO.FileShare.Read))
        using (var output = new System.IO.FileStream(target, System.IO.FileMode.Open, System.IO.FileAccess.Write,
            System.IO.FileShare.ReadWrite | System.IO.FileShare.Delete))
        {
            if (input.Length != output.Length) throw new InvalidOperationException("The two versions differ in length.");
            input.CopyTo(output, 1 << 20);
        }
        return watch.ElapsedMilliseconds;
    }

    /// Write the bytes of `source` over the open `output` from its start,
    /// noting the file's last write time before, after the first MiB and
    /// after the last, and when the write started and ended on `clock`.
    /// The handle stays open.
    public static Dictionary<string, object> WriteObserved(System.IO.FileStream output, string source, System.Diagnostics.Stopwatch clock)
    {
        var result = new Dictionary<string, object>();
        string target = output.Name;
        result["modifiedBefore"] = System.IO.File.GetLastWriteTimeUtc(target).ToString("o");
        result["startedAt"] = clock.ElapsedMilliseconds;
        using (var input = new System.IO.FileStream(source, System.IO.FileMode.Open, System.IO.FileAccess.Read, System.IO.FileShare.Read))
        {
            if (input.Length != output.Length) throw new InvalidOperationException("The two versions differ in length.");
            output.Position = 0;
            var buffer = new byte[1 << 20];
            int read;
            bool first = true;
            while ((read = input.Read(buffer, 0, buffer.Length)) > 0)
            {
                output.Write(buffer, 0, read);
                if (first)
                {
                    output.Flush(true);
                    result["modifiedAfterFirstMiB"] = System.IO.File.GetLastWriteTimeUtc(target).ToString("o");
                    first = false;
                }
            }
            output.Flush(true);
        }
        result["endedAt"] = clock.ElapsedMilliseconds;
        result["modifiedAfterWriting"] = System.IO.File.GetLastWriteTimeUtc(target).ToString("o");
        return result;
    }

    /// `WriteObserved` through a handle of its own, closed afterward.
    public static Dictionary<string, object> OverwriteObserved(string target, string source, System.Diagnostics.Stopwatch clock)
    {
        Dictionary<string, object> result;
        using (var output = new System.IO.FileStream(target, System.IO.FileMode.Open, System.IO.FileAccess.Write,
            System.IO.FileShare.ReadWrite | System.IO.FileShare.Delete))
        {
            result = WriteObserved(output, source, clock);
        }
        result["closedAt"] = clock.ElapsedMilliseconds;
        result["modifiedAfterClose"] = System.IO.File.GetLastWriteTimeUtc(target).ToString("o");
        return result;
    }

    /// Overwrite as `Overwrite` does, trying again every 20 ms while
    /// another handle keeps writers out, for at most `milliseconds`.
    public static Dictionary<string, object> OverwriteRetrying(string target, string source, int milliseconds)
    {
        var result = new Dictionary<string, object>();
        var watch = System.Diagnostics.Stopwatch.StartNew();
        int attempts = 0;
        while (true)
        {
            attempts++;
            long started = watch.ElapsedMilliseconds;
            try
            {
                result["writeMilliseconds"] = Overwrite(target, source);
                result["openedAfterMilliseconds"] = started;
                result["written"] = true;
                break;
            }
            catch (System.IO.IOException error)
            {
                if (!result.ContainsKey("firstError")) result["firstError"] = error.Message;
                if (watch.ElapsedMilliseconds >= milliseconds) { result["written"] = false; break; }
                Thread.Sleep(20);
            }
        }
        result["attempts"] = attempts;
        return result;
    }

    /// Explorer's own messages in the preview pane, as UI Automation finds
    /// them in `frame`: "This file can't be previewed ..." and the like.
    public static List<string> PaneTexts(long frame)
    {
        var texts = new List<string>();
        var element = AutomationElement.FromHandle(new IntPtr(frame));
        var found = element.FindAll(TreeScope.Descendants,
            new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.Text));
        foreach (AutomationElement item in found)
        {
            string name = item.Current.Name;
            if (!string.IsNullOrEmpty(name) &&
                (name.IndexOf("previewed", StringComparison.OrdinalIgnoreCase) >= 0 ||
                 name.IndexOf("no preview", StringComparison.OrdinalIgnoreCase) >= 0)) texts.Add(name);
        }
        return texts;
    }

    /// The width of `text` in the list's font, measured by the list in its
    /// own process.
    static int StringWidth(IntPtr process, IntPtr list, string text)
    {
        var bytes = Encoding.Unicode.GetBytes(text + "\0");
        IntPtr remote = VirtualAllocEx(process, IntPtr.Zero, new UIntPtr((uint)bytes.Length), 0x3000, 0x04);
        if (remote == IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error(), "VirtualAllocEx");
        try
        {
            if (!WriteProcessMemory(process, remote, bytes, new UIntPtr((uint)bytes.Length), out UIntPtr _))
                throw new Win32Exception(Marshal.GetLastWin32Error(), "WriteProcessMemory");
            return (int)Send(list, LVM_GETSTRINGWIDTHW, 0, remote.ToInt64());
        }
        finally { VirtualFreeEx(process, remote, UIntPtr.Zero, 0x8000); }
    }

    /// The text of every column but Name in the first `maxRows` rows, with
    /// each text's width in the list's font. Empty cells are left out.
    public static List<ListCell> Cells(long list, uint processId, int maxRows)
    {
        var handle = new IntPtr(list);
        var cells = new List<ListCell>();
        int rows = (int)Math.Min(Send(handle, LVM_GETITEMCOUNT, 0, 0), maxRows);
        long header = Send(handle, LVM_GETHEADER, 0, 0);
        int columns = header == 0 ? 0 : (int)Send(new IntPtr(header), HDM_GETITEMCOUNT, 0, 0);
        IntPtr process = OpenProcess(0x0008 | 0x0010 | 0x0020, false, processId);
        if (process == IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error(), "OpenProcess for the list");
        try
        {
            for (int row = 0; row < rows; row++)
                for (int column = 1; column < columns; column++)
                {
                    string text = ItemText(process, handle, row, column);
                    if (text.Length == 0) continue;
                    cells.Add(new ListCell { Row = row, Column = column, Text = text, Width = StringWidth(process, handle, text) });
                }
        }
        finally { CloseHandle(process); }
        return cells;
    }

    static string Awareness(IntPtr window)
    {
        IntPtr context = GetWindowDpiAwarenessContext(window);
        if (context == IntPtr.Zero) return "unknown";
        if (AreDpiAwarenessContextsEqual(context, new IntPtr(-4))) return "per-monitor v2";
        if (AreDpiAwarenessContextsEqual(context, new IntPtr(-5))) return "unaware, GDI scaled";
        switch (GetAwarenessFromDpiAwarenessContext(context))
        {
            case 0: return "unaware";
            case 1: return "system aware";
            case 2: return "per-monitor";
            default: return "unknown";
        }
    }

    /// The handler's window inside `frame` and what its controls show.
    public static PreviewControls Read(long frame, int maxNames)
    {
        long view = FindPreferVisible(frame, "ArcForgeArchivePreview");
        if (view == 0) return null;
        var window = new IntPtr(view);
        var state = new PreviewControls { Window = view, Visible = IsWindowVisible(window) };
        GetWindowThreadProcessId(window, out state.ProcessId);
        GetWindowRect(window, out NativeRect rect);
        state.Left = rect.Left; state.Top = rect.Top; state.Width = rect.Right - rect.Left; state.Height = rect.Bottom - rect.Top;
        state.Dpi = GetDpiForWindow(window);
        state.DpiAwareness = Awareness(window);
        var children = new List<IntPtr>();
        EnumChildWindows(window, (child, _) => { if (GetParent(child) == window) children.Add(child); return true; }, IntPtr.Zero);
        try
        {
            foreach (var child in children)
            {
                switch (GetDlgCtrlID(child))
                {
                    case 100:
                        state.List = child.ToInt64();
                        state.ListVisible = IsWindowVisible(child);
                        state.Rows = (int)Send(child, LVM_GETITEMCOUNT, 0, 0);
                        state.Focused = (int)Send(child, LVM_GETNEXTITEM, -1, 0x0001);
                        long header = Send(child, LVM_GETHEADER, 0, 0);
                        if (header != 0) state.Columns = (int)Send(new IntPtr(header), HDM_GETITEMCOUNT, 0, 0);
                        for (int column = 0; column < state.Columns; column++)
                            state.ColumnWidths.Add((int)Send(child, LVM_GETCOLUMNWIDTH, column, 0));
                        GetClientRect(child, out NativeRect listClient);
                        state.ListClientWidth = listClient.Right - listClient.Left;
                        IntPtr process = OpenProcess(0x0008 | 0x0010 | 0x0020, false, state.ProcessId);
                        if (process == IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error(), "OpenProcess for the list");
                        try
                        {
                            for (int row = 0; row < Math.Min(state.Rows, maxNames); row++)
                            {
                                state.Names.Add(ItemText(process, child, row, 0));
                                state.Glyphs.Add((int)((Send(child, LVM_GETITEMSTATE, row, 0xF000) >> 12) & 0xF));
                            }
                        }
                        finally { CloseHandle(process); }
                        break;
                    case 101:
                        state.Hidden = child.ToInt64();
                        state.HiddenVisible = IsWindowVisible(child);
                        state.HiddenChecked = Send(child, BM_GETCHECK, 0, 0) == 1;
                        GetWindowRect(child, out state.HiddenRect);
                        break;
                    case 102:
                        state.SummaryVisible = IsWindowVisible(child);
                        state.Summary = Text(child);
                        GetWindowRect(child, out state.SummaryRect);
                        break;
                    case 103:
                        state.Body = IsWindowVisible(child) ? Text(child) : "";
                        break;
                    case 104:
                        state.Title = IsWindowVisible(child) ? Text(child) : "";
                        break;
                }
            }
        }
        catch (Exception error) { state.ReadError = $"{error.GetType().Name}: {error.Message}"; }
        state.StatusVisible = state.Title.Length > 0 || state.Body.Length > 0;
        state.Status = state.Body.Length > 0 ? (state.Title + "\n\n" + state.Body).Trim() : state.Title;
        return state;
    }

    /// Accessible names of the list's items, as UI Automation reports them.
    public static List<string> AutomationNames(long list, int max)
    {
        var names = new List<string>();
        var element = AutomationElement.FromHandle(new IntPtr(list));
        // A report-view list exposes its rows as data items.
        var rows = new OrCondition(
            new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.DataItem),
            new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.ListItem));
        var items = element.FindAll(TreeScope.Children, rows);
        for (int index = 0; index < Math.Min(items.Count, max); index++)
            names.Add(items[index].Current.Name);
        if (names.Count == 0)
        {
            var children = element.FindAll(TreeScope.Children, Condition.TrueCondition);
            for (int index = 0; index < Math.Min(children.Count, max); index++)
                names.Add("(" + children[index].Current.ControlType.ProgrammaticName + ") " + children[index].Current.Name);
        }
        return names;
    }

    /// The distance between the tops of the first two rows UI Automation
    /// reports in `window`, or in its first descendant of `className`;
    /// -1 when there are fewer than two rows.
    public static double RowPitch(long window, string className)
    {
        var element = AutomationElement.FromHandle(new IntPtr(window));
        if (!string.IsNullOrEmpty(className))
        {
            element = element.FindFirst(TreeScope.Descendants,
                new PropertyCondition(AutomationElement.ClassNameProperty, className));
            if (element == null) return -1;
        }
        var rows = new OrCondition(
            new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.DataItem),
            new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.ListItem));
        var items = element.FindAll(TreeScope.Children, rows);
        if (items.Count < 2) return -1;
        return items[1].Current.BoundingRectangle.Top - items[0].Current.BoundingRectangle.Top;
    }

    public static string AutomationToggle(long button)
    {
        var element = AutomationElement.FromHandle(new IntPtr(button));
        var toggle = (TogglePattern)element.GetCurrentPattern(TogglePattern.Pattern);
        toggle.Toggle();
        return toggle.Current.ToggleState.ToString();
    }

    public static void PostKey(long window, ushort key)
    {
        uint scan = MapVirtualKey(key, 0);
        bool extended = key >= 0x21 && key <= 0x2E;
        long down = 1 | ((long)scan << 16) | (extended ? 1L << 24 : 0);
        PostMessage(new IntPtr(window), WM_KEYDOWN, new IntPtr(key), new IntPtr(down));
        PostMessage(new IntPtr(window), WM_KEYUP, new IntPtr(key), new IntPtr(down | (3L << 30)));
    }

    public static void Click(long button) { PostMessage(new IntPtr(button), BM_CLICK, IntPtr.Zero, IntPtr.Zero); }

    public static bool Foreground(long window)
    {
        var handle = new IntPtr(window);
        if (GetForegroundWindow() == handle) return true;
        ShowWindow(handle, 9);
        SetForegroundWindow(handle);
        Thread.Sleep(300);
        return GetForegroundWindow() == handle;
    }

    public static long ForegroundWindow() { return GetForegroundWindow().ToInt64(); }

    /// The window with keyboard focus in the foreground thread.
    public static long FocusWindow()
    {
        var info = new GuiThreadInfo { Size = (uint)Marshal.SizeOf<GuiThreadInfo>() };
        return GetGUIThreadInfo(0, ref info) ? info.Focus.ToInt64() : 0;
    }

    public static uint Keys(params ushort[] keys)
    {
        var inputs = new List<Input>();
        foreach (var key in keys)
        {
            bool extended = key >= 0x21 && key <= 0x2E;
            uint flags = extended ? 1u : 0u;
            inputs.Add(new Input { Type = 1, Data = new InputUnion { Keyboard = new KeyboardInput { Key = key, Flags = flags } } });
            inputs.Add(new Input { Type = 1, Data = new InputUnion { Keyboard = new KeyboardInput { Key = key, Flags = flags | 2 } } });
        }
        return SendInput((uint)inputs.Count, inputs.ToArray(), Marshal.SizeOf<Input>());
    }

    /// Press `key` while `modifier` is held.
    public static uint Chord(ushort modifier, ushort key)
    {
        var inputs = new[] {
            new Input { Type = 1, Data = new InputUnion { Keyboard = new KeyboardInput { Key = modifier } } },
            new Input { Type = 1, Data = new InputUnion { Keyboard = new KeyboardInput { Key = key } } },
            new Input { Type = 1, Data = new InputUnion { Keyboard = new KeyboardInput { Key = key, Flags = 2 } } },
            new Input { Type = 1, Data = new InputUnion { Keyboard = new KeyboardInput { Key = modifier, Flags = 2 } } },
        };
        return SendInput((uint)inputs.Length, inputs, Marshal.SizeOf<Input>());
    }

    public static uint ClickAt(int x, int y)
    {
        SetCursorPos(x, y);
        Thread.Sleep(50);
        var inputs = new[] {
            new Input { Type = 0, Data = new InputUnion { Mouse = new MouseInput { Flags = 0x0002 } } },
            new Input { Type = 0, Data = new InputUnion { Mouse = new MouseInput { Flags = 0x0004 } } },
        };
        return SendInput((uint)inputs.Length, inputs, Marshal.SizeOf<Input>());
    }

    public static NativeRect Rect(long window)
    {
        GetWindowRect(new IntPtr(window), out NativeRect rect);
        return rect;
    }

    public static NativeRect FrameBounds(long window)
    {
        if (DwmGetWindowAttribute(new IntPtr(window), 9, out NativeRect rect, Marshal.SizeOf<NativeRect>()) != 0)
            GetWindowRect(new IntPtr(window), out rect);
        return rect;
    }

    public static NativeRect WorkArea()
    {
        SystemParametersInfo(0x0030, 0, out NativeRect area, 0);
        return area;
    }

    public static bool Place(long window, int x, int y, int width, int height)
    {
        var handle = new IntPtr(window);
        ShowWindow(handle, 9);
        return SetWindowPos(handle, IntPtr.Zero, x, y, width, height, 0x0004 | 0x0010);
    }

    /// Save `window` as a PNG of its DWM frame bounds: from the screen when
    /// it is in the foreground, else through PrintWindow. Returns the method.
    /// The Explorer window with its chrome to `path` and, when `pane` is a
    /// window inside it, that window's client area alone to `panePath`.
    public static string Capture(long window, string path, long pane = 0, string panePath = null)
    {
        var handle = new IntPtr(window);
        var frame = FrameBounds(window);
        int width = frame.Right - frame.Left, height = frame.Bottom - frame.Top;
        if (width <= 0 || height <= 0) throw new InvalidOperationException("The window has no frame to capture.");
        // Always from DWM, never from the screen: on the Windows 11 ARM64
        // runner a topmost setup window covers the screen even while
        // Explorer is the foreground window.
        GetWindowRect(handle, out NativeRect outer);
        using (var bitmap = new Bitmap(outer.Right - outer.Left, outer.Bottom - outer.Top, PixelFormat.Format32bppArgb))
        {
            using (var graphics = Graphics.FromImage(bitmap))
            {
                IntPtr dc = graphics.GetHdc();
                bool printed = PrintWindow(handle, dc, 2);
                graphics.ReleaseHdc(dc);
                if (!printed) throw new InvalidOperationException("PrintWindow failed.");
            }
            var crop = new Rectangle(frame.Left - outer.Left, frame.Top - outer.Top, width, height);
            using (var framed = bitmap.Clone(crop, bitmap.PixelFormat)) framed.Save(path, ImageFormat.Png);
            if (pane != 0 && panePath != null)
            {
                // The view is a child window without a border, so its window
                // rectangle is its client area.
                GetWindowRect(new IntPtr(pane), out NativeRect inner);
                var area = Rectangle.Intersect(
                    new Rectangle(inner.Left - outer.Left, inner.Top - outer.Top, inner.Right - inner.Left, inner.Bottom - inner.Top),
                    new Rectangle(0, 0, bitmap.Width, bitmap.Height));
                if (area.Width <= 0 || area.Height <= 0) throw new InvalidOperationException("The preview window is outside Explorer's window.");
                using (var client = bitmap.Clone(area, bitmap.PixelFormat)) client.Save(panePath, ImageFormat.Png);
            }
        }
        return "PrintWindow with PW_RENDERFULLCONTENT of the Explorer window, cut to its DWM frame bounds; the pane file is the preview window's client area from the same image";
    }

    static string Machine(ushort machine)
    {
        switch (machine)
        {
            case 0x8664: return "x64";
            case 0xAA64: return "ARM64";
            case 0x014C: return "x86";
            default: return $"0x{machine:X4}";
        }
    }

    public static Dictionary<string, object> ProcessInfo(uint id, string module)
    {
        var info = new Dictionary<string, object> { ["id"] = id };
        IntPtr process = OpenProcess(0x0400 | 0x0010, false, id);
        if (process == IntPtr.Zero)
        {
            info["error"] = new Win32Exception(Marshal.GetLastWin32Error()).Message;
            return info;
        }
        try
        {
            var name = new StringBuilder(1024);
            uint size = (uint)name.Capacity;
            if (QueryFullProcessImageName(process, 0, name, ref size)) info["path"] = name.ToString();
            if (GetProcessInformation(process, 9, out ProcessMachineInformation machine, (uint)Marshal.SizeOf<ProcessMachineInformation>()))
                info["machine"] = Machine(machine.Machine);
            else if (IsWow64Process2(process, out ushort processMachine, out ushort nativeMachine))
                info["machine"] = Machine(processMachine == 0 ? nativeMachine : processMachine);
            if (OpenProcessToken(process, 0x0008, out IntPtr token))
            {
                try
                {
                    GetTokenInformation(token, 25, IntPtr.Zero, 0, out uint needed);
                    IntPtr buffer = Marshal.AllocHGlobal((int)needed);
                    try
                    {
                        if (GetTokenInformation(token, 25, buffer, needed, out needed))
                        {
                            IntPtr sid = Marshal.ReadIntPtr(buffer);
                            int count = Marshal.ReadByte(GetSidSubAuthorityCount(sid));
                            int rid = Marshal.ReadInt32(GetSidSubAuthority(sid, (uint)(count - 1)));
                            info["integrity"] = rid == 0x1000 ? "low" : rid == 0x2000 ? "medium" : rid == 0x3000 ? "high" : $"0x{rid:X}";
                        }
                    }
                    finally { Marshal.FreeHGlobal(buffer); }
                }
                finally { CloseHandle(token); }
            }
            var modules = new IntPtr[2048];
            var matching = new List<string>();
            if (EnumProcessModulesEx(process, modules, (uint)(modules.Length * IntPtr.Size), out uint bytes, 3))
            {
                int count = (int)Math.Min(bytes / (uint)IntPtr.Size, (uint)modules.Length);
                info["moduleCount"] = count;
                for (int index = 0; index < count; index++)
                {
                    var file = new StringBuilder(1024);
                    if (GetModuleFileNameEx(process, modules[index], file, (uint)file.Capacity) > 0 &&
                        file.ToString().IndexOf(module, StringComparison.OrdinalIgnoreCase) >= 0)
                        matching.Add(file.ToString());
                }
            }
            else info["moduleError"] = new Win32Exception(Marshal.GetLastWin32Error()).Message;
            info["matchingModules"] = matching;
        }
        finally { CloseHandle(process); }
        return info;
    }

    [StructLayout(LayoutKind.Sequential)]
    struct HighContrast { public uint Size; public uint Flags; public IntPtr Scheme; }

    [DllImport("user32.dll", SetLastError = true)]
    static extern bool SystemParametersInfo(uint action, uint parameter, ref HighContrast value, uint update);

    // USER (1) or GDI (0) objects of a process.
    public static uint GuiObjects(uint id, uint kind)
    {
        IntPtr process = OpenProcess(0x0400, false, id);
        if (process == IntPtr.Zero) return 0;
        try { return GetGuiResources(process, kind); }
        finally { CloseHandle(process); }
    }

    public static bool HighContrastOn()
    {
        var value = new HighContrast { Size = (uint)Marshal.SizeOf<HighContrast>() };
        return SystemParametersInfo(0x0042, value.Size, ref value, 0) && (value.Flags & 1) != 0;
    }

    /// Turn high contrast on or off with the user's scheme, and tell
    /// every window.
    public static void SetHighContrast(bool on)
    {
        var value = new HighContrast { Size = (uint)Marshal.SizeOf<HighContrast>() };
        if (!SystemParametersInfo(0x0042, value.Size, ref value, 0))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SPI_GETHIGHCONTRAST");
        value.Flags = on ? value.Flags | 1u : value.Flags & ~1u;
        value.Scheme = IntPtr.Zero;
        if (!SystemParametersInfo(0x0043, value.Size, ref value, 0x0003))
            throw new Win32Exception(Marshal.GetLastWin32Error(), "SPI_SETHIGHCONTRAST");
    }

    [StructLayout(LayoutKind.Sequential)]
    struct Message { public IntPtr Window; public uint Id; public IntPtr WParam, LParam; public uint Time; public int X, Y; }

    [DllImport("user32.dll")] static extern bool PeekMessage(out Message message, IntPtr window, uint min, uint max, uint remove);
    [DllImport("user32.dll")] static extern bool TranslateMessage(ref Message message);
    [DllImport("user32.dll")] static extern IntPtr DispatchMessage(ref Message message);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr CreateWindowEx(uint exStyle, string className, string title, uint style, int x, int y, int width, int height, IntPtr parent, IntPtr menu, IntPtr instance, IntPtr parameter);
    [DllImport("user32.dll")] static extern bool DestroyWindow(IntPtr window);
    [DllImport("shlwapi.dll", CharSet = CharSet.Unicode)]
    static extern int SHCreateStreamOnFileEx(string file, uint mode, uint attributes, bool create, IntPtr template, [MarshalAs(UnmanagedType.Interface)] out object stream);

    static void Pump(int milliseconds)
    {
        var clock = System.Diagnostics.Stopwatch.StartNew();
        while (clock.ElapsedMilliseconds < milliseconds)
        {
            while (PeekMessage(out Message message, IntPtr.Zero, 0, 0, 1))
            {
                TranslateMessage(ref message);
                DispatchMessage(ref message);
            }
            Thread.Sleep(15);
        }
    }

    /// Host the handler in this process, as a preview host does, on an STA
    /// thread with its own message loop, and report each call's result and
    /// what the view shows.
    public static Dictionary<string, object> HostInProcess(string clsid, string file, int milliseconds)
    {
        var report = new Dictionary<string, object>();
        var thread = new Thread(() =>
        {
            IntPtr host = IntPtr.Zero;
            object handler = null, stream = null;
            string step = "creating the handler";
            try
            {
                handler = Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid(clsid), true));
                step = "opening the file stream";
                int opened = SHCreateStreamOnFileEx(file, 0x00000040, 0, false, IntPtr.Zero, out stream);
                if (opened != 0) throw new COMException("SHCreateStreamOnFileEx", opened);
                step = "Initialize";
                ((IInitializeWithStreamProbe)handler).Initialize(stream, 0);
                step = "creating the host window";
                host = CreateWindowEx(0, "Static", "ArcForge preview host", 0x10CF0000, 40, 40, 640, 420, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
                if (host == IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error(), "CreateWindowEx");
                var rect = new NativeRect { Left = 0, Top = 0, Right = 600, Bottom = 360 };
                var preview = (IPreviewHandlerProbe)handler;
                step = "SetWindow";
                preview.SetWindow(host, ref rect);
                step = "DoPreview";
                preview.DoPreview();
                report["doPreview"] = "S_OK";
                step = "pumping messages";
                Pump(milliseconds);
                var state = Read(host.ToInt64(), 40);
                if (state != null)
                {
                    report["listVisible"] = state.ListVisible;
                    report["rows"] = state.Rows;
                    report["names"] = state.Names;
                    report["glyphs"] = state.Glyphs;
                    report["statusVisible"] = state.StatusVisible;
                    report["status"] = state.Status;
                    report["summary"] = state.Summary;
                    report["readError"] = state.ReadError;
                }
                else report["view"] = "no ArcForgeArchivePreview window";
                report["descendants"] = Descendants(host.ToInt64());
                step = "Unload";
                preview.Unload();
                report["unload"] = "S_OK";
            }
            catch (Exception error)
            {
                report["error"] = $"{step}: {error.GetType().Name} 0x{error.HResult:X8} {error.Message}";
            }
            finally
            {
                if (stream != null) Marshal.ReleaseComObject(stream);
                if (handler != null) Marshal.ReleaseComObject(handler);
                if (host != IntPtr.Zero) DestroyWindow(host);
                Pump(100);
            }
        });
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        if (!thread.Join(milliseconds + 30000)) report["error"] = "The in-process host did not finish.";
        return report;
    }

    static void PumpPending()
    {
        while (PeekMessage(out Message message, IntPtr.Zero, 0, 0, 1))
        {
            TranslateMessage(ref message);
            DispatchMessage(ref message);
        }
    }

    [DllImport("user32.dll")]
    static extern uint MsgWaitForMultipleObjectsEx(uint count, IntPtr handles, uint milliseconds, uint wakeMask, uint flags);

    /// Dispatch each message as it arrives, for `milliseconds`, as a host's
    /// message loop does. The stream this process opens is bound to this
    /// apartment, so every read the worker makes waits for this loop.
    static void PumpPromptly(int milliseconds)
    {
        var clock = System.Diagnostics.Stopwatch.StartNew();
        while (true)
        {
            PumpPending();
            long left = milliseconds - clock.ElapsedMilliseconds;
            if (left <= 0) break;
            // QS_ALLINPUT, MWMO_INPUTAVAILABLE
            MsgWaitForMultipleObjectsEx(0, IntPtr.Zero, (uint)left, 0x04FF, 0x0004);
        }
    }

    /// The view below `host` once it shows an outline or a message other
    /// than the loading one, pumping messages for at most `milliseconds`.
    static PreviewControls Settle(IntPtr host, int milliseconds)
    {
        var watch = System.Diagnostics.Stopwatch.StartNew();
        PreviewControls state = null;
        while (watch.ElapsedMilliseconds < milliseconds)
        {
            PumpPromptly(50);
            state = Read(host.ToInt64(), 40);
            if (state != null && string.IsNullOrEmpty(state.ReadError) &&
                ((state.ListVisible && state.Rows > 0) ||
                 (state.StatusVisible && !string.IsNullOrEmpty(state.Status) && !state.Status.StartsWith("Reading the archive"))))
            {
                PumpPromptly(400);
                return Read(host.ToInt64(), 40);
            }
        }
        return state;
    }

    /// Host the handler in this process on `file`, through a stream that
    /// lets other writers in. With `replacement`, overwrite the file with
    /// it once the handler's copy below `sessions` holds a quarter of the
    /// file. Report what the view shows, capture the host window, and
    /// whether the copy is removed.
    static Dictionary<string, object> HostOnce(string clsid, string file, string replacement, string sessions, string path, string panePath)
    {
        var report = new Dictionary<string, object>();
        IntPtr host = IntPtr.Zero;
        object handler = null, stream = null;
        string step = "creating the handler";
        try
        {
            handler = Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid(clsid), true));
            step = "opening the file stream";
            // STGM_READ | STGM_SHARE_DENY_NONE
            int opened = SHCreateStreamOnFileEx(file, 0x00000040, 0, false, IntPtr.Zero, out stream);
            if (opened != 0) throw new COMException("SHCreateStreamOnFileEx", opened);
            step = "Initialize";
            ((IInitializeWithStreamProbe)handler).Initialize(stream, 0);
            step = "creating the host window";
            host = CreateWindowEx(0, "Static", "ArcForge preview host", 0x10CF0000, 40, 40, 640, 420, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
            if (host == IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error(), "CreateWindowEx");
            GetClientRect(host, out NativeRect rect);
            var preview = (IPreviewHandlerProbe)handler;
            step = "SetWindow";
            preview.SetWindow(host, ref rect);
            step = "DoPreview";
            var clock = System.Diagnostics.Stopwatch.StartNew();
            preview.DoPreview();
            System.Threading.Tasks.Task<Dictionary<string, object>> writing = null;
            if (replacement != null)
            {
                step = "waiting for the copy";
                long threshold = new System.IO.FileInfo(file).Length / 4;
                long copied = -1;
                while (clock.ElapsedMilliseconds < 15000 && copied < threshold)
                {
                    PumpPromptly(1);
                    copied = Math.Max(copied, LargestFile(sessions));
                }
                report["copyBytesBeforeWriting"] = copied;
                report["copyReachedThreshold"] = copied >= threshold;
                // The write runs beside the copy, on another thread, while
                // this one keeps the host's message loop going.
                step = "overwriting the file";
                writing = System.Threading.Tasks.Task.Run(() => OverwriteObserved(file, replacement, clock));
            }
            step = "waiting for the view";
            var state = Settle(host, 30000);
            report["viewSettledAt"] = clock.ElapsedMilliseconds;
            if (writing != null)
            {
                step = "waiting for the write";
                while (!writing.IsCompleted) PumpPromptly(10);
                if (writing.IsFaulted) report["writeError"] = writing.Exception.InnerException.Message;
                else report["write"] = writing.Result;
            }
            if (state != null)
            {
                report["listVisible"] = state.ListVisible;
                report["rows"] = state.Rows;
                report["names"] = state.Names;
                report["statusVisible"] = state.StatusVisible;
                report["title"] = state.Title;
                report["body"] = state.Body;
                report["readError"] = state.ReadError;
            }
            else report["view"] = "no ArcForgeArchivePreview window";
            step = "capturing the host window";
            report["capture"] = Capture(host.ToInt64(), path, state != null ? state.Window : 0, state != null ? panePath : null);
            step = "waiting for the copy folder";
            var emptying = System.Diagnostics.Stopwatch.StartNew();
            while (LargestFile(sessions) >= 0 && emptying.ElapsedMilliseconds < 5000) PumpPromptly(50);
            report["copyFolderEmptied"] = LargestFile(sessions) < 0;
            step = "Unload";
            preview.Unload();
        }
        catch (Exception error)
        {
            report["error"] = $"{step}: {error.GetType().Name} 0x{error.HResult:X8} {error.Message}";
        }
        finally
        {
            if (stream != null) Marshal.ReleaseComObject(stream);
            if (handler != null) Marshal.ReleaseComObject(handler);
            if (host != IntPtr.Zero) DestroyWindow(host);
            Pump(100);
        }
        return report;
    }

    /// The handler on a file that changes while it is copied, then on the
    /// same file again, each in a host window of this process on a
    /// per-monitor aware STA thread.
    public static Dictionary<string, object> HostChanging(string clsid, string file, string replacement, string sessions,
        string changedPath, string changedPanePath, string againPath, string againPanePath)
    {
        var report = new Dictionary<string, object>();
        var thread = new Thread(() =>
        {
            SetThreadDpiAwarenessContext(PerMonitorAwareV2);
            report["changed"] = HostOnce(clsid, file, replacement, sessions, changedPath, changedPanePath);
            report["again"] = HostOnce(clsid, file, null, sessions, againPath, againPanePath);
        });
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        if (!thread.Join(120000)) report["error"] = "The in-process host did not finish.";
        return report;
    }

    [DllImport("dbghelp.dll", SetLastError = true)]
    static extern bool MiniDumpWriteDump(IntPtr process, uint processId, Microsoft.Win32.SafeHandles.SafeFileHandle file, uint type, IntPtr exception, IntPtr user, IntPtr callback);

    /// A minidump of a process, with its threads, modules, handles and the
    /// memory their stacks reference. Returns null or why it failed.
    public static string WriteDump(uint processId, string path)
    {
        // PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_DUP_HANDLE
        IntPtr process = OpenProcess(0x0400 | 0x0010 | 0x0040, false, processId);
        if (process == IntPtr.Zero) return "OpenProcess failed: " + Marshal.GetLastWin32Error();
        try
        {
            using (var file = new System.IO.FileStream(path, System.IO.FileMode.CreateNew))
            {
                // WithHandleData | WithIndirectlyReferencedMemory |
                // WithUnloadedModules | WithFullMemoryInfo | WithThreadInfo
                uint type = 0x0004 | 0x0040 | 0x0020 | 0x0800 | 0x1000;
                if (!MiniDumpWriteDump(process, processId, file.SafeFileHandle, type, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero))
                    return "MiniDumpWriteDump failed: " + Marshal.GetLastWin32Error();
            }
            return null;
        }
        finally { CloseHandle(process); }
    }

    public static void BroadcastSetting(string area)
    {
        SendMessageTimeout(new IntPtr(0xFFFF), 0x001A, IntPtr.Zero, area, SMTO_ABORTIFHUNG, 3000, out IntPtr _);
    }
}
'@

[ArcForgePreviewPane]::UsePerMonitorCoordinates()

$Report = [ordered]@{
    status = 'failed'
    started = $Started.ToUniversalTime().ToString('o')
    errors = [Collections.Generic.List[string]]::new()
    notes = [Collections.Generic.List[string]]::new()
}
$ReportPath = Join-Path $Output 'preview-handler.json'
function Save-Report {
    $Report.finished = (Get-Date).ToUniversalTime().ToString('o')
    $Report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $ReportPath -Encoding utf8
}
function Note([string]$Text) {
    $Report.notes.Add($Text)
    Write-Host $Text
}

function Get-Machine([string]$Path) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    $pe = [BitConverter]::ToInt32($bytes, 0x3c)
    switch ([BitConverter]::ToUInt16($bytes, $pe + 4)) {
        0x8664 { 'x64' }
        0xAA64 { 'ARM64' }
        default { 'other' }
    }
}

function Get-KeyValue([string]$Path, [string]$Name) {
    $key = Get-Item -LiteralPath $Path -ErrorAction SilentlyContinue
    if ($null -eq $key) { return $null }
    $key.GetValue($Name)
}

# Every value of ArcForge's registration that exists in the hive: the
# user's, or the machine's after an installation for all users.
$Hive = if ($Installed -eq 'machine') { 'HKLM:' } else { 'HKCU:' }
function Get-Registration {
    $class = "$Hive\Software\Classes\CLSID\$Clsid"
    $result = [ordered]@{
        class = $null
        previewHandlersValue = Get-KeyValue "$Hive\Software\Microsoft\Windows\CurrentVersion\PreviewHandlers" $Clsid
        associations = [ordered]@{}
        foreignAssociations = [ordered]@{}
    }
    if (Test-Path -LiteralPath $class) {
        $result.class = [ordered]@{
            default = Get-KeyValue $class ''
            DisplayName = Get-KeyValue $class 'DisplayName'
            AppID = Get-KeyValue $class 'AppID'
            InprocServer32 = Get-KeyValue "$class\InprocServer32" ''
            ThreadingModel = Get-KeyValue "$class\InprocServer32" 'ThreadingModel'
        }
    }
    $root = "$Hive\Software\Classes\SystemFileAssociations"
    if (Test-Path -LiteralPath $root) {
        foreach ($extension in Get-ChildItem -LiteralPath $root) {
            $value = Get-KeyValue (Join-Path $extension.PSPath "shellex\$PreviewShellex") ''
            if ($null -eq $value) { continue }
            if ($value -eq $Clsid) { $result.associations[$extension.PSChildName] = $value }
            else { $result.foreignAssociations[$extension.PSChildName] = $value }
        }
    }
    $result
}

# Where else Explorer could find a preview handler for an extension. A
# handler under the extension's ProgID or the extension key itself comes
# before SystemFileAssociations in Explorer's lookup.
function Get-Lookup([string]$Extension) {
    $classes = 'Registry::HKEY_CLASSES_ROOT'
    $progId = Get-KeyValue "$classes\$Extension" ''
    $choice = Get-KeyValue "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\$Extension\UserChoice" 'ProgId'
    [ordered]@{
        progId = $progId
        userChoice = $choice
        extensionKey = Get-KeyValue "$classes\$Extension\shellex\$PreviewShellex" ''
        progIdKey = if ($progId) { Get-KeyValue "$classes\$progId\shellex\$PreviewShellex" '' } else { $null }
        userChoiceKey = if ($choice) { Get-KeyValue "$classes\$choice\shellex\$PreviewShellex" '' } else { $null }
        systemFileAssociationsUser = Get-KeyValue "HKCU:\Software\Classes\SystemFileAssociations\$Extension\shellex\$PreviewShellex" ''
        systemFileAssociationsMachine = Get-KeyValue "HKLM:\Software\Classes\SystemFileAssociations\$Extension\shellex\$PreviewShellex" ''
    }
}

function Invoke-Regsvr32([string[]]$Arguments) {
    $process = Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\regsvr32.exe') `
        -ArgumentList ($Arguments + "`"$Dll`"") -Wait -PassThru -WindowStyle Hidden
    $process.ExitCode
}

# The core's default private folder below the user's temporary folder,
# which the low-integrity preview host must never use.
function Get-UserSessions {
    $root = Join-Path $env:TEMP 'arcforge-sessions'
    if (-not (Test-Path -LiteralPath $root)) { return @() }
    @(Get-ChildItem -LiteralPath $root -Recurse -Force | ForEach-Object {
        "$($_.FullName.Substring($root.Length)) $($_.LastWriteTimeUtc.ToString('o'))"
    })
}

function Get-LowFolder {
    $root = Join-Path $env:USERPROFILE 'AppData\LocalLow\ArcForge'
    if (-not (Test-Path -LiteralPath $root)) { return @() }
    @(Get-ChildItem -LiteralPath $root -Recurse -Force | ForEach-Object {
        $_.FullName.Substring($root.Length) + $(if ($_.PSIsContainer) { '\' } else { " ($($_.Length) bytes)" })
    })
}

$Shell = New-Object -ComObject Shell.Application
$Advanced = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced'
$ExtensionsChanged = $false
$DetailsChanged = $false
$FixturesWritten = $false
$Explorer = $null
$Frame = 0
$Registered = $false

function Find-FolderWindow {
    foreach ($window in @($Shell.Windows())) {
        try {
            if ($window.Document -and $window.Document.Folder.Self.Path -eq $Folder) { return $window }
        } catch { }
    }
    $null
}

# The Explorer window's place for the scenes: left, top, width, height.
function Get-WindowPlace {
    $area = [ArcForgePreviewPane]::WorkArea()
    $area.Left + 16
    $area.Top + 16
    [Math]::Min(1180, $area.Right - $area.Left - 32)
    [Math]::Min(720, $area.Bottom - $area.Top - 32)
}

# Opens the fixture folder in a new Explorer window, placed at the scene
# size in Details view, and returns the window.
function Open-FolderWindow {
    Start-Process -FilePath (Join-Path $env:SystemRoot 'explorer.exe') -ArgumentList "`"$Folder`""
    $deadline = (Get-Date).AddSeconds(30)
    $window = $null
    while (-not $window -and (Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 500
        $window = Find-FolderWindow
    }
    if (-not $window) { throw 'File Explorer did not open the fixture folder.' }
    $left, $top, $width, $height = Get-WindowPlace
    $null = [ArcForgePreviewPane]::Place([long]$window.HWND, $left, $top, $width, $height)
    # Details view, so each archive's size and type show beside the pane.
    try { $window.Document.CurrentViewMode = 4 } catch { Note "Could not switch the folder to Details view: $($_.Exception.Message)" }
    $window
}

# Explorer's preview pane setting, as Explorer itself saves it with the
# preview pane shown. Explorer reads it when it opens a window.
$DetailsKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Modules\GlobalSettings\DetailsContainer'
function Set-PreviewPaneSetting {
    $null = New-Item -Path $DetailsKey -Force
    Set-ItemProperty -LiteralPath $DetailsKey -Name 'DetailsContainer' -Type Binary -Value ([byte[]](2, 0, 0, 0, 1, 0, 0, 0))
}

# The dates and sizes in the rows that show against their columns. A cell
# is cut when its text and the list's 6 px margins need more than the
# column. Only a pane so narrow that Name is down to its minimum may cut
# the date; a cut cell beside a wider Name is an error.
function Test-CellFit([string]$Scene, $State, $Entry) {
    if (-not ($State -and $State.ListVisible -and $State.List -and $State.ColumnWidths.Count -gt 1)) { return }
    try { $cells = @([ArcForgePreviewPane]::Cells($State.List, $State.ProcessId, 64)) }
    catch { $Entry.cellError = $_.Exception.Message; return }
    $margin = [int][Math]::Floor((12 * $State.Dpi + 48) / 96)
    $nameMin = [int][Math]::Floor((96 * $State.Dpi + 48) / 96)
    $widths = @($State.ColumnWidths)
    $cut = @($cells | Where-Object { $_.Column -lt $widths.Count -and $_.Width + $margin -gt $widths[$_.Column] })
    $Entry.cellsMeasured = $cells.Count
    $widest = @(0) * $widths.Count
    foreach ($cell in $cells) {
        if ($cell.Column -lt $widest.Count -and $cell.Width -gt $widest[$cell.Column]) { $widest[$cell.Column] = $cell.Width }
    }
    $Entry.widestCells = @($widest[1..($widths.Count - 1)])
    $Entry.cutCells = @($cut | ForEach-Object {
            [ordered]@{ row = $_.Row; column = $_.Column; text = $_.Text; width = $_.Width; columnWidth = $widths[$_.Column] }
        })
    if ($cut.Count -gt 0 -and $widths[0] -gt $nameMin) {
        $first = $cut[0]
        $Report.errors.Add("$Scene`: $($cut.Count) cell(s) cut beside a $($widths[0]) px Name column, such as '$($first.Text)', $($first.Width) px of text in $($widths[$first.Column]) px.")
    }
    # Date modified is the second column in every scene. Every row shows
    # the same form, and a date too wide for the column drops its time
    # before it is cut.
    $dates = @($cells | Where-Object { $_.Column -eq 1 -and $_.Text })
    $timed = @($dates | Where-Object { $_.Text -match '\d:\d\d' }).Count
    $Entry.dateForm = if ($dates.Count -eq 0) { $null } elseif ($timed -eq $dates.Count) { 'date and time' }
        elseif ($timed -eq 0) { 'date' } else { 'mixed' }
    if ($Entry.dateForm -eq 'mixed') {
        $Report.errors.Add("$Scene`: Date modified shows the time in $timed of $($dates.Count) rows.")
    }
    $cutTimes = @($cut | Where-Object { $_.Column -eq 1 -and $_.Text -match '\d:\d\d' })
    if ($cutTimes.Count -gt 0) {
        $Report.errors.Add("$Scene`: Date modified cuts '$($cutTimes[0].Text)' instead of showing the date alone.")
    }
}

$Selected = $null
function Select-File([string]$Name) {
    $script:Selected = $Name
    $document = $Explorer.Document
    $item = $document.Folder.ParseName($Name)
    if ($null -eq $item) { throw "Explorer does not list $Name." }
    # SVSI_SELECT | SVSI_DESELECTOTHERS | SVSI_ENSUREVISIBLE | SVSI_FOCUSED
    $document.SelectItem($item, 29)
}

function Read-Preview([int]$Names = 60) { [ArcForgePreviewPane]::Read($Frame, $Names) }

# Wait until the handler's window shows a settled state for the selection:
# an outline or a message other than the loading one. Returns the last
# state seen, settled or not; $script:Settled says which.
$Settled = $false
function Wait-Preview([int]$Seconds = 30, [scriptblock]$Ready) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    $last = $null
    $script:Settled = $false
    while ((Get-Date) -lt $deadline) {
        $state = Read-Preview
        if ($state) {
            $last = $state
            $settled = $state.Visible -and -not $state.ReadError -and
                (($state.ListVisible -and $state.Rows -gt 0) -or
                 ($state.StatusVisible -and $state.Status -and $state.Status -notlike 'Reading the archive*'))
            if ($settled -and (-not $Ready -or (& $Ready $state))) {
                Start-Sleep -Milliseconds 400
                $script:Settled = $true
                return Read-Preview
            }
        }
        Start-Sleep -Milliseconds 200
    }
    $last
}

function Describe([object]$State) {
    if ($null -eq $State) { return $null }
    [ordered]@{
        window = ('0x{0:X}' -f $State.Window)
        visible = $State.Visible
        bounds = @($State.Left, $State.Top, $State.Width, $State.Height)
        dpi = $State.Dpi
        dpiAwareness = $State.DpiAwareness
        listVisible = $State.ListVisible
        rows = $State.Rows
        focused = $State.Focused
        columns = $State.Columns
        names = @($State.Names)
        glyphs = @($State.Glyphs)
        statusVisible = $State.StatusVisible
        status = $State.Status
        title = $State.Title
        body = $State.Body
        columnWidths = @($State.ColumnWidths)
        listClientWidth = $State.ListClientWidth
        summaryVisible = $State.SummaryVisible
        summary = $State.Summary
        summaryRect = @($State.SummaryRect.Left, $State.SummaryRect.Top, $State.SummaryRect.Right, $State.SummaryRect.Bottom)
        hiddenRect = @($State.HiddenRect.Left, $State.HiddenRect.Top, $State.HiddenRect.Right, $State.HiddenRect.Bottom)
        hiddenVisible = $State.HiddenVisible
        hiddenChecked = $State.HiddenChecked
        readError = $State.ReadError
    }
}

$CaptureIndex = 0
# What the preview host's threads were doing when its window stopped
# answering: their stacks from cdb when the runner has it, a minidump, the
# DLL and its symbols for reading the dump elsewhere, and the handler's
# trace when the build writes one.
function Save-HangDiagnostics([uint32]$ProcessId) {
    $diagnostics = [ordered]@{ processId = $ProcessId }
    try {
        $symbols = Split-Path -Parent $Dll
        foreach ($file in (Get-ChildItem -LiteralPath $symbols -Filter 'arcforge_preview.*' | Where-Object Extension -in '.dll', '.pdb')) {
            Copy-Item -LiteralPath $file.FullName -Destination $Output
        }
        $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\Debuggers'
        $arch = if ([Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq 'Arm64') { 'arm64' } else { 'x64' }
        $cdb = @((Join-Path $kits "$arch\cdb.exe"), (Get-Command cdb.exe -ErrorAction SilentlyContinue | ForEach-Object Source)) |
            Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
        $diagnostics.cdb = $cdb
        if ($cdb) {
            $stacks = Join-Path $Output 'prevhost-stacks.txt'
            $cache = Join-Path $env:RUNNER_TEMP 'symbols'
            $arguments = @('-pv', '-p', "$ProcessId", '-y', "`"srv*$cache*https://msdl.microsoft.com/download/symbols;$symbols`"",
                '-logo', "`"$stacks`"", '-c', '".symopt+0x40; .reload; ~*kn 60; q"')
            $process = Start-Process -FilePath $cdb -ArgumentList $arguments -PassThru -WindowStyle Hidden
            if (-not $process.WaitForExit(300000)) { $process.Kill(); $diagnostics.cdbError = 'cdb did not finish in five minutes.' }
            $diagnostics.stacks = Split-Path -Leaf $stacks
        }
        $dump = Join-Path $Output 'prevhost.dmp'
        $diagnostics.dumpError = [ArcForgePreviewPane]::WriteDump($ProcessId, $dump)
        if (Test-Path -LiteralPath $dump) { $diagnostics.dump = Split-Path -Leaf $dump }
        $trace = Join-Path $env:USERPROFILE 'AppData\LocalLow\ArcForge\preview-trace.log'
        if (Test-Path -LiteralPath $trace) {
            Copy-Item -LiteralPath $trace -Destination (Join-Path $Output 'preview-trace.log')
            $diagnostics.trace = 'preview-trace.log'
        }
    } catch {
        $diagnostics.error = $_.Exception.Message
    }
    $diagnostics
}

# Explorer's window with its chrome, NN-scene.png, and the preview
# window's client area from the same image, NN-scene-pane.png.
function Save-Capture([string]$Scene) {
    $script:CaptureIndex++
    $name = '{0:D2}-{1}.png' -f $script:CaptureIndex, $Scene
    $path = Join-Path $Output $name
    try {
        $view = Read-Preview 0
        $paneName = if ($view) { '{0:D2}-{1}-pane.png' -f $script:CaptureIndex, $Scene } else { $null }
        $panePath = if ($paneName) { Join-Path $Output $paneName } else { $null }
        $method = [ArcForgePreviewPane]::Capture($Frame, $path, $(if ($view) { $view.Window } else { 0 }), $panePath)
        [ordered]@{ file = $name; pane = $paneName; method = $method }
    } catch {
        $Report.errors.Add("Capture $name failed: $($_.Exception.Message)")
        [ordered]@{ file = $null; method = "failed: $($_.Exception.Message)" }
    }
}

$Scenes = [ordered]@{}
function Show-Scene([string]$File, [string]$Scene, [scriptblock]$Ready, [scriptblock]$During) {
    # A new selection gets a new view window: wait for it, so the previous
    # file's view is never taken for this one. Selecting the file already
    # shown keeps its view.
    $current = Read-Preview
    $previousWindow = if ($Selected -ne $File -and $current) { $current.Window } else { $null }
    $sceneCondition = $Ready
    $newViewReady = {
        param($s)
        ($null -eq $previousWindow -or $s.Window -ne $previousWindow) -and (& $sceneCondition $s)
    }.GetNewClosure()
    Select-File $File
    if ($During) { & $During }
    $state = Wait-Preview -Ready $newViewReady
    # File name extensions are on, so Explorer's own name is the file's.
    $entry = [ordered]@{
        file = $File
        selection = @($Explorer.Document.SelectedItems() | ForEach-Object { $_.Name })
        settled = $script:Settled
        preview = Describe $state
    }
    if (($entry.selection -join '|') -ne $File) {
        $Report.errors.Add("$Scene`: Explorer had $($entry.selection -join ', ') selected, not $File.")
    }
    if ($state -and $state.ListVisible -and $state.ColumnWidths.Count -gt 0) {
        # Every column shows in the pane: Name gives way first, and the
        # check never sizes a column itself.
        $total = ($state.ColumnWidths | Measure-Object -Sum).Sum
        $entry.columnsFit = $total -le $state.ListClientWidth
        if (-not $entry.columnsFit) {
            $Report.errors.Add("$Scene`: the columns need $total px of the list's $($state.ListClientWidth) px.")
        }
    }
    Test-CellFit $Scene $state $entry
    if ($state -and $state.SummaryVisible -and $state.HiddenVisible) {
        $a = $state.SummaryRect; $b = $state.HiddenRect
        $entry.summaryClearOfCheckBox = $a.Right -le $b.Left -or $b.Bottom -le $a.Top -or $a.Bottom -le $b.Top
        if (-not $entry.summaryClearOfCheckBox) {
            $Report.errors.Add("$Scene`: the summary overlaps the Show hidden items check box.")
        }
    }
    if ($state) {
        $entry.capture = Save-Capture $Scene
        try {
            if ($state.ListVisible -and $state.List) {
                $entry.automationNames = @([ArcForgePreviewPane]::AutomationNames($state.List, 12))
                $entry.rowPitch = [ArcForgePreviewPane]::RowPitch($state.List, $null)
            }
        } catch { $entry.automationError = $_.Exception.Message }
    } else {
        $entry.capture = Save-Capture "$Scene-no-preview"
        $entry.frameDescendants = @([ArcForgePreviewPane]::Descendants($Frame))
    }
    $Scenes[$Scene] = $entry
    $state
}

# What the preview host holds: a handle, window or drawing object that a
# past preview did not give back would add up here.
function Get-HostResources([uint32]$ProcessId) {
    $process = Get-Process -Id $ProcessId
    [ordered]@{
        handles = $process.HandleCount
        threads = $process.Threads.Count
        userObjects = [ArcForgePreviewPane]::GuiObjects($ProcessId, 1)
        gdiObjects = [ArcForgePreviewPane]::GuiObjects($ProcessId, 0)
        privateBytes = $process.PrivateMemorySize64
    }
}

# Click Show hidden items and wait until it shows the state asked for.
function Switch-HiddenItems($State, [bool]$On) {
    [ArcForgePreviewPane]::Click($State.Hidden)
    $deadline = (Get-Date).AddSeconds(5)
    while ((Read-Preview 0).HiddenChecked -ne $On -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 100 }
}

# One archive of the shared corpus: what Explorer's preview shows against
# what the corpus says, with every folder open and the hidden items on.
function Test-CorpusCase([Collections.IDictionary]$Case) {
    $expected = $Case['preview']
    $file = $Case['file']
    $entry = [ordered]@{ file = $file }
    $wrong = [Collections.Generic.List[string]]::new()
    $current = Read-Preview 0
    $previous = if ($Selected -ne $file -and $current) { $current.Window } else { $null }
    $ready = { param($s) $null -eq $previous -or $s.Window -ne $previous }.GetNewClosure()
    Select-File $file
    $state = Wait-Preview -Ready $ready
    if (-not $state -or -not $Settled) {
        $entry.wrong = @('the preview did not settle')
        return $entry
    }
    if ($null -eq $expected['rows']) {
        $title = if ($expected['state']['kind'] -eq 'empty') { 'This archive is empty' }
        else {
            @{
                corrupt = "This archive is damaged and can't be read"
                password_required = 'This archive is protected by a password'
                unsupported = "ArcForge can't preview this file"
            }[$expected['state']['reason']['kind']]
        }
        $entry.title = $state.Title
        if ($file -eq 'Damaged Member.lha') {
            $entry.capture = Save-Capture 'corpus-damaged-member'
        }
        if (-not $state.StatusVisible -or $state.Title -cne $title) { $wrong.Add("the pane says '$($state.Title)', not '$title'") }
        $entry.wrong = @($wrong)
        return $entry
    }
    # The choice lasts as long as the preview host, so an earlier scene can
    # have left it on.
    if ($state.HiddenChecked) {
        Switch-HiddenItems $state $false
        $state = Read-Preview
    }
    $rows = @($expected['rows'])
    $encrypted = @($rows | Where-Object { $_['encrypted'] }).Count
    $line = if ($expected['items'] -eq 1) { '1 item, ' } else { "$($expected['items']) items, " }
    $line = [regex]::Escape($line)
    # The size in the locale's own form where it is not a plain number.
    $line += if ($expected['unknown_sizes']) { 'size unknown' } elseif ($expected['bytes'] -lt 1024) { "$($expected['bytes']) bytes" } else { '[\d.,]+ [KMGTPE]B' }
    if ($expected['hidden']) { $line += ", $($expected['hidden']) hidden" }
    if ($encrypted) { $line += ", $encrypted encrypted" }
    $entry.summary = $state.Summary
    if ($state.Summary -cnotmatch "^$line$") { $wrong.Add("the summary is '$($state.Summary)', not '$line'") }
    if ($expected['hidden']) {
        Switch-HiddenItems $state $true
        $state = Read-Preview
    }
    # From the last row up: * opens everything below the row, and the rows
    # above it are still closed.
    [ArcForgePreviewPane]::PostKey($state.List, 0x23)
    foreach ($row in 1..$state.Rows) {
        [ArcForgePreviewPane]::PostKey($state.List, 0x6A)
        [ArcForgePreviewPane]::PostKey($state.List, 0x26)
    }
    $deadline = (Get-Date).AddSeconds(5)
    do { Start-Sleep -Milliseconds 150; $state = Read-Preview } while ($state.Rows -ne $rows.Count -and (Get-Date) -lt $deadline)
    $shown = [string[]]@($state.Names)
    $names = [string[]]@($rows | ForEach-Object { $_['name'] })
    [Array]::Sort($shown, [StringComparer]::Ordinal)
    [Array]::Sort($names, [StringComparer]::Ordinal)
    $entry.names = @($state.Names)
    if ($state.Rows -ne $rows.Count -or ($shown -join "`n") -cne ($names -join "`n")) {
        $wrong.Add("the $($state.Rows) rows are $($shown -join ' | '), not $($names -join ' | ')")
    }
    if ($file -in 'Nested.zip', 'Unicode Names.zip', 'Invalid Names.zip', 'Japanese Names.lzh') {
        $entry.capture = Save-Capture "corpus-$([IO.Path]::GetFileNameWithoutExtension($file).ToLowerInvariant() -replace ' ', '-')"
    }
    $entry.wrong = @($wrong)
    $entry
}

try {
    $os = Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
    $Report.os = [ordered]@{
        productName = $os.ProductName
        displayVersion = $os.DisplayVersion
        build = "$($os.CurrentBuild).$($os.UBR)"
        installationType = $os.InstallationType
        architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
        processArchitecture = [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture.ToString()
        # The LHA corpus has CP932 names, including a trail byte of 0x5C.
        # Record the system code page independently of the console encoding.
        ansiCodePage = [ArcForgePreviewPane]::GetACP()
        runnerImage = "$env:ImageOS $env:ImageVersion"
    }
    $Report.dll = [ordered]@{
        path = $Dll
        machine = Get-Machine $Dll
        bytes = (Get-Item -LiteralPath $Dll).Length
        sha256 = (Get-FileHash -LiteralPath $Dll -Algorithm SHA256).Hash.ToLowerInvariant()
    }
    $Report.target = $env:TARGET
    $Report.workArea = [ArcForgePreviewPane]::WorkArea()
    $Report.visibleWindowsAtStart = @([ArcForgePreviewPane]::VisibleTopWindows())

    # Fixtures.
    $FixturesWritten = -not (Test-Path -LiteralPath $Folder)
    & python -I (Join-Path $PSScriptRoot 'generate_preview_handler_fixtures.py') $Folder
    if ($LASTEXITCODE -ne 0) { throw 'Could not write the preview fixtures.' }
    $Report.fixtures = @(Get-ChildItem -LiteralPath $Folder | ForEach-Object {
        [ordered]@{ name = $_.Name; bytes = $_.Length; modified = $_.LastWriteTimeUtc.ToString('o')
            sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant() }
    })

    # Registration, twice: the second run must change nothing.
    $Report.installed = $Installed
    $Report.registry = [ordered]@{ before = Get-Registration }
    if (-not $Installed) {
        $Report.regsvr32 = [ordered]@{ register = Invoke-Regsvr32 @('/s') }
        $Registered = $true
    }
    $Report.registry.registered = Get-Registration
    if (-not $Installed) { $Report.regsvr32.registerAgain = Invoke-Regsvr32 @('/s') }
    $Report.registry.registeredAgain = Get-Registration
    if (-not $Installed -and ($Report.regsvr32.register -ne 0 -or $Report.regsvr32.registerAgain -ne 0)) { throw 'regsvr32 failed to register the DLL.' }
    if (-not $Report.registry.registered.class -or $Report.registry.registered.class.InprocServer32 -ne $Dll) {
        throw 'The registration did not name the DLL.'
    }
    foreach ($extension in '.zip', '.7z', '.rar', '.tar', '.gz', '.tgz') {
        if (-not $Report.registry.registered.associations.Contains($extension)) { throw "No association for $extension." }
    }
    if (($Report.registry.registered | ConvertTo-Json -Depth 5) -ne ($Report.registry.registeredAgain | ConvertTo-Json -Depth 5)) {
        throw 'Registering twice changed the registration.'
    }
    # The handler in this process first, with its own message loop: each
    # call's result and what the view shows, without Explorer.
    $Report.inProcess = [ordered]@{}
    foreach ($file in @(if (-not $Installed) { 'Vacation Photos.zip', 'Solid.7z' })) {
        $hosted = [ArcForgePreviewPane]::HostInProcess($Clsid, (Join-Path $Folder $file), 3000)
        if ($hosted.ContainsKey('error') -and $hosted['error'] -like '*did not finish*') {
            $hosted['dumpError'] = [ArcForgePreviewPane]::WriteDump([uint32]$PID, (Join-Path $Output 'in-process.dmp'))
            $Report.inProcess[$file] = $hosted
            break
        }
        $Report.inProcess[$file] = $hosted
    }
    # The tests above may have used the core's default folder; Explorer's
    # previews must leave it alone.
    $Report.userSessionsBefore = Get-UserSessions
    $Report.lookup = [ordered]@{}
    foreach ($extension in '.zip', '.7z', '.rar', '.tar', '.gz') { $Report.lookup[$extension] = Get-Lookup $extension }

    # The preview pane on, for windows opened from now on.
    $Report.detailsContainerBefore = Get-KeyValue $DetailsKey 'DetailsContainer'
    Set-PreviewPaneSetting
    $DetailsChanged = $true

    # File name extensions on, so each capture names the selected file.
    $Report.hideFileExtBefore = Get-KeyValue $Advanced 'HideFileExt'
    $Report.extensionsShownBefore = [ArcForgePreviewPane]::ShowExtensions($true)
    $ExtensionsChanged = $true
    $Report.hideFileExt = Get-KeyValue $Advanced 'HideFileExt'
    if ($Report.hideFileExt -ne 0) { throw 'Explorer still hides file name extensions.' }

    $Explorer = Open-FolderWindow
    $Frame = [long]$Explorer.HWND
    $Report.explorer = [ordered]@{
        frame = ('0x{0:X}' -f $Frame)
        class = [ArcForgePreviewPane]::ClassName($Frame)
        title = [ArcForgePreviewPane]::Title($Frame)
        process = [ArcForgePreviewPane]::ProcessInfo([ArcForgePreviewPane]::ProcessOf($Frame), 'arcforge_preview')
    }
    $Report.explorer.foreground = [ArcForgePreviewPane]::Foreground($Frame)
    Start-Sleep -Seconds 2

    # The first archive. Turn on the preview pane with Alt+P if the
    # setting above did not.
    Select-File 'Vacation Photos.zip'
    $first = Wait-Preview -Seconds 8
    if (-not $first) {
        Note 'No preview after selecting the first archive with the preview pane setting; pressing Alt+P.'
        if ([ArcForgePreviewPane]::Foreground($Frame)) {
            $null = [ArcForgePreviewPane]::Chord(0x12, 0x50)
        } else {
            Note 'Explorer did not take the foreground for Alt+P.'
        }
        Start-Sleep -Seconds 2
        Select-File 'Empty.zip'
        Start-Sleep -Milliseconds 500
        Select-File 'Vacation Photos.zip'
        $first = Wait-Preview -Seconds 20
    }
    if (-not $first) {
        # Alt+P needs the foreground, which another window can keep on the
        # ARM64 runner. A new window reads the pane setting again.
        Note 'Still no preview; opening the folder in a new window.'
        $Report.frameDescendantsBeforeReopening = @([ArcForgePreviewPane]::Descendants($Frame))
        try { $Explorer.Quit() } catch { }
        $deadline = (Get-Date).AddSeconds(10)
        while ((Find-FolderWindow) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 250 }
        Set-PreviewPaneSetting
        $Explorer = Open-FolderWindow
        $Frame = [long]$Explorer.HWND
        $Report.explorer.frame = ('0x{0:X}' -f $Frame)
        $Report.explorer.reopened = $true
        $Report.explorer.foregroundAfterReopening = [ArcForgePreviewPane]::Foreground($Frame)
        Start-Sleep -Seconds 2
        Select-File 'Vacation Photos.zip'
        $first = Wait-Preview -Seconds 20
    }
    $Report.frameDescendantsAfterFirstSelection = @([ArcForgePreviewPane]::Descendants($Frame))
    if (-not $first) { throw 'The preview pane showed no ArcForge preview for Vacation Photos.zip.' }
    $Report.firstPreview = [ordered]@{ settled = $Settled; state = Describe $first }
    $Report.firstCapture = Save-Capture 'first-selection'

    $prevhost = [ArcForgePreviewPane]::ProcessInfo($first.ProcessId, 'arcforge_preview')
    $Report.prevhost = $prevhost
    $Report.view = [ordered]@{
        class = [ArcForgePreviewPane]::ClassName($first.Window)
        dpi = $first.Dpi
        dpiAwareness = $first.DpiAwareness
    }
    if (-not $prevhost.ContainsKey('path') -or $prevhost['path'] -notlike '*\prevhost.exe') {
        throw "The preview window belongs to $($prevhost['path']), not prevhost.exe."
    }
    if (@($prevhost['matchingModules']) -notcontains $Dll) {
        throw "prevhost.exe did not load $Dll."
    }
    if (-not $Report.firstPreview.settled) {
        $Report.hang = Save-HangDiagnostics $first.ProcessId
        throw "The ArcForge preview window did not settle: status '$($first.Status)', list visible $($first.ListVisible), rows $($first.Rows)."
    }

    if ($Installed) {
        $Report.scenes = $Scenes
        # The last selection stays on the screen for the upgrade.
        foreach ($file in 'Solid.7z', 'Field Notes.rar', 'Vacation Photos.zip') {
            $state = Show-Scene $file "installed-$([IO.Path]::GetExtension($file).TrimStart('.'))" { param($s) $s.ListVisible }
            if (-not $state -or -not $Settled) { throw "The installed handler showed no outline of $file." }
        }
        if ($Upgrade) {
            $log = Join-Path $Output 'upgrade-while-previewing.log'
            $during = [ordered]@{
                arguments = $Upgrade
                prevhost_before = [ArcForgePreviewPane]::ProcessInfo((Read-Preview 0).ProcessId, 'arcforge_preview')
                sha256_before = (Get-FileHash -LiteralPath $Dll -Algorithm SHA256).Hash.ToLowerInvariant()
            }
            $Report.upgrade = $during
            $process = Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\msiexec.exe') `
                -ArgumentList "$Upgrade /qn /l*v `"$log`"" -PassThru
            $null = $process.Handle
            if (-not $process.WaitForExit(600000)) { $process.Kill(); throw 'The upgrade did not finish in 10 minutes.' }
            $during.exit_code = $process.ExitCode
            $during.files_in_use = @(Get-Content -LiteralPath $log | Where-Object { $_ -match 'RESTART MANAGER|in use|reboot|Reboot' } |
                ForEach-Object { $_.Trim() } | Select-Object -First 30)
            $during.after = Save-Capture 'after-the-upgrade'
            $during.sha256_after = (Get-FileHash -LiteralPath $Dll -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($during.exit_code -ne 0) { throw "The upgrade returned $($during.exit_code); 3010 means a file in use waits for a restart." }
            if ($during.sha256_after -eq $during.sha256_before) { throw 'The upgrade left the older handler.' }
            $state = Show-Scene 'Solid.7z' 'upgraded-7z' { param($s) $s.ListVisible }
            if (-not $state -or -not $Settled) { throw 'No preview after the upgrade.' }
            $during.prevhost_after = [ArcForgePreviewPane]::ProcessInfo($state.ProcessId, 'arcforge_preview')
        }
        if ($Report.errors.Count -gt 0) { throw 'The installed handler differs from the contract.' }
        $Report.status = 'captured'
        # The finally block closes Explorer and restores its settings.
        return
    }

    # Every format and state, one selection each.
    $null = Show-Scene 'Vacation Photos.zip' 'zip-read-in-place' { param($s) $s.ListVisible }
    $null = Show-Scene 'Vacation Photos.tar' 'tar-copy' { param($s) $s.ListVisible }
    $null = Show-Scene 'Vacation Photos.tar.gz' 'tar-gz-copy' { param($s) $s.ListVisible }
    $Report.lowFolderDuringCopies = Get-LowFolder
    $null = Show-Scene 'Solid.7z' '7z-copy' { param($s) $s.ListVisible }
    $null = Show-Scene 'Field Notes.rar' 'rar-copy' { param($s) $s.ListVisible }
    # Read the installed profile anew on each selection. Keeping this
    # temporary change inside the disposable runner also exercises prevhost
    # at its usual integrity level, across a change and its reversal.
    $profileFolder = Join-Path ([Environment]::GetFolderPath('ApplicationData')) 'ArcForge'
    $profileSettings = Join-Path $profileFolder 'settings.json'
    $folderExisted = Test-Path -LiteralPath $profileFolder -PathType Container
    $settingsExisted = Test-Path -LiteralPath $profileSettings -PathType Leaf
    if ($settingsExisted) { $originalSettings = [IO.File]::ReadAllBytes($profileSettings) }
    try {
        $null = [IO.Directory]::CreateDirectory($profileFolder)
        [IO.File]::WriteAllText($profileSettings, '{"schema_version":1,"not_archives":["zip"]}')
        $excluded = Show-Scene 'Vacation Photos.zip' 'zip-excluded-by-settings' {
            param($s) $s.StatusVisible -and $s.Title -eq 'Archive preview is off for this file type'
        }
        if (-not $script:Settled -or -not $excluded -or $excluded.ListVisible -or
            $excluded.Title -ne 'Archive preview is off for this file type') {
            $Report.errors.Add('Not Archives: Explorer did not honor the ZIP exclusion.')
        }
        $unlisted = Show-Scene 'Solid.7z' '7z-with-zip-excluded' { param($s) $s.ListVisible }
        if (-not $script:Settled -or -not $unlisted -or -not $unlisted.ListVisible) {
            $Report.errors.Add('Not Archives: the unlisted 7z lost its archive outline.')
        }
        [IO.File]::WriteAllText($profileSettings, '{"schema_version":1,"not_archives":[]}')
        $restored = Show-Scene 'Vacation Photos.zip' 'zip-after-removing-exclusion' {
            param($s) $s.ListVisible
        }
        if (-not $script:Settled -or -not $restored -or -not $restored.ListVisible) {
            $Report.errors.Add('Not Archives: removing the ZIP exclusion did not restore its outline.')
        }
    } finally {
        if ($settingsExisted) {
            [IO.File]::WriteAllBytes($profileSettings, $originalSettings)
        } elseif (Test-Path -LiteralPath $profileSettings -PathType Leaf) {
            Remove-Item -LiteralPath $profileSettings
        }
        if (-not $folderExisted -and (Test-Path -LiteralPath $profileFolder -PathType Container) -and
            -not (Get-ChildItem -LiteralPath $profileFolder -Force | Select-Object -First 1)) {
            Remove-Item -LiteralPath $profileFolder
        }
    }
    $null = Show-Scene 'Over the Copy Limit.tar' 'tar-over-copy-limit' { param($s) $s.StatusVisible }
    $null = Show-Scene 'Locked Headers.rar' 'rar-password' { param($s) $s.StatusVisible }
    $null = Show-Scene 'Encrypted.zip' 'zip-encrypted-entry' { param($s) $s.ListVisible }
    $null = Show-Scene 'Empty.zip' 'empty' { param($s) $s.StatusVisible }
    $null = Show-Scene 'Damaged.zip' 'damaged' { param($s) $s.StatusVisible }
    $null = Show-Scene 'Not an Archive.7z' 'not-an-archive' { param($s) $s.StatusVisible }
    $null = Show-Scene 'Too Many Entries.zip' 'too-many-entries' { param($s) $s.StatusVisible }
    $null = Show-Scene 'Many Entries.zip' 'many-entries' { param($s) $s.ListVisible }
    $Report.scenes = $Scenes

    # The shared corpus (#99).
    $corpus = Get-Content -LiteralPath (Join-Path $PSScriptRoot '../tests/fixtures/native-preview-corpus.json') -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable
    $Report.corpus = @(foreach ($case in $corpus['cases']) { Test-CorpusCase $case })
    foreach ($entry in $Report.corpus) { foreach ($wrong in $entry.wrong) { $Report.errors.Add("corpus, $($entry.file): $wrong.") } }
    if ($Report.corpus.Count -lt 20) { $Report.errors.Add("The corpus has only $($Report.corpus.Count) archives.") }

    # The preview's rows are as tall as Explorer's own details view in the
    # same window.
    $Report.rowPitch = [ordered]@{
        useCompactMode = Get-KeyValue $Advanced 'UseCompactMode'
        explorer = [ArcForgePreviewPane]::RowPitch($Frame, 'UIItemsView')
        preview = $Scenes['zip-read-in-place'].rowPitch
        messageFont = $null
    }
    try { $Report.rowPitch.messageFont = [ArcForgePreviewPane]::MessageFont([uint32]$first.Dpi) }
    catch { $Report.rowPitch.messageFontError = $_.Exception.Message }
    if ($Report.rowPitch.explorer -le 0 -or $null -eq $Report.rowPitch.preview -or $Report.rowPitch.preview -le 0) {
        $Report.errors.Add('The row pitch of Explorer or the preview could not be measured.')
    } elseif ([Math]::Abs($Report.rowPitch.explorer - $Report.rowPitch.preview) -gt 0.5) {
        $Report.errors.Add("The preview's rows are $($Report.rowPitch.preview) px apart, Explorer's $($Report.rowPitch.explorer) px.")
    }

    # Keyboard: expand and collapse the outline of the shared scene.
    $state = Show-Scene 'Vacation Photos.zip' 'keyboard-start' { param($s) $s.ListVisible }
    $keyboard = [ordered]@{ steps = [Collections.Generic.List[object]]::new() }
    $real = $false
    if ([ArcForgePreviewPane]::Foreground($Frame)) {
        # A click on the right of the first row focuses the list without
        # toggling anything.
        $list = [ArcForgePreviewPane]::Rect($state.List)
        $header = [ArcForgePreviewPane]::FindDescendant($state.List, 'SysHeader32')
        $headerRect = if ($header) { [ArcForgePreviewPane]::Rect($header) } else { $list }
        $null = [ArcForgePreviewPane]::ClickAt($list.Left + [int](($list.Right - $list.Left) * 0.8), $headerRect.Bottom + 8)
        Start-Sleep -Milliseconds 400
        $real = [ArcForgePreviewPane]::FocusWindow() -eq $state.List
    }
    $keyboard.input = if ($real) { 'SendInput to the focused list after a click' } else { 'WM_KEYDOWN posted to the list (no foreground focus)' }
    $keyboard.foreground = ('0x{0:X}' -f [ArcForgePreviewPane]::ForegroundWindow())
    $keyboard.focus = ('0x{0:X}' -f [ArcForgePreviewPane]::FocusWindow())
    foreach ($step in @(
            @{ name = 'Home'; key = 0x24 },
            @{ name = 'Down moves to Trip Photos'; key = 0x28 },
            @{ name = 'Right expands Trip Photos'; key = 0x27 },
            @{ name = 'Right moves to the first child'; key = 0x27 },
            @{ name = 'Left returns to the parent'; key = 0x25 },
            @{ name = 'Left collapses'; key = 0x25 },
            @{ name = 'Multiply expands everything below'; key = 0x6A },
            @{ name = 'Enter collapses'; key = 0x0D })) {
        if ($real) { $null = [ArcForgePreviewPane]::Keys([uint16]$step.key) }
        else { [ArcForgePreviewPane]::PostKey($state.List, [uint16]$step.key) }
        Start-Sleep -Milliseconds 500
        $after = Read-Preview
        $keyboard.steps.Add([ordered]@{ step = $step.name; rows = $after.Rows; focused = $after.Focused; names = @($after.Names); glyphs = @($after.Glyphs) })
    }
    if ($real) { $null = [ArcForgePreviewPane]::Keys(0x24, 0x28, 0x27) } else { foreach ($key in 0x24, 0x28, 0x27) { [ArcForgePreviewPane]::PostKey($state.List, $key) } }
    Start-Sleep -Milliseconds 500
    $expanded = Read-Preview
    $keyboard.expanded = Describe $expanded
    Test-CellFit 'keyboard-expanded' $expanded $keyboard
    $keyboard.capture = Save-Capture 'keyboard-expanded'
    $Report.keyboard = $keyboard

    # Show hidden items.
    $before = Read-Preview
    $hidden = [ordered]@{ before = [ordered]@{ rows = $before.Rows; summary = $before.Summary; checked = $before.HiddenChecked } }
    try { $hidden.method = 'UI Automation Toggle'; $hidden.toggleState = [ArcForgePreviewPane]::AutomationToggle($before.Hidden) }
    catch { $hidden.method = "BM_CLICK (UI Automation failed: $($_.Exception.Message))"; [ArcForgePreviewPane]::Click($before.Hidden) }
    Start-Sleep -Milliseconds 700
    $shown = Read-Preview
    $hidden.after = [ordered]@{ rows = $shown.Rows; summary = $shown.Summary; checked = $shown.HiddenChecked; names = @($shown.Names) }
    Test-CellFit 'hidden-items-shown' $shown $hidden
    $hidden.capture = Save-Capture 'hidden-items-shown'
    try { $null = [ArcForgePreviewPane]::AutomationToggle($before.Hidden) } catch { [ArcForgePreviewPane]::Click($before.Hidden) }
    Start-Sleep -Milliseconds 700
    $restored = Read-Preview
    $hidden.restored = [ordered]@{ rows = $restored.Rows; summary = $restored.Summary; checked = $restored.HiddenChecked }
    $Report.hiddenItems = $hidden

    # Resize Explorer, and with it the pane.
    $resize = [Collections.Generic.List[object]]::new()
    $left, $top, $width, $height = Get-WindowPlace
    foreach ($size in @(@(900, 560), @($width, $height))) {
        $null = [ArcForgePreviewPane]::Place($Frame, $left, $top, $size[0], $size[1])
        Start-Sleep -Milliseconds 900
        $after = Read-Preview
        $resize.Add([ordered]@{ frame = $size; pane = @($after.Left, $after.Top, $after.Width, $after.Height); rows = $after.Rows; capture = Save-Capture "resized-$($size[0])x$($size[1])" })
    }
    $Report.resize = $resize

    # Quick selection: every file three times, 80 ms apart, then one.
    $files = @($Report.fixtures | ForEach-Object { $_.name } | Where-Object { $_ -ne 'Field Notes.rar' })
    $expected = $Scenes['rar-copy'].preview
    $resources = [ordered]@{ before = Get-HostResources $first.ProcessId }
    $count = 0
    $timer = [Diagnostics.Stopwatch]::StartNew()
    foreach ($round in 1..3) {
        foreach ($file in $files) {
            Select-File $file
            $count++
            Start-Sleep -Milliseconds 80
        }
    }
    Select-File 'Field Notes.rar'
    $final = Wait-Preview -Ready { param($s) $s.ListVisible -and ($s.Names -join '|') -eq ($expected.names -join '|') }
    $Report.rapidSelection = [ordered]@{
        selections = $count + 1
        milliseconds = $timer.ElapsedMilliseconds
        final = Describe $final
        matchesSingleSelection = ($null -ne $final) -and (($final.Names -join '|') -eq ($expected.names -join '|')) -and ($final.Summary -eq $expected.summary)
        prevhostSameProcess = ($null -ne $final) -and ($final.ProcessId -eq $first.ProcessId)
        capture = Save-Capture 'after-quick-selection'
    }
    # A preview that kept one handle, window or drawing object would leave
    # as many as there were selections.
    $resources.after = Get-HostResources $first.ProcessId
    $resources.selections = $count + 1
    $Report.hostResources = $resources
    foreach ($kind in 'handles', 'threads', 'userObjects', 'gdiObjects') {
        $grown = $resources.after[$kind] - $resources.before[$kind]
        if ($grown -gt $count / 4) { $Report.errors.Add("The preview host has $grown more $kind after $($count + 1) selections.") }
    }

    # Dark mode, if Explorer follows it.
    $personalize = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
    $light = Get-KeyValue $personalize 'AppsUseLightTheme'
    try {
        $null = New-Item -Path $personalize -Force -ErrorAction SilentlyContinue
        Set-ItemProperty -LiteralPath $personalize -Name 'AppsUseLightTheme' -Type DWord -Value 0
        [ArcForgePreviewPane]::BroadcastSetting('ImmersiveColorSet')
        Start-Sleep -Seconds 2
        Select-File 'Empty.zip'
        Start-Sleep -Milliseconds 600
        $dark = Show-Scene 'Vacation Photos.zip' 'dark' { param($s) $s.ListVisible }
        $Report.dark = [ordered]@{ appsUseLightThemeBefore = $light }
    } finally {
        if ($null -eq $light) { Remove-ItemProperty -LiteralPath $personalize -Name 'AppsUseLightTheme' -ErrorAction SilentlyContinue }
        else { Set-ItemProperty -LiteralPath $personalize -Name 'AppsUseLightTheme' -Type DWord -Value $light }
        [ArcForgePreviewPane]::BroadcastSetting('ImmersiveColorSet')
    }

    # High contrast, with the user's scheme.
    $contrast = [ordered]@{ before = [ArcForgePreviewPane]::HighContrastOn() }
    try {
        [ArcForgePreviewPane]::SetHighContrast($true)
        Start-Sleep -Seconds 4
        $contrast.on = [ArcForgePreviewPane]::HighContrastOn()
        Select-File 'Empty.zip'
        Start-Sleep -Milliseconds 600
        $null = Show-Scene 'Vacation Photos.zip' 'high-contrast' { param($s) $s.ListVisible }
    } catch {
        $contrast.error = $_.Exception.Message
    } finally {
        try { [ArcForgePreviewPane]::SetHighContrast($contrast.before) } catch { $contrast.restoreError = $_.Exception.Message }
        Start-Sleep -Seconds 3
        $contrast.after = [ArcForgePreviewPane]::HighContrastOn()
    }
    $Report.highContrast = $contrast

    # A file that changes while the preview copies it. Explorer lends the
    # TAR as a stream, which the handler copies before reading. Version 2
    # overwrites it in place once the copy is a quarter done: same length,
    # same layout, other member names. A copy that missed the change would
    # list both versions' names at once. Explorer's stream keeps writers
    # out, so the writer tries again until Explorer lets it in.
    $changing = Join-Path $Folder 'Changing.tar'
    $temporary = [IO.Path]::GetTempPath()
    $version2 = Join-Path $temporary 'arcforge-preview-changing-version-2.tar'
    $inProcessFile = Join-Path $temporary 'arcforge-preview-changing.tar'
    $sessions = Join-Path $env:USERPROFILE 'AppData\LocalLow\ArcForge\preview-sessions'
    $parts1 = @(1..12 | ForEach-Object { 'Version 1 - part {0:D2}.bin' -f $_ })
    $parts2 = @(1..12 | ForEach-Object { 'Version 2 - part {0:D2}.bin' -f $_ })
    $changedTitle = 'The file changed while it was being read'
    $changedAdvice = 'Select it again to see its current contents.'
    function Get-Shown([object]$State, [string[]]$Texts) {
        $names = @(if ($State -and $State.ListVisible) { $State.Names })
        $old = @($names | Where-Object { $_ -like 'Version 1 - *' }).Count
        $new = @($names | Where-Object { $_ -like 'Version 2 - *' }).Count
        if ($State -and $State.StatusVisible) { "message: $($State.Title)" }
        elseif ($old -and $new) { 'both versions' }
        elseif (($names -join '|') -eq ($parts1 -join '|')) { 'version 1' }
        elseif (($names -join '|') -eq ($parts2 -join '|')) { 'version 2' }
        elseif ($names.Count) { 'other rows' }
        elseif ($Texts.Count) { "Explorer: $($Texts -join ' ')" }
        else { 'nothing' }
    }
    $change = [ordered]@{ file = 'Changing.tar' }
    $Report.changedFile = $change
    try {
        & python -I (Join-Path $PSScriptRoot 'generate_preview_handler_fixtures.py') --changing $changing $version2
        if ($LASTEXITCODE -ne 0) { throw 'Could not write the changing TAR.' }
        $change.bytes = (Get-Item -LiteralPath $changing).Length
        $deadline = (Get-Date).AddSeconds(10)
        while ($null -eq $Explorer.Document.Folder.ParseName('Changing.tar') -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 200 }
        # Time for the view to list it, and no copy left from before.
        Start-Sleep -Seconds 1
        $change.copyFolderBefore = Get-LowFolder
        $during = {
            $threshold = [long]($change.bytes / 4)
            $change.copyBytesBeforeWriting = [ArcForgePreviewPane]::WaitForCopy($sessions, $threshold, 15000)
            $change.copyReachedThreshold = $change.copyBytesBeforeWriting -ge $threshold
            $before = Read-Preview 0
            $change.viewBeforeWriting = if ($before) { '0x{0:X}' -f $before.Window } else { $null }
            $change.modifiedBefore = (Get-Item -LiteralPath $changing).LastWriteTimeUtc.ToString('o')
            $change.write = [ArcForgePreviewPane]::OverwriteRetrying($changing, $version2, 10000)
            $change.overwritten = [bool]$change.write['written']
            $change.modifiedAfter = (Get-Item -LiteralPath $changing).LastWriteTimeUtc.ToString('o')
            $change.copyBytesAfterWriting = [ArcForgePreviewPane]::LargestFile($sessions)
            $after = Read-Preview 0
            $change.viewAfterWriting = if ($after) { '0x{0:X}' -f $after.Window } else { $null }
        }
        $null = Show-Scene 'Changing.tar' 'changed-while-copying' { param($s) $s.ListVisible -or $s.StatusVisible } -During $during
        $final = Read-Preview
        $change.explorerText = @([ArcForgePreviewPane]::PaneTexts($Frame))
        $change.final = Describe $final
        $change.shown = Get-Shown $final $change.explorerText
        if ($change.shown -eq 'both versions') {
            $Report.errors.Add('changed-while-copying: the outline mixes both versions.')
        }
        if (-not $change.copyReachedThreshold) {
            $Report.errors.Add("changed-while-copying: the copy never held a quarter of the file ($($change.copyBytesBeforeWriting) bytes), so the write did not start during the copy.")
        }
        if ($change.overwritten -and $change.shown -eq 'version 1') {
            $Report.errors.Add('changed-while-copying: the file was overwritten, yet the pane still lists version 1.')
        }
        if (-not $change.overwritten -and $change.shown -in 'version 2', 'other rows') {
            $Report.errors.Add("changed-while-copying: the file could not be written, yet the pane shows $($change.shown).")
        }
        if ($change.shown -like 'message: *' -and $change.shown -ne "message: $changedTitle") {
            $Report.errors.Add("changed-while-copying: the pane shows $($change.shown).")
        }
        # Any copy the preview made is removed.
        $deadline = (Get-Date).AddSeconds(5)
        while ([ArcForgePreviewPane]::LargestFile($sessions) -ge 0 -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 100 }
        $change.copyFolderAfter = Get-LowFolder
        $change.copyFolderEmptied = [ArcForgePreviewPane]::LargestFile($sessions) -lt 0
        if (-not $change.copyFolderEmptied) {
            $Report.errors.Add("changed-while-copying: the preview copy folder still holds files: $($change.copyFolderAfter -join ', ').")
        }

        # Another file, then back: the current version, read afresh.
        Select-File 'Empty.zip'
        $null = Wait-Preview -Ready { param($s) $s.StatusVisible -and $s.Title -eq 'This archive is empty' }
        if (-not $change.overwritten) {
            $change.writeAway = [ArcForgePreviewPane]::OverwriteRetrying($changing, $version2, 10000)
        }
        $again = Show-Scene 'Changing.tar' 'changed-file-again' { param($s) $s.ListVisible }
        $change.again = Get-Shown $again @()
        if ($change.again -ne 'version 2') {
            $Report.errors.Add("changed-file-again: selected again, the pane shows $($change.again), not the 12 parts of version 2.")
        }

        # A writer that has the file open before Explorer reads it, then
        # writes while the preview copies it.
        Select-File 'Vacation Photos.zip'
        $null = Wait-Preview -Ready { param($s) $s.ListVisible }
        & python -I (Join-Path $PSScriptRoot 'generate_preview_handler_fixtures.py') --changing $changing $version2
        if ($LASTEXITCODE -ne 0) { throw 'Could not write the changing TAR again.' }
        Start-Sleep -Seconds 1
        $open = [ordered]@{}
        $change.writerOpen = $open
        $writer = [IO.FileStream]::new($changing, [IO.FileMode]::Open, [IO.FileAccess]::Write, [IO.FileShare]'ReadWrite, Delete')
        try {
            $clock = [Diagnostics.Stopwatch]::StartNew()
            $duringOpen = {
                $threshold = [long]($change.bytes / 4)
                $open.copyBytesBeforeWriting = [ArcForgePreviewPane]::WaitForCopy($sessions, $threshold, 8000)
                $open.copyReachedThreshold = $open.copyBytesBeforeWriting -ge $threshold
                if ($open.copyReachedThreshold) {
                    $open.write = [ArcForgePreviewPane]::WriteObserved($writer, $version2, $clock)
                    $writer.Dispose()
                    $open.closedAt = $clock.ElapsedMilliseconds
                    $open.modifiedAfterClose = (Get-Item -LiteralPath $changing).LastWriteTimeUtc.ToString('o')
                }
            }
            $null = Show-Scene 'Changing.tar' 'changed-with-writer-open' { param($s) $s.ListVisible -or $s.StatusVisible } -During $duringOpen
            $final = Read-Preview
            $open.explorerText = @([ArcForgePreviewPane]::PaneTexts($Frame))
            $open.final = Describe $final
            $open.shown = Get-Shown $final $open.explorerText
        } finally {
            $writer.Dispose()
        }
        if ($open.shown -eq 'both versions') {
            $Report.errors.Add('changed-with-writer-open: the outline mixes both versions.')
        }
        $open.written = $open.Contains('write')
        if ($open.written -and $open.shown -eq 'version 1') {
            $Report.errors.Add('changed-with-writer-open: the file was overwritten during the copy, yet the pane still lists version 1.')
        }
        if (-not $open.written -and $open.shown -in 'version 2', 'other rows') {
            $Report.errors.Add("changed-with-writer-open: the file was not written, yet the pane shows $($open.shown).")
        }
        $deadline = (Get-Date).AddSeconds(5)
        while ([ArcForgePreviewPane]::LargestFile($sessions) -ge 0 -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 100 }
        $open.copyFolderEmptied = [ArcForgePreviewPane]::LargestFile($sessions) -lt 0
        if (-not $open.copyFolderEmptied) {
            $Report.errors.Add("changed-with-writer-open: the preview copy folder still holds files: $((Get-LowFolder) -join ', ').")
        }

        # The same change in a host that lets writers in: this process
        # hosts the handler on a stream that denies no one, so the write
        # lands while the copy runs.
        Select-File 'Vacation Photos.zip'
        $null = Wait-Preview -Ready { param($s) $s.ListVisible }
        & python -I (Join-Path $PSScriptRoot 'generate_preview_handler_fixtures.py') --changing $inProcessFile $version2
        if ($LASTEXITCODE -ne 0) { throw 'Could not write the changing TAR for the in-process host.' }
        $script:CaptureIndex++
        $changedName = '{0:D2}-changed-in-process' -f $script:CaptureIndex
        $script:CaptureIndex++
        $againName = '{0:D2}-changed-in-process-again' -f $script:CaptureIndex
        $hosted = [ArcForgePreviewPane]::HostChanging($Clsid, $inProcessFile, $version2, $sessions,
            (Join-Path $Output "$changedName.png"), (Join-Path $Output "$changedName-pane.png"),
            (Join-Path $Output "$againName.png"), (Join-Path $Output "$againName-pane.png"))
        $inProcess = [ordered]@{ captures = @("$changedName.png", "$againName.png") }
        foreach ($key in $hosted.Keys) { $inProcess[$key] = $hosted[$key] }
        $change.inProcess = $inProcess
        if ($hosted.ContainsKey('error')) { $Report.errors.Add("changed-in-process: $($hosted['error'])") }
        $inProcessChanged = $hosted['changed']
        $inProcessAgain = $hosted['again']
        if ($inProcessChanged) {
            if ($inProcessChanged.ContainsKey('error')) { $Report.errors.Add("changed-in-process: $($inProcessChanged['error'])") }
            $inProcessView = [pscustomobject]@{ ListVisible = $inProcessChanged['listVisible']; Names = @($inProcessChanged['names'])
                StatusVisible = $inProcessChanged['statusVisible']; Title = $inProcessChanged['title'] }
            $inProcess.shown = Get-Shown $inProcessView @()
            if (-not $inProcessChanged['copyReachedThreshold']) {
                $Report.errors.Add("changed-in-process: the copy never held a quarter of the file ($($inProcessChanged['copyBytesBeforeWriting']) bytes).")
            } elseif ($inProcess.shown -ne "message: $changedTitle" -or $inProcessChanged['body'] -ne $changedAdvice) {
                $Report.errors.Add("changed-in-process: the view shows $($inProcess.shown), not the changed state.")
            }
            if ($inProcessChanged.ContainsKey('writeError')) { $Report.errors.Add("changed-in-process: the write failed: $($inProcessChanged['writeError'])") }
            if (-not $inProcessChanged['copyFolderEmptied']) { $Report.errors.Add('changed-in-process: the spoiled copy was not removed.') }
        }
        if ($inProcessAgain) {
            if ($inProcessAgain.ContainsKey('error')) { $Report.errors.Add("changed-in-process-again: $($inProcessAgain['error'])") }
            $againNames = @(if ($inProcessAgain['listVisible']) { $inProcessAgain['names'] })
            if (($againNames -join '|') -ne ($parts2 -join '|')) {
                $Report.errors.Add("changed-in-process-again: the view lists $($againNames -join ', '), not the 12 parts of version 2.")
            }
            if (-not $inProcessAgain['copyFolderEmptied']) { $Report.errors.Add('changed-in-process-again: the copy was not removed.') }
        }
    } catch {
        $change.error = $_.Exception.Message
        $Report.errors.Add("The changing file scene failed: $($_.Exception.Message)")
    } finally {
        # Away from the file, then remove every version.
        try { Select-File 'Vacation Photos.zip'; $null = Wait-Preview -Ready { param($s) $s.ListVisible } } catch { }
        foreach ($path in $changing, $version2, $inProcessFile) {
            $deadline = (Get-Date).AddSeconds(10)
            while ((Test-Path -LiteralPath $path) -and (Get-Date) -lt $deadline) {
                try { Remove-Item -LiteralPath $path -Force -ErrorAction Stop } catch { Start-Sleep -Milliseconds 250 }
            }
        }
        $change.removed = -not ((Test-Path -LiteralPath $changing) -or (Test-Path -LiteralPath $version2) -or (Test-Path -LiteralPath $inProcessFile))
        if (-not $change.removed) { $Report.errors.Add('The changing TAR could not be removed.') }
    }

    # Every file the previews read is as it was.
    $Report.sourcesChanged = @(foreach ($fixture in $Report.fixtures) {
        $item = Get-Item -LiteralPath (Join-Path $Folder $fixture.name)
        if ($item.LastWriteTimeUtc.ToString('o') -ne $fixture.modified -or
            (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash.ToLowerInvariant() -ne $fixture.sha256) { $fixture.name }
    })
    $Report.filesAdded = @(Get-ChildItem -LiteralPath $Folder -Force | Where-Object { $_.Name -notin @($Report.fixtures.name) } | ForEach-Object Name)
    if ($Report.sourcesChanged.Count) { $Report.errors.Add("Previews changed $($Report.sourcesChanged -join ', ').") }
    if ($Report.filesAdded.Count) { $Report.errors.Add("Files appeared beside the archives: $($Report.filesAdded -join ', ').") }

    $Report.prevhostAtEnd = [ArcForgePreviewPane]::ProcessInfo($first.ProcessId, 'arcforge_preview')
    $Report.lowFolderAtEnd = Get-LowFolder
    $Report.userSessionsAtEnd = Get-UserSessions
    $Report.userSessionsUnchanged = (($Report.userSessionsAtEnd -join '|') -eq ($Report.userSessionsBefore -join '|'))
    $Report.crashEvents = @(Get-WinEvent -FilterHashtable @{ LogName = 'Application'; StartTime = $Started } -ErrorAction SilentlyContinue |
        Where-Object { $_.ProviderName -in 'Application Error', 'Windows Error Reporting' -and $_.Message -match 'prevhost|arcforge' } |
        ForEach-Object { "$($_.TimeCreated.ToString('o')) $($_.ProviderName) $($_.Id): $($_.Message -replace '\s+', ' ')" })
    $Report.status = 'captured'
} catch {
    $Report.errors.Add("$($_.Exception.GetType().FullName): $($_.Exception.Message) at $($_.InvocationInfo.PositionMessage)")
    if ($Frame) {
        try { $Report.frameDescendantsAtFailure = @([ArcForgePreviewPane]::Descendants($Frame)) } catch { }
        $null = Save-Capture 'failure'
    }
    $Report.visibleWindowsAtFailure = @([ArcForgePreviewPane]::VisibleTopWindows())
} finally {
    try { if ($Explorer) { $Explorer.Quit() } } catch { }
    if ($ExtensionsChanged) {
        try {
            $null = [ArcForgePreviewPane]::ShowExtensions([bool]$Report.extensionsShownBefore)
            if ($null -eq $Report.hideFileExtBefore) { Remove-ItemProperty -LiteralPath $Advanced -Name 'HideFileExt' -ErrorAction SilentlyContinue }
            else { Set-ItemProperty -LiteralPath $Advanced -Name 'HideFileExt' -Type DWord -Value $Report.hideFileExtBefore }
        } catch { $Report.errors.Add("Restoring the file name extension setting failed: $($_.Exception.Message)") }
    }
    Start-Sleep -Seconds 1
    if ($DetailsChanged) {
        # After the window closed, which saves its own pane state.
        try {
            if ($null -eq $Report.detailsContainerBefore) { Remove-ItemProperty -LiteralPath $DetailsKey -Name 'DetailsContainer' -ErrorAction SilentlyContinue }
            else { Set-ItemProperty -LiteralPath $DetailsKey -Name 'DetailsContainer' -Type Binary -Value ([byte[]]$Report.detailsContainerBefore) }
        } catch { $Report.errors.Add("Restoring the preview pane setting failed: $($_.Exception.Message)") }
    }
    # A second check on the same machine writes the archives again.
    if ($FixturesWritten) {
        $deadline = (Get-Date).AddSeconds(10)
        while ((Test-Path -LiteralPath $Folder) -and (Get-Date) -lt $deadline) {
            try { Remove-Item -LiteralPath $Folder -Recurse -Force -ErrorAction Stop } catch { Start-Sleep -Milliseconds 250 }
        }
        if (Test-Path -LiteralPath $Folder) { $Report.errors.Add("The folder of the archives could not be removed: $Folder") }
    }
    if ($Registered) {
        try {
            $Report.regsvr32.unregister = Invoke-Regsvr32 @('/u', '/s')
            $Report.registry.unregistered = Get-Registration
            $Report.regsvr32.unregisterAgain = Invoke-Regsvr32 @('/u', '/s')
            $Report.registry.unregisteredAgain = Get-Registration
            $left = $Report.registry.unregisteredAgain
            if ($Report.regsvr32.unregister -ne 0 -or $Report.regsvr32.unregisterAgain -ne 0 -or
                $left.class -or $left.previewHandlersValue -or $left.associations.Count -gt 0) {
                $Report.errors.Add('Unregistering left ArcForge registry values or failed.')
                $Report.status = 'failed'
            }
        } catch {
            $Report.errors.Add("Unregistering failed: $($_.Exception.Message)")
            $Report.status = 'failed'
        }
    }
    if ($Report.errors.Count -gt 0 -and $Report.status -eq 'captured') { $Report.status = 'failed' }
    Save-Report
}
if ($Report.status -ne 'captured') { throw "The preview handler check $($Report.status). See $ReportPath." }
