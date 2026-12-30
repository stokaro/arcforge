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
// With "unpacker" it captures ArcForge Unpacker (#643): the empty
// window, a ZIP and a TAR.GZ archive, the menus, Settings, a preview,
// Extract All and Extract Selected, About, and unsupported-format alerts.
// Launch Services starts it, as Finder does, because the App Sandbox does
// not let it read a path from its command line.
//
// Set ARCFORGE_TEXTEDIT_REPLAY to the compiled TextEdit input driver for
// the editor, path and recovery modes, which edit a private copy.
// Usage: capture_macos_settings_activity ARCFORGE_APP OUTPUT_DIRECTORY [MODE]
// Modes: free-edition, unpacker, app-store-recents, app-store-editor,
// app-store-extraction, app-store-favorites, app-store-handoff, app-store-recovery,
// app-store-association, app-store-split-zip, app-store-keychain, app-store-clipboard,
// app-store-update, app-store-finder-drop, app-store-path, full-editor,
// app-store-nested, app-store-denied-save, app-store-create, app-store-formats,
// app-store-previews, app-store-not-archives, app-store-purchases, app-store-listing-paid, app-store-listing-free.
// Run it only on a disposable hosted runner: it drives the real desktop and
// changes its appearance, keyboard settings and default applications.
// Set ARCFORGE_CAPTURE_CONCURRENCY=1 to choose one worker, restart and choose three.
// Set ARCFORGE_CAPTURE_WRITER to the path of tests/fixtures/7z-writer-settings.json
// to edit a saved 7z preset and verify the saved thread count.
//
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
let unpackerContrast = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "unpacker-contrast"
let unpacker = unpackerContrast || (CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "unpacker")
let fullEditor = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "full-editor"
let appStorePath = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-path"
let appStoreRecents = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-recents"
let appStoreEditor = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-editor"
let appStoreExtraction = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-extraction"
let appStoreClipboard = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-clipboard"
let appStoreUpdate = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-update"
let appStoreFinderDrop = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-finder-drop"
let appStoreNested = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-nested"
let appStoreDeniedSave = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-denied-save"
let appStoreFavorites = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-favorites"
let appStoreHandoff = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-handoff"
let appStoreRecovery = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-recovery"
let appStoreAssociation = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-association"
let appStoreSplitZip = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-split-zip"
let appStoreKeychain = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-keychain"
let appStoreCreation = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-create"
let appStoreFormats = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-formats"
let appStorePurchases = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-purchases"
let appStoreNotArchives = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-not-archives"
let appStorePreviews = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-previews"
let listingPaid = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-listing-paid"
let listingFree = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "app-store-listing-free"
let listingCapture = listingPaid || listingFree
let packagedReplay = fullEditor || appStorePath || appStoreRecents || appStoreEditor || appStoreExtraction || appStoreFavorites
    || appStoreHandoff || appStoreRecovery || appStoreAssociation || appStoreSplitZip || appStoreKeychain
    || appStoreClipboard || appStoreUpdate || appStoreFinderDrop || appStoreNested || appStoreDeniedSave
    || appStoreCreation || appStoreFormats || appStorePreviews || appStoreNotArchives
    || appStorePurchases
try require(freeEdition || unpacker || packagedReplay || listingCapture || CommandLine.arguments.count == 3,
            "Pass ArcForge.app, an output directory, and any capture mode")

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
/// The packaged application that Launch Services starts.
var launched: NSRunningApplication?
var arcforge = AXUIElementCreateSystemWide()
var look = "light"
var part = "start"
var steps: [[String: Any]] = []
var audits: [String: Any] = [:]
var failures: [String] = []
var listingFailureArea: CGRect?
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
        var entry: [String: Any] = ["appearance": look, "part": name, "error": String(describing: error)]
        if !appStoreKeychain {
            entry["focus"] = describe(focused())
            if listingCapture {
                if let frame = listingFailureArea {
                    let rectangle = [frame.minX, frame.minY, frame.width, frame.height].map { String(Int($0)) }.joined(separator: ",")
                    _ = shoot("failure-\(failures.count)", arguments: ["-R" + rectangle])
                }
            } else {
                _ = shoot("failure-\(failures.count)", area: display)
            }
        }
        steps.append(entry)
    }
}

// MARK: Keyboard

enum Key {
    static let tab: CGKeyCode = 48, space: CGKeyCode = 49, enter: CGKeyCode = 36, escape: CGKeyCode = 53
    static let up: CGKeyCode = 126, down: CGKeyCode = 125, left: CGKeyCode = 123, right: CGKeyCode = 124
    static let comma: CGKeyCode = 43, period: CGKeyCode = 47, zero: CGKeyCode = 29
    static let one: CGKeyCode = 18, f2: CGKeyCode = 120, equals: CGKeyCode = 24
    static let f: CGKeyCode = 3, g: CGKeyCode = 5, o: CGKeyCode = 31, q: CGKeyCode = 12, r: CGKeyCode = 15, t: CGKeyCode = 17
    static let a: CGKeyCode = 0, v: CGKeyCode = 9, w: CGKeyCode = 13, s: CGKeyCode = 1, n: CGKeyCode = 45, z: CGKeyCode = 6, c: CGKeyCode = 8
}

let modifiers: [(CGEventFlags, CGKeyCode)] = [(.maskControl, 59), (.maskAlternate, 58), (.maskShift, 56), (.maskCommand, 55)]

func processIdentifier() -> pid_t { launched?.processIdentifier ?? application.processIdentifier }
func running() -> Bool { launched.map { !$0.isTerminated } ?? application.isRunning }

func foreground() -> Bool {
    running() && NSWorkspace.shared.frontmostApplication?.processIdentifier == processIdentifier()
}

