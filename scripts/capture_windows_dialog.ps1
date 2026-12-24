<#
CI-only capture of an ArcForge-owned Windows Save dialog or alert.
Usage: pwsh -NoProfile -File capture_windows_dialog.ps1 -AppProcessId 1234 `
  -Title 'Exact native dialog title' -Output 'C:\capture\save-panel.png'
An alert (-Kind message-box) must show exactly the -Buttons labels, separated
by '|', left to right, ending with Cancel or, for a report, OK or Done (the
button with the IDCANCEL ID); the default is the unsaved-changes alert's
Save|Don't Save|Cancel. With -PasswordPrompt the alert is ArcForge's password
dialog: one secure edit field, and OK and Cancel with the IDOK and IDCANCEL
IDs, which the helper cancels without typing anything. With -WriteLimits the
alert is ZIP Write Limits with No Limits active, whose buttons must be
Use standard|Use large archives|Cancel in sentence case; the helper cancels it.
With -Kind extraction-options, verify the identified form, exercise
new-folder validation, restore the original placement, and choose Continue.
With -ConfirmExtraction, capture and confirm the resulting owned TaskDialog.
With -ExtractionReport, verify the owned report's heading and choices and close it with Done.
With -Kind extraction-conflicts, choose Keep both through the selected row's
native combo box, verify Extract stays disabled, and leave the review open.
With -NewNames as well, verify that each row has a new name chosen and that
Extract is enabled, and change nothing.
With -Kind extraction-progress, capture the identified native progress bar
and invoke Cancel extraction, or the background button with -ContinueInBackground.
With -MacMetadata the alert is macOS Metadata in Archives with Leave Out active,
whose buttons must be Leave out|Keep as ._ files|Cancel; the helper cancels it.
With -TurnOnDirectMode the alert asks before Direct Mode turns on, with
Turn On and Cancel. When a button has no automation ID, verify the question
about the disposable archive and invoke the Turn On element itself.

Pixels come from the interactive desktop or the verified HWND's PrintWindow
rendering, including its native frame. The actual source is recorded explicitly.
No reconstructed scene, overwrite, or global keyboard input is used.
Win32 contracts: learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getwindow
learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setthreaddpiawarenesscontext
learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getwindowrect
learn.microsoft.com/windows/win32/api/winuser/nf-winuser-printwindow
learn.microsoft.com/windows/win32/menurc/wm-command
#>
param(
    [uint32]$AppProcessId = 0,
    [string]$Title = '',
    [string]$Output = '',
    [ValidateSet('save-panel', 'open-panel', 'message-box', 'extraction-options', 'extraction-conflicts', 'extraction-progress')]
    [string]$Kind = 'save-panel',
    [string]$Buttons = "Save|Don't Save|Cancel",
    [switch]$WaitForExpiry,
    [switch]$OpenAgenda,
    [ValidateSet('Cancel', 'Open')]
    [string]$ArchiveAction,
    [switch]$StageChanges,
    [switch]$UpdateArchive,
    [switch]$PasswordPrompt,
    [ValidateSet('ChooseDestination', 'Store', 'StreamOtherLevels', 'StreamLevel0', 'ChooseStreamDestination', 'RarSolid')]
    [string]$CreationAction,
    [ValidateSet('OpenAnyway', 'Continue')]
    [string]$MemoryAction,
    [switch]$WriteLimits,
    [switch]$ExtractWithMetadata,
    [ValidateSet('complete', 'unread')]
    [string]$ExtractionReport,
    [switch]$MacMetadata,
    [switch]$ConfirmExtraction,
    [switch]$ContinueInBackground,
    [switch]$NewNames,
    [switch]$TurnOnDirectMode,
    [uint64]$ExpectedWindow,
    [uint64]$ExpectedOwner
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

try {
    if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true') {
        throw 'Native Windows dialog capture is restricted to the Windows CI desktop.'
    }
    if ($AppProcessId -eq 0 -or $AppProcessId -gt [int]::MaxValue -or
        [string]::IsNullOrEmpty($Title) -or $Title.Length -gt 4096 -or
        $Title.Contains([char]0) -or [string]::IsNullOrEmpty($Output)) {
        throw 'AppProcessId, exact nonempty Title, and a new absolute PNG Output are required.'
    }
    if (-not [IO.Path]::IsPathFullyQualified($Output) -or
        [IO.Path]::GetExtension($Output) -ine '.png') {
        throw 'Output must be an absolute PNG path.'
    }
    $CapturePath = [IO.Path]::GetFullPath($Output)
    if (($Kind -eq 'open-panel') -ne ([bool]$OpenAgenda -or [bool]$ArchiveAction) -or
        ($OpenAgenda -and $Title -cne 'Add Files') -or
        ($ArchiveAction -and ($OpenAgenda -or $Title -cne 'Open archive')) -or
        ($StageChanges -and ($Kind -ne 'message-box' -or $WaitForExpiry -or $Buttons -cne 'Stage Changes|Cancel'))) {
        throw 'Native file actions require their exact picker or review request.'
    }
    $OpenPath = ''
    if ($OpenAgenda -or $ArchiveAction -eq 'Open') {
        $FixtureName = if ($OpenAgenda) { 'Agenda.txt' } else { 'Second.zip' }
        $OpenPath = [IO.Path]::Combine([IO.Path]::GetDirectoryName($CapturePath), $FixtureName)
        if (-not [IO.File]::Exists($OpenPath) -or
            (([IO.File]::GetAttributes($OpenPath)) -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'The capture requires its own ordinary fixture.'
        }
    }
    $ExtractionProgress = $Kind -eq 'extraction-progress'
    if ($ContinueInBackground -and -not $ExtractionProgress) {
        throw 'Continue in background is only available for the owned extraction progress dialog.'
    }
    $FinalLabels = if ($ExtractionProgress) { @('Cancel extraction') } else { @('Cancel', 'OK', 'Done') }
    $AlertLabels = [string[]]$Buttons.Split('|')
    if ($AlertLabels.Count -lt 1 -or $AlertLabels.Count -gt 8 -or $AlertLabels[-1] -cnotin $FinalLabels -or
        @($AlertLabels | Where-Object { $_.Length -eq 0 -or $_.Length -gt 64 -or $_ -match '\p{Cc}' }).Count -ne 0) {
        throw 'Buttons must be 1 to 8 nonempty labels separated by |, ending with Cancel, OK, or Done.'
    }
    if ($PasswordPrompt -and ($Kind -ne 'message-box' -or $Title -cne 'ArcForge' -or $Buttons -cne 'OK|Cancel' -or
        $WaitForExpiry -or $StageChanges -or $OpenAgenda -or $CreationAction)) {
        throw 'The password prompt requires an owned ArcForge dialog with OK and Cancel.'
    }
    $ActionLabel = if ($StageChanges) { 'Stage Changes' } else { '' }
    if ($UpdateArchive) {
        if ($Kind -ne 'message-box' -or $Title -cne 'ArcForge' -or
            $Buttons -cne 'Update|Stop Watching|Not Now|Cancel' -or
            $WaitForExpiry -or $StageChanges -or $CreationAction -or $WriteLimits -or
            $ExtractWithMetadata -or $MacMetadata -or $PasswordPrompt) {
            throw 'The editor update requires an owned ArcForge alert with the exact editor buttons.'
        }
        $ActionLabel = 'Update'
    }
    if ($CreationAction) {
        if ($Kind -ne 'message-box' -or $Title -cne 'ArcForge' -or $StageChanges -or $WaitForExpiry) {
            throw 'New Archive actions require an owned ArcForge review.'
        }
        # New Archive's titles and buttons are in Windows sentence case (#502).
        # Each review asks one question: its settings are behind Options….
        $ReviewButtons = 'Choose destination…|Add more inputs…|Options…|Cancel'
        $ExpectedButtons, $ActionLabel = switch ($CreationAction) {
            'ChooseDestination' { $ReviewButtons, 'Choose destination…' }
            'Store' { 'Deflate…|Store|Cancel', 'Store' }
            'StreamOtherLevels' { 'Level 6|Other levels…|Cancel', 'Other levels…' }
            'StreamLevel0' { 'Level 0|Level 1|Other levels…|Cancel', 'Level 0' }
            'ChooseStreamDestination' { $ReviewButtons, 'Choose destination…' }
            'RarSolid' { 'Not solid|Solid|Cancel', 'Solid' }
        }
        if ($Buttons -cne $ExpectedButtons) {
            throw 'The native New Archive action requires the exact review buttons.'
        }
    }
    if ($MemoryAction) {
        if ($Kind -ne 'message-box' -or $Title -cne 'ArcForge' -or
            $StageChanges -or $UpdateArchive -or $PasswordPrompt -or $WaitForExpiry -or
            $CreationAction -or $WriteLimits -or $ExtractWithMetadata -or $MacMetadata -or
            $ConfirmExtraction -or $ContinueInBackground) {
            throw 'Memory consent requires an owned ArcForge alert and one action.'
        }
        $ExpectedButtons, $ActionLabel = switch ($MemoryAction) {
            'OpenAnyway' { 'Open anyway|Open file location|Cancel', 'Open anyway' }
            'Continue' { 'Continue|Cancel', 'Continue' }
        }
        if ($Buttons -cne $ExpectedButtons) {
            throw 'Memory consent requires the exact native buttons.'
        }
    }
    if ($ExtractWithMetadata) {
        if ($Kind -ne 'message-box' -or $Title -cne 'ArcForge' -or
            $Buttons -cnotin @('Extract with Metadata|Cancel', 'Extract with Metadata|Next Page|Cancel') -or
            $StageChanges -or $WaitForExpiry -or $PasswordPrompt -or $CreationAction -or $WriteLimits -or $MacMetadata) {
            throw 'Extract with Metadata requires the owned ArcForge metadata review.'
        }
        $ActionLabel = 'Extract with Metadata'
    }
    if ($WriteLimits) {
        # ZIP Write Limits is in Windows sentence case too, whether New
        # Archive or the File menu opens it (#502).
        if ($Kind -ne 'message-box' -or $Title -cne 'ArcForge' -or
            $Buttons -cne 'Use standard|Use large archives|Cancel' -or
            $StageChanges -or $WaitForExpiry -or $PasswordPrompt -or $CreationAction) {
            throw 'ZIP Write Limits requires the owned ArcForge alert with its sentence-case buttons.'
        }
    }
    if ($MacMetadata) {
        # Windows cannot apply macOS metadata, so it offers two choices,
        # in sentence case like every alert ArcForge asks (#494).
        if ($Kind -ne 'message-box' -or $Title -cne 'ArcForge' -or $WriteLimits -or $ExtractWithMetadata -or
            $Buttons -cne 'Leave out|Keep as ._ files|Cancel' -or
            $StageChanges -or $WaitForExpiry -or $PasswordPrompt -or $CreationAction) {
            throw 'macOS Metadata in Archives requires the owned ArcForge alert with its two sentence-case choices.'
        }
    }
    if ($ExtractionReport -and ($Kind -ne 'message-box' -or $Title -cne 'ArcForge' -or
        $Buttons -cne 'Copy destination|Done' -or $WaitForExpiry -or $PasswordPrompt -or
        $WriteLimits -or $MacMetadata -or $ConfirmExtraction -or $ActionLabel)) {
        throw 'Extraction report requires the owned ArcForge TaskDialog with Copy destination and Done.'
    }
    $ExtractionOptions = $Kind -eq 'extraction-options'
    if ($ExtractionOptions -and ($Title -cne 'Extract archive' -or $Buttons -cne 'Continue…|Cancel' -or
        $ExpectedWindow -eq 0 -or $ExpectedOwner -eq 0 -or $ExpectedWindow -eq $ExpectedOwner -or
        $ConfirmExtraction -or $WaitForExpiry -or $StageChanges -or $PasswordPrompt -or $CreationAction)) {
        throw 'Extraction options require exact Continue and Cancel buttons and both native window identities.'
    }
    $ExtractionConflicts = $Kind -eq 'extraction-conflicts'
    if ($ExtractionConflicts -and ($Title -cne 'Items that need a choice' -or $Buttons -cne 'Extract|Cancel' -or
        $ExpectedOwner -eq 0 -or $ConfirmExtraction -or $WaitForExpiry -or $StageChanges -or
        $PasswordPrompt -or $CreationAction -or $UpdateArchive)) {
        throw 'Extraction conflicts require the owned review with Extract and Cancel.'
    }
    if ($NewNames -and -not $ExtractionConflicts) {
        throw 'New names are in the review of extraction conflicts.'
    }
    if ($ExtractionProgress) {
        $ProgressButtons = if ($ContinueInBackground) { 'Continue in background|Cancel extraction' } else { 'Cancel extraction' }
        if ($Title -cne 'Extract archive' -or $Buttons -cne $ProgressButtons -or
            $ExpectedWindow -eq 0 -or $ExpectedOwner -eq 0 -or $ExpectedWindow -eq $ExpectedOwner -or
            $ConfirmExtraction -or $WaitForExpiry -or $StageChanges -or $PasswordPrompt -or $CreationAction) {
            throw 'Extraction progress requires the exact buttons for the requested action and both native window identities.'
        }
    }
    if ($ConfirmExtraction) {
        if ($Kind -ne 'message-box' -or $Title -cne 'ArcForge' -or $Buttons -cne 'Extract|Review Metadata…|Cancel' -or
            $ExpectedOwner -eq 0 -or $WaitForExpiry -or $StageChanges -or $PasswordPrompt -or $CreationAction -or
            $WriteLimits -or $ExtractWithMetadata -or $MacMetadata -or $UpdateArchive) {
            throw 'Extract requires the owned ArcForge confirmation with its exact controls.'
        }
        $ActionLabel = 'Extract'
    }
    if ($TurnOnDirectMode) {
        if ($Kind -ne 'message-box' -or $Title -cne 'ArcForge' -or $Buttons -cne 'Turn On|Cancel' -or
            $ActionLabel -or $WaitForExpiry -or $PasswordPrompt -or $CreationAction -or $MemoryAction -or
            $WriteLimits -or $MacMetadata -or $ExtractionReport -or $ContinueInBackground) {
            throw 'Direct Mode requires the owned ArcForge alert with Turn On and Cancel.'
        }
        $ActionLabel = 'Turn On'
    }
    if (-not [IO.Directory]::Exists([IO.Path]::GetDirectoryName($CapturePath))) {
        throw 'The output directory must already exist.'
    }
    if (Test-Path -LiteralPath $CapturePath) {
        throw 'Refusing to overwrite an existing capture path.'
    }

    # Add-Type with explicit references does not retain its default .NET references
    # in PowerShell 7. Use that installation's matching reference set plus Drawing.
    # .NET 10 Drawing types also implement interfaces from its private Windows
    # assemblies; include the installed companions when compiling those types.
    [Console]::Error.WriteLine('Native capture stage: loading drawing assemblies')
    Add-Type -AssemblyName System.Drawing.Common
    # TaskDialog draws its buttons with DirectUI, so UI Automation, not the
    # HWND tree, names them.
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
    Add-Type -AssemblyName WindowsBase
    $AutomationReferences = @(
        [System.Windows.Automation.AutomationElement].Assembly.Location,
        [System.Windows.Automation.ControlType].Assembly.Location,
        [System.Windows.Rect].Assembly.Location
    )
    $DrawingReferences = @([Drawing.Bitmap].Assembly.Location) + @(
        Get-ChildItem -LiteralPath ([IO.Path]::GetDirectoryName([Drawing.Bitmap].Assembly.Location)) `
            -Filter 'System.Private.Windows.*.dll' |
            ForEach-Object { $_.FullName }
    )
    $DrawingReferenceNames = @(
        $DrawingReferences | ForEach-Object { [IO.Path]::GetFileName($_) }
    )
    # A runtime assembly replaces the reference facade of the same name.
    $ReplacedReferenceNames = $DrawingReferenceNames + @(
        $AutomationReferences | ForEach-Object { [IO.Path]::GetFileName($_) }
    )
    $CompilationReferences = @(
        Get-ChildItem -LiteralPath (Join-Path $PSHOME 'ref') -Filter '*.dll' |
            Where-Object { $ReplacedReferenceNames -notcontains $_.Name } |
            ForEach-Object { $_.FullName }
    ) + $DrawingReferences + $AutomationReferences
    $CompilationReferences = @($CompilationReferences | Sort-Object -Unique)
    $CaptureSource = @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Automation;

