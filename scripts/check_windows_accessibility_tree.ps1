# Audit what UI Automation clients, such as Narrator, reach in ArcForge (#41).
# The replay moves between scenes with keyboard input only. In each scene it
# records every element of the window's control view: its control type,
# name, patterns, keyboard focusability and enabled state. Interactive
# elements without a name or without an action pattern are findings; the
# audit reports them and does not stop on them.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)

. "$PSScriptRoot/windows_desktop_input.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive) {
    throw 'The accessibility audit requires a disposable interactive GitHub-hosted Windows desktop.'
}
$Application = [IO.Path]::GetFullPath($Application)
$null = New-Item -ItemType Directory -Path $Output
$work = (New-Item -ItemType Directory -Path (Join-Path $Output 'files')).FullName
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$env:ARCFORGE_PORTABLE_HOME = $settings
[IO.File]::WriteAllText((Join-Path $settings 'settings.json'),
    '{"appearance":"light","window":{"width":1040,"height":680}}')

$uia = @(
    [System.Windows.Automation.AutomationElement].Assembly.Location,
    [System.Windows.Automation.AutomationElementIdentifiers].Assembly.Location,
    [System.Windows.Rect].Assembly.Location
)
$uiaNames = @($uia | ForEach-Object { [IO.Path]::GetFileName($_) })
$uiaReferences = @(Get-ChildItem -LiteralPath (Join-Path $PSHOME 'ref') -Filter '*.dll' |
    Where-Object { $uiaNames -notcontains $_.Name } | ForEach-Object FullName) + $uia
Add-Type -ReferencedAssemblies @($uiaReferences | Sort-Object -Unique) -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows.Automation;

public static class ArcForgeTreeAudit
{
    static readonly (AutomationProperty Property, string Name)[] Patterns = {
        (AutomationElement.IsInvokePatternAvailableProperty, "Invoke"),
        (AutomationElement.IsTogglePatternAvailableProperty, "Toggle"),
        (AutomationElement.IsSelectionItemPatternAvailableProperty, "SelectionItem"),
        (AutomationElement.IsSelectionPatternAvailableProperty, "Selection"),
        (AutomationElement.IsExpandCollapsePatternAvailableProperty, "ExpandCollapse"),
        (AutomationElement.IsValuePatternAvailableProperty, "Value"),
        (AutomationElement.IsTextPatternAvailableProperty, "Text"),
        (AutomationElement.IsRangeValuePatternAvailableProperty, "RangeValue"),
        (AutomationElement.IsScrollPatternAvailableProperty, "Scroll"),
        (AutomationElement.IsScrollItemPatternAvailableProperty, "ScrollItem"),
        (AutomationElement.IsGridPatternAvailableProperty, "Grid"),
        (AutomationElement.IsGridItemPatternAvailableProperty, "GridItem"),
        (AutomationElement.IsTablePatternAvailableProperty, "Table"),
        (AutomationElement.IsTableItemPatternAvailableProperty, "TableItem"),
        (AutomationElement.IsWindowPatternAvailableProperty, "Window"),
    };

    // Control types an assistive technology user operates, and the patterns
    // that give each one an action.
    static readonly Dictionary<string, string[]> Actions = new Dictionary<string, string[]> {
        { "Button", new[] { "Invoke", "Toggle", "ExpandCollapse" } },
        { "SplitButton", new[] { "Invoke", "ExpandCollapse" } },
        { "CheckBox", new[] { "Toggle" } },
        { "RadioButton", new[] { "SelectionItem", "Toggle" } },
        { "ComboBox", new[] { "ExpandCollapse", "Value", "Selection" } },
        { "Edit", new[] { "Value", "Text" } },
        { "Hyperlink", new[] { "Invoke" } },
        { "ListItem", new[] { "SelectionItem", "Invoke", "Toggle" } },
        { "DataItem", new[] { "SelectionItem", "Invoke", "Toggle" } },
        { "TreeItem", new[] { "SelectionItem", "ExpandCollapse", "Invoke", "Toggle" } },
        { "TabItem", new[] { "SelectionItem", "Invoke", "Toggle" } },
        { "MenuItem", new[] { "Invoke", "ExpandCollapse", "Toggle" } },
        { "Slider", new[] { "RangeValue", "Value" } },
        { "Spinner", new[] { "RangeValue", "Value" } },
    };

