# Replay Japanese input in the packaged Win32 password dialog on an isolated CI desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][string]$ExpectedDesktop
)

. "$PSScriptRoot/windows_desktop_input.ps1"
[ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class ArcForgePasswordReplay {
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr window, int id);
    private delegate bool EnumProc(IntPtr window, IntPtr data);
    [StructLayout(LayoutKind.Sequential)] private struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] private static extern bool EnumChildWindows(IntPtr parent, EnumProc callback, IntPtr data);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] private static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr window, out Rect bounds);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern int GetClassName(IntPtr window, StringBuilder name, int capacity);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    private static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr capacity, StringBuilder text,
        uint flags, uint timeout, out IntPtr result);

    // Search only the foreground dialog's own visible HWND buttons. UI
    // Automation can omit TaskDialog buttons on the isolated desktop.
    public static int[] ButtonPoint(IntPtr dialog, string[] captions) {
        int[] point = null;
        EnumChildWindows(dialog, (child, data) => {
            if (!IsWindowVisible(child) || !IsWindowEnabled(child)) return true;
            var kind = new StringBuilder(32);
            GetClassName(child, kind, kind.Capacity);
            if (!string.Equals(kind.ToString(), "Button", StringComparison.OrdinalIgnoreCase)) return true;
            var text = new StringBuilder(256);
            if (SendMessageTimeout(child, 0x000D, (IntPtr)text.Capacity, text, 2, 200, out IntPtr result) == IntPtr.Zero)
                return true;
            string label = text.ToString().Replace("&", "").TrimEnd('…', '.', ':');
            if (!Array.Exists(captions, caption => string.Equals(caption, label, StringComparison.OrdinalIgnoreCase))
                || !GetWindowRect(child, out Rect rect) || rect.Right <= rect.Left || rect.Bottom <= rect.Top)
                return true;
            point = new int[] { (rect.Left + rect.Right) / 2, (rect.Top + rect.Bottom) / 2 };
            return false;
        }, IntPtr.Zero);
        return point;
    }
    public static int[] RevealGlyphPoint(IntPtr dialog, int dpi) {
        IntPtr checkbox = GetDlgItem(dialog, 107); // REVEAL in password_dialog.rs
        if (checkbox == IntPtr.Zero || !IsWindowVisible(checkbox) || !IsWindowEnabled(checkbox)
            || !GetWindowRect(checkbox, out Rect bounds))
            return null;
        int offset = Math.Max(1, (7 * dpi + 48) / 96);
        if (bounds.Right <= bounds.Left + offset || bounds.Bottom <= bounds.Top) return null;
        return new[] { bounds.Left + offset, (bounds.Top + bounds.Bottom) / 2 };
    }

    public static bool PasswordsMatch(IntPtr dialog) {
        IntPtr hint = GetDlgItem(dialog, 106); // MATCH in password_dialog.rs
        IntPtr ok = GetDlgItem(dialog, 1); // IDOK
        if (hint == IntPtr.Zero || ok == IntPtr.Zero || !IsWindowVisible(hint) || !IsWindowEnabled(ok))
            return false;
        var text = new StringBuilder(128);
        return SendMessageTimeout(hint, 0x000D, (IntPtr)text.Capacity, text, 2, 200, out IntPtr result) != IntPtr.Zero
            && string.Equals(text.ToString(), "The passwords match.", StringComparison.Ordinal);
    }

    [DllImport("user32.dll", EntryPoint="SendMessageW")] private static extern IntPtr Send(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll", EntryPoint="SendMessageW", CharSet=CharSet.Unicode, ExactSpelling=true)]
    private static extern IntPtr Read(IntPtr window, uint message, IntPtr wparam, StringBuilder text);
    public static bool IsHidden(IntPtr field) {
        return Send(field, 0x00D2, IntPtr.Zero, IntPtr.Zero) != IntPtr.Zero; // EM_GETPASSWORDCHAR
    }
    public static string RevealedValue(IntPtr field) {
        if (IsHidden(field)) throw new InvalidOperationException("The password is still hidden.");
        var buffer = new StringBuilder(128);
        Read(field, 0x000D, new IntPtr(buffer.Capacity), buffer); // WM_GETTEXT, only in the revealed edit
        return buffer.ToString();
    }
}
'@