namespace ArcForge.Capture
{
    public sealed class DialogCaptureResult
    {
        public ulong WindowId;
        public uint ProcessId;
        public ulong ParentWindowId;
        public uint ParentProcessId;
        public string Title;
        public int X, Y, Width, Height;
        public uint Dpi;
        public string[] ControlClasses;
        public bool ScreenCopy;
        public string ScreenCaptureUnavailableReason;
        public string DialogBackend, Cancellation, SelectedFixture;
        public bool OwnerDisabledDuringReview, OwnerEnabledAfterClose, OwnerForegroundAfterClose;
        public bool DialogWasForeground, ForeignForegroundUnchanged;
        public string[] ButtonLabels;
        public int[] ButtonIds;
        public string[] ButtonAutomationIds;
        public string ExtractionReportHeading;
        public string DirectModeHeading;
        public bool PasswordFieldVerified;
    }

    public static class WindowsNativeDialog
    {
        [StructLayout(LayoutKind.Sequential)]
        private struct Rect
        {
            public int Left, Top, Right, Bottom;
            public int Width { get { return Right - Left; } }
            public int Height { get { return Bottom - Top; } }
            public bool Same(Rect other)
            {
                return Left == other.Left && Top == other.Top &&
                    Right == other.Right && Bottom == other.Bottom;
            }
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct NativePoint
        {
            public int X, Y;
            public NativePoint(int x, int y) { X = x; Y = y; }
        }

        private sealed class Dialog
        {
            public IntPtr Window, Owner, AcceptButton, CancelButton, BackgroundButton;
            public uint ProcessId, OwnerProcessId, ThreadId;
            public string[] ControlClasses;
            public bool TaskDialog;
            public string[] ButtonLabels;
            public int[] ButtonIds;
            public string[] ButtonAutomationIds;
            public InvokePattern InvokableChoice;
            public bool PasswordField;
        }

