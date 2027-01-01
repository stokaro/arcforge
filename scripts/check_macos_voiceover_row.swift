// Ask VoiceOver what it says while the keyboard drives ArcForge (#41).
//
// Opens a small ZIP with a folder, starts VoiceOver and sends Quartz key
// events: arrow keys on the archive rows and in the Files tree, the Tab
// trail through the list, VO-Shift-F5 on each AppKit control, VO-Backslash
// on a folder of both lists, VoiceOver cursor moves over a multiple selection, the rotor,
// View > Sort By and a VO-Right sweep across the window. The folder and the
// multiple selection are then repeated on a plain NSOutlineView, to compare
// with what a native list does. New ArcForge windows show the first entry
// of the VoiceOver cursor into Files and into the archive list, in each of
// its views, while Search Files has the keyboard (#746); a native outline
// beside an NSSearchField gets the same keys. After each key it reads VoiceOver's
// last phrase through its AppleScript interface (`content of last phrase`).
// The AppleScript route works only after VoiceOver's "Allow VoiceOver to be controlled with
// AppleScript" setting is on, which a runner can set only with SIP disabled;
// the report records every failure as it happened. The packaged checks may raise the app window and focus the
// control without activating it. The tool stops VoiceOver before it exits.
//
// Usage: check_macos_voiceover_row ARCFORGE ARCHIVE|--unpacker-link|--new-archive OUTPUT.json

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
    // Keep diagnostics out of numeric preference readbacks.
    process.standardError = executable == "/usr/bin/defaults" ? FileHandle.nullDevice : pipe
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

/// The phrases of VoiceOver with the time they were read. One osascript asks
/// for the last phrase without a break and writes each new one. A new
/// osascript for each question takes about 0.2 s and misses phrases that
/// another one follows sooner.
final class SpokenPhrases {
    private let process = Process()
    private let lock = NSLock()
    private var unread = ""
    private var read: [(time: Date, phrase: String)] = []
    func start() {
        let script = """
        set AppleScript's text item delimiters to " "
        set previous to ""
        repeat
            try
                tell application "VoiceOver" to set phrase to content of last phrase
                if phrase is not previous then
                    log (paragraphs of phrase) as text
                    set previous to phrase
                end if
            end try
        end repeat
        """
        process.executableURL = URL(fileURLWithPath: "/usr/bin/osascript")
        process.arguments = ["-e", script]
        let pipe = Pipe()
        process.standardError = pipe
        process.standardOutput = FileHandle.nullDevice
        pipe.fileHandleForReading.readabilityHandler = { [self] handle in
            let now = Date()
            lock.lock()
            defer { lock.unlock() }
            unread += String(decoding: handle.availableData, as: UTF8.self)
            while let end = unread.firstIndex(of: "\n") {
                let phrase = unread[..<end].trimmingCharacters(in: .whitespaces)
                unread = String(unread[unread.index(after: end)...])
                if !phrase.isEmpty { read.append((now, phrase)) }
            }
        }
        try? process.run()
    }
    /// The phrases since the last call.
    func take() -> [(time: Date, phrase: String)] {
        lock.lock()
        defer { lock.unlock(); read = [] }
        return read
    }
    func stop() { if process.isRunning { process.terminate() } }
}
let spoken = SpokenPhrases()

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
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

func tree(_ root: AXUIElement, limit: Int = 4000) -> [AXUIElement] {
    var nodes = [root]
    var index = 0
    while index < nodes.count && nodes.count < limit {
        nodes += kids(nodes[index])
        index += 1
    }
    return nodes
}

func mainWindow(_ app: AXUIElement) -> AXUIElement? {
    guard let window = attribute(app, "AXMainWindow"), CFGetTypeID(window) == AXUIElementGetTypeID() else { return nil }
    return (window as! AXUIElement)
}

/// The outline with this name, such as "Archive contents" or "Files".
func outline(_ app: AXUIElement, _ title: String) -> AXUIElement? {
    mainWindow(app).flatMap { tree($0).first {
        ["AXOutline", "AXTable"].contains(string($0, "AXRole") ?? "") && name($0) == title && frame($0) != nil
    } }
}

func rowName(_ row: AXUIElement) -> String {
    for node in tree(row, limit: 40) {
        // An item of Columns and Icons has its state and kind as the title.
        if string(node, "AXRole") == "AXStaticText", string(node, "AXTitle") != nil, let text = string(node, "AXValue") { return text }
        if let text = string(node, "AXTitle") ?? string(node, "AXDescription") { return text }
        if ["AXRow", "AXStaticText"].contains(string(node, "AXRole") ?? ""), let text = string(node, "AXValue"),
           !["true", "false", "0", "1"].contains(text) { return text }
    }
    return ""
}

/// The archive rows with the state a screen reader can get.
func rowStates(_ app: AXUIElement, in title: String = "Archive contents") -> [[String: String]] {
    guard let list = outline(app, title) else { return [] }
    return tree(list).filter { string($0, "AXRole") == "AXRow" }.map { node in
        var entry = ["name": rowName(node)]
        for attribute in ["AXSelected", "AXDisclosing", "AXDisclosureLevel", "AXIndex"] {
            entry[attribute] = string(node, attribute) ?? "missing"
        }
        var settable = DarwinBoolean(false)
        let result = AXUIElementIsAttributeSettable(node, "AXDisclosing" as CFString, &settable)
        entry["AXDisclosing settable"] = result == .success ? "\(settable.boolValue)" : "error \(result.rawValue)"
        return entry
    }
}

func rowLabels(_ app: AXUIElement) -> [String] { rowStates(app).compactMap { $0["name"] } }

func selection(_ app: AXUIElement) -> [String] {
    rowStates(app).filter { $0["AXSelected"] == "true" }.compactMap { $0["name"] }
}

/// Whether keyboard focus is the named outline or inside it.
func focusIsIn(_ app: AXUIElement, _ title: String) -> Bool {
    guard let list = outline(app, title), let value = attribute(app, "AXFocusedUIElement"),
          CFGetTypeID(value) == AXUIElementGetTypeID() else { return false }
    var current: AXUIElement? = (value as! AXUIElement)
    for _ in 0..<10 {
        guard let node = current else { return false }
        if CFEqual(node, list) { return true }
        guard let parent = attribute(node, "AXParent"), CFGetTypeID(parent) == AXUIElementGetTypeID() else { return false }
        current = (parent as! AXUIElement)
    }
    return false
}

/// What VoiceOver itself reports under its cursor.
func voiceOverCursor() -> String {
    let result = appleScript("tell application \"VoiceOver\" to return text under cursor of vo cursor")
    return result.0 == 0 ? result.1 : "error \(result.0): \(result.1)"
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
func describeFrame(_ node: AXUIElement) -> String {
    guard let box = frame(node) else { return "none" }
    return "\(box)"
}
func roleAndName(_ node: AXUIElement) -> String { (string(node, "AXRole") ?? "?") + ": " + (name(node) ?? "") }

/// The element at a point, with its parents: role, name, frame and the
/// number of children.
func elementsAt(_ point: CGPoint, in app: AXUIElement) -> [String] {
    var hit: AXUIElement?
    let result = AXUIElementCopyElementAtPosition(app, Float(point.x), Float(point.y), &hit)
    guard result == .success else { return ["error \(result.rawValue)"] }
    var chain: [String] = []
    // What is inside the element, such as the group of a tooltip.
    for node in hit.map({ tree($0, limit: 12) })?.dropFirst() ?? [] {
        let subrole = string(node, "AXSubrole") ?? ""
        let value = string(node, "AXValue") ?? ""
        chain.append("inside: " + roleAndName(node) + " " + subrole + " " + value + " " + describeFrame(node))
    }
    let insideCount = chain.count
    while let node = hit, chain.count < insideCount + 7 {
        let value = string(node, "AXValue") ?? ""
        chain.append(roleAndName(node) + " " + value + " " + describeFrame(node) + " children \(kids(node).count)")
        hit = attribute(node, "AXParent").flatMap { CFGetTypeID($0) == AXUIElementGetTypeID() ? ($0 as! AXUIElement) : nil }
    }
    return chain
}

/// The buttons that #738 found covered by the list or the tree on Windows.
let besideLists = [("back", "Back"), ("forward", "Forward"), ("archive_name", "VoiceOver rows.zip"),
                   ("pin_folder", "Pin Folder to Sidebar"), ("move_location_down", "Move Location Down")]

/// The controls #705 moved over the workspace, the checksum pop-up and the
/// controls of #738, found by walking AXChildren from the main window.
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
    // NSPathControl is an AXList among the window's own children.
    found["path_bar"] = kids((window as! AXUIElement)).first { string($0, "AXRole") == "AXList" }
    found["checksum_pop_up"] = nodes.first {
        string($0, "AXRole") == "AXPopUpButton" && (name($0) ?? "").hasPrefix("Checksum algorithm")
    }
    // Buttons beside the two lists, and one row of each (#738).
    for (key, title) in besideLists {
        found[key] = nodes.first { string($0, "AXRole") == "AXButton" && name($0) == title }
    }
    for (key, list, title) in [("archive_row", "Archive contents", "Notes.txt"), ("files_row", "Files", "Documents")] {
        let area = nodes.first { string($0, "AXRole") == "AXOutline" && name($0) == list }
        found[key] = area.flatMap { tree($0).first { string($0, "AXRole") == "AXRow" && name($0) == title } }
    }
    return found
}

