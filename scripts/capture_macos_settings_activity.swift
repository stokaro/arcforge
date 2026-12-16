// Capture Settings, Activity and the menus of the packaged macOS
// application in light and dark, driven by the keyboard.
//
// The activity log is made by real operations: an extraction, two tests and
// a test that Command-Period stops. After each step the report has the
// element with the keyboard focus. Accessibility only observes, except where
// the report says that it pressed something. A last part turns Keyboard
// navigation on, walks each page with Tab, makes ArcForge the default
// application of two formats, which it reads back from NSWorkspace, and
// moves an archive with the toolbar's Move menu to a folder added in
// Settings > Places.
//
// With "free-edition" it captures what the free edition has instead (#784):
// its menus, toolbar, Settings, New Archive window and About panel, and a RAR
// archive, which it only reads. It starts with settings of the full edition
// and checks that they are still in the file at the end.
//
// With "unpacker" it captures ArcForge Unpacker Free (#643): the empty
// window, a ZIP and a TAR.GZ archive, the menus, Settings, a preview, an
// extraction and About, and the refusal of a RAR and of an encrypted ZIP.
// Launch Services starts it, as Finder does, because the App Sandbox does
// not let it read a path from its command line.
//
// Usage: capture_macos_settings_activity ARCFORGE_APP OUTPUT_DIRECTORY [free-edition|unpacker]
// Run it only on a disposable hosted runner: it drives the real desktop and
// changes its appearance, keyboard settings and default applications.
// Set ARCFORGE_CAPTURE_RUNNING_ACTIVITY to the ZIP from check_running_activity.py
// for a separate run which uses Stop on the selected test.
// Set ARCFORGE_CAPTURE_FUTURE_SETTINGS=1 to capture only the newer-schema notice.

import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers
import Vision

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

/// The name a screen reader gives the element, not its value.
func label(_ node: AXUIElement) -> String? {
    text(node, "AXTitle") ?? text(node, "AXDescription")
        ?? element(node, "AXTitleUIElement").flatMap { text($0, "AXValue") ?? text($0, "AXTitle") }
}

/// The texts of a list row, column by column.
func cells(_ row: AXUIElement) -> [String] {
    descendants(row, limit: 60).filter { role($0) == "AXStaticText" }.compactMap { text($0, "AXValue") }
}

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
    var entry: [String: Any] = ["role": role(node)]
    entry["subrole"] = text(node, "AXSubrole")
    entry["identifier"] = text(node, "AXIdentifier")
    entry["name"] = label(node)
    if ["AXTable", "AXOutline"].contains(role(node)) {
        entry["selected"] = selected(node).map(cells)
    } else if role(node) == "AXRow" {
        entry["texts"] = cells(node)
    } else {
        entry["value"] = text(node, "AXValue").map { String($0.prefix(160)) }
    }
    return entry
}

func selected(_ table: AXUIElement) -> [AXUIElement] { elements(table, "AXSelectedRows") }

// MARK: The run

let environment = ProcessInfo.processInfo.environment
try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
            "Run this only on a disposable hosted runner")
try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(),
            "Accessibility, input or screen capture permission is unavailable")
let freeEdition = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "free-edition"
let unpacker = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "unpacker"
try require(freeEdition || unpacker || CommandLine.arguments.count == 3, "Pass ArcForge.app and an output directory")

let bundle = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let home = output.appendingPathComponent("settings", isDirectory: true)
let fixtures = output.appendingPathComponent("archives", isDirectory: true)
let log = home.appendingPathComponent("activity.jsonl")
let photos = fixtures.appendingPathComponent("Trip Photos.zip")
let damaged = fixtures.appendingPathComponent("Damaged Backup.zip")
let large = fixtures.appendingPathComponent("Disk Images.zip")
let display = CGDisplayBounds(CGMainDisplayID())

var application = Process()
/// ArcForge Unpacker Free, which Launch Services starts.
var launched: NSRunningApplication?
var arcforge = AXUIElementCreateSystemWide()
var look = "light"
var part = "start"
var steps: [[String: Any]] = []
var audits: [String: Any] = [:]
var failures: [String] = []
var report: [String: Any] = [
    "source_commit": environment["SOURCE"] ?? environment["GITHUB_SHA"] ?? "unknown",
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "display_points": [display.width, display.height],
    "backing_scale": NSScreen.main?.backingScaleFactor ?? 1,
    "input": "Quartz keyboard events. AXPress only where a step says so.",
]

/// Run one part, and go on with the next one when it fails.
func stage(_ name: String, _ body: () throws -> Void) {
    part = name
    do { try body() } catch {
        failures.append("\(look), \(name): \(error)")
        steps.append(["appearance": look, "part": name, "error": String(describing: error), "focus": describe(focused())])
        _ = shoot("failure-\(failures.count)", area: display)
    }
}

// MARK: Keyboard

enum Key {
    static let tab: CGKeyCode = 48, space: CGKeyCode = 49, enter: CGKeyCode = 36, escape: CGKeyCode = 53
    static let up: CGKeyCode = 126, down: CGKeyCode = 125, left: CGKeyCode = 123, right: CGKeyCode = 124
    static let comma: CGKeyCode = 43, period: CGKeyCode = 47, zero: CGKeyCode = 29, f2: CGKeyCode = 120
    static let f: CGKeyCode = 3, g: CGKeyCode = 5, q: CGKeyCode = 12, r: CGKeyCode = 15, t: CGKeyCode = 17
    static let v: CGKeyCode = 9, w: CGKeyCode = 13
}

let modifiers: [(CGEventFlags, CGKeyCode)] = [(.maskControl, 59), (.maskAlternate, 58), (.maskShift, 56), (.maskCommand, 55)]

func processIdentifier() -> pid_t { launched?.processIdentifier ?? application.processIdentifier }
func running() -> Bool { launched.map { !$0.isTerminated } ?? application.isRunning }

func foreground() -> Bool {
    running() && NSWorkspace.shared.frontmostApplication?.processIdentifier == processIdentifier()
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
    pause(0.2)
}

func type(_ value: String) throws {
    for character in value { try press(0, text: String(character)) }
}

// MARK: Windows

func focused() -> AXUIElement? { element(arcforge, "AXFocusedUIElement") }
func focusedWindow() -> AXUIElement? { element(arcforge, "AXFocusedWindow") }

/// Settings is "ArcForgeSettings" and Activity is "ArcForgeActivity".
func formWindow(_ identifier: String) -> AXUIElement? {
    elements(arcforge, "AXWindows").first { text($0, "AXIdentifier") == identifier }
}

func archiveWindow() -> AXUIElement? {
    elements(arcforge, "AXWindows").first {
        text($0, "AXSubrole") == "AXStandardWindow" && text($0, "AXIdentifier")?.hasPrefix("ArcForge") != true
    }
}

func sheets(_ window: AXUIElement?) -> [AXUIElement] {
    window.map { elements($0).filter { role($0) == "AXSheet" } } ?? []
}

func buttons(_ root: AXUIElement) -> [String] {
    descendants(root, limit: 1500).filter { role($0) == "AXButton" }.compactMap(label)
}

func node(_ identifier: String, in window: AXUIElement) -> AXUIElement? {
    descendants(window).first { text($0, "AXIdentifier") == identifier }
}

/// Record the keys of a step and what has the focus after it.
@discardableResult
func record(_ name: String, keys: String, _ detail: [String: Any] = [:]) -> [String: Any] {
    var entry: [String: Any] = ["appearance": look, "part": part, "step": name, "keys": keys]
    entry["focus"] = describe(focused())
    entry["focused_window"] = focusedWindow().map { text($0, "AXTitle") ?? "" }
    entry.merge(detail) { _, new in new }
    steps.append(entry)
    return entry
}

func shoot(_ name: String, arguments: [String]) -> Bool {
    let file = output.appendingPathComponent("\(name)-\(look).png")
    return run("/usr/sbin/screencapture", ["-x", "-t", "png"] + arguments + [file.path]).status == 0
}

func shoot(_ name: String, area: CGRect) -> Bool {
    let area = area.integral.intersection(display)
    return shoot(name, arguments: ["-R" + [area.minX, area.minY, area.width, area.height].map { String(Int($0)) }.joined(separator: ",")])
}

/// The window alone, with its own title bar and without its shadow.
func shoot(_ name: String, window: AXUIElement) throws {
    pause(0.7)
    let frame = try awaitState("\(name): the window has no frame") { bounds(window) }
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    let number = list.first { entry in
        guard entry[kCGWindowOwnerPID as String] as? Int32 == processIdentifier(),
              let found = entry[kCGWindowBounds as String] as? [String: CGFloat] else { return false }
        return abs(found["X"]! - frame.minX) < 2 && abs(found["Y"]! - frame.minY) < 2
            && abs(found["Width"]! - frame.width) < 2 && abs(found["Height"]! - frame.height) < 2
    }?[kCGWindowNumber as String] as? Int
    guard let number else { throw Failure("\(name): the window server has no window at \(frame)") }
    try require(shoot(name, arguments: ["-o", "-l\(number)"]), "\(name): the capture failed")
    record("captured \(name)-\(look).png", keys: "", ["window_points": [frame.width, frame.height]])
}

func verifyNewerSettingsNotice(_ notice: String, in name: String, window: AXUIElement) throws {
    try shoot(name, window: window)
    if texts(window).contains(notice) {
        record("verified \(name)", keys: "", ["notice_observed_by": "Accessibility"])
        return
    }

    // The workspace can paint the notice before its equivalent static text
    // has reached the accessibility tree. Verify the captured pixels directly.
    let file = output.appendingPathComponent("\(name)-\(look).png")
    guard let source = CGImageSourceCreateWithURL(file as CFURL, nil),
          let screenshot = CGImageSourceCreateImageAtIndex(source, 0, nil)
    else { throw Failure("Could not read the capture for \(name)") }
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.minimumTextHeight = 0.005
    try VNImageRequestHandler(cgImage: screenshot, options: [:]).perform([request])
    let lines = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }
    let text = lines.joined(separator: " ").split(whereSeparator: \.isWhitespace).joined(separator: " ")
    try require(text.contains(notice), "The capture for \(name) did not show the notice")
    record("verified \(name)", keys: "", ["notice_observed_by": "Vision"])
}

/// The controls of a window and those without an accessible name.
func audit(_ window: AXUIElement) -> [String: Any] {
    let controls: Set<String> = ["AXButton", "AXCheckBox", "AXPopUpButton", "AXRadioButton", "AXRadioGroup", "AXMenuButton",
                                 "AXTextField", "AXTextArea", "AXTable", "AXOutline", "AXSegmentedControl"]
    // The window's own buttons, and the parts of a scroll bar.
    let standard: Set<String> = ["AXCloseButton", "AXMinimizeButton", "AXZoomButton", "AXFullScreenButton",
                                 "AXIncrementPage", "AXDecrementPage", "AXIncrementArrow", "AXDecrementArrow"]
    let found = descendants(window).filter { controls.contains(role($0)) && !standard.contains(text($0, "AXSubrole") ?? "") }
    func line(_ node: AXUIElement) -> String {
        "\(role(node)) \(text(node, "AXIdentifier") ?? "-"): \(label(node) ?? "")"
    }
    return ["controls": found.map(line), "unnamed": found.filter { label($0) == nil }.map(line)]
}

