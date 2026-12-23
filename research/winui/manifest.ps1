# Write the manifest part that names the classes of a runtime beside the program.
#
#   manifest.ps1 RUNTIME OUTPUT
param(
    [Parameter(Mandatory)][string]$Runtime,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
[xml]$package = Get-Content -LiteralPath (Join-Path $Runtime 'AppxManifest.xml') -Raw
$lines = [Collections.Generic.List[string]]::new()
$lines.Add('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>')
$lines.Add('<assembly manifestVersion="1.0" xmlns="urn:schemas-microsoft-com:asm.v1"' +
    ' xmlns:asmv3="urn:schemas-microsoft-com:asm.v3" xmlns:winrt="urn:schemas-microsoft-com:winrt.v1">')
foreach ($server in $package.GetElementsByTagName('InProcessServer')) {
    if (-not (Test-Path -LiteralPath (Join-Path $Runtime $server.Path))) { continue }
    $lines.Add("<asmv3:file name=`"$($server.Path)`">")
    foreach ($class in $server.GetElementsByTagName('ActivatableClass')) {
        $lines.Add("<winrt:activatableClass name=`"$($class.ActivatableClassId)`" threadingModel=`"both`"/>")
    }
    $lines.Add('</asmv3:file>')
}
$lines.Add('</assembly>')
[IO.File]::WriteAllLines($Output, $lines)
"$($lines.Count) lines in $Output"
