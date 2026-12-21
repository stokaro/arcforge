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
    [ComImport, Guid("e357fccd-a995-4576-b01f-234630154e96"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IProvider {
        void GetThumbnail(uint edge, out IntPtr bitmap, out uint alpha);
    }
    [ComImport, Guid("b824b49d-22ac-4161-ac8a-9916e8fa3f7f"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IInitializeWithStream {
        void Initialize([MarshalAs(UnmanagedType.Interface)] System.Runtime.InteropServices.ComTypes.IStream stream, uint access);
    }
    [DllImport("shlwapi.dll", CharSet=CharSet.Unicode, PreserveSig=false)]
    static extern void SHCreateStreamOnFileW(string path, uint flags, out System.Runtime.InteropServices.ComTypes.IStream stream);
    [DllImport("shlwapi.dll", CharSet=CharSet.Unicode, PreserveSig=false)]
    static extern void AssocQueryStringW(uint flags, uint kind, string suffix, string extra, System.Text.StringBuilder clsid, ref uint count);
    [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr bitmap);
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

# Explorer's interactive query runs in the separate desktop replay.
# Search this exact folder from the standard account with Windows Search
# AQS as well. Do not opt a private archive into persistent indexing.
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$folderType = [Windows.Storage.StorageFolder,Windows.Storage,ContentType=WindowsRuntime]
$fileType = [Windows.Storage.StorageFile,Windows.Storage,ContentType=WindowsRuntime]
$filesType = [type]::GetType('System.Collections.Generic.IReadOnlyList`1').MakeGenericType($fileType)
$collectionType = [type]::GetType('System.Collections.Generic.IReadOnlyCollection`1').MakeGenericType($fileType)
$asTask = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.IsGenericMethod -and $_.GetParameters().Length -eq 1 -and
    $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
} | Select-Object -First 1
function Read-SearchOperation($Operation, [type]$ResultType) {
    $task = $asTask.MakeGenericMethod($ResultType).Invoke($null, @($Operation))
    if (-not $task.Wait(15000)) { throw 'Windows Storage Search timed out.' }
    return ,$task.GetAwaiter().GetResult()
}
$folder = Read-SearchOperation ($folderType::GetFolderFromPathAsync($Path)) $folderType
foreach ($query in 'Welcome.txt', 'Absent.txt') {
    $options = [Windows.Storage.Search.QueryOptions,Windows.Storage.Search,ContentType=WindowsRuntime]::new()
    $options.FolderDepth = [Windows.Storage.Search.FolderDepth,Windows.Storage.Search,ContentType=WindowsRuntime]::Deep
    $options.IndexerOption = [Windows.Storage.Search.IndexerOption,Windows.Storage.Search,ContentType=WindowsRuntime]::UseIndexerWhenAvailable
    $options.ApplicationSearchFilter = 'System.FileName:="' + $query + '"'
    $result = $folder.CreateFileQueryWithOptions($options)
    # Windows PowerShell projects a WinRT vector as a COM object. Read its
    # typed collection interfaces even for zero and one search result.
    $task = $asTask.MakeGenericMethod($filesType).Invoke($null, @($result.GetFilesAsync()))
    if (-not $task.Wait(15000)) { throw 'Windows Storage Search timed out.' }
    $found = $task.GetAwaiter().GetResult()
    $count = $collectionType.GetProperty('Count').GetValue($found, $null)
    Write-Host "Windows Search AQS for $query found $count files."
    if ($query -eq 'Absent.txt') {
        if ($count -ne 0) { throw 'The negative query returned files.' }
    } else {
        $expected = Join-Path $Path 'Notes\Welcome.txt'
        if ($count -ne 1) { throw 'Expected exactly one projected file.' }
        $file = $filesType.GetProperty('Item').GetValue($found, [object[]]@(0))
        $itemType = [Windows.Storage.IStorageItem,Windows.Storage,ContentType=WindowsRuntime]
        $actual = $itemType.GetProperty('Path').GetValue($file, $null)
        Write-Host "The query located '$actual', expected '$expected'."
        if ($actual -ne $expected) {
            throw 'Windows Search did not return the projected member.'
        }
        $original = [Text.Encoding]::ASCII.GetBytes("unmodified`n")
        if ([Convert]::ToBase64String([IO.File]::ReadAllBytes($actual)) -cne [Convert]::ToBase64String($original)) {
            throw 'The projected file returned by Search has unexpected bytes.'
        }
    }
}
Write-Host 'Windows Search found the expected path as a standard user.'
if ($photoError) { throw $photoError }
