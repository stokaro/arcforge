# Check the actual password fields without supplying or recording a password.
param([Parameter(Mandatory)][string]$Application, [Parameter(Mandatory)][string]$Output)
. "$PSScriptRoot/windows_desktop_input.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The check needs an interactive hosted desktop.'
}
$null = New-Item -ItemType Directory -Path $Output
$report = [ordered]@{
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    frames = [ordered]@{}
    status = 'failed'
}
$work = (New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
$env:ARCFORGE_PORTABLE_HOME = (New-Item -ItemType Directory -Path (Join-Path $work 'settings')).FullName
$sample = Join-Path $work 'Field notes.txt'
Set-Content -LiteralPath $sample -Value 'Public archive fixture'
$report.input_sha256 = (Get-FileHash -LiteralPath $sample).Hash
function Measure-Fields {
    @((Get-Root $form).FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::IsPasswordProperty, $true)) |
                Where-Object { Test-Shown $_ } | ForEach-Object { $_.Current.Name })
}
function Save-Form([string]$Scene) {
    Start-Sleep -Milliseconds 500
    $report.frames[$Scene] = @{
        pixels = [ArcForgeDesktop]::Capture($form, $app.Id, (Join-Path $Output "$Scene.png"))
        dpi = [ArcForgeDesktop]::GetDpiForWindow($form)
        fields = @(Measure-Fields)
    }
}
$app = Start-Process -FilePath $Application -ArgumentList ('--compress -- "' + $sample + '"') -PassThru
$form = [IntPtr]::Zero
try {
    $form = Wait-For 'the short creation form' {
        $w = [ArcForgeDesktop]::Find($app.Id, 'New archive', $true)
        if ($w -ne [IntPtr]::Zero -and (Find-Named $w 'More options')) { $w }
    } 30
    $null = Wait-For 'the focused name' {
        $edit = [ArcForgeNativeFocus]::FocusedEdit($form)
        $edit -ne [IntPtr]::Zero -and [ArcForgeNativeFocus]::EditText($edit) -ceq 'Field notes.txt.zip'
    }
    $report.initial_focus = Get-NativeFocus $form
    [ArcForgeDesktop]::MovePointer(4,4)
    Save-Form 'initial'
    if ($report.frames.initial.fields.Count) { throw 'Unexpected password fields.' }
    $report.trail = Move-FocusTo $app.Id @('Password')
    Send-Chord $app.Id 'Space'
    $null = Wait-For 'two protected text fields' { @(Measure-Fields).Count -eq 2 }
    Save-Form 'confirmation'
    $null = Move-FocusTo $app.Id @('More options')
    Send-Chord $app.Id 'Space'
    $null = Wait-For 'the full form' { Find-Named $form 'Fewer options' }
    Save-Form 'full'
    $null = Move-FocusTo $app.Id @('Fewer options') -Maximum 80
    Send-Chord $app.Id 'Space'
    $null = Wait-For 'two protected fields after returning' {
        (Find-Named $form 'More options') -and @(Measure-Fields).Count -eq 2
    }
    Save-Form 'short'
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'dismissed creation form' { $app.HasExited -or [ArcForgeDesktop]::Find($app.Id, 'New archive', $true) -eq [IntPtr]::Zero }
    if ((Get-FileHash -LiteralPath $sample).Hash -cne $report.input_sha256 -or
        @(Get-ChildItem -LiteralPath $work -File -Force).Count -ne 1) { throw 'Cancel altered inputs or wrote output.' }
    $report.status = 'passed'
} catch {
    $report.error = $_.Exception.Message
    if ($form -ne [IntPtr]::Zero -and -not $app.HasExited) { Save-Form 'failure' }
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'check.json')
    if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
    $app.Dispose()
}