final class NativeOutline: NSObject, NSOutlineViewDataSource, NSOutlineViewDelegate {
    let roots = ["Docs", "Guide.txt", "Notes.txt"]
    func items(_ item: Any?) -> [String] { item == nil ? roots : item as? String == "Docs" ? ["Readme.txt"] : [] }
    func outlineView(_: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int { items(item).count }
    func outlineView(_: NSOutlineView, child index: Int, ofItem item: Any?) -> Any { items(item)[index] as NSString }
    func outlineView(_: NSOutlineView, isItemExpandable item: Any) -> Bool { item as? String == "Docs" }
    func outlineView(_: NSOutlineView, viewFor _: NSTableColumn?, item: Any) -> NSView? {
        let cell = NSTableCellView()
        let field = NSTextField(labelWithString: item as? String ?? "")
        field.frame = NSRect(x: 0, y: 0, width: 300, height: 18)
        cell.addSubview(field)
        cell.textField = field
        return cell
    }

    func run(searching: Bool) -> Never {
        let app = NSApplication.shared
        app.setActivationPolicy(.regular)
        let window = NSWindow(contentRect: NSRect(x: 300, y: 400, width: 600, height: searching ? 340 : 300),
                              styleMask: [.titled, .closable], backing: .buffered, defer: false)
        window.title = "Native outline"
        let outline = NSOutlineView()
        let column = NSTableColumn(identifier: .init("name"))
        column.title = "Name"
        column.width = 500
        outline.addTableColumn(column)
        outline.outlineTableColumn = column
        outline.allowsMultipleSelection = true
        outline.dataSource = self
        outline.delegate = self
        outline.setAccessibilityLabel("Archive contents")
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 100, width: 600, height: 200))
        scroll.documentView = outline
        window.contentView!.addSubview(scroll)
        // Does the VoiceOver cursor enter a container of unknown role (#717)?
        for (index, role, title) in [(0, NSAccessibility.Role.group, "Inside group"), (1, .unknown, "Inside unknown")] {
            let container = NSView(frame: NSRect(x: 20 + index * 280, y: 20, width: 260, height: 60))
            container.setAccessibilityElement(true)
            container.setAccessibilityRole(role)
            let button = NSButton(title: title, target: nil, action: nil)
            button.frame = NSRect(x: 10, y: 10, width: 200, height: 32)
            container.addSubview(button)
            window.contentView!.addSubview(container)
        }
        let search = NSSearchField(frame: NSRect(x: 20, y: 308, width: 240, height: 24))
        search.setAccessibilityLabel("Search Files")
        if searching { window.contentView!.addSubview(search) }
        let menu = NSMenu()
        for (title, items) in [("Native", []), ("Edit", [("Select All", #selector(NSResponder.selectAll(_:)), "a")])] as [(String, [(String, Selector, String)])] {
            let heading = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            let submenu = NSMenu(title: title)
            for (name, action, key) in items { submenu.addItem(withTitle: name, action: action, keyEquivalent: key) }
            heading.submenu = submenu
            menu.addItem(heading)
        }
        app.mainMenu = menu
        outline.reloadData()
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(searching ? search : outline)
        app.activate(ignoringOtherApps: true)
        // NSOutlineView holds weak references to both its delegate and data source.
        withExtendedLifetime(self) { app.run() }
        exit(0)
    }
}

let environment = ProcessInfo.processInfo.environment
if environment["GITHUB_ACTIONS"] == "true", CommandLine.arguments.dropFirst().first == "--native-outline" {
    let native = NativeOutline()
    native.run(searching: CommandLine.arguments.last == "search")
}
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
let bundlePath = URL(fileURLWithPath: CommandLine.arguments[1]).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().path
let productCheck = ["--unpacker-link", "--new-archive"].contains(CommandLine.arguments[2])
application.arguments = productCheck ? [] : [CommandLine.arguments[2]]
let settings = output.deletingLastPathComponent().appendingPathComponent("voiceover-settings", isDirectory: true)
try? FileManager.default.createDirectory(at: settings, withIntermediateDirectories: true)
application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": settings.path, "TMPDIR": settings.path + "/"]) { _, new in new }
var phrases: [String] = []
var problems: [String] = []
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

// Observe a single control from the same package as the screenshot job.
// VO-Shift-F5 moves VoiceOver to the pointer without activating the link.
func readPackagedControl(_ app: AXUIElement, link: Bool) {
    report["source_commit"] = environment["GITHUB_SHA"]
    let target = link ? "ArcForge creates ZIP files. Pro opens RAR and 7z. View in App Store" : "More Options"
    let role = link ? "AXLink" : "AXButton"
    func foreground() -> Bool {
        application.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
    }
    func bringForward() -> Bool {
        let deadline = Date().addingTimeInterval(45)
        while application.isRunning && Date() < deadline {
            if let window = (attribute(app, "AXWindows") as? [AXUIElement])?.first {
                if foreground() && mainWindow(app) != nil { return true }
                NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
                AXUIElementSetAttributeValue(app, "AXFrontmost" as CFString, kCFBooleanTrue)
                AXUIElementPerformAction(window, kAXRaiseAction as CFString)
            }
            pause(0.25)
        }
        return false
    }
    guard bringForward() else {
        problems.append("The packaged window did not become active before VoiceOver started.")
        return
    }
    let starter = "/System/Library/CoreServices/VoiceOver.app/Contents/MacOS/VoiceOverStarter"
    let started = run(starter, [], timeout: 15)
    note("VoiceOverStarter", ["status": started.0, "output": started.1])
    pause(4)
    guard lastPhrase().0 == 0 else {
        problems.append("VoiceOver did not make its last phrase available.")
        return
    }
    guard bringForward() else {
        problems.append("The packaged app was not frontmost.")
        return
    }
    // Invoke the enabled File command once, without routing another
    // shortcut through the reader. The keyboard workflow exercises
    // Command-N separately.
    if !link {
        let until = Date().addingTimeInterval(15)
        var command: AXUIElement?
        while Date() < until && foreground() {
            if let item = titled(menuItems(titled(menuBarItems(app), "File")), "New Archive…"),
               ["true", "1"].contains(string(item, "AXEnabled") ?? "") {
                command = item
                break
            }
            pause(0.25)
        }
        guard let item = command, foreground() else { problems.append("New Archive did not become available."); return }
        let response = AXUIElementPerformAction(item, "AXPress" as CFString)
        report["new_archive_press"] = response.rawValue
    }
    let deadline = Date().addingTimeInterval(15)
    var matches: [AXUIElement] = []
    var previous: CGRect?
    var settled: CGRect?
    while Date() < deadline {
        matches.removeAll()
        let windows = attribute(app, "AXWindows") as? [AXUIElement] ?? []
        var sheetCount = 0
        // A sheet may be listed both as a window and as a child of its owner.
        for window in windows {
            let sheets = attribute(window, "AXSheets") as? [AXUIElement] ?? []
            sheetCount += sheets.count
            for root in [window] + sheets {
                for node in tree(root) where string(node, "AXRole") == role
                    && (name(node) ?? string(node, "AXValue")) == target
                    && !matches.contains(where: { CFEqual($0, node) }) {
                    matches.append(node)
                }
            }
        }
        report["target_windows"] = windows.count
        report["target_sheets"] = sheetCount
        report["target_foreground"] = foreground()
        // Wait for the sheet to finish moving before aiming the pointer.
        // Do not combine nodes from two different layout passes.
        let box = matches.count == 1 ? frame(matches[0]) : nil
        if let box, !box.isEmpty, box == previous, foreground() {
            settled = box
            break
        }
        previous = box
        pause(0.25)
    }
    report["role"] = role
    report["count"] = matches.count
    guard matches.count == 1, let box = settled, foreground() else {
        problems.append("Expected one stationary, visible \(role) named \(target) in the active app.")
        return
    }
    spoken.start()
    pause(1)
    let center = CGPoint(x: box.midX, y: box.midY)
    report["frame"] = describeFrame(matches[0])
    CGWarpMouseCursorPosition(center)
    CGEvent(mouseEventSource: source, mouseType: .mouseMoved, mouseCursorPosition: center, mouseButton: .left)?
        .post(tap: .cghidEventTap)
    pause(0.6)
    report["under"] = elementsAt(center, in: app)
    _ = spoken.take()
    guard foreground() else {
        problems.append("Lost the packaged window before the VoiceOver command.")
        return
    }
    let voShift: CGEventFlags = [.maskControl, .maskAlternate, .maskShift]
    let words = link ? ["arcforge creates zip files", "pro opens rar", "7z", "view in app store", "link"] : ["more options", "button"]
    let listen: TimeInterval = link ? 9 : 4
    send(96, voShift, extra: .maskSecondaryFn)
    pause(listen)
    phrases = spoken.take().map { $0.phrase }
    func heardName() -> Bool { phrases.joined(separator: " ").lowercased().contains(words[0]) }
    // A native toolbar can keep the VoiceOver cursor even after the pointer
    // moves. Try keyboard focus only if the reader never spoke the name.
    if !heardName() && foreground() {
        note("pointer", ["speech": phrases, "cursor": voiceOverCursor()])
        phrases.removeAll()
        let result = AXUIElementSetAttributeValue(matches[0], kAXFocusedAttribute as CFString, kCFBooleanTrue)
        report["focus_result"] = result.rawValue
        pause(listen)
        report["keyboard_focus"] = focusDescription(app)
        phrases += spoken.take().map { $0.phrase }
        if !heardName() && foreground() {
            send(118, voShift, extra: .maskSecondaryFn)
            pause(listen)
            phrases += spoken.take().map { $0.phrase }
        }
    }
    report["cursor"] = voiceOverCursor()
    let speech = phrases.joined(separator: " ").lowercased()
    let missing = words.filter { !speech.contains($0) }
    if !missing.isEmpty { problems.append("Missing from speech: \(missing)") }
    if speech.components(separatedBy: words[0]).count > 2 {
        problems.append("The reader repeated the control name.")
    }
    spokeRow = problems.isEmpty
}

/// M08 and M16. Start with a keyboard range, then move only the
/// VoiceOver cursor to its middle row. A spoken name cannot prove the
/// selection survived, so read all physical rows again after the move.
func announcesWorkspace(_ phrase: String) -> Bool {
    let line = phrase.lowercased()
    return line.contains("field notes.zip") || line.contains("first light.png")
        || line.contains("archive contents")
}

// The hosted workflow saves the original preference and restores it on exit.
// Check the launch value separately from the value after VoiceOver and the
// destination panel. Only reapply a known setting in this hosted scene.
func workspaceKeyboardOff(beforePreview: Bool) -> Bool {
    func read(_ phase: String) -> Int? {
        let (status, text) = run("/usr/bin/defaults", ["read", "-g", "AppleKeyboardUIMode"])
        report[phase + "_status"] = status
        guard status == 0, let value = Int(text), (0...3).contains(value) else { return nil }
        report[phase] = value
        return value
    }
    guard let mode = read(beforePreview ? "keyboard_after_panel" : "keyboard_at_launch") else { return false }
    if mode == 0 { return true }
    guard beforePreview, report["keyboard_at_launch"] as? Int == 0 else { return false }
    let restored = run("/usr/bin/defaults", ["write", "-g", "AppleKeyboardUIMode", "-int", "0"])
    report["keyboard_write_status"] = restored.0
    return restored.0 == 0 && read("keyboard_readback") == 0
}

/// VoiceOver can speak the outline row and its selection in two phrases.
func selectedBlueHour(_ phrases: [String]) -> Bool {
    let speech = phrases.joined(separator: " ").lowercased()
    return speech.contains("blue hour") && !speech.contains("not selected") && !speech.contains("deselected")
        && speech.split(whereSeparator: { !$0.isLetter }).contains("selected")
}

// A static text control can expose its text as AXValue alongside a
// generic description. The visible string has to match in full.
func renderedHeading(_ name: String?, _ value: String?) -> Bool {
    let expected = "Morning ferry"
    guard (value ?? name) == expected else { return false }
    let description = name?.lowercased() ?? ""
    return !description.contains("#") && !description.contains("fixture.invalid")
        && !description.contains("hidden script")
}

func readWorkspaceRange(_ app: AXUIElement) {
    let names = ["Alpine lake.png", "Blue hour.png", "First light.png"]
    report["source_commit"] = environment["GITHUB_SHA"]
    func active() -> Bool {
        application.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
    }
    func waitFor(timeout: TimeInterval = 15, _ predicate: () -> Bool) -> Bool {
        let until = Date().addingTimeInterval(timeout)
        while Date() < until && application.isRunning {
            if predicate() { return true }
            pause(0.2)
        }
        return false
    }
    guard waitFor({
        if !active() { NSRunningApplication(processIdentifier: application.processIdentifier)?.activate() }
        return active() && rowLabels(app).contains("Illustrations")
    }), let window = mainWindow(app) else {
        problems.append("The workspace did not list Illustrations.")
        return
    }
    let groups = tree(window).filter { string($0, "AXRole") == "AXGroup" }.compactMap { name($0) }
    for pane in ["Files sidebar", "Archive", "Inspector"] where groups.filter({ $0 == pane }).count != 1 {
        problems.append("Expected one group named \(pane).")
    }
    for _ in 0..<8 where active() && !selection(app).contains("Illustrations") {
        send(125, [])
        pause(0.25)
    }
    guard active(), selection(app) == ["Illustrations"] else {
        problems.append("Down did not select Illustrations.")
        return
    }
    if !rowLabels(app).contains(names[0]) { send(124, []) }
    guard waitFor({ active() && rowLabels(app).contains(names[0]) }) else {
        problems.append("Right did not disclose the images.")
        return
    }
    for i in names.indices {
        guard active() else { problems.append("The archive lost focus."); return }
        send(125, i == 0 ? [] : .maskShift)
        guard waitFor({ selection(app) == Array(names[...i]) }) else {
            problems.append("The keyboard range ended at \(selection(app)).")
            return
        }
    }
    report["range_before"] = selection(app)
    let starter = "/System/Library/CoreServices/VoiceOver.app/Contents/MacOS/VoiceOverStarter"
    let started = run(starter, [], timeout: 15)
    note("VoiceOverStarter", ["status": started.0])
    // VoiceOver can answer Apple events while its welcome message still
    // owns the cursor. Wait for speech about this window before asking
    // for a different row. Never accept startup speech as the result.
    spoken.start()
    var status: Int32 = -1
    var announced = false
    let routeAfter = Date().addingTimeInterval(4)
    var summarizeAfter = Date().addingTimeInterval(8)
    var routed = false
    var summaries = 0
    var startupPhrases = 0
    let ready = waitFor(timeout: 22) {
        if !active() { NSRunningApplication(processIdentifier: application.processIdentifier)?.activate() }
        if status != 0 {
            let first = lastPhrase()
            status = first.0
            announced = announced || (status == 0 && announcesWorkspace(first.1))
        }
        let fresh = spoken.take()
        startupPhrases += fresh.count
        announced = announced || fresh.contains { announcesWorkspace($0.phrase) }
        guard status == 0, active(), let current = mainWindow(app), CFEqual(current, window),
              focusIsIn(app, "Archive contents"), selection(app) == names else { return false }
        // The welcome message can leave the reader outside the archive.
        // Route only its cursor to the existing keyboard focus, once.
        if !announced && !routed && Date() >= routeAfter {
            routed = true
            send(118, [.maskControl, .maskAlternate, .maskShift], extra: .maskSecondaryFn)
        } else if !announced && routed && summaries < 2 && Date() >= summarizeAfter {
            // Routing to a cursor that is already on the focused row can
            // be silent. Ask for the current window without moving focus.
            summaries += 1
            summarizeAfter = Date().addingTimeInterval(6)
            send(120, [.maskControl, .maskAlternate], extra: .maskSecondaryFn)
        }
        return announced
    }
    note("VoiceOver readiness", ["status": status, "announced_workspace": announced,
          "routed_to_focus": routed, "requested_window_summary": summaries != 0,
          "summary_requests": summaries, "startup_phrase_count": startupPhrases,
          "active": active(), "archive_focus": focusIsIn(app, "Archive contents"),
          "range_intact": selection(app) == names])
    guard ready else {
        problems.append(status == 0 ? "VoiceOver did not reach the focused archive during startup."
                                    : "VoiceOver did not make its last phrase available.")
        return
    }
    // VoiceOver can announce the archive before AX has the final frames.
    // Reacquire the row by name. Never use a previous frame after a focus
    // change or move the pointer to an offscreen part of the selection.
    var target: CGRect?
    var missing = "window"
    let located = waitFor {
        missing = "window"
        guard active(), let current = mainWindow(app), CFEqual(current, window) else { return false }
        missing = "archive focus"
        guard focusIsIn(app, "Archive contents") else { return false }
        missing = "three selected images"
        guard selection(app) == names else { return false }
        missing = "outline bounds"
        guard let list = outline(app, "Archive contents"), let area = frame(list) else { return false }
        missing = "middle row bounds"
        guard let row = tree(list).first(where: { string($0, "AXRole") == "AXRow" && rowName($0) == names[1] }),
              let box = frame(row) else { return false }
        missing = "visible part of middle row"
        let clipped = area.intersection(box)
        guard !clipped.isEmpty else { return false }
        target = clipped
        return true
    }
    guard located, let visible = target else {
        problems.append("Missing \(missing) after starting the reader.")
        return
    }
    let point = CGPoint(x: visible.midX, y: visible.midY)
    CGWarpMouseCursorPosition(point)
    CGEvent(mouseEventSource: source, mouseType: .mouseMoved, mouseCursorPosition: point, mouseButton: .left)?
        .post(tap: .cghidEventTap)
    pause(1)
    _ = spoken.take()
    guard active(), let current = mainWindow(app), CFEqual(current, window),
          focusIsIn(app, "Archive contents"), selection(app) == names else {
        problems.append("The archive lost focus or selection before VO-Shift-F5.")
        return
    }
    let rowCommand = Date()
    send(96, [.maskControl, .maskAlternate, .maskShift], extra: .maskSecondaryFn)
    phrases = []
    var latencies: [Double] = []
    let spokeSelection = waitFor {
        let fresh = spoken.take().filter { $0.time >= rowCommand }
        phrases += fresh.map { $0.phrase }
        latencies += fresh.map { $0.time.timeIntervalSince(rowCommand) }
        return selectedBlueHour(phrases)
    }
    report["row_phrase_seconds"] = latencies
    if !spokeSelection {
        problems.append("VoiceOver did not identify Blue hour as selected.")
    }
    let after = selection(app)
    report["range_after"] = after
    report["archive_focus"] = focusIsIn(app, "Archive contents")
    if !active() || !focusIsIn(app, "Archive contents") || after != names {
        problems.append("The reader changed the archive range or left the list.")
        return
    }
    spokeRow = problems.isEmpty
    guard spokeRow else { return }

    // Keep VoiceOver running while the document lends focus to the
    // system panel. Only inspect the sheet belonging to this archive.
    func sheets() -> [AXUIElement] {
        let attached = attribute(window, "AXSheets") as? [AXUIElement] ?? []
        if !attached.isEmpty { return attached }
        return kids(window).filter { string($0, "AXRole") == "AXSheet" }
    }
    func destinationCancel() -> CGRect? {
        for sheet in sheets() {
            let buttons = tree(sheet).filter { string($0, "AXRole") == "AXButton" }
            guard buttons.contains(where: { ["Open", "Choose"].contains(name($0) ?? "") }),
                  let cancel = buttons.first(where: { name($0) == "Cancel" }),
                  let bounds = frame(cancel), !bounds.isEmpty else { continue }
            return bounds
        }
        return nil
    }
    guard sheets().isEmpty else { problems.append("A sheet was already open."); return }
    send(15, [.maskCommand, .maskShift]) // Extract Selected
    guard waitFor({ active() && destinationCancel() != nil }),
          let cancel = destinationCancel() else {
        problems.append("Shift-Command-R did not open the system destination panel.")
        return
    }
    let button = CGPoint(x: cancel.midX, y: cancel.midY)
    CGWarpMouseCursorPosition(button)
    CGEvent(mouseEventSource: source, mouseType: .mouseMoved, mouseCursorPosition: button, mouseButton: .left)?
        .post(tap: .cghidEventTap)
    pause(1)
    _ = spoken.take()
    guard active() else { problems.append("Lost the destination before reading Cancel."); return }
    send(96, [.maskControl, .maskAlternate, .maskShift], extra: .maskSecondaryFn)
    pause(5)
    // Do not publish file panel paths, volume names or recent folders.
    let heard = spoken.take().map { $0.phrase }.joined(separator: " ").lowercased()
    let readCancel = heard.contains("cancel") && heard.contains("button")
    report["cancel_spoken"] = readCancel
    if !readCancel { problems.append("VoiceOver did not name the Cancel button.") }
    guard active(), destinationCancel() != nil else {
        problems.append("Moving the VoiceOver cursor dismissed the destination panel.")
        return
    }
    send(53, []) // Escape
    let returned = waitFor {
        guard active(), let current = mainWindow(app), CFEqual(current, window) else { return false }
        return sheets().isEmpty && focusIsIn(app, "Archive contents")
    }
    report["focus_restored"] = returned
    report["range_restored"] = selection(app)
    if !returned || selection(app) != names {
        problems.append("Cancel did not restore the same archive, focus and three selected images.")
        return
    }

    // M09. With Keyboard navigation off, Tab skips the Inspector button.
    // Move the reader itself to that button, then use its activation key.
    guard workspaceKeyboardOff(beforePreview: true) else {
        problems.append("Keyboard navigation must be off for the reader after closing the panel.")
        return
    }
    report["keyboard_navigation"] = false
    func focusedWindow() -> AXUIElement? {
        guard let value = attribute(app, "AXFocusedWindow"), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
        return (value as! AXUIElement)
    }
    func currentDocument() -> Bool {
        active() && focusedWindow().map { CFEqual($0, window) } == true && sheets().isEmpty
    }
    guard currentDocument() else { problems.append("The archive lost focus before Preview."); return }
    send(126, []) // Up collapses the range to one image.
    guard waitFor({ currentDocument() && selection(app).count == 1 }),
          let selected = selection(app).first, names.contains(selected) else {
        problems.append("Could not select one of the three images for Preview.")
        return
    }
    report["preview_selection"] = [selected]
    func previewButton() -> CGRect? {
        guard currentDocument(), selection(app) == [selected],
              let control = tree(window).first(where: {
                  string($0, "AXRole") == "AXButton" && name($0) == "Open Preview Window"
              }), let rect = frame(control), !rect.isEmpty, frame(window)?.contains(rect) == true else { return nil }
        return rect
    }
    guard waitFor({ previewButton() != nil }), let rect = previewButton() else {
        problems.append("No Inspector preview button for the selected image.")
        return
    }
    let previewPoint = CGPoint(x: rect.midX, y: rect.midY)
    CGWarpMouseCursorPosition(previewPoint)
    CGEvent(mouseEventSource: source, mouseType: .mouseMoved, mouseCursorPosition: previewPoint, mouseButton: .left)?
        .post(tap: .cghidEventTap)
    pause(1)
    _ = spoken.take()
    guard previewButton() == rect else { problems.append("The preview button moved."); return }
    send(96, [.maskControl, .maskAlternate, .maskShift], extra: .maskSecondaryFn)
    pause(5)
    let announcement = spoken.take().map { $0.phrase }.joined(separator: " ").lowercased()
    let named = announcement.contains("open preview window") && announcement.contains("button")
    report["inspector_spoken"] = named
    guard named, previewButton() == rect else {
        problems.append("VoiceOver did not identify the Inspector preview button on the same image.")
        return
    }
    // The reader can move its cursor independently of keyboard focus.
    // Remember which of these two places had the keyboard at activation.
    func keyboardTarget() -> String? {
        if focusIsIn(app, "Archive contents") { return "archive list" }
        let focus = focusDescription(app)
        if focus["AXRole"] == "AXButton",
           [focus["AXTitle"], focus["AXDescription"]].contains("Open Preview Window") {
            return "preview button"
        }
        return nil
    }
    guard let target = keyboardTarget() else {
        problems.append("Keyboard focus left both the selected image and the preview button.")
        return
    }
    report["preview_focus_before"] = target
    send(49, [.maskControl, .maskAlternate]) // VO-Space
    func focusedPreview() -> AXUIElement? {
        guard active(), let candidate = focusedWindow(), !CFEqual(candidate, window),
              string(candidate, "AXTitle") == "\(selected) — Preview" else { return nil }
        return candidate
    }
    guard waitFor({ focusedPreview() != nil }), let preview = focusedPreview() else {
        problems.append("VO-Space did not open the selected image in Preview.")
        return
    }
    report["inspector_pressed"] = true
    send(53, []) // Escape
    let closed = waitFor {
        guard currentDocument(), let windows = attribute(app, "AXWindows") as? [AXUIElement] else { return false }
        return windows.contains { CFEqual($0, window) } && !windows.contains { CFEqual($0, preview) }
            && keyboardTarget() == target
    }
    report["preview_closed"] = closed
    report["preview_focus_after"] = keyboardTarget()
    report["preview_restored"] = selection(app)
    if !closed || selection(app) != [selected] {
        problems.append("Escape did not restore the archive, keyboard focus and image after Preview.")
        return
    }

    // M16. Moving the reader should leave the last keyboard selection
    // intact. Only VO-Backslash may disclose the private directory.
    guard currentDocument(),
          let originalWindows = attribute(app, "AXWindows") as? [AXUIElement] else {
        problems.append("No stable workspace for the Files check.")
        return
    }
    // Keep diagnostics from the same observation as the verdict. Never
    // include an unrelated window title, file name or spoken phrase.
    func documentChecks() -> [String: Bool] {
        let windows = attribute(app, "AXWindows") as? [AXUIElement]
        let sameWindows = windows.map { current in
            current.count == originalWindows.count && originalWindows.allSatisfy { original in
                current.contains { CFEqual(original, $0) }
            }
        } ?? false
        return ["frontmost": active(), "owner_focused": focusedWindow().map { CFEqual($0, window) } == true,
                "no_sheet": sheets().isEmpty, "same_selection": selection(app) == [selected],
                "same_windows": sameWindows]
    }
    func sameDocument() -> Bool { documentChecks().values.allSatisfy { $0 } }
    func filesRow(_ title: String) -> AXUIElement? {
        guard let list = outline(app, "Files") else { return nil }
        return tree(list).first { string($0, "AXRole") == "AXRow" && rowName($0) == title }
    }
    func filesState() -> [String] {
        rowStates(app, in: "Files").map { row in
            [row["name"], row["AXDisclosing"], row["AXSelected"]].compactMap { $0 }.joined(separator: "|")
        }
    }
    func visit(_ title: String, listeningFor name: String, expanded: Bool) -> Bool {
        // After Preview closes or a folder opens, wait for the same rows
        // and hit target across a full second before moving the pointer.
        // After that move, take one reading and fail on any change.
        var target: CGRect?
        var before: [String] = []
        var since: TimeInterval?
        var checks: [String: Bool] = [:]
        guard waitFor(timeout: 8, {
            checks = documentChecks()
            guard checks.values.allSatisfy({ $0 }), let list = outline(app, "Files").flatMap(frame),
                  let row = filesRow(title).flatMap(frame), let folder = filesRow("Travel plans"),
                  string(folder, "AXDisclosing") == (expanded ? "true" : "false"),
                  (filesRow("Postcards.zip") != nil) == expanded else {
                since = nil
                return false
            }
            let visible = row.intersection(list)
            let rows = filesState()
            guard visible.width > 1, visible.height > 1, !rows.isEmpty else {
                since = nil
                return false
            }
            let now = ProcessInfo.processInfo.systemUptime
            guard let started = since, target == visible, before == rows else {
                since = now
                target = visible
                before = rows
                return false
            }
            return now - started >= 1
        }), let visible = target else {
            checks["stable_before_pointer"] = false
            note(title, checks)
            return false
        }
        let center = CGPoint(x: visible.midX, y: visible.midY)
        CGWarpMouseCursorPosition(center)
        CGEvent(mouseEventSource: source, mouseType: .mouseMoved, mouseCursorPosition: center, mouseButton: .left)?
            .post(tap: .cghidEventTap)
        pause(1)
        _ = spoken.take()
        checks = documentChecks()
        checks["same_files"] = before == filesState()
        guard checks.values.allSatisfy({ $0 }) else {
            checks["stable_after_pointer"] = false
            note(title, checks)
            return false
        }
        send(96, [.maskControl, .maskAlternate, .maskShift], extra: .maskSecondaryFn)
        pause(5)
        let heard = spoken.take().map { $0.phrase }.joined(separator: " ").lowercased()
        let identified = heard.contains(name)
        checks = documentChecks()
        checks["same_files"] = before == filesState()
        let stable = checks.values.allSatisfy { $0 }
        checks["unchanged"] = stable
        checks["spoken"] = identified
        note(title, checks)
        return identified && stable
    }
    var disclosure: String?
    let restored = waitFor(timeout: 8) {
        guard sameDocument(), let folder = filesRow("Travel plans") else { return false }
        disclosure = string(folder, "AXDisclosing")
        return disclosure != nil
    }
    note("Files after Preview", ["document": sameDocument(), "folder": restored,
                                "collapsed": disclosure == "false", "child": filesRow("Postcards.zip") != nil])
    guard restored, disclosure == "false",
          filesRow("Postcards.zip") == nil, visit("Travel plans", listeningFor: "travel plans", expanded: false),
          filesRow("Postcards.zip") == nil else {
        problems.append("VoiceOver did not read the pinned folder without opening it.")
        return
    }
    report["folder_spoken"] = true
    send(42, [.maskControl, .maskAlternate]) // VO-Backslash
    guard waitFor({ sameDocument() && filesRow("Postcards.zip") != nil }),
          visit("Postcards.zip", listeningFor: "postcards", expanded: true) else {
        problems.append("VoiceOver did not read the file without changing the workspace.")
        return
    }
    report["file_spoken"] = true
    report["files_preserved"] = selection(app)
    func readRenderedNote() {
        // C07. A visible heading must reach the reader as text. Archive
        // names, URLs and hidden HTML cannot stand in for the rendered label.
        let entry = "README.md"
        // The VoiceOver cursor just visited Files. Keyboard focus may
        // have followed it. Use a known starting pane before cycling.
        guard sameDocument() else {
            problems.append("The archive selection changed while reading Files.")
            return
        }
        report["heading_started_in_files"] = focusIsIn(app, "Files")
        send(3, [.maskAlternate, .maskCommand]) // Search in Files
        let filesFocused = waitFor {
            let focus = focusDescription(app)
            return sameDocument() && focus["AXRole"] == "AXTextField"
                && [focus["AXTitle"], focus["AXDescription"]].contains("Search Files")
        }
        report["heading_files_focus"] = filesFocused
        guard filesFocused else {
            problems.append("Search Files did not take the keyboard with the image still selected.")
            return
        }
        send(124, [.maskAlternate, .maskCommand]) // Focus Next Pane from Files
        guard waitFor({ sameDocument() && focusIsIn(app, "Archive contents") }) else {
            problems.append("The archive list did not take the keyboard for the rendered note.")
            return
        }
        let rows = rowLabels(app)
        guard let start = rows.firstIndex(of: selected), let end = rows.firstIndex(of: entry) else {
            problems.append("The rendered document row is unavailable.")
            return
        }
        let direction = end > start ? 1 : -1
        for index in stride(from: start, to: end, by: direction) {
            send(direction == 1 ? 125 : 126, [])
            guard waitFor({ currentDocument() && focusIsIn(app, "Archive contents")
                && selection(app) == [rows[index + direction]] }) else {
                problems.append("Keyboard selection did not reach the next archive row.")
                return
            }
        }
        report["heading_keyboard_steps"] = abs(end - start)
        // Keep only counts and fixture checks. An unrelated AX label or
        // phrase from another window does not belong in the report.
        var observed: [String: Any] = [:]
        func heading() -> CGRect? {
            let focused = currentDocument(), selected = selection(app) == [entry]
            observed = ["document": focused, "selected": selected]
            guard focused, selected else { return nil }
            let groups = tree(window).filter { string($0, "AXRole") == "AXGroup" && name($0) == "Inspector" }
            observed["inspectors"] = groups.count
            guard groups.count == 1, let bounds = frame(groups[0]) else { return nil }
            let nodes = tree(groups[0])
            let text = nodes.filter { string($0, "AXRole") == "AXStaticText" }
            let labels = text.filter { renderedHeading(name($0), string($0, "AXValue")) }
            observed["static_text"] = text.count
            observed["load_preview"] = nodes.contains { name($0) == "Load preview" }
            observed["headings"] = labels.count
            guard labels.count == 1, let box = frame(labels[0]) else { return nil }
            observed["contained"] = bounds.contains(box)
            guard box.width > 1, box.height > 1, bounds.contains(box) else { return nil }
            return box
        }
        guard waitFor({ heading() != nil }), let field = heading() else {
            note("Rendered Markdown heading", observed)
            problems.append("Expected one rendered heading in the Inspector.")
            return
        }
        note("Rendered Markdown heading", observed)
        let location = CGPoint(x: field.midX, y: field.midY)
        CGWarpMouseCursorPosition(location)
        CGEvent(mouseEventSource: source, mouseType: .mouseMoved, mouseCursorPosition: location, mouseButton: .left)?
            .post(tap: .cghidEventTap)
        pause(1)
        _ = spoken.take()
        guard heading() == field else { problems.append("The rendered heading moved."); return }
        send(96, [.maskControl, .maskAlternate, .maskShift], extra: .maskSecondaryFn)
        pause(5)
        let heard = spoken.take().map { $0.phrase }.joined(separator: " ").lowercased()
        let namedHeading = heard.contains("morning ferry") && !heard.contains("fixture.invalid")
            && !heard.contains("hidden script") && !heard.contains("number sign")
        report["heading_spoken"] = namedHeading
        report["heading_selection"] = selection(app)
        if !namedHeading || heading() == nil { problems.append("VoiceOver did not read the Markdown heading.") }
    }
    readRenderedNote()
}


main: do {
    if environment["ARCFORGE_VOICEOVER_SCENE"] == "workspace", !workspaceKeyboardOff(beforePreview: false) {
        problems.append("Keyboard navigation must be off before launching ArcForge.")
        break main
    }
    if environment["ARCFORGE_VOICEOVER_SCENE"] == "workspace" {
        let directory = settings.appendingPathComponent("Travel plans", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
        let source = URL(fileURLWithPath: CommandLine.arguments[2]).deletingLastPathComponent()
            .appendingPathComponent("Delivery.zip")
        try FileManager.default.copyItem(at: source, to: directory.appendingPathComponent("Postcards.zip"))
        let path = directory.path.utf8.map { String(format: "%02x", $0) }.joined()
        let json = #"{"favorite_places":[{"label":"Travel plans","path":{"encoding":"unix-bytes-hex","value":"\#(path)"}}]}"#
        try Data(json.utf8).write(to: settings.appendingPathComponent("settings.json"), options: .withoutOverwriting)
    }
    try application.run()
    let app = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 0.8)
    if environment["ARCFORGE_VOICEOVER_SCENE"] == "workspace" {
        readWorkspaceRange(app)
        break main
    }
    if productCheck {
        readPackagedControl(app, link: CommandLine.arguments[2] == "--unpacker-link")
        break main
    }
    let deadline = Date().addingTimeInterval(20)
    while Date() < deadline && rowLabels(app).count < 2 { pause(0.2) }
    note("archive rows", rowLabels(app))
    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    pause(1.5)
    // The application the keys go to: ArcForge, then the native baseline.
    var target = app
    func rowNamed(_ prefix: String) -> [String: String]? {
        rowStates(target).first { ($0["name"] ?? "").hasPrefix(prefix) }
    }

    // Before VoiceOver starts: Right opens a folder and Left closes it.
    var plainKeys: [String: Any] = [:]
    for _ in 0..<4 where selection(app) != ["Docs"] {
        send(rowNamed("Docs")?["AXSelected"] == "missing" || selection(app).isEmpty ? 125 : 126, [])
        pause(0.4)
    }
    plainKeys["selected"] = selection(app)
    for (code, key, opens) in [(CGKeyCode(124), "Right", true), (123, "Left", false)] {
        send(code, [])
        pause(1.2)
        let docs = rowNamed("Docs") ?? [:]
        plainKeys[key] = ["AXDisclosing": docs["AXDisclosing"] ?? "missing", "rows": rowLabels(app)] as [String: Any]
        if docs["AXDisclosing"] != "\(opens)" || (rowNamed("Readme.txt") != nil) != opens {
            problems.append("Without VoiceOver, \(key) does not \(opens ? "open" : "close") Docs: \(plainKeys[key] ?? "")")
        }
    }
    note("Right and Left without VoiceOver", plainKeys)
    report["right_and_left_without_voiceover"] = plainKeys

    // Then select Guide.txt and choose View > Inspector >
    // Information from the keyboard, so that the checksum pop-up is shown.
    var prepared: [String: Any] = [:]
    for _ in 0..<5 where rowNamed("Guide.txt")?["AXSelected"] != "true" {
        send(125, [])
        pause(0.3)
    }
    prepared["file_selected"] = rowNamed("Guide.txt")?["AXSelected"] == "true"
    // The menu bar can miss the first Control-F2 after a start.
    for attempt in 1...4 where targets(app)["checksum_pop_up"] == nil {
        prepared["menu_attempts"] = attempt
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
    }
    // Control-F2 fails on some macOS 26 runners, also in TextEdit. The
    // keyboard replay records that; here the page is only the preparation.
    if targets(app)["checksum_pop_up"] == nil,
       let box = targets(app)["page_control"].flatMap({ kids($0).first { name($0) == "Information" } }).flatMap(frame) {
        prepared["clicked_the_page"] = true
        for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
            CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: CGPoint(x: box.midX, y: box.midY), mouseButton: .left)?
                .post(tap: .cghidEventTap)
            pause(0.1)
        }
        pause(1)
        // The keyboard goes back to the selected row.
        if let row = outline(app, "Archive contents").flatMap({ tree($0).first { string($0, "AXRole") == "AXRow" && rowName($0).hasPrefix("Guide.txt") } }) {
            AXUIElementSetAttributeValue(row, "AXFocused" as CFString, kCFBooleanTrue)
            pause(1)
        }
    }
    prepared["in_tree"] = targets(app).keys.sorted()
    note("Inspector Information page", prepared)
    if targets(app)["checksum_pop_up"] == nil { problems.append("The Information page did not open before the check: \(prepared)") }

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
    spoken.start()
    pause(1)
    func mentionsRow(_ heard: [String]) -> Bool {
        heard.contains { $0.contains("Guide.txt") || $0.contains("Notes.txt") }
    }
    var log: [[String: Any]] = []
    /// Send a key, then record what VoiceOver says and where AX focus is.
    @discardableResult
    func press(_ code: CGKeyCode, _ flags: CGEventFlags, _ name: String, phase: String,
               listening seconds: TimeInterval = 1.6, extra: CGEventFlags = []) -> [String] {
        _ = spoken.take()
        let start = Date()
        send(code, flags, extra: extra)
        pause(seconds)
        let read = spoken.take()
        let heard = read.map { $0.phrase }
        log.append(["phase": phase, "key": name, "heard": heard, "focus": focusDescription(target),
                    "heard_after_ms": read.map { Int($0.time.timeIntervalSince(start) * 1000) },
                    "vo_cursor": voiceOverCursor()])
        phrases += heard
        return heard
    }
    let vo: CGEventFlags = [.maskControl, .maskAlternate]

