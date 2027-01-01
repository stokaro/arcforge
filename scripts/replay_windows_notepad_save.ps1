# Edit the synthetic ZIP entry already handed to Notepad by ArcForge.
param(
    [Parameter(Mandatory)][string]$Path,
    [Parameter(Mandatory)][string]$Suffix,
    [Parameter(Mandatory)][string]$GuideTag,
    [Parameter(Mandatory)][int]$WorkspaceId
)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or $env:GITHUB_ACTIONS -cne 'true' -or
    $env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The Notepad replay requires a disposable interactive GitHub-hosted Windows desktop.'
}
. "$PSScriptRoot/windows_desktop_input.ps1"

$clock = [Diagnostics.Stopwatch]::StartNew()
$encoding = [Text.UTF8Encoding]::new($false, $true)
$originalBytes = [IO.File]::ReadAllBytes($Path)
$originalHex = [Convert]::ToHexString($originalBytes)
$original = "ZIP acceptance guide.`nReplay $GuideTag.`n"
if ($encoding.GetString($originalBytes) -cne $original) {
    throw 'The handed-off file does not have the original text of this replay.'
}
$expected = $original + $Suffix
$expectedBytes = $encoding.GetBytes($expected)
$expectedHex = [Convert]::ToHexString($expectedBytes)
$documentName = [IO.Path]::GetFileNameWithoutExtension($Path)

function Wait-EditorReplay([string]$Description, [scriptblock]$Probe) {
    $left = 24 - $clock.Elapsed.TotalSeconds
    if ($left -le 0) { throw "The replay ran out of time before $Description." }
    Wait-For $Description $Probe $left
}

function Normalize-EditorText([string]$Text) {
    $Text.Replace("`r`n", "`n").Replace("`r", "`n").TrimEnd("`n")
}

function Read-NotepadControl($Control) {
    $pattern = $null
    if ($Control.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$pattern)) {
        $text = $pattern.DocumentRange.GetText(4096)
    } else {
        $text = Get-ElementValue $Control
    }
    # UI Automation represents line breaks as text control characters.
    # The save check still compares the complete UTF-8 bytes.
    if ($null -ne $text) { Normalize-EditorText $text }
}

function Read-FocusedNotepad($Editor) {
    if ([ArcForgeDesktop]::ForegroundHandle() -ne $Editor.Window.ToInt64() -or
        [ArcForgeDesktop]::ProcessOf($Editor.Window) -ne $Editor.ProcessId -or
        -not [ArcForgeDesktop]::Title($Editor.Window).Contains($documentName, [StringComparison]::OrdinalIgnoreCase)) {
        return
    }
    if ($Editor.NativeEdit -ne [IntPtr]::Zero) {
        if ([ArcForgeNativeFocus]::FocusedEdit($Editor.Window) -eq $Editor.NativeEdit) {
            $text = [ArcForgeNativeFocus]::EditText($Editor.NativeEdit)
            if ($null -ne $text) { Normalize-EditorText $text }
        }
        return
    }
    $focus = Get-Focused $Editor.ProcessId
    if ($focus -and [Windows.Automation.Automation]::Compare($focus, $Editor.Control)) {
        Read-NotepadControl $focus
    }
}

function Wait-FocusedDocument($Editor, [string]$ExpectedText, [string]$Before) {
    try {
        $null = Wait-EditorReplay "the exact Notepad document before $Before" {
            if ([ArcForgeDesktop]::ProcessOf($Editor.Window) -ne $Editor.ProcessId -or
                [ArcForgeDesktop]::Title($Editor.Window).IndexOf($documentName, [StringComparison]::OrdinalIgnoreCase) -lt 0) {
                return
            }
            $actual = Read-FocusedNotepad $Editor
            if ($null -eq $actual) {
                [void][ArcForgeDesktop]::SetForegroundWindow($Editor.Window)
                if ($Editor.Control) { $Editor.Control.SetFocus() }
                $actual = Read-FocusedNotepad $Editor
            }
            $null -ne $actual -and $actual -ceq $ExpectedText
        }
    } catch {
        $foreground = [IntPtr]([ArcForgeDesktop]::ForegroundHandle())
        [Console]::Error.WriteLine(
            "Focus before ${Before}: foreground class $([ArcForgeDesktop]::ClassOf($foreground)); expected window in front: $($foreground -eq $Editor.Window).")
        throw
    }
}

