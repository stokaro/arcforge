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

function Read-Recap {
    $result = [ordered]@{ recap_window = $null; text = @() }
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 12) {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        $NarratorId = [int][ArcForgeDesktop]::ProcessOf($foreground)
        if (@(Get-Process -Name Narrator -ErrorAction SilentlyContinue | ForEach-Object Id) -contains $NarratorId -and
            [ArcForgeDesktop]::Title($foreground) -match 'Speech recap') {
            $result.recap_window = [ArcForgeDesktop]::Title($foreground)
            Start-Sleep -Milliseconds 800
            $lines = [Collections.Generic.List[string]]::new()
            $root = $null
            try {
                $root = Get-Root $foreground
                $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                    [System.Windows.Automation.Condition]::TrueCondition)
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
            # A newly mounted XAML host can expose only its own name.
            # That is window metadata, never a spoken phrase.
            $result.text = @($lines | Where-Object { $_ -and $_ -ne 'DesktopWindowXamlSource' } |
                Select-Object -Unique)
            if ($result.text.Count) { return $result }
        }
        Start-Sleep -Milliseconds 150
    }
    $result.foreground = [ArcForgeDesktop]::Title([ArcForgeDesktop]::GetForegroundWindow())
    return $result
}

if ($FreshClient) {
    Read-Recap | ConvertTo-Json -Compress -Depth 4
}
