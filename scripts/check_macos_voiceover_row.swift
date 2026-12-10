// Ask VoiceOver what it says while the keyboard drives ArcForge (#41).
//
// Opens a small ZIP with a folder, starts VoiceOver and sends Quartz key
// events: arrow keys on the archive rows, the Tab trail through the list,
// VO-Space on a folder's disclosure triangle, the rotor, View > Sort By and
// a VO-Right sweep across the window. After each key it reads VoiceOver's
// last phrase through its AppleScript interface (`content of last phrase`). The AppleScript route
// works only after VoiceOver's "Allow VoiceOver to be controlled with
// AppleScript" setting is on, which a runner can set only with SIP disabled;
// the report records every failure as it happened. The tool never performs
// an AX action and stops VoiceOver before it exits.
//
// Usage: check_macos_voiceover_row ARCFORGE ARCHIVE OUTPUT.json

import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

func pause(_ seconds: TimeInterval) {
    RunLoop.main.run(until: Date().addingTimeInterval(seconds))
}

func run(_ executable: String, _ arguments: [String], timeout: TimeInterval = 10) -> (Int32, String) {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: executable)
    process.arguments = arguments
    let pipe = Pipe()
    process.standardOutput = pipe
    process.standardError = pipe
    do { try process.run() } catch { return (-1, String(describing: error)) }
    let deadline = Date().addingTimeInterval(timeout)
    while process.isRunning && Date() < deadline { pause(0.1) }
    if process.isRunning {
        process.terminate()
        return (-2, "timed out after \(Int(timeout)) s")
    }
    let text = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
    return (process.terminationStatus, text.trimmingCharacters(in: .whitespacesAndNewlines))
}

func appleScript(_ source: String) -> (Int32, String) {
    run("/usr/bin/osascript", ["-e", source], timeout: 8)
}

func lastPhrase() -> (Int32, String) {
    appleScript("tell application \"VoiceOver\" to return content of last phrase")
}

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func rowLabels(_ app: AXUIElement) -> [String] {
    guard let window = attribute(app, "AXMainWindow"), CFGetTypeID(window) == AXUIElementGetTypeID() else { return [] }
    var nodes = [window as! AXUIElement]
    var labels: [String] = []
    var index = 0
    while index < nodes.count && nodes.count < 4000 {
        let node = nodes[index]
        if attribute(node, "AXRole") as? String == "AXRow" {
            for name in ["AXTitle", "AXDescription", "AXValue"] {
                if let value = attribute(node, name) as? String, !value.isEmpty { labels.append(value); break }
            }
        }
        nodes += attribute(node, "AXChildren") as? [AXUIElement] ?? []
        index += 1
    }
    return labels
}

func string(_ node: AXUIElement, _ name: String) -> String? {
    guard let value = attribute(node, name) else { return nil }
    if CFGetTypeID(value) == CFStringGetTypeID() { return (value as! String).isEmpty ? nil : (value as! String) }
    if CFGetTypeID(value) == CFBooleanGetTypeID() { return CFBooleanGetValue((value as! CFBoolean)) ? "true" : "false" }
    if CFGetTypeID(value) == CFNumberGetTypeID() { return (value as! NSNumber).stringValue }
    return nil
}

func kids(_ node: AXUIElement?) -> [AXUIElement] {
    guard let node else { return [] }
    return attribute(node, "AXChildren") as? [AXUIElement] ?? []
}

func focusDescription(_ app: AXUIElement) -> [String: String] {
    guard let value = attribute(app, "AXFocusedUIElement"), CFGetTypeID(value) == AXUIElementGetTypeID() else {
        return ["role": "none"]
    }
    let node = value as! AXUIElement
    var entry: [String: String] = [:]
    for name in ["AXRole", "AXSubrole", "AXTitle", "AXDescription", "AXValue", "AXSelected"] {
        if let text = string(node, name) { entry[name] = String(text.prefix(80)) }
    }
    return entry
}

