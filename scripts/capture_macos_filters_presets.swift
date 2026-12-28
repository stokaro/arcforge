// Capture Select by Filter, the presets and the actions afterward in the
// packaged macOS application, in light and dark, driven by the keyboard.
//
// Each appearance has files of its own: an archive, a folder of reports, the
// settings with two filters and three presets, and a program that fails until
// the script connects its "server". The script types a filter's value and
// checks that the list follows while the field has the keyboard. Keyboard
// navigation is on, so Tab reaches every control. Accessibility only
// observes, except where a step of the report says that it pressed something.
//
// Usage: capture_macos_filters_presets ARCFORGE_APP OUTPUT_DIRECTORY
// Run it only on a disposable hosted runner: it drives the real desktop and
// changes its appearance and its keyboard settings.

import AppKit
import ApplicationServices
import CoreGraphics
import CryptoKit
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

@discardableResult
func awaitState<T>(_ description: String, timeout: TimeInterval = 15, _ state: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(timeout)
    while Date() < deadline {
        if let result = state() { return result }
        pause(0.15)
    }
    throw Failure(description)
}

@discardableResult
func run(_ program: String, _ arguments: [String]) -> (status: Int32, output: String) {
    let command = Process()
    command.executableURL = URL(fileURLWithPath: program)
    command.arguments = arguments
    let pipe = Pipe()
    command.standardOutput = pipe
    command.standardError = pipe
    guard (try? command.run()) != nil else { return (-1, "\(program) did not start") }
    let data = pipe.fileHandleForReading.readDataToEndOfFile()
    command.waitUntilExit()
    return (command.terminationStatus, String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines))
}

// MARK: Accessibility

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func text(_ node: AXUIElement, _ name: String) -> String? {
    guard let value = attribute(node, name) else { return nil }
    if let string = value as? String { return string.isEmpty ? nil : string }
    return (value as? NSNumber)?.stringValue
}

func element(_ node: AXUIElement, _ name: String) -> AXUIElement? {
    guard let value = attribute(node, name), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
    return (value as! AXUIElement)
}

func elements(_ node: AXUIElement, _ name: String = "AXChildren") -> [AXUIElement] {
    attribute(node, name) as? [AXUIElement] ?? []
}

func descendants(_ root: AXUIElement, limit: Int = 3000) -> [AXUIElement] {
    var nodes = [root]
    var index = 0
    while index < nodes.count && nodes.count < limit {
        nodes += elements(nodes[index])
        index += 1
    }
    return nodes
}

func role(_ node: AXUIElement) -> String { text(node, "AXRole") ?? "" }
func identifier(_ node: AXUIElement) -> String { text(node, "AXIdentifier") ?? "" }

/// The name a screen reader gives the element, not its value.
func label(_ node: AXUIElement) -> String? {
    text(node, "AXTitle") ?? text(node, "AXDescription")
        ?? element(node, "AXTitleUIElement").flatMap { text($0, "AXValue") ?? text($0, "AXTitle") }
}

/// The texts in an element, in order.
/// The summary is the accessible name of the disclosure triangle.
func hasFileSummary(_ root: AXUIElement, _ expected: String) -> Bool {
    descendants(root).contains { node in
        ["AXDescription", "AXTitle", "AXValue"].contains { key in
            text(node, key)?.contains(expected) == true
        }
    }
}

func texts(_ node: AXUIElement) -> [String] {
    descendants(node, limit: 400).filter { ["AXStaticText", "AXTextArea"].contains(role($0)) }.compactMap { text($0, "AXValue") }
}

func rows(_ table: AXUIElement) -> [AXUIElement] { elements(table, "AXRows") }
func selected(_ table: AXUIElement) -> [AXUIElement] { elements(table, "AXSelectedRows") }

func bounds(_ node: AXUIElement) -> CGRect? {
    guard let position = attribute(node, "AXPosition"), let size = attribute(node, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID() else { return nil }
    var frame = CGRect.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &frame.origin),
          AXValueGetValue(size as! AXValue, .cgSize, &frame.size),
          frame.width > 0, frame.height > 0 else { return nil }
    return frame
}

func describe(_ node: AXUIElement?) -> [String: Any] {
    guard let node else { return ["role": "none"] }
    var entry: [String: Any] = ["role": role(node), "identifier": identifier(node)]
    entry["name"] = label(node)
    if ["AXTable", "AXOutline"].contains(role(node)) {
        entry["selected"] = selected(node).map(texts)
    } else {
        entry["value"] = text(node, "AXValue").map { String($0.prefix(160)) }
    }
    return entry
}

