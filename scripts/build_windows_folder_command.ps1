# Build the optional Windows 11 Explorer command from *unsigned* development
# inputs. All edits happen in a new staging directory. This script neither
# installs a certificate nor signs or registers anything on this computer.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Library,
    [Parameter(Mandatory)][string]$Publisher,
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+\.\d+$')][string]$Version,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (Test-Path -LiteralPath $Output) { throw 'Choose a new staging folder.' }
foreach ($inputFile in $Application, $Library) {
    if ((Get-AuthenticodeSignature -LiteralPath $inputFile).Status -ne 'NotSigned') {
        throw 'Use unsigned inputs. Add the identity before signing the staged binaries.'
    }
}
$sdkRoot = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Windows Kits\10\bin'
$tools = Get-ChildItem -LiteralPath $sdkRoot -Directory |
    Where-Object { $_.Name -match '^10\.0\.\d+\.0$' } |
    Sort-Object { [Version]$_.Name } -Descending |
    ForEach-Object { Join-Path $_.FullName 'x64' } |
    Where-Object { (Test-Path -LiteralPath "$_\makeappx.exe") -and (Test-Path -LiteralPath "$_\mt.exe") } |
    Select-Object -First 1
if (-not $tools) { throw 'Install the Windows 11 SDK packaging and manifest tools.' }
$root = (New-Item -ItemType Directory -Path $Output).FullName
$content = [IO.Directory]::CreateDirectory((Join-Path $root 'external')).FullName
$assets = [IO.Directory]::CreateDirectory((Join-Path $content 'Assets')).FullName
$manifest = [IO.Directory]::CreateDirectory((Join-Path $root 'identity')).FullName
$exe = Join-Path $content 'arcforge.exe'
Copy-Item -LiteralPath $Application -Destination $exe
Copy-Item -LiteralPath $Library -Destination (Join-Path $content 'arcforge_folder_command.dll')
$repo = Split-Path -Parent $PSScriptRoot
$icons = Join-Path $repo 'assets\brand\hicolor'
foreach ($asset in @(@(64, 'StoreLogo'), @(256, 'Square150x150Logo'), @(48, 'Square44x44Logo'))) {
    Copy-Item -LiteralPath "$icons\$($asset[0]).png" -Destination "$assets\$($asset[1]).png"
}
# The package references external files, so only its manifest goes inside
# the MSIX. Its publisher must match the signing certificate's subject.
$template = Join-Path $repo 'integrations\windows\folder-command\AppxManifest.xml'
[xml]$xml = Get-Content -Raw -LiteralPath $template
$xml.Package.Identity.SetAttribute('Publisher', $Publisher)
$xml.Package.Identity.SetAttribute('Version', $Version)
$xml.Save((Join-Path $manifest 'AppxManifest.xml'))
[xml]$fusion = '<assembly manifestVersion="1.0" xmlns="urn:schemas-microsoft-com:asm.v1"><msix xmlns="urn:schemas-microsoft-com:msix.v1" /></assembly>'
$element = $fusion.DocumentElement.FirstChild
$element.SetAttribute('publisher', $Publisher)
$element.SetAttribute('packageName', $xml.Package.Identity.GetAttribute('Name'))
$element.SetAttribute('applicationId', $xml.Package.Applications.Application.GetAttribute('Id'))
$metadata = Join-Path $root 'desktop.manifest'
$fusion.Save($metadata)
# Merge, retaining ArcForge's Common Controls and DPI declarations.
& "$tools\mt.exe" -nologo "-inputresource:$exe;#1" -manifest $metadata "-outputresource:$exe;#1" | Out-Host
if ($LASTEXITCODE) { throw "mt failed with $LASTEXITCODE" }
$package = Join-Path $root 'ArcForge.FolderCommand.msix'
& "$tools\makeappx.exe" pack /nv /d $manifest /p $package | Out-Host
if ($LASTEXITCODE) { throw "MakeAppx failed with $LASTEXITCODE" }
[pscustomobject]@{
    ExternalLocation = $content
    Package = $package
    Name = $xml.Package.Identity.GetAttribute('Name')
    SignTool = Join-Path $tools 'signtool.exe'
}
