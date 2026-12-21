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
    [StructLayout(LayoutKind.Sequential)] struct Size { public int x, y; }
    [ComImport, Guid("bcc18b79-ba16-442f-80c4-8a59c30c463b"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IImageFactory {
        void GetImage(Size size, uint flags, out IntPtr bitmap);
    }
    [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig=false)]
    static extern void SHCreateItemFromParsingName(string path, IntPtr context, ref Guid iid,
        [MarshalAs(UnmanagedType.Interface)] out IImageFactory factory);
    [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr bitmap);
    public static int Thumbnail(string path) {
        IImageFactory factory;
        Guid id = typeof(IImageFactory).GUID;
        SHCreateItemFromParsingName(path, IntPtr.Zero, ref id, out factory);
        IntPtr handle = IntPtr.Zero;
        try {
            // SIIGBF_THUMBNAILONLY rules out the generic file type icon.
            factory.GetImage(new Size { x = 128, y = 128 }, 8, out handle);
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
            Marshal.ReleaseComObject(factory);
        }
    }
}
'@
$shell = New-Object -ComObject Shell.Application
$view = $shell.NameSpace($Path)
$picture = Join-Path $Path 'Pangolin.png'
if (-not $view -or $view.ParseName('Pangolin.png').Path -ne $picture) { throw 'Explorer cannot enumerate the projected photo.' }
if ((Get-FileHash -LiteralPath $picture).Hash -ne (Get-FileHash -LiteralPath '.\sample.png').Hash) { throw 'Photo bytes changed.' }
$orange = [FolderPhoto]::Thumbnail($picture)
if ($orange -lt 1000) { throw "Missing the orange photo thumbnail ($orange pixels)." }
Write-Host "Explorer shell listing and image thumbnail verified ($orange pixels)."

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
            exit 0
        }
    }
    Start-Sleep -Milliseconds 300
} while ((Get-Date) -lt $deadline)
throw "Windows Search returned $($items.Count) results without the projected member."