// MARK: The run

let environment = ProcessInfo.processInfo.environment
try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
            "Run this only on a disposable hosted runner")
try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(),
            "Accessibility, input or screen capture permission is unavailable")
try require(CommandLine.arguments.count == 3, "Pass ArcForge.app and an output directory")

let bundle = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let display = CGDisplayBounds(CGMainDisplayID())
let filterWindow = "ArcForgeFilter", settingsWindow = "ArcForgeSettings"
let presetWindow = "ArcForgePreset", activityWindow = "ArcForgeActivity"

var application = Process()
var arcforge = AXUIElementCreateSystemWide()
var look = "light"
var part = "start"
var steps: [[String: Any]] = []
var unnamed: [String: [String]] = [:]
var failures: [String] = []
var report: [String: Any] = [
    "source_commit": environment["SOURCE"] ?? environment["GITHUB_SHA"] ?? "unknown",
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "display_points": [display.width, display.height],
    "backing_scale": NSScreen.main?.backingScaleFactor ?? 1,
    "input": "Quartz keyboard events. AXPress only where a step says so.",
]

/// The files of this appearance, and the settings of ArcForge.
/// A short path, because some windows show it.
var files: URL { FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Field Work \(look)", isDirectory: true) }
var settings: URL { output.appendingPathComponent("settings-\(look)", isDirectory: true) }
var archive: URL { files.appendingPathComponent("Field notes.zip") }

/// Run one part, and go on with the next one when it fails.
func stage(_ name: String, _ body: () throws -> Void) {
    part = name
    do { try body() } catch {
        failures.append("\(look), \(name): \(error)")
        steps.append(["appearance": look, "part": name, "error": String(describing: error), "focus": describe(focused()),
                      "sheets": sheets().map { ["texts": texts($0), "buttons": buttons($0)] }])
        _ = shoot("failure-\(failures.count)", area: display)
        for _ in 0..<4 where !sheets().isEmpty || openWindow() != nil { try? press(Key.escape) }
    }
}

// MARK: Keyboard

enum Key {
    static let tab: CGKeyCode = 48, space: CGKeyCode = 49, enter: CGKeyCode = 36, escape: CGKeyCode = 53
    static let up: CGKeyCode = 126, down: CGKeyCode = 125, left: CGKeyCode = 123, right: CGKeyCode = 124
    static let delete: CGKeyCode = 51, comma: CGKeyCode = 43, zero: CGKeyCode = 29, f2: CGKeyCode = 120
    static let a: CGKeyCode = 0, g: CGKeyCode = 5, q: CGKeyCode = 12, v: CGKeyCode = 9, w: CGKeyCode = 13
}

let modifiers: [(CGEventFlags, CGKeyCode)] = [(.maskControl, 59), (.maskAlternate, 58), (.maskShift, 56), (.maskCommand, 55)]

func foreground() -> Bool {
    application.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
}

/// Press a key with its modifiers as key events of their own, as a keyboard
/// sends them.
func press(_ code: CGKeyCode, _ flags: CGEventFlags = [], text: String? = nil) throws {
    try require(foreground(), "ArcForge is not the active application")
    let source = CGEventSource(stateID: .hidSystemState)
    func post(_ code: CGKeyCode, down: Bool, _ state: CGEventFlags, modifier: Bool = false) {
        guard let event = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: down) else { return }
        if modifier { event.type = .flagsChanged }
        event.flags = state
        if let text, !modifier {
            let units = Array(text.utf16)
            event.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
        }
        event.post(tap: .cghidEventTap)
        pause(0.025)
    }
    let held = modifiers.filter { flags.contains($0.0) }
    var state: CGEventFlags = []
    for (flag, key) in held {
        state.insert(flag)
        post(key, down: true, state, modifier: true)
    }
    post(code, down: true, flags)
    post(code, down: false, flags)
    for (flag, key) in held.reversed() {
        state.remove(flag)
        post(key, down: false, state, modifier: true)
    }
    pause(text == nil ? 0.2 : 0.05)
}

func type(_ value: String) throws {
    for character in value { try press(0, text: String(character)) }
}

// MARK: Windows

func focused() -> AXUIElement? { element(arcforge, "AXFocusedUIElement") }

func formWindow(_ name: String) -> AXUIElement? {
    elements(arcforge, "AXWindows").first { identifier($0) == name }
}

