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

function Check-Plan([bool]$Enabled) {
    $null = Wait-For 'Extract button with expected state' {
        $el = Find-Typed $window 'Extract' ([System.Windows.Automation.ControlType]::Button)
        if (-not $el) { $el = Find-Typed $window 'Continue…' ([System.Windows.Automation.ControlType]::Button) }
        $el -and $el.Current.IsEnabled -eq $Enabled
    } 9
}
function Choose-Record([string]$Name) {
    $el = Wait-For $Name { Find-Row $window $Name }
    $bounds = $el.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($window, ($bounds.Left + $bounds.Width / 2), ($bounds.Top + $bounds.Height / 2))
    $null = Wait-For 'selected record' { Test-Selected $window $Name }
}
function Set-Name([string]$Value) {
    $rect = Wait-For 'folder name' {
        $el = Find-Typed $window 'Folder name' ([System.Windows.Automation.ControlType]::Edit)
        if (Test-Shown $el) { $el.Current.BoundingRectangle }
    } 10
    [ArcForgeDesktop]::ClickAt($window, ($rect.Left + 18), ($rect.Top + $rect.Height / 2))
    Press 'Ctrl+A'
    [ArcForgeDesktop]::TypeText($app.Id, $Value)
    $null = Wait-For "edit $Value" { (Get-ElementValue (Get-Focused $app.Id)) -ceq $Value }
}
function Test-Wrapper {
    Select-Note
    Click-Control $window 'Extract 1 file'
    $null = Wait-For 'direct path' { Find-NamesContaining $window (Join-Path $work 'Keep.txt') }
    Click-Control $window 'Create a subfolder'
    Click-Control $window 'Keep folder structure'
    $report.stage = 'two components in a single name'
    Set-Name 'Field/notes'
    $report.warning = Wait-For 'invalid name' { Find-NamesContaining $window 'Enter a name for the new folder' } 9
    Check-Plan $false
    $report.invalid_focus = Describe-Element (Get-Focused $app.Id)
    Shot 'wrapper-invalid'
    $report.stage = 'corrected wrapper'
    Set-Name 'Field notes'
    $report.sample = Wait-For 'corrected path' { Find-NamesContaining $window (Join-Path $work 'Field notes/Keep.txt') } 10
    Check-Plan $true
    Shot 'wrapper-valid'
    Click-Control $window 'Cancel'
}
function Test-LostScope {
    Select-Note
    Click-Control $window 'Extract 1 file'
    $null = Wait-For 'direct path' { Find-NamesContaining $window (Join-Path $work 'Keep.txt') }
    Click-Control $window 'Create a subfolder'
    Set-Name 'Travels'
    $sample = Join-Path $work 'Travels/Keep.txt'
    $null = Wait-For 'draft' { Find-NamesContaining $window $sample }
    Shot 'scope-before'
    $report.stage = 'search while planning'
    Press 'Ctrl+F'
    $null = Wait-For 'search archive' { (Get-Focused $app.Id).Current.Name -eq 'Search archive' } 8
    [ArcForgeDesktop]::TypeText($app.Id,'not-in-this-list')
    $report.warning = Wait-For 'selection no longer exists' { Find-NamesContaining $window 'scope changed' } 9
    Check-Plan $false
    Start-Sleep -Milliseconds 600
    if ((Find-NamesContaining $window $sample) -or (Test-Selected $window 'Keep.txt')) { throw 'Stale plan or hidden selection.' }
    Shot 'scope-lost'
    $report.stage = 'reselect and confirm scope'
    Press 'Ctrl+F'
    Press 'Ctrl+A'
    Press 'Backspace'
    $null = Wait-For 'restored list' { Find-Row $window 'Keep.txt' }
    Check-Plan $false
    Choose-Record 'Keep.txt'
    Shot 'scope-reselected'
    $buttons = @((Get-Root $window).FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition) | Where-Object { $_.Current.Name -eq 'Extract 1 file' -and (Test-Shown $_) })
    $choice = $buttons | Sort-Object { $_.Current.BoundingRectangle.Top } -Descending | Select-Object -First 1
    if ($choice) {
        $b = $choice.Current.BoundingRectangle
        [ArcForgeDesktop]::ClickAt($window,($b.Left+$b.Width/2),($b.Top+$b.Height/2))
    }
    $report.sample = Wait-For 'retained wrapper after explicit selection' { Find-NamesContaining $window $sample } 9
    Check-Plan $true
    Shot 'scope-restored'
    Click-Control $window 'Cancel'
}
function Show-EmptyOption {
    Start-Sleep -Milliseconds 400
    if ([ArcForgeDesktop]::Screen()[1] -lt 900) {
        $origin = [ArcForgeDesktop]::Origin($window)
        [ArcForgeDesktop]::WheelAt($window, ($origin[0]+805), ($origin[1]+456), -8)
        Start-Sleep -Milliseconds 900
    }
}
function Test-EmptyScope {
    Choose-Record 'Exports'
    Click-Control $window 'Extract selection'
    $report.stage = 'one empty folder'
    $report.folder = Wait-For 'folder preview' { Find-NamesContaining $window '1 folder' } 10
    Click-Control $window 'More options'
    $null = Wait-For 'folder options' { Find-Named $window 'Skip empty folders' }
    Show-EmptyOption
    Shot 'empty-before'
    Click-Control $window 'Skip empty folders'
    $report.warning = Wait-For 'explain no output' { Find-NamesContaining $window 'no output' } 10
    Check-Plan $false
    Show-EmptyOption
    Shot 'empty-excluded'
    Click-Control $window 'Skip empty folders'
    $report.sample = Wait-For 'empty folder restored' { Find-NamesContaining $window '\Exports' } 10
    Check-Plan $true
    Show-EmptyOption
    Shot 'empty-restored'
    Click-Control $window 'Cancel'
}
function Test-Source {
    Choose-Record 'Current.zip'
    Click-Control $window 'Extract 1 file'
    $report.stage = 'source protection'
    $report.conflict = Wait-For 'collision with the source' { Find-NamesContaining $window '1 conflict' } 10
    Shot 'source-plan'
    Click-Control $window 'Review conflicts…'
    $dialog = Wait-For 'unresolved collision' {
        $fg = [ArcForgeDesktop]::GetForegroundWindow()
        if ($fg -ne $window -and [ArcForgeDesktop]::ProcessOf($fg) -eq $app.Id -and
            (Find-NamesContaining $fg '0 of 1 chosen')) { $fg }
    } 30
    $report.rows = @(Find-NamesContaining $dialog ' ')
    Shot 'source-review'
    Press 'Alt+A'
    $null = Wait-For 'bulk choices' { [ArcForgeNativeFocus]::FocusedCombo($dialog,108) }
    Press 'Alt+Down'
    Start-Sleep -Milliseconds 500
    $report.options = @(Find-NamesContaining $dialog '')
    Shot 'source-options'
    Press 'Escape'
    Start-Sleep -Milliseconds 250
    if ([ArcForgeDesktop]::GetForegroundWindow() -eq $dialog) { Press 'Escape' }
    $null = Wait-For 'original window' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window } 9
    Shot 'source-return'
}
function Test-Pages {
    Choose-Record 'Overview.pdf'
    $report.stage = 'separate multi-page preview'
    $null = Wait-For 'verified PDF' { Find-NamesContaining $window 'Data verified' }
    Start-Sleep -Milliseconds 1200
    Shot 'pages-preview'
    Press 'Space'
    $preview = Owned-Prompt 'Preview'
    [ArcForgeDesktop]::MoveIntoView($preview)
    Start-Sleep -Milliseconds 1200
    Shot 'pages-first'
    Press 'PageDown'
    Start-Sleep -Milliseconds 1200
    Shot 'pages-second'
    Press 'PageUp'
    Start-Sleep -Milliseconds 1200
    Shot 'pages-back'
    Press 'Escape'
    $null = Wait-For 'return to the PDF row' { [ArcForgeDesktop]::GetForegroundWindow() -eq $window -and (Test-Selected $window 'Overview.pdf') }
    Shot 'pages-return'
}
$screen = [ArcForgeDesktop]::Screen()
$failed = @()
foreach ($mode in 'wrapper','scope','empty','source','pages') {
    $profileDir = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString()))).FullName
    @{ appearance = 'light'; window = @{ width = [Math]::Min(1260, $screen[0]-80); height = [Math]::Min(980, $screen[1]-80) } } |
        ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $profileDir 'settings.json')
    $work = [IO.Directory]::CreateDirectory((Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString('N')))).FullName
    $archive = Join-Path $work 'Current.zip'
    $code = @'
