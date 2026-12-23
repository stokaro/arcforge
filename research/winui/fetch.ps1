# Get the pinned parts of the Windows App SDK from nuget.org.
#
#   fetch.ps1 OUTPUT [-Runtime x64|arm64]
#
# OUTPUT/metadata gets the .winmd files. With -Runtime, OUTPUT/runtime gets the
# files that a program carries when it brings its own runtime.
param(
    [Parameter(Mandatory)][string]$Output,
    [ValidateSet('x64', 'arm64')][string]$Runtime
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem

$sdk = '2.7.2'
# SHA-256 of each package. A new version of the SDK needs new ones; a wrong
# one is in the error message.
$pinned = @{
    'Microsoft.WindowsAppSDK 2.7.2' = 'cb8d6ca32448c9e4cae374fa2fd85599221f8d816ed88bdf0399615b6a05133c'
    'Microsoft.WindowsAppSDK.Foundation 2.7.2' = 'a9adc6a1b868aa3ff4b726a27998f2c6d40de025ca3aa5f695d7d93b04062b38'
    'Microsoft.WindowsAppSDK.InteractiveExperiences 2.7.2' = '0c13e1aa123401481ae230b313d40304084002256013925aee96c89f372744b5'
    'Microsoft.WindowsAppSDK.WinUI 2.7.2' = '59eda5a550a80c0613d4ad8529b51241fbbbcec20da8a029fd9931e71f2b6435'
    'Microsoft.WindowsAppSDK.Runtime 2.7.2' = '635593bfb285050f72806e50fe2d0d29a2a4371bc89348c446df49dde91ad4a2'
}
$packages = [ordered]@{}

function Get-Package([string]$Name, [string]$Version) {
    $folder = Join-Path $Output "packages/$Name.$Version"
    if (Test-Path $folder) { return $folder }
    $id = $Name.ToLowerInvariant()
    $file = "$folder.zip"
    $null = New-Item -ItemType Directory -Force (Split-Path $file)
    $uri = "https://api.nuget.org/v3-flatcontainer/$id/$Version/$id.$Version.nupkg"
    Invoke-WebRequest -Uri $uri -OutFile $file
    $hash = (Get-FileHash $file -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($hash -ne $pinned["$Name $Version"]) { throw "$Name $Version has the SHA-256 $hash." }
    $packages["$Name $Version"] = [ordered]@{ bytes = (Get-Item $file).Length; sha256 = $hash }
    [IO.Compression.ZipFile]::ExtractToDirectory((Resolve-Path $file), $folder)
    Remove-Item $file
    $folder
}

$umbrella = Get-Package 'Microsoft.WindowsAppSDK' $sdk
[xml]$nuspec = Get-Content (Get-ChildItem $umbrella -Filter *.nuspec).FullName -Raw
$parts = @{}
foreach ($part in $nuspec.GetElementsByTagName('dependency')) {
    $parts[$part.id] = $part.version.Trim('[', ']', '(', ')').Split(',')[0]
}
$parts.GetEnumerator() | Sort-Object Name | ForEach-Object { "$($_.Name) $($_.Value)" }

$metadata = (New-Item -ItemType Directory -Force (Join-Path $Output 'metadata')).FullName
foreach ($name in 'Foundation', 'InteractiveExperiences', 'WinUI') {
    $id = "Microsoft.WindowsAppSDK.$name"
    $folder = Get-Package $id $parts[$id]
    # The packages hold the same metadata for several versions of Windows.
    Get-ChildItem $folder -Recurse -Filter *.winmd | Sort-Object FullName | ForEach-Object {
        Copy-Item $_.FullName (Join-Path $metadata $_.Name) -Force
    }
}

if ($Runtime) {
    $id = 'Microsoft.WindowsAppSDK.Runtime'
    $folder = Get-Package $id $parts[$id]
    $target = (New-Item -ItemType Directory -Force (Join-Path $Output 'runtime')).FullName
    $package = Get-ChildItem $folder -Recurse -Filter 'Microsoft.WindowsAppRuntime.2.msix' |
        Where-Object { $_.Directory.Name -eq "win10-$Runtime" }
    [IO.Compression.ZipFile]::ExtractToDirectory($package.FullName, $target)
}
$packages | ConvertTo-Json | Tee-Object (Join-Path $Output 'packages.json')