func openWindow() -> AXUIElement? {
    [filterWindow, settingsWindow, presetWindow, activityWindow].lazy.compactMap(formWindow).first
}

func archiveWindow() -> AXUIElement? {
    elements(arcforge, "AXWindows").first {
        text($0, "AXSubrole") == "AXStandardWindow" && !identifier($0).hasPrefix("ArcForge")
    }
}

func sheets() -> [AXUIElement] {
    archiveWindow().map { elements($0).filter { role($0) == "AXSheet" } } ?? []
}

func buttons(_ root: AXUIElement) -> [String] {
    descendants(root, limit: 1500).filter { role($0) == "AXButton" }.compactMap(label)
}

func node(_ name: String, in window: String) -> AXUIElement? {
    formWindow(window).flatMap { descendants($0).first { identifier($0) == name } }
}

/// Record the keys of a step and what has the focus after it.
func record(_ name: String, keys: String, _ detail: [String: Any] = [:]) {
    var entry: [String: Any] = ["appearance": look, "part": part, "step": name, "keys": keys]
    entry["focus"] = describe(focused())
    entry["focused_window"] = element(arcforge, "AXFocusedWindow").map { text($0, "AXTitle") ?? "" }
    entry.merge(detail) { _, new in new }
    steps.append(entry)
}

func shoot(_ name: String, arguments: [String]) -> Bool {
    let file = output.appendingPathComponent("\(name)-\(look).png")
    return run("/usr/sbin/screencapture", ["-x", "-t", "png"] + arguments + [file.path]).status == 0
}

func shoot(_ name: String, area: CGRect) -> Bool {
    let area = area.integral.intersection(display)
    return shoot(name, arguments: ["-R" + [area.minX, area.minY, area.width, area.height].map { String(Int($0)) }.joined(separator: ",")])
}

/// A window of settings alone, with its title bar and without its shadow.
func shoot(_ name: String, window title: String) throws {
    pause(0.8)
    let window = try awaitState("\(name): \(title) is not open") { formWindow(title) }
    let frame = try awaitState("\(name): the window has no frame") { bounds(window) }
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    let number = list.first { entry in
        guard entry[kCGWindowOwnerPID as String] as? Int32 == application.processIdentifier,
              let found = entry[kCGWindowBounds as String] as? [String: CGFloat] else { return false }
        return abs(found["X"]! - frame.minX) < 2 && abs(found["Y"]! - frame.minY) < 2
            && abs(found["Width"]! - frame.width) < 2 && abs(found["Height"]! - frame.height) < 2
    }?[kCGWindowNumber as String] as? Int
    guard let number else { throw Failure("\(name): the window server has no window at \(frame)") }
    try require(shoot(name, arguments: ["-o", "-l\(number)"]), "\(name): the capture failed")
    record("captured \(name)-\(look).png", keys: "", ["window_points": [frame.width, frame.height]])
    let standard: Set<String> = ["AXCloseButton", "AXMinimizeButton", "AXZoomButton", "AXFullScreenButton",
                                 "AXIncrementPage", "AXDecrementPage", "AXIncrementArrow", "AXDecrementArrow"]
    let controls: Set<String> = ["AXButton", "AXCheckBox", "AXPopUpButton", "AXRadioButton", "AXTextField", "AXTable", "AXOutline"]
    unnamed["\(name)-\(look)"] = descendants(window)
        .filter { controls.contains(role($0)) && !standard.contains(text($0, "AXSubrole") ?? "") && label($0) == nil }
        .map { "\(role($0)) \(identifier($0))" }
}

/// The part of the desktop with the archive window and its sheet.
func shootArchive(_ name: String) throws {
    pause(0.8)
    let window = try awaitState("\(name): no archive window") { archiveWindow().flatMap(bounds) }
    let area = sheets().compactMap(bounds).reduce(window) { $0.union($1) }
    try require(shoot(name, area: area), "\(name): the capture failed")
    record("captured \(name)-\(look).png", keys: "", [
        "window_points": [window.width, window.height],
        "title": archiveWindow().flatMap { text($0, "AXTitle") } ?? "",
        "sheets": sheets().map { ["texts": texts($0), "buttons": buttons($0)] },
    ])
}

/// Press Tab until the control with this identifier has the keyboard.
func reach(_ name: String, in window: String) throws {
    for _ in 0..<60 {
        if let focus = focused(), identifier(focus) == name { return }
        try press(Key.tab)
    }
    throw Failure("Tab did not reach \(name) in \(window)")
}

