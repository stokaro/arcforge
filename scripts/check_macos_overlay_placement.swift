// Check where the AppKit controls over the macOS workspace sit (#705).
//
// Search Files, Refresh Folder, the archive path bar and the Inspector page
// control are AppKit views in the window's frame view, above the AccessKit
// content. In five window states (ordinary, full screen, after full screen,
// during and after a live resize, toolbar hidden and shown again) this tool
// reads each control's AX frame and checks it against the pane it belongs
// to, hit-tests its center through AX, keeps the window's AXChildren order,
// and operates it: a click and a typed letter in Search Files, clicks on two
// page segments, AXPress on Refresh Folder and on a path bar item.
//
// It then checks what an accessibility client gets from the rows of the two
// outlines: the state, level and index of a folder, opening and closing it
// through AXDisclosing (#715), and a focus request on a row (#712).
//
// Usage: check_macos_overlay_placement ARCFORGE OUTPUT_DIR
// Run it only on a disposable hosted runner: it drives the real desktop
// with Quartz keyboard and pointer events.

import AppKit
import ApplicationServices
import CoreGraphics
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

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func text(_ node: AXUIElement, _ name: String) -> String? {
    guard let value = attribute(node, name) else { return nil }
    if CFGetTypeID(value) == CFStringGetTypeID() {
        let string = value as! String
        return string.isEmpty ? nil : string
    }
    if CFGetTypeID(value) == CFNumberGetTypeID() { return (value as! NSNumber).stringValue }
    if CFGetTypeID(value) == CFBooleanGetTypeID() { return CFBooleanGetValue((value as! CFBoolean)) ? "true" : "false" }
    return nil
}

func element(_ node: AXUIElement, _ name: String) -> AXUIElement? {
    guard let value = attribute(node, name), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
    return (value as! AXUIElement)
}

func children(_ node: AXUIElement) -> [AXUIElement] {
    attribute(node, "AXChildren") as? [AXUIElement] ?? []
}

func descendants(_ root: AXUIElement, limit: Int = 4000) -> [AXUIElement] {
    var nodes = [root]
    var index = 0
    while index < nodes.count && nodes.count < limit {
        nodes += children(nodes[index])
        index += 1
    }
    return nodes
}

func label(_ node: AXUIElement) -> String? {
    if let title = text(node, "AXTitle") { return title }
    if let description = text(node, "AXDescription") { return description }
    let role = text(node, "AXRole")
    if role == "AXStaticText" || role == "AXRow", let value = text(node, "AXValue"),
       !["true", "false", "0", "1"].contains(value) {
        return value
    }
    if role == "AXRow" {
        for child in descendants(node, limit: 40).dropFirst() {
            if let name = text(child, "AXTitle") ?? text(child, "AXDescription")
                ?? (text(child, "AXRole") == "AXStaticText" ? text(child, "AXValue") : nil) {
                return name
            }
        }
    }
    return nil
}

func bounds(_ node: AXUIElement) -> CGRect? {
    guard let position = attribute(node, "AXPosition"), let size = attribute(node, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID()
    else { return nil }
    var origin = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &origin),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions),
          dimensions.width > 0, dimensions.height > 0 else { return nil }
    return CGRect(origin: origin, size: dimensions)
}

func rect(_ frame: CGRect?) -> [Int] {
    guard let frame else { return [] }
    return [frame.minX, frame.minY, frame.width, frame.height].map { Int($0.rounded()) }
}

func describe(_ node: AXUIElement?) -> [String: Any] {
    guard let node else { return ["role": "none"] }
    var entry: [String: Any] = ["role": text(node, "AXRole") ?? "unknown"]
    if let subrole = text(node, "AXSubrole") { entry["subrole"] = subrole }
    if let name = label(node) { entry["label"] = String(name.prefix(120)) }
    if let value = text(node, "AXValue") { entry["value"] = String(value.prefix(120)) }
    return entry
}

let environment = ProcessInfo.processInfo.environment
if CommandLine.arguments.dropFirst().first == "--keyboard-access" {
    // A new process reports the setting as an application started now gets it.
    print(NSApplication.shared.isFullKeyboardAccessEnabled)
    exit(0)
}
try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
            "Run this check only on a disposable hosted runner")
try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(),
            "Accessibility, input or screen capture permission is unavailable")
try require(CommandLine.arguments.count == 3, "Pass ArcForge and an output directory")

let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
let fixture = output.appendingPathComponent("Placement.zip")
let display = CGDisplayBounds(CGMainDisplayID())
var application = Process()
var appElement: AXUIElement!
var report: [String: Any] = [
    "status": "failed",
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "source_commit": environment["REPLAY_SOURCE"] ?? "unknown",
    "display_points": [display.width, display.height],
    "backing_scale": NSScreen.main?.backingScaleFactor ?? 1,
    "input": "Quartz keyboard and pointer events, AX hit tests and AXPress",
]
var states: [[String: Any]] = []
var failures: [String] = []
/// Results that are recorded and do not fail the check.
var notes: [String] = []
var frames: [String] = []

func python(_ source: String, _ arguments: [String]) throws {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/bin/python3")
    process.arguments = ["-I", "-c", source] + arguments
    try process.run()
    process.waitUntilExit()
    try require(process.terminationStatus == 0, "Could not write the fixture")
}

/// Start ArcForge on the fixture and wait until it is in front.
func launch(_ archive: URL = fixture) throws -> Process {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
    process.arguments = [archive.path]
    process.environment = environment.merging(
        ["ARCFORGE_PORTABLE_HOME": output.appendingPathComponent("settings").path]) { _, new in new }
    process.standardOutput = FileHandle(forWritingAtPath: "/dev/null")
    try process.run()
    application = process
    appElement = AXUIElementCreateApplication(process.processIdentifier)
    AXUIElementSetMessagingTimeout(appElement, 0.8)
    _ = try awaitState("ArcForge did not list the archive", timeout: 30) { rows().count >= 3 ? true : nil }
    _ = NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
    _ = try awaitState("ArcForge did not become the foreground application") { foreground() ? true : nil }
    pause(1)
    return process
}

func foreground() -> Bool {
    application.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
}

let eventSource = CGEventSource(stateID: .hidSystemState)

/// Press or release the modifiers as key events of their own.
func postModifiers(_ flags: CGEventFlags, down: Bool) {
    let keys: [(CGEventFlags, CGKeyCode)] = [(.maskControl, 59), (.maskAlternate, 58), (.maskShift, 56), (.maskCommand, 55)]
    let held = keys.filter { flags.contains($0.0) }
    var state: CGEventFlags = down ? [] : CGEventFlags(held.map { $0.0 })
    for (flag, key) in down ? held : held.reversed() {
        if down { state.insert(flag) } else { state.remove(flag) }
        let event = CGEvent(keyboardEventSource: eventSource, virtualKey: key, keyDown: down)
        event?.type = .flagsChanged
        event?.flags = state
        event?.post(tap: .cghidEventTap)
        pause(0.02)
    }
}

/// A key for another application, such as Finder or TextEdit.
func tap(_ code: CGKeyCode, _ flags: CGEventFlags = []) {
    postModifiers(flags, down: true)
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: eventSource, virtualKey: code, keyDown: down)
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
        pause(0.04)
    }
    postModifiers(flags, down: false)
}

func key(_ code: CGKeyCode, _ flags: CGEventFlags = [], unicode: String? = nil) throws {
    try require(foreground(), "ArcForge lost foreground focus before keyboard input")
    postModifiers(flags, down: true)
    defer { postModifiers(flags, down: false) }
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: eventSource, virtualKey: code, keyDown: down) else {
            throw Failure("Could not construct a Quartz keyboard event")
        }
        event.flags = flags
        if let unicode {
            let units = Array(unicode.utf16)
            event.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
        }
        event.post(tap: .cghidEventTap)
        pause(0.03)
    }
    pause(0.2)
}

func mouse(_ type: CGEventType, _ point: CGPoint) {
    let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left)
    event?.post(tap: .cghidEventTap)
}

func click(_ point: CGPoint) {
    mouse(.mouseMoved, point)
    pause(0.1)
    mouse(.leftMouseDown, point)
    pause(0.06)
    mouse(.leftMouseUp, point)
    pause(0.3)
}

func awaitState<T>(_ description: String, timeout: TimeInterval = 10, _ state: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(timeout)
    while Date() < deadline {
        if let result = state() { return result }
        pause(0.15)
    }
    throw Failure(description)
}

func mainWindow() -> AXUIElement? {
    if let window = element(appElement, "AXMainWindow") { return window }
    return (attribute(appElement, "AXWindows") as? [AXUIElement] ?? []).first {
        text($0, "AXSubrole") == "AXStandardWindow"
    }
}

func capture(_ name: String, area: CGRect? = nil) {
    let area = (area ?? mainWindow().flatMap(bounds) ?? display).integral.intersection(display)
    guard !area.isNull, area.width > 0 else { return }
    let region = [area.minX, area.minY, area.width, area.height].map { String(Int($0)) }.joined(separator: ",")
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    command.arguments = ["-x", "-t", "png", "-R" + region, output.appendingPathComponent(name + ".png").path]
    if (try? command.run()) != nil {
        command.waitUntilExit()
        if command.terminationStatus == 0 { frames.append(name) }
    }
}

struct Controls {
    var search: AXUIElement?
    var refresh: AXUIElement?
    var path: AXUIElement?
    var page: AXUIElement?
    var list: AXUIElement?
}

let pageNames = ["Overview", "Information", "Hex"]

func findControls() -> Controls {
    var found = Controls()
    guard let window = mainWindow() else { return found }
    let nodes = descendants(window)
    found.search = nodes.first { ["AXTextField", "AXSearchField"].contains(text($0, "AXRole") ?? "") && label($0) == "Search Files" }
    found.refresh = nodes.first { text($0, "AXRole") == "AXButton" && label($0) == "Refresh Folder" }
    found.page = nodes.first { node in pageNames.allSatisfy(children(node).compactMap(label).contains) }
    found.list = nodes.first {
        ["AXOutline", "AXTable"].contains(text($0, "AXRole") ?? "") && label($0) == "Archive contents" && bounds($0) != nil
    }
    // NSPathControl is an AXList among the window's own children.
    found.path = children(window).first { text($0, "AXRole") == "AXList" }
    return found
}

func segment(_ page: AXUIElement, _ name: String) -> AXUIElement? {
    children(page).first { label($0) == name }
}

