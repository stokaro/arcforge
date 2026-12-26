# Run the compilers of Inno Setup and NSIS 2 on the scripts of samples.py, in a
# disposable Windows container without a network. Only ISCC.exe and
# makensis.exe start here, never an installer.
#
#   make-samples.ps1 [-Only inno-7.1.1] [-Examples]
#
# This folder has cc\inno-VERSION and cc\nsis-VERSION with the compilers, in,
# scripts and times.txt. The installers are written to out, the messages to log.
# A script with the name NAME.iss.1251 waits for that code page of the computer.
# Examples that start another program while they compile are left out.
param([string]$Only = '*', [switch]$Examples)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$page = (Get-ItemProperty HKLM:\SYSTEM\CurrentControlSet\Control\Nls\CodePage).ACP
Get-Content -Encoding UTF8 times.txt | ForEach-Object {
  $when, $name = $_ -split "`t"
  $utc = [datetime]::Parse($when, [Globalization.CultureInfo]::InvariantCulture, 'AssumeUniversal, AdjustToUniversal')
  [IO.File]::SetLastWriteTimeUtc((Join-Path "$PSScriptRoot\in" $name), $utc)
}
$other = 'Library\.nsh|^\s*!(system|execute|packhdr|finalize)|ExecPowerShell|Exec\(AddBackslash'
function Get-Example([string]$Folder, [string]$Filter) {
  Get-ChildItem $Folder -Recurse -Filter $Filter | Where-Object { -not (Select-String -Quiet -Path $_.FullName -Pattern $other) }
}
function Invoke-Compiler([string]$Compiler, [string[]]$Arguments, [string]$Log) {
  New-Item -ItemType Directory -Force (Split-Path $Log) | Out-Null
  $text = @(& $env:ComSpec /d /c ('"' + $Compiler + '" ' + ($Arguments -join ' ') + ' 2>&1'))
  $code = $LASTEXITCODE
  [IO.File]::WriteAllLines($Log, [string[]]$text)
  "$code`t$((Split-Path -Leaf (Split-Path $Log)))`t$((Split-Path -Leaf $Log))"
}
Get-ChildItem cc -Directory | Where-Object { $_.Name -like $Only } | ForEach-Object {
  $id = $_.Name
  $home1 = $_.FullName
  New-Item -ItemType Directory -Force "out\$id" | Out-Null
  if ($id -like 'inno-*') {
    $compiler = "$home1\ISCC.exe"
    $suffix = if ($page -eq '1252') { '*.iss' } else { "*.iss.$page" }
    if (Test-Path "scripts\$id") {
      Get-ChildItem "scripts\$id" -Filter $suffix | Where-Object { $_.Name -like $suffix } | ForEach-Object {
        Invoke-Compiler $compiler @('/Q', ('"' + $_.FullName + '"')) "$PSScriptRoot\log\$id\$($_.Name).txt"
      }
    }
    if ($Examples) {
      Get-Example "$home1\Examples" *.iss | ForEach-Object {
        Invoke-Compiler $compiler @('/Q', ('"/O' + "$PSScriptRoot\out\$id\example-$($_.BaseName)" + '"'), '/Fsetup', ('"' + $_.FullName + '"')) "$PSScriptRoot\log\$id\example-$($_.BaseName).txt"
      }
    }
  } else {
    $compiler = "$home1\makensis.exe"
    if (Test-Path "scripts\$id") {
      Get-ChildItem "scripts\$id" -Filter *.nsi | ForEach-Object {
        Invoke-Compiler $compiler @('/V2', ('"' + $_.FullName + '"')) "$PSScriptRoot\log\$id\$($_.Name).txt"
      }
    }
    if ($Examples) {
      $codecs = 'zlib', 'bzip2', 'lzma', '/SOLID zlib', '/SOLID bzip2', '/SOLID lzma'
      Get-Example "$home1\Examples" *.nsi | ForEach-Object {
        $name = $_.FullName.Substring("$home1\Examples\".Length).Replace('\', '-').Replace(' ', '_').Replace('.nsi', '')
        foreach ($codec in $codecs) {
          $before = @{}
          Get-ChildItem $_.Directory -Filter *.exe | ForEach-Object { $before[$_.Name] = 1 }
          $short = $codec.Replace('/SOLID ', 'solid-')
          Invoke-Compiler $compiler @('/V2', ('"/XSetCompressor /FINAL ' + $codec + '"'), ('"' + $_.FullName + '"')) "$PSScriptRoot\log\$id\example-$name-$short.txt"
          Get-ChildItem $_.Directory -Filter *.exe | Where-Object { -not $before[$_.Name] } | ForEach-Object {
            Move-Item $_.FullName "out\$id\example-$name-$short-$($_.Name)"
          }
        }
      }
    }
  }
}
