# Compose Japanese with Microsoft IME in archive Search and Rename (#41). The
# keys are real ones: n i h o n n for a reading, Space to convert, the arrow
# keys, Escape to cancel and Return to confirm. During a composition each of
# them must act on the input method only. A standard Windows edit on the same
# desktop goes through the same steps first, so a failure of the input method
# is not taken for one of ArcForge.
# The runner user needs Japanese with Microsoft IME in the language list.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

. "$PSScriptRoot/windows_desktop_input.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive) {
    throw 'The input method check requires a disposable interactive GitHub-hosted Windows desktop.'
}
$Application = [IO.Path]::GetFullPath($Application)
$null = New-Item -ItemType Directory -Path $Output
$work = (New-Item -ItemType Directory -Path (Join-Path $Output 'files')).FullName
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$env:ARCFORGE_PORTABLE_HOME = $settings
[IO.File]::WriteAllText((Join-Path $settings 'settings.json'),
    '{"appearance":"light","window":{"width":900,"height":660}}')

$reading = 'にほん'
$word = '日本'
$guide = '日本-guide.txt'
$other = 'Canada.txt'
$fixture = Join-Path $work 'IME Search.zip'
New-FixtureZip $fixture ([ordered]@{ $guide = "Japanese name.`n"; $other = "Plain name.`n" })
$originalHash = (Get-FileHash -LiteralPath $fixture).Hash
$title = 'IME Search.zip - ArcForge'

$report = [ordered]@{
    status = 'failed'
    stage = 'launch'
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    fixture_sha256 = $originalHash.ToLowerInvariant()
    frames = [Collections.Generic.List[object]]::new()
}
$app = $null
$reference = $null
$referenceWindow = [IntPtr]::Zero
$referenceEdit = $null
$workspace = [IntPtr]::Zero

function Wait-Foreground($Process, [string]$Title) {
    Wait-For "$Title in the foreground" {
        if ($Process.HasExited) { throw "$Title exited with code $($Process.ExitCode)." }
        $handle = [ArcForgeDesktop]::Find($Process.Id, $Title, $true)
        if ($handle -ne [IntPtr]::Zero) {
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $handle) { [void][ArcForgeDesktop]::SetForegroundWindow($handle) }
            if ([ArcForgeDesktop]::GetForegroundWindow() -eq $handle) { $handle }
        }
    }
}

function Wait-Edit([int]$AppId, [string]$Description) {
    Wait-For $Description {
        $focused = Get-Focused $AppId
        if ($focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit) { $focused }
    }
}

# Win+Space until the window's thread has the Japanese layout, then
# Ctrl+Caps Lock, which selects Hiragana.
function Enable-Hiragana([IntPtr]$Window, [int]$AppId) {
    $seen = [ordered]@{ layout_before = '{0:X8}' -f [ArcForgeDesktop]::LayoutHandle($Window); win_space = 0 }
    while (([ArcForgeDesktop]::LayoutHandle($Window) -band 0xFFFF) -ne 0x0411 -and $seen.win_space -lt 4) {
        Send-Chord $AppId 'Win+Space'
        $seen.win_space++
        Start-Sleep -Milliseconds 400
    }
    $seen.layout = '{0:X8}' -f [ArcForgeDesktop]::LayoutHandle($Window)
    if (([ArcForgeDesktop]::LayoutHandle($Window) -band 0xFFFF) -ne 0x0411) {
        throw "Japanese input did not become active: $($seen.layout)."
    }
    Send-Chord $AppId 'Ctrl+CapsLock'
    Start-Sleep -Milliseconds 750
    $seen
}

function Press([string]$Chord) { Send-Chord $app.Id $Chord }

# 'text' is the text of the field with the composition. The rest must stay as
# it is while the input method composes.
function Get-State {
    $focused = Get-Focused $app.Id
    [ordered]@{
        text = Get-ElementValue $focused
        focus = if ($focused) { "$($focused.Current.ControlType.ProgrammaticName -replace '^ControlType\.', '') $($focused.Current.Name)" }
        title = [ArcForgeDesktop]::Title($workspace)
        rows = (Get-VisibleNames $workspace @($guide, $other)) -join ', '
        selected = @(Get-Rows $workspace | ForEach-Object { $_.Current.Name } | Where-Object { Test-Selected $workspace $_ }) -join ', '
        source_unchanged = (Get-FileHash -LiteralPath $fixture).Hash -ceq $originalHash
    }
}

function Get-ReferenceState {
    $focused = Get-Focused $reference.Id
    [ordered]@{
        text = Get-ElementValue (Find-Named $referenceWindow 'Composition')
        focus = if ($focused) { $focused.Current.Name }
        confirmed = Get-ElementValue $referenceEdit
    }
}