func selectedSegment(_ page: AXUIElement?) -> String? {
    guard let page else { return nil }
    return children(page).first { text($0, "AXSelected") == "true" || text($0, "AXValue") == "1" }.flatMap(label)
}

/// The rows of the archive list. Files has rows of its own (#707).
func rows() -> [(String, AXUIElement)] {
    guard let list = findControls().list else { return [] }
    return descendants(list).filter { text($0, "AXRole") == "AXRow" }.compactMap { node in label(node).map { ($0, node) } }
}

/// The topmost Inspector text, below which the page control must sit.
func inspectorTop(right of: CGFloat, below top: CGFloat) -> CGRect? {
    guard let window = mainWindow() else { return nil }
    return descendants(window).filter { text($0, "AXRole") == "AXStaticText" }
        .compactMap(bounds)
        .filter { $0.minX >= of + 4 && $0.minY > top }
        .min { $0.minY < $1.minY }
}

func isSameOrAncestor(_ ancestor: AXUIElement, of node: AXUIElement?) -> Bool {
    var current = node
    for _ in 0..<6 {
        guard let item = current else { return false }
        if CFEqual(item, ancestor) { return true }
        current = element(item, "AXParent")
    }
    return false
}

func hitElement(_ control: AXUIElement) -> AXUIElement? {
    guard let frame = bounds(control) else { return nil }
    var hit: AXUIElement?
    AXUIElementCopyElementAtPosition(appElement, Float(frame.midX), Float(frame.midY), &hit)
    return hit
}

/// What AX reports at the control's center.
func hitTest(_ control: AXUIElement) -> [String: Any] {
    guard let frame = bounds(control) else { return ["ok": false, "reason": "no frame"] }
    var hit: AXUIElement?
    let result = AXUIElementCopyElementAtPosition(appElement, Float(frame.midX), Float(frame.midY), &hit)
    // The control itself or one of its own parts, such as a path item.
    let parts = descendants(control, limit: 200)
    let ok = hit.map { node in isSameOrAncestor(control, of: node) || parts.contains { CFEqual($0, node) } } ?? false
    var chain: [[String: Any]] = []
    var current = hit
    while let node = current, chain.count < 8 {
        chain.append(describe(node).merging(["frame": rect(bounds(node))]) { _, new in new })
        current = element(node, "AXParent")
    }
    return ["ok": result == .success && ok, "element": describe(hit), "chain": chain,
            "point": [Int(frame.midX), Int(frame.midY)]]
}

/// The element at the center of every control in the three panes is that
/// control or a part of it, not the group, the tree or the list (#738).
func elementsAtTheirPositions(_ state: String, expect names: [String]) -> [String: Any] {
    guard let window = mainWindow() else { return ["problem": "no window"] }
    let roles: Set<String> = ["AXButton", "AXMenuButton", "AXPopUpButton", "AXCheckBox", "AXRadioButton", "AXTextField",
                              "AXSearchField", "AXDisclosureTriangle", "AXRow", "AXCell", "AXLink"]
    var nodes: [(area: CGRect, pane: String, node: AXUIElement)] = []
    var containers: [String: Any] = [:]
    for group in children(window).flatMap({ descendants($0) }) where text(group, "AXRole") == "AXGroup" {
        guard let pane = label(group), ["Files sidebar", "Archive", "Inspector"].contains(pane), let area = bounds(group) else { continue }
        containers[pane] = rect(area)
        for node in descendants(group).dropFirst() {
            let role = text(node, "AXRole") ?? ""
            if role == "AXOutline" || role == "AXTable" || role == "AXList" { containers["\(role) \(label(node) ?? "")"] = rect(bounds(node)) }
            if roles.contains(role) { nodes.append((area, pane, node)) }
        }
    }
    // The AppKit controls are beside the groups, over the same panes.
    let found = findControls()
    let preview = descendants(window).first { text($0, "AXRole") == "AXButton" && label($0) == "Open Preview Window" }
    for node in [found.search, found.refresh, preview].compactMap({ $0 }) + (found.page.map { children($0) } ?? [])
    where !nodes.contains(where: { CFEqual($0.node, node) }) {
        if let area = bounds(window) { nodes.append((area, "AppKit", node)) }
    }
    // The dividers between the panes. AppKit has splitters of its own
    // without a name, which are only recorded.
    let dividers = descendants(window).filter { text($0, "AXRole") == "AXSplitter" }
    for node in dividers { if let area = bounds(window) { nodes.append((area, "divider", node)) } }
    // A scroll bar lies over the last rows, and a click there goes to it, so
    // a row is asked for beside it.
    let scrollBars = descendants(window).filter { text($0, "AXRole") == "AXScrollBar" }.compactMap(bounds)
    var entries: [[String: Any]] = []
    var wrong: [String] = []
    var seen: Set<String> = []
    for (area, pane, node) in nodes {
        guard let frame = bounds(node) else { continue }
        var visible = frame.intersection(area)
        for bar in scrollBars where !visible.isNull && bar.intersects(visible) {
            if bar.width > bar.height { visible.size.height = max(0, bar.minY - visible.minY) }
            else { visible.size.width = max(0, bar.minX - visible.minX) }
        }
        // A row out of view keeps a line of one point at the edge.
        guard !visible.isNull, visible.width > 2, visible.height > 2 else { continue }
        let point = CGPoint(x: visible.midX, y: visible.midY)
        var hit: AXUIElement?
        let result = AXUIElementCopyElementAtPosition(appElement, Float(point.x), Float(point.y), &hit)
        let inside = hit.map { target in
            isSameOrAncestor(node, of: target) || descendants(node, limit: 200).contains { CFEqual($0, target) }
        } ?? false
        let name = label(node) ?? ""
        seen.insert(name)
        entries.append(["pane": pane, "control": describe(node), "frame": rect(frame), "point": [Int(point.x), Int(point.y)],
                        "result": result.rawValue, "returned": describe(hit), "returned_frame": rect(hit.flatMap(bounds)), "ok": inside])
        if !inside, text(node, "AXRole") != "AXSplitter" || !name.isEmpty {
            let target = describe(hit)
            wrong.append("\(name) \(rect(frame)) returns \(target["role"] ?? "nothing") \(target["label"] ?? "") \(rect(hit.flatMap(bounds)))")
        }
    }
    let missing = names.filter { name in !seen.contains { $0.hasPrefix(name) } }
    if !missing.isEmpty { wrong.append("not checked, no such control: \(missing)") }
    if !wrong.isEmpty { failures.append("Element at a control's position, \(state) (#738): \(wrong.joined(separator: "; "))") }
    return ["containers": containers, "scroll_bars": scrollBars.map { rect($0) }, "checked": entries, "problems": wrong]
}

/// The window's own title text, which AppKit adds beside the toolbar.
func titleText(_ window: AXUIElement) -> [String: Any] {
    let title = children(window).first { text($0, "AXRole") == "AXStaticText" && bounds($0) != nil }
    return ["window": rect(bounds(window)), "title": title.map { describe($0) } ?? [:], "frame": rect(title.flatMap(bounds))]
}

func toolbarFrame() -> CGRect? {
    guard let window = mainWindow() else { return nil }
    return children(window).first { text($0, "AXRole") == "AXToolbar" }.flatMap(bounds)
}

/// Frames, pane checks, hit tests and AXChildren order in this state.
func layout(_ name: String) -> [String: Any] {
    let found = findControls()
    var entry: [String: Any] = ["state": name]
    var problems: [String] = []
    guard let window = mainWindow(), let windowFrame = bounds(window) else {
        return ["state": name, "problems": ["no window"]]
    }
    entry["window"] = rect(windowFrame)
    entry["full_screen"] = text(window, "AXFullScreen") ?? "unknown"
    entry["title_text"] = titleText(window)
    let toolbar = toolbarFrame()
    entry["toolbar"] = rect(toolbar)
    // The list has the bounds of its rows (#738); its pane is the group.
    entry["archive_list"] = rect(found.list.flatMap(bounds))
    let pane = descendants(window).first { text($0, "AXRole") == "AXGroup" && label($0) == "Archive" }
    guard found.list != nil, let list = pane.flatMap(bounds) else {
        entry["problems"] = ["no archive list or pane"]
        return entry
    }
    entry["archive_pane"] = rect(list)
    let named: [(String, AXUIElement?)] = [("search_files", found.search), ("refresh", found.refresh),
                                          ("path_bar", found.path), ("page_control", found.page)]
    var controls: [String: Any] = [:]
    let top = (toolbar?.maxY ?? windowFrame.minY + 28)
    let inspectorText = inspectorTop(right: list.maxX, below: top)
    entry["inspector_first_text"] = rect(inspectorText)
    for (key, node) in named {
        guard let node, let frame = bounds(node) else {
            problems.append("\(key) missing")
            continue
        }
        var item = describe(node)
        item["frame"] = rect(frame)
        item["hit_test"] = hitTest(node)
        if (item["hit_test"] as? [String: Any])?["ok"] as? Bool != true {
            // In full screen AppKit on macOS 26 reports its title text at the
            // bottom of the window. The click in `operate` decides there.
            let hitsTitle = key == "path_bar" && text(window, "AXFullScreen") == "true"
                && hitElement(node).map { hit in text(hit, "AXRole") == "AXStaticText" && element(hit, "AXParent").map { CFEqual($0, window) } == true } == true
            if hitsTitle { notes.append("\(name): the hit test at the path bar returns the window's title text") }
            else { problems.append("\(key) hit test") }
        }
        var inside = false
        switch key {
        case "search_files", "refresh":
            inside = frame.minX >= windowFrame.minX && frame.maxX <= list.minX + 1 && frame.maxY <= windowFrame.maxY
                && frame.minY >= list.minY
            item["from_window_bottom"] = Int((windowFrame.maxY - frame.maxY).rounded())
        case "path_bar":
            inside = frame.minX >= list.minX - 1 && frame.maxX <= list.maxX + 1 && frame.minY >= list.maxY - 4
                && frame.maxY <= windowFrame.maxY + 1
            // NSPathControl's AX frame is 1 point larger on each side.
            item["from_window_bottom"] = Int((windowFrame.maxY - frame.maxY).rounded())
            item["items"] = children(node).map { describe($0) }
        default:
            inside = frame.minX >= list.maxX - 1 && frame.maxX <= windowFrame.maxX && frame.minY >= top - 1
                && (inspectorText.map { frame.maxY <= $0.minY + 1 } ?? true)
            item["above_inspector_text"] = inspectorText.map { Int(($0.minY - frame.minY).rounded()) } ?? -1
            item["below_top_edge"] = Int((frame.minY - top).rounded())
            item["selected"] = selectedSegment(node) ?? ""
            item["segments"] = children(node).map { describe($0) }
        }
        item["inside_pane"] = inside
        if !inside { problems.append("\(key) outside its pane") }
        controls[key] = item
    }
    entry["controls"] = controls
    let order = children(window).compactMap { node -> String? in
        for (key, control) in named where control.map({ CFEqual($0, node) }) == true { return key }
        return nil
    }
    entry["children_order"] = order
    entry["window_children"] = children(window).map { "\(text($0, "AXRole") ?? "?"): \(label($0) ?? "")" }
    entry["problems"] = problems
    return entry
}

