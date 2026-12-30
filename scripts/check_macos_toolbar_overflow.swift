// Compare the toolbar's overflow menu with the buttons that are not in the
// toolbar, in the packaged macOS application (#777), and follow the Tab key
// between the search field, the overflow button and the archive list (#781).
//
// Full keeps Archive, Files and Modes in that order. At 1050 points
// trailing groups move into More, and at 900 all three must fit in More.
// Free has fewer buttons. When a group leaves, open the menu with a
// click. The menu must have each hidden button and no other, and an item is
// enabled when its button is. The state of the buttons comes from the window
// at a width where the toolbar has all of them.
//
// "Keyboard navigation" in System Settings is on for this. An application reads
// it when it starts, so ArcForge starts again for the Tab key with it off.
//
// Usage: check_macos_toolbar_overflow ARCFORGE_APP NEW_DIRECTORY
// Use a disposable hosted runner or a dedicated VirtualMac guest. It clicks
// and changes ArcForge's saved toolbar and a setting of the keyboard.

import AppKit
import ApplicationServices
import Foundation

struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw Failure(message) }
}

func pause(_ seconds: TimeInterval) {
    RunLoop.main.run(until: Date().addingTimeInterval(seconds))
}

func awaitState<T>(_ description: String, timeout: TimeInterval = 20, _ state: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(timeout)
    while Date() < deadline {
        if let result = state() { return result }
        pause(0.1)
    }
    throw Failure(description)
}

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func elements(_ node: AXUIElement) -> [AXUIElement] { attribute(node, "AXChildren") as? [AXUIElement] ?? [] }

func descendants(_ root: AXUIElement) -> [AXUIElement] {
    var nodes = [root]
    var index = 0
    while index < nodes.count && nodes.count < 1000 {
        nodes += elements(nodes[index])
        index += 1
    }
    return nodes
}

func role(_ node: AXUIElement) -> String { attribute(node, "AXRole") as? String ?? "" }

func name(_ node: AXUIElement) -> String {
    for key in ["AXTitle", "AXDescription"] {
        if let text = attribute(node, key) as? String, !text.isEmpty { return text }
    }
    return ""
}

func enabled(_ node: AXUIElement) -> Bool { (attribute(node, "AXEnabled") as? NSNumber)?.boolValue ?? false }

func bounds(_ node: AXUIElement) -> CGRect? {
    guard let position = attribute(node, "AXPosition"), let size = attribute(node, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID() else { return nil }
    var frame = CGRect.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &frame.origin),
          AXValueGetValue(size as! AXValue, .cgSize, &frame.size),
          frame.width > 0, frame.height > 0 else { return nil }
    return frame
}

let environment = ProcessInfo.processInfo.environment
let hosted = environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted"

func disposableGuest() -> Bool {
    guard environment["ARCFORGE_DISPOSABLE_MAC"] == "1" else { return false }
    var virtual: Int32 = 0
    var size = MemoryLayout<Int32>.size
    guard sysctlbyname("kern.hv_vmm_present", &virtual, &size, nil, 0) == 0, virtual == 1 else { return false }
    var model = [CChar](repeating: 0, count: 128)
    size = model.count
    return sysctlbyname("hw.model", &model, &size, nil, 0) == 0 && model.starts(with: "VirtualMac".utf8CString.dropLast())
}

try require(hosted || disposableGuest(), "Use a hosted runner or a dedicated disposable workspace guest")
try require(AXIsProcessTrusted() && CGPreflightPostEventAccess(), "Accessibility or input permission is unavailable")
try require(CommandLine.arguments.count == 3, "Pass ArcForge.app and a new directory")

struct ToolbarLayout {
    let free: Bool
    static let full = [
        ("Archive", ["Extract", "Save", "Test", "Move"]),
        ("Files", ["Add", "View", "Delete", "New Folder"]),
        ("Modes", ["Collect", "Direct Mode"]),
    ]
    var wide: CGFloat { free ? 1180 : 1260 }
    var groups: [(String, [String])] {
        free ? [("Archive", ["Extract", "Test", "Move"]), ("View", ["View"])] : Self.full
    }

    func hidden(at width: CGFloat, visible: Set<String>) throws -> [(String, [String])] {
        let absent = groups.filter { visible.isDisjoint(with: $0.1) }
        let expected = Set(groups.flatMap(\.1)).subtracting(absent.flatMap(\.1))
        try require(visible == expected, "Partial group or unexpected buttons at \(width) points: \(visible.sorted())")
        let names = absent.map(\.0)
        if width == wide {
            try require(names.isEmpty, "Missing groups in the wide toolbar: \(names)")
        } else if !free {
            let suffix = groups.suffix(absent.count).map(\.0)
            try require(!names.isEmpty && names == suffix, "Wrong group order at \(width) points: \(names)")
            if width == 900 {
                try require(absent.count == groups.count, "Missing groups in More at \(width) points: \(names)")
            }
        }
        return absent
    }
}

