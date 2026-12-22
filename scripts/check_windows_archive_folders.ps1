# Run the standard-user acceptance test only in a fresh hosted runner.
# No account or profile from the surrounding machine is used.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Application)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This test requires a disposable GitHub-hosted runner.'
}
$python = (Get-Command python.exe).Source
$name = 'af' + [guid]::NewGuid().ToString('N').Substring(0, 12)
$work = Join-Path $env:SystemDrive $name
$secret = ConvertTo-SecureString ('Af-' + [guid]::NewGuid().ToString('N') + '-3a') -AsPlainText -Force
$account = New-LocalUser -Name $name -Password $secret -AccountNeverExpires
try {
    $sid = $account.SID.Value
    $users = Get-LocalGroup -SID 'S-1-5-32-545'
    if (-not (Get-LocalGroupMember -Group $users | Where-Object { $_.SID -eq $account.SID })) {
        Add-LocalGroupMember -Group $users -Member $account
    }
    New-Item -ItemType Directory -Path $work | Out-Null
    icacls $work /grant "${name}:(OI)(CI)M" | Out-Null
    if ($LASTEXITCODE) { throw 'Cannot prepare the test folder' }
    Copy-Item -LiteralPath $Application -Destination (Join-Path $work 'arcforge.exe')
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'check_windows_archive_folders.py') -Destination (Join-Path $work 'test.py')
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'check_windows_folder_shell.ps1') -Destination (Join-Path $work 'shell.ps1')
    Copy-Item -LiteralPath 'assets/brand/hicolor/512.png' -Destination (Join-Path $work 'sample.png')
    $out = Join-Path $work 'output.txt'
    $err = Join-Path $work 'errors.txt'
    $identity = New-Object Management.Automation.PSCredential ".\$name", $secret
    $child = Start-Process -FilePath $python -ArgumentList '-IB', '-u', 'test.py' -Credential $identity -LoadUserProfile `
        -WorkingDirectory $work -PassThru -RedirectStandardOutput $out -RedirectStandardError $err
    try {
        if (-not $child.WaitForExit(1500000)) { throw 'The provider test exceeded ten minutes.' }
        $child.WaitForExit()
        $completed = Select-String -LiteralPath $out -Pattern '^Clean exit and unrelated file preserved$' -Quiet
        if (-not $completed -or ($null -ne $child.ExitCode -and $child.ExitCode -ne 0)) {
            throw 'Folder test did not reach clean shutdown.'
        }
    }
    finally {
        foreach ($log in $out, $err) {
            if (Test-Path -LiteralPath $log) { Get-Content -LiteralPath $log }
        }
    }
}
finally {
    Get-Process -IncludeUserName -ErrorAction SilentlyContinue |
        Where-Object { $_.UserName -eq "$env:COMPUTERNAME\$name" } |
        Stop-Process -Force -ErrorAction SilentlyContinue
    Remove-LocalUser -SID $account.SID
    Get-CimInstance Win32_UserProfile -Filter "SID='$sid'" | Remove-CimInstance -ErrorAction Continue
    if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
}
