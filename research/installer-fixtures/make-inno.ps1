$ErrorActionPreference='Stop'
# Run in a clean scratch directory containing this script, input.iss.in
# and a verified Inno Setup 6.0.5 compiler/ distribution.
Set-Location $PSScriptRoot
foreach ($file in 'examples','Guides','Notes.txt','case.iss') {
  if (Test-Path -LiteralPath $file) { throw "File already exists: $file" }
}
New-Item -ItemType Directory -Path examples,Guides | Out-Null
[IO.File]::WriteAllText((Join-Path $PSScriptRoot 'Guides\First.txt'), ("Light and shade" + [char]10) * 90)
[IO.File]::WriteAllText((Join-Path $PSScriptRoot 'Guides\Second.txt'), ("Field notes on paper." + [char]10) * 80)
[IO.File]::WriteAllText((Join-Path $PSScriptRoot 'Notes.txt'), ("Original test material." + [char]10))
Get-Item Guides\*.txt,Notes.txt | ForEach-Object { $_.LastWriteTimeUtc = [datetime]::new(2026,1,16,12,30,0,[DateTimeKind]::Utc) }
function New-TestPackage([string]$Name,[string]$Codec,[string]$Solid,[string]$Extra='') {
  (Get-Content -Raw -Path 'input.iss.in').Replace('@NAME@',$Name).Replace('@CODEC@',$Codec).Replace('@SOLID@',$Solid).Replace('@EXTRA@',$Extra) | Set-Content -Encoding ASCII -Path case.iss
  Write-Host ('Compiling ' + $Name)
  & .\compiler\ISCC.exe /Q case.iss
  if ($LASTEXITCODE -ne 0) {throw "ISCC exited with $LASTEXITCODE"}
}
New-TestPackage stored none no
New-TestPackage zip zip no
New-TestPackage solid-zip zip yes
New-TestPackage lzma lzma no
New-TestPackage solid-lzma lzma yes
New-TestPackage lzma2 lzma2 no
New-TestPackage solid-lzma2 lzma2 yes
New-TestPackage bzip bzip no
New-TestPackage no-loader zip no 'UseSetupLdr=no'
New-TestPackage external zip no 'DiskSpanning=yes'
New-TestPackage protected zip no 'Password=sample'
Get-ChildItem examples | Select-Object Name, Length
