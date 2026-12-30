param([Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {throw 'Expected a disposable interactive desktop.'}
. "$PSScriptRoot/windows_desktop_input.ps1"
$Output = (New-Item -ItemType Directory -Path $Output).FullName
# Follow check_windows_archive_folder_ui.ps1 on this disposable VM only.
# Dismiss the first-run overlay without selecting any privacy options.
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
Get-Process -Name UserOOBEBroker, CloudExperienceHostBroker, WWAHost -ErrorAction SilentlyContinue |
    Where-Object { $_.SessionId -eq $session } | Stop-Process -Force -ErrorAction SilentlyContinue
$sample = (New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP 'Illustrations')).FullName
$note = Join-Path $sample 'Notes.txt'
"Field notes / Dolomites`r`n`r`nThe lake was still before dawn."|Set-Content -LiteralPath $note
foreach($name in 'Documents','Research','Maps','Photos') {New-Item -ItemType Directory -Path (Join-Path $sample $name)|Out-Null}
$report = [ordered]@{desktop=Get-DesktopIdentity; apps=[ordered]@{}}
function Get-Controls([IntPtr]$h,[int[]]$bounds) {
    $root=[Windows.Automation.AutomationElement]::FromHandle($h)
    $children=$root.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)
    foreach($child in $children) {
        try {
            $info=$child.Current
            $type=$info.ControlType.ProgrammaticName
            if ($info.IsOffscreen -or $type -notmatch 'Button|Edit|TabItem|ToolBar|MenuItem|ComboBox|CheckBox|TitleBar|ListItem|TreeItem|StatusBar'){continue}
            $rect=$info.BoundingRectangle
            if($rect.IsEmpty){continue}
            $name = $info.Name
            if($name -notmatch '^(Close|Restore|Maximi[zs]e|Minimi[zs]e|Search|Search settings|Find a setting|Open|Save|Home|File|Edit|View|New tab|Back|Forward|Undo|Redo|Documents|Photos|Research|Maps|Notes.txt|New|Share|Cut|Copy|Paste|Sort|Zoom|Settings)$'){$name=''}
            [ordered]@{type=$type.Replace('ControlType.','');label=$name;x=[int]($rect.X-$bounds[0]);y=[int]($rect.Y-$bounds[1]);w=[int]$rect.Width;h=[int]$rect.Height}
        }catch{}
    }
}
function Measure-App([string]$id,[string[]]$allowed,[scriptblock]$open){
    $record=[ordered]@{status='unavailable'}
    $report.apps[$id]=$record
    try {
        & $open | Out-Null
        $stop=[DateTime]::UtcNow.AddSeconds(22)
        do {
            Start-Sleep -Milliseconds 400
            if ($id -in 'Settings','Colors') {
                $window=Get-Process -Name SystemSettings,ApplicationFrameHost -ErrorAction SilentlyContinue|Where-Object {$_.MainWindowHandle -ne 0 -and $_.MainWindowTitle -eq 'Settings'}|Select-Object -First 1
                if($window){[void][ArcForgeDesktop]::SetForegroundWindow($window.MainWindowHandle)}
            }
            $hwnd=[ArcForgeDesktop]::GetForegroundWindow()
            $owner=[ArcForgeDesktop]::ProcessOf($hwnd)
            $proc=Get-Process -Id $owner -ErrorAction SilentlyContinue
            if($proc -and $proc.ProcessName -in $allowed){break}
        } while ([DateTime]::UtcNow -lt $stop)
        if(!$proc -or $proc.ProcessName -notin $allowed){throw "No foreground $id window"}
        Start-Sleep -Seconds 3
        [void][ArcForgeDesktop]::SetForegroundWindow($hwnd)
        if ($id -eq 'Explorer' -and [ArcForgeDesktop]::ClassOf($hwnd) -ne 'CabinetWClass'){throw 'Not a folder window'}
        for ($i=0;$i -lt 3;$i++) {
            [ArcForgeDesktop]::FitFrame($hwnd,1536,921)
            Start-Sleep -Milliseconds 480
        }
        [ArcForgeDesktop]::MovePointer(3,3)
        Start-Sleep -Milliseconds 1500
        if([ArcForgeDesktop]::GetForegroundWindow() -ne $hwnd){throw 'Window lost focus.'}
        $record.process=$proc.ProcessName
        $record.version=$proc.MainModule.FileVersionInfo.FileVersion
        $record.dpi=[ArcForgeDesktop]::GetDpiForWindow($hwnd)
        $record.bounds=[ArcForgeDesktop]::FrameBounds($hwnd)
        $record.dimensions=[ArcForgeDesktop]::Capture($hwnd,[int]$owner,(Join-Path $Output "$id.png"))
        $record.status='captured'
        $record.controls=@(Get-Controls $hwnd $record.bounds)
    } catch { $record.reason=$_.Exception.Message;Write-Warning "$id $($record.reason)" }
    $report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $Output 'apps.json')
}
try {
    & powershell.exe -NoProfile -File "$PSScriptRoot/probe_windows_motion_scale.ps1" -Report (Join-Path $Output 'scale.json') -Percent 150 |Out-Host
    Measure-App 'Settings' @('SystemSettings','ApplicationFrameHost') {Start-Process 'ms-settings:display'}
    Measure-App 'Colors' @('SystemSettings','ApplicationFrameHost') {Start-Process 'ms-settings:colors'}
    Get-Process -Name SystemSettings -ErrorAction SilentlyContinue|ForEach-Object {[void]$_.CloseMainWindow()}
    Start-Sleep -Seconds 1
    Measure-App 'Explorer' @('explorer') {Start-Process explorer.exe -ArgumentList $sample}
    Measure-App 'Notepad' @('Notepad') {Start-Process notepad.exe -ArgumentList $note}
    Measure-App 'Paint' @('mspaint','Paint') {
        if (Get-Command mspaint.exe -ErrorAction SilentlyContinue) {Start-Process mspaint.exe} else {
            $appId=(& powershell.exe -NoProfile -Command "(Get-StartApps -Name 'Paint' | Select-Object -First 1).AppID")
            if (!$appId) {throw 'No installed Paint package.'}
            Start-Process explorer.exe -ArgumentList "shell:AppsFolder\$appId"
        }
    }
    Measure-App 'Gallery' @('WinUIGallery','WinUI-Gallery','WinUIGallery.Desktop') {
        $appId=(& powershell.exe -NoProfile -Command "(Get-StartApps -Name 'WinUI *Gallery*' | Select-Object -First 1).AppID")
        if (!$appId) {throw 'Gallery not installed.'}
        Start-Process explorer.exe -ArgumentList "shell:AppsFolder\$appId"
    }
}finally{
    & powershell.exe -NoProfile -File "$PSScriptRoot/probe_windows_motion_scale.ps1" -Report (Join-Path $Output 'reset.json') -Percent 100|Out-Host
}
