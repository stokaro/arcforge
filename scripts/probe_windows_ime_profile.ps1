param(
    [Parameter(Mandatory)][string]$Report,
    [Parameter(Mandatory)][string]$ServicingLog
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The input profile probe requires a disposable interactive hosted Windows desktop.'
}

$capability = 'Language.Basic~~~ja-JP~0.0.1.0'
$record = [ordered]@{
    status = 'blocked'
    stage = 'start'
    run = $env:GITHUB_RUN_ID
    os = [Environment]::OSVersion.Version.ToString()
    architecture = $env:RUNNER_ARCH
    capability = $capability
}
function Write-Record {
    $record | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Report -Encoding UTF8
}
try {
    $record.stage = 'Capability query'
    Write-Record
    $previous = Get-WindowsCapability -Online -Name $capability
    if ($null -eq $previous) { throw 'Windows did not list the Japanese basic language capability.' }
    $record.previous_capability_state = $previous.State.ToString()
    if ($previous.State.ToString() -ne 'Installed') {
        $record.stage = 'Capability installation'
        Write-Record
        Write-Host "Installing $capability through Windows servicing. Previous state: $($previous.State)."
        $install = Add-WindowsCapability -Online -Name $capability -LogPath $ServicingLog -LogLevel WarningsInfo
        $record.restart_needed = [bool]$install.RestartNeeded
        if ($install.RestartNeeded) { throw 'Windows needs a restart to finish provisioning Japanese input.' }
    }
    $record.capability_state = (Get-WindowsCapability -Online -Name $capability).State.ToString()
    if ($record.capability_state -ne 'Installed') { throw 'Windows did not finish installing Japanese input.' }

    $record.stage = 'Current user input profiles'
    $languages = Get-WinUserLanguageList
    $record.original_languages = @($languages | ForEach-Object { $_.LanguageTag })
    if ('ja-JP' -notin $record.original_languages -and 'ja' -notin $record.original_languages) {
        $languages.Add('ja-JP')
        Set-WinUserLanguageList -LanguageList $languages -Force
    }
    $currentLanguages = Get-WinUserLanguageList
    $record.current_languages = @($currentLanguages | ForEach-Object { $_.LanguageTag })
    $record.input_method_tips = @(
        foreach ($language in $currentLanguages) {
            if ($language.LanguageTag -in @('ja-JP', 'ja')) { $language.InputMethodTips }
        }
    )
    $imeTips = @($record.input_method_tips | Where-Object { $_ -match '^0411:\{[0-9a-f-]{36}\}\{[0-9a-f-]{36}\}$' })
    if ($imeTips.Count -ne 1) { throw 'The runner must expose exactly one Japanese Text Services input profile.' }
    $record.stage = 'Persist initial input method for the isolated replay'
    Set-WinDefaultInputMethodOverride -InputTip $imeTips[0]
    $record.default_input_method = (Get-WinDefaultInputMethodOverride).InputMethodTip
    if ($record.default_input_method -ine $imeTips[0]) {
        throw 'The selected Japanese input profile did not become the runner default.'
    }
    $record.stage = 'Profile available'
    $record.status = 'profile_available'
} catch {
    $record.error = $_.Exception.GetBaseException().Message
    throw
} finally {
    Write-Record
}