/// Operate each control and check the result.
func operate(_ name: String) throws -> [String: Any] {
    var result: [String: Any] = [:]
    let found = findControls()
    // Search Files: click it, type a letter, then clear it.
    if let search = found.search, let frame = bounds(search) {
        click(CGPoint(x: frame.midX, y: frame.midY))
        let focused = (try? awaitState("Search Files focus", timeout: 3) { () -> Bool? in
            guard let focus = element(appElement, "AXFocusedUIElement") else { return nil }
            return isSameOrAncestor(search, of: focus) || label(focus) == "Search Files" ? true : nil
        }) != nil
        try key(5, [], unicode: "g")
        let typed = (try? awaitState("typed letter", timeout: 3) { text(search, "AXValue") == "g" ? true : nil }) != nil
        try key(51)
        let cleared = (try? awaitState("cleared", timeout: 3) { text(search, "AXValue") == nil ? true : nil }) != nil
        result["search_files"] = ["click_focused": focused, "typed_g": typed, "cleared": cleared]
        if !(focused && typed) { throw Failure("Search Files did not take a click and a typed letter in \(name)") }
    }
    // The page control: click Hex, then Overview.
    if let page = found.page {
        var clicks: [String: Bool] = [:]
        for name in ["Hex", "Overview"] {
            guard let item = segment(page, name), let frame = bounds(item) else { continue }
            click(CGPoint(x: frame.midX, y: frame.midY))
            clicks[name] = (try? awaitState("segment \(name)", timeout: 3) {
                selectedSegment(findControls().page) == name ? true : nil
            }) != nil
        }
        result["page_control"] = clicks
        if clicks.values.contains(false) || clicks.count < 2 {
            throw Failure("The page control did not switch pages by click in \(name): \(clicks)")
        }
    }
    if let refresh = found.refresh {
        let pressed = AXUIElementPerformAction(refresh, "AXPress" as CFString)
        result["refresh_axpress"] = pressed == .success ? "success" : "error \(pressed.rawValue)"
    }
    try selectGuide()
    // One failed click must not leave the next state inside the folder.
    defer { goToRoot() }
    result["path_bar"] = try clickPathBar(name)
    goToRoot()
    try selectGuide()
    return result
}

/// Back to the archive's root through the location bar, if a click on the
/// path bar left the list inside a folder.
func goToRoot() {
    guard !rows().contains(where: { $0.0.hasPrefix("Guide.txt") }), let window = mainWindow(),
          let button = descendants(window).first(where: {
              text($0, "AXRole") == "AXButton" && label($0) == fixture.lastPathComponent
          }) else { return }
    AXUIElementPerformAction(button, "AXPress" as CFString)
    pause(0.8)
}

/// The path bar's items offer no AXPress, so click them: select
/// Docs/Readme.txt, click Docs to go into it, then the archive name to
/// return to the root.
func clickPathBar(_ state: String) throws -> [String: Any] {
    func row(_ name: String) -> AXUIElement? { rows().first { $0.0.hasPrefix(name) }?.1 }
    func item(_ name: String) -> AXUIElement? { findControls().path.flatMap { children($0).first { label($0) == name } } }
    func clickItem(_ name: String) throws -> [Int] {
        let node = try awaitState("The path bar has no \(name) item in \(state)", timeout: 5) { item(name) }
        guard let frame = bounds(node) else { throw Failure("The path item \(name) has no frame in \(state)") }
        click(CGPoint(x: frame.midX, y: frame.midY))
        return rect(frame)
    }
    if row("Readme.txt") == nil, let docs = row("Docs"), let frame = bounds(docs) {
        click(CGPoint(x: frame.minX + min(80, frame.width / 2), y: frame.midY))
        try key(124)
    }
    let readme = try awaitState("Docs did not open in \(state)", timeout: 5) { row("Readme.txt") }
    if let frame = bounds(readme) { click(CGPoint(x: frame.minX + min(80, frame.width / 2), y: frame.midY)) }
    var result: [String: Any] = ["items": findControls().path.map { children($0).compactMap(label) } ?? []]
    result["docs_frame"] = try clickItem("Docs")
    let entered = (try? awaitState("folder", timeout: 4) { row("Guide.txt") == nil && row("Readme.txt") != nil ? true : nil }) != nil
    result["rows_after_docs"] = rows().map { $0.0 }
    if entered, item(fixture.lastPathComponent) != nil {
        result["archive_frame"] = try clickItem(fixture.lastPathComponent)
        _ = try? awaitState("root", timeout: 4) { row("Guide.txt") }
    }
    result["rows_after_archive_name"] = rows().map { $0.0 }
    guard entered else { throw Failure("A click on Docs in the path bar did not go to that folder in \(state): \(result)") }
    guard row("Guide.txt") != nil else { throw Failure("A click on the archive name did not return to the root in \(state): \(result)") }
    return result
}

/// Click the Guide.txt row so that a file is selected again.
func selectGuide() throws {
    if let row = rows().first(where: { $0.0.hasPrefix("Guide.txt") })?.1, let frame = bounds(row) {
        if text(row, "AXSelected") != "true" {
            click(CGPoint(x: frame.minX + min(80, frame.width / 2), y: frame.midY))
        }
    }
    _ = try awaitState("Guide.txt was not selected again") {
        rows().first { $0.0.hasPrefix("Guide.txt") }.map { text($0.1, "AXSelected") == "true" } == true ? true : nil
    }
}

func record(_ name: String, operateControls: Bool = true, baseline: [String: Any]? = nil) -> [String: Any] {
    var entry = layout(name)
    var problems = entry["problems"] as? [String] ?? []
    if let baseline {
        if (baseline["children_order"] as? [String]) != (entry["children_order"] as? [String]) {
            problems.append("AXChildren order changed")
        }
        let before = baseline["controls"] as? [String: [String: Any]] ?? [:]
        let now = entry["controls"] as? [String: [String: Any]] ?? [:]
        for (key, measure) in [("search_files", "from_window_bottom"), ("refresh", "from_window_bottom"),
                               ("path_bar", "from_window_bottom"), ("page_control", "above_inspector_text")] {
            if let a = before[key]?[measure] as? Int, let b = now[key]?[measure] as? Int, abs(a - b) > 2 {
                problems.append("\(key) \(measure) moved from \(a) to \(b)")
            }
        }
    }
    if operateControls {
        do {
            entry["operated"] = try operate(name)
        } catch {
            problems.append(String(describing: error))
        }
    }
    entry["problems"] = problems
    if !problems.isEmpty { failures.append("\(name): \(problems.joined(separator: "; "))") }
    states.append(entry)
    return entry
}

func menuTitles(_ menu: String) -> [String] {
    guard let bar = element(appElement, "AXMenuBar"),
          let item = children(bar).first(where: { text($0, "AXTitle") == menu }) else { return [] }
    return children(item).flatMap(children).compactMap { text($0, "AXTitle") }
}

/// The shortcut a View menu item shows, from any application.
func shortcut(of title: String, in app: AXUIElement) -> [String: Any] {
    guard let bar = element(app, "AXMenuBar"),
          let view = children(bar).first(where: { text($0, "AXTitle") == "View" }),
          let item = children(view).flatMap(children).first(where: { text($0, "AXTitle") == title })
    else { return ["found": false] }
    var entry: [String: Any] = ["found": true]
    for name in ["AXMenuItemCmdChar", "AXMenuItemCmdModifiers", "AXMenuItemCmdGlyph", "AXMenuItemCmdVirtualKey", "AXEnabled"] {
        entry[name] = text(item, name) ?? "none"
    }
    return entry
}

func viewHeading(_ app: AXUIElement) -> AXUIElement? {
    element(app, "AXMenuBar").flatMap { bar in children(bar).first { text($0, "AXTitle") == "View" } }
}

/// Record both the window command and the separate image browser command.
func fullScreenItems(_ app: AXUIElement) -> [[String: Any]] {
    guard let view = viewHeading(app) else { return [] }
    var found: [[String: Any]] = []
    for item in children(view).flatMap({ children($0) }) where (text(item, "AXTitle") ?? "").contains("Full Screen") {
        var entry: [String: Any] = [:]
        for name in ["AXTitle", "AXMenuItemCmdChar", "AXMenuItemCmdModifiers", "AXMenuItemCmdGlyph", "AXMenuItemCmdVirtualKey", "AXEnabled"] {
            entry[name] = text(item, name) ?? "none"
        }
        found.append(entry)
    }
    return found
}

/// The same items before View opens and while it is open. AppKit validates
/// a menu when it opens, so a closed menu can still have an old title.
func openedFullScreenItems(_ app: AXUIElement, frame name: String) -> [String: Any] {
    var entry: [String: Any] = ["before_opening": fullScreenItems(app)]
    guard let view = viewHeading(app) else { return entry }
    // AXPress can return only after the menu closes, so it gets a timeout.
    AXUIElementSetMessagingTimeout(view, 1.5)
    entry["press"] = AXUIElementPerformAction(view, "AXPress" as CFString).rawValue
    pause(1)
    entry["menu_open"] = text(view, "AXSelected") ?? "unknown"
    entry["open"] = fullScreenItems(app)
    capture(name, area: display)
    tap(53)
    pause(0.8)
    entry["menu_after_escape"] = text(view, "AXSelected") ?? "unknown"
    return entry
}

