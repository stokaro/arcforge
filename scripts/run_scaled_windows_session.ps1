# Run a command in a new Windows session whose desktop has the given scale.
#
# A hosted runner's own desktop stops at 125%, and a monitor's scale above
# what its size allows cannot be set. A Remote Desktop session takes its size
# and scale from the client that opens it, so this script connects to the
# machine itself with the scale to check, and the new session of the same
# user runs the command at its logon.
#
# It changes the user's password and the Remote Desktop settings of the
# machine, so it runs only on a disposable hosted runner.
param(
    [Parameter(Mandatory)][ValidateSet(100, 125, 150, 175, 200, 250)][int]$Scale,
    [Parameter(Mandatory)][string]$Command,
    [Parameter(Mandatory)][string]$Output,
    # The FreeRDP client, such as the one of MSYS2.
    [Parameter(Mandatory)][string]$Client,
    [int]$Width = 2560,
    [int]$Height = 1600,
    [int]$Minutes = 20
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This changes the password of the user and the Remote Desktop settings; it runs only on a hosted runner.'
}
New-Item -ItemType Directory -Force -Path $Output | Out-Null
$Output = (Resolve-Path -LiteralPath $Output).Path

$server = 'HKLM:\SYSTEM\CurrentControlSet\Control\Terminal Server'
Set-ItemProperty $server fDenyTSConnections 0
# A second session of the same user, beside the one this script runs in.
Set-ItemProperty $server fSingleSessionPerUser 0
Set-ItemProperty "$server\WinStations\RDP-Tcp" UserAuthentication 0
Enable-NetFirewallRule -DisplayGroup 'Remote Desktop' -ErrorAction SilentlyContinue
Restart-Service TermService -Force

$bytes = [byte[]]::new(24)
[Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
$password = 'Aa1!' + [Convert]::ToBase64String($bytes).Replace('/', 'x').Replace('+', 'y').Replace('=', 'z')
Write-Host "::add-mask::$password"
Set-LocalUser -Name $env:USERNAME -Password (ConvertTo-SecureString $password -AsPlainText -Force)

# The session's logon runs this file with the environment of the job.
$done = Join-Path $Output 'exit-code.txt'
$log = Join-Path $Output 'session.log'
$job = Join-Path $Output 'session.ps1'
$environment = Get-ChildItem Env: | Where-Object {
    $_.Name -notin 'SESSIONNAME', 'GITHUB_TOKEN' -and $_.Name -notmatch '^(ACTIONS_|LOCALAPPDATA$|APPDATA$|TEMP$|TMP$)'
} | ForEach-Object { "`$env:$($_.Name -replace '[^A-Za-z0-9_]', '') = '$($_.Value.Replace("'", "''"))'" }
@"
$($environment -join "`n")
Set-Location -LiteralPath '$((Get-Location).Path.Replace("'", "''"))'
`$code = 1
try {
    "session `$([Diagnostics.Process]::GetCurrentProcess().SessionId) started" | Out-File '$log'
    Add-Type -Namespace ArcForge -Name Dpi -MemberDefinition @'
[DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
[DllImport("user32.dll")] public static extern uint GetDpiForSystem();
'@
    # Per monitor, version 2: an unaware thread is told 96 at any scale.
    [void][ArcForge.Dpi]::SetThreadDpiAwarenessContext([IntPtr]-4)
    `$dpi = [ArcForge.Dpi]::GetDpiForSystem()
    "the desktop has `$dpi DPI" | Out-File -Append '$log'
    if (`$dpi -ne $(96 * $Scale / 100)) { throw "The session's desktop has `$dpi DPI instead of $Scale%." }
    & { $Command } *>&1 | Out-File -Append '$log'
    `$code = `$LASTEXITCODE
} catch { `$_ | Out-File -Append '$log' }
[IO.File]::WriteAllText('$done', "`$code")
# The next connection would return to a session that stays, and run nothing.
logoff.exe
"@ | Set-Content -Encoding UTF8 -LiteralPath $job
$startup = Join-Path ([Environment]::GetFolderPath('Startup')) 'arcforge-scaled-session.cmd'
"@start """" /min pwsh -NoProfile -ExecutionPolicy Bypass -File ""$job""" | Set-Content -Encoding ASCII -LiteralPath $startup

$clientLog = Join-Path $Output 'client.log'
$arguments = @(
    '/v:127.0.0.1', "/u:$env:USERNAME", "/p:$password", '/cert:ignore',
    "/size:${Width}x$Height", "/scale-desktop:$Scale", '/scale-device:100',
    '/bpp:32', '/sec:tls', '/log-level:INFO'
)
$connection = $null
# Wait for an earlier session of this script to end.
for ($wait = 0; $wait -lt 30 -and (& quser.exe 2>&1 | Select-String 'rdp-tcp|Disc'); $wait++) { Start-Sleep -Seconds 1 }
try {
    $connection = Start-Process -FilePath $Client -ArgumentList $arguments -PassThru `
        -RedirectStandardOutput $clientLog -RedirectStandardError "$clientLog.err"
    $deadline = [DateTime]::UtcNow.AddMinutes($Minutes)
    while (-not (Test-Path -LiteralPath $done)) {
        if ($connection.HasExited) { throw "The client ended with $($connection.ExitCode) before the command did." }
        if ([DateTime]::UtcNow -gt $deadline) { throw 'The command did not finish in the session.' }
        Start-Sleep -Seconds 2
    }
    $code = [int](Get-Content -Raw -LiteralPath $done)
} finally {
    & quser.exe 2>&1 | Tee-Object (Join-Path $Output 'sessions.txt')
    Remove-Item -LiteralPath $startup -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $job -Force -ErrorAction SilentlyContinue
    if ($connection -and -not $connection.HasExited) { $connection.Kill() }
    foreach ($file in $log, $clientLog, "$clientLog.err") {
        if (Test-Path -LiteralPath $file) { Write-Host "== $file"; Get-Content -LiteralPath $file -Tail 60 }
    }
}
if ($code -ne 0) { throw "The command ended with $code." }
