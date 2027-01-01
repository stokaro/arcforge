# Read only the active Speech recap window of Narrator on a disposable
# runner. A fresh process can query UI Automation when the original
# client loses its connection after several windows have been closed.
param([switch]$FreshClient)
if ($FreshClient) {
    if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
        $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
        throw 'A disposable hosted Windows desktop is required.'
    }
    . "$PSScriptRoot/windows_desktop_input.ps1"
}

function Select-RecapText([string[]]$Lines) {
    # The XAML host and its scroll bars can be ready before the transcript.
    # Compare whole values so the history, including line endings, is intact.
    $Lines | Where-Object {
        -not [string]::IsNullOrWhiteSpace($_) -and
            $_ -notin @('DesktopWindowXamlSource', 'Speech recap', 'Vertical', 'Horizontal')
    } | Select-Object -Unique
}

function Read-Recap {
    $result = [ordered]@{ recap_window = $null; text = @(); scans = 0; descendants = 0 }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 12) {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        $NarratorId = [int][ArcForgeDesktop]::ProcessOf($foreground)
        if (@(Get-Process -Name Narrator -ErrorAction SilentlyContinue | ForEach-Object Id) -contains $NarratorId -and
            [ArcForgeDesktop]::Title($foreground) -match 'Speech recap') {
            $result.recap_window = [ArcForgeDesktop]::Title($foreground)
            $result.scans++
            Start-Sleep -Milliseconds 800
            $lines = [Collections.Generic.List[string]]::new()
            $root = $null
            try {
                $root = Get-Root $foreground
                $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                    [System.Windows.Automation.Condition]::TrueCondition)
                $result.descendants = $all.Count
                foreach ($node in $all) {
                    if ($node.Current.ProcessId -ne $NarratorId) { continue }
                    if ($node.Current.Name) { $lines.Add($node.Current.Name) }
                    $pattern = $null
                    if ($node.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$pattern)) {
                        $lines.Add($pattern.DocumentRange.GetText(32768))
                    }
                    $pattern = $null
                    if ($node.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
                        $lines.Add($pattern.Current.Value)
                    }
                }
            } catch {
                # The Speech recap HWND can be in front before UIA serves
                # its root. Retry only the read, never the key or the job.
                $cause = $_.Exception.GetBaseException()
                if (-not $root -or $cause -is [System.TimeoutException] -or
                    $cause -is [System.Windows.Automation.ElementNotAvailableException]) {
                    $result.last_read_error = $cause.GetType().FullName
                    continue
                }
                throw
            }
            $result.text = @(Select-RecapText $lines)
            if ($result.text.Count) { return $result }
        }
        Start-Sleep -Milliseconds 150
    }
    $result.foreground = [ArcForgeDesktop]::Title([ArcForgeDesktop]::GetForegroundWindow())
    return $result
}

function Read-FreshRecap {
    $json = & "$PSHOME/pwsh.exe" -NoLogo -NoProfile -NonInteractive -File $PSCommandPath -FreshClient
    if ($LASTEXITCODE) { throw 'The fresh Speech recap reader failed.' }
    $json | ConvertFrom-Json -AsHashtable
}

# Query the same open window with a fresh UIA client before disturbing
# focus. Reopen at most once. A readable transcript, even if it is missing
# an expected phrase, is final. No application action is repeated here.
function Read-WorkspaceRecap([Collections.IDictionary]$Record, [scriptblock]$Open, [scriptblock]$Close) {
    $Record.reads = [Collections.Generic.List[object]]::new()
    $Record.attempts = 0
    for ($window = 1; $window -le 2; $window++) {
        & $Open
        try {
            do {
                $fresh = $Record.attempts -gt 0
                $read = if ($fresh) { Read-FreshRecap } else { Read-Recap }
                $read.fresh_client = $fresh
                $read.window_number = $window
                $Record.reads.Add($read)
                $Record.attempts++
                $Record.recap_window = $read.recap_window
                $Record.text = $read.text
                if ($Record.recap_window -and $Record.text.Count) { return }
            } while (-not $fresh -and $read.recap_window)
        } finally {
            & $Close
        }
    }
}

if ($FreshClient) {
    Read-Recap | ConvertTo-Json -Compress -Depth 4
}
