// Record what VoiceOver can reach in ArcForge's windows (#41).
//
// Walks the macOS accessibility (AX) tree of a running ArcForge process and
// writes one JSON report: for each window, sheet and alert, every element a
// screen reader can operate, with its role, label, actions and whether it can
// take keyboard focus. Interactive elements without a label, or without any
// action or settable value, are listed as findings. The tool only reads the
// tree; it never presses, focuses or changes anything.
//
// Usage: check_macos_accessibility_tree PID STATE OUTPUT.json
// The caller needs Accessibility permission (AXIsProcessTrusted).

import AppKit
import ApplicationServices
import Foundation

let interactiveRoles: Set<String> = [
    "AXButton", "AXCheckBox", "AXRadioButton", "AXPopUpButton", "AXMenuButton",
    "AXTextField", "AXTextArea", "AXSearchField", "AXComboBox", "AXSlider",
    "AXIncrementor", "AXDisclosureTriangle", "AXLink", "AXRow", "AXTab",
    "AXSegmentedControl", "AXColorWell", "AXDateField", "AXStepper",
]
// Actions that operate an element; AXShowMenu alone is a context menu.
let operatingActions: Set<String> = [
    "AXPress", "AXConfirm", "AXPick", "AXIncrement", "AXDecrement", "AXShowMenu",
    "AXOpen", "AXRaise",
]
let maximumNodes = 6000

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func text(_ value: CFTypeRef?) -> String? {
    guard let value else { return nil }
    if CFGetTypeID(value) == CFStringGetTypeID() {
        let string = (value as! String).trimmingCharacters(in: .whitespacesAndNewlines)
        return string.isEmpty ? nil : string
    }
    if CFGetTypeID(value) == CFBooleanGetTypeID() { return CFBooleanGetValue((value as! CFBoolean)) ? "true" : "false" }
    if CFGetTypeID(value) == CFNumberGetTypeID() { return (value as! NSNumber).stringValue }
    if CFGetTypeID(value) == CFAttributedStringGetTypeID() {
        let string = (value as! NSAttributedString).string.trimmingCharacters(in: .whitespacesAndNewlines)
        return string.isEmpty ? nil : string
    }
    return nil
}

func string(_ node: AXUIElement, _ name: String) -> String? { text(attribute(node, name)) }

func element(_ node: AXUIElement, _ name: String) -> AXUIElement? {
    guard let value = attribute(node, name), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
    return (value as! AXUIElement)
}

func elements(_ node: AXUIElement, _ name: String) -> [AXUIElement] {
    attribute(node, name) as? [AXUIElement] ?? []
}

func flag(_ node: AXUIElement, _ name: String) -> Bool? {
    guard let value = attribute(node, name), CFGetTypeID(value) == CFBooleanGetTypeID() else { return nil }
    return CFBooleanGetValue((value as! CFBoolean))
}

func settable(_ node: AXUIElement, _ name: String) -> Bool {
    var result = DarwinBoolean(false)
    return AXUIElementIsAttributeSettable(node, name as CFString, &result) == .success && result.boolValue
}

func actions(_ node: AXUIElement) -> [String] {
    var names: CFArray?
    guard AXUIElementCopyActionNames(node, &names) == .success else { return [] }
    return names as? [String] ?? []
}

func frame(_ node: AXUIElement) -> [Double]? {
    guard let position = attribute(node, "AXPosition"), let size = attribute(node, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID()
    else { return nil }
    var origin = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &origin),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions) else { return nil }
    return [origin.x, origin.y, dimensions.width, dimensions.height].map { Double($0) }
}

/// The text a reader announces for a node's own children, for rows whose
/// name lives in their cells.
func descendantText(_ node: AXUIElement, depth: Int = 0) -> String? {
    guard depth < 4 else { return nil }
    for child in elements(node, "AXChildren") {
        if let label = string(child, "AXTitle") ?? string(child, "AXDescription")
            ?? (string(child, "AXRole") == "AXStaticText" ? string(child, "AXValue") : nil) {
            return label
        }
        if let label = descendantText(child, depth: depth + 1) { return label }
    }
    return nil
}