/// Press a key with its modifiers as key events of their own, as a keyboard
/// sends them.
func press(_ code: CGKeyCode, _ flags: CGEventFlags = [], text: String? = nil,
           inApplication bundleIdentifier: String? = nil) throws {
    let active = bundleIdentifier.map { NSWorkspace.shared.frontmostApplication?.bundleIdentifier == $0 } ?? foreground()
    try require(active, "The expected application is not in front")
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
    guard let window else { return [] }
    let attached = elements(window, "AXSheets")
    return attached.isEmpty ? elements(window).filter { role($0) == "AXSheet" } : attached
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
    if appStorePurchases && text(window, "AXTitle") == "ArcForge Pro and Ultimate" {
        // A window-only screenshot also captures the part outside the display.
        try require(display.contains(frame), "The purchase window extends beyond the display: \(frame) in \(display)")
    }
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

func verifyWorkspaceNotice(_ notice: String, in name: String, window: AXUIElement) throws {
    try shoot(name, window: window)
    if texts(window).contains(notice) {
        record("verified \(name)", keys: "", ["notice_observed_by": "Accessibility"])
        return
    }

    // The workspace can paint the notice before its equivalent static text
    // has reached the accessibility tree. Verify the captured pixels directly.
    let text = try capturedText(name)
    try require(text.contains(notice), "The capture for \(name) did not show the notice")
    record("verified \(name)", keys: "", ["notice_observed_by": "Vision"])
}

func capturedText(_ name: String) throws -> String {
    let file = output.appendingPathComponent("\(name)-\(look).png")
    guard let source = CGImageSourceCreateWithURL(file as CFURL, nil),
          let screenshot = CGImageSourceCreateImageAtIndex(source, 0, nil)
    else { throw Failure("Could not read the capture for \(name)") }
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.minimumTextHeight = 0.005
    try VNImageRequestHandler(cgImage: screenshot, options: [:]).perform([request])
    let lines = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }
    return lines.joined(separator: " ").split(whereSeparator: \.isWhitespace).joined(separator: " ")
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

func start(_ archive: URL?, from source: URL = bundle, overriding overrides: [String: String] = [:]) throws {
    application = Process()
    application.executableURL = source.appendingPathComponent("Contents/MacOS/arcforge")
    application.arguments = archive.map { [$0.path] } ?? []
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
    _ = try awaitState("ArcForge did not show \(archive?.lastPathComponent ?? "the empty workspace")", timeout: 60) {
        guard let archive else { return archiveWindow().map { _ in true } }
        return archiveWindow().flatMap { text($0, "AXTitle") }?.contains(archive.lastPathComponent) == true ? true : nil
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
    let link = bin.appendingPathComponent("afc")
    let original = account.appendingPathComponent("ArcForge.app")
    let moved = account.appendingPathComponent("Editor's ArcForge.app")
    try files.copyItem(at: bundle, to: original)
    let environment = ["HOME": account.path, "PATH": "/usr/bin:/bin"]
    let install = "Install Command-Line Tool…", remove = "Remove Command-Line Tool…"

    func alert(_ action: String, _ detail: String) throws -> AXUIElement {
        try awaitState("No alert for \(action) with \(detail)") {
            elements(arcforge, "AXWindows").first { window in
                buttons(window).contains(action) && texts(window).joined(separator: " ").contains(detail)
            }
        }
    }

    func choose(_ title: String, picture: Bool = false, reinstall: Bool = false) throws {
        let (menu, how) = try openMenu("ArcForge")
        let commands = lines(menu).filter { $0.contains("Command-Line Tool") }
        try require(commands == [title], "Unexpected command-line menu items \(commands)")
        if picture {
            try highlight(title, in: menu)
            record("selected \(title)", keys: how + ", Down, Return")
            let frame = bounds(menu) ?? display
            let area = CGRect(x: 0, y: 0, width: frame.maxX + 30, height: frame.maxY + 25)
            try require(shoot("01-command-menu", area: area), "Could not capture the ArcForge menu")
            try press(Key.enter)
        } else {
            // After a modal alert, a reopened menu can receive Down before
            // the highlight is observable. Invoke the enabled item by name.
            guard let item = elements(menu).first(where: {
                text($0, "AXTitle") == title && text($0, "AXEnabled") == "1"
            }) else { throw Failure("No enabled command for \(title)") }
            AXUIElementSetMessagingTimeout(item, 1)
            AXUIElementPerformAction(item, "AXPress" as CFString)
            record("selected \(title)", keys: how + ", AXPress")
        }
        if reinstall {
            try pressButton("Install or Repair…", in: alert("Install or Repair…", "/usr/local/bin"))
        }
        let question = try alert("Only for Me", title == install || reinstall
                                 ? "install the command-line tool" : "remove the command-line tool")
        try require(buttons(question).contains("All Users…") && buttons(question).contains("Cancel"),
                    "No system or cancel option")
        if picture { try shoot("02-location", window: question) }
        try pressButton("Only for Me", in: question)
    }

    func checkUserLink(_ window: AXUIElement) throws {
        let detail = texts(window).joined(separator: " ")
        try require(detail.contains("~/.local/bin/afc") && !detail.contains(account.path),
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
        let cli = app.appendingPathComponent("Contents/MacOS/afc").resolvingSymlinksInPath()
        try require(target == cli.path, "The link does not name this app's CLI")
        let path = "PATH=\(bin.path):/usr/bin:/bin"
        let version = run("/usr/bin/env", ["-i", "HOME=\(account.path)", path, "/bin/zsh", "-f", "-c", "afc --version"])
        let direct = run(cli.path, ["--version"])
        try require(version.status == 0 && direct.status == 0 && !version.output.isEmpty && direct.output == version.output,
                    "The fresh shell did not run the bundled tool")
        record("ran afc --version from a fresh zsh", keys: "", ["version": version.output])
    }

    try start(archive, from: original, overriding: environment)
    defer { quit() }
    let first = try awaitState("The document window disappeared") { archiveWindow() }
    try shoot("00-path-bar", window: first)
    try choose(install, picture: true)
    try reportAndClose("isn’t on ArcForge’s PATH", picture: "03-installed")
    try checkShell(original)
    try choose(remove, reinstall: true)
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
    // Another afc is named and left alone; the report gives the full path
    // of the program in the app, which works without a link.
    let conflict = try alert("OK", "doesn’t replace it")
    let bundled = moved.appendingPathComponent("Contents/MacOS/afc").path
    let said = texts(conflict).joined(separator: " ")
    try require(said.contains("~/.local/bin/afc") && said.contains(bundled),
                "The conflict should name the other afc and the program in the app")
    try shoot("06-conflict", window: conflict)
    try pressButton("OK", in: conflict)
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

func openMenu(_ title: String, keyboardFirst: Bool = true) throws -> (menu: AXUIElement, how: String) {
    var how = "Control-F2, Right, Down"
    if keyboardFirst { try press(Key.f2, [.maskControl, .maskSecondaryFn]) }
    if keyboardFirst, (try? awaitState("menu bar", timeout: 2) { highlighted(headings()) }) != nil {
        for _ in 0..<12 where highlighted(headings()).flatMap({ text($0, "AXTitle") }) != title { try press(Key.right) }
        try press(Key.down)
    } else {
        how = keyboardFirst ? "AXPress, as Control-F2 does nothing on this runner" : "AXPress"
        guard let heading = headings().first(where: { text($0, "AXTitle") == title }) else { throw Failure("\(title) is not in the menu bar") }
        // The call returns only when the menu closes, or at its time limit.
        AXUIElementSetMessagingTimeout(heading, 0.5)
        AXUIElementPerformAction(heading, "AXPress" as CFString)
    }
    let menu = try awaitState("The \(title) menu did not open") {
        headings().first { text($0, "AXTitle") == title }.flatMap { elements($0).first }.flatMap { bounds($0) == nil ? nil : $0 }
    }
    pause(0.6)
    return (menu, how)
}

/// Move the pointer to an item of an open menu, unless it is there already.
/// A menu taller than the screen scrolls under the pointer and moves the item.
func point(at item: AXUIElement, from last: CGPoint?) -> CGPoint? {
    guard let frame = bounds(item) else { return last }
    let center = CGPoint(x: frame.midX, y: frame.midY)
    if center != last {
        CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: center, mouseButton: .left)?
            .post(tap: .cghidEventTap)
    }
    return center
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
    for (index, title) in ["File", "Edit", "View", "Go", "Archive", "Window", "Help"].enumerated() {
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
    let tool = bundle.appendingPathComponent("Contents/MacOS/afc").path
    for arguments in [["preset", "import", preset.path], ["preset", "default", "Weekly 7z"]] {
        let result = run("/usr/bin/env", ["ARCFORGE_PORTABLE_HOME=\(home.path)", tool] + arguments)
        try require(result.status == 0, "afc \(arguments): \(result.output)")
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
    for part in ["preset", "update from", "freshen", "synchronize", "by filter", "upgrade", "buy", "ultimate",
                 "add files", "add folder", "new folder", "delete selected", "portable cleanup", "repair archive",
                 "rebuild volumes", "convert archive", "staged"] {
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

/// The summary is the accessible name of the disclosure triangle.
func fileSummary(_ root: AXUIElement, _ expected: String) -> AXUIElement? {
    descendants(root).first { node in
        ["AXDescription", "AXTitle", "AXValue"].contains { key in
            text(node, key)?.contains(expected) == true
        }
    }
}

func hasFileSummary(_ root: AXUIElement, _ expected: String) -> Bool {
    fileSummary(root, expected) != nil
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
    for title in ["File", "Edit", "View", "Go", "Archive", "Window"] {
        let (menu, _) = try openMenu(title)
        let found = descendants(menu).filter { role($0) == "AXMenuItem" }.compactMap { text($0, "AXTitle") }
        record("read \(title) with its submenus", keys: "", ["items": found])
        for _ in 0..<4 where highlighted(headings()) != nil || bounds(menu) != nil { try press(Key.escape) }
        pause(0.4)
        try requireAbsent(found, title)
        // Rename… in File is for the file of the archive, and stays.
        try require(title != "Edit" || !found.contains("Rename…"), "Edit has Rename")
        try require(title != "File" || !found.contains { ["Save", "Save As…"].contains($0) }, "File has Save: \(found)")
    }
}

func openRowContextMenu(_ row: AXUIElement) throws -> (AXUIElement, CGPoint) {
    guard let frame = bounds(row) else { throw Failure("The archive row is not visible") }
    let point = CGPoint(x: frame.minX + min(120, frame.width / 2), y: frame.midY)
    clickRow(at: point, kinds: [.mouseMoved, .rightMouseDown, .rightMouseUp], button: .right)
    return (try awaitState("The row has no context menu") { rowContextMenu(at: point) }, point)
}

func clickRow(at point: CGPoint, kinds: [CGEventType], button: CGMouseButton) {
    for kind in kinds {
        CGEvent(mouseEventSource: CGEventSource(stateID: .hidSystemState), mouseType: kind, mouseCursorPosition: point, mouseButton: button)?
            .post(tap: .cghidEventTap)
        pause(0.1)
    }
}

func rowContextMenu(at point: CGPoint) -> AXUIElement? {
    // A context menu is not among the children of the application, so look
    // for it where it opened: below and to the right of the pointer.
    var found: AXUIElement?
    guard AXUIElementCopyElementAtPosition(arcforge, Float(point.x + 30), Float(point.y + 20), &found) == .success else { return nil }
    for _ in 0..<6 where found.map(role) != "AXMenu" { found = found.flatMap { element($0, "AXParent") } }
    return found.flatMap { role($0) == "AXMenu" && bounds($0) != nil ? $0 : nil }
}

func captureFreeContextMenu(numberedFrom first: Int = 9,
                            check: ([String], String) throws -> Void = requireAbsent) throws {
    guard let row = focused() else { throw Failure("No row has the keyboard") }
    let (menu, point) = try openRowContextMenu(row)
    pause(0.5)
    let found = lines(menu)
    record("opened the context menu of a row", keys: "a right click", ["items": found])
    _ = shoot(String(format: "%02d-context-menu", first), area: union([archiveWindow(), menu]))
    for _ in 0..<4 where rowContextMenu(at: point) != nil { try press(Key.escape); pause(0.5) }
    try check(found, "The context menu")
    try require(!found.contains { $0.hasPrefix("Rename") || $0.hasPrefix("Cut") }, "The context menu renames or moves: \(found)")
    let (extract, how) = try openToolbarMenu("Extract") { label($0) == "Extract" && !["AXMenuItem", "AXMenu"].contains(role($0)) }
    let offered = lines(extract)
    record("opened the Extract menu of the toolbar", keys: how, ["items": offered])
    _ = shoot(String(format: "%02d-toolbar-extract-menu", first + 1), area: union([archiveWindow(), extract]))
    for _ in 0..<4 where popUp() != nil { try press(Key.escape) }
    // Control-F5 leaves the keyboard in the toolbar. After the click the
    // pointer goes away, so that no tooltip is in the next pictures.
    clickRow(at: point, kinds: [.leftMouseDown, .leftMouseUp], button: .left)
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

/// The pages of New Archive in the free edition. Nothing is written.
func captureFreeNewArchive() throws {
    let (file, how) = try openMenu("File")
    try highlight("New Archive…", in: file)
    try press(Key.enter)
    record("chose New Archive…", keys: how + ", Down, Return")
    let notes = fixtures.appendingPathComponent("Meeting notes.txt")
    try Data("Monday: pack the photos of the trip.\n".utf8).write(to: notes)
    func assistant() -> AXUIElement? { sheets(archiveWindow()).first }
    let sheet = try awaitState("New Archive shows nothing") {
        assistant().flatMap { buttons($0).contains("Add Files…") ? $0 : nil }
    }
    try pressButton("Add Files…", in: sheet)
    _ = try awaitState("Add Files… did not show the panel") { sheets(sheet).first }
    try press(Key.g, [.maskCommand, .maskShift])
    pause(1)
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(notes.path, forType: .string)
    try press(Key.v, .maskCommand)
    pause(1)
    try press(Key.enter)
    pause(1)
    try press(Key.enter)
    _ = try awaitState("New Archive did not take the file") {
        sheets(sheet).isEmpty && hasFileSummary(sheet, "1 file, ") ? true : nil
    }
    try require(!buttons(sheet).contains("Continue"), "The simple form opened in steps")
    _ = shoot("12-new-archive-simple", area: union([archiveWindow(), sheet]))
    try pressButton("More Options", in: sheet)
    _ = try awaitState("The Files page did not open") { buttons(sheet).contains("Continue") ? true : nil }
    _ = shoot("12-new-archive-files", area: union([archiveWindow(), sheet]))
    var said: [String] = []
    for (step, picture) in [("Purpose", "13-new-archive-purpose"), ("Compression", nil), ("Save", "13b-new-archive-save")] {
        try pressButton("Continue", in: sheet)
        let page = texts(sheet)
        said += page
        record("New Archive at \(step)", keys: "", ["buttons": buttons(sheet), "texts": page])
        if let picture { _ = shoot(picture, area: union([archiveWindow(), sheet])) }
    }
    try pressButton("Cancel", in: sheet)
    _ = try awaitState("New Archive did not close") { sheets(archiveWindow()).isEmpty ? true : nil }
    for part in ["preset", "upgrade", "buy", "encrypt", "password", "recovery", "Several parts", "RAR", "7z"] {
        try require(!said.contains { $0.localizedCaseInsensitiveContains(part) }, "New Archive speaks of \(part): \(said)")
    }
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
    try require(said.contains { $0.contains("GitHub release · Free") }, "About does not name the edition: \(said)")
}

/// A RAR is named with the level that opens it. Nothing calls it damaged, and
/// the file stays as it is.
func captureFreeRar() throws {
    quit()
    let archive = fixtures.appendingPathComponent("Field Data.rar")
    if !FileManager.default.fileExists(atPath: archive.path) {
        let source = URL(fileURLWithPath: "tests/fixtures/rars/rar50/multifile.rar")
        try FileManager.default.copyItem(at: source, to: archive)
    }
    let before = digest(archive)
    try start(photos)
    try press(Key.o, .maskCommand)
    pause(1)
    try chooseSandboxPath(archive)
    let alert = try awaitState("Nothing says which level opens the RAR", timeout: 30) {
        elements(arcforge, "AXWindows").flatMap(sheets).first { texts($0).contains { $0.contains("opens with ArcForge Pro") } }
    }
    let said = texts(alert)
    record("opened a RAR archive", keys: "Command-O", ["texts": said, "buttons": buttons(alert)])
    _ = shoot("15-rar-needs-pro", area: union([archiveWindow(), alert]))
    try require(said.contains { $0.contains("The format of this file is RAR") }, "The alert does not name the format: \(said)")
    try require(buttons(alert).contains("About ArcForge Pro"), "The alert does not lead to the page about the levels: \(buttons(alert))")
    for part in ["damaged", "buy", "Try Free"] {
        try require(!said.contains { $0.localizedCaseInsensitiveContains(part) }, "The alert says \(part): \(said)")
    }
    try press(Key.escape)
    _ = try awaitState("Escape did not close the alert") { sheets(archiveWindow()).isEmpty ? true : nil }
    try require(digest(archive) == before, "The RAR changed")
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

// MARK: ArcForge Unpacker

let tarGz = fixtures.appendingPathComponent("Field Notes.tar.gz")
let sealed = fixtures.appendingPathComponent("Sealed Letters.zip")
let rar = fixtures.appendingPathComponent("Field Data.rar")
let pdfArchive = fixtures.appendingPathComponent("Documents.zip")
let lockedPDF = URL(fileURLWithPath: "tests/fixtures/pdf/aes-256.pdf")
let unpackerAliases = [
    (file: "Trip Photos.dat", entry: "Captions.txt", scene: "17-renamed-zip"),
    (file: "Station Notes.tgz", entry: "Route.txt", scene: "18-tgz-archive"),
    (file: "Route Plan.zip", entry: "Route.txt", scene: "19-renamed-tar-gz"),
]
let unpackerRefusals = [
    (file: "Plain Notes.tar.gz", reason: "is in the tar format", scene: "20-raw-tar-refused"),
    (file: "Compressed Note.tgz", reason: "is compressed with gzip and holds no TAR archive",
     scene: "21-gzip-stream-refused"),
    (file: "Packed Notes.tar.bz2", reason: "is in the bzip2 format", scene: "22-bzip2-tar-refused"),
    (file: "Packed Data.zip", reason: "is in the 7-Zip format", scene: "23-seven-zip-refused"),
    (file: "Postcards.zip", reason: "is in the RAR format", scene: "26-renamed-rar"),
    (file: "Unrecognized.kwj", reason: "is in the KWAJ format", scene: "27-no-referral"),
]
let unpackerInputs = [photos, tarGz, sealed, rar, pdfArchive]
    + (unpackerAliases.map(\.file) + unpackerRefusals.map(\.file)).map { fixtures.appendingPathComponent($0) }
let unpackerName = "ArcForge Unpacker"
var digests: [String: String] = [:]

func digest(_ file: URL) -> String {
    run("/usr/bin/shasum", ["-a", "256", file.path]).output.split(separator: " ").first.map(String.init) ?? ""
}

/// Synthetic notes shared by the free edition replay and the listing capture.
func makeUnpackerNotesArchives(_ formats: [String: String]) throws {
    let source = """
    import io, sys, tarfile
    from pathlib import Path
    folder = Path(sys.argv[1])
    for name, mode in zip(sys.argv[2::2], sys.argv[3::2]):
        with tarfile.open(folder / name, mode) as archive:
            for name, text in [("Notes/Day 1.txt", "Met at the station at nine.\\n"),
                               ("Notes/Day 2.txt", "Rain all day; read in the library.\\n"),
                               ("Route.txt", "Lisbon, Porto, Braga.\\n")]:
                data = text.encode()
                info = tarfile.TarInfo(name)
                info.size, info.mtime, info.mode = len(data), 1773480360, 0o644
                archive.addfile(info, io.BytesIO(data))
    """
    let arguments = formats.sorted(by: { $0.key < $1.key }).flatMap { [$0.key, $0.value] }
    let result = run("/usr/bin/python3", ["-I", "-c", source, fixtures.path] + arguments)
    try require(result.status == 0, "Could not make the notes archives: \(result.output)")
}

/// Format fixtures for the Unpacker replay.
func makeUnpackerArchives() throws {
    try makeUnpackerNotesArchives([tarGz.lastPathComponent: "x:gz",
                                   "Plain Notes.tar.gz": "x", "Packed Notes.tar.bz2": "x:bz2"])
    let source = """
    import gzip, shutil, sys, zipfile
    from pathlib import Path
    folder = Path(sys.argv[1])
    for original, alias in [("Trip Photos.zip", "Trip Photos.dat"),
                            ("Field Notes.tar.gz", "Station Notes.tgz"),
                            ("Field Notes.tar.gz", "Route Plan.zip")]:
        shutil.copyfile(folder / original, folder / alias)
    (folder / "Compressed Note.tgz").write_bytes(gzip.compress(b"Only text.\\n", mtime=0))
    seven_zip = Path("tests/fixtures/7zip-26.06-stored.hex")
    (folder / "Packed Data.zip").write_bytes(bytes.fromhex(seven_zip.read_text()))
    (folder / "Unrecognized.kwj").write_bytes(bytes.fromhex("4b 57 41 4a 88 f0 27 d1"))
    with zipfile.ZipFile(folder / "Documents.zip", "x") as archive:
        archive.writestr(zipfile.ZipInfo("Overview.pdf", (2026, 3, 14, 9, 26, 0)), Path(sys.argv[2]).read_bytes())
    from scripts.update_conformance_manifest import source_bytes
    (folder / "Sealed Letters.zip").write_bytes(source_bytes('tests/fixtures/zip-method-corpus.hex#7zip-aes256.zip'))
    """
    let result = run("/usr/bin/python3", ["-B", "-c", source, fixtures.path, lockedPDF.path])
    try require(result.status == 0, "The archives were not made: \(result.output)")
    try FileManager.default.copyItem(at: URL(fileURLWithPath: "tests/fixtures/rars/rar50/multifile.rar"), to: rar)
    try FileManager.default.copyItem(at: rar, to: fixtures.appendingPathComponent("Postcards.zip"))
    for archive in unpackerInputs { digests[archive.lastPathComponent] = digest(archive) }
    try require(digests.count == unpackerInputs.count && digests.values.allSatisfy { !$0.isEmpty },
                "A format fixture was not written or could not be hashed")
    report["archives_before"] = digests
}

/// Open a file, or only the application, as Finder does.
func openInUnpacker(_ archive: URL?) throws {
    try openPackagedApplication("com.stokaro.arcforge.unpacker", name: unpackerName, archive: archive)
}

func openPackagedApplication(_ identifier: String, name: String, archive: URL? = nil) throws {
    let result = run("/usr/bin/open", ["-a", bundle.path] + (archive.map { [$0.path] } ?? []))
    try require(result.status == 0, "open: \(result.output)")
    let app = try awaitState("\(name) did not start", timeout: 60) {
        NSRunningApplication.runningApplications(withBundleIdentifier: identifier).first {
            $0.bundleURL?.resolvingSymlinksInPath().path == bundle.resolvingSymlinksInPath().path
        }
    }
    if launched?.processIdentifier != app.processIdentifier {
        launched = app
        arcforge = AXUIElementCreateApplication(app.processIdentifier)
        AXUIElementSetMessagingTimeout(arcforge, 2)
    }
    app.activate()
    _ = try awaitState("\(name) did not become active") { foreground() ? true : nil }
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

func checkUnpackerLink(_ window: AXUIElement) throws {
    let links = descendants(window).filter { role($0) == "AXLink" }
    let names = links.compactMap { label($0) ?? text($0, "AXValue") }
    report["empty_window_links"] = names
    try require(links.count == 1 && names == ["ArcForge creates ZIP files. Pro opens RAR and 7z. View in App Store"],
                "Expected one accessible ArcForge link in the empty window, found \(links.count): \(names)")
}

func captureUnpackerEmptyWindow() throws {
    try openInUnpacker(nil)
    let window = try awaitState("\(unpackerName) shows no window") { archiveWindow() }
    pause(1)
    let offered = buttons(window)
    try checkUnpackerLink(window)
    record("started without an archive", keys: "", ["buttons": offered])
    try shoot("01-empty-window", window: window)
    try require(offered.contains("Open Archive…") && !offered.contains("New Archive…"),
                "The empty window offers \(offered)")
}

/// Increase the content size with the same shortcut a user has. The display
/// backing scale stays unchanged. Require both the link and Open to fit.
func captureUnpackerZoom() throws {
    guard let window = archiveWindow(), let area = bounds(window) else {
        throw Failure("No empty window for the larger text check")
    }
    func linkFrame() -> CGRect? {
        descendants(window).first { role($0) == "AXLink" }.flatMap(bounds)
    }
    let initial = try awaitState("The link has no bounds", linkFrame)
    for _ in 0..<6 {
        try press(Key.equals, .maskCommand)
        pause(0.25)
    }
    let enlarged = try awaitState("The link did not grow from \(initial)") {
        linkFrame().flatMap { $0.height >= initial.height * 1.4 ? $0 : nil }
    }
    try checkUnpackerLink(window)
    guard let open = descendants(window).first(where: {
        role($0) == "AXButton" && label($0) == "Open Archive…"
    }).flatMap(bounds), area.contains(open), area.contains(enlarged), open.maxY < enlarged.minY else {
        throw Failure("The larger link or Open button does not fit in the empty window")
    }
    record("increased content size", keys: "Command-= six times",
           ["link_height_before": initial.height, "link_height_after": enlarged.height])
    try shoot("02-larger-text", window: window)
    try press(Key.zero, .maskCommand)
    _ = try awaitState("The original link size did not return") {
        linkFrame().flatMap { abs($0.height - initial.height) < 1 ? true : nil }
    }
}

func captureUnpackerWindow() throws {
    pause(2)
    try press(Key.down)
    record("selected in the archive list", keys: "Down")
    guard let window = archiveWindow() else { throw Failure("The archive is closed") }
    report["\(look)_toolbar"] = toolbarItem { role($0) == "AXToolbar" }.map(outline)
    try shoot("02-zip-archive", window: window)
    for title in ["File", "Edit", "View", "Go", "Archive", "Window"] {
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
        if title == "File" || title == "Help" {
            try require(titles.filter { $0 == "Create Archives with ArcForge" }.count == 1,
                        "\(title) must offer Create Archives with ArcForge once: \(found)")
        }
        if title == "Help" {
            let wanted = "\(unpackerName) Help"
            try require(titles.contains(wanted), "Help has no \(wanted): \(found)")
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
    // Return can be handled by the folder name editor or by a transient
    // pop-up. Wait for the short sheet and invoke its named action once.
    let form = try awaitState("Extract All did not show the short sheet") {
        currentPicker("More Options")
    }
    try require(texts(form).contains { $0.contains(destination.lastPathComponent) }
                && buttons(form).contains("Extract") && extracted().isEmpty,
                "The short form did not show the selected destination before extraction")
    try pressButton("Extract", in: form)
    let completion = try awaitState("Extract All did not show completion", timeout: 60) {
        // The completion sheet has Done and Copy Destination. Only the
        // earlier options sheet has Cancel, which currentPicker requires.
        sheets(archiveWindow()).first { panel in
            buttons(panel).contains("Done") && texts(panel).contains { $0.contains("Extraction complete") }
        }
    }
    try require(extracted().count == 4, "Expected four extracted files, got \(extracted())")
    try pressButton("Done", in: completion)
    let archiveFolder = "Trip Photos-extracted"
    let root = destination.appendingPathComponent(archiveFolder, isDirectory: true)
    let expected = ["Captions.txt": 900, "Lisbon/Alfama at dusk.txt": 4_200,
                    "Lisbon/Tram 28.txt": 3_100, "Porto/Ribeira.txt": 5_200]
    let entries = FileManager.default.enumerator(atPath: root.path)?.allObjects as? [String] ?? []
    try require(FileManager.default.contentsOfDirectory(atPath: destination.path) == [archiveFolder]
                && Set(entries) == Set(expected.keys).union(["Lisbon", "Porto"]),
                "Extract All wrote unexpected items: \(entries)")
    for (name, count) in expected {
        let line = Array((name + "\n").utf8)
        let bytes = Data((0..<count).map { line[$0 % line.count] })
        try require(Data(contentsOf: root.appendingPathComponent(name)) == bytes,
                    "Extract All wrote the wrong bytes for \(name)")
    }
    record("verified all four ZIP files", keys: "", ["files": expected.keys.sorted()])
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
    try require(said.contains { $0.contains(unpackerName) } && said.contains { $0.contains("Mac App Store · Unpacker") },
                "About does not name the application and edition: \(said)")
}

func captureUnpackerTar() throws {
    try startUnpacker(tarGz)
    pause(1)
    try press(Key.down)
    guard let window = archiveWindow() else { throw Failure("The archive is closed") }
    record("opened a TAR archive in gzip", keys: "Down")
    try shoot("14-tar-gz-archive", window: window)
}

/// Use the row's native command and verify the single approved output.
func captureSelectedArchiveMember(
    _ archive: URL, name: String, data: Data, destination: URL,
    captureOptions: (AXUIElement, AXUIElement) throws -> Void,
    captureCompletion: (AXUIElement, AXUIElement) throws -> Void
) throws {
    let window = try awaitState("The archive workspace did not list \(name)") {
        recentArchiveListing(archive.lastPathComponent, entry: name)
    }
    let row = try awaitState("The archive row did not have visible bounds") {
        namedArchiveRow(name, in: window).flatMap { row in
            bounds(row).map { $0.isEmpty ? nil : row } ?? nil
        }
    }
    let files = FileManager.default
    try files.createDirectory(at: destination, withIntermediateDirectories: false)
    let source = try Data(contentsOf: archive)
    let options = try appStoreExtractionOptions(for: destination) {
        let (menu, _) = try openRowContextMenu(row)
        try highlight("Extract Selected…", in: menu)
        try press(Key.enter)
        record("chose Extract Selected for \(name)", keys: "right click, Down, Return")
    }
    try captureOptions(window, options)
    try pressButton("Continue…", in: options)
    let review = try awaitState("The selected extraction review did not appear") {
        currentPicker("Extract").flatMap { panel in
            texts(panel).contains { $0.contains("Extract archive entries") } ? panel : nil
        }
    }
    try require(files.contentsOfDirectory(atPath: destination.path).isEmpty,
                "The selected entry was written before confirmation")
    try pressButton("Extract", in: review)

    let completion = try awaitState("The selected extraction did not complete", timeout: 35) {
        sheets(window).first { panel in
            buttons(panel).contains("Done") && texts(panel).contains { $0.contains("Extraction complete") }
        }
    }
    try captureCompletion(window, completion)
    try require(files.contentsOfDirectory(atPath: destination.path) == [name]
                && Data(contentsOf: destination.appendingPathComponent(name)) == data,
                "Extract Selected failed to write only \(name) with its original bytes")
    try require(Data(contentsOf: archive) == source, "Extract Selected changed the original archive")
    record("verified the selected archive member", keys: "", ["files": [name]])
    try pressButton("Done", in: completion)
}

func captureUnpackerTarSelection(
    destination: URL = output.appendingPathComponent("extracted-tar-selection-\(look)", isDirectory: true),
    capture: (String, AXUIElement, AXUIElement) throws -> Void = { name, _, panel in try shoot(name, window: panel) }
) throws {
    try captureSelectedArchiveMember(tarGz, name: "Route.txt", data: Data("Lisbon, Porto, Braga.\n".utf8),
                                      destination: destination,
                                      captureOptions: { try capture("24-tar-selection-options", $0, $1) },
                                      captureCompletion: { try capture("25-tar-selection-complete", $0, $1) })
}

/// Open an archive the edition refuses while another one is open, and wait
/// for the window to say why.
func captureUnpackerRefusal(_ archive: URL, _ name: String, saying expected: String) throws {
    let prior = [tarGz.lastPathComponent, "Route Plan.zip"].compactMap { title in
        recentArchiveListing(title, entry: "Route.txt")
    }
    guard prior.count == 1, let document = prior.first, let title = text(document, "AXTitle")
    else { throw Failure("Expected a single TAR document before the refusal") }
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
    let area = union([archiveWindow()] + added.map { Optional($0) } + sheets(archiveWindow()).map { Optional($0) })
    try require(shoot(name, area: area), "\(name) was not captured")
    let alert = try awaitState("The refusal did not present its own sheet") {
        elements(arcforge, "AXWindows").flatMap(sheets).first { sheet in
            texts(sheet).contains { $0.contains(expected) }
        }
    }
    let message = texts(alert).joined(separator: " ")
    let referral = buttons(alert).filter { $0 == "View ArcForge in App Store" }
    let offersPage = archive.lastPathComponent != "Unrecognized.kwj"
    try require(referral.count == (offersPage ? 1 : 0), "The App Store action did not match the detected format")
    try require(!descendants(alert).contains {
        role($0) == "AXTextField" || text($0, "AXSubrole") == "AXSecureTextField"
    }, "Unpacker asked for credentials")
    if offersPage {
        try require(element(alert, "AXDefaultButton").flatMap(label) == "OK", "OK is not the default")
        let free = archive == sealed || archive.lastPathComponent == "Plain Notes.tar.gz"
        let level = free ? "Free level of ArcForge" : "ArcForge Pro and Ultimate"
        try require(message.contains(level) && !message.contains("$") && !message.contains("purchase"),
                    "The refusal did not name the correct level without a price")
        try press(Key.enter)
    } else {
        try pressButton("Cancel", in: alert)
    }
    _ = try awaitState("Dismissing the alert did not preserve the original listing") {
        guard elements(arcforge, "AXWindows").flatMap(sheets).isEmpty,
              let current = recentArchiveListing(title, entry: "Route.txt"), CFEqual(current, document)
        else { return nil as Bool? }
        return true
    }
    record("dismissed \(archive.lastPathComponent)", keys: offersPage ? "Return" : "AXPress", [
        "dismissed_with": offersPage ? "default OK" : "Cancel", "previous_document": title, "offered_page": offersPage
    ])
}

/// L20. Only the member document needs a password. The ZIP is readable.
func captureUnpackerLockedPDF() throws {
    try startUnpacker(pdfArchive)
    let name = "Overview.pdf"
    let window = try awaitState("The unencrypted ZIP did not list the PDF") {
        recentArchiveListing(pdfArchive.lastPathComponent, entry: name)
    }
    try press(Key.down)
    let link = try awaitState("The encrypted PDF did not offer View in Hex") {
        descendants(window).first { role($0) == "AXLink" && label($0) == "View in Hex" }
    }
    try verifyWorkspaceNotice("ArcForge Unpacker can’t preview encrypted PDFs.", in: "28-encrypted-pdf", window: window)
    try require(sheets(window).isEmpty && AXUIElementPerformAction(link, "AXPress" as CFString) == .success,
                "Could not switch from the PDF message to Hex")
    record("chose View in Hex", keys: "Down, AXPress")
    let original = try Data(contentsOf: lockedPDF)
    let scene = "29-pdf-hex"
    try require(original.count >= 48, "The fixture has fewer than 48 bytes")
    let offsets = Array(stride(from: 0, to: 48, by: 8))
    // The Inspector shows eight bytes per row. Check every byte,
    // including the two rows that were clipped in the wider layout.
    let rows = offsets.map { start in
        let bytes = original[start..<(start + 8)].map { String(format: "%02x", $0) }
        return String(format: "%08x  ", start) + bytes.joined(separator: " ")
    }
    _ = try awaitState("The first 48 PDF bytes or their offsets did not match in Hex") {
        let lines = Set(descendants(window).flatMap { item in
            [label(item), text(item, "AXValue")].compactMap { $0 }
        })
        return rows.allSatisfy(lines.contains) ? true : nil
    }
    try shoot(scene, window: window)
    record("verified PDF rows", keys: "", ["offsets": offsets, "observed_by": "Accessibility"])
    try captureSelectedArchiveMember(
        pdfArchive, name: name, data: original, destination: output.appendingPathComponent("extracted-pdf"),
        captureOptions: { _, panel in try shoot("30-pdf-options", window: panel) },
        captureCompletion: { _, panel in try shoot("31-pdf-extracted", window: panel) })
    report["encrypted_pdf_hex_and_extraction"] = true
}

/// Open each content alias through Launch Services and check a known entry.
/// The rejected fixtures must identify both this pathname and its content.
func captureUnpackerFormatNames() {
    for (file, entry, scene) in unpackerAliases {
        quit()
        stage("format under another name: \(file)") {
            try startUnpacker(fixtures.appendingPathComponent(file))
            let window = try awaitState("The listing did not contain \(entry)") {
                guard let window = archiveWindow(),
                      descendants(window).contains(where: { row in
                          role(row) == "AXRow" && (cells(row) + [label(row) ?? ""]).contains { $0.contains(entry) }
                      })
                else { return nil as AXUIElement? }
                return window
            }
            record("listed \(entry) in \(file)", keys: "open -a")
            try shoot(scene, window: window)
        }
    }
    for (file, reason, scene) in unpackerRefusals {
        stage("content-specific refusal: \(file)") {
            try captureUnpackerRefusal(fixtures.appendingPathComponent(file), scene, saying: "“\(file)” \(reason)")
        }
    }
}

/// The archives are unchanged. The caller lists the container afterward:
/// reading in the container of another application may ask for permission.
func checkUnpackerFiles() throws {
    report["arcforge_folder_outside_the_container"] = FileManager.default.fileExists(
        atPath: FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support/ArcForge").path)
    var after: [String: String] = [:]
    for archive in unpackerInputs { after[archive.lastPathComponent] = digest(archive) }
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
    let source = report["fixture_metadata"] as? [[String: Any]] ?? []
    let light = source.filter { $0["appearance"] as? String == "light" }
    let beforeOpen = light.first { $0["step"] as? String == "before Launch Services open" }
    let afterSelection = light.first { $0["step"] as? String == "after first selection" }
    guard beforeOpen?["extended_attributes_status"] as? Int32 == 0,
          afterSelection?["extended_attributes_status"] as? Int32 == 0,
          let before = beforeOpen?["extended_attributes"] as? [String],
          let after = afterSelection?["extended_attributes"] as? [String] else {
        throw Failure("The first archive open did not record its source attributes")
    }
    let quarantine = "com.apple.quarantine"
    try require(!before.contains(quarantine), "The synthetic ZIP was already quarantined")
    try require(!after.contains(quarantine), "Opening the ZIP added a quarantine attribute")
    report["opening_archive_preserved_quarantine"] = true
}

func observeUnpackerSource(_ step: String) {
    var info = stat()
    guard lstat(photos.path, &info) == 0 else { return }
    let attribute = "com.apple.lastuseddate#PS"
    var bytes = [UInt8](repeating: 0, count: 16)
    let count = bytes.withUnsafeMutableBytes { data in
        getxattr(photos.path, attribute, data.baseAddress, data.count, 0, 0)
    }
    let names = run("/usr/bin/xattr", [photos.path])
    var now = timespec()
    clock_gettime(CLOCK_REALTIME, &now)
    let observation: [String: Any] = [
        "step": step, "appearance": look,
        "clock": [Int64(now.tv_sec), Int64(now.tv_nsec)],
        "changed": [Int64(info.st_ctimespec.tv_sec), Int64(info.st_ctimespec.tv_nsec)],
        "modified": [Int64(info.st_mtimespec.tv_sec), Int64(info.st_mtimespec.tv_nsec)],
        "inode": String(info.st_ino), "size": Int(info.st_size),
        "last_used": count == 16 ? Data(bytes).base64EncodedString() : "",
        "extended_attributes_status": names.status,
        "extended_attributes": names.output.components(separatedBy: .newlines).filter { !$0.isEmpty }.sorted()
    ]
    var history = report["fixture_metadata"] as? [[String: Any]] ?? []
    history.append(observation)
    report["fixture_metadata"] = history
}

func captureUnpacker() {
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    if unpackerContrast {
        let increased = NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast
        report["increase_contrast"] = increased
        for dark in [false, true] {
            stage("system appearance") { try setDark(dark) }
            stage("empty window with increased contrast") {
                try require(increased, "Increase Contrast was off")
                try captureUnpackerEmptyWindow()
                try captureUnpackerZoom()
            }
            quit()
            write()
        }
        stage("system appearance") { try setDark(false) }
        write()
        return
    }
    stage("archives of the edition") { try makeUnpackerArchives() }
    for dark in [false, true] {
        quit()
        stage("system appearance") { try setDark(dark) }
        stage("empty window") { try captureUnpackerEmptyWindow() }
        quit()
        observeUnpackerSource("before Launch Services open")
        stage("start") { try startUnpacker(photos) }
        observeUnpackerSource("after Launch Services open")
        stage("window") { try captureUnpackerWindow() }
        observeUnpackerSource("after first selection")
        stage("menus") { try captureUnpackerMenus() }
        observeUnpackerSource("after native menus")
        stage("context menu") { try captureUnpackerContextMenu() }
        observeUnpackerSource("after context menu")
        stage("preview") { try captureUnpackerPreview() }
        stage("Settings") { try captureUnpackerSettings() }
        stage("extraction") { try captureUnpackerExtraction() }
        stage("About") { try captureUnpackerAbout() }
        quit()
        stage("TAR.GZ") { try captureUnpackerTar() }
        stage("extract the selected TAR entry") { try captureUnpackerTarSelection() }
        stage("RAR") { try captureUnpackerRefusal(rar, "15-rar-refused", saying: "RAR") }
        stage("encrypted ZIP") { try captureUnpackerRefusal(sealed, "16-encrypted-zip-refused", saying: "encrypted") }
        write()
    }
    stage("system appearance") { try setDark(false) }
    captureUnpackerFormatNames()
    quit()
    stage("protected PDF in a plain ZIP") { try captureUnpackerLockedPDF() }
    quit()
    stage("files") { try checkUnpackerFiles() }
    write()
}

// MARK: App Store recent archive access

func currentPicker(_ title: String) -> AXUIElement? {
    let windows = elements(arcforge, "AXWindows")
    return (windows.flatMap { sheets($0) } + windows).first {
        let names = buttons($0)
        return names.contains(title) && names.contains("Cancel")
    }
}

func namedArchiveRow(_ entry: String, in window: AXUIElement) -> AXUIElement? {
    descendants(window).first { row in
        role(row) == "AXRow" && (cells(row) + [label(row) ?? ""]).contains(entry)
    }
}

func recentArchiveListing(_ archive: String, entry: String) -> AXUIElement? {
    elements(arcforge, "AXWindows").first { window in
        // The native picker exposes the selected ZIP's Quick Look preview
        // in the workspace's accessibility tree, including its entry names.
        // An open archive must own its own titled workspace and list.
        text(window, "AXSubrole") == "AXStandardWindow" &&
        text(window, "AXTitle")?.contains(archive) == true &&
        namedArchiveRow(entry, in: window) != nil
    }
}

func openRecent(_ name: String, recording menuScene: String? = nil) throws {
    let (fileMenu, _) = try openMenu("File")
    guard let recent = elements(fileMenu).first(where: { label($0) == "Open Recent" })
    else { throw Failure("Open Recent is missing from File") }
    var pointer: CGPoint?
    let (submenu, item) = try awaitState("Open Recent did not offer \(name)") {
        pointer = point(at: recent, from: pointer)
        return elements(recent).first.flatMap { menu in
            elements(menu).first { label($0) == name && bounds($0) != nil }.map { (menu, $0) }
        }
    }
    try require(text(item, "AXEnabled") == "1", "\(name) is disabled")
    if let menuScene {
        try require(shoot(menuScene, area: union([fileMenu, submenu])), "Open Recent was not captured")
    }
    AXUIElementSetMessagingTimeout(item, 1)
    AXUIElementPerformAction(item, "AXPress" as CFString)
    record("chose \(name) from File > Open Recent", keys: "AXPress")
}

func stageArchiveRowRename(frame: CGRect, entry: String, renamed: String) throws {
    let point = CGPoint(x: frame.minX + min(100, frame.width / 2), y: frame.midY)
    clickRow(at: point, kinds: [.mouseMoved, .leftMouseDown, .leftMouseUp], button: .left)
    try press(Key.enter)
    _ = try awaitState("Return did not open the inline rename field") {
        focused().flatMap { role($0) == "AXTextField" && text($0, "AXValue") == entry ? $0 : nil }
    }
    let clipboard = NSPasteboard.general
    clipboard.clearContents()
    defer { clipboard.clearContents() }
    clipboard.setString(renamed, forType: .string)
    try press(Key.a, .maskCommand)
    try press(Key.v, .maskCommand)
    _ = try awaitState("The rename field did not show the new name") {
        focused().flatMap { text($0, "AXValue") == renamed ? $0 : nil }
    }
    try press(Key.enter)
}

func saveBookmarkedArchive(_ file: URL, entry: String, renamed: String) throws -> Data {
    let before = try Data(contentsOf: file)
    let identity = try FileManager.default.attributesOfItem(atPath: file.path)[.systemFileNumber] as? NSNumber
    guard let window = recentArchiveListing(file.lastPathComponent, entry: entry),
          let row = namedArchiveRow(entry, in: window), let frame = bounds(row) else {
        throw Failure("The bookmarked archive has no visible entry to rename")
    }
    try stageArchiveRowRename(frame: frame, entry: entry, renamed: renamed)
    try require(Data(contentsOf: file) == before, "Staging the rename changed the original ZIP")
    try press(Key.s, .maskCommand)
    let authorization = try awaitState("Save did not ask for write access after the read-only bookmark reopened the ZIP") {
        currentPicker("Allow")
    }
    try require(shoot("07-save-file-access", area: union([archiveWindow(), authorization])),
                "The file-only Save access panel was not captured")
    try pressButton("Cancel", in: authorization)
    _ = try awaitState("Cancel did not dismiss Save access") {
        currentPicker("Allow") == nil ? true : nil
    }
    try require(Data(contentsOf: file) == before, "Canceling Save access changed the ZIP")
    try press(Key.s, .maskCommand)
    let retry = try awaitState("Save did not ask for write access again") { currentPicker("Allow") }
    try pressButton("Allow", in: retry)
    let saved = try awaitState("Save did not publish the renamed entry", timeout: 25) {
        (try? Data(contentsOf: file)).flatMap { $0 == before ? nil : $0 }
    }
    let publishedIdentity = try FileManager.default.attributesOfItem(atPath: file.path)[.systemFileNumber] as? NSNumber
    try require(identity != nil && publishedIdentity != nil && identity != publishedIdentity,
                "Save did not replace the original file")
    let verified = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1]) as archive:
            assert archive.namelist() == [sys.argv[2]]
            assert archive.testzip() is None
            assert archive.read(sys.argv[2]) == b'A synthetic ledger.\\n'
        """, file.path, renamed])
    try require(verified.status == 0, "The saved ZIP did not preserve the synthetic payload")
    report["save_required_write_access_and_cancel_preserved_archive"] = true
    return saved
}

/// Keep a checked replacement across a failed publication and a normal quit.
/// The process can write to the file, but cannot replace it in this folder.
func captureDeniedSave() throws {
    let files = FileManager.default
    let documents = files.homeDirectoryForCurrentUser.appendingPathComponent("Documents", isDirectory: true)
    let root = documents.appendingPathComponent("ArcForge Save \(UUID().uuidString)", isDirectory: true)
    let source = root.appendingPathComponent("Read Only", isDirectory: true)
    let destination = root.appendingPathComponent("Recovered", isDirectory: true)
    let archive = source.appendingPathComponent("Ledger.zip")
    let entry = "January.txt", revised = "February.txt"
    try files.createDirectory(at: root, withIntermediateDirectories: false)
    defer {
        try? files.setAttributes([.posixPermissions: 0o700], ofItemAtPath: source.path)
        try? files.removeItem(at: root)
    }
    for folder in [source, destination] {
        try files.createDirectory(at: folder, withIntermediateDirectories: false)
    }
    let made = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1], 'x') as archive:
            archive.writestr(sys.argv[2], b'Original ledger text.\\n')
        """, archive.path, entry])
    try require(made.status == 0, "Could not create the save recovery fixture")
    let before = try Data(contentsOf: archive)
    let identity = try files.attributesOfItem(atPath: archive.path)[.systemFileNumber] as? NSNumber
    func checkSource() throws {
        let current = try files.attributesOfItem(atPath: archive.path)[.systemFileNumber] as? NSNumber
        try require(identity != nil && current == identity && Data(contentsOf: archive) == before
                    && files.contentsOfDirectory(atPath: source.path) == [archive.lastPathComponent],
                    "The failed Save replaced the source, changed its bytes, or left siblings")
    }

    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: archive)
    let window = try awaitState("The source did not open") { recentArchiveListing(archive.lastPathComponent, entry: entry) }
    guard let row = namedArchiveRow(entry, in: window), let frame = bounds(row) else {
        throw Failure("The file to rename is not visible")
    }
    try stageArchiveRowRename(frame: frame, entry: entry, renamed: revised)
    let stagedRow = "\(revised), Renamed from \(entry)"
    _ = try awaitState("The rename was not staged") { namedArchiveRow(stagedRow, in: window) }
    try checkSource()
    try files.setAttributes([.posixPermissions: 0o555], ofItemAtPath: source.path)
    try require(!files.isWritableFile(atPath: source.path) && files.isWritableFile(atPath: archive.path),
                "The folder must refuse replacement while the file remains writable")
    try press(Key.s, .maskCommand)
    _ = try awaitState("Save did not report a retained archive and staged changes", timeout: 25) {
        // The live alert owns the error. The visible status and the outline
        // still describe the staged change.
        let visible = descendants(window).flatMap { node in
            ["AXTitle", "AXDescription", "AXValue"].compactMap { text(node, $0) }
        }
        return visible.contains { $0.contains("Your changes are still staged") }
            && visible.contains { $0.contains("the verified archive was not published") && $0.contains("it was kept at") }
            && namedArchiveRow(stagedRow, in: window) != nil ? true : nil
    }
    try checkSource()
    try require(shoot("01-denied-save", area: union([window])), "Could not capture the failed Save")
    report["refusal_preserved_source_and_rename"] = true
    try press(Key.q, .maskCommand)
    let close = try awaitState("Quit did not offer to save the staged edit") { currentPicker("Don't Save") }
    try pressButton("Don't Save", in: close)
    _ = try awaitState("ArcForge did not exit normally") { running() ? nil : true }
    try checkSource()

    func recoveryOffer() throws -> AXUIElement {
        try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
        return try awaitState("The verified ZIP was not offered at startup", timeout: 25) {
            currentPicker("Recover…").flatMap { panel in
                let visible = texts(panel).joined(separator: " ")
                return visible.contains("did not finish saving") && visible.contains(archive.lastPathComponent)
                    ? panel : nil
            }
        }
    }
    let first = try recoveryOffer()
    try require(shoot("02-recover-zip", area: union([archiveWindow(), first])), "Could not capture ZIP recovery")
    try pressButton("Cancel", in: first)
    _ = try awaitState("Cancel did not dismiss recovery") { currentPicker("Recover…") == nil ? true : nil }
    try require(files.contentsOfDirectory(atPath: destination.path).isEmpty, "Cancel wrote to the recovery folder")
    try checkSource()
    try press(Key.q, .maskCommand)
    _ = try awaitState("ArcForge did not quit after Cancel") { running() ? nil : true }
    let second = try recoveryOffer()
    try checkSource()
    try require(files.contentsOfDirectory(atPath: destination.path).isEmpty,
                "The recovery folder changed before Recover was chosen")
    report["reoffered_after_cancel"] = true
    try pressButton("Recover…", in: second)
    _ = try awaitState("Recover did not present a folder picker", sandboxOpenPicker)
    try chooseSandboxPath(destination)
    let recovered = destination.appendingPathComponent(archive.lastPathComponent)
    _ = try awaitState("The recovered ZIP did not arrive", timeout: 25) {
        files.fileExists(atPath: recovered.path) ? true : nil
    }
    let verified = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1]) as archive:
            assert archive.namelist() == [sys.argv[2]]
            assert archive.testzip() is None
            assert archive.read(sys.argv[2]) == b'Original ledger text.\\n'
        """, recovered.path, revised])
    try require(verified.status == 0 && files.contentsOfDirectory(atPath: destination.path) == [archive.lastPathComponent],
                "Recovery did not return just the checked ZIP with the staged name and original contents")
    try checkSource()
    report["verified_recovered_entry"] = revised
    report["original_only_and_unchanged"] = true
}

/// Keep the same ZIP, file identity, and Open Recent entry. Only the
/// synthetic record's opaque data becomes unreadable to Foundation. The
/// capture runs on a disposable host, with ArcForge stopped for the edit.
func reauthorizeRecent(_ file: URL, entry: String, unchanged: Data) throws {
    let files = FileManager.default
    let name = file.lastPathComponent
    let settings = files.homeDirectoryForCurrentUser.appendingPathComponent(
        "Library/Containers/com.stokaro.arcforge/Data/Library/Application Support/ArcForge/settings.json")
    let expected = file.resolvingSymlinksInPath().path.utf8.map { String(format: "%02x", $0) }.joined()
    let record = try files.attributesOfItem(atPath: file.path)[.systemFileNumber] as? NSNumber
    func checkSource() throws {
        let current = try files.attributesOfItem(atPath: file.path)[.systemFileNumber] as? NSNumber
        try require(record != nil && record == current, "The original archive was replaced")
        try require(Data(contentsOf: file) == unchanged, "The original archive changed")
    }
    func restartAndOpenRecent() throws {
        let process = processIdentifier()
        try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
        try require(processIdentifier() != process, "A new process must exercise Open Recent")
        _ = try awaitState("The restarted app has no workspace") { archiveWindow() }
        try require(recentArchiveListing(name, entry: entry) == nil, "The workspace reopened the ZIP by itself")
        try openRecent(name)
    }
    let attributes = try settings.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey])
    guard !running(), attributes.isRegularFile == true, attributes.isSymbolicLink == false,
          var values = try JSONSerialization.jsonObject(with: Data(contentsOf: settings)) as? [String: Any],
          var records = values["recent_archive_bookmarks"] as? [[String: Any]], records.count == 1,
          let path = records[0]["path"] as? [String: String], path["encoding"] == "unix-bytes-hex",
          path["value"] == expected, let identity = records[0]["identity"] as? String, !identity.isEmpty,
          let bookmark = records[0]["bookmark"] as? String, !bookmark.isEmpty else {
        throw Failure("Expected one recent bookmark for the isolated ZIP")
    }
    // A nonempty, well-formed hex value that is not NSURL bookmark data.
    records[0]["bookmark"] = "6e6f74206120626f6f6b6d61726b"
    values["recent_archive_bookmarks"] = records
    let changed = try JSONSerialization.data(withJSONObject: values)
    try changed.write(to: settings, options: .atomic)
    try files.setAttributes([.posixPermissions: 0o600], ofItemAtPath: settings.path)
    try restartAndOpenRecent()
    let denied = try awaitState("An unusable bookmark must ask for access") { currentPicker("Allow") }
    try require(shoot("07-unusable-bookmark", area: union([archiveWindow(), denied])),
                "Could not capture the new request for file access")
    try pressButton("Cancel", in: denied)
    _ = try awaitState("Cancel did not dismiss the request") { currentPicker("Allow") == nil ? true : nil }
    try require(recentArchiveListing(name, entry: entry) == nil, "Cancel opened the ZIP")
    try checkSource()
    report["unusable_bookmark_cancel_preserved_source"] = true
    try openRecent(name)
    let retry = try awaitState("Open Recent did not request fresh access again") { currentPicker("Allow") }
    try pressButton("Allow", in: retry)
    _ = try awaitState("Allow did not open the original ZIP") {
        currentPicker("Allow") == nil ? recentArchiveListing(name, entry: entry) : nil
    }
    try checkSource()
    try press(Key.q, .maskCommand)
    _ = try awaitState("ArcForge did not quit after reauthorization") { running() ? nil : true }
    try restartAndOpenRecent()
    let restored = try awaitState("The renewed bookmark did not reopen the ZIP", timeout: 25) {
        currentPicker("Allow") ?? recentArchiveListing(name, entry: entry)
    }
    try require(currentPicker("Allow") == nil, "The renewed file grant did not survive a restart")
    try checkSource()
    try shoot("08-renewed-access", window: restored)
    report["renewed_bookmark_reopened_without_question"] = true
    try press(Key.q, .maskCommand)
    _ = try awaitState("ArcForge did not quit after using the new bookmark") { running() ? nil : true }
}

func captureAppStoreRecents() throws {
    let documents = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Documents", isDirectory: true)
    let folder = documents.appendingPathComponent("ArcForge Recent Access \(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let name = "Recent Ledger.zip"
    let entry = "Ledger Summary.txt"
    let file = folder.appendingPathComponent(name)
    let made = run("/usr/bin/python3", ["-I", "-c",
        "import sys, zipfile; archive = zipfile.ZipFile(sys.argv[1], 'x'); archive.writestr(sys.argv[2], 'A synthetic ledger.\\n'); archive.close()",
        file.path, entry])
    try require(made.status == 0, "The ZIP fixture could not be created")
    let before = try Data(contentsOf: file)
    var stableArchive = before
    var currentEntry = entry
    defer {
        report["archive_unchanged"] = (try? Data(contentsOf: file)) == stableArchive
    }
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    try press(Key.o, .maskCommand)
    _ = try awaitState("The native Open panel did not appear") { currentPicker("Open") }
    try press(Key.g, [.maskCommand, .maskShift])
    _ = try awaitState("Go to Folder did not offer a path field") {
        focused().flatMap { ["AXTextField", "AXComboBox"].contains(role($0)) ? $0 : nil }
    }
    let clipboard = NSPasteboard.general
    clipboard.clearContents()
    clipboard.setString(file.path, forType: .string)
    try press(Key.v, .maskCommand)
    pause(1)
    try press(Key.enter)
    pause(1.5)
    let picker = try awaitState("The Open panel did not select the ZIP") { currentPicker("Open") }
    try pressButton("Open", in: picker)
    let first = try awaitState("The Open panel did not grant access to the ZIP") {
        recentArchiveListing(name, entry: entry)
    }
    try shoot("01-opened-through-panel", window: first)

    let process = processIdentifier()
    try press(Key.q, .maskCommand)
    _ = try awaitState("ArcForge did not quit through its application menu") { running() ? nil : true }
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    try require(processIdentifier() != process, "ArcForge did not launch a new process")
    _ = try awaitState("The restarted app has no workspace") { archiveWindow() }
    try require(recentArchiveListing(name, entry: entry) == nil,
                "The archive reopened before the recent item was chosen")
    try openRecent(name, recording: "02-open-recent")

    let result = try awaitState("The recent item opened neither the archive nor a native reauthorization panel", timeout: 25) {
        if currentPicker("Allow") != nil { return "asked_to_allow_file" }
        if recentArchiveListing(name, entry: entry) != nil { return "opened_with_no_question" }
        return nil
    }
    report["reopen_result"] = result
    let expectBookmark = environment["ARCFORGE_EXPECT_RECENT_BOOKMARK"] == "1"
    if expectBookmark {
        try require(result == "opened_with_no_question",
                    "Open Recent asked for a file that already has a bookmark")
    }
    if result == "asked_to_allow_file" {
        guard let panel = currentPicker("Allow") else { throw Failure("The Allow panel closed before capture") }
        try require(shoot("03-allow-access", area: union([archiveWindow(), panel])), "The Allow panel was not captured")
        try pressButton("Cancel", in: panel)
        _ = try awaitState("Cancel did not dismiss the Allow panel") { currentPicker("Allow") == nil ? true : nil }
        try require(recentArchiveListing(name, entry: entry) == nil, "Cancel opened the archive")
        try require(Data(contentsOf: file) == before, "Cancel changed the archive")
        report["cancel_left_archive_closed_and_unchanged"] = true
        try openRecent(name)
        let retry = try awaitState("Open Recent did not ask a second time") { currentPicker("Allow") }
        try pressButton("Allow", in: retry)
    }
    let reopened = try awaitState("The archive listing did not reopen") {
        currentPicker("Allow") == nil ? recentArchiveListing(name, entry: entry) : nil
    }
    try shoot("04-reopened", window: reopened)
    try require(Data(contentsOf: file) == before, "Reopening changed the archive")
    if expectBookmark {
        if environment["ARCFORGE_CHECK_RECENT_SAVE"] == "1" {
            currentEntry = "Revised Ledger.txt"
            stableArchive = try saveBookmarkedArchive(file, entry: entry, renamed: currentEntry)
            let savedProcess = processIdentifier()
            try press(Key.q, .maskCommand)
            _ = try awaitState("ArcForge did not quit after Save") { running() ? nil : true }
            try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
            try require(processIdentifier() != savedProcess, "ArcForge did not start a new process after Save")
            try openRecent(name)
            let restored = try awaitState("The saved archive did not reopen", timeout: 25) {
                currentPicker("Allow") ?? recentArchiveListing(name, entry: currentEntry)
            }
            try require(currentPicker("Allow") == nil, "Open Recent asked again for the archive that ArcForge saved")
            try require(Data(contentsOf: file) == stableArchive, "Reopening the saved archive changed its bytes")
            report["saved_archive_reopened_without_question"] = true
            try shoot("06-reopened-after-save", window: restored)
        }
        let reopenedProcess = processIdentifier()
        try press(Key.q, .maskCommand)
        _ = try awaitState("ArcForge did not quit after reopening the bookmarked archive") {
            running() ? nil : true
        }
        if environment["ARCFORGE_CHECK_UNUSABLE_BOOKMARK"] == "1" {
            try reauthorizeRecent(file, entry: currentEntry, unchanged: stableArchive)
        }
        let moved = folder.appendingPathComponent("Moved Ledger.zip")
        try FileManager.default.moveItem(at: file, to: moved)
        // A new file occupies the old path. This does not grant access to it.
        try stableArchive.write(to: file)
        try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
        try require(processIdentifier() != reopenedProcess, "ArcForge did not start a third process")
        try openRecent(name)
        let invalid = try awaitState("A moved bookmark should ask for access to the replacement at the old path") {
            currentPicker("Allow")
        }
        try require(shoot("05-reauthorize-after-move", area: union([archiveWindow(), invalid])),
                    "The replacement archive's Allow panel was not captured")
        try pressButton("Cancel", in: invalid)
        _ = try awaitState("Cancel did not dismiss the replacement archive's Allow panel") {
            currentPicker("Allow") == nil ? true : nil
        }
        try require(recentArchiveListing(name, entry: currentEntry) == nil,
                    "Cancel opened the replacement archive")
        try require(Data(contentsOf: moved) == stableArchive && Data(contentsOf: file) == stableArchive,
                    "Reauthorization changed one of the archives")
        report["moved_bookmark_asked_for_access"] = true
    }
}

// MARK: Open by Path in the paid editions

/// A plain string, with no Finder URL or grant attached, in the real AppKit
/// path field. The sandboxed edition needs another panel for this new file.
func openByPath(_ file: URL, entry: String, sandboxed: Bool) throws {
    if sandboxed {
        try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    } else {
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: false)
        try start(nil)
    }
    let before = try Data(contentsOf: file)
    let workspace = try awaitState("Open by Path needs an empty workspace") { emptyWorkspace() }
    let clipboard = NSPasteboard.general
    defer { clipboard.clearContents() }
    func enterPath() throws {
        let (menu, _) = try openMenu("File")
        guard let item = elements(menu).first(where: { label($0) == "Open by Path…" && text($0, "AXEnabled") == "1" })
        else { throw Failure("Open by Path is unavailable in the File menu") }
        AXUIElementSetMessagingTimeout(item, 1)
        AXUIElementPerformAction(item, "AXPress" as CFString)
        let prompt = try awaitState("Open by Path did not focus the native field") {
            guard let alert = currentPicker("Open"), texts(alert).contains("Open Archive by Path"),
                  let field = focused(), role(field) == "AXTextField",
                  descendants(alert).contains(where: { CFEqual(field, $0) }) else { return nil as AXUIElement? }
            return alert
        }
        clipboard.clearContents()
        try require(clipboard.setString(file.path, forType: .string), "Could not copy the path as text")
        try press(Key.a, .maskCommand)
        try press(Key.v, .maskCommand)
        _ = try awaitState("The path field did not show the entire path") {
            focused().flatMap { text($0, "AXValue") == file.path ? true : nil }
        }
        try pressButton("Open", in: prompt)
    }
    try enterPath()
    if sandboxed {
        let grant = try awaitState("The store app did not ask for file access") { currentPicker("Allow") }
        try require(shoot("00-allow-path", area: union([workspace, grant])), "The file selection was not captured")
        try pressButton("Cancel", in: grant)
        _ = try awaitState("Cancel did not return to the empty workspace") {
            guard currentPicker("Allow") == nil, let empty = emptyWorkspace(), CFEqual(empty, workspace),
                  focusedWindow().map({ CFEqual($0, workspace) }) == true else { return nil as Bool? }
            return true
        }
        try require(Data(contentsOf: file) == before, "Cancel changed the archive")
        report["typed_path_cancel_preserved_archive"] = true
        try enterPath()
        let retry = try awaitState("Open by Path did not ask again for access") { currentPicker("Allow") }
        try pressButton("Allow", in: retry)
    }
    let opened = try awaitState("Open by Path did not show the archive's own listing") {
        currentPicker("Allow") ?? recentArchiveListing(file.lastPathComponent, entry: entry)
    }
    try require(CFEqual(opened, workspace) && currentPicker("Allow") == nil, "Unexpected file access prompt")
    try require(Data(contentsOf: file) == before, "Opening the typed path changed the archive")
    report["typed_path_opened"] = true
    if !sandboxed {
        let settings = home.appendingPathComponent("settings.json")
        let path = file.path.utf8.map { String(format: "%02x", $0) }.joined()
        _ = try awaitState("The direct app did not record the path in portable settings") {
            guard let data = try? Data(contentsOf: settings),
                  let values = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let recents = values["recent_archives"] as? [[String: String]],
                  recents.first?["encoding"] == "unix-bytes-hex", recents.first?["value"] == path,
                  values["recent_archive_bookmarks"] == nil else { return nil as Bool? }
            return true
        }
        report["portable_recent_without_bookmark"] = true
    }
}

func emptyWorkspace() -> AXUIElement? {
    guard let workspace = archiveWindow(), buttons(workspace).contains("Open Archive…"),
          !descendants(workspace).contains(where: { role($0) == "AXOutline" && label($0) == "Archive contents" })
    else { return nil }
    return workspace
}

// MARK: External editor

func captureEditor(recoverAfterRestart: Bool = false) throws {
    guard let editorReplay = environment["ARCFORGE_TEXTEDIT_REPLAY"] else {
        throw Failure("Pass the TextEdit save replay executable")
    }
    let name = "Editor Round Trip.zip"
    let entry = "Synthetic Editor Notes.txt"
    let baseline = "Original synthetic notes.\n"
    let suffix = "Edited and saved in TextEdit.\n"
    let documents = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Documents", isDirectory: true)
    let folder = documents.appendingPathComponent("ArcForge Editor Replay \(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let file = folder.appendingPathComponent(name)
    let made = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1], 'x') as archive:
            archive.writestr(sys.argv[2], sys.argv[3])
            archive.writestr('Untouched.txt', 'untouched\\n')
        """, file.path, entry, baseline])
    try require(made.status == 0, "Could not make the editor fixture")
    let before = try Data(contentsOf: file)
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    if fullEditor || appStorePath {
        try openByPath(file, entry: entry, sandboxed: appStorePath)
    } else {
        try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: file)
    }
    let window = try awaitState("The archive for TextEdit did not open") {
        recentArchiveListing(name, entry: entry)
    }
    guard let row = namedArchiveRow(entry, in: window) else {
        throw Failure("The editor entry is missing")
    }
    let (menu, _) = try openRowContextMenu(row)
    guard let open = elements(menu).first(where: { label($0) == "Open in Default App" }) else {
        throw Failure("The row menu did not offer Open in Default App")
    }
    try require(shoot("01-open-in-default-app", area: union([window, menu])), "The Open command was not captured")
    AXUIElementPerformAction(open, "AXPress" as CFString)
    record("opened the selected ZIP member", keys: "AXPress")
    let editorCopy = try awaitState("TextEdit did not open the selected archive member", timeout: 25) {
        NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.TextEdit")
            .flatMap { elements(AXUIElementCreateApplication($0.processIdentifier), "AXWindows") }
            .compactMap { text($0, "AXDocument").flatMap { URL(string: $0) } }
            .first { $0.isFileURL && $0.lastPathComponent == entry }
            .map { $0.resolvingSymlinksInPath() }
    }
    try require(Data(contentsOf: editorCopy) == Data(baseline.utf8), "TextEdit received different bytes")
    report["copy_in_app_container"] = editorCopy.pathComponents.contains("com.stokaro.arcforge")
    report["copy_in_private_session"] = editorCopy.pathComponents.contains { $0.hasPrefix("session-") }
    try require(shoot("02-textedit-copy", area: display), "The opened TextEdit copy was not captured")
    let saved = run(editorReplay, [editorCopy.path, suffix, String(processIdentifier())])
    try require(saved.status == 0, "TextEdit Save failed: \(saved.output)")
    let editor = try JSONSerialization.jsonObject(with: Data(saved.output.utf8)) as? [String: Any]
    try require(editor?["replacement_observed"] as? Bool == true, "TextEdit did not replace the watched copy")
    report["editor"] = editor
    if recoverAfterRestart {
        try recoverAppStoreEditorCopy(editorCopy, archive: file, original: before,
                                      edited: Data((baseline + suffix).utf8))
        return
    }
    let question = "Do you want to update “\(entry)” in “\(name)”?"
    func watchedUpdateSheet() -> AXUIElement? {
        let windows = elements(arcforge, "AXWindows")
        return (windows.flatMap { sheets($0) } + windows).first {
            texts($0).contains(question) && buttons($0).contains("Update")
        }
    }
    let sheet = try awaitState("The watched copy did not offer Update", watchedUpdateSheet)
    try require(shoot("03-watched-change", area: union([window, sheet])), "The Update sheet was not captured")
    let update = try awaitState("The Update button did not become available") {
        guard foreground(), let current = watchedUpdateSheet() else { return nil as AXUIElement? }
        return descendants(current).first { role($0) == "AXButton" && label($0) == "Update" && text($0, "AXEnabled") == "1" }
    }
    try require(Data(contentsOf: editorCopy) == Data((baseline + suffix).utf8),
                "The watched file does not contain the TextEdit edit")
    let action = AXUIElementPerformAction(update, kAXPressAction as CFString)
    try require(action == .success, "Update AXPress failed with \(action.rawValue)")
    record("pressed Update", keys: "AXPress")
    _ = try awaitState("The Update did not stage the replacement", timeout: 25) {
        guard foreground(), let current = archiveWindow(),
              focusedWindow().map({ CFEqual($0, current) }) == true,
              role(focused() ?? current) != "AXSheet" else { return nil as Bool? }
        let stagedLabel = "\(entry), Replacement from disk, written when you save"
        let staged = focused().flatMap(label) == stagedLabel
            || descendants(current).contains { role($0) == "AXRow" && label($0) == stagedLabel }
        return staged ? true : nil
    }
    report["editor_update_staged"] = true
    record("verified staged replacement", keys: "")
    try require(Data(contentsOf: file) == before, "Staging modified the source archive before Save")
    report["archive_unchanged_before_save"] = true
    try press(Key.s, .maskCommand)
    _ = try awaitState("Save did not publish the staged change") {
        (try? Data(contentsOf: file)).flatMap { $0 == before ? nil : true }
    }
    let checked = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1]) as archive:
            assert sorted(archive.namelist()) == sorted([sys.argv[2], 'Untouched.txt'])
            assert archive.testzip() is None
            assert archive.read(sys.argv[2]) == sys.argv[3].encode()
            assert archive.read('Untouched.txt') == b'untouched\\n'
        """, file.path, entry, baseline + suffix])
    try require(checked.status == 0, "The saved ZIP did not contain exactly the expected bytes")
    report["zip_verified_after_save"] = true
    try shoot("04-verified-zip", window: window)
}

// MARK: App Store default application

func captureAppStoreAssociationDenial() throws {
    let before = handler("zip")
    try require(!before.hasSuffix(": none") && !before.hasSuffix("/ArcForge.app") && before != "no type",
                "The disposable test account must start with another default ZIP application")
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    let window = try openSettings()
    _ = try select("Formats", in: window, table: "pages")
    for _ in 0..<6 where focused().flatMap({ text($0, "AXIdentifier") }) != "row.50" {
        try press(Key.tab)
    }
    _ = try select("ZIP", in: window, table: "row.50")
    let search = try awaitState("The Formats search field was missing") {
        node("row.50.search", in: window).flatMap(bounds)
    }
    clickRow(at: CGPoint(x: search.midX, y: search.midY), kinds: [.mouseMoved, .leftMouseDown, .leftMouseUp], button: .left)
    try type("zip")
    func filteredZIP() -> Bool? {
        guard node("row.50.search", in: window).flatMap({ text($0, "AXValue") }) == "zip",
              let row = node("row.50", in: window).flatMap({ selected($0).first }),
              cells(row).contains("ZIP") else { return nil }
        return true
    }
    _ = try awaitState("The ZIP filter lost the selection before the request") { filteredZIP() }
    let button = try awaitState("The selected ZIP row did not offer Always Open with ArcForge") {
        node("row.50.button.1", in: window).flatMap {
            label($0) == "Always Open with ArcForge" && text($0, "AXEnabled") == "1" ? $0 : nil
        }
    }
    let status = AXUIElementPerformAction(button, "AXPress" as CFString)
    try require(status == .success, "Could not invoke the native default-application button")
    let notice = try awaitState("Formats did not show the denied default change", timeout: 25) {
        texts(window).first { $0.contains("The default application was not changed") }
    }
    report["denial_notice"] = notice
    report["zip_handler_unchanged"] = handler("zip") == before
    report["zip_filter_preserved"] = try awaitState("Formats lost its filter or ZIP selection after denial") { filteredZIP() }
    try shoot("01-default-application-denied", window: window)
    try require(handler("zip") == before, "The ZIP default application changed despite the denial")
    try require(notice.contains("Finder") && notice.contains("Get Info") && notice.contains("Change All"),
                "Formats did not show the Finder recovery steps")
    report["finder_guidance_visible"] = true
}

// MARK: App Store crash recovery

func recoverAppStoreEditorCopy(_ copy: URL, archive: URL, original: Data, edited: Data) throws {
    let files = FileManager.default
    let name = copy.lastPathComponent
    var abandonedSession = copy.deletingLastPathComponent()
    while abandonedSession.path != "/" && !abandonedSession.lastPathComponent.hasPrefix("session-") {
        abandonedSession.deleteLastPathComponent()
    }
    try require(abandonedSession.path != "/", "The copy did not belong to an ArcForge session")
    let destination = archive.deletingLastPathComponent().appendingPathComponent("Recovered Files", isDirectory: true)
    try files.createDirectory(at: destination, withIntermediateDirectories: false)
    let existing = destination.appendingPathComponent(name)
    let existingBytes = Data("Already present: keep these bytes.\n".utf8)
    try existingBytes.write(to: existing)
    try require(Data(contentsOf: copy) == edited && Data(contentsOf: archive) == original,
                "The saved editor bytes were not held in a separate private copy")

    guard let originalApp = launched else { throw Failure("ArcForge did not launch through Launch Services") }
    // Only the disposable replay's verified ArcForge process owns this copy.
    try require(originalApp.forceTerminate(), "Could not terminate the replay's ArcForge process")
    _ = try awaitState("The ArcForge process is still running") { originalApp.isTerminated ? true : nil }
    try require(Data(contentsOf: copy) == edited, "The changed copy disappeared after termination")

    func offer() throws -> AXUIElement {
        try awaitState("ArcForge did not offer to recover the changed copy", timeout: 25) {
            currentPicker("Recover…").flatMap { panel in
                let visible = texts(panel)
                return visible.contains { $0.contains("session that ended unexpectedly") }
                    && visible.contains { $0.contains(archive.lastPathComponent) }
                    && visible.contains { $0.contains(name) } ? panel : nil
            }
        }
    }

    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    let first = try offer()
    try require(shoot("03-crash-recovery-offer", area: union([archiveWindow(), first])),
                "The startup recovery offer was not captured")
    try pressButton("Cancel", in: first)
    _ = try awaitState("Cancel did not dismiss recovery") { currentPicker("Recover…") == nil ? true : nil }
    try require(Data(contentsOf: copy) == edited && Data(contentsOf: archive) == original
                && files.contentsOfDirectory(atPath: destination.path) == [name]
                && Data(contentsOf: existing) == existingBytes,
                "Cancel changed the retained copy, source archive, or destination")
    report["cancel_preserved_recovery_copy"] = true
    try press(Key.q, .maskCommand)
    _ = try awaitState("ArcForge did not quit after canceling recovery") { running() ? nil : true }

    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    let second = try offer()
    try pressButton("Recover…", in: second)
    _ = try awaitState("Recover… did not show the native folder picker", sandboxOpenPicker)
    try chooseSandboxPath(destination)
    let recovered = existing.deletingPathExtension().lastPathComponent + " (recovered)." + existing.pathExtension
    let outputFile = destination.appendingPathComponent(recovered)
    _ = try awaitState("ArcForge did not recover the edited bytes without replacing the existing file", timeout: 25) {
        (try? Data(contentsOf: outputFile)) == edited ? true : nil
    }
    try require(files.contentsOfDirectory(atPath: destination.path).sorted() == [name, recovered].sorted()
                && Data(contentsOf: existing) == existingBytes && Data(contentsOf: archive) == original,
                "Recovery changed the existing file, archive, or destination listing")
    _ = try awaitState("The original private session remained after recovery") {
        var info = stat()
        return lstat(abandonedSession.path, &info) == -1 && errno == ENOENT ? true : nil
    }
    report["recovered_exact_bytes_without_overwriting"] = true
    report["source_archive_unchanged"] = true
    report["abandoned_recovery_session_removed"] = true
    let window = try awaitState("ArcForge showed no workspace after recovery", archiveWindow)
    try shoot("04-recovered-copy", window: window)
}

// MARK: App Store Open With and Finder reveal

func captureAppStoreHandoff() throws {
    let files = FileManager.default
    let documents = files.homeDirectoryForCurrentUser.appendingPathComponent("Documents", isDirectory: true)
    let fixture = documents.appendingPathComponent("ArcForge Handoff \(UUID().uuidString)", isDirectory: true)
    let folder = fixture.appendingPathComponent("Handoff \(UUID().uuidString.prefix(8))", isDirectory: true)
    try files.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? files.removeItem(at: fixture) }
    let archive = folder.appendingPathComponent("Handoff Fixture.zip")
    let entry = "Handoff Notes.html"
    let payload = "<p>Synthetic notes for a chosen editor.</p>\n"
    let associationProbe = fixture.appendingPathComponent(entry)
    try Data(payload.utf8).write(to: associationProbe)
    guard let defaultApp = NSWorkspace.shared.urlForApplication(toOpen: associationProbe),
          let defaultID = Bundle(url: defaultApp)?.bundleIdentifier else {
        throw Failure("The HTML fixture has no observable default application")
    }
    try require(defaultID != "com.apple.TextEdit", "TextEdit is already the default for the HTML fixture")
    report["default_handler_differs_from_chosen_editor"] = true
    let made = run("/usr/bin/python3", ["-I", "-c",
        "import sys, zipfile; archive = zipfile.ZipFile(sys.argv[1], 'x'); archive.writestr(sys.argv[2], sys.argv[3]); archive.close()",
        archive.path, entry, payload])
    try require(made.status == 0, "Could not make the Open With fixture")
    let original = try Data(contentsOf: archive)
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: archive)
    let window = try awaitState("The Open With fixture did not open") {
        recentArchiveListing(archive.lastPathComponent, entry: entry)
    }

    func chooseOther(capture: Bool) throws -> AXUIElement {
        let row = try awaitState("The Open With entry did not have a visible row") {
            namedArchiveRow(entry, in: window).flatMap { row in
                guard let frame = bounds(row), !frame.isEmpty else { return nil as AXUIElement? }
                return row
            }
        }
        let (menu, _) = try openRowContextMenu(row)
        guard let item = elements(menu).first(where: { label($0) == "Open With" }),
              let frame = bounds(item) else { throw Failure("The row has no Open With submenu") }
        clickRow(at: CGPoint(x: frame.midX, y: frame.midY), kinds: [.mouseMoved], button: .left)
        let (submenu, other) = try awaitState("Open With did not offer Other…") {
            elements(item).first.flatMap { submenu in
                elements(submenu).first { label($0) == "Other…" && bounds($0) != nil }.map { (submenu, $0) }
            }
        }
        try require(text(other, "AXEnabled") == "1", "Other… is disabled")
        if capture {
            try require(shoot("01-open-with-other", area: union([window, menu, submenu])), "Open With was not captured")
        }
        AXUIElementSetMessagingTimeout(other, 1)
        let action = AXUIElementPerformAction(other, "AXPress" as CFString)
        try require(action == .success, "Other… AXPress failed with \(action.rawValue)")
        return try awaitState("Other… did not show an application picker", sandboxOpenPicker)
    }

    func editorDocument() -> AXUIElement? {
        NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.TextEdit")
            .flatMap { elements(AXUIElementCreateApplication($0.processIdentifier), "AXWindows") }
            .first { window in
                text(window, "AXDocument").flatMap { URL(string: $0) }?.lastPathComponent == entry
            }
    }

    let recoveryRoot = files.homeDirectoryForCurrentUser.appendingPathComponent(
        "Library/Containers/com.stokaro.arcforge/Data/tmp/arcforge-\(geteuid())", isDirectory: true)
    func fixtureCopies() -> [URL] {
        let items = files.enumerator(at: recoveryRoot, includingPropertiesForKeys: nil)?.allObjects as? [URL] ?? []
        return items.filter { $0.lastPathComponent == entry }.map { $0.resolvingSymlinksInPath() }
    }

    try require(editorDocument() == nil && fixtureCopies().isEmpty,
                "The fixture already had an open editor or a private copy")
    let picker = try chooseOther(capture: true)
    try pressButton("Cancel", in: picker)
    _ = try awaitState("Cancel did not return to the archive") {
        guard sheets(window).isEmpty,
              focusedWindow().map({ CFEqual($0, window) }) == true else { return nil as Bool? }
        return true
    }
    try require(editorDocument() == nil && fixtureCopies().isEmpty && Data(contentsOf: archive) == original,
                "Cancel opened the entry, left a private copy, or changed the archive")
    report["cancel_left_no_copy_and_preserved_archive"] = true
    let applicationPicker = try chooseOther(capture: false)
    let textEdit = URL(fileURLWithPath: "/System/Applications/TextEdit.app", isDirectory: true)
    try require(files.fileExists(atPath: textEdit.path), "TextEdit is unavailable")
    try chooseSandboxPath(textEdit) {
        let open = try awaitState("TextEdit could not be opened from the application picker") {
            descendants(applicationPicker).first {
                role($0) == "AXButton" && label($0) == "Open" && text($0, "AXEnabled") == "1"
            }
        }
        try require(shoot("02-choose-textedit", area: union([window, applicationPicker])),
                    "The application picker was not captured")
        let action = AXUIElementPerformAction(open, "AXPress" as CFString)
        try require(action == .success, "Open AXPress failed with \(action.rawValue)")
        record("confirmed the chosen application", keys: "AXPress")
    }
    let document = try awaitState("The chosen TextEdit application did not open the ZIP entry", timeout: 25, editorDocument)
    guard let url = text(document, "AXDocument").flatMap({ URL(string: $0) }), url.isFileURL else {
        throw Failure("TextEdit did not expose a file URL for the copy")
    }
    let copy = url.resolvingSymlinksInPath()
    try require(copy.pathComponents.contains("com.stokaro.arcforge")
                && copy.pathComponents.contains { $0.hasPrefix("session-") }
                && fixtureCopies() == [copy] && Data(contentsOf: copy) == Data(payload.utf8),
                "The chosen editor did not open the exact private session copy")
    report["explicit_editor_received_private_copy"] = true
    try require(shoot("03-chosen-editor-copy", area: union([document])), "TextEdit was not captured")
    guard let close = element(document, "AXCloseButton") else { throw Failure("TextEdit has no close button") }
    let closed = AXUIElementPerformAction(close, "AXPress" as CFString)
    try require(closed == .success, "TextEdit could not close the unmodified copy")
    _ = try awaitState("TextEdit kept the copy open") { editorDocument() == nil ? true : nil }

    let unsupported = folder.appendingPathComponent("Unsupported Handoff.zip")
    let unsupportedBytes = Data("This fixture is plain text.\n".utf8)
    try unsupportedBytes.write(to: unsupported)
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: unsupported)
    let failure = try awaitState("The failed open did not provide Show in Finder") {
        currentPicker("Show in Finder").flatMap { panel in
            texts(panel).contains { $0.contains(unsupported.lastPathComponent) } ? panel : nil
        }
    }
    try require(shoot("04-reveal-source-command", area: union([archiveWindow(), failure])), "The reveal command was not captured")
    try pressButton("Show in Finder", in: failure)
    let finderWindow = try awaitState("Finder did not select the failed source file") { () -> AXUIElement? in
        guard let finder = NSWorkspace.shared.frontmostApplication,
              finder.bundleIdentifier == "com.apple.finder" else { return nil }
        let app = AXUIElementCreateApplication(finder.processIdentifier)
        guard let window = element(app, "AXFocusedWindow") ?? elements(app, "AXWindows").first,
              text(window, "AXTitle") == folder.lastPathComponent else { return nil }
        let nodes = descendants(window)
        let selection = nodes.filter { text($0, "AXSelected") == "1" } + nodes.flatMap {
            elements($0, "AXSelectedRows") + elements($0, "AXSelectedChildren")
        }
        return selection.flatMap { descendants($0) }.contains { node in
            if let url = attribute(node, "AXURL") as? URL {
                return url.resolvingSymlinksInPath() == unsupported.resolvingSymlinksInPath()
            }
            let names = [unsupported.lastPathComponent, unsupported.deletingPathExtension().lastPathComponent]
            let labels = ["AXTitle", "AXDescription", "AXValue"].compactMap { text(node, $0) }
            return names.contains { name in labels.contains { $0 == name || $0.hasPrefix(name + ", ") } }
        } ? window : nil
    }
    report["finder_selected_failed_source"] = true
    try require(shoot("05-finder-selected-source", area: union([finderWindow])), "The selected source was not captured")
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    try press(Key.q, .maskCommand)
    _ = try awaitState("ArcForge did not exit after closing the temporary copy") { running() ? nil : true }
    // Save errno before the file-system representation is released. A
    // missing copy, a surviving copy and a failed lookup are distinct.
    let lookupError: Int32 = copy.withUnsafeFileSystemRepresentation { name in
        guard let name else { return EINVAL }
        var info = stat()
        return lstat(name, &info) == 0 ? 0 : errno
    }
    let unchanged = try Data(contentsOf: archive) == original && Data(contentsOf: unsupported) == unsupportedBytes
    report["private_copy_lookup_errno"] = lookupError
    report["private_copy_absent_after_quit"] = lookupError == ENOENT
    report["sources_unchanged"] = unchanged
    try require(lookupError == ENOENT, lookupError == 0
                ? "The unmodified copy remained after ArcForge quit"
                : "Could not check the unmodified copy after Quit (errno \(lookupError))")
    try require(unchanged, "The external application or Finder reveal changed a source")
}

// MARK: App Store extraction

func extractionFolderPicker() -> AXUIElement? {
    (currentPicker("Open") ?? currentPicker("Choose")).flatMap { picker in
        texts(picker).contains { $0.contains("Choose a folder for extraction") } ? picker : nil
    }
}

func sandboxOpenPicker() -> AXUIElement? {
    if let picker = currentPicker("Open") ?? currentPicker("Choose") { return picker }
    // The system can host the sandboxed panel in another process.
    var focus = element(AXUIElementCreateSystemWide(), "AXFocusedUIElement")
    for _ in 0..<12 {
        guard let node = focus else { break }
        if ["AXSheet", "AXWindow"].contains(role(node)) {
            let names = buttons(node)
            if names.contains("Cancel") && (names.contains("Open") || names.contains("Choose")) {
                return node
            }
        }
        focus = element(node, "AXParent")
    }
    return nil
}

func chooseSandboxPath(_ destination: URL,
                       confirm: () throws -> Void = { try press(Key.enter) }) throws {
    try press(Key.g, [.maskCommand, .maskShift])
    func pathField() -> AXUIElement? {
        let focus = focused() ?? element(AXUIElementCreateSystemWide(), "AXFocusedUIElement")
        return focus.flatMap { ["AXTextField", "AXComboBox"].contains(role($0)) ? $0 : nil }
    }
    _ = try awaitState("Go to Folder did not offer a path field", pathField)
    let clipboard = NSPasteboard.general
    clipboard.clearContents()
    defer { clipboard.clearContents() }
    try require(clipboard.setString(destination.path, forType: .string), "Could not put the fixture path on the pasteboard")
    try press(Key.v, .maskCommand)
    let navigationField = try awaitState("Go to Folder did not receive the destination path") {
        pathField().flatMap { field in
            text(field, "AXValue")?.contains(destination.lastPathComponent) == true ? field : nil
        }
    }
    pause(0.6)
    try press(Key.enter)
    _ = try awaitState("Go to Folder did not close the path field") {
        // A Save panel can return focus directly to its file name field.
        if let field = pathField(), CFEqual(field, navigationField) { return nil as Bool? }
        return true
    }
    try confirm()
}

func appStoreExtractionOptions(for destination: URL,
                               start: () throws -> Void = { try press(Key.r, .maskCommand) }) throws -> AXUIElement {
    try start()
    // The sandboxed picker can belong to another process. The resulting
    // owned options sheet verifies that the folder selection took effect.
    if (try? awaitState("The native destination panel", timeout: 3, extractionFolderPicker)) == nil {
        record("the destination panel was outside the workspace accessibility tree", keys: "")
    }
    try chooseSandboxPath(destination) {
        if !listingCapture && extractionFolderPicker() == nil && sandboxOpenPicker() == nil {
            // Some remote panels do not expose their controls. The app's
            // own options sheet below must still identify the destination.
            try press(Key.enter)
            return
        }
        // A hosted folder panel can finish changing folders after its path field loses focus.
        let action: AXUIElement = try awaitState("The destination panel did not finish selecting \(destination.lastPathComponent)") {
            guard let panel = extractionFolderPicker() ?? sandboxOpenPicker() else { return nil }
            let controls = descendants(panel)
            let locations = controls.filter { role($0) == "AXPopUpButton" }.flatMap { item in
                [label(item), text(item, "AXValue")].compactMap { $0 }
            }
            report[listingCapture ? "listing_picker_locations" : "extraction_picker_locations"] = locations
            guard locations.contains(where: { $0 == destination.lastPathComponent }),
                  let action = controls.first(where: { node in
                      role(node) == "AXButton" && text(node, "AXEnabled") == "1"
                          && ["Open", "Choose"].contains(label(node) ?? "")
                  }) else { return nil }
            return action
        }
        AXUIElementSetMessagingTimeout(action, 2)
        try require(AXUIElementPerformAction(action, "AXPress" as CFString) == .success,
                    "The native panel did not confirm the requested folder")
        record("confirmed the selected extraction folder", keys: "AXPress")
    }
    let brief = try awaitState("The simple extraction sheet did not appear") { currentPicker("More Options") }
    try require(buttons(brief).contains("Extract"), "The simple sheet needs Extract")
    try pressButton("More Options", in: brief)
    let options = try awaitState("The selected \(destination.lastPathComponent) did not open native extraction options") {
        currentPicker("Continue…")
    }
    try require(texts(options).contains { $0.contains(destination.lastPathComponent) },
                "The options did not identify \(destination.lastPathComponent)")
    return options
}

// The sandboxed build keeps the explanation on the disabled command.
// Check the alternatives on a real, saved ZIP before extracting it.
func checkStoreFolderRestriction() throws {
    let (menu, how) = try openMenu("File", keyboardFirst: false)
    let visible = elements(menu).filter { bounds($0) != nil }
    guard let command = visible.first(where: { label($0) == "Open as Folder in Finder" }),
          text(command, "AXEnabled") == "0",
          !visible.contains(where: { label($0) == "Archive Folders" }),
          visible.contains(where: { label($0) == "Quick Look" }),
          let frame = bounds(menu) else { throw Failure("Expected a disabled Finder command without a volume list") }
    _ = point(at: command, from: nil)
    pause(1.6)
    // The AppKit test checks the actual tooltip property, even on systems
    // that omit AXHelp from menu items.
    if let help = text(command, "AXHelp"), !help.isEmpty {
        try require(help.contains("browse and extract"), "The Finder hint did not give an available alternative")
        report["folder_hint"] = help
    }
    let area = CGRect(x: 0, y: 0, width: min(display.width, frame.maxX + 450),
                      height: min(display.height, frame.maxY + 40))
    try require(shoot("I10-store-folder-command", area: area), "Missing the Store File menu capture")
    try press(Key.escape)
    _ = try awaitState("The File menu did not close") {
        highlighted(headings()) == nil && bounds(menu) == nil ? true : nil
    }
    record("checked File > Open as Folder in Finder", keys: how + ", Escape")
    report["folder_command_disabled"] = true
    report["folder_list_absent"] = true
}

func captureAppStoreExtraction() throws {
    let files = FileManager.default
    let documents = files.homeDirectoryForCurrentUser.appendingPathComponent("Documents", isDirectory: true)
    let fixture = documents.appendingPathComponent("ArcForge Extraction Replay \(UUID().uuidString)", isDirectory: true)
    let source = fixture.appendingPathComponent("Source", isDirectory: true)
    let canceled = fixture.appendingPathComponent("Canceled Destination", isDirectory: true)
    let approved = fixture.appendingPathComponent("Approved Destination", isDirectory: true)
    let reviewed = fixture.appendingPathComponent("Metadata Destination", isDirectory: true)
    let untouched = fixture.appendingPathComponent("Other Destination", isDirectory: true)
    defer { try? files.removeItem(at: fixture) }
    for folder in [source, canceled, approved, reviewed, untouched] {
        try files.createDirectory(at: folder, withIntermediateDirectories: true)
    }
    let name = "Extraction Fixture.zip"
    let entry = "Notes.txt"
    let nested = "Documents/Readme.txt"
    let notes = "Synthetic extraction notes.\n"
    let readme = "Synthetic nested readme.\n"
    let file = source.appendingPathComponent(name)
    let sentinel = untouched.appendingPathComponent("Existing.txt")
    let sentinelBytes = Data("Do not change this item.\n".utf8)
    try sentinelBytes.write(to: sentinel)
    let made = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1], 'x') as archive:
            archive.writestr(sys.argv[2], sys.argv[3])
            # The payload is inert text. Inspect its mode without launching it.
            readme = zipfile.ZipInfo(sys.argv[4])
            readme.create_system = 3
            readme.external_attr = 0o100777 << 16
            archive.writestr(readme, sys.argv[5])
        """, file.path, entry, notes, nested, readme])
    try require(made.status == 0, "Could not make the extraction fixture")
    let before = try Data(contentsOf: file)
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: file)
    let window = try awaitState("The packaged app did not list the ZIP") {
        recentArchiveListing(name, entry: entry)
    }

    try checkStoreFolderRestriction()
    let first = try appStoreExtractionOptions(for: canceled)
    try shoot("01-extraction-options-before-cancel", window: first)
    try pressButton("Cancel", in: first)
    _ = try awaitState("Cancel did not return to the archive") {
        guard sheets(window).isEmpty,
              focusedWindow().map({ CFEqual($0, window) }) == true else { return nil as Bool? }
        return true
    }
    try require(files.contentsOfDirectory(atPath: canceled.path).isEmpty &&
                Data(contentsOf: file) == before, "Cancel wrote output or changed the source ZIP")
    report["cancel_preserved_archive_and_destination"] = true

    func extract(to folder: URL, metadata: Bool) throws {
        let options = try appStoreExtractionOptions(for: folder)
        if !metadata { try shoot("02-extraction-options", window: options) }
        try pressButton("Continue…", in: options)
        let review = try awaitState("The extraction review did not appear") {
            currentPicker("Extract").flatMap { panel in
                texts(panel).contains { $0.contains("Extract archive entries") } ? panel : nil
            }
        }
        try require(files.contentsOfDirectory(atPath: folder.path).isEmpty &&
                    Data(contentsOf: file) == before, "Extraction wrote before confirmation")
        report["confirmation_preceded_writes"] = true
        if metadata {
            try pressButton("Review Metadata…", in: review)
            let permissions = try awaitState("The metadata review did not offer to extract") {
                currentPicker("Extract with Metadata")
            }
            let details = texts(permissions)
            try require(details.contains { $0.contains(nested) } && details.contains { $0.contains("0777") },
                        "The review did not name the fixture and its mode: \(details)")
            try require(files.contentsOfDirectory(atPath: folder.path).isEmpty &&
                        Data(contentsOf: file) == before, "Reviewing metadata wrote output or changed the ZIP")
            try shoot("05-extraction-permissions", window: permissions)
            try pressButton("Extract with Metadata", in: permissions)
        } else {
            try shoot("03-extraction-review", window: review)
            try pressButton("Extract", in: review)
        }

        let completion = try awaitState("The authorized extraction did not complete", timeout: 35) {
            sheets(window).first { panel in
                buttons(panel).contains("Done") && texts(panel).contains { $0.contains("Extraction complete") }
            }
        }
        try shoot(metadata ? "06-extraction-with-metadata" : "04-extraction-complete", window: completion)
        let destination = folder.appendingPathComponent("Extraction Fixture-extracted", isDirectory: true)
        let written = try files.contentsOfDirectory(atPath: folder.path)
        let writtenRoot = try files.contentsOfDirectory(atPath: destination.path).sorted()
        let writtenNested = try files.contentsOfDirectory(atPath: destination.appendingPathComponent("Documents").path)
        try require(written == [destination.lastPathComponent] && writtenRoot == ["Documents", entry] &&
                    writtenNested == ["Readme.txt"], "Unexpected files or directories were written")
        try require(Data(contentsOf: destination.appendingPathComponent(entry)) == Data(notes.utf8) &&
                    Data(contentsOf: destination.appendingPathComponent(nested)) == Data(readme.utf8),
                    "The extracted files did not contain the fixture bytes")
        let attributes = try files.attributesOfItem(atPath: destination.appendingPathComponent(nested).path)
        guard let mode = (attributes[.posixPermissions] as? NSNumber)?.intValue else {
            throw Failure("The file has no POSIX mode")
        }
        // The archive says 0777. Other programs take away what the umask of
        // the user takes away, and the reviewed restore sets the exact mode.
        try require(mode == (metadata ? 0o777 : 0o755),
                    "Unexpected readme mode \(String(mode, radix: 8)) for metadata=\(metadata)")
        report[metadata ? "reviewed_mode" : "default_mode"] = String(mode, radix: 8)
        var modes: [String: String] = [:]
        for path in ["", entry, "Documents"] {
            let item = path.isEmpty ? destination : destination.appendingPathComponent(path)
            let bits = (try files.attributesOfItem(atPath: item.path)[.posixPermissions] as? NSNumber)?.intValue ?? 0
            modes[path.isEmpty ? "." : path] = String(bits, radix: 8)
        }
        // Python writes 0600 for an entry without a mode of its own.
        try require(modes == [".": "755", entry: "600", "Documents": "755"], "Unexpected modes: \(modes)")
        try pressButton("Done", in: completion)
    }

    try extract(to: approved, metadata: false)
    try extract(to: reviewed, metadata: true)
    report["extracted_expected_files"] = [nested, entry]
    try require(files.contentsOfDirectory(atPath: source.path) == [name] &&
                Data(contentsOf: file) == before &&
                files.contentsOfDirectory(atPath: canceled.path).isEmpty &&
                files.contentsOfDirectory(atPath: untouched.path) == ["Existing.txt"] &&
                Data(contentsOf: sentinel) == sentinelBytes, "The source or an unapproved location changed")
    report["source_and_other_locations_unchanged"] = true
}