func highlighted(_ items: [AXUIElement]) -> AXUIElement? { items.first { text($0, "AXSelected") == "1" } }

/// Move the highlight of an open menu to an item.
func highlight(_ title: String, in menu: AXUIElement) throws {
    let titles = elements(menu).map { text($0, "AXTitle") ?? "" }
    guard let wanted = titles.firstIndex(of: title) else { throw Failure("\(title) is not in \(titles)") }
    for _ in 0..<60 {
        let now = highlighted(elements(menu)).flatMap { text($0, "AXTitle") }.flatMap(titles.firstIndex)
        if now == wanted { return }
        try press((now ?? -1) < wanted ? Key.down : Key.up)
    }
    throw Failure("The arrow keys did not reach \(title)")
}

/// Choose an option of a pop-up button.
func choose(_ name: String, _ option: String, in window: String) throws {
    try reach(name, in: window)
    try press(Key.space)
    let menu = try awaitState("\(name) did not open") {
        node(name, in: window).flatMap { elements($0).first { role($0) == "AXMenu" } }.flatMap { elements($0).isEmpty ? nil : $0 }
    }
    pause(0.3)
    try highlight(option, in: menu)
    try press(Key.enter)
    try awaitState("\(name) does not show \(option)") { node(name, in: window).flatMap { text($0, "AXValue") } == option ? true : nil }
    record("chose \(option)", keys: "Tab, Space, the arrow keys, Return")
}

/// Move the selection of a table until a row has the text.
func select(_ wanted: String, in window: String, table: String) throws {
    try reach(table, in: window)
    func found(_ row: AXUIElement) -> Bool { texts(row).joined(separator: " ").contains(wanted) }
    let all = try awaitState("\(table) is absent") { node(table, in: window).map(rows) }
    guard let index = all.firstIndex(where: found) else { throw Failure("No row of \(table) has \(wanted)") }
    for _ in 0..<60 {
        let now = node(table, in: window).flatMap { selected($0).first }
        if let now, found(now) { return record("selected \(wanted)", keys: "the arrow keys") }
        let at = now.flatMap { now in all.firstIndex { CFEqual($0, now) } } ?? -1
        try press(at < index ? Key.down : Key.up)
    }
    throw Failure("The arrow keys did not select \(wanted) in \(table)")
}

func close(_ window: String) throws {
    try press(Key.w, .maskCommand)
    try awaitState("Command-W did not close \(window)") { formWindow(window) == nil ? true : nil }
    pause(0.4)
}

// MARK: Starting and stopping

func start() throws {
    application = Process()
    application.executableURL = bundle.appendingPathComponent("Contents/MacOS/arcforge")
    application.arguments = [archive.path]
    application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": settings.path]) { _, new in new }
    application.standardOutput = FileHandle(forWritingAtPath: "/dev/null")
    try application.run()
    arcforge = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(arcforge, 2)
    try awaitState("ArcForge did not show \(archive.lastPathComponent)", timeout: 60) {
        archiveWindow().flatMap { text($0, "AXTitle") }?.contains(archive.lastPathComponent) == true ? true : nil
    }
    NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    try awaitState("ArcForge did not become active") { foreground() ? true : nil }
    pause(1.5)
}

func quit() {
    guard application.isRunning else { return }
    for _ in 0..<3 where !sheets().isEmpty { try? press(Key.escape) }
    try? press(Key.q, .maskCommand)
    if (try? awaitState("quit", timeout: 10) { application.isRunning ? nil : true }) == nil { application.terminate() }
    application.waitUntilExit()
}

func setDark(_ dark: Bool) throws {
    let result = run("/usr/bin/osascript", ["-e", "tell application \"System Events\" to tell appearance preferences to set dark mode to \(dark)"])
    try require(result.status == 0, "The system appearance did not change: \(result.output)")
    look = dark ? "dark" : "light"
    pause(2)
}

// MARK: The files

let program = "Copy to server"

func saved(_ name: String, _ value: [String: Any]) -> [String: Any] {
    let digest = SHA256.hash(data: Data(name.utf8)).map { String(format: "%02x", $0) }.joined()
    return ["id": String(digest.prefix(32)), "name": name, "value": value]
}