// MARK: Starting and stopping

func start(_ archive: URL, from source: URL = bundle, overriding overrides: [String: String] = [:]) throws {
    application = Process()
    application.executableURL = source.appendingPathComponent("Contents/MacOS/arcforge")
    application.arguments = [archive.path]
    application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { _, new in new }
        .merging(overrides) { _, new in new }
    application.standardOutput = FileHandle(forWritingAtPath: "/dev/null")
    try application.run()
    arcforge = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(arcforge, 2)
    // A directly launched process can show an inactive Untitled window
    // before its first draw. Activate the window before waiting for the
    // archive title, and still require the exact document to appear.
    _ = try awaitState("ArcForge did not create its window", timeout: 60) { archiveWindow() }
    NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    _ = try awaitState("ArcForge did not show \(archive.lastPathComponent)", timeout: 60) {
        archiveWindow().flatMap { text($0, "AXTitle") }?.contains(archive.lastPathComponent)
    }
    _ = try awaitState("ArcForge did not become active") { foreground() ? true : nil }
    pause(1)
}

func quit() {
    guard running() else { return }
    for _ in 0..<3 where !sheets(archiveWindow()).isEmpty { try? press(Key.escape) }
    try? press(Key.q, .maskCommand)
    if (try? awaitState("quit", timeout: 10) { running() ? nil : true }) == nil {
        if let launched { launched.forceTerminate() } else { application.terminate() }
    }
    if launched == nil {
        application.waitUntilExit()
    } else {
        _ = try? awaitState("the end of the application", timeout: 10) { running() ? nil : true }
    }
}

func defaults(_ arguments: String...) { run("/usr/bin/defaults", arguments) }

func setDark(_ dark: Bool) throws {
    let result = run("/usr/bin/osascript", ["-e", "tell application \"System Events\" to tell appearance preferences to set dark mode to \(dark)"])
    try require(result.status == 0, "The system appearance did not change: \(result.output)")
    look = dark ? "dark" : "light"
    pause(2)
}

// MARK: The activity log

func makeArchives() throws {
    let source = """
    import sys, zipfile
    from pathlib import Path
    def archive(name, entries, kind=zipfile.ZIP_DEFLATED):
        with zipfile.ZipFile(Path(sys.argv[1]) / name, "x", kind) as file:
            for entry, size in entries:
                info = zipfile.ZipInfo(entry, (2026, 3, 14, 9, 26, 0))
                info.compress_type = kind
                info.external_attr = 0o100644 << 16
                with file.open(info, "w", force_zip64=True) as member:
                    line = (entry + "\\n").encode()
                    block = (line * (1024 * 1024 // len(line) + 1))[:1024 * 1024]
                    while size > 0:
                        member.write(block[:size])
                        size -= len(block)
    archive("Trip Photos.zip", [("Lisbon/Alfama at dusk.txt", 4200), ("Lisbon/Tram 28.txt", 3100),
                                ("Porto/Ribeira.txt", 5200), ("Captions.txt", 900)])
    archive("Damaged Backup.zip", [("Letters/January.txt", 2400), ("Letters/February.txt", 2600),
                                   ("Accounts.txt", 1800)], zipfile.ZIP_STORED)
    path = Path(sys.argv[1]) / "Damaged Backup.zip"
    data = bytearray(path.read_bytes())
    data[data.index(b"Letters/January.txt\\nLetters/January.txt") + 300] ^= 0xFF
    path.write_bytes(data)
    if len(sys.argv) > 2:
        archive("Disk Images.zip", [(f"Disk {number}.img", 1 << 30) for number in range(1, 9)])
    """
    try FileManager.default.createDirectory(at: fixtures, withIntermediateDirectories: true)
    let result = run("/usr/bin/python3", ["-I", "-c", source, fixtures.path] + (freeEdition ? [] : ["with the large one"]))
    try require(result.status == 0, "The archives were not made: \(result.output)")
}

func operations() -> Int {
    ((try? String(contentsOf: log, encoding: .utf8)) ?? "").split(separator: "\n").count
}

/// Wait until the log has another operation. Answer the sheets on the way
/// with Return, their default button.
func finish(_ operation: String, from count: Int, answering: Bool) throws {
    let deadline = Date().addingTimeInterval(60)
    while operations() == count {
        try require(Date() < deadline, "\(operation) did not end")
        if answering, !sheets(archiveWindow()).isEmpty { try press(Key.enter) }
        pause(0.5)
    }
    for _ in 0..<5 {
        pause(0.7)
        if sheets(archiveWindow()).isEmpty { return }
        try press(Key.enter)
    }
    throw Failure("The report of \(operation) stayed open")
}

func makeLog() throws {
    try start(photos)
    var count = operations()
    let destination = output.appendingPathComponent("extracted", isDirectory: true)
    try FileManager.default.createDirectory(at: destination, withIntermediateDirectories: true)
    try press(Key.r, .maskCommand)
    _ = try awaitState("Extract All did not ask for a folder") { sheets(archiveWindow()).first }
    pause(0.5)
    try press(Key.g, [.maskCommand, .maskShift])
    pause(0.7)
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(destination.path, forType: .string)
    try press(Key.v, .maskCommand)
    pause(0.7)
    try press(Key.enter)
    pause(0.7)
    try finish("The extraction", from: count, answering: true)
    record("extracted \(photos.lastPathComponent)", keys: "Command-R")

    count = operations()
    try press(Key.t, .maskCommand)
    try finish("The first test", from: count, answering: false)
    record("tested \(photos.lastPathComponent)", keys: "Command-T")
    quit()

    try start(damaged)
    count = operations()
    try press(Key.t, .maskCommand)
    try finish("The test of the damaged archive", from: count, answering: false)
    record("tested \(damaged.lastPathComponent)", keys: "Command-T")
    quit()

    try start(large)
    count = operations()
    try press(Key.t, .maskCommand)
    pause(1)
    try press(Key.period, .maskCommand)
    try finish("The canceled test", from: count, answering: false)
    record("canceled the test of \(large.lastPathComponent)", keys: "Command-T, Command-Period")
    quit()
    report["activity_log"] = (try? String(contentsOf: log, encoding: .utf8))?.split(separator: "\n").map(String.init)
}

// MARK: Settings and Activity

/// Press Down until the selected row of the table with the focus has a text.
func select(_ wanted: String, in window: AXUIElement, table identifier: String, maximum: Int = 60) throws -> Int {
    let table = try awaitState("\(identifier) is absent") { node(identifier, in: window) }
    for presses in 0...maximum {
        if selected(table).first.map(cells)?.contains(where: { $0.contains(wanted) }) == true { return presses }
        try press(Key.down)
    }
    throw Failure("Down did not select \(wanted) in \(identifier)")
}

func openSettings() throws -> AXUIElement {
    try press(Key.comma, .maskCommand)
    let window = try awaitState("Command-Comma did not show Settings") { formWindow("ArcForgeSettings") }
    _ = try awaitState("Settings did not take the keyboard") { focusedWindow().map { CFEqual($0, window) } == true ? true : nil }
    pause(0.5)
    return window
}

/// Close the form window and check that the archive stays and has the
/// keyboard: Down, or Up at the last row, must move its selection. `before`
/// is the control that had the keyboard, when it was not the archive list.
func closeForm(_ identifier: String, archive: URL, before control: AXUIElement? = nil) throws {
    try press(Key.w, .maskCommand)
    _ = try awaitState("Command-W did not close \(identifier)") { formWindow(identifier) == nil ? true : nil }
    let window = try awaitState("Command-W also closed the archive") { archiveWindow() }
    try require(text(window, "AXTitle")?.contains(archive.lastPathComponent) == true, "The archive is closed")
    _ = try awaitState("The archive window did not get the keyboard") {
        focusedWindow().map { CFEqual($0, window) } == true ? true : nil
    }
    pause(0.5)
    record("closed \(identifier)", keys: "Command-W")
    if let control {
        try require(focused().map { CFEqual($0, control) } == true, "The keyboard did not go back to \(label(control) ?? role(control))")
        return
    }
    let before = focused().flatMap(label)
    var keys = "Down"
    // The accessibility tree follows a key one frame later.
    func moved() -> Bool {
        (try? awaitState("a move", timeout: 1.5) { focused().flatMap(label) != before ? true : nil }) == true
    }
    try press(Key.down)
    var hasMoved = moved()
    if !hasMoved {
        keys = "Down, Up"
        try press(Key.up)
        hasMoved = moved()
    }
    record("moved in the archive list", keys: keys)
    try require(hasMoved, "The arrow keys did not move in the archive list after \(identifier) closed")
}

func captureSettings() throws {
    pause(2)
    record("opened the archive", keys: "")
    try press(Key.down)
    record("selected in the archive list", keys: "Down")
    let window = try openSettings()
    record("opened Settings", keys: "Command-Comma")
    try shoot("01-settings-general", window: window)
    for (title, name) in [("General", ""), ("Extracting", ""), ("Creating and Saving", ""), ("Opening Files", "03-settings-opening"),
                          ("Formats", ""), ("Places", "04-settings-places"), ("Passwords", ""), ("Advanced", "05-settings-advanced")] {
        _ = try select(title, in: window, table: "pages")
        pause(0.4)
        record("showed \(title)", keys: "Down")
        audits["\(look) Settings, \(title)"] = audit(window)
        if !name.isEmpty { try shoot(name, window: window) }
    }
    while selected(node("pages", in: window)!).first.map(cells) != ["Formats"] { try press(Key.up) }
    try press(Key.tab)
    record("moved to the page", keys: "Tab")
    for _ in 0..<4 where focused().flatMap({ text($0, "AXIdentifier") }) != "row.50" { try press(Key.tab) }
    record("moved to the list of formats", keys: "Tab")
    _ = try select("7z", in: window, table: "row.50")
    record("selected a format", keys: "Down")
    try shoot("02-settings-formats", window: window)
    try press(Key.f, .maskCommand)
    record("moved to the search", keys: "Command-F")
    try type("archive")
    pause(0.8)
    record("searched", keys: "archive")
    audits["\(look) Settings, search"] = audit(window)
    try shoot("06-settings-search", window: window)
    try press(Key.escape)
    record("left the search", keys: "Escape")
    if formWindow("ArcForgeSettings") == nil { _ = try openSettings() }
    try closeForm("ArcForgeSettings", archive: photos)
}