    let itemNames = ["Docs/Readme.txt", "Docs", "Guide.txt", "Notes.txt", "Readme.txt", "Big"]
    func itemUnderCursor() -> String? {
        let cursor = log.last?["vo_cursor"] as? String ?? ""
        return itemNames.first { cursor.hasPrefix($0) }
    }
    /// Keys inside a list: which item is VoiceOver on after each of them,
    /// what does it say, where is the keyboard, and what is selected?
    func walk(_ keys: [(CGKeyCode, CGEventFlags, String)], phase: String, selected: () -> [String]) -> [[String: Any]] {
        keys.map { code, flags, key in
            let before = itemUnderCursor()
            let heard = press(code, flags, key, phase: phase, listening: 1.8)
            let item = itemUnderCursor()
            let focus = log.last?["focus"] as? [String: String] ?? [:]
            return ["key": key, "heard": heard, "item": item ?? "none", "new_item": item != nil && item != before,
                    "focus": focus, "keyboard_on_the_item": item.map { name in focus.values.contains { $0.hasPrefix(name) } } ?? false,
                    "selected": selected()]
        }
    }
    let searchFiles = "Search Files"
    /// VO-Right from the top of the window to the list, and into it. On the
    /// way the VoiceOver cursor gives the keyboard to Search Files.
    func walkToTheList(_ phase: String, selected: () -> [String]) -> (entered: [String], entering: [[String: Any]]) {
        press(115, vo.union(.maskCommand), "VO-Command-Home (top of the window)", phase: phase, listening: 1.6, extra: .maskSecondaryFn)
        var entered: [String] = []
        for _ in 0..<40 where itemUnderCursor() == nil {
            let cursor = log.last?["vo_cursor"] as? String ?? ""
            let container = ["Archive group", "Archive contents"].first { cursor.hasPrefix($0) }
            guard let container, !entered.contains(container) else {
                press(124, vo, "VO-Right", phase: phase, listening: 1.2)
                continue
            }
            entered.append(container)
            let into = (CGKeyCode(125), vo.union(.maskShift), "VO-Shift-Down (enter \(container))")
            if container == "Archive contents" { return (entered, walk([into], phase: phase, selected: selected)) }
            press(into.0, into.1, into.2, phase: phase, listening: 1.6)
        }
        return (entered, [])
    }

