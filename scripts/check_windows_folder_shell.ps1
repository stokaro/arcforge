# Invoked inside the disposable non-administrator account by the folder test.
param([Parameter(Mandatory)][string]$Path)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$identity = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if ($identity.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'The shell checks require a standard user.'
}
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Drawing,System.Windows.Forms -TypeDefinition @'
using System;
using System.Drawing;
using System.Runtime.InteropServices;
public static class FolderPhoto {
    [ComImport, Guid("43826d1e-e718-42ee-bc55-a1e261c37bfe"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IItem {
        void BindToHandler(IntPtr context, ref Guid handler, ref Guid iid, [MarshalAs(UnmanagedType.IUnknown)] out object result);
        void GetParent(out IItem item);
        void GetDisplayName(uint kind, [MarshalAs(UnmanagedType.LPWStr)] out string name);
    }
    [ComImport, Guid("e357fccd-a995-4576-b01f-234630154e96"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IProvider {
        void GetThumbnail(uint edge, out IntPtr bitmap, out uint alpha);
    }
    [ComImport, Guid("dfd3b6b5-c10c-4be9-85f6-a66969f402f6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IBrowser {
        void Initialize(IntPtr parent, ref Bounds rect, IntPtr settings);
        void Destroy();
        void SetRect();
        void SetPropertyBag();
        void SetEmptyText();
        void SetFolderSettings();
        void Advise();
        void Unadvise();
        void SetOptions(uint options);
        void GetOptions();
        void BrowseToIDList();
        void BrowseToObject([MarshalAs(UnmanagedType.IUnknown)] object target, uint flags);
        void FillFromObject();
        void RemoveAll();
        void GetCurrentView(ref Guid iid, [MarshalAs(UnmanagedType.Interface)] out IView view);
    }
    [StructLayout(LayoutKind.Sequential)] struct Bounds { public int left, top, right, bottom; }
    [ComImport, Guid("cde725b0-ccc9-4519-917e-325d72fab4ce"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IView {
        void GetCurrentViewMode();
        void SetCurrentViewMode();
        void GetFolder();
        void Item();
        void ItemCount(uint flags, out int count);
        void Items(uint flags, ref Guid iid, [MarshalAs(UnmanagedType.Interface)] out ISelection items);
    }
    [ComImport, Guid("b63ea76d-1f85-456f-a19c-48159efa858b"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface ISelection {
        void BindToHandler();
        void GetPropertyStore();
        void GetPropertyDescriptionList();
        void GetAttributes();
        void GetCount(out uint count);
        void GetItemAt(uint index, out IItem item);
    }
    [ComImport, Guid("b824b49d-22ac-4161-ac8a-9916e8fa3f7f"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IInitializeWithStream {
        void Initialize([MarshalAs(UnmanagedType.Interface)] System.Runtime.InteropServices.ComTypes.IStream stream, uint access);
    }
    [DllImport("shlwapi.dll", CharSet=CharSet.Unicode, PreserveSig=false)]
    static extern void SHCreateStreamOnFileW(string path, uint flags, out System.Runtime.InteropServices.ComTypes.IStream stream);
    [DllImport("shlwapi.dll", CharSet=CharSet.Unicode, PreserveSig=false)]
    static extern void AssocQueryStringW(uint flags, uint kind, string suffix, string extra, System.Text.StringBuilder clsid, ref uint count);
    [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig=false)]
    static extern void SHCreateItemFromParsingName(string path, IntPtr context, ref Guid iid,
        [MarshalAs(UnmanagedType.Interface)] out IItem item);
    [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr bitmap);
    static IItem Parse(string path) {
        IItem item;
        Guid id = typeof(IItem).GUID;
        SHCreateItemFromParsingName(path, IntPtr.Zero, ref id, out item);
        return item;
    }
    static bool Matches(IView view, string expected) {
        const uint all = 2; // SVGIO_ALLVIEW
        int total;
        view.ItemCount(all, out total);
        if (total <= 0) return false;
        Guid iid = typeof(ISelection).GUID;
        ISelection items;
        view.Items(all, ref iid, out items);
        try {
            uint count;
            items.GetCount(out count);
            for (uint i = 0; i < count; ++i) {
                IItem item;
                items.GetItemAt(i, out item);
                try {
                    string name;
                    item.GetDisplayName(0x80058000, out name);
                    if (String.Equals(name, expected, StringComparison.OrdinalIgnoreCase)) return true;
                } finally { Marshal.ReleaseComObject(item); }
            }
            return false;
        } finally { Marshal.ReleaseComObject(items); }
    }
    public static bool Search(string url, string expected) {
        // A search folder only starts enumerating when a Shell view hosts it.
        // Use the standard user's own view, never the runner's Explorer process.
        System.Windows.Forms.Application.SetUnhandledExceptionMode(
            System.Windows.Forms.UnhandledExceptionMode.ThrowException);
        using (var form = new System.Windows.Forms.Form()) {
            form.Text = "Archive folder search";
            form.ClientSize = new Size(720, 440);
            Console.WriteLine("Showing the Shell browser window.");
            form.Show();
            var rect = new Bounds { right = 720, bottom = 440 };
            var browser = (IBrowser)Activator.CreateInstance(Type.GetTypeFromCLSID(
                new Guid("71f96385-ddd6-48d3-a0c1-ae06e8b055fb")));
            Console.WriteLine("Created the Shell browser, parsing the query.");
            IItem folder = Parse(url);
            // Start one level up. The sought file must not be in the first
            // view. Only the second, asynchronous navigation runs a query.
            string root = System.IO.Path.GetDirectoryName(System.IO.Path.GetDirectoryName(expected));
            IItem parent = Parse(root);
            IView view = null;
            bool initialized = false;
            try {
                Console.WriteLine("Initializing the Shell browser.");
                browser.Initialize(form.Handle, ref rect, IntPtr.Zero);
                initialized = true;
                browser.SetOptions(0x80);
                Console.WriteLine("Opening the standard account's Explorer window.");
                browser.BrowseToObject(parent, 0);
                Guid id = typeof(IView).GUID;
                var wait = System.Diagnostics.Stopwatch.StartNew();
                bool searching = false;
                int nextReport = 0;
                while (wait.ElapsedMilliseconds < 30000) {
                    System.Windows.Forms.Application.DoEvents();
                    browser.GetCurrentView(ref id, out view);
                    if (searching) {
                        if (wait.ElapsedMilliseconds >= nextReport) {
                            int count;
                            view.ItemCount(2, out count);
                            Console.WriteLine("Windows Search view contains " + count + " items.");
                            nextReport += 5000;
                        }
                        if (Matches(view, expected)) return true;
                    }
                    if (!searching && Matches(view, System.IO.Path.Combine(root, "Pangolin.png"))) {
                        if (Matches(view, expected)) throw new InvalidOperationException("The file was visible before Search.");
                        Console.WriteLine("Saw the image in Explorer. Starting the scoped Windows search.");
                        // Release the first view before asking the browser to replace it.
                        Marshal.ReleaseComObject(view);
                        view = null;
                        browser.BrowseToObject(folder, 0);
                        Console.WriteLine("Windows Search navigation returned.");
                        searching = true;
                        continue;
                    }
                    Marshal.ReleaseComObject(view);
                    view = null;
                    System.Threading.Thread.Sleep(125);
                }
                return false;
            } finally {
                if (view != null) Marshal.ReleaseComObject(view);
                Console.WriteLine("Closing the Shell browser.");
                if (initialized) browser.Destroy();
                Console.WriteLine("Shell browser closed.");
                Marshal.ReleaseComObject(browser);
                Marshal.ReleaseComObject(parent);
                Marshal.ReleaseComObject(folder);
            }
        }
    }
    public static int Thumbnail(string path) {
        System.Runtime.InteropServices.ComTypes.IStream stream = null;
        IProvider provider = null;
        IntPtr handle = IntPtr.Zero;
        try {
            // Exercise the system's PNG handler with a Shell stream on the
            // actual placeholder. There is no remote thumbnail provider.
            uint length = 80;
            var id = new System.Text.StringBuilder((int)length);
            AssocQueryStringW(0, 16, ".png", typeof(IProvider).GUID.ToString("B"), id, ref length);
            Console.WriteLine("PNG thumbnail handler: " + id);
            provider = (IProvider)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid(id.ToString())));
            SHCreateStreamOnFileW(path, 64, out stream); // read, share deny none
            ((IInitializeWithStream)provider).Initialize(stream, 0);
            uint alpha;
            provider.GetThumbnail(128, out handle, out alpha);
            using (Bitmap picture = Image.FromHbitmap(handle)) {
                int orange = 0;
                for (int y = 0; y < picture.Height; y++)
                    for (int x = 0; x < picture.Width; x++) {
                        Color c = picture.GetPixel(x, y);
                        if (c.R > 155 && c.G < 190 && c.R > c.G && c.B < 96) orange++;
                    }
                return orange;
            }
        } finally {
            if (handle != IntPtr.Zero) DeleteObject(handle);
            if (provider != null) Marshal.ReleaseComObject(provider);
            if (stream != null) Marshal.ReleaseComObject(stream);
        }
    }
}
'@
$shell = New-Object -ComObject Shell.Application
$view = $shell.NameSpace($Path)
$picture = Join-Path $Path 'Pangolin.png'
if (-not $view -or $view.ParseName('Pangolin.png').Path -ne $picture) { throw 'Explorer cannot enumerate the projected photo.' }
if ((Get-FileHash -LiteralPath $picture).Hash -ne (Get-FileHash -LiteralPath '.\sample.png').Hash) { throw 'Photo bytes changed.' }
$photoError = $null
try {
    $orange = [FolderPhoto]::Thumbnail($picture)
    if ($orange -lt 1000) { throw "Missing the orange photo thumbnail ($orange pixels)." }
    Write-Host "Explorer shell listing and Windows PNG handler thumbnail verified ($orange pixels)."
} catch {
    $photoError = $_
    Write-Host "Photo thumbnail request failed: $_"
}

# A scoped shell search can run without adding the directory to the
# permanent index. A successful result must be the projected path.
$scope = $Path
$expected = Join-Path $scope 'Notes\Welcome.txt'
$url = 'search-ms:query=Welcome&crumb=location:' + [Uri]::EscapeDataString($scope)
if (-not [FolderPhoto]::Search($url, $expected)) { throw 'Windows Search did not return the projected member.' }
Write-Host 'Windows Search found the expected path as a standard user.'
if ($photoError) { throw $photoError }