        // arcforge-platform-windows creates its alerts with
        // TaskDialogIndirect: custom buttons from ID 100, then Cancel with
        // the IDCANCEL ID, left to right. Capture sets the labels the
        // scene's alert must show before it looks for the dialog.
        private static string[] AlertLabels = { "Save", "Don't Save", "Cancel" };
        private static int[] AlertIds = { 100, 101, 2 };
        // arcforge-platform-windows asks for a password with a dialog
        // template instead: static text, a secure edit field, and OK and
        // Cancel with the IDOK and IDCANCEL IDs.
        private static bool PasswordPrompt = false;
        private static bool ExtractionOptions = false;
        private static bool ExtractionConflicts = false;
        private static bool NewNames = false;
        private static bool ExtractionProgress = false;
        // The heading the extraction report must have, or null.
        private static string ExtractionReport = null;
        private static string ActionLabel = null;
        private static bool TurnOnDirectMode = false;
        private const string DirectModeQuestion = "Turn on Direct Mode for \u201cworkspace-direct.zip\u201d?";
        private static bool ContinueInBackground = false;
        private const int ExtractionBackgroundId = 107;
        private static bool CustomExtractionDialog => ExtractionOptions || ExtractionConflicts || ExtractionProgress;
        private static ulong ExpectedWindow, ExpectedOwner;
        private const long EsPassword = 0x20;

        // Inspect the ancestry instead of guessing that a label such as
        // Close means the title bar. The dialog body can have its own Close.
        private static bool InTitleBar(AutomationElement button, AutomationElement root)
        {
            AutomationElement parent = button;
            for (int depth = 0; depth < 32; depth++)
            {
                parent = TreeWalker.RawViewWalker.GetParent(parent);
                if (parent == null) break;
                if (parent.Equals(root)) return false;
                if (parent.Current.ControlType == ControlType.TitleBar) return true;
            }
            throw new InvalidOperationException("The alert button has no verified dialog ancestry.");
        }

        /// The alert's push buttons as UI Automation reports them, left to
        /// right: the label, the automation ID and the button ID it contains.
        private static void AlertButtons(IntPtr window, uint appProcessId, out string[] labels,
            out string[] automationIds, out int[] ids, out InvokePattern invokableChoice)
        {
            var found = new List<KeyValuePair<double, AutomationElement>>();
            var seen = new List<string>();
            var others = new List<AutomationElement>();
            AutomationElement root = AutomationElement.FromHandle(window);
            if (ExtractionReport != null && root.FindFirst(TreeScope.Descendants, new AndCondition(
                new PropertyCondition(AutomationElement.NameProperty, ExtractionReport),
                new PropertyCondition(AutomationElement.ProcessIdProperty, checked((int)appProcessId)),
                new PropertyCondition(AutomationElement.IsOffscreenProperty, false))) == null)
                throw new InvalidOperationException("The owned extraction report does not say " + ExtractionReport + ".");
            AutomationElementCollection buttons = root.FindAll(TreeScope.Descendants,
                new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.Button));
            foreach (AutomationElement button in buttons)
            {
                AutomationElement.AutomationElementInformation info = button.Current;
                seen.Add(info.Name + "|" + info.AutomationId + "|" + info.ClassName +
                    "|" + (info.IsEnabled ? "enabled" : "disabled"));
                if (info.IsOffscreen || info.ProcessId != appProcessId) continue;
                if (TurnOnDirectMode)
                {
                    if (InTitleBar(button, root)) continue;
                    // Check the whole dialog body before accepting a name-only
                    // choice, including unexpected or unavailable actions.
                    if (!info.IsEnabled)
                        throw new InvalidOperationException("Disabled Direct Mode action: " + info.Name);
                }
                else if (!info.IsEnabled || Array.IndexOf(AlertLabels, info.Name) < 0)
                {
                    others.Add(button);
                    continue;
                }
                found.Add(new KeyValuePair<double, AutomationElement>(info.BoundingRectangle.X, button));
            }
            found.Sort((left, right) => left.Key.CompareTo(right.Key));
            labels = found.ConvertAll(item => item.Value.Current.Name).ToArray();
            automationIds = found.ConvertAll(item => item.Value.Current.AutomationId ?? String.Empty).ToArray();
            if (String.Join("\n", labels) != String.Join("\n", AlertLabels))
                throw new InvalidOperationException("The alert does not expose " + String.Join(", ", AlertLabels) + "; " +
                    "UI Automation buttons: " + String.Join("; ", seen));
            // Some TaskDialogs expose a button's name without a numeric
            // AutomationId. Never fill in an ID that Windows did not report.
            invokableChoice = null;
            ids = new int[automationIds.Length];
            for (int index = 0; index < automationIds.Length; index++)
            {
                // TaskDialog reports a button's control ID in its automation
                // ID, as CommandButton_100.
                const string prefix = "CommandButton_";
                string automationId = automationIds[index];
                if (String.IsNullOrEmpty(automationId))
                    continue;
                int id;
                if (!automationId.StartsWith(prefix, StringComparison.Ordinal) ||
                    !Int32.TryParse(automationId.Substring(prefix.Length),
                        System.Globalization.NumberStyles.None,
                        System.Globalization.CultureInfo.InvariantCulture, out id) ||
                    id != AlertIds[index])
                    throw new InvalidOperationException("Alert button " + labels[index] +
                        " has automation ID '" + automationIds[index] + "', not button " + AlertIds[index]);
                ids[index] = id;
            }
            if (Array.IndexOf(ids, 0) >= 0)
            {
                // The numbers would show an unexpected button. Without them,
                // only the alert's own details control may be next to these.
                foreach (AutomationElement button in others)
                {
                    string name = button.Current.Name;
                    if (name != "See details" && name != "Hide details" && !InTitleBar(button, root))
                        throw new InvalidOperationException("Unexpected alert button without verified IDs: " + name);
                }
                if (TurnOnDirectMode && root.FindFirst(TreeScope.Descendants, new AndCondition(
                    new PropertyCondition(AutomationElement.NameProperty, DirectModeQuestion),
                    new PropertyCondition(AutomationElement.ProcessIdProperty, checked((int)appProcessId)),
                    new PropertyCondition(AutomationElement.IsOffscreenProperty, false))) == null)
                    throw new InvalidOperationException("The owned alert does not name the Direct Mode fixture.");
                // Both label lists and their order have already been checked.
                string choice = Choice();
                int target = Array.IndexOf(labels, choice);
                object pattern;
                if (target < 0 || !found[target].Value.TryGetCurrentPattern(InvokePattern.Pattern, out pattern))
                    throw new InvalidOperationException("The verified alert has no invokable " + choice + " button.");
                invokableChoice = (InvokePattern)pattern;
            }
        }

        /// The button that closes the alert: the requested action, or the last
        /// one, which is Cancel or Done.
        private static string Choice()
        {
            return TurnOnDirectMode ? "Turn On" :
                !String.IsNullOrEmpty(ActionLabel) ? ActionLabel : AlertLabels[AlertLabels.Length - 1];
        }

