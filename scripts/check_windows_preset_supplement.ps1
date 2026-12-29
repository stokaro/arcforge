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

$start = [Diagnostics.ProcessStartInfo]::new([IO.Path]::GetFullPath($Application))
$start.UseShellExecute = $false
if ($env:TARGET -eq 'x86_64-pc-windows-msvc' -and $report.desktop.architecture -eq 'Arm64') {
    $start.Environment['GALLIUM_OVERRIDE_CPU_CAPS'] = 'sse2'
    $start.Environment['LP_NATIVE_VECTOR_WIDTH'] = '128'
}
$start.ArgumentList.Add('--compress')
$start.ArgumentList.Add('--')
$report.inputs = [ordered]@{}
foreach ($name in 'Agenda.txt','Report.txt','Notes.txt','Map.txt') {
    $file = Join-Path $work $name
    Set-Content -LiteralPath $file -Value "Field notes for $name"
    $start.ArgumentList.Add($file)
    $report.inputs[$name] = (Get-FileHash -LiteralPath $file).Hash
}
function Go-To([string]$Name) {
    $report.stage = $Name
    $null = Move-FocusTo $app.Id @($Name) -Maximum 55
}
function Choose([string]$Name) {
    Go-To $Name
    Send-Chord $app.Id 'Space'
    Start-Sleep -Milliseconds 550
}
# The hosted desktop may expose Win32 Edit as an untyped UIA pane.
# Check the actual password style and clipping without reading any value.
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class ArcForgeFormBounds {
    public struct Box { public int Left, Top, Right, Bottom; }
    delegate bool Visit(IntPtr child, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, Visit visit, IntPtr data);
    [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr window);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Box box);
    [DllImport("user32.dll")] static extern int GetWindowLongW(IntPtr window, int index);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr window,StringBuilder name,int count);
    public static Box[] ProtectedEdits(IntPtr form) {
        var visible = new List<Box>();
        EnumChildWindows(form, (child, data) => {
            var name = new StringBuilder(128);
            if (GetClassNameW(child,name,name.Capacity)>0 && name.ToString()=="Edit" && IsWindowVisible(child) &&
                (GetWindowLongW(child,-16)&0x20)!=0 && GetWindowRect(child,out Box b) && GetWindowRect(GetParent(child),out Box pane) &&
                b.Left >= pane.Left && b.Top >= pane.Top && b.Right <= pane.Right && b.Bottom <= pane.Bottom)
                    visible.Add(b);
            return true;
        },IntPtr.Zero);
        return visible.ToArray();
    }
}
'@
function Measure-Fields { [ArcForgeFormBounds]::ProtectedEdits($form) }
function Save-Form([string]$Scene) {
    Start-Sleep -Milliseconds 500
    $report.frames[$Scene] = @{
        pixels = [ArcForgeDesktop]::Capture($form, $app.Id, (Join-Path $Output "$Scene.png"))
        dpi = [ArcForgeDesktop]::GetDpiForWindow($form)
        fields = @(Measure-Fields)
    }
}

$app = [Diagnostics.Process]::Start($start)
$form = [IntPtr]::Zero
try {
    $form = Wait-For 'the short creation form' {
        $w = [ArcForgeDesktop]::Find($app.Id, 'New archive', $true)
        if ($w -ne [IntPtr]::Zero -and (Find-Named $w 'More options')) { $w }
    } 30
    [ArcForgeDesktop]::MovePointer(4,4)
    $null = Wait-For 'name' { [ArcForgeNativeFocus]::FocusedEdit($form) -ne [IntPtr]::Zero }
    Send-Chord $app.Id 'Ctrl+A'
    [ArcForgeDesktop]::TypeText($app.Id, 'Summer.zip')
    Save-Form 'four'
    Choose 'More options'
    Save-Form 'list'
    foreach ($step in 'purpose','compression','protection','parts') {
        Choose 'Next'
        if ($step -eq 'parts') { Save-Form 'one' }
    }
    Go-To 'One file'
    Start-Sleep -Milliseconds 600
    $report.initial = Get-NativeFocus $form
    Send-Chord $app.Id 'Down'
    Start-Sleep -Milliseconds 900
    $report.destination = Get-NativeFocus $form
    Save-Form 'down'
    $null = Wait-For 'part size' { Find-NamesContaining $form 'Size of a part' } 5
    Save-Form 'parts'
    Choose 'Next'
    Save-Form 'save'
    Choose 'Save as Preset'
    $report.stage = 'preset name'
    $null = Wait-For 'linked preset name' { Find-NamesContaining $form 'Preset name' }
    Send-Chord $app.Id 'Shift+Tab'
    $null = Wait-For 'suggested ZIP name' {
        $edit = [ArcForgeNativeFocus]::FocusedEdit($form)
        $edit -ne [IntPtr]::Zero -and [ArcForgeNativeFocus]::EditText($edit) -ceq 'ZIP'
    }
    Send-Chord $app.Id 'Ctrl+A'
    [ArcForgeDesktop]::TypeText($app.Id, 'Summer records')
    Save-Form 'name'
    Send-Chord $app.Id 'Enter'
    $settings = Join-Path $env:ARCFORGE_PORTABLE_HOME 'settings.json'
    $saved = Wait-For 'saved preset' {
        if (Test-Path -LiteralPath $settings) {
            $s = Get-Content -LiteralPath $settings -Raw
            if ($s.Contains('Summer records')) { $s }
        }
    }
    $report.saved = $true
    foreach ($name in $report.inputs.Keys) {
        if ($saved.Contains($name)) { throw "File name stored in profile: $name" }
    }
    $report.has_part_size = $saved.Contains('volume_size')
    Save-Form 'saved'
    Choose 'Fewer options'
    $null = Wait-For 'retained name' {
        $edit = [ArcForgeNativeFocus]::FocusedEdit($form)
        $edit -ne [IntPtr]::Zero -and [ArcForgeNativeFocus]::EditText($edit) -ceq 'Summer.zip'
    }
    Save-Form 'short'
    Choose 'Password'
    $null = Wait-For 'empty protected fields' { @(Measure-Fields).Count -eq 2 }
    Save-Form 'protected'
    Choose 'More options'
    Save-Form 'returned'
    Choose 'Fewer options'
    Go-To 'Password'
    $null = Wait-For 'protected short form' { @(Measure-Fields).Count -eq 2 }
    Save-Form 'again'
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'dismissed creation form' { $app.HasExited -or [ArcForgeDesktop]::Find($app.Id, 'New archive', $true) -eq [IntPtr]::Zero }
    foreach ($name in $report.inputs.Keys) {
        if ((Get-FileHash -LiteralPath (Join-Path $work $name)).Hash -cne $report.inputs[$name]) { throw "Changed $name." }
    }
    if (@(Get-ChildItem -LiteralPath $work -File -Force).Count -ne 4) { throw 'Cancel wrote output.' }
    $report.status = 'passed'
} catch {
    $report.trace = $_.ScriptStackTrace
    $report.names = @(Find-NamesContaining $form '')
    $report.error = $_.Exception.Message
    if ($form -ne [IntPtr]::Zero -and -not $app.HasExited) { Save-Form 'failure' }
    throw
} finally {
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'check.json')
    if (-not $app.HasExited) { $app.Kill(); $null = $app.WaitForExit(5000) }
    $app.Dispose()
}
