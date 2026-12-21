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
    interface IItem {}
    [ComImport, Guid("091162a4-bc96-411f-aae8-c5122cd03363"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface ISharedBitmap {
        void GetSharedBitmap(out IntPtr bitmap);
    }
    [ComImport, Guid("f676c15d-596a-4ce2-8234-33996f445db1"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface ICache {
        void GetThumbnail(IItem item, uint edge, uint flags, out ISharedBitmap bitmap,
                          IntPtr cacheFlags, IntPtr thumbnailId);
    }
    [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig=false)]
    static extern void SHCreateItemFromParsingName(string path, IntPtr context, ref Guid iid,
        [MarshalAs(UnmanagedType.Interface)] out IItem item);
    public static int Thumbnail(string path) {
        IItem item;
        Guid id = typeof(IItem).GUID;
        SHCreateItemFromParsingName(path, IntPtr.Zero, ref id, out item);
        Guid clsid = new Guid("50ef4544-ac9f-4a8e-b21b-8a26180db13f");
        ICache cache = (ICache)Activator.CreateInstance(Type.GetTypeFromCLSID(clsid));
        ISharedBitmap shared = null;
        try {
            // WTS_FORCEEXTRACTION asks the shell for the hydrated image
            // itself. A cached type icon cannot satisfy the pixel check.
            cache.GetThumbnail(item, 128, 4, out shared, IntPtr.Zero, IntPtr.Zero);
            IntPtr handle;
            shared.GetSharedBitmap(out handle);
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
            if (shared != null) Marshal.ReleaseComObject(shared);
            Marshal.ReleaseComObject(cache);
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
$url = 'search-ms:query=Welcome&crumb=location:' + [Uri]::EscapeDataString($Path)
$results = $shell.NameSpace($url)
if (-not $results) { throw 'Cannot create an Explorer search folder.' }
$deadline = (Get-Date).AddSeconds(30)
do {
    $items = @($results.Items())
    foreach ($item in $items) {
        if ($item.Path -eq (Join-Path $Path 'Notes\Welcome.txt')) {
            Write-Host 'Windows Search found the expected path as a standard user.'
            if ($photoError) { throw $photoError }
            exit 0
        }
    }
    Start-Sleep -Milliseconds 300
} while ((Get-Date) -lt $deadline)
throw "Windows Search returned $($items.Count) results without the projected member."