        private delegate bool EnumWindowProc(IntPtr window, IntPtr parameter);
        [DllImport("user32.dll")]
        private static extern bool EnumWindows(EnumWindowProc callback, IntPtr parameter);
        [DllImport("user32.dll")]
        private static extern bool EnumChildWindows(IntPtr window, EnumWindowProc callback, IntPtr parameter);
        [DllImport("user32.dll")]
        private static extern bool IsWindow(IntPtr window);
        [DllImport("user32.dll")]
        private static extern bool IsWindowVisible(IntPtr window);
        [DllImport("user32.dll")]
        private static extern bool IsWindowEnabled(IntPtr window);
        [DllImport("user32.dll")]
        private static extern bool IsIconic(IntPtr window);
        [DllImport("user32.dll")]
        private static extern IntPtr GetWindow(IntPtr window, uint command);
        [DllImport("user32.dll")]
        private static extern IntPtr GetAncestor(IntPtr window, uint flags);
        [DllImport("user32.dll")]
        private static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern int GetWindowTextW(IntPtr window, StringBuilder text, int capacity);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern int GetClassNameW(IntPtr window, StringBuilder text, int capacity);
        [DllImport("user32.dll")]
        private static extern int GetDlgCtrlID(IntPtr window);
        [DllImport("user32.dll")]
        private static extern IntPtr GetDlgItem(IntPtr window, int id);
        [DllImport("user32.dll", EntryPoint = "SendMessageTimeoutW")]
        private static extern IntPtr SendMessageTimeoutW(IntPtr window, uint message, UIntPtr word,
            IntPtr value, uint flags, uint milliseconds, out UIntPtr result);
        [DllImport("user32.dll", EntryPoint = "SendMessageTimeoutW", CharSet = CharSet.Unicode)]
        private static extern IntPtr SendMessageTextTimeoutW(IntPtr window, uint message, UIntPtr word,
            string value, uint flags, uint milliseconds, out UIntPtr result);
        [DllImport("user32.dll", EntryPoint = "SendMessageTimeoutW", CharSet = CharSet.Unicode)]
        private static extern IntPtr ReadMessageTextTimeoutW(IntPtr window, uint message, UIntPtr word,
            StringBuilder value, uint flags, uint milliseconds, out UIntPtr result);
        [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")]
        private static extern IntPtr GetWindowLongPtr(IntPtr window, int index);
        [DllImport("user32.dll")]
        private static extern bool ShowWindowAsync(IntPtr window, int command);
        [DllImport("user32.dll")]
        private static extern bool BringWindowToTop(IntPtr window);
        [DllImport("user32.dll")]
        private static extern bool SetForegroundWindow(IntPtr window);
        [DllImport("user32.dll")]
        private static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool GetWindowRect(IntPtr window, out Rect bounds);
        [DllImport("user32.dll")]
        private static extern bool PrintWindow(IntPtr window, IntPtr deviceContext, uint flags);
        [DllImport("user32.dll")]
        private static extern IntPtr WindowFromPoint(NativePoint point);
        [DllImport("user32.dll")]
        private static extern int GetSystemMetrics(int index);
        [DllImport("user32.dll", SetLastError = true)]
        private static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
        [DllImport("user32.dll")]
        private static extern uint GetDpiForWindow(IntPtr window);
        [DllImport("user32.dll", SetLastError = true)]
        private static extern bool PostMessageW(IntPtr window, uint message, UIntPtr word, IntPtr value);
        [DllImport("dwmapi.dll", EntryPoint = "DwmGetWindowAttribute")]
        private static extern int GetFrameBounds(IntPtr window, uint attribute, out Rect value, int size);
        [DllImport("dwmapi.dll", EntryPoint = "DwmGetWindowAttribute")]
        private static extern int GetCloaked(IntPtr window, uint attribute, out int value, int size);
        [DllImport("dwmapi.dll")]
        private static extern int DwmFlush();

        private static string WindowText(IntPtr window)
        {
            var text = new StringBuilder(4097);
            GetWindowTextW(window, text, text.Capacity);
            return text.ToString();
        }

        private static string WindowClass(IntPtr window)
        {
            var text = new StringBuilder(256);
            GetClassNameW(window, text, text.Capacity);
            return text.ToString();
        }

        private static uint WindowProcess(IntPtr window)
        {
            uint processId;
            GetWindowThreadProcessId(window, out processId);
            return processId;
        }

        private static ulong HandleValue(IntPtr handle)
        {
            return unchecked((ulong)handle.ToInt64());
        }

        private static Dialog Inspect(IntPtr window, uint appProcessId, string title, bool alert,
            bool inspectAlertButtons = true)
        {
            uint processId;
            uint threadId = GetWindowThreadProcessId(window, out processId);
            if (threadId == 0 || processId != appProcessId || !IsWindowVisible(window) ||
                WindowClass(window) != "#32770" ||
                !String.Equals(WindowText(window), title, StringComparison.Ordinal))
                throw new InvalidOperationException("Dialog identity, visibility, class or title changed.");
            int cloaked;
            if (GetCloaked(window, 14, out cloaked, sizeof(int)) != 0 || cloaked != 0)
                throw new InvalidOperationException("The native dialog is cloaked or has no DWM visibility evidence.");

            // GW_OWNER is the ownership relationship; GetParent is not used.
            IntPtr owner = GetWindow(window, 4);
            if (owner == IntPtr.Zero || owner == window)
                throw new InvalidOperationException("Native dialog has no application owner.");
            if ((ExpectedWindow != 0 && HandleValue(window) != ExpectedWindow) ||
                (ExpectedOwner != 0 && HandleValue(owner) != ExpectedOwner))
                throw new InvalidOperationException("The dialog does not belong to the requested native window.");
            var owners = new HashSet<IntPtr>();
            owners.Add(window);
            IntPtr current = owner;
            while (current != IntPtr.Zero)
            {
                if (owners.Count >= 32 || !owners.Add(current) || !IsWindow(current) ||
                    WindowProcess(current) != appProcessId)
                    throw new InvalidOperationException("Native dialog owner chain is invalid or belongs to another process.");
                current = GetWindow(current, 4);
            }
            if (!IsWindowVisible(owner))
                throw new InvalidOperationException("Native dialog owner is not a visible application window.");

            var classes = new HashSet<string>(StringComparer.Ordinal);
            var cancelButtons = new List<IntPtr>();
            var acceptButtons = new List<IntPtr>();
            var backgroundButtons = new List<IntPtr>();
            var passwordFields = new List<IntPtr>();
            bool foreignControl = false;
            int childCount = 0;
            EnumChildWindows(window, delegate(IntPtr child, IntPtr ignored) {
                if (++childCount > 1024) return false;
                string childClass = WindowClass(child);
                classes.Add(childClass);
                if (childClass == "DirectUIHWND" || childClass == "DUIViewWndClassName" ||
                    childClass == "SHELLDLL_DefView" || childClass == "Button" ||
                    (CustomExtractionDialog && (childClass == "ComboBox" || childClass == "Edit" ||
                        childClass == "Static" || childClass == "SysListView32" || childClass == "msctls_progress32")))
                {
                    if (WindowProcess(child) != appProcessId) foreignControl = true;
                }
                if (childClass == "Button" && IsWindowVisible(child) &&
                    GetAncestor(child, 2) == window)
                {
                    int id = GetDlgCtrlID(child);
                    if (id == 1) acceptButtons.Add(child);
                    if (id == 2 && IsWindowEnabled(child)) cancelButtons.Add(child);
                    if (ExtractionProgress && id == ExtractionBackgroundId)
                        backgroundButtons.Add(child);
                }
                if (PasswordPrompt && childClass == "Edit")
                {
                    if (WindowProcess(child) != appProcessId) foreignControl = true;
                    // GWL_STYLE; the field must hide what is typed.
                    if (IsWindowVisible(child) && GetAncestor(child, 2) == window &&
                        (GetWindowLongPtr(child, -16).ToInt64() & EsPassword) != 0)
                        passwordFields.Add(child);
                }
                return true;
            }, IntPtr.Zero);
            bool taskDialog = false;
            int[] buttonIds = new int[0];
            string[] buttonLabels = new string[0];
            string[] buttonAutomationIds = new string[0];
            InvokePattern invokableChoice = null;
            bool passwordField = false;
            if (childCount > 1024 || foreignControl)
                throw new InvalidOperationException("Native dialog contains excessive or foreign controls.");
            if (alert && ExtractionProgress)
            {
                if (!classes.Contains("msctls_progress32") || acceptButtons.Count != 0 ||
                    cancelButtons.Count != 1 || IsWindowEnabled(owner) ||
                    ControlText(cancelButtons[0]) != "Cancel extraction" ||
                    backgroundButtons.Count != (ContinueInBackground ? 1 : 0) ||
                    (ContinueInBackground && (!IsWindowEnabled(backgroundButtons[0]) ||
                        ControlText(backgroundButtons[0]) != "Continue in background")))
                    throw new InvalidOperationException("The owned extraction progress controls are not ready or verified.");
                buttonLabels = ContinueInBackground ?
                    new[] { "Continue in background", "Cancel extraction" } : new[] { "Cancel extraction" };
                buttonIds = ContinueInBackground ? new[] { ExtractionBackgroundId, 2 } : new[] { 2 };
            }
            else if (alert && (PasswordPrompt || CustomExtractionDialog))
            {
                // One secure field, no confirmation field, and the dialog
                // manager's OK and Cancel buttons, whose text is read
                // without the access-key marker.
                if (classes.Contains("DirectUIHWND") || !classes.Contains("Static") ||
                    (PasswordPrompt && passwordFields.Count != 1) ||
                    (ExtractionOptions && (!classes.Contains("ComboBox") || !classes.Contains("Edit"))) ||
                    (ExtractionConflicts && (!classes.Contains("ComboBox") || !classes.Contains("SysListView32"))) ||
                    acceptButtons.Count != 1 || cancelButtons.Count != 1)
                    throw new InvalidOperationException("The owned dialog's controls are not ready or verified: " +
                        String.Join(",", classes) + "; secure fields " + passwordFields.Count);
                buttonLabels = new string[] {
                    ControlText(acceptButtons[0]).Replace("&", ""),
                    ControlText(cancelButtons[0]).Replace("&", "")
                };
                if (String.Join("\n", buttonLabels) != String.Join("\n", AlertLabels))
                    throw new InvalidOperationException("The native dialog does not show " +
                        String.Join(", ", AlertLabels) + ": " + String.Join(", ", buttonLabels));
                buttonIds = new int[] { 1, 2 };
                passwordField = PasswordPrompt;
            }
            else if (alert)
            {
                // TaskDialog draws its buttons in a DirectUIHWND child.
                // Inspect every choice before allowing cancellation. The
                // Cancel request goes to the dialog by button ID, so no button
                // handle is needed.
                if (!classes.Contains("DirectUIHWND"))
                    throw new InvalidOperationException("The alert is not a TaskDialog: " + String.Join(",", classes));
                if (inspectAlertButtons)
                    AlertButtons(window, appProcessId, out buttonLabels, out buttonAutomationIds,
                        out buttonIds, out invokableChoice);
                taskDialog = true;
                cancelButtons.Clear();
                cancelButtons.Add(IntPtr.Zero);
            }
            else if (!classes.Contains("DirectUIHWND") ||
                !(classes.Contains("DUIViewWndClassName") || classes.Contains("SHELLDLL_DefView")) ||
                !classes.Contains("Edit") || acceptButtons.Count != 1 || cancelButtons.Count != 1)
                throw new InvalidOperationException("Common Item Dialog controls are not ready or verified: " + String.Join(",", classes));
            var sortedClasses = new List<string>(classes);
            sortedClasses.Sort(StringComparer.Ordinal);
            return new Dialog {
                Window = window, Owner = owner, CancelButton = cancelButtons[0],
                BackgroundButton = ContinueInBackground ? backgroundButtons[0] : IntPtr.Zero,
                AcceptButton = (alert && !passwordField && !CustomExtractionDialog) || ExtractionProgress ?
                    IntPtr.Zero : acceptButtons[0],
                ProcessId = processId, OwnerProcessId = WindowProcess(owner),
                ThreadId = threadId, ControlClasses = sortedClasses.ToArray(),
                TaskDialog = taskDialog, ButtonLabels = buttonLabels, ButtonIds = buttonIds,
                ButtonAutomationIds = buttonAutomationIds, InvokableChoice = invokableChoice,
                PasswordField = passwordField
            };
        }

        private static Rect Bounds(IntPtr window, bool screenCopy, bool alert)
        {
            if (IsIconic(window))
                throw new InvalidOperationException("The verified native dialog is minimized.");
            Rect bounds;
            if (screenCopy)
            {
                // Desktop pixels use the visible physical frame, omitting the
                // invisible resize borders included by GetWindowRect.
                if (GetFrameBounds(window, 9, out bounds, Marshal.SizeOf<Rect>()) != 0)
                    throw new InvalidOperationException("Could not read physical DWM window bounds.");
            }
            else if (!GetWindowRect(window, out bounds))
                throw new InvalidOperationException("Could not read full native window bounds.");
            // PrintWindow(flags=0) uses the entire GetWindowRect. The caller's
            // per-monitor-v2 DPI context keeps these coordinates in pixels too.
            if (bounds.Width < 240 || bounds.Height < (alert ? 100 : 180) || bounds.Width > 8192 ||
                bounds.Height > 8192 || (long)bounds.Width * bounds.Height > 32L * 1024 * 1024)
                throw new InvalidOperationException("Native dialog bounds are empty, too small or excessive.");
            int desktopX = GetSystemMetrics(76), desktopY = GetSystemMetrics(77);
            int desktopWidth = GetSystemMetrics(78), desktopHeight = GetSystemMetrics(79);
            if (screenCopy && (desktopWidth <= 0 || desktopHeight <= 0 || bounds.Left < desktopX ||
                bounds.Top < desktopY || bounds.Right > (long)desktopX + desktopWidth ||
                bounds.Bottom > (long)desktopY + desktopHeight))
                throw new InvalidOperationException("The full native dialog is not inside the interactive desktop.");
            return bounds;
        }

        private static string WindowIdentity(IntPtr window)
        {
            uint processId = WindowProcess(window);
            string identity = "HWND=" + HandleValue(window) + ", PID=" + processId +
                ", class=" + WindowClass(window);
            try
            {
                using (var process = Process.GetProcessById(checked((int)processId)))
                    identity += ", process=" + process.ProcessName + ", session=" + process.SessionId;
            }
            catch (Exception error)
            {
                identity += ", process-query=" + error.GetType().Name;
            }
            string title = WindowText(window).Replace('\r', ' ').Replace('\n', ' ');
            return identity + ", title=" + title.Substring(0, Math.Min(title.Length, 160));
        }

        private static string VisibilityFailure(IntPtr window, Rect bounds)
        {
            IntPtr foreground = GetForegroundWindow();
            if (foreground != window)
                return "Native dialog is not foreground; expected " + WindowIdentity(window) +
                    "; foreground " + WindowIdentity(foreground);
            if (IsIconic(window)) return "The verified native dialog is minimized.";
            // Check interior points, avoiding rounded DWM corners and shadows.
            foreach (int x in new int[] { bounds.Left + 32, bounds.Left + bounds.Width / 2, bounds.Right - 32 })
                foreach (int y in new int[] { bounds.Top + 16, bounds.Top + bounds.Height / 2, bounds.Bottom - 24 })
                {
                    IntPtr hit = WindowFromPoint(new NativePoint(x, y));
                    IntPtr root = GetAncestor(hit, 2);
                    if (root != window)
                        return "Native dialog is obscured at (" + x + "," + y + ") by " +
                            WindowIdentity(root) + "; hit " + WindowIdentity(hit);
                }
            return null;
        }

        private static bool Unobscured(IntPtr window, Rect bounds)
        {
            return VisibilityFailure(window, bounds) == null;
        }

        private static Dialog WaitForDialog(Process application, uint appProcessId, string title, bool alert,
            out Rect settledBounds, out bool screenCopy, out string screenCaptureUnavailableReason)
        {
            var deadline = Stopwatch.StartNew();
            Dialog previous = null;
            Rect previousBounds = new Rect();
            bool previousScreenCopy = false;
            int stableObservations = 0;
            string lastReason = "No visible dialog with the requested process, class and exact title.";
            while (deadline.ElapsedMilliseconds < 20000)
            {
                if (application.HasExited)
                    throw new InvalidOperationException("The application exited before its native dialog was captured.");
                var candidates = new List<IntPtr>();
                EnumWindows(delegate(IntPtr window, IntPtr ignored) {
                    if (IsWindowVisible(window) && WindowProcess(window) == appProcessId &&
                        WindowClass(window) == "#32770" &&
                        String.Equals(WindowText(window), title, StringComparison.Ordinal))
                        candidates.Add(window);
                    return true;
                }, IntPtr.Zero);
                if (candidates.Count > 1)
                    throw new InvalidOperationException("More than one native dialog matches the exact capture identity.");
                if (candidates.Count == 1)
                {
                    try
                    {
                        Dialog dialog = Inspect(candidates[0], appProcessId, title, alert);
                        if (IsIconic(dialog.Owner)) ShowWindowAsync(dialog.Owner, 9);
                        if (IsIconic(dialog.Window)) ShowWindowAsync(dialog.Window, 9);
                        if (GetForegroundWindow() != dialog.Window)
                        {
                            BringWindowToTop(dialog.Window);
                            SetForegroundWindow(dialog.Window);
                        }
                        Rect desktopBounds = Bounds(dialog.Window, true, alert);
                        string visibilityFailure = VisibilityFailure(dialog.Window, desktopBounds);
                        bool useScreenCopy = visibilityFailure == null;
                        Rect bounds = useScreenCopy ? desktopBounds : Bounds(dialog.Window, false, alert);
                        if (previous != null && previous.Window == dialog.Window &&
                            previous.Owner == dialog.Owner && previousBounds.Same(bounds) &&
                            previousScreenCopy == useScreenCopy)
                            stableObservations++;
                        else
                            stableObservations = 1;
                        previous = dialog;
                        previousBounds = bounds;
                        previousScreenCopy = useScreenCopy;
                        // Four successive observed frames, not a fixed readiness delay.
                        if (stableObservations >= 4)
                        {
                            settledBounds = bounds;
                            screenCopy = useScreenCopy;
                            screenCaptureUnavailableReason = visibilityFailure;
                            return dialog;
                        }
                    }
                    catch (InvalidOperationException error)
                    {
                        previous = null;
                        stableObservations = 0;
                        lastReason = error.Message;
                    }
                }
                else
                {
                    previous = null;
                    stableObservations = 0;
                }
                Thread.Sleep(100);
            }
            throw new TimeoutException("Native dialog did not become ready within 20 seconds. " + lastReason);
        }

        private static Dialog Revalidate(Dialog expected, uint appProcessId, string title, bool alert,
            bool inspectAlertButtons = true)
        {
            Dialog current = Inspect(expected.Window, appProcessId, title, alert, inspectAlertButtons);
            if (current.Owner != expected.Owner || current.CancelButton != expected.CancelButton ||
                current.AcceptButton != expected.AcceptButton || current.BackgroundButton != expected.BackgroundButton ||
                current.ThreadId != expected.ThreadId || current.ProcessId != expected.ProcessId)
                throw new InvalidOperationException("Native dialog handles or ownership changed during capture.");
            return current;
        }

        private static void SetOpenFileName(Dialog dialog, string path)
        {
            if (dialog.AcceptButton == IntPtr.Zero)
                throw new InvalidOperationException("The owned picker has no native accept button.");
            var accept = AutomationElement.FromHandle(dialog.AcceptButton).Current;
            if (accept.ControlType != ControlType.Button || accept.ProcessId != dialog.ProcessId ||
                accept.IsOffscreen || !String.Equals(accept.Name.Replace("&", ""), "Open", StringComparison.Ordinal))
                throw new InvalidOperationException("The native picker does not expose its Open button.");

            var fileNameFields = new List<ValuePattern>();
            var availableFields = new List<string>();
            var root = AutomationElement.FromHandle(dialog.Window);
            var editFields = root.FindAll(TreeScope.Descendants,
                new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.Edit));
            foreach (AutomationElement field in editFields)
            {
                var info = field.Current;
                if (info.ProcessId != dialog.ProcessId || !info.IsEnabled || info.IsOffscreen)
                    continue;
                var parent = TreeWalker.RawViewWalker.GetParent(field);
                availableFields.Add(info.AutomationId + "|" + info.Name);
                bool fileName = info.AutomationId == "1148" || info.Name == "File name:" ||
                    info.Name == "File name" || (parent != null && parent.Current.AutomationId == "1148");
                object value;
                if (fileName && field.TryGetCurrentPattern(ValuePattern.Pattern, out value))
                {
                    var pattern = (ValuePattern)value;
                    if (!pattern.Current.IsReadOnly) fileNameFields.Add(pattern);
                }
            }
            if (fileNameFields.Count != 1)
                throw new InvalidOperationException("The owned picker does not have a unique writable File name field: " +
                    String.Join(", ", availableFields));
            var fileNameField = fileNameFields[0];
            fileNameField.SetValue(path);
            if (!String.Equals(fileNameField.Current.Value, path, StringComparison.Ordinal))
                throw new InvalidOperationException("The native File name field did not retain the fixture path.");
        }

