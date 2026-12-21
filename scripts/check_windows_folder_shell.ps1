# Invoked inside the disposable non-administrator account by the folder test.
param([Parameter(Mandatory)][string]$Path)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$identity = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if ($identity.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'The shell checks require a standard user.'
}
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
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
    [ComImport, Guid("70629033-e363-4a28-a567-0db78006e6d7"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IItems {
        [PreserveSig] int Next(uint count, out IItem item, out uint fetched);
    }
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
    static object Bind(IItem item, string handlerId, Type type) {
        Guid handler = new Guid(handlerId), iid = type.GUID;
        object result;
        item.BindToHandler(IntPtr.Zero, ref handler, ref iid, out result);
        return result;
    }
    public static bool Search(string url, string expected) {
        // Enumerate the query through BHID_EnumItems. Shell.Application's
        // automation collection can be empty without a visible view.
        IItem folder = Parse(url);
        IItems results = null;
        try {
            results = (IItems)Bind(folder, "94f60519-2850-4924-aa5a-d15e84868039", typeof(IItems));
            for (int i = 0; i < 32; ++i) {
                IItem item;
                uint count;
                int hr = results.Next(1, out item, out count);
                if (hr < 0) Marshal.ThrowExceptionForHR(hr);
                if (count != 1) break;
                try {
                    string name;
                    item.GetDisplayName(0x80058000, out name);
                    if (String.Equals(name, expected, StringComparison.OrdinalIgnoreCase)) return true;
                } finally { Marshal.ReleaseComObject(item); }
            }
            return false;
        } finally {
            if (results != null) Marshal.ReleaseComObject(results);
            Marshal.ReleaseComObject(folder);
        }
    }
    public static int Thumbnail(string path) {
        IItem item = Parse(path);
        IProvider provider = null;
        IntPtr handle = IntPtr.Zero;
        try {
            // Use the shell's registered photo handler on the hydrated
            // file. The sync root has no remote thumbnail provider.
            provider = (IProvider)Bind(item, "7b2e650a-8e20-4f4a-b09e-6597afc72fb0", typeof(IProvider));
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
            Marshal.ReleaseComObject(item);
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
    Write-Host "Explorer shell listing and image thumbnail verified ($orange pixels)."
} catch {
    $photoError = $_
    Write-Host "Photo thumbnail request failed: $_"
}

# A scoped shell search can run without adding the directory to the
# permanent index. A successful result must be the projected path.
$scope = Join-Path $Path 'Notes'
$expected = Join-Path $scope 'Welcome.txt'
$url = 'search-ms:query=Welcome&crumb=location:' + [Uri]::EscapeDataString($scope)
if (-not [FolderPhoto]::Search($url, $expected)) { throw 'Windows Search did not return the projected member.' }
Write-Host 'Windows Search found the expected path as a standard user.'
if ($photoError) { throw $photoError }
