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
function Test-PasswordUI {
    Archive-Command 'Set password'
    $dialog = Owned-Prompt 'password'
    Start-Sleep -Milliseconds 800
    $report.title = [ArcForgeDesktop]::Title($dialog)
    $report.labels = @(Find-NamesContaining $dialog ' ')
    Shot "$mode-choice"
    Press 'Escape'
    $null = Wait-For 'unchanged archive after cancel' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and -not (Find-NamesContaining $window 'pending change')
    }
    Shot "$mode-return"
}
function Test-Cleanup {
    Archive-Command 'Portable cleanup'
    $dialog = Get-Alert 'Portable Cleanup'
    $report.review = @(Find-NamesContaining $dialog ' ')
    Shot 'cleanup-review'
    $null = Wait-For 'only the eligible files offered for removal' { Find-NamesContaining $dialog 'Stage removals' } 8
    Press 'Alt+S'
    $null = Wait-For 'one undoable edit' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Find-NamesContaining $window '1 pending change')
    } 12
    Shot 'cleanup-staged'
    Press 'Ctrl+Z'
    $null = Wait-For 'original ZIP after undo' {
        (Find-Row $window 'Notes.txt') -and -not (Find-NamesContaining $window 'pending change')
    }
    Shot 'cleanup-return'
}
function Test-Folder([string]$Entry,[string]$Heading) {
    if ($mode -eq 'selection') {
        $item = Wait-For 'Illustrations row' { Find-Row $window 'Illustrations' }
        $b = $item.Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($window, ($b.Left + 70), ($b.Top + $b.Height/2), $true)
        $null = Wait-For 'selected Illustrations' { Test-Selected $window 'Illustrations' }
        Shot 'folder-selected'
    }
    Archive-Command $Entry $true
    $picker = Owned-Prompt 'folder picker'
    Start-Sleep -Milliseconds 700
    $report.picker = [ArcForgeDesktop]::Title($picker)
    $null = Enter-DialogPath $app.Id $folder
    Shot "$mode-picker"
    Press 'Enter'
    # Enter can navigate into the folder without accepting it.
    Start-Sleep -Milliseconds 1600
    if ([ArcForgeDesktop]::GetForegroundWindow() -eq $picker) {
        $null = Move-FocusTo $app.Id @('Select Folder')
        Press 'Enter'
    }
    $dialog = Get-Alert $Heading
    $report.review = @(Find-NamesContaining $dialog ' ')
    Shot "$mode-review"
    if ($mode -eq 'selection') {
        $message = $report.review -join ' '
        foreach ($expected in 'Archive folder · Illustrations','Add · Illustrations/Incoming.txt','Replace · Illustrations/Updated.txt','Remove · Illustrations/Archive only.txt') {
            if (-not $message.Contains($expected)) { throw "Review is missing $expected." }
        }
        Press 'Alt+S'
        $null = Wait-For 'one group of changes' {
            [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Find-NamesContaining $window 'pending change')
        }
        Shot 'folder-staged'
        Press 'Ctrl+Z'
        $null = Wait-For 'single undo' { -not (Find-NamesContaining $window 'pending change') }
        Shot 'folder-undone'
        Press 'Ctrl+Y'
        $null = Wait-For 'redo group' { Find-NamesContaining $window 'pending change' }
        Shot 'folder-redone'
        $copy = Join-Path $work 'Reviewed.zip'
        Press 'Ctrl+Shift+S'
        $picker = Owned-Prompt 'Save ZIP As'
        if ([ArcForgeDesktop]::Title($picker) -ne 'Save ZIP As') { throw 'Unexpected Save As dialog.' }
        $null = Enter-DialogPath $app.Id $copy
        Press 'Enter'
        $null = Wait-For 'saved copy with no pending edits' {
            [ArcForgeDesktop]::Title($window) -ceq 'Reviewed.zip - ArcForge' -and (Find-Row $window 'Illustrations') -and
            -not (Find-NamesContaining $window 'pending change')
        } 30
        Shot 'folder-reopened'
        $verify = @'
import sys,zipfile
with zipfile.ZipFile(sys.argv[1]) as z:
    files=[f for f in z.infolist() if not f.is_dir()]
    assert len(files)==3 and {f.filename:z.read(f) for f in files}=={
        'Notes.txt':b'Field notes',
        'Illustrations/Updated.txt':b'Newer copy on disk',
        'Illustrations/Incoming.txt':b'New file on disk'}
'@
        python -I -c $verify $copy
        if ($LASTEXITCODE) { throw 'Saved copy did not match all three expected files.' }
        $report.saved = (Get-FileHash -LiteralPath $copy).Hash
        Copy-Item -LiteralPath $copy -Destination $Output
        return
    }
    Press 'Escape'
    $null = Wait-For 'unchanged archive after cancel' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and -not (Find-NamesContaining $window 'pending change')
    }
    Shot "$mode-return"
}
function Test-Move {
    $report.stage = 'move two onto an occupied name'
    $a = (Find-Row $window 'Alpine lake.png').Current.BoundingRectangle
    $b = (Find-Row $window 'Photos').Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($window, ($a.Left+55),($a.Top+$a.Height/2),$true)
    $null = Wait-For 'selected original' { Test-Selected $window 'Alpine lake.png' }
    Press 'Shift+Down'
    $null = Wait-For 'two sources' { (Test-Selected $window 'Alpine lake.png') -and (Test-Selected $window 'Blue hour.png') }
    Shot 'move-selected'
    [ArcForgeDesktop]::DragWithin($window,($a.Left+55),($a.Top+$a.Height/2),($b.Left+55),($b.Top+$b.Height/2),$false)
    Start-Sleep -Milliseconds 1600
    Shot 'move-refused'
    $fg = [ArcForgeDesktop]::GetForegroundWindow()
    $report.observed = @(Find-NamesContaining $fg ' ')
    if ($fg -ne $window) { Press 'Escape' }
    $null = Wait-For 'no partial staging' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and -not (Find-NamesContaining $window 'pending change') -and
        (Test-Selected $window 'Alpine lake.png') -and (Test-Selected $window 'Blue hour.png')
    } 8
    Shot 'move-return'
}
$failed = @()
foreach ($mode in 'selection') {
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
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $profileDir
    $start.ArgumentList.Add($archive)
    $app = [Diagnostics.Process]::Start($start)
    try {
        $window = Wait-For 'the opened fixture' {
            $w = [ArcForgeDesktop]::Find($app.Id,'Field notes.zip',$false)
            if ($w -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $w -and (Find-Named $w 'Test')) { $w }
        } 40
        [ArcForgeDesktop]::MoveIntoView($window)
        [ArcForgeDesktop]::MovePointer(4,4)
        Start-Sleep -Milliseconds 600
        Shot "$mode-start"
        switch ($mode) {
            existing { Test-PasswordUI }
            plain { Test-PasswordUI }
            cleanup { Test-Cleanup }
            update { Test-Folder 'Update folder' 'Update from Disk' }
            freshen { Test-Folder 'Freshen folder' 'Freshen Existing Entries' }
            selection { Test-Folder 'Synchronize folder' 'Synchronize Folder' }
            sync { Test-Folder 'Synchronize folder' 'Synchronize Folder' }
            move { Test-Move }
        }
        if ((Get-FileHash -LiteralPath $archive).Hash -cne $report.original) { throw 'Input changed.' }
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