        private static void VerifyExtractionEdits(Dialog dialog, uint appProcessId, string title)
        {
            const int Placement = 104, Name = 105, Note = 112;
            IntPtr placement = ExtractionControl(dialog, appProcessId, Placement, "ComboBox");
            IntPtr name = ExtractionControl(dialog, appProcessId, Name, "Edit");
            IntPtr note = ExtractionControl(dialog, appProcessId, Note, "Static");
            string originalName = ControlText(name);
            if (IsWindowEnabled(dialog.Owner) || IsWindowEnabled(name) || !IsWindowEnabled(dialog.AcceptButton))
                throw new InvalidOperationException("Existing-folder placement should allow Continue with the name disabled.");

            SelectExtractionCombo(dialog, placement, Placement, 1);
            AwaitExtractionControl(dialog, appProcessId, title, () => IsWindowEnabled(name));
            SetExtractionName(name, ".");
            AwaitExtractionControl(dialog, appProcessId, title, () => !IsWindowEnabled(dialog.AcceptButton) &&
                ControlText(note).StartsWith("Enter one folder name", StringComparison.Ordinal));
            SetExtractionName(name, "New Projects");
            AwaitExtractionControl(dialog, appProcessId, title, () => IsWindowEnabled(dialog.AcceptButton) &&
                ControlText(name) == "New Projects");
            SetExtractionName(name, originalName);
            AwaitExtractionControl(dialog, appProcessId, title, () => IsWindowEnabled(dialog.AcceptButton) &&
                ControlText(name) == originalName);
            SelectExtractionCombo(dialog, placement, Placement, 0);
            AwaitExtractionControl(dialog, appProcessId, title, () => !IsWindowEnabled(name) &&
                IsWindowEnabled(dialog.AcceptButton));

            IntPtr toggle = ExtractionControl(dialog, appProcessId, 113, "Button");
            IntPtr limits = GetDlgItem(dialog.Window, 114);
            if (limits == IntPtr.Zero || WindowProcess(limits) != appProcessId ||
                GetAncestor(limits, 2) != dialog.Window || WindowClass(limits) != "Static" || IsWindowVisible(limits))
                throw new InvalidOperationException("The extraction limits did not start collapsed.");
            Rect collapsed;
            if (!GetWindowRect(dialog.Window, out collapsed) || !PostMessageW(toggle, 0x00F5, UIntPtr.Zero, IntPtr.Zero))
                throw new InvalidOperationException("Could not expand the owned extraction limits.");
            AwaitExtractionControl(dialog, appProcessId, title, () => {
                Rect expanded, limitsBounds, buttonBounds;
                return IsWindowVisible(limits) && GetWindowRect(dialog.Window, out expanded) &&
                    expanded.Height > collapsed.Height && GetWindowRect(limits, out limitsBounds) &&
                    GetWindowRect(dialog.AcceptButton, out buttonBounds) && limitsBounds.Bottom <= buttonBounds.Top;
            });
            if (!PostMessageW(toggle, 0x00F5, UIntPtr.Zero, IntPtr.Zero))
                throw new InvalidOperationException("Could not collapse the owned extraction limits.");
            AwaitExtractionControl(dialog, appProcessId, title, () => {
                Rect restored;
                return !IsWindowVisible(limits) && GetWindowRect(dialog.Window, out restored) &&
                    restored.Same(collapsed);
            });
        }