$Application = [IO.Path]::GetFullPath($Application)
$Output = [IO.Path]::GetFullPath($Output)
$null = New-Item -ItemType Directory -Path $Output
$fixture = Join-Path $Output 'readme.txt'
$archive = Join-Path $Output 'Locked.rar'
$contents = 'ArcForge synthetic password input fixture.'
[IO.File]::WriteAllText($fixture, "$contents`n")
$originalHash = (Get-FileHash -LiteralPath $fixture).Hash
$word = '日本'
$reading = 'にほん'
$report = [ordered]@{
    status = 'incomplete'; product = Get-ProductIdentity $Application; desktop = Get-DesktopIdentity
    stage = 'start'
}
$app = $null

function Press([string]$Chord) { Send-Chord $app.Id $Chord }

function Foreground {
    $handle = [ArcForgeDesktop]::GetForegroundWindow()
    if ($handle -ne [IntPtr]::Zero -and [ArcForgeDesktop]::ProcessOf($handle) -eq $app.Id) { $handle }
}

function Control([string[]]$Names, [string[]]$Roles = @('Button')) {
    $handle = Foreground
    if (-not $handle) { return }
    $automation = [System.Windows.Automation.AutomationElement]
    (Get-Root $handle).FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition) | Where-Object {
        $caption = [string]$_.Current.Name
        ($Roles -contains ($_.Current.ControlType.ProgrammaticName -replace '^ControlType\.', '')) -and
        ($Names -contains $caption.TrimEnd([char[]]'….:')) -and (Test-Shown $_)
    } | Select-Object -First 1
}

function Get-ButtonTarget([string[]]$Names, [string[]]$Roles) {
    $window = Foreground
    if (-not $window) { return }
    if ([ArcForgeDesktop]::ClassOf($window) -ceq '#32770' -and
        (($Roles -contains 'Button') -or ($Roles -contains 'CheckBox'))) {
        $point = [ArcForgePasswordReplay]::ButtonPoint($window, $Names)
        if ($null -ne $point) { return @{ window = $window; x = $point[0]; y = $point[1] } }
    }
    $candidate = Control $Names $Roles
    if ($candidate -and $candidate.Current.IsEnabled) {
        $bounds = $candidate.Current.BoundingRectangle
        return @{ window = $window; x = [int]($bounds.Left + $bounds.Width / 2); y = [int]($bounds.Top + $bounds.Height / 2) }
    }
}

function Click-Control([string[]]$Names, [string[]]$Roles = @('Button')) {
    $target = Wait-For "the enabled $($Names -join '/') control" { Get-ButtonTarget $Names $Roles }
    [ArcForgeDesktop]::ClickAt($target.window, $target.x, $target.y, $true)
}

function Click-RevealGlyph([IntPtr]$Window) {
    if ((Foreground) -ne $Window) { throw 'The Windows password dialog is no longer in the foreground.' }
    $point = [ArcForgePasswordReplay]::RevealGlyphPoint($Window, [ArcForgeDesktop]::GetDpiForWindow($Window))
    if ($null -eq $point) { throw 'The native Show password checkbox is not available.' }
    # The IME prediction popup can cover the caption while leaving the glyph visible.
    [ArcForgeDesktop]::ClickAt($Window, $point[0], $point[1], $true)
}

function Get-PasswordDialog([bool]$Confirm) {
    $handle = Foreground
    if (-not $handle -or [ArcForgeDesktop]::ClassOf($handle) -cne '#32770') { return }
    $first = [ArcForgePasswordReplay]::GetDlgItem($handle, 103)
    $second = [ArcForgePasswordReplay]::GetDlgItem($handle, 105)
    if ($first -ne [IntPtr]::Zero -and [ArcForgeDesktop]::ClassOf($first) -ceq 'Edit' -and
        (($second -ne [IntPtr]::Zero) -eq $Confirm)) {
        @{ window = $handle; first = $first; second = $second }
    }
}

function Focus-Edit([IntPtr]$Window, [IntPtr]$Control) {
    $node = [System.Windows.Automation.AutomationElement]::FromHandle($Control)
    $bounds = $node.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($Window, [int]($bounds.Left + $bounds.Width / 2),
        [int]($bounds.Top + $bounds.Height / 2), $true)
}