// MARK: App Store clipboard

func captureAppStoreClipboard() throws {
    let files = FileManager.default
    let documents = files.homeDirectoryForCurrentUser.appendingPathComponent("Documents", isDirectory: true)
    let fixture = documents.appendingPathComponent("ArcForge Clipboard Replay \(UUID().uuidString)", isDirectory: true)
    let archiveFolder = fixture.appendingPathComponent("Archives", isDirectory: true)
    let finderFolder = fixture.appendingPathComponent("Finder Input", isDirectory: true)
    let inbox = fixture.appendingPathComponent("Finder Output", isDirectory: true)
    defer {
        NSPasteboard.general.clearContents()
        try? files.removeItem(at: fixture)
    }
    for folder in [archiveFolder, finderFolder, inbox] {
        try files.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    let archive = archiveFolder.appendingPathComponent("Field Notes.zip")
    let finderFile = finderFolder.appendingPathComponent("Outside.txt")
    let kept = "Kept.txt"
    let keptText = "Existing ZIP content.\n"
    let outside = Data("File copied from Finder.\n".utf8)
    try outside.write(to: finderFile)
    let made = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1], "x") as archive:
            entry = zipfile.ZipInfo(sys.argv[2], (2026, 1, 15, 10, 30, 0))
            archive.writestr(entry, sys.argv[3])
        """, archive.path, kept, keptText])
    try require(made.status == 0, "Could not make the clipboard ZIP")
    let original = try Data(contentsOf: archive)
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: archive)
    let window = try awaitState("The installed app did not list the clipboard ZIP") {
        recentArchiveListing(archive.lastPathComponent, entry: kept)
    }

    let finder = "com.apple.finder"
    let clipboard = NSPasteboard.general
    func clipboardFiles() -> [URL] {
        clipboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
    }
    func activateArcForge() throws {
        launched?.activate()
        _ = try awaitState("ArcForge did not return after Finder") { foreground() ? true : nil }
    }
    func archiveFocusedWithoutPasteDialog() -> Bool {
        guard foreground(), let front = focusedWindow(), CFEqual(front, window) else { return false }
        return currentPicker("Allow") == nil && currentPicker("Stage Changes") == nil
    }
    func archiveEdited() -> Bool? {
        if let edited = text(window, "AXEdited") { return edited == "1" }
        guard let save = descendants(window).first(where: { role($0) == "AXButton" && label($0) == "Save" }),
              let enabled = text(save, "AXEnabled") else { return nil }
        return enabled == "1"
    }
    func awaitPasteDialogDismissal(_ action: String, edited: Bool) throws {
        _ = try awaitState("\(action) did not return focus to the archive with the expected edit state") {
            archiveFocusedWithoutPasteDialog() && archiveEdited() == edited ? true : nil
        }
    }
    func unchanged(_ archiveBytes: Data) throws -> Bool {
        try Data(contentsOf: archive) == archiveBytes && Data(contentsOf: finderFile) == outside
            && files.contentsOfDirectory(atPath: archiveFolder.path) == [archive.lastPathComponent]
            && files.contentsOfDirectory(atPath: finderFolder.path) == [finderFile.lastPathComponent]
            && files.contentsOfDirectory(atPath: inbox.path).isEmpty
    }

    clipboard.clearContents()
    let revealed = run("/usr/bin/open", ["-R", finderFile.path])
    try require(revealed.status == 0, "Finder could not reveal the fixture file")
    _ = try awaitState("Finder did not activate to copy the fixture") {
        NSWorkspace.shared.frontmostApplication?.bundleIdentifier == finder ? true : nil
    }
    try press(Key.c, .maskCommand, inApplication: finder)
    _ = try awaitState("Finder did not copy the selected file URL") {
        clipboardFiles().map { $0.resolvingSymlinksInPath() } == [finderFile.resolvingSymlinksInPath()] ? true : nil
    }
    report["finder_copied_fixture_url"] = true
    try activateArcForge()
    try awaitPasteDialogDismissal("Activation", edited: false)

    try press(Key.v, .maskCommand)
    let first = try awaitState("Paste did not open an authorization panel or Add review") {
        currentPicker("Allow") ?? currentPicker("Stage Changes")
    }
    let asked = currentPicker("Allow") != nil
    report["paste_asked_for_access"] = asked
    if asked {
        try pressButton("Cancel", in: first)
        try awaitPasteDialogDismissal("Canceling the authorization", edited: false)
        try require(unchanged(original), "Canceling the paste authorization changed a fixture")
        try press(Key.v, .maskCommand)
        let retry = try awaitState("Repeating the paste did not ask for access") { currentPicker("Allow") }
        try pressButton("Allow", in: retry)
    }
    let canceled = try awaitState("Paste did not show an Add review") { currentPicker("Stage Changes") }
    try pressButton("Cancel", in: canceled)
    try awaitPasteDialogDismissal("Canceling Add review", edited: false)
    try require(unchanged(original) && namedArchiveRow(finderFile.lastPathComponent, in: window) == nil,
                "Canceling the paste review staged or wrote a file")
    report["paste_cancel_preserved_archive_and_source"] = true

    try press(Key.v, .maskCommand)
    let reviewOrGrant = try awaitState("Repeating the paste did not open the review") {
        currentPicker("Allow") ?? currentPicker("Stage Changes")
    }
    if currentPicker("Allow") != nil { try pressButton("Allow", in: reviewOrGrant) }
    let review = try awaitState("The approved paste did not show the Add review") { currentPicker("Stage Changes") }
    try require(texts(review).contains { $0.contains(finderFile.lastPathComponent) },
                "The Add review did not identify the Finder file")
    try shoot("01-finder-paste-review", window: review)
    try pressButton("Stage Changes", in: review)
    try awaitPasteDialogDismissal("Staging the paste", edited: true)
    try require(unchanged(original), "Staging the paste wrote to a fixture")
    try press(Key.s, .maskCommand)
    let saved = try awaitState("Save did not write the ZIP from the Finder paste", timeout: 35) {
        (try? Data(contentsOf: archive)).flatMap { $0 == original ? nil : $0 }
    }
    let check = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        from pathlib import Path
        with zipfile.ZipFile(sys.argv[1]) as archive:
            finder_file = Path(sys.argv[2])
            assert sorted(archive.namelist()) == sorted([finder_file.name, sys.argv[3]])
            assert archive.testzip() is None
            assert archive.read(finder_file.name) == finder_file.read_bytes()
            assert archive.read(sys.argv[3]) == sys.argv[4].encode()
        """, archive.path, finderFile.path, kept, keptText])
    try require(check.status == 0 && unchanged(saved), "Save did not preserve both file payloads")
    try awaitPasteDialogDismissal("Saving the ZIP", edited: false)
    report["finder_paste_saved_exact_zip_entries"] = true

    let row = try awaitState("The saved ZIP did not show the file to copy") {
        namedArchiveRow(kept, in: window)
    }
    try require(AXUIElementSetAttributeValue(row, "AXFocused" as CFString, kCFBooleanTrue) == .success,
                "Could not focus the archive member to copy")
    _ = try awaitState("The archive member was not selected") {
        text(row, "AXSelected") == "1" ? true : nil
    }
    clipboard.clearContents()
    try press(Key.c, .maskCommand)
    let opened = run("/usr/bin/open", [inbox.path])
    try require(opened.status == 0, "Finder could not open the test destination")
    _ = try awaitState("Finder did not focus the clipboard destination") { () -> Bool? in
        guard let app = NSWorkspace.shared.frontmostApplication, app.bundleIdentifier == finder,
              let front = element(AXUIElementCreateApplication(app.processIdentifier), "AXFocusedWindow") else { return nil }
        return label(front) == inbox.lastPathComponent ? true : nil
    }
    _ = try awaitState("ArcForge offered no copy of the archive member to Finder") {
        clipboardFiles().map(\.lastPathComponent) == [kept] ? true : nil
    }
    try press(Key.v, .maskCommand, inApplication: finder)
    let copied = inbox.appendingPathComponent(kept)
    _ = try awaitState("Finder did not write the copied archive member") {
        (try? Data(contentsOf: copied)) == Data(keptText.utf8) ? true : nil
    }
    try require(files.contentsOfDirectory(atPath: inbox.path) == [kept] && Data(contentsOf: archive) == saved
                && Data(contentsOf: finderFile) == outside, "The Finder paste wrote unexpected files or changed a source")
    try require(shoot("02-member-pasted-in-finder", area: display), "The Finder paste was not captured")
    report["finder_received_exact_archive_member"] = true
    report["archive_and_finder_source_preserved_after_outbound_copy"] = true
}