        private static void VerifyConflictChoice(Dialog dialog, uint pid, string title)
        {
            const int Summary = 102, List = 104, Choice = 106;
            ExtractionControl(dialog, pid, List, "SysListView32");
            IntPtr choice = ExtractionControl(dialog, pid, Choice, "ComboBox");
            IntPtr summary = ExtractionControl(dialog, pid, Summary, "Static");
            if (IsWindowEnabled(dialog.Owner) || IsWindowEnabled(dialog.AcceptButton) ||
                !IsWindowEnabled(choice) ||
                ControlText(choice) != "Choose an action" ||
                !ControlText(summary).EndsWith("0 of 2 chosen", StringComparison.Ordinal))
                throw new InvalidOperationException("The modal conflict review must start at zero choices.");
            SelectExtractionCombo(dialog, choice, Choice, 3, "Keep both");
            AwaitExtractionControl(dialog, pid, title, () => {
                UIntPtr count;
                // The selected row may no longer present the unresolved
                // placeholder, which would mask a decision still in effect.
                return ControlText(summary).EndsWith("1 of 2 chosen", StringComparison.Ordinal) &&
                    ControlText(choice) == "Keep both" && !IsWindowEnabled(dialog.AcceptButton) &&
                    SendMessageTimeoutW(choice, 0x0146, UIntPtr.Zero, IntPtr.Zero,
                        2, 2000, out count) != IntPtr.Zero && count.ToUInt64() == 4;
            });
        }

        private static void VerifyNewNames(Dialog dialog, uint pid)
        {
            const int Summary = 102, List = 104, Choice = 106;
            ExtractionControl(dialog, pid, List, "SysListView32");
            IntPtr choice = ExtractionControl(dialog, pid, Choice, "ComboBox");
            string summary = ControlText(ExtractionControl(dialog, pid, Summary, "Static"));
            var chosen = System.Text.RegularExpressions.Regex.Match(summary, "([0-9]+) of ([0-9]+) chosen$");
            if (IsWindowEnabled(dialog.Owner) || !IsWindowEnabled(dialog.AcceptButton) ||
                !IsWindowEnabled(choice) || ControlText(choice) != "Use new name" ||
                !chosen.Success || chosen.Groups[1].Value != chosen.Groups[2].Value)
                throw new InvalidOperationException("The review of new names must start with each one chosen.");
        }

        private static IntPtr ExtractionControl(Dialog dialog, uint pid, int id, string expectedClass)
        {
            IntPtr control = GetDlgItem(dialog.Window, id);
            if (control == IntPtr.Zero || WindowProcess(control) != pid ||
                GetAncestor(control, 2) != dialog.Window || WindowClass(control) != expectedClass ||
                !IsWindowVisible(control))
                throw new InvalidOperationException("Missing owned extraction control " + id);
            return control;
        }

        private static void SelectExtractionCombo(Dialog dialog, IntPtr combo, int id, int index, string expectedChoice = null)
        {
            // CB_SETCURSEL does not notify the parent. Send the same selection
            // notification the native list sends after changing its value.
            UIntPtr result;
            if (SendMessageTimeoutW(combo, 0x014E, new UIntPtr((uint)index), IntPtr.Zero,
                    2, 2000, out result) == IntPtr.Zero || result.ToUInt64() != (uint)index ||
                (expectedChoice != null && ControlText(combo) != expectedChoice) ||
                !PostMessageW(dialog.Window, 0x0111, new UIntPtr((uint)id | (1u << 16)), combo))
                throw new InvalidOperationException("Could not change the expected native extraction choice.");
        }

        private static void SetExtractionName(IntPtr edit, string name)
        {
            UIntPtr result;
            if (SendMessageTextTimeoutW(edit, 0x000C, UIntPtr.Zero, name, 2, 2000, out result) == IntPtr.Zero ||
                result == UIntPtr.Zero)
                throw new InvalidOperationException("Could not enter the native extraction folder name.");
        }

        private static string ControlText(IntPtr control)
        {
            var value = new StringBuilder(4097);
            UIntPtr result;
            if (ReadMessageTextTimeoutW(control, 0x000D, new UIntPtr((uint)value.Capacity),
                    value, 2, 2000, out result) == IntPtr.Zero)
                throw new InvalidOperationException("Could not read the owned control text.");
            return value.ToString();
        }

        private static void AwaitExtractionControl(Dialog dialog, uint pid, string title, Func<bool> ready)
        {
            var waiting = Stopwatch.StartNew();
            while (waiting.ElapsedMilliseconds < 5000)
            {
                Revalidate(dialog, pid, title, true);
                if (ready()) return;
                Thread.Sleep(30);
            }
            throw new TimeoutException("The native extraction form did not reflect the shared draft validation.");
        }

