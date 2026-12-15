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
Path(sys.argv[1]).write_text(s, encoding="utf-8")