// MARK: App Store folder synchronization

func captureAppStoreUpdate() throws {
    let files = FileManager.default
    let fixture = URL(fileURLWithPath: "/Users/Shared/ArcForge Update Replay", isDirectory: true)
    let source = fixture.appendingPathComponent("Current Files", isDirectory: true)
    let archives = fixture.appendingPathComponent("Archives", isDirectory: true)
    let archive = archives.appendingPathComponent("Field Notes.zip")
    let updates = ["Itinerary.txt": Data("Revised itinerary.\n".utf8),
                   "Checklist.txt": Data("New checklist.\n".utf8)]
    try files.createDirectory(at: fixture, withIntermediateDirectories: false)
    defer { try? files.removeItem(at: fixture) }
    for folder in [source, archives] {
        try files.createDirectory(at: folder, withIntermediateDirectories: true)
    }
    let inputDate = Date(timeIntervalSince1970: 1_770_000_000)
    for (name, data) in updates {
        let file = source.appendingPathComponent(name)
        try data.write(to: file)
        try files.setAttributes([.modificationDate: inputDate], ofItemAtPath: file.path)
    }
    let made = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1], "x") as archive:
            for name, payload in (("Itinerary.txt", b"Original itinerary."), ("Obsolete.txt", b"Old note.")):
                archive.writestr(zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0)), payload)
        """, archive.path])
    try require(made.status == 0, "Could not make the synchronization ZIP")
    let original = try Data(contentsOf: archive)
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: archive)
    let window = try awaitState("The installed app did not list the synchronization ZIP") {
        recentArchiveListing(archive.lastPathComponent, entry: "Obsolete.txt")
    }

    func diskInputsUnchanged() throws -> Bool {
        guard try files.contentsOfDirectory(atPath: source.path).sorted() == updates.keys.sorted(),
              try files.contentsOfDirectory(atPath: archives.path) == [archive.lastPathComponent] else { return false }
        return try updates.allSatisfy { name, bytes in
            let path = source.appendingPathComponent(name)
            let metadata = try files.attributesOfItem(atPath: path.path)
            return try Data(contentsOf: path) == bytes && metadata[.modificationDate] as? Date == inputDate
        }
    }

    func awaitWorkspace(after action: String, edited: Bool) throws {
        _ = try awaitState("\(action) did not return to the archive with the expected edit state") {
            guard foreground(), let front = focusedWindow(), CFEqual(front, window),
                  currentPicker("Stage Changes") == nil, currentPicker("Save") == nil, sandboxOpenPicker() == nil else { return nil as Bool? }
            let edit = text(window, "AXEdited") ?? descendants(window)
                .first(where: { role($0) == "AXButton" && label($0) == "Save" })
                .flatMap { text($0, "AXEnabled") }
            return edit == (edited ? "1" : "0") ? true : nil
        }
    }

    func reviewSynchronization() throws -> AXUIElement {
        let (archiveMenu, _) = try openMenu("Archive")
        guard let updating = elements(archiveMenu).first(where: { label($0) == "Update from Disk" })
        else { throw Failure("Update from Disk is missing from Archive") }
        var pointer: CGPoint?
        let sync = try awaitState("Synchronize Folder is missing or disabled") {
            pointer = point(at: updating, from: pointer)
            return elements(updating).first.flatMap { menu in
                elements(menu).first {
                    label($0) == "Synchronize Folder…" && text($0, "AXEnabled") == "1" && bounds($0) != nil
                }
            }
        }
        AXUIElementSetMessagingTimeout(sync, 1)
        AXUIElementPerformAction(sync, "AXPress" as CFString)
        _ = try awaitState("Synchronize Folder did not open a folder picker", sandboxOpenPicker)
        try chooseSandboxPath(source) {
            let action: AXUIElement = try awaitState("The picker did not select the synthetic update folder") {
                guard let panel = sandboxOpenPicker() else { return nil }
                let controls = descendants(panel)
                let folders = controls.filter { role($0) == "AXPopUpButton" }.flatMap { item in
                    [label(item), text(item, "AXValue")].compactMap { $0 }
                }
                report["synchronization_picker_locations"] = folders
                guard folders.contains(source.lastPathComponent) else { return nil }
                return controls.first {
                    role($0) == "AXButton" && text($0, "AXEnabled") == "1"
                        && ["Open", "Choose"].contains(label($0) ?? "")
                }
            }
            AXUIElementSetMessagingTimeout(action, 2)
            try require(AXUIElementPerformAction(action, "AXPress" as CFString) == .success,
                        "The native picker did not confirm the requested update folder")
            record("confirmed the selected update folder", keys: "AXPress")
        }
        let review = try awaitState("The selected folder did not open synchronization review") {
            currentPicker("Stage Changes")
        }
        let reviewText = texts(review).joined(separator: "\n")
        for line in ["Archive folder · Archive root", "Disk folder ·", source.lastPathComponent,
                     "Add · Checklist.txt", "Replace · Itinerary.txt", "Remove · Obsolete.txt"] {
            try require(reviewText.contains(line), "Synchronization review did not show \(line)")
        }
        return review
    }

    try awaitWorkspace(after: "Opening the ZIP", edited: false)
    let first = try reviewSynchronization()
    try pressButton("Cancel", in: first)
    try awaitWorkspace(after: "Canceling synchronization", edited: false)
    try require(Data(contentsOf: archive) == original && diskInputsUnchanged()
                && namedArchiveRow("Obsolete.txt", in: window) != nil
                && namedArchiveRow("Checklist.txt", in: window) == nil,
                "Canceling synchronization changed the archive or disk files")
    report["synchronize_cancel_preserved_inputs"] = true

    let approved = try reviewSynchronization()
    try shoot("01-synchronize-review", window: approved)
    try pressButton("Stage Changes", in: approved)
    try awaitWorkspace(after: "Staging synchronization", edited: true)
    _ = try awaitState("The staged ZIP did not reflect the proposed addition, replacement, and removal") {
        namedArchiveRow("Checklist.txt, Added from disk, written when you save", in: window) != nil
            && namedArchiveRow("Itinerary.txt, Replacement from disk, written when you save", in: window) != nil
            && namedArchiveRow("Obsolete.txt", in: window) == nil ? true : nil
    }
    try require(Data(contentsOf: archive) == original && diskInputsUnchanged(),
                "Staging synchronization wrote to the archive or disk files")
    report["synchronize_staged_without_writing"] = true

    func reviewSave() throws -> AXUIElement {
        try press(Key.s, .maskCommand)
        let review = try awaitState("Save did not show the metadata review", timeout: 35) {
            currentPicker("Save")
        }
        let detail = texts(review).joined(separator: "\n")
        try require(detail.contains("Save these archive changes?") && detail.contains(archive.path)
                    && detail.contains("Entry · Itinerary.txt"),
                    "The metadata review did not identify the expected archive and replacement")
        try require(Data(contentsOf: archive) == original && diskInputsUnchanged(),
                    "The archive or its disk inputs changed before Save was confirmed")
        return review
    }

    let canceledSave = try reviewSave()
    try pressButton("Cancel", in: canceledSave)
    try awaitWorkspace(after: "Canceling the Save review", edited: true)
    try require(Data(contentsOf: archive) == original && diskInputsUnchanged(),
                "Canceling the Save review wrote to the archive or its disk inputs")
    report["synchronize_cancel_save_preserved_staged_edit"] = true

    let confirmedSave = try reviewSave()
    try shoot("02-synchronize-save-review", window: confirmedSave)
    try pressButton("Save", in: confirmedSave)
    _ = try awaitState("Save did not publish the synchronized ZIP", timeout: 35) {
        (try? Data(contentsOf: archive)).map { $0 == original ? nil : true } ?? nil
    }
    try awaitWorkspace(after: "Saving synchronization", edited: false)
    _ = try awaitState("The saved workspace did not list the synchronized files") {
        namedArchiveRow("Checklist.txt", in: window) != nil && namedArchiveRow("Itinerary.txt", in: window) != nil
            && namedArchiveRow("Obsolete.txt", in: window) == nil ? true : nil
    }
    let checked = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        from pathlib import Path
        folder = Path(sys.argv[2])
        with zipfile.ZipFile(sys.argv[1]) as archive:
            assert sorted(archive.namelist()) == ["Checklist.txt", "Itinerary.txt"]
            assert archive.testzip() is None
            for name in archive.namelist():
                assert archive.read(name) == (folder / name).read_bytes()
        """, archive.path, source.path])
    try require(checked.status == 0 && diskInputsUnchanged(),
                "The saved ZIP did not contain exactly the disk inputs or it changed them")
    try shoot("03-synchronized-zip", window: window)
    report["synchronize_saved_exact_zip"] = true
}

// MARK: App Store Finder drop

