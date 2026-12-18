# Apply every WIM in C:\probe\check with DISM and describe the result in
# C:\probe\applied.json. Runs in a Windows container.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$check = 'C:\probe\check'
$log = @()
(Get-Item C:\Windows\System32\Dism.exe).VersionInfo.ProductVersion
foreach ($wim in Get-ChildItem $check -Filter *.wim | Sort-Object Name) {
    $info = & dism.exe /English /Get-ImageInfo "/ImageFile:$($wim.FullName)"
    $code = $LASTEXITCODE
    $indexes = @($info | Select-String '^Index : (\d+)' | ForEach-Object { $_.Matches[0].Groups[1].Value })
    $names = @($info | Select-String '^Name : (.*)$' | ForEach-Object { $_.Matches[0].Groups[1].Value })
    "$($wim.Name): Get-ImageInfo exit $code, images $($indexes.Count)"
    $result = [ordered]@{ file = $wim.Name; info = $code; names = $names; images = @() }
    foreach ($index in $indexes) {
        $out = "C:\applied\$($wim.BaseName)-$index"
        New-Item -ItemType Directory -Force $out | Out-Null
        $text = & dism.exe /English /Apply-Image "/ImageFile:$($wim.FullName)" "/Index:$index" "/ApplyDir:$out" /CheckIntegrity
        $code = $LASTEXITCODE
        if ($code -ne 0) {
            $text = & dism.exe /English /Apply-Image "/ImageFile:$($wim.FullName)" "/Index:$index" "/ApplyDir:$out"
            "  with /CheckIntegrity exit $code"
            $code = $LASTEXITCODE
        }
        "  Apply-Image index $index exit $code"
        if ($code -ne 0) { $text | Select-Object -Last 6 }
        $items = @()
        $stack = New-Object Collections.Stack
        $stack.Push($out)
        while ($stack.Count) {
            foreach ($item in Get-ChildItem -LiteralPath $stack.Pop() -Force) {
                $path = $item.FullName.Substring($out.Length + 1).Replace('\', '/')
                $link = [bool]($item.Attributes -band [IO.FileAttributes]::ReparsePoint)
                $row = [ordered]@{
                    path = $path
                    attributes = "$($item.Attributes)"
                    written = $item.LastWriteTimeUtc.ToFileTimeUtc()
                    created = $item.CreationTimeUtc.ToFileTimeUtc()
                }
                if ($link) { $row.target = "$($item.Target)" }
                else {
                    $row.sddl = (Get-Acl -LiteralPath $item.FullName).Sddl
                    if ($item.PSIsContainer) { $stack.Push($item.FullName) }
                    else {
                        $row.size = $item.Length
                        $row.sha256 = (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash.ToLower()
                        $row.streams = @(Get-Item -LiteralPath $item.FullName -Stream * -Force | Where-Object Stream -ne ':$DATA' | ForEach-Object { "$($_.Stream) $($_.Length)" })
                        $row.links = @(& fsutil.exe hardlink list $item.FullName).Count
                    }
                }
                $items += $row
            }
        }
        $result.images += , [ordered]@{ index = $index; exit = $code; items = $items }
    }
    $log += $result
}
$json = ConvertTo-Json -InputObject $log -Depth 8 -Compress
[IO.File]::WriteAllText('C:\probe\applied.json', $json, (New-Object Text.UTF8Encoding $false))
'Done.'
