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
