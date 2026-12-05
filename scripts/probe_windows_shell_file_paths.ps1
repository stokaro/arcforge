param([Parameter(Mandatory)][string]$Report)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:GITHUB_REF_NAME -ne 'probe/windows-shell-file-paths') {
    throw 'The probe requires its isolated GitHub-hosted Windows job.'
}

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ArcForgeShellPathProbe
{
    [DllImport("shell32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern int SHCreateItemFromParsingName(string path, IntPtr context,
        ref Guid iid, out IntPtr item);
    [DllImport("shell32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern IntPtr ILCreateFromPathW(string path);
    [DllImport("shell32.dll")] private static extern void ILFree(IntPtr list);
    [DllImport("ole32.dll")] private static extern int CoInitializeEx(IntPtr reserved, uint flags);
    [DllImport("ole32.dll")] private static extern void CoUninitialize();
    public static string Parse(string path)
    {
        int init = CoInitializeEx(IntPtr.Zero, 2);
        if (init < 0 && init != unchecked((int)0x80010106)) Marshal.ThrowExceptionForHR(init);
        try
        {
            var iid = new Guid("43826d1e-e718-42ee-bc55-a1e261c37bfe");
            int result = SHCreateItemFromParsingName(path, IntPtr.Zero, ref iid, out IntPtr item);
            if (item != IntPtr.Zero) Marshal.Release(item);
            return result.ToString("X8");
        }
        finally { if (init >= 0) CoUninitialize(); }
    }
    public static bool Pidl(string path)
    {
        IntPtr list = ILCreateFromPathW(path);
        if (list == IntPtr.Zero) return false;
        ILFree(list);
        return true;
    }
}
'@

$probeRoot = Join-Path $env:RUNNER_TEMP 'shell-path-fixture'
$names = [ordered]@{
    short = Join-Path $probeRoot 'Guide.txt'
    long = Join-Path (Join-Path $probeRoot ('Archív ' + ('x' * 160))) (('y' * 120) + '.txt')
}
$observations = foreach ($case in $names.GetEnumerator()) {
    $nativePath = $case.Value
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($nativePath))
    [IO.File]::WriteAllText($nativePath, 'Synthetic archive handoff text')
    $paths = [ordered]@{ dos = $nativePath; verbatim = '\\?\' + $nativePath }
    foreach ($shape in $paths.GetEnumerator()) {
        $path = $shape.Value
        [ordered]@{
            length_class = $case.Key
            syntax = $shape.Key
            path_chars = $path.Length
            file_exists = [IO.File]::Exists($path)
            shell_hresult = [ArcForgeShellPathProbe]::Parse($path)
            shell_id_list = [ArcForgeShellPathProbe]::Pidl($path)
        }
    }
}
$record = [ordered]@{
    build = [Environment]::OSVersion.Version.ToString()
    architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    observations = @($observations)
}
$text = $record | ConvertTo-Json -Depth 4
Set-Content -LiteralPath $Report -Value $text -Encoding utf8
$text