/// Check both entrances to View against the actual archive row. The same
/// row should stay selected and reclaim the panel's space at each endpoint.
func capturePaneCommands(_ archive: URL) throws {
    func notes() -> AXUIElement? {
        guard let window = archiveWindow() else { return nil }
        return descendants(window).first { node in
            role(node) == "AXRow" && ["AXTitle", "AXDescription", "AXValue"].contains {
                let name = text(node, $0) ?? ""
                return name == "Notes.txt" || name.hasPrefix("Notes.txt, ")
            }
        }
    }
    func click(_ point: CGPoint) throws {
        var hit: AXUIElement?
        var owner: pid_t = 0
        guard AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(point.x), Float(point.y), &hit) == .success,
              let hit, AXUIElementGetPid(hit, &owner) == .success, owner == processIdentifier() else {
            throw Failure("ArcForge does not own the pane replay's click target")
        }
        for kind in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
            guard let event = CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: point, mouseButton: .left)
                else { throw Failure("Could not make a pointer event") }
            event.post(tap: .cghidEventTap)
            pause(0.08)
        }
    }
    func view(_ title: String, image: String? = nil) throws {
        let view = try openMenu("View")
        try highlight(title, in: view.menu)
        if let image {
            try require(shoot(image, area: display), "No View menu image")
        }
        try press(Key.enter)
        record("View > \(title)", keys: view.how + ", Down, Return")
    }
    func toolbar(_ pane: String) throws {
        let names = [pane, "Show \(pane)", "Hide \(pane)", "Toggle \(pane)"].map { $0.lowercased() }
        let button = try awaitState("No \(pane) control in the toolbar") {
            toolbarItem { node in
                ["AXButton", "AXCheckBox", "AXToggleButton", "AXRadioButton"].contains(role(node))
                    && ["AXTitle", "AXDescription", "AXLabel", "AXHelp", "AXIdentifier"].contains {
                        names.contains((text(node, $0) ?? "").lowercased())
                    }
            }.flatMap(bounds)
        }
        try click(CGPoint(x: button.midX, y: button.midY))
        record("toggled \(pane)", keys: "Quartz toolbar click")
    }
    func row(_ step: String, selection: Bool = true) throws -> CGRect {
        pause(0.65)
        let rect = try awaitState("Missing archive row after \(step)") { notes().flatMap(bounds) }
        let selected = notes().flatMap { text($0, "AXSelected") } == "1"
        record(step, keys: "AXRow", ["left": rect.minX, "right": rect.maxX, "selected": selected])
        try require(!selection || selected, "The selection was lost after \(step)")
        return rect
    }
    func restored(_ frame: CGRect, _ expected: CGRect) throws {
        try require(abs(frame.minX - expected.minX) <= 1 && abs(frame.maxX - expected.maxX) <= 1,
                    "Expected the original archive edges \(expected), found \(frame)")
    }
    try start(archive)
    let before = try row("launch", selection: false)
    try click(CGPoint(x: before.minX + 64, y: before.midY))
    let open = try row("select Notes.txt")
    report["pane_toolbar"] = toolbarItem { role($0) == "AXToolbar" }.map(outline)
    try view("Hide Sidebar", image: "01-hide-sidebar")
    let left = try row("close Sidebar from View")
    try require(left.minX < open.minX - 60 && abs(left.maxX - open.maxX) <= 1, "The sidebar did not release its width")
    try press(11, .maskCommand)
    try restored(row("reopen Sidebar with Command-B"), open)
    try toolbar("Sidebar")
    try restored(row("close Sidebar in the toolbar"), left)
    try view("Show Sidebar")
    try restored(row("reopen Sidebar from View"), open)
    try view("Hide Inspector")
    let right = try row("close Inspector from View")
    try require(right.maxX > open.maxX + 60 && abs(right.minX - open.minX) <= 1, "The inspector did not release its width")
    try press(34, .maskCommand)
    try restored(row("reopen Inspector with Command-I"), open)
    try press(34, .maskCommand)
    try restored(row("close Inspector with Command-I"), right)
    try view("Show Inspector", image: "02-show-inspector")
    try restored(row("reopen Inspector from View"), open)
    try toolbar("Inspector")
    try restored(row("close Inspector in the toolbar"), right)
    try toolbar("Inspector")
    try restored(row("reopen Inspector in the toolbar"), open)
    try press(11, .maskCommand)
    try restored(row("close Sidebar before quit"), left)
    try press(34, .maskCommand)
    let wide = try row("close Inspector before quit")
    try require(abs(wide.minX - left.minX) <= 1 && abs(wide.maxX - right.maxX) <= 1, "Both panes should be hidden")
    quit()
    try start(archive)
    try restored(row("restore hidden panes on restart", selection: false), wide)
    try require(shoot("03-restart", area: display), "No restart image")
    try toolbar("Sidebar")
    try restored(row("restore Sidebar after restart", selection: false), right)
    try press(34, .maskCommand)
    try restored(row("restore Inspector after restart", selection: false), open)
    try require(shoot("04-restored", area: display), "No restored window image")
    quit()
    report["pane_commands_checked"] = true
}

/// Exercise the bundled CLI in a disposable account directory. Never ask
/// for administrator privileges or change the runner's own login files.
func captureCliLink(_ archive: URL) throws {
    let files = FileManager.default
    let account = output.appendingPathComponent("Account", isDirectory: true)
    try files.createDirectory(at: account, withIntermediateDirectories: false)
    let bin = account.appendingPathComponent(".local/bin", isDirectory: true)
    let link = bin.appendingPathComponent("arcforge-cli")
    let original = account.appendingPathComponent("ArcForge.app")
    let moved = account.appendingPathComponent("Editor's ArcForge.app")
    try files.copyItem(at: bundle, to: original)
    let environment = ["HOME": account.path, "PATH": "/usr/bin:/bin"]
    let install = "Install Command-Line Tool…", remove = "Remove Command-Line Tool…"

    func alert(_ action: String, _ detail: String) throws -> AXUIElement {
        var last = Date.distantPast
        return try awaitState("No alert for \(action) with \(detail)") {
            if Date().timeIntervalSince(last) > 2 {
                last = Date()
                print("FOR TEST: alert", action, "running", application.isRunning, "pid", application.processIdentifier, "front", foreground())
                if !application.isRunning { print("FOR TEST: status", application.terminationStatus, application.terminationReason) }
                for window in elements(arcforge, "AXWindows") {
                    print("FOR TEST: window", text(window, "AXTitle") ?? "-", buttons(window).prefix(8), texts(window).prefix(4))
                }
            }
            return elements(arcforge, "AXWindows").first { window in
                buttons(window).contains(action) && texts(window).joined(separator: " ").contains(detail)
            }
        }
    }

    func choose(_ title: String, picture: Bool = false) throws {
        let (menu, how) = try openMenu("ArcForge")
        try require(lines(menu).contains(install) && lines(menu).contains(remove), "Missing or disabled CLI commands")
        try highlight(title, in: menu)
        record("selected \(title)", keys: how + ", Down, Return")
        if picture {
            let frame = bounds(menu) ?? display
            let area = CGRect(x: 0, y: 0, width: frame.maxX + 30, height: frame.maxY + 25)
            try require(shoot("01-command-menu", area: area), "Could not capture the ArcForge menu")
        }
        try press(Key.enter)
        let question = try alert("Only for Me", "/usr/local/bin")
        try require(buttons(question).contains("All Users…") && buttons(question).contains("Cancel"),
                    "No system or cancel option")
        if picture { try shoot("02-location", window: question) }
        try pressButton("Only for Me", in: question)
    }

    func checkUserLink(_ window: AXUIElement) throws {
        let detail = texts(window).joined(separator: " ")
        try require(detail.contains("~/.local/bin/arcforge-cli") && !detail.contains(account.path),
                    "The alert should name the user link without expanding the account path")
    }

    func reportAndClose(_ expected: String, picture: String? = nil) throws {
        let result = try alert("OK", expected)
        try checkUserLink(result)
        if let picture { try shoot(picture, window: result) }
        try pressButton("OK", in: result)
    }

    func checkShell(_ app: URL) throws {
        let target = try files.destinationOfSymbolicLink(atPath: link.path)
        let cli = app.appendingPathComponent("Contents/MacOS/arcforge-cli").resolvingSymlinksInPath()
        try require(target == cli.path, "The link does not name this app's CLI")
        let path = "PATH=\(bin.path):/usr/bin:/bin"
        let version = run("/usr/bin/env", ["-i", "HOME=\(account.path)", path, "/bin/zsh", "-f", "-c", "arcforge-cli --version"])
        let direct = run(cli.path, ["--version"])
        try require(version.status == 0 && direct.status == 0 && !version.output.isEmpty && direct.output == version.output,
                    "The fresh shell did not run the bundled tool")
        record("ran arcforge-cli --version from a fresh zsh", keys: "", ["version": version.output])
    }

    try start(archive, from: original, overriding: environment)
    defer { quit() }
    let first = try awaitState("The document window disappeared") { archiveWindow() }
    try shoot("00-path-bar", window: first)
    try choose(install, picture: true)
    try reportAndClose("isn’t on ArcForge’s PATH", picture: "03-installed")
    try checkShell(original)
    try choose(install)
    try reportAndClose("already installed")
    quit()

    try files.moveItem(at: original, to: moved)
    try start(archive, from: moved, overriding: environment)
    try choose(install)
    let repair = try alert("Repair Link", "missing or unusable")
    try checkUserLink(repair)
    try shoot("04-repair", window: repair)
    try pressButton("Repair Link", in: repair)
    try reportAndClose("link was repaired")
    try checkShell(moved)

    try choose(remove)
    let confirm = try alert("Remove", "current copy")
    try checkUserLink(confirm)
    try shoot("05-remove", window: confirm)
    try pressButton("Cancel", in: confirm)
    try checkShell(moved)
    try choose(remove)
    try pressButton("Remove", in: alert("Remove", "current copy"))
    try reportAndClose("link was removed")
    let remaining = try files.contentsOfDirectory(atPath: bin.path)
    try require(remaining.isEmpty, "Removal left a link or working directory")
    let manual = Data("a manually installed file".utf8)
    try manual.write(to: link, options: .withoutOverwriting)
    try choose(install)
    try reportAndClose("couldn’t change", picture: "06-conflict")
    let after = try Data(contentsOf: link)
    try require(after == manual, "A manual installation changed")
    report["cli_link_checked"] = true
}