/// The two shortcuts ArcForge did not answer to, in an application:
/// Control-Command-F for full screen and Control-F2 for the menu bar.
func shortcutCheck(_ pid: pid_t, frame: String) -> [String: Any] {
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, 0.8)
    func fullScreen() -> Bool {
        (attribute(app, "AXWindows") as? [AXUIElement] ?? []).contains { text($0, "AXFullScreen") == "true" }
    }
    func menuFocus() -> String? {
        element(app, "AXMenuBar").flatMap { children($0).first { text($0, "AXSelected") == "true" } }.flatMap { text($0, "AXTitle") }
    }
    NSRunningApplication(processIdentifier: pid)?.activate()
    pause(1)
    var entry: [String: Any] = ["frontmost": NSWorkspace.shared.frontmostApplication?.processIdentifier == pid,
                                "enter_full_screen_item": shortcut(of: "Enter Full Screen", in: app)]
    tap(120, [.maskControl, .maskSecondaryFn])
    entry["control_f2"] = (try? awaitState("menu bar", timeout: 4) { menuFocus() }) ?? "no menu bar item highlighted"
    tap(53)
    pause(0.5)
    // Globe-F is what AppKit's own item shows on recent systems.
    for (name, flags) in [("control_command_f", CGEventFlags([.maskControl, .maskCommand])), ("globe_f", .maskSecondaryFn)] {
        tap(3, flags)
        let entered = (try? awaitState("full screen", timeout: 6) { fullScreen() ? true : nil }) != nil
        entry[name] = entered ? "entered full screen" : "no effect"
        if entered {
            pause(1.5)
            if name == "control_command_f" { entry["view_in_full_screen"] = openedFullScreenItems(app, frame: frame) }
            for window in attribute(app, "AXWindows") as? [AXUIElement] ?? [] {
                AXUIElementSetAttributeValue(window, "AXFullScreen" as CFString, kCFBooleanFalse)
            }
            _ = try? awaitState("windowed", timeout: 8) { fullScreen() ? nil : true }
            pause(1.5)
        }
    }
    return entry
}

/// The same check in TextEdit, as the control for the runner and the events.
func textEditCheck() throws -> [String: Any] {
    let file = output.appendingPathComponent("control.txt")
    try Data("Control for the shortcuts.\n".utf8).write(to: file)
    let open = Process()
    open.executableURL = URL(fileURLWithPath: "/usr/bin/open")
    open.arguments = ["-a", "TextEdit", file.path]
    try open.run()
    open.waitUntilExit()
    let textEdit = try awaitState("TextEdit did not start", timeout: 20) {
        NSWorkspace.shared.runningApplications.first { $0.bundleIdentifier == "com.apple.TextEdit" && $0.isFinishedLaunching }
    }
    pause(2)
    defer { textEdit.terminate() }
    return shortcutCheck(textEdit.processIdentifier, frame: "19-textedit-view-in-full-screen")
}

/// The stop that has the keyboard, in the terms of the Tab cycle.
func tabStop() -> String {
    guard let node = element(appElement, "AXFocusedUIElement") else { return "none" }
    let found = findControls()
    func inside(_ container: AXUIElement?) -> Bool { container.map { isSameOrAncestor($0, of: node) } ?? false }
    let files = mainWindow().flatMap { descendants($0).first { text($0, "AXRole") == "AXOutline" && label($0) == "Files" } }
    let name = label(node) ?? ""
    let role = text(node, "AXRole") ?? "?"
    if inside(found.list) { return "archive list" }
    if inside(files) { return "Files tree" }
    if inside(found.path) { return "path bar" }
    if inside(found.refresh) { return "Refresh" }
    if inside(found.page) { return "page control" }
    if name == "Search Files" { return "Search Files" }
    if role == "AXSplitter" { return "divider" }
    if ["Pin Folder to Sidebar", "Unpin Folder", "Rename Pinned Folder", "Move Location Up", "Move Location Down"].contains(name) {
        return "Files buttons"
    }
    if ["Back", "Forward", fixture.lastPathComponent].contains(name) && role == "AXButton" { return "location bar" }
    if name == "Open Preview Window" { return "Open Preview Window" }
    if let frame = bounds(node), let list = found.list.flatMap(bounds), frame.minX >= list.maxX { return "Inspector" }
    return "\(role): \(name)"
}

/// The whole Tab cycle, and the way out of each AppKit control once an
/// accessibility client has given it the keyboard (#718). Full Keyboard
/// Access adds the AppKit buttons to the cycle; Search Files is always in it.
func tabCycle(_ mode: String, all: Bool) throws -> [String: Any] {
    var problems: [String] = []
    try selectGuide()
    for _ in 0..<40 where tabStop() != "archive list" { try key(48) }
    try require(tabStop() == "archive list", "Tab never reached the archive list")
    var stops: [[String: Any]] = [["stop": "archive list", "element": describe(element(appElement, "AXFocusedUIElement"))]]
    for _ in 0..<40 {
        try key(48)
        pause(0.25)
        let stop = tabStop()
        stops.append(["stop": stop, "element": describe(element(appElement, "AXFocusedUIElement"))])
        if stop == "archive list" { break }
    }
    // The same cycle with Shift-Tab, from the list back to the list.
    var backStops: [[String: Any]] = []
    for _ in 0..<40 {
        try key(48, .maskShift)
        pause(0.25)
        let stop = tabStop()
        backStops.append(["stop": stop, "element": describe(element(appElement, "AXFocusedUIElement"))])
        if stop == "archive list" { break }
    }
    func merged(_ list: [[String: Any]]) -> [String] {
        list.compactMap { $0["stop"] as? String }.reduce(into: []) { if $0.last != $1 { $0.append($1) } }
    }
    let order = merged(stops)
    let backward = ["archive list"] + merged(backStops)
    let previewShown = mainWindow().map { descendants($0).contains { label($0) == "Open Preview Window" && bounds($0) != nil } } ?? false
    let expected = ["archive list", "path bar", "Search Files", "Refresh", "Files buttons", "Files tree", "divider",
                    "page control", "Open Preview Window", "Inspector", "divider", "location bar", "archive list"]
        .filter { all || !["path bar", "Refresh", "page control", "Open Preview Window"].contains($0) }
        .filter { previewShown || $0 != "Open Preview Window" }
    if order != expected { problems.append("the Tab cycle is \(order), not \(expected)") }
    if backward != Array(expected.reversed()) {
        problems.append("the Shift-Tab cycle is \(backward), not \(Array(expected.reversed()))")
    }

    var leaving: [String: Any] = [:]
    for (name, next, previous) in [("path bar", "Search Files", "archive list"), ("Refresh", "Files buttons", "Search Files"),
                                   ("page control", all && previewShown ? "Open Preview Window" : "Inspector", "divider")] {
        for (keyName, flags, target) in [("Tab", [], next), ("Shift-Tab", .maskShift, previous)] as [(String, CGEventFlags, String)] {
            try selectGuide()
            let found = findControls()
            let control = name == "path bar" ? found.path : name == "Refresh" ? found.refresh
                : found.page.flatMap { segment($0, "Overview") ?? $0 }
            guard let control else { problems.append("\(name) missing"); continue }
            let result = AXUIElementSetAttributeValue(control, "AXFocused" as CFString, kCFBooleanTrue)
            pause(0.5)
            let took = tabStop()
            var item: [String: Any] = ["focus_request": result.rawValue, "stop_before": took, "expected": target]
            if took == name {
                try key(48, flags)
                pause(0.5)
                item["stop_after"] = tabStop()
                if tabStop() != target { problems.append("\(keyName) went from \(name) to \(tabStop()), not \(target)") }
            } else {
                item["untested"] = "the control did not take the keyboard"
            }
            leaving["\(name), \(keyName)"] = item
        }
    }
    if !problems.isEmpty { failures.append("\(mode) (#718): \(problems.joined(separator: "; "))") }
    return ["stops": stops, "order": order, "backward_stops": backStops, "backward_order": backward,
            "open_preview_window_shown": previewShown, "leaving": leaving, "problems": problems]
}

/// A folder closes over its selected file (#701): nothing is selected, the
/// keyboard stays at the folder, and opening it again selects nothing.
func collapseOverSelection() throws -> [String: Any] {
    func selection() -> [String] { rows().filter { text($0.1, "AXSelected") == "true" }.map { $0.0 } }
    func row(_ name: String) -> AXUIElement? { rows().first { $0.0.hasPrefix(name) }?.1 }
    func clickRow(_ name: String, _ flags: CGEventFlags = []) throws {
        guard let frame = row(name).flatMap(bounds) else { throw Failure("No \(name) row") }
        let point = CGPoint(x: frame.minX + min(80, frame.width / 2), y: frame.midY)
        postModifiers(flags, down: true)
        for type in [CGEventType.leftMouseDown, .leftMouseUp] {
            let event = CGEvent(mouseEventSource: eventSource, mouseType: type, mouseCursorPosition: point, mouseButton: .left)
            event?.flags = flags
            event?.post(tap: .cghidEventTap)
            pause(0.06)
        }
        postModifiers(flags, down: false)
        pause(0.4)
    }
    func disclose(_ open: Bool) throws {
        guard let zeta = row("Zeta") else { throw Failure("No Zeta row") }
        AXUIElementSetAttributeValue(zeta, "AXDisclosing" as CFString, open as CFBoolean)
        _ = try awaitState("Zeta did not \(open ? "open" : "close")", timeout: 5) { (row("Inner.txt") != nil) == open ? true : nil }
        pause(0.4)
    }
    func deleteEnabled() -> String {
        mainWindow().flatMap { window in children(window).first { text($0, "AXRole") == "AXToolbar" } }
            .flatMap { descendants($0).first { label($0) == "Delete" } }.flatMap { text($0, "AXEnabled") } ?? "no Delete button"
    }
    var steps: [[String: Any]] = []
    var problems: [String] = []
    func note(_ name: String, selected: [String]) {
        let focus = element(appElement, "AXFocusedUIElement")
        let now = selection()
        steps.append(["after": name, "selected": now, "focus": describe(focus), "focus_selected": focus.flatMap { text($0, "AXSelected") } ?? "none",
                      "delete_enabled": deleteEnabled(), "rows": rows().map { $0.0 }])
        // The list names the selected rows from top to bottom.
        if now.count != selected.count || !zip(now.sorted(), selected.sorted()).allSatisfy({ $0.hasPrefix($1) }) {
            problems.append("after \(name) \(now) is selected, not \(selected)")
        }
    }
    func startClosed() throws {
        try disclose(true)
        try clickRow("Inner.txt")
        note("selecting Inner.txt", selected: ["Inner.txt"])
        try disclose(false)
        note("closing Zeta", selected: [])
        let focus = element(appElement, "AXFocusedUIElement")
        if focus.flatMap(label)?.hasPrefix("Zeta") != true { problems.append("the keyboard is not at Zeta: \(describe(focus))") }
        if deleteEnabled() != "false" { problems.append("Delete is \(deleteEnabled()) with nothing selected") }
    }
    try startClosed()
    capture("13-closed-over-selection")
    let order = rows().map { $0.0 }
    guard let index = order.firstIndex(where: { $0.hasPrefix("Zeta") }), index > 0, index + 1 < order.count else {
        throw Failure("Zeta has no row on both sides: \(order)")
    }
    try key(125)
    note("Down", selected: [order[index + 1]])
    try startClosed()
    try key(126)
    note("Up", selected: [order[index - 1]])
    try startClosed()
    try key(124)
    _ = try awaitState("Right did not open Zeta again", timeout: 5) { row("Inner.txt") }
    note("Right opens Zeta again", selected: [])
    try clickRow("Inner.txt")
    try clickRow("Guide.txt", .maskCommand)
    note("selecting Inner.txt and Guide.txt", selected: ["Inner.txt", "Guide.txt"])
    try disclose(false)
    note("closing Zeta over a multiple selection", selected: ["Guide.txt"])
    try require(problems.isEmpty, "Closing a folder over its selection (#701): \(problems.joined(separator: "; "))")
    return ["steps": steps]
}

