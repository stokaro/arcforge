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
    $item.Name -in @('Get-WindowTextSample', 'Wait-Window', 'Select-OpenWithHosts', 'Test-OpenWithApp', 'Test-OpenWithList',
        'Assert', 'Get-PendingRenames', 'Get-PostponedRemovals', 'Assert-ShortcutRemoved')
}, $true)
if ($functions.Count -ne 9) { throw 'Expected nine production functions' }
foreach ($f in $functions) { . ([scriptblock]::Create($f.Extent.Text)) }
# A terminal can appear on the hosted desktop while the list loads.
# Its process, other sessions and earlier choosers must
# never be candidates, even when the real chooser has not appeared yet.
$since = [datetime]'2026-01-15T12:30:00Z'
function Fake-Process([int]$Id, [string]$Name, [int]$SessionId = 1, [int]$Offset = 1) {
    [pscustomobject]@{ Id = $Id; ProcessName = $Name; SessionId = $SessionId; StartTime = $since.AddSeconds($Offset) }
}
if (@(Select-OpenWithHosts @() 35 1 $since).Count) { throw 'A closed launcher is still present.' }
$unrelated = @(
    Fake-Process 31 'WindowsTerminal'
    Fake-Process 32 'rundll32'
    Fake-Process 33 'OpenWith' 2
    Fake-Process 34 'OpenWith' 1 -10
    Fake-Process 35 'conhost'
)
if (@(Select-OpenWithHosts $unrelated 35 1 $since).Count) { throw 'A different window could win the dialog search.' }
$launcher = Fake-Process 35 'rundll32'
$chooser = Fake-Process 36 'OpenWith'
foreach ($owner in @($launcher, $chooser)) {
    $hosts = @(Select-OpenWithHosts ($unrelated + @($owner)) 35 1 $since)
    if ($hosts.Count -ne 1 -or $hosts[0].Id -ne $owner.Id) { throw 'Lost the real Open with host.' }
}
$ready = @(15, 36, 'Open With', '', 'FindWindowEx', 2, 4, 480, 650, @('Select an app', 'ArcForge'))
# The previous sample must already have the app. A label for the competing
# association or a ZIP name containing ArcForge is not the application row.
$loading = $ready.Clone()
$loading[9] = @('Select an app')
if (Test-OpenWithList $loading $ready) { throw 'Accepted a list on its first populated sample.' }
foreach ($label in @('ArcForgeProbe.Competitor', 'ArcForge.zip', 'Uninstall ArcForge')) {
    $foreign = $ready.Clone()
    $foreign[9] = @('Select an app', $label)
    if ((Test-OpenWithList $foreign $ready) -or (Test-OpenWithList $ready $foreign)) {
        throw "An unrelated label counted as the ArcForge row: $label"
    }
}
$newApp = $ready.Clone()
$newApp[9] = @('Select an app', 'ArcForge, new')
if (!(Test-OpenWithList $newApp $ready)) { throw 'Lost the new-app annotation.' }
foreach ($index in @(0, 1, 5, 6, 7, 8, 9)) {
    $changed = $ready.Clone()
    $changed[$index] = 77
    if (Test-OpenWithList $ready $changed) { throw "Accepted an incomplete or moving list at field $index" }
}
if ((Test-OpenWithList $ready $null) -or (Test-OpenWithList $null $ready)) { throw 'Accepted a missing chooser.' }
if (!(Test-OpenWithList $ready $ready)) { throw 'Rejected a stable Open with list.' }
'Checked Open with process handoff, window bounds and the visible application list.'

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

# A shortcut that another program has open. Windows itself writes the entry.
Add-Type -Namespace ArcForge -Name Restart -MemberDefinition @'
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
public static extern bool MoveFileEx(string existing, IntPtr replacement, uint flags);
'@
function Note([string]$Text) { $script:Noted = $Text }
function Remove-AtRestart([string]$Path) {
    if (-not [ArcForge.Restart]::MoveFileEx($Path, [IntPtr]::Zero, 4)) {
        throw [System.ComponentModel.Win32Exception]::new()
    }
}
function Test-Refused([string]$Path) {
    try { Assert-ShortcutRemoved $Path } catch {
        if ($_.Exception.Message -ne "The Start menu shortcut remains: $Path") { throw }
        return $true
    }
    $false
}
$ExcusedRemovals = @{}
$shortcut = Join-Path ([IO.Path]::GetTempPath()) "ArcForge $([guid]::NewGuid()).lnk"
Assert-ShortcutRemoved $shortcut
Set-Content -LiteralPath $shortcut -Value 'forgotten'
if (-not (Test-Refused $shortcut)) { throw 'Accepted a forgotten shortcut.' }
Remove-AtRestart "$shortcut.other"
if (-not (Test-Refused $shortcut)) { throw 'Accepted the removal of another file.' }
Remove-AtRestart $shortcut
Assert-ShortcutRemoved $shortcut
if ((Test-Path -LiteralPath $shortcut) -or -not $Noted) { throw 'Kept a shortcut that Windows removes later.' }
Set-Content -LiteralPath $shortcut -Value 'forgotten again'
if (-not (Test-Refused $shortcut)) { throw 'An old entry excused a new leftover.' }
Remove-AtRestart $shortcut
Assert-ShortcutRemoved $shortcut
'Checked a shortcut that Windows removes at the next restart.'