func captureRunningTest(_ archive: URL) throws {
    let source = try Data(contentsOf: archive)
    try start(archive)
    defer { quit() }
    try require(operations() == 0, "The portable log was not empty")
    try press(Key.t, .maskCommand)
    pause(0.35)
    try press(Key.zero, [.maskCommand, .maskAlternate])
    let window = try awaitState("Option-Command-0 did not show Activity") { formWindow("ArcForgeActivity") }

    func observe(_ name: String, running: Bool) throws {
        _ = try select(archive.lastPathComponent, in: window, table: "row.1", maximum: 6)
        func state() -> [String]? {
            guard let list = node("row.1", in: window), let row = selected(list).first,
                  let stop = descendants(window).first(where: { role($0) == "AXButton" && label($0) == "Stop" }),
                  text(stop, "AXEnabled") == (running ? "1" : "0") else { return nil }
            let values = cells(row)
            guard values.contains(archive.lastPathComponent),
                  values.contains(where: { $0.contains("was canceled.") }) == !running else { return nil }
            return values
        }
        let row = try awaitState("Unexpected selection or Stop state in \(name)", timeout: 4) { state() }
        record(name, keys: "Down", ["selected": row, "stop_enabled": running])
        try shoot(name, window: window)
        try require(state() != nil && operations() == (running ? 0 : 1), "Activity changed during \(name)")
    }

    try observe("01-activity-running", running: true)
    try pressButton("Stop", in: window)
    try finish("The stopped test", from: 0, answering: false)
    try observe("02-activity-canceled", running: false)
    try closeForm("ArcForgeActivity", archive: archive)
    quit()
    let unchanged = try Data(contentsOf: archive) == source
    try require(application.terminationStatus == 0 && unchanged, "The archive changed or ArcForge did not exit normally")
    let helper = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("check_running_activity.py")
    let result = run("/usr/bin/python3", ["-I", helper.path, "verify", archive.path, log.path])
    try require(result.status == 0, "Unexpected activity log: \(result.output)")
    report["checked_canceled_test"] = true
}

func captureActivity() throws {
    try press(Key.zero, [.maskCommand, .maskAlternate])
    let window = try awaitState("Option-Command-0 did not show Activity") { formWindow("ArcForgeActivity") }
    pause(0.8)
    record("opened Activity", keys: "Option-Command-0")
    for (wanted, name) in [("Disk Images", "07-activity-canceled"), ("Damaged Backup", "08-activity-failed-test"), ("Extract", "09-activity-extraction")] {
        _ = try select(wanted, in: window, table: "row.1", maximum: 6)
        record("selected an operation", keys: "Down")
        try shoot(name, window: window)
    }
    audits["\(look) Activity"] = audit(window)
    _ = shoot("10-activity-over-the-archive", area: display)
    for _ in 0..<5 {
        try press(Key.tab)
        record("moved in Activity", keys: "Tab")
    }
    try closeForm("ArcForgeActivity", archive: photos)
}

// MARK: Menus

func headings() -> [AXUIElement] { element(arcforge, "AXMenuBar").map { elements($0) } ?? [] }
func highlighted(_ items: [AXUIElement]) -> AXUIElement? { items.first { text($0, "AXSelected") == "1" } }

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
    pause(0.6)
    return (menu, how)
}

/// The titles of a menu with their keys, and "-" for a separator.
func lines(_ menu: AXUIElement) -> [String] {
    elements(menu).map { item in
        guard let title = text(item, "AXTitle") else { return "-" }
        let key = text(item, "AXMenuItemCmdChar").map { " [\($0), modifiers \(text(item, "AXMenuItemCmdModifiers") ?? "")]" } ?? ""
        return title + key + (text(item, "AXEnabled") == "0" ? " (off)" : "")
    }
}

func captureMenus(numberedFrom first: Int = 11) throws {
    for (index, title) in ["File", "Edit", "View", "Go", "Window", "Help"].enumerated() {
        let (menu, how) = try openMenu(title)
        if title == "Help" {
            try type("extract")
            pause(1.5)
        }
        let frame = bounds(menu) ?? display
        record("opened \(title)", keys: how + (title == "Help" ? ", extract" : ""), ["items": lines(menu), "menu_points": [frame.width, frame.height]])
        let area = CGRect(x: 0, y: 0, width: max(760, frame.maxX + 40), height: max(420, frame.maxY + 30))
        try require(shoot(String(format: "%02d-menu-%@", first + index, title.lowercased()), area: area), "\(title) was not captured")
        for _ in 0..<4 where highlighted(headings()) != nil || bounds(menu) != nil { try press(Key.escape) }
        pause(0.4)
    }
    record("closed the menus", keys: "Escape")
}

// MARK: Keyboard navigation and the default application

/// What Tab reaches on the page, until the focus comes back.
func trail() throws -> [String] {
    func name() -> String {
        guard let node = focused() else { return "none" }
        return "\(role(node)) \(text(node, "AXIdentifier") ?? "-"): \(label(node) ?? "")"
    }
    guard let first = focused() else { return [] }
    var stops = [name()]
    for _ in 0..<24 {
        try press(Key.tab)
        if focused().map({ CFEqual($0, first) }) == true { break }
        stops.append(name())
    }
    return stops
}

func walkPages() throws {
    let window = try openSettings()
    var trails: [String: Any] = [:]
    for title in ["General", "Extracting", "Creating and Saving", "Opening Files", "Formats", "Places", "Passwords", "Advanced"] {
        _ = try select(title, in: window, table: "pages")
        pause(0.4)
        trails["Settings, \(title)"] = try trail()
        if title == "General" {
            try press(Key.tab)
            try shoot("17-keyboard-navigation", window: window)
            for _ in 0..<24 where focused().flatMap({ text($0, "AXIdentifier") }) != "pages" { try press(Key.tab) }
        }
    }
    try closeForm("ArcForgeSettings", archive: photos)
    try press(Key.zero, [.maskCommand, .maskAlternate])
    _ = try awaitState("Option-Command-0 did not show Activity") { formWindow("ArcForgeActivity") }
    pause(0.6)
    trails["Activity"] = try trail()
    try closeForm("ArcForgeActivity", archive: photos)
    report["keyboard_navigation"] = trails
}

func handler(_ name: String) -> String {
    guard let kind = UTType(filenameExtension: name) else { return "no type" }
    let path = NSWorkspace.shared.urlForApplication(toOpen: kind)?.path ?? "none"
    return "\(kind.identifier): \(path)"
}

/// The system's own question about a default application, if it asks.
func question() -> (owner: String, window: AXUIElement)? {
    for name in ["CoreServicesUIAgent", "UserNotificationCenter"] {
        for found in NSWorkspace.shared.runningApplications where found.executableURL?.lastPathComponent == name {
            let app = AXUIElementCreateApplication(found.processIdentifier)
            if let window = elements(app, "AXWindows").first { return (name, window) }
        }
    }
    return nil
}

/// Press "Always Open with ArcForge" for a format, and answer the questions
/// of the system in turn with the button that starts with the answer. The
/// last answer counts for all further questions.
func changeDefault(_ picture: String, _ format: String, _ name: String, answers: String...) throws {
    var result: [String: Any] = ["format": format, "before": handler(name)]
    defer { report["default_applications"] = (report["default_applications"] as? [[String: Any]] ?? []) + [result] }
    let window = try openSettings()
    for _ in 0..<12 where selected(node("pages", in: window)!).first.map(cells) != ["Formats"] { try press(Key.down) }
    for _ in 0..<6 where focused().flatMap({ text($0, "AXIdentifier") }) != "row.50" { try press(Key.tab) }
    _ = try select(format, in: window, table: "row.50")
    for _ in 0..<8 where focused().map(role) != "AXButton" { try press(Key.tab) }
    record("moved to the button", keys: "Tab")
    try press(Key.space)
    var questions: [[String: Any]] = []
    while questions.count < 16, let asked = try? awaitState("question", timeout: 5, question) {
        pause(0.5)
        if questions.isEmpty, let settings = bounds(window), let frame = bounds(asked.window) {
            _ = shoot("\(picture)-question", area: settings.union(frame).insetBy(dx: -20, dy: -20))
        }
        let texts = descendants(asked.window).filter { role($0) == "AXStaticText" }.compactMap { text($0, "AXValue") }
        let answer = answers[min(questions.count, answers.count - 1)]
        let choice = descendants(asked.window).first { role($0) == "AXButton" && label($0)?.hasPrefix(answer) == true }
        questions.append(["owner": asked.owner, "texts": texts, "buttons": buttons(asked.window), "default_meanwhile": handler(name),
                          "answer": choice.flatMap(label).map { "AXPress \($0)" } ?? "none"])
        guard let choice else { break }
        AXUIElementPerformAction(choice, "AXPress" as CFString)
        pause(1)
    }
    result["questions"] = questions
    pause(1)
    result["after"] = handler(name)
    if name == "tar" {
        result["after_others"] = ["tgz", "tbz", "tbz2", "txz", "tzst"].map { "\($0) is \(handler($0))" }
    }
    result["active_after_the_answer"] = NSWorkspace.shared.frontmostApplication?.localizedName
    NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    pause(1)
    result["row"] = node("row.50", in: window).flatMap { selected($0).first }.map(cells)
    result["explanation"] = descendants(window).filter { role($0) == "AXStaticText" }.compactMap { text($0, "AXValue") }
        .filter { $0.contains("application") }
    result["button_is_on"] = node("row.50.button.1", in: window).flatMap { text($0, "AXEnabled") } == "1"
    record("asked for ArcForge as the default", keys: "Space")
    try shoot(picture, window: window)
    try closeForm("ArcForgeSettings", archive: photos)
}

// MARK: The Move menu

/// What accessibility says about a toolbar item and its parts.
func outline(_ node: AXUIElement) -> [String: Any] {
    var names: CFArray?
    AXUIElementCopyActionNames(node, &names)
    return ["role": role(node), "subrole": text(node, "AXSubrole") ?? "", "name": label(node) ?? "",
            "actions": names as? [String] ?? [], "parts": elements(node).map(outline)]
}

func toolbarItem(_ matches: (AXUIElement) -> Bool) -> AXUIElement? {
    archiveWindow().flatMap { window in elements(window).first { role($0) == "AXToolbar" } }
        .flatMap { bar in descendants(bar, limit: 300).first(where: matches) }
}

/// The open menu that is not in the menu bar.
func popUp() -> AXUIElement? {
    let roots = elements(arcforge).filter { role($0) == "AXMenu" }
        + (toolbarItem { role($0) == "AXToolbar" }.map { descendants($0, limit: 300).filter { role($0) == "AXMenu" } } ?? [])
    return roots.first { bounds($0) != nil && !elements($0).isEmpty }
}

