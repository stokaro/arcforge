# Install, upgrade, roll back and remove the ArcForge MSI, and record what
# Windows did at each step (#59). `cargo xtask verify-msi` runs it on a
# disposable Windows machine: it installs and removes software, adds a local
# account, and changes the current user's file associations and PATH. The
# registry keys it changes itself are saved first, and ArcForge's own
# per-user state is set aside; both are put back at the end, also after a
# failure.
param(
    [Parameter(Mandatory)][string]$Msi,
    [Parameter(Mandatory)][string]$OlderMsi,
    [Parameter(Mandatory)][string]$FailingMsi,
    # The unpacked development bundle the MSI was built from.
    [Parameter(Mandatory)][string]$Bundle,
    [Parameter(Mandatory)][string]$Output,
    # A software OpenGL driver to place beside the installed application for
    # the window checks, for a machine without OpenGL 2.0 such as a hosted
    # runner. Without it the window checks use the machine's own driver.
    [string]$OpenGl,
    # No interactive desktop, as in a Windows container: skip the window checks.
    [switch]$NoDesktop
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
# A self-hosted runner is somebody's machine: only a GitHub-hosted one, or a
# throwaway container or virtual machine that says so, is disposable.
$hosted = $env:GITHUB_ACTIONS -eq 'true' -and $env:RUNNER_ENVIRONMENT -eq 'github-hosted'
if (-not $IsWindows -or -not ($hosted -or $env:ARCFORGE_MSI_DISPOSABLE -eq '1')) {
    throw 'The MSI lifecycle check changes the machine; run it on a GitHub-hosted runner, or set ARCFORGE_MSI_DISPOSABLE=1 in a throwaway container or virtual machine.'
}
foreach ($path in @($Msi, $OlderMsi, $FailingMsi, $Bundle, $Output)) {
    if (-not [IO.Path]::IsPathFullyQualified($path)) { throw "Pass absolute paths: $path" }
}
if (Test-Path -LiteralPath $Output) { throw 'The output directory must be new.' }
New-Item -ItemType Directory -Path $Output | Out-Null
$Logs = New-Item -ItemType Directory -Path (Join-Path $Output 'logs')

# The keys this script changes itself, exported before its first change;
# null for a key that did not exist. The package's own registry values are
# not among them: the checks require the installer to remove those.
$Saved = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) "arcforge-msi-saved-$([guid]::NewGuid().ToString('N'))")
$RecoveryRoot = Join-Path ([IO.Path]::GetTempPath()) 'arcforge-sessions'
$SavedRecovery = $null
$Settings = Join-Path $env:APPDATA 'ArcForge\settings.json'
$SettingsFolderExisted = Test-Path -LiteralPath (Split-Path $Settings)
$SavedSettings = $null
$SavedKeys = [ordered]@{
    'HKCU\Software\Classes\.zip' = $null
    'HKCU\Software\Classes\.lz' = $null
    'HKCU\Software\Classes\ArcForgeProbe.Competitor' = $null
    'HKCU\Software\Classes\Applications\arcforge.exe' = $null
    'HKLM\Software\Policies\Microsoft\Windows\Installer' = $null
}
# ArcForge's own per-user state, which an earlier ArcForge on this machine,
# such as CI's development build, may have left: its recovery folder and
# its settings. Sessions or spools in the recovery folder make ArcForge open
# with its recovery alert, which holds the window open, so the run starts
# without them. The upgrade check writes a marker into the settings.
try {
    $index = 0
    foreach ($key in @($SavedKeys.Keys)) {
        $index++
        if (Test-Path -LiteralPath "Registry::$key") {
            $file = Join-Path $Saved "$index.reg"
            $exported = & reg.exe export $key $file /y 2>&1
            if ($LASTEXITCODE -ne 0) { throw "Could not save $key before the run: $exported" }
            $SavedKeys[$key] = $file
        }
    }
    if (Test-Path -LiteralPath $RecoveryRoot) {
        Move-Item -LiteralPath $RecoveryRoot -Destination (Join-Path $Saved 'arcforge-sessions')
        $SavedRecovery = Join-Path $Saved 'arcforge-sessions'
    }
    if (Test-Path -LiteralPath $Settings) {
        Move-Item -LiteralPath $Settings -Destination (Join-Path $Saved 'settings.json')
        $SavedSettings = Join-Path $Saved 'settings.json'
    }
} catch {
    # Nothing has changed yet: put the recovery folder back and remove the
    # saved copies, unless the recovery folder is still among them.
    $message = $_.Exception.Message
    if ($SavedRecovery) {
        try { Move-Item -LiteralPath $SavedRecovery -Destination $RecoveryRoot } catch { }
    }
    if ($SavedRecovery -and (Test-Path -LiteralPath $SavedRecovery)) {
        throw "Could not set ArcForge's state aside ($message), nor put its recovery folder back; it is in $Saved."
    }
    Remove-Item -LiteralPath $Saved -Recurse -Force -ErrorAction SilentlyContinue
    throw "Could not set ArcForge's state aside; is an ArcForge still running? $message"
}
# Put every saved key and ArcForge's state back. Returns what could not be.
function Restore-SavedState {
    $problems = @()
    foreach ($key in $SavedKeys.Keys) {
        if (Test-Path -LiteralPath "Registry::$key") {
            $deleted = & reg.exe delete $key /f 2>&1
            if ($LASTEXITCODE -ne 0) { $problems += "could not delete $key ($deleted)"; continue }
        }
        if ($SavedKeys[$key]) {
            $imported = & reg.exe import $SavedKeys[$key] 2>&1
            if ($LASTEXITCODE -ne 0) { $problems += "could not restore $key ($imported)" }
        }
    }
    if ($SavedSettings) {
        if (-not (Test-Path -LiteralPath (Split-Path $Settings))) { New-Item -ItemType Directory -Path (Split-Path $Settings) | Out-Null }
        Copy-Item -LiteralPath $SavedSettings -Destination $Settings -Force
    } elseif (-not $SettingsFolderExisted) {
        # The run's ArcForge created the folder; nothing in it is the user's.
        if (Test-Path -LiteralPath (Split-Path $Settings)) { Remove-Item -LiteralPath (Split-Path $Settings) -Recurse -Force }
    } elseif (Test-Path -LiteralPath $Settings) {
        Remove-Item -LiteralPath $Settings
    }
    # The run's recovery folder holds only what the run's ArcForge left.
    try {
        if (Test-Path -LiteralPath $RecoveryRoot) { Remove-Item -LiteralPath $RecoveryRoot -Recurse -Force }
        if ($SavedRecovery -and (Test-Path -LiteralPath $SavedRecovery)) {
            Move-Item -LiteralPath $SavedRecovery -Destination $RecoveryRoot
        }
    } catch { $problems += "could not restore $RecoveryRoot ($($_.Exception.Message))" }
    $problems
}

# The shell's association queries. A process caches its Open with lists,
# so the lists are read in a new process too, as a program started after
# the installation would see them.
$ShellSource = @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;