let app = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let info = try Data(contentsOf: app.appendingPathComponent("Contents/Resources/BUILD-INFO.json"))
let metadata = try JSONSerialization.jsonObject(with: info) as? [String: Any]
guard let variant = metadata?["variant"] as? String, ["full", "free"].contains(variant),
      let revision = metadata?["source_commit"] as? String, revision == environment[hosted ? "GITHUB_SHA" : "REPLAY_SOURCE"] else {
    throw Failure("Expected a direct package from the checked revision")
}
let layout = ToolbarLayout(free: variant == "free")
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let home = output.appendingPathComponent("home", isDirectory: true)
let archive = output.appendingPathComponent("Overflow.zip")
var process = Process()
var arcforge = AXUIElementCreateSystemWide()
var steps: [[String: Any]] = []
var failures: [String] = []

try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
// Reserve the same space as the two panes on a 1280-point display at
// every width. With automatic panes the search field shrinks too.
let settings = #"{"appearance":"light","window":{"width":1180,"height":700},"pane_sizes":{"favorites":230,"inspector":422}}"#
try Data(settings.utf8).write(to: home.appendingPathComponent("settings.json"))
let source = output.appendingPathComponent("Report.txt")
try Data("overflow\n".utf8).write(to: source)
let zip = Process()
zip.executableURL = URL(fileURLWithPath: "/usr/bin/zip")
zip.arguments = ["-q", "-j", archive.path, source.path]
try zip.run()
zip.waitUntilExit()
try require(zip.terminationStatus == 0, "zip did not make the archive")

try makeRoom()

func window() -> AXUIElement? {
    (attribute(arcforge, "AXWindows") as? [AXUIElement] ?? []).first { name($0) == archive.lastPathComponent }
}

func toolbar() -> [AXUIElement] {
    window().flatMap { elements($0).first { role($0) == "AXToolbar" } }.map(descendants) ?? []
}

/// The buttons in the toolbar: their names, and whether each is enabled.
func buttons() -> [String: Bool] {
    // Include every command here so the Free check catches a paid command.
    let names = Set(ToolbarLayout.full.flatMap(\.1))
    return Dictionary(toolbar().map { (name($0), enabled($0)) }.filter { names.contains($0.0) }, uniquingKeysWith: { $0 || $1 })
}

func overflowButton() -> AXUIElement? {
    toolbar().first { role($0) == "AXPopUpButton" && name($0).lowercased().hasPrefix("more") }
}

/// The overflow menu, when it is open.
func overflowMenu() -> AXUIElement? {
    (elements(arcforge) + toolbar()).first { role($0) == "AXMenu" && bounds($0) != nil && !elements($0).isEmpty }
}

/// The hosted display can be 1024 points wide. A larger mode lasts only as long
/// as this program runs.
func makeRoom() throws {
    let display = CGMainDisplayID()
    if CGDisplayBounds(display).width >= 1280 { return }
    let modes = CGDisplayCopyAllDisplayModes(display, nil) as? [CGDisplayMode] ?? []
    let wide = modes.filter { $0.isUsableForDesktopGUI() && $0.width >= 1280 && $0.height >= 800 }
    guard let mode = wide.min(by: { $0.width < $1.width }) else { throw Failure("the display has no mode 1280 points wide") }
    var configuration: CGDisplayConfigRef?
    try require(CGBeginDisplayConfiguration(&configuration) == .success
        && CGConfigureDisplayWithDisplayMode(configuration, display, mode, nil) == .success
        && CGCompleteDisplayConfiguration(configuration, .forAppOnly) == .success, "the display keeps its mode")
    _ = try awaitState("the display is not 1280 points wide") { CGDisplayBounds(display).width >= 1280 ? true : nil }
}

func resize(_ width: CGFloat) throws {
    let current = try awaitState("there is no window") { window() }
    var size = CGSize(width: width, height: 700)
    guard let value = AXValueCreate(.cgSize, &size) else { throw Failure("no size") }
    AXUIElementSetAttributeValue(current, "AXSize" as CFString, value)
    _ = try awaitState("the window is not \(width) points wide") { bounds(current)?.width == width ? true : nil }
    // The toolbar moves its items after the window has its new size.
    var last: [String: Bool]?
    var same = 0
    _ = try awaitState("the toolbar does not settle") { () -> Bool? in
        let now = buttons()
        same = now == last ? same + 1 : 0
        last = now
        return same >= 8 ? true : nil
    }
}