/// Open the menu of a toolbar item with the keyboard, or else by its
/// accessibility action, or else with a click at its trailing edge.
func openToolbarMenu(_ name: String, _ matches: @escaping (AXUIElement) -> Bool) throws -> (menu: AXUIElement, how: String) {
    let item = try awaitState("\(name) is not in the toolbar") { toolbarItem(matches) }
    func opened() -> AXUIElement? { try? awaitState("menu", timeout: 2, popUp) }
    try press(96, [.maskControl, .maskSecondaryFn])
    var trail: [String] = []
    for _ in 0..<24 {
        guard let stop = focused() else { break }
        trail.append("\(role(stop)) \(label(stop) ?? "")")
        if CFEqual(stop, item) { break }
        try press(Key.tab)
    }
    report["toolbar_stops_to \(name)"] = trail
    if focused().map({ CFEqual($0, item) }) == true {
        try press(Key.down)
        if let menu = opened() { return (menu, "Control-F5, Tab, Down") }
    }
    for part in [item] + descendants(item, limit: 20) {
        var names: CFArray?
        AXUIElementCopyActionNames(part, &names)
        let actions = names as? [String] ?? []
        let menuButton = ["AXMenuButton", "AXPopUpButton"].contains(role(part))
        guard let action = actions.contains("AXShowMenu") ? "AXShowMenu" : (menuButton ? "AXPress" : nil) else { continue }
        // The call returns only when the menu closes, or at its time limit.
        AXUIElementSetMessagingTimeout(part, 0.5)
        AXUIElementPerformAction(part, action as CFString)
        if let menu = opened() { return (menu, "\(action) on \(role(part))") }
    }
    guard let frame = bounds(item) else { throw Failure("\(name) has no frame") }
    let point = CGPoint(x: frame.maxX - 6, y: frame.midY)
    for kind in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        CGEvent(mouseEventSource: CGEventSource(stateID: .hidSystemState), mouseType: kind, mouseCursorPosition: point, mouseButton: .left)?
            .post(tap: .cghidEventTap)
        pause(0.1)
    }
    if let menu = opened() { return (menu, "a click at the trailing edge") }
    throw Failure("The menu of \(name) did not open")
}

/// Move the highlight of an open menu to an item. The menu skips items that
/// are off.
func highlight(_ title: String, in menu: AXUIElement) throws {
    for _ in 0..<40 {
        if highlighted(elements(menu)).flatMap({ text($0, "AXTitle") }) == title { return }
        try press(Key.down)
    }
    throw Failure("Down did not reach \(title)")
}

/// Add a folder with Settings > Places > Add… and the Open panel.
func addPlace(_ folder: URL, in window: AXUIElement) throws {
    for _ in 0..<12 where focused().flatMap(label) != "Add…" { try press(Key.tab) }
    try require(focused().flatMap(label) == "Add…", "Tab did not reach Add…")
    let before = node("row.60", in: window).map { elements($0, "AXRows").count } ?? 0
    try press(Key.space)
    let owner = try awaitState("Add… did not show the Open panel") {
        elements(arcforge, "AXWindows").first { !sheets($0).isEmpty }
    }
    pause(1)
    record("opened the panel for \(folder.lastPathComponent)", keys: "Space", ["panel_belongs_to": text(owner, "AXTitle") ?? ""])
    try press(Key.g, [.maskCommand, .maskShift])
    pause(1)
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(folder.path, forType: .string)
    try press(Key.v, .maskCommand)
    pause(1)
    try press(Key.enter)
    pause(1)
    try press(Key.enter)
    _ = try awaitState("\(folder.path) is not in Places") {
        node("row.60", in: window).map { elements($0, "AXRows").count } ?? 0 > before ? true : nil
    }
    pause(0.5)
    record("added \(folder.lastPathComponent)", keys: "Command-Shift-G, the path, Return, Return")
    if focusedWindow().map({ CFEqual($0, window) }) != true {
        try press(Key.comma, .maskCommand)
        pause(0.5)
        record("went back to Settings", keys: "Command-Comma")
    }
}

/// Settings must show Places.
func checkPlaces(_ keys: String) throws {
    let window = try awaitState("Edit Places… did not show Settings") { formWindow("ArcForgeSettings") }
    pause(1)
    let page = node("pages", in: window).flatMap { selected($0).first }.map(cells) ?? []
    record("chose Edit Places…", keys: keys, ["page": page])
    try require(page == ["Places"], "Edit Places… showed \(page)")
}

func useMoveMenu() throws {
    let files = FileManager.default
    let places = output.appendingPathComponent("places", isDirectory: true)
    let kept = places.appendingPathComponent("Client Work", isDirectory: true)
    let removed = places.appendingPathComponent("Old Backups", isDirectory: true)
    // Two folders with one name, which the menu tells apart by the path.
    let same = ["Office", "Studio"].map { places.appendingPathComponent("\($0)/Archive", isDirectory: true) }
    for folder in [kept, removed] + same { try files.createDirectory(at: folder, withIntermediateDirectories: true) }
    let archive = fixtures.appendingPathComponent("Weekend.zip")
    try files.copyItem(at: photos, to: archive)
    try start(archive)
    try press(Key.down)

    var settings = try openSettings()
    _ = try select("Places", in: settings, table: "pages")
    for folder in [kept, removed] + same { try addPlace(folder, in: settings) }
    try shoot("22-places-added", window: settings)
    try closeForm("ArcForgeSettings", archive: archive)
    try files.removeItem(at: removed)
    pause(3)

    func isMove(_ node: AXUIElement) -> Bool { label(node) == "Move" && role(node) != "AXMenuItem" && role(node) != "AXMenu" }
    report["move_toolbar_item"] = toolbarItem(isMove).map(outline)
    var (menu, how) = try openToolbarMenu("Move", isMove)
    var items = lines(menu)
    record("opened the Move menu", keys: how, ["items": items])
    if !items.contains("Old Backups (off)") {
        // The Files pane looks at its folders again on this command.
        while popUp() != nil { try press(Key.escape) }
        let (view, _) = try openMenu("View")
        try highlight("Refresh Sidebar", in: view)
        try press(Key.enter)
        pause(3)
        (menu, how) = try openToolbarMenu("Move", isMove)
        items = lines(menu)
        record("opened the Move menu after Refresh Sidebar", keys: how, ["items": items])
    }
    let frame = bounds(menu) ?? display
    let window = archiveWindow().flatMap(bounds) ?? display
    _ = shoot("23-move-menu", area: CGRect(x: max(0, frame.minX - 420), y: window.minY - 10,
                                           width: max(760, frame.maxX - max(0, frame.minX - 420) + 40),
                                           height: max(420, frame.maxY - window.minY + 40)))
    try highlight("Client Work", in: menu)
    try press(Key.enter)
    let moved = kept.appendingPathComponent(archive.lastPathComponent)
    _ = try awaitState("The archive did not move to \(kept.path)") {
        files.fileExists(atPath: moved.path) && !files.fileExists(atPath: archive.path) ? true : nil
    }
    pause(2)
    record("moved the archive", keys: "Down, Return", [
        "window": archiveWindow().flatMap { text($0, "AXTitle") } ?? "none",
        "document": archiveWindow().flatMap { text($0, "AXDocument") } ?? "none",
        "sheets": sheets(archiveWindow()).map { descendants($0).compactMap { text($0, "AXValue") } },
    ])
    for _ in 0..<3 where !sheets(archiveWindow()).isEmpty { try press(Key.enter) }

    (menu, how) = try openToolbarMenu("Move", isMove)
    record("opened the Move menu again", keys: how, ["items": lines(menu)])
    var control = focused()
    try highlight("Edit Places…", in: menu)
    try press(Key.enter)
    try checkPlaces("Down, Return")
    try closeForm("ArcForgeSettings", archive: archive, before: control)

    // A narrow window moves the item to the toolbar's overflow menu.
    guard let narrow = archiveWindow() else { throw Failure("The archive is closed") }
    var size = CGSize(width: 640, height: 600)
    AXUIElementSetAttributeValue(narrow, "AXSize" as CFString, AXValueCreate(.cgSize, &size)!)
    pause(2)
    report["narrow_window_points"] = bounds(narrow).map { [$0.width, $0.height] }
    if toolbarItem(isMove) != nil {
        // The icons of macOS 15 leave room for Move in the narrowest window.
        // Their names need more.
        let view = try openMenu("View")
        try highlight("Toolbar Icons and Text", in: view.menu)
        try press(Key.enter)
        pause(2)
        record("chose Toolbar Icons and Text", keys: view.how + ", Down, Return")
    }
    report["narrow_toolbar"] = toolbarItem { role($0) == "AXToolbar" }.map(outline)
    func isOverflow(_ node: AXUIElement) -> Bool {
        let name = (label(node) ?? "").lowercased()
        return name.contains("overflow") || name.hasPrefix("more") || text(node, "AXSubrole") == "AXToolbarOverflowButton"
            || (["AXMenuButton", "AXPopUpButton"].contains(role(node)) && (name.isEmpty || name == "more"))
    }
    let (overflow, way) = try openToolbarMenu("the overflow menu", isOverflow)
    record("opened the overflow menu", keys: way, ["items": lines(overflow)])
    control = focused()
    // The overflow menu has a submenu for each group of the toolbar.
    var open = [overflow]
    for title in lines(overflow).contains("Move") ? ["Move"] : ["Archive", "Move"] {
        try highlight(title, in: open.last!)
        try press(Key.right)
        open.append(try awaitState("\(title) has no menu in the overflow menu") {
            elements(open.last!).first { text($0, "AXTitle") == title }.flatMap { elements($0).first }.flatMap { bounds($0) == nil ? nil : $0 }
        })
        pause(0.5)
        record("opened \(title) in the overflow menu", keys: "Down, Right", ["items": lines(open.last!)])
    }
    let submenu = open.last!
    let area = ([bounds(narrow)] + open.map(bounds)).compactMap { $0 }.reduce(CGRect.null) { $0.union($1) }
    _ = shoot("24-move-menu-in-overflow", area: area.insetBy(dx: -20, dy: -20))
    try highlight("Edit Places…", in: submenu)
    try press(Key.enter)
    try checkPlaces("Down, Return")
    settings = formWindow("ArcForgeSettings") ?? settings
    report["places"] = node("row.60", in: settings).map { descendants($0).compactMap { text($0, "AXValue") } }
    try closeForm("ArcForgeSettings", archive: archive, before: control)
}

// MARK: The free edition

/// The keys of the settings that the free edition has nothing for.
let leftOutSettings = ["presets", "default_presets", "filters"]

func storedSettings() -> [String: Any] {
    let data = (try? Data(contentsOf: home.appendingPathComponent("settings.json"))) ?? Data()
    let values = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] ?? [:]
    return values.filter { leftOutSettings.contains($0.key) }
}

/// Settings as the full edition leaves them: a filter, and a preset for 7z
/// that New Archive starts with. The command-line tool beside the app is
/// complete in every edition and makes the preset.
func makeSettingsOfTheFullEdition() throws {
    let file = home.appendingPathComponent("settings.json")
    var values = try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: Any] ?? [:]
    values["filters"] = [["id": "a1", "name": "Without logs", "value": [
        "version": 1, "include": "everything", "exclude": ["name": ["test": "glob", "value": "*.log"]],
    ]]]
    try JSONSerialization.data(withJSONObject: values).write(to: file)
    let preset = output.appendingPathComponent("weekly.json")
    try Data(#"{"version":1,"presets":[{"name":"Weekly 7z","preset":{"version":1,"kind":"create","format":"7z"}}]}"#.utf8).write(to: preset)
    let tool = bundle.appendingPathComponent("Contents/MacOS/arcforge-cli").path
    for arguments in [["preset", "import", preset.path], ["preset", "default", "Weekly 7z"]] {
        let result = run("/usr/bin/env", ["ARCFORGE_PORTABLE_HOME=\(home.path)", tool] + arguments)
        try require(result.status == 0, "arcforge-cli \(arguments): \(result.output)")
    }
    let stored = storedSettings()
    try require(stored.count == leftOutSettings.count, "The settings of the full edition are incomplete: \(stored)")
    report["settings_of_the_full_edition"] = stored
}