func prepare() throws {
    let manager = FileManager.default
    for folder in ["Shelf", "Inbox", "Done", "Reports", "Tools"] {
        try manager.createDirectory(at: files.appendingPathComponent(folder), withIntermediateDirectories: true)
    }
    try manager.createDirectory(at: settings, withIntermediateDirectories: true)
    func write(_ text: String, _ path: String) throws {
        try Data(text.utf8).write(to: files.appendingPathComponent(path))
    }
    try write(String(repeating: "All notes are in.\n", count: 30), "Reports/Summary.txt")
    // The extraction skips this file, so the archive has to stay.
    try write("An older plan.\n", "Inbox/Plan.txt")
    try write("""
    #!/bin/sh
    # Copies a new archive to the server, when its folder is connected.
    server="$(dirname "$0")/../Server"
    if [ ! -d "$server" ]; then
      echo "The server is not connected." >&2
      exit 1
    fi
    cp "$1" "$server/"

    """, "Tools/\(program)")
    try manager.setAttributes([.posixPermissions: 0o755], ofItemAtPath: files.appendingPathComponent("Tools/\(program)").path)
    let source = """
    import sys, zipfile
    with zipfile.ZipFile(sys.argv[1], "x") as archive:
        def add(name, data, month):
            entry = zipfile.ZipInfo(name, (2026, month, 15, 10, 30, 0))
            entry.compress_type = zipfile.ZIP_DEFLATED
            entry.external_attr = (0o40755 << 16 | 16) if name.endswith("/") else 0o100644 << 16
            archive.writestr(entry, data)
        noise = bytes((index * index * 7 + index // 3) % 251 for index in range(160000))
        add("Plan.txt", "Harbor, old town, forest.\\n", 1)
        for day in range(1, 5):
            add(f"Notes/Day {day}.txt", f"Field notes, day {day}.\\n" * 40 * day, 2)
            add(f"Photos/Day {day}/Harbor {day}.jpg", noise[day:][:9000 * day], 3)
            add(f"Photos/Day {day}/Harbor {day}.raw", noise[:40000 * day], 3)
        add("Photos/.DS_Store", bytes(6148), 3)
        add("Drafts/", b"", 4)
    """
    let made = run("/usr/bin/python3", ["-I", "-c", source, archive.path])
    try require(made.status == 0, "The archive was not made: \(made.output)")

    let folder = { (name: String) in files.appendingPathComponent(name).path }
    let glob = { (value: String) in ["test": "glob", "value": value] }
    let small = saved("Small parts", ["version": 1, "kind": "create", "format": "rar", "level": 5,
                                      "volume_size": 100_000_000, "recovery_record": 3])
    let document: [String: Any] = [
        "appearance": "system", "window": ["width": 1180, "height": 740],
        "filters": [
            saved("Photos without previews", [
                "version": 1, "include": ["path": glob("Photos/**")],
                "exclude": ["any": [["name": glob("*.jpg")], ["name": ["test": "is", "value": ".DS_Store"]]]],
            ]),
            saved("Large files of this year", [
                "version": 1,
                "include": ["all": [["size": ["test": "larger_than", "value": 50000]],
                                    ["modified": ["test": "since", "value": "2026-01-01"]]]],
            ]),
        ],
        "presets": [
            saved("Notes for the Server", [
                "version": 1, "kind": "create", "format": "7z",
                "destination": ["place": "folder", "folder": folder("Shelf")],
                "filter": ["version": 1, "include": "everything", "exclude": ["name": glob("*.log")]],
                "after": ["version": 1, "programs": [["program": folder("Tools/\(program)"), "arguments": ["{archive}"]]],
                          "sources": ["action": "move", "folder": folder("Done")]],
            ]),
            small,
            saved("Unpack and file away", [
                "version": 1, "kind": "extract", "destination": ["place": "folder", "folder": folder("Inbox")],
                "placement": "existing_folder", "existing_files": "skip", "preserve_metadata": true,
                "after": ["version": 1, "sources": ["action": "move", "folder": folder("Done")]],
            ]),
        ],
        "default_presets": ["create": small["id"]!],
    ]
    try JSONSerialization.data(withJSONObject: document).write(to: settings.appendingPathComponent("settings.json"))
}

// MARK: Menus

func headings() -> [AXUIElement] { element(arcforge, "AXMenuBar").map { elements($0) } ?? [] }

