# Find the files of the runtime that ArcForge needs beside itself.
#
#   needed.ps1 PROGRAM_FOLDER RUNTIME LOADED OUTPUT
#
# PROGRAM_FOLDER has ArcForge with the whole runtime, RUNTIME only the runtime.
# LOADED names the libraries that were in memory. A program can also need a
# file that it opens and closes again, so this removes the other files in
# halves and looks whether ArcForge still starts. OUTPUT gets the result.
param(
    [Parameter(Mandatory)][string]$Program,
    [Parameter(Mandatory)][string]$Runtime,
    [Parameter(Mandatory)][string[]]$Loaded,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
$folder = (New-Item -ItemType Directory -Force $Output).FullName
Copy-Item "$Program/*" $folder -Recurse -Force
$aside = (New-Item -ItemType Directory -Force "$folder-aside").FullName

function Move-Files([string[]]$Files, [string]$From, [string]$To) {
    foreach ($file in $Files) {
        $target = Join-Path $To $file
        $null = New-Item -ItemType Directory -Force (Split-Path $target)
        Move-Item (Join-Path $From $file) $target
    }
}

function Test-Start {
    $process = Start-Process (Join-Path $folder 'arcforge.exe') -PassThru
    $ended = $process.WaitForExit(10000)
    if (-not $ended) {
        Stop-Process -Id $process.Id -Force
        $process.WaitForExit()
    }
    -not $ended
}

# Remove what is not needed, and return the files that are.
function Select-Needed([string[]]$Files) {
    if (-not $Files) { return }
    Move-Files $Files $folder $aside
    if (Test-Start) { return }
    Move-Files $Files $aside $folder
    if ($Files.Count -eq 1) { return $Files }
    $half = [int][Math]::Floor($Files.Count / 2)
    Select-Needed $Files[0..($half - 1)]
    Select-Needed $Files[$half..($Files.Count - 1)]
}

if (-not (Test-Start)) { throw 'ArcForge does not start with the whole runtime.' }
$others = @(Get-ChildItem $folder -Recurse -File | ForEach-Object {
        [IO.Path]::GetRelativePath($folder, $_.FullName)
    } | Where-Object {
        (Test-Path (Join-Path $Runtime $_)) -and $_ -notin $Loaded -and $_ -notlike '*.pri'
    } | Sort-Object)
"$($others.Count) files were not in memory."
$needed = @(Select-Needed $others)
"ArcForge does not start without: $($needed -join ', ')"