func checkSettingsOfTheFullEdition() throws {
    let before = report["settings_of_the_full_edition"] as? NSDictionary
    let after = storedSettings() as NSDictionary
    report["settings_after_the_free_edition"] = after
    try require(before == after, "The free edition changed the settings of the full one")
}

/// Fail when a menu or a list has something that the edition leaves out.
func requireAbsent(_ found: [String], _ place: String) throws {
    for part in ["preset", "update from", "freshen", "synchronize", "by filter", "upgrade", "buy"] {
        try require(!found.contains { $0.localizedCaseInsensitiveContains(part) }, "\(place) has \(part): \(found)")
    }
    for format in ["7z", "RAR"] {
        try require(!found.contains { $0.contains(format) }, "\(place) has \(format): \(found)")
    }
}

/// Press a button of a sheet. The questions of the app say in the report
/// what they show.
func pressButton(_ title: String, in root: AXUIElement) throws {
    guard let button = descendants(root).first(where: { role($0) == "AXButton" && label($0) == title }) else {
        throw Failure("There is no \(title) among \(buttons(root))")
    }
    AXUIElementSetMessagingTimeout(button, 0.5)
    AXUIElementPerformAction(button, "AXPress" as CFString)
    record("pressed \(title)", keys: "AXPress")
    pause(1.2)
}

func texts(_ root: AXUIElement) -> [String] {
    descendants(root).filter { ["AXStaticText", "AXTextArea"].contains(role($0)) }.compactMap { text($0, "AXValue") ?? label($0) }
}

func union(_ nodes: [AXUIElement?]) -> CGRect {
    nodes.compactMap { $0.flatMap(bounds) }.reduce(CGRect.null) { $0.union($1) }.insetBy(dx: -16, dy: -16)
}

func captureFreeWindow() throws {
    pause(2)
    try press(Key.down)
    record("selected in the archive list", keys: "Down")
    guard let window = archiveWindow() else { throw Failure("The archive is closed") }
    report["\(look)_toolbar"] = toolbarItem { role($0) == "AXToolbar" }.map(outline)
    try shoot("01-archive-window", window: window)
    for title in ["File", "Edit", "View", "Go", "Window"] {
        let (menu, _) = try openMenu(title)
        let found = descendants(menu).filter { role($0) == "AXMenuItem" }.compactMap { text($0, "AXTitle") }
        record("read \(title) with its submenus", keys: "", ["items": found])
        for _ in 0..<4 where highlighted(headings()) != nil || bounds(menu) != nil { try press(Key.escape) }
        pause(0.4)
        try requireAbsent(found, title)
        try require(title != "Edit" || !found.contains("Rename…"), "Edit has Rename")
    }
}

func captureFreeContextMenu(numberedFrom first: Int = 8,
                            check: ([String], String) throws -> Void = requireAbsent) throws {
    guard let row = focused(), let frame = bounds(row) else { throw Failure("No row has the keyboard") }
    let point = CGPoint(x: frame.minX + min(120, frame.width / 2), y: frame.midY)
    func click(_ kinds: [CGEventType], _ button: CGMouseButton) {
        for kind in kinds {
            CGEvent(mouseEventSource: CGEventSource(stateID: .hidSystemState), mouseType: kind, mouseCursorPosition: point, mouseButton: button)?
                .post(tap: .cghidEventTap)
            pause(0.1)
        }
    }
    click([.mouseMoved, .rightMouseDown, .rightMouseUp], .right)
    // A context menu is not among the children of the application, so look
    // for it where it opened: below and to the right of the pointer.
    func opened() -> AXUIElement? {
        var found: AXUIElement?
        guard AXUIElementCopyElementAtPosition(arcforge, Float(point.x + 30), Float(point.y + 20), &found) == .success else { return nil }
        for _ in 0..<6 where found.map(role) != "AXMenu" { found = found.flatMap { attribute($0, "AXParent") }.map { $0 as! AXUIElement } }
        return found.flatMap { role($0) == "AXMenu" && bounds($0) != nil ? $0 : nil }
    }
    let menu = try awaitState("The row has no context menu", opened)
    pause(0.5)
    let found = lines(menu)
    record("opened the context menu of a row", keys: "a right click", ["items": found])
    _ = shoot(String(format: "%02d-context-menu", first), area: union([archiveWindow(), menu]))
    for _ in 0..<4 where opened() != nil { try press(Key.escape); pause(0.5) }
    try check(found, "The context menu")
    try require(!found.contains { $0.hasPrefix("Rename") || $0.hasPrefix("Cut") }, "The context menu renames or moves: \(found)")
    let (extract, how) = try openToolbarMenu("Extract") { label($0) == "Extract" && !["AXMenuItem", "AXMenu"].contains(role($0)) }
    let offered = lines(extract)
    record("opened the Extract menu of the toolbar", keys: how, ["items": offered])
    _ = shoot(String(format: "%02d-toolbar-extract-menu", first + 1), area: union([archiveWindow(), extract]))
    for _ in 0..<4 where popUp() != nil { try press(Key.escape) }
    // Control-F5 leaves the keyboard in the toolbar. After the click the
    // pointer goes away, so that no tooltip is in the next pictures.
    click([.leftMouseDown, .leftMouseUp], .left)
    CGWarpMouseCursorPosition(CGPoint(x: display.maxX - 2, y: display.maxY - 2))
    CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: CGPoint(x: display.maxX - 3, y: display.maxY - 3), mouseButton: .left)?
        .post(tap: .cghidEventTap)
    try check(offered, "The Extract menu")
}

func captureFreeSettings() throws {
    let window = try openSettings()
    let pages = node("pages", in: window).map { elements($0, "AXRows").map { cells($0).joined(separator: " ") } } ?? []
    record("opened Settings", keys: "Command-Comma", ["pages": pages])
    try shoot("10-settings-pages", window: window)
    _ = try select("Formats", in: window, table: "pages")
    try press(Key.tab)
    for _ in 0..<4 where focused().flatMap({ text($0, "AXIdentifier") }) != "row.50" { try press(Key.tab) }
    _ = try select("RAR", in: window, table: "row.50")
    record("selected RAR", keys: "Down", ["texts": texts(window).filter { $0.contains("edition") }])
    try shoot("11-settings-formats", window: window)
    try closeForm("ArcForgeSettings", archive: photos)
    try require(!pages.contains { ["Presets", "Filters"].contains($0) }, "Settings has a page for what is left out: \(pages)")
}

/// From the menu to the list of formats in the save panel. Nothing is written.
func captureFreeNewArchive() throws {
    let (file, how) = try openMenu("File")
    try highlight("New Archive…", in: file)
    try press(Key.enter)
    record("chose New Archive…", keys: how + ", Down, Return")
    let notes = fixtures.appendingPathComponent("Meeting notes.txt")
    try Data("Monday: pack the photos of the trip.\n".utf8).write(to: notes)
    var chosen = false
    var review: AXUIElement?
    for _ in 0..<8 where review == nil {
        pause(1.2)
        let sheet = try awaitState("New Archive shows nothing") { sheets(archiveWindow()).first }
        let offered = buttons(sheet)
        record("a sheet of New Archive", keys: "", ["buttons": offered, "texts": texts(sheet)])
        if offered.contains("Choose Destination…") {
            review = sheet
        } else if offered.contains("Review Contents…") && chosen {
            try pressButton("Review Contents…", in: sheet)
        } else if offered.contains("Add Files…") {
            try pressButton("Add Files…", in: sheet)
        } else {
            try press(Key.g, [.maskCommand, .maskShift])
            pause(1)
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(notes.path, forType: .string)
            try press(Key.v, .maskCommand)
            pause(1)
            try press(Key.enter)
            pause(1)
            try press(Key.enter)
            chosen = true
        }
    }
    guard let review else { throw Failure("New Archive did not come to its review") }
    let said = texts(review).joined(separator: "\n")
    _ = shoot("12-new-archive-review", area: union([archiveWindow(), review]))
    try pressButton("Choose Destination…", in: review)
    pause(1.5)
    func format() -> AXUIElement? {
        sheets(archiveWindow()).first.flatMap { panel in
            descendants(panel).first { role($0) == "AXPopUpButton" && text($0, "AXValue")?.contains("(.") == true }
        }
    }
    let popup = try awaitState("The save panel has no list of formats", format)
    let initial = text(popup, "AXValue") ?? ""
    AXUIElementSetMessagingTimeout(popup, 0.5)
    AXUIElementPerformAction(popup, "AXPress" as CFString)
    let menu = try awaitState("The list of formats did not open") {
        elements(popup).first { role($0) == "AXMenu" && bounds($0) != nil } ?? popUp()
    }
    pause(0.6)
    let formats = lines(menu)
    record("opened the list of formats", keys: "AXPress", ["items": formats, "selected": initial])
    _ = shoot("13-new-archive-formats", area: union([archiveWindow(), sheets(archiveWindow()).first, menu]))
    for _ in 0..<6 where !sheets(archiveWindow()).isEmpty { try press(Key.escape); pause(0.6) }
    try requireAbsent(formats, "The list of formats")
    try require(initial.contains("(.zip)"), "New Archive starts with \(initial)")
    try require(!said.localizedCaseInsensitiveContains("encrypt"), "The review speaks of encryption: \(said)")
}

func captureAbout() throws {
    let before = elements(arcforge, "AXWindows")
    let (menu, how) = try openMenu("ArcForge")
    try highlight("About ArcForge", in: menu)
    try press(Key.enter)
    let panel = try awaitState("About ArcForge did not open") {
        elements(arcforge, "AXWindows").first { window in !before.contains { CFEqual($0, window) } }
    }
    pause(0.8)
    let said = texts(panel)
    record("opened About ArcForge", keys: how + ", Down, Return", ["texts": said])
    try shoot("14-about-arcforge", window: panel)
    try press(Key.w, .maskCommand)
    pause(0.8)
    try require(said.contains { $0.contains("Free edition") }, "About does not name the edition: \(said)")
}