func openMenu(_ title: String) throws -> (menu: AXUIElement, how: String) {
    var how = "Control-F2, Right, Down"
    try press(Key.f2, [.maskControl, .maskSecondaryFn])
    if (try? awaitState("menu bar", timeout: 2) { highlighted(headings()) }) != nil {
        for _ in 0..<12 where highlighted(headings()).flatMap({ text($0, "AXTitle") }) != title { try press(Key.right) }
        try press(Key.down)
    } else {
        how = "AXPress, as Control-F2 does nothing on this runner"
        guard let heading = headings().first(where: { text($0, "AXTitle") == title }) else { throw Failure("\(title) is not in the menu bar") }
        // The call returns only when the menu closes, or at its time limit.
        AXUIElementSetMessagingTimeout(heading, 0.5)
        AXUIElementPerformAction(heading, "AXPress" as CFString)
    }
    let menu = try awaitState("\(title) did not open") {
        headings().first { text($0, "AXTitle") == title }.flatMap { elements($0).first }.flatMap { bounds($0) == nil ? nil : $0 }
    }
    pause(0.5)
    return (menu, how)
}

/// Open a submenu of File or Archive, go to an item of it, take a picture and choose it.
func chooseFrom(_ title: String, _ item: String, picture: String) throws {
    let (file, how) = try openMenu(title.hasPrefix("Extract") ? "Archive" : "File")
    try highlight(title, in: file)
    try press(Key.right)
    let menu = try awaitState("\(title) did not open") {
        elements(file).first { text($0, "AXTitle") == title }.flatMap { elements($0).first }.flatMap { bounds($0) == nil ? nil : $0 }
    }
    let titles = elements(menu).map { text($0, "AXTitle") ?? "" }
    try require(titles.suffix(2) == ["", "Edit Presets…"], "No separator is before the last of \(titles)")
    try highlight(item, in: menu)
    pause(0.4)
    let area = [file, menu].compactMap(bounds).reduce(CGRect(x: 0, y: 0, width: 760, height: 420)) { $0.union($1) }
    try require(shoot(picture, area: CGRect(x: 0, y: 0, width: area.maxX + 40, height: area.maxY + 30)), "\(picture) was not captured")
    record("captured \(picture)-\(look).png", keys: how + ", the arrow keys",
           ["items": elements(menu).map { text($0, "AXTitle") ?? "-" }])
    try press(Key.enter)
}

/// Wait for a sheet of the archive window with this text, and answer the
/// sheets before it with Return.
func answer(until wanted: String) throws {
    var answered: [String] = []
    for _ in 0..<12 {
        let sheet = try awaitState("No sheet says \(wanted). Answered: \(answered)", timeout: 30) { sheets().first }
        pause(0.8)
        let said = texts(sheet).joined(separator: " ")
        if said.contains(wanted) || buttons(sheet).contains(wanted) { return }
        answered.append(said)
        record("answered a question", keys: "Return", ["texts": texts(sheet), "buttons": buttons(sheet)])
        try press(Key.enter)
        pause(0.8)
    }
    throw Failure("No sheet says \(wanted). Answered: \(answered)")
}

// MARK: The scenes

let value = "row.7", affected = "row.10"

func count(_ table: String) -> Int { node(table, in: filterWindow).map { rows($0).count } ?? 0 }
func typed() -> String { node(value, in: filterWindow).flatMap { text($0, "AXValue") } ?? "" }

func openFilter() throws {
    let (edit, how) = try openMenu("Edit")
    try highlight("Select by Filter…", in: edit)
    let frame = bounds(edit) ?? display
    try require(shoot("01-edit-menu", area: CGRect(x: 0, y: 0, width: max(560, frame.maxX + 40), height: frame.maxY + 30)), "01-edit-menu was not captured")
    record("opened Edit", keys: how + ", the arrow keys")
    try press(Key.enter)
    try awaitState("Select by Filter did not open") { formWindow(filterWindow) }
    pause(1)
}

/// The filter window, with its last button in view without scrolling.
func shootFilter(_ name: String) throws {
    try shoot(name, window: filterWindow)
    let window = try awaitState("\(name): no window") { formWindow(filterWindow).flatMap(bounds) }
    let last = try awaitState("\(name): no Delete button") { node("row.10.button.6", in: filterWindow).flatMap(bounds) }
    try require(window.contains(last), "\(name): Delete at \(last) is out of the window at \(window)")
}