    static object Cached(AutomationElement element, AutomationProperty property)
    {
        object value = element.GetCachedPropertyValue(property, true);
        return value == AutomationElement.NotSupported ? null : value;
    }

    public static List<Dictionary<string, object>> Walk(IntPtr window, int limit)
    {
        var cache = new CacheRequest { TreeScope = TreeScope.Element | TreeScope.Descendants,
            TreeFilter = Automation.ControlViewCondition, AutomationElementMode = AutomationElementMode.None };
        foreach (var property in new[] {
            AutomationElement.NameProperty, AutomationElement.ControlTypeProperty, AutomationElement.AutomationIdProperty,
            AutomationElement.ClassNameProperty, AutomationElement.FrameworkIdProperty,
            AutomationElement.IsKeyboardFocusableProperty, AutomationElement.IsEnabledProperty,
            AutomationElement.IsOffscreenProperty, AutomationElement.HasKeyboardFocusProperty,
            AutomationElement.BoundingRectangleProperty, AutomationElement.HelpTextProperty,
            AutomationElement.AcceleratorKeyProperty, AutomationElement.AccessKeyProperty,
            ValuePattern.ValueProperty, ValuePattern.IsReadOnlyProperty, TogglePattern.ToggleStateProperty,
            SelectionItemPattern.IsSelectedProperty, ExpandCollapsePattern.ExpandCollapseStateProperty })
            cache.Add(property);
        foreach (var pattern in Patterns) cache.Add(pattern.Property);
        AutomationElement root;
        using (cache.Activate()) root = AutomationElement.FromHandle(window);
        var rows = new List<Dictionary<string, object>>();
        var stack = new Stack<(AutomationElement Element, int Depth, string Path)>();
        stack.Push((root, 0, ""));
        while (stack.Count > 0 && rows.Count < limit)
        {
            var (element, depth, path) = stack.Pop();
            var row = Describe(element, depth, path);
            rows.Add(row);
            var children = element.CachedChildren;
            string childPath = path.Length == 0 ? Label(row) : path + " > " + Label(row);
            for (int i = children.Count - 1; i >= 0; i--) stack.Push((children[i], depth + 1, childPath));
        }
        return rows;
    }

    static string Label(Dictionary<string, object> row)
    {
        string name = (string)row["name"];
        return (string)row["control_type"] + (string.IsNullOrEmpty(name) ? "" : " “" + name + "”");
    }

    static Dictionary<string, object> Describe(AutomationElement element, int depth, string path)
    {
        var type = (ControlType)Cached(element, AutomationElement.ControlTypeProperty);
        string controlType = type == null ? "Unknown" : type.ProgrammaticName.Replace("ControlType.", "");
        var patterns = Patterns.Where(p => Cached(element, p.Property) is bool available && available).Select(p => p.Name).ToArray();
        var rect = Cached(element, AutomationElement.BoundingRectangleProperty);
        var bounds = rect is System.Windows.Rect r && !r.IsEmpty
            ? new[] { (int)r.X, (int)r.Y, (int)r.Width, (int)r.Height } : null;
        string name = (string)Cached(element, AutomationElement.NameProperty) ?? "";
        bool enabled = Cached(element, AutomationElement.IsEnabledProperty) as bool? ?? false;
        bool offscreen = Cached(element, AutomationElement.IsOffscreenProperty) as bool? ?? false;
        bool focusable = Cached(element, AutomationElement.IsKeyboardFocusableProperty) as bool? ?? false;
        // egui labels accept clicks, so AccessKit gives static text an
        // Invoke pattern. Text is counted separately, not as a control.
        bool interactive = Actions.ContainsKey(controlType) || (controlType != "Text" &&
            patterns.Any(p => p == "Invoke" || p == "Toggle" || p == "SelectionItem" || p == "ExpandCollapse"));
        var findings = new List<string>();
        if (interactive && !offscreen && string.IsNullOrWhiteSpace(name)) findings.Add("unnamed");
        if (Actions.TryGetValue(controlType, out var expected) && !offscreen && !patterns.Intersect(expected).Any())
            findings.Add("no action pattern");
        if (interactive && enabled && !offscreen && !focusable &&
            !new[] { "MenuItem", "ListItem", "ScrollBar", "Thumb" }.Contains(controlType))
            findings.Add("not keyboard focusable");
        var row = new Dictionary<string, object> {
            { "depth", depth }, { "path", path }, { "control_type", controlType }, { "name", name },
            { "automation_id", Cached(element, AutomationElement.AutomationIdProperty) },
            { "class_name", Cached(element, AutomationElement.ClassNameProperty) },
            { "framework_id", Cached(element, AutomationElement.FrameworkIdProperty) },
            { "patterns", patterns }, { "keyboard_focusable", focusable }, { "enabled", enabled },
            { "offscreen", offscreen }, { "has_keyboard_focus", Cached(element, AutomationElement.HasKeyboardFocusProperty) },
            { "bounds", bounds }, { "interactive", interactive }, { "findings", findings.ToArray() },
        };
        void Optional(string key, object value) { if (value != null && !(value is string text && text.Length == 0)) row[key] = value; }
        Optional("help_text", Cached(element, AutomationElement.HelpTextProperty));
        Optional("accelerator_key", Cached(element, AutomationElement.AcceleratorKeyProperty));
        Optional("access_key", Cached(element, AutomationElement.AccessKeyProperty));
        Optional("value", Cached(element, ValuePattern.ValueProperty));
        Optional("read_only", Cached(element, ValuePattern.IsReadOnlyProperty));
        var toggle = Cached(element, TogglePattern.ToggleStateProperty);
        if (toggle != null) row["toggle_state"] = toggle.ToString();
        Optional("selected", Cached(element, SelectionItemPattern.IsSelectedProperty));
        var expand = Cached(element, ExpandCollapsePattern.ExpandCollapseStateProperty);
        if (expand != null) row["expand_state"] = expand.ToString();
        return row;
    }
}
'@