[ComImport, Guid("F04061AC-1659-4a3f-A954-775AA57FC083"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IAssocHandler {
    [PreserveSig] int GetName([MarshalAs(UnmanagedType.LPWStr)] out string name);
    [PreserveSig] int GetUIName([MarshalAs(UnmanagedType.LPWStr)] out string name);
    [PreserveSig] int GetIconLocation([MarshalAs(UnmanagedType.LPWStr)] out string path, out int index);
    [PreserveSig] int IsRecommended();
}

[ComImport, Guid("973810ae-9599-4b88-9e4d-6ee98c9552da"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
interface IEnumAssocHandlers {
    [PreserveSig] int Next(uint count, [Out, MarshalAs(UnmanagedType.LPArray, SizeParamIndex = 0)] IAssocHandler[] handlers, out uint fetched);
}

public static class ArcForgeShell
{
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    static extern int SHAssocEnumHandlers(string extension, int filter, out IEnumAssocHandlers handlers);
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct FileInfo {
        public IntPtr Icon;
        public int Index;
        public uint Attributes;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string DisplayName;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 80)] public string TypeName;
    }
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr SHGetFileInfoW(string path, uint attributes, ref FileInfo info, uint size, uint flags);
    [DllImport("shlwapi.dll", CharSet = CharSet.Unicode)]
    static extern int AssocQueryStringW(int flags, int kind, string association, string extra, StringBuilder value, ref uint size);

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct ShellExecuteInfo {
        public uint Size;
        public uint Mask;
        public IntPtr Window;
        public string Verb;
        public string File;
        public string Parameters;
        public string Directory;
        public int Show;
        public IntPtr Instance;
        public IntPtr IdList;
        public string ClassName;
        public IntPtr ClassKey;
        public uint HotKey;
        public IntPtr IconOrMonitor;
        public IntPtr Process;
    }
    [DllImport("shell32.dll", EntryPoint = "ShellExecuteExW", CharSet = CharSet.Unicode, ExactSpelling = true, SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    static extern bool ShellExecuteEx(ref ShellExecuteInfo info);

    public static void OpenWithProgId(string file, string progId) {
        const uint UseClassName = 0x00000001;
        const uint WaitForDispatch = 0x00000100;
        const uint NoErrorDialog = 0x00000400;
        var info = new ShellExecuteInfo {
            Size = (uint)Marshal.SizeOf<ShellExecuteInfo>(),
            Mask = UseClassName | WaitForDispatch | NoErrorDialog,
            Verb = "open",
            File = file,
            ClassName = progId,
            Show = 1,
        };
        if (!ShellExecuteEx(ref info)) {
            throw new Win32Exception(Marshal.GetLastWin32Error(), "The shell could not open the ZIP with its registered ProgID.");
        }
    }

    // The Open with list Explorer shows: name and display name of each
    // recommended handler. Only reads; never calls MakeDefault.
    public static List<string[]> Handlers(string extension) {
        var result = new List<string[]>();
        if (SHAssocEnumHandlers(extension, 1, out IEnumAssocHandlers handlers) != 0 || handlers == null) return result;
        var one = new IAssocHandler[1];
        while (handlers.Next(1, one, out uint fetched) == 0 && fetched == 1) {
            one[0].GetName(out string name);
            one[0].GetUIName(out string display);
            result.Add(new[] { name ?? "", display ?? "" });
            Marshal.ReleaseComObject(one[0]);
        }
        Marshal.ReleaseComObject(handlers);
        return result;
    }

    // What Explorer's Type column shows for a file of this type, without
    // one: SHGFI_USEFILEATTRIBUTES and SHGFI_TYPENAME.
    public static string TypeName(string extension) {
        var info = new FileInfo();
        SHGetFileInfoW("archive" + extension, 0x80, ref info, (uint)Marshal.SizeOf(info), 0x410);
        return info.TypeName;
    }

    // ASSOCSTR_COMMAND = 1, ASSOCSTR_FRIENDLYAPPNAME = 4,
    // ASSOCSTR_DEFAULTICON = 15, ASSOCSTR_PROGID = 20.
    public static string Query(string extension, int kind) {
        uint size = 2048;
        var value = new StringBuilder((int)size);
        int result = AssocQueryStringW(0, kind, extension, kind == 1 ? "open" : null, value, ref size);
        return result == 0 ? value.ToString() : string.Format("<0x{0:x8}>", result);
    }

    public static string DefaultCommand(string extension) {
        uint size = 2048;
        var value = new StringBuilder((int)size);
        int result = AssocQueryStringW(0, 1, extension, null, value, ref size);
        return result == 0 ? value.ToString() : string.Format("<0x{0:x8}>", result);
    }
}
'@
Add-Type -TypeDefinition $ShellSource
Add-Type -AssemblyName System.Drawing.Common
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName WindowsBase
# The reference assemblies of this PowerShell, with the desktop ones in
# place of their facades, as check_windows_preview_handler.ps1 compiles.
$framework = @(
    [System.Windows.Automation.AutomationElement].Assembly.Location,
    [System.Windows.Automation.ControlType].Assembly.Location,
    [System.Windows.Rect].Assembly.Location,
    [Drawing.Bitmap].Assembly.Location
) + @(Get-ChildItem -LiteralPath ([IO.Path]::GetDirectoryName([Drawing.Bitmap].Assembly.Location)) `
    -Filter 'System.Private.Windows.*.dll' | ForEach-Object { $_.FullName })
$names = @($framework | ForEach-Object { [IO.Path]::GetFileName($_) })
$references = @(Get-ChildItem -LiteralPath (Join-Path $PSHOME 'ref') -Filter '*.dll' |
    Where-Object { $names -notcontains $_.Name } | ForEach-Object { $_.FullName }) + $framework
Add-Type -ReferencedAssemblies @($references | Sort-Object -Unique) -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Automation;

public static class ArcForgeMsi
{
    [DllImport("msi.dll", CharSet = CharSet.Unicode)]
    static extern uint MsiOpenDatabaseW(string path, IntPtr persist, out IntPtr database);
    [DllImport("msi.dll", CharSet = CharSet.Unicode)]
    static extern uint MsiDatabaseOpenViewW(IntPtr database, string query, out IntPtr view);
    [DllImport("msi.dll")] static extern uint MsiViewExecute(IntPtr view, IntPtr record);
    [DllImport("msi.dll")] static extern uint MsiViewFetch(IntPtr view, out IntPtr record);
    [DllImport("msi.dll")] static extern uint MsiRecordGetFieldCount(IntPtr record);
    [DllImport("msi.dll")] static extern int MsiRecordIsNull(IntPtr record, uint field);
    [DllImport("msi.dll", CharSet = CharSet.Unicode)]
    static extern uint MsiRecordGetStringW(IntPtr record, uint field, StringBuilder value, ref uint size);
    [DllImport("msi.dll")] static extern uint MsiCloseHandle(IntPtr handle);
    [DllImport("msi.dll", CharSet = CharSet.Unicode)]
    static extern uint MsiGetSummaryInformationW(IntPtr database, string path, uint updates, out IntPtr summary);
    [DllImport("msi.dll", CharSet = CharSet.Unicode)]
    static extern uint MsiSummaryInfoGetPropertyW(IntPtr summary, uint property, out uint type, out int integer,
        IntPtr fileTime, StringBuilder value, ref uint size);
    [DllImport("msi.dll", CharSet = CharSet.Unicode)]
    static extern uint MsiEnumRelatedProductsW(string upgradeCode, uint reserved, uint index, StringBuilder product);
    [DllImport("msi.dll", CharSet = CharSet.Unicode)]
    static extern uint MsiGetProductInfoW(string product, string property, StringBuilder value, ref uint size);

    static void Check(uint result, string name) {
        if (result != 0) throw new Win32Exception((int)result, name);
    }

    static string Field(IntPtr record, uint field) {
        if (MsiRecordIsNull(record, field) != 0) return null;
        uint size = 0;
        var empty = new StringBuilder(1);
        MsiRecordGetStringW(record, field, empty, ref size);
        size++;
        var value = new StringBuilder((int)size);
        Check(MsiRecordGetStringW(record, field, value, ref size), "MsiRecordGetString");
        return value.ToString();
    }

    // Rows of a read-only query. Ask _Tables first for an optional table.
    public static List<string[]> Query(string path, string sql) {
        var rows = new List<string[]>();
        Check(MsiOpenDatabaseW(path, IntPtr.Zero, out IntPtr database), "MsiOpenDatabase");
        try {
            Check(MsiDatabaseOpenViewW(database, sql, out IntPtr view), "MsiDatabaseOpenView: " + sql);
            try {
                Check(MsiViewExecute(view, IntPtr.Zero), "MsiViewExecute");
                while (MsiViewFetch(view, out IntPtr record) == 0) {
                    try {
                        uint count = MsiRecordGetFieldCount(record);
                        var row = new string[count];
                        for (uint i = 1; i <= count; i++) row[i - 1] = Field(record, i);
                        rows.Add(row);
                    } finally { MsiCloseHandle(record); }
                }
            } finally { MsiCloseHandle(view); }
        } finally { MsiCloseHandle(database); }
        return rows;
    }

    public static string Summary(string path, uint property) {
        Check(MsiGetSummaryInformationW(IntPtr.Zero, path, 0, out IntPtr summary), "MsiGetSummaryInformation");
        try {
            uint size = 512;
            var value = new StringBuilder((int)size);
            Check(MsiSummaryInfoGetPropertyW(summary, property, out uint type, out int integer, IntPtr.Zero, value, ref size),
                "MsiSummaryInfoGetProperty");
            return type == 3 ? integer.ToString() : value.ToString();
        } finally { MsiCloseHandle(summary); }
    }

    public static List<string> Related(string upgradeCode) {
        var products = new List<string>();
        for (uint index = 0; ; index++) {
            var product = new StringBuilder(39);
            uint result = MsiEnumRelatedProductsW(upgradeCode, 0, index, product);
            if (result == 259) break;
            Check(result, "MsiEnumRelatedProducts");
            products.Add(product.ToString());
        }
        return products;
    }

    public static string Info(string product, string property) {
        uint size = 1024;
        var value = new StringBuilder((int)size);
        uint result = MsiGetProductInfoW(product, property, value, ref size);
        return result == 0 ? value.ToString() : null;
    }
}

public static class ArcForgeWindows
{
    delegate bool EnumProc(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc callback, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr window, StringBuilder name, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr window, StringBuilder text, int size);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);
    [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr window, uint relationship);
    [StructLayout(LayoutKind.Sequential)] struct Rect { public int Left, Top, Right, Bottom; }

    // Visible top-level windows: handle, process ID, class and title.
    public static List<object[]> List() {
        var windows = new List<object[]>();
        EnumWindows((window, data) => {
            if (!IsWindowVisible(window)) return true;
            GetWindowThreadProcessId(window, out uint process);
            var name = new StringBuilder(256);
            GetClassNameW(window, name, name.Capacity);
            var title = new StringBuilder(512);
            GetWindowTextW(window, title, title.Capacity);
            windows.Add(new object[] { window, (int)process, name.ToString(), title.ToString() });
            return true;
        }, IntPtr.Zero);
        return windows;
    }

    // The texts UI Automation reads from a window, such as a task dialog's.
    public static List<string> Texts(IntPtr window) => Texts(window, null);

    public static List<string> Texts(IntPtr window, string exactName) {
        var texts = new List<string>();
        var root = AutomationElement.FromHandle(window);
        // Ask for each name with its element. A status update can replace
        // a row between FindAll and a separate cross-process Current.Name.
        var request = new CacheRequest {
            AutomationElementMode = AutomationElementMode.None,
            TreeFilter = Automation.RawViewCondition,
            TreeScope = TreeScope.Element
        };
        request.Add(AutomationElement.NameProperty);
        using (request.Activate()) {
            // The archive window has a live outline. For Test we only
            // need its status, not a snapshot of every row as it changes.
            if (!string.IsNullOrEmpty(exactName)) {
                var wanted = new PropertyCondition(AutomationElement.NameProperty, exactName);
                var status = root.FindFirst(TreeScope.Subtree, wanted);
                if (status != null) texts.Add(status.Cached.Name);
                return texts;
            }
            foreach (AutomationElement element in root.FindAll(TreeScope.Subtree, Condition.TrueCondition)) {
                string name = element.Cached.Name;
                if (!string.IsNullOrEmpty(name)) texts.Add(name);
            }
        }
        return texts;
    }

    // The window as DWM composes it, through PrintWindow with
    // PW_RENDERFULLCONTENT: it works off the foreground.
    public static string Capture(IntPtr window, string path) {
        if (!GetWindowRect(window, out Rect rect)) throw new Win32Exception(Marshal.GetLastWin32Error(), "GetWindowRect");
        int width = rect.Right - rect.Left, height = rect.Bottom - rect.Top;
        if (width <= 0 || height <= 0) throw new InvalidOperationException("The window has no area.");
        using (var bitmap = new Bitmap(width, height, PixelFormat.Format32bppArgb)) {
            using (var graphics = Graphics.FromImage(bitmap)) {
                IntPtr dc = graphics.GetHdc();
                try { if (!PrintWindow(window, dc, 2)) throw new InvalidOperationException("PrintWindow failed."); }
                finally { graphics.ReleaseHdc(dc); }
            }
            bitmap.Save(path, ImageFormat.Png);
        }
        return string.Format("{0}x{1}", width, height);
    }

    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
    [DllImport("user32.dll")] static extern bool SystemParametersInfoW(uint action, uint parameter, out Rect area, uint update);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, int attribute, out Rect value, int size);

    // Move the window into the work area and shrink it to fit there, so a
    // small CI display does not clip it.
    public static string Fit(IntPtr window) {
        if (!SystemParametersInfoW(0x0030, 0, out Rect area, 0)) throw new Win32Exception(Marshal.GetLastWin32Error(), "SPI_GETWORKAREA");
        if (!GetWindowRect(window, out Rect rect)) throw new Win32Exception(Marshal.GetLastWin32Error(), "GetWindowRect");
        int width = Math.Min(rect.Right - rect.Left, area.Right - area.Left);
        int height = Math.Min(rect.Bottom - rect.Top, area.Bottom - area.Top);
        // SWP_NOZORDER | SWP_NOACTIVATE
        if (!SetWindowPos(window, IntPtr.Zero, area.Left, area.Top, width, height, 0x0014)) throw new Win32Exception(Marshal.GetLastWin32Error(), "SetWindowPos");
        return string.Format("{0}x{1}", width, height);
    }

    // DWMWA_EXTENDED_FRAME_BOUNDS: the frame without its invisible borders.
    static Rect Frame(IntPtr window) {
        int result = DwmGetWindowAttribute(window, 9, out Rect rect, Marshal.SizeOf(typeof(Rect)));
        if (result != 0) throw new Win32Exception(result, "DwmGetWindowAttribute");
        return rect;
    }

    public static long Area(IntPtr window) {
        try { Rect rect = Frame(window); return (long)(rect.Right - rect.Left) * (rect.Bottom - rect.Top); }
        catch (Win32Exception) { return 0; }
    }

    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);

    // The screen under a window's visible frame, for windows PrintWindow
    // cannot draw; the window must be on top. IntPtr.Zero: the whole
    // primary display.
    public static string CaptureScreen(IntPtr window, string path) {
        Rect rect = window == IntPtr.Zero
            ? new Rect { Left = 0, Top = 0, Right = GetSystemMetrics(0), Bottom = GetSystemMetrics(1) }
            : Frame(window);
        int width = rect.Right - rect.Left, height = rect.Bottom - rect.Top;
        if (width <= 0 || height <= 0) throw new InvalidOperationException("The window has no area.");
        using (var bitmap = new Bitmap(width, height, PixelFormat.Format32bppArgb)) {
            using (var graphics = Graphics.FromImage(bitmap)) graphics.CopyFromScreen(rect.Left, rect.Top, 0, 0, new Size(width, height));
            bitmap.Save(path, ImageFormat.Png);
        }
        return string.Format("{0}x{1}", width, height);
    }

    // The screen under a rectangle, for a window known only to UI Automation.
    public static string CaptureArea(int left, int top, int width, int height, string path) {
        if (width <= 0 || height <= 0) throw new InvalidOperationException("The window has no area.");
        using (var bitmap = new Bitmap(width, height, PixelFormat.Format32bppArgb)) {
            using (var graphics = Graphics.FromImage(bitmap)) graphics.CopyFromScreen(left, top, 0, 0, new Size(width, height));
            bitmap.Save(path, ImageFormat.Png);
        }
        return string.Format("{0}x{1}", width, height);
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string className, string title);

    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EnumProc callback, IntPtr data);

    // Every name in the raw UI Automation tree under an element.
    static void Walk(AutomationElement element, List<string> texts, int depth) {
        if (element == null || depth > 40 || texts.Count > 2000) return;
        try {
            string name = element.Current.Name;
            if (!string.IsNullOrEmpty(name)) texts.Add(name);
        } catch (ElementNotAvailableException) { return; }
        AutomationElement child = null;
        try { child = TreeWalker.RawViewWalker.GetFirstChild(element); } catch (ElementNotAvailableException) { }
        while (child != null) {
            Walk(child, texts, depth + 1);
            try { child = TreeWalker.RawViewWalker.GetNextSibling(child); } catch (ElementNotAvailableException) { child = null; }
        }
    }

    static List<string> TextsOf(AutomationElement root) {
        var texts = new List<string>();
        Walk(root, texts, 0);
        return texts;
    }

    // The texts of a window and of each child window, such as the XAML
    // island of the Windows 11 Open with dialog, which has its own UI
    // Automation provider; and the child windows' classes.
    static List<string> TextsOfWindow(IntPtr window, List<string> classes) {
        var handles = new List<IntPtr> { window };
        EnumChildWindows(window, (child, data) => { handles.Add(child); return true; }, IntPtr.Zero);
        var texts = new List<string>();
        foreach (IntPtr handle in handles) {
            if (handle != window) {
                var name = new StringBuilder(256);
                GetClassNameW(handle, name, name.Capacity);
                classes.Add(name.ToString());
            }
            try { Walk(AutomationElement.FromHandle(handle), texts, 0); }
            catch (ElementNotAvailableException) { }
            catch (ArgumentException) { }
        }
        return texts;
    }

    // The largest visible top-level window of one of the processes, with
    // its texts: handle (zero when only UI Automation knows it), process,
    // class, title, how it was found, left, top, width, height, texts and
    // the classes of its child windows.
    // FindWindowEx walks every top-level window, also those EnumWindows
    // leaves out, such as the Windows 11 Open with dialog; UI Automation
    // is the last resort.
    public static object[] FindDialog(int[] processes) {
        object[] best = null;
        long bestArea = 40000;
        IntPtr window = IntPtr.Zero;
        while ((window = FindWindowExW(IntPtr.Zero, window, null, null)) != IntPtr.Zero) {
            if (!IsWindowVisible(window)) continue;
            GetWindowThreadProcessId(window, out uint process);
            if (Array.IndexOf(processes, (int)process) < 0) continue;
            long area = Area(window);
            if (area <= bestArea) continue;
            Rect rect = Frame(window);
            var name = new StringBuilder(256);
            GetClassNameW(window, name, name.Capacity);
            var title = new StringBuilder(512);
            GetWindowTextW(window, title, title.Capacity);
            var classes = new List<string>();
            List<string> texts = TextsOfWindow(window, classes);
            best = new object[] { window, (int)process, name.ToString(), title.ToString(), "FindWindowEx",
                rect.Left, rect.Top, rect.Right - rect.Left, rect.Bottom - rect.Top, texts, classes };
            bestArea = area;
        }
        if (best != null) return best;
        foreach (AutomationElement element in AutomationElement.RootElement.FindAll(TreeScope.Children, Condition.TrueCondition)) {
            try {
                if (Array.IndexOf(processes, element.Current.ProcessId) < 0) continue;
                System.Windows.Rect bounds = element.Current.BoundingRectangle;
                if (bounds.IsEmpty || bounds.Width * bounds.Height <= bestArea) continue;
                best = new object[] { new IntPtr(element.Current.NativeWindowHandle), element.Current.ProcessId, element.Current.ClassName,
                    element.Current.Name, "UI Automation", (int)bounds.Left, (int)bounds.Top, (int)bounds.Width, (int)bounds.Height,
                    TextsOf(element), new List<string>() };
                bestArea = (long)(bounds.Width * bounds.Height);
            } catch (ElementNotAvailableException) { }
        }
        return best;
    }

    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] static extern bool AllowSetForegroundWindow(uint process);
    [DllImport("dwmapi.dll", EntryPoint = "DwmGetWindowAttribute")] static extern int DwmGetCloaked(IntPtr window, int attribute, out int value, int size);

    // Every top-level window of the processes, shown or not, for the report
    // when no dialog is found.
    public static List<string> Describe(int[] processes) {
        var found = new List<string>();
        EnumWindows((window, data) => {
            GetWindowThreadProcessId(window, out uint process);
            if (Array.IndexOf(processes, (int)process) < 0) return true;
            var name = new StringBuilder(256);
            GetClassNameW(window, name, name.Capacity);
            var title = new StringBuilder(512);
            GetWindowTextW(window, title, title.Capacity);
            // DWMWA_CLOAKED: nonzero while the shell keeps the window hidden.
            int cloaked = 0;
            DwmGetCloaked(window, 14, out cloaked, sizeof(int));
            GetWindowRect(window, out Rect rect);
            found.Add(string.Format("0x{0:X} process {1} {2} '{3}' visible={4} minimized={5} cloaked={6} {7}x{8}",
                (long)window, process, name, title, IsWindowVisible(window), IsIconic(window), cloaked,
                rect.Right - rect.Left, rect.Bottom - rect.Top));
            return true;
        }, IntPtr.Zero);
        return found;
    }

    // Let the next window any process opens take the foreground. Windows
    // gives it only to a process that may set it, such as the one that had
    // the last input; pressing Alt releases the lock on it. Returns whether
    // this process could pass the right on.
    public static bool UnlockForeground() {
        keybd_event(0x12, 0, 0, UIntPtr.Zero);  // VK_MENU down
        keybd_event(0x12, 0, 2, UIntPtr.Zero);  // KEYEVENTF_KEYUP
        return AllowSetForegroundWindow(0xFFFFFFFF);  // ASFW_ANY
    }

    public static void Close(IntPtr window) { PostMessageW(window, 0x0010, IntPtr.Zero, IntPtr.Zero); }
    public static IntPtr Owner(IntPtr window) { return GetWindow(window, 4); }

    [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr window);

    public static IntPtr Button(IntPtr window, string label) {
        var control = FindWindowExW(window, IntPtr.Zero, "Button", label);
        return IsWindowVisible(control) && IsWindowEnabled(control) ? control : IntPtr.Zero;
    }

    public static bool Checked(IntPtr button) {
        return SendMessageW(button, 0x00F0, IntPtr.Zero, IntPtr.Zero).ToInt32() == 1;
    }

    public static void ClickButton(IntPtr button) {
        if (button == IntPtr.Zero || !PostMessageW(button, 0x00F5, IntPtr.Zero, IntPtr.Zero))
            throw new InvalidOperationException("Cannot press the installer button.");
    }

    public static bool HasVisibleChild(IntPtr window, string className) {
        IntPtr child = FindWindowExW(window, IntPtr.Zero, className, null);
        return child != IntPtr.Zero && IsWindowVisible(child);
    }

    // WM_QUERYENDSESSION for a logoff (ENDSESSION_LOGOFF): 1 lets it go on.
    public static long QueryLogoff(IntPtr window) {
        return SendMessageW(window, 0x0011, IntPtr.Zero, new IntPtr(0x80000000L)).ToInt64();
    }

    // TDM_CLICK_BUTTON with IDCANCEL: the task dialog's Close button.
    public static void ClickCancel(IntPtr dialog) { SendMessageW(dialog, 0x0400 + 102, (IntPtr)2, IntPtr.Zero); }
}
'@

$Report = [ordered]@{
    schema_version = 1
    started = (Get-Date).ToUniversalTime().ToString('o')
    os = $null
    msi = [ordered]@{}
    checks = [System.Collections.Generic.List[object]]::new()
    inventory = @()
    screenshots = [System.Collections.Generic.List[object]]::new()
    notes = [System.Collections.Generic.List[string]]::new()
}
$ReportPath = Join-Path $Output 'msi-lifecycle.json'
function Save-Report {
    $Report.finished = (Get-Date).ToUniversalTime().ToString('o')
    $Report | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $ReportPath -Encoding utf8
}
function Note([string]$Text) { $Report.notes.Add($Text); Write-Host $Text }

# Run one named check. A failure records its message, removes whatever
# ArcForge it left installed so that the next checks start clean, and fails
# the run at the end.
$script:Failed = $false
# A failed check removes the installation, so later checks start clean;
# -KeepInstalled marks a check that only uses it.
function Invoke-Check([string]$Name, [scriptblock]$Body, [switch]$KeepInstalled) {
    Write-Host "== $Name"
    $entry = [ordered]@{ name = $Name; status = 'passed'; details = [ordered]@{} }
    try {
        $result = & $Body
        if ($result -is [System.Collections.IDictionary]) { $entry.details = $result }
        if ($entry.details.Contains('skipped')) { $entry.status = 'skipped' }
    } catch {
        $entry.status = 'failed'
        $entry.details.error = $_.Exception.Message
        $entry.details.at = $_.InvocationInfo.PositionMessage
        $script:Failed = $true
        Write-Host "FAILED: $($_.Exception.Message)"
        Get-Process -Name arcforge -ErrorAction SilentlyContinue | ForEach-Object { $_.Kill(); $_.WaitForExit(10000) | Out-Null }
        if (-not $KeepInstalled) {
            # The test's OpenGL library is not the package's; it would keep the folder.
            try { Remove-OpenGl $UserPrograms } catch { Write-Host "cleanup: $($_.Exception.Message)" }
            foreach ($code in @(if ($UpgradeCode) { [ArcForgeMsi]::Related($UpgradeCode) })) {
                $entry.details.cleanup = Invoke-Msiexec "/x $code" 'cleanup-after-failure'
            }
        }
    }
    $Report.checks.Add($entry)
    Save-Report
}
# PowerShell truth: $null, '', 0 and an empty array are false.
function Assert($Condition, [string]$Message) { if (-not $Condition) { throw $Message } }

# ---------------------------------------------------------------- the package
function Get-Property([string]$Path, [string]$Name) {
    ([ArcForgeMsi]::Query($Path, "SELECT ``Value`` FROM ``Property`` WHERE ``Property`` = '$Name'"))[0][0]
}
$UpgradeCode = Get-Property $Msi 'UpgradeCode'
$Version = Get-Property $Msi 'ProductVersion'
$OlderVersion = Get-Property $OlderMsi 'ProductVersion'
# The Explorer preview handler (#98): its class and the key that names an
# extension's handler.
$PreviewClass = '{204aa67f-c8c6-40db-b501-418ea1aa8498}'
$PreviewKey = '{8895b1c6-b41f-4c1c-a562-0d564250836f}'
# Root -1 is HKMU: HKCU per user, HKLM per machine.
# Key, Name and Value are reserved words in MSI SQL. The key of a preview
# association ends in a property, which names another key while another
# program's handler holds the extension.
$Rows = [ArcForgeMsi]::Query($Msi, 'SELECT `Root`, `Key`, `Name`, `Value`, `Component_` FROM `Registry`')
foreach ($row in $Rows) { $row[1] = $row[1] -replace '\[ArcForgePreviewKey_\w+\]$', $PreviewKey }
$Optional = @('UserCommandLinePath', 'MachineCommandLinePath', 'DesktopShortcut')
# Names +, - and * without data only mark a key to create or delete.
$Owned = @($Rows | Where-Object {
    $_[0] -eq '-1' -and $Optional -notcontains $_[4] -and -not ($_[2] -in @('+', '-', '*') -and [string]::IsNullOrEmpty($_[3]))
})
$Extensions = @($Owned | Where-Object { $_[1] -match '^Software\\Classes\\(\.[^\\]+)\\OpenWithProgids$' } |
    ForEach-Object { $Matches[1] } | Sort-Object -Unique)
$ProgIds = @($Owned | Where-Object { $_[1] -match '^Software\\Classes\\(ArcForge\.[^\\]+)$' } |
    ForEach-Object { $Matches[1] } | Sort-Object -Unique)
$Previewed = @($Owned | Where-Object { $_[1] -match '^Software\\Classes\\SystemFileAssociations\\(\.[^\\]+)\\shellex\\' } |
    ForEach-Object { $Matches[1] } | Sort-Object -Unique)
# The rows of the ExplorerPreview feature, and the rest.
$PreviewRows = @($Owned | Where-Object { $_[4] -like 'ExplorerPreview*' })
# The preview components of the extensions another program previewed
# before the check; set once the handlers are read, below.
$OtherPreviewComponents = @()
$OtherRows = @($Owned | Where-Object { $_[4] -notlike 'ExplorerPreview*' })

$os = Get-CimInstance Win32_OperatingSystem
$Report.os = [ordered]@{
    caption = $os.Caption
    version = $os.Version
    build = $os.BuildNumber
    ubr = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').UBR
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    process_architecture = [Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture.ToString()
    user = [Security.Principal.WindowsIdentity]::GetCurrent().Name
    desktop = -not $NoDesktop
}
$Report.msi = [ordered]@{
    file = Split-Path -Leaf $Msi
    sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $Msi).Hash.ToLowerInvariant()
    product_version = $Version
    upgrade_code = $UpgradeCode
    template = [ArcForgeMsi]::Summary($Msi, 7)
    word_count = [ArcForgeMsi]::Summary($Msi, 15)
    extensions = $Extensions
    prog_ids = $ProgIds
}

function Get-Machine([string]$Path) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    $pe = [BitConverter]::ToInt32($bytes, 0x3c)
    $machine = switch ([BitConverter]::ToUInt16($bytes, $pe + 4)) { 0x8664 { 'x64' } 0xAA64 { 'ARM64' } default { 'other' } }
    [ordered]@{ machine = $machine; subsystem = [BitConverter]::ToUInt16($bytes, $pe + 24 + 68) }
}

# Every file below $Root, relative with forward slashes, with its hash.
function Get-Inventory([string]$Root, [string[]]$Skip = @()) {
    $base = (Resolve-Path -LiteralPath $Root).Path.TrimEnd('\') + '\'
    @(Get-ChildItem -LiteralPath $Root -Recurse -File -Force | ForEach-Object {
        $relative = $_.FullName.Substring($base.Length).Replace('\', '/')
        if ($Skip -notcontains $relative) {
            [ordered]@{ path = $relative; size = $_.Length; sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash.ToLowerInvariant() }
        }
    } | Sort-Object { $_.path })
}
$BundleInventory = Get-Inventory $Bundle @('DEVELOPMENT-BUNDLE.txt')

function Compare-Inventory($Actual, $Expected) {
    $a = ($Actual | ForEach-Object { "$($_.path) $($_.sha256)" }) -join "`n"
    $e = ($Expected | ForEach-Object { "$($_.path) $($_.sha256)" }) -join "`n"
    if ($a -ne $e) {
        $diff = Compare-Object @($a -split "`n") @($e -split "`n") | Select-Object -First 12 | ForEach-Object { "$($_.SideIndicator) $($_.InputObject)" }
        throw "Installed files differ from the bundle: $($diff -join '; ')"
    }
}

# ----------------------------------------------------------------- msiexec
$script:Step = 0
$Msiexec = Join-Path $env:SystemRoot 'System32\msiexec.exe'
# With -Capture, msiexec runs at the full UI level, as after double-clicking
# the MSI: its user interface sequence runs, and the progress window
# Windows Installer shows is captured along with its shortcut choices.
function Invoke-Msiexec([string]$Arguments, [string]$Name, [string]$Capture) {
    $script:Step++
    $log = Join-Path $Logs ('{0:d2}-{1}.log' -f $script:Step, $Name)
    $ui = '/qn'
    if ($Capture) { $ui = '/qf' }
    $command = "$Arguments $ui /l*v `"$log`""
    $process = Start-Process -FilePath $Msiexec -ArgumentList $command -PassThru
    $null = $process.Handle  # keeps the exit code readable
    if ($Capture) {
        try {
            $setup = Wait-Window $process.Id { $_[3] -eq 'ArcForge Setup' -and [ArcForgeWindows]::Button($_[0], '&Install') -ne [IntPtr]::Zero }
            Assert $setup 'Windows Installer did not offer shortcuts.'
            Assert ([ArcForgeWindows]::Checked([ArcForgeWindows]::Button($setup[0], 'Start &menu'))) 'Start menu should be selected.'
            $desktopButton = [ArcForgeWindows]::Button($setup[0], '&Desktop')
            Assert ($desktopButton -ne [IntPtr]::Zero -and -not [ArcForgeWindows]::Checked($desktopButton)) 'Desktop should be optional.'
            Save-Capture $setup[0] '00-shortcut-options' 'Default shortcut choices before any installation changes'
            [ArcForgeWindows]::ClickButton([ArcForgeWindows]::Button($setup[0], '&Install'))
            Save-InstallerProgress $process $Capture
            $done = Wait-Window $process.Id { $_[3] -eq 'ArcForge Setup' -and [ArcForgeWindows]::Button($_[0], 'Close') -ne [IntPtr]::Zero }
            Assert $done 'Setup did not reach its result dialog.'
            Assert ([ArcForgeWindows]::Button($done[0], 'Choose &file types…') -ne [IntPtr]::Zero) 'Setup did not offer to choose file types.'
            Save-Capture $done[0] '01b-setup-result' 'Windows Installer result after installing for the current user'
            [ArcForgeWindows]::ClickButton([ArcForgeWindows]::Button($done[0], 'Close'))
        } catch {
            # Never leave this client waiting for input during cleanup.
            if (-not $process.HasExited) {
                $null = $process.CloseMainWindow()
                if (-not $process.WaitForExit(3000)) {
                    $process.Kill()
                    $process.WaitForExit()
                }
            }
            throw
        }
    }
    # A full UI error waits for a click; nothing else takes this long.
    if (-not $process.WaitForExit(600000)) {
        $process.Kill()
        throw "msiexec $Arguments did not finish in 10 minutes."
    }
    Write-Host "msiexec $command -> $($process.ExitCode)"
    [ordered]@{ arguments = $Arguments; exit_code = $process.ExitCode; log = "logs/$(Split-Path -Leaf $log)" }
}
# Run msiexec as another account with an interactive logon, as a user who
# double-clicks the MSI. Windows Installer refuses a standard account's
# batch logon (a scheduled task) with 0x80070005, and the process needs the
# caller's window station, which only an interactive desktop has.
function Invoke-MsiexecAs([string]$Arguments, [string]$Name, [pscredential]$Credential, [string]$Shared) {
    $script:Step++
    $leaf = '{0:d2}-{1}.log' -f $script:Step, $Name
    $log = Join-Path $Shared $leaf
    $process = Start-Process -FilePath $Msiexec -ArgumentList "$Arguments /qn /l*v `"$log`"" -Credential $Credential `
        -LoadUserProfile -WorkingDirectory $env:SystemRoot -Wait -PassThru
    if (Test-Path -LiteralPath $log) { Move-Item -LiteralPath $log -Destination (Join-Path $Logs $leaf) }
    Write-Host "msiexec as $($Credential.UserName) $Arguments -> $($process.ExitCode)"
    [ordered]@{ arguments = $Arguments; user = 'standard'; exit_code = $process.ExitCode; log = "logs/$leaf" }
}
function Get-Installed {
    @([ArcForgeMsi]::Related($UpgradeCode) | ForEach-Object {
        [ordered]@{
            product_code = $_
            version = [ArcForgeMsi]::Info($_, 'VersionString')
            # 0 per user, 1 per machine
            assignment = [ArcForgeMsi]::Info($_, 'AssignmentType')
            location = [ArcForgeMsi]::Info($_, 'InstallLocation')
        }
    })
}
function Get-Single {
    $installed = @(Get-Installed)
    Assert ($installed.Count -eq 1) "Expected one installed ArcForge, found $($installed.Count)."
    $installed[0]
}
function Assert-NotInstalled { Assert (@(Get-Installed).Count -eq 0) 'ArcForge is still installed.' }

# --------------------------------------------------------------- registry
$Hives = @{ user = 'HKCU:'; machine = 'HKLM:' }
# Registration checks examine both hives before and after each MSI operation.
# Open the key for this read only. A missing key has no values.
function Open-RegistrationKey([string]$Key) {
    if ($Key.StartsWith('HKCU:\')) { return [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($Key.Substring(6)) }
    if ($Key.StartsWith('HKLM:\')) { return [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($Key.Substring(6)) }
    throw "Unknown registration root: $Key"
}
function Get-Value([string]$Key, [string]$Name) {
    $item = Open-RegistrationKey $Key
    if ($null -eq $item) { return $null }
    try { $item.GetValue($Name, $null, 'DoNotExpandEnvironmentNames') }
    finally { $item.Dispose() }
}
function Get-ValueNames([string]$Key) {
    $item = Open-RegistrationKey $Key
    if ($null -eq $item) { return @() }
    try { @($item.GetValueNames() | Sort-Object) }
    finally { $item.Dispose() }
}

# What decides how each extension opens, and what Open with lists. The
# values the user or another program set never change: the class defaults,
# the user's choice (UserChoice) and the other OpenWithProgids entries.
# Explorer keeps its own lists under FileExts (OpenWithProgids,
# OpenWithList) as a cache of what it has seen; they are recorded but are
# not the installer's.
$Registered = @('user_default', 'machine_default', 'user_open_with_progids', 'machine_open_with_progids',
    'user_choice', 'user_choice_hash', 'user_choice_latest')
# Whether a type has a class default, the user's or the machine's. The
# package then leaves ArcForge out of the type's OpenWithProgids, because
# Windows would drop the default with its name and icon (#748).
function Test-ClassDefault([string]$Extension) {
    [bool]((Get-Value "HKCU:\Software\Classes\$Extension" '') -or (Get-Value "HKLM:\Software\Classes\$Extension" ''))
}
# Run a script with the shell queries in a new process, which starts
# without what this one has cached; it returns the JSON the script writes.
function Invoke-NewShell([string]$Script, [string[]]$Arguments) {
    $source = "Add-Type -TypeDefinition @'`n$ShellSource`n'@`n$Script"
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes("& { $source } $(($Arguments | ForEach-Object { "'$_'" }) -join ' ')"))
    $json = & (Join-Path $PSHOME 'pwsh.exe') -NoProfile -NonInteractive -EncodedCommand $encoded
    Assert ($LASTEXITCODE -eq 0) "Asking the shell in a new process failed: $json"
    $json | ConvertFrom-Json -AsHashtable
}
function Get-EffectiveDefaultCommand([string]$Extension) {
    Invoke-NewShell '[ArcForgeShell]::DefaultCommand($args[0]) | ConvertTo-Json -Compress' @($Extension)
}
function Get-Associations {
    $state = [ordered]@{}
    $shown = Invoke-NewShell @'
$shown = [ordered]@{}
foreach ($extension in $args) {
    $shown[$extension] = @([ArcForgeShell]::TypeName($extension), [ArcForgeShell]::Query($extension, 15))
}
$shown | ConvertTo-Json -Depth 4 -Compress
'@ $Extensions
    foreach ($extension in $Extensions) {
        $fileExts = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\$extension"
        $state[$extension] = [ordered]@{
            user_default = Get-Value "HKCU:\Software\Classes\$extension" ''
            machine_default = Get-Value "HKLM:\Software\Classes\$extension" ''
            user_open_with_progids = @(Get-ValueNames "HKCU:\Software\Classes\$extension\OpenWithProgids")
            machine_open_with_progids = @(Get-ValueNames "HKLM:\Software\Classes\$extension\OpenWithProgids")
            user_choice = Get-Value "$fileExts\UserChoice" 'ProgId'
            user_choice_hash = Get-Value "$fileExts\UserChoice" 'Hash'
            user_choice_latest = Get-Value "$fileExts\UserChoiceLatest\ProgId" 'ProgId'
            file_exts_open_with_progids = @(Get-ValueNames "$fileExts\OpenWithProgids")
            file_exts_open_with_list = @((Get-ValueNames "$fileExts\OpenWithList") | ForEach-Object { "$_=$(Get-Value "$fileExts\OpenWithList" $_)" })
            progid = [ArcForgeShell]::Query($extension, 20)
            command = [ArcForgeShell]::Query($extension, 1)
            type_name = $shown[$extension][0]
            icon = $shown[$extension][1]
        }
    }
    $state
}
function Save-Json($Value, [string]$Name) {
    $Value | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output $Name) -Encoding utf8
}
# Compare with the state before any installation, ArcForge's ProgIDs aside.
# A type that had a program keeps it, with its name and icon (#748). A type
# without one may now open in ArcForge; those extensions are returned.
# -Exact, after an uninstallation or a rollback, requires the earlier
# behavior everywhere.
function Test-Asks($State) {
    $State.progid -in @('', 'Unknown') -or $State.progid -like '<0x*' -or $State.command -match '\\OpenWith\.exe"? '
}
function Assert-DefaultsKept($Before, $After, [string]$Stage, [switch]$Exact) {
    $changes = @()
    $decided = @()
    foreach ($extension in $Extensions) {
        $old = $Before[$extension]
        $new = $After[$extension]
        foreach ($field in $Registered) {
            $was = @($old[$field]) -join '|'
            $is = @(@($new[$field]) | Where-Object { $_ -notlike 'ArcForge.*' }) -join '|'
            if ($was -ne $is) { $changes += "$extension $field '$was' -> '$is'" }
        }
        $differs = @('progid', 'command', 'type_name', 'icon' | Where-Object { $old[$_] -ne $new[$_] })
        if ($differs.Count -eq 0) { continue }
        if (-not $Exact -and (Test-Asks $old) -and $new.progid -like 'ArcForge.*') {
            $decided += "$extension $($old.progid) -> $($new.progid)"
            continue
        }
        $changes += "$extension $(($differs | ForEach-Object { "$_ '$($old[$_])' -> '$($new[$_])'" }) -join ', ')"
    }
    Assert ($changes.Count -eq 0) "$Stage changed how files open: $($changes -join '; ')"
    $decided
}

# The expected data of an MSI registry value, resolved for a folder.
function Resolve-Data([string]$Value, [string]$Folder, [int]$IconSeries) {
    if ($null -eq $Value) { return '' }
    if ($Value -match '^#(\d+)$') { return [int]$Matches[1] }
    $Value.Replace('[INSTALLFOLDER]', $Folder).Replace('[IconSeries]', [string]$IconSeries).Replace('[START_MENU_SHORTCUT]', '1').Replace('[DESKTOP_SHORTCUT]', '0')
}
function Get-OwnedState([string]$Hive, [string]$Folder, $Expected = $Owned, [int]$IconSeries = 2) {
    $present = @(); $missing = @(); $wrong = @()
    foreach ($row in $Expected) {
        # The installer leaves such an extension to its handler, so neither
        # of its rows is written, and a key there belongs to that program.
        if ($OtherPreviewComponents -contains $row[4]) { continue }
        $key = "$($Hives[$Hive])\$($row[1])"
        $name = if ($null -eq $row[2]) { '' } else { $row[2] }
        $actual = Get-Value $key $name
        $withheld = $row[4] -like 'OpenWith_*' -and $row[1] -match '\\Classes\\(\.[^\\]+)\\OpenWithProgids$' -and (Test-ClassDefault $Matches[1])
        if ($null -eq $actual) {
            if (-not $withheld) { $missing += "$($row[1])\$name" }
            continue
        }
        $present += "$($row[1])\$name"
        if ($Folder -and $withheld) { $wrong += "$($row[1])\$name beside the type's default" }
        if ($Folder) {
            $expected = Resolve-Data $row[3] $Folder $IconSeries
            if ("$actual" -ne "$expected") { $wrong += "$($row[1])\$name = '$actual', expected '$expected'" }
        }
    }
    $keys = @(@($ProgIds | ForEach-Object { "Software\Classes\$_" }) + @(
        'Software\Classes\Applications\arcforge.exe',
        "Software\Classes\CLSID\$PreviewClass",
        'Software\Stokaro\ArcForge',
        'Software\Microsoft\Windows\CurrentVersion\App Paths\arcforge.exe'
    ) | Where-Object { Test-Path -LiteralPath "$($Hives[$Hive])\$_" })
    [ordered]@{ present = $present; missing = $missing; wrong = $wrong; keys = $keys }
}
function Assert-Registered([string]$Hive, [string]$Folder, [int]$IconSeries = 2) {
    $state = Get-OwnedState $Hive $Folder -IconSeries $IconSeries
    Assert ($state.missing.Count -eq 0) "Missing $Hive registrations: $($state.missing -join '; ')"
    # A per-machine installation gives way to the machine's handler only.
    $othersHeld = if ($Hive -eq 'machine') { $PreviewedByMachine } else { $PreviewedByOthers }
    $taken = @($othersHeld | Where-Object { (Get-Handler $Hive $_) -eq $PreviewClass })
    Assert ($taken.Count -eq 0) "The $Hive installation took the preview of $($taken -join ', ') from another program."
    Assert ($state.wrong.Count -eq 0) "Wrong $Hive registrations: $($state.wrong -join '; ')"
    $other = if ($Hive -eq 'user') { 'machine' } else { 'user' }
    $leak = Get-OwnedState $other $null
    Assert ($leak.present.Count -eq 0 -and $leak.keys.Count -eq 0) "The $Hive installation wrote $other registrations: $($leak.present + $leak.keys -join '; ')"
    $state.present.Count
}
function Assert-Unregistered {
    foreach ($hive in 'user', 'machine') {
        $state = Get-OwnedState $hive $null
        Assert ($state.present.Count -eq 0 -and $state.keys.Count -eq 0) "Left $hive registrations: $($state.present + $state.keys -join '; ')"
        $saved = @(Get-ValueNames "$($Hives[$hive])\Software\Stokaro\ArcForge")
        Assert ($saved.Count -eq 0) "Left $hive values under Software\Stokaro\ArcForge: $($saved -join ', ')"
    }
}

# What each extension's preview association key and the keys above it hold,
# for both hives: the handler, and whether the keys exist.
function Get-Previews {
    $state = [ordered]@{}
    foreach ($hive in 'user', 'machine') {
        foreach ($extension in $Previewed) {
            $parent = "$($Hives[$hive])\Software\Classes\SystemFileAssociations\$extension"
            $state["$hive $extension"] = "$(Get-Value "$parent\shellex\$PreviewKey" '')" +
                "|$(Test-Path -LiteralPath "$parent\shellex\$PreviewKey")|$(Test-Path -LiteralPath "$parent\shellex")|$(Test-Path -LiteralPath $parent)"
        }
    }
    $state
}
function Compare-Previews($Before, [string]$Stage, [switch]$UserFileActionsInstalled) {
    $after = Get-Previews
    $changes = @(foreach ($key in $Before.Keys) {
        if ($Before[$key] -eq $after[$key]) { continue }
        if ($UserFileActionsInstalled -and $key.StartsWith('user .') -and
            $Before[$key] -eq '|False|False|False' -and $after[$key] -eq '|False|False|True') {
            # Extract and Test are installed independently of ExplorerPreview.
            # They may create the extension key, but never its shellex subtree.
            $parent = "$($Hives['user'])\Software\Classes\SystemFileAssociations\$($key.Substring(5))"
            $children = @(Get-ChildItem -LiteralPath $parent)
            if ($children.Count -eq 1 -and $children[0].PSChildName -eq 'shell' -and
                @(Get-ValueNames $parent).Count -eq 0 -and
                (Test-Path -LiteralPath "$parent\shell\ArcForge.Extract\command")) {
                continue
            }
        }
        "$key '$($Before[$key])' -> '$($after[$key])'"
    })
    Assert ($changes.Count -eq 0) "$Stage changed the preview associations: $($changes -join '; ')"
}
function Get-Handler([string]$Hive, [string]$Extension) {
    Get-Value "$($Hives[$Hive])\Software\Classes\SystemFileAssociations\$Extension\shellex\$PreviewKey" ''
}
function Set-Handler([string]$Hive, [string]$Extension, [string]$Class) {
    $key = "$($Hives[$Hive])\Software\Classes\SystemFileAssociations\$Extension\shellex\$PreviewKey"
    if (-not (Test-Path -LiteralPath $key)) { New-Item -Force -Path $key | Out-Null }
    Set-Item -LiteralPath $key -Value $Class
}
function Remove-Handler([string]$Hive, [string]$Extension) {
    $root = "$($Hives[$Hive])\Software\Classes\SystemFileAssociations"
    Remove-Item -LiteralPath "$root\$Extension\shellex\$PreviewKey" -Recurse -Force -ErrorAction SilentlyContinue
    foreach ($key in "$root\$Extension\shellex", "$root\$Extension") {
        $item = Get-Item -LiteralPath $key -ErrorAction SilentlyContinue
        if ($item -and $item.SubKeyCount -eq 0 -and $item.ValueCount -eq 0) { Remove-Item -LiteralPath $key -Force }
    }
}
# File Explorer previews archives with the installed handler, and goes on
# after an upgrade that arrives while a preview is on the screen.
function Test-ExplorerPreview([string]$Hive, [string]$Folder, [string]$Upgrade) {
    $evidence = Join-Path $Output "explorer-$Hive"
    $arguments = @('-NoProfile', '-NonInteractive', '-File', (Join-Path $PSScriptRoot 'check_windows_preview_handler.ps1'),
        '-Dll', (Join-Path $Folder 'arcforge_preview.dll'), '-Output', $evidence, '-Installed', $Hive)
    if ($Upgrade) { $arguments += @('-Upgrade', $Upgrade) }
    & (Join-Path $PSHOME 'pwsh.exe') @arguments | Out-Host
    $code = $LASTEXITCODE
    $path = Join-Path $evidence 'preview-handler.json'
    Assert (Test-Path -LiteralPath $path) "The Explorer check wrote no report (exit code $code)."
    $seen = Get-Content -LiteralPath $path -Raw | ConvertFrom-Json -AsHashtable
    Assert ($code -eq 0 -and $seen.status -eq 'captured') "Explorer did not preview with the installed handler: $($seen.errors -join '; ')"
    $details = [ordered]@{
        report = "explorer-$Hive/preview-handler.json"
        prevhost = $seen.prevhost
        previews = @($seen.scenes.Keys)
    }
    if ($Upgrade) { $details.upgrade = $seen.upgrade }
    $details
}

$UserPrograms = Join-Path $env:LOCALAPPDATA 'Programs\ArcForge'
$MachinePrograms = Join-Path $env:ProgramFiles 'ArcForge'
$UserShortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'ArcForge.lnk'
$UserDesktopLink = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'ArcForge.lnk'
$MachineDesktopLink = Join-Path ([Environment]::GetFolderPath('CommonDesktopDirectory')) 'ArcForge.lnk'
$MachineShortcut = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'ArcForge.lnk'
# Shell.Application reads the Unicode target; WScript.Shell returns the
# ANSI one, with ? for Cyrillic and Chinese.
function Get-ShortcutTarget([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { return $null }
    $folder = (New-Object -ComObject Shell.Application).NameSpace((Split-Path -Parent $Path))
    $folder.ParseName((Split-Path -Leaf $Path)).GetLink.Path
}
# The Open with lists of a new process, extension to "display <path>".
function Get-OpenWithLists([string[]]$Extensions) {
    Invoke-NewShell @'
$lists = [ordered]@{}
foreach ($extension in $args) {
    $lists[$extension] = @([ArcForgeShell]::Handlers($extension) | ForEach-Object { "$($_[1]) <$($_[0])>" })
}
$lists | ConvertTo-Json -Depth 4 -Compress
'@ $Extensions
}
function Get-PathEntries([string]$Scope) {
    @(([Environment]::GetEnvironmentVariable('PATH', $Scope) -split ';') | Where-Object { $_ })
}
function Get-PendingRenames {
    $key = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager'
    $value = Get-ItemProperty -LiteralPath $key -Name PendingFileRenameOperations -ErrorAction SilentlyContinue
    if ($value) { $value.PendingFileRenameOperations }
}
# How often Windows has postponed the removal of a file to the next restart.
# The entries are pairs of a file and its new name. No name means removal.
function Get-PostponedRemovals([string]$Path, [string[]]$Pending) {
    $count = 0
    for ($i = 0; $i + 1 -lt $Pending.Count; $i += 2) {
        $file = $Pending[$i] -replace '^\*\d+', ''
        if ($file -eq "\??\$Path" -and -not $Pending[$i + 1]) { ++$count }
    }
    $count
}
# Windows Installer cannot remove a shortcut that another program has open,
# such as the Start menu. It leaves that to the next restart. An entry stays in
# the list until then, so each one excuses a single leftover.
$ExcusedRemovals = @{}
function Assert-ShortcutRemoved([string]$Shortcut) {
    if (-not (Test-Path -LiteralPath $Shortcut)) { return }
    $postponed = Get-PostponedRemovals $Shortcut @(Get-PendingRenames)
    Assert ($postponed -gt [int]$ExcusedRemovals[$Shortcut]) "The Start menu shortcut remains: $Shortcut"
    $ExcusedRemovals[$Shortcut] = $postponed
    Note "Another program had $Shortcut open. Windows removes it at the next restart."
    # The following checks need a menu without it.
    $deadline = [datetime]::UtcNow.AddSeconds(60)
    while (Test-Path -LiteralPath $Shortcut) {
        try { Remove-Item -LiteralPath $Shortcut -Force -ErrorAction Stop } catch {
            if ([datetime]::UtcNow -gt $deadline) { throw }
            Start-Sleep -Milliseconds 250
        }
    }
}
function Assert-Removed([string]$Folder, [string]$Shortcut) {
    Assert-NotInstalled
    Assert (-not (Test-Path -LiteralPath $Folder)) "The installation folder remains: $Folder"
    Assert-ShortcutRemoved $Shortcut
    Assert-ShortcutRemoved $UserDesktopLink
    Assert-ShortcutRemoved $MachineDesktopLink
    Assert-Unregistered
    foreach ($scope in 'User', 'Machine') {
        $entry = @(Get-PathEntries $scope | Where-Object { $_.TrimEnd('\') -eq $Folder.TrimEnd('\') })
        Assert ($entry.Count -eq 0) "The $scope PATH still lists $Folder"
    }
}

# ------------------------------------------------------------ test files
# User documents with spaces and non-ASCII names, which no step may touch.
$Documents = Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'ArcForge MSI Проверка 测试'
New-Item -ItemType Directory -Force -Path $Documents | Out-Null
$Sample = Join-Path $Documents 'Заметки notes.txt'
Set-Content -LiteralPath $Sample -Value 'Kept by every installer step.' -Encoding utf8
$Archive = Join-Path $Documents 'Архив sample.zip'

# ArcForge starts with a PATH of the Windows folder alone, so no developer
# tool, runtime or archiver of the machine can help it.
$WindowsPath = $env:SystemRoot
function Start-WithWindowsPath([hashtable]$Start) {
    $saved = $env:Path
    try { $env:Path = $WindowsPath; Start-Process @Start } finally { $env:Path = $saved }
}
function Invoke-ExplorerAction([string]$Path, [string]$Label) {
    $application = New-Object -ComObject Shell.Application
    $folder = $application.NameSpace([IO.Path]::GetDirectoryName($Path))
    Assert ($null -ne $folder) 'Explorer could not open the fixture folder.'
    $item = $folder.ParseName([IO.Path]::GetFileName($Path))
    Assert ($null -ne $item) 'Explorer did not find the selected fixture.'
    $verbs = @($item.Verbs())
    $match = @($verbs | Where-Object { ([string]$_.Name).Replace('&', '').TrimEnd([char[]]'… .') -eq $Label })
    Assert ($match.Count -eq 1) "Expected Explorer to provide $Label once. Found: $(($verbs | ForEach-Object { $_.Name }) -join '; ')"
    $match[0].DoIt()
}
function Invoke-Cli([string]$Folder, [string[]]$Arguments) {
    $cli = Join-Path $Folder 'afc.exe'
    $stdout = Join-Path $Output 'cli-stdout.txt'; $stderr = Join-Path $Output 'cli-stderr.txt'
    $quoted = ($Arguments | ForEach-Object { if ($_ -match '[\s"]') { '"' + $_ + '"' } else { $_ } }) -join ' '
    $process = Start-WithWindowsPath @{
        FilePath = $cli; ArgumentList = $quoted; Wait = $true; PassThru = $true; NoNewWindow = $true
        RedirectStandardOutput = $stdout; RedirectStandardError = $stderr
    }
    $result = [ordered]@{
        arguments = $Arguments
        exit_code = $process.ExitCode
        stdout = [IO.File]::ReadAllText($stdout)
        stderr = [IO.File]::ReadAllText($stderr)
    }
    Remove-Item -LiteralPath $stdout, $stderr
    $result
}

# Create, list, test and extract an archive with the installed CLI, and
# check the exit codes of a success, a usage error and a missing file.
function Test-ArchiveWorkflow([string]$Folder) {
    Remove-Item -LiteralPath $Archive -ErrorAction SilentlyContinue
    $extracted = Join-Path $Documents 'Извлечено extracted'
    Remove-Item -LiteralPath $extracted -Recurse -ErrorAction SilentlyContinue
    $about = Invoke-Cli $Folder @('--version')
    Assert ($about.exit_code -eq 0 -and $about.stdout -match [regex]::Escape($Version)) "afc --version: $($about.exit_code) $($about.stdout)"
    $create = Invoke-Cli $Folder @('create', '--json', '--', $Archive, $Sample)
    Assert ($create.exit_code -eq 0 -and (Test-Path -LiteralPath $Archive)) "create failed: $($create.exit_code) $($create.stderr)"
    $list = Invoke-Cli $Folder @('list', $Archive, '--json')
    Assert ($list.exit_code -eq 0 -and $list.stdout -match 'notes\.txt') "list failed: $($list.exit_code) $($list.stderr)"
    $test = Invoke-Cli $Folder @('test', $Archive, '--json')
    Assert ($test.exit_code -eq 0) "test failed: $($test.exit_code) $($test.stderr)"
    $extract = Invoke-Cli $Folder @('extract', $Archive, '--output', $extracted, '--json')
    $copy = Get-ChildItem -LiteralPath $extracted -Recurse -File -Filter '*notes.txt' | Select-Object -First 1
    Assert ($extract.exit_code -eq 0 -and $copy) "extract failed: $($extract.exit_code) $($extract.stderr)"
    Assert ((Get-FileHash -LiteralPath $copy.FullName).Hash -eq (Get-FileHash -LiteralPath $Sample).Hash) 'The extracted file differs.'
    $usage = Invoke-Cli $Folder @('list')
    Assert ($usage.exit_code -eq 2 -and $usage.stderr -and -not $usage.stdout) "A usage error gave $($usage.exit_code) with stdout '$($usage.stdout)'"
    $missing = Invoke-Cli $Folder @('list', (Join-Path $Documents 'нет missing.zip'), '--json')
    # 4 is an input/output failure (afc help exit-codes).
    Assert ($missing.exit_code -eq 4) "A missing archive gave exit code $($missing.exit_code)"
    Remove-Item -LiteralPath $extracted -Recurse
    [ordered]@{ version = $about.stdout.Trim(); path = $WindowsPath; exit_codes = [ordered]@{ success = 0; usage = $usage.exit_code; missing_archive = $missing.exit_code } }
}

# ------------------------------------------------------------ desktop
function Find-Windows([int]$ProcessId) {
    @([ArcForgeWindows]::List() | Where-Object { $_[1] -eq $ProcessId })
}
function Get-ConsoleWindows {
    @([ArcForgeWindows]::List() | Where-Object { $_[2] -in @('ConsoleWindowClass', 'CASCADIA_HOSTING_WINDOW_CLASS', 'PseudoConsoleWindow') })
}
# The processes ArcForge started, directly or through another one. A process
# may end while this looks, and Windows uses the number of an ended parent
# again, so a child must be younger than ArcForge.
function Get-Descendants([int]$ProcessId) {
    $all = @(Get-CimInstance Win32_Process)
    $root = $all | Where-Object { $_.ProcessId -eq $ProcessId } | Select-Object -First 1
    if (-not $root) { return }
    $seen = @($ProcessId)
    $parents = @($ProcessId)
    while ($parents.Count -gt 0) {
        $children = @($all | Where-Object {
            $parents -contains $_.ParentProcessId -and $seen -notcontains $_.ProcessId -and $_.CreationDate -ge $root.CreationDate
        })
        $parents = @($children | ForEach-Object { [int]$_.ProcessId })
        $seen += $parents
        $children
    }
}
# The console windows that appeared since $Before. Other programs of the
# machine, such as the runner's agent, open consoles at any time, so a window
# counts as ArcForge's if its process is ArcForge or one it started. When
# Windows Terminal shows the console of a program, that program still has a
# conhost.exe of its own, which Get-ConsoleHosts finds.
function Get-NewConsoles([object[]]$Before, [int]$ProcessId) {
    $found = [ordered]@{ arcforge = @(); others = @() }
    $own = @($ProcessId) + @(Get-Descendants $ProcessId | ForEach-Object { [int]$_.ProcessId })
    foreach ($window in @(Get-ConsoleWindows | Where-Object { $Before -notcontains $_[0] })) {
        $process = Get-Process -Id $window[1] -ErrorAction SilentlyContinue
        $name = if ($process) { $process.ProcessName } else { 'a process that has ended' }
        $found[$(if ($own -contains $window[1]) { 'arcforge' } else { 'others' })] += "$($window[2]) '$($window[3])' of $name ($($window[1]))"
    }
    $found
}

function Select-OpenWithHosts($Processes, [int]$LauncherId, [int]$SessionId, [datetime]$Since) {
    $Processes | Where-Object {
        $_.SessionId -eq $SessionId -and $_.StartTime -ge $Since -and
        ($_.ProcessName -eq 'OpenWith' -or ($_.Id -eq $LauncherId -and $_.ProcessName -eq 'rundll32'))
    }
}

function Test-OpenWithApp($Labels) {
    # The English chooser may announce the additional ", new" state.
    ($Labels -ccontains 'ArcForge') -or ($Labels -ccontains 'ArcForge, new')
}

function Test-OpenWithList($Previous, $Sample) {
    $Sample -and $Previous -and $Sample[1] -eq $Previous[1] -and
        $Sample[0] -eq $Previous[0] -and ($Sample[5..8] -join ',') -eq ($Previous[5..8] -join ',') -and
        (Test-OpenWithApp $Previous[9]) -and (Test-OpenWithApp $Sample[9])
}

# Only for a read inside Wait-Window. Discard a stale UI Automation
# snapshot and let the existing deadline bound the next observation.
# Never repeat the Explorer command or accept an incomplete match.
function Get-WindowTextSample([IntPtr]$Window, [string]$ExactName = '') {
    try { [ArcForgeWindows]::Texts($Window, $ExactName) }
    catch {
        # ElementNotAvailableException can itself wrap a COM exception.
        # GetBaseException alone would lose the UI Automation diagnosis.
        for ($cause = $_.Exception; $cause; $cause = $cause.InnerException) {
            if ($cause -is [System.Windows.Automation.ElementNotAvailableException] -or
                $cause.Message -ceq 'Expecting object to be local') {
                Write-Warning "UI Automation could not read window $Window ($($cause.GetType().Name), $($cause.HResult)). Waiting for the next sample."
                return
            }
        }
        $cause = $_.Exception.GetBaseException()
        Write-Warning "UI Automation failed for window $Window ($($cause.GetType().FullName), $($cause.HResult))."
        throw
    }
}
function Wait-Window([int]$ProcessId, [scriptblock]$Match, [int]$Seconds = 60) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $deadline) {
        $window = Find-Windows $ProcessId | Where-Object $Match | Select-Object -First 1
        if ($window) { Start-Sleep -Milliseconds 1500; return $window }
        if (-not (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue)) { return $null }
        Start-Sleep -Milliseconds 250
    }
    $null
}
function Save-Capture([IntPtr]$Window, [string]$Name, [string]$Description, [switch]$Fit) {
    if ($Fit) {
        [ArcForgeWindows]::Fit($Window) | Out-Null
        Start-Sleep -Seconds 2
    }
    $file = Join-Path $Output "$Name.png"
    $size = [ArcForgeWindows]::Capture($Window, $file)
    $Report.screenshots.Add([ordered]@{ file = "$Name.png"; size = $size; method = 'PrintWindow PW_RENDERFULLCONTENT, window with its native frame'; description = $Description })
}
# The installer's window once its progress bar shows; at the full UI level
# a "please wait" window without one comes first, kept if nothing follows.
function Save-InstallerProgress($Process, [string]$Name) {
    $file = Join-Path $Output "$Name.png"
    $size = $null
    $progress = $false
    $deadline = (Get-Date).AddSeconds(60)
    while ((Get-Date) -lt $deadline -and -not $Process.HasExited -and -not $progress) {
        $window = Find-Windows $Process.Id | Where-Object { $_[3] -eq 'ArcForge' } | Select-Object -First 1
        if ($window) {
            $progress = [ArcForgeWindows]::HasVisibleChild($window[0], 'msctls_progress32')
            if ($progress -or -not $size) {
                Start-Sleep -Milliseconds 300
                try { $size = [ArcForgeWindows]::Capture($window[0], $file) } catch { Note "Could not capture the installer window: $($_.Exception.Message)" }
            }
        }
        if (-not $window -and (Find-Windows $Process.Id | Where-Object { $_[3] -eq 'ArcForge Setup' -and [ArcForgeWindows]::Button($_[0], 'Close') -ne [IntPtr]::Zero })) { break }
        Start-Sleep -Milliseconds 100
    }
    if (-not $size) { Note 'The installer showed no window to capture.'; return }
    if (-not $progress) { Note 'The installer finished before its progress bar showed; 01 shows its first window.' }
    $Report.screenshots.Add([ordered]@{ file = "$Name.png"; size = $size; method = 'PrintWindow PW_RENDERFULLCONTENT, window with its native frame'
        description = 'Windows Installer at its full UI level, as after double-clicking the MSI: its progress window, per user'; progress_bar = $progress })
}
# The installed product in Programs and Features, which Settings > Apps
# lists too.
function Save-ProgramsAndFeatures([string]$Name) {
    $since = Get-Date
    Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\control.exe') -ArgumentList 'appwiz.cpl'
    $deadline = (Get-Date).AddSeconds(30)
    while ((Get-Date) -lt $deadline) {
        $window = [ArcForgeWindows]::List() | Where-Object { $_[3] -eq 'Programs and Features' } | Select-Object -First 1
        if ($window) {
            Start-Sleep -Seconds 4
            try {
                Save-Capture $window[0] $Name 'Programs and Features listing ArcForge after a per-user installation' -Fit
            } catch { Note "Could not capture Programs and Features: $($_.Exception.Message)" }
            [ArcForgeWindows]::Close($window[0])
            return
        }
        Start-Sleep -Milliseconds 250
    }
    Note 'Programs and Features did not open.'
}
function Get-ConsoleHosts([int]$ProcessId) {
    @(Get-Descendants $ProcessId | Where-Object { $_.Name -in @('conhost.exe', 'OpenConsole.exe', 'WindowsTerminal.exe') })
}
# Wait for an ArcForge to close; if it does not, name its windows: a native
# alert it opened holds the window open.
function Assert-Closed($Process, [string]$Message) {
    if ($Process.WaitForExit(20000)) { return }
    $windows = @([ArcForgeWindows]::List() | Where-Object { $_[1] -eq $Process.Id } | ForEach-Object {
        $texts = if ($_[2] -eq '#32770') { @(try { [ArcForgeWindows]::Texts($_[0]) } catch { }) } else { @() }
        "$($_[2]) '$($_[3])' $($texts -join ' | ')".Trim()
    })
    throw "$Message Its windows: $($windows -join '; ')"
}
function Stop-ArcForge {
    Get-Process -Name arcforge -ErrorAction SilentlyContinue | ForEach-Object {
        $_.CloseMainWindow() | Out-Null
        if (-not $_.WaitForExit(15000)) { $_.Kill(); $_.WaitForExit() }
    }
}
# Start the installed application as Explorer does, through ShellExecute.
function Start-Desktop([string]$File, [string]$Arguments) {
    $start = @{ FilePath = $File; PassThru = $true }
    if ($Arguments) { $start.ArgumentList = $Arguments }
    Start-WithWindowsPath $start
}
function Find-Started([datetime]$Since, [string]$Folder) {
    $deadline = (Get-Date).AddSeconds(30)
    while ((Get-Date) -lt $deadline) {
        $process = Get-Process -Name arcforge -ErrorAction SilentlyContinue |
            Where-Object { $_.StartTime -ge $Since -and $_.Path -and $_.Path.StartsWith($Folder, [StringComparison]::OrdinalIgnoreCase) } |
            Select-Object -First 1
        if ($process) { return $process }
        Start-Sleep -Milliseconds 250
    }
    $null
}
# Restart Manager may start the application once for each of its sessions:
# an upgrade that removes the older product has two. The later copy hands its
# files to the first and quits, so wait for a window of any copy started.
function Wait-StartedWindow([datetime]$Since, [string]$Folder, [int]$Seconds = 60) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $deadline) {
        $started = @(Get-Process -Name arcforge -ErrorAction SilentlyContinue |
            Where-Object { $_.StartTime -ge $Since -and $_.Path -and $_.Path.StartsWith($Folder, [StringComparison]::OrdinalIgnoreCase) })
        foreach ($process in $started) {
            $window = Find-Windows $process.Id | Where-Object { $_[3] -like '*ArcForge*' } | Select-Object -First 1
            if ($window) {
                Start-Sleep -Milliseconds 1500
                return [ordered]@{ window = $window; running = $started.Count }
            }
        }
        Start-Sleep -Milliseconds 250
    }
    $null
}
function Add-OpenGl([string]$Folder) {
    if ($OpenGl) { Copy-Item -LiteralPath $OpenGl -Destination (Join-Path $Folder 'opengl32.dll') }
}
function Remove-OpenGl([string]$Folder) {
    $copy = Join-Path $Folder 'opengl32.dll'
    if (Test-Path -LiteralPath $copy) { Remove-Item -LiteralPath $copy }
}

# ===================================================================== run
$script:Restored = $false
try {
# How every type opened before the run, the state the end must return to.
$Baseline = Get-Associations
$UnknownType = '.arcforge-unregistered-fixture'
$UnknownDefault = Get-EffectiveDefaultCommand $UnknownType
$InstallerCommand = Get-EffectiveDefaultCommand '.msi'
function Assert-InstallerHandler {
    Assert ((Get-EffectiveDefaultCommand '.msi') -eq $InstallerCommand) 'ArcForge changed the effective Windows Installer command.'
}
Save-Json $Baseline 'associations-before.json'
# The reference of the checks once the competitor is set up.
$Before = $Baseline

Invoke-Check 'package-contents' {
    $actions = [ArcForgeMsi]::Query($Msi, 'SELECT `Action`, `Type`, `Source`, `Target` FROM `CustomAction`')
    # Only the finish-page button may launch an EXE. Type 18 + 64 runs
    # the installed file immediately as the user, ignoring its exit code.
    $code = @($actions | Where-Object { ([int]$_[1] -band 0x3F) -notin @(19, 35, 51) })
    Assert ($code.Count -eq 1 -and $code[0][0] -eq 'ChooseFileTypes' -and [int]$code[0][1] -eq 82 -and
        $code[0][2] -eq 'ArcForgeExe' -and $code[0][3] -ceq '--choose-file-types') 'Unexpected executable custom action.'
    $events = @([ArcForgeMsi]::Query($Msi, 'SELECT `Dialog_`, `Control_`, `Event`, `Argument`, `Condition` FROM `ControlEvent`') |
        Where-Object { $_[2] -eq 'DoAction' })
    Assert ($events.Count -eq 1 -and ($events[0] -join '/') -eq 'ExitDialog/Choose/DoAction/ChooseFileTypes/FirstSetup') 'Only the first setup may offer file types.'
    foreach ($table in 'InstallExecuteSequence', 'InstallUISequence', 'AdminExecuteSequence', 'AdminUISequence', 'AdvtExecuteSequence') {
        if (-not [ArcForgeMsi]::Query($Msi, "SELECT ``Name`` FROM ``_Tables`` WHERE ``Name`` = '$table'").Count) { continue }
        $scheduled = @([ArcForgeMsi]::Query($Msi, "SELECT ``Action`` FROM ``$table`` WHERE ``Action`` = 'ChooseFileTypes'"))
        Assert ($scheduled.Count -eq 0) "File type selection is scheduled in $table."
    }
    $hasBinary = @([ArcForgeMsi]::Query($Msi, "SELECT ``Name`` FROM ``_Tables`` WHERE ``Name`` = 'Binary'")).Count -gt 0
    $binaries = @(if ($hasBinary) { [ArcForgeMsi]::Query($Msi, 'SELECT `Name` FROM `Binary`') })
    Assert ($binaries.Count -eq 0) "The package embeds binaries: $(($binaries | ForEach-Object { $_[0] }) -join ', ')"
    $properties = @{}
    foreach ($row in [ArcForgeMsi]::Query($Msi, 'SELECT `Property`, `Value` FROM `Property`')) { $properties[$row[0]] = $row[1] }
    Assert ($properties['ALLUSERS'] -eq '2' -and $properties['MSIINSTALLPERUSER'] -eq '1') 'The package is not per-user by default.'
    # A restricted elevated installation passes Secure properties from a
    # standard user's command line; none of them may choose the folder.
    $secure = @(([string]$properties['SecureCustomProperties']) -split ';' | Where-Object { $_ })
    $folderChoices = @('ARCFORGE_FOLDER', 'ARCFORGE_SAVED_USER_FOLDER', 'ARCFORGE_SAVED_MACHINE_FOLDER', 'ARCFORGE_SAVED_USER_PATH', 'ARCFORGE_SAVED_MACHINE_PATH')
    $redirecting = @($secure | Where-Object { $_ -in $folderChoices })
    Assert ($redirecting.Count -eq 0) "Secure properties choose the installation folder: $($redirecting -join ', ')"
    $classes = @($Rows | Where-Object { $_[1] -like 'Software\Classes\.*' -and $_[1] -notmatch '^Software\\Classes\\\.[^\\]+\\OpenWithProgids$' })
    Assert ($classes.Count -eq 0) "The package writes an extension key beyond OpenWithProgids: $(($classes | ForEach-Object { $_[1] }) -join ', ')"
    Assert (-not ($Rows | Where-Object { $_[1] -match 'UserChoice|FileExts' })) 'The package writes UserChoice or FileExts.'
    # Windows' own key for a portable arcforge.exe: no command, no deletion.
    $applications = @($Rows | Where-Object { $_[1] -like 'Software\Classes\Applications\arcforge.exe*' })
    $intrusive = @($applications | Where-Object { $_[1] -like '*\shell*' -or ($_[2] -in @('-', '*') -and [string]::IsNullOrEmpty($_[3])) })
    Assert ($applications.Count -gt 0 -and $intrusive.Count -eq 0) "Applications\arcforge.exe rows: $(($applications | ForEach-Object { "$($_[1])\$($_[2])" }) -join ', ')"
    Assert ($Extensions.Count -gt 0 -and $ProgIds.Count -gt 0) 'The package registers no archive type.'
    Assert (($Previewed -join ' ') -eq ($Extensions -join ' ')) "The package previews $($Previewed -join ' '), not $($Extensions -join ' ')."
    foreach ($extension in Get-Content -LiteralPath "$PSScriptRoot/../release/windows/reserved-types.txt") {
        $suffix = ".$extension"
        Assert ($Extensions -notcontains $suffix -and $Previewed -notcontains $suffix) "Installer claims $suffix."
        Assert (-not ($Rows | Where-Object { $_[2] -eq $suffix -or $_[1] -like "*\$suffix\*" })) "Registry rows claim $suffix."
    }
    $template = $Report.msi.template
    $expected = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'Arm64;1033' } else { 'x64;1033' }
    Assert ($template -eq $expected) "The package targets $template on a $($env:PROCESSOR_ARCHITECTURE) machine."
    $files = [ArcForgeMsi]::Query($Msi, 'SELECT `File` FROM `File`')
    [ordered]@{
        template = $template
        secure_properties = $secure
        custom_actions = @($actions | ForEach-Object { "$($_[0]):$($_[1])" })
        binary_table_rows = 0
        files = $files.Count
        registry_values = $Rows.Count
        extensions = $Extensions.Count
    }
}

# Another application owns .zip for this user before ArcForge arrives.
Invoke-Check 'competing-default-handler' {
    $class = 'HKCU:\Software\Classes\ArcForgeProbe.Competitor'
    Assert (-not (Test-Path -LiteralPath $class)) 'ArcForgeProbe.Competitor exists before the run.'
    # New-Item -Force empties an existing key: only missing keys are created.
    New-Item -Force -Path "$class\shell\open\command" | Out-Null
    Set-Item -LiteralPath "$class\shell\open\command" -Value "`"$env:SystemRoot\System32\notepad.exe`" `"%1`""
    $zip = 'HKCU:\Software\Classes\.zip'
    foreach ($key in @($zip, "$zip\OpenWithProgids")) {
        if (-not (Test-Path -LiteralPath $key)) { New-Item -Path $key | Out-Null }
    }
    Set-Item -LiteralPath $zip -Value 'ArcForgeProbe.Competitor'
    New-ItemProperty -LiteralPath "$zip\OpenWithProgids" -Name 'ArcForgeProbe.Competitor' -PropertyType String -Value '' | Out-Null
    $script:Before = Get-Associations
    Save-Json $script:Before 'associations-with-competitor.json'
    [ordered]@{ zip_progid = $script:Before['.zip'].progid; zip_command = $script:Before['.zip'].command; user_choice = $script:Before['.zip'].user_choice }
}

$PreviewsBefore = Get-Previews
Save-Json $PreviewsBefore 'previews-before.json'
# Windows previews some types itself, such as .mht and .mhtml. The installer
# and regsvr32 leave an extension that the user or the machine previews with
# another handler to it, so the checks expect no registration of ArcForge
# for those.
function Test-Foreign([string]$Hive, [string]$Extension) {
    $handler = Get-Handler $Hive $Extension
    [bool]($handler -and $handler -ne $PreviewClass)
}
$PreviewedByMachine = @($Previewed | Where-Object { Test-Foreign 'machine' $_ })
$PreviewedByOthers = @($Previewed | Where-Object { (Test-Foreign 'user' $_) -or (Test-Foreign 'machine' $_) })
$OtherPreviewComponents = @($PreviewedByOthers | ForEach-Object { 'ExplorerPreview_' + $_.Substring(1).ToLowerInvariant() })
$Report.foreign_previews = $PreviewedByOthers

# The unpacked ZIP is the portable mode: it works from any folder and
# registers nothing. Only ArcForge's settings go to the user's profile.
Invoke-Check 'portable-copy-registers-nothing' {
    $folder = Join-Path $Documents 'Portable ArcForge Копия'
    Copy-Item -LiteralPath $Bundle -Destination $folder -Recurse
    $result = [ordered]@{ folder = $folder; cli = Test-ArchiveWorkflow $folder }
    if (-not $NoDesktop) {
        Add-OpenGl $folder
        $process = Start-Desktop (Join-Path $folder 'arcforge.exe') "-- `"$Archive`""
        $name = Split-Path -Leaf $Archive
        $window = Wait-Window $process.Id { $_[3] -like "*$name*" } 60
        Assert ($null -ne $window) "No window of the portable copy shows $name."
        Save-Capture $window[0] '08-portable-copy' 'The unpacked ZIP opened an archive without an installation' -Fit
        [ArcForgeWindows]::Close($window[0])
        Assert-Closed $process 'The portable copy did not close.'
        $result.title = $window[3]
    }
    Assert-Removed $UserPrograms $UserShortcut
    Assert (-not (Test-Path -LiteralPath $MachineShortcut)) 'The portable copy made a shortcut for all users.'
    foreach ($scope in 'User', 'Machine') {
        Assert (@(Get-PathEntries $scope | Where-Object { $_.StartsWith($folder, [StringComparison]::OrdinalIgnoreCase) }).Count -eq 0) "The $scope PATH lists the portable copy."
    }
    Assert-DefaultsKept $Before (Get-Associations) 'The portable copy' -Exact | Out-Null
    Compare-Previews $PreviewsBefore 'The portable copy'
    $result.settings = Test-Path -LiteralPath $Settings
    # The first launch after the installation starts without settings.
    Remove-Item -LiteralPath $Settings -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $folder, $Archive -Recurse
    $result
}

Invoke-Check 'failed-install-rollback' {
    $run = Invoke-Msiexec "/i `"$FailingMsi`"" 'failing-install'
    Assert ($run.exit_code -eq 1603) "The failing package returned $($run.exit_code), not 1603."
    Assert-Removed $UserPrograms $UserShortcut
    Assert-DefaultsKept $Before (Get-Associations) 'A rolled-back installation' -Exact | Out-Null
    $log = Get-Content -LiteralPath (Join-Path $Output $run.log) -Raw
    Assert ($log -match 'Rollback') 'The log shows no rollback.'
    Compare-Previews $PreviewsBefore 'A rolled-back installation'
    [ordered]@{ install = $run }
}

Invoke-Check 'shortcut-options' {
    $steps = [ordered]@{}
    $steps.install = Invoke-Msiexec "/i `"$OlderMsi`" START_MENU_SHORTCUT=0 DESKTOP_SHORTCUT=1" 'desktop-only'
    Assert ($steps.install.exit_code -eq 0) 'Desktop-only installation failed.'
    $steps.upgrade = Invoke-Msiexec "/i `"$Msi`"" 'keep-desktop-only'
    Assert ($steps.upgrade.exit_code -eq 0) 'Desktop-only upgrade failed.'
    Assert-InstallerHandler
    Assert (-not (Test-Path -LiteralPath $UserShortcut)) 'Upgrade created an unwanted Start menu shortcut.'
    Assert ((Get-ShortcutTarget $UserDesktopLink) -eq (Join-Path $UserPrograms 'arcforge.exe')) 'Desktop shortcut is missing or wrong.'
    $steps.remove = Invoke-Msiexec "/x `"$Msi`"" 'remove-desktop-only'
    Assert ($steps.remove.exit_code -eq 0) 'Desktop-only uninstall failed.'
    Assert-Removed $UserPrograms $UserShortcut
    Assert-InstallerHandler
    $steps
}

Invoke-Check 'per-user-install' {
    $capture = ''
    if (-not $NoDesktop) { $capture = '01-installer-progress' }
    $run = Invoke-Msiexec "/i `"$Msi`"" 'per-user-install' $capture
    Assert ($run.exit_code -eq 0) "Installation returned $($run.exit_code)."
    $product = Get-Single
    Assert ($product.assignment -eq '0') "Assignment type $($product.assignment), not per-user."
    Assert ($product.location.TrimEnd('\') -eq $UserPrograms) "Installed to $($product.location)."
    $inventory = Get-Inventory $UserPrograms
    Compare-Inventory $inventory $BundleInventory
    $Report.inventory = $inventory
    Assert ((Get-ShortcutTarget $UserShortcut) -eq (Join-Path $UserPrograms 'arcforge.exe')) 'The Start menu shortcut is missing or wrong.'
    Assert-InstallerHandler
    Assert (-not (Test-Path -LiteralPath $UserDesktopLink)) 'A default installation added a desktop shortcut.'
    Assert (-not (Test-Path -LiteralPath $MachineShortcut)) 'A per-user installation added an all-users shortcut.'
    $values = Assert-Registered 'user' ($UserPrograms + '\')
    $after = Get-Associations
    Save-Json $after 'associations-installed.json'
    $decided = @(Assert-DefaultsKept $Before $after 'The installation')
    $listed = @()
    foreach ($extension in $Extensions) {
        $progId = @($Owned | Where-Object { $_[1] -eq "Software\Classes\$extension\OpenWithProgids" })[0][2]
        $has = $after[$extension].user_open_with_progids -contains $progId
        if (Test-ClassDefault $extension) {
            Assert (-not $has) "$extension has a default and lists $progId in OpenWithProgids."
        } else {
            Assert $has "$extension lacks $progId in OpenWithProgids."
            Assert ($after[$extension].progid -eq $progId) "$extension had no program and opens with '$($after[$extension].progid)'."
            $listed += $extension
        }
    }
    Assert ($listed.Count -gt 0 -and $listed.Count -lt $Extensions.Count) "ArcForge listed itself for $($listed.Count) of $($Extensions.Count) types."
    if (-not $NoDesktop) { Save-ProgramsAndFeatures '02-programs-and-features' }
    $gui = Get-Machine (Join-Path $UserPrograms 'arcforge.exe')
    $cli = Get-Machine (Join-Path $UserPrograms 'afc.exe')
    # The program ArcForge copies into each self-extracting 7z it creates (#120).
    $sfx = Get-Machine (Join-Path $UserPrograms 'arcforge-sfx.exe')
    Assert ($gui.subsystem -eq 2 -and $cli.subsystem -eq 3 -and $sfx.subsystem -eq 3) "Subsystems: arcforge.exe $($gui.subsystem), afc.exe $($cli.subsystem), arcforge-sfx.exe $($sfx.subsystem)."
    Assert ($sfx.machine -eq $gui.machine) "arcforge-sfx.exe is for $($sfx.machine), ArcForge for $($gui.machine)."
    $x64Path = Join-Path $UserPrograms 'arcforge-sfx-x64.exe'
    $x64 = $null
    if ($gui.machine -eq 'ARM64') {
        $x64 = Get-Machine $x64Path
        Assert ($x64.machine -eq 'x64' -and $x64.subsystem -eq 3) 'The x64 extraction program is missing or incompatible.'
    } else {
        Assert (-not (Test-Path -LiteralPath $x64Path)) 'Only the Arm64 installer includes a second extraction program.'
    }
    [ordered]@{ install = $run; product = $product; files = $inventory.Count; registry_values = $values; arcforge = $gui; afc = $cli; arcforge_sfx = $sfx; arcforge_sfx_x64 = $x64; opens_in_arcforge = $decided }
}

Invoke-Check 'open-with-lists-arcforge' {
    $listed = Get-OpenWithLists $Extensions
    $entry = "ArcForge <$(Join-Path $UserPrograms 'arcforge.exe')>"
    $absent = @($Extensions | Where-Object { @($listed[$_]) -notcontains $entry })
    Save-Json $listed 'open-with-installed.json'
    Assert ($absent.Count -eq 0) "Open with does not list ArcForge for $($absent -join ', ')"
    Assert (@($listed['.zip']) -contains "Notepad <$env:SystemRoot\System32\notepad.exe>") 'Open with lost the competitor for .zip.'
    [ordered]@{ extensions = $Extensions.Count; zip = $listed['.zip'] }
} -KeepInstalled

# A type gets a default after the installation, as when Windows 11 replaces
# Windows 10: a repair takes ArcForge out of its list again.
Invoke-Check 'a-later-default-is-kept' {
    $lz = 'HKCU:\Software\Classes\.lz'
    $progId = @($Owned | Where-Object { $_[1] -eq 'Software\Classes\.lz\OpenWithProgids' })[0][2]
    Assert (-not (Test-ClassDefault '.lz')) '.lz has a default before the check.'
    Assert ([ArcForgeShell]::Query('.lz', 20) -eq $progId) ".lz opens with '$([ArcForgeShell]::Query('.lz', 20))'."
    $steps = [ordered]@{}
    try {
        Set-Item -LiteralPath $lz -Value 'ArcForgeProbe.Competitor'
        $steps.repair_with_default = Invoke-Msiexec "/i `"$Msi`" REINSTALL=ALL REINSTALLMODE=omus" 'repair-with-later-default'
        Assert ($steps.repair_with_default.exit_code -eq 0) "The repair returned $($steps.repair_with_default.exit_code)."
        Assert-Registered 'user' ($UserPrograms + '\') | Out-Null
        $steps.with_default = [ArcForgeShell]::Query('.lz', 20)
        Assert ($steps.with_default -eq 'ArcForgeProbe.Competitor') ".lz opens with '$($steps.with_default)', not its new default."
    } finally {
        # Remove-ItemProperty does not find a key's default value.
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Classes\.lz', $true)
        $key.DeleteValue('')
        $key.Dispose()
    }
    $steps.repair_without_default = Invoke-Msiexec "/i `"$Msi`" REINSTALL=ALL REINSTALLMODE=omus" 'repair-without-later-default'
    Assert ($steps.repair_without_default.exit_code -eq 0) "The repair returned $($steps.repair_without_default.exit_code)."
    Assert-Registered 'user' ($UserPrograms + '\') | Out-Null
    Assert ([ArcForgeShell]::Query('.lz', 20) -eq $progId) 'ArcForge did not return to .lz.'
    $steps
} -KeepInstalled

Invoke-Check 'cli-from-installed-location' { Test-ArchiveWorkflow $UserPrograms } -KeepInstalled

Invoke-Check 'startup-failure-dialog' {
    if ($NoDesktop) { return [ordered]@{ skipped = 'no interactive desktop' } }
    $consoles = @(Get-ConsoleWindows | ForEach-Object { $_[0] })
    $process = Start-Desktop (Join-Path $UserPrograms 'arcforge.exe')
    $dialog = Wait-Window $process.Id { $_[2] -eq '#32770' } 30
    if (-not $dialog) {
        $window = Find-Windows $process.Id | Select-Object -First 1
        Stop-ArcForge
        if ($window) { return [ordered]@{ skipped = 'this machine provides OpenGL 2.0; the window started' } }
        throw "No task dialog appeared; exit code $($process.ExitCode)."
    }
    $texts = [ArcForgeWindows]::Texts($dialog[0])
    Save-Capture $dialog[0] '03-startup-failure-dialog' 'Task dialog of the installed ArcForge on a machine without OpenGL 2.0'
    Assert ($dialog[3] -eq 'ArcForge') "Dialog title '$($dialog[3])'"
    Assert (($texts -join ' ') -match 'could not start' -and ($texts -join ' ') -match 'OpenGL') "Dialog text: $($texts -join ' | ')"
    $new = Get-NewConsoles $consoles $process.Id
    Assert ($new.arcforge.Count -eq 0 -and @(Get-ConsoleHosts $process.Id).Count -eq 0) "A console appeared with the dialog: $($new.arcforge -join '; ')"
    [ArcForgeWindows]::ClickCancel($dialog[0])
    Assert ($process.WaitForExit(15000)) 'ArcForge did not exit after Close.'
    Assert ($process.ExitCode -eq 1) "Exit code $($process.ExitCode) after a startup failure."
    [ordered]@{ title = $dialog[3]; texts = $texts; other_consoles = $new.others; exit_code = $process.ExitCode }
} -KeepInstalled

Invoke-Check 'first-launch-without-console' {
    if ($NoDesktop) { return [ordered]@{ skipped = 'no interactive desktop' } }
    Add-OpenGl $UserPrograms
    $consoles = @(Get-ConsoleWindows | ForEach-Object { $_[0] })
    $since = Get-Date
    Start-Desktop $UserShortcut | Out-Null
    $process = Find-Started $since $UserPrograms
    Assert ($null -ne $process) 'The Start menu shortcut started no ArcForge.'
    $window = Wait-Window $process.Id { $_[3] -like '*ArcForge*' -and $_[2] -ne '#32770' } 60
    Assert ($null -ne $window) 'ArcForge opened no window; a machine without OpenGL 2.0 needs -OpenGl.'
    Save-Capture $window[0] '04-first-launch' 'ArcForge started from its Start menu shortcut after a per-user installation' -Fit
    $new = Get-NewConsoles $consoles $process.Id
    $hosts = @(Get-ConsoleHosts $process.Id)
    Assert ($new.arcforge.Count -eq 0 -and $hosts.Count -eq 0) "A console appeared: $($new.arcforge.Count) windows, $($hosts.Count) hosts. $($new.arcforge -join '; ')"
    # Without unsaved changes ArcForge never holds up a logoff.
    $logoff = [ArcForgeWindows]::QueryLogoff($window[0])
    Assert ($logoff -eq 1) "An unchanged window answered a logoff with $logoff."
    [ArcForgeWindows]::Close($window[0])
    Assert-Closed $process 'ArcForge did not close.'
    [ordered]@{ title = $window[3]; class = $window[2]; console_windows = 0; console_hosts = 0; other_consoles = $new.others; logoff_allowed = $true; exit_code = $process.ExitCode }
} -KeepInstalled

Invoke-Check 'open-archive-through-registration' {
    if ($NoDesktop) { return [ordered]@{ skipped = 'no interactive desktop' } }
    $progId = @($Owned | Where-Object { $_[1] -eq 'Software\Classes\.zip\OpenWithProgids' })[0][2]
    $command = Get-Value "HKCU:\Software\Classes\$progId\shell\open\command" ''
    Assert ($command -match '^"([^"]+)" -- "%1"$') "Unexpected open command: $command"
    $since = Get-Date
    $archiveHash = (Get-FileHash -LiteralPath $Archive).Hash
    $savedPath = $env:Path
    try {
        $env:Path = $WindowsPath
        [ArcForgeShell]::OpenWithProgId($Archive, $progId)
    } finally { $env:Path = $savedPath }
    $process = Find-Started $since $UserPrograms
    Assert ($null -ne $process) 'Windows started no ArcForge through the registered ZIP handler.'
    $name = Split-Path -Leaf $Archive
    $window = Wait-Window $process.Id { $_[3] -like "*$name*" } 60
    Assert ($null -ne $window) "No window shows $name."
    Save-Capture $window[0] '05-open-archive' 'ArcForge opened a non-ASCII archive through its registered open command' -Fit
    $secondArchive = Join-Path $Output '-Second open café.zip'
    Copy-Item -LiteralPath $Archive -Destination $secondArchive
    try {
        $env:Path = $WindowsPath
        [ArcForgeShell]::OpenWithProgId($secondArchive, $progId)
    } finally { $env:Path = $savedPath }
    $secondName = Split-Path -Leaf $secondArchive
    $second = Wait-Window $process.Id { $_[3] -like "*$secondName*" } 30
    Assert ($second -and $second[0] -ne $window[0]) 'The second registered open did not create its own window in the existing process.'
    Assert (Find-Windows $process.Id | Where-Object { $_[0] -eq $window[0] -and $_[3] -like "*$name*" }) 'The second registered open replaced the first archive.'
    Save-Capture $second[0] '05b-second-archive' 'The already running ArcForge opened a second archive through the registered ZIP handler' -Fit

    Assert ((Get-EffectiveDefaultCommand $UnknownType) -eq $UnknownDefault) 'Compression became the default command for an unregistered type.'
    Invoke-ExplorerAction $secondArchive 'Test with ArcForge'
    $expectedTest = 'Tested {0}{1}{2}: the entry is intact.' -f [char]0x201c, $secondName, [char]0x201d
    $tested = Wait-Window $process.Id {
        $_[0] -eq $second[0] -and @(Get-WindowTextSample $_[0] -ExactName $expectedTest) -ccontains $expectedTest
    } 30
    Assert ($null -ne $tested) 'The Explorer Test action did not report a verified archive in the owning window.'
    Save-Capture $second[0] '05c-explorer-test' 'File Explorer tested the selected archive in its existing ArcForge window' -Fit

    Invoke-ExplorerAction $secondArchive 'Extract with ArcForge'
    $folderPicker = Wait-Window $process.Id {
        $_[3] -eq 'Choose a folder for extraction' -and [ArcForgeWindows]::Owner($_[0]) -eq $second[0]
    } 30
    Assert ($null -ne $folderPicker) 'The Explorer Extract action did not open the native folder picker.'
    Save-Capture $folderPicker[0] '05d-explorer-extract' 'File Explorer opened the ArcForge destination picker' -Fit
    [ArcForgeWindows]::Close($folderPicker[0])

    $sampleHash = (Get-FileHash -LiteralPath $Sample).Hash
    Invoke-ExplorerAction $Sample 'Compress with ArcForge'
    $compressionDialog = Wait-Window $process.Id {
        $_[2] -eq '#32770' -and $_[3] -eq 'New archive' -and
            @(Get-WindowTextSample $_[0] | Where-Object { $_ -like '*More options*' }).Count -gt 0
    } 30
    Assert ($null -ne $compressionDialog) 'The Explorer Compress action did not start New Archive with the selected file.'
    Save-Capture $compressionDialog[0] '05e-explorer-compress' 'File Explorer opened New Archive with one selected file' -Fit
    [ArcForgeWindows]::Close($compressionDialog[0])
    $untitled = Wait-Window $process.Id { $_[3] -eq 'ArcForge' -and $_[2] -ne '#32770' } 10
    Assert ($null -ne $untitled) 'Closing New Archive should leave its separate workspace open.'
    [ArcForgeWindows]::Close($untitled[0])
    Assert ((Get-FileHash -LiteralPath $Sample).Hash -eq $sampleHash) 'Canceling compression changed the selected file.'

    # Resolve the selected ZIP through the installed command. Read the
    # projected member, then leave the root to the normal desktop shutdown.
    $folderRoot = Join-Path $env:LOCALAPPDATA 'ArcForge\Archive folders'
    Assert (-not (Test-Path -LiteralPath $folderRoot)) 'The archive folder test needs a fresh root.'
    $folderPath = Join-Path $folderRoot $secondName
    $browser = New-Object -ComObject Shell.Application
    $view = $null
    Invoke-ExplorerAction $secondArchive 'Open as folder with ArcForge'
    $deadline = (Get-Date).AddSeconds(45)
    try {
        do {
            foreach ($candidate in @($browser.Windows())) {
                try {
                    if ($candidate.Document.Folder.Self.Path -eq $folderPath) {
                        $view = $candidate
                        break
                    }
                } catch { continue }
            }
            if (-not $view) { Start-Sleep -Milliseconds 250 }
        } until ($view -or (Get-Date) -ge $deadline)
        Assert ($null -ne $view) 'Explorer did not open the selected archive as a folder.'
        $member = Join-Path $folderPath ([IO.Path]::GetFileName($Sample))
        Assert ((Get-FileHash -LiteralPath $member).Hash -eq $sampleHash) 'The projected file differs from its source.'
        Save-Capture ([IntPtr]([long]$view.HWND)) '05f-explorer-folder' 'Explorer opened the selected ZIP as a read-only folder through the installed command' -Fit
    } finally { if ($view) { $view.Quit() } }

    [ArcForgeWindows]::Close($second[0])
    [ArcForgeWindows]::Close($window[0])
    Assert-Closed $process 'ArcForge did not close.'
    $deadline = (Get-Date).AddSeconds(20)
    while ((Test-Path -LiteralPath $folderRoot) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 250 }
    Assert (-not (Test-Path -LiteralPath $folderRoot)) 'ArcForge left an archive folder after closing, before uninstall.'
    Assert ((Get-FileHash -LiteralPath $Archive).Hash -eq $archiveHash -and (Get-FileHash -LiteralPath $secondArchive).Hash -eq $archiveHash) 'The registered opens changed archive bytes.'
    Assert-DefaultsKept $Before (Get-Associations) 'Opening an archive' | Out-Null
    [ordered]@{ method = 'ShellExecuteExW with the ZIP ProgID and Explorer item verbs'; prog_id = $progId; command = $command; title = $window[3]; second_title = $second[3]; same_process = $true; explorer_actions = @('Compress', 'Extract', 'Test', 'Open as folder') }
} -KeepInstalled

Invoke-Check 'open-with-dialog' {
    if ($NoDesktop) { return [ordered]@{ skipped = 'no interactive desktop' } }
    # Windows 11 24H2 shows the dialog only to a process that may take the
    # foreground. Otherwise OpenWith puts a minimized 'Pick an app' button on
    # the taskbar and waits for a click on it, and on CI nobody clicks. Which
    # process may take it depends on who had the last input, so the check
    # passed or failed by chance (#866).
    $unlocked = [ArcForgeWindows]::UnlockForeground()
    $since = Get-Date
    $dialog = Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\rundll32.exe') -ArgumentList "shell32.dll,OpenAs_RunDLL $Archive" -PassThru
    # The dialog belongs to a process started for it: rundll32 itself, or
    # OpenWith.exe on Windows 10 and 11. It may have no title.
    $sessionId = (Get-Process -Id $PID).SessionId
    $found = $null
    $previous = $null
    $started = @()
    try {
        $deadline = (Get-Date).AddSeconds(30)
        while ((Get-Date) -lt $deadline) {
            Start-Sleep -Milliseconds 500
            # The launcher can disappear while OpenWith takes over. Recheck
            # both hosts and the visible list together, never a cached window.
            $candidates = @(Get-Process -Name rundll32,OpenWith -ErrorAction SilentlyContinue)
            $started = @(Select-OpenWithHosts $candidates $dialog.Id $sessionId $since)
            $sample = $null
            if ($started.Count) { $sample = [ArcForgeWindows]::FindDialog([int[]]$started.Id) }
            if (Test-OpenWithList $previous $sample) {
                $found = $sample
                $process = ($started | Where-Object Id -eq $found[1]).ProcessName
                break
            }
            $previous = $sample
        }
        $file = Join-Path $Output '06-open-with-dialog.png'
        if (-not $found) {
            [ArcForgeWindows]::CaptureScreen([IntPtr]::Zero, $file) | Out-Null
            $processes = @($started | ForEach-Object { "$($_.Id) $($_.ProcessName)" })
            $windows = @([ArcForgeWindows]::Describe([int[]]@($started | ForEach-Object { $_.Id })))
            $observed = if ($previous) { $previous[9] -join ' | ' } else { 'no chooser' }
            throw "No stable Open with window offered ArcForge. Last observation: $observed. 06-open-with-dialog.png shows the screen. Started processes: $($processes -join ', '). Their windows: $($windows -join '; '). Foreground unlocked: $unlocked."
        }
        $texts = @($found[9] | Select-Object -Unique)
        $children = @($found[10] | Select-Object -Unique)
        $size = [ArcForgeWindows]::CaptureArea($found[5], $found[6], $found[7], $found[8], $file)
        $Report.screenshots.Add([ordered]@{ file = '06-open-with-dialog.png'; size = $size; method = "screen copy of the dialog's frame, found by $($found[4])"; description = 'How do you want to open this file, from OpenAs_RunDLL, after installation' })
        # The list lives in a XAML island child window (InputSiteWindowClass
        # on Windows 11), which UI Automation reads through that window.
        Assert (Test-OpenWithApp $texts) "The Open with dialog does not offer ArcForge: $($texts -join ' | '); child windows: $($children -join ', ')"
    } finally {
        Get-Process -Name OpenWith -ErrorAction SilentlyContinue | Where-Object { $_.SessionId -eq $sessionId -and $_.StartTime -ge $since } | Stop-Process
        if (-not $dialog.HasExited) { $dialog.Kill() }
    }
    Assert-DefaultsKept $Before (Get-Associations) 'Showing the Open with dialog' | Out-Null
    [ordered]@{ screenshot = '06-open-with-dialog.png'; found_by = $found[4]; foreground_unlocked = $unlocked; process = $process; window = "$($found[2]) '$($found[3])'"; child_windows = $children; texts = $texts }
} -KeepInstalled

Invoke-Check 'per-user-uninstall' {
    Stop-ArcForge
    Remove-OpenGl $UserPrograms
    $settingsBefore = Test-Path -LiteralPath $Settings
    $run = Invoke-Msiexec "/x `"$Msi`"" 'per-user-uninstall'
    Assert ($run.exit_code -eq 0) "Uninstallation returned $($run.exit_code)."
    Assert-Removed $UserPrograms $UserShortcut
    $after = Get-Associations
    Save-Json $after 'associations-uninstalled.json'
    Assert-DefaultsKept $Before $after 'Uninstallation' -Exact | Out-Null
    foreach ($extension in $Extensions) {
        Assert (-not (@($after[$extension].user_open_with_progids) -like 'ArcForge.*')) "$extension keeps an ArcForge ProgID."
    }
    Assert ($after['.zip'].user_open_with_progids -contains 'ArcForgeProbe.Competitor') 'The competitor lost its Open with entry.'
    Assert (Test-Path -LiteralPath $Archive) 'The user archive was removed.'
    Assert (Test-Path -LiteralPath $Sample) 'A user document was removed.'
    Assert ((Test-Path -LiteralPath $Settings) -eq $settingsBefore) 'Uninstallation changed the user settings.'
    [ordered]@{ uninstall = $run; settings_kept = $settingsBefore; zip_progid = $after['.zip'].progid }
}

# The installer registers what the library registers itself: the same keys,
# values and extensions.
Invoke-Check 'explorer-preview-matches-regsvr32' {
    $library = Join-Path $Bundle 'arcforge_preview.dll'
    $regsvr32 = Join-Path $env:SystemRoot 'System32\regsvr32.exe'
    Compare-Previews $PreviewsBefore 'An earlier step'
    $register = (Start-Process -FilePath $regsvr32 -ArgumentList "/s `"$library`"" -Wait -PassThru).ExitCode
    Assert ($register -eq 0) "regsvr32 returned $register."
    try {
        $rows = @($PreviewRows | Where-Object { $_[1] -notlike 'Software\Stokaro\*' })
        $state = Get-OwnedState 'user' ($Bundle.TrimEnd('\') + '\') $rows
        Assert ($state.missing.Count -eq 0 -and $state.wrong.Count -eq 0) "regsvr32 and the installer differ: $($state.missing + $state.wrong -join '; ')"
        $written = @(Get-ChildItem -LiteralPath 'HKCU:\Software\Classes\SystemFileAssociations' |
            Where-Object { (Get-Handler 'user' $_.PSChildName) -eq $PreviewClass } | ForEach-Object { $_.PSChildName } | Sort-Object)
        $ours = @($Previewed | Where-Object { $PreviewedByOthers -notcontains $_ })
        Assert (($written -join ' ') -eq ($ours -join ' ')) "regsvr32 registers $($written -join ' '), the installer $($ours -join ' ')."
    } finally {
        $unregister = (Start-Process -FilePath $regsvr32 -ArgumentList "/u /s `"$library`"" -Wait -PassThru).ExitCode
    }
    Assert ($unregister -eq 0) "regsvr32 /u returned $unregister."
    Compare-Previews $PreviewsBefore 'regsvr32 /u'
    [ordered]@{ values = $rows.Count; extensions = $written.Count }
}

# The previews are a feature of their own: left out, added and removed
# again, each twice, and an upgrade keeps the choice.
Invoke-Check 'explorer-preview-on-and-off' {
    $steps = [ordered]@{}
    $apply = {
        param([string]$Name, [string]$Arguments, [bool]$On)
        $steps[$Name] = Invoke-Msiexec $Arguments "preview-$Name"
        Assert ($steps[$Name].exit_code -eq 0) "$Name returned $($steps[$Name].exit_code)."
        $folder = $UserPrograms + '\'
        $rest = Get-OwnedState 'user' $folder $OtherRows
        Assert ($rest.missing.Count -eq 0 -and $rest.wrong.Count -eq 0) "$Name changed other registrations: $($rest.missing + $rest.wrong -join '; ')"
        $previews = Get-OwnedState 'user' $(if ($On) { $folder } else { $null }) $PreviewRows
        if ($On) {
            Assert ($previews.missing.Count -eq 0 -and $previews.wrong.Count -eq 0) "$Name left previews incomplete: $($previews.missing + $previews.wrong -join '; ')"
        } else {
            Assert ($previews.present.Count -eq 0) "$Name left preview registrations: $($previews.present -join '; ')"
            Compare-Previews $PreviewsBefore $Name -UserFileActionsInstalled
        }
        Assert (Test-Path -LiteralPath (Join-Path $UserPrograms 'arcforge_preview.dll')) "$Name removed the library."
    }
    & $apply 'older-installed-without' "/i `"$OlderMsi`" ADDLOCAL=ArcForge" $false
    & $apply 'upgraded-without' "/i `"$Msi`"" $false
    & $apply 'repaired-without' "/i `"$Msi`" REINSTALL=ALL REINSTALLMODE=omus" $false
    & $apply 'added' "/i `"$Msi`" ADDLOCAL=ExplorerPreview" $true
    & $apply 'added-again' "/i `"$Msi`" ADDLOCAL=ExplorerPreview" $true
    & $apply 'installed-again' "/i `"$Msi`"" $true
    & $apply 'repaired' "/i `"$Msi`" REINSTALL=ALL REINSTALLMODE=omus" $true
    & $apply 'removed' "/i `"$Msi`" REMOVE=ExplorerPreview" $false
    & $apply 'removed-again' "/i `"$Msi`" REMOVE=ExplorerPreview" $false
    $remove = Invoke-Msiexec "/x `"$Msi`"" 'preview-uninstall'
    Assert ($remove.exit_code -eq 0) "Uninstallation returned $($remove.exit_code)."
    Assert-Removed $UserPrograms $UserShortcut
    Compare-Previews $PreviewsBefore 'The uninstallation'
    [ordered]@{ steps = $steps; uninstall = $remove }
}

# Other programs' preview handlers stay: for the user or the machine, held
# before the installation or taken while ArcForge is installed, through a
# repair, an upgrade and the uninstallation.
Invoke-Check 'other-preview-handlers-kept' {
    $other = '{0f3a7c52-5d0e-4a4c-9a57-6b1f2f0c9d11}'
    $foreign = @(@('user', '.7z'), @('machine', '.rar'))
    $later = @('user', '.tar')
    foreach ($place in $foreign + , $later) {
        Assert (-not (Get-Handler $place[0] $place[1])) "$($place[1]) has a $($place[0]) preview handler before the check."
    }
    $details = [ordered]@{}
    $expect = {
        param([string]$Stage, [string]$Hive, [string[]]$Not)
        foreach ($place in $held) {
            Assert ((Get-Handler $place[0] $place[1]) -eq $other) "$Stage changed the $($place[0]) handler of $($place[1]) to '$(Get-Handler $place[0] $place[1])'."
        }
        foreach ($extension in $Previewed) {
            $handler = Get-Handler $Hive $extension
            $ours = $handler -eq $PreviewClass
            if ($Not -contains $extension -or $PreviewedByOthers -contains $extension) { Assert (-not $ours) "$Stage registered $extension beside another handler." }
            else { Assert $ours "$Stage left $extension with '$handler'." }
        }
    }
    try {
        foreach ($place in $foreign) { Set-Handler $place[0] $place[1] $other }
        $held = $foreign
        $details.older = Invoke-Msiexec "/i `"$OlderMsi`"" 'other-handlers-older'
        Assert ($details.older.exit_code -eq 0) "Installation returned $($details.older.exit_code)."
        & $expect 'The installation' 'user' @('.7z', '.rar')
        # Another program takes .tar from ArcForge.
        Set-Handler $later[0] $later[1] $other
        $held = $foreign + , $later
        $details.upgrade = Invoke-Msiexec "/i `"$Msi`"" 'other-handlers-upgrade'
        Assert ($details.upgrade.exit_code -eq 0) "The upgrade returned $($details.upgrade.exit_code)."
        & $expect 'The upgrade' 'user' @('.7z', '.rar', '.tar')
        $details.repair = Invoke-Msiexec "/i `"$Msi`" REINSTALL=ALL REINSTALLMODE=omus" 'other-handlers-repair'
        Assert ($details.repair.exit_code -eq 0) "The repair returned $($details.repair.exit_code)."
        & $expect 'The repair' 'user' @('.7z', '.rar', '.tar')
        # The machine's handler goes: a repair registers .rar for the user.
        Remove-Handler 'machine' '.rar'
        $held = @(@('user', '.7z'), $later)
        $details.repair_after_removal = Invoke-Msiexec "/i `"$Msi`" REINSTALL=ALL REINSTALLMODE=omus" 'other-handlers-repair-again'
        Assert ($details.repair_after_removal.exit_code -eq 0) "The second repair returned $($details.repair_after_removal.exit_code)."
        & $expect 'The second repair' 'user' @('.7z', '.tar')
        $details.uninstall = Invoke-Msiexec "/x `"$Msi`"" 'other-handlers-uninstall'
        Assert ($details.uninstall.exit_code -eq 0) "Uninstallation returned $($details.uninstall.exit_code)."
        foreach ($place in $held) {
            Assert ((Get-Handler $place[0] $place[1]) -eq $other) "The uninstallation removed another program's handler of $($place[1])."
        }
        # For all users, only the machine's handlers count.
        Set-Handler 'machine' '.rar' $other
        $held = @(@('user', '.7z'), $later, @('machine', '.rar'))
        $details.machine = Invoke-Msiexec "/i `"$Msi`" MSIINSTALLPERUSER=`"`"" 'other-handlers-machine'
        Assert ($details.machine.exit_code -eq 0) "The per-machine installation returned $($details.machine.exit_code)."
        & $expect 'The per-machine installation' 'machine' @('.rar')
        $details.machine_uninstall = Invoke-Msiexec "/x `"$Msi`"" 'other-handlers-machine-uninstall'
        Assert ($details.machine_uninstall.exit_code -eq 0) "The per-machine uninstallation returned $($details.machine_uninstall.exit_code)."
        foreach ($place in $held) {
            Assert ((Get-Handler $place[0] $place[1]) -eq $other) "The per-machine uninstallation removed another program's handler of $($place[1])."
        }
    } finally {
        foreach ($place in $foreign + , $later) {
            if ((Get-Handler $place[0] $place[1]) -eq $other) { Remove-Handler $place[0] $place[1] }
        }
    }
    Assert-NotInstalled
    Compare-Previews $PreviewsBefore 'The check'
    $details
}

# The upgrade arrives while File Explorer shows a preview, whose host holds
# the library open.
Invoke-Check 'explorer-previews-installed' {
    if ($NoDesktop) { return [ordered]@{ skipped = 'no interactive desktop' } }
    $older = Invoke-Msiexec "/i `"$OlderMsi`"" 'explorer-older'
    Assert ($older.exit_code -eq 0) "Installation returned $($older.exit_code)."
    # A legacy per-user installation had documents but no style choice.
    # An upgrade should install the new default rather than pinning those.
    $iconKey = 'HKCU:\Software\Classes\ArcForge.zip\DefaultIcon'
    $oldIcon = Get-Value $iconKey ''
    Assert ($oldIcon.EndsWith(',-201')) 'Fresh installs must use zipped folders.'
    Set-Item -LiteralPath $iconKey -Value ($oldIcon -replace ',-201$', ',-101')
    Remove-ItemProperty -LiteralPath 'HKCU:\Software\Stokaro\ArcForge' -Name 'ArchiveIconStyles'
    $seen = Test-ExplorerPreview 'user' $UserPrograms "/i `"$Msi`""
    Compare-Inventory (Get-Inventory $UserPrograms) $BundleInventory
    Assert-Registered 'user' ($UserPrograms + '\') | Out-Null
    $remove = Invoke-Msiexec "/x `"$Msi`"" 'explorer-uninstall'
    Assert ($remove.exit_code -eq 0) "Uninstallation returned $($remove.exit_code)."
    Assert-Removed $UserPrograms $UserShortcut
    Compare-Previews $PreviewsBefore 'The uninstallation'
    $seen.uninstall = $remove
    $seen
}

Invoke-Check 'downgrade-refused' {
    $install = Invoke-Msiexec "/i `"$Msi`"" 'downgrade-base'
    Assert ($install.exit_code -eq 0) "Installation returned $($install.exit_code)."
    $run = Invoke-Msiexec "/i `"$OlderMsi`"" 'downgrade-attempt'
    Assert ($run.exit_code -eq 1603) "Installing an older version returned $($run.exit_code)."
    $log = Get-Content -LiteralPath (Join-Path $Output $run.log) -Raw
    Assert ($log -match 'A newer version of ArcForge is already installed') 'The log lacks the downgrade message.'
    Assert ((Get-Single).version -eq $Version) 'The newer version did not stay.'
    $remove = Invoke-Msiexec "/x `"$Msi`"" 'downgrade-cleanup'
    Assert ($remove.exit_code -eq 0) "Uninstallation returned $($remove.exit_code)."
    [ordered]@{ attempt = $run }
}

Invoke-Check 'failed-upgrade-rollback' {
    $older = Invoke-Msiexec "/i `"$OlderMsi`"" 'older-install'
    Assert ($older.exit_code -eq 0) "The older package returned $($older.exit_code)."
    $olderFiles = Get-Inventory $UserPrograms
    $run = Invoke-Msiexec "/i `"$FailingMsi`"" 'failing-upgrade'
    Assert ($run.exit_code -eq 1603) "The failing upgrade returned $($run.exit_code)."
    $product = Get-Single
    Assert ($product.version -eq $OlderVersion) "Version $($product.version) after the rollback, not $OlderVersion."
    Compare-Inventory (Get-Inventory $UserPrograms) $olderFiles
    Assert-Registered 'user' ($UserPrograms + '\') | Out-Null
    Assert ((Get-ShortcutTarget $UserShortcut) -eq (Join-Path $UserPrograms 'arcforge.exe')) 'The shortcut did not come back.'
    [ordered]@{ older = $older; failing_upgrade = $run; version_after = $product.version }
}

Invoke-Check 'upgrade-while-running' {
    $obsolete = Join-Path $UserPrograms 'obsolete-older-build.txt'
    Assert (Test-Path -LiteralPath $obsolete) 'The older package lacks its extra file.'
    New-Item -ItemType Directory -Force -Path (Split-Path $Settings) | Out-Null
    $marker = 'kept-by-the-msi-upgrade'
    $stored = if (Test-Path -LiteralPath $Settings) { Get-Content -LiteralPath $Settings -Raw | ConvertFrom-Json -AsHashtable } else { @{} }
    $stored['msi_lifecycle_marker'] = $marker
    $stored | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $Settings -Encoding utf8
    $running = $null
    if (-not $NoDesktop) {
        Add-OpenGl $UserPrograms
        $since = Get-Date
        Start-Desktop (Join-Path $UserPrograms 'arcforge.exe') | Out-Null
        $running = Find-Started $since $UserPrograms
        Assert ($null -ne $running) 'The older ArcForge did not start.'
        Assert ($null -ne (Wait-Window $running.Id { $_[3] -like '*ArcForge*' } 60)) 'The older ArcForge opened no window.'
        # Windows restarts only an application that ran for 60 seconds.
        $ran = ((Get-Date) - $running.StartTime).TotalSeconds
        if ($ran -lt 65) { Start-Sleep -Seconds ([int](65 - $ran)) }
    } else {
        Note 'upgrade-while-running: no desktop, so no running ArcForge during the upgrade.'
    }
    $since = Get-Date
    $run = Invoke-Msiexec "/i `"$Msi`"" 'upgrade'
    Assert ($run.exit_code -eq 0) "The upgrade returned $($run.exit_code); 3010 means a file in use waits for a restart."
    $product = Get-Single
    Assert ($product.version -eq $Version) "Version $($product.version) after the upgrade."
    Assert (-not (Test-Path -LiteralPath $obsolete)) 'The upgrade left the older version''s extra file.'
    $log = Get-Content -LiteralPath (Join-Path $Output $run.log)
    $restartManager = @($log | Where-Object { $_ -match 'RESTART MANAGER' } | ForEach-Object { $_.Trim() } | Select-Object -First 20)
    $details = [ordered]@{ upgrade = $run; restart_manager = $restartManager }
    if ($running) {
        if (-not $running.HasExited) { Assert-Closed $running 'The running ArcForge was not closed.' }
        $restarted = Find-Started $since $UserPrograms
        $details.closed_running_application = $true
        $details.restarted = $null -ne $restarted
        Assert ($null -ne $restarted) 'Restart Manager did not start ArcForge again.'
        $shown = Wait-StartedWindow $since $UserPrograms 60
        Assert ($null -ne $shown) 'The restarted ArcForge opened no window.'
        $details.restarted_title = $shown.window[3]
        $details.restarted_copies_running = $shown.running
    }
    # The restarted ArcForge holds the test's OpenGL library open.
    Stop-ArcForge
    Remove-OpenGl $UserPrograms
    Compare-Inventory (Get-Inventory $UserPrograms) $BundleInventory
    $kept = (Get-Content -LiteralPath $Settings -Raw | ConvertFrom-Json -AsHashtable)['msi_lifecycle_marker']
    Assert ($kept -eq $marker) 'The upgrade lost a setting.'
    $details.settings_kept = $true
    $details
}

Invoke-Check 'cli-path-opt-in' {
    $folder = $UserPrograms
    Assert (-not (Get-PathEntries 'User' | Where-Object { $_.TrimEnd('\') -eq $folder })) 'PATH lists ArcForge without the option.'
    $on = Invoke-Msiexec "/i `"$Msi`" ADD_CLI_TO_PATH=1 REINSTALL=ALL REINSTALLMODE=omus" 'path-on'
    Assert ($on.exit_code -eq 0) "Adding to PATH returned $($on.exit_code)."
    Assert (Get-PathEntries 'User' | Where-Object { $_.TrimEnd('\') -eq $folder }) 'PATH does not list ArcForge.'
    $environment = [Environment]::GetEnvironmentVariable('PATH', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('PATH', 'User')
    $found = & cmd.exe /d /c "set `"PATH=$environment`" && where afc"
    Assert ($LASTEXITCODE -eq 0 -and $found -like "$folder*") "A new shell does not find afc: $found"
    $off = Invoke-Msiexec "/i `"$Msi`" ADD_CLI_TO_PATH=0 REINSTALL=ALL REINSTALLMODE=omus" 'path-off'
    Assert ($off.exit_code -eq 0) "Removing from PATH returned $($off.exit_code)."
    Assert (-not (Get-PathEntries 'User' | Where-Object { $_.TrimEnd('\') -eq $folder })) 'PATH still lists ArcForge.'
    $remove = Invoke-Msiexec "/x `"$Msi`"" 'path-uninstall'
    Assert ($remove.exit_code -eq 0) "Uninstallation returned $($remove.exit_code)."
    Assert-Removed $UserPrograms $UserShortcut
    [ordered]@{ on = $on; where = "$found"; off = $off }
}

Invoke-Check 'path-entry-removed-on-uninstall' {
    $on = Invoke-Msiexec "/i `"$Msi`" ADD_CLI_TO_PATH=1" 'path-install'
    Assert ($on.exit_code -eq 0) "Installation returned $($on.exit_code)."
    Assert (Get-PathEntries 'User' | Where-Object { $_.TrimEnd('\') -eq $UserPrograms }) 'PATH does not list ArcForge.'
    $remove = Invoke-Msiexec "/x `"$Msi`"" 'path-install-uninstall'
    Assert ($remove.exit_code -eq 0) "Uninstallation returned $($remove.exit_code)."
    Assert-Removed $UserPrograms $UserShortcut
    [ordered]@{ install = $on; uninstall = $remove }
}

# A major upgrade from the older version, with nothing on its command line
# but the context, keeps the folder and the PATH entry chosen before.
# FindRelatedProducts finds only an installation of the same context, so
# the per-machine upgrade passes MSIINSTALLPERUSER="" as an administrator
# must.
function Test-UpgradeKeepsChoices([string]$Context, [string]$Folder) {
    $machine = $Context -eq 'machine'
    $perMachine = if ($machine) { ' MSIINSTALLPERUSER=""' } else { '' }
    $scope = if ($machine) { 'Machine' } else { 'User' }
    $shortcut = if ($machine) { $MachineShortcut } else { $UserShortcut }
    $default = if ($machine) { $MachinePrograms } else { $UserPrograms }
    $older = Invoke-Msiexec "/i `"$OlderMsi`"$perMachine ADD_CLI_TO_PATH=1 INSTALLFOLDER=`"$Folder`"" "$Context-older-with-choices"
    Assert ($older.exit_code -eq 0) "The older package returned $($older.exit_code)."
    $product = Get-Single
    Assert ($product.version -eq $OlderVersion -and $product.location.TrimEnd('\') -eq $Folder) "The older version $($product.version) went to $($product.location)."
    Assert (Get-PathEntries $scope | Where-Object { $_.TrimEnd('\') -eq $Folder }) "The older version did not add $Folder to the $scope PATH."
    # Reproduce a document preference in the user installation. Old
    # packages without the style marker are covered separately.
    $iconSeries = 2
    if (-not $machine) {
        $key = 'HKCU:\Software\Classes\ArcForge.zip\DefaultIcon'
        $defaultIcon = Get-Value $key ''
        Assert ($defaultIcon.EndsWith(',-201')) 'ZIP did not start as a zipped folder.'
        Set-Item -LiteralPath $key -Value ($defaultIcon -replace ',-201$', ',-101')
        $iconSeries = 1
    }
    $upgrade = Invoke-Msiexec "/i `"$Msi`"$perMachine" "$Context-upgrade-without-choices"
    Assert ($upgrade.exit_code -eq 0) "The upgrade returned $($upgrade.exit_code)."
    $product = Get-Single
    Assert ($product.version -eq $Version) "Version $($product.version) after the upgrade."
    Assert ($product.assignment -eq $(if ($machine) { '1' } else { '0' })) "Assignment type $($product.assignment) after the upgrade."
    Assert ($product.location.TrimEnd('\') -eq $Folder) "The upgrade moved ArcForge to $($product.location)."
    Compare-Inventory (Get-Inventory $Folder) $BundleInventory
    Assert (-not (Test-Path -LiteralPath $default)) "The upgrade installed to $default as well."
    $entries = @(Get-PathEntries $scope | Where-Object { $_.TrimEnd('\') -eq $Folder })
    Assert ($entries.Count -eq 1) "The $scope PATH lists $Folder $($entries.Count) times after the upgrade."
    Assert ((Get-ShortcutTarget $shortcut) -eq (Join-Path $Folder 'arcforge.exe')) 'The shortcut does not reach the kept folder.'
    Assert-Registered $Context ($Folder + '\') -IconSeries $iconSeries | Out-Null
    $remove = Invoke-Msiexec "/x `"$Msi`"" "$Context-upgrade-uninstall"
    Assert ($remove.exit_code -eq 0) "Uninstallation returned $($remove.exit_code)."
    Assert-Removed $Folder $shortcut
    [ordered]@{ folder = $Folder; older = $older; upgrade = $upgrade; location = $product.location; path_entries = $entries.Count; uninstall = $remove }
}

Invoke-Check 'upgrade-keeps-folder-and-path' {
    Test-UpgradeKeepsChoices 'user' (Join-Path $env:LOCALAPPDATA 'ArcForge Обновление 更新')
}

Invoke-Check 'per-machine-upgrade-keeps-folder-and-path' {
    Test-UpgradeKeepsChoices 'machine' (Join-Path $env:ProgramFiles 'ArcForge Обновление 更新')
}

# Windows creates Applications\arcforge.exe with an open command when the
# user browses to a portable arcforge.exe in Open with, and a default the
# user chose may name it. Installing and removing the package keeps it.
Invoke-Check 'portable-registration-kept' {
    $key = 'HKCU:\Software\Classes\Applications\arcforge.exe'
    Assert (-not (Test-Path -LiteralPath $key)) 'Applications\arcforge.exe exists before the check.'
    $portable = "`"$env:LOCALAPPDATA\Portable ArcForge Переносной\arcforge.exe`" `"%1`""
    try {
        New-Item -Path "$key\shell\open\command" -Force | Out-Null
        Set-Item -LiteralPath "$key\shell\open\command" -Value $portable
        $install = Invoke-Msiexec "/i `"$Msi`"" 'portable-registration-install'
        Assert ($install.exit_code -eq 0) "Installation returned $($install.exit_code)."
        Assert ((Get-Value "$key\shell\open\command" '') -eq $portable) 'The installation changed the portable open command.'
        Assert ((Get-Value $key 'FriendlyAppName') -eq 'ArcForge') 'The installation did not name ArcForge for Open with.'
        $remove = Invoke-Msiexec "/x `"$Msi`"" 'portable-registration-uninstall'
        Assert ($remove.exit_code -eq 0) "Uninstallation returned $($remove.exit_code)."
        Assert-NotInstalled
        Assert ((Get-Value "$key\shell\open\command" '') -eq $portable) 'The uninstallation removed or changed the portable open command.'
        $left = @(@(Get-ValueNames $key) + @(Get-ValueNames "$key\SupportedTypes") + @(Get-ValueNames "$key\DefaultIcon"))
        Assert ($left.Count -eq 0) "The uninstallation left values in Applications\arcforge.exe: $($left -join ', ')"
        $subkeys = @(Get-ChildItem -LiteralPath $key | ForEach-Object { $_.PSChildName })
        [ordered]@{ install = $install; uninstall = $remove; command_kept = $true; subkeys_after = $subkeys }
    } finally {
        if (Test-Path -LiteralPath $key) { Remove-Item -LiteralPath $key -Recurse -Force }
    }
    Assert-Removed $UserPrograms $UserShortcut
}

Invoke-Check 'per-machine-install' {
    $run = Invoke-Msiexec "/i `"$Msi`" MSIINSTALLPERUSER=`"`"" 'per-machine-install'
    Assert ($run.exit_code -eq 0) "Installation returned $($run.exit_code)."
    $product = Get-Single
    Assert ($product.assignment -eq '1') "Assignment type $($product.assignment), not per-machine."
    Assert ($product.location.TrimEnd('\') -eq $MachinePrograms) "Installed to $($product.location)."
    Compare-Inventory (Get-Inventory $MachinePrograms) $BundleInventory
    Assert-InstallerHandler
    Assert ((Get-ShortcutTarget $MachineShortcut) -eq (Join-Path $MachinePrograms 'arcforge.exe')) 'The all-users shortcut is missing or wrong.'
    Assert (-not (Test-Path -LiteralPath $UserShortcut)) 'A per-machine installation added a per-user shortcut.'
    $values = Assert-Registered 'machine' ($MachinePrograms + '\')
    $decided = @(Assert-DefaultsKept $Before (Get-Associations) 'The per-machine installation')
    $cli = Test-ArchiveWorkflow $MachinePrograms
    $explorer = if ($NoDesktop) { $null } else { Test-ExplorerPreview 'machine' $MachinePrograms }
    $remove = Invoke-Msiexec "/x `"$Msi`"" 'per-machine-uninstall'
    Assert ($remove.exit_code -eq 0) "Uninstallation returned $($remove.exit_code)."
    Assert-Removed $MachinePrograms $MachineShortcut
    Assert-DefaultsKept $Before (Get-Associations) 'The per-machine uninstallation' -Exact | Out-Null
    Compare-Previews $PreviewsBefore 'The per-machine uninstallation'
    [ordered]@{ install = $run; product = $product; registry_values = $values; opens_in_arcforge = $decided; cli = $cli; explorer = $explorer; uninstall = $remove }
}

# Windows Installer upgrades only within one context, so a per-user
# installation of a new version beside a per-machine one would be a second
# installation. (The same package again is maintenance of the per-machine
# one: Windows finds its product code installed.)
Invoke-Check 'per-user-refused-beside-per-machine' {
    $machine = Invoke-Msiexec "/i `"$OlderMsi`" MSIINSTALLPERUSER=`"`"" 'machine-before-user'
    Assert ($machine.exit_code -eq 0) "The older per-machine installation returned $($machine.exit_code)."
    $run = Invoke-Msiexec "/i `"$Msi`"" 'user-beside-machine'
    Assert ($run.exit_code -eq 1603) "A per-user installation beside the per-machine one returned $($run.exit_code)."
    $log = Get-Content -LiteralPath (Join-Path $Output $run.log) -Raw
    Assert ($log -match [regex]::Escape('run the installer as an administrator with MSIINSTALLPERUSER=""')) 'The log lacks the launch condition''s message.'
    $product = Get-Single
    Assert ($product.assignment -eq '1' -and $product.version -eq $OlderVersion) "Installed after the refusal: version $($product.version), assignment type $($product.assignment)."
    Assert (-not (Test-Path -LiteralPath $UserPrograms)) 'The refused installation left a per-user folder.'
    Assert (-not (Test-Path -LiteralPath $UserShortcut)) 'The refused installation left a per-user shortcut.'
    $remove = Invoke-Msiexec "/x `"$OlderMsi`"" 'machine-before-user-uninstall'
    Assert ($remove.exit_code -eq 0) "Uninstallation returned $($remove.exit_code)."
    Assert-Removed $MachinePrograms $MachineShortcut
    [ordered]@{ per_machine = $machine; per_user_attempt = $run; uninstall = $remove }
}

Invoke-Check 'non-ascii-install-path' {
    $folder = Join-Path $env:LOCALAPPDATA 'Arc Forge Тест 测试'
    $run = Invoke-Msiexec "/i `"$Msi`" INSTALLFOLDER=`"$folder`"" 'non-ascii-install'
    Assert ($run.exit_code -eq 0) "Installation returned $($run.exit_code)."
    $product = Get-Single
    Assert ($product.location.TrimEnd('\') -eq $folder) "Installed to $($product.location)."
    Compare-Inventory (Get-Inventory $folder) $BundleInventory
    Assert ((Get-ShortcutTarget $UserShortcut) -eq (Join-Path $folder 'arcforge.exe')) 'The shortcut does not reach the chosen folder.'
    Assert-Registered 'user' ($folder + '\') | Out-Null
    $cli = Test-ArchiveWorkflow $folder
    $window = $null
    if (-not $NoDesktop) {
        Add-OpenGl $folder
        $since = Get-Date
        Start-Desktop (Join-Path $folder 'arcforge.exe') "-- `"$Archive`"" | Out-Null
        $process = Find-Started $since $folder
        Assert ($null -ne $process) 'ArcForge did not start from the chosen folder.'
        $window = Wait-Window $process.Id { $_[3] -like "*$(Split-Path -Leaf $Archive)*" } 60
        Assert ($null -ne $window) 'ArcForge from the chosen folder showed no archive.'
        Save-Capture $window[0] '07-non-ascii-install-path' 'ArcForge installed under a folder with spaces, Cyrillic and Chinese, showing a Cyrillic archive name' -Fit
        Stop-ArcForge
        Remove-OpenGl $folder
    }
    $remove = Invoke-Msiexec "/x `"$Msi`"" 'non-ascii-uninstall'
    Assert ($remove.exit_code -eq 0) "Uninstallation returned $($remove.exit_code)."
    Assert-Removed $folder $UserShortcut
    [ordered]@{ folder = $folder; install = $run; cli = $cli; window = if ($window) { $window[3] } else { $null } }
}

# A standard account installs per user without elevation: msiexec cannot
# show a UAC prompt in /qn, so a per-machine step would fail with 1925.
Invoke-Check 'standard-user-no-elevation' {
    if ($NoDesktop) { return [ordered]@{ skipped = 'no interactive desktop for the account''s logon' } }
    $name = 'afmsi' + (Get-Random -Maximum 99999)
    # 14 characters: net.exe asks for confirmation above that.
    $plain = 'Af!' + [guid]::NewGuid().ToString('N').Substring(0, 11)
    # net.exe rather than the LocalAccounts cmdlets, which can hang in a
    # container. A new local account is a member of Users only.
    $created = & net.exe user $name $plain /add /expires:never /passwordchg:no 2>&1
    Assert ($LASTEXITCODE -eq 0) "Creating the test account failed: $created"
    $credential = [pscredential]::new($name, (ConvertTo-SecureString $plain -AsPlainText -Force))
    $shared = Join-Path $env:PUBLIC "arcforge-msi-$name"
    # Windows Server refuses non-managed installations by standard users:
    # without the DisableMSI policy it behaves as 1. Windows 10 and 11 allow
    # them. On a server the check sets the client rule, 0, and restores the
    # policy afterwards.
    $policyKey = 'HKLM:\Software\Policies\Microsoft\Windows\Installer'
    $policyKeyExisted = Test-Path -LiteralPath $policyKey
    $policyBefore = Get-Value $policyKey 'DisableMSI'
    $server = (Get-CimInstance Win32_OperatingSystem).ProductType -ne 1
    try {
        if ($server) {
            if (-not $policyKeyExisted) { New-Item -Force -Path $policyKey | Out-Null }
            New-ItemProperty -LiteralPath $policyKey -Name 'DisableMSI' -PropertyType DWord -Value 0 -Force | Out-Null
        }
        $group = ([Security.Principal.SecurityIdentifier]'S-1-5-32-544').Translate([Security.Principal.NTAccount]).Value.Split('\')[-1]
        $administrators = ([ADSI]"WinNT://./$group,group").Invoke('Members') |
            ForEach-Object { $_.GetType().InvokeMember('Name', 'GetProperty', $null, $_, $null) }
        Assert (@($administrators) -notcontains $name) 'The test account is an administrator.'
        New-Item -ItemType Directory -Path $shared | Out-Null
        # The account writes its logs here.
        $acl = Get-Acl -LiteralPath $shared
        $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($name, 'Modify', 'ContainerInherit,ObjectInherit', 'None', 'Allow'))
        Set-Acl -LiteralPath $shared -AclObject $acl
        $copy = Join-Path $shared 'arcforge.msi'
        Copy-Item -LiteralPath $Msi -Destination $copy
        $run = Invoke-MsiexecAs "/i `"$copy`"" 'standard-user-install' $credential $shared
        Assert ($run.exit_code -eq 0) "The standard account's installation returned $($run.exit_code)."
        $userProfile = (Get-CimInstance Win32_UserProfile | Where-Object { $_.LocalPath -like "*\$name*" } | Select-Object -First 1).LocalPath
        $folder = Join-Path $userProfile 'AppData\Local\Programs\ArcForge'
        Assert (Test-Path -LiteralPath (Join-Path $folder 'arcforge.exe')) "No per-user files in $folder"
        Assert (-not (Test-Path -LiteralPath $MachinePrograms)) 'The standard account wrote Program Files.'
        $remove = Invoke-MsiexecAs "/x `"$copy`"" 'standard-user-uninstall' $credential $shared
        Assert ($remove.exit_code -eq 0) "The standard account's uninstallation returned $($remove.exit_code)."
        Assert (-not (Test-Path -LiteralPath $folder)) 'The standard account''s installation folder remains.'
        $policy = if ($server) { "Windows Server: DisableMSI $(if ($null -eq $policyBefore) { 'not set' } else { $policyBefore }), set to 0 for this check" } else { 'Windows client rule' }
        [ordered]@{ install = $run; uninstall = $remove; folder = $folder; groups = @('Users'); administrator = $false; installer_policy = $policy }
    } finally {
        if ($server) {
            if ($null -ne $policyBefore) {
                New-ItemProperty -LiteralPath $policyKey -Name 'DisableMSI' -PropertyType DWord -Value $policyBefore -Force | Out-Null
            } elseif ($policyKeyExisted) {
                Remove-ItemProperty -LiteralPath $policyKey -Name 'DisableMSI' -ErrorAction SilentlyContinue
            } else {
                Remove-Item -LiteralPath $policyKey -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
        Remove-Item -LiteralPath $shared -Recurse -Force -ErrorAction SilentlyContinue
        & net.exe user $name /delete | Out-Null
        # Windows unloads the account's profile a moment after its last process.
        foreach ($attempt in 1..30) {
            $profiles = @(Get-CimInstance Win32_UserProfile | Where-Object { $_.LocalPath -like "*\$name*" })
            if ($profiles.Count -eq 0) { break }
            $profiles | Where-Object { -not $_.Loaded } | Remove-CimInstance -ErrorAction SilentlyContinue
            Start-Sleep -Seconds 1
        }
    }
}

Invoke-Check 'machine-state-restored' {
    $after = Get-Associations
    Save-Json $after 'associations-final.json'
    Assert-DefaultsKept $Before $after 'The whole run' -Exact | Out-Null
    Assert-Unregistered
    Compare-Previews $PreviewsBefore 'The whole run'
    $problems = @(Restore-SavedState)
    $script:Restored = $true
    Assert ($problems.Count -eq 0) "Restoring the saved state failed: $($problems -join '; ')"
    $restored = Get-Associations
    Save-Json $restored 'associations-restored.json'
    Assert-DefaultsKept $Baseline $restored 'Restoring the saved keys' -Exact | Out-Null
    [ordered]@{ zip_progid_with_competitor = $after['.zip'].progid; zip_progid_restored = $restored['.zip'].progid; keys = @($SavedKeys.Keys) }
}
} finally {
    # Whatever stopped the run, nothing of it stays on the machine.
    Get-Process -Name arcforge -ErrorAction SilentlyContinue | ForEach-Object { $_.Kill(); $_.WaitForExit(10000) | Out-Null }
    try {
        foreach ($code in @(if ($UpgradeCode) { [ArcForgeMsi]::Related($UpgradeCode) })) {
            Note "Removing ArcForge $code, which the run left installed."
            $script:Failed = $true
            Invoke-Msiexec "/x $code" 'final-cleanup' | Out-Null
        }
    } catch { Note "Final cleanup: $($_.Exception.Message)" }
    if (-not $script:Restored) {
        $problems = @(Restore-SavedState)
        foreach ($problem in $problems) { Note "Restoring the saved state: $problem"; $script:Failed = $true }
    }
    Remove-Item -LiteralPath $Documents -Recurse -Force -ErrorAction SilentlyContinue
    if ($SavedRecovery -and (Test-Path -LiteralPath $SavedRecovery)) {
        # Never delete the user's recovery folder.
        Note "ArcForge's recovery folder could not be put back; it is kept in $Saved."
        $script:Failed = $true
    } else {
        Remove-Item -LiteralPath $Saved -Recurse -Force -ErrorAction SilentlyContinue
    }
    Save-Report
}
if ($script:Failed) {
    $failed = @($Report.checks | Where-Object { $_.status -eq 'failed' } | ForEach-Object { $_.name })
    throw "MSI lifecycle checks failed: $($failed -join ', '). See $ReportPath."
}
Write-Host "MSI lifecycle checks passed. Report: $ReportPath"