func captureFilter() throws {
    try openFilter()
    try shootFilter("02-filter-new")

    // The list follows the text while the field has the keyboard, and the
    // answer moves neither the text nor the caret.
    try reach(value, in: filterWindow)
    let all = count(affected)
    var seen: [[String: Any]] = []
    func look(_ keys: String, _ wanted: String, _ lines: Int) throws {
        pause(1.2)
        seen.append(["keys": keys, "text": typed(), "lines": count(affected), "focus": focused().map(identifier) ?? ""])
        try require(typed() == wanted, "After \(keys) the field has \(typed())")
        try require(focused().map(identifier) == value, "The field lost the keyboard after \(keys)")
        try require(count(affected) == lines, "After \(keys) the list has \(count(affected)) lines")
    }
    try type("harbr")
    try look("harbr", "harbr", 0)
    try press(Key.left)
    try type("o")
    try look("Left, o", "harbor", 8)
    try type("x")
    try look("x", "harboxr", 0)
    try press(Key.delete)
    try look("Backspace", "harbor", 8)
    record("typed a value", keys: "letters", ["lines_before": all, "seen": seen])
    try shootFilter("03-filter-typed")

    try choose("row.1", "Photos without previews", in: filterWindow)
    pause(1)
    try shootFilter("04-filter-saved")
    try reach(value, in: filterWindow)
    try press(Key.a, .maskCommand)
    try type("Photos/Day 1/**")
    pause(1)
    try shootFilter("05-filter-changed")
    try reach("row.4.button.7", in: filterWindow)
    try press(Key.space)
    pause(1)
    record("took the change back", keys: "Space on Start Over", ["text": typed()])
    try choose("row.1", "New Filter", in: filterWindow)
    try reach(value, in: filterWindow)
    try press(Key.a, .maskCommand)
    try type("nothing like it")
    pause(1)
    try shootFilter("06-filter-takes-nothing")
    try choose("row.1", "Photos without previews", in: filterWindow)
    pause(1)
    try reach("row.10.button.4", in: filterWindow)
    try press(Key.space)
    try awaitState("Select did not close the window") { formWindow(filterWindow) == nil ? true : nil }
    pause(1)
    try shootArchive("07-filter-selected")
}

func captureSettings() throws {
    try press(Key.comma, .maskCommand)
    try awaitState("Command-Comma did not show Settings") { formWindow(settingsWindow) }
    pause(0.8)
    try select("Filters", in: settingsWindow, table: "pages")
    try select("Photos without previews", in: settingsWindow, table: "row.90")
    try shoot("08-settings-filters", window: settingsWindow)
    try select("Presets", in: settingsWindow, table: "pages")
    try select("Notes for the Server", in: settingsWindow, table: "row.100")
    try shoot("09-settings-presets", window: settingsWindow)
    try reach("row.100.button.2", in: settingsWindow)
    try press(Key.space)
    try awaitState("Edit… did not show the preset") { formWindow(presetWindow) }
    pause(1)
    try shoot("10-preset-general", window: presetWindow)
    for (page, name) in [("Format", "11-preset-format"), ("Files", "12-preset-files"), ("Afterward", "13-preset-programs-to-allow")] {
        try select(page, in: presetWindow, table: "pages")
        try shoot(name, window: presetWindow)
    }
    try reach("row.43", in: presetWindow)
    try press(Key.space)
    try awaitState("The programs are not allowed") { node("row.43", in: presetWindow) == nil ? true : nil }
    record("allowed the programs", keys: "Space")
    try select(program, in: presetWindow, table: "row.40")
    try shoot("14-preset-afterward", window: presetWindow)
    try close(presetWindow)
    try close(settingsWindow)
}

func captureExtraction() throws {
    try chooseFrom("Extract with Preset", "Unpack and file away", picture: "15-extract-with-preset")
    try answer(until: "Preset “Unpack and file away”")
    try shootArchive("16-extraction-form")
    try press(Key.enter)
    pause(0.8)
    try answer(until: "was kept")
    try shootArchive("17-archive-stays")
    for _ in 0..<3 where !sheets().isEmpty { try press(Key.enter) }
    let notes = files.appendingPathComponent("Inbox/Notes/Day 4.txt").path
    try require(FileManager.default.fileExists(atPath: notes), "The files were not extracted")
    try require((try? String(contentsOf: files.appendingPathComponent("Inbox/Plan.txt"), encoding: .utf8)) == "An older plan.\n",
                "A file that exists was replaced")
    try require(FileManager.default.fileExists(atPath: archive.path), "The archive moved")
}