/// The pixels of the last capture of the main window, addressed in points.
struct Pixels {
    let image: NSBitmapImageRep
    let origin: CGPoint
    let scale: CGFloat
    init?(_ file: String) {
        guard let frame = mainWindow().flatMap(bounds)?.integral.intersection(display),
              let data = try? Data(contentsOf: output.appendingPathComponent(file + ".png")),
              let image = NSBitmapImageRep(data: data) else { return nil }
        self.image = image
        origin = frame.origin
        scale = CGFloat(image.pixelsWide) / frame.width
    }
    func color(_ x: CGFloat, _ y: CGFloat) -> [Int] {
        guard let color = image.colorAt(x: Int((x - origin.x) * scale), y: Int((y - origin.y) * scale))?.usingColorSpace(.sRGB) else { return [] }
        return [color.redComponent, color.greenComponent, color.blueComponent].map { Int(($0 * 255).rounded()) }
    }
    static func distance(_ a: [Int], _ b: [Int]) -> Int { zip(a, b).map { abs($0 - $1) }.max() ?? 0 }
    /// How much of the area differs from its background, in units of the
    /// strongest difference: more for a bolder text of any color.
    func ink(_ area: CGRect) -> Double {
        let background = color(area.minX, area.minY + 3)
        var differences: [Int] = []
        for y in stride(from: area.minY + 2, to: area.maxY - 2, by: 1 / scale) {
            for x in stride(from: area.minX, to: area.maxX, by: 1 / scale) { differences.append(Pixels.distance(color(x, y), background)) }
        }
        guard let most = differences.max(), most > 20 else { return 0 }
        return Double(differences.reduce(0, +)) / Double(most)
    }
}

/// Files shows one highlighted row, with the keyboard on an archive and
/// after the archive is opened; the open archive has a bolder name (#727).
func filesHighlight() throws -> [String: Any] {
    func filesRows() -> [(String, AXUIElement)] {
        guard let window = mainWindow(), let list = descendants(window).first(where: { text($0, "AXRole") == "AXOutline" && label($0) == "Files" }) else { return [] }
        return descendants(list).filter { text($0, "AXRole") == "AXRow" }.compactMap { row in label(row).map { ($0, row) } }
    }
    func named(_ name: String) -> AXUIElement? { filesRows().first { $0.0.hasPrefix(name) }?.1 }
    var steps: [String: Any] = [:]
    var problems: [String] = []
    var ink: [String: Double] = [:]
    func look(_ step: String, frame: String, highlighted: String?) {
        pause(0.8)
        capture(frame)
        guard let pixels = Pixels(frame), let last = filesRows().last.flatMap({ bounds($0.1) }) else { problems.append("\(step): no capture"); return }
        let empty = pixels.color(last.minX + 4, last.maxY + 60)
        var rows: [[String: Any]] = []
        for (name, row) in filesRows() {
            guard let box = bounds(row) else { continue }
            let left = pixels.color(box.minX + 4, box.midY)
            rows.append(["name": name, "color": left, "highlighted": Pixels.distance(left, empty) > 6,
                         "AXSelected": text(row, "AXSelected") ?? "missing", "AXValue": text(row, "AXValue") ?? "",
                         "description": text(row, "AXDescription") ?? "", "help": text(row, "AXHelp") ?? ""])
            if name.hasPrefix("Files sample.zip") {
                ink[step] = pixels.ink(CGRect(x: box.minX + 52, y: box.minY, width: min(140, box.width - 56), height: box.height))
            }
        }
        let shown = rows.filter { $0["highlighted"] as? Bool == true }.compactMap { $0["name"] as? String }
        var buttons: [String: Any] = [:]
        for node in mainWindow().map({ descendants($0) }) ?? [] where text(node, "AXRole") == "AXButton" {
            guard let name = label(node), ["Pin Folder to Sidebar", "Unpin Folder", "Rename Pinned Folder", "Move Location Up", "Move Location Down"].contains(name) else { continue }
            buttons[name] = ["enabled": text(node, "AXEnabled") ?? "missing", "AXHelp": text(node, "AXHelp") ?? "none", "AXDescription": text(node, "AXDescription") ?? "none"]
        }
        if shown.first?.hasPrefix("Files sample.zip") == true {
            for name in ["Unpin Folder", "Rename Pinned Folder", "Move Location Up", "Move Location Down"]
            where (buttons[name] as? [String: String])?["enabled"] != "false" {
                problems.append("\(step): \(name) is not off with an archive selected: \(buttons[name] ?? "missing")")
            }
        }
        steps[step] = ["rows": rows, "buttons": buttons, "sidebar_color": empty, "highlighted": shown, "focus": describe(element(appElement, "AXFocusedUIElement"))]
        if shown.count != 1 || (highlighted.map { !shown[0].hasPrefix($0) } ?? false) {
            problems.append("\(step): \(shown) are highlighted, not only \(highlighted ?? "one row")")
        }
    }
    for _ in 0..<8 where element(appElement, "AXFocusedUIElement").map({ focus in filesRows().contains { CFEqual($0.1, focus) } }) != true { try key(48) }
    guard let downloads = named("Downloads") else { throw Failure("Files has no Downloads row") }
    if named("Files sample.zip") == nil {
        AXUIElementSetAttributeValue(downloads, "AXDisclosing" as CFString, kCFBooleanTrue)
        _ = try awaitState("Downloads did not open", timeout: 6) { named("Files sample.zip") }
    }
    for _ in 0..<6 where element(appElement, "AXFocusedUIElement").flatMap(label)?.hasPrefix("Downloads") != true { try key(125) }
    look("the keyboard on Downloads", frame: "15-files-folder", highlighted: "Downloads")
    try key(125)
    look("the keyboard on the archive", frame: "16-files-archive", highlighted: "Files sample.zip")
    try key(36)
    _ = try awaitState("Return did not open Files sample.zip", timeout: 10) { mainWindow().flatMap { text($0, "AXTitle") }?.contains("Files sample.zip") == true ? true : nil }
    look("the archive is open", frame: "17-files-opened", highlighted: nil)
    if let row = named("Files sample.zip") {
        var names: CFArray?
        AXUIElementCopyAttributeNames(row, &names)
        let all = (names as? [String] ?? []).reduce(into: [String: String]()) { if let value = text(row, $1) { $0[$1] = value } }
        steps["open_archive_attributes"] = all
        if !all.values.contains(where: { $0.contains("Open in this window") }) { problems.append("no attribute of the open archive says Open in this window: \(all)") }
    }
    steps["focus_after_opening"] = describe(element(appElement, "AXFocusedUIElement"))
    let before = ink["the keyboard on Downloads"] ?? 0, after = ink["the archive is open"] ?? 0
    steps["name_ink"] = ink
    if before <= 0 || after < before * 1.05 { problems.append("the open archive's name is not bolder: ink \(before) before, \(after) after") }
    report["files_highlight"] = steps
    try require(problems.isEmpty, "The highlight in Files (#727): \(problems.joined(separator: "; "))")
    return steps
}

func command(_ path: String, _ arguments: [String]) -> (Int32, String) {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: path)
    process.arguments = arguments
    let pipe = Pipe()
    process.standardOutput = pipe
    process.standardError = FileHandle(forWritingAtPath: "/dev/null")
    guard (try? process.run()) != nil else { return (-1, "") }
    let data = pipe.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    return (process.terminationStatus, String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines))
}