    /// A new ArcForge that becomes the target, in front and with its archive
    /// list filled. The caller ends it.
    func startArcForge(_ archive: String, view: String, row: String) throws -> Process {
        let home = output.deletingLastPathComponent().appendingPathComponent("voiceover-settings-\(view)", isDirectory: true)
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        try Data("{\"appearance\":\"light\",\"list_view\":\"\(view)\"}".utf8).write(to: home.appendingPathComponent("settings.json"))
        let instance = Process()
        instance.executableURL = application.executableURL
        instance.arguments = [archive]
        instance.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { _, new in new }
        try instance.run()
        target = AXUIElementCreateApplication(instance.processIdentifier)
        AXUIElementSetMessagingTimeout(target, 0.8)
        let deadline = Date().addingTimeInterval(20)
        while Date() < deadline && !archivePane().contains(where: { rowName($0).hasPrefix(row) }) { pause(0.3) }
        _ = NSRunningApplication(processIdentifier: instance.processIdentifier)?.activate()
        pause(2)
        return instance
    }
    func archivePane() -> [AXUIElement] {
        let pane = mainWindow(target).flatMap { tree($0).first { string($0, "AXRole") == "AXGroup" && name($0) == "Archive" } }
        return pane.map { tree($0, limit: 120) } ?? []
    }
    /// An element by name in any window of the target.
    func find(_ title: String, _ role: String? = nil) -> AXUIElement? {
        let windows = attribute(target, "AXWindows") as? [AXUIElement] ?? []
        return windows.flatMap { tree($0) }.first { node in
            ((name(node) ?? "").hasPrefix(title) || string(node, "AXValue") == title) && (role == nil || string(node, "AXRole") == role) && frame(node) != nil
        }
    }
    func waitFor(_ title: String, _ role: String? = nil, _ seconds: TimeInterval = 4) -> AXUIElement? {
        let until = Date().addingTimeInterval(seconds)
        while Date() < until {
            if let node = find(title, role) { return node }
            pause(0.2)
        }
        return nil
    }
    /// The VoiceOver cursor to an element, through the pointer. The element
    /// can be below the visible part of the Inspector.
    func cursorTo(_ title: String, _ role: String? = nil, phase: String) -> [String: Any] {
        guard let node = waitFor(title, role) else { return ["found": false] }
        for _ in 0..<10 {
            guard let box = find(title, role).flatMap(frame), let window = mainWindow(target).flatMap(frame) else { break }
            if box.midY < window.maxY - 12 && !elementsAt(CGPoint(x: box.midX, y: box.midY), in: target).filter({ $0.contains(title) }).isEmpty { break }
            CGWarpMouseCursorPosition(CGPoint(x: box.midX, y: min(box.midY, window.maxY - 80)))
            CGEvent(scrollWheelEvent2Source: source, units: .pixel, wheelCount: 1, wheel1: -60, wheel2: 0, wheel3: 0)?.post(tap: .cghidEventTap)
            pause(0.4)
        }
        let box = find(title, role).flatMap(frame) ?? .zero
        let center = CGPoint(x: box.midX, y: box.midY)
        CGWarpMouseCursorPosition(center)
        CGEvent(mouseEventSource: source, mouseType: .mouseMoved, mouseCursorPosition: center, mouseButton: .left)?.post(tap: .cghidEventTap)
        pause(0.5)
        let heard = press(96, vo.union(.maskShift), "VO-Shift-F5 on \(title)", phase: phase, listening: 2.5, extra: .maskSecondaryFn)
        return ["found": true, "role": string(node, "AXRole") ?? "", "value": string(node, "AXValue") ?? "", "heard": heard,
                "vo_cursor": log.last?["vo_cursor"] ?? "", "under_the_pointer": elementsAt(center, in: target)]
    }