func captureAppStoreFinderDrop() throws {
    let files = FileManager.default
    let fixture = URL(fileURLWithPath: "/Users/Shared/ArcForge Finder Drop Replay", isDirectory: true)
    try files.createDirectory(at: fixture, withIntermediateDirectories: false)
    defer { try? files.removeItem(at: fixture) }
    let archives = fixture.appendingPathComponent("Archive Source", isDirectory: true)
    let inputs = fixture.appendingPathComponent("File Source", isDirectory: true)
    try files.createDirectory(at: archives, withIntermediateDirectories: false)
    try files.createDirectory(at: inputs, withIntermediateDirectories: false)
    let archive = archives.appendingPathComponent("Field Notes.zip")
    let incoming = inputs.appendingPathComponent("Outside.txt")
    let incomingText = Data("Notes from the Finder drop.\n".utf8)
    try incomingText.write(to: incoming)
    let made = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1], "x") as archive:
            archive.writestr(zipfile.ZipInfo("Kept.txt", (2026, 1, 15, 10, 30, 0)), b"Existing ZIP content.")
        """, archive.path])
    try require(made.status == 0, "Could not make the Finder drop ZIP")
    let original = try Data(contentsOf: archive)
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    let window = try awaitState("The installed app did not show an empty workspace") {
        emptyWorkspace()
    }

    func hit(_ point: CGPoint, owner: pid_t) -> Bool {
        var node: AXUIElement?
        var observed: pid_t = 0
        return AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(),
                                               Float(point.x), Float(point.y), &node) == .success
            && node.map { AXUIElementGetPid($0, &observed) == .success && observed == owner } == true
    }

    func dragFromFinder(_ file: URL) throws {
        let revealed = run("/usr/bin/open", ["-R", file.path])
        try require(revealed.status == 0, "Finder could not reveal the synthetic drop item")
        let sourceFolder = file.deletingLastPathComponent().lastPathComponent
        let front = try awaitState("Finder did not focus the synthetic folder") { () -> (NSRunningApplication, AXUIElement)? in
            guard let finder = NSWorkspace.shared.frontmostApplication, finder.bundleIdentifier == "com.apple.finder",
                  let window = element(AXUIElementCreateApplication(finder.processIdentifier), "AXFocusedWindow"),
                  label(window) == sourceFolder else { return nil }
            return (finder, window)
        }

        let (finder, finderWindow) = front
        try press(Key.one, .maskCommand, inApplication: "com.apple.finder")
        var size = CGSize(width: 472, height: 408)
        var origin = CGPoint(x: display.maxX - size.width - 12, y: display.minY + 126)
        guard let sizeValue = AXValueCreate(.cgSize, &size), let position = AXValueCreate(.cgPoint, &origin) else {
            throw Failure("Could not encode the Finder source frame")
        }
        try require(AXUIElementSetAttributeValue(finderWindow, "AXSize" as CFString, sizeValue) == .success
                    && AXUIElementSetAttributeValue(finderWindow, "AXPosition" as CFString, position) == .success,
                    "Finder did not accept the source frame")

        let source: CGPoint = try awaitState("The selected Finder item had no visible drag grip") {
            guard NSWorkspace.shared.frontmostApplication?.processIdentifier == finder.processIdentifier,
                  let finderFrame = bounds(finderWindow) else { return nil }
            let names = [file.lastPathComponent, file.deletingPathExtension().lastPathComponent]
            let target = file.resolvingSymlinksInPath()
            for item in descendants(finderWindow, limit: 900) {
                let url = (attribute(item, "AXURL") as? URL)?.resolvingSymlinksInPath()
                let labels = ["AXTitle", "AXDescription", "AXValue"].compactMap { text(item, $0) }
                let matches = labels.contains { title in names.contains { title == $0 || title.hasPrefix($0 + ", ") } }
                guard url == target || matches, let frame = bounds(item),
                      frame.width < finderFrame.width / 2, frame.height < finderFrame.height / 2 else { continue }
                let point = CGPoint(x: frame.midX, y: frame.minY + frame.height / 3)
                if finderFrame.contains(point) && hit(point, owner: finder.processIdentifier) { return point }
            }
            return nil
        }

        // Finder sits on the right, exposing the center of the ArcForge
        // workspace on the left. Hit-test both endpoints before emitting input.
        let goal: CGPoint = try awaitState("No visible ArcForge drop target remained beside Finder") {
            guard let archiveFrame = bounds(window), let finderFrame = bounds(finderWindow) else { return nil }
            let outline = descendants(window).first { role($0) == "AXOutline" && label($0) == "Archive contents" }
            let content = outline.flatMap(bounds) ?? archiveFrame.insetBy(dx: archiveFrame.width * 0.25, dy: 80)
            for column in [0.35, 0.18, 0.60, 0.80] {
                for row in [0.50, 0.68, 0.36] {
                    let point = CGPoint(x: content.minX + content.width * column, y: content.minY + content.height * row)
                    if display.contains(point) && archiveFrame.contains(point) && !finderFrame.contains(point)
                        && hit(point, owner: processIdentifier()) {
                        return point
                    }
                }
            }
            return nil
        }
        let pointer = CGEventSource(stateID: .hidSystemState)
        func post(_ kind: CGEventType, at point: CGPoint) throws {
            guard let event = CGEvent(mouseEventSource: pointer, mouseType: kind,
                                      mouseCursorPosition: point, mouseButton: .left) else {
                throw Failure("Could not construct a Finder drag pointer event")
            }
            event.post(tap: .cghidEventTap)
            pause(0.08)
        }
        try post(.mouseMoved, at: source)
        try post(.leftMouseDown, at: source)
        var heldAt = source
        var released = false
        defer { if !released { try? post(.leftMouseUp, at: heldAt) } }
        for step in 1...18 {
            let fraction = CGFloat(step) / 18
            heldAt = CGPoint(x: source.x + (goal.x - source.x) * fraction,
                             y: source.y + (goal.y - source.y) * fraction)
            try post(.leftMouseDragged, at: heldAt)
        }
        try post(.leftMouseUp, at: goal)
        released = true
        record("dragged \(file.lastPathComponent) from Finder to ArcForge", keys: "Quartz pointer")
        launched?.activate()
        _ = try awaitState("ArcForge did not return after the Finder drop") { foreground() ? true : nil }
    }

    func workspaceEdited() -> Bool? {
        if let edited = text(window, "AXEdited") { return edited == "1" }
        guard let save = descendants(window).first(where: { role($0) == "AXButton" && label($0) == "Save" }),
              let enabled = text(save, "AXEnabled") else { return nil }
        return enabled == "1"
    }

    func sourcesIntact(_ archiveBytes: Data) throws -> Bool {
        let rootEntries = try files.contentsOfDirectory(atPath: fixture.path).sorted()
        let archiveEntries = try files.contentsOfDirectory(atPath: archives.path).sorted()
        let inputEntries = try files.contentsOfDirectory(atPath: inputs.path).sorted()
        report["finder_drop_fixture_inventory"] = ["root": rootEntries, "archives": archiveEntries, "inputs": inputEntries]
        // Finder can save its icon-view state in a source folder or their
        // common parent. No other unexpected entry is allowed in the fixture.
        return try Data(contentsOf: archive) == archiveBytes && Data(contentsOf: incoming) == incomingText
            && rootEntries.filter { $0 != ".DS_Store" } == [archives.lastPathComponent, inputs.lastPathComponent]
            && archiveEntries.filter { $0 != ".DS_Store" } == [archive.lastPathComponent]
            && inputEntries.filter { $0 != ".DS_Store" } == [incoming.lastPathComponent]
    }

    try dragFromFinder(archive)
    _ = try awaitState("The ZIP dropped into the empty workspace was not opened") {
        recentArchiveListing(archive.lastPathComponent, entry: "Kept.txt").flatMap { CFEqual($0, window) ? $0 : nil }
    }
    try require(sourcesIntact(original), "Opening the dropped ZIP changed a fixture")
    try shoot("01-opened-by-finder-drop", window: window)
    report["finder_drop_opened_zip"] = true

    func reviewDrop() throws -> AXUIElement {
        try dragFromFinder(incoming)
        let review = try awaitState("The incoming Finder file did not open Add review") {
            currentPicker("Stage Changes")
        }
        try require(texts(review).joined(separator: "\n").contains("Add · Outside.txt"),
                    "The review did not identify the dropped file")
        return review
    }

    let canceled = try reviewDrop()
    try pressButton("Cancel", in: canceled)
    _ = try awaitState("Cancel did not return to the clean archive") {
        guard foreground(), let front = focusedWindow(), CFEqual(front, window),
              currentPicker("Stage Changes") == nil && workspaceEdited() == false else { return nil as Bool? }
        return true
    }
    try require(sourcesIntact(original) && namedArchiveRow("Outside.txt", in: window) == nil,
                "Canceling the Finder drop staged or wrote a file")
    report["finder_drop_cancel_preserved_inputs"] = true

    let accepted = try reviewDrop()
    try shoot("02-review-finder-drop", window: accepted)
    try pressButton("Stage Changes", in: accepted)
    _ = try awaitState("The dropped item was not staged") {
        currentPicker("Stage Changes") == nil && workspaceEdited() == true
            && namedArchiveRow("Outside.txt, Added from disk, written when you save", in: window) != nil ? true : nil
    }
    try require(sourcesIntact(original), "Staging the dropped file wrote to a fixture")
    try press(Key.s, .maskCommand)

    enum Publication {
        case review(AXUIElement)
        case written
    }
    let publication: Publication = try awaitState("Saving the dropped file did not write the ZIP or ask for approval", timeout: 35) {
        if let review = currentPicker("Save") { return .review(review) }
        if let bytes = try? Data(contentsOf: archive), bytes != original { return .written }
        return nil
    }
    if case let .review(review) = publication {
        let detail = texts(review).joined(separator: "\n")
        try require(detail.contains("Save these archive changes?") && detail.contains(archive.path)
                    && sourcesIntact(original), "The Save review did not identify the untouched fixture")
        try pressButton("Save", in: review)
    }
    let saved = try awaitState("Save did not publish the dropped file and return to the clean workspace", timeout: 35) {
        guard currentPicker("Save") == nil, workspaceEdited() == false,
              let bytes = try? Data(contentsOf: archive), bytes != original else { return nil as Data? }
        return bytes
    }
    let checked = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        from pathlib import Path
        with zipfile.ZipFile(sys.argv[1]) as archive:
            assert sorted(archive.namelist()) == ["Kept.txt", "Outside.txt"]
            assert archive.testzip() is None
            assert archive.read("Kept.txt") == b"Existing ZIP content."
            assert archive.read("Outside.txt") == Path(sys.argv[2]).read_bytes()
        """, archive.path, incoming.path])
    try require(checked.status == 0 && sourcesIntact(saved), "The saved ZIP did not preserve the exact two entry payloads")
    try shoot("03-finder-drop-saved", window: window)
    report["finder_drop_saved_exact_zip"] = true
}

// MARK: Nested archives in the two App Store editions

func captureStoreNested() throws {
    let files = FileManager.default
    let documents = files.homeDirectoryForCurrentUser.appendingPathComponent("Documents", isDirectory: true)
    let parent = documents.appendingPathComponent("ArcForge Nested \(UUID().uuidString)", isDirectory: true)
    try files.createDirectory(at: parent, withIntermediateDirectories: false)
    defer { try? files.removeItem(at: parent) }
    let archive = parent.appendingPathComponent("Fieldwork.zip")
    let child = "Observations.zip"
    let entry = "Greenhouse.txt"
    let sentence = "The lemon tree has six new leaves."
    let encrypted = "Sealed.zip"
    let disguised = "No Archive.zip"
    let tar = "Travel.dat"
    let route = "Cities.txt"
    let free = bundle.lastPathComponent == "ArcForge Unpacker.app"
    try require(free || bundle.lastPathComponent == "ArcForge.app", "Expected a packaged Store application")
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    report["variant"] = free ? "unpacker-free" : "app-store"
    let fixture = run("/usr/bin/python3", ["-B", "-c", """
        import base64, gzip, io, sys, tarfile, zipfile
        from scripts.update_conformance_manifest import source_bytes
        target, child, entry, sentence, encrypted, disguised, tar, route = sys.argv[1:]
        data = io.BytesIO()
        with zipfile.ZipFile(data, "w", compression=zipfile.ZIP_DEFLATED) as nested:
            nested.writestr(entry, sentence)
        travel = io.BytesIO()
        with tarfile.open(fileobj=travel, mode="w:gz") as notes:
            places = b"Kyoto, Osaka, Nara."
            info = tarfile.TarInfo(route)
            info.size, info.mtime = len(places), 1773480360
            notes.addfile(info, io.BytesIO(places))
        sealed = source_bytes('tests/fixtures/zip-method-corpus.hex#7zip-aes256.zip')
        with zipfile.ZipFile(target, "x", compression=zipfile.ZIP_DEFLATED) as outer:
            outer.writestr(child, data.getvalue())
            outer.writestr(tar, travel.getvalue())
            outer.writestr(encrypted, sealed)
            outer.writestr(disguised, gzip.compress(b'Just a note.', mtime=0))
        print(base64.b64encode(sealed).decode('ascii'))
        """, archive.path, child, entry, sentence, encrypted, disguised, tar, route])
    guard fixture.status == 0, let sealed = Data(base64Encoded: fixture.output), !sealed.isEmpty else {
        throw Failure("Could not make the nested archive fixtures")
    }
    let before = try Data(contentsOf: archive)
    func checkParent() throws {
        try require(Data(contentsOf: archive) == before &&
                    files.contentsOfDirectory(atPath: parent.path) == [archive.lastPathComponent],
                    "A nested operation changed the archive or created a sibling")
    }

    try setDark(false)
    try openPackagedApplication(free ? "com.stokaro.arcforge.unpacker" : "com.stokaro.arcforge",
                                name: free ? unpackerName : "ArcForge", archive: archive)
    // On a cold Intel launch the window can be drawn before its accessibility
    // tree is available. Wait for the titled workspace, then its actual row.
    let window = try awaitState("The parent ZIP window did not appear", timeout: 60) {
        elements(arcforge, "AXWindows").first { candidate in
            text(candidate, "AXSubrole") == "AXStandardWindow" &&
            text(candidate, "AXTitle")?.contains(archive.lastPathComponent) == true
        }
    }
    func row(_ name: String) -> AXUIElement? {
        descendants(window).first { role($0) == "AXOutline" && label($0) == "Archive contents" }
            .flatMap { namedArchiveRow(name, in: $0) }
    }
    _ = try awaitState("The parent ZIP did not expose its archive rows", timeout: 45) {
        guard sheets(window).isEmpty, let item = row(child),
              let frame = bounds(item), !frame.isEmpty else { return nil as Bool? }
        return true
    }
    func selectEntry(_ name: String) throws {
        let item = try awaitState("Missing row \(name)") { row(name) }
        try require(AXUIElementSetAttributeValue(item, "AXFocused" as CFString, kCFBooleanTrue) == .success,
                    "Could not focus \(name)")
        _ = try awaitState("Could not select \(name)") {
            row(name).flatMap { text($0, "AXSelected") == "1" ? true : nil }
        }
    }
    func checkChild(_ name: String, listing member: String) throws {
        _ = try awaitState("The same window did not list \(name)") {
            guard let listed = recentArchiveListing(name, entry: member), CFEqual(listed, window),
                  row(member) != nil, row(name) == nil, sheets(window).isEmpty else { return nil as Bool? }
            return true
        }
        try checkParent()
    }
    func checkReturn(_ name: String, from member: String) throws {
        _ = try awaitState("Back did not restore the outer ZIP and selection") {
            guard let listed = recentArchiveListing(archive.lastPathComponent, entry: child),
                  CFEqual(listed, window), let selected = row(name), text(selected, "AXSelected") == "1",
                  row(member) == nil, sheets(window).isEmpty else { return nil as Bool? }
            return true
        }
        try checkParent()
    }
    try selectEntry(child)
    try press(Key.down, .maskCommand)
    try checkChild(child, listing: entry)
    try selectEntry(entry)
    let existing = elements(arcforge, "AXWindows")
    try press(Key.space)
    let preview = try awaitState("The nested entry did not open in a separate preview") {
        elements(arcforge, "AXWindows").first { candidate in
            !existing.contains { CFEqual($0, candidate) } && text(candidate, "AXTitle")?.contains(entry) == true
        }
    }
    _ = try awaitState("The nested text preview did not expose its payload") {
        texts(preview).contains { $0.contains(sentence) } ? true : nil
    }
    try shoot("01-nested-preview", window: preview)
    try press(Key.escape)
    _ = try awaitState("The nested preview did not close") {
        elements(arcforge, "AXWindows").contains { CFEqual($0, preview) } ? nil : true
    }
    try shoot("02-nested-zip", window: window)
    try press(33, .maskCommand) // Command-[
    try checkReturn(child, from: entry)
    try press(30, .maskCommand) // Command-]
    try checkChild(child, listing: entry)
    try press(Key.up, .maskCommand)
    try checkReturn(child, from: entry)
    report["nested_entry_previewed"] = entry
    report["back_forward_restored_parent"] = true
    try selectEntry(tar)
    guard let disguisedTar = row(tar) else { throw Failure("No selected TAR.GZ fixture") }
    let (menu, _) = try openRowContextMenu(disguisedTar)
    try highlight("Open as Archive", in: menu)
    try press(Key.enter)
    try checkChild(tar, listing: route)
    // Keep the pointer off the row that will return underneath it on Command-Up.
    clickRow(at: CGPoint(x: display.maxX - 3, y: display.maxY - 3), kinds: [.mouseMoved], button: .left)
    try shoot("03-nested-tar-gz", window: window)
    try press(Key.up, .maskCommand)
    try checkReturn(tar, from: route)
    report["tar_gz_opened_by_content"] = route
    if free {
        for (name, reason, scene) in [(encrypted, "is encrypted", "04-nested-encrypted"),
                                      (disguised, "is compressed with gzip and holds no TAR archive", "05-nested-plain-gzip")] {
            try selectEntry(name)
            let previous = elements(arcforge, "AXWindows")
            try press(Key.down, .maskCommand)
            let message = "“\(name)” in “\(archive.lastPathComponent)” \(reason)."
            _ = try awaitState("The parent did not report \(message)") {
                let current = descendants(window)
                return current.contains { node in
                    label(node) == message || text(node, "AXValue") == message
                } ? true : nil
            }
            if name == disguised {
                let question = try awaitState("The gzip refusal did not offer to hand off the file") {
                    sheets(window).first { panel in
                        let titles = buttons(panel)
                        return texts(panel).contains(message) && titles.contains("Open in Default App")
                            && titles.contains("OK")
                    }
                }
                try require(shoot(scene, area: union([window, question])), "The gzip refusal was not captured")
                try pressButton("OK", in: question)
                _ = try awaitState("OK did not dismiss the gzip refusal") {
                    sheets(window).isEmpty && foreground() ? true : nil
                }
            } else {
                try shoot(scene, window: window)
            }
            let after = elements(arcforge, "AXWindows")
            try require(after.count == previous.count && previous.allSatisfy { old in
                after.contains { CFEqual($0, old) }
            }, "A refused child opened another window")
            try require(after.allSatisfy { candidate in
                sheets(candidate).isEmpty &&
                !descendants(candidate).contains { text($0, "AXSubrole") == "AXSecureTextField" }
            }, "A refused child showed a sheet or password field")
            guard let listed = recentArchiveListing(archive.lastPathComponent, entry: name),
                  CFEqual(listed, window), row(child) != nil, let refused = row(name) else {
                throw Failure("The parent no longer lists \(name) after the refusal")
            }
            try require(text(refused, "AXSelected") == "1", "The parent lost its selection after refusing \(name)")
            record("refused nested entry", keys: "Command-Down", ["status": message])
            try checkParent()
        }
        report["nested_refusals"] = [encrypted, disguised]

        // The outer ZIP stores the encrypted child as an ordinary file.
        // Extracting it must copy the bytes without opening the inner archive.
        try selectEntry(encrypted)
        let destination = output.appendingPathComponent("Selected File", isDirectory: true)
        try captureSelectedArchiveMember(
            archive, name: encrypted, data: sealed, destination: destination,
            captureOptions: { _, _ in try checkParent() },
            captureCompletion: { owner, completion in
                try require(CFEqual(owner, window), "The selected extraction changed the outer window")
                try require(shoot("06-nested-ordinary-copy", area: union([owner, completion])),
                            "The selected extraction was not captured")
            })
        try checkParent()
        report["nested_ordinary_copy"] = encrypted
    }
    try press(Key.q, .maskCommand)
    _ = try awaitState("ArcForge did not end after nested navigation") { running() ? nil : true }
    try checkParent()
    report["original_only_and_unchanged"] = true
}

// MARK: App Store Files

func captureAppStoreFavorites() throws {
    let files = FileManager.default
    let documents = files.homeDirectoryForCurrentUser.appendingPathComponent("Documents", isDirectory: true)
    let fixture = documents.appendingPathComponent("ArcForge Pinned Folder Replay \(UUID().uuidString)", isDirectory: true)
    let place = fixture.appendingPathComponent("Pinned Archives", isDirectory: true)
    defer { try? files.removeItem(at: fixture) }
    try files.createDirectory(at: place, withIntermediateDirectories: true)
    let name = "Pinned Fixture.zip"
    let entry = "Folder Grant Notes.txt"
    let file = place.appendingPathComponent(name)
    func makeArchive(_ url: URL, entry: String) throws -> Data {
        let made = run("/usr/bin/python3", ["-I", "-c",
            "import sys, zipfile; archive = zipfile.ZipFile(sys.argv[1], 'x'); archive.writestr(sys.argv[2], sys.argv[2]); archive.close()",
            url.path, entry])
        try require(made.status == 0, "Could not make the pinned folder fixture")
        return try Data(contentsOf: url)
    }
    let before = try makeArchive(file, entry: entry)
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")

    func sidebarItem(_ title: String, in window: AXUIElement) -> AXUIElement? {
        descendants(window).first { item in
            role(item) == "AXRow" && (label(item) == title || cells(item).contains(title))
        }
    }

    func click(_ item: AXUIElement) throws {
        guard let frame = bounds(item), !frame.isEmpty else { throw Failure("A Files control had no visible bounds") }
        clickRow(at: CGPoint(x: frame.midX, y: frame.midY), kinds: [.mouseMoved, .leftMouseDown, .leftMouseUp], button: .left)
    }

    // Identify the Files workspace by the control this replay actually uses.
    // The title and subrole of an untitled window can vary between macOS releases.
    func filesWorkspace(_ phase: String) throws -> (AXUIElement, AXUIElement) {
        try awaitState("The Files sidebar did not expose Pin Folder to Sidebar \(phase)", timeout: 45) {
            guard foreground() else { return nil }
            let windows = elements(arcforge, "AXWindows")
            report["files_workspace_\(phase)"] = [
                "windows": windows.count, "standard_window": archiveWindow() != nil,
                "focused_window": focusedWindow() != nil
            ] as [String: Any]
            for window in windows where role(window) == "AXWindow" {
                if let button = descendants(window).first(where: {
                    role($0) == "AXButton" && label($0) == "Pin Folder to Sidebar"
                }) {
                    return (window, button)
                }
            }
            return nil
        }
    }

    let (window, add) = try filesWorkspace("at_launch")
    try click(add)
    _ = try? awaitState("The pin folder panel", timeout: 3) { currentPicker("Open") ?? currentPicker("Choose") }
    try chooseSandboxPath(place)
    _ = try awaitState("Files did not show the selected folder") { sidebarItem(place.lastPathComponent, in: window) }

    let grants = files.homeDirectoryForCurrentUser.appendingPathComponent(
        "Library/Containers/com.stokaro.arcforge/Data/Library/Application Support/ArcForge/folder-access.json")
    let nativePath = place.resolvingSymlinksInPath().path.utf8.map { String(format: "%02x", $0) }.joined()
    func pinnedIdentity() -> String? {
        guard let data = try? Data(contentsOf: grants),
              let stored = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let folders = stored["folders"] as? [[String: Any]] else { return nil }
        let matches = folders.filter {
            let path = $0["path"] as? [String: String]
            return path?["encoding"] == "unix-bytes-hex" && path?["value"] == nativePath
        }
        guard matches.count == 1, let identity = matches[0]["identity"] as? String,
              identity.hasPrefix("volume:"), identity.contains(":born:") else { return nil }
        return identity
    }
    let firstIdentity = try awaitState("The sandbox did not record the pinned folder with a volume-qualified identity",
                                       pinnedIdentity)
    report["volume_qualified_folder_bookmark_written"] = true
    try shoot("01-folder-pinned", window: window)

    let first = processIdentifier()
    try press(Key.q, .maskCommand)
    _ = try awaitState("ArcForge did not quit after pinning the folder") { running() ? nil : true }
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    try require(processIdentifier() != first, "ArcForge did not restart")
    let (restarted, _) = try filesWorkspace("after_restart")
    let pinned = try awaitState("The pinned folder did not return after restart") {
        sidebarItem(place.lastPathComponent, in: restarted)
    }
    if sidebarItem(name, in: restarted) == nil {
        try click(pinned)
    }
    _ = try awaitState("The pinned folder did not list its ZIP after restart") {
        currentPicker("Allow") ?? sidebarItem(name, in: restarted)
    }
    try require(currentPicker("Allow") == nil, "The pinned folder asked for access again after restart")
    report["folder_listed_after_restart_without_question"] = true
    try shoot("02-folder-listed-after-restart", window: restarted)
    // The test process changes the folder while the app stays idle.
    // No panel, refresh shortcut or direct file-open event supplies new access.
    let arriving = place.appendingPathComponent("Incoming Notes.zip")
    let renamed = place.appendingPathComponent("Revised Notes.zip")
    func waitForChange(_ operation: String, present: URL?, absent: URL?) throws {
        let listing = try awaitState("The pinned folder did not observe \(operation)", timeout: 20) {
            if currentPicker("Allow") != nil { return false }
            guard sidebarItem(name, in: restarted) != nil else { return nil as Bool? }
            if let present, sidebarItem(present.lastPathComponent, in: restarted) == nil { return nil }
            if let absent, sidebarItem(absent.lastPathComponent, in: restarted) != nil { return nil }
            return true
        }
        try require(listing, "The watcher asked for another grant during \(operation)")
    }
    try require(sidebarItem(arriving.lastPathComponent, in: restarted) == nil &&
                sidebarItem(renamed.lastPathComponent, in: restarted) == nil, "The watcher fixture already exists")
    try files.copyItem(at: file, to: arriving)
    try waitForChange("an added archive", present: arriving, absent: renamed)
    try files.moveItem(at: arriving, to: renamed)
    try waitForChange("a renamed archive", present: renamed, absent: arriving)
    try require(Data(contentsOf: renamed) == before, "The renamed ZIP changed")
    try shoot("03-watched-folder-renamed", window: restarted)
    try files.removeItem(at: renamed)
    try waitForChange("a removed archive", present: nil, absent: renamed)
    try require(!files.fileExists(atPath: arriving.path) && !files.fileExists(atPath: renamed.path),
                "A watcher fixture was left on disk")
    report["folder_watched_after_restart_without_question"] = true
    let refreshed = try awaitState("The original ZIP disappeared after refreshing the folder") {
        sidebarItem(name, in: restarted)
    }
    try click(refreshed)
    let opened = try awaitState("Files did not open its ZIP after restart") {
        currentPicker("Allow") ?? recentArchiveListing(name, entry: entry)
    }
    try require(currentPicker("Allow") == nil, "Opening the ZIP from the folder asked for access again")
    try require(Data(contentsOf: file) == before, "Opening the ZIP changed its bytes")
    report["file_opened_after_restart_without_question"] = true
    report["archive_unchanged"] = true
    try shoot("03-pinned-zip-opened", window: opened)

    // Preserve the original folder and put a different folder at the same path.
    // The existing bookmark must not silently authorize the new contents.
    func quitWorkspace() throws {
        try press(Key.q, .maskCommand)
        _ = try awaitState("ArcForge did not quit between pinned folder checks") { running() ? nil : true }
    }
    try quitWorkspace()
    let retired = fixture.appendingPathComponent("Original", isDirectory: true)
    try files.moveItem(at: place, to: retired)
    try files.createDirectory(at: place, withIntermediateDirectories: false)
    let replacement = place.appendingPathComponent("New.zip")
    let kept = retired.appendingPathComponent(name)
    let replacementEntry = "New Grant.txt"
    let replacementBefore = try makeArchive(replacement, entry: replacementEntry)

    func unchanged() throws -> Bool {
        try Data(contentsOf: kept) == before && Data(contentsOf: replacement) == replacementBefore
            && !files.fileExists(atPath: file.path)
    }
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    let (fresh, _) = try filesWorkspace("after_replacement")
    func requestAccess(in fresh: AXUIElement) throws -> AXUIElement {
        let row = try awaitState("The pinned folder did not return after replacement") {
            sidebarItem(place.lastPathComponent, in: fresh)
        }
        try require(sidebarItem(replacement.lastPathComponent, in: fresh) == nil &&
                    sidebarItem(name, in: fresh) == nil, "Files listed a ZIP before a new grant")
        try click(row)
        let answer = try awaitState("Opening the replacement folder did not request access") {
            currentPicker("Allow") ?? sidebarItem(replacement.lastPathComponent, in: fresh) ?? sidebarItem(name, in: fresh)
        }
        try require(buttons(answer).contains("Allow") && texts(answer).contains {
            $0.contains(place.lastPathComponent) && $0.contains("show the archives in it")
        }, "The replacement folder did not ask for its own grant")
        return answer
    }
    let question = try requestAccess(in: fresh)
    try require(shoot("04-pinned-folder-replaced", area: union([fresh, question])),
                "Could not capture the replacement folder question")
    try pressButton("Cancel", in: question)
    _ = try awaitState("Cancel did not return to Files") {
        currentPicker("Allow") == nil && foreground() ? true : nil
    }
    try require(sidebarItem(replacement.lastPathComponent, in: fresh) == nil &&
                sidebarItem(name, in: fresh) == nil && unchanged(), "Cancel listed a ZIP or changed a fixture")
    // Also rule out an authorization that would take effect only at relaunch.
    let canceledProcess = processIdentifier()
    try quitWorkspace()
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    try require(processIdentifier() != canceledProcess, "ArcForge did not relaunch after Cancel")
    let (retryWindow, _) = try filesWorkspace("after_cancel")
    let retry = try requestAccess(in: retryWindow)
    report["pinned_replacement_cancel_kept_closed"] = true
    try pressButton("Allow", in: retry)
    _ = try awaitState("Allow did not list the replacement ZIP and persist a new folder identity") {
        guard currentPicker("Allow") == nil, let identity = pinnedIdentity(), identity != firstIdentity,
              sidebarItem(replacement.lastPathComponent, in: retryWindow) != nil,
              sidebarItem(name, in: retryWindow) == nil else { return nil as Bool? }
        return true
    }
    try quitWorkspace()
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    let (finalWindow, _) = try filesWorkspace("after_renewal")
    let renewed = try awaitState("The renewed folder did not return after restart") {
        sidebarItem(place.lastPathComponent, in: finalWindow)
    }
    if sidebarItem(replacement.lastPathComponent, in: finalWindow) == nil { try click(renewed) }
    let newRow = try awaitState("The renewed folder did not list its ZIP") {
        currentPicker("Allow") ?? sidebarItem(replacement.lastPathComponent, in: finalWindow)
    }
    try require(currentPicker("Allow") == nil && sidebarItem(name, in: finalWindow) == nil && unchanged(),
                "The renewed folder did not reopen on its own with both archives intact")
    try click(newRow)
    let newListing = try awaitState("The new ZIP did not open from the renewed folder") {
        currentPicker("Allow") ?? recentArchiveListing(replacement.lastPathComponent, entry: replacementEntry)
    }
    try require(currentPicker("Allow") == nil && CFEqual(newListing, finalWindow) && unchanged(),
                "The renewed folder did not open its own ZIP without a new grant")
    report["pinned_replacement_reauthorized_and_reopened"] = true
    report["renewed_folder_opened_unique_entry"] = replacementEntry
    try shoot("05-renewed-folder-after-restart", window: newListing)
}

// MARK: App Store split ZIP folder access