/// The label VoiceOver reads, and where it came from.
func label(_ node: AXUIElement, role: String) -> (String, String)? {
    if let title = string(node, "AXTitle") { return (title, "AXTitle") }
    if let description = string(node, "AXDescription") { return (description, "AXDescription") }
    if let titled = element(node, "AXTitleUIElement"),
       let title = string(titled, "AXValue") ?? string(titled, "AXTitle") {
        return (title, "AXTitleUIElement")
    }
    // A static text or row carries its name as its value, as in Finder.
    if ["AXStaticText", "AXRow", "AXCell"].contains(role), let value = string(node, "AXValue"),
       !["true", "false", "0", "1"].contains(value) {
        return (value, "AXValue")
    }
    if role == "AXRow", let child = descendantText(node) { return (child, "descendant") }
    // VoiceOver names AppKit's own title-bar buttons by their role
    // description, such as "close button".
    if ["AXCloseButton", "AXMinimizeButton", "AXZoomButton", "AXFullScreenButton"]
        .contains(string(node, "AXSubrole") ?? ""), let name = string(node, "AXRoleDescription") {
        return (name, "AXRoleDescription")
    }
    if let placeholder = string(node, "AXPlaceholderValue") { return (placeholder, "AXPlaceholderValue") }
    if let help = string(node, "AXHelp") { return (help, "AXHelp") }
    return nil
}

struct Walk {
    var visited = Set<Int>()
    var count = 0
    var truncated = false
}

func describe(_ node: AXUIElement, path: String, context: [String]) -> [String: Any] {
    let role = string(node, "AXRole") ?? "unknown"
    let nodeActions = actions(node)
    var entry: [String: Any] = [
        "role": role,
        "path": path,
        "actions": nodeActions,
        "focusable": settable(node, "AXFocused"),
    ]
    for (key, name) in [("subrole", "AXSubrole"), ("role_description", "AXRoleDescription"),
                        ("title", "AXTitle"), ("description", "AXDescription"), ("value", "AXValue"),
                        ("help", "AXHelp"), ("placeholder", "AXPlaceholderValue"),
                        ("identifier", "AXIdentifier")] {
        if let value = string(node, name) { entry[key] = String(value.prefix(160)) }
    }
    if let (text, source) = label(node, role: role) {
        entry["label"] = String(text.prefix(160))
        entry["label_source"] = source
    }
    for (key, name) in [("enabled", "AXEnabled"), ("focused", "AXFocused"), ("selected", "AXSelected"),
                        ("expanded", "AXExpanded")] {
        if let value = flag(node, name) { entry[key] = value }
    }
    entry["value_settable"] = settable(node, "AXValue")
    entry["selected_settable"] = settable(node, "AXSelected")
    if let frame = frame(node) { entry["frame"] = frame }
    if !context.isEmpty { entry["context"] = context }
    return entry
}

func isInteractive(_ node: AXUIElement, role: String) -> Bool {
    if interactiveRoles.contains(role) { return true }
    if ["AXApplication", "AXWindow", "AXSheet", "AXMenuBar", "AXMenuBarItem", "AXMenu", "AXMenuItem",
        "AXScrollBar", "AXValueIndicator", "AXGroup", "AXScrollArea", "AXSplitter", "AXToolbar"].contains(role) {
        return false
    }
    return actions(node).contains("AXPress")
}

