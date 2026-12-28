# Test the save and Explorer paste observers under exclusive access.
# No native desktop required.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
# The real driver imports this exception type for Wait-For. The standalone
# test also exercises a separate failure that must escape its catch clause.
if ($IsWindows) {
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
} else {
    Add-Type -TypeDefinition 'namespace System.Windows.Automation { public class ElementNotAvailableException : System.Exception {} }'
}
Add-Type -TypeDefinition @'
using System;
using System.IO;
public static class ArchiveMenuDesktop {
    public static string DragStatus;
    public static int Moves;
    static int lastX;
    public static void MoveOverProcess(int id, int x, int y) {
        if (id != 23 || Math.Abs(x - 100) > 2 || y != 80)
            throw new Exception("Movement must stay over the fixture label.");
        // The form is visible, but its label misses the initial move.
        if (++Moves == 2 && x != lastX)
            File.AppendAllText(DragStatus, "over-label" + Environment.NewLine);
        lastX = x;
    }
    public static string Archive;
    public static bool KeepOriginal;
    public static int Samples;
    public static int Saves;
    public static FileStream Held;
    public static void Key(IntPtr window, int key, int modifier) {
        if (window != new IntPtr(42) || key != 0x53 || modifier != 0x11 || Samples < 2)
            throw new Exception("Save must follow confirmation of the correct staged title.");
        ++Saves;
        Held = File.Open(Archive, FileMode.Open, FileAccess.ReadWrite, FileShare.None);
    }
    public static string Title(IntPtr window) {
        if (window != new IntPtr(42)) throw new Exception("Wrong workspace");
        ++Samples;
        if (Samples == 1) return "*Other.zip - ArcForge";
        if (Samples == 2 || Samples == 3) return "*Notes.zip - ArcForge";
        if (Samples == 4) return "Other.zip - ArcForge";
        if (Held == null) throw new Exception("Did not request Save.");
        Held.Dispose();
        Held = null;
        if (!KeepOriginal) File.WriteAllText(Archive, "saved");
        return "Notes.zip - ArcForge";
    }
}
'@
function Import-Observer([string]$ScriptName, [string[]]$Names) {
    $source = Get-Content -Raw -Encoding utf8 -LiteralPath (Join-Path $PSScriptRoot $ScriptName)
    $tokens = $null
    $errors = $null
    $ast = [System.Management.Automation.Language.Parser]::ParseInput($source, [ref]$tokens, [ref]$errors)
    if ($errors.Count) { throw $errors[0] }
    $functions = $ast.FindAll({param($item)
        $item -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
        $item.Name -in $Names
    }, $true)
    if ($functions.Count -ne $Names.Count) { throw "Missing observer function in $ScriptName" }
    foreach ($f in $functions) { . ([scriptblock]::Create($f.Extent.Text)) }
}
. Import-Observer 'check_windows_archive_pointer.ps1' @('Wait-For', 'Save-ArchiveDrop', 'Wait-DragLabel')
. Import-Observer 'check_windows_file_transfer.ps1' @('Test-ExplorerPaste')
. Import-Observer 'run_windows_native_desktop.ps1' @('Complete-CaptureDirectory')
$root = Join-Path ([IO.Path]::GetTempPath()) "archive-observer-$([guid]::NewGuid().ToString('N'))"
$null = New-Item -ItemType Directory -Path $root
try {
    $folder = Join-Path $root 'Docs'
    if (Test-ExplorerPaste $folder) { throw 'The paste has not started.' }
    $null = [IO.Directory]::CreateDirectory((Join-Path $folder 'Images'))
    $logo = Join-Path $folder 'Images/logo.png'
    $guide = Join-Path $folder 'guide.txt'
    [IO.File]::WriteAllText($logo, "logo`n")
    if (Test-ExplorerPaste $folder) { throw 'Explorer has not pasted the guide yet.' }
    [IO.File]::WriteAllText($guide, "guide`n")
    foreach ($path in @($logo, $guide)) {
        $contents = [IO.File]::ReadAllBytes($path)
        [IO.File]::WriteAllText($path, 'incomplete')
        if (Test-ExplorerPaste $folder) { throw "Accepted an incomplete file at $path." }
        [IO.File]::WriteAllBytes($path, $contents)
        if ($IsWindows) {
            $held = [IO.File]::Open($path, 'Open', 'ReadWrite', 'None')
            try {
                if (Test-ExplorerPaste $folder) { throw "Accepted a locked file at $path." }
            } finally { $held.Dispose() }
        }
        if (-not (Test-ExplorerPaste $folder)) { throw 'The completed paste was not recognized.' }
    }
    [IO.File]::Delete($guide)
    $null = [IO.Directory]::CreateDirectory($guide)
    $rejected = $false
    try { $null = Test-ExplorerPaste $folder } catch [UnauthorizedAccessException] { $rejected = $true }
    if (-not $rejected) { throw 'Access errors must fail the probe immediately.' }
    'Verified that both pasted files must be readable and complete.'
    $status = Join-Path $root 'drag.log'
    [ArchiveMenuDesktop]::DragStatus = $status
    [IO.File]::WriteAllText($status, "shown`n")
    $fixture = [pscustomobject]@{ Id = 23; HasExited = $false }
    Wait-DragLabel $fixture $status 100 80
    if ([ArchiveMenuDesktop]::Moves -ne 2) { throw 'Move only until the label confirms input.' }
    $fixture.HasExited = $true
    $exited = $false
    try { Wait-DragLabel $fixture $status 100 80 } catch {
        if ($_.Exception.Message -cne 'The drag fixture exited before the mouse reached its label.') { throw }
        $exited = $true
    }
    if (-not $exited -or [ArchiveMenuDesktop]::Moves -ne 2) { throw 'Never move over a closed fixture.' }
    $file = Join-Path $root 'Notes.zip'
    [ArchiveMenuDesktop]::Archive = $file
    foreach ($unchanged in @($false, $true)) {
        [ArchiveMenuDesktop]::Samples = 0
        [ArchiveMenuDesktop]::Saves = 0
        [ArchiveMenuDesktop]::KeepOriginal = $unchanged
        [IO.File]::WriteAllText($file, 'initial')
        $original = (Get-FileHash -LiteralPath $file).Hash
        $refused = $false
        try {
            Save-ArchiveDrop ([IntPtr]42) $file $original
        } catch {
            if ($_.Exception.Message -cne 'Save finished without replacing the archive.') { throw }
            $refused = $true
        }
        if ($refused -ne $unchanged -or [ArchiveMenuDesktop]::Saves -ne 1 -or
            [ArchiveMenuDesktop]::Samples -ne 5) { throw 'Save or its final digest was not observed.' }
    }
    $run = Join-Path $root 'run'
    $output = Join-Path $root 'output'
    $stage = Join-Path $run 'stage'
    $null = New-Item -ItemType Directory -Path $stage -Force
    [IO.File]::WriteAllText((Join-Path $run 'capture-desktop.log'), 'primary failure')
    Complete-CaptureDirectory $run $output $false
    if (-not (Test-Path -LiteralPath $stage) -or
        [IO.File]::ReadAllText((Join-Path $output 'capture-desktop.log')) -cne 'primary failure') {
        throw 'Evidence from the failed run was lost.'
    }
    $refused = $false
    try {
        Complete-CaptureDirectory $run $output $true
    } catch {
        if ($_.Exception.GetBaseException() -isnot [IO.IOException]) { throw }
        $refused = $true
    }
    if (-not $refused) { throw 'A leftover directory must fail a successful capture.' }
    [IO.Directory]::Delete($stage)
    Complete-CaptureDirectory $run $output $true
    if (Test-Path -LiteralPath $run) { throw 'The empty run directory remains.' }
    'Verified the staged and saved titles, final digest, and diagnostic cleanup.'
} finally {
    if ([ArchiveMenuDesktop]::Held) { [ArchiveMenuDesktop]::Held.Dispose() }
    Remove-Item -LiteralPath $root -Recurse -Force
}