/// A RAR opens, Info says why it is read-only, and no command changes it.
func captureFreeRar() throws {
    quit()
    let archive = fixtures.appendingPathComponent("Field Data.rar")
    if !FileManager.default.fileExists(atPath: archive.path) {
        let source = URL(fileURLWithPath: "tests/fixtures/rars/rar50/multifile.rar")
        try FileManager.default.copyItem(at: source, to: archive)
    }
    try start(archive)
    pause(2)
    try press(Key.down)
    guard let window = archiveWindow() else { throw Failure("The archive is closed") }
    let pages = headings().first { text($0, "AXTitle") == "View" }.map { descendants($0) } ?? []
    guard let info = pages.first(where: { role($0) == "AXMenuItem" && text($0, "AXTitle") == "Information" }) else {
        throw Failure("View > Inspector has no Information")
    }
    AXUIElementPerformAction(info, "AXPress" as CFString)
    let reason = (try? awaitState("Information") {
        let found = texts(window).filter { $0.contains("This edition of ArcForge") }
        return found.isEmpty ? nil : found
    }) ?? []
    record("opened a RAR archive with View > Inspector > Information", keys: "Down, AXPress", ["texts": reason])
    try shoot("15-rar-read-only", window: window)
    for title in ["File", "Edit"] {
        let (menu, how) = try openMenu(title)
        record("opened \(title) for a RAR archive", keys: how, ["items": lines(menu)])
        for _ in 0..<4 where highlighted(headings()) != nil || bounds(menu) != nil { try press(Key.escape) }
        pause(0.4)
    }
    try require(!reason.isEmpty, "The window does not say why the archive is read-only")
}

func captureEdition() {
    stage("settings of the full edition") { try makeSettingsOfTheFullEdition() }
    for dark in [false, true] {
        quit()
        stage("system appearance") { try setDark(dark) }
        stage("start") { try start(photos) }
        stage("window") { try captureFreeWindow() }
        stage("menus") { try captureMenus(numberedFrom: 2) }
        stage("context menu") { try captureFreeContextMenu() }
        stage("Settings") { try captureFreeSettings() }
        stage("New Archive") { try captureFreeNewArchive() }
        stage("About") { try captureAbout() }
        stage("RAR") { try captureFreeRar() }
        write()
    }
    quit()
    stage("settings after the run") { try checkSettingsOfTheFullEdition() }
    stage("system appearance") { try setDark(false) }
    write()
}

// MARK: ArcForge Unpacker Free

let tarGz = fixtures.appendingPathComponent("Field Notes.tar.gz")
let sealed = fixtures.appendingPathComponent("Sealed Letters.zip")
let rar = fixtures.appendingPathComponent("Field Data.rar")
let unpackerName = "ArcForge Unpacker Free"
var digests: [String: String] = [:]

func digest(_ file: URL) -> String {
    run("/usr/bin/shasum", ["-a", "256", file.path]).output.split(separator: " ").first.map(String.init) ?? ""
}

/// A TAR archive in gzip, a ZIP archive with the encryption flag, which the
/// window must refuse before it asks for anything, and a RAR archive.
func makeUnpackerArchives() throws {
    let source = """
    import io, sys, tarfile, zipfile
    from pathlib import Path
    folder = Path(sys.argv[1])
    with tarfile.open(folder / "Field Notes.tar.gz", "x:gz") as archive:
        for name, text in [("Notes/Day 1.txt", "Met at the station at nine.\\n"),
                           ("Notes/Day 2.txt", "Rain all day; read in the library.\\n"),
                           ("Route.txt", "Lisbon, Porto, Braga.\\n")]:
            data = text.encode()
            info = tarfile.TarInfo(name)
            info.size, info.mtime, info.mode = len(data), 1773480360, 0o644
            archive.addfile(info, io.BytesIO(data))
    sealed = folder / "Sealed Letters.zip"
    with zipfile.ZipFile(sealed, "x") as archive:
        archive.writestr(zipfile.ZipInfo("Letter.txt", (2026, 3, 14, 9, 26, 0)), "Private.\\n")
    data = bytearray(sealed.read_bytes())
    data[6] |= 1
    data[data.index(b"PK\\x01\\x02") + 8] |= 1
    sealed.write_bytes(data)
    """
    let result = run("/usr/bin/python3", ["-I", "-c", source, fixtures.path])
    try require(result.status == 0, "The archives were not made: \(result.output)")
    try FileManager.default.copyItem(at: URL(fileURLWithPath: "tests/fixtures/rars/rar50/multifile.rar"), to: rar)
    for archive in [photos, tarGz, sealed, rar] { digests[archive.lastPathComponent] = digest(archive) }
    report["archives_before"] = digests
}

/// Open a file, or only the application, as Finder does.
func openInUnpacker(_ archive: URL?) throws {
    let result = run("/usr/bin/open", ["-a", bundle.path] + (archive.map { [$0.path] } ?? []))
    try require(result.status == 0, "open: \(result.output)")
    let app = try awaitState("\(unpackerName) did not start", timeout: 60) {
        NSRunningApplication.runningApplications(withBundleIdentifier: "com.stokaro.arcforge.unpacker").first
    }
    if launched?.processIdentifier != app.processIdentifier {
        launched = app
        arcforge = AXUIElementCreateApplication(app.processIdentifier)
        AXUIElementSetMessagingTimeout(arcforge, 2)
    }
    app.activate()
    _ = try awaitState("\(unpackerName) did not become active") { foreground() ? true : nil }
    pause(1.5)
}

func startUnpacker(_ archive: URL) throws {
    try openInUnpacker(archive)
    _ = try awaitState("\(unpackerName) did not show \(archive.lastPathComponent)", timeout: 60) {
        archiveWindow().flatMap { text($0, "AXTitle") }?.contains(archive.lastPathComponent)
    }
    pause(1)
}

/// Fail when a menu has a command that writes, or a format or feature the
/// edition leaves out. Cut, Copy and Paste of the Edit menu are for text.
func requireAbsentInUnpacker(_ found: [String], _ place: String, entries: Bool = false) throws {
    var titles = ["New Archive…", "Add Files…", "Add Folder…", "New Folder", "Delete Selected", "Rename…", "Save",
                  "Save As…", "Move To…", "Move to Trash", "Repair Archive…", "Rebuild Volumes…", "Portable Cleanup…",
                  "Convert Filenames to UTF-8…", "ZIP Write Limits…", "macOS Metadata in Archives…", "Only Staged Changes"]
    if entries { titles += ["Cut", "Copy", "Paste", "Delete"] }
    let left = found.filter { title in titles.contains { title == $0 || title.hasPrefix($0 + " [") } }
    try require(left.isEmpty, "\(place) has \(left)")
    for part in ["preset", "update from", "freshen", "synchronize", "by filter", "password", "upgrade", "buy", "7z", "RAR"] {
        try require(!found.contains { $0.localizedCaseInsensitiveContains(part) }, "\(place) has \(part): \(found)")
    }
}

func captureUnpackerEmptyWindow() throws {
    try openInUnpacker(nil)
    let window = try awaitState("\(unpackerName) shows no window") { archiveWindow() }
    pause(1)
    let offered = buttons(window)
    record("started without an archive", keys: "", ["buttons": offered])
    try shoot("01-empty-window", window: window)
    try require(offered.contains("Open Archive…") && !offered.contains("New Archive…"),
                "The empty window offers \(offered)")
}

func captureUnpackerWindow() throws {
    pause(2)
    try press(Key.down)
    record("selected in the archive list", keys: "Down")
    guard let window = archiveWindow() else { throw Failure("The archive is closed") }
    report["\(look)_toolbar"] = toolbarItem { role($0) == "AXToolbar" }.map(outline)
    try shoot("02-zip-archive", window: window)
    for title in ["File", "Edit", "View", "Go", "Window"] {
        let (menu, _) = try openMenu(title)
        let items = descendants(menu).filter { role($0) == "AXMenuItem" }
        let autoFill = title == "Edit" ? elements(menu).first { text($0, "AXTitle") == "AutoFill" } : nil
        // AppKit inserts Passwords inside AutoFill for text fields. Check all
        // the archive commands, including any password items elsewhere.
        let systemPasswords = autoFill.flatMap { submenu in
            descendants(submenu).first { role($0) == "AXMenuItem" && text($0, "AXTitle") == "Passwords…" }
        }
        let commands = items.filter { item in
            systemPasswords.map { !CFEqual($0, item) } ?? true
        }.compactMap { text($0, "AXTitle") }
        let found = items.compactMap { text($0, "AXTitle") }
        record("read \(title) with its submenus", keys: "",
               ["items": found, "system_autofill_passwords": systemPasswords != nil])
        for _ in 0..<4 where highlighted(headings()) != nil || bounds(menu) != nil { try press(Key.escape) }
        pause(0.4)
        try requireAbsentInUnpacker(commands, title)
    }
}

func captureUnpackerMenus() throws {
    for (index, title) in [unpackerName, "File", "Edit", "Help"].enumerated() {
        let (menu, how) = try openMenu(title)
        let found = lines(menu)
        let frame = bounds(menu) ?? display
        record("opened \(title)", keys: how, ["items": found, "menu_points": [frame.width, frame.height]])
        let area = CGRect(x: 0, y: 0, width: max(760, frame.maxX + 40), height: max(420, frame.maxY + 30))
        let name = index == 0 ? "application" : title.lowercased()
        try require(shoot(String(format: "%02d-menu-%@", 3 + index, name), area: area), "\(title) was not captured")
        for _ in 0..<4 where highlighted(headings()) != nil || bounds(menu) != nil { try press(Key.escape) }
        pause(0.4)
        try requireAbsentInUnpacker(found, title)
        let titles = found.map { $0.components(separatedBy: " [").first ?? $0 }
        if index == 0 {
            for wanted in ["About \(unpackerName)", "Hide \(unpackerName)", "Quit \(unpackerName)"] {
                try require(titles.contains(wanted), "The application menu has no \(wanted): \(found)")
            }
        }
        if title == "Help" {
            for wanted in ["\(unpackerName) Help", "Create Archives with ArcForge"] {
                try require(titles.contains(wanted), "Help has no \(wanted): \(found)")
            }
        }
    }
}

func captureUnpackerContextMenu() throws {
    try captureFreeContextMenu(numberedFrom: 7) { found, place in
        try requireAbsentInUnpacker(found, place, entries: true)
    }
}

/// Space previews the selected file.
func captureUnpackerPreview() throws {
    for _ in 0..<8 where focused().flatMap(label)?.contains("Captions") != true { try press(Key.down) }
    try require(focused().flatMap(label)?.contains("Captions") == true, "Down did not reach Captions.txt")
    let before = elements(arcforge, "AXWindows")
    try press(Key.space)
    let preview = try awaitState("Space showed no preview") {
        elements(arcforge, "AXWindows").first { window in !before.contains { CFEqual($0, window) } }
    }
    pause(1.5)
    record("previewed Captions.txt", keys: "Down, Space", ["title": text(preview, "AXTitle") ?? ""])
    _ = shoot("09-preview", area: union([archiveWindow(), preview]))
    try press(Key.escape)
    pause(0.8)
}

func captureUnpackerSettings() throws {
    let window = try openSettings()
    let pages = node("pages", in: window).map { elements($0, "AXRows").map { cells($0).joined(separator: " ") } } ?? []
    record("opened Settings", keys: "Command-Comma", ["pages": pages])
    try shoot("10-settings-pages", window: window)
    _ = try select("Formats", in: window, table: "pages")
    pause(0.6)
    record("showed Formats", keys: "Down", ["texts": texts(window)])
    try shoot("11-settings-formats", window: window)
    try closeForm("ArcForgeSettings", archive: photos)
    for page in ["Creating and Saving", "Passwords", "Filters", "Presets"] {
        try require(!pages.contains(page), "Settings has \(page): \(pages)")
    }
}

