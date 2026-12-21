# Exercise the exact report checks from the hosted notification replay without
# starting the app, changing Settings or installing a package.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$scriptFile = Join-Path $PSScriptRoot 'check_windows_completion_alerts.ps1'
$errors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile($scriptFile, [ref]$null, [ref]$errors)
if ($errors.Count) { throw $errors[0] }
$check = $ast.Find({ param($item)
    $item -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
    $item.Name -eq 'Assert-CompletionReport'
}, $true)
if (-not $check) { throw 'Missing notification result check.' }
. ([scriptblock]::Create($check.Extent.Text))

function New-Report([string[]]$Names) {
    $payload = [ordered]@{ notifications = [ordered]@{}; packages = [Collections.Generic.List[object]]::new() }
    foreach ($name in $Names) {
        $steps = [Collections.Generic.List[object]]::new()
        foreach ($number in 2..6) { $steps.Add([ordered]@{ step = "$number"; result = 'passed' }) }
        $payload.packages.Add([ordered]@{ package = $name; steps = $steps })
    }
    $payload
}

function Expect-Failure([scriptblock]$Change, [string]$Expected) {
    $payload = New-Report @('portable', 'msi')
    & $Change $payload
    try {
        Assert-CompletionReport $payload
    } catch {
        if ($_.Exception.Message -notlike "*$Expected*") { throw }
        return
    }
    throw "Accepted an invalid report. Expected $Expected."
}

# Success reports omit both optional error fields.
Assert-CompletionReport (New-Report @('portable', 'msi'))
Assert-CompletionReport (New-Report @('build')) -FromBuild
Expect-Failure { param($r) $r.error = 'Installation failed' } 'Installation failed'
Expect-Failure { param($r) $r.notifications.error = 'Settings failed' } 'Settings failed'
Expect-Failure { param($r) $r.packages.RemoveAt(1) } 'Incomplete notification check'
Expect-Failure { param($r) $r.packages[1].steps.RemoveAt(3) } 'Incomplete steps for msi'
Expect-Failure { param($r) $r.packages[0].steps[0].result = 'blocked' } 'failed or were blocked'
Expect-Failure { param($r) $r.packages[1].steps[4].result = 'failed' } 'failed or were blocked'
Write-Host 'Notification report checks passed.'

# The notification runner adds a display driver to the installed folder.
# Leaving the DLL behind makes the next portable-mode check see an installation.
$driverCheck = $ast.Find({ param($item)
    $item -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
    $item.Name -eq 'Invoke-WithTestDriver'
}, $true)
if (-not $driverCheck) { throw 'Missing scoped display driver for the installed package.' }
. ([scriptblock]::Create($driverCheck.Extent.Text))
$fixture = [IO.Directory]::CreateTempSubdirectory('af-alerts-')
try {
    $driver = Join-Path $fixture.FullName 'driver'
    $folder = $fixture.CreateSubdirectory('app').FullName
    $dest = Join-Path $folder 'opengl32.dll'
    [IO.File]::WriteAllText($driver, 'fixture')
    Invoke-WithTestDriver $driver $folder {
        if ([IO.File]::ReadAllText($dest) -ne 'fixture') { throw 'Missing driver during the test.' }
    }
    if ([IO.File]::Exists($dest)) { throw 'The test driver survived the check.' }
    try {
        Invoke-WithTestDriver $driver $folder { throw 'Test interrupted.' }
        throw 'Lost the test failure.'
    } catch {
        if ($_.Exception.Message -ne 'Test interrupted.') { throw }
    }
    if ([IO.File]::Exists($dest)) { throw 'The test driver survived a failure.' }
    [IO.File]::WriteAllText($dest, 'existing')
    try {
        Invoke-WithTestDriver $driver $folder { throw 'Replaced an existing driver.' }
        throw 'Accepted an existing driver.'
    } catch [IO.IOException] { }
    if ([IO.File]::ReadAllText($dest) -ne 'existing') { throw 'Changed an existing driver.' }
} finally {
    $fixture.Delete($true)
}
Write-Host 'Notification driver cleanup checks passed.'

# A hosted desktop can insert a Terminal button between enumeration and
# the right-click. Both jump lists have the same Close window command.
foreach ($name in 'Get-ArcForgeCloseCommand', 'Test-AlertActivation') {
    $function = $ast.Find({ param($item)
        $item -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $item.Name -eq $name
    }, $true)
    if (-not $function) { throw "Missing $name." }
    . ([scriptblock]::Create($function.Extent.Text))
}
$close = @{ text = 'X Close window'; x = 420 }
$pin = @{ text = 'Pin to taskbar' }
$code = @{ text = 'ArcForge' }
foreach ($wrong in 'Terminal', 'ArcForge notes', 'Command Prompt', '') {
    if (Get-ArcForgeCloseCommand @(@{ text = $wrong }, $pin, $close)) {
        throw "Offered to close another app ($wrong)."
    }
}
if (Get-ArcForgeCloseCommand @($code, $pin)) { throw 'No close command.' }
if (Get-ArcForgeCloseCommand @($code, $close, $close)) { throw 'Ambiguous close command.' }
if ((Get-ArcForgeCloseCommand @($code, $pin, $close)).x -ne 420) { throw 'Lost ArcForge Close window.' }

# Do not credit a single observation of a restored app. The frontmost
# window must stay ArcForge, without the driver bringing it forward.
$watch = @{ since = $null }
$restored = @{ foreground_is_arcforge = $true; main_minimized = $false }
$minimized = @{ foreground_is_arcforge = $true; main_minimized = $true }
$other = @{ foreground_is_arcforge = $false; main_minimized = $false }
foreach ($sample in @(
    @(0, $minimized), @(1200, $restored), @(1600, $other),
    @(2150, $restored), @(2500, $minimized), @(3100, $restored), @(3899, $restored)
)) {
    if (Test-AlertActivation $watch $sample[1] $sample[0]) { throw "Transient activation at $($sample[0]) ms." }
}
if (-not (Test-AlertActivation $watch $restored 3900)) { throw 'Lost the stable foreground.' }
Write-Host 'Notification activation and jump list checks passed.'