/// Finder's list view when a folder closes over its selected file. It is
/// measured on a folder of this tool, and Finder's default view is restored.
func finderCollapse() throws -> [String: Any] {
    let folder = output.appendingPathComponent("finder-collapse", isDirectory: true)
    try? FileManager.default.removeItem(at: folder)
    try FileManager.default.createDirectory(at: folder.appendingPathComponent("Folder"), withIntermediateDirectories: true)
    for file in ["Alpha.txt", "Beta.txt", "Folder/Inside.txt", "Other.txt"] { try Data("x\n".utf8).write(to: folder.appendingPathComponent(file)) }
    let viewStyle = command("/usr/bin/defaults", ["read", "com.apple.finder", "FXPreferredViewStyle"])
    _ = command("/usr/bin/open", ["-a", "Finder", folder.path])
    guard let finder = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.finder").first else {
        throw Failure("Finder is not running")
    }
    let app = AXUIElementCreateApplication(finder.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 1.5)
    func window() -> AXUIElement? {
        (attribute(app, "AXWindows") as? [AXUIElement] ?? []).first { text($0, "AXTitle") == "finder-collapse" }
    }
    _ = try awaitState("Finder did not show the folder", timeout: 15) { window() }
    finder.activate()
    pause(1)
    defer {
        if window() != nil, NSWorkspace.shared.frontmostApplication == finder { tap(13, .maskCommand) }
        let now = command("/usr/bin/defaults", ["read", "com.apple.finder", "FXPreferredViewStyle"])
        if now.0 != viewStyle.0 || now.1 != viewStyle.1 {
            _ = viewStyle.0 == 0
                ? command("/usr/bin/defaults", ["write", "com.apple.finder", "FXPreferredViewStyle", viewStyle.1])
                : command("/usr/bin/defaults", ["delete", "com.apple.finder", "FXPreferredViewStyle"])
        }
    }
    tap(19, .maskCommand)
    func finderRows() -> [(String, AXUIElement)] {
        guard let list = window().flatMap({ descendants($0).first { text($0, "AXRole") == "AXOutline" && !children($0).isEmpty
            && descendants($0, limit: 400).contains { text($0, "AXValue") == "Other.txt" } } }) else { return [] }
        return descendants(list).filter { text($0, "AXRole") == "AXRow" }.compactMap { row in
            descendants(row, limit: 60).first { ["AXTextField", "AXStaticText"].contains(text($0, "AXRole") ?? "") && text($0, "AXValue") != nil }
                .flatMap { text($0, "AXValue") }.map { ($0, row) }
        }
    }
    _ = try awaitState("Finder showed no list view", timeout: 10) { finderRows().count >= 2 ? true : nil }
    func row(_ name: String) -> AXUIElement? { finderRows().first { $0.0 == name }?.1 }
    func triangle() throws -> CGPoint {
        guard let node = row("Folder").flatMap({ descendants($0, limit: 60).first { text($0, "AXRole") == "AXDisclosureTriangle" } }),
              let frame = bounds(node) else { throw Failure("Finder's folder row has no disclosure triangle in AX") }
        return CGPoint(x: frame.midX, y: frame.midY)
    }
    var steps: [[String: Any]] = []
    func note(_ name: String) {
        pause(0.8)
        steps.append(["after": name, "rows": finderRows().map { $0.0 },
                      "selected": finderRows().filter { text($0.1, "AXSelected") == "true" }.map { $0.0 }])
    }
    note("list view")
    var rowAttributes: [String: Any] = [:]
    for name in ["Folder", "Other.txt"] {
        guard let node = row(name) else { continue }
        rowAttributes[name] = ["AXDisclosing": text(node, "AXDisclosing") ?? "missing", "settable": settable(node, "AXDisclosing"),
                               "AXFocused_settable": settable(node, "AXFocused")]
        if name == "Other.txt" { leafSettable["Finder"] = settable(node, "AXDisclosing") }
    }
    click(try triangle())
    _ = try awaitState("The triangle did not open the folder", timeout: 5) { row("Inside.txt") }
    note("triangle opens Folder")
    guard let inside = row("Inside.txt").flatMap(bounds) else { throw Failure("Inside.txt has no frame") }
    click(CGPoint(x: inside.minX + min(90, inside.width / 3), y: inside.midY))
    note("click on Inside.txt")
    click(try triangle())
    _ = try awaitState("The triangle did not close the folder", timeout: 5) { row("Inside.txt") == nil ? true : nil }
    note("triangle closes Folder")
    tap(125)
    note("Down")
    click(try triangle())
    note("triangle opens Folder again")
    guard let again = row("Inside.txt").flatMap(bounds) else { throw Failure("Inside.txt is not back") }
    click(CGPoint(x: again.minX + min(90, again.width / 3), y: again.midY))
    note("second click on Inside.txt")
    click(try triangle())
    _ = try awaitState("The triangle did not close the folder again", timeout: 5) { row("Inside.txt") == nil ? true : nil }
    note("triangle closes Folder a second time")
    tap(126)
    note("Up")
    capture("12-finder-collapse")
    return ["steps": steps, "default_view_before": viewStyle.1, "rows": rowAttributes]
}

/// Enter or leave full screen: Control-Command-F, else the window's own
/// AXFullScreen. Returns which one worked.
func setFullScreen(_ on: Bool) throws -> String {
    let done = { () -> Bool? in
        guard let window = mainWindow(), let frame = bounds(window) else { return nil }
        return text(window, "AXFullScreen") == (on ? "true" : "false")
            && (frame.width >= display.width - 1) == on ? true : nil
    }
    try key(3, [.maskControl, .maskCommand])
    if (try? awaitState("full screen", timeout: 6, done)) != nil { pause(1.5); return "Control-Command-F" }
    capture("failure-full-screen-keys-\(on ? "enter" : "leave")")
    guard let window = mainWindow() else { throw Failure("No window to set AXFullScreen on") }
    let result = AXUIElementSetAttributeValue(window, "AXFullScreen" as CFString, on as CFBoolean)
    if (try? awaitState("full screen", timeout: 8, done)) != nil { pause(1.5); return "AXFullScreen" }
    throw Failure("Neither Control-Command-F nor AXFullScreen (result \(result.rawValue)) "
        + "\(on ? "entered" : "left") full screen: window \(rect(bounds(window))), "
        + "AXFullScreen \(text(window, "AXFullScreen") ?? "missing"), View menu \(menuTitles("View"))")
}

/// A request to focus a row, as VoiceOver makes it, with three rows
/// selected before: what is selected and focused after it (#712).
func rowFocusRequest() throws -> [String: Any] {
    let selection = { rows().filter { text($0.1, "AXSelected") == "true" }.map { $0.0 } }
    try key(0, .maskCommand)
    _ = try awaitState("Command-A did not select every row") { selection().count == rows().count ? true : nil }
    var entry: [String: Any] = ["selected_before": selection()]
    guard let (name, row) = rows().last else { throw Failure("No row to focus") }
    var settable = DarwinBoolean(false)
    AXUIElementIsAttributeSettable(row, "AXFocused" as CFString, &settable)
    entry["row"] = name
    entry["focus_settable"] = settable.boolValue
    entry["result"] = AXUIElementSetAttributeValue(row, "AXFocused" as CFString, kCFBooleanTrue).rawValue
    pause(0.6)
    entry["selected_after"] = selection()
    entry["focus_after"] = describe(element(appElement, "AXFocusedUIElement"))
    capture("08-row-focus-request")
    // From another pane the request must bring the keyboard to the list. A
    // row outside the selection replaces it; a row of a multiple selection
    // leaves it as it is.
    var problems: [String] = []
    for (several, case_) in [(false, "one other row selected"), (true, "every row selected")] {
        guard let search = findControls().search, let field = bounds(search), let first = rows().first,
              let other = rows().first(where: { $0.0.hasPrefix("Guide.txt") }), let frame = bounds(other.1) else {
            throw Failure("No Search Files field or rows for \(case_)")
        }
        click(CGPoint(x: frame.minX + min(80, frame.width / 2), y: frame.midY))
        pause(0.4)
        if several { try key(0, .maskCommand); pause(0.4) }
        let before = selection()
        click(CGPoint(x: field.midX, y: field.midY))
        pause(0.3)
        var part: [String: Any] = ["row": first.0, "selected_before": before,
                                   "focus_before": describe(element(appElement, "AXFocusedUIElement"))]
        part["result"] = AXUIElementSetAttributeValue(first.1, "AXFocused" as CFString, kCFBooleanTrue).rawValue
        pause(0.8)
        let focus = element(appElement, "AXFocusedUIElement")
        part["focus_after"] = describe(focus)
        part["selected_after"] = selection()
        if focus.flatMap(label) != first.0 {
            problems.append("\(case_): the request was for \(first.0), the focused element is \(describe(focus)) (#733)")
        }
        if selection() != (several ? before : [first.0]) {
            problems.append("\(case_): \(selection()) is selected after the request, \(before) before it")
        }
        // Where does a key go? Down moves the selection if the list has it.
        try key(125)
        pause(0.3)
        part["selected_after_down"] = selection()
        entry["from_search_files, \(case_)"] = part
    }
    if let search = findControls().search, let field = bounds(search),
       let row = outlineRows("Files").first, let node = row["element"] {
        click(CGPoint(x: field.midX, y: field.midY))
        pause(0.3)
        let before = describe(element(appElement, "AXFocusedUIElement"))
        let result = AXUIElementSetAttributeValue(node as! AXUIElement, "AXFocused" as CFString, kCFBooleanTrue)
        pause(0.8)
        let focus = element(appElement, "AXFocusedUIElement")
        entry["from_search_files, a Files row"] = ["row": row["name"] ?? "", "result": result.rawValue, "focus_before": before, "focus_after": describe(focus)]
        if focus.flatMap(label) != row["name"] as? String { problems.append("a Files row: the keyboard stayed at \(describe(focus)) (#733)") }
    } else { problems.append("no Files row to focus") }
    report["row_focus_request"] = entry
    try require(problems.isEmpty, "A focus request on a row from Search Files: \(problems.joined(separator: "; "))")
    try require(settable.boolValue && (entry["selected_after"] as? [String])?.contains(name) == true,
                "A focus request on \(name) did not select it: \(entry)")
    return entry
}

/// After a click on a row the keyboard is in the list: one Shift-Tab goes
/// back to the archive name and one Tab returns to the row (#703).
func tabAfterClick() throws -> [String: Any] {
    guard let (name, row) = rows().last, let frame = bounds(row) else { throw Failure("No row to click") }
    click(CGPoint(x: frame.minX + min(80, frame.width / 2), y: frame.midY))
    _ = try awaitState("The click did not select \(name)") { text(row, "AXSelected") == "true" ? true : nil }
    var entry: [String: Any] = ["row": name, "focus_after_click": describe(element(appElement, "AXFocusedUIElement"))]
    try key(48, .maskShift)
    pause(0.4)
    let back = element(appElement, "AXFocusedUIElement")
    entry["after_shift_tab"] = describe(back)
    try key(48)
    pause(0.4)
    let forward = element(appElement, "AXFocusedUIElement")
    entry["after_tab"] = describe(forward)
    try require(back.map { text($0, "AXRole") == "AXButton" && label($0) == fixture.lastPathComponent } == true,
                "One Shift-Tab after a click on a row did not reach the archive name: \(entry)")
    try require(forward.flatMap(label) == name, "One Tab did not return to the clicked row: \(entry)")
    return entry
}

/// Whether AXDisclosing is settable on a row that cannot open: in ArcForge
/// by list, and in Finder as the native answer (#715).
var leafSettable: [String: Bool] = [:]
var disclosureProblems: [String] = []

func settable(_ node: AXUIElement, _ name: String) -> Bool {
    var value = DarwinBoolean(false)
    return AXUIElementIsAttributeSettable(node, name as CFString, &value) == .success && value.boolValue
}

