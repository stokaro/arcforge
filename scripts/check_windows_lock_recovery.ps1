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

function Archive-Command([string]$Item,[bool]$Folder=$false) {
    $report.stage = $Item
    Press 'Alt+A'
    $null = Wait-For 'Archive menu' { [ArcForgeDesktop]::PopupContains($app.Id,'Test archive') }
    if ($Folder) {
        Move-MenuTo $app.Id 'Update from disk'
        Press 'Right'
        $null = Wait-For 'folder mode' { [ArcForgeDesktop]::PopupContains($app.Id,$Item) }
    }
    Move-MenuTo $app.Id $Item
    Shot "$mode-menu"
    Press 'Enter'
}
function Get-Alert([string]$Text) {
    Wait-For "diagnostic with $Text" {
        $fg = [ArcForgeDesktop]::GetForegroundWindow()
        if ($fg -ne $window -and [ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id -and
            (Find-NamesContaining $fg $Text)) { $fg }
    } 12
}
function Test-Locked {
    $report.stage = 'enable'
    $null = Select-ArchiveRow $app.Id 'Notes.txt'
    Press 'Alt+F'
    $null = Wait-For 'File menu' { [ArcForgeDesktop]::PopupContains($app.Id,'Open archive') }
    Move-MenuTo $app.Id 'Direct Mode'
    Shot 'direct-choice'
    Press 'Enter'
    $dialog = Get-Alert 'Turn on Direct Mode'
    Start-Sleep -Milliseconds 500
    Shot 'direct-question'
    $button = Find-NamesContaining $dialog 'Turn on' | Where-Object {$_ -ieq 'Turn on'} | Select-Object -First 1
    Click-Control $dialog $button
    $null = Wait-For 'Direct mode on' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Find-NamesContaining $window 'Direct Mode') }
    Shot 'direct-on'
    $report.stage = 'deny replacement while renaming'
    $blocker = [IO.File]::Open($archive,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
    try {
        $null = Select-ArchiveRow $app.Id 'Notes.txt'
        Press 'F2'
        $null = Wait-For 'editing the original' { (Get-ElementValue (Get-Focused $app.Id)) -ceq 'Notes.txt' }
        Press 'Ctrl+A'
        [ArcForgeDesktop]::TypeText($app.Id,'Revised.txt')
        $null = Wait-For 'new name in the editor' { (Get-ElementValue (Get-Focused $app.Id)) -ceq 'Revised.txt' }
        Shot 'direct-edit'
        Press 'Enter'
        Start-Sleep -Milliseconds 3550
        Shot 'direct-blocked'
        $fg = [ArcForgeDesktop]::GetForegroundWindow()
        $report.reason = @(Find-NamesContaining $fg ' ')
        $report.locked = (Get-FileHash -LiteralPath $archive).Hash
        if ($report.locked -cne $report.original) {throw 'Original changed during denied replacement.'}
        if ($fg -ne $window) {Press 'Escape'; Start-Sleep -Milliseconds 700}
        $null = Wait-For 'edit still present' { Find-Row $window 'Revised.txt' }
        Shot 'direct-after-failure'
    } finally { $blocker.Dispose() }
    $report.stage = 'retry same edit'
    Press 'Ctrl+S'
    $null = Wait-For 'retry saved the original path' {
        (Get-FileHash -LiteralPath $archive).Hash -cne $report.original -and (Test-Selected $window 'Revised.txt')
    } 18
    Start-Sleep -Milliseconds 700
    Shot 'direct-retried'
    $report.saved = (Get-FileHash -LiteralPath $archive).Hash
    $report.verified = python -I -c "import sys,zipfile,hashlib; z=zipfile.ZipFile(sys.argv[1]); assert z.namelist()==['Revised.txt'] and z.read('Revised.txt')==b'Field notes';print(hashlib.sha256(z.read('Revised.txt')).hexdigest())" $archive
    if ($LASTEXITCODE) {throw 'Decoded name or bytes mismatch.'}
}
function Test-Remove {
    Archive-Command 'Set password'
    $dialog = Owned-Prompt 'password'
    Start-Sleep -Milliseconds 850
    Shot 'remove-question'
    $report.stage = 'remove protection'
    Click-Control $dialog 'Remove password'
    Start-Sleep -Milliseconds 1400
    Shot 'remove-response'
    $fg = [ArcForgeDesktop]::GetForegroundWindow()
    $report.response = @(Find-NamesContaining $fg ' ')
    if ($fg -ne $window) {Press 'Escape'} else { Press 'Ctrl+Z' }
    Start-Sleep -Milliseconds 1000
    Shot 'remove-back'
    if ((Get-FileHash -LiteralPath $archive).Hash -cne $report.original) {throw 'Original changed.'}
}
$failed = @()
foreach ($mode in 'direct','existing') {
    $profileDir = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
    @{ appearance = 'light'; window = @{ width = 1120; height = 715 } } |
        ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $profileDir 'settings.json')
    $work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString('N')))).FullName
    $archive = Join-Path $work 'Field notes.zip'
    $folder = [IO.Directory]::CreateDirectory((Join-Path $work 'Records')).FullName
    [IO.File]::WriteAllText((Join-Path $folder 'Updated.txt'),'Newer copy on disk')
    [IO.File]::WriteAllText((Join-Path $folder 'Incoming.txt'),'New file on disk')
    $code = @'