/// Extract All into a folder chosen in the panel, and wait for the files.
func captureUnpackerExtraction() throws {
    let destination = output.appendingPathComponent("extracted-\(look)", isDirectory: true)
    try FileManager.default.createDirectory(at: destination, withIntermediateDirectories: true)
    try press(Key.r, .maskCommand)
    // The panel of a sandboxed application belongs to another process, and
    // accessibility may not show it as a sheet.
    let sheet = try? awaitState("Extract All did not ask for a folder", timeout: 5) { sheets(archiveWindow()).first }
    pause(1.5)
    try press(Key.g, [.maskCommand, .maskShift])
    pause(0.7)
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(destination.path, forType: .string)
    try press(Key.v, .maskCommand)
    pause(0.7)
    try press(Key.enter)
    pause(1.5)
    _ = shoot("12-extract-destination", area: union([archiveWindow(), sheet]))
    try press(Key.enter)
    record("chose the folder", keys: "Command-R, Shift-Command-G, Command-V, Return, Return", ["panel_is_a_sheet": sheet != nil])
    func extracted() -> [String] {
        let walk = FileManager.default.enumerator(atPath: destination.path)
        return (walk?.allObjects as? [String] ?? []).filter { $0.hasSuffix(".txt") }.sorted()
    }
    let deadline = Date().addingTimeInterval(60)
    while extracted().count < 4 {
        try require(Date() < deadline, "The extraction did not end: \(extracted())")
        pause(0.7)
        if !sheets(archiveWindow()).isEmpty { try press(Key.enter) }
    }
    pause(1)
    for _ in 0..<3 where !sheets(archiveWindow()).isEmpty { try press(Key.enter); pause(0.7) }
    record("extracted", keys: "Return", ["files": extracted()])
}

func captureUnpackerAbout() throws {
    let before = elements(arcforge, "AXWindows")
    let (menu, how) = try openMenu(unpackerName)
    try highlight("About \(unpackerName)", in: menu)
    try press(Key.enter)
    let panel = try awaitState("About did not open") {
        elements(arcforge, "AXWindows").first { window in !before.contains { CFEqual($0, window) } }
    }
    pause(0.8)
    let said = texts(panel)
    record("opened About", keys: how + ", Down, Return", ["texts": said])
    try shoot("13-about", window: panel)
    try press(Key.w, .maskCommand)
    pause(0.8)
    try require(said.contains { $0.contains(unpackerName) }, "About does not name the application: \(said)")
}

func captureUnpackerTar() throws {
    try startUnpacker(tarGz)
    pause(1)
    try press(Key.down)
    guard let window = archiveWindow() else { throw Failure("The archive is closed") }
    record("opened a TAR archive in gzip", keys: "Down")
    try shoot("14-tar-gz-archive", window: window)
}

/// Open an archive the edition refuses while another one is open, and wait
/// for the window to say why.
func captureUnpackerRefusal(_ archive: URL, _ name: String, saying expected: String) throws {
    let before = elements(arcforge, "AXWindows")
    try openInUnpacker(archive)
    func said() -> [String] { elements(arcforge, "AXWindows").flatMap(texts).filter { $0.contains(expected) } }
    let found = try awaitState("Nothing says \(expected) for \(archive.lastPathComponent)", timeout: 30) {
        said().isEmpty ? nil : said()
    }
    pause(1)
    let windows = elements(arcforge, "AXWindows")
    let added = windows.filter { window in !before.contains { CFEqual($0, window) } }
    record("opened \(archive.lastPathComponent)", keys: "open -a", ["texts": found, "windows": windows.compactMap { text($0, "AXTitle") }])
    _ = shoot(name, area: union([archiveWindow()] + added.map { Optional($0) } + sheets(archiveWindow()).map { Optional($0) }))
    for _ in 0..<3 where !sheets(archiveWindow()).isEmpty || elements(arcforge, "AXWindows").count > before.count {
        try press(Key.escape)
        pause(0.6)
    }
}

/// The archives are unchanged. The caller lists the container afterward:
/// reading in the container of another application may ask for permission.
func checkUnpackerFiles() throws {
    report["arcforge_folder_outside_the_container"] = FileManager.default.fileExists(
        atPath: FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support/ArcForge").path)
    var after: [String: String] = [:]
    for archive in [photos, tarGz, sealed, rar] { after[archive.lastPathComponent] = digest(archive) }
    report["archives_after"] = after
    // The formats Launch Services offers the edition for.
    var opens: [String: Any] = [:]
    for identifier in ["public.zip-archive", "org.gnu.gnu-zip-tar-archive", "org.gnu.gnu-zip-archive", "public.tar-archive",
                       "com.rarlab.rar-archive", "org.7-zip.7-zip-archive", "public.bzip2-archive"] {
        opens[identifier] = UTType(identifier).map { type in
            NSWorkspace.shared.urlsForApplications(toOpen: type).contains { $0.standardizedFileURL.path == bundle.standardizedFileURL.path }
        } ?? "no such type"
    }
    report["unpacker_offered_for"] = opens
    try require(after == digests, "An archive changed: \(digests) and then \(after)")
}

func captureUnpacker() {
    stage("archives of the edition") { try makeUnpackerArchives() }
    for dark in [false, true] {
        quit()
        stage("system appearance") { try setDark(dark) }
        stage("empty window") { try captureUnpackerEmptyWindow() }
        quit()
        stage("start") { try startUnpacker(photos) }
        stage("window") { try captureUnpackerWindow() }
        stage("menus") { try captureUnpackerMenus() }
        stage("context menu") { try captureUnpackerContextMenu() }
        stage("preview") { try captureUnpackerPreview() }
        stage("Settings") { try captureUnpackerSettings() }
        stage("extraction") { try captureUnpackerExtraction() }
        stage("About") { try captureUnpackerAbout() }
        quit()
        stage("TAR.GZ") { try captureUnpackerTar() }
        stage("RAR") { try captureUnpackerRefusal(rar, "15-rar-refused", saying: "RAR") }
        stage("encrypted ZIP") { try captureUnpackerRefusal(sealed, "16-encrypted-zip-refused", saying: "encrypted") }
        write()
    }
    quit()
    stage("files") { try checkUnpackerFiles() }
    stage("system appearance") { try setDark(false) }
    write()
}

// MARK: -

func write() {
    report["steps"] = steps
    report["controls"] = audits
    report["failures"] = failures
    let bytes = try? JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
    try? bytes?.write(to: output.appendingPathComponent("report.json"))
}

try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
let futureSettings = environment["ARCFORGE_CAPTURE_FUTURE_SETTINGS"] == "1"
let settingsFile = home.appendingPathComponent("settings.json")
let settings = futureSettings
    ? #"{"schema_version":99,"appearance":"light","window":{"width":1180,"height":760}}"#
    : #"{"appearance":"system","window":{"width":1180,"height":760}}"#
let originalSettings = Data(settings.utf8)
try originalSettings.write(to: settingsFile)
if let path = environment["ARCFORGE_CAPTURE_PANE_COMMANDS"] {
    stage("View, keyboard and toolbar pane commands") {
        try setDark(environment["ARCFORGE_CAPTURE_APPEARANCE"] == "dark")
        try capturePaneCommands(URL(fileURLWithPath: path))
    }
    write()
    exit(failures.isEmpty ? 0 : 1)
}
if let path = environment["ARCFORGE_CAPTURE_CLI_LINK"] {
    stage("install, repair and remove the CLI from the app menu") {
        try setDark(environment["ARCFORGE_CAPTURE_APPEARANCE"] == "dark")
        try captureCliLink(URL(fileURLWithPath: path))
    }
    write()
    exit(failures.isEmpty ? 0 : 1)
}
if let path = environment["ARCFORGE_CAPTURE_RUNNING_ACTIVITY"] {
    stage("running test in Activity") {
        try setDark(environment["ARCFORGE_CAPTURE_APPEARANCE"] == "dark")
        try captureRunningTest(URL(fileURLWithPath: path))
    }
    write()
    exit(failures.isEmpty ? 0 : 1)
}
stage("system appearance") { try setDark(false) }
stage("archives") { try makeArchives() }
if futureSettings {
    let notice = "A newer ArcForge wrote these settings. Changes last until you quit."
    stage("settings from a newer version") {
        try start(photos)
        let archive = try awaitState("The archive window did not open") {
            archiveWindow().flatMap { window in
                text(window, "AXTitle")?.contains(photos.lastPathComponent) == true ? window : nil
            }
        }
        try verifyNewerSettingsNotice(notice, in: "01-status-notice", window: archive)
        let settingsWindow = try openSettings()
        try verifyNewerSettingsNotice(notice, in: "02-settings-notice", window: settingsWindow)
    }
    quit()
    stage("settings preserved") {
        let unchanged = try Data(contentsOf: settingsFile) == originalSettings
        report["settings_unchanged"] = unchanged
        try require(unchanged, "The newer settings file was changed")
    }
    write()
    exit(failures.isEmpty ? 0 : 1)
}
if freeEdition || unpacker {
    if freeEdition { captureEdition() } else { captureUnpacker() }
    for failure in failures { fputs(failure + "\n", stderr) }
    exit(failures.isEmpty ? 0 : 1)
}
stage("activity log") { try makeLog() }
for dark in [false, true] {
    quit()
    stage("system appearance") { try setDark(dark) }
    stage("start") { try start(photos) }
    stage("Settings") { try captureSettings() }
    stage("Activity") { try captureActivity() }
    stage("menus") { try captureMenus() }
    write()
}
quit()
stage("system appearance") { try setDark(false) }
// An application reads this setting when it starts.
defaults("write", "-g", "AppleKeyboardUIMode", "-int", "2")
stage("start") { try start(photos) }
stage("keyboard navigation") { try walkPages() }
// macOS 15 changes the default without a question.
if ProcessInfo.processInfo.operatingSystemVersion.majorVersion >= 26 {
    stage("default application of ZIP, kept") { try changeDefault("18-default-zip-kept", "ZIP", "zip", answers: "Keep") }
    stage("default application of TAR, one type kept") {
        try changeDefault("19-default-tar-partly-changed", "TAR", "tar", answers: "Use", "Keep", "Use")
    }
}
stage("default application of ZIP") { try changeDefault("20-default-zip-changed", "ZIP", "zip", answers: "Use") }
stage("default application of TAR") { try changeDefault("21-default-tar-changed", "TAR", "tar", answers: "Use") }
quit()
stage("Move menu") { try useMoveMenu() }
quit()
defaults("delete", "-g", "AppleKeyboardUIMode")
write()
for failure in failures { fputs(failure + "\n", stderr) }
exit(failures.isEmpty ? 0 : 1)
