// Does ArcForge report its focused element after every start on macOS?
//
// Usage on a hosted runner: probe_macos_start_focus APP ARCHIVE OUTPUT
//
// Each case starts ArcForge several times. A start is asked for its focused
// element with the list in front, after a click on a row, with the name
// field open, and after a switch to Finder and back. The cases differ in how
// ArcForge starts and in how early the first accessibility request comes.

import AppKit
import ApplicationServices
import Foundation

struct ProbeError: Error, CustomStringConvertible { let description: String }

func pause(_ seconds: TimeInterval) { RunLoop.current.run(until: Date().addingTimeInterval(seconds)) }

func read(_ node: AXUIElement, _ name: String) -> (code: Int32, value: CFTypeRef?) {
    var value: CFTypeRef?
    let code = AXUIElementCopyAttributeValue(node, name as CFString, &value)
    return (code.rawValue, value)
}
func text(_ node: AXUIElement, _ name: String) -> String { read(node, name).value as? String ?? "" }
func element(_ node: AXUIElement, _ name: String) -> AXUIElement? {
    guard let value = read(node, name).value, CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
    return (value as! AXUIElement)
}
func all(_ root: AXUIElement) -> [AXUIElement] {
    var (found, next) = ([root], 0)
    while next < found.count && found.count < 1500 {
        found += read(found[next], "AXChildren").value as? [AXUIElement] ?? []
        next += 1
    }
    return found
}
func title(_ node: AXUIElement) -> String {
    let name = text(node, "AXTitle")
    return name.isEmpty ? text(node, "AXDescription") : name
}

let arguments = CommandLine.arguments
/// A plain NSAlert with the accessory view of ArcForge's alerts with a list.
/// Is a keyboard trap there ArcForge's or AppKit's?
func nativeAlert(_ lines: Int, _ buttons: [String]) -> Never {
    let application = NSApplication.shared
    application.setActivationPolicy(.regular)
    let window = NSWindow(contentRect: NSRect(x: 300, y: 300, width: 700, height: 500), styleMask: [.titled], backing: .buffered, defer: false)
    window.title = "Native alert"
    window.makeKeyAndOrderFront(nil)
    let alert = NSAlert()
    alert.messageText = "Native alert"
    buttons.forEach { alert.addButton(withTitle: $0) }
    let frame = NSRect(x: 0, y: 0, width: 460, height: min(max(Double(lines) * 21 + 14, 64), 250))
    let scroll = NSScrollView(frame: frame)
    scroll.hasVerticalScroller = true
    scroll.autohidesScrollers = true
    let view = NSTextView(frame: frame)
    view.setAccessibilityLabel("Details")
    view.isEditable = false
    view.isSelectable = true
    view.isVerticallyResizable = true
    view.isHorizontallyResizable = false
    view.maxSize = NSSize(width: 460, height: 1_000_000)
    view.string = (1...lines).map { "Line \($0)" }.joined(separator: "\n")
    scroll.documentView = view
    alert.accessoryView = scroll
    alert.beginSheetModal(for: window) { _ in }
    application.activate(ignoringOtherApps: true)
    application.run()
    exit(0)
}
if arguments.count > 3, arguments[1] == "--native-alert", ProcessInfo.processInfo.environment["RUNNER_ENVIRONMENT"] == "github-hosted" {
    nativeAlert(Int(arguments[2]) ?? 1, Array(arguments.dropFirst(3)))
}
guard arguments.count == 4, ProcessInfo.processInfo.environment["RUNNER_ENVIRONMENT"] == "github-hosted" else {
    fputs("Pass the app, the archive and the output directory on a hosted runner\n", stderr)
    exit(2)
}
let app = URL(fileURLWithPath: arguments[1])
let archive = arguments[2]
let output = URL(fileURLWithPath: arguments[3], isDirectory: true)
NSApplication.shared.setActivationPolicy(.accessory)

func press(_ key: CGKeyCode) {
    for down in [true, false] {
        CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: down)?.post(tap: .cghidEventTap)
        pause(0.04)
    }
}
func click(_ point: CGPoint) {
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left)?.post(tap: .cghidEventTap)
        pause(0.06)
    }
}
func center(_ node: AXUIElement) -> CGPoint? {
    var (origin, size) = (CGPoint.zero, CGSize.zero)
    guard let position = read(node, "AXPosition").value, let extent = read(node, "AXSize").value,
          AXValueGetValue(position as! AXValue, .cgPoint, &origin), AXValueGetValue(extent as! AXValue, .cgSize, &size) else { return nil }
    return CGPoint(x: origin.x + min(size.width / 2, 60), y: origin.y + size.height / 2)
}
func shoot(_ name: String) {
    let tool = Process()
    tool.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    tool.arguments = ["-x", output.appendingPathComponent(name + ".png").path]
    try? tool.run()
    tool.waitUntilExit()
}

