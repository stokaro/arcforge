# These observations only run against disposable fixtures and settings.
param([Parameter(Mandatory)][string]$Application, [Parameter(Mandatory)][string]$Output)
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The checks require a disposable interactive hosted desktop.'
}
. "$PSScriptRoot/windows_desktop_input.ps1"
$Application = [IO.Path]::GetFullPath($Application)
$Output = (New-Item -ItemType Directory -Path $Output).FullName
function Press([string]$Key) { Send-Chord $app.Id $Key }
function Shot([string]$Name) {
    $fg = [ArcForgeDesktop]::GetForegroundWindow()
    if ([ArcForgeDesktop]::ProcessOf($fg) -ne $app.Id) { throw "Window not owned by ArcForge at $Name." }
    $report.frames[$Name] = [ordered]@{
        title = [ArcForgeDesktop]::Title($fg)
        dpi = [ArcForgeDesktop]::GetDpiForWindow($window)
        pixels = [ArcForgeDesktop]::Capture($window,$app.Id,(Join-Path $Output "$Name.png"))
    }
}
function Click-Control([IntPtr]$Hwnd, [string]$Label) {
    $b = Wait-For $Label {
        $el = Find-Named $Hwnd $Label
        if ((Test-Shown $el) -and $el.Current.IsEnabled) { $el.Current.BoundingRectangle }
    } 9
    [ArcForgeDesktop]::ClickAt($Hwnd, ($b.Left + $b.Width/2), ($b.Top + $b.Height/2), $true)
}
function Select-Note {
    $el = Wait-For 'archive list' { Find-Row $window 'Keep.txt' }
    $bounds = $el.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($window, ($bounds.Left + $bounds.Width / 2), ($bounds.Top + $bounds.Height / 2))
    $null = Wait-For 'selected original' { (Test-Selected $window 'Keep.txt') -and (Find-NamesContaining $window 'Data verified') }
}
function Owned-Prompt([string]$Name) {
    Wait-For "owned prompt for $Name" {
        $f = [ArcForgeDesktop]::GetForegroundWindow()
        if ($f -ne $window -and [ArcForgeDesktop]::ProcessOf($f) -eq $app.Id -and
            [ArcForgeDesktop]::Title($f) -ne 'Open archive') { $f }
    } 9
}


# Only two one-time encrypted fixtures on a throwaway GitHub desktop.
$profileDir = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
@{ appearance = 'light'; window = @{ width = 1120; height = 715 } } |
    ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $profileDir 'settings.json')
$work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString('N')))).FullName
$report = [ordered]@{
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    original = [ordered]@{}
    frames = [ordered]@{}
    status = 'failed'
    stage = 'create two disposable archives'
}
$fixtures = @{}
foreach ($name in 'Delivery','Postcards') {
    $fixture = Join-Path $work "$name.zip"
    $key = [guid]::NewGuid().ToString('N')
    [IO.File]::WriteAllText((Join-Path $work 'Guide.txt'), "Test notes for $name.")
    Push-Location $work
    try {
        & 7z.exe a -tzip -mem=AES256 "-p$key" "$name.zip" 'Guide.txt' | Out-Null
        if ($LASTEXITCODE) {throw 'Could not create fixture envelope.'}
    } finally {Pop-Location}
    python -I -c "import zipfile,sys;z=zipfile.ZipFile(sys.argv[1]);assert z.namelist()==['Guide.txt'] and z.infolist()[0].flag_bits&1" $fixture
    if ($LASTEXITCODE) {throw 'Outer member needs encryption.'}
    $fixtures[$name] = $key
    $report.original[$name] = (Get-FileHash -LiteralPath $fixture).Hash
}
function Check-Archive([string]$name,[string]$action) {
    $report.stage = "$name $action"
    $target = Join-Path $work "$name.zip"
    if (!$fixtures.ContainsKey($name) -or (Get-FileHash -LiteralPath $target).Hash -cne $report.original[$name]) {throw 'Unexpected archive.'}
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
    $start.ArgumentList.Add($target)
    $app = [Diagnostics.Process]::Start($start)
    try {
        $window = Wait-For 'opened test archive' {
            $w = [ArcForgeDesktop]::Find($app.Id,"$name.zip",$false)
            if ($w -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $w -and (Find-Named $w 'Test')) { $w }
        } 45
        [ArcForgeDesktop]::MoveIntoView($window)
        [ArcForgeDesktop]::MovePointer(4,4)
        Start-Sleep -Milliseconds 600
        $null = Select-ArchiveRow $app.Id 'Guide.txt'
        $null = Wait-For 'Enter password' { Find-Named $window 'Enter password…' }
        Start-Sleep -Milliseconds 500
        Click-Control $window 'Enter password…'
        if ($action -in 'remember','recheck') {
            $prompt = Owned-Prompt 'test password'
            $null = Wait-For 'native protected edit' {
                $c = [ArcForgeNativeFocus]::FocusedEdit($prompt)
                $c -ne [IntPtr]::Zero -and [ArcForgeDesktop]::HasPasswordStyle($c)
            }
            Start-Sleep -Milliseconds 500
            Shot "$name-$action-prompt"
            if ($action -eq 'recheck') {Press 'Escape'; return}
            Click-Control $prompt 'Remember in Credential Manager'
            Start-Sleep -Milliseconds 300
            Shot "$name-checked"
            Press 'Shift+Tab'
            $null = Wait-For 'return to native protected edit' {
                $c = [ArcForgeNativeFocus]::FocusedEdit($prompt)
                $c -ne [IntPtr]::Zero -and [ArcForgeDesktop]::HasPasswordStyle($c)
            }
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $prompt) {throw 'Lost password owner.'}
            [ArcForgeDesktop]::TypeText($app.Id,$fixtures[$name])
            Press 'Enter'
        }
        $null = Wait-For 'verified selection without a further password request' {
            [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Find-NamesContaining $window 'Data verified')
        } 15
        Start-Sleep -Milliseconds 1200
        Shot "$name-$action-preview"
        if ($action -eq 'forget') {
            Press 'Alt+A'
            $null = Wait-For 'Archive menu' { [ArcForgeDesktop]::PopupContains($app.Id,'Test archive') }
            Move-MenuTo $app.Id 'Forget remembered password'
            Shot "$name-selected"
            if (![ArcForgeDesktop]::PopupHighlighted($app.Id,'Forget remembered password')) {throw 'Single archive command not selected.'}
            Press 'Enter'
            $null = Wait-For 'just the fixture forgotten' { Find-NamesContaining $window 'Forgot the password remembered in Credential Manager' }
            Start-Sleep -Milliseconds 400
            Shot "$name-forgotten"
            if (!(Find-NamesContaining $window 'Data verified')) {throw 'Current access changed.'}
        }
    } finally {
        if (!$app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
        $app.Dispose()
    }
}
try {
    Check-Archive 'Delivery' 'remember'
    Check-Archive 'Postcards' 'remember'
    Check-Archive 'Delivery' 'forget'
    Check-Archive 'Delivery' 'recheck'
    Check-Archive 'Postcards' 'forget'
    foreach ($name in $fixtures.Keys) {
        if ((Get-FileHash -LiteralPath (Join-Path $work "$name.zip")).Hash -cne $report.original[$name]) {throw 'Archive changed.'}
    }
    $report.status = 'passed'
} catch {
    $report.error = $_.Exception.Message
    $report.trace = $_.ScriptStackTrace
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'remember.json')
}