$controlType = [Windows.Automation.AutomationElement]::ControlTypeProperty
$editors = [Windows.Automation.OrCondition]::new([Windows.Automation.Condition[]]@(
    [Windows.Automation.PropertyCondition]::new($controlType, [Windows.Automation.ControlType]::Edit),
    [Windows.Automation.PropertyCondition]::new($controlType, [Windows.Automation.ControlType]::Document)))
$originalDisplay = Normalize-EditorText $original
$expectedDisplay = Normalize-EditorText $expected
$seen = [Collections.Generic.HashSet[string]]::new()
try {
    $editor = Wait-EditorReplay 'Notepad to display the unique text of the handed-off document' {
        foreach ($process in @(Get-Process -Name Notepad -ErrorAction SilentlyContinue)) {
            [void]$seen.Add("A Notepad process exists: $($process.Id).")
            $windows = @(([IntPtr]([ArcForgeDesktop]::ForegroundHandle())), $process.MainWindowHandle,
                [ArcForgeDesktop]::Find($process.Id, $documentName, $false)) | Select-Object -Unique
            foreach ($window in $windows) {
                if ($window -eq [IntPtr]::Zero -or [ArcForgeDesktop]::ProcessOf($window) -ne $process.Id) {
                    continue
                }
                $titleMatches = [ArcForgeDesktop]::Title($window).Contains($documentName, [StringComparison]::OrdinalIgnoreCase)
                [void]$seen.Add("Notepad window $window has the document title: $titleMatches.")
                if (-not $titleMatches) { continue }
                # The optional full gallery raises ArcForge for the composited
                # handoff frame. Restore the matching Notepad first so its native
                # edit can be read. The unique text must still match before input.
                if ($env:ARCFORGE_CAPTURE_ALL_WINDOWS -eq '1' -and
                    [ArcForgeDesktop]::ProcessOf([ArcForgeDesktop]::GetForegroundWindow()) -eq $WorkspaceId) {
                    [void][ArcForgeDesktop]::SetForegroundWindow($window)
                }
                if ($window.ToInt64() -eq [ArcForgeDesktop]::ForegroundHandle() -and
                    [ArcForgeDesktop]::ClassOf($window) -ceq 'Notepad') {
                    $nativeEdit = [ArcForgeNativeFocus]::FocusedEdit($window)
                    if ($nativeEdit -ne [IntPtr]::Zero) {
                        $text = [ArcForgeNativeFocus]::EditText($nativeEdit)
                        [void]$seen.Add("Native Notepad edit text length: $(([string]$text).Length).")
                        if ($null -ne $text -and (Normalize-EditorText $text) -ceq $originalDisplay) {
                            return [pscustomobject]@{ ProcessId = $process.Id; Window = $window; Control = $null; NativeEdit = $nativeEdit }
                        }
                    }
                }
                $controls = (Get-Root $window).FindAll([Windows.Automation.TreeScope]::Descendants, $editors)
                [void]$seen.Add("Notepad window $window exposes $($controls.Count) editor controls.")
                foreach ($control in $controls) {
                    $text = Read-NotepadControl $control
                    $offscreen = $control.Current.IsOffscreen
                    [void]$seen.Add("Notepad editor text length: $(([string]$text).Length); offscreen: $offscreen.")
                    if (-not $offscreen -and $text -ceq $originalDisplay) {
                        return [pscustomobject]@{ ProcessId = $process.Id; Window = $window; Control = $control; NativeEdit = [IntPtr]::Zero }
                    }
                }
            }
        }
    }
} catch {
    $foreground = [IntPtr]([ArcForgeDesktop]::ForegroundHandle())
    [Console]::Error.WriteLine("Foreground class: $([ArcForgeDesktop]::ClassOf($foreground)).")
    foreach ($observation in $seen) { [Console]::Error.WriteLine($observation) }
    throw
}