func captureAppStoreSplitZip() throws {
    guard let fixturePath = environment["ARCFORGE_SPLIT_ZIP_FIXTURE"] else {
        throw Failure("Pass the generated split ZIP fixture directory")
    }
    let files = FileManager.default
    let documents = files.homeDirectoryForCurrentUser.appendingPathComponent("Documents", isDirectory: true)
    let fixture = documents.appendingPathComponent("ArcForge Volume Replay \(UUID().uuidString)", isDirectory: true)
    let place = fixture.appendingPathComponent("Split ZIP Volumes", isDirectory: true)
    let retired = fixture.appendingPathComponent("Previous Volumes", isDirectory: true)
    defer { try? files.removeItem(at: fixture) }
    try files.createDirectory(at: place, withIntermediateDirectories: true)
    let names = ["Field.z01", "Field.z02", "Field.zip"]
    let input = URL(fileURLWithPath: fixturePath, isDirectory: true)
    let volumes = try names.map { try Data(contentsOf: input.appendingPathComponent($0)) }
    try require(volumes.map(\.count) == [65_536, 65_512, 1_046], "Unexpected split ZIP fixture")
    let ending = place.appendingPathComponent("Field.zip")
    for (name, bytes) in zip(names, volumes) {
        try bytes.write(to: place.appendingPathComponent(name))
    }
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]

    func unchanged(_ folder: URL) throws -> Bool {
        let present = try files.contentsOfDirectory(atPath: folder.path).sorted()
        let contents = try names.map { try Data(contentsOf: folder.appendingPathComponent($0)) }
        return present == names.sorted() && contents == volumes
    }

    func folderQuestion() -> AXUIElement? {
        currentPicker("Allow").flatMap { picker in
            texts(picker).contains {
                $0.contains(place.lastPathComponent) && $0.contains("open the other files of “Field.zip”")
            } ? picker : nil
        }
    }

    func listing() -> AXUIElement? {
        recentArchiveListing("Field.zip", entry: "Field Notes")
    }

    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: ending)
    let first = try awaitState("Opening Field.zip did not ask for its volume folder", folderQuestion)
    try require(listing() == nil, "The set opened before its folder was allowed")
    try require(shoot("01-split-zip-folder-access", area: union([archiveWindow(), first])),
                "The split ZIP folder access panel was not captured")
    try pressButton("Cancel", in: first)
    let refusal = try awaitState("Cancel did not leave the split ZIP volume alert") { currentPicker("Choose File…") }
    try require(listing() == nil && unchanged(place), "Cancel opened the set or changed a volume")
    report["cancel_left_set_closed_and_unchanged"] = true
    try pressButton("Cancel", in: refusal)
    _ = try awaitState("The split ZIP volume alert did not close") {
        currentPicker("Choose File…") == nil ? true : nil
    }

    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: ending)
    let retry = try awaitState("Opening the ZIP again did not offer folder access", folderQuestion)
    try pressButton("Allow", in: retry)
    let opened = try awaitState("Allow did not open the split ZIP", listing)
    try shoot("02-split-zip-opened", window: opened)
    report["opened_with_folder_access"] = true
    let originalProcess = processIdentifier()
    try press(Key.q, .maskCommand)
    _ = try awaitState("ArcForge did not quit after opening the split ZIP") { running() ? nil : true }
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: ending)
    try require(processIdentifier() != originalProcess, "ArcForge did not restart for the split ZIP")
    _ = try awaitState("The split ZIP neither reopened nor requested access") { currentPicker("Allow") ?? listing() }
    try require(currentPicker("Allow") == nil, "Restart asked for access to the already approved folder")
    report["reopened_with_saved_folder_access"] = true
    try press(Key.t, .maskCommand)
    let verified = try awaitState("Test Archive did not verify all 28 entries") {
        archiveWindow().flatMap { window in
            sheets(window).first { sheet in
                texts(sheet).contains("All 28 entries in “Field.zip” are intact.")
                    && buttons(sheet).contains("OK")
            }
        }
    }
    try require(shoot("03-split-zip-verified-after-restart", area: union([archiveWindow(), verified])),
                "The split ZIP integrity result was not captured")
    try pressButton("OK", in: verified)
    report["entries_verified_after_restart"] = 28
    try require(unchanged(place), "Opening and testing changed an original volume")

    try press(Key.q, .maskCommand)
    _ = try awaitState("ArcForge did not quit before the folder replacement") { running() ? nil : true }
    try files.moveItem(at: place, to: retired)
    try files.copyItem(at: retired, to: place)
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: ending)
    let renewed = try awaitState("The replacement volume folder neither opened nor requested access") {
        folderQuestion() ?? listing()
    }
    try require(buttons(renewed).contains("Allow") && listing() == nil,
                "The old folder grant opened the replacement")
    try require(shoot("04-split-zip-reauthorize-after-replacement", area: union([archiveWindow(), renewed])),
                "The replacement folder request was not captured")
    try pressButton("Cancel", in: renewed)
    let replacementRefusal = try awaitState("Cancel did not leave the replacement set closed") {
        currentPicker("Choose File…")
    }
    try require(listing() == nil && unchanged(place) && unchanged(retired),
                "Cancel changed or opened one of the split ZIP sets")
    try pressButton("Cancel", in: replacementRefusal)
    report["replacement_folder_requested_new_access"] = true
    report["original_and_replacement_volumes_unchanged"] = true
}

// MARK: App Store creation and every format

/// Returning from Go to Folder can precede the selection in the Open
/// panel. In that interval Return does nothing. Confirm once the panel
/// accepts a file, then check the new input count on the owning sheet.
func chooseCreationInput(_ file: URL) throws {
    let panel = try? awaitState("New Archive's file picker", timeout: 3, sandboxOpenPicker)
    if panel != nil { pause(0.4) }
    try chooseSandboxPath(file) {
        if panel != nil || sandboxOpenPicker() != nil {
            _ = try awaitState("The file panel did not enable Open for \(file.lastPathComponent)") {
                guard let picker = sandboxOpenPicker() else { return nil as AXUIElement? }
                return descendants(picker).first { node in
                    role(node) == "AXButton" && ["Open", "Choose"].contains(label(node) ?? "")
                        && text(node, "AXEnabled") == "1"
                }
            }
        } else {
            // Some remote panels never enter this process's AX tree.
            pause(0.6)
        }
        try press(Key.enter)
    }
}

/// The sheet that asks for access to `folder`, saying what for.
func folderAccessQuestion(_ folder: URL, _ purpose: String) -> AXUIElement? {
    // New Archive is a sheet itself, and the question is a sheet on it.
    var picker = currentPicker("Allow")
    while let inner = sheets(picker).first(where: { buttons($0).contains("Allow") }) { picker = inner }
    return picker.flatMap { picker in
        texts(picker).contains { $0.contains(folder.lastPathComponent) && $0.contains(purpose) } ? picker : nil
    }
}

/// J23. Run only on the packaged App Store scene with a local test purchase.
/// The transfer file lives outside the folder granted to New Archive.
func checkSandboxPreset(_ place: URL) throws {
    let file = place.appendingPathComponent("Studio presets.json")
    let transfer = Data(#"{"version":1,"presets":[{"name":"Print handoff","preset":{"version":1,"kind":"create","after":{"version":1,"notify":true,"programs":[{"program":"/usr/bin/true","arguments":[]}]}}}]}"#.utf8)
    try transfer.write(to: file, options: .withoutOverwriting)
    let settings = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(
        "Library/Containers/com.stokaro.arcforge/Data/Library/Application Support/ArcForge/settings.json")
    func saved(program: Bool) -> Bool {
        guard let data = try? Data(contentsOf: settings),
              let values = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              let presets = values["presets"] as? [[String: Any]],
              let item = presets.first(where: { $0["name"] as? String == "Print handoff" }),
              let id = item["id"] as? String,
              (values["approved_preset_programs"] as? [String: String])?[id] == nil,
              let value = item["value"] as? [String: Any],
              let after = value["after"] as? [String: Any], after["notify"] as? Bool == true
        else { return false }
        let programs = after["programs"] as? [[String: Any]] ?? []
        return program ? programs.count == 1 && programs[0]["program"] as? String == "/usr/bin/true" : programs.isEmpty
    }
    let window = try openSettings()
    _ = try select("Presets", in: window, table: "pages")
    try pressButton("Import…", in: window)
    try chooseCreationInput(file)
    let review = try awaitState("Settings did not explain the App Store restriction") {
        sheets(window).first { buttons($0).contains("Import") && texts($0).contains { $0.contains("cannot run programs") } }
    }
    try pressButton("Import", in: review)
    _ = try awaitState("The program did not survive import or the wrong preset was selected") {
        guard saved(program: true), let table = node("row.100", in: window),
              let row = selected(table).first, cells(row).contains("Print handoff") else { return nil as Bool? }
        return true
    }
    for cancel in [true, false] {
        try pressButton("Edit…", in: window)
        let editor = try awaitState("Missing the imported preset editor") { formWindow("ArcForgePreset") }
        _ = try select("Afterward", in: editor, table: "pages")
        _ = try awaitState("Missing Remove Programs") { buttons(editor).contains("Remove Programs") ? true : nil }
        try require(!buttons(editor).contains("Allow These Programs"), "The sandbox offered program approval")
        if cancel { try shoot("J23-restricted", window: editor) }
        try pressButton("Remove Programs", in: editor)
        _ = try awaitState("The draft still contains a program") {
            buttons(editor).contains("Remove Programs") ? nil : true
        }
        try require(saved(program: true), "Removing a program bypassed Save")
        if !cancel { try shoot("J23-removed", window: editor) }
        try pressButton(cancel ? "Cancel" : "Save", in: editor)
        _ = try awaitState("The saved program or notification did not match the editor decision") {
            formWindow("ArcForgePreset") == nil && saved(program: cancel) ? true : nil
        }
    }
    try require(try Data(contentsOf: file) == transfer, "Editing a preset overwrote the transfer file")
    report["import_preserved_restricted_action"] = true
    report["remove_programs_kept_notification_after_save"] = true
}

/// New Archive in the App Sandbox (#1124, #1125): the files come from the
/// panel, so their folder is not allowed yet. Create asks for it once, and
/// writes nothing without it. The folder stays allowed after a restart, and an
/// archive in parts needs no more than that.
func captureAppStoreCreation() throws {
    let files = FileManager.default
    let place = files.homeDirectoryForCurrentUser
        .appendingPathComponent("Documents/ArcForge Creation Replay \(UUID().uuidString)", isDirectory: true)
    let input = place.appendingPathComponent("Exhibition", isDirectory: true)
    try files.createDirectory(at: input, withIntermediateDirectories: true)
    defer { try? files.removeItem(at: place) }
    var noise = Data(count: 300_000)
    var state: UInt64 = 0x9E37_79B9_7F4A_7C15
    for index in noise.indices {
        // Not compressible, so the parts have a known size.
        state ^= state << 13; state ^= state >> 7; state ^= state << 17
        noise[index] = UInt8(truncatingIfNeeded: state)
    }
    let inputs = ["Overview.txt": Data("Design brief for the exhibition.\n".utf8), "Recording.bin": noise,
                  "Publish.sh": Data("#!/bin/sh\necho published\n".utf8)]
    for (name, data) in inputs { try data.write(to: input.appendingPathComponent(name)) }
    try files.setAttributes([.posixPermissions: 0o755], ofItemAtPath: input.appendingPathComponent("Publish.sh").path)
    let names = inputs.keys.sorted()
    func listed() throws -> [String] { try files.contentsOfDirectory(atPath: input.path).sorted() }
    func inputsUnchanged() throws -> Bool {
        try inputs.allSatisfy { try Data(contentsOf: input.appendingPathComponent($0.key)) == $0.value }
    }
    /// Open New Archive and choose `chosen` in its panel.
    func newArchive(_ chosen: [String]) throws -> AXUIElement {
        // The empty workspace can appear before the local StoreKit grant.
        // A form opened at Free intentionally has no Password or Parts page.
        _ = try awaitState("The seeded store did not enable the Save toolbar item", timeout: 30) {
            toolbarItem { label($0) == "Save" }
        }
        try press(Key.n, .maskCommand)
        for (index, name) in chosen.enumerated() {
            let sheet = try awaitState("New Archive did not offer to add files") { currentPicker("Add Files…") }
            try pressButton("Add Files…", in: sheet)
            try chooseCreationInput(input.appendingPathComponent(name))
            let expected = index == 0 ? "1 file, " : "\(index + 1) files, "
            _ = try awaitState("New Archive did not accept \(name)") {
                currentPicker("Create").flatMap { sheet in hasFileSummary(sheet, expected) ? sheet : nil }
            }
        }
        return try awaitState("New Archive is gone") { currentPicker("Create") }
    }
    /// The files that a step wrote beside the inputs.
    func written(after before: [String], _ count: (Int) -> Bool) throws -> [String] {
        try awaitState("New Archive wrote nothing beside its files", timeout: 40) {
            let new = ((try? listed()) ?? []).filter { !before.contains($0) }
            return count(new.count) && !new.contains { $0.hasPrefix(".") } ? new : nil
        }
    }
    func closeArchive(named name: String) throws {
        _ = try awaitState("ArcForge did not open \(name) after it made it", timeout: 40) {
            archiveWindow().flatMap { text($0, "AXTitle") }?.contains(name) == true ? true : nil
        }
    }

    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    _ = try awaitState("The app did not start with an empty window", emptyWorkspace)

    // Without the folder nothing is written, and the answers stay.
    var sheet = try newArchive(names)
    try pressButton("Create", in: sheet)
    let refusal = try awaitState("Create did not ask for the folder beside the files") { folderAccessQuestion(input, "save") }
    _ = shoot("01-create-asks-for-the-folder", area: union([archiveWindow(), refusal]))
    try require(listed() == names, "New Archive wrote before it had the folder")
    try pressButton("Cancel", in: refusal)
    sheet = try awaitState("Cancel closed New Archive") {
        currentPicker("Create").flatMap { sheet in texts(sheet).contains { $0.contains("may not write there") } ? sheet : nil }
    }
    _ = shoot("02-create-refused", area: union([archiveWindow(), sheet]))
    try require(listed() == names && inputsUnchanged(), "Cancel wrote or changed a file")
    report["cancel_wrote_nothing_and_kept_the_answers"] = true

    try pressButton("Create", in: sheet)
    let question = try awaitState("Create did not ask again") { folderAccessQuestion(input, "save") }
    try pressButton("Allow", in: question)
    let first = try written(after: names) { $0 == 1 }
    try closeArchive(named: first[0])
    let whole = input.appendingPathComponent(first[0])
    let check = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        from pathlib import Path
        with zipfile.ZipFile(sys.argv[1]) as archive:
            assert archive.testzip() is None
            found = {name.rsplit('/', 1)[-1]: archive.read(name) for name in archive.namelist() if not name.endswith('/')}
            assert found == {name: (Path(sys.argv[2]) / name).read_bytes() for name in sys.argv[3:]}, sorted(found)
            modes = {info.filename.rsplit('/', 1)[-1]: info.external_attr >> 16 & 0o777 for info in archive.infolist()}
            assert modes['Publish.sh'] == 0o755, modes
        """, whole.path, input.path] + names)
    try require(check.status == 0, "The new ZIP does not hold the files: \(check.output)")
    try require(inputsUnchanged(), "Creating changed a file")
    let mode = (try files.attributesOfItem(atPath: whole.path)[.posixPermissions] as? NSNumber)?.intValue ?? 0
    report["new_archive_mode"] = String(mode, radix: 8)
    report["created_after_allow"] = first[0]

    // In several parts, into the folder that is allowed now.
    var before = try listed()
    sheet = try newArchive(["Recording.bin"])
    try pressButton("More Options", in: sheet)
    for _ in 0..<4 { try pressButton("Continue", in: sheet) }
    let several = try awaitState("The page Parts does not offer several parts") {
        descendants(sheet).first { role($0) == "AXRadioButton" && label($0) == "Several parts" }
    }
    AXUIElementPerformAction(several, "AXPress" as CFString)
    pause(0.8)
    let sizes = try awaitState("Several parts has no list of sizes") {
        descendants(sheet).first { role($0) == "AXPopUpButton" && label($0)?.contains("Size of a part") == true }
    }
    AXUIElementSetMessagingTimeout(sizes, 0.5)
    AXUIElementPerformAction(sizes, "AXPress" as CFString)
    let own = try awaitState("The list of sizes did not open") {
        descendants(sizes).first { role($0) == "AXMenuItem" && text($0, "AXTitle") == "Another size" && bounds($0) != nil }
    }
    AXUIElementPerformAction(own, "AXPress" as CFString)
    let field = try awaitState("Another size has no field") { descendants(sheet).first { role($0) == "AXTextField" } }
    AXUIElementSetAttributeValue(field, "AXFocused" as CFString, kCFBooleanTrue)
    try press(Key.a, .maskCommand)
    try type("100 kB")
    try press(Key.tab)
    pause(0.8)
    _ = shoot("03-several-parts", area: union([archiveWindow(), sheet]))
    try pressButton("Create", in: sheet)
    let parts = try written(after: before) { $0 >= 4 }
    try require(currentPicker("Allow") == nil, "An archive in parts asked for the folder again")
    guard let last = parts.first(where: { $0.hasSuffix(".zip") }) else { throw Failure("The set has no .zip: \(parts)") }
    try closeArchive(named: String(last.dropLast(4)))
    report["parts"] = parts.sorted()
    let joined = place.appendingPathComponent("joined.zip")
    let join = run("/usr/bin/zip", ["-q", "-s", "0", input.appendingPathComponent(last).path, "--out", joined.path])
    let whether = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1]) as archive:
            assert [archive.read(name) for name in archive.namelist()] == [open(sys.argv[2], 'rb').read()]
        """, joined.path, input.appendingPathComponent("Recording.bin").path])
    try require(join.status == 0 && whether.status == 0, "The parts do not make the file again: \(join.output) \(whether.output)")
    report["parts_joined_by_another_program"] = true

    // The folder is still allowed after a restart.
    let process = processIdentifier()
    try press(Key.q, .maskCommand)
    _ = try awaitState("ArcForge did not quit") { running() ? nil : true }
    before = try listed()
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    try require(processIdentifier() != process, "ArcForge did not restart")
    sheet = try newArchive(["Overview.txt"])
    try pressButton("Create", in: sheet)
    let again = try awaitState("New Archive neither wrote nor asked after the restart", timeout: 40) { () -> [String]? in
        if currentPicker("Allow") != nil { return [] }
        let new = ((try? listed()) ?? []).filter { !before.contains($0) }
        return new.isEmpty ? nil : new
    }
    try require(!again.isEmpty, "The allowed folder was asked for again after a restart")
    report["folder_stays_allowed_after_restart"] = true
    try require(inputsUnchanged(), "Creating changed a file")
    report["inputs_unchanged"] = true
    let output = try awaitState("The restarted app did not finish writing a ZIP", timeout: 40) {
        (try? listed())?.first { !before.contains($0) && !$0.hasPrefix(".") && $0.hasSuffix(".zip") }
    }
    try closeArchive(named: String(output.dropLast(4)))
    try checkSandboxPreset(place)
}

/// One small archive of every format in the App Sandbox, and the ones that keep
/// data in files beside them. ARCFORGE_SANDBOX_SAMPLES is the list of
/// scripts/generate_sandbox_samples.py.
func captureAppStoreFormats() throws {
    struct Sample: Decodable { let id, path, folder, entry: String; let files: [String] }
    struct Samples: Decodable { let alone, sets: [Sample] }
    guard let list = environment["ARCFORGE_SANDBOX_SAMPLES"] else { throw Failure("Set ARCFORGE_SANDBOX_SAMPLES") }
    let samples = try JSONDecoder().decode(Samples.self, from: Data(contentsOf: URL(fileURLWithPath: list)))
    let files = FileManager.default
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    var opened: [String] = [], problems: [String: String] = [:], tested: [String: String] = [:]

    func bytes(_ sample: Sample) throws -> [String: String] {
        let folder = URL(fileURLWithPath: sample.folder)
        return try Dictionary(uniqueKeysWithValues: files.contentsOfDirectory(atPath: sample.folder).map {
            ($0, digest(folder.appendingPathComponent($0)))
        })
    }
    func listing(_ sample: Sample) -> AXUIElement? {
        recentArchiveListing(URL(fileURLWithPath: sample.path).lastPathComponent, entry: sample.entry)
    }
    /// What is on screen when a sample did not open.
    func seen() -> String {
        elements(arcforge, "AXWindows").flatMap { window in sheets(window).flatMap(texts) + [text(window, "AXTitle") ?? ""] }
            .filter { !$0.isEmpty }.joined(separator: " | ")
    }
    func dismiss() throws {
        for _ in 0..<3 where !sheets(archiveWindow()).isEmpty { try press(Key.escape); pause(0.4) }
    }
    func sampleWindow(_ sample: Sample) -> AXUIElement? {
        let name = URL(fileURLWithPath: sample.path).lastPathComponent
        return elements(arcforge, "AXWindows").first {
            text($0, "AXSubrole") == "AXStandardWindow" && text($0, "AXTitle")?.contains(name) == true
        }
    }
    /// Command-W closes the archive, leaving an empty workspace. To close an
    /// extra window use its standard close button, just as the title bar does.
    func close(_ sample: Sample) throws {
        guard let window = sampleWindow(sample) else { throw Failure("No window for \(sample.id): \(seen())") }
        let documents = elements(arcforge, "AXWindows").filter { text($0, "AXSubrole") == "AXStandardWindow" }
        if documents.count > 1 {
            guard let button = element(window, "AXCloseButton"),
                  AXUIElementPerformAction(button, "AXPress" as CFString) == .success
            else { throw Failure("Could not close the window of \(sample.id)") }
            _ = try awaitState("The window of \(sample.id) did not close") {
                elements(arcforge, "AXWindows").contains { CFEqual($0, window) } ? nil : true
            }
        } else {
            try require(focusedWindow().map { CFEqual($0, window) } == true, "Wrong window for \(sample.id)")
            try press(Key.w, .maskCommand)
            _ = try awaitState("The archive \(sample.id) did not close") { emptyWorkspace() }
        }
        try require(sampleWindow(sample) == nil, "A second window still has \(sample.id)")
    }
    /// Open a sample as Finder does, with ArcForge named. macOS opens no .exe
    /// this way, so those are chosen in the open panel.
    func open(_ sample: Sample) throws {
        let file = URL(fileURLWithPath: sample.path)
        guard file.pathExtension == "exe" else {
            return try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: file)
        }
        try press(Key.o, .maskCommand)
        _ = try awaitState("The Open panel did not appear for the archive") { currentPicker("Open") }
        pause(0.4)
        try chooseSandboxPath(file)
    }
    /// The files below the folder of the samples that ArcForge has open.
    func openFiles() -> [String] {
        run("/usr/sbin/lsof", ["-a", "-p", "\(processIdentifier())", "-Fn"]).output.split(separator: "\n")
            .filter { $0.contains("/Sandbox Samples/") }.map { String($0.dropFirst()) }
    }
    func test(_ sample: Sample) throws {
        try press(Key.t, .maskCommand)
        let result = try awaitState("Test Archive gave no answer for \(sample.id): \(seen())", timeout: 40) {
            sheets(archiveWindow()).first { buttons($0).contains("OK") || buttons($0).contains("Done") }
        }
        let said = texts(result).joined(separator: " ")
        tested[sample.id] = String(said.prefix(300))
        for word in ["not permitted", "permission", "may not read", "missing"] {
            try require(!said.localizedCaseInsensitiveContains(word), "\(sample.id): \(said)")
        }
        try press(Key.enter)
        _ = try awaitState("The answer for \(sample.id) did not close") { sheets(archiveWindow()).isEmpty ? true : nil }
    }

    // The log shows how far it came if the job ends early.
    func say(_ text: String) { print(text); fflush(stdout) }
    for sample in samples.alone {
        do {
            let before = try bytes(sample)
            try open(sample)
            let window = try? awaitState("open", timeout: 12) { currentPicker("Allow") ?? listing(sample) }
            try require(window != nil, "did not open: \(seen())")
            try require(currentPicker("Allow") == nil, "asked for access although it is one file: \(seen())")
            try test(sample)
            try require(bytes(sample) == before, "opening changed a file")
            try close(sample)
            opened.append(sample.id)
            say("opened and tested \(sample.id)")
        } catch {
            problems[sample.id] = "\(error)"
            say("PROBLEM \(sample.id): \(error)")
            _ = shoot("problem-" + sample.id.replacingOccurrences(of: "/", with: "-"), arguments: [])
            try? dismiss()
        }
    }
    report["formats_opened"] = opened.sorted()

    var asked: [String] = []
    for sample in samples.sets {
        let folder = URL(fileURLWithPath: sample.folder)
        let question = { folderAccessQuestion(folder, "open the other files of") }
        do {
            let before = try bytes(sample)
            try open(sample)
            var panel = try awaitState("no question for the folder: \(seen())", question)
            if asked.count < 4 {
                _ = shoot("folder-question-" + sample.id.replacingOccurrences(of: "/", with: "-"),
                          area: union([archiveWindow(), panel]))
            }
            // Cancel leaves the files alone, and the next try asks again.
            try pressButton("Cancel", in: panel)
            _ = try awaitState("Cancel did not close the question") { question() == nil ? true : nil }
            try dismiss()
            try require(bytes(sample) == before, "Cancel changed a file")
            // VPK, ACE and ARJ can show the index from the first file alone.
            // Reopening an existing document would only focus that window.
            if sampleWindow(sample) != nil { try close(sample) }
            try open(sample)
            panel = try awaitState("no second question: \(seen())", question)
            try pressButton("Allow", in: panel)
            _ = try awaitState("did not open with its folder: \(seen())", timeout: 25) { listing(sample) }
            try require(question() == nil, "asked again after Allow")
            try test(sample)
            try require(bytes(sample) == before, "opening changed a file")
            try close(sample)
            asked.append(sample.id)
            say("asked for the folder of \(sample.id), opened and tested it")
        } catch {
            problems[sample.id] = "\(error)"
            say("PROBLEM \(sample.id): \(error)")
            _ = shoot("problem-" + sample.id.replacingOccurrences(of: "/", with: "-"), arguments: [])
            try? dismiss()
        }
    }
    report["sets_asked_for_their_folder_and_opened"] = asked.sorted()
    // The files of closed windows are closed, too. Only the last window stays.
    pause(1)
    let left = openFiles()
    report["files_open_at_the_end"] = left
    report["tested"] = tested
    report["problems"] = problems
    try require(problems.isEmpty, "\(problems.count) samples: \(problems.map { "\($0.key): \($0.value)" }.sorted().joined(separator: "; "))")
}

