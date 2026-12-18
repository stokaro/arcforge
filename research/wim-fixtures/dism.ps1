# Capture the DISM fixtures in a disposable Windows container. DISM is the
# reference writer of WIM: its files check what wimlib-imagex's cannot, such as
# reparse point fix-ups and the metadata Windows records.
param([string]$Out = 'C:\probe\out')
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
$work = Join-Path $Out 'work'
$notes = Join-Path $work 'notes'
$drafts = Join-Path $work 'drafts'
New-Item -ItemType Directory -Force "$notes\Notes", "$notes\Empty folder", "$drafts\Notes" | Out-Null
# "Заметки" and "Привет", spelled out so the script stays ASCII.
$folder = -join [char[]](0x417, 0x430, 0x43C, 0x435, 0x442, 0x43A, 0x438)
$hello = -join [char[]](0x41F, 0x440, 0x438, 0x432, 0x435, 0x442)
New-Item -ItemType Directory -Force "$notes\$folder" | Out-Null

function Write-Bytes([string]$Path, [string]$Text) {
    [IO.File]::WriteAllBytes($Path, [Text.Encoding]::UTF8.GetBytes($Text))
}
$first = "Paper and ink`n" * 90
Write-Bytes "$notes\Notes\First.txt" $first
Write-Bytes "$notes\Notes\First copy.txt" $first
Write-Bytes "$notes\Notes\Second.txt" ("Data from the second file.`n" * 80)
Write-Bytes "$notes\$folder\$hello.txt" "Hello from the image.`n"
Write-Bytes "$notes\Empty.txt" ''
$long = New-Object Text.StringBuilder
for ($i = 0; $i -lt 6000; $i++) { [void]$long.Append("line $($i * 7919 % 6007) of the long file`n") }
Write-Bytes "$notes\long.txt" $long.ToString()
Write-Bytes "$drafts\Notes\First.txt" $first
Write-Bytes "$drafts\Draft.txt" ("Only in the second image.`n" * 60)

Set-Content -Path "$notes\Notes\Second.txt" -Stream 'Zone.Identifier' -Value "[ZoneTransfer]`r`nZoneId=3" -Encoding Ascii
cmd /c mklink /H "$notes\Notes\Second link.txt" "$notes\Notes\Second.txt" | Out-Null
cmd /c mklink /J "$notes\Junction" "$notes\Notes" | Out-Null
cmd /c mklink "$notes\Link.txt" "Notes\First.txt" | Out-Null
attrib +r +h "$notes\Notes\First copy.txt"
Get-ChildItem -Recurse -Force $notes, $drafts -File | Where-Object { -not $_.LinkType -or $_.LinkType -eq 'HardLink' } | ForEach-Object {
    $ro = $_.IsReadOnly; $_.IsReadOnly = $false
    $_.LastWriteTimeUtc = [DateTime]::new(2026, 1, 16, 12, 30, 0, [DateTimeKind]::Utc)
    $_.IsReadOnly = $ro
}

function Invoke-Dism {
    & dism.exe /English @args | Out-String | Write-Output
    if ($LASTEXITCODE -ne 0) { throw "dism failed with $LASTEXITCODE" }
}
Invoke-Dism /Capture-Image "/ImageFile:$Out\dism-lzx.wim" "/CaptureDir:$notes" /Name:Notes "/Description:A small tree of notes" /Compress:max /CheckIntegrity
Invoke-Dism /Append-Image "/ImageFile:$Out\dism-lzx.wim" "/CaptureDir:$drafts" /Name:Drafts /CheckIntegrity
Invoke-Dism /Capture-Image "/ImageFile:$Out\dism-xpress.wim" "/CaptureDir:$notes" /Name:Notes /Compress:fast
Invoke-Dism /Export-Image "/SourceImageFile:$Out\dism-lzx.wim" /SourceIndex:1 "/DestinationImageFile:$Out\dism-recovery.esd" /Compress:recovery /CheckIntegrity
Get-ChildItem -Recurse -Force $notes, $drafts -File | ForEach-Object {
    "$((Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLower()) $($_.Length) $($_.FullName.Substring($work.Length + 1).Replace('\', '/'))"
} | Set-Content -Encoding UTF8 "$Out\dism-hashes.txt"
(Get-Item C:\Windows\System32\dism.exe).VersionInfo.FileVersion | Set-Content -Encoding Ascii "$Out\dism-version.txt"
Get-ChildItem $Out
