# Print what Windows reads from the version resources of arcforge.exe and
# afc.exe: FileVersionInfo, and the properties File Explorer shows in the
# Details of a file's Properties (the shell's own columns).
param(
    [Parameter(Mandatory)][string]$Folder,
    [Parameter(Mandatory)][string]$Output
)

$null = New-Item -ItemType Directory -Force -Path $Output
$lines = [Collections.Generic.List[string]]::new()
$report = [ordered]@{}
$shell = New-Object -ComObject Shell.Application
foreach ($name in 'arcforge.exe', 'afc.exe') {
    $file = Get-Item -LiteralPath (Join-Path $Folder $name)
    $info = $file.VersionInfo
    $lines.Add("== $name, $($file.Length) bytes, SHA-256 $((Get-FileHash -LiteralPath $file.FullName).Hash.ToLowerInvariant())")
    $lines.Add(($info | Format-List * | Out-String -Width 200).Trim())
    $shellFolder = $shell.Namespace($file.DirectoryName)
    $item = $shellFolder.ParseName($file.Name)
    $details = [ordered]@{}
    for ($column = 0; $column -lt 400; $column++) {
        $header = $shellFolder.GetDetailsOf($null, $column)
        if (-not $header) { continue }
        if ($header -notin @('File description', 'Type', 'File version', 'Product name', 'Product version',
                'Copyright', 'Company', 'Language', 'Original filename', 'Size')) { continue }
        $details[$header] = $shellFolder.GetDetailsOf($item, $column)
    }
    $lines.Add('-- Explorer details')
    foreach ($key in $details.Keys) { $lines.Add(('{0,-18} {1}' -f $key, $details[$key])) }
    $report[$name] = [ordered]@{
        file_description = $info.FileDescription; product_name = $info.ProductName; company_name = $info.CompanyName
        file_version = $info.FileVersion; product_version = $info.ProductVersion
        file_version_numbers = "$($info.FileMajorPart).$($info.FileMinorPart).$($info.FileBuildPart).$($info.FilePrivatePart)"
        product_version_numbers = "$($info.ProductMajorPart).$($info.ProductMinorPart).$($info.ProductBuildPart).$($info.ProductPrivatePart)"
        internal_name = $info.InternalName; original_filename = $info.OriginalFilename; legal_copyright = $info.LegalCopyright
        language = $info.Language; is_prerelease = $info.IsPreRelease; is_debug = $info.IsDebug
        explorer = $details
    }
}
$lines | Set-Content -LiteralPath (Join-Path $Output 'version-info.txt') -Encoding utf8
$report | ConvertTo-Json -Depth 3 | Set-Content -LiteralPath (Join-Path $Output 'version-info.json') -Encoding utf8
$lines | ForEach-Object { Write-Host $_ }
$wrong = @($report.Values | Where-Object { $_.product_name -ne 'ArcForge' })
if ($report['arcforge.exe'].file_description -ne 'ArcForge') { $wrong += 'arcforge.exe description' }
exit $wrong.Count