func highlightedTitle(_ items: [AXUIElement]) -> String? {
    items.first { string($0, "AXSelected") == "true" }.flatMap { string($0, "AXTitle") }
}

func menuBarItems(_ app: AXUIElement) -> [AXUIElement] {
    guard let bar = attribute(app, "AXMenuBar"), CFGetTypeID(bar) == AXUIElementGetTypeID() else { return [] }
    return kids((bar as! AXUIElement))
}

func menuItems(_ item: AXUIElement?) -> [AXUIElement] { kids(kids(item).first) }

func titled(_ items: [AXUIElement], _ title: String) -> AXUIElement? {
    items.first { string($0, "AXTitle") == title }
}

/// The archive rows with their selected and disclosing state.
func rowStates(_ app: AXUIElement) -> [[String: String]] {
    guard let window = attribute(app, "AXMainWindow"), CFGetTypeID(window) == AXUIElementGetTypeID() else { return [] }
    var nodes = [window as! AXUIElement]
    var rows: [[String: String]] = []
    var index = 0
    while index < nodes.count && nodes.count < 4000 {
        let node = nodes[index]
        if string(node, "AXRole") == "AXRow" {
            var entry: [String: String] = [:]
            for name in ["AXTitle", "AXDescription", "AXValue", "AXSelected", "AXDisclosing"] {
                if let text = string(node, name) { entry[name] = text }
            }
            rows.append(entry)
        }
        nodes += kids(node)
        index += 1
    }
    return rows
}

func frame(_ node: AXUIElement) -> CGRect? {
    guard let position = attribute(node, "AXPosition"), let size = attribute(node, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID() else { return nil }
    var origin = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &origin),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions), dimensions.width > 0 else { return nil }
    return CGRect(origin: origin, size: dimensions)
}

func name(_ node: AXUIElement) -> String? { string(node, "AXTitle") ?? string(node, "AXDescription") }

/// The controls #705 moved over the workspace, plus the checksum pop-up,
/// found by walking AXChildren from the main window.
func targets(_ app: AXUIElement) -> [String: AXUIElement] {
    guard let window = attribute(app, "AXMainWindow"), CFGetTypeID(window) == AXUIElementGetTypeID() else { return [:] }
    var nodes = [window as! AXUIElement]
    var index = 0
    while index < nodes.count && nodes.count < 4000 {
        nodes += kids(nodes[index])
        index += 1
    }
    var found: [String: AXUIElement] = [:]
    found["search_files"] = nodes.first { name($0) == "Search Files" && string($0, "AXRole") != "AXButton" }
    found["refresh"] = nodes.first { name($0) == "Refresh Folder" }
    found["page_control"] = nodes.first { node in
        let names = kids(node).compactMap(name)
        return ["Overview", "Information", "Hex"].allSatisfy(names.contains)
    }
    found["path_bar"] = nodes.first { (string($0, "AXRole") ?? "").contains("Path") }
    found["checksum_pop_up"] = nodes.first {
        string($0, "AXRole") == "AXPopUpButton" && (name($0) ?? "").hasPrefix("Checksum algorithm")
    }
    return found
}

let environment = ProcessInfo.processInfo.environment
guard environment["GITHUB_ACTIONS"] == "true", environment["RUNNER_ENVIRONMENT"] == "github-hosted",
      CommandLine.arguments.count == 4 else {
    fputs("usage on a hosted runner: check_macos_voiceover_row ARCFORGE ARCHIVE OUTPUT.json\n", stderr)
    exit(2)
}
let output = URL(fileURLWithPath: CommandLine.arguments[3])
var report: [String: Any] = [
    "status": "unverified",
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "sip": run("/usr/bin/csrutil", ["status"]).1,
    "accessibility_trusted": AXIsProcessTrusted(),
    "can_post_events": CGPreflightPostEventAccess(),
]
var events: [[String: Any]] = []
func note(_ what: String, _ detail: Any) {
    events.append(["t": String(format: "%.2f", Date().timeIntervalSince1970), "what": what, "detail": detail])
}

