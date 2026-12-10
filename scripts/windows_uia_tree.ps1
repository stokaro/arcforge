# Write the UI Automation control view of one window as JSON (#41).
# Run with Windows PowerShell 5.1. Its .NET Framework UI Automation client
# loads the client-side providers for Win32 controls such as TaskDialog and
# common dialog buttons. The .NET client in PowerShell 7 has no such
# providers and reports those controls as plain panes.
param(
    [Parameter(Mandatory)][long]$Handle,
    [Parameter(Mandatory)][string]$Output,
    [int]$Limit = 6000
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($PSVersionTable.PSEdition -ne 'Desktop') { throw 'Run the tree walker with Windows PowerShell 5.1.' }
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, WindowsBase
$references = @(
    [System.Windows.Automation.AutomationElement].Assembly.Location,
    [System.Windows.Automation.AutomationElementIdentifiers].Assembly.Location,
    [System.Windows.Rect].Assembly.Location,
    [System.Linq.Enumerable].Assembly.Location
)
Add-Type -ReferencedAssemblies $references -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows.Automation;

public static class ArcForgeTreeWalk
{
    static readonly AutomationProperty[] PatternProperties = {
        AutomationElement.IsInvokePatternAvailableProperty,
        AutomationElement.IsTogglePatternAvailableProperty,
        AutomationElement.IsSelectionItemPatternAvailableProperty,
        AutomationElement.IsSelectionPatternAvailableProperty,
        AutomationElement.IsExpandCollapsePatternAvailableProperty,
        AutomationElement.IsValuePatternAvailableProperty,
        AutomationElement.IsTextPatternAvailableProperty,
        AutomationElement.IsRangeValuePatternAvailableProperty,
        AutomationElement.IsScrollPatternAvailableProperty,
        AutomationElement.IsScrollItemPatternAvailableProperty,
        AutomationElement.IsGridPatternAvailableProperty,
        AutomationElement.IsGridItemPatternAvailableProperty,
        AutomationElement.IsTablePatternAvailableProperty,
        AutomationElement.IsTableItemPatternAvailableProperty,
        AutomationElement.IsWindowPatternAvailableProperty,
    };
    static readonly string[] PatternNames = {
        "Invoke", "Toggle", "SelectionItem", "Selection", "ExpandCollapse", "Value", "Text", "RangeValue",
        "Scroll", "ScrollItem", "Grid", "GridItem", "Table", "TableItem", "Window",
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
    static readonly string[] NotFocusable = { "MenuItem", "ListItem", "ScrollBar", "Thumb", "Window", "TitleBar" };
    static readonly string[] Activating = { "Invoke", "Toggle", "SelectionItem", "ExpandCollapse" };

    static object Cached(AutomationElement element, AutomationProperty property)
    {
        object value = element.GetCachedPropertyValue(property, true);
        return value == AutomationElement.NotSupported ? null : value;
    }

    static bool Flag(AutomationElement element, AutomationProperty property)
    {
        object value = Cached(element, property);
        return value is bool && (bool)value;
    }

    public static List<Dictionary<string, object>> Walk(IntPtr window, int limit)
    {
        var cache = new CacheRequest();
        cache.TreeScope = TreeScope.Element | TreeScope.Descendants;
        cache.TreeFilter = Automation.ControlViewCondition;
        cache.AutomationElementMode = AutomationElementMode.None;
        foreach (var property in new[] {
            AutomationElement.NameProperty, AutomationElement.ControlTypeProperty, AutomationElement.AutomationIdProperty,
            AutomationElement.ClassNameProperty, AutomationElement.FrameworkIdProperty,
            AutomationElement.IsKeyboardFocusableProperty, AutomationElement.IsEnabledProperty,
            AutomationElement.IsOffscreenProperty, AutomationElement.HasKeyboardFocusProperty,
            AutomationElement.BoundingRectangleProperty, AutomationElement.HelpTextProperty,
            AutomationElement.AcceleratorKeyProperty, AutomationElement.AccessKeyProperty,
            AutomationElement.LocalizedControlTypeProperty,
            ValuePattern.ValueProperty, ValuePattern.IsReadOnlyProperty, TogglePattern.ToggleStateProperty,
            SelectionItemPattern.IsSelectedProperty, ExpandCollapsePattern.ExpandCollapseStateProperty })
            cache.Add(property);
        foreach (var property in PatternProperties) cache.Add(property);
        AutomationElement root;
        using (cache.Activate()) root = AutomationElement.FromHandle(window);
        var rows = new List<Dictionary<string, object>>();
        var stack = new Stack<Tuple<AutomationElement, int, string>>();
        stack.Push(Tuple.Create(root, 0, ""));
        while (stack.Count > 0 && rows.Count < limit)
        {
            var item = stack.Pop();
            var row = Describe(item.Item1, item.Item2, item.Item3);
            rows.Add(row);
            var children = item.Item1.CachedChildren;
            string childPath = item.Item3.Length == 0 ? Label(row) : item.Item3 + " > " + Label(row);
            for (int i = children.Count - 1; i >= 0; i--) stack.Push(Tuple.Create(children[i], item.Item2 + 1, childPath));
        }
        return rows;
    }

    static string Label(Dictionary<string, object> row)
    {
        string name = (string)row["name"];
        return (string)row["control_type"] + (string.IsNullOrEmpty(name) ? "" : " \u201c" + name + "\u201d");
    }

    static Dictionary<string, object> Describe(AutomationElement element, int depth, string path)
    {
        var type = Cached(element, AutomationElement.ControlTypeProperty) as ControlType;
        string controlType = type == null ? "Unknown" : type.ProgrammaticName.Replace("ControlType.", "");
        var patterns = new List<string>();
        for (int i = 0; i < PatternProperties.Length; i++)
            if (Flag(element, PatternProperties[i])) patterns.Add(PatternNames[i]);
        int[] bounds = null;
        object rect = Cached(element, AutomationElement.BoundingRectangleProperty);
        if (rect is System.Windows.Rect && !((System.Windows.Rect)rect).IsEmpty)
        {
            var r = (System.Windows.Rect)rect;
            bounds = new[] { (int)r.X, (int)r.Y, (int)r.Width, (int)r.Height };
        }
        string name = (Cached(element, AutomationElement.NameProperty) as string) ?? "";
        bool enabled = Flag(element, AutomationElement.IsEnabledProperty);
        bool offscreen = Flag(element, AutomationElement.IsOffscreenProperty);
        bool focusable = Flag(element, AutomationElement.IsKeyboardFocusableProperty);
        // egui labels accept clicks, so AccessKit gives static text an
        // Invoke pattern. Text is counted separately, not as a control.
        bool interactive = Actions.ContainsKey(controlType) ||
            (controlType != "Text" && patterns.Intersect(Activating).Any());
        var findings = new List<string>();
        if (interactive && !offscreen && string.IsNullOrWhiteSpace(name)) findings.Add("unnamed");
        string[] expected;
        if (Actions.TryGetValue(controlType, out expected) && !offscreen && !patterns.Intersect(expected).Any())
            findings.Add("no action pattern");
        if (interactive && enabled && !offscreen && !focusable && !NotFocusable.Contains(controlType))
            findings.Add("not keyboard focusable");
        var row = new Dictionary<string, object>();
        row["depth"] = depth;
        row["path"] = path;
        row["control_type"] = controlType;
        row["localized_control_type"] = Cached(element, AutomationElement.LocalizedControlTypeProperty);
        row["name"] = name;
        row["automation_id"] = Cached(element, AutomationElement.AutomationIdProperty);
        row["class_name"] = Cached(element, AutomationElement.ClassNameProperty);
        row["framework_id"] = Cached(element, AutomationElement.FrameworkIdProperty);
        row["patterns"] = patterns.ToArray();
        row["keyboard_focusable"] = focusable;
        row["enabled"] = enabled;
        row["offscreen"] = offscreen;
        row["has_keyboard_focus"] = Flag(element, AutomationElement.HasKeyboardFocusProperty);
        row["bounds"] = bounds;
        row["interactive"] = interactive;
        row["findings"] = findings.ToArray();
        Optional(row, "help_text", Cached(element, AutomationElement.HelpTextProperty));
        Optional(row, "accelerator_key", Cached(element, AutomationElement.AcceleratorKeyProperty));
        Optional(row, "access_key", Cached(element, AutomationElement.AccessKeyProperty));
        Optional(row, "value", Cached(element, ValuePattern.ValueProperty));
        Optional(row, "read_only", Cached(element, ValuePattern.IsReadOnlyProperty));
        Optional(row, "toggle_state", Cached(element, TogglePattern.ToggleStateProperty));
        Optional(row, "selected", Cached(element, SelectionItemPattern.IsSelectedProperty));
        Optional(row, "expand_state", Cached(element, ExpandCollapsePattern.ExpandCollapseStateProperty));
        return row;
    }

    static void Optional(Dictionary<string, object> row, string key, object value)
    {
        if (value == null) return;
        var text = value as string;
        if (text != null && text.Length == 0) return;
        row[key] = value is Enum ? value.ToString() : value;
    }
}
'@

$elements = [ArcForgeTreeWalk]::Walk([IntPtr]$Handle, $Limit)
$json = ConvertTo-Json -InputObject @($elements) -Depth 6
[IO.File]::WriteAllText($Output, $json, (New-Object Text.UTF8Encoding($false)))