/// The trial and the purchases in the packaged app, against Apple's local test
/// store that scripts/check_macos_store_purchases.py keeps open. ARCFORGE_TEST_STORE
/// is the folder for its commands.
func captureAppStorePurchases() throws {
    guard let folder = environment["ARCFORGE_TEST_STORE"].map({ URL(fileURLWithPath: $0) }) else {
        throw Failure("Set ARCFORGE_TEST_STORE")
    }
    let trial = "com.stokaro.arcforge.trial", pro = "com.stokaro.arcforge.pro", upgrade = "com.stokaro.arcforge.ultimate.upgrade"
    var number = 0
    func store(_ command: String) throws {
        number += 1
        try Data(command.utf8).write(to: folder.appendingPathComponent("\(number)"), options: .atomic)
        let waitsForGrants = command == "grants" || command.hasPrefix("grants ") || command.hasPrefix("delivered ")
        let answer = try awaitState("The test store did not answer \(command)", timeout: waitsForGrants ? 40 : 20) {
            try? String(contentsOf: folder.appendingPathComponent("\(number).answer"), encoding: .utf8)
        }
        try require(answer == "done", "The test store: \(command) \(answer)")
        record("test store: \(command)", keys: "")
    }
    func levels() -> AXUIElement? {
        elements(arcforge, "AXWindows").first { text($0, "AXTitle") == "ArcForge Pro and Ultimate" }
    }
    func said(_ part: String) -> Bool { levels().map(texts)?.contains { $0.contains(part) } == true }
    func shows(_ part: String, timeout: Double = 20) throws {
        do {
            _ = try awaitState("The window does not say \(part)", timeout: timeout) { said(part) ? true : nil }
        } catch {
            // Include the final response of the test store, not the initial window.
            throw Failure("\(error) Window after waiting: \(levels().map(texts) ?? [])")
        }
    }
    func button(_ part: String) -> AXUIElement? {
        levels().flatMap { window in
            descendants(window).first { role($0) == "AXButton" && (label($0) ?? "").contains(part) }
        }
    }
    func choose(_ part: String) throws {
        let found = try awaitState("The window has no button \(part)", timeout: 20) { button(part) }
        try require(AXUIElementPerformAction(found, "AXPress" as CFString) == .success, "\(part) could not be pressed")
        record("pressed \(part)", keys: "")
    }
    // Wait for the sheet to finish before checking the unchanged level.
    // An enabled button alone can also be the state before AXPress ran.
    func ready(_ title: String, after notice: String? = nil) throws {
        _ = try awaitState("The store did not return to \(title)", timeout: 30) { () -> AXUIElement? in
            if let notice, said(notice) { return nil }
            guard let action = button(title), text(action, "AXEnabled") == "1" else { return nil }
            return action
        }
    }
    func openLevels(fromFreeMenu: Bool = false) throws {
        // After a relaunch Control-F2 can leave the Apple menu selected.
        // Target the app menu by name before inspecting the purchase command.
        _ = try awaitState("The workspace did not appear before opening the levels", timeout: 60) { archiveWindow() }
        let (menu, _) = try openMenu("ArcForge", keyboardFirst: false)
        guard let item = elements(menu).first(where: { text($0, "AXTitle")?.contains("Ultimate") == true }) else {
            throw Failure("The menu of ArcForge has no command for the levels: \(lines(menu))")
        }
        if fromFreeMenu {
            let title = "ArcForge Pro and Ultimate…"
            try require(text(item, "AXTitle") == title && text(item, "AXEnabled") == "1",
                        "The free level has no active comparison command")
            try highlight(title, in: menu)
            guard let frame = bounds(menu), let document = archiveWindow().flatMap(bounds) else {
                throw Failure("The menu or the free document disappeared")
            }
            try require(shoot("L01", area: frame.union(document).intersection(display)),
                        "Could not capture the comparison command")
            try press(Key.enter)
        } else {
            AXUIElementPerformAction(item, "AXPress" as CFString)
        }
        _ = try awaitState("The window of the levels did not open", levels)
    }
    func restart() throws {
        let previous = launched
        quit()
        try require(previous?.isTerminated != false, "The previous ArcForge process did not terminate")
        try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
        try require(launched?.processIdentifier != previous?.processIdentifier, "ArcForge reused the previous process")
        try openLevels()
    }
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    let place = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Documents/ArcForge Levels \(UUID().uuidString)")
    try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: place) }
    let notes = place.appendingPathComponent("Notes.zip"), field = place.appendingPathComponent("Field Data.rar")
    let made = run("/usr/bin/python3", ["-I", "-c", "import sys, zipfile\nwith zipfile.ZipFile(sys.argv[1], 'x') as z: z.writestr('Plan.txt', 'Monday\\n')", notes.path])
    try require(made.status == 0, "Could not make the ZIP: \(made.output)")
    try FileManager.default.copyItem(atPath: "tests/fixtures/rars/rar50/multifile.rar", toPath: field.path)

    /// The names of the toolbar's items in their order. It saves its layout by
    /// itself, and groups come and go with the level.
    func toolbar() -> [String] {
        guard let bar = toolbarItem({ role($0) == "AXToolbar" }) ?? archiveWindow().flatMap({ window in
            elements(window).first { role($0) == "AXToolbar" }
        }) else { return [] }
        return descendants(bar, limit: 300).filter { ["AXButton", "AXMenuButton", "AXPopUpButton", "AXRadioButton"].contains(role($0)) }
            .compactMap(label).filter { !$0.isEmpty }
    }
    func checkToolbar(_ name: String) throws {
        pause(1.5)
        let items = toolbar()
        toolbars[name] = items
        let twice = Dictionary(grouping: items, by: { $0 }).filter { $0.value.count > 1 }.keys
        try require(twice.isEmpty, "\(name): the toolbar has \(twice.sorted()) twice: \(items)")
        if let window = archiveWindow() { try shoot("toolbar-\(name)", window: window) }
    }
    var toolbars: [String: [String]] = [:]
    defer { report["toolbars"] = toolbars }

    let emptyAccount = "The App Store has no purchase of ArcForge for this Apple Account."
    let upgradeButton = "Upgrade to ArcForge Ultimate"
    func ownsBothCards() -> Bool {
        // Pro alone can display one Bought label with no upgrade price.
        let bought = levels().map(texts)?.filter { $0.contains("Bought") }.count
        return bought == 2 && button("Buy ArcForge") == nil && button(upgradeButton) == nil
            && button("Start 14-day Trial") == nil
    }

    // Start with a fresh store. Before quitting, require the app to finish
    // delivery. Check the same grant and the ledger after launch and sync.
    try store("only")
    try store("grants")
    try restart()
    _ = try awaitState("The direct Ultimate price did not appear", timeout: 30) { button("Buy ArcForge Ultimate") }
    try require(button("Upgrade to ArcForge Ultimate") == nil, "A new account was offered the Pro upgrade")
    try choose("Buy ArcForge Ultimate")
    // Record which state preceded a missing direct-purchase confirmation.
    // The test store and the two cards can update at different times.
    let ultimateID = "com.stokaro.arcforge.ultimate"
    let thanks = "Thank you. You have ArcForge Ultimate."
    var observations = [String]()
    do {
        _ = try awaitState("The direct purchase did not confirm Ultimate", timeout: 20) {
            let view = levels().map(texts) ?? []
            let cards = view.filter { $0.contains("Bought") }.count
            let confirmed = view.contains(where: { $0.contains(thanks) })
            let status = confirmed ? "confirmed"
                : view.contains(where: { $0.contains("The purchase is not active") }) ? "inactive"
                : view.contains(where: { $0.contains("Waiting for the App Store") }) ? "waiting"
                : view.contains(where: { $0.contains("could not verify") }) ? "unverified"
                : "no confirmation"
            let sample = "\(cards) bought, \(status)"
            if observations.last != sample && observations.count < 24 { observations.append(sample) }
            return confirmed ? true : nil
        }
    } catch {
        report["direct_ultimate_observations"] = observations
        // Preserve the original failure even if the independent host
        // subsequently finds an active grant and a finished transaction.
        var checks = [String]()
        for command in ["only", "delivered"] {
            do {
                try store("\(command) \(ultimateID)")
                checks.append("\(command) passed")
            } catch {
                checks.append("\(command) failed")
            }
        }
        throw Failure("\(error). Observed \(observations). Test store \(checks)")
    }
    try store("only \(ultimateID)")
    try store("delivered \(ultimateID)")
    try restart()
    _ = try awaitState("The new process did not show ownership of Pro and Ultimate") {
        ownsBothCards() ? true : nil
    }
    try store("delivered com.stokaro.arcforge.ultimate")
    report["direct_ultimate_finished_before_restore"] = true
    try choose("Restore Purchases")
    // Query the independent XCTest host even if the packaged app lost the
    // entitlement. A successful sync must not create another transaction.
    _ = try awaitState("Restore Purchases did not finish", timeout: 45) {
        said("Your purchases are restored.") || said("The App Store did not confirm")
            || said("The App Store has no purchase") || said("macOS could not verify")
            || said("ArcForge could not check") ? true : nil
    }
    try store("only com.stokaro.arcforge.ultimate")
    try store("delivered com.stokaro.arcforge.ultimate")
    try require(!said("macOS could not verify") && !said("ArcForge could not check"), "Restore did not verify every purchase")
    try shows("Your purchases are restored.")
    try require(ownsBothCards(), "Restore did not retain both owned cards")
    try shoot("04-ultimate-restored", window: levels()!)
    report["restored_direct_ultimate"] = true

    // Also cover Apple's no-purchases test with an empty transaction list.
    quit()
    try store("clear")
    try store("only")
    try store("grants")
    try restart()
    _ = try awaitState("The trial was not offered on the empty account", timeout: 30) { button("Start 14-day Trial") }
    try choose("Restore Purchases")
    try shows(emptyAccount, timeout: 45)
    try require(!said("Bought") && button("Start 14-day Trial") != nil, "Restore changed an empty account")
    try store("only")
    try shoot("04-empty-account", window: levels()!)
    report["restored_empty_account"] = true
    quit()
    try store("clear")

    try store("only")
    try store("grants")

    // macOS 27.0.1 can stall when the test host itself initiates a
    // purchase. Use a separate sandboxed client with the same bundle
    // identifier. A timeout, pending result or grant always fails.
    try store("cancel-purchase")
    try store("only")
    let client = Process()
    client.executableURL = folder.appendingPathComponent("StoreControl.app/Contents/MacOS/StoreControl")
    let output = Pipe()
    client.standardOutput = output
    try client.run()
    defer { if client.isRunning { client.terminate() } }
    _ = try awaitState("The independent StoreKit client timed out", timeout: 120) {
        client.isRunning ? nil : true
    }
    let control = String(decoding: output.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        .trimmingCharacters(in: .whitespacesAndNewlines)
    try require(client.terminationStatus == 0 && !control.isEmpty, "StoreKit control failed (\(control))")
    try store("canceled \(pro)")
    report["cancellation_control"] = control
    try store("clear")

    // Dismissal must clear the previous notice, leave no grant and
    // return to an enabled purchase button.
    try store("cancel-purchase")
    try store("only")
    try restart()
    try ready("Buy ArcForge Pro")
    try choose("Restore Purchases")
    try shows(emptyAccount, timeout: 45)
    try store("only")
    try choose("Buy ArcForge Pro")
    try ready("Buy ArcForge Pro", after: emptyAccount)
    try store("canceled \(pro)")
    let unchanged = said("Free") && !said("Bought") && !said("Thank you") && !said("waits for an approval")
                && !said("You already requested this purchase.")
                && button("Start 14-day Trial") != nil && button(upgradeButton) == nil
    let quiet = !said("The App Store") && !said("macOS could not verify") && !said("This Mac does not allow")
                && !said("The purchase is not active")
    let unable = levels().map(texts)?.contains("The App Store could not do this: Unable to Complete Request") == true
    if unchanged && quiet {
        try shoot("07-canceled-purchase", window: levels()!)
    } else {
        try shoot("cancel-response", window: levels()!)
        report["cancel_response"] = levels().map(texts)
    }
    // A pending request also returns to an enabled button. Prove that
    // retrying this exact offer in the same window reaches the store.
    // macOS 15 can return a service error on the next purchase even
    // after setSimulatedError(nil). The ledger and grants above have
    // already ruled out a pending request and any purchase. Reset the
    // fixture now, keeping the same client, window and offer.
    try store("clear")
    try store("only")
    try choose("Buy ArcForge Pro")
    try shows("Thank you. You have ArcForge Pro.")
    try store("only \(pro)")
    try store("grants \(pro)")
    try require(!said("You already requested this purchase.") && said("Bought")
                && button(upgradeButton) != nil && button("Buy ArcForge Pro") == nil,
                "The canceled request blocked a retry in the same window")
    report["same_window_retry_bought_pro"] = true
    quit()
    // A service error must remain visible and cannot count as a cancellation.
    let canceled = unchanged && quiet && control == "userCancelled"
    let os = ProcessInfo.processInfo.operatingSystemVersion
    let storeFailure = os.majorVersion == 27 && os.minorVersion == 0 && os.patchVersion == 1
        && unchanged && unable && control.hasSuffix(" Unable to Complete Request")
    report["canceled_purchase_kept_free"] = canceled
    report["store_failure_kept_free"] = storeFailure
    try store("clear")

    try store("only")
    try store("grants")

    // A RAR needs Pro. The alert names the format and the level, and leads to the
    // window with the prices. The file stays as it is.
    let fieldBytes = digest(field)
    // Local entitlements arrive independently of the prices. Wait until the
    // trial is available before testing Return on a "Try Free" alert.
    try restart()
    _ = try awaitState("The local store has no trial", timeout: 30) { button("Start 14-day Trial") }
    try press(Key.w, .maskCommand)
    _ = try awaitState("The levels window did not close") { levels() == nil ? true : nil }
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: field)
    let alert = try awaitState("Nothing says which level opens the RAR", timeout: 30) {
        elements(arcforge, "AXWindows").flatMap(sheets).first { texts($0).contains { $0.contains("opens with ArcForge Pro") } }
    }
    try require(texts(alert).contains { $0.contains("ArcForge Ultimate for 14 days") }, "The alert does not describe the full trial")
    try require(texts(alert).contains { $0.contains("The format of this file is RAR") }, "The alert does not name RAR: \(texts(alert))")
    _ = shoot("00-rar-needs-pro", area: union([archiveWindow(), alert]))
    guard let lead = buttons(alert).first(where: { $0.hasPrefix("Try Free for 14 Days") || $0.hasPrefix("See ArcForge Pro") }) else {
        throw Failure("The alert does not lead to the levels: \(buttons(alert))")
    }
    report["rar_alert_button"] = lead
    try pressButton(lead, in: alert)
    try shows("RAR archives open with ArcForge Pro")
    try shoot("00-window-for-the-rar", window: levels()!)
    // L02 opens the comparison. A second explicit gesture in L03 starts
    // the trial. Verify the empty ledger between these actions.
    try require(button("Start 14-day Trial") != nil && !said("The trial runs until"),
                "Opening the comparison started the trial")
    try store("only")
    try store("grants")
    report["comparison_before_trial"] = true
    try require(lead.hasPrefix("Try Free"), "The trial was not offered: \(lead)")
    try press(Key.enter)
    try shows("The trial runs until")
    try require(!said("Bought"), "Return bought something: \(levels().map(texts) ?? [])")
    report["return_after_try_free_starts_the_trial"] = true
    try require(digest(field) == fieldBytes, "The RAR changed")
    quit()
    try store("clear")

    // The free level has no command that changes an archive.
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: notes)
    _ = try awaitState("The ZIP did not open", timeout: 30) { recentArchiveListing("Notes.zip", entry: "Plan.txt") }
    try checkToolbar("free")
    // L01. Check the actual command names before opening the comparison.
    // Skip dynamic submenus such as Recents, which can include a RAR name.
    let toolbarNames = toolbars["free"] ?? []
    try requireAbsent(toolbarNames, "Free toolbar")
    try require(Set(toolbarNames).isSuperset(of: ["Extract", "Test"]), "The free toolbar lost Extract or Test")
    for (heading, expected) in [("File", ["New Archive…"]), ("Edit", []), ("Archive", ["Extract All…", "Test Archive"])] {
        let (menu, _) = try openMenu(heading, keyboardFirst: false)
        let commands = elements(menu).compactMap { text($0, "AXTitle") }
        try require(!commands.isEmpty && Set(commands).isSuperset(of: expected),
                    "The free level lost commands in \(heading)")
        try requireAbsent(commands, heading)
        try require(heading != "File" || Set(commands).isDisjoint(with: ["Save", "Save As…"]),
                    "The free level offers editing in File")
        try require(heading != "Edit" || !commands.contains("Rename…"), "The free level offers editing in Edit")
        for _ in 0..<4 where highlighted(headings()) != nil || bounds(menu) != nil { try press(Key.escape) }
    }
    let freeSettings = try openSettings()
    let pages = node("pages", in: freeSettings).map { elements($0, "AXRows").map { cells($0).joined(separator: " ") } } ?? []
    try require(pages.contains("Formats") && Set(pages).isDisjoint(with: ["Presets", "Filters"]),
                "The free level has unexpected Settings pages")
    try press(Key.w, .maskCommand)
    _ = try awaitState("The free document did not return from Settings") {
        guard formWindow("ArcForgeSettings") == nil, let doc = archiveWindow(),
              focusedWindow().map({ CFEqual($0, doc) }) == true else { return nil as Bool? }
        return true
    }
    try openLevels(fromFreeMenu: true)
    try shows("Try everything for 14 days")
    try store("only")
    try store("grants")
    report["free_menu_opened_comparison"] = true
    try shoot("01-levels-and-prices", window: levels()!)
    audits["\(look) levels"] = audit(levels()!)

    // The trial, and what is bought while it runs.
    try choose("Start 14-day Trial")
    try shows("The trial runs until")
    try require(!said("The trial runs. You have everything until"), "The trial end date appears twice")
    try require(button("Start 14-day Trial") == nil, "The trial is offered again")
    try shoot("02-trial-runs", window: levels()!)
    try press(Key.w, .maskCommand)
    _ = try awaitState("Command-W did not close the window of the levels") { levels() == nil ? true : nil }
    try require(!elements(arcforge, "AXWindows").isEmpty, "Command-W closed the archive window, too")
    // The open window has the commands of the trial at once, without a restart.
    try checkToolbar("trial")
    try require(toolbars["trial"]!.count > toolbars["free"]!.count, "The toolbar did not follow the trial: \(toolbars)")

    // The trial ends while the app runs. It began 14 days ago but for a minute.
    quit()
    try store("clear")
    try store("buy \(trial) \(14 * 24 * 60 * 60 - 60)")
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    try checkToolbar("trial-after-start")
    try openLevels()
    try shows("The trial runs until")
    _ = try awaitState("The trial did not end while ArcForge ran", timeout: 90) { said("The trial runs until") ? nil : true }
    try require(button("Start 14-day Trial") == nil, "A trial that ended is offered again")
    report["trial_ended_while_running"] = true
    try press(Key.w, .maskCommand)
    try checkToolbar("trial-ended")
    try require(toolbars["trial-ended"]!.count < toolbars["trial-after-start"]!.count, "The toolbar kept the commands of the trial: \(toolbars)")

    // L13. Buying Pro while the trial is active must leave its original
    // expiration date alone. Observe the same levels window across expiry.
    quit()
    try store("clear")
    try store("only")
    try store("grants")
    let remaining = 75
    let seeded = DispatchTime.now().uptimeNanoseconds
    try store("buy \(trial) \(14 * 24 * 60 * 60 - remaining)")
    try store("grants \(trial)")
    try restart()
    try shows("The trial runs until")
    try ready("Buy ArcForge Pro")
    guard let running = levels(),
          let deadline = texts(running).first(where: { $0.contains("The trial runs until") && $0.contains("Until then") })
    else { throw Failure("No trial deadline before buying Pro") }
    try choose("Buy ArcForge Pro")
    try shows("After that you keep ArcForge Pro")
    try require(said(deadline) && said("Bought"), "Pro shortened or restarted the trial")
    try store("only \(pro) \(trial)")
    try store("grants \(pro) \(trial)")
    try require(levels().map { CFEqual($0, running) } == true && said(deadline)
                && said("After that you keep ArcForge Pro") && said("Bought"),
                "The trial expired or changed before the first capture")
    try shoot("09-pro-during-trial", window: running)
    _ = try awaitState("The trial did not expire to Pro in the same window", timeout: 100) {
        guard let current = levels(), CFEqual(current, running), !said("The trial runs until"), said("Bought"),
              button("Start 14-day Trial") == nil, button("Buy ArcForge Pro") == nil,
              button("Buy ArcForge Ultimate") == nil, let action = button(upgradeButton),
              text(action, "AXEnabled") == "1" else { return nil as Bool? }
        return true
    }
    // The test store records the purchase date after receiving the buy
    // request. Allow two seconds for rounding to whole seconds and clock skew.
    let elapsed = Double(DispatchTime.now().uptimeNanoseconds - seeded) / 1e9
    try require(elapsed >= Double(remaining - 2), "Trial ended early at \(elapsed) s")
    report["trial_expired_after_seconds"] = elapsed
    try store("only \(pro) \(trial)")
    try shoot("10-pro-after-trial", window: running)
    report["pro_after_trial"] = true

    // Ask to Buy can be declined without an update to the purchasing Mac.
    // Exercise this before either refund order. Xcode can keep an earlier
    // upgrade in StoreKit 2 after its test ledger has been cleared.
    quit()
    try store("clear")
    try store("only")
    try store("grants")
    try store("buy \(pro) 60")
    try store("only \(pro)")
    try store("grants \(pro)")
    try store("no-history \(upgrade)")
    try restart()
    try store("approval on")
    try choose(upgradeButton)
    try store("pending \(upgrade)")
    try ready(upgradeButton)
    try require(!said("waits for an approval") && said("Bought"), "A pending request changed Pro or left a waiting message")
    // Keep the packaged app away from Xcode's synthetic verified update
    // for a failed transaction. Real declines have no callback.
    quit()
    try store("decline \(upgrade)")
    try store("approval off")
    try store("only \(pro)")
    // The test ledger can show just Pro before a new StoreKit process
    // can read it. Finish setting up the fixture before launching the
    // app. The package still has to show exactly Pro on its first launch.
    try store("grants \(pro)")
    try restart()
    try ready(upgradeButton)
    try require(!said("waits for an approval") && !said("Thank you") && said("Bought")
                && button("Buy ArcForge Pro") == nil && button("Start 14-day Trial") != nil,
                "The declined upgrade did not retain Pro on relaunch")
    try store("only \(pro)")
    try store("grants \(pro)")
    try shoot("06-declined-upgrade", window: levels()!)
    report["declined_upgrade_kept_pro"] = true

    // Pro, then the way to Ultimate for its owners, then the money back.
    quit()
    try store("clear")
    try restart()
    try choose("Buy ArcForge Pro")
    try shows("Thank you. You have ArcForge Pro.")
    _ = try awaitState("Owners of Pro do not see the upgrade") { button("Upgrade to ArcForge Ultimate") }
    // They never had the trial, so they can see whether Ultimate is worth it.
    try shows("After that you keep ArcForge Pro")
    _ = try awaitState("Owners of Pro cannot start the trial") { button("Start 14-day Trial") }
    try shoot("03-pro-bought", window: levels()!)
    try choose("Upgrade to ArcForge Ultimate")
    try shows("Thank you. You have ArcForge Ultimate.")
    try shoot("04-ultimate-bought", window: levels()!)
    try store("refund \(upgrade)")
    _ = try awaitState("A refund did not arrive while ArcForge ran", timeout: 30) { button("Upgrade to ArcForge Ultimate") }
    try require(!said("Thank you. You have ArcForge Ultimate."), "The window still confirms a refunded purchase")
    report["refund_arrived_while_running"] = true

    // If Pro is refunded first, a second copy of the non-consumable upgrade
    // cannot complete the pair. The missing purchase is Pro.
    // Exercise both orders of refunds before injecting errors into the local
    // store. On macOS 15 a later purchase can still fail after network on.
    quit()
    try store("clear")
    try restart()
    try choose("Buy ArcForge Pro")
    try shows("Thank you. You have ArcForge Pro.")
    try choose("Upgrade to ArcForge Ultimate")
    try shows("Thank you. You have ArcForge Ultimate.")
    try store("refund \(pro)")
    try shows("You own the upgrade")
    try require(button("Upgrade to ArcForge Ultimate") == nil, "An owned upgrade was offered again")
    try shoot("04-pro-refunded", window: levels()!)
    try restart()
    try shows("You own the upgrade")
    try require(button("Upgrade to ArcForge Ultimate") == nil, "An owned upgrade was offered after restart")
    try choose("Buy ArcForge Pro")
    try shows("Thank you. You have ArcForge Ultimate.")
    report["pro_refund_kept_upgrade"] = true

    // A purchase on another Mac arrives, and one that a parent has to allow.
    quit()
    try store("clear")
    try restart()
    try store("buy \(pro) 60")
    try ready(upgradeButton)
    try store("approval on")
    try choose(upgradeButton)
    try store("pending \(upgrade)")
    try ready(upgradeButton)
    try require(!said("waits for an approval"), "Waiting for a parent must not leave a pending status")
    // A second activation of the same offer must not submit another
    // request. No persistent pending message or new grant is expected.
    try choose(upgradeButton)
    let submitted = "You already requested this purchase."
    try shows(submitted)
    try store("pending \(upgrade)")
    try require(said("Bought") && button(upgradeButton) != nil && !said("Thank you"),
                "A duplicate request changed the paid level")
    try shoot("08-already-requested", window: levels()!)
    report["duplicate_request_blocked"] = true
    try store("approve \(upgrade)")
    do {
        _ = try awaitState("The approval did not arrive", timeout: 30) {
            ownsBothCards() && !said(submitted) ? true : nil
        }
    } catch {
        try store("current \(upgrade)")
        throw error
    }
    try store("only \(pro) \(upgrade)")
    try store("approval off")
    try require(!said("waits for an approval"), "The window still asks for approval after it arrived")
    report["purchase_and_approval_from_elsewhere"] = true

    // On first use without a connection, explain the missing prices without
    // starting a trial or offering any purchase.
    quit()
    try store("clear")
    try store("network off")
    try restart()
    try shows("The App Store did not answer")
    try require(!said("Bought") && button("Buy ArcForge") == nil && button("Start 14-day Trial") == nil,
                "The offline account without purchases has an offer or a purchased level")
    try shoot("05-first-use-offline", window: levels()!)
    report["first_use_without_network"] = true
    try store("network on")

    // Without a network there are no prices. What was bought stays.
    quit()
    try store("clear")
    try store("buy \(pro) 60")
    try store("network off")
    try restart()
    try shows("The App Store did not answer")
    try shows("Bought")
    try shoot("05-no-network", window: levels()!)
    try store("network on")
    try choose("Try Again")
    _ = try awaitState("Try Again did not bring the prices") { button("Upgrade to ArcForge Ultimate") }
    report["pro_kept_without_network"] = true

    // Collect the independent purchase and refund evidence even if the
    // simulated cancellation produced a different response on this Mac.
    try require(canceled || storeFailure, "The packaged purchase did not match the test store control (\(control)) or changed Free")
}

/// Type the list "Not archives" in Settings, for
/// scripts/check_macos_store_preview_setting.py.
func setNotArchives(_ list: String) throws {
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge")
    _ = try awaitState("The app did not start with an empty window", emptyWorkspace)
    let window = try openSettings()
    _ = try select("Opening Files", in: window, table: "pages")
    let field = try awaitState("Settings has no field for the list") {
        descendants(window).first { role($0) == "AXTextField" && label($0)?.contains("Not archives") == true }
    }
    try require(AXUIElementSetAttributeValue(field, "AXFocused" as CFString, kCFBooleanTrue) == .success, "The field takes no focus")
    try press(Key.a, .maskCommand)
    try type(list)
    try press(Key.tab)
    pause(2)
    _ = shoot("not-archives", area: union([window]))
    let value = text(field, "AXValue")
    report["not_archives"] = value
    try require(value?.contains("zip") == true, "The list is \(value ?? "empty")")
    // Whatever macOS asks about the group is on the screen now.
    _ = shoot("screen-after-the-setting", arguments: [])
}

/// Pictures, a PDF, a web page and a text in the preview window of the sandboxed
/// app. They are decoded in ArcForge's own process.
func captureAppStorePreviews() throws {
    guard let path = environment["ARCFORGE_PREVIEW_SAMPLES"] else { throw Failure("Set ARCFORGE_PREVIEW_SAMPLES") }
    let archive = URL(fileURLWithPath: path)
    let names = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        print('\\n'.join(name for name in zipfile.ZipFile(sys.argv[1]).namelist() if '/' not in name))
        """, path]).output.split(separator: "\n").map(String.init)
    try require(names.count >= 5, "The preview samples are incomplete: \(names)")
    let before = digest(archive)
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: archive)
    let window = try awaitState("The samples are not listed") { recentArchiveListing(archive.lastPathComponent, entry: names[0]) }
    var shown: [String: [String]] = [:]
    for name in names {
        let row = try awaitState("There is no row for \(name)") { namedArchiveRow(name, in: window) }
        try require(AXUIElementSetAttributeValue(row, "AXFocused" as CFString, kCFBooleanTrue) == .success, "Could not select \(name)")
        pause(0.4)
        let existing = elements(arcforge, "AXWindows")
        try press(Key.space)
        let preview = try awaitState("Space opened no preview of \(name)") {
            elements(arcforge, "AXWindows").first { candidate in
                !existing.contains { CFEqual($0, candidate) } && text(candidate, "AXTitle")?.contains(name) == true
            }
        }
        pause(1.5)
        let said = texts(preview)
        shown[name] = Array(said.prefix(6))
        try shoot("preview-" + name.replacingOccurrences(of: " ", with: "-"), window: preview)
        for word in ["cannot show", "could not", "not permitted", "failed"] {
            try require(!said.contains { $0.localizedCaseInsensitiveContains(word) }, "The preview of \(name) says \(said)")
        }
        try press(Key.escape)
        _ = try awaitState("The preview of \(name) did not close") {
            elements(arcforge, "AXWindows").contains { CFEqual($0, preview) } ? nil : true
        }
    }
    report["previews_shown"] = shown
    try require(digest(archive) == before, "A preview changed the archive")
    report["preview_archive_unchanged"] = true
}

// MARK: App Store remembered ZIP password

func captureAppStoreKeychain() throws {
    let files = FileManager.default
    let documents = files.homeDirectoryForCurrentUser.appendingPathComponent("Documents", isDirectory: true)
    let folder = documents.appendingPathComponent("ArcForge Keychain Replay \(UUID().uuidString)", isDirectory: true)
    let name = "Encrypted ZIP Fixture.zip"
    let archive = folder.appendingPathComponent(name)
    defer { try? files.removeItem(at: folder) }
    try files.createDirectory(at: folder, withIntermediateDirectories: true)
    let fixture = run("/usr/bin/python3", ["-B", "-c", """
        import sys
        from pathlib import Path
        from scripts.update_conformance_manifest import source_bytes
        Path(sys.argv[1]).write_bytes(source_bytes('tests/fixtures/zip-method-corpus.hex#7zip-aes256.zip'))
        """, archive.path])
    try require(fixture.status == 0, "Could not decode the synthetic encrypted ZIP")
    let original = try Data(contentsOf: archive)
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]

    func startFixture() throws -> AXUIElement {
        try openPackagedApplication("com.stokaro.arcforge", name: "ArcForge", archive: archive)
        return try awaitState("The encrypted ZIP did not show its listing") {
            recentArchiveListing(name, entry: "copy.txt")
        }
    }

    func passwordQuestion() -> AXUIElement? {
        currentPicker("OK").flatMap { picker in
            texts(picker).contains("Enter the password for “\(name)”.") ? picker : nil
        }
    }

    func integrityResult() -> AXUIElement? {
        archiveWindow().flatMap { window in
            sheets(window).first { sheet in
                texts(sheet).contains("All 7 entries in “\(name)” are intact.") && buttons(sheet).contains("OK")
            }
        }
    }

    let window = try startFixture()
    try press(Key.t, .maskCommand)
    let question = try awaitState("Test Archive did not ask for the fixture password", passwordQuestion)
    let choice = try awaitState("The password question has no opt-in Keychain checkbox") {
        descendants(question).first { role($0) == "AXCheckBox" && label($0) == "Remember this password in my keychain" }
    }
    try require(text(choice, "AXValue") == "0", "Remembering a password was not opt-in")
    try require(shoot("01-keychain-opt-in", area: union([window, question])), "The password request was not captured")
    // This is the checked-in conformance fixture's test value. The replay
    // never queries keychain data or reads the field's accessible value.
    try type("arcforge-77")
    let marked = AXUIElementPerformAction(choice, "AXPress" as CFString)
    try require(marked == .success && text(choice, "AXValue") == "1", "Could not choose to remember the fixture password")
    try press(Key.enter)
    let first = try awaitState("The entered password did not verify all 7 entries", timeout: 25, integrityResult)
    try pressButton("OK", in: first)
    // A successful test in a different process proves persistence even
    // when the workspace's transient status line has already changed.
    pause(1)
    let originalProcess = processIdentifier()
    try press(Key.q, .maskCommand)
    _ = try awaitState("ArcForge did not quit after saving the password") { running() ? nil : true }

    let restarted = try startFixture()
    try require(processIdentifier() != originalProcess, "ArcForge reused the original process")
    try press(Key.t, .maskCommand)
    let resumed = try awaitState("Test Archive neither verified the ZIP nor asked for a password", timeout: 25) {
        passwordQuestion() ?? integrityResult()
    }
    try require(passwordQuestion() == nil, "The installed app asked for a password it had remembered")
    try require(shoot("02-keychain-verified-after-relaunch", area: union([restarted, resumed])),
                "The integrity result after relaunch was not captured")
    try pressButton("OK", in: resumed)
    report["test_password_saved"] = true
    report["saved_password_verified_entries_after_relaunch"] = 7

    let (archiveMenu, _) = try openMenu("Archive")
    guard let forget = elements(archiveMenu).first(where: { label($0) == "Forget Remembered Password" }),
          text(forget, "AXEnabled") == "1" else { throw Failure("Archive did not offer to forget the open archive's password") }
    AXUIElementSetMessagingTimeout(forget, 1)
    AXUIElementPerformAction(forget, "AXPress" as CFString)
    record("chose Forget Remembered Password from Archive", keys: "AXPress")
    let forgotten = "Forgot the password remembered in the keychain for “\(name)”."
    _ = try awaitState("ArcForge did not confirm forgetting the keychain item") {
        descendants(restarted).first { label($0) == forgotten }
    }
    report["test_password_forgotten"] = true
    let secondProcess = processIdentifier()
    try press(Key.q, .maskCommand)
    _ = try awaitState("ArcForge did not quit after forgetting the password") { running() ? nil : true }
    let reopened = try startFixture()
    try require(processIdentifier() != secondProcess, "ArcForge reused the process after forgetting the password")
    try press(Key.t, .maskCommand)
    let renewed = try awaitState("Test Archive did not ask again after forgetting the password", passwordQuestion)
    try require(shoot("03-keychain-password-required-again", area: union([reopened, renewed])),
                "The renewed password request was not captured")
    try pressButton("Cancel", in: renewed)
    try require(Data(contentsOf: archive) == original, "The Keychain test modified the encrypted ZIP")
    report["password_requested_again_after_forgetting"] = true
    report["encrypted_zip_unchanged"] = true
}

// MARK: Mac App Store listing capture

private let listingBackground = [231, 234, 238]
private let listingColorSpace = CGColorSpace(name: CGColorSpace.sRGB)!

func setListingDesktopImage(for screen: NSScreen) throws {
    let wallpaper = output.appendingPathComponent("listing-desktop.png")
    guard let bitmap = CGContext(data: nil, width: 64, height: 64, bitsPerComponent: 8,
                                 bytesPerRow: 256, space: listingColorSpace,
                                 bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else {
        throw Failure("Could not create the virtual display wallpaper")
    }
    let channels = listingBackground.map { CGFloat($0) / 255 }
    bitmap.setFillColor(red: channels[0], green: channels[1], blue: channels[2], alpha: 1)
    bitmap.fill(CGRect(x: 0, y: 0, width: 64, height: 64))
    guard let image = bitmap.makeImage(),
          let writer = CGImageDestinationCreateWithURL(wallpaper as CFURL, UTType.png.identifier as CFString, 1, nil) else {
        throw Failure("Could not encode the virtual display wallpaper")
    }
    CGImageDestinationAddImage(writer, image, nil)
    try require(CGImageDestinationFinalize(writer), "Could not write the virtual display wallpaper")
    try NSWorkspace.shared.setDesktopImageURL(wallpaper, for: screen)
}

func listingCornerColors(_ source: CGImageSource) throws -> [[Int]] {
    guard let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else {
        throw Failure("Could not read the composited listing image")
    }
    let positions = [CGPoint(x: 0, y: 0), CGPoint(x: image.width - 1, y: 0),
                     CGPoint(x: 0, y: image.height - 1), CGPoint(x: image.width - 1, y: image.height - 1)]
    return try positions.map { origin in
        var pixel = [UInt8](repeating: 0, count: 4)
        try pixel.withUnsafeMutableBytes { raw in
            guard let corner = image.cropping(to: CGRect(origin: origin, size: CGSize(width: 1, height: 1))),
                  let canvas = CGContext(data: raw.baseAddress, width: 1, height: 1, bitsPerComponent: 8,
                                         bytesPerRow: 4, space: listingColorSpace,
                                         bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
                                             | CGBitmapInfo.byteOrder32Big.rawValue) else {
                throw Failure("Could not sample a listing image corner")
            }
            canvas.draw(corner, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        }
        return pixel.prefix(3).map(Int.init)
    }
}

func saveListingZip(named name: String, in destination: URL, through save: AXUIElement,
                    beforeSave: () throws -> Void) throws {
    try chooseSandboxPath(destination) {
        let field = try awaitState("The Save panel did not focus the archive name") {
            (focused() ?? element(AXUIElementCreateSystemWide(), "AXFocusedUIElement")).flatMap {
                role($0) == "AXTextField" ? $0 : nil
            }
        }
        let clipboard = NSPasteboard.general
        clipboard.clearContents()
        defer { clipboard.clearContents() }
        try require(clipboard.setString(name, forType: .string), "Could not set the fixture archive name")
        try press(Key.a, .maskCommand)
        try press(Key.v, .maskCommand)
        _ = try awaitState("The Save panel did not receive the archive name") {
            text(field, "AXValue") == name ? true : nil
        }
        try beforeSave()
        try pressButton("Save", in: save)
    }
}

func captureListingZipEdits(
    source: URL, window: AXUIElement, frame: CGRect,
    capture: (String, AXUIElement, CGRect) throws -> Void
) throws -> URL {
    let sourceBefore = try Data(contentsOf: source)
    let entry = "Overview.txt", renamed = "Exhibition Notes.txt"
    let stagedRow = "\(renamed), Renamed from \(entry)"
    let files = FileManager.default
    func row(_ name: String) -> AXUIElement? {
        descendants(window).first { role($0) == "AXOutline" && label($0) == "Archive contents" }
            .flatMap { namedArchiveRow(name, in: $0) }
    }
    let entryFrame = try awaitState("The newly created ZIP did not show \(entry)") { row(entry).flatMap(bounds) }
    try stageArchiveRowRename(frame: entryFrame, entry: entry, renamed: renamed)
    _ = try awaitState("The ZIP did not show the staged rename") {
        row(stagedRow) != nil && row(entry) == nil ? true : nil
    }
    let margin = CGPoint(x: frame.minX - 10, y: frame.midY)
    CGEvent(mouseEventSource: nil, mouseType: .mouseMoved,
            mouseCursorPosition: margin, mouseButton: .left)?.post(tap: .cghidEventTap)
    pause(0.5)
    try capture("04-rename-zip-entry", window, frame)

    try press(Key.z, .maskCommand)
    _ = try awaitState("Undo did not restore the original entry name") {
        row(entry) != nil && row(stagedRow) == nil ? true : nil
    }
    try press(Key.z, [.maskCommand, .maskShift])
    _ = try awaitState("Redo did not restore the staged name") {
        row(stagedRow) != nil && row(entry) == nil ? true : nil
    }
    let destination = source.deletingLastPathComponent()
    let copyName = "Design Brief Revised.zip"
    let copy = destination.appendingPathComponent(copyName)
    try press(Key.s, [.maskCommand, .maskShift])
    let panel = try awaitState("Save As did not show a native Save panel") { currentPicker("Save") }
    try saveListingZip(named: copyName, in: destination, through: panel) {
        try require(Data(contentsOf: source) == sourceBefore
                    && files.contentsOfDirectory(atPath: destination.path) == [source.lastPathComponent],
                    "Save As changed the original ZIP or wrote to the destination before confirmation")
    }
    let saved = try awaitState("Save As did not open the edited copy", timeout: 35) {
        recentArchiveListing(copyName, entry: renamed)
    }
    try require(CFEqual(saved, window), "Save As did not return to the listing workspace")
    let check = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        original, revised, old, new = sys.argv[1:]
        with zipfile.ZipFile(original) as before, zipfile.ZipFile(revised) as after:
            names = sorted(new if name == old else name for name in before.namelist())
            assert sorted(after.namelist()) == names and after.testzip() is None
            for name in before.namelist():
                assert before.read(name) == after.read(new if name == old else name)
        """, source.path, copy.path, entry, renamed])
    try require(check.status == 0 && Data(contentsOf: source) == sourceBefore,
                "Save As failed to preserve the original ZIP and all entry bytes")
    try require(files.contentsOfDirectory(atPath: destination.path).sorted() == [source.lastPathComponent, copyName].sorted(),
                "Save As left unexpected files in the destination")
    report["paid_zip_undo_redo_and_copy_verified"] = true
    return copy
}