# Press a key that belongs to the input method. With $Changes the key must
# give another text; the input method can be slow at its first conversion.
function Press-Composing($Process, [string]$Chord, $Result, [bool]$Changes = $true) {
    $previous = $Result.text
    Send-Chord $Process.Id $Chord
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 250
        $state = if ($app) { Get-State } else { Get-ReferenceState }
    } while ($Changes -and $state.text -ceq $previous -and $clock.Elapsed.TotalSeconds -lt 4)
    $Result.trail.Add([ordered]@{ key = $Chord; state = $state })
    $Result.text = $state.text
    foreach ($part in @($state.Keys | Where-Object { $_ -ne 'text' })) {
        if ("$($state[$part])" -cne "$($Result.before[$part])") {
            throw "$Chord during the composition changed the $part from '$($Result.before[$part])' to '$($state[$part])'."
        }
    }
}

# Type the reading, convert it and go through the keys a user has then. The
# word ends up selected in the candidate list.
function Compose($Process, [string]$Name) {
    $before = if ($app) { Get-State } else { Get-ReferenceState }
    $result = [ordered]@{ before = $before; text = $before.text; trail = [Collections.Generic.List[object]]::new() }
    $report[$Name] = $result
    foreach ($key in 'N', 'I', 'H', 'O', 'N', 'N') { Press-Composing $Process $key $result }
    if ($result.text -cne $reading) { throw "The reading is '$($result.text)', not '$reading'." }
    foreach ($key in 'Left', 'Right') {
        Press-Composing $Process $key $result $false
        if ($result.text -cne $reading) { throw "$key changed the reading to '$($result.text)'." }
    }
    Press-Composing $Process 'Space' $result
    if ($result.text -ceq $reading -or -not $result.text) { throw "Space did not convert the reading: '$($result.text)'." }
    # The second Space opens the list of candidates.
    Press-Composing $Process 'Space' $result
    $listed = $result.text
    Press-Composing $Process 'Down' $result
    if ($result.text -ceq $listed) { throw 'Down did not select another candidate.' }
    for ($i = 0; $i -eq 0 -or ($i -lt 8 -and $result.text -cne $word); $i++) { Press-Composing $Process 'Up' $result }
    if ($result.text -cne $word) { throw "The candidate $word was not found; the last one is '$($result.text)'." }
}

# Escape closes the list, brings the reading back and cancels the composition.
# The field then has the text it had before.
function Cancel-Composition($Process, [string]$Name) {
    $result = $report[$Name]
    for ($i = 1; $i -le 5; $i++) {
        Press-Composing $Process 'Escape' $result
        if ("$($result.text)" -ceq "$($result.before.text)") { $result.escapes = $i; return }
    }
    throw "Escape left '$($result.text)' in the field, not '$($result.before.text)'."
}

function Save-Frame([string]$Name) {
    $size = [ArcForgeDesktop]::Capture($workspace, $app.Id, (Join-Path $Output "$Name.png"))
    $report.frames.Add([ordered]@{ name = "$Name.png"; size = $size; title = [ArcForgeDesktop]::Title($workspace) })
}