    /// Open the menu of the pop-up button under the VoiceOver cursor and
    /// choose an item. Down goes from the top, and VoiceOver says each item.
    func choose(_ item: String, phase: String) -> [String: Any] {
        let opened = press(49, vo, "VO-Space (opens the menu)", phase: phase, listening: 2.5)
        var items: [[String]] = []
        func reached() -> Bool { items.last?.contains { $0.contains(item) } ?? false }
        for _ in 0..<20 where !reached() { items.append(press(125, [], "Down (to \(item))", phase: phase, listening: 1.5)) }
        return ["opened": opened, "down": items, "reached": reached(),
                "chosen": press(36, [], "Return (chooses it)", phase: phase, listening: 3)]
    }

    /// The pop-up buttons of the Inspector: what VoiceOver says for the
    /// button, for its menu and after a choice (#678).
    func popUpButtons() throws -> [String: Any] {
        let phase = "pop-up buttons"
        let instance = try startArcForge(CommandLine.arguments[2], view: "outline", row: "Guide.txt")
        defer {
            instance.terminate()
            instance.waitUntilExit()
        }
        var result: [String: Any] = [:]
        for _ in 0..<4 where selection(target) != ["Guide.txt"] { press(125, [], "Down (to Guide.txt)", phase: phase, listening: 1) }
        result["selected"] = selection(target)
        result["information"] = cursorTo("Information", "AXRadioButton", phase: phase)
        press(49, vo, "VO-Space (Information)", phase: phase, listening: 1.5)
        result["checksum"] = cursorTo("Checksum algorithm", "AXPopUpButton", phase: phase)
        result["checksum_menu"] = choose("SHA-256", phase: phase)
        result["checksum_after"] = cursorTo("Checksum algorithm", "AXPopUpButton", phase: phase)
        // The filename section is on the Overview page. Its check box opens
        // the filename review, and the section has the encoding pop-up
        // button once the review is applied.
        result["overview"] = cursorTo("Overview", "AXRadioButton", phase: phase)
        press(49, vo, "VO-Space (Overview)", phase: phase, listening: 1.5)
        result["metadata"] = cursorTo("Filename and archive metadata", phase: phase)
        press(49, vo, "VO-Space (opens the section)", phase: phase, listening: 1.5)
        result["override"] = cursorTo("Override this entry's filename interpretation", "AXCheckBox", phase: phase)
        result["override_pressed"] = press(49, vo, "VO-Space (turns it on)", phase: phase, listening: 4)
        result["review_scope"] = cursorTo("Scope", "AXPopUpButton", phase: phase)
        result["review_encoding"] = cursorTo("Encoding", "AXPopUpButton", phase: phase)
        result["review_encoding_menu"] = choose("UTF-8", phase: phase)
        result["review_encoding_after"] = cursorTo("Encoding", "AXPopUpButton", phase: phase)
        _ = run("/usr/sbin/screencapture", ["-x", output.deletingLastPathComponent().appendingPathComponent("voiceover-filename-review.png").path])
        result["review_applied"] = press(36, [], "Return (Apply)", phase: phase, listening: 4)
        result["encoding"] = cursorTo("Filename encoding", "AXPopUpButton", phase: phase)
        result["encoding_menu"] = [
            "opened": press(49, vo, "VO-Space (opens the menu)", phase: phase, listening: 2.5),
            "down": press(125, [], "Down (next item)", phase: phase, listening: 2),
            "escape": press(53, [], "Escape (closes the menu)", phase: phase, listening: 2),
        ]
        result["cursor_after_escape"] = log.last?["vo_cursor"] ?? ""
        result["windows"] = (attribute(target, "AXWindows") as? [AXUIElement] ?? []).map { name($0) ?? "" }
        _ = run("/usr/sbin/screencapture", ["-x", output.deletingLastPathComponent().appendingPathComponent("voiceover-encoding.png").path])
        for (key, title, expected) in [("checksum", "Checksum algorithm", "CRC32"), ("checksum_after", "Checksum algorithm", "SHA-256"),
                                       ("review_scope", "Scope", ""), ("review_encoding", "Encoding", "Automatic"),
                                       ("review_encoding_after", "Encoding", "UTF-8"), ("encoding", "Filename encoding", "UTF-8")] {
            let heard = (result[key] as? [String: Any])?["heard"] as? [String] ?? []
            let value = expected.isEmpty ? (result[key] as? [String: Any])?["value"] as? String ?? "" : expected
            if value.isEmpty || !heard.contains(where: { $0.contains(title) && $0.contains(value) }) {
                problems.append("\(phase), \(key): VoiceOver does not say \(title) with \(value): \(result[key] ?? "")")
            }
        }
        return result
    }