/// The rows of an outline as an accessibility client reads them.
func outlineRows(_ title: String) -> [[String: Any]] {
    guard let window = mainWindow(), let list = descendants(window).first(where: {
        text($0, "AXRole") == "AXOutline" && label($0) == title && bounds($0) != nil
    }) else { return [] }
    let flag = { (value: String?) -> Any in
        switch value {
        case "true", "1": return true
        case "false", "0": return false
        default: return "missing"
        }
    }
    return descendants(list).filter { text($0, "AXRole") == "AXRow" }
        .sorted { (bounds($0)?.minY ?? 0) < (bounds($1)?.minY ?? 0) }
        .map { row in
            var settable = DarwinBoolean(false)
            AXUIElementIsAttributeSettable(row, "AXDisclosing" as CFString, &settable)
            return ["name": label(row) ?? "", "open": flag(text(row, "AXDisclosing")), "settable": settable.boolValue,
                    "level": text(row, "AXDisclosureLevel").flatMap { Int($0) } ?? -1,
                    "index": text(row, "AXIndex").flatMap { Int($0) } ?? -1, "element": row]
        }
}

func plain(_ rows: [[String: Any]]) -> [[String: Any]] { rows.map { $0.filter { $0.key != "element" } } }

/// AXDisclosedRows of a row through every call a client has for it (#739).
func disclosedRows(_ row: AXUIElement) -> [String: Any] {
    let name = "AXDisclosedRows" as CFString
    var names: CFArray?
    AXUIElementCopyAttributeNames(row, &names)
    var count: CFIndex = -1
    let counted = AXUIElementGetAttributeValueCount(row, name, &count)
    var value: CFTypeRef?
    let copied = AXUIElementCopyAttributeValue(row, name, &value)
    var part: CFArray?
    let ranged = AXUIElementCopyAttributeValues(row, name, 0, 100, &part)
    let rows: [AXUIElement] = value as? [AXUIElement] ?? []
    let partCount: Int = (part as? [AnyObject])?.count ?? -1
    var entry: [String: Any] = ["listed": (names as? [String] ?? []).contains("AXDisclosedRows")]
    entry["count"] = ["result": Int(counted.rawValue), "value": count]
    entry["copy"] = ["result": Int(copied.rawValue), "rows": rows.compactMap { label($0) }]
    entry["range_0_100"] = ["result": Int(ranged.rawValue), "rows": partCount]
    return entry
}

/// An open folder counts all its rows and returns the ones that exist.
func disclosedRowsProblem(_ name: String, _ facts: [String: Any], count expected: Int, complete: Bool) -> String? {
    let count = facts["count"] as? [String: Int] ?? [:]
    let rows = (facts["copy"] as? [String: Any])?["rows"] as? [String] ?? []
    let range = facts["range_0_100"] as? [String: Int] ?? [:]
    let found = complete ? rows.count == expected : (1...expected).contains(rows.count)
    let good = facts["listed"] as? Bool == true && count["value"] == expected && found && range["result"] == 0
    return good ? nil : "\(name) has \(expected) rows and AXDisclosedRows is \(facts) (#739)"
}
func noDisclosedRowsProblem(_ name: String, _ facts: [String: Any]) -> String? {
    facts["listed"] as? Bool == false && (facts["copy"] as? [String: Any])?["result"] as? Int != 0
        ? nil : "\(name) is not an open folder and AXDisclosedRows is \(facts) (#739)"
}

/// Opens a folder and then closes it through AXDisclosing, with its state,
/// the level of its child and the index of every row checked each time.
func disclosureCheck(_ title: String, folder: String, child: String, frame: String) throws -> [String: Any] {
    var entry: [String: Any] = [:]
    func named(_ name: String) -> [String: Any]? {
        outlineRows(title).first { ($0["name"] as? String)?.hasPrefix(name) == true }
    }
    func set(_ open: Bool) throws -> String {
        guard let row = named(folder)?["element"] else { throw Failure("\(title): no \(folder) row") }
        let result = AXUIElementSetAttributeValue(row as! AXUIElement, "AXDisclosing" as CFString, open as CFBoolean)
        let done = (try? awaitState("disclosure", timeout: 5) {
            named(folder)?["open"] as? Bool == open && (named(child) != nil) == open ? true : nil
        }) != nil
        let state = outlineRows(title)
        entry[open ? "opened" : "closed"] = plain(state)
        // Every row below the folder until the next one of its level.
        let start = state.firstIndex { ($0["name"] as? String)?.hasPrefix(folder) == true } ?? 0
        let below = state.dropFirst(start + 1).prefix { ($0["level"] as? Int ?? 0) > 0 }.count
        var facts: [String: Any] = [:]
        for name in open ? [folder, child] : [folder] {
            guard let element = named(name)?["element"] else { continue }
            let value = disclosedRows(element as! AXUIElement)
            facts[name] = value
            let problem = open && name == folder ? disclosedRowsProblem("\(title): \(name)", value, count: below, complete: true)
                : noDisclosedRowsProblem("\(title): \(name)", value)
            if let problem { disclosureProblems.append(problem) }
        }
        entry[open ? "disclosed_rows_open" : "disclosed_rows_closed"] = facts
        try require(done, "\(title): setting AXDisclosing to \(open) on \(folder) (result \(result.rawValue)) "
            + "did not \(open ? "open" : "close") it: \(plain(state))")
        try require(state.enumerated().allSatisfy { $0.offset == $0.element["index"] as? Int },
                    "\(title): AXIndex does not count the rows from 0: \(plain(state))")
        try require(named(folder)?["level"] as? Int == 0 && named(folder)?["settable"] as? Bool == true,
                    "\(title): \(folder) is not a settable folder of level 0: \(plain(state))")
        if open {
            try require(named(child)?["level"] as? Int == 1, "\(title): \(child) is not of level 1: \(plain(state))")
            // VoiceOver calls a row collapsed when AXDisclosing is readable and
            // settable. A native row that cannot open is not settable; AppKit
            // reports ArcForge's rows as settable, so theirs must not be readable.
            leafSettable[title] = named(child)?["settable"] as? Bool
            if named(child)?["settable"] as? Bool == true, named(child)?["open"] is Bool {
                disclosureProblems.append("\(title): \(child) has a readable and settable AXDisclosing, as a closed folder (#715)")
            }
            capture(frame)
        }
        return "ok"
    }
    entry["at_start"] = plain(outlineRows(title))
    // Start closed, whatever the outline showed.
    if named(folder)?["open"] as? Bool == true { entry["first_close"] = try set(false) }
    try require(named(folder)?["open"] as? Bool == false, "\(title): \(folder) does not report that it is closed: \(entry)")
    _ = try set(true)
    _ = try set(false)
    _ = try set(true)
    return entry
}

/// A search holds the outline's folders open: they say so and cannot be
/// closed. Files rows always offer it, so theirs are only recorded.
func disclosureDuringSearch() throws -> [String: Any] {
    try key(3, .maskCommand)
    pause(0.4)
    for (code, letter) in [(15, "r"), (14, "e"), (0, "a"), (2, "d")] as [(CGKeyCode, String)] {
        try key(code, unicode: letter)
    }
    let state = try? awaitState("search", timeout: 6) { () -> [[String: Any]]? in
        let rows = outlineRows("Archive contents")
        let names = rows.compactMap { $0["name"] as? String }
        return names.contains { $0.hasPrefix("Readme.txt") } && !names.contains { $0.hasPrefix("Plan.txt") } ? rows : nil
    }
    capture("10-outline-search")
    let seen = plain(state ?? outlineRows("Archive contents"))
    try key(53)
    let folder = seen.first { ($0["name"] as? String)?.hasPrefix("Docs") == true }
    try require(state != nil, "The search did not filter the outline to Docs/Readme.txt: \(seen)")
    leafSettable["Docs during a search"] = folder?["settable"] as? Bool
    try require(folder?["open"] as? Bool == true, "Docs does not report an open folder during a search: \(seen)")
    return ["rows": seen]
}

/// A folder of 200 files in a narrow window: more rows than the list draws,
/// and rows wider than the list. AXDisclosedRows has the true number (#739),
/// and no row is in front of the headings, the Inspector or a divider (#738).
func longFolder() throws -> [String: Any] {
    let archive = output.appendingPathComponent("Long folder.zip")
    try python("""
    import sys, zipfile
    with zipfile.ZipFile(sys.argv[1], "w") as archive:
        for name in [f"Big/Item {number:03}.txt" for number in range(1, 201)] + ["Guide.txt", "Notes.txt"]:
            archive.writestr(zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0)), f"{name} for the placement check.\\n")
    """, [archive.path])
    application = try launch(archive)
    var entry: [String: Any] = [:]
    func row(_ name: String) -> AXUIElement? { rows().first { $0.0.hasPrefix(name) }?.1 }
    var size = CGSize(width: 1000, height: 720)
    if let window = mainWindow(), let value = AXValueCreate(.cgSize, &size) {
        AXUIElementSetAttributeValue(window, "AXSize" as CFString, value)
    }
    _ = try stableFrame { _ in true }
    entry["window"] = rect(mainWindow().flatMap(bounds))
    try selectGuide()
    guard let big = row("Big") else { throw Failure("No Big row") }
    entry["closed"] = disclosedRows(big)
    if let problem = noDisclosedRowsProblem("Big, closed", disclosedRows(big)) { disclosureProblems.append(problem) }
    AXUIElementSetAttributeValue(big, "AXDisclosing" as CFString, kCFBooleanTrue)
    _ = try awaitState("Big did not open", timeout: 6) { row("Item 001.txt") }
    pause(0.6)
    if let open = row("Big") {
        let facts = disclosedRows(open)
        entry["open"] = facts
        entry["rows_in_the_tree"] = rows().count
        if let problem = disclosedRowsProblem("Big", facts, count: 200, complete: false) { disclosureProblems.append(problem) }
    }
    capture("20-long-folder")
    let names = ["Back", "Name", "Item 001.txt"] + pageNames
    entry["positions_at_the_top"] = elementsAtTheirPositions("long folder in a narrow window", expect: names)
    // Scroll by a part of a row, so that the first row is cut off.
    if let list = findControls().list.flatMap(bounds) {
        mouse(.mouseMoved, CGPoint(x: list.minX + 60, y: list.midY))
        for _ in 0..<3 {
            let event = CGEvent(scrollWheelEvent2Source: eventSource, units: .pixel, wheelCount: 1, wheel1: -50, wheel2: 0, wheel3: 0)
            event?.post(tap: .cghidEventTap)
            pause(0.2)
        }
        pause(0.8)
        mouse(.mouseMoved, CGPoint(x: 20, y: 60))
        pause(0.8)
    }
    capture("21-long-folder-scrolled")
    entry["rows_after_scrolling"] = rows().prefix(4).map { ["name": $0.0, "frame": rect(bounds($0.1))] as [String: Any] }
    entry["positions_after_scrolling"] = elementsAtTheirPositions("long folder after scrolling", expect: ["Back", "Name"] + pageNames)
    return entry
}

