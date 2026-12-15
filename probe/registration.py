from pathlib import Path
import sys
# Run only the installed file-handler scenario, preserving the original setup,
# UI, byte checks, uninstallation and cleanup. No release evidence is produced.
path = Path("scripts/check_windows_msi.ps1")
s = path.read_text(encoding="utf-8-sig")
def trim(start,end):
    global s
    first=s.index("Invoke-Check '"+start+"'")
    last=s.index("Invoke-Check '"+end+"'", first)
    s=s[:first]+s[last:]
trim("portable-copy-registers-nothing","per-user-install")
trim("open-with-lists-arcforge","first-launch-without-console")
trim("open-with-dialog","per-user-uninstall")
trim("explorer-preview-matches-regsvr32","machine-state-restored")
s=s.replace("Invoke-Check 'first-launch-without-console'", "Invoke-Check 'cli-from-installed-location' { Test-ArchiveWorkflow $UserPrograms } -KeepInstalled\nInvoke-Check 'first-launch-without-console'")
s=s.replace("$OlderVersion = Get-Property $OlderMsi 'ProductVersion'", "")
s=s.replace('[Parameter(Mandatory)][string]$OlderMsi,','').replace('[Parameter(Mandatory)][string]$FailingMsi,','').replace('$Msi, $OlderMsi, $FailingMsi, $Bundle','$Msi, $Bundle')
assert "$OlderMsi" not in s and "$FailingMsi" not in s
s=s.replace("MSI lifecycle checks passed.", "Focused registration checks passed.")
s=s.replace('$entry.details.at = $_.InvocationInfo.PositionMessage','$entry.details.at = $_.InvocationInfo.PositionMessage\n        $entry.details.cause = $_.Exception.GetBaseException().ToString()')

start=s.index("Invoke-Check 'open-archive-through-registration'")
end=s.index("Invoke-Check 'per-user-uninstall'",start)
case=s[start:end]
assert case.count('Invoke-Check ')==1
names='open-archive-through-registration'
s=s[:start]+''.join(case.replace("'"+names+"'",f"'{names}-{i}'").replace("'05",f"'{i}-05") for i in range(1,5))+s[end:]
needle = '        $cause = $_.Exception.GetBaseException()'
assert s.count(needle) == 1
s=s.replace(needle, r'''        for ($entryError = $_.Exception; $entryError; $entryError = $entryError.InnerException) {
            Write-Host ("UIA exception {0} field 0x{1:X8}, message length {2}" -f $entryError.GetType().FullName, $entryError.HResult, $entryError.Message.Length)
            if ($entryError.StackTrace) {
                Write-Host ((($entryError.StackTrace -split '\r?\n') | Select-Object -First 4) -join ' | ')
            }
        }
'''+needle)
Path(sys.argv[1]).write_text(s,encoding="utf-8")