var launches: [[String: Any]] = []
var number = 0

/// One start. `open` uses Launch Services, as a user does.
func start(_ name: String, open: Bool, activate: Bool, quiet: TimeInterval) throws {
    number += 1
    let home = output.appendingPathComponent("settings-\(number)", isDirectory: true)
    try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
    let settings: [String: Any] = ["appearance": "light", "favorites_visible": false, "window": ["width": 900, "height": 660]]
    try JSONSerialization.data(withJSONObject: settings).write(to: home.appendingPathComponent("settings.json"))
    let process = Process()
    if open {
        process.executableURL = URL(fileURLWithPath: "/usr/bin/open")
        process.arguments = ["-n", "-a", app.path, "--env", "ARCFORGE_PORTABLE_HOME=\(home.path)", "--args", archive]
    } else {
        process.executableURL = app.appendingPathComponent("Contents/MacOS/arcforge")
        process.arguments = [archive]
        process.environment = ProcessInfo.processInfo.environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { _, new in new }
    }
    let begin = Date()
    try process.run()
    var running: NSRunningApplication?
    while running == nil && Date().timeIntervalSince(begin) < 15 {
        pause(0.03)
        running = open ? NSWorkspace.shared.runningApplications.first { $0.executableURL?.lastPathComponent == "arcforge" && !$0.isTerminated }
            : NSRunningApplication(processIdentifier: process.processIdentifier)
    }
    guard let running else { throw ProbeError(description: "ArcForge did not start") }
    defer {
        running.forceTerminate()
        while !running.isTerminated && Date().timeIntervalSince(begin) < 90 { pause(0.1) }
        pause(0.5)
    }
    let ax = AXUIElementCreateApplication(running.processIdentifier)
    AXUIElementSetMessagingTimeout(ax, 2)
    var entry: [String: Any] = ["case": name, "launch": number]
    if activate && quiet > 0 { _ = running.activate() }
    if quiet > 0 { pause(quiet) }
    while read(ax, "AXMainWindow").code != 0 && Date().timeIntervalSince(begin) < 20 {
        if activate { _ = running.activate() }
        pause(0.12)
    }
    entry["seconds_to_window"] = (Date().timeIntervalSince(begin) * 100).rounded() / 100
    var steps: [[String: Any]] = []
    @discardableResult
    func look(_ step: String) -> Bool {
        let focus = read(ax, "AXFocusedUIElement")
        let focused = element(ax, "AXFocusedUIElement")
        let window = element(ax, "AXMainWindow")
        let nodes = window.map(all) ?? []
        let saying = nodes.filter { read($0, "AXFocused").value as? Bool == true }.map { text($0, "AXRole") + " " + title($0) }
        steps.append([
            "step": step, "focus_code": focus.code,
            "focus": focused.map { text($0, "AXRole") + " " + title($0) + " " + text($0, "AXValue") } ?? "none",
            "focused_window_code": read(ax, "AXFocusedWindow").code,
            "app_frontmost": NSWorkspace.shared.frontmostApplication?.processIdentifier == running.processIdentifier,
            "app_active": running.isActive,
            "elements_with_AXFocused": saying,
            "name_field_in_the_tree": nodes.contains { text($0, "AXRole") == "AXTextField" && text($0, "AXValue") == "notes.txt" },
        ])
        return focused != nil
    }
    func row() -> AXUIElement? {
        element(ax, "AXMainWindow").map(all)?.first { text($0, "AXRole") == "AXRow" && title($0).hasPrefix("notes.txt") }
    }
    while row() == nil && Date().timeIntervalSince(begin) < 25 { pause(0.2) }
    pause(1)
    var found = [look("after the start")]
    if let point = row().flatMap(center) {
        click(point)
        pause(0.8)
        found.append(look("a row clicked"))
        press(36)
        pause(1.2)
        found.append(look("Return, the name field is open"))
    } else { entry["error"] = "no row notes.txt" }
    if found.contains(false) || launches.isEmpty { shoot("launch-\(number)") }
    NSWorkspace.shared.runningApplications.first { $0.bundleIdentifier == "com.apple.finder" }?.activate()
    pause(1.5)
    look("Finder in front")
    _ = running.activate()
    pause(1.5)
    look("back from Finder")
    entry["focus_missing"] = found.contains(false)
    entry["steps"] = steps
    launches.append(entry)
    print("\(name) #\(number): window after \(entry["seconds_to_window"] ?? "") s, " + steps.map { "\($0["step"]!): \($0["focus"]!)" }.joined(separator: " | "))
}