import sys,zipfile,struct
from pathlib import Path
src=Path(sys.argv[1])
mode=sys.argv[2]
if mode=='existing':
    corpus=Path('tests/fixtures/zip-method-corpus.hex').read_text().split('7zip-aes256.zip\n',1)[1]
    src.write_bytes(bytes.fromhex(corpus.split('7zip-aes192.zip')[0]))
    with zipfile.ZipFile(src) as z:
        assert all(m.flag_bits&1 for m in z.infolist())
else:
    fields={'Notes.txt':b'Field notes'}
    if mode=='cleanup':
        fields.update({'._Notes.txt':b'\0\x05\x16\x07\0\x02\0\0'+bytes(16)+struct.pack('>HIII',1,2,38,4)+b'fork','.DS_Store':b'User-written file with similar name'})
    if mode in ('update','freshen','sync'):
        fields.update({'Records/Updated.txt':b'Older archive copy','Records/Archive only.txt':b'Keep when appropriate'})
    if mode=='selection':
        fields.update({'Illustrations/Updated.txt':b'Older archive copy','Illustrations/Archive only.txt':b'Removed on disk'})
    if mode=='move':
        fields={'Alpine lake.png':b'First source','Blue hour.png':b'Second source','Photos/Alpine lake.png':b'Occupied destination'}
    with zipfile.ZipFile(src,'x') as z:
        for name,data in fields.items():
            z.writestr(zipfile.ZipInfo(name,(2025,9,1,10,30,0)),data)
'@
    python -I -c $code $archive $mode
    if ($LASTEXITCODE) { throw 'Fixture creation failed.' }
    $report = [ordered]@{
        product = Get-ProductIdentity $Application
        desktop = Get-DesktopIdentity
        original = (Get-FileHash -LiteralPath $archive).Hash
        frames = [ordered]@{}
        status = 'failed'
        stage = 'launch'
    }
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    if ($env:TARGET -eq 'x86_64-pc-windows-msvc' -and $report.desktop.architecture -eq 'Arm64') {
        $start.Environment['GALLIUM_OVERRIDE_CPU_CAPS'] = 'sse2'
        $start.Environment['LP_NATIVE_VECTOR_WIDTH'] = '128'
    }
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
    $start.ArgumentList.Add($archive)
    $app = [Diagnostics.Process]::Start($start)
    try {
        $window = Wait-For 'the opened fixture' {
            if ($app.HasExited) {throw "Application exited on launch with code $($app.ExitCode)."}
            $w = [ArcForgeDesktop]::Find($app.Id,'Field notes.zip',$false)
            if ($w -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $w -and (Find-Named $w 'Test')) { $w }
        } 90
        [ArcForgeDesktop]::MoveIntoView($window)
        [ArcForgeDesktop]::MovePointer(4,4)
        Start-Sleep -Milliseconds 600
        Shot "$mode-start"
        if ($mode -eq 'direct') {Test-Locked} else {Test-Remove}
        $report.status = 'passed'
    } catch {
        $report.error = $_.Exception.Message
        $report.trace = $_.ScriptStackTrace
        $failed += $mode
        try {
            Shot "$mode-failed"
            $report.focus = Describe-Element (Get-Focused $app.Id)
            $report.names = @(Find-NamesContaining ([ArcForgeDesktop]::GetForegroundWindow()) '')
            $report.popup = [ArcForgeDesktop]::PopupLabels($app.Id)
        } catch { $report.capture_error = $_.Exception.Message }
    } finally {
        $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output "$mode.json")
        if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
        $app.Dispose()
    }
}
if ($failed.Count) { throw "Failed observations: $($failed -join ', ')" }