function Set-Hiragana([IntPtr]$Window, [switch]$AllowProtectedLayout) {
    for ($i = 0; $i -lt 4 -and ([ArcForgeDesktop]::LayoutHandle($Window) -band 0xFFFF) -ne 0x0411; $i++) {
        Press 'Win+Space'
        Start-Sleep -Milliseconds 400
    }
    if (([ArcForgeDesktop]::LayoutHandle($Window) -band 0xFFFF) -ne 0x0411) {
        if ($AllowProtectedLayout) { return }
        throw 'Microsoft Japanese IME did not become active in the revealed edit.'
    }
    Press 'Ctrl+CapsLock'
    Start-Sleep -Milliseconds 750
}

function Capture([string]$Name) {
    [ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
    $size = [ArcForgeDesktop]::Screen()
    $image = [Drawing.Bitmap]::new($size[0], $size[1])
    try {
        $graphics = [Drawing.Graphics]::FromImage($image)
        try { $graphics.CopyFromScreen(0, 0, 0, 0, $image.Size) }
        finally { $graphics.Dispose() }
        $image.Save((Join-Path $Output "$Name.png"), [Drawing.Imaging.ImageFormat]::Png)
    } finally { $image.Dispose() }
}

function Test-PendingPasswordReading([IntPtr]$Window, [IntPtr]$Field) {
    if ((Foreground) -ne $Window -or [ArcForgePasswordReplay]::IsHidden($Field)) {
        throw 'The password edit must be visible and in the foreground.'
    }
    $bounds = (Get-Root $Field).Current.BoundingRectangle
    $scale = [ArcForgeDesktop]::GetDpiForWindow($Window) / 96.0
    # The committed prefix contains two full-width glyphs. Sample farther
    # right in the edit so its blinking caret is never mistaken for preedit.
    $left = [int]($bounds.Left + 40 * $scale)
    $top = [int]($bounds.Top + 4 * $scale)
    $width = [int](75 * $scale)
    $height = [int]($bounds.Height - 8 * $scale)
    if ($height -lt 6 -or $left + $width -gt $bounds.Right) {
        throw 'The password edit bounds cannot contain the observation region.'
    }
    $image = [Drawing.Bitmap]::new($width, $height)
    try {
        $graphics = [Drawing.Graphics]::FromImage($image)
        try { $graphics.CopyFromScreen($left, $top, 0, 0, $image.Size) }
        finally { $graphics.Dispose() }
        $dark = 0
        for ($y = 0; $y -lt $height; $y++) {
            for ($x = 0; $x -lt $width; $x++) {
                $pixel = $image.GetPixel($x, $y)
                if ($pixel.R -lt 120 -and $pixel.G -lt 120 -and $pixel.B -lt 120) {
                    if ((++$dark) -ge 12) { return $true }
                }
            }
        }
        return $false
    } finally { $image.Dispose() }
}

function Start-ArcForge([string]$SettingsName, [string]$Document = '') {
    $settings = (New-Item -ItemType Directory -Path (Join-Path $Output $SettingsName)).FullName
    [IO.File]::WriteAllText((Join-Path $settings 'settings.json'),
        '{"appearance":"light","window":{"width":900,"height":660}}')
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
    if ($Document) { $start.ArgumentList.Add('--'); $start.ArgumentList.Add($Document) }
    [Diagnostics.Process]::Start($start)
}

function Type-Reading {
    foreach ($key in 'N', 'I', 'H', 'O', 'N', 'N') { Press $key; Start-Sleep -Milliseconds 100 }
}

function Compose {
    Type-Reading
    # The native Edit returns committed text through WM_GETTEXT. Only the
    # compositor shows the marked candidate before the confirming Return.
    Press 'Space'
    Start-Sleep -Milliseconds 500
}

try {
    $report.stage = 'open New Archive and select the input'
    $app = Start-ArcForge 'settings-create'
    $workspace = Wait-For 'the new ArcForge workspace in the foreground' {
        $window = [ArcForgeDesktop]::Find($app.Id, 'ArcForge', $false)
        if ($window -ne [IntPtr]::Zero) {
            [void][ArcForgeDesktop]::SetForegroundWindow($window)
            Foreground
        }
    } 30
    Press 'Ctrl+N'
    Click-Control @('Add files')
    $null = Enter-DialogPath $app.Id $fixture
    Press 'Enter'
    Click-Control @('Review contents')
    Click-Control @('Choose destination')
    $null = Enter-DialogPath $app.Id $archive
    Press 'Enter'
    $null = Wait-For 'RAR format choice or archive options' {
        (Get-ButtonTarget @('RAR 5', 'Options') @('Button'))
    }
    if (Get-ButtonTarget @('RAR 5') @('Button')) {
        $report.stage = 'choose RAR 5 compression'
        Click-Control @('RAR 5')
        Click-Control @('Normal')
        Click-Control @('Not solid')
    }
    $report.stage = 'enable encryption in the RAR review'
    Click-Control @('Options')
    Click-Control @('Password')
    Click-Control @('Encrypt files')
    $dialog = Wait-For 'the native Win32 password form with two edits' { Get-PasswordDialog $true }
    if (-not [ArcForgePasswordReplay]::IsHidden($dialog.first) -or
        -not [ArcForgePasswordReplay]::IsHidden($dialog.second)) { throw 'Both fields must start hidden.' }

    $report.stage = 'type in the hidden and revealed fields'
    Focus-Edit $dialog.window $dialog.first
    Set-Hiragana $dialog.window -AllowProtectedLayout
    $report.hidden_keyboard_layout = '{0:X8}' -f [ArcForgeDesktop]::LayoutHandle($dialog.window)
    foreach ($key in 'A', 'B', 'C') { Press $key }
    Capture '01-hidden-ascii'
    Click-RevealGlyph $dialog.window
    Focus-Edit $dialog.window $dialog.first
    if ([ArcForgePasswordReplay]::RevealedValue($dialog.first) -cne 'abc') {
        throw 'The hidden editor did not enter the three ASCII keystrokes.'
    }
    $report.hidden_ascii_verified = $true
    Press 'Ctrl+A'
    Press 'Backspace'
    Set-Hiragana $dialog.window
    Compose
    Capture '02-japanese-candidate'
    for ($confirmation = 1; $confirmation -le 2; $confirmation++) {
        Press 'Enter'
        if ((Foreground) -ne $dialog.window) { throw 'Return closed the password prompt during composition.' }
        Capture "03-return-$confirmation"
        if ([ArcForgePasswordReplay]::RevealedValue($dialog.first) -ceq $word) { break }
    }
    if ([ArcForgePasswordReplay]::RevealedValue($dialog.first) -cne $word) {
        throw 'The marked Japanese candidate did not commit to the expected text.'
    }
    $report.returns_to_committed_text = $confirmation
    $report.marked_state_frames_require_visual_review = $true

    $report.stage = 'cancel the reading and toggle visibility'
    if (Test-PendingPasswordReading $dialog.window $dialog.first) {
        throw 'The committed prefix already covers the preedit observation region.'
    }
    Type-Reading
    $null = Wait-For 'visible preedit after the committed Japanese word' {
        Test-PendingPasswordReading $dialog.window $dialog.first
    } 4
    Capture '04-before-escape'
    for ($escapeCount = 1; $escapeCount -le 3; $escapeCount++) {
        Press 'Escape'
        Start-Sleep -Milliseconds 400
        if ((Foreground) -ne $dialog.window -or [ArcForgePasswordReplay]::RevealedValue($dialog.first) -cne $word) {
            throw 'The prompt and the committed word must survive Escape.'
        }
        Capture "04-escape-$escapeCount"
        if (-not (Test-PendingPasswordReading $dialog.window $dialog.first)) { break }
    }
    if ($escapeCount -gt 3) { throw 'Escape did not clear the visible preedit.' }
    $report.escapes_to_clear_preedit = $escapeCount
    Capture '04-after-escape'
    # The visibility step uses the pending reading, without selecting a new
    # conversion candidate. Microsoft IME can change candidate ordering
    # after Escape, so Space would introduce another operation here.
    Type-Reading
    $null = Wait-For 'visible reading before hiding the password' {
        Test-PendingPasswordReading $dialog.window $dialog.first
    } 4
    if ([ArcForgePasswordReplay]::RevealedValue($dialog.first) -cne $word) {
        throw 'The pending word unexpectedly changed the already committed prefix.'
    }
    Capture '05-reading-before-hide'
    Click-RevealGlyph $dialog.window
    if (-not [ArcForgePasswordReplay]::IsHidden($dialog.first)) { throw 'Visibility did not toggle.' }
    Capture '06-hidden'
    Click-RevealGlyph $dialog.window
    if ((Foreground) -ne $dialog.window -or [ArcForgePasswordReplay]::RevealedValue($dialog.first) -cnotin @($word, "$word$reading")) {
        if ((Foreground) -eq $dialog.window -and -not [ArcForgePasswordReplay]::IsHidden($dialog.first)) {
            $report.revealed_synthetic_text = [ArcForgePasswordReplay]::RevealedValue($dialog.first)
        }
        throw 'Toggling visibility changed text outside the pending word.'
    }
    $report.revealed_synthetic_text = [ArcForgePasswordReplay]::RevealedValue($dialog.first)
    Capture '07-revealed'

    $report.stage = 'confirm matching values and write the encrypted RAR'
    if ([ArcForgePasswordReplay]::PasswordsMatch($dialog.window)) {
        throw 'The password dialog offered confirmation before receiving matching values.'
    }
    Set-Clipboard -Value $word
    foreach ($edit in $dialog.first, $dialog.second) {
        Focus-Edit $dialog.window $edit
        Press 'Ctrl+A'
        Press 'Ctrl+V'
    }
    $null = Wait-For 'the native match message and enabled OK' {
        (Foreground) -eq $dialog.window -and [ArcForgePasswordReplay]::PasswordsMatch($dialog.window)
    }
    Capture '08-passwords-match'
    Click-Control @('OK')
    Click-Control @('Choose destination', 'Create archive')
    $null = Wait-For 'the native Save dialog or finished creation' {
        (Get-ButtonTarget @('Save') @('Button')) -or (Test-Path -LiteralPath $archive)
    } 20
    if (Get-ButtonTarget @('Save') @('Button')) { Click-Control @('Save') }
    $null = Wait-For 'the created archive and completion status' {
        (Test-Path -LiteralPath $archive) -and
            @(Find-NamesContaining $workspace 'Created Locked.rar').Count -gt 0
    } 30
    $archiveHash = (Get-FileHash -LiteralPath $archive).Hash
    Capture '09-created'
    $app.Kill()
    $app.WaitForExit()

    $report.stage = 'reopen and authenticate a preview from a fresh process'
    $app = Start-ArcForge 'settings-reopen' $archive
    $workspace = Wait-For 'the reopened encrypted archive' {
        $window = [ArcForgeDesktop]::Find($app.Id, 'Locked.rar', $false)
        if ($window -ne [IntPtr]::Zero -and (Find-Row $window 'readme.txt')) {
            [void][ArcForgeDesktop]::SetForegroundWindow($window)
            Foreground
        }
    } 25
    $null = Select-ArchiveRow $app.Id 'readme.txt'
    Click-Control @('Enter Password')
    $dialog = Wait-For 'the native password field for the preview' { Get-PasswordDialog $false }
    Focus-Edit $dialog.window $dialog.first
    Press 'Ctrl+V'
    Click-Control @('OK')
    $null = Wait-For 'the original text in the authenticated preview' {
        @(Find-NamesContaining $workspace $contents).Count -gt 0
    }
    Capture '10-reopened-preview'
    if ((Get-FileHash -LiteralPath $fixture).Hash -cne $originalHash -or
        (Get-FileHash -LiteralPath $archive).Hash -cne $archiveHash) {
        throw 'Creation or preview changed an input file.'
    }
    $report.source_files_unchanged = $true
    $report.status = 'captured'
    $report.Remove('stage')
} catch {
    $report.error = $_.Exception.Message
    try { Capture 'failure' } catch { Write-Warning $_ }
    throw
} finally {
    if ($app -and -not $app.HasExited) { $app.Kill(); $app.WaitForExit() }
    Set-Clipboard -Value ''
    $report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath (Join-Path $Output 'password-ime.json') -Encoding utf8
}