$guide = "ArcForge accessibility audit fixture.`n"
$fixture = Join-Path $work 'Accessibility audit.zip'
New-FixtureZip $fixture ([ordered]@{ 'Guide.txt' = $guide; 'Docs/Notes.txt' = "Second entry in a folder.`n" })
$originalHash = (Get-FileHash -LiteralPath $fixture).Hash
$destination = (New-Item -ItemType Directory -Path (Join-Path $work 'Extracted')).FullName
$title = 'Accessibility audit.zip - ArcForge'

$report = [ordered]@{
    status = 'failed'
    stage = 'launch'
    product = Get-ProductIdentity $Application
    desktop = Get-DesktopIdentity
    known_issues = [ordered]@{ '665' = 'The Inspector checksum pop-up button has no accessible name or role (owned by the native controls part).' }
    scenes = [Collections.Generic.List[object]]::new()
}
$app = $null
$workspace = [IntPtr]::Zero

function Press([string]$Chord) { Send-Chord $app.Id $Chord }

function Audit-Window([string]$Scene, [IntPtr]$Window, [string]$Note) {
    $elements = [ArcForgeTreeAudit]::Walk($Window, 6000)
    $findings = @($elements | Where-Object { $_['findings'].Count -gt 0 } | ForEach-Object {
        [ordered]@{ control_type = $_['control_type']; name = $_['name']; patterns = $_['patterns']
            bounds = $_['bounds']; path = $_['path']; findings = $_['findings'] }
    })
    $interactive = @($elements | Where-Object { $_['interactive'] -and -not $_['offscreen'] })
    $invokableText = @($elements | Where-Object {
        $_['control_type'] -eq 'Text' -and -not $_['offscreen'] -and $_['patterns'] -contains 'Invoke' })
    $file = "$Scene.json"
    [ordered]@{ scene = $Scene; window_title = [ArcForgeDesktop]::Title($Window)
        window_class = [ArcForgeDesktop]::ClassOf($Window); elements = $elements } |
        ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output $file) -Encoding utf8
    $size = [ArcForgeDesktop]::Capture($Window, $app.Id, (Join-Path $Output "$Scene.png"))
    $types = [ordered]@{}
    foreach ($element in $interactive) {
        $key = $element['control_type']
        $types[$key] = 1 + $(if ($types.Contains($key)) { $types[$key] } else { 0 })
    }
    $report.scenes.Add([ordered]@{
        scene = $Scene; note = $Note; window_title = [ArcForgeDesktop]::Title($Window)
        window_class = [ArcForgeDesktop]::ClassOf($Window); capture = "$Scene.png"; capture_pixels = $size
        tree = $file; elements = $elements.Count; interactive_on_screen = $interactive.Count
        interactive_by_type = $types; text_with_invoke = $invokableText.Count; findings = $findings
        focused = Describe-Element (Get-Focused $app.Id)
    })
}

