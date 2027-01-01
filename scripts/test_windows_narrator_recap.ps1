# Test the Speech recap observer without a desktop, UI Automation or Narrator.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. "$PSScriptRoot/read_windows_narrator_recap.ps1"

$metadata = @('DesktopWindowXamlSource', 'Speech recap', 'Vertical', 'Horizontal', ' ', '')
if (@(Select-RecapText $metadata).Count) { throw 'Accepted window metadata as speech.' }
if (@(Select-RecapText @()).Count) { throw 'Accepted an empty UI Automation tree.' }
$history = "`rStarting Narrator`rVertical`rExtract 3 files, button`r"
$text = @(Select-RecapText ($metadata + @($history, $history)))
if ($text.Count -ne 1 -or $text[0] -cne $history) { throw 'Changed the cumulative speech.' }

# Supply only UI Automation results. The observer must not use a later
# transcript when the first one was readable but lacked the expected phrase.
function Read-Recap { $script:events.Add('local'); $script:results.Dequeue().Clone() }
function Read-FreshRecap { $script:events.Add('fresh'); $script:results.Dequeue().Clone() }
function Test-Reads([object[]]$Results, [string]$ExpectedEvents, [string]$ExpectedText) {
    $script:events = [Collections.Generic.List[string]]::new()
    $script:results = [Collections.Queue]::new($Results)
    $record = [ordered]@{}
    Read-WorkspaceRecap $record { $script:events.Add('open') } { $script:events.Add('close') }
    if (($script:events -join ' ') -ne $ExpectedEvents) { throw "Unexpected actions $script:events." }
    if ($record.attempts -ne $Results.Count -or $record.reads.Count -ne $Results.Count) {
        throw 'Lost a read attempt.'
    }
    if (($record.text -join '') -cne $ExpectedText) { throw 'Wrong speech result.' }
    for ($i = 0; $i -lt $Results.Count; $i++) {
        $read = $record.reads[$i]
        if ($read.recap_window -ne $Results[$i].recap_window -or
            ($read.text -join '') -cne ($Results[$i].text -join '') -or $read.fresh_client -ne ($i -gt 0)) {
            throw "Lost the original result for read $i."
        }
    }
}

$empty = @{ recap_window = 'Speech recap'; text = @() }
$absent = @{ recap_window = $null; text = @() }
$unexpected = @{ recap_window = 'Speech recap'; text = @('Unrelated speech') }
$valid = @{ recap_window = 'Speech recap'; text = @($history) }
Test-Reads @($unexpected) 'open local close' 'Unrelated speech'
Test-Reads @($empty, $valid) 'open local fresh close' $history
Test-Reads @($absent, $valid) 'open local close open fresh close' $history
Test-Reads @($empty, $empty, $valid) 'open local fresh close open fresh close' $history
Test-Reads @($empty, $empty, $empty) 'open local fresh close open fresh close' ''
Write-Host 'Speech recap observer checks passed.'
