# Capture only the explicitly opened, blank reference windows on a hosted
# Windows 11 desktop. The control names and file versions identify the
# available implementation. A missing app is an evidence gap.
param([Parameter(Mandatory)][string]$Output)
. "$PSScriptRoot/windows_desktop_input.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The reference check requires a disposable interactive desktop.'
}
$null = New-Item -ItemType Directory -Path $Output
$report = [ordered]@{ source = $env:GITHUB_SHA; desktop = Get-DesktopIdentity; apps = @{} }
foreach ($name in 'Notepad', 'Paint') {
    $file = if ($name -eq 'Paint') { 'mspaint.exe' } else { 'notepad.exe' }
    $entry = [ordered]@{ status = 'unavailable' }
    $report.apps[$name] = $entry
    $opened = [IntPtr]::Zero
    try {
        $prior = @(Get-Process -Name $name, ([IO.Path]::GetFileNameWithoutExtension($file)) -ErrorAction SilentlyContinue |
            ForEach-Object Id)
        if ($prior.Count) { throw "$name was already running." }
        Start-Process -FilePath $file
        # The Windows app execution alias can exit before the app starts.
        $opened = Wait-For "$name in the foreground" {
            $handle = [ArcForgeDesktop]::GetForegroundWindow()
            $processId = [ArcForgeDesktop]::ProcessOf($handle)
            $app = Get-Process -Id $processId -ErrorAction SilentlyContinue
            if ($app -and $app.ProcessName -in @($name, [IO.Path]::GetFileNameWithoutExtension($file)) -and
                [ArcForgeDesktop]::Title($handle) -like "*$name*") { $handle }
        } 25
        [ArcForgeDesktop]::MoveIntoView($opened, 10, 10)
        Start-Sleep -Seconds 2
        if ([ArcForgeDesktop]::GetForegroundWindow() -ne $opened) { throw "$name lost focus before capture." }
        $app = Get-Process -Id ([ArcForgeDesktop]::ProcessOf($opened))
        $entry.dpi = [ArcForgeDesktop]::GetDpiForWindow($opened)
        $entry.window = [ArcForgeDesktop]::FrameSize($opened)
        $entry.capture = [ArcForgeDesktop]::Capture($opened, $app.Id, "$Output/$name.png")
        $entry.class = [ArcForgeDesktop]::ClassOf($opened)
        $entry.status = 'captured'
        # Process.FileVersionInfo is an optional PowerShell type extension.
        # Read the file itself after capture, including on an app alias launch.
        if ($app.Path) { $entry.version = (Get-Item -LiteralPath $app.Path).VersionInfo.FileVersion }
    } catch {
        $entry.reason = $_.Exception.GetBaseException().Message
        Write-Warning "$name unavailable for comparison. $($entry.reason)"
    } finally {
        if ($opened -ne [IntPtr]::Zero) { [ArcForgeDesktop]::Close($opened) }
    }
}
$report | ConvertTo-Json -Depth 6 | Set-Content "$Output/references.json"