# The same steps in a standard Windows edit.
function Test-ReferenceEdit {
    $contexts = Join-Path $Output 'input-contexts.json'
    $script:reference = Start-Process -FilePath (Get-Command pwsh).Source -PassThru `
        -ArgumentList "-NoProfile -NonInteractive -STA -File `"$PSScriptRoot/windows_ime_reference_edit.ps1`" -Report `"$contexts`"" `
        -RedirectStandardError (Join-Path $Output 'reference-stderr.log')
    $script:referenceWindow = Wait-Foreground $reference 'Windows IME reference edit'
    $script:referenceEdit = Wait-Edit $reference.Id 'the reference edit'
    $class = [ArcForgeDesktop]::ClassOf([IntPtr]$referenceEdit.Current.NativeWindowHandle)
    $report.reference_edit = [ordered]@{ class = $class; input = Enable-Hiragana $referenceWindow $reference.Id }
    if ($class -notmatch 'EDIT') { throw 'The reference is not a standard Windows edit.' }
    Compose $reference 'reference_canceled'
    Cancel-Composition $reference 'reference_canceled'
    Compose $reference 'reference'
    Send-Chord $reference.Id 'Enter'
    $report.reference_edit.confirmed = Wait-For 'the word in the standard edit' {
        $value = Get-ElementValue $referenceEdit
        if ($value -ceq $word) { $value }
    }
    $report.reference_edit.input_contexts = Get-Content -LiteralPath $contexts -Raw | ConvertFrom-Json
    Stop-Process -Id $reference.Id
    [void]$reference.WaitForExit(5000)
}

try {
    $report.stage = 'compose in a standard Windows edit'
    Test-ReferenceEdit

    $report.stage = 'open the archive'
    $app = Start-Process -FilePath $Application -ArgumentList ('"' + $fixture + '"') -PassThru `
        -RedirectStandardError (Join-Path $Output 'application-stderr.log')
    $workspace = Wait-Foreground $app $title
    $null = Wait-For 'both rows' { (Get-VisibleNames $workspace @($guide, $other)).Count -eq 2 }
    [ArcForgeDesktop]::MoveIntoView($workspace)
    Move-PointerAside $workspace
    $report.dpi = [ArcForgeDesktop]::GetDpiForWindow($workspace)
    $report.client_pixels = [ArcForgeDesktop]::ClientSize($workspace)

    # A canceled composition over a selected query must bring the query back,
    # and the rows must stay filtered by it.
    $report.stage = 'cancel a composition in Search'
    Press 'Ctrl+F'
    $null = Wait-Edit $app.Id 'the focused Search field'
    [ArcForgeDesktop]::TypeText($app.Id, 'guide')
    $null = Wait-For 'the rows filtered by guide' { ((Get-VisibleNames $workspace @($guide, $other)) -join '|') -ceq $guide }
    Press 'Ctrl+A'
    $report.input = Enable-Hiragana $workspace $app.Id
    Compose $app 'search_canceled'
    Cancel-Composition $app 'search_canceled'

    $report.stage = 'confirm a composition in Search'
    Press 'Ctrl+A'
    Press 'Backspace'
    $null = Wait-For 'both rows after the query is cleared' {
        (Get-VisibleNames $workspace @($guide, $other)).Count -eq 2 -and -not (Get-ElementValue (Get-Focused $app.Id))
    }
    Compose $app 'search'
    Save-Frame '01-conversion-candidates'
    Press 'Enter'
    $report.search.after_return = Wait-For 'the confirmed query and the matching row' {
        $state = Get-State
        if ($state.text -ceq $word -and $state.rows -ceq $guide) { $state }
    }
    if ($report.search.after_return.focus -cne $report.search.before.focus) { throw 'The Return that confirmed the word left Search.' }
    Save-Frame '02-confirmed-search'
    Press 'Enter'
    $report.search.after_second_return = Wait-For 'the focus out of Search' {
        $state = Get-State
        if ($state.focus -and $state.focus -cne $report.search.before.focus) { $state }
    }
    if ($report.search.after_second_return.rows -cne $guide) { throw 'The second Return did not keep the query.' }

    $report.stage = 'cancel a composition in Rename'
    Press 'Ctrl+F'
    $null = Wait-Edit $app.Id 'the focused Search field'
    Press 'Ctrl+A'
    Press 'Backspace'
    $null = Wait-For 'both rows before Rename' { (Get-VisibleNames $workspace @($guide, $other)).Count -eq 2 }
    Press 'Escape'
    $null = Wait-For 'the focus out of Search' {
        $focus = (Get-State).focus
        $focus -and $focus -cne $report.search.before.focus
    }
    for ($i = 0; $i -lt 4 -and -not (Test-Selected $workspace $other); $i++) { Press 'Down'; Start-Sleep -Milliseconds 250 }
    if (-not (Test-Selected $workspace $other)) { throw "$other did not become the selected row." }
    Press 'F2'
    $null = Wait-For 'the Rename editor' { (Get-ElementValue (Get-Focused $app.Id)) -ceq $other }
    Press 'Ctrl+A'
    $report.rename_input = Enable-Hiragana $workspace $app.Id
    Compose $app 'rename_canceled'
    Cancel-Composition $app 'rename_canceled'

    $report.stage = 'confirm a composition in Rename'
    Press 'Ctrl+A'
    Compose $app 'rename'
    Save-Frame '03-rename-conversion-candidates'
    Press-Composing $app 'Enter' $report.rename $false
    if ($report.rename.text -cne $word) { throw "The first Return left '$($report.rename.text)' in the Rename editor." }
    Save-Frame '04-rename-confirmed-draft'
    Press 'Enter'
    $report.rename.staged_rows = @(Wait-For 'the staged name' {
        $rows = @(Get-VisibleNames $workspace @($word, $guide, $other))
        if ([ArcForgeDesktop]::Title($workspace) -ceq "*$title" -and ($rows -join '|') -ceq "$word|$guide") { $rows }
    })
    Save-Frame '05-rename-staged'
    if ((Get-FileHash -LiteralPath $fixture).Hash -cne $originalHash) { throw 'The source ZIP changed.' }
    $report.source_unchanged = $true
    $report.status = 'passed'
} catch {
    $report.reason = $_.Exception.GetBaseException().Message
    $process = if ($app) { $app } else { $reference }
    if ($process -and -not $process.HasExited) {
        $report.visible_windows = [ArcForgeDesktop]::Describe($process.Id)
        try {
            $report.focused = Describe-Element (Get-Focused $process.Id)
            $foreground = [ArcForgeDesktop]::GetForegroundWindow()
            if ($foreground -ne [IntPtr]::Zero) { [void][ArcForgeDesktop]::Capture($foreground, $process.Id, (Join-Path $Output 'failure.png')) }
        } catch { $report.failure_capture = $_.Exception.Message }
    }
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'ime.json') -Encoding utf8
    foreach ($process in $app, $reference) { if ($process -and -not $process.HasExited) { Stop-Process -Id $process.Id } }
}