/// Every interactive element under a window, sheet or alert, in tree order.
func audit(_ root: AXUIElement, walk: inout Walk) -> [String: Any] {
    var interactive: [[String: Any]] = []
    var findings: [[String: Any]] = []
    var roles: [String: Int] = [:]
    var staticTexts: [String] = []
    var stack: [(AXUIElement, String, Int)] = [(root, string(root, "AXRole") ?? "root", 0)]
    var recentText: [String] = []
    while let (node, path, depth) = stack.popLast() {
        let hash = Int(CFHash(node))
        guard !walk.visited.contains(hash) else { continue }
        walk.visited.insert(hash)
        walk.count += 1
        if walk.count > maximumNodes { walk.truncated = true; break }
        let role = string(node, "AXRole") ?? "unknown"
        roles[role, default: 0] += 1
        if role == "AXStaticText", let value = string(node, "AXValue") ?? string(node, "AXTitle")
            ?? string(node, "AXDescription") {
            if staticTexts.count < 120 { staticTexts.append(String(value.prefix(120))) }
            recentText = Array((recentText + [String(value.prefix(60))]).suffix(2))
        }
        if node != root && isInteractive(node, role: role) {
            let entry = describe(node, path: path, context: recentText)
            interactive.append(entry)
            let nodeActions = Set(entry["actions"] as? [String] ?? [])
            let operable = !nodeActions.intersection(operatingActions).isEmpty
                || entry["value_settable"] as? Bool == true
                || entry["selected_settable"] as? Bool == true
                || (role == "AXRow" && entry["focusable"] as? Bool == true)
            var reasons: [String] = []
            // AppKit names the parts of its scroll bars by their role description.
            let partOfAScrollBar = ["AXIncrementArrow", "AXDecrementArrow", "AXIncrementPage", "AXDecrementPage"]
                .contains(entry["subrole"] as? String ?? "")
            if entry["label"] == nil && !partOfAScrollBar { reasons.append("no label") }
            if entry["enabled"] as? Bool != false && !operable { reasons.append("no action or settable value") }
            if !reasons.isEmpty {
                var finding = entry
                finding["reasons"] = reasons
                findings.append(finding)
            }
        }
        if depth < 48 {
            // Reverse so the stack visits children in their tree order.
            let children = elements(node, "AXChildren")
            for (index, child) in children.enumerated().reversed() {
                let childRole = string(child, "AXRole") ?? "unknown"
                stack.append((child, "\(path)/\(childRole)[\(index)]", depth + 1))
            }
        }
    }
    var summary: [String: Any] = [
        "role": string(root, "AXRole") ?? "unknown",
        "interactive": interactive,
        "interactive_count": interactive.count,
        "findings": findings,
        "roles": roles,
        "static_text": staticTexts,
    ]
    for (key, name) in [("title", "AXTitle"), ("subrole", "AXSubrole"), ("identifier", "AXIdentifier")] {
        if let value = string(root, name) { summary[key] = value }
    }
    if let frame = frame(root) { summary["frame"] = frame }
    return summary
}

func focusSummary(_ app: AXUIElement) -> [String: Any]? {
    guard let focused = element(app, "AXFocusedUIElement") else { return nil }
    return describe(focused, path: "focused", context: [])
}

guard CommandLine.arguments.count == 4, let pid = pid_t(CommandLine.arguments[1]) else {
    fputs("usage: check_macos_accessibility_tree PID STATE OUTPUT.json\n", stderr)
    exit(2)
}
guard AXIsProcessTrusted() else {
    fputs("Accessibility permission is unavailable\n", stderr)
    exit(3)
}
let state = CommandLine.arguments[2]
let output = URL(fileURLWithPath: CommandLine.arguments[3])
let app = AXUIElementCreateApplication(pid)
AXUIElementSetMessagingTimeout(app, 1.5)
// AccessKit activates its tree when a client first asks for focus or children.
_ = attribute(app, "AXFocusedUIElement")
for window in elements(app, "AXWindows") { _ = attribute(window, "AXChildren") }
RunLoop.main.run(until: Date().addingTimeInterval(0.4))

var walk = Walk()
var windows: [[String: Any]] = []
for window in elements(app, "AXWindows") {
    var summary = audit(window, walk: &walk)
    let sheets = elements(window, "AXSheets")
    summary["sheet_count"] = sheets.count
    windows.append(summary)
    // AppKit lists a sheet among the window's children too; audit it alone
    // when the walk above did not reach it.
    for sheet in sheets where !walk.visited.contains(Int(CFHash(sheet))) {
        windows.append(audit(sheet, walk: &walk))
    }
}
let findings = windows.flatMap { window in
    (window["findings"] as? [[String: Any]] ?? []).map { finding -> [String: Any] in
        var finding = finding
        finding["window"] = window["title"] ?? window["role"] ?? "unknown"
        return finding
    }
}
var report: [String: Any] = [
    "state": state,
    "process_id": pid,
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "windows": windows,
    "window_count": windows.count,
    "node_count": walk.count,
    "truncated": walk.truncated,
    "interactive_count": windows.reduce(0) { $0 + ($1["interactive_count"] as? Int ?? 0) },
    "findings": findings,
    "finding_count": findings.count,
]
if let focused = focusSummary(app) { report["focused"] = focused }
if let main = element(app, "AXMainWindow"), let title = string(main, "AXTitle") { report["main_window"] = title }
if let focusedWindow = element(app, "AXFocusedWindow"), let title = string(focusedWindow, "AXTitle") {
    report["focused_window"] = title
}
do {
    let data = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    try data.write(to: output)
    print("\(state): \(windows.count) windows, \(report["interactive_count"] ?? 0) interactive, \(findings.count) findings")
} catch {
    fputs("Could not write \(output.path): \(error)\n", stderr)
    exit(1)
}