function Wait-Workspace([string]$Expected) {
    Wait-For "$Expected in the foreground" {
        $handle = [ArcForgeDesktop]::Find($app.Id, $Expected, $true)
        if ($handle -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $handle) { $handle }
    }
}

function Wait-Alert([string]$Button) {
    Wait-For "a native alert with $Button" {
        $foreground = [ArcForgeDesktop]::GetForegroundWindow()
        if ($foreground -ne $workspace -and [ArcForgeDesktop]::ProcessOf($foreground) -eq $app.Id -and
            (Find-Named $foreground $Button)) { $foreground }
    }
}

try {
    $app = Start-Process -FilePath $Application -ArgumentList ('"' + $fixture + '"') -PassThru `
        -RedirectStandardError (Join-Path $Output 'application-stderr.log')
    $workspace = Wait-For 'the archive workspace in the foreground' {
        $handle = [ArcForgeDesktop]::Find($app.Id, $title, $true)
        if ($handle -ne [IntPtr]::Zero) {
            if ([ArcForgeDesktop]::GetForegroundWindow() -ne $handle) { [void][ArcForgeDesktop]::SetForegroundWindow($handle) }
            if ([ArcForgeDesktop]::GetForegroundWindow() -eq $handle -and (Find-Row $handle 'Guide.txt')) { $handle }
        }
    }
    [ArcForgeDesktop]::MoveIntoView($workspace)
    $report.dpi = [ArcForgeDesktop]::GetDpiForWindow($workspace)
    $report.client_pixels = [ArcForgeDesktop]::ClientSize($workspace)

    $report.stage = 'main window'
    for ($i = 0; $i -lt 4 -and -not (Test-Selected $workspace 'Guide.txt'); $i++) { Press 'Down'; Start-Sleep -Milliseconds 250 }
    if (-not (Test-Selected $workspace 'Guide.txt')) { throw 'Guide.txt did not become the selected row.' }
    Press 'Ctrl+F'
    $null = Wait-For 'the Search field' {
        $focused = Get-Focused $app.Id
        $focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit
    }
    Press 'Escape'
    Start-Sleep -Milliseconds 500
    Audit-Window '01-main-window' $workspace 'Archive open, Guide.txt selected, Search shown, Inspector File tab'

    $report.stage = 'rename editor'
    Press 'F2'
    $null = Wait-For 'the Rename editor for Guide.txt' {
        $focused = Get-Focused $app.Id
        $focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit -and
            (Get-ElementValue $focused) -ceq 'Guide.txt'
    }
    Audit-Window '01-rename-editor' $workspace 'Inline Rename editor opened with F2'
    Press 'Escape'
    $null = Wait-For 'Rename canceled without a staged change' {
        $focused = Get-Focused $app.Id
        [ArcForgeDesktop]::Title($workspace) -ceq $title -and
            -not ($focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit)
    }

    $report.stage = 'inspector tabs'
    foreach ($tab in @('Info', 'Hex')) {
        $trail = Move-FocusTo $app.Id @($tab) -Maximum 120
        Press 'Space'
        Start-Sleep -Milliseconds 600
        Audit-Window "02-inspector-$($tab.ToLowerInvariant())" $workspace "Inspector $tab tab reached with Tab and chosen with Space"
        $report.scenes[$report.scenes.Count - 1].focus_trail = $trail
    }
    $trail = Move-FocusTo $app.Id @('File') -Maximum 10 -Chord 'Shift+Tab'
    Press 'Space'
    Start-Sleep -Milliseconds 400

    $report.stage = 'settings'
    Press 'Ctrl+Comma'
    $settingsWindow = Wait-Workspace 'ArcForge Settings'
    Start-Sleep -Milliseconds 600
    Audit-Window '03-settings' $settingsWindow 'Settings opened with Ctrl+Comma'
    Press 'Alt+F4'
    $null = Wait-For 'Settings closed and the workspace focused' {
        [ArcForgeDesktop]::Find($app.Id, 'ArcForge Settings', $true) -eq [IntPtr]::Zero -and
            [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace
    }

    $report.stage = 'extract window'
    Press 'Alt+F'
    $null = Wait-For 'the native File menu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Open archive') }
    Move-MenuTo $app.Id 'Extract'
    Press 'Right'
    $null = Wait-For 'the Extract submenu' { [ArcForgeDesktop]::PopupContains($app.Id, 'Extract all') }
    Move-MenuTo $app.Id 'Extract all'
    Press 'Enter'
    $picker = Wait-For 'the extraction folder picker' {
        $dialog = [ArcForgeDesktop]::Find($app.Id, 'Choose a folder for extraction', $true)
        if ($dialog -ne [IntPtr]::Zero -and [ArcForgeDesktop]::GetForegroundWindow() -eq $dialog) { $dialog }
    }
    Audit-Window '04-extraction-folder-picker' $picker 'System folder picker owned by the workspace'
    for ($i = 0; $i -lt 16; $i++) {
        $focused = Get-Focused $app.Id
        if ($focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit -and
            $focused.Current.Name -in @('Folder:', 'File name:')) { break }
        Press 'Tab'
        Start-Sleep -Milliseconds 120
    }
    Press 'Ctrl+A'
    [ArcForgeDesktop]::TypeText($app.Id, $destination)
    Press 'Enter'
    Start-Sleep -Milliseconds 1500
    if ([ArcForgeDesktop]::Find($app.Id, 'Choose a folder for extraction', $true) -ne [IntPtr]::Zero) {
        $null = Move-FocusTo $app.Id @('Select Folder')
        Press 'Enter'
    }
    $null = Wait-For 'the Extract window' {
        [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace -and (Find-Named $workspace 'Continue…')
    } 20
    Start-Sleep -Milliseconds 500
    Audit-Window '05-extract-window' $workspace 'Extract options for the whole archive'

    $report.stage = 'extraction alerts'
    $null = Move-FocusTo $app.Id @('Continue') -Maximum 80
    Press 'Enter'
    $confirm = Wait-Alert 'Extract'
    Audit-Window '06-alert-extract-confirmation' $confirm 'Native confirmation before writing'
    $null = Move-FocusTo $app.Id @('Extract') -Maximum 10
    Press 'Enter'
    $done = Wait-Alert 'Done'
    Audit-Window '07-alert-extraction-report' $done 'Native extraction report'
    $null = Move-FocusTo $app.Id @('Done') -Maximum 10
    Press 'Enter'
    $null = Wait-Workspace $title

    $report.stage = 'unsaved changes alert'
    for ($i = 0; $i -lt 4 -and -not (Test-Selected $workspace 'Guide.txt'); $i++) { Press 'Down'; Start-Sleep -Milliseconds 250 }
    Press 'Delete'
    $null = Wait-Workspace "*$title"
    Press 'Ctrl+W'
    $alert = Wait-Alert 'Cancel'
    Audit-Window '08-alert-unsaved-changes' $alert 'Close Archive with a staged deletion'
    Press 'Escape'
    $null = Wait-For 'the archive kept open with the staged deletion' {
        [ArcForgeDesktop]::Find($app.Id, "*$title", $true) -eq $workspace -and
            [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace
    }
    if ((Get-FileHash -LiteralPath $fixture).Hash -cne $originalHash) { throw 'The audit changed the source ZIP.' }
    $report.source_unchanged = $true
    $report.extracted = @(Get-ChildItem -LiteralPath $destination -Recurse -File |
        ForEach-Object { [IO.Path]::GetRelativePath($destination, $_.FullName) })
    $report.status = 'audited'
} catch {
    $report.reason = $_.Exception.GetBaseException().Message
    if ($app -and -not $app.HasExited) {
        $report.visible_windows = [ArcForgeDesktop]::Describe($app.Id)
        $report.popups = [ArcForgeDesktop]::Popups($app.Id)
        $report.focused = Describe-Element (Get-Focused $app.Id)
        try {
            $foreground = [ArcForgeDesktop]::GetForegroundWindow()
            if ($foreground -ne [IntPtr]::Zero) { [void][ArcForgeDesktop]::Capture($foreground, $app.Id, (Join-Path $Output 'failure.png')) }
        } catch { $report.failure_capture = $_.Exception.Message }
    }
    throw
} finally {
    $report.finding_count = @($report.scenes | ForEach-Object { $_.findings } | Where-Object { $_ }).Count
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'accessibility.json') -Encoding utf8
    if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id }
}