func captureCreation() throws {
    try chooseFrom("New Archive with Preset", "Notes for the Server", picture: "18-new-archive-with-preset")
    var panel = try awaitState("New Archive did not ask for the files") { sheets().first }
    pause(1)
    record("asked for the files", keys: "Return", ["buttons": buttons(panel), "texts": texts(panel)])
    try shootArchive("19-choose-items")
    let assistant = panel
    try pressButton("Add Files…")
    panel = try awaitState("Add Files… did not show the panel") { elements(assistant).first { role($0) == "AXSheet" } }
    pause(1)
    try press(Key.g, [.maskCommand, .maskShift])
    pause(1)
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(files.appendingPathComponent("Reports/Summary.txt").path, forType: .string)
    try press(Key.v, .maskCommand)
    pause(1)
    try press(Key.enter)
    pause(1)
    try press(Key.enter)
    pause(1.5)
    _ = try awaitState("New Archive did not take the file") {
        hasFileSummary(assistant, "1 file, ") ? true : nil
    }
    record("chose the files", keys: "Command-Shift-G, the path, Return, Return", ["texts": texts(assistant), "buttons": buttons(assistant)])
    try shootArchive("20-new-archive-files")
    try press(Key.enter, .maskCommand)
    try answer(until: "Try Again")
    try shootArchive("21-action-failed")
    let summary = files.appendingPathComponent("Reports/Summary.txt").path
    try require(FileManager.default.fileExists(atPath: summary), "The source moved after the program failed")

    try FileManager.default.createDirectory(at: files.appendingPathComponent("Server"), withIntermediateDirectories: false)
    try pressButton("Try Again")
    let moved = files.appendingPathComponent("Done/Summary.txt").path
    try awaitState("Try Again did not move the source", timeout: 30) { FileManager.default.fileExists(atPath: moved) ? true : nil }
    pause(1.5)
    try shootArchive("22-actions-done")
    let server = (try? FileManager.default.contentsOfDirectory(atPath: files.appendingPathComponent("Server").path)) ?? []
    record("tried again", keys: "Tab, Space", ["server": server, "shelf": (try? FileManager.default.contentsOfDirectory(atPath: files.appendingPathComponent("Shelf").path)) ?? []])
    try require(server.count == 1, "The program did not copy the archive: \(server)")
}

/// Go to a button of the sheet with Tab and press it with Space.
func pressButton(_ title: String) throws {
    for _ in 0..<20 {
        if focused().map(role) == "AXButton", focused().flatMap(label) == title { return try press(Key.space) }
        try press(Key.tab)
    }
    throw Failure("Tab did not reach \(title)")
}

/// Move down the log until the report below it starts with this text.
func selectReport(_ wanted: String) throws {
    try reach("row.1", in: activityWindow)
    for _ in 0..<12 { try press(Key.up) }
    for _ in 0..<12 {
        pause(0.4)
        let shown = formWindow(activityWindow).map(texts) ?? []
        if shown.contains(where: { $0.hasPrefix(wanted) }) { return record("selected \(wanted)", keys: "Up, Down") }
        try press(Key.down)
    }
    throw Failure("No report starts with \(wanted)")
}

func captureActivity() throws {
    try press(Key.zero, [.maskCommand, .maskAlternate])
    try awaitState("Option-Command-0 did not show Activity") { formWindow(activityWindow) }
    pause(1)
    let lines = node("row.1", in: activityWindow).map { rows($0).map(texts) } ?? []
    record("opened Activity", keys: "Option-Command-0", ["lines": lines])
    try selectReport("Afterward · Completed")
    try shoot("23-activity-afterward", window: activityWindow)
    try selectReport("Afterward · Failed")
    try shoot("24-activity-afterward-failed", window: activityWindow)
    try close(activityWindow)
}

// MARK: -

try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
// An application reads this setting when it starts: Tab reaches each control.
run("/usr/bin/defaults", ["write", "-g", "AppleKeyboardUIMode", "-int", "2"])
for dark in [false, true] {
    stage("system appearance") { try setDark(dark) }
    stage("files") { try prepare() }
    stage("start") { try start() }
    stage("Select by Filter") { try captureFilter() }
    stage("Settings") { try captureSettings() }
    stage("extraction") { try captureExtraction() }
    stage("creation") { try captureCreation() }
    stage("Activity") { try captureActivity() }
    quit()
    report["steps"] = steps
    report["unnamed_controls"] = unnamed
    report["failures"] = failures
    let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
    try bytes.write(to: output.appendingPathComponent("report.json"))
}
for failure in failures { print("FAILED \(failure)") }
exit(failures.isEmpty ? 0 : 1)
