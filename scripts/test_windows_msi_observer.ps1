# Run the production observer against a deterministic sequence in a separate
# process. Do not install a package or execute the rest of the MSI script.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -TypeDefinition @'
using System;
public static class ArcForgeWindows {
    public static int Calls;
    public static Exception Failure;
    public static string Correct;
    public static string[] Texts(IntPtr handle, string expected) {
        if (Failure == null && expected != Correct) throw new Exception("missing name condition");
        if (handle != new IntPtr(22)) throw new Exception("read the wrong window");
        ++Calls;
        if (Failure != null) throw Failure;
        if (Calls == 1) throw new InvalidOperationException("Expecting object to be local");
        if (Calls == 2) return new[] { Correct.ToLowerInvariant() };
        if (Calls == 3) return new[] { "No input" };
        return new[] { Correct };
    }
}
'@
$source = Get-Content -Raw -Encoding utf8 -LiteralPath (Join-Path $PSScriptRoot 'check_windows_msi.ps1')
$tokens = $null
$errors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseInput($source, [ref]$tokens, [ref]$errors)
if ($errors.Count) { throw $errors[0] }
$functions = $ast.FindAll({param($item)
    $item -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
    $item.Name -in @('Get-WindowTextSample', 'Wait-Window')
}, $true)
if ($functions.Count -ne 2) { throw 'Expected both production functions' }
foreach ($f in $functions) { . ([scriptblock]::Create($f.Extent.Text)) }
function Find-Windows([int]$ProcessId) {
    if ($ProcessId -ne $PID) { throw 'Wrong process' }
    ,@([IntPtr]11, $PID, 'First', 'First archive')
    ,@([IntPtr]22, $PID, 'Second', 'Second archive')
}
$second = @([IntPtr]22)
$expectedTest = 'Tested {0}{1}{2}: the entry is intact.' -f [char]0x201c, '-Second open café.zip', [char]0x201d
[ArcForgeWindows]::Correct = $expectedTest
$predicate = $ast.FindAll({param($item)
    $item -is [System.Management.Automation.Language.ScriptBlockExpressionAst] -and
    $item.Parent -is [System.Management.Automation.Language.CommandAst] -and
    $item.Parent.GetCommandName() -eq 'Wait-Window' -and
    $item.Extent.Text.Contains('-ccontains $expectedTest')}, $true)
if ($predicate.Count -ne 1) { throw 'Missing actual Test action predicate' }
$match = $predicate[0].ScriptBlock.GetScriptBlock()
$found = Wait-Window $PID $match 5
if ($found[0] -ne 22 -or [ArcForgeWindows]::Calls -ne 4) { throw 'Missing, partial or incorrect sample accepted' }
[ArcForgeWindows]::Failure = [System.Windows.Automation.ElementNotAvailableException]::new()
if (@(Get-WindowTextSample ([intptr]22)).Count -ne 0) { throw 'A vanished element created a match' }
# ElementNotAvailableException can carry a lower-level error. Its
# innermost message alone cannot identify the missing Automation element.
[ArcForgeWindows]::Failure = [System.Windows.Automation.ElementNotAvailableException]::new(
    'The text element was replaced', [System.Runtime.InteropServices.COMException]::new(''))
if (@(Get-WindowTextSample ([intptr]22)).Count -ne 0) { throw 'A vanished element with an inner error created a match' }
foreach ($unrelated in @(
    [InvalidOperationException]::new('Expecting object to be local with a different cause'),
    [System.Runtime.InteropServices.COMException]::new('')
)) {
    [ArcForgeWindows]::Failure = $unrelated
    $failed = $false
    try { Get-WindowTextSample ([intptr]22) } catch {
        if ($_.Exception.GetBaseException() -ne $unrelated) { throw }
        $failed = $true
    }
    if (-not $failed) { throw 'An unexpected read error was suppressed' }
}
'Checked vanished elements, the owning window, case, exact text and propagation of unrelated errors.'