func captureListingSheet(_ scene: String, _ workspace: AXUIElement, _ panel: AXUIElement, _ frame: CGRect,
                              _ capture: (String, AXUIElement, CGRect) throws -> Void) throws {
    _ = try awaitState("The listing sheet did not settle within the frame") {
        bounds(panel).flatMap { !$0.isEmpty && frame.contains($0) ? true : nil }
    }
    // The context click can leave a row tooltip underneath the sheet.
    let margin = CGPoint(x: frame.minX - 10, y: frame.midY)
    CGEvent(mouseEventSource: nil, mouseType: .mouseMoved,
            mouseCursorPosition: margin, mouseButton: .left)?.post(tap: .cghidEventTap)
    pause(0.5)
    try capture(scene, workspace, frame)
}

func captureListingCreation(
    in window: AXUIElement, frame: CGRect,
    capture: (String, AXUIElement, CGRect) throws -> Void
) throws -> [String: Data] {
    let files = FileManager.default
    let folder = URL(fileURLWithPath: "/Users/Shared/Design Project", isDirectory: true)
    let input = folder.appendingPathComponent("Design Brief", isDirectory: true)
    let destination = folder.appendingPathComponent("Exports", isDirectory: true)
    try require(!files.fileExists(atPath: folder.path), "The synthetic creation folder already exists")
    try files.createDirectory(at: folder, withIntermediateDirectories: false)
    defer { try? files.removeItem(at: folder) }
    for path in [input, destination] {
        try files.createDirectory(at: path, withIntermediateDirectories: false)
    }
    let inputs = [
        "Overview.txt": Data("Design brief for the riverside exhibition.\n".utf8),
        "Palette.txt": Data("Ink, indigo, and warm paper.\n".utf8),
    ]
    let names = inputs.keys.sorted()
    for (name, data) in inputs {
        let file = input.appendingPathComponent(name)
        try data.write(to: file)
        try files.setAttributes([.modificationDate: Date(timeIntervalSince1970: 1768473000)], ofItemAtPath: file.path)
    }
    try require(files.contentsOfDirectory(atPath: input.path).sorted() == names,
                "The synthetic creation inputs are incomplete")

    try press(Key.n, .maskCommand)
    for (index, name) in names.enumerated() {
        let sources = try awaitState("New Archive did not offer to add files") { currentPicker("Add Files…") }
        try pressButton("Add Files…", in: sources)
        try chooseCreationInput(input.appendingPathComponent(name))
        let expected = index == 0 ? "1 file, " : "\(index + 1) files, "
        _ = try awaitState("New Archive did not accept \(name)") {
            currentPicker("Create").flatMap { sheet in
                hasFileSummary(sheet, expected) ? sheet : nil
            }
        }
    }
    let review = try awaitState("The selected files were not visible in New Archive") {
        currentPicker("Create").flatMap { sheet in
            let detail = ([label(sheet) ?? ""] + texts(sheet)).joined(separator: "\n")
            return inputs.keys.allSatisfy { detail.contains($0) } ? sheet : nil
        }
    }
    try require(files.contentsOfDirectory(atPath: destination.path).isEmpty,
                "New Archive wrote to the destination before Create")
    // Adding files expands the list. Return to the one-line summary so
    // the purpose and password controls fit in the listing screenshot.
    let summary = "\(names.count) files, "
    guard let disclosure = fileSummary(review, summary),
          AXUIElementPerformAction(disclosure, "AXPress" as CFString) == .success else {
        throw Failure("Could not collapse the file list for the listing")
    }
    _ = try awaitState("New Archive did not return to its short form") {
        let actions = buttons(review)
        return hasFileSummary(review, summary) && !actions.contains("Add Files…")
            && actions.contains("More Options") && actions.contains("Create") ? true : nil
    }
    try captureListingSheet("03-create-zip", window, review, frame, capture)
    report["listing_compact_creation"] = true

    // The folder comes from the panel of the system, which lets the sandbox
    // use it.
    try pressButton("More Options", in: review)
    for _ in 0..<5 { try pressButton("Continue", in: review) }
    let folders = try awaitState("The page Save has no list of folders") {
        descendants(review).first { role($0) == "AXPopUpButton" && label($0)?.contains("Folder") == true }
    }
    AXUIElementSetMessagingTimeout(folders, 0.5)
    AXUIElementPerformAction(folders, "AXPress" as CFString)
    let choose = try awaitState("The list of folders did not open") {
        descendants(folders).first { role($0) == "AXMenuItem" && text($0, "AXTitle") == "Choose Folder…" && bounds($0) != nil }
    }
    AXUIElementPerformAction(choose, "AXPress" as CFString)
    _ = try? awaitState("New Archive's folder picker", timeout: 3, sandboxOpenPicker)
    try chooseSandboxPath(destination)
    let name = "Design Brief.zip"
    let field = try awaitState("The page Save has no name field") {
        descendants(review).first { role($0) == "AXTextField" }
    }
    AXUIElementSetAttributeValue(field, "AXFocused" as CFString, kCFBooleanTrue)
    try press(Key.a, .maskCommand)
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(name, forType: .string)
    try press(Key.v, .maskCommand)
    try require(files.contentsOfDirectory(atPath: destination.path).isEmpty, "New Archive wrote before Create")
    try press(Key.enter)

    let archive = destination.appendingPathComponent(name)
    let created = try awaitState("The paid application did not open the ZIP it created", timeout: 35) {
        recentArchiveListing(name, entry: names[0])
    }
    let check = run("/usr/bin/python3", ["-I", "-c", """
        import sys, zipfile
        from pathlib import Path
        folder = Path(sys.argv[1])
        with zipfile.ZipFile(sys.argv[2]) as archive:
            members = sys.argv[3:]
            assert sorted(archive.namelist()) == members and archive.testzip() is None
            for member in members:
                assert archive.read(member) == (folder / member).read_bytes()
        """, input.path, archive.path] + names)
    try require(check.status == 0 && files.contentsOfDirectory(atPath: destination.path) == [name],
                "The saved ZIP did not contain exactly the expected entries: \(check.output)")
    for (name, data) in inputs {
        try require(Data(contentsOf: input.appendingPathComponent(name)) == data, "Creation changed \(name)")
    }
    try require(CFEqual(created, window), "Creation did not return to the listing workspace")
    try require(files.contentsOfDirectory(atPath: input.path).sorted() == names,
                "Creation changed the input folder's contents")
    report["created_zip_entries"] = names
    report["creation_inputs_unchanged"] = true
    let createdBefore = try Data(contentsOf: archive)
    let edited = try captureListingZipEdits(source: archive, window: window, frame: frame, capture: capture)
    let editedBefore = try Data(contentsOf: edited)
    let extractedName = "Exhibition Notes.txt"
    guard let contents = inputs["Overview.txt"] else { throw Failure("The listing could not verify the selected payload") }
    try captureSelectedArchiveMember(
        edited, name: extractedName, data: contents, destination: folder.appendingPathComponent("Extracted", isDirectory: true),
        captureOptions: { workspace, panel in
            try captureListingSheet("05-extract-selected-zip", workspace, panel, frame, capture)
        },
        captureCompletion: { _, _ in }
    )
    report["paid_zip_selected_extraction"] = extractedName
    _ = try awaitState("The extraction report did not return to the revised ZIP") {
        guard sheets(window).isEmpty,
              let current = recentArchiveListing(edited.lastPathComponent, entry: extractedName),
              CFEqual(current, window) else { return nil as Bool? }
        return true
    }
    try press(Key.t, .maskCommand)
    let result = try awaitState("Test Archive did not verify both entries in the revised ZIP", timeout: 35) {
        sheets(window).first { sheet in
            texts(sheet).contains("All 2 entries in “\(edited.lastPathComponent)” are intact.")
                && buttons(sheet).contains("OK")
        }
    }
    try captureListingSheet("06-test-revised-zip", window, result, frame, capture)
    try pressButton("OK", in: result)
    _ = try awaitState("The archive test result did not close") {
        sheets(window).isEmpty && foreground() ? true : nil
    }
    try require(Data(contentsOf: archive) == createdBefore && Data(contentsOf: edited) == editedBefore
                && files.contentsOfDirectory(atPath: destination.path).sorted() == [name, edited.lastPathComponent].sorted(),
                "The archive test or extraction changed a ZIP or left unexpected files")
    report["paid_tested_zip"] = edited.lastPathComponent
    report["paid_test_preserved_archives"] = true
    return inputs
}

func captureListing() throws {
    guard let id = environment["ARCFORGE_PROBE_DISPLAY_ID"].flatMap(UInt32.init),
          let screen = NSScreen.screens.first(where: { ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value == id }),
          screen.backingScaleFactor == 2, CGDisplayIsActive(id) != 0 else {
        throw Failure("The listing replay requires an active virtual display observed at 2×")
    }
    let display = CGDisplayBounds(id)
    listingFailureArea = display
    let product = listingPaid ? "ArcForge" : unpackerName
    let bundleID = listingPaid ? "com.stokaro.arcforge" : "com.stokaro.arcforge.unpacker"
    let fixture = fixtures.appendingPathComponent(listingPaid ? "Design Assets.zip" : "Trip Photos.zip")
    let files = FileManager.default
    try files.createDirectory(at: fixtures, withIntermediateDirectories: true)
    let generated = run("/usr/bin/python3", ["-I", "scripts/generate_ui_fixture.py", fixture.path, "--images"])
    try require(generated.status == 0, "Could not make the listing ZIP fixture")
    let previewEntry = listingPaid ? "Guide.txt" : "Captions.txt"
    if !listingPaid {
        let added = run("/usr/bin/python3", ["-I", "-c", """
            import sys, zipfile
            with zipfile.ZipFile(sys.argv[1], "a", compression=zipfile.ZIP_DEFLATED) as archive:
                captions = zipfile.ZipInfo(sys.argv[2], (2026, 1, 15, 10, 30, 0))
                captions.compress_type = zipfile.ZIP_DEFLATED
                archive.writestr(captions, "Trip captions\\n\\nLisbon: Early light in Alfama.\\nPorto: Boats on the Douro.\\nBraga: Steps at Bom Jesus.\\n")
            """, fixture.path, previewEntry])
        try require(added.status == 0, "Could not add the synthetic trip captions")
    }
    let original = try Data(contentsOf: fixture)
    report["package_source_commit"] = environment["PACKAGE_COMMIT"]
    report["product"] = product
    report["bundle_id"] = bundleID
    report["fixture"] = fixture.lastPathComponent
    report["fixture_sha256"] = digest(fixture)
    report["development_reference"] = true
    report["listing_display_points"] = [display.width, display.height]
    report["listing_backing_scale"] = screen.backingScaleFactor
    try setDark(false)
    try setListingDesktopImage(for: screen)
    func placeWorkspace(_ window: AXUIElement) throws -> CGRect {
        var size = CGSize(width: 1440, height: 900)
        var origin = CGPoint(x: display.midX - size.width / 2, y: display.minY + 38)
        try require(display.contains(CGRect(origin: origin, size: size)), "The virtual display is too small to hold the listing workspace")
        guard let axPosition = AXValueCreate(.cgPoint, &origin), let axSize = AXValueCreate(.cgSize, &size) else {
            throw Failure("Could not prepare the listing workspace dimensions")
        }
        try require(AXUIElementSetAttributeValue(window, "AXPosition" as CFString, axPosition) == .success,
                    "Could not move the listing workspace to the Retina display")
        _ = try awaitState("The workspace did not move to the Retina display") {
            bounds(window).flatMap { display.contains($0) ? true : nil }
        }
        try require(AXUIElementSetAttributeValue(window, "AXSize" as CFString, axSize) == .success
                    && AXUIElementSetAttributeValue(window, "AXPosition" as CFString, axPosition) == .success,
                    "Could not resize the listing workspace")
        return try awaitState("The listing workspace did not settle at 1440 × 900 points on the Retina display") {
            bounds(window).flatMap { observed in
                report["observed_listing_window"] = [observed.minX, observed.minY, observed.width, observed.height]
                return observed.size == size && display.contains(observed) ? observed : nil
            }
        }
    }

    var scenes: [[String: Any]] = []
    func capture(_ name: String, window: AXUIElement, frame: CGRect) throws {
        try require(foreground() && bounds(window) == frame, "The listing workspace moved or lost focus")
        let rectangle = [frame.minX, frame.minY, frame.width, frame.height].map { String(Int($0)) }.joined(separator: ",")
        try require(shoot(name, arguments: ["-R" + rectangle]), "Could not capture \(name)")
        let png = output.appendingPathComponent("\(name)-\(look).png")
        let jpg = output.appendingPathComponent("\(name)-\(look).jpg")
        let exported = run("/usr/bin/sips", ["-s", "format", "jpeg", "-s", "formatOptions", "best", png.path, "--out", jpg.path])
        try require(exported.status == 0, "Could not export the composite without alpha")
        var cornerColors: [String: [[Int]]] = [:]
        for file in [png, jpg] {
            guard let source = CGImageSourceCreateWithURL(file as CFURL, nil),
                  let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [String: Any] else {
                throw Failure("Could not read the generated listing image")
            }
            try require(properties[kCGImagePropertyPixelWidth as String] as? Int == 2880
                        && properties[kCGImagePropertyPixelHeight as String] as? Int == 1800,
                        "\(file.pathExtension) did not contain 2880 × 1800 pixels")
            let corners = try listingCornerColors(source)
            report["last_listing_corner_rgb"] = corners
            // AppKit casts a deeper shadow below the window than above it.
            try require(corners.allSatisfy { zip($0, listingBackground).allSatisfy { ($1 - 54...$1 + 20).contains($0) } },
                        "The \(file.pathExtension) corners did not show the neutral desktop: \(corners)")
            cornerColors[file.pathExtension] = corners
            if file == jpg {
                try require(properties[kCGImagePropertyHasAlpha as String] as? Bool != true,
                            "The listing export contains alpha")
            }
        }
        scenes.append(["scene": name, "original": png.lastPathComponent, "export": jpg.lastPathComponent,
                       "pixels": [2880, 1800], "window_points": [1440, 900],
                       "theme": look, "corner_rgb": cornerColors])
        report["listing_scenes"] = scenes
    }

    if listingFree {
        try openInUnpacker(nil)
        let empty = try awaitState("The listing needs the empty Unpacker window", emptyWorkspace)
        let emptyFrame = try placeWorkspace(empty)
        pause(1)
        try checkUnpackerLink(empty)
        try capture("00-empty-window", window: empty, frame: emptyFrame)
    }

    try openPackagedApplication(bundleID, name: product, archive: fixture)
    let window = try awaitState("The installed product did not list the ZIP fixture") {
        recentArchiveListing(fixture.lastPathComponent, entry: "Photos")
    }
    let frame = try placeWorkspace(window)

    func outlineRow(_ name: String) -> AXUIElement? {
        descendants(window).first { role($0) == "AXOutline" && label($0) == "Archive contents" }
            .flatMap { namedArchiveRow(name, in: $0) }
    }

    func listingRow(_ name: String) throws -> AXUIElement {
        try awaitState("The archive outline does not expose \(name)") { outlineRow(name) }
    }

    func selectListingRow(_ name: String) throws {
        let row = try listingRow(name)
        try require(AXUIElementSetAttributeValue(row, "AXFocused" as CFString, kCFBooleanTrue) == .success,
                    "Could not focus \(name)")
        _ = try awaitState("The listing did not select \(name)") {
            outlineRow(name).flatMap { text($0, "AXSelected") == "1" ? true : nil }
        }
    }

    let documents = try listingRow("Documents")
    try require(AXUIElementSetAttributeValue(documents, "AXDisclosing" as CFString, kCFBooleanTrue) == .success,
                "Could not expand Documents")
    _ = try listingRow("Guide.txt")
    let photos = try listingRow("Photos")
    try require(AXUIElementSetAttributeValue(photos, "AXDisclosing" as CFString, kCFBooleanTrue) == .success,
                "Could not expand Photos")
    try selectListingRow("Color-study.png")
    _ = try awaitState("The PNG preview did not settle in the inspector") {
        texts(window).first { $0.contains("PNG image") }
    }
    pause(1)
    try capture("01-browse-zip", window: window, frame: frame)
    try selectListingRow(previewEntry)
    let existing = elements(arcforge, "AXWindows")
    try press(Key.space)
    let preview = try awaitState("Space did not open the text preview window") {
        elements(arcforge, "AXWindows").first { candidate in
            !existing.contains { CFEqual($0, candidate) }
                && text(candidate, "AXTitle")?.contains(previewEntry) == true
        }
    }
    let previewSize = try awaitState("The preview has no visible frame") { bounds(preview)?.size }
    var previewOrigin = CGPoint(x: frame.midX - previewSize.width / 2, y: frame.midY - previewSize.height / 2)
    guard let previewPosition = AXValueCreate(.cgPoint, &previewOrigin) else { throw Failure("Could not position the preview") }
    try require(AXUIElementSetAttributeValue(preview, "AXPosition" as CFString, previewPosition) == .success,
                "Could not put the preview inside the listing workspace")
    _ = try awaitState("The preview did not settle within the frame") {
        bounds(preview).flatMap { frame.contains($0) ? true : nil }
    }
    try capture("02-preview-text", window: window, frame: frame)
    try press(Key.escape)
    _ = try awaitState("The ZIP preview did not close") {
        elements(arcforge, "AXWindows").contains { CFEqual($0, preview) } ? nil : true
    }
    var samples: [String: Data]
    if listingPaid {
        samples = try captureListingCreation(in: window, frame: frame, capture: capture)
    } else {
        try makeUnpackerNotesArchives([tarGz.lastPathComponent: "x:gz"])
        let tarBefore = try Data(contentsOf: tarGz)
        try startUnpacker(tarGz)
        let tarWindow = try awaitState("The listing workspace did not list the TAR selection") {
            recentArchiveListing(tarGz.lastPathComponent, entry: "Route.txt")
        }
        let tarFrame = try placeWorkspace(tarWindow)
        let destination = URL(fileURLWithPath: "/Users/Shared/Trip Notes", isDirectory: true)
        try require(!files.fileExists(atPath: destination.path), "The synthetic listing destination already exists")
        try captureUnpackerTarSelection(destination: destination) { scene, workspace, panel in
            let sceneNames = ["24-tar-selection-options": "03-extract-selected-options",
                              "25-tar-selection-complete": "04-extract-selected-complete"]
            guard let name = sceneNames[scene], CFEqual(workspace, tarWindow) else {
                throw Failure("The TAR selection did not belong to the listing workspace")
            }
            try captureListingSheet(name, workspace, panel, tarFrame, capture)
        }
        try require(Data(contentsOf: tarGz) == tarBefore, "The listing capture changed the source TAR.GZ")
        report["source_tar_gz_unchanged"] = true
        report["selected_tar_files"] = ["Route.txt"]
        samples = [tarGz.lastPathComponent: tarBefore]
        try files.removeItem(at: destination)
    }
    try require(Data(contentsOf: fixture) == original, "The listing capture changed the source ZIP")
    report["source_zip_unchanged"] = true

    // Export only the synthetic inputs. Keep the capture reports and images separate.
    samples[fixture.lastPathComponent] = original
    let review = output.appendingPathComponent("review-samples", isDirectory: true)
    try files.createDirectory(at: review, withIntermediateDirectories: false)
    for (name, data) in samples {
        try data.write(to: review.appendingPathComponent(name))
    }
    report["review_samples"] = samples.keys.sorted()
}

// MARK: -

func write() {
    report["steps"] = steps
    report["controls"] = audits
    report["failures"] = failures
    let bytes = try? JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
    try? bytes?.write(to: output.appendingPathComponent("report.json"))
}

if listingCapture {
    try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
    stage("Mac App Store listing workspace") { try captureListing() }
    quit()
    write()
    for failure in failures { fputs(failure + "\n", stderr) }
    exit(failures.isEmpty ? 0 : 1)
}

if packagedReplay {
    try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
    if appStoreRecents {
        stage("App Store recent archive after a clean restart") { try captureAppStoreRecents() }
    } else if fullEditor || appStorePath {
        stage("Open by Path and save through TextEdit") { try captureEditor() }
    } else if appStoreEditor {
        stage("App Store TextEdit round trip") { try captureEditor() }
    } else if appStoreExtraction {
        stage("App Store extraction and destination authorization") { try captureAppStoreExtraction() }
    } else if appStoreClipboard {
        stage("App Store Finder clipboard round trip") { try captureAppStoreClipboard() }
    } else if appStoreUpdate {
        stage("App Store folder synchronization") { try captureAppStoreUpdate() }
    } else if appStoreFinderDrop {
        stage("App Store genuine Finder file drops") { try captureAppStoreFinderDrop() }
    } else if appStoreDeniedSave {
        stage("Recover the checked ZIP after a refused Save") { try captureDeniedSave() }
    } else if appStoreNested {
        stage("Nested archive navigation and preview") { try captureStoreNested() }
    } else if appStoreFavorites {
        stage("App Store Files after a clean restart") { try captureAppStoreFavorites() }
    } else if appStoreHandoff {
        stage("App Store native Open With, temporary copy, and Finder reveal") { try captureAppStoreHandoff() }
    } else if appStoreRecovery {
        stage("App Store edited copy recovery after termination") { try captureEditor(recoverAfterRestart: true) }
    } else if appStoreAssociation {
        stage("App Store default application denial") { try captureAppStoreAssociationDenial() }
    } else if appStoreSplitZip {
        stage("App Store split ZIP folder access") { try captureAppStoreSplitZip() }
    } else if appStoreCreation {
        stage("App Store New Archive, folder access and parts") { try captureAppStoreCreation() }
    } else if appStoreFormats {
        stage("App Store every format and the files beside it") { try captureAppStoreFormats() }
    } else if appStorePurchases {
        stage("App Store trial, purchases, refund and no network") { try captureAppStorePurchases() }
    } else if appStoreNotArchives {
        stage("App Store list of files that are no archives") { try setNotArchives("docx, zip") }
    } else if appStorePreviews {
        stage("App Store previews") { try captureAppStorePreviews() }
    } else {
        stage("App Store remembered ZIP password") { try captureAppStoreKeychain() }
    }
    quit()
    write()
    for failure in failures { fputs(failure + "\n", stderr) }
    exit(failures.isEmpty ? 0 : 1)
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
if let fixture = environment["ARCFORGE_CAPTURE_WRITER"] {
    try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "Use a disposable desktop")
    defaults("write", "-g", "AppleKeyboardUIMode", "-int", "2")
    stage("change the thread count of a saved 7z preset") {
        try Data(contentsOf: URL(fileURLWithPath: fixture)).write(to: settingsFile)
        try start(photos)
        pause(1)
        func reach(_ identifier: String) throws {
            for _ in 0..<32 {
                if focused().flatMap({ text($0, "AXIdentifier") }) == identifier { return }
                try press(Key.tab)
            }
            throw Failure("Tab did not reach \(identifier)")
        }
        let window = try openSettings()
        _ = try select("Presets", in: window, table: "pages")
        pause(0.6)
        try reach("row.100")
        _ = try select("Weekly", in: window, table: "row.100")
        try reach("row.100.button.2")
        try shoot("01-presets", window: window)
        try press(Key.space)
        let preset = try awaitState("Edit did not show the preset") { formWindow("ArcForgePreset") }
        pause(1)
        func weekly() -> [String: Any]? {
            guard let data = try? Data(contentsOf: settingsFile),
                  let dict = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let presets = dict["presets"] as? [[String: Any]], presets.count == 1,
                  presets.first?["name"] as? String == "Weekly" else { return nil }
            return presets.first?["value"] as? [String: Any]
        }
        func checkDraft() throws {
            guard let value = weekly(), value["threads"] as? Int == 2, value["name_pattern"] == nil else {
                throw Failure("Editing Weekly changed its saved values before Save")
            }
        }
        try checkDraft()
        if environment["ARCFORGE_CAPTURE_NAMING"] == "1" {
            try reach("row.8")
            try shoot("01-pattern-before", window: preset)
            try press(Key.a, .maskCommand)
            try type("Weekly-{name}-final")
            try press(Key.tab)
            pause(0.5)
            try checkDraft()
            record("edit the name pattern", keys: "Tab, Command-A, Weekly-{name}-final, Tab")
            try shoot("01-pattern-after", window: preset)
        }
        try reach("pages")
        _ = try select("Format", in: preset, table: "pages")
        pause(0.6)
        audits["02-writer"] = audit(preset)
        try shoot("02-writer", window: preset)
        try reach("row.28")
        try shoot("03-focused", window: preset)
        try press(Key.space)
        pause(0.5)
        try press(Key.down)
        try press(Key.enter)
        pause(0.5)
        try checkDraft()
        record("choose 3 compression threads", keys: "Tab, Space, Down, Return")
        try shoot("04-chosen", window: preset)
        try pressButton("Save", in: preset)
        let expectedPattern = environment["ARCFORGE_CAPTURE_NAMING"] == "1" ? "Weekly-{name}-final" : nil
        let saved = try awaitState("Save did not commit the edited preset") { () -> [String: Any]? in
            guard formWindow("ArcForgePreset") == nil, let value = weekly(),
                  value["threads"] as? Int == 3, value["name_pattern"] as? String == expectedPattern else { return nil }
            return value
        }
        report["writer"] = saved
    }
    quit()
    defaults("delete", "-g", "AppleKeyboardUIMode")
    write()
    exit(failures.isEmpty ? 0 : 1)
}
if environment["ARCFORGE_CAPTURE_CONCURRENCY"] == "1" {
    try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "Use a disposable desktop")
    defaults("write", "-g", "AppleKeyboardUIMode", "-int", "2")
    var choices: [Int] = []
    for (number, wanted) in [1, 3].enumerated() where failures.isEmpty {
        stage("choose \(wanted) concurrent operations") {
            try start(photos)
            pause(1)
            let window = try openSettings()
            _ = try select("Advanced", in: window, table: "pages")
            pause(0.5)
            let prefix = "0\(number + 1)"
            try shoot("\(prefix)-advanced", window: window)
            func onLimit() -> Bool { focused().flatMap { text($0, "AXIdentifier") } == "row.83" }
            for _ in 0..<12 where !onLimit() { try press(Key.tab) }
            try require(onLimit(), "Tab did not reach Concurrent operations")
            audits["\(prefix)-advanced"] = audit(window)
            record("operation limit", keys: "Command-Comma, Down to Advanced, Tab")
            try shoot("\(prefix)-focused", window: window)
            try press(Key.space)
            pause(0.5)
            for _ in 0..<(number + 1) { try press(Key.down) }
            try press(Key.enter)
            _ = try awaitState("operation count was not saved") { () -> Int? in
                guard let data = try? Data(contentsOf: settingsFile),
                      let dict = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                      let count = dict["job_concurrency"] as? Int, count == wanted else { return nil }
                return count
            }
            choices.append(wanted)
            record("choose \(wanted)", keys: "Space, Down ×\(number + 1), Return")
            try shoot("\(prefix)-chosen", window: window)
            try press(Key.w, .maskCommand)
        }
        quit()
    }
    defaults("delete", "-g", "AppleKeyboardUIMode")
    report["concurrency"] = choices
    write()
    exit(failures.isEmpty ? 0 : 1)
}
if futureSettings {
    let notice = "A newer ArcForge wrote these settings. Changes last until you quit."
    stage("settings from a newer version") {
        try start(photos)
        let archive = try awaitState("The archive window did not open") {
            archiveWindow().flatMap { window in
                text(window, "AXTitle")?.contains(photos.lastPathComponent) == true ? window : nil
            }
        }
        try verifyWorkspaceNotice(notice, in: "01-status-notice", window: archive)
        let settingsWindow = try openSettings()
        try verifyWorkspaceNotice(notice, in: "02-settings-notice", window: settingsWindow)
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