func click(_ node: AXUIElement) throws {
    guard let frame = bounds(node) else { throw Failure("\(name(node)) has no frame") }
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        CGEvent(mouseEventSource: CGEventSource(stateID: .hidSystemState), mouseType: type,
                mouseCursorPosition: CGPoint(x: frame.midX, y: frame.midY), mouseButton: .left)?.post(tap: .cghidEventTap)
        pause(0.1)
    }
}

func key(_ code: CGKeyCode, _ flags: CGEventFlags = []) {
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: CGEventSource(stateID: .hidSystemState), virtualKey: code, keyDown: down)
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
    }
    pause(0.3)
}

func closeMenu() throws {
    for _ in 0..<4 where overflowMenu() != nil { key(53) }
    try require(overflowMenu() == nil, "the overflow menu stays open")
}

/// The element that has the keyboard.
func focusPlace() -> String {
    guard let focused = attribute(arcforge, "AXFocusedUIElement") else { return "nothing" }
    let node = focused as! AXUIElement
    var above = [node]
    while let parent = attribute(above[above.count - 1], "AXParent"), above.count < 20 { above.append(parent as! AXUIElement) }
    if above.contains(where: { name($0) == "Archive contents" }) { return "archive list" }
    let place = "\(role(node)) \(name(node))"
    guard above.contains(where: { role($0) == "AXToolbar" }) else { return place }
    if role(node) == "AXTextField" { return "toolbar search" }
    return role(node) == "AXPopUpButton" && name(node).lowercased().hasPrefix("more") ? "overflow button" : "toolbar \(place)"
}

/// Press the keys one after the other. Each must bring the keyboard to its
/// place, or to a stop of the workspace other than the list where it has none.
func follow(_ width: CGFloat, navigation: Bool,
            _ moves: [(String, CGKeyCode, CGEventFlags, String?)],
            withOverflow: [(String, CGKeyCode, CGEventFlags, String?)]? = nil) throws {
    try resize(width)
    let hidden = try layout.hidden(at: width, visible: Set(buttons().keys))
    try require((overflowButton() != nil) == !hidden.isEmpty, "Wrong overflow button at \(width) points")
    var places: [[String: String]] = []
    for (title, code, flags, wanted) in (hidden.isEmpty ? moves : withOverflow ?? moves) {
        key(code, flags)
        let reached = try? awaitState(title, timeout: 4) { () -> String? in
            let place = focusPlace()
            let other = ["archive list", "toolbar", "overflow", "nothing"].contains { place.hasPrefix($0) }
            return (wanted.map { $0 == place } ?? !other) ? place : nil
        }
        let place = reached ?? focusPlace()
        places.append(["key": title, "to": place])
        if reached == nil {
            let setting = "Keyboard navigation \(navigation ? "on" : "off")"
            failures.append("at \(width) points with \(setting), \(title) went to \(place), not to \(wanted ?? "another stop")")
            break
        }
    }
    steps.append(["width": width, "keyboard navigation": navigation, "keys": places])
}

func checkTab(navigation: Bool) throws {
    let find = ("Command-F", CGKeyCode(3), CGEventFlags.maskCommand, Optional("toolbar search"))
    func tab(_ place: String?) -> (String, CGKeyCode, CGEventFlags, String?) { ("Tab", 48, [], place) }
    func back(_ place: String?) -> (String, CGKeyCode, CGEventFlags, String?) { ("Shift-Tab", 48, .maskShift, place) }
    let down = ("Down", CGKeyCode(125), CGEventFlags(), Optional("archive list"))
    let past = [find, tab("archive list"), back(nil), find, back("archive list"), back(nil)]
    if navigation {
        for width in [1050.0, 900.0] {
            try follow(width, navigation: true, past, withOverflow: [
                find, tab("overflow button"), tab("archive list"), down, back("overflow button"), back("toolbar search"),
                // The keyboard leaves the list, so the way back is not the toolbar.
                tab("overflow button"), tab("archive list"), tab(nil), back("archive list"), back(nil),
            ])
        }
        try follow(layout.wide, navigation: true, past)
    } else {
        for width in [layout.wide, 1050.0] { try follow(width, navigation: false, past) }
    }
}