func stableFrame(_ check: (CGRect) -> Bool) throws -> CGRect {
    var last: CGRect?
    return try awaitState("The window frame did not settle", timeout: 15) { () -> CGRect? in
        guard let frame = mainWindow().flatMap(bounds) else { return nil }
        defer { last = frame }
        if let last, last == frame, check(frame) { return frame }
        pause(0.35)
        return nil
    }
}

do {
    try python("""
    import sys, zipfile
    with zipfile.ZipFile(sys.argv[1], "w") as archive:
        for name in ("Guide.txt", "Notes.txt", "Plan.txt", "Docs/Readme.txt", "Zeta/Inner.txt", "Zoom.txt"):
            archive.writestr(zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0)), f"{name} for the placement check.\\n")
    """, [fixture.path])
    // An archive in Downloads gives the Files tree a row of level 1.
    let sample = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Downloads/Files sample.zip")
    try? FileManager.default.removeItem(at: sample)
    try FileManager.default.copyItem(at: fixture, to: sample)
    defer { try? FileManager.default.removeItem(at: sample) }
    let preferences = output.appendingPathComponent("settings", isDirectory: true)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    application = try launch()
    try selectGuide()
    pause(0.8)

    let ordinary = record("ordinary")
    capture("01-ordinary")
    let besideLists = ["Back", "Forward", fixture.lastPathComponent, "Pin Folder to Sidebar", "Unpin Folder", "Rename Pinned Folder",
                       "Move Location Up", "Move Location Down", "Search Files", "Refresh Folder", "Guide.txt", "Documents"] + pageNames
    var positions: [String: Any] = ["Overview": elementsAtTheirPositions("Overview page", expect: besideLists + ["Open Preview Window"])]
    for page in ["Information", "Overview"] {
        guard let item = findControls().page.flatMap({ segment($0, page) }), let frame = bounds(item) else { continue }
        click(CGPoint(x: frame.midX, y: frame.midY))
        pause(1)
        if page == "Information" { positions[page] = elementsAtTheirPositions("Information page", expect: ["Checksum algorithm"]) }
    }
    report["elements_at_positions"] = positions

    // Full screen with Control-Command-F, then back.
    report["view_menu"] = menuTitles("View")
    do {
        let entered = try setFullScreen(true)
        capture("02-full-screen")
        let inside = openedFullScreenItems(appElement, frame: "02-view-in-full-screen")
        _ = record("full screen", baseline: ordinary)
        let left = try setFullScreen(false)
        capture("03-after-full-screen")
        let outside = openedFullScreenItems(appElement, frame: "03-view-in-a-window")
        report["full_screen"] = ["entered_by": entered, "left_by": left, "menu_in_full_screen": inside, "menu_in_a_window": outside]
        for (menu, title) in [(inside, "Exit Full Screen"), (outside, "Enter Full Screen")] {
            let items = menu["open"] as? [[String: Any]] ?? []
            // The image browser opens a different window. Keep it in the
            // report, but count only the commands for the current window.
            let windowItems = items.filter { $0["AXTitle"] as? String != "Browse Images in Full Screen" }
            if windowItems.count != 1 || windowItems[0]["AXTitle"] as? String != title
                || windowItems[0]["AXEnabled"] as? String != "true" {
                failures.append("The open View menu does not show one \(title) item (#732): \(items)")
            }
        }
        _ = record("after full screen", baseline: ordinary)
        try require(entered == "Control-Command-F" && left == "Control-Command-F",
                    "Control-Command-F did not enter and leave full screen (#732): \(report["full_screen"] ?? "")")
    } catch {
        // The other window states can still be checked.
        failures.append(String(describing: error))
    }

    // A live resize: drag the right window edge with the button held, and
    // check the controls in the middle of the drag.
    guard let before = mainWindow().flatMap(bounds) else { throw Failure("No window frame before the resize") }
    let start = CGPoint(x: before.maxX + 2, y: before.midY)
    mouse(.mouseMoved, start)
    pause(0.2)
    mouse(.leftMouseDown, start)
    pause(0.1)
    var during: [String: Any] = [:]
    for stepIndex in 1...16 {
        mouse(.leftMouseDragged, CGPoint(x: start.x - CGFloat(stepIndex * 10), y: start.y))
        pause(0.05)
        if stepIndex == 8 {
            pause(0.3)
            capture("04-live-resize")
            during = record("during live resize", operateControls: false, baseline: ordinary)
        }
    }
    mouse(.leftMouseUp, CGPoint(x: start.x - 160, y: start.y))
    pause(1)
    let resized = mainWindow().flatMap(bounds)
    report["live_resize"] = ["before": rect(before), "during": during["window"] ?? [], "after": rect(resized),
                             "drag_resized": resized.map { abs($0.width - before.width) > 40 } ?? false]
    if resized.map({ abs($0.width - before.width) > 40 }) != true {
        // The drag did not resize the window: resize it through AX instead.
        var size = CGSize(width: before.width - 160, height: before.height)
        if let window = mainWindow(), let value = AXValueCreate(.cgSize, &size) {
            let result = AXUIElementSetAttributeValue(window, "AXSize" as CFString, value)
            report["ax_resize"] = result == .success ? "success" : "error \(result.rawValue)"
            pause(0.1)
            _ = record("right after AX resize", operateControls: false, baseline: ordinary)
        }
    }
    _ = try stableFrame { _ in true }
    capture("05-after-live-resize")
    _ = record("after live resize", baseline: ordinary)

    // View > Hide Toolbar and Show Toolbar with Command-Option-T.
    try key(17, [.maskCommand, .maskAlternate])
    _ = try awaitState("Command-Option-T did not hide the toolbar") { toolbarFrame() == nil ? true : nil }
    pause(1)
    capture("06-toolbar-hidden")
    _ = record("toolbar hidden", baseline: ordinary)
    try key(17, [.maskCommand, .maskAlternate])
    _ = try awaitState("Command-Option-T did not show the toolbar again") { toolbarFrame() != nil ? true : nil }
    pause(1)
    capture("07-toolbar-shown")
    _ = record("toolbar shown again", baseline: ordinary)
    do { report["tab_after_click"] = try tabAfterClick() } catch { failures.append(String(describing: error)) }
    do { report["row_focus_request"] = try rowFocusRequest() } catch { failures.append(String(describing: error)) }
    for (title, folder, child, frame) in [
        ("Archive contents", "Docs", "Readme.txt", "09-outline-folder-open"),
        ("Files", "Downloads", "Files sample.zip", "11-files-folder-open"),
    ] {
        do {
            report["disclosure: \(title)"] = try disclosureCheck(title, folder: folder, child: child, frame: frame)
        } catch { failures.append(String(describing: error)) }
        if title == "Archive contents" {
            do { report["disclosure_during_search"] = try disclosureDuringSearch() } catch { failures.append(String(describing: error)) }
        }
    }
} catch {
    failures.append(String(describing: error))
}
if application.isRunning {
    let shortcuts = shortcutCheck(application.processIdentifier, frame: "18-view-in-full-screen")
    report["shortcuts: ArcForge"] = shortcuts
    for key in ["control_command_f", "globe_f"] where shortcuts[key] as? String != "entered full screen" {
        failures.append("\(key) does not enter full screen (#732): \(shortcuts[key] ?? "not tried")")
    }
    application.terminate()
    application.waitUntilExit()
}
// Full Keyboard Access off and on. An application reads it at launch, so
// ArcForge starts anew for each, and the runner's value returns at the end.
let accessBefore = command("/usr/bin/defaults", ["read", "-g", "AppleKeyboardUIMode"])
report["keyboard_access_before"] = accessBefore.0 == 0 ? accessBefore.1 : "not set"
for (mode, value) in [("Full Keyboard Access off", "0"), ("Full Keyboard Access on", "2")] {
    _ = command("/usr/bin/defaults", ["write", "-g", "AppleKeyboardUIMode", "-int", value])
    let effective = command(CommandLine.arguments[0], ["--keyboard-access"]).1
    do {
        application = try launch()
        var entry = try tabCycle(mode, all: value == "2")
        entry["effective"] = effective
        report["tab_cycle: \(mode)"] = entry
    } catch { failures.append("\(mode): \(error)") }
    if application.isRunning {
        application.terminate()
        application.waitUntilExit()
    }
}
_ = accessBefore.0 == 0
    ? command("/usr/bin/defaults", ["write", "-g", "AppleKeyboardUIMode", "-int", accessBefore.1])
    : command("/usr/bin/defaults", ["delete", "-g", "AppleKeyboardUIMode"])
do {
    application = try launch()
    report["collapse_over_selection"] = try collapseOverSelection()
} catch { failures.append(String(describing: error)) }
if application.isRunning {
    application.terminate()
    application.waitUntilExit()
}
do {
    let sample = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Downloads/Files sample.zip")
    try? FileManager.default.removeItem(at: sample)
    try FileManager.default.copyItem(at: fixture, to: sample)
    defer { try? FileManager.default.removeItem(at: sample) }
    application = try launch()
    report["files_highlight"] = try filesHighlight()
} catch { failures.append(String(describing: error)) }
if application.isRunning {
    application.terminate()
    application.waitUntilExit()
}
do { report["long_folder"] = try longFolder() } catch { failures.append("Long folder: \(error)") }
if application.isRunning {
    application.terminate()
    application.waitUntilExit()
}
do { report["finder_collapse"] = try finderCollapse() } catch { report["finder_collapse"] = "not measured: \(error)" }
report["disclosing_settable_on_rows_that_cannot_open"] = leafSettable
failures += Set(disclosureProblems).sorted()
do { report["shortcuts: TextEdit"] = try textEditCheck() } catch { report["shortcuts: TextEdit"] = String(describing: error) }
report["states"] = states
report["notes"] = notes
report["frames"] = frames
report["failures"] = failures
report["status"] = failures.isEmpty ? "passed" : "failed"
if application.isRunning {
    application.terminate()
    application.waitUntilExit()
}
let data = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
try data.write(to: output.appendingPathComponent("placement.json"))
if !failures.isEmpty {
    fputs(failures.joined(separator: "\n") + "\n", stderr)
    exit(1)
}