import sys,zipfile
def overview():
    objects=[b"<< /Type /Catalog /Pages 2 0 R >>", b"<< /Type /Pages /Kids [4 0 R 6 0 R 8 0 R 10 0 R] /Count 4 >>",b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"]
    for name in ('One - North', 'Two - South', 'Three - East', 'Four - West'):
        stream = f"BT /F1 30 Tf 48 690 Td (Field notes - {name}) Tj ET\n".encode()
        objects.append(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents %d 0 R /Resources << /Font << /F1 3 0 R >> >> >>" % (len(objects)+2))
        objects.append(b"<< /Length %d >>\nstream\n" % len(stream)+stream+b"endstream")
    doc=bytearray(b"%PDF-1.4\n")
    offsets=[]
    for number, body in enumerate(objects,1):
        offsets.append(len(doc))
        doc.extend(b"%d 0 obj\n" % number + body+b"\nendobj\n")
    start=len(doc)
    doc.extend(b"xref\n0 12\n0000000000 65535 f \n")
    for pos in offsets:
        doc.extend(b"%010d 00000 n \n" % pos)
    return bytes(doc)+b"trailer\n<< /Size 12 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % start
with zipfile.ZipFile(sys.argv[1],"x") as z:
    for name,data in [("Keep.txt",b"Selected note."),("Exports/",b""),("Current.zip",b"Different bytes."),("Overview.pdf",overview())]:
        z.writestr(zipfile.ZipInfo(name,(2026,1,1,0,0,0)),data)
'@
    python -I -c $code $archive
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
        $window = Wait-For 'the archive' {
            $w = [ArcForgeDesktop]::Find($app.Id, 'Current.zip', $false)
            if ($w -ne [IntPtr]::Zero -and (Find-Row $w 'Keep.txt')) {
                if ($w -eq [ArcForgeDesktop]::GetForegroundWindow()) { $w }
                else { [void][ArcForgeDesktop]::SetForegroundWindow($w) }
            }
        } 90
        [ArcForgeDesktop]::MoveIntoView($window)
        [ArcForgeDesktop]::MovePointer(4,4)
        Start-Sleep -Milliseconds 500
        Shot "$mode-start"
        switch ($mode) {
            wrapper { Test-Wrapper }
            scope { Test-LostScope }
            empty { Test-EmptyScope }
            source { Test-Source }
            pages { Test-Pages }
        }
        Start-Sleep -Milliseconds 500
        if (@(Get-ChildItem -LiteralPath $work -Recurse -Force).Count -ne 1) { throw 'Unexpected output.' }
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