let application = Process()
application.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
application.arguments = [CommandLine.arguments[2]]
let settings = output.deletingLastPathComponent().appendingPathComponent("voiceover-settings", isDirectory: true)
try? FileManager.default.createDirectory(at: settings, withIntermediateDirectories: true)
application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": settings.path]) { _, new in new }
var phrases: [String] = []
var spokeRow = false
// Key events come from the HID system state source, and modifiers are
// pressed and released as their own key events: VoiceOver tracks the
// Control and Option keys themselves, not only the flags of the key event.
let source = CGEventSource(stateID: .hidSystemState)
let modifierKeys: [(CGEventFlags, CGKeyCode)] = [
    (.maskControl, 59), (.maskAlternate, 58), (.maskShift, 56), (.maskCommand, 55),
]
func send(_ code: CGKeyCode, _ flags: CGEventFlags, extra: CGEventFlags = []) {
    let held = modifierKeys.filter { flags.contains($0.0) }
    var state: CGEventFlags = []
    for (flag, key) in held {
        state.insert(flag)
        let event = CGEvent(keyboardEventSource: source, virtualKey: key, keyDown: true)
        event?.type = .flagsChanged
        event?.flags = state
        event?.post(tap: .cghidEventTap)
        pause(0.03)
    }
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: down)
        event?.flags = state.union(extra)
        event?.post(tap: .cghidEventTap)
        pause(0.04)
    }
    for (flag, key) in held.reversed() {
        state.remove(flag)
        let event = CGEvent(keyboardEventSource: source, virtualKey: key, keyDown: false)
        event?.type = .flagsChanged
        event?.flags = state
        event?.post(tap: .cghidEventTap)
        pause(0.03)
    }
    pause(0.1)
}
do {
    try application.run()
    let app = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 0.8)
    let deadline = Date().addingTimeInterval(20)
    while Date() < deadline && rowLabels(app).count < 2 { pause(0.2) }
    note("archive rows", rowLabels(app))
    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    pause(1.5)
    func rowNamed(_ prefix: String) -> [String: String]? {
        rowStates(app).first { ($0["AXTitle"] ?? $0["AXDescription"] ?? $0["AXValue"] ?? "").hasPrefix(prefix) }
    }

    // Before VoiceOver starts: select Guide.txt and choose View > Inspector >
    // Information from the keyboard, so that the checksum pop-up is shown.
    var prepared: [String: Any] = [:]
    for _ in 0..<5 where rowNamed("Guide.txt")?["AXSelected"] != "true" {
        send(125, [])
        pause(0.3)
    }
    prepared["file_selected"] = rowNamed("Guide.txt")?["AXSelected"] == "true"
    send(120, .maskControl, extra: .maskSecondaryFn)
    pause(0.5)
    for _ in 0..<8 where highlightedTitle(menuBarItems(app)) != nil && highlightedTitle(menuBarItems(app)) != "View" {
        send(124, [])
        pause(0.2)
    }
    if highlightedTitle(menuBarItems(app)) == "View" {
        send(125, [])
        pause(0.3)
        let view = titled(menuBarItems(app), "View")
        for _ in 0..<30 where highlightedTitle(menuItems(view)) != "Inspector" {
            send(125, [])
            pause(0.15)
        }
        if highlightedTitle(menuItems(view)) == "Inspector" {
            send(124, [])
            pause(0.3)
            let inspector = titled(menuItems(view), "Inspector")
            for _ in 0..<6 where highlightedTitle(menuItems(inspector)) != "Information" {
                send(125, [])
                pause(0.15)
            }
            prepared["information_highlighted"] = highlightedTitle(menuItems(inspector)) == "Information"
            if highlightedTitle(menuItems(inspector)) == "Information" { send(36, []) }
        }
    }
    for _ in 0..<4 where highlightedTitle(menuBarItems(app)) != nil {
        send(53, [])
        pause(0.2)
    }
    pause(1)
    prepared["in_tree"] = targets(app).keys.sorted()
    note("Inspector Information page", prepared)

    let starter = "/System/Library/CoreServices/VoiceOver.app/Contents/MacOS/VoiceOverStarter"
    let started = run(starter, [], timeout: 15)
    note("VoiceOverStarter", ["status": started.0, "output": started.1])
    var running = false
    for _ in 0..<40 {
        if NSWorkspace.shared.runningApplications.contains(where: { $0.bundleIdentifier == "com.apple.VoiceOver" }) {
            running = true
            break
        }
        pause(0.25)
    }
    note("VoiceOver process running", running)
    pause(3)
    let ready = lastPhrase()
    note("AppleScript after start", ["status": ready.0, "output": ready.1])

    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    pause(1.5)
    let frontmost = NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
    note("ArcForge frontmost", frontmost)
    /// The phrases VoiceOver speaks after a key, in order. `content of last
    /// phrase` keeps the previous phrase until VoiceOver says something
    /// else, so the phrase current before the key is left out.
    func listen(after baseline: String, _ seconds: TimeInterval) -> [String] {
        var heard: [String] = []
        var last = baseline
        let until = Date().addingTimeInterval(seconds)
        while Date() < until {
            let phrase = lastPhrase()
            if phrase.0 != 0 {
                if heard.isEmpty { heard.append("error \(phrase.0): \(phrase.1)") }
            } else if !phrase.1.isEmpty && phrase.1 != last {
                heard.append(phrase.1)
                last = phrase.1
            }
            pause(0.2)
        }
        return heard
    }
    func mentionsRow(_ heard: [String]) -> Bool {
        heard.contains { $0.contains("Guide.txt") || $0.contains("Notes.txt") }
    }
    var log: [[String: Any]] = []
    /// Send a key, then record what VoiceOver says and where AX focus is.
    @discardableResult
    func press(_ code: CGKeyCode, _ flags: CGEventFlags, _ name: String, phase: String,
               listening seconds: TimeInterval = 1.6, extra: CGEventFlags = []) -> [String] {
        let baseline = lastPhrase().1
        send(code, flags, extra: extra)
        let heard = listen(after: baseline, seconds)
        log.append(["phase": phase, "key": name, "heard": heard, "focus": focusDescription(app)])
        phrases += heard
        return heard
    }
    let vo: CGEventFlags = [.maskControl, .maskAlternate]

    // Does VoiceOver follow the keyboard selection in the archive rows?
    var followed: [[String: Any]] = []
    // Guide.txt is selected: Down, Up, Down, Up ends on it again, so the
    // Inspector keeps showing a file with its checksum pop-up.
    for (code, name) in [(CGKeyCode(125), "Down"), (126, "Up"), (125, "Down"), (126, "Up")] as [(CGKeyCode, String)] {
        let heard = press(code, [], name, phase: "rows", listening: 3)
        followed.append(["key": name, "heard": heard])
    }
    note("keyboard selection", followed)
    report["speaks_row_on_keyboard_selection"] = followed.contains { mentionsRow($0["heard"] as? [String] ?? []) }

    // The Tab trail: back to the archive-name button, into the list, out.
    press(48, .maskShift, "Shift-Tab (archive name)", phase: "tab trail", listening: 2.5)
    press(48, [], "Tab (into the list)", phase: "tab trail", listening: 2.5)
    press(48, [], "Tab (out of the list)", phase: "tab trail", listening: 2.5)
    press(48, .maskShift, "Shift-Tab (back to the list)", phase: "tab trail", listening: 2.5)

    // The controls over the workspace (#705): put the VoiceOver cursor on
    // each one by hit testing. The pointer moves to the control's center
    // and VO-Command-F5 moves the VoiceOver cursor to it.
    var reach: [String: Any] = [:]
    let found = targets(app)
    reach["found_in_tree"] = found.keys.sorted()
    for key in ["page_control", "search_files", "refresh", "path_bar", "checksum_pop_up"] {
        guard let node = found[key], let box = frame(node) else {
            reach[key] = ["found": false]
            continue
        }
        let center = CGPoint(x: box.midX, y: box.midY)
        CGWarpMouseCursorPosition(center)
        CGEvent(mouseEventSource: source, mouseType: .mouseMoved, mouseCursorPosition: center, mouseButton: .left)?
            .post(tap: .cghidEventTap)
        pause(0.6)
        let heard = press(96, vo.union(.maskCommand), "VO-Command-F5 on \(key)", phase: "controls",
                          listening: 2.5, extra: .maskSecondaryFn)
        reach[key] = ["found": true, "point": [Int(center.x), Int(center.y)], "heard": heard,
                      "name": name(node) ?? "", "value": string(node, "AXValue") ?? "",
                      "role": string(node, "AXRole") ?? ""]
    }
    note("controls", reach)
    report["controls"] = reach

    // VO-Space on the folder's disclosure triangle: put keyboard focus on
    // the Docs row, interact with the row and move to its triangle.
    var disclosure: [String: Any] = [:]
    for _ in 0..<12 where focusDescription(app)["AXRole"] != "AXRow" {
        press(48, [], "Tab (to the list)", phase: "disclosure", listening: 1)
    }
    for _ in 0..<4 where rowNamed("Docs")?["AXSelected"] != "true" {
        press(126, [], "Up", phase: "disclosure", listening: 1.2)
    }
    disclosure["folder_selected"] = rowNamed("Docs")?["AXSelected"] == "true"
    disclosure["before"] = rowNamed("Docs") ?? [:]
    press(125, vo.union(.maskShift), "VO-Shift-Down (interact with the row)", phase: "disclosure", listening: 2)
    var onTriangle = false
    for _ in 0..<6 {
        let heard = press(124, vo, "VO-Right", phase: "disclosure", listening: 1.6)
        if heard.contains(where: { $0.localizedCaseInsensitiveContains("disclosure") }) { onTriangle = true; break }
    }
    disclosure["vo_cursor_on_triangle"] = onTriangle
    if onTriangle {
        press(49, vo, "VO-Space", phase: "disclosure", listening: 2.5)
    }
    disclosure["after"] = rowNamed("Docs") ?? [:]
    disclosure["child_shown"] = rowNamed("Readme.txt") != nil
    press(126, vo.union(.maskShift), "VO-Shift-Up (stop interacting)", phase: "disclosure", listening: 1.5)
    note("disclosure", disclosure)
    report["vo_space_expands_folder"] = onTriangle && (disclosure["child_shown"] as? Bool ?? false)

    // The rotor: VO-U, then Right to Form Controls, Down to an item and
    // Return to move there.
    var rotor: [String: Any] = [:]
    let opened = press(32, vo, "VO-U (rotor)", phase: "rotor", listening: 2.5)
    rotor["opened"] = opened
    var onList = opened.contains { $0.localizedCaseInsensitiveContains("form controls") }
    for _ in 0..<14 where !onList && !(log.last?["heard"] as? [String] ?? []).isEmpty {
        let heard = press(124, [], "Right (rotor list)", phase: "rotor", listening: 1.4)
        onList = heard.contains { $0.localizedCaseInsensitiveContains("form controls") }
    }
    rotor["reached_form_controls"] = onList
    if onList {
        rotor["item"] = press(125, [], "Down (rotor item)", phase: "rotor", listening: 1.8)
        rotor["chosen"] = press(36, [], "Return (choose)", phase: "rotor", listening: 2.5)
        rotor["focus_after"] = focusDescription(app)
    } else {
        press(53, [], "Escape (close rotor)", phase: "rotor", listening: 1.2)
    }
    note("rotor", rotor)

    // View > Sort By > Size with VoiceOver on, highlighted but not chosen.
    var menu: [String: Any] = [:]
    press(120, .maskControl, "Control-F2", phase: "menu", listening: 2, extra: .maskSecondaryFn)
    menu["menu_bar_focus"] = highlightedTitle(menuBarItems(app)) ?? "none"
    for _ in 0..<8 where highlightedTitle(menuBarItems(app)) != nil && highlightedTitle(menuBarItems(app)) != "View" {
        press(124, [], "Right", phase: "menu", listening: 1.2)
    }
    menu["view_highlighted"] = highlightedTitle(menuBarItems(app)) == "View"
    if highlightedTitle(menuBarItems(app)) == "View" {
        press(125, [], "Down (open View)", phase: "menu", listening: 1.5)
        let view = titled(menuBarItems(app), "View")
        for _ in 0..<24 where highlightedTitle(menuItems(view)) != "Sort By" {
            press(125, [], "Down", phase: "menu", listening: 1.2)
        }
        menu["sort_by_highlighted"] = highlightedTitle(menuItems(view)) == "Sort By"
        if highlightedTitle(menuItems(view)) == "Sort By" {
            press(124, [], "Right (open Sort By)", phase: "menu", listening: 1.8)
            let sortBy = titled(menuItems(view), "Sort By")
            for _ in 0..<12 where highlightedTitle(menuItems(sortBy)) != "Size" {
                press(125, [], "Down", phase: "menu", listening: 1.4)
            }
            menu["size_highlighted"] = highlightedTitle(menuItems(sortBy)) == "Size"
        }
    }
    for _ in 0..<4 where highlightedTitle(menuBarItems(app)) != nil {
        press(53, [], "Escape", phase: "menu", listening: 1)
    }
    note("menu", menu)

    // VO-Right across the workspace from the archive-name button, then
    // VO-Left.
    for _ in 0..<12 where focusDescription(app)["AXRole"] != "AXRow" {
        press(48, [], "Tab (to the list)", phase: "sweep", listening: 1)
    }
    press(48, .maskShift, "Shift-Tab (archive name)", phase: "sweep", listening: 1.5)
    var silent = 0
    for _ in 0..<45 {
        let heard = press(124, vo, "VO-Right", phase: "sweep", listening: 1.3)
        silent = heard.isEmpty ? silent + 1 : 0
        if silent >= 4 { break }
    }
    for _ in 0..<2 {
        press(123, vo, "VO-Left", phase: "sweep", listening: 1.5)
    }
    let sweepHeard = log.filter { $0["phase"] as? String == "sweep" }.flatMap { $0["heard"] as? [String] ?? [] }
    report["sweep_named"] = [
        "page_control": sweepHeard.contains { ["Overview", "Information", "Hex"].contains(where: $0.contains) },
        "search_files": sweepHeard.contains { $0.contains("Search Files") },
        "refresh": sweepHeard.contains { $0.contains("Refresh") },
        "checksum_pop_up": sweepHeard.contains { $0.contains("Checksum") },
    ]
    report["navigation"] = log

    // Does VoiceOver speak the status announcement when the archive closes?
    let closing = press(13, .maskCommand, "Command-W", phase: "close", listening: 5)
    note("Command-W", closing)
    report["speaks_close_announcement"] = closing.contains { $0.localizedCaseInsensitiveContains("closed") }
    spokeRow = mentionsRow(phrases)
} catch {
    note("launch failed", String(describing: error))
}
let quit = appleScript("tell application \"VoiceOver\" to quit")
note("quit VoiceOver", ["status": quit.0, "output": quit.1])
if NSWorkspace.shared.runningApplications.contains(where: { $0.bundleIdentifier == "com.apple.VoiceOver" }) {
    // Command-F5 toggles VoiceOver off when AppleScript cannot reach it.
    send(96, .maskCommand, extra: .maskSecondaryFn)
    pause(2)
}
if application.isRunning {
    application.terminate()
    application.waitUntilExit()
}
report["events"] = events
report["phrases"] = phrases
report["status"] = spokeRow ? "spoken" : "unverified"
let data = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
try data.write(to: output)
print("VoiceOver row speech: \(report["status"]!)")