/// What does a focus request on the archive list do, as VoiceOver sends it
/// when its cursor comes to a native list (#753)? A row is selected, and the
/// keyboard is in Search Files, or on a button that ArcForge draws.
func listFocus(_ from: String, selectRow: Bool) throws -> [String: Any] {
    let home = output.appendingPathComponent("settings-list-\(from)-\(selectRow)", isDirectory: true)
    try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
    try JSONSerialization.data(withJSONObject: ["appearance": "light"]).write(to: home.appendingPathComponent("settings.json"))
    let process = Process()
    process.executableURL = app.appendingPathComponent("Contents/MacOS/arcforge")
    process.arguments = [archive]
    process.environment = ProcessInfo.processInfo.environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { _, new in new }
    try process.run()
    defer { process.terminate(); process.waitUntilExit(); pause(0.5) }
    let ax = AXUIElementCreateApplication(process.processIdentifier)
    AXUIElementSetMessagingTimeout(ax, 2)
    func nodes() -> [AXUIElement] { element(ax, "AXMainWindow").map(all) ?? [] }
    func rows() -> [AXUIElement] {
        nodes().first { text($0, "AXRole") == "AXOutline" && title($0) == "Archive contents" }.map(all)?.filter { text($0, "AXRole") == "AXRow" } ?? []
    }
    let begin = Date()
    while rows().isEmpty && Date().timeIntervalSince(begin) < 25 { pause(0.3) }
    _ = NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
    pause(1.5)
    var steps: [[String: Any]] = []
    func look(_ step: String, _ more: [String: Any] = [:]) {
        let focused = element(ax, "AXFocusedUIElement")
        let found = nodes()
        let list = found.first { text($0, "AXRole") == "AXOutline" && title($0) == "Archive contents" }
        func flag(_ node: AXUIElement?) -> String { node.map { "\(read($0, "AXFocused").value as? Bool as Any? ?? "no value")" } ?? "no element" }
        steps.append(["step": step, "focus": focused.map { text($0, "AXRole") + " " + title($0) } ?? "none",
                      "AXFocused of the focused element": flag(focused), "AXFocused of the list": flag(list),
                      "elements with AXFocused": found.filter { read($0, "AXFocused").value as? Bool == true }.map { text($0, "AXRole") + " " + title($0) },
                      "selected": rows().filter { read($0, "AXSelected").value as? Bool == true }.map(title)].merging(more) { _, new in new })
    }
    if selectRow, let point = rows().first(where: { title($0).hasPrefix("other.txt") }).flatMap(center) { click(point); pause(1.2) }
    look("start")
    if from == "Search Files" {
        if let point = nodes().first(where: { title($0) == "Search Files" }).flatMap(center) { click(point) }
    } else if let button = nodes().first(where: { text($0, "AXRole") == "AXButton" && title($0) == from }) {
        look("the button gets the request", ["code": AXUIElementSetAttributeValue(button, "AXFocused" as CFString, kCFBooleanTrue).rawValue])
    } else { look("no \(from)") }
    pause(0.8)
    look("the keyboard on \(from)")
    if let list = nodes().first(where: { text($0, "AXRole") == "AXOutline" && title($0) == "Archive contents" }) {
        var settable = DarwinBoolean(false)
        let asked = AXUIElementIsAttributeSettable(list, "AXFocused" as CFString, &settable).rawValue
        let code = AXUIElementSetAttributeValue(list, "AXFocused" as CFString, kCFBooleanTrue).rawValue
        pause(0.8)
        look("AXFocused set on the list", ["code": code, "settable_code": asked, "settable": settable.boolValue])
    }
    press(125)
    pause(0.8)
    look("Down")
    press(125)
    pause(0.8)
    look("Down")
    return ["from": from, "steps": steps]
}
/// Load Full Preview goes away when it is pressed: where is the keyboard
/// then, and where do Down, Tab and Shift-Tab go? `keys` follow the preview.
/// With `place`, a click on another part of the Inspector instead: the
/// drawn button of the metadata section, which stays, or an empty place.
func previewFocus(_ large: String, _ keys: [(CGKeyCode, Bool, String)], pointer: Bool, place: String? = nil) throws -> [String: Any] {
    let home = output.appendingPathComponent("settings-preview", isDirectory: true)
    try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
    try JSONSerialization.data(withJSONObject: ["appearance": "light"]).write(to: home.appendingPathComponent("settings.json"))
    let process = Process()
    process.executableURL = app.appendingPathComponent("Contents/MacOS/arcforge")
    process.arguments = [large]
    process.environment = ProcessInfo.processInfo.environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { _, new in new }
    try process.run()
    defer { process.terminate(); process.waitUntilExit(); pause(0.5) }
    let ax = AXUIElementCreateApplication(process.processIdentifier)
    AXUIElementSetMessagingTimeout(ax, 2)
    func nodes() -> [AXUIElement] { element(ax, "AXMainWindow").map(all) ?? [] }
    func rows() -> [AXUIElement] {
        nodes().first { text($0, "AXRole") == "AXOutline" && title($0) == "Archive contents" }.map(all)?.filter { text($0, "AXRole") == "AXRow" } ?? []
    }
    let begin = Date()
    while rows().isEmpty && Date().timeIntervalSince(begin) < 25 { pause(0.3) }
    _ = NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
    pause(1.5)
    var steps: [[String: Any]] = []
    func look(_ step: String, _ more: [String: Any] = [:]) {
        let answer = read(ax, "AXFocusedUIElement")
        let focused = element(ax, "AXFocusedUIElement")
        let found = nodes()
        steps.append(["step": step, "focus": focused.map { text($0, "AXRole") + " " + title($0) } ?? "none", "focus_code": answer.code,
                      "selected": rows().filter { read($0, "AXSelected").value as? Bool == true }.map(title),
                      "elements with AXFocused": found.filter { read($0, "AXFocused").value as? Bool == true }.map { text($0, "AXRole") + " " + title($0) },
                      "preview_shown": found.contains { (text($0, "AXValue") + title($0)).contains("Large.txt for the focus") }]
            .merging(more) { _, new in new })
    }
    if let point = rows().first(where: { title($0).hasPrefix("Large.txt") }).flatMap(center) { click(point); pause(1.5) }
    look("start")
    guard let button = nodes().first(where: { text($0, "AXRole") == "AXButton" && title($0) == "Load Full Preview" }) else {
        return ["error": "no Load Full Preview", "steps": steps]
    }
    if let place {
        var point: CGPoint?
        if place == "empty", let pane = nodes().first(where: { text($0, "AXRole") == "AXGroup" && title($0) == "Inspector" }) {
            var (origin, size) = (CGPoint.zero, CGSize.zero)
            if let at = read(pane, "AXPosition").value, let extent = read(pane, "AXSize").value {
                AXValueGetValue(at as! AXValue, .cgPoint, &origin)
                AXValueGetValue(extent as! AXValue, .cgSize, &size)
                point = CGPoint(x: origin.x + size.width / 2, y: origin.y + size.height - 40)
            }
        } else { point = nodes().first(where: { title($0).hasPrefix(place) }).flatMap(center) }
        guard let point else { return ["error": "no \(place)", "steps": steps] }
        var hit: AXUIElement?
        AXUIElementCopyElementAtPosition(ax, Float(point.x), Float(point.y), &hit)
        look("before the click", ["under the pointer": hit.map { text($0, "AXRole") + " " + title($0) } ?? "nothing"])
        click(point)
    } else if pointer, let point = center(button) {
        click(point)
    } else {
        let code = AXUIElementSetAttributeValue(button, "AXFocused" as CFString, kCFBooleanTrue).rawValue
        pause(0.8)
        look("Load Full Preview gets the focus", ["code": code])
        press(49)
    }
    for wait in [0.2, 0.6, 2.0, 3.0] { pause(wait); look("\(place.map { "click on " + $0 } ?? (pointer ? "click" : "Space")), then \(wait) s later") }
    shoot("preview-\(place.map { String($0.prefix(8)) } ?? (pointer ? "click" : "space"))-\(keys.map { $0.2 }.joined())")
    for (code, shift, name) in keys {
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
            event?.flags = shift ? .maskShift : []
            event?.post(tap: .cghidEventTap)
            pause(0.04)
        }
        pause(0.8)
        look(name)
    }
    return ["pressed_with": place.map { "click on " + $0 } ?? (pointer ? "click" : "Space"), "steps": steps]
}
func keyPress(_ code: CGKeyCode, _ flags: CGEventFlags) {
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
        pause(0.04)
    }
}
/// Tab, Escape and Return in an alert with a list. `place` is the native
/// alert, Settings > Command Availability…, or the review of New Archive.
func alertKeys(_ place: String, _ buttons: [String], _ keys: [(String, CGKeyCode, CGEventFlags)]) throws -> [String: Any] {
    let process = Process()
    let checkReview = ProcessInfo.processInfo.environment["FOCUS_PART"] == "review-keys"
    let destination = output.appendingPathComponent("Extracted \(UUID().uuidString)", isDirectory: true)
    let native = place.hasPrefix("native")
    if native {
        process.executableURL = URL(fileURLWithPath: CommandLine.arguments[0])
        process.arguments = ["--native-alert", place.filter(\.isNumber)] + buttons
    } else {
        let home = output.appendingPathComponent("settings-alert-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        process.executableURL = app.appendingPathComponent("Contents/MacOS/arcforge")
        process.arguments = [archive]
        process.environment = ProcessInfo.processInfo.environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { _, new in new }
    }
    try process.run()
    defer { process.terminate(); process.waitUntilExit(); pause(0.4) }
    let ax = AXUIElementCreateApplication(process.processIdentifier)
    AXUIElementSetMessagingTimeout(ax, 2)
    func everything() -> [AXUIElement] {
        var windows = read(ax, "AXWindows").value as? [AXUIElement] ?? []
        if let front = element(ax, "AXFocusedWindow"), !windows.contains(where: { CFEqual($0, front) }) { windows.append(front) }
        return windows.flatMap(all)
    }
    func sheet() -> AXUIElement? {
        everything().first { node in text(node, "AXRole") == "AXSheet" && all(node).contains { title($0) == buttons[0] } }
    }
    func wait(_ seconds: TimeInterval, _ ready: () -> Bool) -> Bool {
        let until = Date().addingTimeInterval(seconds)
        while Date() < until { if ready() { return true }; pause(0.2) }
        return false
    }
    func pressButton(_ name: String) -> Bool {
        guard wait(6, { everything().contains { text($0, "AXRole") == "AXButton" && title($0) == name } }),
              let button = everything().first(where: { text($0, "AXRole") == "AXButton" && title($0) == name }) else { return false }
        // The answer can be late when the press opens an alert.
        _ = AXUIElementPerformAction(button, "AXPress" as CFString)
        return true
    }
    func names() -> String { everything().filter { text($0, "AXRole") == "AXButton" }.map(title).filter { !$0.isEmpty }.joined(separator: ", ") }
    _ = wait(20) { native ? sheet() != nil : everything().contains { text($0, "AXRole") == "AXRow" && title($0).hasPrefix("notes.txt") } }
    _ = NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
    pause(1.2)
    if place == "Command Availability" {
        keyPress(43, .maskCommand)
        guard pressButton("Command Availability…") else { return ["place": place, "error": "no Command Availability…, buttons \(names())"] }
    } else if place == "New Archive, contents" {
        keyPress(45, .maskCommand)
        guard pressButton("Add Files…") else { return ["place": place, "error": "no Add Files…, buttons \(names())"] }
        guard wait(8, { names().contains("Open") }) else { return ["place": place, "error": "no Open panel, buttons \(names())"] }
        pause(1)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(archive, forType: .string)
        keyPress(5, [.maskCommand, .maskShift]); pause(1.2)
        keyPress(9, .maskCommand); pause(0.8)
        keyPress(36, []); pause(1.5)
        keyPress(36, []); pause(1.5)
        if sheet() == nil, !pressButton("Review Contents…") { return ["place": place, "error": "no Review Contents…, buttons \(names())"] }
    } else if place == "extraction, metadata" {
        keyPress(15, .maskCommand)
        guard wait(8, { names().contains("New Folder") }) else { return ["place": place, "error": "no folder panel, buttons \(names())"] }
        pause(1)
        if checkReview {
            try FileManager.default.createDirectory(at: destination, withIntermediateDirectories: false)
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(destination.path, forType: .string)
            keyPress(5, [.maskCommand, .maskShift]); pause(1)
            keyPress(9, .maskCommand); pause(0.6)
            keyPress(36, []); pause(1.2)
        }
        keyPress(36, []); pause(1.5)
        guard wait(8, { names().contains("Continue…") }) else { return ["place": place, "error": "no options, buttons \(names())"] }
        keyPress(36, []); pause(1)
        guard pressButton("Review Metadata…") else { return ["place": place, "error": "no Review Metadata…, buttons \(names())"] }
        pause(1)
    }
    guard wait(8, { sheet() != nil }) else { return ["place": place, "error": "the alert did not open, buttons \(names())"] }
    pause(0.8)
    func focus() -> String { element(ax, "AXFocusedUIElement").map { text($0, "AXRole") + " " + title($0) } ?? "none" }
    var steps: [String] = ["open: \(focus())"]
    let controlNames = sheet().map(all)?.filter { ["AXButton", "AXTextArea"].contains(text($0, "AXRole")) && !title($0).isEmpty }.map { text($0, "AXRole") + " " + title($0) } ?? []
    let prefix = "\(place.split(separator: " ")[0])-\(keys.count)"
    if checkReview { shoot("\(prefix)-ready") }
    for (name, code, flags) in keys {
        if name == "to Details" {
            var tabs = 0
            while tabs < 9 && !focus().hasPrefix("AXTextArea") { keyPress(48, []); pause(0.4); tabs += 1 }
            steps.append("\(tabs) Tabs: \(focus())")
            continue
        }
        keyPress(code, flags)
        pause(0.5)
        if checkReview { shoot("\(prefix)-\(name)") }
        var open = sheet() != nil
        if name == "Tab" || name == "Shift-Tab" || !open {
            steps.append("\(name): \(open ? focus() : "CLOSED, " + focus())")
        } else {
            let soon = focus(), pressed = Date()
            open = !wait(4, { sheet() == nil })
            steps.append("\(name): " + (open ? "open after 4.5 s, \(focus())" : String(format: "CLOSED after %.1f s, 0.5 s after the key %@, now %@", Date().timeIntervalSince(pressed) + 0.5, soon, focus())))
        }
        if !open { break }
    }
    var result: [String: Any] = ["place": place, "buttons": buttons, "controls": controlNames, "steps": steps]
    if checkReview {
        result["confirmed"] = wait(4) {
            guard process.isRunning, sheet() == nil else { return false }
            switch place {
            case "Command Availability":
                return everything().contains { title($0) == "Command Availability…" }
            case "New Archive, contents":
                return everything().contains { text($0, "AXRole") == "AXSheet" && all($0).contains { title($0) == "Save" } }
            default:
                let files = FileManager.default.enumerator(at: destination, includingPropertiesForKeys: nil)
                let notes = (files?.allObjects as? [URL])?.first { $0.lastPathComponent == "notes.txt" }
                return notes.flatMap { try? Data(contentsOf: $0) } == Data("Synthetic entry.\n".utf8)
            }
        }
        if result["confirmed"] as? Bool != true { result["remaining_buttons"] = names() }
    }
    return result
}
// Unlike the exploratory "alert" matrix below, one unintended keystroke or
// a missing sheet fails this packaged-app replay. Use a disposable runner.
if ProcessInfo.processInfo.environment["FOCUS_PART"] == "review-keys" {
    guard ProcessInfo.processInfo.environment["GITHUB_ACTIONS"] == "true" else {
        throw ProbeError(description: "Run the review key check on a hosted runner")
    }
    let fromList = ("to Details", CGKeyCode(48), CGEventFlags())
    let tab = ("Tab", CGKeyCode(48), CGEventFlags())
    let back = ("Shift-Tab", CGKeyCode(48), CGEventFlags.maskShift)
    let enter = ("Return", CGKeyCode(36), CGEventFlags())
    var results: [[String: Any]] = []
    var failures = 0
    for navigation in [false, true] {
        let defaults = Process()
        defaults.executableURL = URL(fileURLWithPath: "/usr/bin/defaults")
        defaults.arguments = ["write", "-g", "AppleKeyboardUIMode", "-int", navigation ? "2" : "0"]
        try defaults.run()
        defaults.waitUntilExit()
        guard defaults.terminationStatus == 0 else { throw ProbeError(description: "Keyboard setting failed") }
        pause(0.5)
        for (place, action) in [("Command Availability", "Done"),
                                ("New Archive, contents", "Choose Destination…"),
                                ("extraction, metadata", "Extract with Metadata")] {
            let keys = navigation ? [fromList, tab, back, enter] : [enter]
            var result = try alertKeys(place, [action], keys)
            result["keyboard_navigation"] = navigation
            let steps = result["steps"] as? [String] ?? []
            let startsInList = steps.first == "open: AXTextArea Details"
            let traversed = steps.count == 5 && steps[1].hasSuffix("Tabs: AXTextArea Details")
                && steps[2].hasPrefix("Tab: AXButton ") && steps[3] == "Shift-Tab: AXTextArea Details"
            let passed = (navigation ? traversed : startsInList && steps.count == 2)
                && steps.last?.hasPrefix("Return: CLOSED") == true && result["confirmed"] as? Bool == true
            result["passed"] = passed
            if !passed { failures += 1 }
            results.append(result)
            print("\(place) \(navigation): \(result["error"] ?? steps.joined(separator: " > ")) confirmed \(result["confirmed"] ?? false)")
        }
    }
    let data = try JSONSerialization.data(withJSONObject: [
        "platform": ProcessInfo.processInfo.operatingSystemVersionString, "alerts": results,
        "package_source": ProcessInfo.processInfo.environment["PACKAGE_COMMIT"] ?? "",
        "driver_source": ProcessInfo.processInfo.environment["GITHUB_SHA"] ?? ""
    ], options: [.prettyPrinted, .sortedKeys])
    try data.write(to: output.appendingPathComponent("review-keys.json"))
    exit(failures == 0 ? 0 : 1)
}
if ProcessInfo.processInfo.environment["FOCUS_PART"] == "alert" {
    func set(_ mode: [String]) {
        let tool = Process()
        tool.executableURL = URL(fileURLWithPath: "/usr/bin/defaults")
        tool.arguments = mode
        try? tool.run()
        tool.waitUntilExit()
        pause(0.5)
    }
    let tab = ("Tab", CGKeyCode(48), CGEventFlags()), back = ("Shift-Tab", CGKeyCode(48), CGEventFlags.maskShift)
    let escape = ("Escape", CGKeyCode(53), CGEventFlags()), enter = ("Return", CGKeyCode(36), CGEventFlags())
    let period = ("Command-period", CGKeyCode(47), CGEventFlags.maskCommand)
    var results: [[String: Any]] = []
    for access in [true, false] {
        access ? set(["write", "-g", "AppleKeyboardUIMode", "-int", "2"]) : set(["delete", "-g", "AppleKeyboardUIMode"])
        for (place, buttons) in [("Command Availability", ["Done"]), ("native, 60 lines", ["Done"]), ("native, 1 line", ["Done"]),
                                 ("New Archive, contents", ["Choose Destination…"]), ("extraction, metadata", ["Extract"]),
                                 ("native, 60 lines", ["Choose Destination…", "Options…", "Cancel"])] {
            let there = ("to Details", CGKeyCode(48), CGEventFlags())
            let always = [Array(repeating: tab, count: 7) + Array(repeating: back, count: 4), [there, enter, enter], [there, escape, period]]
            for keys in access ? always + [[there, tab, tab, enter, enter], [escape], [enter]] : always {
                do {
                    var result = try alertKeys(place, buttons, keys)
                    result["keyboard_navigation"] = access
                    results.append(result)
                    print("navigation \(access ? "on" : "off") | \(place) \(buttons) | \(result["error"] ?? (result["steps"] as? [String] ?? []).joined(separator: " > "))")
                } catch { print("\(place): \(error)") }
            }
        }
    }
    let data = try JSONSerialization.data(withJSONObject: ["platform": ProcessInfo.processInfo.operatingSystemVersionString, "alerts": results],
                                          options: [.prettyPrinted, .sortedKeys])
    try data.write(to: output.appendingPathComponent("alert-keys.json"))
    exit(0)
}
if ProcessInfo.processInfo.environment["FOCUS_PART"] == "preview" {
    let large = output.appendingPathComponent("Large file.zip").path
    var results: [[String: Any]] = []
    typealias Keys = [(CGKeyCode, Bool, String)]
    let cases: [(Keys, Bool, String?)] = [
        ([(125, false, "Down"), (48, false, "Tab")], false, nil),
        ([(48, true, "Shift-Tab"), (125, false, "Down")], false, nil),
        ([(125, false, "Down"), (48, false, "Tab")], true, nil),
        ([(125, false, "Down"), (48, false, "Tab")], true, "Filename and archive metadata"),
        ([(125, false, "Down"), (48, false, "Tab")], true, "empty"),
    ]
    for (keys, pointer, place) in cases {
        do { results.append(try previewFocus(large, keys, pointer: pointer, place: place)) } catch { results.append(["error": String(describing: error)]) }
    }
    let data = try JSONSerialization.data(withJSONObject: ["platform": ProcessInfo.processInfo.operatingSystemVersionString, "preview_focus": results],
                                          options: [.prettyPrinted, .sortedKeys])
    try data.write(to: output.appendingPathComponent("preview-focus.json"))
    // After Space or the click the Inspector has the keyboard (#762). Tab
    // goes on in it, and Down leaves the selection of the list.
    var faults: [String] = []
    for result in results {
        let name = result["pressed_with"] as? String ?? "?"
        guard let steps = result["steps"] as? [[String: Any]], result["error"] == nil else {
            faults.append("\(name): \(result["error"] ?? "no steps")")
            continue
        }
        for step in steps {
            let (key, focus) = (step["step"] as? String ?? "", step["focus"] as? String ?? "")
            print("\(name) | \(key) | \(focus) | selected \(step["selected"] ?? "")")
            if focus == "none" { faults.append("\(name), \(key): no element has the focus") }
            if key.contains("s later") && focus != "AXGroup Inspector" { faults.append("\(name), \(key): the focus is on \(focus)") }
            if key == "Tab" && ["none", "AXGroup Inspector", "AXTextField Search Files"].contains(focus) {
                faults.append("\(name): Tab goes to \(focus)")
            }
        }
    }
    faults.forEach { fputs($0 + "\n", stderr) }
    exit(faults.isEmpty ? 0 : 1)
}
if ProcessInfo.processInfo.environment["FOCUS_PART"] == "list" {
    var results: [[String: Any]] = []
    for (from, selectRow) in [("Search Files", true), ("Search Files", false), ("Open Preview Window", true), ("Search Files", true)] {
        do { results.append(try listFocus(from, selectRow: selectRow)) } catch { results.append(["from": from, "error": String(describing: error)]) }
    }
    let data = try JSONSerialization.data(withJSONObject: ["platform": ProcessInfo.processInfo.operatingSystemVersionString, "list_focus": results],
                                          options: [.prettyPrinted, .sortedKeys])
    try data.write(to: output.appendingPathComponent("list-focus.json"))
    print(String(decoding: data, as: UTF8.self))
    exit(0)
}

// Before the fix a process started directly missed the focus in 4 of 16
// starts on macOS 26 and in none on macOS 15, so macOS 26 gets more rounds.
for round in 1...(ProcessInfo.processInfo.operatingSystemVersion.majorVersion >= 26 ? 16 : 6) {
    for (name, open, activate, quiet) in [
        ("process, asked and activated at once", false, true, 0),
        ("process, activated once, not asked for 5 s", false, true, 5),
        ("Launch Services, not asked for 5 s", true, false, 5),
    ] as [(String, Bool, Bool, TimeInterval)] {
        do { try start(name, open: open, activate: activate, quiet: quiet) } catch {
            launches.append(["case": name, "launch": number, "round": round, "error": String(describing: error)])
            print("\(name) #\(number): \(error)")
        }
    }
}
let cases = Dictionary(grouping: launches) { $0["case"] as? String ?? "" }
let summary = cases.mapValues { starts -> [String: Int] in
    ["starts": starts.count, "focus_missing": starts.filter { $0["focus_missing"] as? Bool == true }.count,
     "errors": starts.filter { $0["error"] != nil }.count]
}
let report: [String: Any] = ["platform": ProcessInfo.processInfo.operatingSystemVersionString, "summary": summary, "launches": launches]
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys]).write(to: output.appendingPathComponent("start-focus.json"))
print(summary)
let failed = launches.filter { $0["focus_missing"] as? Bool != false }.count
if failed > 0 {
    fputs("\(failed) of \(launches.count) starts report no focused element\n", stderr)
    exit(1)
}
