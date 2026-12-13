# The #679 continuation of check_windows_narrator_reading.ps1, running on
# its isolated Windows desktop after Narrator has read the checksum button.

function Read-FocusedControl {
    Press 'Insert+Tab'
    Start-Sleep -Milliseconds 2500
    Describe-Element (Get-Focused $app.Id)
}

function Wait-PopupValue([string]$Name, [string]$Value) {
    Wait-For "$Name with the value $Value" {
        $element = Get-Focused $app.Id
        if ($element -and $element.Current.Name -eq $Name -and
            (Get-ElementValue $element) -eq $Value) { $element }
    }
}

# Keep focus in the native menu while navigating it. The regular Press
# helper restores the foreground window, which can dismiss a pop-up.
function Press-MenuKey([string]$Chord) {
    $foreground = [ArcForgeDesktop]::GetForegroundWindow()
    $report.menu_input += [ordered]@{
        key = $Chord
        window_class = [ArcForgeDesktop]::ClassOf($foreground)
        window_title = [ArcForgeDesktop]::Title($foreground)
        focused = Describe-Element ([System.Windows.Automation.AutomationElement]::FocusedElement)
        windows = [ArcForgeDesktop]::Describe($app.Id)
    }
    Send-Chord $app.Id $Chord
}

$report.menu_input = @()
try {
    $report.stage = 'read the checksum menu and choose SHA-256'
    $null = Wait-PopupValue 'Checksum algorithm' 'CRC32'
    Press 'Space'
    Start-Sleep -Milliseconds 850
    # The unhighlighted Win32 menu starts at its first item on Down.
    Press-MenuKey 'Down'
    Start-Sleep -Milliseconds 2500
    [void][ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '03-checksum-menu-crc32.png'))
    Press-MenuKey 'Down'
    Start-Sleep -Milliseconds 2500
    [void][ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '04-checksum-menu-sha256.png'))
    Press-MenuKey 'Enter'
    try {
        $null = Wait-For 'SHA-256 as the selected checksum algorithm' {
            $element = Find-Named $workspace 'Checksum algorithm'
            if ((Get-ElementValue $element) -eq 'SHA-256') { $element }
        } 4
        if ((Get-Focused $app.Id).Current.Name -eq 'Checksum algorithm') { Press 'Tab' }
        $report.checksum_return_trail = Move-FocusTo $app.Id @('Checksum algorithm') -Maximum 80 -BeforeKey { Clear-NarratorWindows }
        $null = Wait-PopupValue 'Checksum algorithm' 'SHA-256'
        $report.checksum_changed = Read-FocusedControl
        [void][ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '05-sha256-focus.png'))
    } catch {
        $report.checksum_selection_error = $_.Exception.GetBaseException().Message
        # Continue to the filename menu even when the checksum never changed.
        Press-MenuKey 'Escape'
    }

    $report.stage = 'read and dismiss the filename encoding menu'
    $report.review_trail = Move-FocusTo $app.Id @('Review filenames') -Maximum 55 -BeforeKey { Clear-NarratorWindows }
    Press 'Space'
    $report.encoding_trail = Move-FocusTo $app.Id @('Filename encoding') -Maximum 55 -BeforeKey { Clear-NarratorWindows }
    $null = Wait-PopupValue 'Filename encoding' 'Automatic'
    $report.encoding_focus = Read-FocusedControl
    if ($report.encoding_focus.name -ne 'Filename encoding' -or
        $report.encoding_focus.value -ne 'Automatic' -or -not $report.encoding_focus.keyboard_focus) {
        throw 'Narrator did not read the focused Automatic encoding choice.'
    }
    Press 'Space'
    Start-Sleep -Milliseconds 850
    Press-MenuKey 'Down'
    Start-Sleep -Milliseconds 3000
    [void][ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '06-encoding-menu.png'))
    Press-MenuKey 'Escape'
    $null = Wait-PopupValue 'Filename encoding' $report.encoding_focus.value
    $report.encoding_return = Describe-Element (Get-Focused $app.Id)
    if (-not $report.encoding_return.keyboard_focus) { throw 'Escape did not return focus to the encoding choice.' }
    [void][ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output '07-encoding-focus.png'))
    $report.cancel_trail = Move-FocusTo $app.Id @('Cancel') -Maximum 55 -BeforeKey { Clear-NarratorWindows }
    Press 'Space'
    $null = Wait-For 'archive rows after canceling the filename review' { Find-Row $workspace $rowName }
    if ((Get-FileHash -LiteralPath $fixture).Hash -cne $originalHash) { throw 'The source ZIP changed.' }
} finally {
    # Retain actual speech even when an earlier state failed.
    try {
        Press 'Insert+Alt+X'
        $report.recap = Read-Recap
    } catch {
        $report.recap_error = $_.Exception.GetBaseException().Message
    }
}

if (-not $report.Contains('recap') -or -not $report.recap.recap_window) {
    throw 'Narrator did not open Speech recap.'
}
$utterances = @($report.recap.text | ForEach-Object { $_ -split '[\r\n]+' } |
    ForEach-Object { $_.Trim(' ', ',') } | Where-Object { $_ })
$encodingValue = [regex]::Escape($report.encoding_focus.value)
$chosen = '(?<!\bnot\s|\bnon-)\b(checked|selected)\b'
$report.popup_speech = [ordered]@{
    checksum_start = @($utterances -match 'Checksum algorithm.*CRC32.*(combo box|pop.up)')
    checksum_current = @($utterances -match ('^CRC32\b.*' + $chosen))
    checksum_choice = @($utterances -match '^SHA-256\b')
    checksum_changed = @($utterances -match 'Checksum algorithm.*SHA-256.*(combo box|pop.up)')
    encoding_start = @($utterances -match ('Filename encoding.*' + $encodingValue + '.*(combo box|pop.up)'))
    encoding_current = @($utterances -match ('^' + $encodingValue + '\b.*' + $chosen))
}
$report.stage = 'verify Narrator Speech recap'
if ($report.Contains('checksum_selection_error')) { throw $report.checksum_selection_error }
foreach ($step in $report.popup_speech.Keys) {
    if (-not $report.popup_speech[$step].Count) { throw "Speech recap is missing $step." }
}
$report.status = 'passed'