        public static DialogCaptureResult Capture(uint appProcessId, string title, string output, bool alert,
            string[] alertLabels, bool waitForExpiry, bool openPanel, string openPath, string actionLabel,
            bool passwordPrompt, bool extractionOptions, bool extractionConflicts, bool extractionProgress,
            bool continueInBackground, string extractionReport, bool turnOnDirectMode, bool newNames, ulong expectedWindow, ulong expectedOwner)
        {
            if (waitForExpiry && !alert)
                throw new ArgumentException("Expiry observation requires a native alert.");
            if (passwordPrompt && (!alert || waitForExpiry || !String.IsNullOrEmpty(openPath) ||
                !String.IsNullOrEmpty(actionLabel)))
                throw new ArgumentException("The password prompt is only observed and canceled.");
            PasswordPrompt = passwordPrompt;
            ExtractionOptions = extractionOptions;
            ExtractionConflicts = extractionConflicts;
            NewNames = newNames;
            ExtractionProgress = extractionProgress;
            ExtractionReport = String.IsNullOrEmpty(extractionReport) ? null : extractionReport;
            ActionLabel = actionLabel;
            TurnOnDirectMode = turnOnDirectMode;
            ContinueInBackground = continueInBackground;
            ExpectedWindow = expectedWindow;
            ExpectedOwner = expectedOwner;
            AlertLabels = alertLabels;
            AlertIds = new int[alertLabels.Length];
            for (int index = 0; index + 1 < alertLabels.Length; index++)
                AlertIds[index] = 100 + index;
            AlertIds[alertLabels.Length - 1] = 2;
            if (!Environment.UserInteractive)
                throw new InvalidOperationException("An interactive Windows desktop is required.");
            IntPtr previousDpi = SetThreadDpiAwarenessContext(new IntPtr(-4));
            if (previousDpi == IntPtr.Zero)
                throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not enable per-monitor-v2 DPI coordinates.");
            try
            {
                using (Process application = Process.GetProcessById(checked((int)appProcessId)))
                using (Process helper = Process.GetCurrentProcess())
                {
                    if (application.SessionId != helper.SessionId)
                        throw new InvalidOperationException("The application is not in the helper's interactive session.");
                    Rect bounds;
                    bool screenCopy;
                    string screenCaptureUnavailableReason;
                    Dialog dialog = WaitForDialog(application, appProcessId, title, alert, out bounds,
                        out screenCopy, out screenCaptureUnavailableReason);
                    if (ExtractionOptions)
                        VerifyExtractionEdits(dialog, appProcessId, title);
                    if (NewNames)
                        VerifyNewNames(dialog, appProcessId);
                    else if (ExtractionConflicts)
                        VerifyConflictChoice(dialog, appProcessId, title);
                    Console.Error.WriteLine("Native capture stage: stable dialog; mode=" +
                        (screenCopy ? "desktop-copy" : "window-render") + "; HWND=" + HandleValue(dialog.Window));
                    Revalidate(dialog, appProcessId, title, alert);
                    if (DwmFlush() != 0 || !Bounds(dialog.Window, screenCopy, alert).Same(bounds) ||
                        (screenCopy && !Unobscured(dialog.Window, bounds)))
                        throw new InvalidOperationException("Native dialog did not remain settled for capture.");
                    uint dpi = GetDpiForWindow(dialog.Window);
                    if (dpi == 0) throw new InvalidOperationException("Native dialog DPI is unavailable.");
                    IntPtr startingForeground = waitForExpiry ? GetForegroundWindow() : IntPtr.Zero;
                    uint startingForegroundProcess = startingForeground == IntPtr.Zero ? 0 : WindowProcess(startingForeground);
                    bool dialogWasForeground = screenCopy || startingForeground == dialog.Window;
                    bool ownerDisabled = (waitForExpiry || ExtractionConflicts || ExtractionProgress) && !IsWindowEnabled(dialog.Owner);
                    if (waitForExpiry && !ownerDisabled)
                        throw new InvalidOperationException("The native Save review did not disable its archive owner.");
                    using (var bitmap = new Bitmap(bounds.Width, bounds.Height, PixelFormat.Format24bppRgb))
                    {
                        using (Graphics graphics = Graphics.FromImage(bitmap))
                        {
                            if (screenCopy)
                            {
                                Console.Error.WriteLine("Native capture stage: CopyFromScreen");
                                graphics.CopyFromScreen(bounds.Left, bounds.Top, 0, 0,
                                    new Size(bounds.Width, bounds.Height),
                                    CopyPixelOperation.SourceCopy);
                            }
                            else
                            {
                                IntPtr deviceContext = graphics.GetHdc();
                                if (deviceContext == IntPtr.Zero)
                                    throw new InvalidOperationException("Native window capture has no destination DC.");
                                try
                                {
                                    // Documented flags=0 requests the full HWND,
                                    // including native chrome. Its owning process
                                    // renders the actual window through WM_PRINT.
                                    // The parent enforces the 35-second deadline
                                    // because PrintWindow is synchronous.
                                    Console.Error.WriteLine("Native capture stage: PrintWindow flags=0");
                                    if (!PrintWindow(dialog.Window, deviceContext, 0))
                                        throw new InvalidOperationException("PrintWindow did not render the verified native dialog.");
                                }
                                finally { graphics.ReleaseHdc(deviceContext); }
                            }
                        }
                        Console.Error.WriteLine("Native capture stage: pixels returned");
                        // The expiring Save review's buttons were verified before drawing.
                        // Its UIA server can disconnect during another round trip even
                        // while the captured HWND is still available for identity checks.
                        Revalidate(dialog, appProcessId, title, alert, inspectAlertButtons: !waitForExpiry);
                        if (!Bounds(dialog.Window, screenCopy, alert).Same(bounds) ||
                            (screenCopy && !Unobscured(dialog.Window, bounds)))
                            throw new InvalidOperationException("Native dialog bounds or required desktop visibility changed during capture.");
                        var colors = new HashSet<int>();
                        for (int y = 0; y < bounds.Height; y += Math.Max(1, bounds.Height / 48))
                            for (int x = 0; x < bounds.Width; x += Math.Max(1, bounds.Width / 64))
                                colors.Add(bitmap.GetPixel(x, y).ToArgb());
                        if (colors.Count < 8)
                            throw new InvalidOperationException("Native window capture has insufficient pixel variation for a real dialog.");
                        // CreateNew refuses every existing leaf, including links. It
                        // cannot overwrite a competitor between preflight and save.
                        using (var destination = new FileStream(output, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                        {
                            bitmap.Save(destination, ImageFormat.Png);
                            destination.Flush(true);
                        }
                    }

                    if (application.HasExited)
                        throw new InvalidOperationException("The application exited during native window capture.");
                    // TaskDialog buttons use the documented TDM_CLICK_BUTTON.
                    // Other dialogs use WM_COMMAND with the verified control ID.
                    // Neither sends global input or targets another window.
                    string completion = NewNames ? "Use new name (verified native selection)" :
                        ExtractionConflicts ? "Keep both (verified native selection)" :
                        "observed application dismissal";
                    if (!waitForExpiry && !ExtractionConflicts)
                    {
                        dialog = Revalidate(dialog, appProcessId, title, alert);
                        bool acceptOpen = !String.IsNullOrEmpty(openPath);
                        uint message = dialog.TaskDialog ? 0x0400u + 102u : 0x0111u;
                        bool accept = acceptOpen || ExtractionOptions;
                        uint buttonId = ContinueInBackground ? (uint)ExtractionBackgroundId : accept ? 1u : 2u;
                        if (!String.IsNullOrEmpty(actionLabel))
                        {
                            int index = Array.IndexOf(dialog.ButtonLabels, actionLabel);
                            if (!dialog.TaskDialog || index < 0 || index >= dialog.ButtonIds.Length - 1)
                                throw new InvalidOperationException("The owned TaskDialog has no verified requested action.");
                            buttonId = (uint)dialog.ButtonIds[index];
                        }
                        IntPtr nativeButton = dialog.TaskDialog ? IntPtr.Zero :
                            ContinueInBackground ? dialog.BackgroundButton :
                            accept ? dialog.AcceptButton : dialog.CancelButton;
                        if (acceptOpen)
                        {
                            SetOpenFileName(dialog, openPath);
                            Revalidate(dialog, appProcessId, title, alert);
                            if (!IsWindowEnabled(dialog.AcceptButton))
                                throw new InvalidOperationException("Open is unavailable after entering the fixture path.");
                        }
                        completion = !String.IsNullOrEmpty(actionLabel) ? "TaskDialog " + actionLabel :
                            ExtractionOptions ? "WM_COMMAND/IDOK (verified native Continue button)" :
                            ContinueInBackground ? "WM_COMMAND/107 (verified native Continue in background button)" :
                            ExtractionProgress ? "WM_COMMAND/IDCANCEL (verified native Cancel extraction button)" :
                            acceptOpen ? "IFileOpenDialog Open" :
                            dialog.TaskDialog ? "TDM_CLICK_BUTTON (verified " + dialog.ButtonLabels[dialog.ButtonLabels.Length - 1] + " button 2)" :
                            "WM_COMMAND/IDCANCEL (verified native Cancel button)";
                        if (dialog.InvokableChoice != null)
                        {
                            completion = "UI Automation Invoke (verified " + Choice() + " button)";
                            Console.Error.WriteLine("Native capture stage: " + completion);
                            dialog.InvokableChoice.Invoke();
                        }
                        else
                        {
                            Console.Error.WriteLine("Native capture stage: " + completion);
                            if (!PostMessageW(dialog.Window, message, new UIntPtr(buttonId), nativeButton))
                                throw new Win32Exception(Marshal.GetLastWin32Error(), "Could not invoke the verified native dialog control.");
                        }
                    }
                    // The Save review can expire as soon as the verified frame is
                    // captured. Observe HWND closure without querying its UIA provider again.
                    var closing = Stopwatch.StartNew();
                    int waitMilliseconds = waitForExpiry ? 22000 : 5000;
                    while (!ExtractionConflicts && IsWindow(dialog.Window) && closing.ElapsedMilliseconds < waitMilliseconds)
                    {
                        uint processId = WindowProcess(dialog.Window);
                        if (processId == 0 && !IsWindow(dialog.Window))
                            break;
                        if (processId != appProcessId)
                            throw new InvalidOperationException("Dialog handle was reassigned before closure was observed.");
                        Thread.Sleep(50);
                    }
                    if (!ExtractionConflicts && IsWindow(dialog.Window))
                        throw new TimeoutException("Closure of the verified native dialog was not observed.");
                    if (ExtractionConflicts)
                        Revalidate(dialog, appProcessId, title, alert);
                    if (application.HasExited || !IsWindow(dialog.Owner) ||
                        WindowProcess(dialog.Owner) != appProcessId)
                        throw new InvalidOperationException("The owner application did not remain open after dialog closure.");
                    Console.Error.WriteLine(ExtractionConflicts ? "Native capture stage: verified dialog remains open" :
                        "Native capture stage: dialog closure observed");
                    bool ownerEnabled = false, ownerForeground = false, foreignForegroundUnchanged = false;
                    if (waitForExpiry || ContinueInBackground)
                    {
                        var ownerReady = Stopwatch.StartNew();
                        while (ownerReady.ElapsedMilliseconds < 5000)
                        {
                            if (!IsWindow(dialog.Owner) || WindowProcess(dialog.Owner) != appProcessId)
                                throw new InvalidOperationException("The archive window changed after its dialog closed.");
                            ownerEnabled = IsWindowEnabled(dialog.Owner);
                            IntPtr foreground = GetForegroundWindow();
                            ownerForeground = foreground == dialog.Owner;
                            uint foregroundProcess = foreground == IntPtr.Zero ? 0 : WindowProcess(foreground);
                            foreignForegroundUnchanged = startingForegroundProcess != 0 &&
                                startingForegroundProcess != appProcessId && startingForeground == foreground &&
                                startingForegroundProcess == foregroundProcess;
                            if (ownerEnabled && (ContinueInBackground || ownerForeground ||
                                (!dialogWasForeground && foreignForegroundUnchanged)))
                                break;
                            Thread.Sleep(50);
                        }
                        if (!ownerEnabled || !(ContinueInBackground || ownerForeground ||
                            (!dialogWasForeground && foreignForegroundUnchanged)))
                            throw new InvalidOperationException("The archive window did not recover after the dialog closed.");
                    }
                    return new DialogCaptureResult {
                        WindowId = HandleValue(dialog.Window), ProcessId = dialog.ProcessId,
                        ParentWindowId = HandleValue(dialog.Owner), ParentProcessId = dialog.OwnerProcessId,
                        Title = title, X = bounds.Left, Y = bounds.Top,
                        Width = bounds.Width, Height = bounds.Height, Dpi = dpi,
                        ControlClasses = dialog.ControlClasses, ScreenCopy = screenCopy,
                        ScreenCaptureUnavailableReason = screenCaptureUnavailableReason,
                        DialogBackend = dialog.TaskDialog ? "TaskDialogIndirect" :
                            dialog.PasswordField || CustomExtractionDialog ? "DialogBoxIndirectParamW" :
                            openPanel ? "IFileOpenDialog" : "IFileSaveDialog",
                        SelectedFixture = String.IsNullOrEmpty(openPath) ? null : Path.GetFileName(openPath),
                        ButtonLabels = dialog.ButtonLabels, ButtonIds = dialog.ButtonIds,
                        ButtonAutomationIds = dialog.ButtonAutomationIds,
                        ExtractionReportHeading = ExtractionReport,
                        DirectModeHeading = TurnOnDirectMode && dialog.InvokableChoice != null ? DirectModeQuestion : null,
                        PasswordFieldVerified = dialog.PasswordField,
                        OwnerDisabledDuringReview = ownerDisabled,
                        OwnerEnabledAfterClose = ownerEnabled,
                        OwnerForegroundAfterClose = ownerForeground,
                        DialogWasForeground = dialogWasForeground,
                        ForeignForegroundUnchanged = foreignForegroundUnchanged,
                        Cancellation = completion
                    };
                }
            }
            finally { SetThreadDpiAwarenessContext(previousDpi); }
        }
    }
}
'@
    $ReportHeading = switch ($ExtractionReport) {
        'complete' { 'Extraction complete' }
        'unread' { 'Some files were not extracted' }
        default { '' }
    }
    [Console]::Error.WriteLine('Native capture stage: compiling helper')
    Add-Type -TypeDefinition $CaptureSource -ReferencedAssemblies $CompilationReferences
    [Console]::Error.WriteLine('Native capture stage: helper compiled')
    $Captured = [ArcForge.Capture.WindowsNativeDialog]::Capture($AppProcessId, $Title, $CapturePath,
        ($Kind -eq 'message-box' -or $ExtractionOptions -or $ExtractionConflicts -or $ExtractionProgress), $AlertLabels, [bool]$WaitForExpiry,
        $Kind -eq 'open-panel', $OpenPath, $ActionLabel, [bool]$PasswordPrompt, [bool]$ExtractionOptions, [bool]$ExtractionConflicts,
        [bool]$ExtractionProgress, [bool]$ContinueInBackground, $ReportHeading, [bool]$TurnOnDirectMode, [bool]$NewNames, $ExpectedWindow, $ExpectedOwner)
    $Evidence = [ordered]@{
        status = 'captured'
        os = 'windows'
        capture_kind = 'native-window'
        capture_mode = if ($Captured.ScreenCopy) { 'desktop-copy' } else { 'window-render' }
        capture_api = if ($Captured.ScreenCopy) { 'System.Drawing.Graphics.CopyFromScreen (SRCCOPY)' } else { 'PrintWindow (flags=0; full native HWND via WM_PRINT)' }
        bounds_api = if ($Captured.ScreenCopy) { 'DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)' } else { 'GetWindowRect' }
        pixel_source = if ($Captured.ScreenCopy) { 'interactive desktop' } else { 'native HWND rendered by its owning process' }
        foreground_check = if ($Captured.ScreenCopy) { 'verified' } else { 'not-applicable' }
        occlusion_check = if ($Captured.ScreenCopy) { 'verified-nine-points' } else { 'not-applicable' }
        screen_capture_unavailable_reason = $Captured.ScreenCaptureUnavailableReason
        print_window_flags = if ($Captured.ScreenCopy) { $null } else { 0 }
        native_window_chrome = $true
        native_controls_verified = $true
        window_role = if ($PasswordPrompt) { 'password-prompt' } elseif ($Kind -eq 'message-box') { 'alert' } else { $Kind }
        selected_fixture = $Captured.SelectedFixture
        dialog_backend = $Captured.DialogBackend
        button_labels = $Captured.ButtonLabels
        button_ids = $Captured.ButtonIds
        button_automation_ids = $Captured.ButtonAutomationIds
        extraction_report_heading = $Captured.ExtractionReportHeading
        direct_mode_heading = $Captured.DirectModeHeading
        button_inspection = if ($PasswordPrompt -or $ExtractionOptions -or $ExtractionConflicts -or $ExtractionProgress) { 'GetDlgCtrlID and GetWindowTextW of the dialog buttons' } elseif ($Kind -eq 'message-box') { 'UI Automation (Name, AutomationId, BoundingRectangle)' } else { $null }
        password_field_verified = $Captured.PasswordFieldVerified
        extraction_draft_validation = [bool]$ExtractionOptions
        window_id = $Captured.WindowId
        process_id = $Captured.ProcessId
        parent_window_id = $Captured.ParentWindowId
        parent_process_id = $Captured.ParentProcessId
        app_process_id = $AppProcessId
        ownership_verified = $true
        title = $Captured.Title
        window_class = '#32770'
        pixel_dimensions = @($Captured.Width, $Captured.Height)
        bounds = [ordered]@{ x = $Captured.X; y = $Captured.Y; width = $Captured.Width; height = $Captured.Height }
        dpi_awareness = 'per-monitor-v2'
        dpi = $Captured.Dpi
        native_control_classes = $Captured.ControlClasses
        cancellation = if ($ExtractionConflicts -or $ContinueInBackground) { $null } else { [ordered]@{ method = $Captured.Cancellation; window_closed = $true } }
        background = if ($ContinueInBackground) { [ordered]@{ method = $Captured.Cancellation; window_closed = $true } } else { $null }
        conflict_choice = if ($ExtractionConflicts) { $Captured.Cancellation } else { $null }
        owner_disabled_during_review = $Captured.OwnerDisabledDuringReview
        owner_enabled_after_close = $Captured.OwnerEnabledAfterClose
        owner_foreground_after_close = $Captured.OwnerForegroundAfterClose
        dialog_was_foreground = $Captured.DialogWasForeground
        foreign_foreground_unchanged = $Captured.ForeignForegroundUnchanged
    }
    [Console]::Error.WriteLine('Native capture stage: complete')
    [Console]::Out.WriteLine(($Evidence | ConvertTo-Json -Depth 6 -Compress))
    exit 0
} catch {
    [Console]::Error.WriteLine(('Native Windows dialog capture failed: ' + $_.Exception.GetBaseException().Message))
    exit 1
}