Wait-FocusedDocument $editor $originalDisplay 'moving the caret'
Send-Chord $editor.ProcessId 'Ctrl+End'
$lines = $Suffix.Split([char]"`n")
$typed = $original
for ($index = 0; $index -lt $lines.Count; $index++) {
    if ($index -ne 0) {
        Wait-FocusedDocument $editor (Normalize-EditorText $typed) "inserting line break $index"
        Send-Chord $editor.ProcessId 'Enter'
        $typed += "`n"
    }
    if ($lines[$index].Length -gt 0) {
        Wait-FocusedDocument $editor (Normalize-EditorText $typed) "typing line $($index + 1)"
        [ArcForgeDesktop]::TypeText($editor.ProcessId, $lines[$index])
        $typed += $lines[$index]
    }
}
Wait-FocusedDocument $editor $expectedDisplay 'checking the complete edited text'
if ([Convert]::ToHexString([IO.File]::ReadAllBytes($Path)) -cne $originalHex) {
    throw 'The handed-off file changed on disk before the explicit Notepad save.'
}
Wait-FocusedDocument $editor $expectedDisplay 'saving'
Send-Chord $editor.ProcessId 'Ctrl+S'
$null = Wait-EditorReplay 'Notepad to save the expected bytes to the handed-off file' {
    try {
        [Convert]::ToHexString([IO.File]::ReadAllBytes($Path)) -ceq $expectedHex
    } catch {
        $fileError = $_.Exception.GetBaseException()
        if ($fileError -isnot [IO.IOException] -or ($fileError.HResult -band 0xffff) -notin @(2, 3, 32, 33)) {
            throw
        }
    }
}

Wait-FocusedDocument $editor $expectedDisplay 'closing the saved document'
$tabType = [Windows.Automation.PropertyCondition]::new($controlType, [Windows.Automation.ControlType]::TabItem)
$tabs = (Get-Root $editor.Window).FindAll([Windows.Automation.TreeScope]::Descendants, $tabType)
if ($tabs.Count -eq 0) {
    # Classic Notepad has a single document per window.
    if ([ArcForgeDesktop]::ClassOf($editor.Window) -cne 'Notepad' -or
        [ArcForgeNativeFocus]::FocusedEdit($editor.Window) -eq [IntPtr]::Zero) {
        throw 'Notepad exposes neither the active document tab nor a classic editor window.'
    }
    [ArcForgeDesktop]::Close($editor.Window)
    $null = Wait-EditorReplay 'the saved single-document Notepad window to close' {
        [ArcForgeDesktop]::ProcessOf($editor.Window) -ne $editor.ProcessId
    }
} else {
    $selected = @($tabs | Where-Object {
        $selection = $null
        $_.Current.Name.Contains($documentName, [StringComparison]::OrdinalIgnoreCase) -and
            $_.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern, [ref]$selection) -and
            $selection.Current.IsSelected
    })
    if ($selected.Count -ne 1) { throw 'Could not identify the selected Notepad document tab.' }
    $tabId = $selected[0].GetRuntimeId() -join ','
    Wait-FocusedDocument $editor $expectedDisplay 'closing the verified Notepad tab'
    Send-Chord $editor.ProcessId 'Ctrl+W'
    $null = Wait-EditorReplay 'the saved Notepad tab to close' {
        if ([ArcForgeDesktop]::ProcessOf($editor.Window) -ne $editor.ProcessId) { return $true }
        $remaining = (Get-Root $editor.Window).FindAll([Windows.Automation.TreeScope]::Descendants, $tabType)
        foreach ($tab in $remaining) {
            if (($tab.GetRuntimeId() -join ',') -ceq $tabId) { return $false }
        }
        $true
    }
}
$workspace = [ArcForgeDesktop]::Find($WorkspaceId, 'ArcForge', $false)
if ($workspace -ne [IntPtr]::Zero) {
    [void][ArcForgeDesktop]::SetForegroundWindow($workspace)
}
[ordered]@{
    status = 'saved'
    application = 'Notepad'
    native_document_title_and_text_matched = $true
    saved_copy_path_verified = $true
    saved_bytes = $expectedBytes.Length
    document_reader = if ($editor.Control) { 'UI Automation' } else { 'Win32 Edit' }
} | ConvertTo-Json -Compress