    /// A file over the automatic preview limit of 25 MiB: what does
    /// VoiceOver say after Load Full Preview?
    func loadPreview() throws -> [String: Any] {
        let phase = "load preview"
        let large = output.deletingLastPathComponent().appendingPathComponent("voiceover/Large file.zip")
        let made = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED) as archive:
            for name, size in (("Large.txt", 30 << 20), ("Small.txt", 64)):
                line = f"{name} for VoiceOver.\\n"
                archive.writestr(zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0)), (line * (size // len(line) + 1))[:size], zipfile.ZIP_DEFLATED)
        """, large.path], timeout: 60)
        guard made.0 == 0 else { return ["error": made.1] }
        let instance = try startArcForge(large.path, view: "outline", row: "Small.txt")
        defer {
            instance.terminate()
            instance.waitUntilExit()
        }
        var result: [String: Any] = [:]
        for _ in 0..<3 where selection(target) != ["Large.txt"] { press(125, [], "Down (to Large.txt)", phase: phase, listening: 2.5) }
        result["selected"] = selection(target)
        result["heard_on_the_file"] = log.last?["heard"] ?? []
        result["button"] = cursorTo("Load Full Preview", "AXButton", phase: phase)
        let heard = press(49, vo, "VO-Space (Load Full Preview)", phase: phase, listening: 9)
        result["heard_after_the_request"] = heard
        result["heard_after_ms"] = log.last?["heard_after_ms"] ?? []
        if !heard.contains(where: { $0.contains("Previewed") && $0.contains("Data verified") }) {
            problems.append("\(phase): VoiceOver does not say the result of Load Full Preview: \(heard)")
        }
        // The button goes away. Something must have the keyboard after that.
        let focus = focusDescription(target)
        result["focus_after_the_request"] = focus
        result["down"] = ["heard": press(125, [], "Down", phase: phase, listening: 2), "selected": selection(target), "focus": focusDescription(target)] as [String: Any]
        if focus["role"] == "none" { problems.append("\(phase): no element has the focus after the request") }
        if (result["button"] as? [String: Any])?["found"] as? Bool != true { problems.append("\(phase): the check found no Load Full Preview") }
        return result
    }

    /// Where the keyboard was on the way to the list: in the last AppKit
    /// control, and when the VoiceOver cursor was on the list itself. A drawn
    /// control on the way can take it too, as a native one does.
    func keyboardOnTheWay(_ phase: String) -> (control: [String: String], list: [String: String]) {
        let steps = log.filter { $0["phase"] as? String == phase }
        let way = Array(steps.prefix { ($0["key"] as? String)?.contains("enter Archive contents") != true })
        func focus(_ step: [String: Any]?) -> [String: String] { step?["focus"] as? [String: String] ?? [:] }
        let controls = [searchFiles, "Open Preview Window"]
        return (focus(way.last { controls.contains(focus($0)["AXDescription"] ?? "") }),
                focus(way.last { ($0["vo_cursor"] as? String ?? "").hasPrefix("Archive contents") }))
    }

    func searchText() -> String { targets(target)["search_files"].flatMap { string($0, "AXValue") } ?? "" }
    func typeInSearchFiles(_ phase: String) {
        guard let box = targets(target)["search_files"].flatMap(frame) else { return }
        for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
            CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: CGPoint(x: box.midX, y: box.midY), mouseButton: .left)?
                .post(tap: .cghidEventTap)
            pause(0.1)
        }
        for (code, letter) in [(2, "d"), (31, "o"), (8, "c")] as [(CGKeyCode, String)] {
            press(code, [], "\(letter) (in Search Files)", phase: phase + ", before", listening: 0.8)
        }
    }

    /// The keyboard is in Search Files, or on Open Preview Window, and the
    /// VoiceOver cursor goes straight to the list, through the pointer: does
    /// the keyboard come with it, and does a plain Down move in the list?
    func directEntry(from control: String, after downs: Int) throws -> [String: Any] {
        let phase = "straight to the list from \(control), \(downs == 0 ? "nothing" : "a row") selected"
        let instance = try startArcForge(CommandLine.arguments[2], view: "outline", row: "Guide.txt")
        defer {
            instance.terminate()
            instance.waitUntilExit()
        }
        for _ in 0..<downs { press(125, [], "Down", phase: phase + ", before", listening: 1.2) }
        typeInSearchFiles(phase)
        if control != searchFiles {
            guard let button = find(control, "AXButton") else { return ["not_shown": control, "selected": selection(target)] }
            AXUIElementSetAttributeValue(button, "AXFocused" as CFString, kCFBooleanTrue)
            pause(0.8)
        }
        var entry: [String: Any] = ["focus_before": focusDescription(target), "selected_before": selection(target)]
        guard let list = outline(target, "Archive contents"), let area = frame(list),
              let last = tree(list).filter({ string($0, "AXRole") == "AXRow" }).compactMap(frame).map(\.maxY).max() else {
            problems.append("\(phase): the list has no frame")
            return entry
        }
        entry["list_before"] = ["AXFocused": string(list, "AXFocused") ?? "missing"]
        let empty = CGPoint(x: area.midX, y: min(area.maxY - 20, last + 60))
        CGWarpMouseCursorPosition(empty)
        CGEvent(mouseEventSource: source, mouseType: .mouseMoved, mouseCursorPosition: empty, mouseButton: .left)?.post(tap: .cghidEventTap)
        pause(0.5)
        press(96, vo.union(.maskShift), "VO-Shift-F5 (to the list)", phase: phase, listening: 2.5, extra: .maskSecondaryFn)
        entry["on_the_list"] = log.last ?? [:]
        entry["keyboard_in_the_list"] = focusIsIn(target, "Archive contents")
        let steps = walk([(125, vo.union(.maskShift), "VO-Shift-Down (enter Archive contents)"), (125, [], "Down"), (126, [], "Up")],
                         phase: phase) { selection(target) }
        entry["keys_in_the_list"] = steps
        entry["search_files_text"] = searchText()
        if (entry["focus_before"] as? [String: String])?["AXDescription"] != control {
            problems.append("\(phase): the keyboard was not there before: \(entry["focus_before"] ?? "")")
        }
        if !(log.last { $0["key"] as? String == "VO-Shift-F5 (to the list)" }?["vo_cursor"] as? String ?? "").hasPrefix("Archive contents") {
            problems.append("\(phase): the VoiceOver cursor is not on the list: \(entry["on_the_list"] ?? "")")
        }
        if entry["keyboard_in_the_list"] as? Bool != true { problems.append("\(phase): the keyboard does not come to the list") }
        let chosen = steps.map { $0["selected"] as? [String] ?? [] }
        if chosen[1].count != 1 || chosen[1] == chosen[0] { problems.append("\(phase): Down moves the selection from \(chosen[0]) to \(chosen[1])") }
        if searchText() != "doc" { problems.append("\(phase): the text in Search Files is \(searchText())") }
        return entry
    }

    /// Enter the list on a row that is already selected, from Search Files:
    /// where is the keyboard, and does a plain Down move the selection?
    func entryOnASelectedRow(_ phase: String, selected: () -> [String]) -> [String: Any] {
        var entry: [String: Any] = ["focus_before": focusDescription(target), "selected_before": selected()]
        let (_, entering) = walkToTheList(phase, selected: selected)
        entry["keyboard_before_the_list"] = keyboardOnTheWay(phase).control
        entry["keyboard_on_the_list"] = keyboardOnTheWay(phase).list
        let down = walk([(125, [], "Down")], phase: phase, selected: selected)
        entry["keys_in_the_list"] = entering + down
        let (from, to) = (entering.last?["selected"] as? [String] ?? [], down.last?["selected"] as? [String] ?? [])
        if from == to || to.count != 1 { problems.append("\(phase): Down moves the selection from \(from) to \(to)") }
        return entry
    }
    func arcForgeEntryOnASelectedRow() throws -> [String: Any] {
        let phase = "entry on a selected row"
        let instance = try startArcForge(CommandLine.arguments[2], view: "outline", row: "Guide.txt")
        defer {
            instance.terminate()
            instance.waitUntilExit()
        }
        for _ in 0..<4 where selection(target) != ["Guide.txt"] { press(125, [], "Down (to Guide.txt)", phase: phase + ", before", listening: 1) }
        return entryOnASelectedRow(phase) { selection(target) }
    }

    /// An archive view in a new ArcForge: enter the Archive group from the
    /// top of the window, and then its list. Does the VoiceOver cursor reach
    /// the items (#746), say their names, and take the keyboard with it?
    /// Nothing is selected unless keys are pressed before.
    func viewEntry(_ view: String, after keysBefore: [(CGKeyCode, String)] = [], searching: Bool = false) throws -> [String: Any] {
        let phase = "first entry, \(([view] + keysBefore.map { $0.1 } + (searching ? ["text in Search Files"] : [])).joined(separator: " "))"
        let instance = try startArcForge(CommandLine.arguments[2], view: view, row: "Guide.txt")
        defer {
            instance.terminate()
            instance.waitUntilExit()
        }
        for (code, key) in keysBefore { press(code, [], key, phase: phase + ", before", listening: 1.5) }
        if searching { typeInSearchFiles(phase) }
        let searchBefore = searchText()
        func selected() -> [String] { archivePane().filter { string($0, "AXSelected") == "true" }.map { rowName($0) } }
        // VoiceOver may move the selection, as in a native outline. It must
        // not open a folder or another archive.
        func state() -> [String] {
            let folders = rowStates(target).map { "\($0["name"] ?? "") disclosing \($0["AXDisclosing"] ?? "")" }
            return ["window " + (mainWindow(target).flatMap { name($0) } ?? ""), "windows \((attribute(target, "AXWindows") as? [AXUIElement])?.count ?? 0)"] + folders
        }
        let stateBefore = state()
        var entry: [String: Any] = ["focus_before": focusDescription(target), "selected_before": selected(), "state_before": stateBefore]
        entry["archive_pane"] = archivePane().map { node -> String in
            let facts = [string(node, "AXSubrole") ?? "", "selected " + (string(node, "AXSelected") ?? "missing"), "children \(kids(node).count)"]
            return roleAndName(node) + " " + (string(node, "AXValue") ?? "") + " | " + facts.joined(separator: ", ")
        }
        let (entered, entering) = walkToTheList(phase, selected: selected)
        entry["entered"] = entered
        entry["keyboard_before_the_list"] = keyboardOnTheWay(phase).control
        entry["keyboard_on_the_list"] = keyboardOnTheWay(phase).list
        // From the first item to the next ones, and then the same with a
        // key that only the keyboard focus gets. The icons are in one line,
        // and Notes.txt is the last row.
        let atTheEnd = itemUnderCursor() == "Notes.txt"
        let moves: [(CGKeyCode, CGEventFlags, String)] = view == "icons" ? [(124, vo, "VO-Right"), (124, vo, "VO-Right")]
            : [atTheEnd ? (126, vo, "VO-Up") : (125, vo, "VO-Down")]
        let plain: (CGKeyCode, CGEventFlags, String) = view == "icons" ? (123, [], "Left") : (125, [], "Down")
        let moved = walk(moves, phase: phase, selected: selected)
        let arrow = walk([plain], phase: phase, selected: selected)
        let rest = walk([(124, vo, "VO-Right")], phase: phase, selected: selected)
        entry["keys_in_the_list"] = entering + moved + arrow + rest
        entry["leaving"] = press(126, vo.union(.maskShift), "VO-Shift-Up (leave)", phase: phase, listening: 1.6)
        entry["cursor_after_leaving"] = log.last?["vo_cursor"] ?? ""
        entry["selected_after"] = selected()
        entry["state_after"] = state()
        entry["keys_to_the_list"] = log.filter { $0["phase"] as? String == phase }
            .map { ["key": $0["key"] ?? "", "heard": $0["heard"] ?? [], "vo_cursor": $0["vo_cursor"] ?? ""] }

        let visited = (entering + moved).compactMap { $0["item"] as? String }
        entry["items"] = visited
        if entering.isEmpty || visited.contains("none") { problems.append("\(phase): the VoiceOver cursor reaches no item, \(visited) (#746)") }
        if Set(visited).count != visited.count { problems.append("\(phase): VoiceOver stays on an item or finds it twice: \(visited)") }
        if view == "icons" && visited != ["Docs", "Guide.txt", "Notes.txt"] { problems.append("\(phase): VO-Right goes to \(visited)") }
        if state() != stateBefore { problems.append("\(phase): the state changed from \(stateBefore) to \(state()) (#746)") }
        for step in entering + moved + arrow where step["new_item"] as? Bool == true {
            let (item, heard) = (step["item"] as? String ?? "", step["heard"] as? [String] ?? [])
            if !heard.contains(where: { $0.contains(item) }) { problems.append("\(phase): \(step["key"] ?? "") goes to \(item), and VoiceOver says \(heard)") }
        }
        entry["search_files_text"] = [searchBefore, searchText()]
        if searchText() != searchBefore || searching && searchBefore != "doc" {
            problems.append("\(phase): the text in Search Files was \(searchBefore), and is \(searchText()) (#753)")
        }
        let previews = (entering + moved + arrow + rest).flatMap { $0["heard"] as? [String] ?? [] }.filter { $0.hasPrefix("Previewed ") }
        if !previews.isEmpty { problems.append("\(phase): VoiceOver says \(previews) for a preview that nobody asked for") }
        // The keyboard was in an AppKit control, and goes with the cursor.
        // With a file selected, Open Preview Window takes it after Search Files.
        let keyboardBefore = entry["keyboard_before_the_list"] as? [String: String] ?? [:]
        if keyboardBefore.isEmpty { problems.append("\(phase): the keyboard was in no AppKit control before the list") }
        for step in moved where step["keyboard_on_the_item"] as? Bool != true {
            problems.append("\(phase): after \(step["key"] ?? "") to \(step["item"] ?? "") the keyboard is on \(step["focus"] ?? "")")
        }
        let (from, to) = (moved.last?["selected"] as? [String] ?? [], arrow.last?["selected"] as? [String] ?? [])
        if from == to || to.count != 1 { problems.append("\(phase): \(plain.2) moves the selection from \(from) to \(to)") }
        return entry
    }
    func viewEntries() throws {
        var entries: [String: Any] = [:]
        for view in ["outline", "list", "columns", "icons"] { entries[view] = try viewEntry(view) }
        // A file is selected, and then a folder that is open (#739).
        let down: (CGKeyCode, String) = (125, "Down")
        entries["outline, a file selected"] = try viewEntry("outline", after: [down, down, down])
        entries["outline, an open folder selected"] = try viewEntry("outline", after: [down, (124, "Right")])
        entries["outline, text in Search Files"] = try viewEntry("outline", searching: true)
        report["view_entries"] = entries
        report["entry_on_a_selected_row"] = try arcForgeEntryOnASelectedRow()
        // With nothing selected the Inspector may have no Open Preview Window.
        var direct: [String: Any] = [:]
        for (control, downs) in [(searchFiles, 2), (searchFiles, 0), ("Open Preview Window", 2), ("Open Preview Window", 0)] {
            direct["\(control), \(downs == 0 ? "nothing" : "a row") selected"] = try directEntry(from: control, after: downs)
        }
        report["straight_to_the_list"] = direct
        report["pop_up_buttons"] = try popUpButtons()
        report["load_preview"] = try loadPreview()
    }
    if environment["VOICEOVER_PART"] == "views" {
        application.terminate()
        application.waitUntilExit()
        try viewEntries()
        spokeRow = log.contains { !($0["heard"] as? [String] ?? []).isEmpty }
        report["navigation"] = log
        break main
    }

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

    /// The VoiceOver cursor does not always follow the keyboard, so bring it
    /// to the keyboard focus before a command that acts on its item.
    func cursorToFocus(_ phase: String) -> [String] {
        press(118, vo.union(.maskShift), "VO-Shift-F4 (cursor to keyboard focus)", phase: phase, listening: 2, extra: .maskSecondaryFn)
    }
    func toArchiveList(_ phase: String) {
        for _ in 0..<24 where !focusIsIn(target, "Archive contents") {
            press(48, [], "Tab (to the list)", phase: phase, listening: 0.8)
        }
    }

    // The Files tree (#707): one stop, then the keys inside it.
    for _ in 0..<24 where !focusIsIn(app, "Files") { press(48, [], "Tab (to Files)", phase: "files", listening: 1.2) }
    var files: [String: Any] = ["reached": focusIsIn(app, "Files"), "rows": rowStates(app, in: "Files")]
    files["moves"] = [(115, "Home"), (125, "Down"), (125, "Down"), (119, "End"), (115, "Home")].map { code, name -> [String: Any] in
        ["key": name, "heard": press(CGKeyCode(code), [], name, phase: "files", listening: 2)]
    }
    // The archive that is open here: what does VoiceOver say about it (#727)?
    for _ in 0..<6 where focusDescription(app)["AXTitle"] != "Downloads" { press(125, [], "Down (to Downloads)", phase: "files", listening: 1) }
    let archiveTitle = URL(fileURLWithPath: CommandLine.arguments[2]).lastPathComponent
    press(124, [], "Right (opens Downloads)", phase: "files", listening: 2)
    press(125, [], "Down (into Downloads)", phase: "files", listening: 1.5)
    let heardOnDownloads = press(126, [], "Up (back to the open Downloads)", phase: "files", listening: 2.5)
    let filesRows = rowStates(app, in: "Files")
    let downloadsAt = filesRows.firstIndex { $0["name"] == "Downloads" } ?? 0
    let inDownloads = filesRows.dropFirst(downloadsAt + 1).prefix { ($0["AXDisclosureLevel"] ?? "0") != "0" }.count
    files["open_downloads"] = ["heard": heardOnDownloads, "rows_inside": inDownloads] as [String: Any]
    for _ in 0..<4 where focusDescription(app)["AXTitle"]?.hasPrefix(archiveTitle) != true { press(125, [], "Down (to the archive)", phase: "files", listening: 1) }
    // Away and back, then long enough for a help text.
    press(126, [], "Up", phase: "files", listening: 1.5)
    let heardOnArchive = press(125, [], "Down to the open archive", phase: "files", listening: 9)
    files["open_archive"] = ["focus": focusDescription(app), "heard": heardOnArchive,
                             "cursor_to_focus": press(118, vo.union(.maskShift), "VO-Shift-F4 (cursor to keyboard focus)", phase: "files", listening: 4, extra: .maskSecondaryFn),
                             "help": press(4, vo.union(.maskShift), "VO-Shift-H (help tag)", phase: "files", listening: 3)]
    press(123, [], "Left (to Downloads)", phase: "files", listening: 1.2)
    press(123, [], "Left (closes Downloads)", phase: "files", listening: 1.5)
    // The same folder with VoiceOver's own key (#767).
    _ = cursorToFocus("files")
    if !voiceOverCursor().contains("Downloads") { _ = cursorTo("Downloads", "AXRow", phase: "files") }
    var withBackslash: [String: Any] = ["vo_cursor": voiceOverCursor()]
    for name in ["opens", "closes"] {
        let heard = press(42, vo, "VO-Backslash (\(name) Downloads)", phase: "files", listening: 2.5)
        let downloads = rowStates(app, in: "Files").first { $0["name"] == "Downloads" } ?? [:]
        withBackslash[name] = ["heard": heard, "folder": downloads] as [String: Any]
        if downloads["AXDisclosing"] != "\(name == "opens")" {
            problems.append("VO-Backslash does not leave Downloads \(name == "opens" ? "open" : "closed"), the cursor was on \(withBackslash["vo_cursor"] ?? "") (#767): \(heard)")
        }
    }
    files["vo_backslash"] = withBackslash
    press(115, [], "Home", phase: "files", listening: 1.2)
    note("files tree", files)
    report["files_tree"] = files

    /// A collapsed folder: what VoiceOver says, then VO-Backslash twice.
    func folderCheck(_ phase: String) -> [String: Any] {
        var result: [String: Any] = [:]
        for _ in 0..<5 where selection(target) != [rowLabels(target).first ?? ""] {
            press(126, [], "Up", phase: phase, listening: 1.6)
        }
        result["heard_on_folder"] = log.last?["heard"] ?? []
        result["folder"] = rowNamed("Docs") ?? [:]
        result["cursor_to_focus"] = cursorToFocus(phase)
        if rowNamed("Docs")?["AXSelected"] == "true" && !voiceOverCursor().contains("Docs") {
            press(125, vo.union(.maskShift), "VO-Shift-Down (interact)", phase: phase, listening: 1.8)
        }
        // The sweep before this can leave the VoiceOver cursor elsewhere.
        if !voiceOverCursor().contains("Docs") {
            result["through_the_pointer"] = cursorTo("Docs", phase == "folder" ? "AXRow" : nil, phase: phase)["heard"] ?? []
        }
        result["vo_cursor"] = voiceOverCursor()
        for name in ["opens", "closes"] {
            let heard = press(42, vo, "VO-Backslash (\(name))", phase: phase, listening: 2.5)
            let (folder, child) = (rowNamed("Docs") ?? [:], rowNamed("Readme.txt") != nil)
            result[name] = ["heard": heard, "child_shown": child, "folder": folder]
            if phase == "folder" && (child != (name == "opens") || folder["AXDisclosing"] != "\(name == "opens")") {
                problems.append("VO-Backslash does not leave Docs \(name == "opens" ? "open" : "closed"), the cursor was on \(result["vo_cursor"] ?? "") (#767): \(heard)")
            }
        }
        // The same with the plain arrow keys, then off the open folder and
        // back onto it, to hear how a folder that is already open is read.
        func arrow(_ code: CGKeyCode, _ name: String) -> [String: Any] {
            let heard = press(code, [], name, phase: phase, listening: 2.5)
            return ["key": name, "heard": heard, "child_shown": rowNamed("Readme.txt") != nil, "folder": rowNamed("Docs") ?? [:]]
        }
        result["arrows"] = [arrow(124, "Right (open)"), arrow(125, "Down (to the child)"), arrow(126, "Up (back to the open folder)"),
                            arrow(123, "Left (close)"), arrow(125, "Down (off the folder)"), arrow(126, "Up (back to the closed folder)")]
        return result
    }
    /// Three rows selected, then the VoiceOver cursor moves over them: which
    /// rows stay selected after each key?
    func multipleSelectionCheck(_ phase: String) -> [String: Any] {
        press(0, .maskCommand, "Command-A", phase: phase, listening: 1.6)
        var result: [String: Any] = ["selected_before": selection(target), "cursor_to_focus": cursorToFocus(phase)]
        if !rowLabels(target).contains(where: { !$0.isEmpty && voiceOverCursor().contains($0) }) {
            press(125, vo.union(.maskShift), "VO-Shift-Down (interact)", phase: phase, listening: 1.8)
        }
        var moves: [[String: Any]] = []
        for (code, flags, name, extra) in [
            (125, vo, "VO-Down", []), (125, vo, "VO-Down", []), (126, vo, "VO-Up", []),
            (118, vo.union(.maskCommand), "VO-Command-F4 (keyboard focus to cursor)", .maskSecondaryFn),
        ] as [(CGKeyCode, CGEventFlags, String, CGEventFlags)] {
            let heard = press(code, flags, name, phase: phase, listening: 1.8, extra: extra)
            moves.append(["key": name, "heard": heard, "vo_cursor": log.last?["vo_cursor"] ?? "", "selected": selection(target)])
        }
        result["moves"] = moves
        press(126, vo.union(.maskShift), "VO-Shift-Up (stop interacting)", phase: phase, listening: 1.2)
        return result
    }
    toArchiveList("folder")
    report["folder"] = folderCheck("folder")
    toArchiveList("multiple selection")
    report["multiple_selection"] = multipleSelectionCheck("multiple selection")

    // The multiple selection hides the checksum pop-up: select one file again.
    toArchiveList("controls")
    for (code, key) in [(CGKeyCode(115), "Home"), (125, "Down"), (125, "Down"), (125, "Down")] as [(CGKeyCode, String)]
    where selection(app) != ["Guide.txt"] {
        press(code, [], "\(key) (to one file)", phase: "controls", listening: 1.2)
    }
    report["selected_for_controls"] = selection(app)

    // The controls over the workspace (#705): the pointer moves to each
    // control's center and VO-Shift-F5 moves the VoiceOver cursor to it.
    var reach: [String: Any] = [:]
    let found = targets(app)
    reach["found_in_tree"] = found.keys.sorted()
    let pointed = besideLists.map { $0.0 } + ["archive_row", "files_row", "page_control", "search_files", "refresh", "path_bar", "checksum_pop_up"]
    for key in pointed {
        guard let node = found[key], let box = frame(node) else {
            reach[key] = ["found": false]
            continue
        }
        let center = CGPoint(x: box.midX, y: box.midY)
        CGWarpMouseCursorPosition(center)
        CGEvent(mouseEventSource: source, mouseType: .mouseMoved, mouseCursorPosition: center, mouseButton: .left)?
            .post(tap: .cghidEventTap)
        pause(0.6)
        let under = elementsAt(center, in: app)
        let heard = press(96, vo.union(.maskShift), "VO-Shift-F5 on \(key)", phase: "controls",
                          listening: 2.5, extra: .maskSecondaryFn)
        let cursor = log.last?["vo_cursor"] ?? ""
        if key == "files_row" {
            // The tooltip is open now.
            _ = run("/usr/sbin/screencapture", ["-x", output.deletingLastPathComponent().appendingPathComponent("voiceover-tooltip.png").path])
        }
        // The help tag, which is also the text of the tooltip.
        let help = ["back", "files_row"].contains(key)
            ? press(4, vo.union(.maskShift), "VO-Shift-H on \(key)", phase: "controls", listening: 2.5) : []
        reach[key] = ["found": true, "help": help, "point": [Int(center.x), Int(center.y)], "heard": heard,
                      "vo_cursor": cursor,
                      "name": name(node) ?? "", "value": string(node, "AXValue") ?? "",
                      "role": string(node, "AXRole") ?? "", "under_the_pointer": under]
    }
    note("controls", reach)
    report["controls"] = reach

    // The last control with a place under the pointer was the path bar: do
    // the keys leave it once VoiceOver has given it the keyboard (#718)?
    if let path = targets(app)["path_bar"], let box = frame(path) {
        var leaving: [[String: Any]] = []
        for (code, flags, name) in [(48, [], "Tab"), (48, .maskShift, "Shift-Tab"), (53, [], "Escape"),
                                    (124, [.maskCommand, .maskAlternate], "Command-Option-Right")] as [(CGKeyCode, CGEventFlags, String)] {
            // VoiceOver gives a control the keyboard only when its cursor
            // moves there, so the cursor goes to Refresh first.
            for (place, area) in [("refresh", targets(app)["refresh"].flatMap(frame)), ("path_bar", box)] as [(String, CGRect?)] {
                guard let area else { continue }
                CGWarpMouseCursorPosition(CGPoint(x: area.midX, y: area.midY))
                pause(0.4)
                press(96, vo.union(.maskShift), "VO-Shift-F5 on \(place)", phase: "leave path bar", listening: 1.5, extra: .maskSecondaryFn)
            }
            let before = focusDescription(app)
            let heard = press(code, flags, name, phase: "leave path bar", listening: 1.8)
            let after = focusDescription(app)
            leaving.append(["key": name, "started_on_path_bar": before["AXRole"] == "AXList", "focus_before": before,
                            "focus_after": after, "left": before != after, "heard": heard])
        }
        report["leave_path_bar"] = leaving
    }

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

    /// Enter the list under the VoiceOver cursor, try the arrows, leave it.
    func insideList(_ phase: String) -> [String: Any] {
        var entry: [String: Any] = ["entering": press(125, vo.union(.maskShift), "VO-Shift-Down (enter the list)", phase: phase, listening: 1.4)]
        var keys: [[String: Any]] = []
        for (code, key) in [(125, "VO-Down"), (125, "VO-Down"), (124, "VO-Right"), (124, "VO-Right"), (125, "VO-Down")] as [(CGKeyCode, String)] {
            let heard = press(code, vo, key, phase: phase, listening: 1.2)
            keys.append(["key": key, "heard": heard, "vo_cursor": log.last?["vo_cursor"] ?? ""])
        }
        entry["keys"] = keys
        entry["leaving"] = press(126, vo.union(.maskShift), "VO-Shift-Up (leave the list)", phase: phase, listening: 1.2)
        return entry
    }

    /// VO-Right from the top of the window. The first sweep only presses
    /// VO-Right; the second also enters each group with VO-Shift-Down, so the
    /// two show whether a user has to do that (#717).
    func sweep(entering: Bool, phase: String, limit: Int) -> [String: Any] {
        press(115, vo.union(.maskCommand), "VO-Command-Home (top of the window)", phase: phase, listening: 1.6, extra: .maskSecondaryFn)
        var silent = 0
        var depth = 0
        var unnamedGroups = 0
        var entered: [[String: Any]] = []
        var lists: Set<String> = []
        var groups: [String] = []
        for _ in 0..<limit {
            let heard = press(124, vo, "VO-Right", phase: phase, listening: 1.2)
            silent = heard.isEmpty ? silent + 1 : 0
            let first = heard.first ?? ""
            // The arrows move a splitter once VoiceOver interacts with it.
            if first.hasPrefix("In ") && first.contains("splitter") { break }
            // A hint can also say "group", after the first sentence.
            let isGroup = first.components(separatedBy: ". ")[0].hasSuffix("group") && !first.hasPrefix("Out of ")
            if first.trimmingCharacters(in: .whitespaces) == "group" { unnamedGroups += 1 }
            // A list has to be entered too before its rows are read.
            let isList = ["Files table", "Archive contents table"].contains { first.hasPrefix($0) }
            if entering && isList && !lists.contains(String(first.prefix(12))) {
                lists.insert(String(first.prefix(12)))
                var entry = insideList(phase)
                entry["list"] = first
                entered.append(entry)
                silent = 0
            } else if entering && isGroup && depth < 4 && groups.filter({ $0 == first }).count < 2 {
                groups.append(first)
                let into = press(125, vo.union(.maskShift), "VO-Shift-Down (enter the group)", phase: phase, listening: 1.2)
                entered.append(["group": first, "entering": into])
                depth += 1
                silent = 0
            } else if silent >= 3 && depth > 0 {
                let out = press(126, vo.union(.maskShift), "VO-Shift-Up (leave the group)", phase: phase, listening: 1.2)
                if let open = entered.lastIndex(where: { $0["leaving"] == nil }) { entered[open]["leaving"] = out }
                depth -= 1
                silent = 0
            } else if silent >= 4 { break }
        }
        let heard = log.filter { $0["phase"] as? String == phase }.flatMap { $0["heard"] as? [String] ?? [] }
        let says = { (names: [String]) in heard.contains { phrase in names.contains { phrase.contains($0) } } }
        return [
            "page_control": says(["Overview", "Information", "Hex"]), "search_files": says(["Search Files"]),
            "refresh": says(["Refresh Folder"]), "path_bar": says(["path list"]), "checksum_pop_up": says(["Checksum algorithm"]),
            "archive_list": says(["Archive contents"]), "archive_rows": says(["Guide.txt", "Notes.txt"]),
            "files_tree": says(["Files outline", "Files table"]), "files_rows": says(["Desktop", "Documents"]),
            "unnamed_groups": unnamedGroups, "groups_entered": entered,
            // Every phrase that names one of the three panes (#717).
            "pane_phrases": ["Files sidebar", "Archive", "Inspector"].reduce(into: [String: Any]()) { result, pane in
                result[pane] = heard.filter { $0.contains(pane) && $0.contains("group") }
            },
        ]
    }
    let plainSweep = sweep(entering: false, phase: "sweep", limit: 60)
    let groupSweep = sweep(entering: true, phase: "sweep into groups", limit: 90)
    var paneGroups: [[String: String]] = []
    for node in mainWindow(app).map({ tree($0) }) ?? [] {
        let role: String = string(node, "AXRole") ?? ""
        guard role == "AXGroup" || role == "AXUnknown" else { continue }
        var entry: [String: String] = ["role": role, "name": name(node) ?? "", "children": "\(kids(node).count)"]
        entry["frame"] = describeFrame(node)
        var size = CGSize.zero
        if let value = attribute(node, "AXSize"), CFGetTypeID(value) == AXValueGetTypeID(),
           AXValueGetValue(value as! AXValue, .cgSize, &size) { entry["size"] = "\(size)" }
        paneGroups.append(entry)
    }
    report["pane_groups"] = paneGroups
    // An AXUnknown with contents hides them from VoiceOver. An empty one is
    // only recorded, with its frame and its neighbors.
    var unknown: [[String: Any]] = []
    for parent in mainWindow(app).map({ tree($0) }) ?? [] {
        let siblings = kids(parent)
        for (index, node) in siblings.enumerated() where string(node, "AXRole") == "AXUnknown" {
            var beside: [String] = []
            for other in [index - 1, index + 1] where siblings.indices.contains(other) { beside.append(roleAndName(siblings[other])) }
            unknown.append(["children": kids(node).count, "name": name(node) ?? "", "frame": describeFrame(node),
                            "parent": roleAndName(parent), "neighbors": beside])
        }
    }
    report["unknown_elements"] = unknown
    report["sweep"] = plainSweep
    report["sweep_into_groups"] = groupSweep

    // Does VoiceOver speak the status announcement when the archive closes?
    // Once with the keyboard where the sweep left it, once in the list. The
    // result is recorded and does not fail the check.
    var closings: [[String: Any]] = []
    for place in ["where the sweep left the keyboard", "in the archive list"] {
        if place == "in the archive list" {
            _ = run("/usr/bin/open", ["-a", bundlePath, CommandLine.arguments[2]])
            let until = Date().addingTimeInterval(12)
            while Date() < until && rowLabels(app).isEmpty { pause(0.3) }
            _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
            pause(1.5)
            toArchiveList("close")
            press(125, [], "Down", phase: "close", listening: 1.6)
        }
        let before = focusDescription(app)
        let heard = press(13, .maskCommand, "Command-W", phase: "close", listening: 5)
        closings.append(["keyboard": place, "focus_before": before, "focus_after": focusDescription(app), "heard": heard,
                         "announced": heard.contains { $0.localizedCaseInsensitiveContains("archive closed") }])
    }
    report["close_announcements"] = closings
    note("Command-W", closings)
    spokeRow = mentionsRow(phrases)
    report["navigation"] = log

    // What a VoiceOver user must be able to do. Judged only when VoiceOver
    // spoke at all: without speech the check is unverified, not failed.
    if spokeRow {
        func heard(on key: String) -> [String] { (reach[key] as? [String: Any])?["heard"] as? [String] ?? [] }
        for (key, word) in [("page_control", "radio button"), ("search_files", "Search Files"), ("refresh", "Refresh Folder"),
                            ("path_bar", "path"), ("checksum_pop_up", "Checksum algorithm")]
        where !heard(on: key).contains(where: { $0.contains(word) }) {
            problems.append("VO-Shift-F5 did not reach \(key) (#705, #717): \(heard(on: key))")
        }
        for (key, word) in besideLists + [("archive_row", "Notes.txt"), ("files_row", "Documents")]
        where !heard(on: key).contains(where: { $0.contains(word) }) {
            problems.append("VO-Shift-F5 on \(word) did not say its name (#738): \(heard(on: key))")
        }
        for key in ["archive_rows", "files_rows", "checksum_pop_up", "search_files", "refresh", "page_control", "path_bar"]
        where plainSweep[key] as? Bool != true && groupSweep[key] as? Bool != true {
            problems.append("no VO-Right sweep named \(key) (#717)")
        }
        let groups = report["pane_groups"] as? [[String: String]] ?? []
        for pane in ["Files sidebar", "Archive", "Inspector"] where groups.filter({ $0["role"] == "AXGroup" && $0["name"] == pane }).count != 1 {
            problems.append("the window has no single AXGroup named \(pane) (#717)")
        }
        if unknown.contains(where: { $0["children"] as? Int != 0 }) { problems.append("AXUnknown containers remain (#717): \(unknown)") }
        for item in report["leave_path_bar"] as? [[String: Any]] ?? []
        where (item["key"] as? String)?.hasSuffix("Tab") == true && item["left"] as? Bool != true {
            problems.append("\(item["key"] ?? "") did not leave the path bar (#718)")
        }
        // A file cannot open, so VoiceOver must not call it collapsed (#715).
        let files = ["Guide.txt", "Notes.txt", "Readme.txt", "VoiceOver rows.zip"]
        let wrong = phrases.filter { phrase in files.contains { phrase.contains("\($0) collapsed") || phrase.contains("\($0) expanded") } }
        if !wrong.isEmpty { problems.append("VoiceOver says that a file is open or closed (#715): \(Set(wrong).sorted())") }
        for word in ["collapsed", "expanded"] where !phrases.contains(where: { $0.contains("Docs") && $0.contains(word) }) {
            problems.append("no phrase says that Docs is \(word) (#715)")
        }
        for item in report["leave_path_bar"] as? [[String: Any]] ?? [] where item["started_on_path_bar"] as? Bool != true {
            problems.append("\(item["key"] ?? "") was not tried from the path bar: \(item["focus_before"] ?? "")")
        }
    }

    application.terminate()
    application.waitUntilExit()

    // A new ArcForge with an archive open, nothing selected, and a
    // VoiceOver cursor that has not been in either list. It must reach the
    // rows when it enters them (#746).
    let longArchive = output.deletingLastPathComponent().appendingPathComponent("voiceover/Long folder.zip")
    let made = run("/usr/bin/python3", ["-I", "-c", """
    import sys, zipfile
    with zipfile.ZipFile(sys.argv[1], "w") as archive:
        for name in [f"Big/Item {number:03}.txt" for number in range(1, 201)] + ["Guide.txt", "Notes.txt"]:
            archive.writestr(zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0)), f"{name} for VoiceOver.\\n")
    """, longArchive.path], timeout: 30)
    if made.0 != 0 { note("long archive", ["status": made.0, "output": made.1]) }
    let fresh = Process()
    fresh.executableURL = application.executableURL
    fresh.arguments = [longArchive.path]
    fresh.environment = application.environment
    try fresh.run()
    target = AXUIElementCreateApplication(fresh.processIdentifier)
    AXUIElementSetMessagingTimeout(target, 0.8)
    let freshDeadline = Date().addingTimeInterval(20)
    while Date() < freshDeadline && rowLabels(target).count < 2 { pause(0.2) }
    _ = NSRunningApplication(processIdentifier: fresh.processIdentifier)?.activate()
    pause(2)
    var firstEntry: [String: Any] = ["rows": rowLabels(target), "selected_before": selection(target), "focus_before": focusDescription(target)]
    func placeState() -> [String] {
        let rows = rowStates(target, in: "Files").map { row -> String in
            "\(row["name"] ?? "") disclosing \(row["AXDisclosing"] ?? "") selected \(row["AXSelected"] ?? "")"
        }
        return rows + ["window " + (mainWindow(target).flatMap { name($0) } ?? ""), "windows \((attribute(target, "AXWindows") as? [AXUIElement])?.count ?? 0)"]
    }
    let placesBefore = placeState()
    let firstSweep = sweep(entering: true, phase: "first entry", limit: 70)
    firstEntry["files_before"] = placesBefore
    firstEntry["files_after"] = placeState()
    if placeState() != placesBefore { problems.append("The first entry changed Files from \(placesBefore) to \(placeState()) (#746)") }
    // In the archive the selection may follow the cursor, as in the native
    // outline below. No folder may open.
    let openFolders = rowStates(target).filter { $0["AXDisclosing"] == "true" }.compactMap { $0["name"] }
    if !openFolders.isEmpty { problems.append("The first entry opened \(openFolders) (#746)") }
    firstEntry["groups_entered"] = firstSweep["groups_entered"] ?? []
    firstEntry["selected_after"] = selection(target)
    firstEntry["focus_after"] = focusDescription(target)
    report["first_entry"] = firstEntry
    // A control under the pointer, with its tooltip open, is no group (#747).
    for key in ["back", "forward", "archive_name", "archive_row", "files_row", "pin_folder", "move_location_down"] {
        let phrase = ((reach[key] as? [String: Any])?["heard"] as? [String] ?? []).first ?? "nothing"
        if phrase == "nothing" || phrase.components(separatedBy: ". ")[0].hasSuffix("group") {
            problems.append("The pointer is on \(key), and VoiceOver says \(phrase) (#747)")
        }
    }
    for (list, names) in [("Files", ["Desktop", "Documents", "Downloads"]), ("Archive contents", ["Big", "Guide.txt", "Notes.txt"])] {
        let visits = (firstSweep["groups_entered"] as? [[String: Any]] ?? []).filter { ($0["list"] as? String ?? "").hasPrefix(list) }
        let cursors = visits.flatMap { $0["keys"] as? [[String: Any]] ?? [] }.compactMap { $0["vo_cursor"] as? String }
        if !cursors.contains(where: { cursor in names.contains { cursor.hasPrefix($0) } }) {
            problems.append("The VoiceOver cursor reaches no row on the first entry into \(list) (#746): \(cursors)")
        }
    }
    // A folder of 200 files, of which the list has only the visible rows:
    // how many does VoiceOver count (#739)?
    toArchiveList("long folder")
    // Big is the first row. Home only scrolls, as in a native list.
    if selection(target).isEmpty { press(125, [], "Down (to Big)", phase: "long folder", listening: 1.6) }
    for _ in 0..<4 where selection(target) != ["Big"] { press(126, [], "Up (to Big)", phase: "long folder", listening: 1.6) }
    if selection(target) != ["Big"] { problems.append("The check did not select Big: \(selection(target))") }
    _ = cursorToFocus("long folder")
    press(124, [], "Right (opens Big)", phase: "long folder", listening: 2)
    press(125, [], "Down (into Big)", phase: "long folder", listening: 2)
    let heardOnBig = press(126, [], "Up (back to the open Big)", phase: "long folder", listening: 2.5)
    report["long_folder"] = ["heard": heardOnBig, "rows_in_the_tree": rowLabels(target).count,
                             "big": rowNamed("Big") ?? [:]] as [String: Any]
    if spokeRow {
        // The words VoiceOver uses in a native outline.
        func spoken(_ heard: [String], _ count: Int) -> Bool {
            heard.contains { $0.contains(" \(count) item\(count == 1 ? "" : "s") enclosed") }
        }
        let onDocs = ((report["folder"] as? [String: Any])?["arrows"] as? [[String: Any]] ?? [])
            .first { ($0["key"] as? String)?.hasPrefix("Up (back to the open") == true }?["heard"] as? [String] ?? []
        for (name, heard, count) in [("Docs", onDocs, 1), ("Downloads in Files", heardOnDownloads, inDownloads), ("Big", heardOnBig, 200)] as [(String, [String], Int)]
        where !spoken(heard, count) {
            problems.append("\(name) is open with \(count) items, and VoiceOver says \(heard) (#739)")
        }
    }
    fresh.terminate()
    fresh.waitUntilExit()
    try viewEntries()

    // A plain NSOutlineView while the keyboard is in an NSSearchField:
    // where is the keyboard after the cursor has entered the outline?
    let searching = Process()
    searching.executableURL = URL(fileURLWithPath: CommandLine.arguments[0])
    searching.arguments = ["--native-outline", "search"]
    try searching.run()
    target = AXUIElementCreateApplication(searching.processIdentifier)
    AXUIElementSetMessagingTimeout(target, 0.8)
    let searchDeadline = Date().addingTimeInterval(15)
    while Date() < searchDeadline && rowLabels(target).count < 3 { pause(0.2) }
    _ = NSRunningApplication(processIdentifier: searching.processIdentifier)?.activate()
    pause(2)
    var besideSearch: [String: Any] = ["focus_before": focusDescription(target), "selected_before": selection(target)]
    let nativeSelection = { selection(target) }
    let (_, nativeEntering) = walkToTheList("native, keyboard in the search field", selected: nativeSelection)
    besideSearch["keys_in_the_list"] = nativeEntering + walk([(125, vo, "VO-Down"), (125, [], "Down"), (126, vo, "VO-Up"), (126, [], "Up")],
                                                            phase: "native, keyboard in the search field", selected: nativeSelection)
    report["native_keyboard_in_search"] = besideSearch
    for _ in 0..<4 where selection(target) != ["Guide.txt"] { press(125, [], "Down (to Guide.txt)", phase: "native, on a selected row, before", listening: 1) }
    report["native_entry_on_a_selected_row"] = entryOnASelectedRow("native, on a selected row", selected: nativeSelection)
    searching.terminate()
    searching.waitUntilExit()

    // The same folder and multiple selection on a plain NSOutlineView.
    let native = Process()
    native.executableURL = URL(fileURLWithPath: CommandLine.arguments[0])
    native.arguments = ["--native-outline"]
    try native.run()
    defer { if native.isRunning { native.terminate() } }
    target = AXUIElementCreateApplication(native.processIdentifier)
    AXUIElementSetMessagingTimeout(target, 0.8)
    let nativeDeadline = Date().addingTimeInterval(15)
    while Date() < nativeDeadline && rowLabels(target).count < 3 { pause(0.2) }
    _ = NSRunningApplication(processIdentifier: native.processIdentifier)?.activate()
    pause(2)
    let spokenInArcForge = phrases
    // The same first entry as in ArcForge, with nothing selected.
    var nativeEntry: [String: Any] = ["selected_before": selection(target)]
    nativeEntry["groups_entered"] = sweep(entering: true, phase: "native first entry", limit: 14)["groups_entered"] ?? []
    nativeEntry["selected_after"] = selection(target)
    report["native_first_entry"] = nativeEntry
    press(125, [], "Down", phase: "native folder", listening: 2)
    report["native_folder"] = folderCheck("native folder")
    report["native_multiple_selection"] = multipleSelectionCheck("native multiple selection")
    report["native_rows"] = rowStates(target)
    // The same sweep as in ArcForge, entering each group on the way.
    press(115, vo.union(.maskCommand), "VO-Command-Home (top of the window)", phase: "native sweep", listening: 1.5, extra: .maskSecondaryFn)
    for _ in 0..<12 { press(124, vo, "VO-Right", phase: "native sweep", listening: 1.2) }
    // A native row under the pointer, beside the two rows in `controls`.
    if let list = outline(target, "Archive contents"),
       let row = tree(list).first(where: { string($0, "AXRole") == "AXRow" && rowName($0) == "Guide.txt" }), let box = frame(row) {
        let center = CGPoint(x: box.midX, y: box.midY)
        CGWarpMouseCursorPosition(center)
        pause(0.6)
        let under = elementsAt(center, in: target)
        let heard = press(96, vo.union(.maskShift), "VO-Shift-F5 on Guide.txt", phase: "native sweep", listening: 2.5, extra: .maskSecondaryFn)
        report["native_row_under_the_pointer"] = ["heard": heard, "vo_cursor": log.last?["vo_cursor"] ?? "", "under_the_pointer": under] as [String: Any]
    }
    var containers: [String: Any] = [:]
    for title in ["Inside group", "Inside unknown"] {
        guard let node = mainWindow(target).flatMap({ tree($0).first { name($0) == title } }), let box = frame(node) else {
            containers[title] = "not in the AX tree"
            continue
        }
        CGWarpMouseCursorPosition(CGPoint(x: box.midX, y: box.midY))
        pause(0.4)
        let heard = press(96, vo.union(.maskShift), "VO-Shift-F5 on \(title)", phase: "native sweep", listening: 2, extra: .maskSecondaryFn)
        containers[title] = ["heard": heard, "vo_cursor": log.last?["vo_cursor"] ?? "",
                             "named_in_sweep": log.contains { $0["phase"] as? String == "native sweep" && $0["key"] as? String == "VO-Right"
                                 && ($0["heard"] as? [String] ?? []).contains { $0.contains(title) } }]
    }
    report["native_container_roles"] = containers
    phrases = spokenInArcForge
    report["navigation"] = log
} catch {
    note("launch failed", String(describing: error))
}
// The reader would start VoiceOver again after it quits.
spoken.stop()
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
report["problems"] = problems
let data = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
try data.write(to: output)
print("VoiceOver speech: \(report["status"]!)")
if !problems.isEmpty {
    fputs(problems.joined(separator: "\n") + "\n", stderr)
    exit(1)
}