/// Set "Keyboard navigation", which an application reads when it starts.
func setKeyboardNavigation(_ on: Bool) throws {
    let defaults = Process()
    defaults.executableURL = URL(fileURLWithPath: "/usr/bin/defaults")
    defaults.arguments = ["write", "-g", "AppleKeyboardUIMode", "-int", on ? "2" : "0"]
    try defaults.run()
    defaults.waitUntilExit()
    try require(defaults.terminationStatus == 0, "defaults did not set Keyboard navigation")
}

/// Start ArcForge with the archive, in front and with text under the icons.
func start() throws {
    process = Process()
    process.executableURL = app.appendingPathComponent("Contents/MacOS/arcforge")
    process.arguments = [archive.path]
    // Recovery belongs to the system temporary directory, independent
    // of preferences. Do not inherit a session from the editor replay.
    let temporary = output.appendingPathComponent("temporary-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: temporary, withIntermediateDirectories: false)
    process.environment = environment.merging([
        "ARCFORGE_PORTABLE_HOME": home.path, "TMPDIR": temporary.path + "/",
    ]) { $1 }
    process.standardOutput = FileHandle.nullDevice
    process.standardError = FileHandle.nullDevice
    try process.run()
    arcforge = AXUIElementCreateApplication(process.processIdentifier)
    AXUIElementSetMessagingTimeout(arcforge, 5)
    _ = try awaitState("the archive's window did not open") { window() }
    _ = try awaitState("ArcForge is not in front") {
        NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
        return NSWorkspace.shared.frontmostApplication?.processIdentifier == process.processIdentifier ? true : nil
    }
    let item = try awaitState("View has no Toolbar Icons and Text") { () -> AXUIElement? in
        guard let bar = attribute(arcforge, "AXMenuBar") else { return nil }
        return descendants(bar as! AXUIElement).first { role($0) == "AXMenuItem" && name($0) == "Toolbar Icons and Text" }
    }
    AXUIElementPerformAction(item, "AXPress" as CFString)
    var corner = CGPoint(x: 10, y: 60)
    if let current = window(), let value = AXValueCreate(.cgPoint, &corner) {
        AXUIElementSetAttributeValue(current, "AXPosition" as CFString, value)
    }
}

func quit() {
    guard process.isRunning else { return }
    if NSWorkspace.shared.frontmostApplication?.processIdentifier == process.processIdentifier {
        key(12, .maskCommand)
    } else {
        NSRunningApplication(processIdentifier: process.processIdentifier)?.terminate()
    }
    // Let Foundation deliver Process termination on this run loop.
    let deadline = Date().addingTimeInterval(12)
    while process.isRunning && Date() < deadline {
        RunLoop.current.run(until: Date().addingTimeInterval(0.1))
    }
    if process.isRunning {
        let windows = (attribute(arcforge, "AXWindows") as? [AXUIElement] ?? []).map { root in
            let sheets = attribute(root, "AXSheets") as? [AXUIElement] ?? []
            let buttons = sheets.flatMap(descendants).filter { role($0) == "AXButton" }.map(name)
            return "\(name(root)) (\(sheets.count) sheets, \(buttons))"
        }
        process.terminate()
        process.waitUntilExit()
        failures.append("ArcForge did not quit. Open windows: \(windows)")
    }
}

func checkMenu() throws {
    try resize(layout.wide)
    if let current = window(), let frame = bounds(current) {
        let shot = Process()
        shot.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        let area = [frame.minX, frame.minY, frame.width, 90].map { String(Int($0)) }.joined(separator: ",")
        shot.arguments = ["-x", "-R" + area, output.appendingPathComponent("wide-toolbar.png").path]
        try shot.run()
        shot.waitUntilExit()
        try require(shot.terminationStatus == 0, "Could not capture the toolbar")
    }
    steps.append(["wide_controls": toolbar().map { "\(role($0)) \(name($0))" }])
    let all = try awaitState("the toolbar does not have every button at \(layout.wide) points") { () -> [String: Bool]? in
        let now = buttons()
        return Set(now.keys) == Set(layout.groups.flatMap(\.1)) && now["Extract"] == true ? now : nil
    }
    if !layout.free { try require(all["Save"] == false, "Save is enabled, with nothing to save") }
    steps.append(["width": layout.wide, "buttons": all])

    for width in [1050.0, 900.0, 1050.0] {
        try resize(width)
        let visible = buttons()
        steps.append(["measured_width": width, "visible_buttons": visible, "overflow": overflowButton() != nil])
        let hidden = try layout.hidden(at: width, visible: Set(visible.keys))
        if hidden.isEmpty {
            try require(overflowButton() == nil && visible == all, "Unexpected overflow or button state at \(width)")
            continue
        }
        try click(awaitState("the toolbar has no overflow button") { overflowButton() })
        let menu = try awaitState("the overflow menu did not open", timeout: 5) { overflowMenu() }
        var found: [String: [String: Bool]] = [:]
        for item in elements(menu) {
            let parts = elements(item).first.map(elements) ?? []
            if layout.free && name(item) == "View" && parts.isEmpty {
                found["View"] = ["View": enabled(item)]
            } else {
                found[name(item)] = Dictionary(parts.map { (name($0), enabled($0)) }, uniquingKeysWith: { $0 && $1 })
            }
        }
        try closeMenu()
        let expected = Dictionary(uniqueKeysWithValues: hidden.map { group in
            (group.0, Dictionary(uniqueKeysWithValues: group.1.map { ($0, all[$0] ?? false) }))
        })
        steps.append(["width": width, "buttons": visible, "menu": found, "expected": expected])
        if found != expected { failures.append("at \(width) points the menu has \(found), not \(expected)") }
    }
}

/// M06. Navigate the real AppKit menu from Search. Never send Return
/// until AX confirms the exact enabled command and its parent group.
func checkKeyboardMenu() throws {
    let original = try Data(contentsOf: archive)
    func press(_ code: CGKeyCode, _ flags: CGEventFlags = []) throws {
        try require(process.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == process.processIdentifier,
                    "ArcForge lost focus in the overflow menu")
        key(code, flags)
    }
    func expect(_ place: String) throws {
        _ = try awaitState("Keyboard focus did not reach \(place)", timeout: 4) {
            focusPlace() == place ? true : nil
        }
    }
    func highlight(_ title: String, in menu: AXUIElement) throws -> AXUIElement {
        for attempt in 0...8 {
            let selected = elements(menu).first { (attribute($0, "AXSelected") as? NSNumber)?.boolValue == true }
            if let selected, name(selected) == title && enabled(selected) { return selected }
            if attempt < 8 { try press(125) }
        }
        throw Failure("Down did not highlight \(title)")
    }
    try resize(900)
    try press(3, .maskCommand)
    try expect("toolbar search")
    try press(48)
    try expect("overflow button")
    try press(49)
    _ = try awaitState("Space did not open More") { overflowMenu() }
    try press(53)
    _ = try awaitState("Escape did not dismiss More") { overflowMenu() == nil ? true : nil }
    try expect("overflow button")
    try press(48)
    try expect("archive list")
    try press(125)
    try expect("archive list")
    try press(48, .maskShift)
    try expect("overflow button")
    try press(49)
    let root = try awaitState("Space did not reopen More") { overflowMenu() }
    let group = try highlight("Archive", in: root)
    try press(124)
    let submenu = try awaitState("Right did not expose the archive commands") {
        elements(group).first { role($0) == "AXMenu" && bounds($0) != nil }
    }
    _ = try highlight("Test", in: submenu)
    try press(36)
    _ = try awaitState("The overflow command did not verify Overflow.zip") { () -> Bool? in
        guard let document = window(), overflowMenu() == nil else { return nil }
        let sheets = attribute(document, "AXSheets") as? [AXUIElement] ?? elements(document).filter { role($0) == "AXSheet" }
        return sheets.flatMap(descendants).contains { node in
            [name(node), attribute(node, "AXValue") as? String ?? ""].contains("The entry in “Overflow.zip” is intact.")
        } ? true : nil
    }
    try press(36)
    let after = try Data(contentsOf: archive)
    try require(after == original, "Test modified Overflow.zip")
    steps.append(["width": 900, "keyboard_command": "Archive > Test", "verified": true,
                  "escape_focus": "overflow button", "source_unchanged": true])
}

for navigation in [true, false] {
    do {
        try setKeyboardNavigation(navigation)
        try start()
        if navigation { try checkMenu() }
        try checkTab(navigation: navigation)
        if navigation && environment["ARCFORGE_WORKSPACE_MENU"] == "1" { try checkKeyboardMenu() }
    } catch { failures.append("\(error)") }
    quit()
}
let report: [String: Any] = [
    "source_commit": revision, "variant": variant,
    "preferred_pane_widths": [230, 422],
    "check": "The toolbar's overflow menu, the buttons that are not in the toolbar, and Tab through the toolbar's end",
    "macos": ProcessInfo.processInfo.operatingSystemVersionString,
    "steps": steps,
    "failures": failures,
    "result": failures.isEmpty ? "passed" : "failed",
]
let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
try bytes.write(to: output.appendingPathComponent("report.json"))
print(String(decoding: bytes, as: UTF8.self))
exit(failures.isEmpty ? 0 : 1)
