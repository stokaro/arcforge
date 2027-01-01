// Replay the primary archive workflow on macOS with the keyboard only (#41).
//
// Open, browse, the Tab trail through the archive list, search, rename,
// Save As, Extract, View > Sort By and Close, with Quartz keyboard events
// and no pointer input. Accessibility is used to observe the
// state after each step, never to press or focus anything. At the states a
// screen reader must handle (the workspace with the Inspector, Settings, the
// unsaved-changes alert, the Save panel, the extraction options, review and
// report) the separate check_macos_accessibility_tree tool records the AX tree.
//
// Then ArcForge starts again with Full Keyboard Access, and Tab must reach
// each enabled control of every page of Settings, the filename review, Open by
// Path, the extraction options, conflicts and progress, and every page of New
// Archive. Open by Path has no shortcut, so that one command is chosen
// with AXPress.
//
// Usage: check_macos_keyboard_workflow ARCFORGE AX_AUDIT_TOOL OUTPUT_DIR
//        check_macos_keyboard_workflow ARCFORGE --workspace-light|--workspace-dark OUTPUT_DIR
//        check_macos_keyboard_workflow ARCFORGE --workspace-settings|--workspace-toolbar|--workspace-columns|--workspace-reading|--workspace-budgets|--workspace-checksum|--workspace-dividers|--workspace-records OUTPUT_DIR
//        check_macos_keyboard_workflow ARCFORGE --workspace-help|--workspace-installers|--workspace-direct|--workspace-close|--workspace-members|--workspace-additions|--workspace-comment|--workspace-inside|--workspace-movement|--workspace-collection|--workspace-policies|--workspace-relocation|--workspace-forks|--workspace-updates|--workspace-trash|--workspace-preparing|--workspace-preferences|--workspace-flat|--workspace-creation|--workspace-create-free|--workspace-presets|--workspace-empty|--workspace-protection|--workspace-metadata|--workspace-share|--workspace-plan|--workspace-waiting|--workspace-waiting-stop|--workspace-split OUTPUT_DIR
//        check_macos_keyboard_workflow ARCFORGE --workspace-private-quit OUTPUT_DIR
//        check_macos_keyboard_workflow ARCFORGE --workspace-photo OUTPUT_DIR
//        check_macos_keyboard_workflow ARCFORGE --workspace-progress|--workspace-progress-stop|--workspace-progress-close|--workspace-progress-switch|--workspace-split-stop OUTPUT_DIR
//        check_macos_keyboard_workflow ARCFORGE --workspace-split-open-stop|--workspace-split-open-done|--workspace-split-large OUTPUT_DIR
//        check_macos_keyboard_workflow ARCFORGE --workspace-extract|--workspace-cancel|--workspace-save|--workspace-batch OUTPUT_DIR
//        check_macos_keyboard_workflow ARCFORGE --workspace-moved|--workspace-denied OUTPUT_DIR
//        check_macos_keyboard_workflow ARCFORGE --workspace-documents|--workspace-opening|--workspace-sidecars|--workspace-transfer|--workspace-nested OUTPUT_DIR
//        check_macos_keyboard_workflow ARCFORGE --workspace-mail|--workspace-listing|--workspace-names|--workspace-tools|--workspace-recovery|--workspace-repair|--workspace-folders OUTPUT_DIR
// The full audit drives a disposable hosted desktop. The Inspector and
// browsing replays can also run in an explicit Mac test VM.
// In a fresh wide VM use --workspace-drop-test for the Drop Bar and
// --workspace-drop-open for a switch with pending edits. See the A02
// and A07 fixture recipes in docs/verification/macos-workspace.md.
// Only check_macos_workspace_keychain.py in a fresh VM runs --workspace-keychain.

import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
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

func children(_ node: AXUIElement, _ name: String = "AXChildren") -> [AXUIElement] {
    attribute(node, name) as? [AXUIElement] ?? []
}

func descendants(_ root: AXUIElement, limit: Int = 4000) -> [AXUIElement] {
    var nodes = [root]
    var index = 0
    while index < nodes.count && nodes.count < limit {
        let role = text(nodes[index], "AXRole")
        if role != "AXMenuBar" {
            nodes += children(nodes[index])
        }
        index += 1
    }
    return nodes
}

func label(_ node: AXUIElement) -> String? {
    if let title = text(node, "AXTitle") {
        // An item of Columns and Icons has its state and kind as the title.
        // Its value is the name.
        if text(node, "AXRole") == "AXStaticText", let value = text(node, "AXValue") { return value }
        return title
    }
    if let description = text(node, "AXDescription") { return description }
    if let titled = element(node, "AXTitleUIElement"), let title = text(titled, "AXValue") ?? text(titled, "AXTitle") {
        return title
    }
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

func describe(_ node: AXUIElement?) -> [String: Any] {
    guard let node else { return ["role": "none"] }
    var entry: [String: Any] = ["role": text(node, "AXRole") ?? "unknown"]
    if let subrole = text(node, "AXSubrole") { entry["subrole"] = subrole }
    if let name = label(node) { entry["label"] = String(name.prefix(120)) }
    if text(node, "AXSubrole") != "AXSecureTextField", let value = text(node, "AXValue") {
        entry["value"] = String(value.prefix(120))
    }
    return entry
}

// US ANSI virtual key codes for the ASCII the replay types.
let keyCodes: [Character: (CGKeyCode, Bool)] = {
    var map: [Character: (CGKeyCode, Bool)] = [:]
    let letters: [(Character, CGKeyCode)] = [
        ("a", 0), ("s", 1), ("d", 2), ("f", 3), ("h", 4), ("g", 5), ("z", 6), ("x", 7), ("c", 8),
        ("v", 9), ("b", 11), ("q", 12), ("w", 13), ("e", 14), ("r", 15), ("y", 16), ("t", 17),
        ("o", 31), ("u", 32), ("i", 34), ("p", 35), ("l", 37), ("j", 38), ("k", 40), ("n", 45), ("m", 46),
    ]
    for (character, code) in letters {
        map[character] = (code, false)
        map[Character(character.uppercased())] = (code, true)
    }
    let digits: [(Character, CGKeyCode)] = [
        ("1", 18), ("2", 19), ("3", 20), ("4", 21), ("6", 22), ("5", 23), ("9", 25), ("7", 26), ("8", 28), ("0", 29),
    ]
    for (character, code) in digits { map[character] = (code, false) }
    for (character, code, shift) in [
        (Character(" "), CGKeyCode(49), false), (".", 47, false), ("-", 27, false), ("_", 27, true),
        ("/", 44, false), (",", 43, false), ("*", 28, true),
    ] as [(Character, CGKeyCode, Bool)] {
        map[character] = (code, shift)
    }
    return map
}()

enum Key {
    static let returnKey: CGKeyCode = 36
    static let tab: CGKeyCode = 48
    static let space: CGKeyCode = 49
    static let backspace: CGKeyCode = 51
    static let escape: CGKeyCode = 53
    static let left: CGKeyCode = 123
    static let right: CGKeyCode = 124
    static let down: CGKeyCode = 125
    static let up: CGKeyCode = 126
    static let home: CGKeyCode = 115
    static let end: CGKeyCode = 119
    static let comma: CGKeyCode = 43
    static let zero: CGKeyCode = 29
    static let f: CGKeyCode = 3
    static let g: CGKeyCode = 5
    static let o: CGKeyCode = 31
    static let q: CGKeyCode = 12
    static let r: CGKeyCode = 15
    static let s: CGKeyCode = 1
    static let t: CGKeyCode = 17
    static let v: CGKeyCode = 9
    static let w: CGKeyCode = 13
    static let f2: CGKeyCode = 120
}

let environment = ProcessInfo.processInfo.environment
func disposableWorkspaceReplay() -> Bool {
    guard environment["ARCFORGE_DISPOSABLE_MAC"] == "1", CommandLine.arguments.count == 4,
          ["--workspace-inspector", "--workspace-light", "--workspace-dark",
           "--workspace-columns", "--workspace-reading", "--workspace-budgets", "--workspace-checksum", "--workspace-dividers", "--workspace-toolbar", "--workspace-search", "--workspace-context", "--workspace-private-quit", "--workspace-photo",
           "--workspace-navigation", "--workspace-filter", "--workspace-files", "--workspace-help",
           "--workspace-direct", "--workspace-close", "--workspace-members", "--workspace-additions", "--workspace-comment", "--workspace-inside", "--workspace-movement", "--workspace-drop-test", "--workspace-drop-open", "--workspace-collection", "--workspace-policies", "--workspace-relocation", "--workspace-forks", "--workspace-updates", "--workspace-trash", "--workspace-preparing", "--workspace-preferences", "--workspace-flat", "--workspace-creation", "--workspace-create-free", "--workspace-presets", "--workspace-empty", "--workspace-protection", "--workspace-sidecars", "--workspace-metadata", "--workspace-share", "--workspace-plan", "--workspace-waiting", "--workspace-waiting-stop", "--workspace-progress", "--workspace-progress-stop", "--workspace-progress-close", "--workspace-progress-switch", "--workspace-split-stop",
               "--workspace-split-open-stop", "--workspace-split-open-done", "--workspace-split-large", "--workspace-split", "--workspace-save",
           "--workspace-keychain"].contains(CommandLine.arguments[2])
    else { return false }
    var virtual: Int32 = 0
    var size = MemoryLayout<Int32>.size
    guard sysctlbyname("kern.hv_vmm_present", &virtual, &size, nil, 0) == 0, virtual == 1 else { return false }
    var model = [CChar](repeating: 0, count: 128)
    size = model.count
    return sysctlbyname("hw.model", &model, &size, nil, 0) == 0 && model.starts(with: "VirtualMac".utf8CString.dropLast())
}
try require((environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted")
            || disposableWorkspaceReplay(), "Use a hosted runner or a dedicated disposable workspace guest")
try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(),
            "Accessibility, input or screen capture permission is unavailable")
try require(CommandLine.arguments.count == 4, "Pass ArcForge, the AX audit tool and an output directory")

let auditTool = CommandLine.arguments[2]
let output = URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true)
let archiveName = "Desktop smoke.zip"
let savedName = "Desktop smoke edited.zip"
let guide = "Guide.txt"
let notes = "Notes.txt"
let renamed = "Notes renamed.txt"
let contents: [String: String] = [
    guide: "ArcForge native desktop smoke test.\n",
    notes: "Rename this staged entry.\n",
]
let fixtures = environment["REPLAY_FIXTURES"].map { URL(fileURLWithPath: $0, isDirectory: true) }
    ?? output.appendingPathComponent("Archive fixtures", isDirectory: true)
let original = fixtures.appendingPathComponent(archiveName)
let saved = fixtures.appendingPathComponent(savedName)
let destination = fixtures.appendingPathComponent("Extracted", isDirectory: true)
let preferences = output.appendingPathComponent("settings", isDirectory: true)
var display = CGDisplayBounds(CGMainDisplayID())
var application = Process()

var report: [String: Any] = [
    "status": "failed",
    "source_commit": environment["REPLAY_SOURCE"] ?? "unknown",
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "display_points": [display.width, display.height],
    "backing_scale": NSScreen.main?.backingScaleFactor ?? 1,
    "input": "Quartz keyboard events posted to the HID event tap; no pointer events. One AXPress, on File > Open by Path…, after the workflow",
]
var steps: [[String: Any]] = []
var frames: [String] = []
var audits: [[String: Any]] = []
var failures: [String] = []

func python(_ source: String, _ arguments: [String]) throws -> String {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/bin/python3")
    process.arguments = ["-I", "-c", source] + arguments
    let pipe = Pipe()
    process.standardOutput = pipe
    process.standardError = pipe
    try process.run()
    // Drain while Python can still write a diagnostic larger than the pipe.
    let result = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
    process.waitUntilExit()
    try require(process.terminationStatus == 0, "Python check failed: \(result)")
    return result.trimmingCharacters(in: .whitespacesAndNewlines)
}

/// Entry names and the SHA-256 of each payload, read by Python's zipfile.
func zipEntries(_ archive: URL) throws -> [String: String] {
    let listing = try python("""
    import hashlib, json, sys, zipfile
    with zipfile.ZipFile(sys.argv[1]) as archive:
        assert archive.testzip() is None
        print(json.dumps({info.filename: hashlib.sha256(archive.read(info)).hexdigest() for info in archive.infolist()}))
    """, [archive.path])
    return try JSONSerialization.jsonObject(with: Data(listing.utf8)) as? [String: String] ?? [:]
}

func sha256(_ text: String) throws -> String {
    try python("import hashlib, sys; print(hashlib.sha256(sys.argv[1].encode()).hexdigest())", [text])
}

func makeFixture() throws {
    try FileManager.default.createDirectory(at: fixtures, withIntermediateDirectories: true)
    try FileManager.default.createDirectory(at: destination, withIntermediateDirectories: true)
    _ = try python("""
    import sys, zipfile
    with zipfile.ZipFile(sys.argv[1], "x") as archive:
        archive.writestr(zipfile.ZipInfo(sys.argv[2], (2026, 1, 15, 10, 30, 0)), sys.argv[3])
        archive.writestr(zipfile.ZipInfo(sys.argv[4], (2026, 1, 15, 10, 30, 0)), sys.argv[5])
    """, [original.path, guide, contents[guide]!, notes, contents[notes]!])
}

func foreground() -> Bool {
    application.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
}

let eventSource = CGEventSource(stateID: .hidSystemState)
let modifierKeys: [(CGEventFlags, CGKeyCode)] = [
    (.maskControl, 59), (.maskAlternate, 58), (.maskShift, 56), (.maskCommand, 55),
]

/// Press or release the modifiers as key events of their own.
func postModifiers(_ flags: CGEventFlags, down: Bool, settle: Bool = true) {
    let held = modifierKeys.filter { flags.contains($0.0) }
    var state: CGEventFlags = down ? [] : CGEventFlags(held.map { $0.0 })
    for (flag, key) in down ? held : held.reversed() {
        if down { state.insert(flag) } else { state.remove(flag) }
        let event = CGEvent(keyboardEventSource: eventSource, virtualKey: key, keyDown: down)
        event?.type = .flagsChanged
        event?.flags = state
        event?.post(tap: .cghidEventTap)
        if settle { pause(0.02) }
    }
}

func post(_ code: CGKeyCode, _ flags: CGEventFlags, unicode: String? = nil, toArcForge: Bool = true,
          measureMotion: Bool = false) throws {
    try require(!toArcForge || foreground(), "ArcForge lost foreground focus before keyboard input")
    // Keep Quartz event order but avoid spending 40 ms of a 250 ms slide
    // releasing Command and pressing it again before the reversal.
    postModifiers(flags, down: true, settle: !measureMotion)
    defer { postModifiers(flags, down: false, settle: !measureMotion) }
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
        if !measureMotion { pause(0.03) }
    }
}

var keyLog: [String] = []

func key(_ code: CGKeyCode, _ flags: CGEventFlags = [], name: String) throws {
    keyLog.append(name)
    try post(code, flags)
    pause(0.2)
}

func type(_ value: String, name: String) throws {
    keyLog.append("type \(name)")
    for character in value {
        guard let (code, shift) = keyCodes[character] else { throw Failure("No key code for \(character)") }
        try post(code, shift ? .maskShift : [], unicode: String(character))
        pause(0.04)
    }
    pause(0.2)
}

/// Enter a path in a file panel's Go to Folder field: the driver puts the
/// path on the pasteboard and pastes it with Command-V.
func paste(_ path: String, name: String) throws {
    NSPasteboard.general.clearContents()
    try require(NSPasteboard.general.setString(path, forType: .string), "Could not set the path pasteboard")
    try key(Key.v, .maskCommand, name: "Command-V \(name)")
}

func awaitState<T>(_ description: String, timeout: TimeInterval = 12, interval: TimeInterval = 0.15, _ state: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(timeout)
    while Date() < deadline {
        if let result = state() { return result }
        pause(interval)
    }
    throw Failure(description)
}

defer { NSPasteboard.general.clearContents() }

var appElement: AXUIElement!
var stage = "launch"

var knownArchiveWindow: AXUIElement?

/// The window of the archive: the one with Extract in its toolbar. Settings is
/// a window with a toolbar too, and the main window while it has the keyboard
/// (#789).
func archiveWindow() -> AXUIElement? {
    let windows = children(appElement, "AXWindows")
    if let known = knownArchiveWindow, windows.contains(where: { CFEqual($0, known) }) { return known }
    knownArchiveWindow = windows.first { window in
        guard let toolbar = children(window).first(where: { text($0, "AXRole") == "AXToolbar" }) else { return false }
        // Extract can be in AppKit's overflow menu at the compact width.
        if auditTool.hasPrefix("--workspace-") &&
            ["Field notes.zip", "Field mail.pst", "Field list.zip", "Headings.zip", "Postcards.zip",
                "Routes.zip", "Delivery.zip", "Field damage.zip", "Versions.zip",
                "Survey.rar", "Range.part1.rar"].contains(text(window, "AXTitle") ?? "") { return true }
        return descendants(toolbar).contains { label($0) == "Extract" }
    }
    return knownArchiveWindow
}

func settingsWindow() -> AXUIElement? {
    children(appElement, "AXWindows").first { text($0, "AXIdentifier") == "ArcForgeSettings" }
}

func windowTitle() -> String { archiveWindow().flatMap { text($0, "AXTitle") } ?? "" }

func focused() -> AXUIElement? { element(appElement, "AXFocusedUIElement") }

func archiveHasKeyboard() -> Bool {
    guard let window = element(appElement, "AXFocusedWindow"), let archive = archiveWindow() else { return false }
    return foreground() && CFEqual(window, archive)
}

func sheets() -> [AXUIElement] {
    guard let window = archiveWindow() else { return [] }
    let attached = children(window, "AXSheets")
    if !attached.isEmpty { return attached }
    return children(window).filter { text($0, "AXRole") == "AXSheet" }
}

func buttons(_ root: AXUIElement) -> [String] {
    descendants(root, limit: 1500).filter { text($0, "AXRole") == "AXButton" }.compactMap(label)
}

func sheet(withButton names: Set<String>) -> AXUIElement? {
    sheets().first { !Set(buttons($0)).isDisjoint(with: names) }
}

/// The names of the archive rows the outline exposes, with their AX state.
/// The rows of the archive list. Files has rows of its own (#707).
func archiveRows() -> [AXUIElement] {
    guard let list = contentsList() else { return [] }
    return descendants(list).filter { text($0, "AXRole") == "AXRow" }
}

func rows() -> [String: [String: Any]] {
    var found: [String: [String: Any]] = [:]
    for node in archiveRows() {
        guard let name = label(node) else { continue }
        found[name] = describe(node).merging([
            "selected": text(node, "AXSelected") ?? "unknown",
            "value": text(node, "AXValue") ?? "none",
        ]) { _, new in new }
    }
    return found
}

func rowNamed(_ name: String, in found: [String: [String: Any]]) -> [String: Any]? {
    found.first { $0.key == name || $0.key.hasPrefix(name + ", ") }?.value
}

func shown(_ name: String) -> Bool { rowNamed(name, in: rows()) != nil }

/// The pop-up buttons in the archive window, such as the Inspector's
/// checksum algorithm, with the name and value VoiceOver reads.
func popUps() -> [[String: Any]] {
    guard let window = archiveWindow() else { return [] }
    return descendants(window).filter { text($0, "AXRole") == "AXPopUpButton" }.map { node in
        var entry = describe(node)
        entry["title"] = text(node, "AXTitle") ?? ""
        entry["description"] = text(node, "AXDescription") ?? ""
        return entry
    }
}

/// The selected row's container and AX state: the row should be an
/// AXOutlineRow inside the "Archive contents" outline, and keyboard focus
/// should follow the selection.
func selectedRowState() -> [String: Any] {
    for node in archiveRows() where text(node, "AXSelected") == "true" {
        var entry = describe(node)
        entry["subrole"] = text(node, "AXSubrole") ?? ""
        entry["selected"] = true
        if let parent = element(node, "AXParent") {
            entry["container_role"] = text(parent, "AXRole") ?? ""
            entry["container_label"] = label(parent) ?? ""
        }
        if let focus = focused() {
            entry["is_focused_element"] = CFEqual(focus, node)
        }
        return entry
    }
    return [:]
}

/// The archive list ("Archive contents", an AXOutline or AXTable) that is
/// the node or one of its ancestors.
func archiveContents(containing node: AXUIElement) -> AXUIElement? {
    var current: AXUIElement? = node
    for _ in 0..<12 {
        guard let item = current else { return nil }
        if ["AXOutline", "AXTable"].contains(text(item, "AXRole") ?? ""), label(item) == "Archive contents" {
            return item
        }
        current = element(item, "AXParent")
    }
    return nil
}

func nodesNamed(_ name: String) -> [AXUIElement] {
    guard let window = archiveWindow() else { return [] }
    return descendants(window).filter { label($0) == name }
}

/// The archive list: the element named "Archive contents" that has a size.
func contentsList() -> AXUIElement? {
    nodesNamed("Archive contents").first {
        ["AXOutline", "AXTable"].contains(text($0, "AXRole") ?? "") && bounds($0) != nil
    }
}

func filesTree() -> AXUIElement? { nodesNamed("Files").first { text($0, "AXRole") == "AXOutline" } }

func isInside(_ container: AXUIElement?, _ node: AXUIElement?) -> Bool {
    guard let container else { return false }
    var current = node
    for _ in 0..<12 {
        guard let item = current else { return false }
        if CFEqual(item, container) { return true }
        current = element(item, "AXParent")
    }
    return false
}

/// The Files rows from top to bottom with what a screen reader gets.
func filesRows() -> [[String: Any]] {
    guard let tree = filesTree() else { return [] }
    return descendants(tree).filter { text($0, "AXRole") == "AXRow" }
        .sorted { (bounds($0)?.minY ?? 0) < (bounds($1)?.minY ?? 0) }
        .map { row in
            var entry = describe(row)
            for (key, name) in [("selected", "AXSelected"), ("level", "AXDisclosureLevel"), ("expanded", "AXDisclosing")] {
                entry[key] = text(row, name) ?? "none"
            }
            return entry
        }
}

/// Where keyboard focus is, in the terms of the Tab checks.
func focusPlace() -> String {
    guard let node = focused() else { return "none" }
    if isInside(contentsList(), node) { return "archive list" }
    if isInside(filesTree(), node) { return "Files tree" }
    if text(node, "AXSubrole") == "AXSearchField" || text(node, "AXRole") == "AXTextField" {
        return label(node) == "Search Files" ? "Search Files" : "toolbar search"
    }
    if isArchiveNameButton(node) { return "archive name" }
    return "\(text(node, "AXRole") ?? "?"): \(label(node) ?? "")"
}

/// Whether the focused element is the archive list itself: with nothing
/// selected a screen reader must be on the list, not on the window (#728).
func focusIsTheListItself() -> Bool {
    focused().map { text($0, "AXRole") == "AXOutline" && label($0) == "Archive contents" } ?? false
}

/// A trace of ArcForge's file system calls, to show whether a folder is read.
final class FileTrace {
    private let process = Process()
    private let file: URL

    init(_ file: URL, pid: pid_t) throws {
        self.file = file
        // script gives fs_usage a terminal, so that it writes each line at once.
        process.executableURL = URL(fileURLWithPath: "/usr/bin/script")
        process.arguments = ["-q", "-t", "0", file.path, "/usr/bin/sudo", "-n", "/usr/bin/fs_usage", "-w", "-f", "filesys", String(pid)]
        process.standardInput = FileHandle(forReadingAtPath: "/dev/null")
        process.standardOutput = FileHandle(forWritingAtPath: "/dev/null")
        try process.run()
        pause(3)
    }

    /// The calls so far on one of the home folders or below it.
    func lines(naming folders: [String]) -> [String] {
        let paths = folders.map { NSHomeDirectory() + "/" + $0 }
        let data = (try? Data(contentsOf: file)) ?? Data()
        return String(decoding: data, as: UTF8.self).split(whereSeparator: \.isNewline).map(String.init)
            .filter { line in paths.contains { line.contains($0) } }
    }

    /// Opening a folder comes before reading it. A stat alone lists nothing.
    static func opens(_ lines: [String]) -> [String] {
        lines.filter { $0.range(of: #"\s(open|openat|guarded_open_np)(_nocancel)?\s"#, options: .regularExpression) != nil }
    }

    func stop() {
        let kill = Process()
        kill.executableURL = URL(fileURLWithPath: "/usr/bin/sudo")
        kill.arguments = ["-n", "/usr/bin/pkill", "-INT", "fs_usage"]
        try? kill.run()
        kill.waitUntilExit()
        pause(0.5)
        if process.isRunning { process.terminate() }
    }
}

/// Windows of other processes that could be a permission prompt.
func promptWindows() -> [String] {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    return list.compactMap { $0[kCGWindowOwnerName as String] as? String }
        .filter { ["UserNotificationCenter", "CoreServicesUIAgent", "SecurityAgent", "universalAccessAuthWarn"].contains($0) }
}

/// The location bar's button named after the open archive, above the list.
func isArchiveNameButton(_ node: AXUIElement?) -> Bool {
    guard let node, text(node, "AXRole") == "AXButton", archiveContents(containing: node) == nil,
          let name = label(node), !name.isEmpty, windowTitle().hasPrefix(name) else { return false }
    // The archive list's element also covers the location bar, so compare
    // with its first row.
    guard let frame = bounds(node), let row = archiveRows().compactMap(bounds).map(\.minY).min() else { return true }
    return frame.maxY <= row + 1
}

/// The focused element as a stop of the Tab trail.
func focusStop(_ key: String) -> [String: Any] {
    let node = focused()
    var entry = describe(node)
    entry["key"] = key
    guard let node else { return entry }
    let role = text(node, "AXRole") ?? ""
    if let frame = bounds(node) {
        entry["frame"] = [frame.minX, frame.minY, frame.width, frame.height].map { Int($0.rounded()) }
    }
    entry["in_archive_contents"] = archiveContents(containing: node) != nil
    entry["is_selected_row"] = role == "AXRow" && text(node, "AXSelected") == "true"
    entry["is_archive_name"] = isArchiveNameButton(node)
    entry["place"] = focusPlace()
    if let parent = element(node, "AXParent") {
        entry["parent"] = describe(parent)
    }
    return entry
}

/// Row names from top to bottom.
func rowOrder() -> [String] {
    return archiveRows()
        .compactMap { node in label(node).map { ($0, bounds(node)?.minY ?? 0) } }
        .sorted { $0.1 < $1.1 }
        .map { $0.0 }
}

// AppKit menus, read through AX only to see which item the keyboard
// highlighted and which items are checked.
func menuBarItems() -> [AXUIElement] { element(appElement, "AXMenuBar").map { children($0) } ?? [] }

func menuItems(of item: AXUIElement?) -> [AXUIElement] {
    guard let item, let menu = children(item).first else { return [] }
    return children(menu)
}

func highlighted(_ items: [AXUIElement]) -> String? {
    items.first { text($0, "AXSelected") == "true" }.flatMap { text($0, "AXTitle") }
}

func menuBarItem(_ title: String) -> AXUIElement? { menuBarItems().first { text($0, "AXTitle") == title } }

func sortByItems() -> [AXUIElement] {
    menuItems(of: menuItems(of: menuBarItem("View")).first { text($0, "AXTitle") == "Sort By" })
}

func marks(_ items: [AXUIElement]) -> [String: String] {
    var found: [String: String] = [:]
    for item in items {
        guard let title = text(item, "AXTitle") else { continue }
        found[title] = text(item, "AXMenuItemMarkChar") ?? ""
    }
    return found
}

/// Press a key until the highlighted item has the title. Returns how many
/// presses it took.
func moveHighlight(to title: String, key code: CGKeyCode, name: String, maximum: Int? = nil,
                   allowEdited: Bool = false,
                   _ items: () -> [AXUIElement]) throws -> Int {
    // VoiceOver can visit disabled commands. On a fully populated View
    // menu Appearance is the 25th stop. Allow a complete pass, retaining
    // the previous allowance while a submenu is still being populated.
    let limit = maximum ?? max(24, items().count)
    for presses in 0...limit {
        let current = highlighted(items())
        if current == title || (allowEdited && (current == title + " (Edited)" || current == title + " – Edited")) {
            return presses
        }
        if presses == limit { break }
        try key(code, name: name)
        pause(0.15)
    }
    throw Failure("\(name) did not highlight \(title); highlighted \(highlighted(items()) ?? "nothing")")
}

/// The menu bar heading that Control-F2 highlights in this application, and
/// how many presses it took, at most two. Escape leaves the menu bar again.
func controlF2(in app: AXUIElement, toArcForge: Bool) throws -> (heading: String?, tries: Int) {
    let headings = { element(app, "AXMenuBar").map { children($0) } ?? [] }
    for tries in 1...2 {
        try post(Key.f2, [.maskControl, .maskSecondaryFn], toArcForge: toArcForge)
        guard let heading = try? awaitState("menu bar focus", timeout: 4, { highlighted(headings()) }) else { continue }
        try post(Key.escape, [], toArcForge: toArcForge)
        pause(0.4)
        return (heading, tries)
    }
    return (nil, 2)
}

func describe(_ result: (heading: String?, tries: Int)) -> [String: Any] {
    ["highlighted": result.heading ?? "no menu bar item highlighted", "tries": result.tries]
}

/// Whether TextEdit has missed Control-F2 in this run as well. Such a runner
/// does not deliver the key, and its result says nothing about ArcForge.
var textEditMissesControlF2 = false
var runnerLimits: [String] = []

/// The same key sent to TextEdit in the same session, as the control.
func controlF2InTextEdit() throws -> [String: Any] {
    let file = output.appendingPathComponent("control.txt")
    try Data("Control for Control-F2.\n".utf8).write(to: file)
    let open = Process()
    open.executableURL = URL(fileURLWithPath: "/usr/bin/open")
    open.arguments = ["-a", "TextEdit", file.path]
    try open.run()
    open.waitUntilExit()
    let textEdit = try awaitState("TextEdit did not start", timeout: 20) {
        NSWorkspace.shared.runningApplications.first { $0.bundleIdentifier == "com.apple.TextEdit" && $0.isFinishedLaunching }
    }
    pause(2)
    textEdit.activate()
    pause(1)
    let frontmost = NSWorkspace.shared.frontmostApplication?.processIdentifier == textEdit.processIdentifier
    let result = try controlF2(in: AXUIElementCreateApplication(textEdit.processIdentifier), toArcForge: false)
    textEditMissesControlF2 = result.heading == nil
    textEdit.terminate()
    pause(1)
    NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    _ = try awaitState("ArcForge did not come back to the front") { foreground() ? true : nil }
    pause(0.6)
    return describe(result).merging(["frontmost": frontmost]) { _, new in new }
}

/// Open a View submenu from the keyboard. Control-F2 moves focus to the
/// menu bar, Right walks to View, Down opens it and moves to the submenu,
/// and Right opens it. On a runner that does not deliver Control-F2 to
/// TextEdit either, AXPress opens View, the keyboard does the rest, and the
/// report names the limit.
func highlightViewItem(_ title: String) throws -> [String: Any] {
    var tries = 0
    // A keyboard marks function keys with the Fn flag.
    for name in ["Control-F2", "Control-F2 (second try)"] {
        try key(Key.f2, [.maskControl, .maskSecondaryFn], name: name)
        tries += 1
        if (try? awaitState("menu bar focus", timeout: 3) { highlighted(menuBarItems()) }) != nil { break }
    }
    var detail: [String: Any] = ["control_f2_tries": tries]
    if let first = highlighted(menuBarItems()) {
        detail["opened_with"] = "Control-F2"
        detail["menu_bar_first"] = first
        detail["rights_to_view"] = try moveHighlight(to: "View", key: Key.right, name: "Right", maximum: 10) { menuBarItems() }
        try key(Key.down, name: "Down (open View)")
    } else {
        if !textEditMissesControlF2 { detail["textedit"] = try controlF2InTextEdit() }
        try require(textEditMissesControlF2, "Control-F2 did not move focus to the menu bar, and it does in TextEdit")
        runnerLimits.append("\(stage): the runner does not deliver Control-F2, also not to TextEdit; AXPress opened View")
        detail["opened_with"] = "AXPress, Control-F2 is missed in TextEdit too"
        guard let view = menuBarItem("View") else { throw Failure("The menu bar has no View") }
        keyLog.append("AXPress (View)")
        // The call returns when the menu closes or at the messaging timeout.
        _ = AXUIElementPerformAction(view, "AXPress" as CFString)
        _ = try awaitState("AXPress did not open View") { highlighted(menuBarItems()) == "View" ? true : nil }
    }
    pause(0.3)
    let downs = try moveHighlight(to: title, key: Key.down, name: "Down") { menuItems(of: menuBarItem("View")) }
    detail["downs_to_item"] = downs
    return detail
}

func openViewSubmenu(_ title: String) throws -> [String: Any] {
    var detail = try highlightViewItem(title)
    try key(Key.right, name: "Right (open \(title))")
    pause(0.3)
    _ = try awaitState("Right did not open \(title)") { highlighted(viewSubmenuItems(title)) }
    detail["downs_to_submenu"] = detail["downs_to_item"]
    detail["items"] = viewSubmenuItems(title).compactMap { text($0, "AXTitle") }
    return detail
}

/// Give the path to the open panel's Go to Folder field and wait until the
/// field is gone. A Return that comes earlier is lost. The waits are recorded
/// and do not fail the step, because the step checks the result itself.
func goTo(_ path: String, name: String, then: String) throws -> [String: Any] {
    try key(Key.g, [.maskCommand, .maskShift], name: "Command-Shift-G")
    let appeared = (try? awaitState("the path field", timeout: 5) { focusIsTextField() ? true : nil }) != nil
    pause(0.3)
    try paste(path, name: name)
    let shown = (try? awaitState("the path", timeout: 5) {
        focused().flatMap { text($0, "AXValue") }?.contains(URL(fileURLWithPath: path).lastPathComponent) == true ? true : nil
    }) != nil
    pause(0.6)
    let returned = Date()
    try key(Key.returnKey, name: "Return (\(then))")
    let closed = (try? awaitState("the path field to close", timeout: 10) { focusIsTextField() ? nil : true }) != nil
    let seconds = (Date().timeIntervalSince(returned) * 100).rounded() / 100
    pause(0.8)
    return ["field_appeared": appeared, "path_shown": shown, "field_closed": closed, "seconds_to_close": seconds]
}

func openSortBy() throws -> [String: Any] { try openViewSubmenu("Sort By") }

func viewSubmenuItems(_ title: String) -> [AXUIElement] {
    menuItems(of: menuItems(of: menuBarItem("View")).first { text($0, "AXTitle") == title })
}

/// Choose View > Inspector > page from the keyboard.
func chooseInspectorPage(_ page: String) throws -> [String: Any] {
    var detail = try openViewSubmenu("Inspector")
    detail["marks_before"] = marks(viewSubmenuItems("Inspector"))
    _ = try moveHighlight(to: page, key: Key.down, name: "Down") { viewSubmenuItems("Inspector") }
    try key(Key.returnKey, name: "Return (\(page))")
    _ = try awaitState("The menus did not close after \(page)") { highlighted(menuBarItems()) == nil ? true : nil }
    return detail
}

/// The AppKit controls over the workspace (#705), found by walking
/// AXChildren from the window.
func appKitControls() -> [String: Any] {
    guard let window = archiveWindow() else { return [:] }
    let nodes = descendants(window)
    func entry(_ node: AXUIElement) -> [String: Any] {
        var found = describe(node)
        found["title"] = text(node, "AXTitle") ?? ""
        found["description"] = text(node, "AXDescription") ?? ""
        if let frame = bounds(node) {
            found["frame"] = [frame.minX, frame.minY, frame.width, frame.height].map { Int($0.rounded()) }
        }
        found["parent_role"] = element(node, "AXParent").flatMap { text($0, "AXRole") } ?? ""
        found["actions"] = { () -> [String] in
            var names: CFArray?
            return AXUIElementCopyActionNames(node, &names) == .success ? (names as? [String] ?? []) : []
        }()
        return found
    }
    var result: [String: Any] = [:]
    if let search = nodes.first(where: { ["AXTextField", "AXSearchField"].contains(text($0, "AXRole") ?? "") && label($0) == "Search Files" }) {
        result["search_files"] = entry(search)
    }
    if let refresh = nodes.first(where: { text($0, "AXRole") == "AXButton" && label($0) == "Refresh Folder" }) {
        result["refresh"] = entry(refresh)
    }
    let pages = ["Overview", "Information", "Hex"]
    if let control = nodes.first(where: { node in
        let names = children(node).compactMap(label)
        return pages.allSatisfy(names.contains)
    }) {
        var found = entry(control)
        found["segments"] = children(control).map { segment -> [String: Any] in
            var item = describe(segment)
            item["selected"] = text(segment, "AXSelected") ?? ""
            return item
        }
        result["page_control"] = found
    }
    // NSPathControl is an AXList among the window's own children.
    if let path = children(window).first(where: { text($0, "AXRole") == "AXList" }) {
        var found = entry(path)
        found["items"] = children(path).map { describe($0) }
        result["path_bar"] = found
    }
    let order = children(window).map { node -> String in
        "\(text(node, "AXRole") ?? "?"): \(label(node) ?? text(node, "AXRoleDescription") ?? "")"
    }
    result["window_children"] = order
    return result
}

func selectedPage(_ controls: [String: Any]) -> String? {
    let segments = (controls["page_control"] as? [String: Any])?["segments"] as? [[String: Any]] ?? []
    return segments.first { $0["selected"] as? String == "true" || $0["value"] as? String == "1" }?["label"] as? String
}

func checksumPopUp() -> [String: Any]? {
    guard let window = archiveWindow() else { return nil }
    guard let node = descendants(window).first(where: {
        text($0, "AXRole") == "AXPopUpButton" && (label($0) ?? "").hasPrefix("Checksum algorithm")
    }) else { return nil }
    var found = describe(node)
    found["title"] = text(node, "AXTitle") ?? ""
    found["description"] = text(node, "AXDescription") ?? ""
    found["role_description"] = text(node, "AXRoleDescription") ?? ""
    return found
}

func closeMenus() throws {
    for _ in 0..<4 where highlighted(menuBarItems()) != nil {
        try key(Key.escape, name: "Escape (close menu)")
        pause(0.2)
    }
    _ = try awaitState("The menus did not close") {
        highlighted(menuBarItems()) == nil && archiveHasKeyboard() ? true : nil
    }
}

func isSelected(_ name: String) -> Bool {
    guard let row = rowNamed(name, in: rows()) else { return false }
    // AccessKit exposes a selected row's toggle as its AXValue on macOS.
    return ["true", "1"].contains(row["selected"] as? String ?? "")
        || ["true", "1"].contains(row["value"] as? String ?? "")
}

func focusIsTextField() -> Bool {
    ["AXTextField", "AXSearchField", "AXTextArea", "AXComboBox"].contains(describe(focused())["role"] as? String ?? "")
}

/// A checkable NSTableView is one Tab stop. Reach the actual switches
/// through the table and restore every preference before moving on.
func checkColumns(in table: AXUIElement) throws -> [String] {
    func rows() -> [AXUIElement] { children(table, "AXRows") }
    func selected() -> Int? { rows().firstIndex { text($0, "AXSelected") == "true" } }
    func go(_ index: Int) throws {
        for _ in 0...count {
            try require(focused().map { CFEqual($0, table) } == true, "Focus left the columns table")
            if selected() == index { return }
            let up = (selected() ?? -1) > index
            try key(up ? Key.up : Key.down, name: up ? "Up (column)" : "Down (column)")
        }
        throw Failure("Arrow keys did not select column \(index)")
    }
    func box() -> AXUIElement? {
        guard let index = selected(), let row = rows().dropFirst(index).first else { return nil }
        return descendants(row, limit: 32).first { text($0, "AXRole") == "AXCheckBox" }
    }
    func value(_ check: AXUIElement) -> Bool? {
        switch text(check, "AXValue") {
        case "1", "true": return true
        case "0", "false": return false
        default: return nil
        }
    }
    let count = rows().count
    let original = selected()
    try require(count > 1, "The columns table is empty")
    struct Column: Equatable {
        let title: String
        let on: Bool
    }
    func read(_ index: Int) throws -> Column {
        try go(index)
        guard let check = box(), let title = label(check), let on = value(check) else {
            throw Failure("No named switch with a value at column \(index)")
        }
        if index == 0 {
            try require(title == "Name" && on && text(check, "AXEnabled") == "false",
                        "Name must be fixed in the first position")
        } else {
            try require(text(check, "AXEnabled") == "true", "Unavailable column \(title)")
        }
        return Column(title: title, on: on)
    }
    func snapshot() throws -> [Column] {
        try require(rows().count == count, "The column count changed")
        return try (0..<count).map(read)
    }
    func toggle(_ index: Int, _ title: String, to target: Bool) throws {
        try key(Key.space, name: "Space (\(title) \(target ? "on" : "off"))")
        _ = try awaitState("Space did not set \(title) to \(target)", timeout: 3) { () -> Bool? in
            guard selected() == index, let current = box(), label(current) == title,
                  value(current) == target else { return nil }
            return true
        }
    }
    // Read every row before changing any preference. Otherwise an earlier
    // Space could change a later switch and silently establish a new baseline.
    let before = try snapshot()
    let titles = before.map(\.title)
    try require(Set(titles).count == count, "The columns table contains duplicate names")
    func verifyRestored() throws {
        try require(try snapshot() == before, "The column switches did not return to their initial values")
        try go(original ?? 0)
    }
    do {
        for index in 1..<count {
            let item = before[index]
            try require(try read(index) == item, "Another column changed \(item.title)")
            try toggle(index, item.title, to: !item.on)
            try toggle(index, item.title, to: item.on)
        }
        try verifyRestored()
    } catch {
        let failure = error
        do {
            for index in 1..<count {
                let current = try read(index)
                let item = before[index]
                try require(current.title == item.title, "Column order changed during recovery")
                if current.on != item.on { try toggle(index, item.title, to: item.on) }
            }
            try verifyRestored()
        } catch {
            throw Failure("\(failure). Restoring column settings failed: \(error)")
        }
        throw failure
    }
    return Array(titles.dropFirst())
}

/// The controls that Tab reaches, from the focused one until it comes back
/// to it, and the enabled controls of the window or sheet that it passes by.
/// Full Keyboard Access must be on.
func tabOrder(in root: AXUIElement, maximum: Int = 30) throws -> (visited: [String], missed: [String], columns: [String]) {
    func name(_ node: AXUIElement) -> String { "\(text(node, "AXRole") ?? "?"): \(label(node) ?? "")" }
    var visited: [String] = []
    var columns: AXUIElement?
    var checked: [String] = []
    if let first = focused() {
        visited.append(name(first))
        for _ in 0..<maximum {
            try key(Key.tab, name: "Tab")
            guard let next = focused() else {
                visited.append("no focused element")
                continue
            }
            if CFEqual(next, first) { break }
            visited.append(name(next))
            if name(next) == "AXTable: Columns of the archive list" {
                columns = next
                checked = try checkColumns(in: next)
            }
        }
    }
    let controls: Set<String> = ["AXButton", "AXPopUpButton", "AXCheckBox", "AXRadioButton", "AXTextField"]
    // Nor does Tab stop at the headings of a native table.
    let ofTheWindow: Set<String> = ["AXCloseButton", "AXMinimizeButton", "AXZoomButton", "AXFullScreenButton",
                                    "AXIncrementPage", "AXDecrementPage", "AXIncrementArrow", "AXDecrementArrow",
                                    "AXSortButton"]
    let enabled = descendants(root, limit: 1500).filter {
        controls.contains(text($0, "AXRole") ?? "") && text($0, "AXEnabled") == "true"
            && !ofTheWindow.contains(text($0, "AXSubrole") ?? "") && label($0) != nil
            // The magnifier in a search field, which is a button of its own.
            && element($0, "AXParent").flatMap({ text($0, "AXRole") }) != "AXTextField"
    }
    // Tab stops at the selected button of a radio group, and the arrow keys
    // move in the group.
    func group(_ node: AXUIElement) -> [AXUIElement] {
        guard text(node, "AXRole") == "AXRadioButton", let parent = element(node, "AXParent") else { return [node] }
        return children(parent).filter { text($0, "AXRole") == "AXRadioButton" }
    }
    let missed = enabled.filter { node in
        if text(node, "AXRole") == "AXCheckBox", let title = label(node), checked.contains(title) {
            var parent = element(node, "AXParent")
            for _ in 0..<6 {
                guard let ancestor = parent else { break }
                if let columns, CFEqual(columns, ancestor) { return false }
                parent = element(ancestor, "AXParent")
            }
        }
        return !group(node).contains { visited.contains(name($0)) }
    }
    return (visited, missed.map(name), checked)
}

/// Open Settings with Command-Comma. The list of pages has the keyboard then.
func openSettings() throws -> (window: AXUIElement, pages: AXUIElement) {
    try key(Key.comma, .maskCommand, name: "Command-Comma")
    let window = try awaitState("Command-Comma did not show the Settings window") { () -> AXUIElement? in
        guard let settings = settingsWindow(), let focus = element(appElement, "AXFocusedWindow") else { return nil }
        return foreground() && CFEqual(settings, focus) ? settings : nil
    }
    let pages = try awaitState("The list of pages does not have the keyboard in Settings") {
        focused().flatMap { text($0, "AXIdentifier") == "pages" ? $0 : nil }
    }
    pause(0.4)
    return (window, pages)
}

/// Close Settings with Command-W. The archive stays open, and its list has the
/// keyboard again.
func closeSettings(showing name: String) throws {
    try key(Key.w, .maskCommand, name: "Command-W (close Settings)")
    _ = try awaitState("Command-W did not close Settings") { settingsWindow() == nil ? true : nil }
    _ = try awaitState("The keyboard did not return to the archive list from Settings") {
        archiveHasKeyboard() && sheets().isEmpty && shown(name) && focusPlace() == "archive list" ? true : nil
    }
}

/// After a failed step.
func leaveSettings() throws {
    for _ in 0..<2 where settingsWindow() != nil { try key(Key.w, .maskCommand, name: "Command-W (recover)") }
}

/// The pages of Settings, and the one that is selected in their list.
func settingsPages(_ list: AXUIElement) -> (titles: [String], selected: Int?) {
    let rows = children(list, "AXRows")
    let titles = rows.map { row in
        descendants(row).filter { text($0, "AXRole") == "AXStaticText" }.compactMap { text($0, "AXValue") }.first ?? ""
    }
    return (titles, rows.firstIndex { text($0, "AXSelected") == "true" })
}

/// Select a page of Settings with the arrow keys.
func showSettingsPage(_ index: Int, in list: AXUIElement) throws {
    for _ in 0..<20 {
        guard let selected = settingsPages(list).selected else { throw Failure("No page of Settings is selected") }
        if selected == index { pause(0.4); return }
        try key(selected < index ? Key.down : Key.up, name: selected < index ? "Down" : "Up")
    }
    throw Failure("The arrow keys did not reach page \(index) of \(settingsPages(list).titles)")
}

/// The pop-up buttons below an element, with the name and the value that an
/// accessibility client reads. An empty name means that it has none.
func popUpButtons(_ root: AXUIElement) -> [[String: String]] {
    descendants(root, limit: 1500).filter { text($0, "AXRole") == "AXPopUpButton" }.map { node in
        ["name": label(node) ?? "", "value": text(node, "AXValue") ?? "", "title": text(node, "AXTitle") ?? "",
         "description": text(node, "AXDescription") ?? "", "identifier": text(node, "AXIdentifier") ?? ""]
    }
}

func requireNames(_ popUps: [[String: String]], in place: String) throws {
    let unnamed = popUps.filter { $0["name"]?.isEmpty != false }
    try require(unnamed.isEmpty, "\(place) has a pop-up button without a name: \(unnamed)")
}

/// The tables and text areas below an element, as "role: name".
func tablesAndTexts(_ root: AXUIElement) -> [String] {
    descendants(root, limit: 1500).filter { ["AXTable", "AXTextArea"].contains(text($0, "AXRole") ?? "") }
        .map { "\(text($0, "AXRole") ?? ""): \(label($0) ?? "")" }
}

/// The text areas of a sheet with the frame of the text and of its vertical
/// scroll bar. A scroll bar that is always shown, as on a runner, must not cover
/// the text (#769). The accessibility frame of a scroll bar is larger than the
/// bar: it goes past the right edge of its scroll area by a point, and the same on
/// the left. `bar_starts_at` is without that.
func textBesideScrollBars(_ root: AXUIElement) -> [[String: Any]] {
    var found: [[String: Any]] = []
    for area in descendants(root, limit: 1500) where text(area, "AXRole") == "AXTextArea" {
        guard let box = bounds(area) else { continue }
        var entry: [String: Any] = ["name": label(area) ?? "", "text": [box.minX, box.width], "scroll_bar": "none"]
        if let scroll = element(area, "AXParent"), let visible = bounds(scroll),
           let bar = element(scroll, "AXVerticalScrollBar").flatMap(bounds) {
            let start = bar.minX + max(0, bar.maxX - visible.maxX)
            entry["scroll_area"] = [visible.minX, visible.width]
            entry["scroll_bar"] = [bar.minX, bar.width]
            entry["bar_starts_at"] = start
            entry["under_the_scroll_bar"] = box.maxX > start + 0.5
        }
        found.append(entry)
    }
    return found
}

func requireClear(_ areas: [[String: Any]], of place: String) throws {
    let covered = areas.filter { $0["under_the_scroll_bar"] as? Bool == true }
    try require(covered.isEmpty, "\(place): a text lies under its scroll bar: \(covered) (#769)")
}

func requireNamed(_ names: Set<String>, in found: [String], of place: String) throws {
    let missing = names.subtracting(found).sorted()
    let unnamed = found.filter { $0.hasSuffix(": ") }
    try require(missing.isEmpty && unnamed.isEmpty,
                "\(place) has no \(missing) among its tables and text areas: \(found)")
}

func capture(_ name: String, frame: CGRect? = nil) {
    let area = (frame ?? archiveWindow().flatMap(bounds) ?? display).integral.intersection(display)
    guard !area.isNull, area.width > 0 else { return }
    let rect = [area.minX, area.minY, area.width, area.height].map { String(Int($0)) }.joined(separator: ",")
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    command.arguments = ["-x", "-t", "png", "-R" + rect, output.appendingPathComponent(name + ".png").path]
    if (try? command.run()) != nil {
        command.waitUntilExit()
        if command.terminationStatus == 0 { frames.append(name) }
    }
}

func audit(_ state: String) {
    let file = output.appendingPathComponent("ax-\(state).json")
    let command = Process()
    command.executableURL = URL(fileURLWithPath: auditTool)
    command.arguments = [String(application.processIdentifier), state, file.path]
    let pipe = Pipe()
    command.standardOutput = pipe
    command.standardError = pipe
    var entry: [String: Any] = ["state": state, "file": file.lastPathComponent]
    if (try? command.run()) != nil {
        command.waitUntilExit()
        entry["status"] = command.terminationStatus
        entry["summary"] = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
            .trimmingCharacters(in: .whitespacesAndNewlines)
    } else {
        entry["status"] = "not started"
    }
    audits.append(entry)
}

/// Run one step. A failed step is recorded with the observed state; the
/// replay stops unless the step is marked as recoverable.
/// The windows on screen with their owners, by window number.
func screenWindows() -> [Int: [String: Any]] {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    return list.reduce(into: [:]) { result, window in
        guard let number = window[kCGWindowNumber as String] as? Int else { return }
        result[number] = [
            "owner": window[kCGWindowOwnerName as String] ?? "", "pid": window[kCGWindowOwnerPID as String] ?? 0,
            "layer": window[kCGWindowLayer as String] ?? -1, "bounds": window[kCGWindowBounds as String] ?? [:],
            "name": window[kCGWindowName as String] ?? "",
        ]
    }
}
func newWindows(since before: [Int: [String: Any]]) -> [[String: Any]] {
    screenWindows().filter { before[$0.key] == nil }.sorted { $0.key < $1.key }.map { $0.value }
}

func step(_ name: String, recover: (() throws -> Void)? = nil, _ body: () throws -> [String: Any]) throws {
    stage = name
    keyLog = []
    let started = Date()
    var entry: [String: Any] = ["name": name]
    do {
        let detail = try body()
        entry["ok"] = true
        entry["detail"] = detail
    } catch {
        entry["ok"] = false
        entry["error"] = String(describing: error)
        failures.append("\(name): \(error)")
    }
    entry["keys"] = keyLog
    entry["seconds"] = (Date().timeIntervalSince(started) * 100).rounded() / 100
    entry["title"] = windowTitle()
    entry["focus"] = describe(focused())
    entry["rows"] = Array(rows().keys).sorted()
    entry["sheets"] = sheets().map { buttons($0) }
    steps.append(entry)
    if entry["ok"] as? Bool == false {
        if !["--workspace-folders", "--workspace-installers", "--workspace-drop-test", "--workspace-drop-open", "--workspace-collection"].contains(auditTool)
            && !name.hasPrefix("J21 ") && !name.hasPrefix("K05 ") {
            capture("failure-\(steps.count)", frame: display)
        }
        guard let recover else { throw Failure("Stopped at \(name)") }
        try recover()
    }
}

/// Press Tab until the focused control has one of the labels, recording the
/// focus order. Returns the labels visited.
func tabTo(_ labels: Set<String>, maximum: Int = 60) throws -> [String] {
    var visited: [String] = []
    for _ in 0..<maximum {
        let current = describe(focused())
        visited.append("\(current["role"] ?? "?"): \(current["label"] ?? "")")
        if let name = current["label"] as? String, labels.contains(name) { return visited }
        try key(Key.tab, name: "Tab")
    }
    throw Failure("Tab did not reach \(labels.sorted()); visited \(visited)")
}

// Read the document's native controls, outside the render loop. The
// NSPathControl follows the sidebar edge. The trailing count label
// follows the Inspector edge. AX readings can miss rendered frames.
func checkPaneReversal(_ window: AXUIElement, path: AXUIElement, count: AXUIElement,
                       collapsed: (CGFloat, CGFloat), left: Bool) throws -> [String: Any] {
    guard let bar = bounds(path), let label = bounds(count) else { throw Failure("Lost the path bar") }
    let start = left ? bar.minX : label.maxX
    let finish = left ? collapsed.0 : collapsed.1
    let fixed = left ? label.maxX : bar.minX
    try require(abs(finish - start) > 80, "Pane has no measurable travel")
    let reduced = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    let shortcut = left ? "Command-B" : "Command-I"
    let code: CGKeyCode = left ? 11 : 34
    var samples = [[Double]]()
    var reversed: Double?
    var peak = 0.0
    var last = 0.0
    var returned: Double?
    let began = DispatchTime.now().uptimeNanoseconds
    func elapsed() -> Double { Double(DispatchTime.now().uptimeNanoseconds - began) / 1e6 }
    func toggle() throws {
        keyLog.append(shortcut)
        try post(code, .maskCommand, measureMotion: true)
    }
    // The selection text stays the same and only gains space during the
    // collapse. Read the moving origin first. Four sequential AX round trips
    // for the two frames can take longer than the entire animation on Intel.
    func edge(_ sidebar: Bool) throws -> CGFloat {
        guard let value = attribute(sidebar ? path : count, "AXPosition"),
              CFGetTypeID(value) == AXValueGetTypeID() else { throw Failure("Lost the path bar") }
        var point = CGPoint.zero
        guard AXValueGetValue(value as! AXValue, .cgPoint, &point) else { throw Failure("Lost the divider") }
        return point.x + (sidebar ? 0 : label.width)
    }

    try toggle()
    while elapsed() < 2500 {
        let current = try edge(left)
        let progress = Double((current - start) / (finish - start))
        let ms = elapsed()
        try require((-0.01...1.01).contains(progress), "\(shortcut) passed an endpoint")
        if samples.isEmpty || progress != last {
            samples.append([ms, Double(current)])
            last = progress
        }
        peak = max(peak, progress)
        if reversed == nil && (reduced ? progress >= 0.99 : abs(current - start) >= 2) {
            reversed = ms
            try toggle()
        } else if reversed != nil && abs(current - start) <= 1 {
            if let returned, ms - returned >= 300 { break }
            if returned == nil { returned = ms }
        } else {
            returned = nil
        }
        let opposite = try edge(!left)
        try require(abs(fixed - opposite) <= 1.5, "Opposite pane moved during \(shortcut)")
        pause(0.005)
    }
    let trace: [String: Any] = ["shortcut": shortcut, "reduce_motion": reduced,
        "endpoint_points": [start, finish], "elapsed_ms_and_edge_pt": samples,
        "reverse_ms": reversed ?? -1, "returned_ms": returned ?? -1, "peak_fraction": peak]
    report[left ? "sidebar_reversal" : "inspector_reversal"] = trace
    try require(reversed != nil && returned.map { elapsed() - $0 >= 300 } == true,
                "\(shortcut) did not restore the pane at its original width")
    guard let endBar = bounds(path), let endLabel = bounds(count),
          abs(endBar.minX - bar.minX) <= 1, abs(endLabel.maxX - label.maxX) <= 1,
          abs(endLabel.width - label.width) <= 1 else {
        throw Failure("Native path or selection changed size after \(shortcut)")
    }
    try require(archiveWindow().map { CFEqual($0, window) } == true && archiveHasKeyboard(),
                "\(shortcut) lost the document or keyboard focus")
    if reduced {
        try require(samples.allSatisfy { abs($0[1] - start) <= 1 || abs($0[1] - finish) <= 1 },
                    "Observed intermediate geometry with Reduce Motion")
    } else {
        try require(peak > 0 && peak < 0.99, "Could not observe \(shortcut) reversing before the endpoint")
    }
    return trace
}

// An accepted AX write can still leave the previous dimensions on screen.
// Wait for one change at a time and require two consecutive observations.
func placeWorkspace(size: CGSize, on screen: CGRect, read: () -> CGRect?,
                    resize: () throws -> Void, move: () throws -> Void) throws -> CGRect {
    var previous: CGRect?
    for _ in 0..<6 {
        if let frame = read() {
            if frame.size != size {
                try resize()
            } else if !screen.contains(frame) {
                try move()
            } else if frame == previous {
                return frame
            }
            previous = frame
        } else {
            previous = nil
        }
        pause(0.55)
    }
    throw Failure("Expected a visible \(size) AppKit window, observed \(String(describing: previous))")
}

func sizeWorkspace(_ appearance: String) throws -> CGSize {
    try sizeWorkspace(compact: appearance == "dark")
}

// These routes test actions in a document. The separate appearance
// checks still require their exact wide and compact reference frames.
func sizeWorkflowDocument() throws {
    _ = try sizeWorkspace(compact: display.width < 1092 || display.height < 666)
}

func sizeWorkspace(compact: Bool) throws -> CGSize {
    // VoiceOver can briefly leave AXWindows empty after activation. Resolve
    // the archive again before changing its frame. Do not resize a sheet.
    let document = try awaitState("No document window to resize") { archiveWindow() }
    var size = CGSize(width: compact ? 900 : 1092, height: compact ? 580 : 666)
    var origin = CGPoint(x: floor(display.midX - size.width / 2), y: floor(display.midY - size.height / 2))
    guard display.width >= size.width, display.height >= size.height,
          let dimensions = AXValueCreate(.cgSize, &size), let position = AXValueCreate(.cgPoint, &origin),
          AXUIElementSetAttributeValue(document, "AXPosition" as CFString, position) == .success else {
        throw Failure("Could not place the requested workspace size on this display")
    }
    pause(0.5)
    let frame = try placeWorkspace(size: size, on: display, read: { bounds(document) }, resize: {
        try require(AXUIElementSetAttributeValue(document, "AXSize" as CFString, dimensions) == .success,
                    "AppKit rejected the workspace size")
    }, move: {
        try require(AXUIElementSetAttributeValue(document, "AXPosition" as CFString, position) == .success,
                    "AppKit rejected the workspace position")
    })
    report["window_points"] = [frame.width, frame.height]
    return frame.size
}

let assisted = environment["ARCFORGE_ASSISTED_WORKSPACE"] == "1"
func runningReader() -> NSRunningApplication? {
    NSWorkspace.shared.runningApplications.first { $0.bundleIdentifier == "com.apple.VoiceOver" }
}

// Observe the selected menu item in each process, including the fresh
// launch for the damaged ZIP. The settings file only records our request.
func checkAssistedWindow(_ document: String) throws {
    let size = try sizeWorkspace("dark")
    try operation("View")
    _ = try moveHighlight(to: "Appearance", key: Key.down, name: "Down") { menuItems(of: menuBarItem("View")) }
    try key(Key.right, name: "Right (Appearance)")
    let selected = try awaitState("The reopened document did not use Dark appearance") {
        let items = marks(viewSubmenuItems("Appearance"))
        let checked = items.filter { !$0.value.isEmpty }.map(\.key)
        return checked == ["Dark"] ? checked.first : nil
    }
    try closeMenus()
    report[document] = ["selected_appearance": selected, "points": [size.width, size.height]] as [String: Any]
}

// A shorter packaged replay for #1203. Keep the 4 GiB conflict fixture and
// Full Keyboard Access changes of the longer audit out of this route.
// Use a fresh archive and portable home for each operation. A failed view
// or motion check must not suppress the extraction and save replays.
func projectSettings(_ project: URL, appearance: String) -> String {
    let path = project.path.utf8.map { String(format: "%02x", $0) }.joined()
    return #"{"appearance":"\#(appearance)","favorite_places":[{"label":"Projects","path":{"encoding":"unix-bytes-hex","value":"\#(path)"}}]}"#
}

func startFieldNotes(range: Bool, project: URL? = nil, settingsOverride: String? = nil) throws -> URL {
    let original = fixtures.appendingPathComponent("Field notes.zip")
    let source = project?.appendingPathComponent(original.lastPathComponent) ?? original
    let appearance = assisted ? "dark" : "light"
    if auditTool != "--workspace-recovery" || !FileManager.default.fileExists(atPath: preferences.path) {
        try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
        var settings = #"{"appearance":"\#(appearance)"}"#
        if let project {
            try FileManager.default.copyItem(at: original, to: source)
            settings = projectSettings(project, appearance: appearance)
        }
        try Data((settingsOverride ?? settings).utf8).write(to: preferences.appendingPathComponent("settings.json"))
    }
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = appearance
    report["fixture"] = source.lastPathComponent
    try start(source, showing: ["README.txt"])
    if assisted { try checkAssistedWindow("notes_window") }
    if auditTool == "--workspace-create-free" {
        // Wait for each move on a cold launch so a delayed update
        // cannot send Down again past Illustrations.
        if selectedArchiveLabels().isEmpty {
            try key(Key.down, name: "Down (select the first row)")
            _ = try awaitState("The first move did not select a row") {
                selectedArchiveLabels().count == 1 ? true : nil
            }
        }
        if isSelected("Documents") {
            try key(Key.down, name: "Down (Illustrations)")
            _ = try awaitState("The second row is not Illustrations") { isSelected("Illustrations") ? true : nil }
        }
    } else {
        for _ in 0..<8 where !isSelected("Illustrations") {
            try key(Key.down, name: "Down")
        }
    }
    try require(isSelected("Illustrations"), "Could not select Illustrations")
    try key(Key.right, name: "Right")
    _ = try awaitState("Illustrations did not open") { shown("Alpine lake.png") ? true : nil }
    try key(Key.down, name: "Down")
    _ = try awaitState("Could not select Alpine lake.png") { isSelected("Alpine lake.png") ? true : nil }
    if range {
        try key(Key.down, .maskShift, name: "Shift-Down")
        try key(Key.down, .maskShift, name: "Shift-Down")
        _ = try awaitState("Expected precisely the three selected images") {
            guard let window = archiveWindow(),
                  children(window).contains(where: { label($0)?.hasPrefix("3 selected · ") == true }),
                  ["Alpine lake.png", "Blue hour.png", "First light.png"].allSatisfy(isSelected)
            else { return nil as Bool? }
            return true
        }
    }
    return source
}

func formText(_ root: AXUIElement) -> [String] {
    descendants(root).flatMap { item in [label(item), text(item, "AXValue")].compactMap { $0 } }
}

func pressFormButton(_ title: String, on form: AXUIElement, transition: (() -> Bool)? = nil) throws {
    let button = try awaitState("Could not find enabled \(title)") {
        descendants(form).first { text($0, "AXRole") == "AXButton" && label($0) == title
            && ["true", "1"].contains(text($0, "AXEnabled") ?? "") }
    }
    keyLog.append("AXPress (\(title))")
    let response = AXUIElementPerformAction(button, "AXPress" as CFString)
    let lostReply = response == .failure || response == .cannotComplete || response == .invalidUIElement
    if let transition, lostReply || response == .success {
        keyLog.append("AXPress reply \(response.rawValue), verifying transition")
        _ = try awaitState("The expected screen did not follow \(title) (\(response.rawValue))") {
            transition() ? true : nil
        }
    } else if lostReply && ["Show All…", "Review Outputs…"].contains(title) {
        // The native conflict sheet can disappear before AXPress replies.
        // Never repeat the press. Prove the transition, then the caller
        // checks every choice and its resulting path in that sheet.
        keyLog.append("AXPress reply \(response.rawValue), verifying output sheet")
        _ = try awaitState("The review did not advance after AXPress (\(response.rawValue))") {
            let next = title == "Show All…" ? "Review Conflicts…" : "Extract"
            guard sheet(withButton: [title]) == nil,
                  let review = sheet(withButton: [next]), buttons(review).contains("Back"),
                  formText(review).contains("Review Extraction Paths") else { return nil as Bool? }
            return true
        }
    } else if lostReply && title == "Locate…" {
        _ = try awaitState("Locate did not replace the alert with Open (\(response.rawValue))") {
            sheet(withButton: [title]) == nil && sheet(withButton: ["Open"]) != nil ? true : nil
        }
    } else {
        try require(response == .success, "Could not press \(title) (\(response.rawValue))")
    }
    pause(0.35)
}

func showExtractionPaths(_ expected: [String], button: String, scene: String) throws -> AXUIElement {
    let form = try awaitState("Missing proposed paths at \(scene)") {
        guard let form = sheet(withButton: [button]), buttons(form).contains("Back") else { return nil as AXUIElement? }
        let values = formText(form)
        guard values.contains("Review Extraction Paths"),
              let rows = values.first(where: { $0.hasPrefix("Destination\n") }),
              rows.contains("/Projects\n"), expected.allSatisfy(rows.contains) else { return nil }
        return form
    }
    capture(scene)
    return form
}

func pickConflict(_ path: String, _ choice: String, count: String, protecting: Bool = false) throws {
    let form = try awaitState("Missing the choices for \(path)") { sheet(withButton: ["Review Outputs…"]) }
    guard let table = descendants(form).first(where: { text($0, "AXRole") == "AXTable" }),
          let row = children(table, "AXRows").first(where: { formText($0).contains(path) })
    else { throw Failure("No conflict row for \(path)") }
    if !children(table, "AXSelectedRows").contains(where: { CFEqual($0, row) }) {
        try require(AXUIElementSetAttributeValue(table, "AXSelectedRows" as CFString, [row] as CFArray) == .success,
                    "Could not select the conflict for \(path)")
    }
    let popup = try awaitState("The selected conflict did not offer an action") {
        guard children(table, "AXSelectedRows").contains(where: { formText($0).contains(path) }) else {
            return nil as AXUIElement?
        }
        return descendants(form).first { text($0, "AXRole") == "AXPopUpButton" && label($0) == "Action for selection" }
    }
    AXUIElementSetMessagingTimeout(popup, 1)
    _ = AXUIElementPerformAction(popup, "AXPress" as CFString)
    let item = try awaitState("The menu did not offer \(choice)") {
        descendants(popup).first { text($0, "AXRole") == "AXMenuItem" && label($0) == choice
            && ["true", "1"].contains(text($0, "AXEnabled") ?? "") }
    }
    if protecting {
        let options = descendants(popup).filter {
            text($0, "AXRole") == "AXMenuItem" && ["true","1"].contains(text($0, "AXEnabled") ?? "")
        }.compactMap(label)
        try require(options == ["Keep both","Skip"], "Unexpected action for the source archive: \(options)")
    }
    keyLog.append("AXPress (\(path), \(choice))")
    _ = AXUIElementPerformAction(item, "AXPress" as CFString)
    _ = try awaitState("The decision for \(path) was not applied") {
        guard formText(form).contains(count), children(table, "AXRows").contains(where: {
            let fields = formText($0)
            return fields.contains(path) && fields.contains(choice)
        }) else { return nil as Bool? }
        return true
    }
}

// This process has a new portable home. The archive and the extracted
// files are checked independently after the real Clear Log action.
func checkWorkspaceHistory() throws {
    let history = preferences.appendingPathComponent("activity.jsonl")
    func activity() -> AXUIElement? {
        children(appElement, "AXWindows").first { text($0, "AXIdentifier") == "ArcForgeActivity" }
    }
    func confirmation() -> AXUIElement? {
        let windows = children(appElement, "AXWindows")
        return (windows.flatMap { children($0, "AXSheets") } + windows).first {
            let titles = buttons($0)
            return titles.contains("Clear Log") && titles.contains("Cancel") &&
                formText($0).contains { $0.contains("saved copies of damaged logs") }
        }
    }
    try step("E11 copy, cancel and clear the completed extraction") {
        _ = try awaitState("The extraction did not reach the portable log") {
            guard let saved = try? Data(contentsOf: history), !saved.isEmpty,
                  archiveHasKeyboard(), sheets().isEmpty else { return nil as Bool? }
            return true
        }
        try key(Key.zero, [.maskAlternate, .maskCommand], name: "Option-Command-0")
        let log = try awaitState("Activity omitted the scope of Copy All") {
            guard let log = activity(), formText(log).contains(where: {
                $0.contains("Copy All includes every report") && $0.contains("file paths")
            }) else { return nil as AXUIElement? }
            return log
        }
        func copyReport() throws -> String {
            NSPasteboard.general.clearContents()
            try pressFormButton("Copy", on: log)
            return try awaitState("Copy did not return the selected extraction report") {
                guard let report = NSPasteboard.general.string(forType: .string),
                      report.contains("Field notes.zip"), report.contains("Projects"),
                      report.contains("Extract") else { return nil as String? }
                return report
            }
        }
        let before = try copyReport()
        let saved = try Data(contentsOf: history)
        capture("E11-report", frame: bounds(log))
        let names = ["Alpine lake 2.png", "Blue hour.png", "First light 2.png"]
        let directory = fixtures.appendingPathComponent("Projects/Illustrations", isDirectory: true)
        let outputs = names.map { directory.appendingPathComponent($0) }
        let lines = before.components(separatedBy: "\n")
        let paths = lines.filter { $0.hasPrefix("Extracted Illustrations/") }
            .map { String($0.dropFirst("Extracted Illustrations/".count)) }.sorted()
        try require(paths == names, "The selected report omitted or changed an output name")
        try pressFormButton("Show in Finder", on: log)
        let (rect, observed) = try awaitState("Finder did not select the three written images") {
            finderBatchSelection(directory, outputs: outputs)
        }
        capture("E08-finder", frame: rect)
        _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
        _ = try awaitState("Activity did not return after Finder") {
            guard let focused = element(appElement, "AXFocusedWindow"),
                  CFEqual(log, focused), foreground() else { return nil as Bool? }
            return true
        }
        try require(try copyReport() == before, "Finder changed the selected report")
        try pressFormButton("Clear Log…", on: log) { confirmation() != nil }
        capture("E11", frame: bounds(log))
        try key(Key.escape, name: "Escape (keep history)")
        _ = try awaitState("The confirmation stayed open after Cancel") {
            confirmation() == nil && activity() != nil ? true : nil
        }
        try require(try copyReport() == before, "Cancel changed the selected report")
        try require(try Data(contentsOf: history) == saved, "Cancel changed saved history")
        try pressFormButton("Clear Log…", on: log) { confirmation() != nil }
        let alert = try awaitState("Clear Log did not ask a second time") { confirmation() }
        try pressFormButton("Clear Log", on: alert) {
            confirmation() == nil && !FileManager.default.fileExists(atPath: history.path)
                && formText(log).contains("Nothing has run yet.")
        }
        capture("E11-cleared", frame: bounds(log))
        try key(Key.w, .maskCommand, name: "Command-W (close Activity)")
        _ = try awaitState("Closing Activity lost the three selected images") {
            activity() == nil && archiveHasKeyboard() &&
                ["Alpine lake.png", "Blue hour.png", "First light.png"].allSatisfy(isSelected) ? true : nil
        }
        return ["cancel_preserved_report": true, "cleared_portable_history": true,
                "reported": paths, "finder_selected": observed]
    }
}

func checkExtractionFilter(_ panel: AXUIElement) throws {
    func waitFor(_ value: String) throws {
        _ = try awaitState("The filter did not report \(value)") {
            formText(panel).contains { $0.contains(value) } ? true : nil
        }
    }
    func edit(_ button: String) throws {
        try pressFormButton(button, on: panel)
        _ = try awaitState("The filter did not focus Include") {
            buttons(panel).contains("Apply") && focusIsTextField() ? true : nil
        }
    }
    try pressFormButton("More Options", on: panel)
    try edit("Filters…")
    try replaceField("*.pdf")
    try waitFor("0 to extract")
    try pressFormButton("Apply", on: panel)
    try waitFor("No files match")
    _ = try awaitState("A zero-match filter still allows extraction or path review") {
        let routes = descendants(panel).filter {
            text($0, "AXRole") == "AXButton" && ["Continue…", "Show All…"].contains(label($0) ?? "")
        }
        return routes.count == 2 && routes.allSatisfy {
            ["0", "false"].contains(text($0, "AXEnabled") ?? "")
        } ? true : nil
    }
    capture("D11")
    try edit("Edit Filters…")
    try replaceField("*.png")
    try waitFor("3 to extract")
    try key(Key.tab, name: "Tab (Exclude)")
    try replaceField("First light.png")
    try waitFor("2 to extract")
    try waitFor("Alpine lake.png")
    try waitFor("Blue hour.png")
    capture("D15")
    try pressFormButton("Apply", on: panel)
    func toggleFinder(from old: Bool) throws {
        try pressFormButton("After Extraction…", on: panel)
        try waitFor("original archive stays in place")
        let name = "Show the extracted files in Finder"
        func check(_ expected: Bool) -> AXUIElement? {
            descendants(panel).first { text($0, "AXRole") == "AXCheckBox" && label($0) == name
                && (expected ? ["1", "true"] : ["0", "false"]).contains(text($0, "AXValue") ?? "") }
        }
        let button = try awaitState("The draft forgot its Show in Finder setting") { check(old) }
        keyLog.append("AXPress (\(name))")
        try require(AXUIElementPerformAction(button, "AXPress" as CFString) == .success, "Cannot change Show in Finder")
        _ = try awaitState("The Finder choice did not change") { check(!old) }
        if !old { capture("D19") }
        try pressFormButton("Apply", on: panel)
        _ = try awaitState("The follow-up summary disagrees with the draft") {
            buttons(panel).contains("Fewer Options")
                && formText(panel).contains(where: { $0.contains("Show results in Finder") }) == !old ? true : nil
        }
    }
    try toggleFinder(from: false)
    try pressFormButton("Fewer Options", on: panel)
    try waitFor("2 to extract")
    try waitFor("Extract 3 Selected Items")
    try waitFor("Show results in Finder")
    capture("D20")
    // The later E08 step reveals the report's retained outputs manually.
    // Turn the automatic reveal off so its Finder window cannot satisfy E08.
    try pressFormButton("More Options", on: panel)
    try toggleFinder(from: true)
    try pressFormButton("Fewer Options", on: panel)
    try pressFormButton("Remove Filter", on: panel)
    _ = try awaitState("Removing the filter lost the original extraction scope") {
        let values = formText(panel)
        return !buttons(panel).contains("Remove Filter") && values.contains("Extract 3 Selected Items")
            && !values.contains(where: { $0.contains("2 to extract") }) ? true : nil
    }
}

func selectedArchiveLabels() -> [String] {
    archiveRows().filter {
        ["1", "true"].contains(text($0, "AXSelected") ?? "") ||
            ["1", "true"].contains(text($0, "AXValue") ?? "")
    }.compactMap { label($0) }
}

// Foundation may spell /private/tmp as /tmp after resolving symlinks.
// Validate the exact input path and resolve both sides of the comparison.
// No component inside the temporary root may be a symlink.
func privateProjectsMode(_ folder: URL) throws -> NSNumber {
    let files = FileManager.default
    let root = URL(fileURLWithPath: "/private/tmp", isDirectory: true)
    let components = folder.pathComponents
    let invalid = Failure("Expected the private Projects fixture")
    guard assisted, components.count == 6, components.prefix(3) == root.pathComponents[...],
          components[3].range(of: #"^ArcForge\.[a-zA-Z0-9]{6}$"#, options: .regularExpression) != nil,
          components[4] == "Archive fixtures", components[5] == "Projects",
          folder.resolvingSymlinksInPath().pathComponents ==
              root.resolvingSymlinksInPath().pathComponents + components.suffix(3) else { throw invalid }
    var directory = root
    for part in components.suffix(3) {
        directory.appendPathComponent(part, isDirectory: true)
        let attributes = try files.attributesOfItem(atPath: directory.path)
        guard attributes[.type] as? FileAttributeType == .typeDirectory,
              (attributes[.ownerAccountID] as? NSNumber)?.uint32Value == getuid(),
              let mode = attributes[.posixPermissions] as? NSNumber else { throw invalid }
        if part == components[3] && mode.intValue & 0o077 != 0 { throw invalid }
        if part == "Projects" { return mode }
    }
    throw invalid
}

// Change only the disposable Projects folder, after the exact output
// paths have been reviewed. Restore it before comparing its full tree.
func loseDestination(_ folder: URL, reviewed: AXUIElement, denied: Bool) throws {
    let files = FileManager.default
    let mode = try privateProjectsMode(folder)
    let moved = fixtures.appendingPathComponent("Former Projects", isDirectory: true)
    if denied {
        try files.setAttributes([.posixPermissions: 0o000], ofItemAtPath: folder.path)
    } else {
        try files.moveItem(at: folder, to: moved)
    }
    func restore() throws {
        if denied {
            try files.setAttributes([.posixPermissions: mode], ofItemAtPath: folder.path)
        } else {
            try require(!files.fileExists(atPath: folder.path), "Extraction recreated the missing folder")
            try files.moveItem(at: moved, to: folder)
        }
    }
    let choose = "Choose Another Folder…"
    let alert: AXUIElement
    do {
        try pressFormButton("Extract", on: reviewed)
        alert = try awaitState("Losing Projects did not offer another folder") {
            guard let form = sheet(withButton: [choose]), buttons(form).contains("Cancel"),
                  formText(form).contains(where: { $0.contains("Projects") }) else { return nil as AXUIElement? }
            return form
        }
    } catch {
        try restore()
        throw error
    }
    try restore()
    capture("D09-access")
    try pressFormButton(choose, on: alert) { sheet(withButton: ["Choose", "Open"]) != nil }
    try key(Key.escape, name: "Escape (cancel alternate folder)")
    let draft = try awaitState("Cancel did not return to the three selected images") {
        guard let form = sheet(withButton: ["More Options"]),
              formText(form).contains("Extract 3 Selected Items") else { return nil as AXUIElement? }
        return form
    }
    capture("D09-draft")
    try pressFormButton("Cancel", on: draft)
    _ = try awaitState("The document lost the selected range after the refused write") {
        sheets().isEmpty && selectedArchiveLabels() == ["Alpine lake.png", "Blue hour.png", "First light.png"] ? true : nil
    }
}

func extractionPopup(_ title: String, on form: AXUIElement) throws -> AXUIElement {
    try awaitState("Missing the \(title) pop-up") {
        descendants(form).first { text($0, "AXRole") == "AXPopUpButton" && label($0) == title }
    }
}

func extractionChoices(_ control: AXUIElement) throws -> [AXUIElement] {
    AXUIElementSetMessagingTimeout(control, 1)
    _ = AXUIElementPerformAction(control, "AXPress" as CFString)
    return try awaitState("Missing the pop-up menu") {
        let items = descendants(control).filter { text($0, "AXRole") == "AXMenuItem" }
        return items.isEmpty ? nil : items
    }
}

func chooseExtractionOption(_ title: String, from control: AXUIElement) throws {
    let options = try extractionChoices(control)
    guard let item = options.first(where: { label($0) == title }) else { throw Failure("No \(title) choice") }
    _ = AXUIElementPerformAction(item, "AXPress" as CFString)
    _ = try awaitState("The menu did not accept \(title)") { text(control, "AXValue") == title ? true : nil }
}

// E05. Review an extraction after a different archive has taken its place.
func checkWorkspaceWaiting() throws {
    let root = fixtures.deletingLastPathComponent()
    let projects = root.appendingPathComponent("Projects", isDirectory: true)
    let source = root.appendingPathComponent("Survey.zip")
    let delivery = fixtures.appendingPathComponent("Delivery.zip")
    let other = try Data(contentsOf: delivery)
    let manager = FileManager.default
    let history = preferences.appendingPathComponent("activity.jsonl")
    try manager.createDirectory(at: projects, withIntermediateDirectories: false)
    try manager.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    // Give the real destination check enough work to detach before it returns.
    _ = try python("""
    import sys, zipfile
    with zipfile.ZipFile(sys.argv[1], 'x') as out:
        out.writestr('Guide.txt', b'archive guide')
        for n in range(24000):
            out.writestr('Maps/Transects/Zone %03d/Point %05d.txt' % (n//100,n), str(n))
    """, [source.path])
    let original = try Data(contentsOf: source)
    try start(source, showing: ["Guide.txt", "Maps"])
    try sizeWorkflowDocument()
    guard let win = archiveWindow() else { throw Failure("No Survey document") }
    try step("E05 review the original job after switching archives") {
        try key(Key.r, .maskCommand, name: "Command-R")
        let short = try openProjectsPlan(in: projects)
        let placement = try extractionPopup("Placement", on: short)
        try chooseExtractionOption("Directly in “Projects”", from: placement)
        _ = try awaitState("The direct destination was never confirmed") {
            guard let form = sheet(withButton: ["More Options"]),
                  formText(form).contains("Directly in “Projects”"),
                  formText(form).contains(where: { $0.contains("Ask reviews existing items before writing.") })
                else { return nil as Bool? }
            return true
        }
        try pressFormButton("Show All…", on: short) { sheet(withButton: ["More Options"]) == nil }
        let plan = try awaitState("Missing the reviewed extraction", timeout: 45) { sheet(withButton: ["Extract"]) }
        guard let paths = formText(plan).first(where: { $0.hasPrefix("Destination\n") }) else { throw Failure("No path list") }
        try require(paths.hasPrefix("Destination\n\(projects.path)\n") && paths.contains("Create · Guide.txt"), "Unexpected draft")
        let old = Data("existing guide".utf8)
        let guide = projects.appendingPathComponent("Guide.txt")
        try old.write(to: guide, options: .withoutOverwriting)
        func pressFast(_ title: String, on form: AXUIElement) throws {
            guard let item = descendants(form).first(where: {
                text($0, "AXRole") == "AXButton" && label($0) == title
            }) else { throw Failure("Missing \(title)") }
            keyLog.append("AXPress (\(title))")
            try require(AXUIElementPerformAction(item, "AXPress" as CFString) == .success, "Could not press \(title)")
        }
        try pressFast("Extract", on: plan)
        let progress = try awaitState("Did not reach background progress", timeout: 9, interval: 0.02) {
            guard let form = sheets().first else { return nil as AXUIElement? }
            let seen = buttons(form)
            return seen.contains("Continue in Background") ? form : nil
        }
        try pressFast("Continue in Background", on: progress)
        _ = try awaitState("The document did not resume") { sheets().isEmpty && archiveHasKeyboard() ? true : nil }
        guard let item = menuItems(of: menuBarItem("File")).first(where: {
            text($0, "AXTitle") == "Open by Path…"
        }) else { throw Failure("Expected Open by Path") }
        keyLog.append("AXPress (Open by Path)")
        try require(AXUIElementPerformAction(item, "AXPress" as CFString) == .success, "Could not open by path")
        _ = try awaitState("The document did not own Open by Path") {
            sheet(withButton: ["Open"]) != nil && foreground() && focusIsTextField() ? true : nil
        }
        try paste(delivery.path, name: delivery.lastPathComponent)
        _ = try awaitState("The path did not reach Open by Path") {
            focused().flatMap { text($0, "AXValue") } == delivery.path ? true : nil
        }
        try key(Key.returnKey, name: "Return (Open)")
        _ = try awaitState("Delivery did not replace Survey in the active window") {
            text(win, "AXTitle") == delivery.lastPathComponent && active(win) && sheets().isEmpty ? true : nil
        }
        try key(Key.down, name: "Down to Field notes.zip")
        _ = try awaitState("Missing the unrelated member") { selectedArchiveLabels() == ["Field notes.zip"] ? true : nil }
        try key(Key.zero, [.maskAlternate, .maskCommand], name: "Option-Command-0")
        let log = try awaitState("Activity omitted the waiting extraction") {
            children(appElement, "AXWindows").first { text($0, "AXIdentifier") == "ArcForgeActivity" }
        }
        try key(Key.down, name: "Down to the waiting extraction")
        func checkWaiting(_ activity: AXUIElement) throws {
            _ = try awaitState("Activity omitted the waiting job", timeout: 30) {
                let controls = descendants(activity)
                guard let table = controls.first(where: { text($0, "AXRole") == "AXTable" }),
                      let row = children(table, "AXSelectedRows").first else { return nil as Bool? }
                let values = formText(row)
                guard values.contains(source.lastPathComponent), values.contains("Waiting for you") else { return nil }
                return controls.contains(where: {
                    label($0) == "Review…" && ["true", "1"].contains(text($0, "AXEnabled") ?? "")
                }) ? true : nil
            }
        }
        try checkWaiting(log)
        guard let activityFrame = bounds(log) else { throw Failure("No Activity frame") }
        capture("E05-activity", frame: activityFrame)
        try require(!manager.fileExists(atPath: history.path), "The job already ended")
        let owner = "Extract from “Survey.zip”"
        let heading = owner + "\nDestination\n\(projects.path)\n"
        func review(_ log: AXUIElement, first: Bool) throws -> AXUIElement {
            try pressFormButton("Review…", on: log) {
                sheet(withButton: ["Cancel Extraction", "Review Conflicts…", "Review Outputs…"]) != nil
            }
            let form = try awaitState("The job did not open its own plan", timeout: 50) {
                sheet(withButton: ["Review Conflicts…", "Review Outputs…"])
            }
            if first {
                try require(buttons(form).contains("Review Conflicts…"), "The first review missed the path list")
                let paths = formText(form)
                try require(paths.contains(where: {
                    $0.hasPrefix(heading) && $0.contains("Decide · Guide.txt")
                }), "Wrong folder or entry in the new plan")
                try pressFormButton("Review Conflicts…", on: form)
            }
            let question = try awaitState("Missing the Guide.txt conflict") {
                guard let choices = sheet(withButton: ["Review Outputs…"]),
                      let table = descendants(choices).first(where: { text($0, "AXRole") == "AXTable" }),
                      children(table, "AXRows").count == 1, formText(table).contains("Guide.txt"),
                      formText(choices).contains("0 of 1 chosen") else { return nil as AXUIElement? }
                return choices
            }
            let labels = formText(question)
            try require(labels.contains(where: { $0.hasPrefix(owner + "\n") }) && labels.contains(projects.path),
                        "The conflict does not name the waiting archive and its folder")
            if first { capture("E05-conflict") }
            return question
        }
        func checkHistory(_ outcome: String) throws {
            _ = try python("""
            import json, pathlib, sys
            jobs = [json.loads(row) for row in pathlib.Path(sys.argv[3]).read_text().splitlines()]
            assert len(jobs) == 1 and jobs[0]["kind"] == "extract" and jobs[0]["outcome"] == sys.argv[4]
            for key, path in zip(["source", "destination"], sys.argv[1:3]):
                assert bytes.fromhex(jobs[0][key]["value"]).decode() == path
            """, [source.path, projects.path, history.path, outcome])
        }
        let question = try review(log, first: true)
        try pressFormButton("Back", on: question) { sheets().isEmpty }
        _ = try awaitState("Back did not leave the document open") {
            sheets().isEmpty && text(win, "AXTitle") == "Delivery.zip" ? true : nil
        }
        try require(try manager.contentsOfDirectory(atPath: projects.path).filter { $0 != ".DS_Store" } == ["Guide.txt"] &&
                        Data(contentsOf: guide) == old, "Back wrote to Projects")
        try require(!manager.fileExists(atPath: history.path), "Back ended the extraction")
        if !active(log) {
            try key(Key.zero, [.maskAlternate, .maskCommand], name: "Option-Command-0 again")
        }
        let again = try awaitState("Activity did not retain the waiting job") {
            children(appElement, "AXWindows").first { text($0, "AXIdentifier") == "ArcForgeActivity" }
        }
        try checkWaiting(again)
        if auditTool == "--workspace-waiting-stop" {
            try pressFormButton("Stop", on: again) {
                guard let table = descendants(again).first(where: { text($0, "AXRole") == "AXTable" }),
                      let row = children(table, "AXRows").first else { return false }
                let values = formText(row)
                return values.contains("Survey.zip") && values.contains(where: {
                    $0.contains("Extraction canceled") && $0.contains("nothing was written")
                })
            }
            _ = try awaitState("Stop did not log a canceled extraction") {
                guard let bytes = try? Data(contentsOf: history), !bytes.isEmpty else { return nil as Bool? }
                return true
            }
            guard let stoppedFrame = bounds(again) else { throw Failure("No stopped Activity frame") }
            capture("E05-stopped", frame: stoppedFrame)
            try key(Key.w, .maskCommand, name: "Command-W in Activity")
            _ = try awaitState("Stopping the job disturbed Delivery") {
                active(win) && sheets().isEmpty && selectedArchiveLabels() == ["Field notes.zip"] &&
                    text(win, "AXTitle") == "Delivery.zip" ? true : nil
            }
            try checkHistory("canceled")
            try require(try manager.contentsOfDirectory(atPath: projects.path).filter { $0 != ".DS_Store" } == ["Guide.txt"] &&
                        Data(contentsOf: guide) == old, "Stopping wrote to Projects")
            return ["archive": "Survey.zip", "visible": "Delivery.zip", "stopped": true, "members": 0]
        }
        let repeated = try review(again, first: false)
        try pickConflict("Guide.txt", "Keep both", count: "1 of 1 chosen")
        try pressFormButton("Review Outputs…", on: repeated) { sheet(withButton: ["Review Outputs…"]) == nil }
        let ready = try awaitState("The second name was never confirmed", timeout: 45) {
            guard let form = sheet(withButton: ["Extract"]), formText(form).contains(where: {
                $0.hasPrefix(heading) && $0.contains("Keep both · Guide 2.txt")
            }) else { return nil as AXUIElement? }
            return form
        }
        capture("E05-resolved")
        try pressFormButton("Extract", on: ready) { sheet(withButton: ["Extract"]) == nil }
        _ = try awaitState("The other archive did not remain active after resuming") {
            active(win) && sheets().isEmpty && selectedArchiveLabels() == ["Field notes.zip"] &&
                text(win, "AXTitle") == "Delivery.zip" ? true : nil
        }
        _ = try awaitState("The job did not finish", timeout: 180) {
            guard let log = try? Data(contentsOf: history), !log.isEmpty else { return nil as Bool? }
            return true
        }
        try checkHistory("completed")
        let count = try python("""
        import pathlib, sys, zipfile
        folder = pathlib.Path(sys.argv[2])
        assert not folder.is_symlink() and (folder/'Guide.txt').read_bytes() == b'existing guide'
        with zipfile.ZipFile(sys.argv[1]) as archive:
            names = archive.namelist()
            assert len(set(names)) == len(names) == 24001 and names[0] == 'Guide.txt'
            expected = {'Guide.txt','Guide 2.txt', *names[1:]}
            dirs = {str(d) for name in expected for d in pathlib.Path(name).parents if str(d) != '.'}
            paths = list(folder.rglob('*'))
            assert all(not p.is_symlink() for p in paths)
            assert {str(p.relative_to(folder)) for p in paths if p.name!='.DS_Store'} == expected | dirs
            for name in names:
                path = folder / ('Guide 2.txt' if name == 'Guide.txt' else name)
                assert path.read_bytes() == archive.read(name), name
            print(len(names))
        """, [source.path, projects.path])
        try require(count == "24001", "Incomplete output")
        try require(active(win) && sheets().isEmpty && selectedArchiveLabels() == ["Field notes.zip"] &&
                    text(win, "AXTitle") == "Delivery.zip", "Completion disturbed the other document")
        capture("E05-returned")
        return ["archive": "Survey.zip", "visible": "Delivery.zip", "kept": ["Guide.txt", "Guide 2.txt"],
                "members": 24001, "selected": "Field notes.zip"]
    }
    let expected = ["E05-activity", "E05-conflict"] +
        (auditTool == "--workspace-waiting-stop" ? ["E05-stopped"] : ["E05-resolved", "E05-returned"])
    try require(frames == expected, "Missing a background review capture")
    try require(try Data(contentsOf: delivery) == other && Data(contentsOf: source) == original, "Input changed")
    report["untouched"] = true
}

// E01–E03 and E06–E07. Keep a real non-solid extraction running while the document
// and Activity take turns in front. Keep the payload outside the captures.
func checkWorkspaceProgress() throws {
    let root = fixtures.deletingLastPathComponent()
    let source = root.appendingPathComponent("Survey.zip")
    let projects = root.appendingPathComponent("Projects", isDirectory: true)
    let manager = FileManager.default
    let selected = ["01.raw", "02.raw", "03.raw"]
    let changeDocument = auditTool == "--workspace-progress-switch"
    let closing = auditTool == "--workspace-progress-close"
    let delivery = fixtures.appendingPathComponent("Delivery.zip")
    let deliveryBytes = changeDocument || closing ? try Data(contentsOf: delivery) : nil
    let photo = "Blue hour.png"
    let foregroundName = changeDocument || closing ? "Field notes.zip" : photo
    try manager.createDirectory(at: projects, withIntermediateDirectories: false)
    try manager.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    let digest = try python("""
    import hashlib, sys
    with open(sys.argv[1], "rb") as file:
        digest = hashlib.sha256()
        for block in iter(lambda: file.read(1048576), b""):
            digest.update(block)
        print(digest.hexdigest())
    """, [source.path])
    report["input"] = "Quartz keyboard and pointer input with AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    var survivor: AXUIElement?
    if closing {
        try start(delivery, showing: [foregroundName])
        try key(Key.down, name: "Down to the nested archive")
        survivor = try awaitState("Delivery did not select the nested archive") {
            selectedArchiveLabels() == [foregroundName] ? archiveWindow() : nil
        }
        try key(45, [.maskCommand, .maskAlternate], name: "Option-Command-N")
        _ = try awaitState("New Window did not activate an empty document") {
            guard let front = element(appElement, "AXFocusedWindow"), active(front),
                  buttons(front).contains("Open Archive…") else { return nil as AXUIElement? }
            return front
        }
        try key(Key.o, .maskCommand, name: "Command-O")
        _ = try awaitState("No Open panel in the second window") { sheet(withButton: ["Open"]) }
        pause(0.5)
        _ = try goTo(source.path, name: "Survey.zip", then: "go to the file")
        try key(Key.returnKey, name: "Return (Open)")
        _ = try awaitState("The second document did not open Survey.zip") {
            archiveHasKeyboard() && sheets().isEmpty && windowTitle() == source.lastPathComponent
                && (selected + [photo]).allSatisfy(shown) ? true : nil
        }
    } else {
        try start(source, showing: selected + [photo])
    }
    try sizeWorkflowDocument()
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("No document") }
    let history = preferences.appendingPathComponent("activity.jsonl")
    let stopping = auditTool == "--workspace-progress-stop"
    try step(closing ? "N07 close Survey during extraction and inspect the retained files from Delivery" :
             stopping ? "E06–E07 stop during the last member and verify the retained output" :
             changeDocument ? "E03 follow Survey in Activity while reading Delivery" :
             "E01–E03 continue in the background, change the selection and close Activity") {
        try clickArchiveRow(selected[0])
        try key(Key.down, .maskShift, name: "Shift-Down")
        try key(Key.down, .maskShift, name: "Shift-Down")
        try require(selectedArchiveLabels() == selected, "Unexpected extraction selection")
        try key(Key.r, [.maskCommand, .maskShift], name: "Shift-Command-R")
        let short = try openProjectsPlan(in: projects)
        try pressFormButton("Show All…", on: short)
        let plan = try awaitState("Missing the reviewed extraction") { sheet(withButton: ["Extract"]) }
        guard let paths = formText(plan).first(where: { $0.hasPrefix("Destination\n") }),
              paths.contains("/Projects/Survey-extracted\n"),
              selected.allSatisfy({ paths.contains("Create · " + $0) }),
              !paths.contains(photo) else { throw Failure("Unexpected paths after review") }
        if !stopping && !closing { capture("E01-review") }
        let began = Date()
        func record(_ phase: String) {
            keyLog.append(String(format: "%@ %.2fs", phase, Date().timeIntervalSince(began)))
        }
        try pressFormButton("Extract", on: plan)
        record("Extract")
        let progress = try awaitState("Missing the extraction progress", interval: 0.02) {
            guard let form = sheets().first else { return nil as AXUIElement? }
            let values = formText(form)
            guard values.contains("Continue in Background") else { return nil }
            if changeDocument { return form }
            guard let rate = values.first(where: { $0.contains("/s") }),
                  values.contains(where: { $0.contains("of 3 entries") }),
                  values.contains(where: { selected.contains($0) }) else { return nil }
            keyLog.append(rate)
            return form
        }
        if stopping || closing {
            if closing { try pressFormButton("Continue in Background", on: progress) }
            let folder = projects.appendingPathComponent("Survey-extracted")
            let partial = folder.appendingPathComponent("03.raw")
            func size() -> UInt64? {
                let info = try? manager.attributesOfItem(atPath: partial.path)
                return (info?[.size] as? NSNumber)?.uint64Value
            }
            _ = try awaitState("The last member never started", timeout: 50, interval: 0.02) {
                guard let count = size(), count > 0 && count < 1_073_741_824 else { return nil as Bool? }
                return true
            }
            if let survivor {
                guard archiveHasKeyboard(), sheets().isEmpty, let close = element(win, "AXCloseButton") else {
                    throw Failure("Survey did not resume")
                }
                capture("N07", frame: area)
                try require((size() ?? UInt64.max) < 1_073_741_824, "The last member already finished")
                keyLog.append("AXPress (close Survey during the third file)")
                try require(AXUIElementPerformAction(close, "AXPress" as CFString) == .success,
                            "The second document refused Close")
                _ = try awaitState("Closing Survey did not return to Delivery", timeout: 30) {
                    active(survivor) && !children(appElement, "AXWindows").contains { CFEqual($0, win) }
                        && selectedArchiveLabels() == [foregroundName] ? true : nil
                }
            } else {
                capture("E06", frame: area)
                try key(47, .maskCommand, name: "Command-Period")
                let report = try awaitState("Missing the canceled extraction") {
                    guard let sheet = sheets().first else { return nil as AXUIElement? }
                    let labels = formText(sheet)
                    if labels.contains(where: { $0.contains("Extraction canceled") }) { return sheet }
                    return nil
                }
                let message = formText(report).joined(separator: " ")
                capture("E07", frame: area)
                guard let count = size(), count > 0 && count < 1_073_741_824,
                      message.contains("2 of 3 planned entries completed"), message.contains("03.raw"),
                      message.contains("\(count) bytes written to this file") else {
                    throw Failure("The report did not match the retained file")
                }
                keyLog.append("Verified retained bytes \(count)")
                try pressFormButton("Done", on: report)
                _ = try awaitState("Closing the report did not restore the selection") {
                    archiveHasKeyboard() && selectedArchiveLabels() == selected ? true : nil
                }
            }
        } else {
            if !changeDocument { capture("E01", frame: area) }
            guard let detach = descendants(progress).first(where: {
                text($0, "AXRole") == "AXButton" && label($0) == "Continue in Background"
            }) else { throw Failure("Could not find Continue in Background") }
            keyLog.append("AXPress (Continue in Background)")
            try require(AXUIElementPerformAction(detach, "AXPress" as CFString) == .success, "Could not detach")
            _ = try awaitState("The document did not resume") { sheets().isEmpty && archiveHasKeyboard() ? true : nil }
            if changeDocument {
                record("Resumed")
                guard let item = menuItems(of: menuBarItem("File")).first(where: {
                    text($0, "AXTitle") == "Open by Path…"
                }) else { throw Failure("Expected Open by Path") }
                keyLog.append("AXPress (Open by Path)")
                try require(AXUIElementPerformAction(item, "AXPress" as CFString) == .success, "Could not open by path")
                _ = try awaitState("The document did not own Open by Path") {
                    sheet(withButton: ["Open"]) != nil && foreground() && focusIsTextField() ? true : nil
                }
                try paste(delivery.path, name: delivery.lastPathComponent)
                _ = try awaitState("The path did not reach Open by Path") {
                    focused().flatMap { text($0, "AXValue") } == delivery.path ? true : nil
                }
                record("Ready")
                try key(Key.returnKey, name: "Return (Open)")
                record("Requested")
                _ = try awaitState("Delivery did not replace Survey in the active window") {
                    text(win, "AXTitle") == delivery.lastPathComponent && active(win) && sheets().isEmpty ? true : nil
                }
                record("Opened")
                try key(Key.down, name: "Down to Field notes.zip")
                _ = try awaitState("Failed to select the unrelated member") {
                    focused().flatMap(label) == foregroundName ? true : nil
                }
                capture("E03-delivery", frame: area)
                record("Selected")
            } else {
                try key(Key.down, name: "Down to Blue hour.png")
                capture("E02", frame: area)
                try require(focused().flatMap(label) == photo, "The selection did not move to Blue hour.png")
            }
            try key(Key.zero, [.maskAlternate, .maskCommand], name: "Option-Command-0")
            let log = try awaitState("Activity omitted the running extraction") {
                children(appElement, "AXWindows").first { text($0, "AXIdentifier") == "ArcForgeActivity" }
            }
            try key(Key.down, name: "Down to the running extraction")
            record("Activity")

            let status = try awaitState("Activity omitted the running job", timeout: 4, interval: 0.02) {
                guard let table = focused(), text(table, "AXRole") == "AXTable",
                      let row = children(table, "AXSelectedRows").first else { return nil as String? }
                let values = formText(row)
                guard values.contains(source.lastPathComponent) else { return nil }
                return values.first { line in line.contains("Extracting") && line.contains("/s") &&
                    selected.contains { line.contains($0) } }
            }
            capture(changeDocument ? "E03-switched" : "E03", frame: bounds(log))
            keyLog.append(status)
            if manager.fileExists(atPath: history.path) {
                try require(try Data(contentsOf: history).isEmpty, "The extraction already finished before closing Activity")
            }
            try key(Key.w, .maskCommand, name: "Command-W in Activity")
            _ = try awaitState("Closing Activity did not restore the selection") {
                archiveHasKeyboard() && selectedArchiveLabels() == [foregroundName] ? true : nil
            }
        }
        _ = try awaitState("The extraction was never logged", timeout: 100) {
            guard let bytes = try? Data(contentsOf: history), !bytes.isEmpty else { return nil as Bool? }
            return true
        }
        let after = try python("""
        import hashlib, json, pathlib, sys, zipfile
        jobs = [json.loads(line) for line in pathlib.Path(sys.argv[3]).read_text().splitlines()]
        assert len(jobs) == 1 and jobs[0]["kind"] == "extract" and jobs[0]["outcome"] == sys.argv[4], len(jobs)
        assert bytes.fromhex(jobs[0]["source"]["value"]).decode() == sys.argv[1]
        root = pathlib.Path(sys.argv[2])
        folder = root / "Survey-extracted"
        assert not folder.is_symlink() and [p for p in root.iterdir() if p.name != ".DS_Store"] == [folder]
        assert all(not p.is_symlink() for p in folder.iterdir())
        names = ["01.raw", "02.raw", "03.raw"]
        assert sorted(p.name for p in folder.iterdir() if p.name != ".DS_Store") == names
        with zipfile.ZipFile(sys.argv[1]) as archive:
            for name in names:
                with archive.open(name) as a, (folder/name).open("rb") as b:
                    count = 0
                    while chunk := b.read(1048576):
                        assert a.read(len(chunk)) == chunk
                        count += len(chunk)
                    if sys.argv[4] == "canceled" and name == "03.raw":
                        assert 0 < count < 1073741824
                    else:
                        assert count == 1073741824 and not a.read(1)
        with open(sys.argv[1], "rb") as file:
            digest = hashlib.sha256()
            for block in iter(lambda: file.read(1048576), b""):
                digest.update(block)
            print(digest.hexdigest())
        """, [source.path, projects.path, history.path, stopping || closing ? "canceled" : "completed"])
        if let survivor {
            let item = projects.appendingPathComponent("Survey-extracted/03.raw")
            let info = try manager.attributesOfItem(atPath: item.path)
            guard let count = (info[.size] as? NSNumber)?.uint64Value else { throw Failure("No partial file") }
            try key(Key.zero, [.maskAlternate, .maskCommand], name: "Option-Command-0")
            let log = try awaitState("Missing Activity after Close") {
                children(appElement, "AXWindows").first { text($0, "AXIdentifier") == "ArcForgeActivity" }
            }
            _ = try awaitState("The other window did not load the stopped Survey extraction", timeout: 15) {
                guard let table = focused(), text(table, "AXRole") == "AXTable",
                      let row = children(table, "AXRows").first, formText(row).contains("Survey.zip")
                else { return nil as Bool? }
                return true
            }
            if let table = focused(), children(table, "AXSelectedRows").isEmpty {
                try key(Key.down, name: "Down to the stopped extraction")
            }
            _ = try awaitState("The stopped Survey extraction has no report") {
                formText(log).contains { $0.contains("2 of 3 planned entries completed") } ? true : nil
            }
            NSPasteboard.general.clearContents()
            try pressFormButton("Copy", on: log)
            let message = try awaitState("Missing the retained output report") {
                NSPasteboard.general.string(forType: .string)
            }
            capture("N07-activity", frame: bounds(log))
            try require(message.contains("Survey.zip") && message.contains("2 of 3 planned entries completed")
                && message.contains("\(count) bytes written to this file") && selected.allSatisfy { message.contains($0) },
                "The copied report did not match all three retained files")
            try key(Key.w, .maskCommand, name: "Command-W in Activity")
            _ = try awaitState("Closing Activity did not restore Delivery") { active(survivor) ? true : nil }
            report["retained_prefix"] = count
        }
        if let deliveryBytes {
            try require(try Data(contentsOf: delivery) == deliveryBytes && active(survivor ?? win) &&
                        windowTitle() == delivery.lastPathComponent && archiveHasKeyboard(),
                        "The background operation changed the other document")
            if !closing { capture("E03-returned", frame: area) }
        }
        try require(digest == after && selectedArchiveLabels() == (stopping ? selected : [foregroundName]), "The source or selection changed")
        return ["selected": selectedArchiveLabels(), "verified": selected, "stopped": stopping || closing]
    }
    report["untouched"] = true
}


// D14. The optional Surveys.7z fixture contains nine years with
// 40,000 files each. The same archive must remain usable after Stop.
func checkWorkspacePlan() throws {
    let source = output.appendingPathComponent("Surveys.7z")
    let projects = output.appendingPathComponent("Projects", isDirectory: true)
    let files = FileManager.default
    let original = try Data(contentsOf: source)
    try files.createDirectory(at: projects, withIntermediateDirectories: false)
    try files.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"dark"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "dark"
    report["fixture"] = source.lastPathComponent
    try start(source, showing: ["2018","2026"])
    try sizeWorkflowDocument()
    guard let win = archiveWindow() else { throw Failure("No Surveys document") }
    try step("D14 cancel after measuring paths in a large plan") {
        try key(Key.r, .maskCommand, name: "Command-R")
        let short = try openProjectsPlan(in: projects)
        guard let show = descendants(short).first(where: {
            text($0, "AXRole") == "AXButton" && label($0) == "Show All…"
        }) else { throw Failure("Missing Show All") }
        keyLog.append("AXPress (Show All…)")
        try require(AXUIElementPerformAction(show, "AXPress" as CFString) == .success, "Could not review the plan")
        let (progress, count) = try awaitState("Missing the measured path count", interval: 0.03) { () -> (AXUIElement, Int)? in
            guard let form = sheets().first else { return nil }
            let values = formText(form)
            let observed = values.filter { $0.hasSuffix(" checked") || ["Checking the destination…", "Cancel Extraction", "Review Extraction Paths"].contains($0) }
            if !observed.isEmpty && keyLog.last != observed.joined(separator: " / ") {
                keyLog.append(observed.joined(separator: " / "))
            }
            guard values.contains("Cancel Extraction"), values.contains("Checking the destination…"),
                  values.contains("Nothing is written while the folder is checked."),
                  !values.contains(where: { $0.contains("%") }),
                  let label = values.first(where: { $0.hasSuffix(" entries checked") }),
                  let count = Int(label.prefix(while: { $0 != " " }).filter(\.isNumber)),
                  count > 0 && count <= 360_049 else { return nil }
            return (form, count)
        }
        capture("D14")
        try pressFormButton("Cancel Extraction", on: progress)
        let draft = try awaitState("Cancel did not return to the draft") { sheet(withButton: ["More Options"]) }
        try pressFormButton("Cancel", on: draft)
        _ = try awaitState("Cancel did not return to Surveys.7z") {
            sheets().isEmpty && active(win) && shown("2018") && shown("2026") ? true : nil
        }
        try clickArchiveRow("2018")
        try key(Key.right, name: "Expand the first year")
        _ = try awaitState("Could not browse the archive again") { shown("Sample 00000.txt") ? true : nil }
        try require(sheets().isEmpty && active(win), "A stale review took over the document")
        try require(try files.contentsOfDirectory(atPath: projects.path).isEmpty, "A canceled plan wrote to Projects")
        capture("D14-browsing")
        return ["checked": count, "canceled":true, "empty":true, "browsing":true]
    }
    try require(try Data(contentsOf: source) == original, "The original archive changed")
    report["untouched"] = true
}

// D10. One disposable archive and a separate, initially empty destination.
// Compare the final directory and bytes independently of ArcForge.
// Both the expanded draft and the new review can have Continue.
func outputReview() -> AXUIElement? {
    guard let form = sheet(withButton: ["Continue…"]), buttons(form).contains("Back"),
          formText(form).contains("Review Extraction Paths") else { return nil }
    return form
}

func checkWorkspaceProtection() throws {
    let files = FileManager.default
    let projects = fixtures.deletingLastPathComponent().appendingPathComponent("Projects", isDirectory: true)
    let source = projects.appendingPathComponent("Transfer.zip")
    try files.createDirectory(at: projects, withIntermediateDirectories: false)
    try files.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    _ = try python("""
    import os, sys, zipfile
    from pathlib import Path
    p = Path(sys.argv[1])
    with zipfile.ZipFile(p, "x") as z:
        z.writestr("Transfer.zip", b"from member")
        z.writestr("Alias.zip", b"leave out")
    os.link(p, p.with_name("Alias.zip"))
    """, [source.path])
    let original = try Data(contentsOf: source)
    report["input"] = "Quartz keyboard and pointer events and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    try start(source, showing: ["Transfer.zip", "Alias.zip"])
    try sizeWorkflowDocument()
    func direct() throws -> AXUIElement {
        try key(Key.r, .maskCommand, name: "Command-R")
        let form = try openProjectsPlan(in: projects)
        let placement = try extractionPopup("Placement", on: form)
        if text(placement, "AXValue") != "Directly in “Projects”" {
            try chooseExtractionOption("Directly in “Projects”", from: placement)
        }
        try pressFormButton("More Options", on: form)
        return try awaitState("Missing the expanded sheet") { sheet(withButton: ["Fewer Options"]) }
    }
    let expanded = try direct()
    try step("D23 inspect the two policy menus and dismiss the file menu") {
        let folders = try extractionPopup("If a folder exists", on: expanded)
        let folderItems = try extractionChoices(folders)
        let folderNames = folderItems.compactMap(label)
        try require(folderNames == ["Merge", "Ask", "Keep both", "Skip"], "Unexpected folder choices: \(folderNames)")
        try key(Key.escape, name: "Escape (folder choices)")
        let control = try extractionPopup("If a file exists", on: expanded)
        try require(text(control, "AXValue") == "Ask", "The first file rule must be Ask")
        let items = try extractionChoices(control)
        let names = items.compactMap(label)
        try require(names == ["Ask", "Replace", "Replace if newer", "Keep both", "Skip"],
                    "Missing the file rule menu: \(names)")
        // The menu can expose its rows before it starts tracking the mouse.
        // Move through Replace on the way down and observe each highlight.
        for title in ["Replace", "Replace if newer"] {
            guard let item = items.first(where: { label($0) == title }) else {
                throw Failure("Missing the \(title) item")
            }
            var offset: CGFloat = -1
            _ = try awaitState("The pointer did not highlight \(title)", timeout: 3) { () -> Bool? in
                guard let rect = bounds(item), display.contains(rect), rect.width > 4,
                      let move = CGEvent(mouseEventSource: eventSource, mouseType: .mouseMoved,
                                         mouseCursorPosition: CGPoint(x: rect.midX + offset, y: rect.midY),
                                         mouseButton: .left) else { return nil }
                move.post(tap: .cghidEventTap)
                offset.negate()
                pause(0.1)
                return ["true", "1"].contains(text(item, "AXSelected") ?? "") ? true : nil
            }
        }
        let hovered = items.filter { ["true", "1"].contains(text($0, "AXSelected") ?? "") }
        try require(hovered.count == 1 && hovered.first.flatMap(label) == "Replace if newer",
                    "The pointer left Replace if newer")
        capture("D23")
        let selected = marks(items).filter { !$0.value.isEmpty }
        try require(selected.count == 1 && selected["Ask"] != nil, "Hover changed Ask: \(selected)")
        try key(Key.escape, name: "Escape (file choices)")
        _ = try awaitState("Escape changed the rule or closed the sheet") {
            sheet(withButton: ["Fewer Options"]) != nil && text(control, "AXValue") == "Ask"
                && !descendants(control).contains(where: { text($0, "AXRole") == "AXMenuItem" }) ? true : nil
        }
        try chooseExtractionOption("Replace", from: control)
        return ["files":names, "folders":folderNames, "canceled":"Ask", "chosen":"Replace"]
    }
    try step("D21 protect the open archive and a second link to it") {
        try pressFormButton("Show All…", on: expanded)
        let panel = try showExtractionPaths(["Decide · Transfer.zip", "Decide · Alias.zip"], button: "Review Conflicts…", scene: "D21-paths")
        try pressFormButton("Review Conflicts…", on: panel)
        let form = try awaitState("Missing the archive conflicts") { sheet(withButton: ["Review Outputs…"]) }
        guard let table = descendants(form).first(where: { text($0, "AXRole") == "AXTable" }) else {
            throw Failure("No archive conflict table")
        }
        let rows = children(table, "AXRows")
        try require(rows.count == 2 && rows.allSatisfy { formText($0).contains("This archive") }, "Missing source protection")
        let bulk = Set(buttons(form))
        try require(bulk.isSuperset(of: ["Keep both","Skip"]) && bulk.isDisjoint(with: ["Replace","Replace if newer"]),
                    "A bulk replacement was offered for the source archive")
        capture("D21")
        try pickConflict("Transfer.zip", "Keep both", count: "1 of 2 chosen", protecting: true)
        try pickConflict("Alias.zip", "Skip", count: "2 of 2 chosen", protecting: true)
        try pressFormButton("Review Outputs…", on: form, transition: { outputReview() != nil })
        let ready = try showExtractionPaths(["Keep both · Transfer 2.zip", "Keep original · Transfer.zip", "Skip · Alias.zip"], button: "Continue…", scene: "D21-ready")
        try require(try Data(contentsOf: source) == original && Set(files.contentsOfDirectory(atPath: projects.path)) == ["Transfer.zip", "Alias.zip"],
                    "Review wrote to Projects")
        try pressFormButton("Continue…", on: ready)
        let metadata = try awaitState("Missing the metadata question") { sheet(withButton: ["Review Metadata…"]) }
        try pressFormButton("Extract", on: metadata)
        let done = try awaitState("Missing the report") { sheet(withButton: ["Done"]) }
        try pressFormButton("Done", on: done)
        _ = try python("""
        import sys, zipfile
        from pathlib import Path
        p = Path(sys.argv[1])
        a = p.with_name("Alias.zip")
        b = p.with_name("Transfer 2.zip")
        assert set(p.parent.iterdir()) == {p,a,b}
        assert a.samefile(p) and not b.samefile(p) and not any(q.is_symlink() for q in (p,a,b))
        with zipfile.ZipFile(p) as z:
            assert b.read_bytes() == z.read("Transfer.zip")
        """, [source.path])
        return ["kept":"Transfer 2.zip", "skipped":"Alias.zip", "same_file":true, "replace_blocked":true]
    }
    try step("D23 a fresh extraction starts with Ask") {
        let form = try direct()
        let control = try extractionPopup("If a file exists", on: form)
        try require(text(control, "AXValue") == "Ask", "Replace leaked into the next extraction")
        try pressFormButton("Cancel", on: form)
        return ["policy":"Ask"]
    }
    try require(try Data(contentsOf: source) == original, "The original archive changed")
    report["untouched"] = true
}

// D25, D26 and D12. Compare both proposed layouts with the physical
// ZIP index. Nothing in this replay may start writing an extraction.
func checkWorkspacePresets() throws {
    let files = FileManager.default
    let projects = fixtures.deletingLastPathComponent().appendingPathComponent("Projects", isDirectory: true)
    try files.createDirectory(at: projects, withIntermediateDirectories: false)
    let id = "0123456789abcdef0123456789abcdef"
    let value: [String: Any] = [
        "version": 1, "kind": "extract", "destination": ["place": "folder", "folder": projects.path],
        "existing_files": "keep_both", "after": ["version": 1, "reveal": true] as [String: Any]
    ]
    let options: [String: Any] = [
        "appearance": "light", "presets": [["id": id, "name": "Review Copies", "value": value] as [String: Any]],
        "default_presets": ["extract": id]
    ]
    let settings = String(decoding: try JSONSerialization.data(withJSONObject: options), as: UTF8.self)
    let source = try startFieldNotes(range: true, settingsOverride: settings)
    try sizeWorkflowDocument()
    let original = try Data(contentsOf: source)
    guard let win = archiveWindow(), let area = bounds(win),
          let toolbar = children(win).first(where: { text($0, "AXRole") == "AXToolbar" }) else { throw Failure("No toolbar") }
    func checkPaths(_ review: AXUIElement, all: Bool, folder: String = "") throws -> Int {
        guard let rows = formText(review).first(where: { $0.hasPrefix("Destination\n") }) else {
            throw Failure("No destination in the preset plan")
        }
        let count = try python("""
        import sys, zipfile, unicodedata
        from pathlib import PurePosixPath
        source, parent, scope, folder, rows = sys.argv[1:]
        whole = scope == "all"
        chosen = {"Illustrations/" + name for name in ["Alpine lake.png", "Blue hour.png", "First light.png"]}
        with zipfile.ZipFile(source) as archive:
            members = [(n, info) for n, info in enumerate(archive.infolist(), 1) if whole or info.filename in chosen]
        assert len(members) > 3 if whole else len(members) == 3
        target = parent + "/Field notes-extracted" if whole else str(PurePosixPath(parent) / folder)
        lines = unicodedata.normalize("NFC", rows).splitlines()
        assert lines[:3] == ["Destination", target, ""]
        explicit, parents, expected = set(), set(), []
        for n, info in members:
            path = PurePosixPath(unicodedata.normalize("NFC", info.filename))
            action = "Create folder" if info.is_dir() else "Create"
            expected.append(f"{action} · {path}  (entry {n})")
            explicit.add(path)
            parents.update(path.parents)
        expected += [f"Create folder · {p}" for p in parents - explicit if str(p) != "."]
        assert sorted(lines[3:]) == sorted(expected)
        print(len(members))
        """, [source.path, projects.path, all ? "all" : "selected", folder, rows])
        guard let count = Int(count) else { throw Failure("No verified member count") }
        try require(try files.contentsOfDirectory(atPath: projects.path).isEmpty, "Review wrote to Projects")
        return count
    }
    func reviewPaths() -> AXUIElement? {
        guard let form = sheet(withButton: ["Extract"]), buttons(form).contains("Back"),
              formText(form).contains("Review Extraction Paths") else { return nil }
        return form
    }
    report["input"] = "Quartz keyboard and pointer events and AppKit accessibility actions"
    let selected = ["Alpine lake.png", "Blue hour.png", "First light.png"]
    let preset = "Review Copies (Default)"
    func unchanged() throws {
        _ = try awaitState("The menu did not return to the original range") {
            active(win) && sheets().isEmpty && selectedArchiveLabels() == selected ? true : nil
        }
        try require(try files.contentsOfDirectory(atPath: projects.path).isEmpty, "A draft wrote to Projects")
        try require(try Data(contentsOf: source) == original, "The original archive changed")
    }
    func extractButton() -> CGRect? {
        guard let tool = descendants(toolbar).first(where: {
            label($0) == "Extract" && ["1","true"].contains(text($0, "AXEnabled") ?? "")
                && !["1","true"].contains(text($0, "AXExpanded") ?? "")
        }), let rect = bounds(tool), area.contains(rect) else { return nil }
        return rect
    }
    func openMenu() throws -> AXUIElement {
        try unchanged()
        guard let rect = extractButton() else { throw Failure("No enabled Extract arrow") }
        try clickArchive(CGPoint(x: rect.maxX - 6, y: rect.midY))
        let menu = try awaitState("No toolbar menu") { contextMenu(at: CGPoint(x: rect.midX, y: rect.maxY)) }
        let enabled = children(menu).filter { ["1","true"].contains(text($0,"AXEnabled") ?? "") }.compactMap(label)
        try require([preset, "No Preset", "Edit Presets…", "Extract Selected…", "Other Folder…"].allSatisfy(enabled.contains),
                    "Missing extraction choices \(enabled)")
        return menu
    }
    func select(_ title: String) throws {
        let options = children(try openMenu())
        guard let item = options.first(where: { label($0) == title }) else { throw Failure("No \(title)") }
        _ = AXUIElementPerformAction(item, "AXPress" as CFString)
    }
    func dismissPlan(_ review: AXUIElement) throws {
        // Cancel on the plan returns to the editable sheet.
        try pressFormButton("Cancel", on: review)
        let draft = try awaitState("Cancel did not return to the selected scope") {
            guard let form = sheet(withButton: ["More Options"]), formText(form).contains("Selected (3)") else {
                return nil as AXUIElement?
            }
            return form
        }
        try pressFormButton("Cancel", on: draft)
        try unchanged()
    }
    func narrow(_ short: AXUIElement, named: Bool = false) throws {
        guard let scope = descendants(short).first(where: { text($0,"AXRole") == "AXPopUpButton" && label($0) == "Scope" })
        else { throw Failure("No scope in the compact sheet") }
        AXUIElementSetMessagingTimeout(scope, 1)
        _ = AXUIElementPerformAction(scope, "AXPress" as CFString)
        let item = try awaitState("Cannot choose only the selection") {
            descendants(scope).first { text($0, "AXRole") == "AXMenuItem" && label($0) == "Selected (3)" }
        }
        _ = AXUIElementPerformAction(item, "AXPress" as CFString)
        _ = try awaitState("The short form did not follow the selected scope") {
            formText(short).contains("Extract 3 Selected Items") ? true : nil
        }
        if named { return }
        let values = formText(short)
        try require(values.contains("Selected (3)") && values.contains(projects.path) && values.contains("Directly in “Projects”")
                    && values.contains(where: {
                        $0.contains("Review Copies") && $0.contains("Keep both") && $0.contains("Show results in Finder")
                            && !$0.contains("Ask reviews")
                    }), "Changing scope lost the destination or contradicted a preset policy")
    }
    func checkDefault(_ short: AXUIElement) throws {
        let values = formText(short)
        try require(values.contains("Extract Archive") && values.contains("All Entries (89)")
                    && values.contains(projects.path) && values.contains("In a New Folder")
                    && values.contains("Field notes-extracted") && values.contains(where: {
                        $0.contains("Review Copies") && $0.contains("Show results in Finder")
                    }), "Wrong preset destination or policy")
    }
    try step("D25 open the toolbar menu, dismiss it and bypass the default once") {
        guard let button = extractButton() else { throw Failure("Missing Extract") }
        let menu = try openMenu()
        capture("D25", frame: area)
        try key(Key.escape, name: "Escape (Extract)")
        _ = try awaitState("The extraction menu stayed open") {
            guard let edge = bounds(menu), edge.width > 0 else { return true }
            return contextMenu(at: edge.origin) == nil ? true : nil
        }
        _ = try awaitState("Escape did not restore the Extract button") {
            extractButton() == button && active(win) && sheets().isEmpty && selectedArchiveLabels() == selected ? true : nil
        }
        try select("No Preset")
        let chooser = try awaitState("Missing the system folder chooser") { sheet(withButton: ["Choose","Open"]) }
        try pressFormButton("Cancel", on: chooser)
        try unchanged()
        return ["default":preset, "bypassed":true]
    }
    try step("D26 use Review Copies for the entire archive and inspect the proposed paths") {
        try select(preset)
        let short = try awaitState("Missing the compact preset form") { sheet(withButton: ["More Options"]) }
        try checkDefault(short)
        capture("D26")
        try pressFormButton("Show All…", on: short, transition: { reviewPaths() != nil })
        let paths = try awaitState("Missing the archive plan") { reviewPaths() }
        let total = try checkPaths(paths, all: true)
        capture("D26-review")
        try pressFormButton("Back", on: paths)
        return ["whole":true, "members":total]
    }
    try step("D12 select only the three images in the short form") {
        let short = try awaitState("Missing the restored preset form") { sheet(withButton: ["More Options"]) }
        try narrow(short)
        capture("D12")
        try pressFormButton("Show All…", on: short, transition: { reviewPaths() != nil })
        let review = try awaitState("Missing the selection plan") { reviewPaths() }
        let count = try checkPaths(review, all: false)
        capture("D12-review")
        try dismissPlan(review)
        return ["selected":count, "policy":"Keep both", "reveal":true]
    }
    try step("D12 preserve a manually named folder while narrowing the scope") {
        try select(preset)
        let form = try awaitState("Missing the short form for the named folder") { sheet(withButton: ["More Options"]) }
        guard let field = descendants(form).first(where: {
            text($0, "AXRole") == "AXTextField" && label($0) == "Folder name"
        }), let rect = bounds(field) else { throw Failure("No folder name") }
        try clickArchive(CGPoint(x: rect.midX, y: rect.midY))
        _ = try awaitState("The folder field did not take focus") {
            focusIsTextField() && focused().flatMap(label) == "Folder name" ? true : nil
        }
        try replaceField("Pictures")
        _ = try awaitState("No edited folder name") { text(field, "AXValue") == "Pictures" ? true : nil }
        try narrow(form, named: true)
        try require(text(field, "AXValue") == "Pictures" && formText(form).contains("In a New Folder")
                    && ["1","true"].contains(text(field,"AXEnabled") ?? ""),
                    "Narrowing scope discarded the typed folder and changed placement")
        try pressFormButton("Show All…", on: form, transition: { reviewPaths() != nil })
        let review = try awaitState("No plan for Pictures") { reviewPaths() }
        let count = try checkPaths(review, all: false, folder: "Pictures")
        capture("D12-named")
        try dismissPlan(review)
        return ["selected":count,"folder":"Pictures"]
    }
    try step("D25 edit presets from the toolbar") {
        try select("Edit Presets…")
        _ = try awaitState("Edit Presets did not select Presets in Settings") {
            guard let window = settingsWindow(), active(window),
                  let pages = descendants(window).first(where: { text($0, "AXIdentifier") == "pages" }) else { return nil as Bool? }
            let state = settingsPages(pages)
            guard let row = state.selected, state.titles.indices.contains(row), state.titles[row] == "Presets",
                  text(window, "AXTitle") == "Presets" else { return nil }
            return true
        }
        try closeSettings(showing: "Alpine lake.png")
        try unchanged()
        return ["settings":true]
    }
    try step("D12 require a new destination when the saved folder goes offline") {
        try select(preset)
        let short = try awaitState("Missing the restored preset form") { sheet(withButton: ["More Options"]) }
        try checkDefault(short)
        let away = projects.deletingLastPathComponent().appendingPathComponent("Away")
        try files.moveItem(at: projects, to: away)
        try pressFormButton("Extract", on: short)
        let choose = "Choose Another Folder…"
        let alert = try awaitState("The missing folder did not require a new decision") {
            guard let form = sheet(withButton: [choose]), buttons(form).contains("Cancel"),
                  formText(form).contains("Cannot use this destination"),
                  formText(form).contains(where: { $0.contains(projects.path) }) else { return nil as AXUIElement? }
            return form
        }
        capture("D12-offline")
        try pressFormButton(choose, on: alert) { sheet(withButton: ["Choose", "Open"]) != nil }
        try key(Key.escape, name: "Escape (folder chooser)")
        let draft = try awaitState("Cancel did not return to the preset") { sheet(withButton: ["More Options"]) }
        try checkDefault(draft)
        // Direct placement discloses the saved collision policy.
        try narrow(draft)
        try pressFormButton("Cancel", on: draft)
        try require(!files.fileExists(atPath: projects.path), "Recreated a missing folder")
        try files.moveItem(at: away, to: projects)
        try unchanged()
        return ["offline":true, "redirected":false]
    }
    report["untouched"] = true
}

func checkWorkspaceEmptyFolder() throws {
    let source = output.appendingPathComponent("Packages.zip")
    let projects = fixtures.deletingLastPathComponent().appendingPathComponent("Projects", isDirectory: true)
    let files = FileManager.default
    try files.createDirectory(at: projects, withIntermediateDirectories: false)
    try files.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    _ = try python("""
    import sys, zipfile
    with zipfile.ZipFile(sys.argv[1], "x") as z:
        z.writestr("Exports/", b"")
        z.writestr("Keep.txt", b"unchanged")
    """, [source.path])
    let original = try Data(contentsOf: source)
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    try start(source, showing: ["Exports", "Keep.txt"])
    try sizeWorkflowDocument()
    try step("D13 check only an empty folder") {
        try clickArchiveRow("Exports")
        _ = try awaitState("Could not select the empty folder") { isSelected("Exports") ? true : nil }
        try key(Key.r, [.maskCommand, .maskShift], name: "Shift-Command-R")
        let short = try openProjectsPlan(in: projects)
        try require(formText(short).contains("Extract 1 Selected Item"), "The empty selection was lost")
        try pressFormButton("More Options", on: short)
        let expanded = try awaitState("Missing the expanded extraction sheet") { sheet(withButton: ["Fewer Options"]) }
        guard let check = descendants(expanded).first(where: {
            text($0, "AXRole") == "AXCheckBox" && label($0) == "Leave out empty folders"
        }), text(check, "AXValue") == "0" else { throw Failure("Expected an unchecked empty folder option") }
        try require(AXUIElementPerformAction(check, "AXPress" as CFString) == .success, "Cannot leave out empty folders")
        _ = try awaitState("No change after skipping empty folders") { text(check, "AXValue") == "1" ? true : nil }
        func enabled(_ name: String, on form: AXUIElement, _ value: Bool) -> Bool {
            let expected = value ? ["1", "true"] : ["0", "false"]
            return descendants(form).contains { text($0, "AXRole") == "AXButton" && label($0) == name
                && expected.contains(text($0, "AXEnabled") ?? "") }
        }
        func checkDisabled(_ form: AXUIElement, _ action: String) throws {
            _ = try awaitState("The layout leaves nothing to extract but the form still allows it") {
                formText(form).contains(where: { $0.contains("Nothing to extract") && $0.contains("Leave out empty folders") })
                    && enabled(action, on: form, false) && enabled("Show All…", on: form, false) ? true : nil
            }
        }
        try checkDisabled(expanded, "Continue…")
        capture("D13-expanded")
        try pressFormButton("Fewer Options", on: expanded)
        let compact = try awaitState("Missing the short form") { sheet(withButton: ["More Options"]) }
        try checkDisabled(compact, "Extract")
        try require(formText(compact).contains("Extract 1 Selected Item"), "The empty selection was lost")
        capture("D13")
        try pressFormButton("More Options", on: compact)
        let restored = try awaitState("Missing the restored sheet") { sheet(withButton: ["Fewer Options"]) }
        guard let skip = descendants(restored).first(where: {
            text($0, "AXRole") == "AXCheckBox" && label($0) == "Leave out empty folders" && text($0, "AXValue") == "1"
        }) else { throw Failure("Lost the selected empty folder policy") }
        try require(try files.contentsOfDirectory(atPath: projects.path).isEmpty, "A draft wrote to Projects")
        try require(AXUIElementPerformAction(skip, "AXPress" as CFString) == .success, "Cannot include empty folders")
        _ = try awaitState("The empty folder cannot be restored") {
            text(skip, "AXValue") == "0" && enabled("Show All…", on: restored, true) && enabled("Continue…", on: restored, true) ? true : nil
        }
        try pressFormButton("Show All…", on: restored, transition: { outputReview() != nil })
        let panel = try showExtractionPaths(["Create folder · Exports  (entry 1)"], button: "Continue…", scene: "D13-review")
        try require(try files.contentsOfDirectory(atPath: projects.path).isEmpty, "Review wrote to Projects")
        try pressFormButton("Continue…", on: panel)
        let question = try awaitState("No metadata choice") { sheet(withButton: ["Review Metadata…"]) }
        try pressFormButton("Extract", on: question)
        let done = try awaitState("Missing the folder result") { sheet(withButton: ["Done"]) }
        let lines = formText(done).joined(separator: "\n")
        try require(lines.contains("Extraction complete") && lines.contains("0 files · 1 directory · 0 B"),
                    "The report did not count the empty folder separately")
        capture("D13-result")
        try pressFormButton("Done", on: done)
        _ = try python("""
        from pathlib import Path
        import sys
        root = Path(sys.argv[1])
        target = root / "Exports"
        assert list(root.iterdir()) == [target] and target.is_dir() and not target.is_symlink() and not list(target.iterdir())
        """, [projects.path])
        return ["stopped":true, "blocked":true, "created":"Exports"]
    }
    try require(try Data(contentsOf: source) == original, "The original archive changed")
    report["untouched"] = true
}

func checkWorkspaceFlat() throws {
    let source = output.appendingPathComponent("Prints.zip")
    let projects = fixtures.deletingLastPathComponent().appendingPathComponent("Projects", isDirectory: true)
    let files = FileManager.default
    try files.createDirectory(at: projects, withIntermediateDirectories: false)
    try files.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    _ = try python("""
    import sys, zipfile
    with zipfile.ZipFile(sys.argv[1], "x") as z:
        z.writestr("North/View.png", b"north")
        z.writestr("South/View.png", b"south")
        z.writestr("What's new?.txt", b"update")
    """, [source.path])
    let original = try Data(contentsOf: source)
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    try start(source, showing: ["North", "South", "What's new?.txt"])
    try sizeWorkflowDocument()
    let option = "Leave out the archive’s folders"
    try step("D04 D05 D24 D28 D27 D10 check the draft, volume and both output paths") {
        try key(Key.r, .maskCommand, name: "Command-R")
        let short = try openProjectsPlan(in: projects)
        try pressFormButton("More Options", on: short)
        let expanded = try awaitState("Missing the expanded extraction sheet") { sheet(withButton: ["Fewer Options"]) }
        guard let check = descendants(expanded).first(where: {
            text($0, "AXRole") == "AXCheckBox" && label($0) == option
        }), text(check, "AXValue") == "0" else { throw Failure("Expected an unchecked folder option") }
        keyLog.append("AXPress (\(option))")
        try require(AXUIElementPerformAction(check, "AXPress" as CFString) == .success, "Cannot flatten the layout")
        _ = try awaitState("Missing duplicate name policy") {
            text(check, "AXValue") == "1" && formText(expanded).contains("If names repeat") ? true : nil
        }
        guard let field = descendants(expanded).first(where: {
            text($0, "AXRole") == "AXTextField" && label($0) == "Folder name"
        }).flatMap(bounds) else { throw Failure("Missing the new folder name") }
        try clickArchive(CGPoint(x: field.midX, y: field.midY))
        _ = try awaitState("The folder field did not take focus") {
            focusIsTextField() && focused().flatMap(label) == "Folder name" ? true : nil
        }
        func enabled(_ name: String, on form: AXUIElement, _ value: Bool) -> Bool {
            let expected = value ? ["1", "true"] : ["0", "false"]
            return descendants(form).contains { text($0, "AXRole") == "AXButton" && label($0) == name
                && expected.contains(text($0, "AXEnabled") ?? "") }
        }
        try replaceField("Print/Final")
        _ = try awaitState("An invalid folder component enabled submission or lost focus") {
            textFromFocus() == "Print/Final" && formText(expanded).contains(where: { $0.contains("Enter one folder name") })
                && enabled("Continue…", on: expanded, false) && enabled("Show All…", on: expanded, false) ? true : nil
        }
        capture("D05")
        try replaceField("Prints")
        _ = try awaitState("Correcting the folder did not enable the draft") {
            enabled("Continue…", on: expanded, true) && enabled("Show All…", on: expanded, true) ? true : nil
        }
        try require(AXUIElementPerformAction(check, "AXPress" as CFString) == .success, "Cannot return to folders")
        _ = try awaitState("The repetition rule or the folder name leaked into the wrong placement") {
            let values = formText(expanded)
            return values.contains("Prints") && !values.contains("If names repeat") && text(check, "AXValue") == "0" ? true : nil
        }
        capture("D04")
        try require(AXUIElementPerformAction(check, "AXPress" as CFString) == .success, "Cannot flatten again")
        _ = try awaitState("The draft lost the choice for repeated names") {
            let values = formText(expanded)
            return values.contains("Prints") && values.contains("If names repeat")
                && values.contains("Keep both") && text(check, "AXValue") == "1" ? true : nil
        }
        capture("D24")
        try pressFormButton("Continue…", on: expanded)
        let question = try awaitState("Missing the metadata question") { sheet(withButton: ["Review Metadata…"]) }
        try require(buttons(question).contains("Extract") && buttons(question).contains("Cancel"),
                    "Missing extraction choices")
        capture("D28")
        try pressFormButton("Cancel", on: question)
        let back = try awaitState("Cancel did not restore the folder and repetition rule") {
            guard let form = sheet(withButton: ["Fewer Options"]), formText(form).contains("Prints"),
                  formText(form).contains("If names repeat"), formText(form).contains("Keep both") else { return nil as AXUIElement? }
            return form
        }
        guard let limits = descendants(back).first(where: {
            text($0, "AXRole") == "AXCheckBox" && ["Limits", "Show Extraction Limits"].contains(label($0) ?? "")
        }) else { throw Failure("No output limits") }
        try require(AXUIElementPerformAction(limits, "AXPress" as CFString) == .success, "Cannot review limits")
        _ = try awaitState("The disclosure did not open") { text(limits, "AXValue") == "1" ? true : nil }
        let displayed = try awaitState("No measured volume space, reserve or recorded input size") {
            let values = formText(back).joined(separator: "\n")
            return ["Free space: ", "Reserve: ", "Recorded size: 16 B", "Path depth: 64", "Path bytes: 4096",
                    "No limit"].allSatisfy(values.contains) ? values : nil
        }
        let measured = try python(#"""
        import os, re, sys
        def size(value):
            if value < 1024:
                return f"{value} B"
            if value < 1024**2:
                return f"{value / 1024:.1f} KiB"
            if value < 1024**3:
                return f"{value / 1024**2:.1f} MiB"
            return f"{value / 1024**3:.2f} GiB"
        stat = os.statvfs(sys.argv[1])
        reserve = min(256 * 1024**2, stat.f_blocks * stat.f_frsize // 20)
        space = re.search(r"Free space: (\d+(?:\.\d+)?) (B|KiB|MiB|GiB)\s+Reserve: (\d+(?:\.\d+)? \w+)", sys.argv[2])
        assert space and space[3] == size(reserve)
        unit = 1024**["B", "KiB", "MiB", "GiB"].index(space[2])
        # Allow rounding and concurrent writes by the guest between the samples.
        assert abs(float(space[1]) * unit - stat.f_bavail * stat.f_frsize) < 128 * 1024**2
        print("matched")
        """#, [projects.path, displayed])
        try require(measured == "matched", "The limit values do not match the destination volume")
        capture("D27")
        try require(AXUIElementPerformAction(limits, "AXPress" as CFString) == .success, "Cannot close limits")
        _ = try awaitState("Closing Limits changed the draft") {
            text(limits, "AXValue") == "0" && formText(back).contains("Prints") && formText(back).contains("If names repeat") ? true : nil
        }
        try require(try files.contentsOfDirectory(atPath: projects.path).isEmpty, "A draft wrote to Projects")
        try pressFormButton("Show All…", on: back, transition: { outputReview() != nil })
        let panel = try awaitState("Missing the flattened paths") { outputReview() }
        let expected = ["Create · View.png  (entry 1)\n    From archive · North/View.png",
                        "Create · View (1).png  (entry 2)\n    From archive · South/View.png",
                        "Create · What's new?.txt  (entry 3)"]
        guard let rows = formText(panel).first(where: { $0.hasPrefix("Destination\n") }),
              rows.contains("/Projects/Prints\n"), expected.allSatisfy(rows.contains) else {
            throw Failure("Wrong name or physical entry in the output review")
        }
        try require(try files.contentsOfDirectory(atPath: projects.path).isEmpty, "Review wrote to Projects")
        capture("D10")
        try pressFormButton("Continue…", on: panel)
        let metadata = try awaitState("Missing the metadata choice") { sheet(withButton: ["Review Metadata…"]) }
        try require(try files.contentsOfDirectory(atPath: projects.path).isEmpty, "Metadata choice wrote to Projects")
        try pressFormButton("Extract", on: metadata)
        let done = try awaitState("Missing the finished report") { sheet(withButton: ["Done"]) }
        try require(formText(done).contains("Extraction complete"), "Extraction was incomplete")
        try pressFormButton("Done", on: done)
        _ = try python("""
        from pathlib import Path
        import sys, zipfile
        root = Path(sys.argv[2])
        prints = root / "Prints"
        mapping = {"North/View.png":"View.png", "South/View.png":"View (1).png", "What's new?.txt":"What's new?.txt"}
        assert list(root.iterdir()) == [prints] and not prints.is_symlink()
        assert {p.name for p in prints.iterdir()} == set(mapping.values())
        with zipfile.ZipFile(sys.argv[1]) as z:
            for member, leaf in mapping.items():
                target = prints / leaf
                assert not target.is_symlink() and target.read_bytes() == z.read(member)
        """, [source.path, projects.path])
        return ["north":"View.png", "south":"View (1).png", "other":"What's new?.txt", "verified":true,
                "invalid_blocked":true, "restored":true, "limits":measured]
    }
    try require(try Data(contentsOf: source) == original, "The original archive changed")
    report["untouched"] = true
}

// D16–D18 and E13. Keep the two forks distinct from an unpaired file.
func checkWorkspaceMetadata() throws {
    let files = FileManager.default
    let root = fixtures.deletingLastPathComponent()
    let projects = root.appendingPathComponent("Metadata/Projects", isDirectory: true)
    let source = root.appendingPathComponent("Catalog.zip")
    try files.createDirectory(at: projects, withIntermediateDirectories: true)
    try files.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light","apple_double":"ask"}"#.utf8)
        .write(to: preferences.appendingPathComponent("settings.json"))
    _ = try python("""
    import struct, subprocess, sys, zipfile
    def fork(label):
        return struct.pack(">II16xHIII", 0x00051607, 0x00020000, 1, 2, 38, len(label)) + label
    with zipfile.ZipFile(sys.argv[1], "x") as archive:
        for i, leaf in enumerate(["Book.txt","Cover.txt","._Loose.txt"]):
            item = zipfile.ZipInfo(leaf)
            item.create_system = 3
            item.external_attr = (0o100000 | [0o4644,0o640,0o600][i]) << 16
            item.extra = struct.pack("<HHBI", 0x5455, 5, 1, 1784000000 + i)
            archive.writestr(item, fork(b"orphan") if i == 2 else b"Contents of "+leaf.encode())
            if i < 2:
                archive.writestr("._"+leaf, fork(leaf.encode()))
    subprocess.run(["/usr/bin/xattr", "-w", "com.apple.quarantine", "0081;65000000;ArcForgeTest;", sys.argv[1]], check=True)
    """, [source.path])
    let original = try Data(contentsOf: source)
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    try start(source, showing: ["Book.txt", "Cover.txt"])
    try sizeWorkflowDocument()
    func empty() throws {
        try require(try files.contentsOfDirectory(atPath: projects.path).isEmpty, "Output before approval")
        try require(try Data(contentsOf: source) == original, "The ZIP changed")
    }
    func options() throws -> AXUIElement {
        let short = try openProjectsPlan(in: projects)
        try pressFormButton("More Options", on: short)
        return try awaitState("Missing More Options") { sheet(withButton: ["Fewer Options"]) }
    }
    func ask(_ form: AXUIElement) throws -> AXUIElement {
        try pressFormButton("Continue…", on: form)
        let panel = try awaitState("Missing the metadata choice") { sheet(withButton: ["Review Metadata…"]) }
        try pressFormButton("Review Metadata…", on: panel)
        let question = try awaitState("Missing the AppleDouble question") { sheet(withButton: ["Apply to Files"]) }
        let choices = ["Apply to Files", "Keep as ._ Files", "Leave Out", "Cancel"]
        try require(choices.allSatisfy(buttons(question).contains)
                    && formText(question).contains(where: { $0.contains("2 files with macOS metadata.") }),
                    "Wrong companions or actions")
        try empty()
        return question
    }
    let warning = "Continue only if you trust these files."
    func option(keeping keep: Bool) throws -> AXUIElement {
        try awaitState("The download mark or its warning was wrong") {
            guard let form = sheet(withButton: ["Fewer Options"]),
                  let box = descendants(form).first(where: {
                      text($0, "AXRole") == "AXCheckBox" && label($0) == "Keep the download mark"
                  }), text(box, "AXValue") == (keep ? "1" : "0"),
                  formText(form).contains(where: { $0.contains(warning) }) == !keep else { return nil as AXUIElement? }
            return box
        }
    }
    func toggleMark(_ box: AXUIElement) throws {
        keyLog.append("AXPress (Keep the download mark)")
        try require(AXUIElementPerformAction(box, "AXPress" as CFString) == .success, "Cannot change the download mark")
    }
    try step("D17 review a one-time exception and keep the download mark") {
        try key(Key.r, .maskCommand, name: "Command-R")
        let form = try options()
        let box = try option(keeping: true)
        capture("D17")
        try toggleMark(box)
        _ = try option(keeping: false)
        capture("D17-warning")
        try pressFormButton("Fewer Options", on: form)
        let short = try awaitState("The compact form lost the warning") {
            guard let form = sheet(withButton: ["More Options"]),
                  formText(form).contains(where: { $0.contains(warning) }) else { return nil as AXUIElement? }
            return form
        }
        try empty()
        capture("D17-compact")
        try pressFormButton("More Options", on: short)
        try toggleMark(try option(keeping: false))
        _ = try option(keeping: true)
        try empty()
        return ["default_keep": true, "warned": true, "restored": true]
    }
    try step("D18 cancel the choice for two matched files") {
        let form = try awaitState("Missing the draft") { sheet(withButton: ["Fewer Options"]) }
        let question = try ask(form)
        capture("D18")
        try pressFormButton("Cancel", on: question)
        _ = try awaitState("The options did not return after Cancel") { sheet(withButton: ["Fewer Options"]) }
        try empty()
        return ["pairs": 2, "canceled": true]
    }
    func review(capturePaths: Bool) throws -> AXUIElement {
        let form = try awaitState("Missing the draft") { sheet(withButton: ["Fewer Options"]) }
        let question = try ask(form)
        try pressFormButton("Apply to Files", on: question)
        let panel = try awaitState("No metadata review") { sheet(withButton: ["Extract with Metadata"]) }
        try empty()
        let labels = formText(panel).joined(separator: "\n")
        if capturePaths { capture("D16") }
        try require(labels.contains("Book.txt") && labels.contains("Cover.txt") && labels.contains("._Loose.txt")
                    && labels.contains("0644") && labels.contains("4644")
                    && labels.contains("3 modification times") && labels.contains("3 permission settings"),
                    "Wrong times, permissions or paths")
        return panel
    }
    try step("D16 review times and permissions and cancel") {
        let panel = try review(capturePaths: true)
        try pressFormButton("Cancel", on: panel)
        _ = try awaitState("Missing options after metadata review") { sheet(withButton: ["Fewer Options"]) }
        try empty()
        return ["times": 3, "permissions": 3, "canceled": true]
    }
    try step("E13 check the files, times, modes and download mark") {
        let panel = try review(capturePaths: false)
        try pressFormButton("Extract with Metadata", on: panel)
        let done = try awaitState("Missing completion") { sheet(withButton: ["Done"]) }
        let labels = formText(done).joined(separator: "\n")
        capture("E13")
        try require(labels.contains("Download mark kept.") && labels.contains("3 modification times restored") && labels.contains("3 permission settings applied"),
                    "Missing counts")
        let board = NSPasteboard.general
        board.clearContents()
        try pressFormButton("Copy Destination", on: done)
        let path = try awaitState("No destination in clipboard") { board.string(forType: .string) }
        _ = try python("""
        import os, stat, subprocess, sys, zipfile
        from pathlib import Path
        root, target = Path(sys.argv[2]), Path(sys.argv[3])
        assert list(root.iterdir()) == [target] and target.is_dir() and not target.is_symlink()
        names = ["Book.txt","Cover.txt","._Loose.txt"]
        assert {p.name for p in target.iterdir()} == set(names)
        def xattr(p, key):
            return subprocess.check_output(["/usr/bin/xattr","-px",key,str(p)])
        mark = xattr(sys.argv[1], "com.apple.quarantine")
        assert mark and xattr(target,"com.apple.quarantine") == mark
        with zipfile.ZipFile(sys.argv[1]) as archive:
            for i, leaf in enumerate(names):
                child = target/leaf
                assert not child.is_symlink() and child.read_bytes() == archive.read(leaf)
                assert stat.S_IMODE(child.stat().st_mode) == [0o644,0o640,0o600][i]
                assert child.stat().st_mtime == 1784000000 + i
                assert xattr(child, "com.apple.quarantine") == mark
                if i < 2:
                    assert bytes.fromhex(xattr(child,"com.apple.ResourceFork").decode()) == leaf.encode()
        """, [source.path,projects.path,path])
        let report = try awaitState("Copy dismissed the report") { sheet(withButton: ["Done"]) }
        try pressFormButton("Done", on: report)
        _ = try awaitState("The report did not close") { sheets().isEmpty && archiveHasKeyboard() ? true : nil }
        try key(Key.zero, [.maskAlternate, .maskCommand], name: "Option-Command-0")
        let log = try awaitState("Missing the metadata result in Activity") {
            children(appElement, "AXWindows").first { text($0, "AXIdentifier") == "ArcForgeActivity" }
        }
        board.clearContents()
        try pressFormButton("Copy", on: log)
        _ = try awaitState("The saved report omitted the metadata result") {
            guard let copied = board.string(forType: .string),
                  ["Catalog.zip", "Download mark kept.", "3 modification times restored",
                   "3 permission settings applied"].allSatisfy(copied.contains) else { return nil as Bool? }
            return true
        }
        capture("E13-activity", frame: bounds(log))
        try key(Key.w, .maskCommand, name: "Command-W (close Activity)")
        _ = try awaitState("Closing Activity did not return to Catalog.zip") {
            archiveHasKeyboard() && shown("Book.txt") ? true : nil
        }
        return ["files":3, "forks":2, "marked":4, "destination_verified":true, "copied_report":true]
    }
    for (name, keep) in [("Keep as ._ Files", true), ("Leave Out", false)] {
        let parent = root.appendingPathComponent(keep ? "Keep/Projects" : "Skip/Projects", isDirectory: true)
        try files.createDirectory(at: parent, withIntermediateDirectories: true)
        try step("D18 choose " + name + " for a new extraction") {
            try key(Key.r, .maskCommand, name: "Command-R")
            let short = try openProjectsPlan(in: parent)
            try pressFormButton("Extract", on: short)
            let prompt = try awaitState("The last answer applied to another extraction") {
                sheet(withButton: ["Apply to Files"])
            }
            try require(try files.contentsOfDirectory(atPath: parent.path).isEmpty,
                        "The draft created an output before the question")
            try pressFormButton(name, on: prompt)
            let done = try awaitState("The AppleDouble choice did not finish") { sheet(withButton: ["Done"]) }
            _ = try python("""
            import subprocess, sys, zipfile
            from pathlib import Path
            parent = Path(sys.argv[2])
            folder = parent/"Catalog-extracted"
            keep = sys.argv[3] == "keep"
            assert list(parent.iterdir()) == [folder] and folder.is_dir() and not folder.is_symlink()
            expected = {"Book.txt", "Cover.txt", "._Loose.txt"}
            if keep:
                expected.update(["._Book.txt", "._Cover.txt"])
            assert {p.name for p in folder.iterdir()} == expected
            with zipfile.ZipFile(sys.argv[1]) as archive:
                for leaf in expected:
                    child = folder/leaf
                    assert not child.is_symlink() and child.read_bytes() == archive.read(leaf)
                    attrs = subprocess.check_output(["/usr/bin/xattr", str(child)]).splitlines()
                    assert b"com.apple.ResourceFork" not in attrs and b"com.apple.quarantine" in attrs
            """, [source.path, parent.path, keep ? "keep" : "skip"])
            try pressFormButton("Done", on: done)
            _ = try awaitState("The document did not return after Done") {
                sheets().isEmpty && archiveHasKeyboard() ? true : nil
            }
            return ["choice": name, "files": keep ? 5 : 3, "orphan": true]
        }
    }
    try require(try Data(contentsOf: source) == original, "The ZIP changed")
    report["untouched"] = true
}

// D22. REPLAY_SHARE is a mounted share named Projects, and its server refuses
// the ._ files in which macOS would keep the download mark. See
// check_macos_unmarked_share.sh.
func checkWorkspaceShare() throws {
    guard let mounted = environment["REPLAY_SHARE"] else { throw Failure("REPLAY_SHARE is missing") }
    let share = URL(fileURLWithPath: mounted, isDirectory: true)
    let source = fixtures.deletingLastPathComponent().appendingPathComponent("Postcards.zip")
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    _ = try python("""
    import errno, os, subprocess, sys, zipfile
    source, share = sys.argv[1:]
    assert os.path.ismount(share) and not os.listdir(share), "The share must be mounted and empty"
    with zipfile.ZipFile(source, "x") as archive:
        archive.writestr("Lake/Postcard.txt", "Alpine lake\\n")
        archive.writestr("Lake/Route.txt", "First light\\n")
    mark = ["/usr/bin/xattr", "-w", "com.apple.quarantine", "0081;65000000;ArcForgeTest;"]
    subprocess.run(mark + [source], check=True)
    probe = os.path.join(share, "probe.txt")
    open(probe, "w").close()
    refused = subprocess.run(mark + [probe], capture_output=True, text=True)
    os.unlink(probe)
    assert refused.returncode and os.strerror(errno.EPERM) in refused.stderr, refused.stderr
    """, [source.path, share.path])
    let original = try Data(contentsOf: source)
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    try start(source, showing: ["Lake"])
    try sizeWorkflowDocument()
    let warning = "cannot store the download mark"
    let board = NSPasteboard.general
    try step("D22 keep the files and name what the share cannot store") {
        try key(Key.r, .maskCommand, name: "Command-R")
        let plan = try openProjectsPlan(in: share)
        try pressFormButton("Extract", on: plan)
        let done = try awaitState("Missing completion", timeout: 30) { sheet(withButton: ["Done"]) }
        let labels = formText(done).joined(separator: "\n")
        capture("D22")
        try require(labels.contains(warning) && !labels.contains("Download mark kept."),
                    "The sheet did not say that the mark is missing: " + labels)
        board.clearContents()
        try pressFormButton("Copy Destination", on: done)
        let copied = try awaitState("No destination in clipboard") { board.string(forType: .string) }
        try require(URL(fileURLWithPath: copied).resolvingSymlinksInPath().path == share.resolvingSymlinksInPath().path,
                    "The files are not directly in Projects")
        _ = try python("""
        import os, subprocess, sys, zipfile
        from pathlib import Path
        source, share = map(Path, sys.argv[1:])
        assert os.path.ismount(share)
        with zipfile.ZipFile(source) as archive:
            expected = {name: archive.read(name) for name in archive.namelist()}
        written = {str(p.relative_to(share)): p.read_bytes() for p in share.rglob("*") if p.is_file()}
        assert written == expected, written.keys()
        for item in share.rglob("*"):
            assert not subprocess.check_output(["/usr/bin/xattr", str(item)]), item
        """, [source.path, share.path])
        let report = try awaitState("Copy dismissed the report") { sheet(withButton: ["Done"]) }
        try pressFormButton("Done", on: report)
        _ = try awaitState("The report did not close") { sheets().isEmpty && archiveHasKeyboard() ? true : nil }
        return ["files": 2, "marked": 0, "warned": true]
    }
    try step("D22 read the warning in Activity and show the files in Finder") {
        try key(Key.zero, [.maskAlternate, .maskCommand], name: "Option-Command-0")
        let log = try awaitState("Missing the extraction in Activity") {
            children(appElement, "AXWindows").first { text($0, "AXIdentifier") == "ArcForgeActivity" }
        }
        board.clearContents()
        try pressFormButton("Copy", on: log)
        _ = try awaitState("The saved report omitted the warning") {
            guard let copied = board.string(forType: .string), copied.contains("Postcards.zip"),
                  copied.contains(warning), !copied.contains("Download mark kept.") else { return nil as Bool? }
            return true
        }
        capture("D22-activity", frame: bounds(log))
        try pressFormButton("Show in Finder", on: log)
        let folder = share.appendingPathComponent("Lake", isDirectory: true)
        let outputs = ["Postcard.txt", "Route.txt"].map { folder.appendingPathComponent($0) }
        let (rect, observed) = try awaitState("Finder did not select the two extracted files", timeout: 20) {
            finderBatchSelection(folder, outputs: outputs)
        }
        capture("D22-finder", frame: rect)
        return ["finder_selected": observed]
    }
    try require(try Data(contentsOf: source) == original, "The ZIP changed")
    report["untouched"] = true
}

func checkWorkspaceExtraction(cancel: Bool) throws {
    let unavailable = ["--workspace-moved", "--workspace-denied"].contains(auditTool)
    let source = try startFieldNotes(range: true)
    let original = try Data(contentsOf: source)
    let folder = fixtures.appendingPathComponent("Projects", isDirectory: true)
    let a = "Illustrations/Alpine lake.png"
    let b = "Illustrations/Blue hour.png"
    let c = "Illustrations/First light.png"
    let kept = "Keep both · Illustrations/Alpine lake 2.png"
    let replaced = "Replace · \(b)"
    try step("D02–D03 choose Projects and inspect the short form") {
        try key(Key.r, [.maskCommand, .maskShift], name: "Shift-Command-R")
        _ = try awaitState("Missing the destination panel") { sheet(withButton: ["Choose", "Open"]) }
        pause(0.4)
        let navigation = try goTo(folder.path, name: "Projects", then: "open Projects")
        let picker = try awaitState("The folder panel did not navigate to Projects") {
            guard let panel = sheet(withButton: ["Choose", "Open"]), descendants(panel).contains(where: {
                text($0, "AXRole") == "AXPopUpButton" && [label($0), text($0, "AXValue")].contains("Projects")
            }) else { return nil as AXUIElement? }
            return panel
        }
        capture("D02")
        try pressFormButton(buttons(picker).contains("Choose") ? "Choose" : "Open", on: picker)
        let short = try awaitState("Missing the short extraction form") { sheet(withButton: ["More Options"]) }
        let values = formText(short)
        try require(values.contains("Extract 3 Selected Items") && values.contains("Directly in “Projects”")
                    && buttons(short).contains("Extract"), "Wrong extraction scope or placement")
        capture("D03")
        if !cancel && !unavailable { try checkExtractionFilter(short) }
        try pressFormButton("Show All…", on: short)
        return navigation
    }
    try step("D06–D08 resolve the two existing files and show the final names") {
        let all = try showExtractionPaths(["Decide · \(a)", "Decide · \(b)", "Create · \(c)"],
                                            button: "Review Conflicts…", scene: "D06")
        try pressFormButton("Review Conflicts…", on: all)
        try pickConflict(a, "Keep both", count: "1 of 2 chosen")
        capture("D07")
        try pickConflict(b, "Replace if newer", count: "2 of 2 chosen")
        let choices = try awaitState("Conflicts closed prematurely") { sheet(withButton: ["Review Outputs…"]) }
        try pressFormButton("Review Outputs…", on: choices)
        let resolved = try showExtractionPaths([kept, replaced, "Create · \(c)"], button: "Extract", scene: "D08")
        if unavailable {
            let denied = auditTool == "--workspace-denied"
            try loseDestination(folder, reviewed: resolved, denied: denied)
            return ["access": denied ? "denied" : "moved", "restored_selection": true]
        }
        try FileManager.default.createDirectory(at: folder.appendingPathComponent(c), withIntermediateDirectories: false)
        try pressFormButton("Extract", on: resolved)
        return ["decisions": [kept, replaced]]
    }
    if unavailable {
        try require(try Data(contentsOf: source) == original, "The original archive changed")
        report["untouched"] = true
        return
    }
    try step("D09 check only the new conflict and preserve both earlier decisions") {
        let changed = try showExtractionPaths([kept, replaced, "Decide · \(c)"],
                                               button: "Review Conflicts…", scene: "D09")
        try pressFormButton("Review Conflicts…", on: changed)
        let final = try awaitState("Expected only the new folder as a conflict") {
            guard let form = sheet(withButton: ["Review Outputs…"]), formText(form).contains("0 of 1 chosen"),
                  let table = descendants(form).first(where: { text($0, "AXRole") == "AXTable" }),
                  children(table, "AXRows").count == 1, formText(table).contains(c) else { return nil as AXUIElement? }
            return form
        }
        try require(!buttons(final).contains("Replace"), "The folder can be replaced by a file")
        if cancel {
            try pressFormButton("Cancel", on: final)
            _ = try awaitState("Cancel did not return to the selection") {
                sheets().isEmpty && ["Alpine lake.png", "Blue hour.png", "First light.png"].allSatisfy(isSelected) ? true : nil
            }
            capture("D09-canceled")
        } else {
            try pickConflict(c, "Keep both", count: "1 of 1 chosen")
            try pressFormButton("Review Outputs…", on: final)
            let ready = try showExtractionPaths([kept, replaced, "Keep both · Illustrations/First light 2.png"],
                                                button: "Extract", scene: "D09-resolved")
            try pressFormButton("Extract", on: ready)
            let result = try awaitState("Expected the extraction report") { sheet(withButton: ["Done"]) }
            try require(formText(result).contains("Extraction complete"), "Extraction was incomplete")
            capture("extraction-complete")
            try pressFormButton("Done", on: result)
        }
        return ["late_conflicts": 1, "canceled": cancel]
    }
    if !cancel { try checkWorkspaceHistory() }
    try require(try Data(contentsOf: source) == original, "The original archive changed")
    report["untouched"] = true
    report["canceled"] = cancel
}

// A10, A12 and A13. Use the same window for every open request.
func checkWorkspaceSidecars() throws {
    try require(disposableWorkspaceReplay(), "Use a fresh guest for Preview")
    let source = try startFieldNotes(range: false)
    report["input"] = "Quartz and AppKit accessibility actions in ArcForge and Preview"
    let first = fixtures.appendingPathComponent("Survey.part1.rar")
    let middle = fixtures.appendingPathComponent("Elsewhere/Survey.part2.rar")
    let last = fixtures.appendingPathComponent("Survey.part3.rar")
    let image = fixtures.appendingPathComponent("Cover.png")
    let layers = fixtures.appendingPathComponent("Albums.bin")
    let update = fixtures.appendingPathComponent("Update.wim")
    let base = fixtures.appendingPathComponent("Elsewhere/Base.wim")
    let inputs = [source, first, middle, last, image, layers, update, base]
    let originals = try inputs.map { try Data(contentsOf: $0) }
    guard let owner = archiveWindow() else { throw Failure("No document") }
    func checkInputs() throws {
        for (index, file) in inputs.enumerated() {
            try require(try Data(contentsOf: file) == originals[index], "Changed \(file.lastPathComponent)")
        }
        try require(!FileManager.default.fileExists(atPath: fixtures.appendingPathComponent("Survey.part2.rar").path),
                    "The replacement was copied beside the source")
    }
    func document(_ url: URL, row: String, selected: Bool = false) throws {
        _ = try awaitState("Expected \(row) in \(url.lastPathComponent)") {
            guard let window = archiveWindow(), CFEqual(owner, window), active(window),
                  sheets().isEmpty, windowTitle() == url.lastPathComponent,
                  shown(row), !selected || selectedArchiveLabels() == [row] else { return nil as Bool? }
            return true
        }
        try checkInputs()
    }
    func choose(_ url: URL, on form: AXUIElement? = nil) throws {
        if let form {
            try pressFormButton("Choose File…", on: form) { sheet(withButton: ["Open"]) != nil }
        } else {
            try key(Key.o, .maskCommand, name: "Command-O")
        }
        _ = try awaitState("No Open panel") { sheet(withButton: ["Open"]) }
        pause(0.5)
        _ = try goTo(url.path, name: url.lastPathComponent, then: "go to the file")
        try key(Key.returnKey, name: "Return (Open)")
    }
    func missing() throws -> AXUIElement {
        try choose(first)
        return try awaitState("Expected the missing second part") {
            guard let form = sheet(withButton: ["Choose File…"]),
                  formText(form).contains("“Survey.part1.rar” needs its volume 2, which is missing."),
                  buttons(form).contains("Cancel"), !buttons(form).contains("Rebuild Volumes…")
            else { return nil as AXUIElement? }
            return form
        }
    }

    try step("A10 reject the third volume in place of the second") {
        let prompt = try missing()
        capture("A10")
        try choose(last, on: prompt)
        let retry = try awaitState("Expected another request after selecting part three") {
            sheet(withButton: ["Choose File…"])
        }
        capture("A10-wrong")
        try require(formText(retry).contains {
            $0.contains("Survey.part2.rar") && $0.contains("Survey.part3.rar") &&
                $0.contains("its headers say it is volume 3")
        }, "The message did not distinguish the wrong volume from the requested one")
        try key(Key.escape, name: "Escape (Cancel)")
        try document(source, row: "Alpine lake.png", selected: true)
        return ["rejected": last.lastPathComponent, "selected": "Alpine lake.png"]
    }
    func pictureOpen() -> Bool {
        for app in NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.Preview") {
            let process = AXUIElementCreateApplication(app.processIdentifier)
            // Treat a failed window read as unknown, never as proof of closure.
            guard let windows = attribute(process, "AXWindows") as? [AXUIElement] else { return true }
            for win in windows {
                if let path = text(win, "AXDocument").flatMap(URL.init(string:)), path.isFileURL,
                   path.resolvingSymlinksInPath() == image.resolvingSymlinksInPath() { return true }
                if text(win, "AXTitle") == image.lastPathComponent { return true }
            }
        }
        return false
    }
    for action in ["Cancel", "Open in Default App", "Open as ZIP"] {
        try step("A12 \(action)") {
            try choose(image)
            let form = try awaitState("Expected a choice of representations for Cover.png") {
                sheet(withButton: ["Open as ZIP"])
            }
            try require(formText(form).contains("“Cover.png” has an archive inside it.") &&
                        buttons(form).contains("Open in Default App") && buttons(form).contains("Cancel"),
                        "Missing the choice of reader")
            if action != "Open as ZIP" {
                try require(NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.Preview").isEmpty,
                            "Preview should be closed before choosing a reader")
            }
            if action == "Open in Default App" {
                func picture() -> AXUIElement? {
                    guard let app = NSWorkspace.shared.frontmostApplication, app.bundleIdentifier == "com.apple.Preview",
                          let win = element(AXUIElementCreateApplication(app.processIdentifier), "AXFocusedWindow"),
                          let url = text(win, "AXDocument").flatMap(URL.init(string:)), url.isFileURL,
                          url.resolvingSymlinksInPath() == image.resolvingSymlinksInPath() else { return nil }
                    return win
                }
                try pressFormButton(action, on: form) { sheets().isEmpty }
                let win = try awaitState("Preview did not open the original Cover.png", timeout: 25) { picture() }
                guard let frame = bounds(win), display.contains(frame) else { throw Failure("Clipped image window") }
                pause(0.5)
                capture("A12-image", frame: frame)
                try require(picture() != nil, "The image lost focus")
                keyLog.append("Preview Command-W")
                try post(Key.w, .maskCommand, toArcForge: false)
                _ = try awaitState("Preview did not close the document") { pictureOpen() ? nil : true }
                _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
                try document(source, row: "Alpine lake.png", selected: true)
            } else if action == "Open as ZIP" {
                try pressFormButton("Open as ZIP", on: form) { shown("Caption.txt") && sheets().isEmpty }
                try document(image, row: "Caption.txt")
                try clickArchiveRow("Caption.txt")
                _ = try awaitState("Could not read the embedded ZIP") {
                    formText(owner).contains(where: { $0.contains("An alpine lake.") }) ? true : nil
                }
                try document(image, row: "Caption.txt", selected: true)
                capture("A12-open")
                try verifyMenuStates("Edit", ["Rename…": false, "Delete Selected": false])
                try verifyMenuStates("File", ["Save As…": false, "Open As…": false])
            } else {
                capture("A12")
                try key(Key.escape, name: "Escape (Cancel)")
                try document(source, row: "Alpine lake.png", selected: true)
            }
            try require(!pictureOpen(), "Unexpected Cover.png window in Preview after \(action)")
            return ["action": action]
        }
    }
    try step("A12 switch from ZIP to RAR with File > Open As") {
        try choose(layers)
        let prompt = try awaitState("Expected both archives in Albums.bin") {
            guard let form = sheet(withButton: ["Open as RAR"]), buttons(form).contains("Open as ZIP"),
                  formText(form).contains("“Albums.bin” can be opened in more than one way.")
            else { return nil as AXUIElement? }
            return form
        }
        try pressFormButton("Open as ZIP", on: prompt) { sheets().isEmpty && shown("Index.txt") }
        try document(layers, row: "Index.txt")
        try require(rowOrder() == ["Index.txt"], "Unexpected rows from the ZIP")
        try operation("File")
        _ = try moveHighlight(to: "Open As…", key: Key.down, name: "Down to Open As") {
            menuItems(of: menuBarItem("File"))
        }
        try key(Key.returnKey, name: "Return (Open As)")
        let alternate = try awaitState("The menu did not offer the other reader") {
            guard let form = sheet(withButton: ["Open as RAR"]), !buttons(form).contains("Open as ZIP"),
                  formText(form).contains("Open “Albums.bin” another way?") else { return nil as AXUIElement? }
            return form
        }
        capture("A12-switch")
        try pressFormButton("Open as RAR", on: alternate) { sheets().isEmpty && shown("hello.txt") }
        try document(layers, row: "hello.txt")
        let names = rowOrder().sorted()
        try require(names == ["hello.txt", "random_4k.bin", "tiny.txt"], "Unexpected rows from the RAR")
        capture("A12-rar")
        return ["zip": ["Index.txt"], "rar": names]
    }
    try step("A10 read all three volumes with the second elsewhere") {
        try choose(middle, on: missing())
        try document(first, row: "random_4k.bin")
        try key(Key.t, .maskCommand, name: "Command-T")
        let verdict = try awaitState("No RAR test result") { sheet(withButton: ["OK"]) }
        capture("A10-verified")
        try require(formText(verdict).contains("The entry in “Survey.part1.rar” is intact."), "RAR verification failed")
        try pressFormButton("OK", on: verdict)
        try document(first, row: "random_4k.bin")
        return ["volume": middle.lastPathComponent, "intact": true]
    }
    try step("A13 defer the base image and locate it from the document") {
        try choose(update)
        let form = try awaitState("Expected a request for the base image") {
            sheet(withButton: ["Choose File…"])
        }
        try require(formText(form).contains("The data of 2 files is not in “Update.wim”."), "Wrong dependency")
        capture("A13")
        try key(Key.escape, name: "Escape (Later)")
        try document(update, row: "new.txt")
        try clickArchiveRow("new.txt")
        try document(update, row: "new.txt", selected: true)
        _ = try awaitState("The new file must be readable before adding Base.wim") {
            let values = formText(owner)
            return values.contains("4 bytes · Data verified") &&
                values.contains(where: { $0.trimmingCharacters(in: .whitespacesAndNewlines) == "new" }) ? true : nil
        }
        capture("A13-available")
        try clickArchiveRow("kept.txt")
        try document(update, row: "kept.txt", selected: true)
        _ = try awaitState("No missing data action in the Inspector") {
            formText(owner).contains("Choose File…") ? true : nil
        }
        capture("A13-deferred")
        try choose(base, on: owner)
        _ = try awaitState("The supplied WIM did not restore the checked bytes") {
            let values = formText(owner)
            return values.contains(where: { $0.contains("200 bytes · Data verified") }) &&
                values.contains(where: { $0.split(separator: "\n").first == "kept" }) && !values.contains("Choose File…") ? true : nil
        }
        try document(update, row: "kept.txt", selected: true)
        capture("A13-loaded")
        try key(Key.t, .maskCommand, name: "Command-T")
        let verdict = try awaitState("No WIM test result") { sheet(withButton: ["OK"]) }
        capture("A13-verified")
        try require(formText(verdict).contains("All 4 entries in “Update.wim” are intact."), "WIM verification failed")
        try pressFormButton("OK", on: verdict)
        try document(update, row: "kept.txt", selected: true)
        return ["available": "new.txt", "base": base.lastPathComponent, "verified": 4]
    }
    try require(frames == ["A10", "A10-wrong", "A12", "A12-image", "A12-open", "A12-switch",
                           "A12-rar", "A10-verified", "A13", "A13-available", "A13-deferred", "A13-loaded",
                           "A13-verified"], "Missing opening frames")
    report["untouched"] = true
}

// A08–A09, A11 and A17. Only the invalid fixture password is typed.
func checkWorkspaceOpening() throws {
    let source = try startFieldNotes(range: false)
    let locked = fixtures.appendingPathComponent("Protected.7z")
    let partial = fixtures.appendingPathComponent("Partial.zip")
    let originals = try [source, locked, partial].map { try Data(contentsOf: $0) }
    guard let owner = archiveWindow() else { throw Failure("Field notes has no document window") }

    func selectFile(_ url: URL) throws {
        try key(Key.o, .maskCommand, name: "Command-O")
        _ = try awaitState("The document did not present Open") { sheet(withButton: ["Open"]) }
        pause(0.5)
        _ = try goTo(url.path, name: url.lastPathComponent, then: "go to the file")
        try key(Key.returnKey, name: "Return (Open)")
    }
    func returned() throws {
        _ = try awaitState("Cancel did not return to Alpine lake.png in the same window") {
            guard let window = archiveWindow(), CFEqual(owner, window), sheets().isEmpty,
                  archiveHasKeyboard(), windowTitle() == source.lastPathComponent,
                  isSelected("Alpine lake.png") else { return nil as Bool? }
            return true
        }
    }
    func requirePassword(retry: Bool) throws {
        _ = try awaitState("Expected a focused secure field for Protected.7z") {
            guard let question = sheet(withButton: ["OK"]),
                  buttons(question).contains("Cancel"),
                  let field = focused(), text(field, "AXSubrole") == "AXSecureTextField"
            else { return nil as Bool? }
            let controls = descendants(question)
            let words = controls.filter { text($0, "AXRole") == "AXStaticText" }.compactMap(label)
            guard words.contains("Enter the password for “Protected.7z”."),
                  words.contains(where: { $0.contains("Try again.") }) == retry,
                  let remember = controls.first(where: { text($0, "AXRole") == "AXCheckBox"
                      && label($0) == "Remember this password in my keychain" }),
                  text(remember, "AXValue") == "0" else { return nil as Bool? }
            return true
        }
    }
    try step("A08–A09 reject an incorrect password and cancel the retry") {
        try selectFile(locked)
        try requirePassword(retry: false)
        capture("A08")
        try type("wrong", name: "invalid fixture password")
        try key(Key.returnKey, name: "Return (verify)")
        try requirePassword(retry: true)
        capture("A09")
        try key(Key.escape, name: "Escape (Cancel)")
        try returned()
        capture("A09-return")
        return ["initial_opt_in": false, "retry_opt_in": false, "selection_retained": true]
    }
    for scan in [false, true] {
        try step(scan ? "A17 scan the incomplete ZIP" : "A11 decline recovery") {
            try selectFile(partial)
            let question = try awaitState("Expected the incomplete ZIP question") {
                sheet(withButton: ["Scan for Entries"])
            }
            try require(buttons(question).contains("Show in Finder") &&
                formText(question).contains("“Partial.zip” is incomplete."), "Wrong ZIP diagnosis")
            if scan {
                try pressFormButton("Scan for Entries", on: question) {
                    sheets().isEmpty && shown("README.txt")
                }
                _ = try awaitState("The recovered ZIP did not replace Field notes") {
                    windowTitle().contains(partial.lastPathComponent) && archiveHasKeyboard() &&
                        sheets().isEmpty && shown("README.txt") && !isSelected("Alpine lake.png") ? true : nil
                }
                capture("A17")
            } else {
                capture("A11")
                try key(Key.escape, name: "Escape (Cancel)")
                try returned()
                capture("A11-return")
            }
            return ["scanned": scan, "selection_retained": !scan]
        }
    }
    let after = try [source, locked, partial].map { try Data(contentsOf: $0) }
    try require(originals == after, "Opening or scanning changed one of the source files")
    report["untouched"] = true
}

// A01, A14, A20, M13 and N02–N03. Use two different ZIPs with
// identical names. Neither window can be identified by its name alone.
func active(_ window: AXUIElement) -> Bool {
    guard let focused = element(appElement, "AXFocusedWindow"), CFEqual(window, focused), foreground() else {
        return false
    }
    knownArchiveWindow = window
    return true
}

func operation(_ menu: String) throws {
    guard let heading = menuBarItem(menu) else { throw Failure("No \(menu) menu") }
    keyLog.append("AXPress (\(menu))")
    _ = AXUIElementPerformAction(heading, "AXPress" as CFString)
    _ = try awaitState("The \(menu) menu is not active") {
        highlighted(menuBarItems()) == menu ? true : nil
    }
}

func verifyMenuStates(_ menu: String, _ commands: [String: Bool]) throws {
    try operation(menu)
    let items = menuItems(of: menuBarItem(menu))
    for (command, expected) in commands {
        guard let item = items.first(where: { text($0, "AXTitle") == command }),
              let state = text(item, "AXEnabled"), ["1", "true", "0", "false"].contains(state) else {
            throw Failure("No \(command) state in \(menu)")
        }
        try require(["1", "true"].contains(state) == expected, "Unexpected \(command) state \(state)")
    }
    try closeMenus()
}

func checkWorkspaceTransfer() throws {
    let source = fixtures.appendingPathComponent("Delivery.zip")
    let target = fixtures.appendingPathComponent("Field notes.zip")
    let sent = "Instructions.txt", retained = target.lastPathComponent
    let original = try Data(contentsOf: source), unchanged = try Data(contentsOf: target)
    let outgoing = try zipEntries(source)
    guard let payload = outgoing[sent], let nested = outgoing[retained], outgoing.count == 2 else {
        throw Failure("Expected one text file and one nested ZIP")
    }
    var expected = try zipEntries(target)
    expected["Documents/" + sent] = payload

    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = [source.lastPathComponent, retained]
    try start(target, showing: ["Documents", "README.txt"])
    guard let first = archiveWindow() else { throw Failure("Missing destination window") }
    for _ in 0..<8 where !isSelected("Documents") { try key(Key.down, name: "Down") }
    try require(isSelected("Documents"), "Could not select the destination folder")
    try key(Key.right, name: "Right")
    _ = try awaitState("The Documents folder did not open") {
        shown("Guide.txt") && isSelected("Documents") ? true : nil
    }

    func switchTo(_ window: AXUIElement, _ name: String, allowEdited: Bool = false) throws {
        try operation("Window")
        _ = try moveHighlight(to: name, key: Key.down, name: "Down", allowEdited: allowEdited) {
            menuItems(of: menuBarItem("Window"))
        }
        try key(Key.returnKey, name: "Return (\(name))")
        _ = try awaitState("Window menu did not activate \(name)") {
            // The menu and the window can spell the edited suffix differently.
            guard active(window), let title = text(window, "AXTitle") else { return nil as Bool? }
            let matches = title == name || (allowEdited && (title == name + " (Edited)" || title == name + " – Edited"))
            return matches && focusPlace() == "archive list" ? true : nil
        }
    }

    var second: AXUIElement?
    try step("G24 cut one file and review the receiving folder") {
        try key(45, [.maskCommand, .maskAlternate], name: "Option-Command-N")
        let empty = try awaitState("Missing second document") {
            guard let front = element(appElement, "AXFocusedWindow"), !CFEqual(front, first),
                  active(front), buttons(front).contains("Open Archive…") else { return nil as AXUIElement? }
            return front
        }
        second = empty
        try key(Key.o, .maskCommand, name: "Command-O")
        _ = try awaitState("The second document did not own Open") { sheet(withButton: ["Open"]) }
        pause(0.5)
        _ = try goTo(source.path, name: "Delivery archive", then: "go to the file")
        try key(Key.returnKey, name: "Return (Open)")
        _ = try awaitState("The source document never became active") {
            active(empty) && sheets().isEmpty && shown(sent) && shown(retained)
                && focusPlace() == "archive list" ? true : nil
        }
        for _ in 0..<3 where !isSelected(sent) { try key(Key.down, name: "Down") }
        try require(isSelected(sent) && !isSelected(retained), "Expected only Instructions.txt")
        try key(7, .maskCommand, name: "Command-X")
        try switchTo(first, retained)
        try require(isSelected("Documents"), "The receiving window lost its destination")
        try key(Key.v, .maskCommand, name: "Command-V")
        let review = try awaitState("Paste did not offer to stage a copy") {
            let dialogs = children(appElement, "AXWindows").filter { text($0, "AXSubrole") == "AXDialog" }
            return (sheets() + dialogs).first { buttons($0).contains("Stage Changes") }
        }
        let details = formText(review).joined(separator: "\n")
        try require(details.contains("Documents/" + sent) && details.contains("1 added, 0 replaced"),
                    "Paste chose the wrong item or folder")
        capture("G24", frame: display)
        try pressFormButton("Stage Changes", on: review)
        _ = try awaitState("The target did not stage Instructions.txt") {
            active(first) && sheets().isEmpty && shown(sent) && shown("Guide.txt") ? true : nil
        }
        try require(try Data(contentsOf: target) == unchanged, "Paste saved the destination early")
        try switchTo(empty, source.lastPathComponent)
        try require(shown(sent) && shown(retained), "The source staged a deletion before the copy was saved")
        try require(try Data(contentsOf: source) == original, "Paste changed the source on disk")
        capture("G24-source", frame: display)
        return ["staged": "Documents/" + sent, "source_kept": true, "unchanged": true]
    }
    guard let second else { throw Failure("The source window disappeared") }
    try step("G24 commit the copy, then undo and redo the source removal") {
        try switchTo(first, retained, allowEdited: true)
        try key(Key.s, .maskCommand, name: "Command-S (destination)")
        _ = try awaitState("Save did not commit the destination") {
            guard active(first), sheets().isEmpty, let data = try? Data(contentsOf: target),
                  data != unchanged else { return nil as Bool? }
            return true
        }
        let committed = try zipEntries(target)
        try require(committed == expected && committed.count == 90, "The committed copy is incomplete")
        try switchTo(second, source.lastPathComponent, allowEdited: true)
        _ = try awaitState("The receipt did not stage just the saved file for deletion") {
            !shown(sent) && shown(retained) ? true : nil
        }
        try require(try Data(contentsOf: source) == original, "The receipt wrote the source ZIP")
        capture("G24-staged", frame: display)
        try key(6, .maskCommand, name: "Command-Z")
        _ = try awaitState("One Undo did not restore both entries") { shown(sent) && shown(retained) ? true : nil }
        try require(try Data(contentsOf: source) == original, "Undo overwrote the source")
        try require(try zipEntries(target) == expected, "Undo changed the destination")
        capture("G24-undo", frame: display)
        try key(6, [.maskCommand, .maskShift], name: "Shift-Command-Z")
        _ = try awaitState("Redo did not restore the pending removal") { !shown(sent) && shown(retained) ? true : nil }
        try require(try Data(contentsOf: source) == original, "Redo overwrote the source")
        return ["committed": committed.count, "undo_restored": true, "source_unchanged": true]
    }
    try step("G24 publish the removal only by saving Delivery.zip") {
        try key(Key.s, .maskCommand, name: "Command-S (source)")
        _ = try awaitState("The source did not save its staged removal") {
            guard active(second), sheets().isEmpty, shown(retained), !shown(sent),
                  let data = try? Data(contentsOf: source), data != original else { return nil as Bool? }
            return true
        }
        let left = try zipEntries(source)
        try require(left == [retained: nested], "The nested ZIP changed or the wrong item was removed")
        try require(try zipEntries(target) == expected, "The source save changed the destination")
        capture("G24-saved", frame: display)
        return ["remaining": Array(left.keys), "verified_destination": true]
    }
}

func checkWorkspaceRecords() throws {
    let source = fixtures.appendingPathComponent("Versions.zip")
    let original = try Data(contentsOf: source)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
    // Name, Size and Index. Keep all three on the compact display.
    let settings = #"{"appearance":"light","archive_columns":1029,"pane_sizes":{"favorites":186,"inspector":286}}"#
    try Data(settings.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and AppKit accessibility"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    try start(source, showing: ["README.txt", "Reports"])

    func selected() -> [String] {
        selectedArchiveLabels()
    }
    func select(_ name: String) throws {
        for _ in 0..<10 {
            let order = rowOrder()
            guard let target = order.firstIndex(of: name) else {
                throw Failure("The archive does not list \(name) in \(order)")
            }
            if selected() == [name] { return }
            let up = selected().first.flatMap { order.firstIndex(of: $0) }.map { $0 > target } ?? false
            try key(up ? Key.up : Key.down, name: up ? "Up" : "Down")
        }
        throw Failure("Could not select \(name) among \(rowOrder())")
    }
    func information(_ fields: [String]) throws {
        _ = try chooseInspectorPage("Information")
        _ = try awaitState("Missing record information \(fields)") {
            guard let window = archiveWindow(), checksumPopUp() != nil else { return nil as Bool? }
            let values = formText(window)
            return fields.allSatisfy { field in values.contains { $0.contains(field) } } ? true : nil
        }
    }
    try step("N05 hide the selected private record") {
        try require(!shown(".Private.txt"), "A hidden entry was shown at launch")
        try key(47, [.maskCommand, .maskShift], name: "Shift-Command-Period")
        let hidden = ".Private.txt, Hidden, Index 0"
        _ = try awaitState("The hidden entry has no visibility or index") {
            rowOrder().contains(hidden) ? true : nil
        }
        try select(hidden)
        try information(["Visibility", "Hidden"])
        capture("N05")
        try key(47, [.maskCommand, .maskShift], name: "Shift-Command-Period")
        _ = try awaitState("Hiding the selected row must clear the selection") {
            !shown(".Private.txt") && shown("README.txt") && selected().isEmpty && checksumPopUp() == nil ? true : nil
        }
        capture("N05-hidden")
        return ["hidden": hidden, "selection_cleared": true]
    }
    try step("N06 select the second physical Notes.txt") {
        let reports = try awaitState("Reports did not return after hiding the private record") {
            rowOrder().first { $0 == "Reports" || $0.hasPrefix("Reports, ") }
        }
        try select(reports)
        try key(Key.right, name: "Right")
        let versions = ["Notes.txt, Index 15", "Notes.txt, Index 41"]
        _ = try awaitState("The two records must have distinct indexes") {
            Set(rowOrder()).isSuperset(of: versions) ? true : nil
        }
        try select(versions[1])
        try information(["Index 41", "2 entries have this path", "cb106bbb", "Verified"])
        try require(selected() == [versions[1]], "Information changed the selected record")
        capture("N06")
        return ["records": versions, "selected": 41, "crc32": "cb106bbb"]
    }
    try step("N04 keep a draft and its previous undo step through appearance changes") {
        let unchanged = "Notes.txt, Index 15"
        try key(Key.returnKey, name: "Return (rename record 41)")
        _ = try awaitState("The selected Notes.txt is not being edited") {
            focusIsTextField() && textFromFocus() == "Notes.txt" ? true : nil
        }
        try type("Revised", name: "Revised")
        try key(Key.returnKey, name: "Return (stage the rename)")
        _ = try awaitState("Only index 41 should have the staged name") {
            rowOrder().contains(unchanged) && selected().count == 1 &&
                selected().first?.hasPrefix("Revised.txt, ") == true &&
                selected().first?.hasSuffix("Index 41") == true ? true : nil
        }
        try key(Key.returnKey, name: "Return (edit again)")
        _ = try awaitState("The new edit did not start at the staged name") {
            focusIsTextField() && textFromFocus() == "Revised.txt" ? true : nil
        }
        try type("Draft", name: "Draft")
        let appearances = ["Dark", "System", "Light"]
        var current = "Light"
        for appearance in appearances {
            try operation("View")
            _ = try moveHighlight(to: "Appearance", key: Key.down, name: "Down") { menuItems(of: menuBarItem("View")) }
            try key(Key.right, name: "Right (Appearance)")
            _ = try awaitState("The Appearance submenu has the wrong selection") {
                marks(viewSubmenuItems("Appearance"))[current]?.isEmpty == false ? true : nil
            }
            _ = try moveHighlight(to: appearance, key: Key.down, name: "Down") { viewSubmenuItems("Appearance") }
            try key(Key.returnKey, name: "Return (\(appearance))")
            _ = try awaitState("Changing to \(appearance) lost the unfinished draft") {
                highlighted(menuBarItems()) == nil && focusIsTextField() && textFromFocus() == "Draft.txt"
                    && rowOrder().contains(unchanged) ? true : nil
            }
            pause(0.35)
            capture("N04-" + appearance.lowercased())
            current = appearance
        }
        try key(Key.escape, name: "Escape (discard the draft)")
        _ = try awaitState("The previous staged rename was lost") {
            !focusIsTextField() && isSelected("Revised.txt") && !shown("Draft.txt") ? true : nil
        }
        try key(6, .maskCommand, name: "Command-Z")
        _ = try awaitState("One Undo did not restore both physical Notes.txt records") {
            Set(rowOrder()).isSuperset(of: [unchanged, "Notes.txt, Index 41"]) &&
                !shown("Revised.txt") ? true : nil
        }
        return ["appearances": appearances, "draft": "Draft.txt", "undo_restored": true]
    }
    try require(try Data(contentsOf: source) == original, "Inspecting the records changed the ZIP")
    report["untouched"] = true
}

func checkWorkspaceDocuments() throws {
    let source = try startFieldNotes(range: false)
    let name = source.lastPathComponent
    let selected = "Alpine lake.png"
    let originalBytes = try Data(contentsOf: source)
    let other = fixtures.appendingPathComponent("Annex").appendingPathComponent(name)
    let moved = fixtures.appendingPathComponent("Later.zip")
    try FileManager.default.createDirectory(at: other.deletingLastPathComponent(), withIntermediateDirectories: false)
    let otherBytes = try Data(contentsOf: fixtures.appendingPathComponent("Delivery.zip"))
    try otherBytes.write(to: other, options: .withoutOverwriting)
    guard let first = archiveWindow() else { throw Failure("Field notes has no window") }

    func documents() -> [AXUIElement] {
        children(appElement, "AXWindows").filter { text($0, "AXTitle")?.hasPrefix(name) == true }
    }
    func recents() throws -> [AXUIElement] {
        try operation("File")
        func items() -> [AXUIElement] { menuItems(of: menuBarItem("File")) }
        _ = try moveHighlight(to: "Open Recent", key: Key.down, name: "Down") { items() }
        try key(Key.right, name: "Right (Open Recent)")
        return try awaitState("Open Recent did not open") {
            let recent = items().first { text($0, "AXTitle") == "Open Recent" }
            let choices = menuItems(of: recent)
            return highlighted(choices) == nil ? nil : choices
        }
    }
    func chooseOther() throws {
        let options = try recents()
        let names = options.compactMap { text($0, "AXTitle") }.filter { $0.hasSuffix(name) }
        guard names.count == 2, names.contains(where: { $0.hasSuffix("/Archive fixtures/" + name) }),
              let title = names.first(where: { $0.hasSuffix("/Annex/" + name) }) else {
            throw Failure("Open Recent must distinguish both parent paths")
        }
        _ = try moveHighlight(to: title, key: Key.down, name: "Down") { options }
        if !frames.contains("A20") { capture("A20", frame: display) }
        try key(Key.returnKey, name: "Return (Annex)")
    }

    var second: AXUIElement?
    try step("A01 reach both native buttons in a compact new window") {
        try key(45, [.maskCommand, .maskAlternate], name: "Option-Command-N")
        let empty = try awaitState("New Window did not activate an empty document") {
            guard let front = element(appElement, "AXFocusedWindow"), !CFEqual(front, first),
                  active(front), buttons(front).contains("Open Archive…") else { return nil as AXUIElement? }
            return front
        }
        second = empty
        var size = CGSize(width: 900, height: 440)
        var origin = CGPoint(x: floor(display.midX - size.width / 2), y: floor(display.midY - size.height / 2))
        guard let dimensions = AXValueCreate(.cgSize, &size), let position = AXValueCreate(.cgPoint, &origin),
              AXUIElementSetAttributeValue(empty, "AXSize" as CFString, dimensions) == .success,
              AXUIElementSetAttributeValue(empty, "AXPosition" as CFString, position) == .success else {
            throw Failure("Could not place the empty window")
        }
        let frame = try awaitState("Both native actions must fit in the compact document") {
            guard let frame = bounds(empty), frame.size == size, display.contains(frame) else { return nil as CGRect? }
            let actions = descendants(empty).filter {
                text($0, "AXRole") == "AXButton" && ["1", "true"].contains(text($0, "AXEnabled") ?? "")
                    && ["ArcForge.StartupOpenArchive", "ArcForge.StartupNewArchive"].contains(text($0, "AXIdentifier") ?? "")
            }
            guard Set(actions.compactMap(label)) == ["Open Archive…", "New Archive…"] else { return nil }
            let rects = actions.compactMap(bounds)
            guard rects.count == 2, rects.allSatisfy({ frame.contains($0) && $0.height >= 20 }),
                  !rects[0].intersects(rects[1]) else { return nil }
            return frame
        }
        capture("A01", frame: frame)
        return ["window_points": [frame.width, frame.height], "native_actions": 2]
    }
    guard let second else { throw Failure("The second document disappeared") }
    let previous = "\(name) — Archive fixtures", current = "\(name) — Annex"
    try step("M13 open the namesake through the owned system panel") {
        try key(Key.o, .maskCommand, name: "Command-O")
        _ = try awaitState("The empty window did not own Open") { sheet(withButton: ["Open"]) }
        pause(0.5)
        _ = try goTo(other.path, name: "Annex archive", then: "go to the file")
        try key(Key.returnKey, name: "Return (Open)")
        _ = try awaitState("The two windows did not identify their sources") {
            active(second) && sheets().isEmpty && documents().count == 2 && shown(name)
                && focusPlace() == "archive list"
                && text(first, "AXTitle") == previous && text(second, "AXTitle") == current ? true : nil
        }
        // The panel can expose the list before this document is ready
        // for input. Test Archive requires an idle, unblocked document.
        // At compact widths its toolbar button can be in overflow.
        try operation("Archive")
        _ = try awaitState("Annex did not enable Test Archive") {
            menuItems(of: menuBarItem("Archive")).contains {
                text($0, "AXTitle") == "Test Archive" && ["1", "true"].contains(text($0, "AXEnabled") ?? "")
            } ? true : nil
        }
        try closeMenus()
        _ = try awaitState("Annex did not reclaim its keyboard focus") {
            active(second) && focusPlace() == "archive list" && shown(name) && !isSelected(name) ? true : nil
        }
        try key(Key.down, name: "Down (select the nested ZIP)")
        _ = try awaitState("The second list did not select its own entry") {
            active(second) && isSelected(name) && focusPlace() == "archive list" ? true : nil
        }
        capture("M13", frame: display)
        return ["documents": documents().count, "test_enabled": true, "selected_with_down": true]
    }
    try step("N02 switch owners, then open an already represented recent") {
        try operation("Window")
        func items() -> [AXUIElement] { menuItems(of: menuBarItem("Window")) }
        let marksByName = marks(items())
        try require(marksByName[previous] == "" && !(marksByName[current] ?? "").isEmpty,
                    "The Window menu did not mark just the foreground ZIP")
        _ = try moveHighlight(to: previous, key: Key.down, name: "Down") { items() }
        capture("N02", frame: display)
        try key(Key.returnKey, name: "Return (Archive fixtures)")
        _ = try awaitState("The first document lost its selection or keyboard focus") {
            active(first) && isSelected(selected) && focusPlace() == "archive list" ? true : nil
        }
        try chooseOther()
        _ = try awaitState("Open Recent did not activate the existing owner") {
            active(second) && documents().count == 2 && isSelected(name) && focusPlace() == "archive list" ? true : nil
        }
        // Close Archive leaves the window available for a new document.
        // The standard close button then returns focus to the first owner.
        try key(Key.w, .maskCommand, name: "Command-W (close only the archive)")
        _ = try awaitState("Closing Annex did not leave its own empty window") {
            guard active(second), text(second, "AXTitle") == "Untitled",
                  buttons(second).contains("Open Archive…"), text(first, "AXTitle") == name,
                  documents().count == 1 else { return nil as AXUIElement? }
            return element(second, "AXCloseButton")
        }
        // K04. The document's own Close Archive command is unavailable.
        let panel = try openAbout()
        try key(Key.w, .maskCommand, name: "Command-W in About over Untitled")
        let close = try awaitState("Command-W in About did not return to Untitled") {
            guard active(second), text(second, "AXTitle") == "Untitled",
                  !children(appElement, "AXWindows").contains(where: { CFEqual($0, panel) }),
                  documents().count == 1 else { return nil as AXUIElement? }
            return element(second, "AXCloseButton")
        }
        keyLog.append("AXPress (close the empty window)")
        try require(AXUIElementPerformAction(close, "AXPress" as CFString) == .success,
                    "Could not close the empty window")
        _ = try awaitState("Closing the namesake affected the first archive") {
            active(first) && !children(appElement, "AXWindows").contains { CFEqual($0, second) }
                && documents().count == 1 && windowTitle() == name && isSelected(selected) ? true : nil
        }
        return ["reused_owner": true, "remaining_documents": documents().count]
    }
    try step("N03 find from a hidden toolbar") {
        try key(17, [.maskCommand, .maskAlternate], name: "Option-Command-T")
        try operation("View")
        _ = try awaitState("Hide Toolbar did not change the View menu") {
            menuItems(of: menuBarItem("View")).contains { text($0, "AXTitle") == "Show Toolbar" }
                && windowTitle() == name && isSelected(selected) ? true : nil
        }
        try closeMenus()
        capture("N03")
        try key(Key.f, .maskCommand, name: "Command-F")
        _ = try awaitState("Find did not restore the toolbar search field") {
            focusPlace() == "toolbar search" ? true : nil
        }
        try key(Key.escape, name: "Escape (return to the archive)")
        _ = try awaitState("Find changed the active document or selection") {
            active(first) && isSelected(selected) && focusPlace() == "archive list" ? true : nil
        }
        return ["search_restored": true]
    }
    try FileManager.default.moveItem(at: other, to: moved)
    try step("A14 cancel the locator, cancel the question, then remove only Annex") {
        for action in ["Locate…", "Cancel", "Remove from Recents"] {
            try chooseOther()
            let alert = try awaitState("The missing recent did not present a choice") {
                sheet(withButton: ["Locate…"])
            }
            try require(buttons(alert).contains("Remove from Recents") && buttons(alert).contains("Cancel")
                        && formText(alert).contains { $0.contains("/Annex/" + name) },
                        "The missing file alert did not identify Annex")
            if action == "Locate…" { capture("A14") }
            try pressFormButton(action, on: alert)
            if action == "Locate…" {
                _ = try awaitState("Locate did not open the system panel") { sheet(withButton: ["Open"]) }
                try key(Key.escape, name: "Escape (cancel Locate)")
            }
            _ = try awaitState("The missing recent disturbed the current archive") {
                active(first) && sheets().isEmpty && isSelected(selected) && documents().count == 1 ? true : nil
            }
        }
        let choices = try recents().compactMap { text($0, "AXTitle") }.filter { $0.hasSuffix(name) }
        try require(choices == [name], "Open Recent did not retain only the original file")
        try closeMenus()
        // Either file would display the same basename as the only recent.
        // Check the path bytes the next process will actually read.
        let expected = [source.path, source.resolvingSymlinksInPath().path].map {
            $0.utf8.map { String(format: "%02x", $0) }.joined()
        }
        _ = try awaitState("The persisted recent was not the original ZIP") {
            guard let data = try? Data(contentsOf: preferences.appendingPathComponent("settings.json")),
                  let settings = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
                  let recent = settings["recent_archives"] as? [[String: String]], recent.count == 1,
                  recent[0]["encoding"] == "unix-bytes-hex", let path = recent[0]["value"],
                  expected.contains(path.lowercased()) else { return nil as Bool? }
            return true
        }
        try require(try Data(contentsOf: source) == originalBytes && Data(contentsOf: moved) == otherBytes,
                    "A file changed during window navigation")
        report["verified_owners"] = true
        return ["remaining_recents": choices.count, "unchanged": true]
    }
}

// G03–G07, G15 and H01. Use two revisions of the same disposable file.
func textFromFocus() -> String? { focused().flatMap { text($0, "AXValue") } }

func replaceField(_ value: String) throws {
    try require(focusIsTextField(), "No focused text field before typing \(value)")
    try key(Key.right, .maskCommand, name: "Command-Right")
    try key(Key.left, [.maskCommand, .maskShift], name: "Command-Shift-Left")
    try type(value, name: value)
    _ = try awaitState("The field did not show \(value)") {
        textFromFocus() == value ? true : nil
    }
}

/// Exercise the real installers against a fresh account folder and a second
/// copy of the verified package. Never select a system-wide action.
func checkWorkspaceInstallers() throws {
    let manager = FileManager.default
    let program = URL(fileURLWithPath: CommandLine.arguments[1]).resolvingSymlinksInPath()
    let root = program.deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    guard let temporary = environment["RUNNER_TEMP"], let script = environment["REPLAY_INSTALL_CHECK"],
          let version = environment["REPLAY_INSTALL_VERSION"], !version.isEmpty,
          root.path.hasPrefix(URL(fileURLWithPath: temporary).resolvingSymlinksInPath().path + "/"),
          root.lastPathComponent.hasPrefix("installers."),
          program.path == root.appendingPathComponent("Original/ArcForge.app/Contents/MacOS/arcforge").path
    else { throw Failure("Expected an isolated package for the installer replay") }
    let home = root.appendingPathComponent("Home")
    let original = root.appendingPathComponent("Original/ArcForge.app")
    let moved = root.appendingPathComponent("Moved/ArcForge.app")
    let source = fixtures.appendingPathComponent("Field notes.zip")
    let before = try Data(contentsOf: source)
    let link = home.appendingPathComponent(".local/bin/afc")
    let importer = "~/Library/Spotlight/ArcForgeSpotlight.mdimporter"

    func verify(_ state: String) throws {
        let checker = Process()
        checker.executableURL = URL(fileURLWithPath: "/usr/bin/python3")
        checker.arguments = ["-B", script, "installers", root.path, "--state", state]
        try checker.run()
        checker.waitUntilExit()
        try require(checker.terminationStatus == 0, "Installer file check failed at \(state)")
    }
    func checkVersion() throws {
        // Only run the link after comparing its destination with the
        // executable of the verified private package.
        let result = try python("""
        import os, subprocess, sys
        env = dict(os.environ, HOME=sys.argv[2])
        print(subprocess.check_output([sys.argv[1], '--version'], env=env, text=True, timeout=15).strip())
        """, [link.path, home.path])
        try require(result == version, "The installed afc did not report the packaged version")
    }
    func launch(_ bundle: URL) throws {
        try start(source, showing: ["README.txt"], installer: (bundle, home))
    }
    let install = "Install Command-Line Tool…", remove = "Remove Command-Line Tool…"
    let addImporter = "Install Spotlight Importer…", dropImporter = "Remove Spotlight Importer…"
    func installerMenu(cli: String, spotlight: String, frame: String? = nil) throws {
        try operation("ArcForge")
        let items = menuItems(of: menuBarItem("ArcForge"))
        let commands = items.compactMap { text($0, "AXTitle") }.filter {
            [install, remove, addImporter, dropImporter].contains($0)
        }
        try require(commands == [cli, spotlight], "Unexpected application menu commands \(commands)")
        if let frame, let heading = menuBarItem("ArcForge"), let menu = children(heading).first,
           let area = bounds(menu) { capture(frame, frame: area) }
    }
    func choose(_ command: String, frame: String? = nil) throws {
        try installerMenu(cli: command == remove ? remove : install,
                          spotlight: command == dropImporter ? dropImporter : addImporter, frame: frame)
        _ = try moveHighlight(to: command, key: Key.down, name: "Down to \(command)") {
            menuItems(of: menuBarItem("ArcForge"))
        }
        try key(Key.returnKey, name: "Return (\(command))")
    }
    func answer(_ button: String, checking expected: [String], frame: String? = nil) throws {
        let dialog = try awaitState("Missing installer question or unexpected message for \(button)", timeout: 15) {
            guard let window = element(appElement, "AXFocusedWindow"), buttons(window).contains(button)
            else { return nil as AXUIElement? }
            let message = formText(window).joined(separator: " ")
            return expected.allSatisfy(message.contains) ? window : nil
        }
        if let frame, let area = bounds(dialog) { capture(frame, frame: area) }
        try pressFormButton(button, on: dialog) {
            guard let next = element(appElement, "AXFocusedWindow") else { return false }
            return !CFEqual(next, dialog)
        }
    }
    func scope(_ command: String, cancel: Bool = false, switchTask: Bool = false) throws {
        try choose(command, frame: cancel ? "N01" : nil)
        if switchTask {
            try answer(command == install ? "Remove a Link…" : "Install or Repair…",
                       checking: ["~/.local/bin", "/usr/local/bin"])
        }
        let task = (command == install) != switchTask ? "install the command-line tool" : "remove the command-line tool"
        try answer(cancel ? "Cancel" : "Only for Me",
                   checking: [task, "~/.local/bin", "/usr/local/bin", "administrator approval", "All Users…"],
                   frame: cancel ? "K06" : nil)
    }

    try manager.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    try verify("absent")
    try launch(original)
    try step("K06 cancel and then install afc for this account") {
        try scope(install, cancel: true)
        try verify("absent")
        try scope(install)
        try answer("OK", checking: ["afc is installed.", "~/.local/bin/afc", "PATH", "afc --version"])
        try verify("installed")
        try checkVersion()
        try scope(remove, switchTask: true)
        try answer("OK", checking: ["already installed", "~/.local/bin/afc"])
        try verify("installed")
        return ["canceled": true, "scope": "Only for Me", "path_warning": true]
    }
    try step("K07 keep then repair the old link after moving the bundle") {
        try key(Key.q, .maskCommand, name: "Command-Q before moving the application")
        _ = try awaitState("ArcForge did not quit before the move") { application.isRunning ? nil : true }
        try manager.moveItem(at: original, to: moved)
        try verify("stale")
        try launch(moved)
        for cancel in [true, false] {
            try scope(install)
            try answer(cancel ? "Cancel" : "Repair Link", checking: ["~/.local/bin/afc", "missing or unusable"],
                       frame: cancel ? "K07" : nil)
            if cancel {
                try verify("stale")
            } else {
                try answer("OK", checking: ["The command-line link was repaired.", "~/.local/bin/afc"])
                try verify("repaired")
                try checkVersion()
            }
        }
        return ["moved": true, "cancel_kept_stale_link": true, "repaired": true]
    }
    try step("K08 remove the managed link and preserve a manual one") {
        // Recreate a legacy receipt on the symlink, as in cli_tool/link/tests.rs.
        let tool = moved.appendingPathComponent("Contents/MacOS/afc")
        _ = try python("""
        import os, subprocess, sys
        os.symlink(sys.argv[1], sys.argv[2])
        receipt = subprocess.check_output(['/usr/bin/stat', '-f', '%i:%B', sys.argv[2]], text=True).strip()
        subprocess.run(['/usr/bin/xattr', '-s', '-w', 'com.stokaro.arcforge.cli-link',
                        receipt, sys.argv[2]], check=True)
        """, [tool.path, home.appendingPathComponent(".local/bin/arcforge-cli").path])
        try verify("legacy")
        try scope(remove)
        try answer("Cancel", checking: ["Remove this command-line link?", "~/.local/bin/afc"], frame: "K08")
        try verify("legacy")
        try scope(remove)
        try answer("Remove", checking: ["Remove this command-line link?", "~/.local/bin/afc"])
        try answer("OK", checking: ["The command-line link was removed.", "The arcforge-cli link of an earlier version"])
        try verify("removed")
        _ = try python("import os,sys; os.symlink('another-command', sys.argv[1])", [link.path])
        for removing in [false, true] {
            try scope(install, switchTask: removing)
            try answer("OK", checking: ["Another afc is already there.", tool.path])
            try verify("conflict")
        }
        _ = try python("import os,sys; p=sys.argv[1]; assert os.readlink(p)=='another-command'; os.unlink(p)", [link.path])
        try verify("removed")
        return ["cancel_kept_link": true, "managed_removed": true, "legacy_removed": true, "manual_untouched": true]
    }
    try step("K09 install the packaged importer in the private home") {
        for cancel in [true, false] {
            try choose(addImporter)
            try answer(cancel ? "Cancel" : "Install", checking: [importer, "your account only", "password", "ZIP and TAR"],
                       frame: cancel ? "K09" : nil)
            if cancel {
                try verify("removed")
            } else {
                try answer("OK", checking: ["The Spotlight importer is installed.", "background"])
                try verify("importer")
            }
        }
        return ["canceled": true, "bundle_matches": true]
    }
    try step("K10 cancel and then remove only the installed importer") {
        for cancel in [true, false] {
            try choose(dropImporter)
            try answer(cancel ? "Cancel" : "Remove", checking: [importer, "Search results may still include"],
                       frame: cancel ? "K10" : nil)
            if cancel {
                try verify("importer")
            } else {
                try answer("OK", checking: ["The Spotlight importer was removed.", "can still find files"])
                try verify("removed")
            }
        }
        try installerMenu(cli: install, spotlight: addImporter, frame: "N01-removed")
        try key(Key.escape, name: "Escape after checking the application menu")
        return ["cancel_kept_importer": true, "removed": true, "shell_profiles_intact": true, "sibling_intact": true]
    }
    let after = try Data(contentsOf: source)
    _ = try awaitState("Installers did not return to the archive") { archiveHasKeyboard() ? true : nil }
    try require(before == after, "Installers changed the archive")
    report["untouched"] = true
}

func openAbout() throws -> AXUIElement {
    let open = children(appElement, "AXWindows")
    try operation("ArcForge")
    _ = try moveHighlight(to: "About ArcForge", key: Key.down, name: "Down to About") {
        menuItems(of: menuBarItem("ArcForge"))
    }
    try key(Key.returnKey, name: "Return (About)")
    return try awaitState("The About panel did not open with keyboard focus") {
        guard let panel = element(appElement, "AXFocusedWindow"),
              !open.contains(where: { CFEqual(panel, $0) }),
              formText(panel).joined(separator: " ").contains("Direct download · Ultimate")
        else { return nil as AXUIElement? }
        return panel
    }
}

// The system can draw the Help results without adding them to the Help
// menu's AXChildren. Examine only the open menu below the search field.
// The query itself must never count as a matching command.
func helpResultVisible(_ file: URL, height: CGFloat) throws -> Bool {
    guard let source = CGImageSourceCreateWithURL(file as CFURL, nil),
          let screenshot = CGImageSourceCreateImageAtIndex(source, 0, nil)
    else { throw Failure("Could not read the Help menu capture") }
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.minimumTextHeight = 0.005
    try VNImageRequestHandler(cgImage: screenshot, options: [:]).perform([request])
    return (request.results ?? []).contains { observation in
        guard (1 - observation.boundingBox.midY) * height > 40,
              let line = observation.topCandidates(1).first?.string else { return false }
        return line.lowercased().split(whereSeparator: \.isWhitespace).joined(separator: " ")
            .contains("extract selected")
    }
}

func checkWorkspaceHelp() throws {
    let source = try startFieldNotes(range: false)
    let before = try Data(contentsOf: source)
    let selected = "Alpine lake.png"
    guard let owner = archiveWindow(), let sha = environment["REPLAY_SOURCE"], sha.count == 40 else {
        throw Failure("Expected a packaged workspace for the Help checks")
    }
    func unchanged() -> Bool {
        guard let current = archiveWindow() else { return false }
        return CFEqual(current, owner) && archiveHasKeyboard() && isSelected(selected)
    }
    func helpItems() -> [AXUIElement] { menuItems(of: menuBarItem("Help")) }
    func choose(_ title: String) throws {
        _ = try moveHighlight(to: title, key: Key.down, name: "Down in Help", helpItems)
        try key(Key.returnKey, name: "Return (\(title))")
    }
    func readCopy(_ fields: [String], notice: String) throws {
        _ = try awaitState("The clipboard did not receive the report") {
            guard let value = NSPasteboard.general.string(forType: .string), !value.isEmpty else { return nil as Bool? }
            let forbidden = [source.lastPathComponent, selected, "Illustrations", "settings.json",
                             fixtures.path, output.path, "/Users/", "/private/", "/var/", NSHomeDirectory()]
            guard !forbidden.contains(where: value.contains) else { return nil }
            guard children(owner).contains(where: { label($0) == notice }) else { return nil }
            return fields.allSatisfy(value.contains) && unchanged() ? true : nil
        }
    }
    try step("K01 inspect Help without sending a report") {
        try operation("Help")
        let commands = ["ArcForge Help", "Release Notes", "License and Notices", "Report an Issue…",
                        "Copy Diagnostics", "Desktop Setup…", "Show Settings File in Finder"]
        let items = helpItems()
        try require(commands.allSatisfy { title in
            items.contains { text($0, "AXTitle") == title && ["1", "true"].contains(text($0, "AXEnabled") ?? "") }
        }, "A Help command was missing or disabled")
        guard let root = menuBarItem("Help"), let menu = children(root).first, let area = bounds(menu) else {
            throw Failure("Could not locate the native Help menu")
        }
        capture("K01", frame: area)
        return ["commands": commands]
    }
    try step("K02 copy diagnostics for the packaged build") {
        NSPasteboard.general.clearContents()
        try choose("Copy Diagnostics")
        try readCopy(["Build: source " + sha, "Renderer: eframe wgpu (Metal)", "pixels per point",
                      "Menus: native", "Providers:", "Format records:", "Edition: Direct download · Ultimate",
                      "Selected settings changed from the defaults: appearance light"], notice: "Diagnostics copied")
        capture("K02")
        return ["build": sha, "renderer": "Metal", "copied": true, "selected": selected]
    }
    try step("K03 copy the local setup report") {
        NSPasteboard.general.clearContents()
        try operation("Help")
        try choose("Desktop Setup…")
        let setup = try awaitState("Desktop Setup is not attached to the archive") { sheet(withButton: ["Copy Report"]) }
        let fields = ["ZIP Open With", "Finder Services", "Quick Look", "Completion notifications"]
        let summary = formText(setup).joined(separator: " ")
        try require(fields.allSatisfy(summary.contains), "Incomplete Desktop Setup report")
        capture("K03")
        try pressFormButton("Copy Report", on: setup) { sheets().isEmpty }
        try readCopy(fields, notice: "Report copied")
        return ["copied": true, "checks": fields, "selected": selected]
    }
    try step("K04 show this build in About and return to the archive") {
        let open = children(appElement, "AXWindows")
        let panel = try openAbout()
        let info = URL(fileURLWithPath: CommandLine.arguments[1]).deletingLastPathComponent()
            .deletingLastPathComponent().appendingPathComponent("Info.plist")
        let bytes = try Data(contentsOf: info)
        let dictionary = try PropertyListSerialization.propertyList(from: bytes, format: nil) as? [String: Any]
        guard let version = dictionary?["CFBundleShortVersionString"] as? String, !version.isEmpty else {
            throw Failure("No short version in the application bundle")
        }
        let edition = "Direct download · Ultimate"
        _ = try awaitState("About does not match the installed edition and version") {
            let value = formText(panel).joined(separator: " ")
            return value.contains("ArcForge") && value.contains(version) && value.contains(edition) ? true : nil
        }
        _ = try awaitState("About did not take the keyboard") {
            element(appElement, "AXFocusedWindow").map { CFEqual($0, panel) } == true ? true : nil
        }
        capture("K04", frame: bounds(panel))
        try key(Key.w, .maskCommand, name: "Command-W in About")
        _ = try awaitState("Closing About did not return to the same selection") {
            let windows = children(appElement, "AXWindows")
            return !windows.contains { CFEqual($0, panel) } && windows.count == open.count
                && open.allSatisfy { original in windows.contains { CFEqual(original, $0) } }
                && unchanged() && windowTitle() == source.lastPathComponent ? true : nil
        }
        return ["bundle_version_matches": true, "edition": edition, "selected": selected]
    }
    try step("B15 and K05 find Extract Selected with system Help search") {
        func queries() -> [String] {
            descendants(owner).filter {
                text($0, "AXSubrole") == "AXSearchField" ||
                    ["AXTextField", "AXSearchField"].contains(text($0, "AXRole") ?? "")
            }.map { (label($0) ?? "") + "=" + (text($0, "AXValue") ?? "") }.sorted()
        }
        let previous = queries()
        // The native Help results can omit shortcuts. Read the enabled
        // command and its shortcut directly from the Archive menu.
        try operation("Archive")
        guard let archive = menuBarItem("Archive"), let menu = children(archive).first,
              let area = bounds(menu), let item = menuItems(of: archive).first(where: {
                  text($0, "AXTitle") == "Extract Selected…"
              }), ["true", "1"].contains(text(item, "AXEnabled") ?? ""),
              let shortcutKey = text(item, "AXMenuItemCmdChar")?.uppercased(), shortcutKey == "R",
              text(item, "AXMenuItemCmdModifiers") == "1" else {
            throw Failure("Expected Shift-Command-R for Extract Selected")
        }
        capture("B15-archive", frame: area)
        try closeMenus()
        try require(unchanged() && queries() == previous, "Archive changed the selection or a search")
        func findExtract(_ query: String, frame: String) throws {
            try operation("Help")
            pause(0.5)
            // AppKit replaces the open menu with a results panel while
            // typing. Keep the known search origin before that happens.
            guard let root = menuBarItem("Help"), let menu = children(root).first,
                  let initial = bounds(menu), initial.height > 40 else {
                throw Failure("Could not locate the Help search field before typing")
            }
            // After Escape this is a fresh menu. Command-A here can dismiss
            // Help and select the entire archive before the first keystroke.
            try type(query, name: "\(query) in Help")
            let area = CGRect(x: initial.minX, y: initial.minY, width: initial.width,
                              height: max(initial.height, 360)).integral.intersection(display)
            for delay in [0.6, 1.0, 2.0, 3.0] {
                pause(delay)
                let count = frames.count
                capture(frame, frame: area)
                try require(frames.count == count + 1, "Could not capture the Help menu")
                if try helpResultVisible(output.appendingPathComponent(frame + ".png"), height: area.height) {
                    return
                }
                frames.removeLast()
            }
            throw Failure("No Extract Selected result below the Help search field for \(query)")
        }
        try findExtract("extract", frame: "K05")
        try key(Key.escape, name: "Escape (dismiss Help results)")
        try closeMenus()
        try require(unchanged() && queries() == previous, "Escape changed a query or the selection")
        try findExtract("extract selected", frame: "K05-selected")
        try key(Key.down, name: "Down to the matching command")
        try key(Key.returnKey, name: "Return (Extract Selected)")
        let destination = try awaitState("The search result did not ask for a destination") {
            sheet(withButton: ["Choose", "Open"])
        }
        // Escape above dismisses Help. The separate Open panel can
        // expose its buttons before its list takes the keyboard.
        try pressFormButton("Cancel", on: destination) {
            sheets().isEmpty && unchanged() && queries() == previous
        }
        return ["found": "Extract Selected", "shortcut": "Shift-Command-" + shortcutKey,
                "destination_canceled": true, "queries_unchanged": true, "selected": selected]
    }
    let after = try Data(contentsOf: source)
    try require(before == after && unchanged(), "Help changed the archive or selection")
    report["untouched"] = true
}

// This replay moves the system's saved toolbar items. Use only a fresh guest.
func checkWorkspaceToolbar() throws {
    let source = try startFieldNotes(range: false)
    report["input"] = "Quartz keyboard and pointer input with AppKit accessibility actions"
    let before = try Data(contentsOf: source)
    let selected = ["Alpine lake.png"]
    let total = try zipEntries(source).count
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("No document") }
    func tool(_ name: String) -> CGRect? {
        guard let toolbar = descendants(win, limit: 1500).first(where: { text($0, "AXRole") == "AXToolbar" }),
              let bar = bounds(toolbar) else { return nil }
        return descendants(toolbar).compactMap { node in
            guard label(node) == name, let rect = bounds(node), bar.contains(rect) else { return nil as CGRect? }
            return rect
        }.first
    }
    func checkDocument() throws {
        _ = try awaitState("Missing the archive or its selection") {
            active(win) && sheets().isEmpty && selectedArchiveLabels() == selected ? true : nil
        }
        try require(try Data(contentsOf: source) == before, "The ZIP changed")
    }
    func palette() throws -> AXUIElement {
        guard let customize = menuItems(of: menuBarItem("View")).first(where: { text($0, "AXTitle") == "Customize Toolbar…" }) else {
            throw Failure("No Customize Toolbar")
        }
        _ = AXUIElementPerformAction(customize, "AXPress" as CFString)
        let sheet = try awaitState("Missing AppKit toolbar palette") {
            sheets().first { buttons($0).contains("Done") }
        }
        pause(0.65)
        return sheet
    }
    func done(_ sheet: AXUIElement) throws {
        pause(0.9)
        try pressFormButton("Done", on: sheet) { sheets().isEmpty }
        try checkDocument()
    }
    func drag(_ start: CGPoint, _ end: CGPoint) throws {
        guard foreground(), display.contains(start), display.contains(end), !sheets().isEmpty else {
            throw Failure("No foreground customization drag")
        }
        func event(_ type: CGEventType, _ at: CGPoint) throws -> CGEvent {
            guard let mouse = CGEvent(mouseEventSource: eventSource, mouseType: type,
                                      mouseCursorPosition: at, mouseButton: .left) else { throw Failure("No mouse event") }
            mouse.setIntegerValueField(.mouseEventClickState, value: 1)
            return mouse
        }
        try event(.mouseMoved, start).post(tap: .cghidEventTap)
        pause(0.3)
        let release = try event(.leftMouseUp, end)
        try event(.leftMouseDown, start).post(tap: .cghidEventTap)
        defer { release.post(tap: .cghidEventTap) }
        pause(0.35)
        for i in 1...40 {
            let at = CGPoint(x: start.x + (end.x - start.x) * CGFloat(i) / 40, y: start.y + (end.y - start.y) * CGFloat(i) / 40)
            try event(.leftMouseDragged, at).post(tap: .cghidEventTap)
            pause(0.019)
        }
        pause(0.4)
    }
    report["window_points"] = [area.width, area.height]
    let commands = ["Extract", "Save", "Test", "Move", "Add", "View", "Delete", "New Folder",
                    "Collect", "Direct Mode", "Share", "Inspector"]
    let styles = ["Toolbar Icons Only", "Toolbar Icons and Text", "Toolbar Text Only"]
    func inspectorTitle(_ title: String?, visible: Bool) -> Bool {
        title == "Inspector" || title == (visible ? "Hide Inspector" : "Show Inspector")
            || (visible && title == "✓ Inspector")
    }
    func inspectorButton(visible: Bool) -> AXUIElement? {
        guard let toolbar = children(win).first(where: { text($0, "AXRole") == "AXToolbar" }),
              let bar = bounds(toolbar) else { return nil }
        return descendants(toolbar).first { node in
            guard inspectorTitle(label(node), visible: visible),
                  let rect = bounds(node), bar.contains(rect) else { return false }
            return ["1", "true"].contains(text(node, "AXEnabled") ?? "")
        }
    }
    func readToolbar() throws -> [String: Bool] {
        guard let toolbar = children(win).first(where: { text($0, "AXRole") == "AXToolbar" }),
              let frame = bounds(toolbar) else { throw Failure("No document toolbar") }
        let nodes = descendants(toolbar)
        var states: [String: Bool] = [:]
        var roles: [String: String] = [:]
        var previous = frame.minX
        for name in commands {
            guard let item = nodes.first(where: { node in
                guard let title = label(node), let rect = bounds(node), frame.contains(rect),
                      text(node, "AXEnabled") != nil else { return false }
                return title == name || (name == "Share" && title == "Share the saved archive")
                    || (name == "Inspector" && inspectorTitle(title, visible: true))
            }), let rect = bounds(item), rect.midX > previous else {
                throw Failure("Missing or misplaced \(name) in \(nodes.compactMap(label))")
            }
            previous = rect.midX
            states[name] = ["1", "true"].contains(text(item, "AXEnabled") ?? "")
            roles[name] = text(item, "AXRole")
        }
        try require(states["Save"] == false && states["Test"] == true && states["Share"] == true,
                    "Unexpected availability in the saved document \(states) for \(roles)")
        return states
    }
    func displayMode(_ name: String) throws {
        guard let item = menuItems(of: menuBarItem("View")).first(where: { text($0, "AXTitle") == name }) else {
            throw Failure("No \(name) command")
        }
        _ = AXUIElementPerformAction(item, "AXPress" as CFString)
        pause(0.5)
        try operation("View")
        _ = try awaitState("View did not select \(name)") {
            let state = marks(menuItems(of: menuBarItem("View")))
            return styles.filter { state[$0]?.isEmpty == false } == [name] ? true : nil
        }
        try closeMenus()
        try checkDocument()
    }
    func toggleInspector(visible: Bool) throws {
        guard let item = inspectorButton(visible: !visible), let title = label(item),
              selectedPage(appKitControls()) == (visible ? nil : "Overview") else {
            throw Failure("Expected an enabled Inspector command and the matching pane state")
        }
        let result = AXUIElementPerformAction(item, "AXPress" as CFString)
        keyLog.append("AXPress (\(title)) reply \(result.rawValue)")
        _ = try awaitState("The text toolbar did not toggle the Inspector") {
            inspectorButton(visible: visible) != nil && selectedPage(appKitControls()) == (visible ? "Overview" : nil) ? true : nil
        }
        try checkDocument()
    }
    try step("B02 B22 B23 keep the tool order and state in all three display modes") {
        let initial = try readToolbar()
        capture("B02", frame: area)
        for (style, name) in [(styles[1], "B22"), (styles[2], "B23"), (styles[0], "B02-restored")] {
            try displayMode(style)
            let current = try readToolbar()
            try require(current == initial, "Availability changed in \(style) from \(initial) to \(current)")
            capture(name, frame: area)
            if style == styles[2] {
                try toggleInspector(visible: false)
                try toggleInspector(visible: true)
            }
        }
        return ["order": commands, "enabled": initial, "modes": styles]
    }
    try step("B23 hide and restore the toolbar with Option-Command-T") {
        for visible in [false, true] {
            try key(Key.t, [.maskCommand, .maskAlternate], name: "Option-Command-T")
            try operation("View")
            _ = try awaitState("Toolbar visibility did not change") {
                menuItems(of: menuBarItem("View")).contains {
                    text($0, "AXTitle") == (visible ? "Hide Toolbar" : "Show Toolbar")
                } ? true : nil
            }
            try closeMenus()
            try checkDocument()
        }
        return ["restored": try readToolbar()]
    }
    try step("J02 reorder Archive and Files in the AppKit toolbar") {
        guard let test = tool("Test"), let files = tool("New Folder"), test.maxX < files.minX else { throw Failure("Missing the original groups") }
        let sheet = try palette()
        guard let frame = bounds(sheet), display.contains(frame) else { throw Failure("No complete toolbar palette") }
        capture("J02", frame: area.union(frame))
        try drag(CGPoint(x: test.midX, y: test.midY), CGPoint(x: files.maxX - 2, y: test.midY))
        pause(0.9)
        capture("J02-reordered", frame: area.union(frame))
        try done(sheet)
        guard let a = tool("Test"), let b = tool("New Folder"), a.minX > b.maxX else { throw Failure("The groups did not trade places") }
        return ["test_x": a.midX, "new_folder_x": b.midX]
    }
    try step("J02 remove Archive and test the ZIP through its menu") {
        guard let test = tool("Test") else { throw Failure("No Test button") }
        let sheet = try palette()
        try drag(CGPoint(x: test.midX, y: test.midY), CGPoint(x: test.midX, y: area.maxY - 130))
        try done(sheet)
        try require(tool("Test") == nil && tool("Extract") == nil && tool("New Folder") != nil, "Removing Archive changed the wrong tools")
        guard let item = menuItems(of: menuBarItem("Archive")).first(where: {
            text($0, "AXTitle") == "Test Archive" && ["1", "true"].contains(text($0, "AXEnabled") ?? "")
        }) else { throw Failure("No enabled Test Archive in the menu") }
        _ = AXUIElementPerformAction(item, "AXPress" as CFString)
        let verdict = try awaitState("Expected intact entries") {
            sheets().first { formText($0).contains("All \(total) entries in “Field notes.zip” are intact.") }
        }
        capture("J02-test", frame: area)
        try pressFormButton("OK", on: verdict)
        try checkDocument()
        return ["count": total]
    }
    try step("J02 restore the standard set") {
        let sheet = try palette()
        guard let group = descendants(sheet).first(where: { text($0, "AXRole") == "AXGroup" && (bounds($0)?.width ?? 0) > area.width / 2 }),
              let original = bounds(group), let folder = tool("New Folder") else { throw Failure("Missing the standard set") }
        try drag(CGPoint(x: original.midX, y: original.midY), CGPoint(x: area.midX, y: folder.midY))
        try done(sheet)
        guard let test = tool("Test"), let files = tool("New Folder"), test.maxX < files.minX else { throw Failure("Missing restored groups") }
        return ["test_x": test.midX, "new_folder_x": files.midX, "restored": try readToolbar()]
    }
}

// M01–M05. Use the same native anchors as the keyboard reversal check.
// Their insets stay constant when the document gets narrower.
func checkWorkspaceDividers() throws {
    let source = try startFieldNotes(range: false)
    let before = try Data(contentsOf: source)
    _ = try sizeWorkspace(compact: false)
    guard let win = archiveWindow(), let area = bounds(win),
          let path = children(win).first(where: { text($0, "AXRole") == "AXList" }),
          let count = children(win).first(where: {
              text($0, "AXRole") == "AXStaticText" && (text($0, "AXValue") ?? label($0))?.hasPrefix("1 selected · ") == true
          }) else { throw Failure("No native path and count controls") }
    report["input"] = "Quartz drags and keyboard input"
    let photo = "Alpine lake.png"
    func offset(_ name: String) -> CGFloat? {
        guard let list = contentsList().flatMap(bounds),
              let row = archiveRows().first(where: { label($0) == name }).flatMap(bounds),
              list.intersects(row), row.height > 1 else { return nil }
        return row.minY - list.minY
    }
    guard let initial = offset(photo) else { throw Failure("No visible image in Outline") }
    try key(11, .maskCommand, name: "Command-B")
    try key(34, .maskCommand, name: "Command-I")
    pause(0.45)
    guard let bar = bounds(path), let summary = bounds(count),
          appKitControls()["search_files"] == nil && selectedPage(appKitControls()) == nil else {
        throw Failure("Expected both panes to be hidden")
    }
    let leftInset = bar.minX - area.minX, rightInset = area.maxX - summary.maxX
    try key(11, .maskCommand, name: "Command-B")
    try key(34, .maskCommand, name: "Command-I")
    pause(0.45)
    func measure(_ name: String, _ left: CGFloat?, _ right: CGFloat?, page: String? = "Overview") throws -> [Int] {
        guard let rect = bounds(win), let start = bounds(path), let end = bounds(count) else {
            throw Failure("Lost the pane frames")
        }
        let files = start.minX - rect.minX - leftInset, info = rect.maxX - end.maxX - rightInset
        let archive = rect.width - files - info
        let widths = [files, archive, info].map { Int($0.rounded()) }
        keyLog.append("\(name) widths \(widths)")
        let controls = appKitControls()
        try require(active(win) && archive >= 279 && files >= 0 && info >= 0 &&
                    abs(files - (left ?? files)) <= 1 && abs(info - (right ?? info)) <= 1 &&
                    (controls["search_files"] != nil) == (files > 0) && selectedPage(controls) == page &&
                    offset(photo) == initial && selectedArchiveLabels() == [photo], "\(name) changed the panes or selection")
        capture(name, frame: rect)
        return widths
    }
    func drag(left: Bool, from: CGFloat, distances: [CGFloat], held: ((Int) throws -> Void)? = nil) throws {
        guard active(win), sheets().isEmpty, bounds(win) == area else { throw Failure("Lost the document") }
        var distance = from
        func event(_ type: CGEventType) throws {
            let at = CGPoint(x: left ? area.minX + distance : area.maxX - distance, y: area.minY + 76)
            guard area.contains(at), let mouse = CGEvent(mouseEventSource: eventSource, mouseType: type,
                 mouseCursorPosition: at, mouseButton: .left) else { throw Failure("Could not drag the divider") }
            mouse.setIntegerValueField(.mouseEventClickState, value: 1)
            mouse.post(tap: .cghidEventTap)
            pause(0.18)
        }
        try event(.mouseMoved)
        try event(.leftMouseDown)
        defer { try? event(.leftMouseUp) }
        for (index, point) in distances.enumerated() {
            distance = point
            try event(.leftMouseDragged)
            try held?(index)
        }
    }
    try step("M01 and M02 resize, collapse, reverse and restore Files") {
        let start = try measure("M01-start", 197, 360)
        try drag(left: true, from: CGFloat(start[0]), distances: [236, 313])
        let wide = try measure("M01", 313, 360)
        try drag(left: true, from: CGFloat(wide[0]), distances: [125, 64, 190, 64]) { index in
            if index == 1 { _ = try measure("M02", 0, 360) }
            if index == 2 { _ = try measure("M02-reversed", 190, 360) }
        }
        _ = try measure("M02-released", 0, 360)
        try key(11, .maskCommand, name: "Command-B")
        pause(0.45)
        let restored = try measure("M02-restored", 313, 360)
        try require(restored == wide, "Command-B lost the starting width")
        return ["start": start, "wide": wide, "restored": restored]
    }
    try step("M05 narrow the window without replacing the pane preferences") {
        _ = try sizeWorkspace(compact: true)
        let small = try measure("M05", nil, nil)
        try require(small[0] > 0 && small[2] > 0 && small[0] + small[2] < 673, "Neither pane was clamped")
        func scrollToHeader(_ heading: String) throws -> Bool {
            guard let list = contentsList().flatMap(bounds), active(win) else { throw Failure("No Outline") }
            let point = CGPoint(x: list.midX, y: list.midY)
            guard let frame = bounds(win), frame.contains(point), sheets().isEmpty,
                  let move = CGEvent(mouseEventSource: eventSource, mouseType: .mouseMoved,
                                     mouseCursorPosition: point, mouseButton: .left) else {
                throw Failure("No pointer for the horizontal scroll")
            }
            move.post(tap: .cghidEventTap)
            pause(0.2)
            for _ in 0..<8 {
                guard let wheel = CGEvent(scrollWheelEvent2Source: eventSource, units: .pixel,
                                          wheelCount: 2, wheel1: 0, wheel2: heading == "Ratio" ? -120 : 120, wheel3: 0) else {
                    throw Failure("No horizontal scroll event")
                }
                wheel.location = point
                wheel.post(tap: .cghidEventTap)
                pause(0.12)
            }
            pause(0.45)
            // AccessKit retains a one-point line for offscreen VoiceOver targets (#717).
            let cells = descendants(win).compactMap { node -> String? in
                guard text(node, "AXRole") == "AXCell", let box = bounds(node), box.width > 1,
                      box.minX >= list.minX - 1, box.maxX <= list.maxX + 1 else { return nil }
                if label(node) == heading && box.width < 40 { return nil }
                return label(node)
            }
            keyLog.append("Visible headers " + cells.joined(separator: ", "))
            capture("M05-" + heading, frame: frame)
            return cells.contains(heading) && !cells.contains(heading == "Ratio" ? "Name" : "Ratio")
        }
        try require(scrollToHeader("Ratio") && scrollToHeader("Name"), "Horizontal scrolling did not reach both ends")
        _ = try sizeWorkspace(compact: false)
        let restored = try measure("M05-restored", 313, 360)
        return ["compact": small, "restored": restored]
    }
    try step("M03 restore the Inspector size and page independently") {
        try drag(left: true, from: 313, distances: [250, 197])
        try drag(left: false, from: 360, distances: [314, 287])
        let first = try measure("M03", 197, 287)
        _ = try chooseInspectorPage("Information")
        _ = try awaitState("Information was not selected") { selectedPage(appKitControls()) == "Information" ? true : nil }
        try drag(left: false, from: CGFloat(first[2]), distances: [110, 285, 110]) { index in
            if index == 0 { _ = try measure("M03-held", 197, 0, page: nil) }
            if index == 1 { _ = try measure("M03-reversed", 197, 285, page: "Information") }
        }
        _ = try measure("M03-released", 197, 0, page: nil)
        try key(34, .maskCommand, name: "Command-I")
        pause(0.45)
        let restored = try measure("M03-restored", 197, 287, page: "Information")
        try require(restored == first && Data(contentsOf: source) == before, "The original layout or ZIP changed")
        return ["start": first, "restored": restored]
    }
    try step("M01 keep a scrolled Outline and its keyboard lead while widening Files") {
        try clickArchiveRow("Survey")
        try key(Key.down, .maskCommand, name: "Command-Down")
        _ = try awaitState("Could not enter Survey") {
            shown("00.txt") && !shown("README.txt") && selectedArchiveLabels().isEmpty ? true : nil
        }
        try key(Key.up, name: "Up from an empty selection")
        _ = try awaitState("Could not reach the end of Survey") { isSelected("79.txt") ? true : nil }
        for _ in 0..<7 { try key(Key.up, name: "Up") }
        let name = "72.txt"
        func scrolled() -> CGFloat? {
            guard focused().flatMap(label) == name, selectedArchiveLabels() == [name],
                  offset("00.txt") == nil, offset("79.txt") != nil else { return nil }
            return offset(name)
        }
        let y = try awaitState("Expected a visible lead near the end") { scrolled() }
        let visible = rowOrder()
        capture("M01-scrolled", frame: area)
        try drag(left: true, from: 197, distances: [250, 313])
        guard let after = scrolled(), abs(after - y) <= 1, rowOrder() == visible,
              let start = bounds(path), abs(start.minX - area.minX - leftInset - 313) <= 1 else {
            throw Failure("Widening Files changed the scrolled rows or their keyboard lead")
        }
        capture("M01-widened", frame: area)
        try key(Key.up, name: "Up from the same lead")
        _ = try awaitState("Up did not continue from the same lead") { isSelected("71.txt") ? true : nil }
        try require(Data(contentsOf: source) == before, "The source ZIP changed")
        return ["lead": name, "before_y": y, "after_y": after, "next": "71.txt"]
    }
    report["untouched"] = true
}

// C01–C03. Compare the saved member with an independent ZIP reader.
func checkWorkspaceChecksum() throws {
    let source = try startFieldNotes(range: false)
    let before = try Data(contentsOf: source)
    let name = "Alpine lake.png"
    try sizeWorkflowDocument()
    guard let win = archiveWindow(), let area = bounds(win),
          let digest = try zipEntries(source)["Illustrations/" + name], digest.count == 64 else {
        throw Failure("No document or saved member")
    }
    let stored = try python("""
    import struct, sys, zipfile
    with zipfile.ZipFile(sys.argv[1]) as archive:
        info = archive.getinfo(sys.argv[2])
        data = archive.read(info)
        assert data[12:16] == b"IHDR"
        width, height = struct.unpack(">II", data[16:24])
        print(f"{info.CRC:08x}|{width} × {height}")
    """, [source.path, "Illustrations/" + name]).components(separatedBy: "|")
    guard stored.count == 2, stored[0].count == 8 else { throw Failure("No CRC or PNG dimensions") }
    func control(_ role: String, _ title: String, enabled: Bool = true) -> AXUIElement? {
        descendants(win).first { node in
            text(node, "AXRole") == role && label(node) == title &&
                ["1", "true"].contains(text(node, "AXEnabled") ?? "") == enabled
        }
    }
    func press(_ node: AXUIElement, _ name: String) throws {
        keyLog.append("AXPress (" + name + ")")
        try require(AXUIElementPerformAction(node, "AXPress" as CFString) == .success, "Could not press " + name)
    }
    try step("C01 select SHA-256 for a saved member") {
        _ = try chooseInspectorPage("Information")
        let picker = try awaitState("Expected recorded CRC32") {
            guard let item = control("AXPopUpButton", "Checksum algorithm"), text(item, "AXValue") == "CRC32" else {
                return nil as AXUIElement?
            }
            return item
        }
        capture("C01-recorded", frame: area)
        let board = NSPasteboard.general
        board.clearContents()
        guard let copy = control("AXButton", "Copy CRC32") else { throw Failure("No CRC32 copy button") }
        try press(copy, "Copy CRC32")
        _ = try awaitState("The recorded CRC did not reach the pasteboard and the status bar") {
            board.string(forType: .string) == stored[0] &&
                children(win).contains { label($0) == "CRC32 copied" } ? true : nil
        }
        try press(picker, "Checksum algorithm")
        pause(0.35)
        capture("C01-menu", frame: area)
        guard let rect = bounds(picker) else { throw Failure("No picker frame") }
        let menu = try awaitState("Missing the checksum menu") {
            contextMenu(at: CGPoint(x: rect.minX, y: rect.maxY))
        }
        let items = children(menu)
        try require(items.compactMap { text($0, "AXTitle") } == ["CRC32", "SHA-256"], "Unexpected algorithms")
        _ = try moveHighlight(to: "SHA-256", key: Key.down, name: "Down to SHA-256") { children(menu) }
        try key(Key.returnKey, name: "Return (SHA-256)")
        _ = try awaitState("No SHA-256 computation control") {
            guard text(picker, "AXValue") == "SHA-256", control("AXButton", "Compute") != nil,
                  control("AXButton", "Copy SHA-256", enabled: false) != nil else { return nil as Bool? }
            return true
        }
        let values = formText(win)
        let fields = ["Recorded CRC32", stored[0], "Dimensions", stored[1],
                      "Reads the complete saved file."]
        try require(fields.allSatisfy(values.contains), "Missing values in Information: " +
                    fields.filter { !values.contains($0) }.joined(separator: ", "))
        capture("C01", frame: area)
        return ["member": name, "dimensions": stored[1], "recorded_crc": stored[0]]
    }
    try step("C02 and C03 compute and copy the full SHA-256") {
        guard let compute = control("AXButton", "Compute") else { throw Failure("No Compute button") }
        try press(compute, "Compute")
        let copy = try awaitState("No verified checksum") { control("AXButton", "Copy SHA-256") }
        capture("C02-result", frame: area)
        let board = NSPasteboard.general
        board.clearContents()
        try press(copy, "Copy SHA-256")
        _ = try awaitState("The clipboard did not receive exactly 64 hexadecimal digits") {
            board.string(forType: .string) == digest ? true : nil
        }
        keyLog.append("Verified 64 digits")
        _ = try awaitState("No confirmed SHA-256 copy notice", timeout: 3) {
            children(win).contains { label($0) == "SHA-256 copied" } ? true : nil
        }
        capture("C03", frame: area)
        try require(selectedArchiveLabels() == [name] && Data(contentsOf: source) == before,
                    "The selection or original ZIP changed")
        return ["verified_digits": digest.count]
    }
    try step("C19 inspect the original filename and open the interpretation review") {
        let path = "Illustrations/" + name
        let rows = try python("""
        import struct, sys, zipfile
        with zipfile.ZipFile(sys.argv[1]) as archive:
            info = archive.getinfo(sys.argv[2])
            with open(sys.argv[1], "rb") as f:
                f.seek(info.header_offset)
                header = f.read(30)
                assert header[:4] == b"PK\\x03\\x04"
                data = f.read(struct.unpack_from("<H", header, 26)[0])
            assert data == sys.argv[2].encode()
            print("|".join(data[i:i+10].hex(" ").upper() for i in range(0, len(data), 10)))
        """, [source.path, path]).components(separatedBy: "|")
        func find(_ id: String) -> AXUIElement? {
            descendants(win).first { text($0, "AXIdentifier") == "ArcForge." + id &&
                ["1","true"].contains(text($0, "AXEnabled") ?? "") }
        }
        let point = CGPoint(x: area.maxX - 115, y: area.midY)
        guard active(win), area.contains(point), sheets().isEmpty,
              let move = CGEvent(mouseEventSource: eventSource, mouseType: .mouseMoved,
                   mouseCursorPosition: point, mouseButton: .left) else { throw Failure("No Inspector") }
        move.post(tap: .cghidEventTap)
        pause(0.25)
        func scroll(_ amount: Int32) throws {
            guard active(win), sheets().isEmpty,
                  let wheel = CGEvent(scrollWheelEvent2Source: eventSource, units: .pixel,
                                      wheelCount: 1, wheel1: amount, wheel2: 0, wheel3: 0) else {
                throw Failure("No Inspector scroll event")
            }
            wheel.location = point
            wheel.post(tap: .cghidEventTap)
            pause(0.5)
        }
        try scroll(-180)
        let toggle = try awaitState("Missing the metadata disclosure") { find("InspectorMetadata") }
        try require(find("InspectorEncoding") == nil, "The encoding button appeared before disclosure")
        try press(toggle, "Filename and Archive Metadata")
        try scroll(-130)
        let review = try awaitState("Missing the saved path, filename bytes or encoding button") {
            let fields = formText(win)
            guard fields.contains(path), fields.contains("Original filename bytes"),
                  rows.allSatisfy(fields.contains) else { return nil as AXUIElement? }
            return find("InspectorEncoding")
        }
        capture("C19", frame: area)
        func checkReview() throws {
            _ = try awaitState("The encoding sheet did not show the original name and bytes") {
                guard let form = sheet(withButton: ["Apply"]), buttons(form).contains("Cancel") else { return nil as Bool? }
                let content = formText(form).joined(separator: "\n")
                return content.contains("Filename Encoding") && content.contains("Current: " + path)
                    && content.contains("Central directory bytes: " + rows.joined(separator: " ")) ? true : nil
            }
        }
        // AppKit can run the modal review before AXPress returns. Never repeat the press.
        keyLog.append("AXPress (Filename Encoding…)")
        let result = AXUIElementPerformAction(review, "AXPress" as CFString)
        try require([.success, .cannotComplete, .failure].contains(result), "Encoding action failed (\(result.rawValue))")
        try checkReview()
        capture("C19-review", frame: area)
        try key(Key.escape, name: "Escape (Filename Encoding)")
        _ = try awaitState("The archive did not return after review") {
            archiveHasKeyboard() && sheets().isEmpty && selectedArchiveLabels() == [name] ? true : nil
        }
        try key(14, [.maskCommand, .maskShift], name: "Shift-Command-E")
        try checkReview()
        try key(Key.escape, name: "Escape (Filename Encoding)")
        _ = try awaitState("The original selection or ZIP changed") {
            archiveHasKeyboard() && sheets().isEmpty && selectedArchiveLabels() == [name] ? true : nil
        }
        try require(try Data(contentsOf: source) == before, "Reviewing the name wrote to the ZIP")
        return ["path": path, "original_bytes": rows.joined(separator: " "), "reviews_canceled": 2]
    }
    try step("C29 open the selected image from the focused Inspector button") {
        _ = try chooseInspectorPage("Overview")
        func sameImage() -> Bool {
            active(win) && sheets().isEmpty && selectedArchiveLabels() == [name]
        }
        func focusedPreviewButton() -> Bool {
            guard sameImage(), let node = focused(), let box = bounds(node) else { return false }
            return text(node, "AXRole") == "AXButton" && label(node) == "Open Preview Window"
                && area.contains(box) && box.width > 1 && box.height > 1
        }
        _ = try awaitState("Overview did not return to Alpine lake.png") {
            sameImage() && archiveHasKeyboard() && selectedPage(appKitControls()) == "Overview" ? true : nil
        }
        // Review can leave the keyboard in the Inspector. Start at the selected archive row.
        try clickArchiveRow(name)
        _ = try awaitState("The selected image did not take focus") {
            sameImage() && focusPlace() == "archive list" ? true : nil
        }
        try key(Key.right, [.maskAlternate,.maskCommand], name: "Option-Command-Right")
        _ = try awaitState("Missing Inspector group") { focusPlace() == "AXGroup: Inspector" ? true : nil }
        try key(Key.tab, name: "Tab (Overview)")
        _ = try awaitState("Tab did not reach Overview") {
            sameImage() && focusPlace() == "AXRadioButton: Overview" ? true : nil
        }
        try key(Key.tab, name: "Tab (Open Preview Window)")
        _ = try awaitState("No labeled preview button") { focusedPreviewButton() ? true : nil }
        capture("C29", frame: area)
        try key(Key.returnKey, name: "Return (Open Preview Window)")
        let preview = try awaitState("Return did not open the selected image", timeout: 12) {
            guard let current = element(appElement, "AXFocusedWindow"), !CFEqual(current, win),
                  text(current, "AXTitle") == name + " — Preview" else { return nil as AXUIElement? }
            return current
        }
        // C29 can display a spinner after the title is already correct.
        // Require the pixels of the selected fixture before closing.
        guard let sampler = environment["REPLAY_PREVIEW_PIXELS"] else {
            throw Failure("Pass the compiled workspace pixel checker in REPLAY_PREVIEW_PIXELS")
        }
        let started = Date()
        var attempts = 0
        _ = try awaitState("The preview did not render the Alpine lake color grid", timeout: 15, interval: 0.3) {
            guard foreground(), let front = element(appElement, "AXFocusedWindow"), CFEqual(front, preview),
                  text(front, "AXTitle") == name + " — Preview", let frame = bounds(front),
                  selectedArchiveLabels() == [name] else { return nil as Bool? }
            let count = frames.count
            capture("C29-preview", frame: frame)
            guard frames.count == count + 1 else { return nil }
            attempts += 1
            let check = Process()
            check.executableURL = URL(fileURLWithPath: sampler)
            check.arguments = [output.path, "--checksum"]
            check.standardError = FileHandle.nullDevice
            if (try? check.run()) != nil {
                check.waitUntilExit()
                if check.terminationStatus == 0 { return true }
            }
            frames.removeLast()
            return nil
        }
        report["image_samples"] = attempts
        report["image_seconds"] = Date().timeIntervalSince(started)
        try key(Key.escape, name: "Escape (Preview)")
        _ = try awaitState("Closing the image did not return to its button") {
            focusedPreviewButton() && !children(appElement, "AXWindows").contains { CFEqual($0, preview) } ? true : nil
        }
        try key(Key.tab, name: "Tab (next control)")
        _ = try awaitState("Tab did not leave Preview or changed the selected member") {
            sameImage() && focused() != nil && !focusedPreviewButton() ? true : nil
        }
        try require(try Data(contentsOf: source) == before, "Previewing the image changed its archive")
        return ["member": name, "opened_with_return": true, "tab_advanced": true]
    }
    report["untouched"] = true
}

// C04–C07, C15 and C27. Read every clipboard reference from the original ZIP.
func checkWorkspaceReading() throws {
    let source = fixtures.deletingLastPathComponent().appendingPathComponent("Survey.zip")
    let name = "Notes.txt"
    let manager = FileManager.default
    let expected = try python("""
    import hashlib, sys, zipfile
    data = ("Field notes · Dolomites\\n" + "".join(
        f"{i:04d}  The lake was still before dawn. The first light reached the west ridge.\\n"
        for i in range(1152)) + "End of the field notes.").encode()
    with zipfile.ZipFile(sys.argv[1], "x") as archive:
        archive.writestr("Notes.txt", data)
        archive.writestr("Other.txt", "Another selected file.")
        archive.writestr("README.md", "# Field notes\\n\\nThe prints are in Illustrations.\\n\\n"
                        "[Notes](https://fixture.invalid/)\\n\\n<script>Hidden script</script>\\n")
        archive.writestr("Profile.dat", bytes.fromhex("ff 00 80 7f") + bytes(range(256)) * 164)
        with zipfile.ZipFile(sys.argv[2]) as notes:
            archive.writestr("Overview.pdf", notes.read("Documents/Boarding passes.pdf"))
            picture = notes.read("Illustrations/Alpine lake.png")
            archive.writestr("Lake.png", picture[:len(picture)//2])
        archive.writestr("Partial.pdf", b"%PDF-1.4\\n1 0 obj\\n<< /Type /Catalog")
    with zipfile.ZipFile(sys.argv[1]) as archive:
        assert archive.testzip() is None
        data = archive.read("Notes.txt")
    print(hashlib.sha256(data).hexdigest(),
          len(data), f"{(len(data)-1)//8*8:08x}  {data[(len(data)-1)//8*8:].hex(' ')}", sep="|")
    """, [source.path, fixtures.appendingPathComponent("Field notes.zip").path]).components(separatedBy: "|")
    guard expected.count == 3, let count = Int(expected[1]), count > 65536 else { throw Failure("Invalid notes") }
    func hexDigest(_ member: String) throws -> String {
        try python("""
        import hashlib, sys, zipfile
        with zipfile.ZipFile(sys.argv[1]) as archive:
            data = archive.read(sys.argv[2])
        rows = []
        for offset in range(0, len(data), 16):
            raw = data[offset:offset+16]
            chars = "".join(chr(b) if 32 <= b < 127 else "." for b in raw)
            rows.append(f"{offset:08x}  {raw.hex(' '):49s}" + chars)
        print(hashlib.sha256("\\n".join(rows).encode()).hexdigest())
        """, [source.path, member])
    }
    let listing = try hexDigest(name)
    let before = try Data(contentsOf: source)
    try manager.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and pointer input with AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    try start(source, showing: [name, "Other.txt"])
    try sizeWorkflowDocument()
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("No document") }
    func preview() -> AXUIElement? {
        guard let current = element(appElement, "AXFocusedWindow"), foreground(),
              text(current, "AXTitle") == name + " — Preview" else { return nil }
        return current
    }
    func copy(_ digest: String, from button: AXUIElement? = nil) throws {
        let board = NSPasteboard.general
        board.clearContents()
        if let button {
            keyLog.append("AXPress (Copy All Hex)")
            try require(AXUIElementPerformAction(button, "AXPress" as CFString) == .success, "Copy All Hex failed")
        } else {
            try key(0, .maskCommand, name: "Command-A in Preview")
            try key(8, .maskCommand, name: "Command-C in Preview")
        }
        let value = try awaitState("The preview did not publish the selection") { board.string(forType: .string) }
        let copyURL = source.deletingLastPathComponent().appendingPathComponent("clipboard.txt")
        try Data(value.utf8).write(to: copyURL, options: .withoutOverwriting)
        let hash = try python("import hashlib,sys; print(hashlib.sha256(open(sys.argv[1], 'rb').read()).hexdigest())", [copyURL.path])
        try manager.removeItem(at: copyURL)
        try require(hash == digest, "The preview copied a different representation (\(value.utf8.count) bytes)")
    }
    try step("C04 open the selected text file from Hex") {
        try clickArchiveRow(name)
        _ = try chooseInspectorPage("Hex")
        _ = try awaitState("Missing the first byte offset") {
            formText(win).contains { $0.hasPrefix("00000000  46 69 65") } ? true : nil
        }
        capture("C04", frame: area)
        let button = try awaitState("Missing Copy All Hex") {
            descendants(win).first { text($0, "AXRole") == "AXButton" && label($0) == "Copy All Hex" }
        }
        try copy(listing, from: button)
        _ = try awaitState("No confirmed Hex copy notice", timeout: 3) {
            children(win).contains { label($0) == "Hex copied" } ? true : nil
        }
        guard let rect = bounds(button), active(win), sheets().isEmpty else { throw Failure("No Hex control") }
        let point = CGPoint(x: rect.midX, y: area.midY)
        guard area.contains(point), let move = CGEvent(mouseEventSource: eventSource, mouseType: .mouseMoved,
                   mouseCursorPosition: point, mouseButton: .left) else { throw Failure("No pointer for Hex") }
        move.post(tap: .cghidEventTap)
        pause(0.2)
        for _ in 0..<4 {
            guard let wheel = CGEvent(scrollWheelEvent2Source: eventSource, units: .pixel,
                                      wheelCount: 1, wheel1: -100000, wheel2: 0, wheel3: 0) else {
                throw Failure("No vertical scroll event")
            }
            wheel.location = point
            wheel.post(tap: .cghidEventTap)
            pause(0.1)
        }
        _ = try awaitState("The last offset or bytes are missing") {
            formText(win).contains(expected[2]) ? true : nil
        }
        capture("C04-end", frame: area)
        try key(Key.space, name: "Space in Hex")
        let viewer = try awaitState("Missing the Hex window") { preview() }
        capture("C04-window", frame: bounds(viewer))
        try copy(listing)
        try key(Key.escape, name: "Escape in Preview")
        _ = try awaitState("The document did not keep its selection") {
            archiveHasKeyboard() && selectedArchiveLabels() == [name] ? true : nil
        }
        return ["member": name, "last_offset": String(expected[2].prefix(8)), "verified_copies": 2]
    }
    try step("C05 select Overview and read past the highlighting budget") {
        _ = try chooseInspectorPage("Overview")
        _ = try awaitState("Missing UTF-8 text") {
            formText(win).contains("Field notes · Dolomites") ? true : nil
        }
        capture("C05", frame: area)
        try key(Key.space, name: "Space in Overview")
        let viewer = try awaitState("Missing the text window") { preview() }
        capture("C05-window", frame: bounds(viewer))
        try copy(expected[0])
        try key(Key.escape, name: "Escape in Preview")
        _ = try awaitState("No return to the archive") { archiveHasKeyboard() ? true : nil }
        try clickArchiveRow("Other.txt")
        _ = try awaitState("The new selection did not replace the text") {
            let values = formText(win)
            return values.contains("Another selected file.") && !values.contains("Field notes · Dolomites") &&
                selectedArchiveLabels() == ["Other.txt"] ? true : nil
        }
        try require(try Data(contentsOf: source) == before, "The ZIP changed")
        return ["bytes": count, "selected": "Other.txt"]
    }
    func clickInInspector(_ title: String) throws {
        let point = try awaitState("No visible Inspector control " + title) { () -> CGPoint? in
            guard active(win), sheets().isEmpty else { return nil }
            let matches = descendants(win).compactMap { node -> CGRect? in
                guard label(node) == title, let rect = bounds(node), rect.midX > area.midX,
                      area.contains(rect), rect.width > 2, rect.height > 2 else { return nil }
                return rect
            }
            guard let box = matches.first else { return nil }
            return CGPoint(x: box.midX, y: box.midY)
        }
        keyLog.append("Click " + title)
        try clickArchive(point)
    }
    func verifyHex(_ member: String, _ prefix: String, _ scene: String) throws {
        let button = try awaitState("Missing the original bytes of " + member) { () -> AXUIElement? in
            guard active(win), selectedArchiveLabels() == [member], selectedPage(appKitControls()) == "Hex",
                  formText(win).contains(where: { $0.hasPrefix("00000000  " + prefix) }) else { return nil }
            return descendants(win).first { text($0, "AXRole") == "AXButton" && label($0) == "Copy All Hex" }
        }
        capture(scene, frame: area)
        try copy(hexDigest(member), from: button)
        _ = try chooseInspectorPage("Overview")
    }
    try step("C27 compare the binary fallback with the saved bytes in Hex") {
        let member = "Profile.dat"
        try clickArchiveRow(member)
        _ = try awaitState("No binary fallback") {
            active(win) && selectedArchiveLabels() == [member] &&
                formText(win).contains("Data verified · No visual preview") ? true : nil
        }
        capture("C27", frame: area)
        try clickInInspector("View in Hex")
        try verifyHex(member, "ff 00 80 7f", "C27-hex")
        return ["member": member, "hex_verified": true]
    }
    try step("C06 inspect a verified PDF and keep the original bytes on a renderer error") {
        let member = "Overview.pdf"
        try clickArchiveRow(member)
        _ = try awaitState("The PDF did not reach Overview") {
            selectedArchiveLabels() == [member] && selectedPage(appKitControls()) == "Overview" ? true : nil
        }
        _ = try awaitState("The Mac reader did not receive the PDF page order and the missing page") {
            let values = formText(win)
            return values.contains("Page 1 of 3")
                && values.contains(where: { $0.hasPrefix("Page 2 of 3 · This page cannot be shown.") })
                && values.contains("Page 3 of 3") ? true : nil
        }
        capture("C06", frame: area)
        _ = try chooseInspectorPage("Hex")
        try verifyHex(member, "25 50 44 46", "C06-hex")
        let damaged = "Partial.pdf"
        try clickArchiveRow(damaged)
        _ = try awaitState("Missing renderer message or Hex action for the incomplete PDF") {
            let values = formText(win)
            return active(win) && selectedArchiveLabels() == [damaged] && values.contains("View in Hex")
                && values.contains(where: { $0.hasPrefix("The PDF ") }) ? true : nil
        }
        capture("C06-error", frame: area)
        try clickInInspector("View in Hex")
        try verifyHex(damaged, "25 50 44 46", "C06-error-hex")
        try require(try Data(contentsOf: source) == before, "Reading changed the ZIP")
        return ["member": member, "incomplete": damaged, "hex_verified": 2]
    }
    try step("C07 inspect rendered Markdown and its source") {
        let member = "README.md"
        try clickArchiveRow(member)
        _ = try awaitState("No inert Markdown view") {
            let values = formText(win)
            return active(win) && selectedArchiveLabels() == [member] &&
                values.contains("Rendered") && values.contains("Text (UTF-8)") &&
                values.contains("Field notes") && values.contains("The prints are in Illustrations.") && !values.contains(where: {
                    $0.contains("# Field notes") || $0.contains("fixture.invalid") || $0.contains("Hidden script")
                }) ? true : nil
        }
        capture("C07", frame: area)
        try clickInInspector("Text (UTF-8)")
        _ = try awaitState("Missing original Markdown") {
            let values = formText(win)
            return values.contains(where: { $0.contains("# Field notes") }) && values.contains(where: { $0.contains("fixture.invalid") })
                ? true : nil
        }
        capture("C07-source", frame: area)
        _ = try chooseInspectorPage("Hex")
        try verifyHex(member, "23 20 46 69", "C07-hex")
        try require(try Data(contentsOf: source) == before, "Reading Markdown changed the ZIP")
        return ["member": member, "source_visible": true, "hex_verified": true]
    }
    try step("C15 keep a partial picture and all the stored bytes") {
        let member = "Lake.png"
        // The compressed midpoint depends on zlib. Count complete
        // scanlines independently in the single IDAT from our RGB study.
        let missing = try python("""
        import struct, sys, zipfile, zlib
        with zipfile.ZipFile(sys.argv[1]) as archive:
            data = archive.read("Lake.png")
        assert struct.unpack(">IIBBBBB", data[16:29]) == (960,640,8,2,0,0,0)
        assert data[37:41] == b"IDAT" and len(data) < 41 + int.from_bytes(data[33:37], "big")
        stream = zlib.decompressobj()
        rows = len(stream.decompress(data[41:])) // (1 + 3 * 960)
        assert not stream.eof and 238 < rows < 390
        print(640 - rows)
        """, [source.path])
        try clickArchiveRow(member)
        let note = try awaitState("Missing an explanation for the partial image") { () -> String? in
            guard active(win), selectedArchiveLabels() == [member],
                  selectedPage(appKitControls()) == "Overview" else { return nil }
            return formText(win).first { $0.hasPrefix("The file ends too early: ") && $0.hasSuffix(" rows are missing.") }
        }
        try require(note == "The file ends too early: \(missing) rows are missing.", "Wrong missing row count")
        capture("C15", frame: area)
        _ = try chooseInspectorPage("Hex")
        _ = try awaitState("The checked partial image lost its verification") {
            formText(win).contains { $0.hasSuffix(" bytes · Data verified") } ? true : nil
        }
        try verifyHex(member, "89 50 4e 47", "C15-hex")
        try require(try Data(contentsOf: source) == before, "Reading the partial image changed the ZIP")
        return ["member": member, "note": note, "missing_rows": Int(missing) ?? 0, "hex_verified": true]
    }
    report["untouched"] = true
}

// C08–C09 and C12–C14. Use data that takes long enough to interrupt,
// and verify the contents and lifetime of the prepared member.
func checkWorkspaceBudgets() throws {
    let source = fixtures.deletingLastPathComponent().appendingPathComponent("Surveys.zip")
    let name = "Stations.csv"
    let hash = """
    import hashlib, sys
    sha = hashlib.sha256()
    with open(sys.argv[1], "rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            sha.update(chunk)
    print(sha.hexdigest())
    """
    let before = try python("""
    import zipfile, sys
    with zipfile.ZipFile(sys.argv[1], "x") as archive:
        block = b"Station,Latitude,Elevation\\n".ljust(64, b" ")
        block += b"".join(f"{i:05d},48.9931,1234.5".ljust(63).encode()+b"\\n" for i in range(16383))
        assert len(block) == 1024 * 1024
        with archive.open(zipfile.ZipInfo("Index.csv"), "w") as out:
            for i in range(180):
                out.write(block)
        archive.writestr("Notes.txt", "The next selection.")
        import random
        rng = random.Random(144)
        digits = bytes(48 + i % 10 for i in range(256))
        log = zipfile.ZipInfo("Survey.log")
        log.compress_type = zipfile.ZIP_BZIP2
        with archive.open(log, "w") as out:
            for _ in range(144):
                out.write(block[:64])
                out.write(rng.randbytes(1024 * 1024 - 64).translate(digits))
        station = zipfile.ZipInfo("Stations.csv")
        station.compress_type = zipfile.ZIP_BZIP2
        with archive.open(station, "w") as out:
            for i in range(42):
                out.write(block[:64])
                out.write(b"".join(rng.randbytes(63).translate(digits) + b"\\n" for _ in range(16383)))
    """ + "\n" + hash, [source.path])
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and pointer input with accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    try start(source, showing: [name, "Index.csv", "Notes.txt"])
    try sizeWorkflowDocument()
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("No document") }
    func control(_ title: String, _ window: AXUIElement) -> AXUIElement? {
        descendants(window).first { (label($0) == title || text($0, "AXValue") == title)
            && (bounds($0)?.width ?? 0) > 2 }
    }
    func activate(_ title: String, _ window: AXUIElement) throws {
        let button = try awaitState("Missing " + title, interval: 0.05) { control(title, window) }
        keyLog.append("AXPress (" + title + ")")
        try require(AXUIElementPerformAction(button, "AXPress" as CFString) == .success, title + " failed")
    }
    func close(_ member: String) throws {
        try key(Key.escape, name: "Escape (Preview)")
        _ = try awaitState("Missing original row after Preview") {
            active(win) && selectedArchiveLabels() == [member] ? true : nil
        }
    }
    func viewer(_ member: String) throws -> AXUIElement {
        try awaitState("Missing preview for " + member) {
            guard let window = element(appElement, "AXFocusedWindow"), foreground(),
                  text(window, "AXTitle") == member + " — Preview" else { return nil as AXUIElement? }
            return window
        }
    }
    try step("C12 offer ranged access to 180 MiB") {
        try clickArchiveRow("Index.csv")
        _ = try awaitState("Missing explicit page offer") {
            let values = formText(win)
            return values.contains("4 KiB per page · Checksum unchecked") &&
                values.contains("Open Paged Preview") && values.contains("File size: 180.0 MiB (188,743,680 bytes)") &&
                selectedArchiveLabels() == ["Index.csv"] && !values.contains("Stop") ? true : nil
        }
        capture("C12", frame: area)
        return ["member": "Index.csv", "bytes": 188743680]
    }
    try step("C13 compare Hex and Text on the second byte page") {
        let member = "Index.csv"
        try activate("Open Paged Preview", win)
        let panel = try viewer(member)
        let warning = "Partial preview · Checksum unchecked"
        func page(_ prefix: String) throws {
            _ = try awaitState("Missing offset " + prefix + " with an unchecked checksum") {
                let values = formText(panel)
                return values.contains(warning) && values.contains(where: { $0.hasPrefix(prefix) })
                    && !values.contains("Data verified") ? true : nil
            }
        }
        try page("00000000  53 74 61 74")
        capture("C13", frame: bounds(panel))
        try activate("Next", panel)
        try page("00001000  30 30 30 36 33")
        capture("C13-second", frame: bounds(panel))
        let hashes = try python("""
        import zipfile, hashlib, sys
        with zipfile.ZipFile(sys.argv[1]) as archive:
            with archive.open("Index.csv") as f:
                f.read(4096)
                page = f.read(4096)
        assert len(page) == 4096
        rows = []
        for i in range(0, 4096, 16):
            raw = page[i:i+16]
            chars = "".join(chr(b) if 32 <= b < 127 else "." for b in raw)
            rows.append(f"{4096+i:08x}  {raw.hex(' '):49s}" + chars)
        print(hashlib.sha256(page).hexdigest(), hashlib.sha256("\\n".join(rows).encode()).hexdigest())
        """, [source.path]).components(separatedBy: " ")
        try require(hashes.count == 2, "Missing reference text or Hex")
        func copyPage(_ expected: String) throws {
            let board = NSPasteboard.general
            board.clearContents()
            try activate("Copy Page", panel)
            let value = try awaitState("Copy Page did not write the pasteboard") { board.string(forType: .string) }
            let copy = source.deletingLastPathComponent().appendingPathComponent("page.txt")
            try Data(value.utf8).write(to: copy, options: .withoutOverwriting)
            try require(try python(hash, [copy.path]) == expected, "Unexpected page contents or offsets")
            try FileManager.default.removeItem(at: copy)
        }
        try copyPage(hashes[1])
        try activate("Text (UTF-8)", panel)
        try page("00063,48.9931")
        capture("C13-text", frame: bounds(panel))
        try copyPage(hashes[0])
        try close(member)
        return ["member": member, "page_bytes": 4096, "offset": 4096, "verified_copies": 2]
    }
    try step("C08 choose a file above the automatic budget") {
        try clickArchiveRow(name)
        _ = try awaitState("No offer to read a complete CSV") {
            let values = formText(win)
            return values.contains("Load Full Preview") && values.contains("File size: 42.0 MiB (44,040,192 bytes)") &&
                selectedArchiveLabels() == [name] && !values.contains("Stop") ? true : nil
        }
        capture("C08", frame: area)
        return ["member": name, "bytes": 44040192]
    }
    try step("C09 stop a complete read and retry") {
        try key(Key.right, [.maskAlternate, .maskCommand], name: "Option-Command-Right")
        let load = try awaitState("The Inspector did not take focus") {
            focusPlace() == "AXGroup: Inspector" ? control("Load Full Preview", win) : nil
        }
        guard let frame = bounds(load), area.contains(frame) else { throw Failure("No visible Load button") }
        keyLog.append("AXPress (Load Full Preview)")
        try require(AXUIElementPerformAction(load, "AXPress" as CFString) == .success, "Could not start the read")
        // A full tree traversal can outlast the read. Look near the leading
        // edge of Load and press only the live Stop button at this position.
        let stop = try awaitState("No Stop during the complete read", interval: 0.02) {
            for y in [frame.minY, frame.minY - 8, frame.minY + 8, frame.minY - 16] {
                var hit: AXUIElement?
                if AXUIElementCopyElementAtPosition(appElement, Float(frame.minX + 16), Float(y), &hit) == .success,
                   let hit, text(hit, "AXRole") == "AXButton", label(hit) == "Stop" { return hit }
            }
            return nil as AXUIElement?
        }
        capture("C09", frame: area)
        keyLog.append("AXPress (Stop)")
        try require(AXUIElementPerformAction(stop, "AXPress" as CFString) == .success, "Stop failed")
        _ = try awaitState("The workspace did not confirm cancellation") {
            formText(win).contains("Preview canceled.") ? true : nil
        }
        _ = try awaitState("Stop did not return to the original offer") {
            let values = formText(win)
            return values.contains("Load Full Preview") && !values.contains("Stop") &&
                selectedArchiveLabels() == [name] ? true : nil
        }
        let restored = try awaitState("Stop moved focus out of the Inspector") {
            focusPlace() == "AXGroup: Inspector" ? "Inspector" : nil
        }
        capture("C09-stopped", frame: area)
        try activate("Load Full Preview", win)
        _ = try awaitState("No CSV after retry", timeout: 60) {
            let values = formText(win)
            return values.contains("44040192 bytes · Data verified") && values.contains { $0.contains("Station,Latitude,Elevation") } ? true : nil
        }
        capture("C09-loaded", frame: area)
        try clickArchiveRow("Notes.txt")
        _ = try awaitState("The large preview survived a different selection") {
            let values = formText(win)
            return values.contains("The next selection.") && !values.contains(where: {
                $0.contains("Station,Latitude,Elevation") }) ? true : nil
        }
        return ["member": name, "stopped": true, "retried": true, "focus_after_stop": restored]
    }
    try step("C14 stop and retry a private preparation") {
        let member = "Survey.log"
        guard let directory = environment["TMPDIR"], directory.hasPrefix("/"),
              URL(fileURLWithPath: directory).lastPathComponent.hasPrefix("recovery.") else {
            throw Failure("Use an isolated temporary directory for the prepared copy")
        }
        let root = URL(fileURLWithPath: directory, isDirectory: true)
        func copies() throws -> [URL] {
            var failed = false
            guard let files = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil,
                errorHandler: { _, _ in failed = true; return false }) else {
                throw Failure("Unable to check temporary files")
            }
            var paths: [URL] = []
            while let path = files.nextObject() as? URL {
                if path.lastPathComponent == "preview" { paths.append(path) }
            }
            try require(!failed, "Could not inspect the scratch directory")
            return paths
        }
        func expectReleased() throws {
            _ = try awaitState("The private copy was not removed") { (try? copies().isEmpty) == true ? true : nil }
        }
        try clickArchiveRow(member)
        try activate("Open Paged Preview", win)
        let panel = try viewer(member)
        _ = try awaitState("Preparation did not wait for a separate action") { control("Prepare Paged Preview", panel) }
        try require(try copies().isEmpty, "A private copy existed before confirming")
        capture("C14-offer", frame: bounds(panel))
        try activate("Prepare Paged Preview", panel)
        _ = try awaitState("No incomplete copy", interval: 0.02) {
            guard let files = try? copies(), files.count == 1,
                  let size = try? files[0].resourceValues(forKeys: [.fileSizeKey]).fileSize,
                  size > 0, size < 150994944 else { return nil as Bool? }
            return true
        }
        _ = try awaitState("Unexpected controls during preparation", interval: 0.05) {
            let values = formText(panel)
            return values.contains("Stop") && !values.contains("Data verified")
                && !values.contains("Copy Page") ? true : nil
        }
        capture("C14", frame: bounds(panel))
        try activate("Stop", panel)
        _ = try awaitState("Missing the retry after Stop") { control("Prepare Paged Preview", panel) }
        try expectReleased()
        capture("C14-stopped", frame: bounds(panel))
        try activate("Prepare Paged Preview", panel)
        _ = try awaitState("Missing checked page after retry", timeout: 90) {
            let values = formText(panel)
            return values.contains("Data verified") && values.contains("Copy Page")
                && values.contains(where: { $0.hasPrefix("00000000  53 74 61 74") }) ? true : nil
        }
        let results = try copies()
        try require(results.count == 1, "One prepared member expected")
        let reference = try python("""
        import zipfile, hashlib, sys
        with zipfile.ZipFile(sys.argv[1]) as archive, archive.open("Survey.log") as f:
            sha = hashlib.sha256()
            for chunk in iter(lambda: f.read(1024 * 1024), b""):
                sha.update(chunk)
            print(sha.hexdigest())
        """, [source.path])
        let size = try results[0].resourceValues(forKeys: [.fileSizeKey]).fileSize
        let actual = try python(hash, [results[0].path])
        try require(size == 150994944 && actual == reference, "The prepared bytes differ from the archive")
        capture("C14-loaded", frame: bounds(panel))
        try close(member)
        try expectReleased()
        return ["member": member, "stopped": true, "released": true, "verified_bytes": 150994944]
    }
    try require(try python(hash, [source.path]) == before, "The ZIP changed")
    report["untouched"] = true
}

// J03. Resize by the header divider, reorder by drag and with native
// Settings, then check the visible order and width in a second process.
func checkWorkspaceColumns() throws {
    let source = try startFieldNotes(range: false)
    let before = try Data(contentsOf: source)
    let image = "Alpine lake.png"
    let original = ["Name", "Modified", "Size", "Kind", "Ratio"]
    let reordered = ["Name", "Size", "Modified", "Kind", "Ratio"]
    let hidden = original.filter { $0 != "Size" }
    report["input"] = "Quartz header drags and keyboard input"
    // The accessible heading excludes the four-point resize handles.
    func headers(_ expected: [String], width: CGFloat? = nil) throws -> [CGRect] {
        try awaitState("Expected \(expected) with the original selected image and manual width") {
            guard let window = archiveWindow(), active(window), sheets().isEmpty,
                  selectedArchiveLabels() == [image] else { return nil }
            let cells = descendants(window, limit: 1500).compactMap { node -> (String, CGRect)? in
                guard text(node, "AXRole") == "AXCell", let name = label(node),
                      original.contains(name), let box = bounds(node) else { return nil }
                return (name, box)
            }.sorted { $0.1.minX < $1.1.minX }
            guard cells.map({ $0.0 }) == expected else { return nil }
            if let width, let modified = expected.firstIndex(of: "Modified"),
               abs(cells[modified].1.width - width) > 1 { return nil }
            return cells.map { $0.1 }
        }
    }
    func drag(_ start: CGPoint, to x: CGFloat) throws {
        guard let owner = archiveWindow(), active(owner), let rect = bounds(owner),
              rect.contains(start), rect.contains(CGPoint(x: x, y: start.y)) else {
            throw Failure("Column drag left the active archive")
        }
        func mouseEvent(_ type: CGEventType, _ at: CGFloat) throws -> CGEvent {
            let point = CGPoint(x: at, y: start.y)
            guard let event = CGEvent(mouseEventSource: eventSource, mouseType: type,
                                      mouseCursorPosition: point, mouseButton: .left) else {
                throw Failure("Missing mouse event for column drag")
            }
            event.setIntegerValueField(.mouseEventClickState, value: 1)
            return event
        }
        let release = try mouseEvent(.leftMouseUp, x)
        try mouseEvent(.mouseMoved, start.x).post(tap: .cghidEventTap)
        pause(0.2)
        try mouseEvent(.leftMouseDown, start.x).post(tap: .cghidEventTap)
        defer { release.post(tap: .cghidEventTap) }
        pause(0.15)
        for i in 1...24 {
            let point = start.x + (x - start.x) * CGFloat(i) / 24
            try mouseEvent(.leftMouseDragged, point).post(tap: .cghidEventTap)
            pause(0.02)
        }
        pause(0.15)
    }
    var manual: CGFloat = 0
    var automatic: CGFloat = 0
    try step("J03 resize Modified and drag Size before it") {
        let first = try headers(original)
        automatic = first[1].width
        let divider = (first[1].maxX + first[2].minX) / 2
        try drag(CGPoint(x: divider, y: first[1].midY), to: divider - 22)
        let resized = try headers(original, width: first[1].width - 22)
        manual = resized[1].width
        try drag(CGPoint(x: resized[2].midX, y: resized[2].midY), to: resized[1].minX + 16)
        _ = try headers(reordered, width: manual)
        capture("J03-drag", frame: archiveWindow().flatMap(bounds))
        return ["before":first[1].width, "after":manual, "columns":reordered, "selected":image]
    }
    func page() throws -> (AXUIElement, AXUIElement) {
        let (window, pages) = try openSettings()
        guard let index = settingsPages(pages).titles.firstIndex(of: "Columns") else { throw Failure("No Columns page") }
        try showSettingsPage(index, in: pages)
        let controls = descendants(window, limit: 1500)
        guard let table = controls.first(where: { text($0, "AXIdentifier") == "row.15" }),
              let toggle = controls.first(where: { text($0, "AXIdentifier") == "row.16" }),
              ["0", "false"].contains(text(toggle, "AXValue") ?? "") else {
            throw Failure("Expected manual widths in Columns")
        }
        _ = try tabTo(["Columns of the archive list"])
        return (window, table)
    }
    func column(_ table: AXUIElement, _ index: Int) -> AXUIElement? {
        guard let row = children(table, "AXRows").dropFirst(index).first else { return nil }
        return descendants(row, limit: 32).first { text($0, "AXRole") == "AXCheckBox" }
    }
    func select(_ table: AXUIElement, _ index: Int, _ title: String, on: Bool) throws {
        for _ in 0..<18 {
            try require(focused().map { CFEqual($0, table) } == true, "Focus left Columns")
            let current = children(table, "AXRows").firstIndex { text($0, "AXSelected") == "true" } ?? -1
            if current == index {
                guard let check = column(table, index), label(check) == title,
                      text(check, "AXValue") == (on ? "1" : "0") else { throw Failure("Wrong switch for \(title)") }
                return
            }
            try key(current < index ? Key.down : Key.up, name: current < index ? "Down" : "Up")
        }
        throw Failure("Could not select \(title)")
    }
    try step("J03 keep Name fixed, hide Size and move Modified with the keyboard") {
        let (window, table) = try page()
        try select(table, 0, "Name", on: true)
        try require(column(table, 0).flatMap { text($0, "AXEnabled") } == "false", "Name must be fixed")
        try select(table, 1, "Size", on: true)
        try key(Key.space, name: "Space (hide Size)")
        try select(table, 1, "Size", on: false)
        try select(table, 2, "Modified", on: true)
        _ = try tabTo(["Move Up"])
        try key(Key.space, name: "Space (move Modified up)")
        _ = try awaitState("Modified did not trade places with hidden Size") {
            guard let modified = column(table, 1), let size = column(table, 2),
                  label(modified) == "Modified", label(size) == "Size",
                  text(size, "AXValue") == "0" else { return nil as Bool? }
            return true
        }
        capture("J03-settings", frame: bounds(window))
        try closeSettings(showing: image)
        let visible = try headers(hidden, width: manual)
        return ["columns": hidden, "selected": image, "manual_width": visible[1].width]
    }
    try step("J03 restore Size after relaunch without auto-sizing") {
        let old = application.processIdentifier
        try key(Key.q, .maskCommand, name: "Command-Q")
        _ = try awaitState("Archive did not quit") { application.isRunning ? nil : true }
        try start(source, showing: ["README.txt"])
        try require(application.processIdentifier != old, "Expected a new process")
        for _ in 0..<8 where !isSelected("Illustrations") { try key(Key.down, name: "Down") }
        try require(isSelected("Illustrations"), "Missing Illustrations after launch")
        if !shown(image) { try key(Key.right, name: "Right") }
        _ = try awaitState("Missing image after launch") { shown(image) ? true : nil }
        try key(Key.down, name: "Down")
        _ = try headers(hidden, width: manual)
        let (_, table) = try page()
        try select(table, 2, "Size", on: false)
        try key(Key.space, name: "Space (show Size)")
        try select(table, 2, "Size", on: true)
        try closeSettings(showing: image)
        let restored = try headers(original, width: manual)
        capture("J03-restored", frame: archiveWindow().flatMap(bounds))
        try require(try Data(contentsOf: source) == before, "Changing columns modified the archive")
        return ["columns": original, "selected": image, "manual_width": restored[1].width, "unchanged": true]
    }
    try step("B08 restore automatic sizing from View while keeping Name first") {
        let rows = rowOrder()
        let title = "Auto Size Columns"
        func checkColumns(automatic: Bool) throws -> [AXUIElement] {
            try operation("View")
            _ = try moveHighlight(to: "Columns", key: Key.down, name: "Down") { menuItems(of: menuBarItem("View")) }
            try key(Key.right, name: "Right (Columns)")
            _ = try awaitState("Missing Columns submenu") { highlighted(viewSubmenuItems("Columns")) }
            let entries = viewSubmenuItems("Columns")
            let visible = marks(entries).filter { $0.value == "\u{2713}" }.keys
            let expected = original + (automatic ? [title] : [])
            guard Set(visible) == Set(expected),
                  let name = entries.first(where: { text($0, "AXTitle") == "Name" }),
                  ["false", "0"].contains(text(name, "AXEnabled") ?? ""),
                  highlighted(entries) == title else {
                throw Failure("Expected a fixed Name and checked columns \(expected), found \(visible)")
            }
            return entries
        }
        let entries = try checkColumns(automatic: false)
        guard let view = menuBarItem("View"), let menu = children(view).first,
              let parent = bounds(menu), let submenu = entries.first.flatMap({ element($0, "AXParent") }).flatMap(bounds)
        else { throw Failure("Could not locate both menus") }
        capture("B08", frame: parent.union(submenu))
        try key(Key.returnKey, name: "Return (Auto Size Columns)")
        let fitted = try headers(original, width: automatic)
        _ = try checkColumns(automatic: true)
        try closeMenus()
        try require(rowOrder() == rows && selectedArchiveLabels() == [image], "Auto sizing changed the rows")
        try require(try Data(contentsOf: source) == before, "Auto sizing changed the ZIP")
        return ["columns":original, "selected":image, "auto_width":fitted[1].width, "name_fixed":true]
    }
}

// J01, J12, J13, J18 and J21. Use a private portable profile throughout.
func checkWorkspaceSettings() throws {
    let source = try startFieldNotes(range: false)
    let before = try Data(contentsOf: source)
    let selected = "Alpine lake.png"
    guard let owner = archiveWindow() else { throw Failure("No document before Settings") }
    let (window, pages) = try openSettings()
    func node(_ id: String) -> AXUIElement? {
        descendants(window, limit: 1500).first { text($0, "AXIdentifier") == id }
    }
    func choice(_ id: String) -> String? {
        guard let control = node(id), text(control, "AXRole") == "AXPopUpButton",
              ["true", "1"].contains(text(control, "AXEnabled") ?? "") else { return nil }
        return text(control, "AXValue")
    }
    func selectedPage() -> String? {
        let list = settingsPages(pages)
        guard let index = list.selected, list.titles.indices.contains(index) else { return nil }
        return list.titles[index]
    }
    func onPage(_ title: String) -> Bool {
        selectedPage() == title && text(window, "AXTitle") == title
    }
    func search() throws {
        try key(Key.f, .maskCommand, name: "Command-F in Settings")
        _ = try awaitState("The Settings search field did not take focus") {
            focused().flatMap { text($0, "AXIdentifier") } == "search" ? true : nil
        }
        try type("quarantine", name: "quarantine")
        _ = try awaitState("The synonym did not find the download mark") {
            guard text(window, "AXTitle") == "Search results", textFromFocus() == "quarantine",
                  let mark = node("row.20"), label(mark) == "Leave out the download mark",
                  ["0", "false"].contains(text(mark, "AXValue") ?? "") else { return nil as Bool? }
            return true
        }
    }
    try step("J01 activate one modeless Settings window") {
        try require(onPage("General") && node("row.1") != nil && node("row.7") != nil,
                    "General is missing the appearance or preview setting")
        keyLog.append("AXRaise the archive document")
        try require(AXUIElementPerformAction(owner, kAXRaiseAction as CFString) == .success,
                    "Could not raise the document with Settings open")
        _ = try awaitState("Settings blocked its document or closed when it lost focus") {
            active(owner) && isSelected(selected) && settingsWindow().map { CFEqual($0, window) } == true ? true : nil
        }
        try key(Key.comma, .maskCommand, name: "Command-Comma again")
        _ = try awaitState("Command-Comma did not reactivate the same Settings window") {
            element(appElement, "AXFocusedWindow").map { CFEqual($0, window) } == true ? true : nil
        }
        let windows = children(appElement, "AXWindows").filter { text($0, "AXIdentifier") == "ArcForgeSettings" }
        try require(windows.count == 1 && CFEqual(windows[0], window) && sheets().isEmpty &&
                    element(appElement, "AXFocusedWindow").map { CFEqual($0, window) } == true,
                    "Command-Comma did not keep one active modeless Settings window")
        capture("J01", frame: bounds(window))
        return ["windows": windows.count, "reactivated": true, "selected": selected]
    }
    try step("J12 inspect operation limits and retention") {
        guard let advanced = settingsPages(pages).titles.firstIndex(of: "Advanced") else {
            throw Failure("No Advanced page")
        }
        try showSettingsPage(advanced, in: pages)
        guard onPage("Advanced"), let concurrency = choice("row.83"), let retention = choice("row.80"),
              buttons(window).contains("Show Activity"), buttons(window).contains("Reset Settings…") else {
            throw Failure("Advanced is missing concurrency, retention, activity or reset")
        }
        try require(concurrency == "Automatic" && retention == "The last 1,000 operations",
                    "The settings window did not show the fresh profile defaults")
        capture("J12", frame: bounds(window))
        return ["page": "Advanced", "concurrency": concurrency, "retention": retention]
    }
    try step("J13 preview a match and cancel the search") {
        try search()
        try key(Key.down, name: "Down to the match")
        do {
            // The preview has a subtitle. Check the selected page and both
            // of its controls independently of how AX combines the titles.
            _ = try awaitState("Down did not preview Extracting with search still active") {
                guard selectedPage() == "Extracting", textFromFocus() == "quarantine",
                      focused().flatMap({ text($0, "AXIdentifier") }) == "search",
                      let mark = node("row.20"), label(mark) == "Leave out the download mark",
                      ["0", "false"].contains(text(mark, "AXValue") ?? ""), choice("row.21") != nil
                else { return nil as Bool? }
                return true
            }
        } catch {
            let focus = focused().flatMap { text($0, "AXIdentifier") }
            throw Failure("\(error). Page \(selectedPage() ?? "-"), title \(text(window, "AXTitle") ?? "-"), "
                + "focus \(focus ?? "-"), query intact \(textFromFocus() == "quarantine"), "
                + "mark \(node("row.20") != nil), metadata \(choice("row.21") != nil)")
        }
        capture("J13", frame: bounds(window))
        try key(Key.escape, name: "Escape clears only the search")
        _ = try awaitState("Escape did not restore Advanced") {
            guard onPage("Advanced"), let field = node("search"),
                  text(field, "AXValue") == nil else { return nil as Bool? }
            return true
        }
        return ["query": "quarantine", "preview": "Extracting", "restored": "Advanced"]
    }
    try step("J13 reveal the download mark without changing it") {
        try search()
        try key(Key.returnKey, name: "Return to reveal the setting")
        _ = try awaitState("Return did not focus the unchanged download mark") {
            guard onPage("Extracting"), let field = node("search"), text(field, "AXValue") == nil,
                  let mark = node("row.20"), focused().map({ CFEqual($0, mark) }) == true,
                  ["0", "false"].contains(text(mark, "AXValue") ?? "") else { return nil as Bool? }
            return true
        }
        capture("J13-focus", frame: bounds(window))
        try closeSettings(showing: selected)
        try require(active(owner) && isSelected(selected), "Command-W lost the previous selection")
        return ["focused": "row.20", "toggled": false, "owner_selection": selected]
    }
    try step("J18 cancel with Return, then confirm a settings reset") {
        let file = preferences.appendingPathComponent("settings.json")
        func stored() -> [String: Any]? {
            guard let data = try? Data(contentsOf: file) else { return nil }
            return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
        }
        let (settings, list) = try openSettings()
        guard let advanced = settingsPages(list).titles.firstIndex(of: "Advanced") else {
            throw Failure("No Advanced page after reopening Settings")
        }
        try showSettingsPage(advanced, in: list)
        func confirmation() -> AXUIElement? {
            let attached = children(settings, "AXSheets") + children(settings).filter { text($0, "AXRole") == "AXSheet" }
            return attached.first {
                let titles = buttons($0)
                return titles.contains("Reset Settings") && titles.contains("Cancel") &&
                    formText($0).contains { $0.contains("remembered passwords will stay") }
            }
        }
        try require(stored()?["appearance"] as? String == "light", "Missing the initial light preference")
        try pressFormButton("Reset Settings…", on: settings) { confirmation() != nil }
        capture("J18", frame: bounds(settings))
        try key(Key.returnKey, name: "Return (keep settings)")
        _ = try awaitState("Return did not cancel the reset") {
            guard confirmation() == nil, stored()?["appearance"] as? String == "light",
                  settingsWindow().map({ CFEqual($0, settings) }) == true else { return nil as Bool? }
            return true
        }
        try pressFormButton("Reset Settings…", on: settings) { confirmation() != nil }
        let alert = try awaitState("Missing the second reset confirmation") { confirmation() }
        try pressFormButton("Reset Settings", on: alert) {
            guard confirmation() == nil, let saved = stored() else { return false }
            return saved["appearance"] == nil && saved["schema_version"] != nil
        }
        try closeSettings(showing: selected)
        let (updated, sidebar) = try openSettings()
        guard let general = settingsPages(sidebar).titles.firstIndex(of: "General") else {
            throw Failure("Missing General after resetting settings")
        }
        try showSettingsPage(general, in: sidebar)
        try require(popUpButtons(updated).contains { $0["identifier"] == "row.1" && $0["value"] == "System" },
                    "The reset did not restore the system appearance")
        try closeSettings(showing: selected)
        try require(active(owner) && isSelected(selected), "Reset lost the previous selection")
        return ["return_kept_light": true, "confirmed": true, "appearance": "System", "owner_selection": selected]
    }
    try step("J21 reveal an unreadable settings file and keep its activity history") {
        guard environment["RUNNER_ENVIRONMENT"] == "github-hosted",
              environment["REPLAY_FIXTURES"] != nil else { throw Failure("Expected a private hosted profile") }
        try key(Key.q, .maskCommand, name: "Command-Q before replacing portable preferences")
        _ = try awaitState("ArcForge did not exit after reset") { application.isRunning ? nil : true }
        let file = preferences.appendingPathComponent("settings.json")
        let history = preferences.appendingPathComponent("activity.jsonl")
        let broken = Data("{\"appearance\":".utf8), prior = Data("history sentinel\n".utf8)
        try broken.write(to: file, options: .atomic)
        try prior.write(to: history, options: .atomic)
        try start(source, showing: ["README.txt"])
        let (settings, pages) = try openSettings()
        guard let advanced = settingsPages(pages).titles.firstIndex(of: "Advanced"),
              buttons(settings).contains("Show Settings File in Finder"),
              formText(settings).contains(where: { $0.contains("until you quit") }),
              popUpButtons(settings).contains(where: { $0["identifier"] == "row.1" && $0["value"] == "System" })
        else { throw Failure("Missing the read error, recovery action or safe default appearance") }
        capture("J21", frame: bounds(settings))
        try showSettingsPage(advanced, in: pages)
        let controls = descendants(settings, limit: 1500)
        let inactive = controls.filter { ["false", "0"].contains(text($0, "AXEnabled") ?? "") }
        try require(inactive.contains { text($0, "AXIdentifier") == "row.80" &&
                    text($0, "AXValue") == "Until ArcForge quits" } &&
                    inactive.contains { label($0) == "Reset Settings…" },
                    "The unreadable profile can still be reset or write activity")
        try showSettingsPage(0, in: pages)
        try pressFormButton("Show Settings File in Finder", on: settings)
        defer { _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate() }
        let (area, names) = try awaitState("Finder did not select the private settings file") {
            finderBatchSelection(preferences, outputs: [file])
        }
        capture("J21-finder", frame: area)
        try require(try Data(contentsOf: file) == broken && Data(contentsOf: history) == prior,
                    "Showing the preferences changed the original settings or history")
        return ["selected": names, "settings_intact": true, "history_intact": true, "reset_enabled": false]
    }
    let after = try Data(contentsOf: source)
    try require(before == after, "Settings changed the archive")
    report["untouched"] = true
}

// H07, H08 and H24. The path's spelling and its on-disk representation
// change separately. The saved ZIP is decoded independently in Python.
func checkWorkspaceNames() throws {
    let source = fixtures.appendingPathComponent("Postcards.zip")
    let conflict = fixtures.appendingPathComponent("Headings.zip")
    let copy = fixtures.appendingPathComponent("Routes.zip")
    let original = try Data(contentsOf: source), headings = try Data(contentsOf: conflict)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = [source.lastPathComponent, conflict.lastPathComponent]
    let stage = "Stage Conversion"
    func action(_ panel: AXUIElement, _ name: String, enabled: Bool) -> Bool {
        descendants(panel).contains { node in
            text(node, "AXRole") == "AXButton" && label(node) == name &&
                (enabled ? ["1", "true"] : ["0", "false"]).contains(text(node, "AXEnabled") ?? "")
        }
    }
    func select(_ name: String) throws {
        for _ in 0..<8 where !isSelected(name) { try key(Key.down, name: "Down") }
        try require(isSelected(name), "Could not select \(name)")
    }
    func option(_ title: String, _ value: String, in panel: AXUIElement) throws {
        let popup = try awaitState("Missing \(title) popup") {
            descendants(panel).first { text($0, "AXRole") == "AXPopUpButton" &&
                [label($0), text($0, "AXDescription")].contains(title) &&
                ["1", "true"].contains(text($0, "AXEnabled") ?? "") }
        }
        AXUIElementSetMessagingTimeout(popup, 1)
        _ = AXUIElementPerformAction(popup, "AXPress" as CFString)
        let item = try awaitState("No \(value) choice in \(title)") {
            descendants(popup).first { text($0, "AXRole") == "AXMenuItem" && label($0) == value
                && ["1", "true"].contains(text($0, "AXEnabled") ?? "") }
        }
        keyLog.append("AXPress (\(title), \(value))")
        _ = AXUIElementPerformAction(item, "AXPress" as CFString)
        _ = try awaitState("The \(title) control did not switch to \(value)") {
            text(popup, "AXValue") == value ? true : nil
        }
    }
    func review() throws -> AXUIElement {
        try key(14, [.maskCommand, .maskShift], name: "Shift-Command-E")
        return try awaitState("Missing the Filename Encoding sheet") { sheet(withButton: ["Apply"]) }
    }
    try start(conflict, showing: ["North.txt", "Route 6.txt"])
    try step("H24 resolve entry 7 by header after canceling the first proposal") {
        try select("North.txt")
        for cancel in [true, false] {
            let panel = try review()
            try option("Scope", "Only North.txt", in: panel)
            _ = try awaitState("The unresolved headers did not block Apply") {
                let fields = formText(panel).joined(separator: "\n")
                return fields.contains("Central directory Unicode name: North.txt")
                    && fields.contains("Local header Unicode name: South.txt")
                    && action(panel, "Apply", enabled: false) ? true : nil
            }
            if cancel { capture("H24") }
            try option("Encoding", "Local header Unicode name: South.txt", in: panel)
            _ = try awaitState("The chosen name was not ready for Apply") {
                formText(panel).contains { $0.contains("Proposed: South.txt") }
                    && action(panel, "Apply", enabled: true) ? true : nil
            }
            if !cancel { capture("H24-local") }
            try key(cancel ? Key.escape : Key.returnKey, name: cancel ? "Escape" : "Return (apply)")
            let chosen = cancel ? "North.txt" : "South.txt"
            _ = try awaitState("The original row was not retained as \(chosen)") {
                sheets().isEmpty && isSelected(chosen) && !shown(cancel ? "South.txt" : "North.txt")
                    && (0..<7).allSatisfy { shown("Route \($0).txt") } ? true : nil
            }
            try require(try Data(contentsOf: conflict) == headings, "Review wrote a change through to Headings.zip")
        }
        return ["entry": 7, "selected": "South.txt", "canceled_first": true]
    }

    try start(source, showing: ["Troms¢.txt", "Weather.txt"])
    guard let window = archiveWindow() else { throw Failure("Missing the Postcards document") }
    func saveEnabled(_ expected: Bool) -> Bool {
        let states = expected ? ["1", "true"] : ["0", "false"]
        return descendants(window).contains { label($0) == "Save" && states.contains(text($0, "AXEnabled") ?? "") }
    }
    try step("H07 read one legacy path as CP850 and cancel a reset") {
        try select("Troms¢.txt")
        let panel = try review()
        try option("Scope", "Only Troms¢.txt", in: panel)
        let bytes = "54 72 6F 6D 73 9B 2E 74 78 74"
        // Changing scope rebuilds the choices asynchronously. Wait for
        // the one-entry review before opening its Encoding popup.
        _ = try awaitState("Scope did not load the single unresolved legacy name") {
            let fields = formText(panel).joined(separator: "\n")
            return fields.contains("1 path reviewed") && fields.contains("1 unresolved")
                && fields.contains("Central directory bytes: " + bytes)
                && fields.contains("Local header bytes: " + bytes) ? true : nil
        }
        try option("Encoding", "CP850 (DOS Latin-1)", in: panel)
        _ = try awaitState("The sheet did not expose both raw names and the proposed reading") {
            let fields = formText(panel).joined(separator: "\n")
            return fields.contains("Central directory bytes: " + bytes) && fields.contains("Local header bytes: " + bytes)
                && fields.contains("Proposed: Tromsø.txt") && action(panel, "Apply", enabled: true) ? true : nil
        }
        capture("H07")
        try key(Key.returnKey, name: "Return (apply CP850)")
        _ = try awaitState("The chosen row was lost or the document became dirty") {
            sheets().isEmpty && isSelected("Tromsø.txt") && saveEnabled(false) ? true : nil
        }
        let reset = try review()
        try option("Scope", "Only Tromsø.txt", in: reset)
        _ = try awaitState("The entry did not retain CP850") {
            formText(reset).contains("CP850 (DOS Latin-1)") ? true : nil
        }
        try pressFormButton("Reset", on: reset)
        _ = try awaitState("Reset did not propose the original reading") {
            formText(reset).contains { $0.contains("Proposed: Troms¢.txt") } ? true : nil
        }
        try key(Key.escape, name: "Escape (keep CP850)")
        _ = try awaitState("Cancel lost the chosen reading") {
            sheets().isEmpty && isSelected("Tromsø.txt") && saveEnabled(false) ? true : nil
        }
        try require(try Data(contentsOf: source) == original, "Reading wrote the filename bytes")
        return ["selected": "Tromsø.txt", "canceled_reset": true, "dirty": false]
    }
    try step("H08 stage one filename and comment conversion, undo it and save a separate copy") {
        try operation("Archive")
        _ = try moveHighlight(to: "Convert Filenames to UTF-8…", key: Key.down, name: "Down", maximum: 48) {
            menuItems(of: menuBarItem("Archive"))
        }
        try key(Key.returnKey, name: "Return (Convert Filenames to UTF-8)")
        let panel = try awaitState("The legacy comment did not require a separate encoding") {
            guard let form = sheet(withButton: [stage]), action(form, stage, enabled: false),
                  formText(form).contains(where: { $0.contains("explicit comment encoding") }) else {
                return nil as AXUIElement?
            }
            return form
        }
        capture("H08-comment")
        try option("Entry Comments", "Windows-1252 (Western European)", in: panel)
        _ = try awaitState("Expected both flag changes, UTF-8 bytes and the decoded comment") {
            let values = formText(panel).joined(separator: "\n")
            return ["Central directory UTF-8 flag: off → on", "Local header UTF-8 flag: off → on",
                    "UTF-8 name bytes: 54 72 6F 6D 73 C3 B8 2E 74 78 74", "UTF-8 comment bytes: 43 61 66 C3 A9",
                    "Proposed comment: Café"].allSatisfy { values.contains($0) }
                && action(panel, stage, enabled: true) ? true : nil
        }
        capture("H08")
        try key(Key.returnKey, name: "Return (stage conversion)")
        _ = try awaitState("No conversion to save") { saveEnabled(true) && sheets().isEmpty ? true : nil }
        try key(6, .maskCommand, name: "Command-Z")
        _ = try awaitState("Undo did not remove the whole conversion") { saveEnabled(false) && shown("Tromsø.txt") ? true : nil }
        try key(6, [.maskCommand, .maskShift], name: "Shift-Command-Z")
        _ = try awaitState("Redo did not restore the conversion") { saveEnabled(true) && shown("Tromsø.txt") ? true : nil }
        try require(try Data(contentsOf: source) == original, "Staging rewrote Postcards.zip")
        try key(Key.s, [.maskCommand, .maskShift], name: "Shift-Command-S")
        let save = try awaitState("Missing Save As for the UTF-8 copy") { sheet(withButton: ["Save"]) }
        pause(0.5)
        func inFixtures() -> Bool {
            descendants(save).contains { node in
                text(node, "AXRole") == "AXPopUpButton" &&
                    [label(node), text(node, "AXValue")].contains(fixtures.lastPathComponent)
            }
        }
        if !inFixtures() { _ = try goTo(fixtures.path, name: "Archive fixtures", then: "open Archive fixtures") }
        _ = try awaitState("Save As did not reach Archive fixtures") { inFixtures() ? true : nil }
        try require(!FileManager.default.fileExists(atPath: copy.path), "Routes.zip already exists")
        try replaceField(copy.lastPathComponent)
        try key(Key.returnKey, name: "Return (Save Routes.zip)")
        let review = try awaitState("Missing the metadata review for the converted comment") {
            sheet(withButton: ["Save Copy"])
        }
        try require(formText(review).contains { $0.contains(copy.lastPathComponent) },
                    "The review does not name the intended ZIP")
        try require(!FileManager.default.fileExists(atPath: copy.path), "The copy was visible before approval")
        capture("H08-review")
        try pressFormButton("Save Copy", on: review)
        _ = try awaitState("ArcForge did not reopen the clean UTF-8 copy") {
            windowTitle().contains("Routes.zip") && saveEnabled(false) && sheets().isEmpty &&
                shown("Tromsø.txt") && shown("Weather.txt") ? true : nil
        }
        capture("H08-saved")
        return ["copy": copy.lastPathComponent, "undo_redo": true]
    }
    try require(try Data(contentsOf: source) == original, "Conversion overwrote Postcards.zip")
    try require(try Data(contentsOf: conflict) == headings, "Conversion overwrote Headings.zip")
    report["untouched"] = true
}

// I01 and I03–I09. Use the actual direct package, the native File menu,
// Finder's accessibility tree and the mounted filesystem. Never mount or
// detach a disk image from the harness itself.
func checkWorkspaceFolders() throws {
    let source = fixtures.appendingPathComponent("Photos.zip")
    let mixed = fixtures.appendingPathComponent("Portfolio.zip")
    let next = fixtures.appendingPathComponent("Replacement.zip")
    let original = try Data(contentsOf: source), replacement = try Data(contentsOf: next)
    let protected = try Data(contentsOf: mixed)
    let manager = FileManager.default
    let name = source.lastPathComponent
    let open = "Open as Folder in Finder"
    let command = { menuItems(of: menuBarItem("File")) }
    let folders = { menuItems(of: command().first { label($0) == "Archive Folders" }) }
    let volumes = """
    import os, subprocess
    for line in subprocess.check_output(['/sbin/mount'], text=True).splitlines():
        path = line.partition(' on ')[2].rpartition(' (')[0]
        if '/arcforge-volumes-' in path:
            print(path)
    """
    func mounts() throws -> [URL] {
        try python(volumes, []).split(separator: "\n").map { URL(fileURLWithPath: String($0), isDirectory: true) }
    }
    func mounted(_ titles: Set<String>) throws -> [String: URL] {
        try awaitState("Expected exactly these mounted archives: \(titles.sorted())", timeout: 45) {
            guard let paths = try? mounts(), paths.count == titles.count,
                  Set(paths.map(\.lastPathComponent)) == titles else { return nil }
            return Dictionary(uniqueKeysWithValues: paths.map { ($0.lastPathComponent, $0) })
        }
    }
    // A later attachment can reuse the same mount path. The image server
    // gives each attachment a distinct URL. Keep that value off the report.
    func soleImage() throws -> String {
        try python("""
        import subprocess
        info = subprocess.check_output(['/usr/bin/hdiutil', 'info'], text=True)
        rows = [line for line in info.splitlines() if 'image-path' in line and '/arcforge-volumes-' in line]
        if len(rows) != 1:
            raise RuntimeError('Expected exactly one attached archive image')
        print(rows[0])
        """, [])
    }
    let firstContents = ["One.txt": Data("first".utf8), "Two.bin": Data(repeating: 120, count: 16 << 20)]
    let mixedContents = ["Public.txt": Data("For everyone.\n".utf8)]
    func verify(_ volume: URL, members: [String: Data]) throws {
        let flags = try python("""
        import os, sys
        print(bool(os.statvfs(sys.argv[1]).f_flag & os.ST_RDONLY))
        """, [volume.path])
        try require(flags == "True", "The mounted volume must be read-only")
        let visible = try manager.contentsOfDirectory(atPath: volume.path).filter { !$0.hasPrefix(".") }
        try require(visible.sorted() == members.keys.sorted(), "Unexpected mounted listing: \(visible)")
        for (file, value) in members {
            try require(try Data(contentsOf: volume.appendingPathComponent(file)) == value,
                        "Wrong bytes for \(file)")
        }
    }
    func activate() throws {
        _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
        _ = try awaitState("ArcForge did not return to the foreground") { foreground() ? true : nil }
    }
    func attach() throws {
        try activate()
        try operation("File")
        _ = try moveHighlight(to: open, key: Key.down, name: "Down", maximum: 60, command)
        try key(Key.returnKey, name: "Return (Open as Folder in Finder)")
    }
    func action(_ volume: String, _ title: String, frame: String? = nil) throws {
        try activate()
        try operation("File")
        _ = try moveHighlight(to: "Archive Folders", key: Key.down, name: "Down", maximum: 60, command)
        try key(Key.right, name: "Right (Archive Folders)")
        _ = try awaitState("Archive Folders did not open") { highlighted(folders()) }
        _ = try moveHighlight(to: volume, key: Key.down, name: "Down", folders)
        let choices = { menuItems(of: folders().first { label($0) == volume }) }
        try key(Key.right, name: "Right (commands for \(volume))")
        _ = try awaitState("Missing folder commands") { highlighted(choices()) }
        try require(choices().compactMap(label) == ["Show in Finder", "Eject"],
                    "An idle folder must only offer Show in Finder and Eject")
        _ = try moveHighlight(to: title, key: Key.down, name: "Down", choices)
        if let frame, let document = archiveWindow().flatMap(bounds) {
            capture(frame, frame: document)
        }
        try key(Key.returnKey, name: "Return (\(title))")
    }
    func finder(_ title: String, showing member: String) throws -> (AXUIElement, CGRect) {
        try awaitState("Finder did not show \(member) on \(title)", timeout: 30) {
            guard let front = NSWorkspace.shared.frontmostApplication, front.bundleIdentifier == "com.apple.finder"
                else { return nil }
            let app = AXUIElementCreateApplication(front.processIdentifier)
            guard let window = children(app, "AXWindows").first(where: { label($0) == title }),
                  let rect = bounds(window) else { return nil }
            for view in descendants(window, limit: 1500) where text(view, "AXRole") == "AXScrollArea" {
                guard let frame = bounds(view)?.intersection(rect), !frame.isEmpty else { continue }
                if formText(view).contains(where: { $0 == member || $0.hasPrefix(member + ", ") ||
                        $0 == String(member.dropLast(4)) }) {
                    return (window, frame)
                }
            }
            return nil
        }
    }
    func closeFinder(_ window: AXUIElement) throws {
        guard let close = element(window, "AXCloseButton") else { throw Failure("No Finder close button") }
        _ = AXUIElementPerformAction(close, "AXPress" as CFString)
        _ = try awaitState("The reviewed Finder window did not close") {
            text(window, "AXRole") == nil ? true : nil
        }
    }
    try require(try mounts().isEmpty, "A fresh hosted run is required")
    try manager.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and accessibility actions in ArcForge and Finder"
    report["appearance"] = "light"
    report["fixture"] = [name, next.lastPathComponent, mixed.lastPathComponent]
    try start(source, showing: ["One.txt", "Two.bin"])

    try step("I01 I03 I04 close the Finder window, then show the same folder again") {
        try attach()
        let (window, frame) = try finder(name, showing: "One.txt")
        guard let volume = try mounted([name])[name] else { throw Failure("Missing Photos volume") }
        let image = try soleImage()
        try verify(volume, members: firstContents)
        capture("I03", frame: frame)
        try closeFinder(window)
        try require(try mounted([name])[name] == volume, "Closing Finder ejected the volume")
        try require(try soleImage() == image, "Closing Finder changed the disk image")
        try action(name, "Show in Finder", frame: "I04")
        let (again, _) = try finder(name, showing: "Two.bin")
        try require(try mounted([name])[name] == volume, "Show in Finder attached another volume")
        try require(try soleImage() == image, "Show in Finder replaced the disk image")
        try closeFinder(again)
        return ["read_only": true, "members": 2, "reused": true]
    }

    try step("I07 hold a real file open and cancel the first ejection, then retry after closing it") {
        guard let volume = try mounted([name])[name],
              let reader = FileHandle(forReadingAtPath: volume.appendingPathComponent("One.txt").path) else {
            throw Failure("Could not hold the mounted file open")
        }
        defer { try? reader.close() }
        func busy() throws -> AXUIElement {
            try action(name, "Eject")
            return try awaitState("Missing warning for the open file", timeout: 30) {
                guard let alert = sheet(withButton: ["Try Again"]),
                      Set(buttons(alert)).isSuperset(of: ["Eject Anyway", "Cancel"]),
                      formText(alert).contains(where: { $0.contains(name) && $0.contains("still in use") }),
                      formText(alert).contains(where: { $0.contains("gets an error") }) else { return nil }
                return alert
            }
        }
        let first = try busy()
        capture("I07")
        try pressFormButton("Cancel", on: first) { sheets().isEmpty }
        try require(try mounted([name])[name] == volume, "Cancel detached the volume")
        try verify(volume, members: firstContents)
        let second = try busy()
        try reader.close()
        try pressFormButton("Try Again", on: second) { sheets().isEmpty }
        _ = try mounted([])
        return ["canceled": true, "retry_ejected": true]
    }

    try step("I08 replace the backing ZIP, reject an old read and open the new snapshot") {
        try require(try Data(contentsOf: source) == original, "Ejection modified the source")
        try attach()
        let (window, _) = try finder(name, showing: "One.txt")
        guard let old = try mounted([name])[name] else { throw Failure("Missing initial volume") }
        try closeFinder(window)
        try activate()
        let image = try soleImage()
        guard let held = FileHandle(forReadingAtPath: old.appendingPathComponent("Two.bin").path) else {
            throw Failure("Could not hold the old volume")
        }
        defer { try? held.close() }
        try require(try held.read(upToCount: 1) == Data([120]), "Could not read the initial member")
        // Ask for a distant block in the same open file after replacement.
        // The mounted filesystem can already have cached the first blocks.
        try held.seek(toOffset: 11 << 20)
        try replacement.write(to: source, options: .atomic)
        let owner = try awaitState("Missing old-version notice", timeout: 30) {
            guard let window = archiveWindow(),
                  formText(window).contains(where: { $0.contains("Its folder in Finder showed the old version") })
                else { return nil as AXUIElement? }
            return window
        }
        try require(try soleImage() == image, "The volume disappeared while in use")
        var rejected = false
        do {
            _ = try held.read(upToCount: 4096)
        } catch {
            rejected = true
        }
        try require(rejected, "The stale read returned data or EOF instead of a read error")
        try require(try mounted([name])[name] == old, "The old volume detached during the stale read")
        try require(try soleImage() == image, "A new attachment masked the stale read")
        try held.close()
        _ = try mounted([])
        capture("I08")
        try pressFormButton("Open New Version", on: owner)
        let (newWindow, _) = try finder(name, showing: "New.txt")
        guard let current = try mounted([name])[name] else { throw Failure("No new volume") }
        try require(try soleImage() != image, "Open New Version kept the stale disk image")
        try verify(current, members: ["One.txt": Data("other".utf8), "New.txt": Data("third".utf8)])
        try closeFinder(newWindow)
        return ["stale_read_refused": true, "new_members": 2]
    }

    try step("I09 I05 omit the protected entry and eject only the chosen volume") {
        try activate()
        try key(Key.o, .maskCommand, name: "Command-O")
        let panel = try awaitState("No Open panel") { sheet(withButton: ["Open"]) }
        pause(0.5)
        _ = try goTo(mixed.path, name: mixed.lastPathComponent, then: "open mixed ZIP")
        try pressFormButton("Open", on: panel) { sheets().isEmpty && shown("Public.txt") && shown("Private.txt") }
        try attach()
        let other = mixed.lastPathComponent
        let (window, frame) = try finder(other, showing: "Public.txt")
        let both = try mounted([name, other])
        guard let first = both[name], let second = both[other] else { throw Failure("Expected both volumes") }
        try verify(second, members: mixedContents)
        try require(!manager.fileExists(atPath: second.appendingPathComponent("Private.txt").path),
                    "A password-protected member appeared on the mount")
        capture("I09-folder", frame: frame)
        try closeFinder(window)
        try activate()
        _ = try awaitState("No omitted-entry count or Extract alternative") {
            guard let window = archiveWindow() else { return nil as Bool? }
            return formText(window).contains(where: { $0.contains("1 entry omitted") && $0.contains("Use Extract") }) ? true : nil
        }
        capture("I09")
        try action(name, "Eject", frame: "I05")
        try require(try mounted([other])[other] == second, "Eject removed the wrong volume")
        try require(!manager.fileExists(atPath: first.appendingPathComponent("New.txt").path), "Stale file")
        try verify(second, members: mixedContents)
        try action(other, "Eject")
        _ = try mounted([])
        try require(try Data(contentsOf: mixed) == protected, "Protected source changed")
        try require(try Data(contentsOf: source) == replacement, "Replacement changed")
        return ["omitted": 1, "other_still_readable": true, "remaining": 0]
    }
    report["sources_checked"] = true
}

// H03–H04. The first RAR has its own recovery record. The two
// independent sets have enough and too few recovery volumes, respectively.
func checkWorkspaceRepair() throws {
    let dir = fixtures.appendingPathComponent("Survey", isDirectory: true)
    let source = dir.appendingPathComponent("Survey.rar")
    let copy = dir.appendingPathComponent("Survey repaired.rar")
    let second = dir.appendingPathComponent("Range.part2.rar")
    let manager = FileManager.default
    func contents() throws -> [String: Data] {
        let items = try manager.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)
        var files: [String: Data] = [:]
        for item in items where item.lastPathComponent != ".DS_Store" {
            files[item.lastPathComponent] = try Data(contentsOf: item)
        }
        return files
    }
    let initial = try contents()
    try require(initial.count == 9 && initial[copy.lastPathComponent] == nil &&
                initial[second.lastPathComponent] == nil, "The repair folder was not pristine")
    try manager.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = ["Survey.rar", "Sparse.part1.rar", "Range.part1.rar"]
    try start(source, showing: ["bigtext_64k.bin"])

    func repairPanel() throws -> AXUIElement {
        try operation("Archive")
        _ = try moveHighlight(to: "Repair Archive…", key: Key.down, name: "Down", maximum: 48) {
            menuItems(of: menuBarItem("Archive"))
        }
        try key(Key.returnKey, name: "Return (Repair Archive)")
        return try awaitState("The repair sheet must suggest a new name and explain verification") {
            guard let save = sheet(withButton: ["Repair Copy"]), buttons(save).contains("Cancel"),
                  formText(save).contains(where: {
                      $0.contains("verify the repaired copy") && $0.contains("original will stay unchanged")
                  }),
                  descendants(save).contains(where: {
                      text($0, "AXRole") == "AXTextField" && text($0, "AXValue") == copy.lastPathComponent
                  }) else { return nil as AXUIElement? }
            return save
        }
    }

    try step("H03 cancel Repair Archive, then verify a separate copy") {
        _ = try repairPanel()
        try key(Key.escape, name: "Escape (Cancel)")
        _ = try awaitState("Repair cancellation did not return to Survey.rar") {
            sheets().isEmpty && archiveHasKeyboard() && windowTitle() == source.lastPathComponent ? true : nil
        }
        try require(try contents() == initial, "Cancel changed the original or wrote a file")
        let save = try repairPanel()
        capture("H03")
        try pressFormButton("Repair Copy", on: save) { sheet(withButton: ["Open Repaired Archive"]) != nil }
        guard let done = sheet(withButton: ["Open Repaired Archive"]),
              formText(done).contains("Repaired “Survey.rar”."),
              formText(done).contains(where: {
                  $0.contains("Survey repaired.rar") && $0.contains("“Survey.rar” was not changed.")
              }) else { throw Failure("Missing the checked copy or original preservation notice") }
        capture("H03-result")
        try pressFormButton("OK", on: done) { sheets().isEmpty && archiveHasKeyboard() }
        var actual = try contents()
        try require(actual.removeValue(forKey: copy.lastPathComponent) != nil && actual == initial,
                    "Repair did not produce exactly one new file")
        return ["copy": copy.lastPathComponent, "canceled_first": true]
    }

    func reviewSet(_ base: String) throws {
        let first = dir.appendingPathComponent(base + ".part1.rar")
        try key(Key.o, .maskCommand, name: "Command-O")
        let picker = try awaitState("No Open panel for \(base)") { sheet(withButton: ["Open"]) }
        pause(0.5)
        let path = try goTo(first.path, name: first.lastPathComponent, then: "go to first part")
        try require(path["path_shown"] as? Bool == true, "The first part was not entered")
        try pressFormButton("Open", on: picker) { sheet(withButton: ["Rebuild Volumes…"]) != nil }
        guard let failure = sheet(withButton: ["Rebuild Volumes…"]) else {
            throw Failure("Missing volume did not offer to check the recovery set")
        }
        try pressFormButton("Rebuild Volumes…", on: failure) {
            sheet(withButton: ["Rebuild Volumes…"]) == nil && sheet(withButton: ["Rebuild", "OK"]) != nil
        }
    }

    let repaired = try contents()
    try step("H04 decline a set with insufficient recovery volumes") {
        try reviewSet("Sparse")
        guard let verdict = sheet(withButton: ["OK"]),
              !buttons(verdict).contains(where: { $0.hasPrefix("Rebuild") }),
              formText(verdict).contains("The volumes of “Sparse.part1.rar” cannot be rebuilt."),
              formText(verdict).contains(where: { $0.contains("too few") && $0.contains("Nothing was written.") })
            else { throw Failure("The insufficient recovery set must explain why it cannot be rebuilt") }
        capture("H04-insufficient")
        try pressFormButton("OK", on: verdict) { sheets().isEmpty && archiveHasKeyboard() }
        try require(try contents() == repaired, "A failed check wrote to the set")
        return ["insufficient": true, "written": 0]
    }
    try step("H04 cancel, rebuild only the absent second part and open the checked set") {
        for attempt in ["cancel", "change", "rebuild"] {
            try reviewSet("Range")
            guard let review = sheet(withButton: ["Rebuild"]),
                  buttons(review).contains("Rebuild into Folder…"),
                  formText(review).contains("Rebuild the missing volume of “Range.part1.rar”?"),
                  formText(review).contains(where: { $0.contains("Missing: “Range.part2.rar”.") })
                else { throw Failure("The review did not identify just the missing volume") }
            try require(try contents() == repaired, "The review wrote a volume before approval")
            if attempt == "change" {
                let third = dir.appendingPathComponent("Range.part3.rar")
                let held = fixtures.appendingPathComponent("Held.part3.rar")
                try manager.moveItem(at: third, to: held)
                let changed = try contents()
                try pressFormButton("Rebuild", on: review) {
                    guard let next = sheet(withButton: ["Rebuild"]) else { return false }
                    return formText(next).contains("Rebuild 2 missing volumes of “Range.part1.rar”?")
                }
                guard let next = sheet(withButton: ["Rebuild"]),
                      formText(next).contains(where: {
                          $0.contains("The volume set changed. Nothing was written.") &&
                              $0.contains("Range.part2.rar") && $0.contains("Range.part3.rar")
                      }) else { throw Failure("A changed set needs a fresh review") }
                try require(try contents() == changed, "An old approval wrote to a different set")
                capture("H04-changed")
                try key(Key.returnKey, name: "Return (Cancel revised rebuild)")
                _ = try awaitState("Return must dismiss a revised rebuild") {
                    sheets().isEmpty && archiveHasKeyboard() ? true : nil
                }
                try require(try contents() == changed, "Return approved a revised rebuild")
                try manager.moveItem(at: held, to: third)
                try require(try contents() == repaired, "Could not restore the checked fixture")
                continue
            }
            if attempt == "cancel" {
                try key(Key.escape, name: "Escape (Cancel)")
                _ = try awaitState("Cancel did not dismiss the rebuild review") {
                    sheets().isEmpty && archiveHasKeyboard() ? true : nil
                }
                try require(try contents() == repaired, "Cancel wrote a volume")
                continue
            }
            try pressFormButton("Details", on: review)
            _ = try awaitState("Details did not show the retained, missing and recovery volumes") {
                let evidence = formText(review).joined(separator: "\n")
                return ["Range.part1.rar: Intact", "Range.part2.rar: Missing", "Range.part3.rar: Intact",
                        "Range.part4.rar: Intact", "Range.part1.rev: Usable recovery volume",
                        "Range.part2.rev: Usable recovery volume"].allSatisfy(evidence.contains) ? true : nil
            }
            capture("H04")
            try pressFormButton("Rebuild", on: review) { sheet(withButton: ["Open Archive"]) != nil }
        }
        guard let done = sheet(withButton: ["Open Archive"]),
              formText(done).contains("Rebuilt 1 volume of “Range.part1.rar”.")
            else { throw Failure("Expected one verified volume") }
        capture("H04-result")
        try pressFormButton("Open Archive", on: done) { sheets().isEmpty && shown("data.bin") }
        var actual = try contents()
        try require(actual.removeValue(forKey: second.lastPathComponent) != nil && actual == repaired,
                    "Rebuild changed an existing volume or left an extra file")
        capture("H04-open")
        report["untouched"] = true
        return ["missing": second.lastPathComponent, "canceled_first": true, "changed_set_canceled": true, "opened": "data.bin"]
    }
}

// H05–H06. The same ZIP is converted in full and then cleaned separately.
// Its only verified metadata is the resource fork of Notes.txt.
func checkWorkspaceTools() throws {
    let source = fixtures.appendingPathComponent("Workshop.zip")
    let converted = fixtures.appendingPathComponent("Workshop converted.7z")
    let cleaned = fixtures.appendingPathComponent("Portable.zip")
    let original = try Data(contentsOf: source)
    var kept = try zipEntries(source)
    guard kept.count == 8, kept.removeValue(forKey: "._Notes.txt") != nil else {
        throw Failure("Expected eight records including the Notes resource fork")
    }
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    try start(source, showing: ["Notes.txt", "README.md", "Large.bin"])
    guard let window = archiveWindow() else { throw Failure("Missing the Workshop document") }

    func choose(_ command: String) throws {
        try operation("Archive")
        _ = try moveHighlight(to: command, key: Key.down, name: "Down", maximum: 48) {
            menuItems(of: menuBarItem("Archive"))
        }
        try key(Key.returnKey, name: "Return (\(command))")
    }
    func saveTo(_ destination: URL) throws {
        let save = try awaitState("Missing Save panel for \(destination.lastPathComponent)") {
            sheet(withButton: ["Save"])
        }
        pause(0.5)
        func inFixtures() -> Bool {
            descendants(save).contains { node in
                text(node, "AXRole") == "AXPopUpButton" &&
                    [label(node), text(node, "AXValue")].contains(fixtures.lastPathComponent)
            }
        }
        if !inFixtures() { _ = try goTo(fixtures.path, name: "Archive fixtures", then: "open Archive fixtures") }
        _ = try awaitState("The panel did not reach Archive fixtures") { inFixtures() ? true : nil }
        try require(!FileManager.default.fileExists(atPath: destination.path), "Output already exists")
        try replaceField(destination.lastPathComponent)
        try key(Key.returnKey, name: "Return (Save \(destination.lastPathComponent))")
    }
    func approval() throws -> AXUIElement {
        try choose("Convert Archive…")
        try saveTo(converted)
        return try awaitState("The conversion review did not disclose the target and comment loss") {
            guard let form = sheet(withButton: ["Convert"]) else { return nil as AXUIElement? }
            let details = formText(form).joined(separator: "\n")
            guard details.contains(converted.lastPathComponent), details.contains("7z Archive"),
                  details.contains("Omit archive and entry comments.") else { return nil }
            return form
        }
    }
    let comments = "Omit archive and file comments"
    let times = "Discard local modification times without a time zone"
    func verify(_ form: AXUIElement, _ checked: Set<String>) throws {
        _ = try awaitState("Convert and the individual approvals disagreed") {
            let controls = descendants(form)
            for name in [comments, times] {
                let expected = checked.contains(name) ? ["1", "true"] : ["0", "false"]
                guard let check = controls.first(where: { label($0) == name && text($0, "AXRole") == "AXCheckBox" }),
                      expected.contains(text(check, "AXValue") ?? "") else { return nil as Bool? }
            }
            let enabled = checked.count == 2 ? ["1", "true"] : ["0", "false"]
            return controls.contains { label($0) == "Convert" && text($0, "AXRole") == "AXButton" &&
                enabled.contains(text($0, "AXEnabled") ?? "") } ? true : nil
        }
        try require(!FileManager.default.fileExists(atPath: converted.path), "Conversion started before confirmation")
    }
    func toggle(_ form: AXUIElement, _ name: String) throws {
        guard let check = descendants(form).first(where: {
            text($0, "AXRole") == "AXCheckBox" && label($0) == name
        }) else { throw Failure("Missing \(name)") }
        keyLog.append("AXPress (\(name))")
        try require(AXUIElementPerformAction(check, "AXPress" as CFString) == .success, "Cannot toggle consent")
    }

    try step("H05 require explicit approval for both comments and forget it after Cancel") {
        let first = try approval()
        try verify(first, [])
        capture("H05")
        try toggle(first, comments)
        try verify(first, [comments])
        capture("H05-partial")
        try toggle(first, times)
        try verify(first, [comments, times])
        try key(Key.escape, name: "Escape (Cancel)")
        _ = try awaitState("Cancel did not return to Workshop.zip") {
            sheets().isEmpty && active(window) && shown("Notes.txt") ? true : nil
        }
        try require(!FileManager.default.fileExists(atPath: converted.path), "Cancel wrote a 7z archive")
        let form = try approval()
        try verify(form, [])
        try toggle(form, times)
        try verify(form, [times])
        try toggle(form, comments)
        try verify(form, [comments, times])
        try toggle(form, comments)
        try verify(form, [times])
        try toggle(form, comments)
        try verify(form, [comments, times])
        capture("H05-approved")
        try pressFormButton("Convert", on: form) { sheets().isEmpty }
        _ = try awaitState("The 7z archive was never published", timeout: 30) {
            FileManager.default.fileExists(atPath: converted.path) && active(window) &&
                shown("Notes.txt") && windowTitle() == source.lastPathComponent ? true : nil
        }
        try require(try Data(contentsOf: source) == original, "Conversion wrote over the ZIP")
        return ["format": "7z", "canceled_first": true, "rechecked": true]
    }

    func dirty(_ changed: Bool) -> Bool {
        let values = changed ? ["1", "true"] : ["0", "false"]
        return sheets().isEmpty && descendants(window).contains {
            label($0) == "Save" && values.contains(text($0, "AXEnabled") ?? "")
        }
    }
    try step("H06 stage only verified metadata, undo and save a separate copy") {
        try choose("Portable Cleanup…")
        let review = try awaitState("Missing Portable Cleanup review") { sheet(withButton: ["Stage Removals"]) }
        let rows = formText(review).joined(separator: "\n")
        for record in ["Remove · ._Notes.txt · AppleDouble metadata (resource fork)",
                       "Keep · ._Loose.txt · No matching document or folder",
                       "Keep · ._README.md · Metadata format could not be verified",
                       "Keep · .DS_Store · Metadata format could not be verified",
                       "Keep · ._Large.bin · Exceeds the metadata inspection limit"] {
            try require(rows.contains(record), "Missing cleanup decision for \(record)")
        }
        capture("H06")
        try pressFormButton("Stage Removals", on: review) { sheets().isEmpty }
        _ = try awaitState("The removal was not staged") { dirty(true) ? true : nil }
        try key(6, .maskCommand, name: "Command-Z")
        _ = try awaitState("One Undo did not clear the removal") { dirty(false) ? true : nil }
        try key(6, [.maskCommand, .maskShift], name: "Shift-Command-Z")
        _ = try awaitState("Redo did not restore the removal") { dirty(true) ? true : nil }
        try require(try Data(contentsOf: source) == original, "Staging changed the source ZIP")
        try key(Key.s, [.maskCommand, .maskShift], name: "Shift-Command-S")
        try saveTo(cleaned)
        let asks = try awaitState("Neither a Save Copy review nor a clean copy appeared", timeout: 30) {
            if sheet(withButton: ["Save Copy"]) != nil { return true }
            return FileManager.default.fileExists(atPath: cleaned.path) ? false : nil
        }
        if asks {
            guard let save = sheet(withButton: ["Save Copy"]) else { throw Failure("Lost the Save Copy review") }
            try require(!FileManager.default.fileExists(atPath: cleaned.path), "Premature ZIP publication")
            capture("H06-review")
            try pressFormButton("Save Copy", on: save) { sheets().isEmpty }
        }
        _ = try awaitState("The new copy did not reopen", timeout: 30) {
            windowTitle() == cleaned.lastPathComponent && dirty(false) ? true : nil
        }
        try require(try zipEntries(cleaned) == kept, "Cleanup removed or changed another record")
        capture("H06-saved")
        return ["removed": "._Notes.txt", "retained": kept.count, "undo_redo": true]
    }
    try require(try Data(contentsOf: source) == original, "The original archive changed")
    report["untouched"] = true
}

// H14. The archive order interleaves root files and folder descendants.
// Keep the renamed folder collapsed so each export scope differs.
func checkWorkspaceListing() throws {
    let source = fixtures.appendingPathComponent("Field list.zip")
    let folder = fixtures.appendingPathComponent("Listings")
    let original = try Data(contentsOf: source)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    try start(source, showing: ["Pairs", "Cherry.txt", "Apple.txt"])

    func listingMenu(_ scope: String, _ format: String) throws {
        try operation("Archive")
        let archive = { menuItems(of: menuBarItem("Archive")) }
        let scopes = { menuItems(of: archive().first { text($0, "AXTitle") == "Export Listing" }) }
        let formats = { menuItems(of: scopes().first { text($0, "AXTitle") == scope }) }
        _ = try moveHighlight(to: "Export Listing", key: Key.down, name: "Down", archive)
        try key(Key.right, name: "Right (listing scopes)")
        _ = try awaitState("The scope menu did not open") { highlighted(scopes()) }
        _ = try moveHighlight(to: scope, key: Key.down, name: "Down", scopes)
        try key(Key.right, name: "Right (formats)")
        _ = try awaitState("Missing the format menu") { highlighted(formats()) }
        _ = try moveHighlight(to: format + "…", key: Key.down, name: "Down", formats)
    }

    try step("H14 preserve the staged folder on Escape and return from formats to scopes with Left") {
        for _ in 0..<4 where !isSelected("Pairs") { try key(Key.down, name: "Down") }
        try require(isSelected("Pairs"), "Could not select the collapsed folder")
        try key(Key.returnKey, name: "Return (rename folder)")
        _ = try awaitState("Missing the inline name field") { textFromFocus() == "Pairs" ? true : nil }
        try type("Plums", name: "Plums")
        try key(Key.returnKey, name: "Return (stage folder rename)")
        _ = try awaitState("The renamed folder did not stay selected and collapsed") {
            isSelected("Plums") && !shown("Grapes.txt") && !shown("Berry.txt") ? true : nil
        }
        try listingMenu("Selection", "CSV")
        capture("H14", frame: display)
        let scopes = {
            menuItems(of: menuItems(of: menuBarItem("Archive")).first { text($0, "AXTitle") == "Export Listing" })
        }
        try key(Key.escape, name: "Escape (dismiss)")
        let afterEscape = try awaitState("Escape did not dismiss all menus and return to the staged folder") {
            sheets().isEmpty && highlighted(menuBarItems()) == nil &&
                archiveHasKeyboard() && isSelected("Plums") ? "document" : nil
        }
        try listingMenu("Selection", "CSV")
        try key(Key.left, name: "Left (return to Selection)")
        _ = try awaitState("Left did not leave Selection highlighted") {
            highlighted(scopes()) == "Selection" && sheets().isEmpty ? true : nil
        }
        // A parent item can remain highlighted while its submenu is open.
        // A single Up must now change the scope, not the format.
        try key(Key.up, name: "Up (Current View)")
        _ = try awaitState("The listing scopes did not regain keyboard input") {
            highlighted(scopes()) == "Current View" ? true : nil
        }
        try closeMenus()
        try require(isSelected("Plums"), "The menu changed the selected folder")
        return ["collapsed": true, "staged": "Plums", "after_escape": afterEscape,
                "after_left": "Selection", "after_up": "Current View"]
    }
    for (scope, format, explanation, tag) in [
        ("Selection", "CSV", "2 records. Includes selected folder contents once.", "selection"),
        ("Current View", "Text", "2 records in display order.", "view"),
        ("Full Archive", "CSV", "4 records in archive order.", "all"),
    ] {
        try step("H14 export \(scope) to \(format)") {
            try listingMenu(scope, format)
            try key(Key.returnKey, name: "Return (export \(scope))")
            let ext = format == "CSV" ? "csv" : "txt"
            let stem = "Field list \(scope.lowercased()) listing"
            let name = stem + "." + ext
            let panel = try awaitState("Missing the proposed name or scope for \(scope)") {
                guard let panel = sheet(withButton: ["Save"]) else { return nil as AXUIElement? }
                let labels = formText(panel).joined(separator: "\n")
                return labels.contains(explanation) && labels.contains("staged names") && labels.contains(stem)
                    ? panel : nil
            }
            func inListings() -> Bool {
                descendants(panel).contains { node in
                    text(node, "AXRole") == "AXPopUpButton" &&
                        [label(node), text(node, "AXValue")].contains(folder.lastPathComponent)
                }
            }
            if !inListings() {
                _ = try goTo(folder.path, name: "Listings", then: "open Listings")
            }
            _ = try awaitState("The Save panel did not navigate to Listings") { inListings() ? true : nil }
            let out = folder.appendingPathComponent(name)
            try require(!FileManager.default.fileExists(atPath: out.path), "The listing name is already in use")
            capture("H14-" + tag)
            try pressFormButton("Save", on: panel)
            _ = try awaitState("Missing \(name) or the document lost its selection") {
                sheets().isEmpty && isSelected("Plums") && FileManager.default.fileExists(atPath: out.path) ? true : nil
            }
            try require(try Data(contentsOf: source) == original, "Export saved the pending rename to the ZIP")
            return ["file": name, "explanation": explanation]
        }
    }
    try key(6, .maskCommand, name: "Command-Z (undo folder rename)")
    _ = try awaitState("Listing export changed the undo history") { shown("Pairs") && !shown("Plums") ? true : nil }
    try require(try Data(contentsOf: source) == original, "Listing export modified the archive")
    report["untouched"] = true
}

// H15 and H27. A ten-message Inbox includes one unreadable attachment.
// The report and MIME output must use the free name beside an older EML.
func checkWorkspaceMail() throws {
    let source = fixtures.appendingPathComponent("Field mail.pst")
    let folder = fixtures.appendingPathComponent("Mail")
    let taken = folder.appendingPathComponent("Inbox/0003 Page.eml")
    let original = try Data(contentsOf: source)
    let previous = try Data(contentsOf: taken)
    let missing = "Inbox/0003 Page 2.eml: image2.png:"
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    try start(source, showing: ["Inbox"])
    try step("H15 export Inbox through the document’s folder panel") {
        for _ in 0..<8 where !isSelected("Inbox") { try key(Key.down, name: "Down") }
        try require(isSelected("Inbox"), "Could not select Inbox")
        try operation("Archive")
        _ = try moveHighlight(to: "Export as EML…", key: Key.down, name: "Down") {
            menuItems(of: menuBarItem("Archive"))
        }
        capture("H15", frame: display)
        try key(Key.returnKey, name: "Return (Export as EML)")
        _ = try awaitState("Missing the mail destination panel") { sheet(withButton: ["Choose", "Open"]) }
        pause(0.4)
        _ = try goTo(folder.path, name: "Mail", then: "open Mail")
        let picker = try awaitState("The panel did not navigate to Mail") {
            guard let panel = sheet(withButton: ["Choose", "Open"]), descendants(panel).contains(where: {
                text($0, "AXRole") == "AXPopUpButton" && [label($0), text($0, "AXValue")].contains("Mail")
            }) else { return nil as AXUIElement? }
            return panel
        }
        try require(try Data(contentsOf: taken) == previous, "The occupied name changed before export")
        try pressFormButton(buttons(picker).contains("Choose") ? "Choose" : "Open", on: picker)
        return ["selected": "Inbox", "folder": "Mail"]
    }
    try step("H27 distinguish the ten messages from their one missing picture") {
        let alert = try awaitState("The export omitted the attachment warning", timeout: 40) {
            (sheets() + children(appElement, "AXWindows")).first { window in
                let words = formText(window).joined(separator: "\n")
                return buttons(window).contains("OK") && words.contains("10 of 10 messages")
                    && words.contains(missing) && words.contains("wrong checksum")
            }
        }
        capture("H27")
        try pressFormButton("OK", on: alert)
        _ = try awaitState("The warning did not return to Inbox") {
            archiveHasKeyboard() && isSelected("Inbox") && sheets().isEmpty ? true : nil
        }
        try require(try Data(contentsOf: taken) == previous, "The occupied message was replaced")
        try require(try Data(contentsOf: source) == original, "Export changed the PST")
        try key(Key.zero, [.maskAlternate, .maskCommand], name: "Option-Command-0")
        let log = try awaitState("No Activity report for the export") {
            children(appElement, "AXWindows").first { text($0, "AXIdentifier") == "ArcForgeActivity" }
        }
        NSPasteboard.general.clearContents()
        try pressFormButton("Copy", on: log)
        _ = try awaitState("Activity attributed the missing attachment to the wrong file") {
            guard let entry = NSPasteboard.general.string(forType: .string),
                  entry.contains(missing), entry.contains("wrong checksum"),
                  !entry.contains("Inbox/0003 Page.eml: image2.png:") else { return nil as Bool? }
            return true
        }
        capture("H27-activity", frame: bounds(log))
        return ["messages": 10, "missing": missing, "untouched": true]
    }
}

func checkWorkspaceNested() throws {
    let outer = fixtures.appendingPathComponent("Delivery.zip")
    let projects = fixtures.appendingPathComponent("Projects")
    let name = "Field notes.zip", sent = "README.txt", edited = "Revised.txt"
    let copy = projects.appendingPathComponent(name)
    let original = try Data(contentsOf: outer)
    var expected = try zipEntries(fixtures.appendingPathComponent(name))
    guard let contents = expected.removeValue(forKey: sent) else { throw Failure("No README in the child") }
    expected[edited] = contents
    try require(!FileManager.default.fileExists(atPath: copy.path), "The child copy already exists")
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = outer.lastPathComponent
    try start(outer, showing: [name])
    guard let window = archiveWindow() else { throw Failure("Missing parent document") }

    try step("G12 enter the selected ZIP, edit its README and cancel Save As") {
        if !isSelected(name) { try key(Key.down, name: "Down") }
        try require(isSelected(name), "Field notes.zip was not selected")
        try key(Key.down, .maskCommand, name: "Command-Down")
        _ = try awaitState("The child did not open in the parent window") {
            active(window) && shown(sent) && shown("Documents") && !shown(name) ? true : nil
        }
        for _ in 0..<8 where !isSelected(sent) { try key(Key.down, name: "Down") }
        try require(isSelected(sent), "The child README was not selected")
        try key(Key.returnKey, name: "Return (rename README)")
        _ = try awaitState("The nested document did not offer to rename README") {
            focusIsTextField() && textFromFocus()?.hasPrefix("README") == true ? true : nil
        }
        try type("Revised", name: "Revised")
        try require(textFromFocus() == edited, "Rename lost the extension")
        try key(Key.returnKey, name: "Return (stage rename)")
        _ = try awaitState("The nested rename did not apply") { shown(edited) && !shown(sent) ? true : nil }
        try key(Key.s, [.maskCommand, .maskShift], name: "Shift-Command-S")
        let panel = try awaitState("Save As did not ask for a new child copy") { sheet(withButton: ["Save"]) }
        try pressFormButton("Cancel", on: panel)
        _ = try awaitState("Cancel did not leave the child and its edit available") {
            active(window) && sheets().isEmpty && shown(edited) && !shown(sent) ? true : nil
        }
        try require(try Data(contentsOf: outer) == original, "Cancel overwrote Delivery.zip")
        try require(!FileManager.default.fileExists(atPath: copy.path), "Cancel published a child")
        capture("G12-cancel")
        return ["staged": edited, "parent_unchanged": true, "canceled": true]
    }

    try step("G12 save a verified child and return to the exact parent row") {
        try key(Key.s, .maskCommand, name: "Command-S (child)")
        let panel = try awaitState("Save did not ask for a new child copy") { sheet(withButton: ["Save"]) }
        pause(0.5)
        func inProjects() -> Bool {
            descendants(panel).contains { node in
                text(node, "AXRole") == "AXPopUpButton" &&
                    [label(node), text(node, "AXValue")].contains(projects.lastPathComponent)
            }
        }
        if !inProjects() {
            _ = try goTo(projects.path, name: "Projects", then: "open Projects")
        }
        _ = try awaitState("The Save panel did not navigate to Projects") { inProjects() ? true : nil }
        try replaceField(name)
        capture("G12", frame: display)
        try key(Key.returnKey, name: "Return (Save child)")
        _ = try awaitState("The parent did not regain the selected child row") {
            active(window) && sheets().isEmpty && isSelected(name) && !shown(edited)
                && FileManager.default.fileExists(atPath: copy.path) ? true : nil
        }
        let written = try zipEntries(copy)
        try require(written == expected && written.count == 89, "The child copy differs from the intended archive")
        try require(try Data(contentsOf: outer) == original, "The first Save wrote through to the parent")
        capture("G13")
        return ["child_entries": written.count, "selected": name, "parent_unchanged": true]
    }

    try step("G13 undo, redo and separately publish the verified replacement") {
        let saved = try Data(contentsOf: copy)
        func canSave() -> Bool {
            descendants(window).contains { label($0) == "Save" && ["1", "true"].contains(text($0, "AXEnabled") ?? "") }
        }
        _ = try awaitState("The parent has no pending replacement") { canSave() ? true : nil }
        try key(6, .maskCommand, name: "Command-Z")
        _ = try awaitState("Undo did not remove the replacement") { !canSave() && shown(name) ? true : nil }
        try require(try Data(contentsOf: copy) == saved, "Undo removed or changed the child copy")
        try require(try Data(contentsOf: outer) == original, "Undo published the parent")
        capture("G13-undo")
        try key(6, [.maskCommand, .maskShift], name: "Shift-Command-Z")
        _ = try awaitState("Redo did not restore the pending replacement") { canSave() && shown(name) ? true : nil }
        try key(Key.s, .maskCommand, name: "Command-S (parent)")
        _ = try awaitState("The parent could not publish the replacement") {
            guard active(window), sheets().isEmpty, !canSave(), let bytes = try? Data(contentsOf: outer),
                  bytes != original else { return nil as Bool? }
            return true
        }
        try require(try Data(contentsOf: copy) == saved, "Publishing the parent consumed the child copy")
        let members = try zipEntries(outer)
        try require(members.keys.sorted() == [name], "The parent contains unrelated changes")
        capture("G13-saved")
        return ["undo_kept_copy": true, "published": members.keys.sorted(), "copy_unchanged": true]
    }
}

// A changed archive cannot serve as the source for publishing an edit.
func reviewReplacement(_ revised: URL) throws -> AXUIElement {
    try key(Key.s, [.maskCommand, .maskShift], name: "Shift-Command-S")
    let panel = try awaitState("Save As did not show the owned panel") { sheet(withButton: ["Save"]) }
    pause(0.5)
    let directory = fixtures.lastPathComponent
    func inFixtures() -> Bool {
        descendants(panel).contains { node in
            text(node, "AXRole") == "AXPopUpButton" && [label(node), text(node, "AXValue")].contains(directory)
        }
    }
    if !inFixtures() {
        _ = try goTo(fixtures.path, name: directory, then: "open Archive fixtures")
    }
    try require(inFixtures(), "The save destination was not the disposable fixture directory")
    try replaceField(revised.lastPathComponent)
    try key(Key.returnKey, name: "Return (Save)")
    let confirmation = try awaitState("macOS did not ask about replacing Revised.zip") {
        sheet(withButton: ["Replace"])
    }
    try require(formText(confirmation).contains { $0.contains(revised.lastPathComponent) },
                "The replacement question did not name the intended file")
    try pressFormButton("Replace", on: confirmation)
    let review = try awaitState("The replacement review did not appear") { sheet(withButton: ["Replace File"]) }
    try require(formText(review).contains { $0.contains(revised.lastPathComponent) },
                "The app did not identify the destination")
    return review
}

/// Stop only our child while ArcForge owns a verified replacement. The
/// shell gives this case its own TMPDIR and its own archive directory.
func checkWorkspaceRecovery() throws {
    guard environment["RUNNER_ENVIRONMENT"] == "github-hosted",
          let scratch = environment["TMPDIR"], URL(fileURLWithPath: scratch).lastPathComponent.hasPrefix("recovery."),
          environment["REPLAY_FIXTURES"] != nil else { throw Failure("Expected an isolated hosted recovery run") }
    let source = fixtures.appendingPathComponent("Field notes.zip")
    let target = fixtures.appendingPathComponent("Revised.zip")
    let occupied = fixtures.appendingPathComponent("Revised (recovered).zip")
    let result = fixtures.appendingPathComponent("Revised (recovered 2).zip")
    let original = try Data(contentsOf: source)
    let previous = Data("Already here.\n".utf8)
    try original.write(to: target, options: .withoutOverwriting)
    try previous.write(to: occupied, options: .withoutOverwriting)
    var expected = try zipEntries(source)
    guard let image = expected.removeValue(forKey: "Illustrations/Alpine lake.png") else {
        throw Failure("Missing the image to rename")
    }
    expected["Illustrations/Braies.png"] = image
    func originals() throws {
        try require(try Data(contentsOf: source) == original && Data(contentsOf: target) == original
                    && Data(contentsOf: occupied) == previous, "Recovery changed an existing file")
    }
    func interrupt() throws -> URL {
        _ = try startFieldNotes(range: false)
        try key(Key.returnKey, name: "Return (rename)")
        _ = try awaitState("Rename did not select the image") {
            textFromFocus() == "Alpine lake.png" ? true : nil
        }
        try type("Braies", name: "Braies")
        try key(Key.returnKey, name: "Return (stage)")
        _ = try awaitState("The stem edit was not staged") { shown("Braies.png") ? true : nil }
        _ = try reviewReplacement(target)
        let path = try python("""
        import json, os, sys
        from pathlib import Path
        root = Path(sys.argv[1]) / ("arcforge-" + str(os.geteuid()))
        record, = root.glob("session-*/save-*.json")
        saved = json.loads(record.read_text())
        def decode(value):
            assert value["encoding"] == "unix-bytes-hex"
            return Path(os.fsdecode(bytes.fromhex(value["value"])))
        assert saved["state"] == "verified"
        assert decode(saved["target"]).samefile(sys.argv[2])
        home = decode(saved["stage_folder"]) if "stage_folder" in saved else Path(sys.argv[2]).parent
        member, = saved["files"]
        assert decode(member["published"]).name == Path(sys.argv[2]).name
        print(home / saved["stage"] / decode(member["staged"]))
        """, [scratch, target.path])
        let staged = URL(fileURLWithPath: path)
        try require(try zipEntries(staged) == expected, "The interrupted ZIP did not match the reviewed edit")
        try originals()
        try require(application.isRunning && sheet(withButton: ["Replace File"]) != nil,
                    "Lost the unpublished review before interruption")
        application.terminate()
        _ = try awaitState("ArcForge did not exit during review") { application.isRunning ? nil : true }
        try require(try zipEntries(staged) == expected, "Termination lost the verified replacement")
        return staged
    }
    func offer() throws -> AXUIElement {
        try start(source, showing: [], recovery: true)
        return try awaitState("No recovery offer for the verified replacement", timeout: 30) {
            guard windowTitle() == source.lastPathComponent,
                  let alert = sheet(withButton: ["Recover…"]),
                  Set(["Discard", "Cancel"]).isSubset(of: buttons(alert)),
                  formText(alert).contains(where: { $0.contains(target.lastPathComponent) && $0.contains("stays in place") })
            else { return nil as AXUIElement? }
            let documents = children(appElement, "AXWindows").filter { window in
                children(window).contains { text($0, "AXRole") == "AXToolbar" }
            }
            guard documents.count == 1 else { return nil }
            return alert
        }
    }
    let stage = try interrupt()
    try step("G28 defer the verified replacement until the next launch") {
        let question = try offer()
        capture("G28")
        try pressFormButton("Cancel", on: question)
        _ = try awaitState("Cancel did not return to the original") {
            sheets().isEmpty && shown("README.txt") && archiveHasKeyboard() ? true : nil
        }
        try originals()
        try require(try zipEntries(stage) == expected && !FileManager.default.fileExists(atPath: result.path),
                    "Cancel published or lost the replacement")
        return ["deferred": true, "entries": expected.count]
    }
    try step("G28 recover into two occupied names") {
        let question = try offer()
        try pressFormButton("Recover…", on: question)
        let picker = try awaitState("Recover did not open the folder panel") { sheet(withButton: ["Open", "Choose"]) }
        func inFixtures() -> Bool {
            descendants(picker).contains { node in
                text(node, "AXRole") == "AXPopUpButton"
                    && [label(node), text(node, "AXValue")].contains(fixtures.lastPathComponent)
            }
        }
        if !inFixtures() {
            _ = try goTo(fixtures.path, name: "Archive fixtures", then: "open Archive fixtures")
        }
        _ = try awaitState("Recovery did not navigate to the fixture folder") { inFixtures() ? true : nil }
        try pressFormButton(buttons(picker).contains("Choose") ? "Choose" : "Open", on: picker)
        _ = try awaitState("The verified archive was not moved to the first free name") {
            FileManager.default.fileExists(atPath: result.path)
                && !FileManager.default.fileExists(atPath: stage.path) && sheets().isEmpty ? true : nil
        }
        try originals()
        try require(try zipEntries(result) == expected, "The recovered archive has different payloads")
        return ["recovered": result.lastPathComponent, "entries": expected.count]
    }
    let recovered = try Data(contentsOf: result)
    let second = try interrupt()
    try step("G28 discard only the next unpublished save") {
        let question = try offer()
        try pressFormButton("Discard", on: question)
        _ = try awaitState("Discard left the offered stage behind") {
            !FileManager.default.fileExists(atPath: second.deletingLastPathComponent().path)
                && sheets().isEmpty && shown("README.txt") ? true : nil
        }
        try originals()
        try require(try Data(contentsOf: result) == recovered, "Discard touched the previously recovered copy")
        return ["discarded": true, "preserved": true]
    }
    report["untouched"] = true
}

// G08, G16 and G21. Work on a private copy. Even a successful Direct
// Mode save must leave the fixture used by the other replays intact.
func checkWorkspaceDirect() throws {
    let source = fixtures.appendingPathComponent("Field notes.zip")
    let original = try Data(contentsOf: source)
    let project = fixtures.deletingLastPathComponent().appendingPathComponent("Projects", isDirectory: true)
    try FileManager.default.createDirectory(at: project, withIntermediateDirectories: false)
    let document = try startFieldNotes(range: false, project: project)
    try sizeWorkflowDocument()
    let first = "Alpine lake.png", renamed = "Braies.png"
    let mode = "Direct Mode"
    let subtitle = "Direct Mode: each change is saved at once"
    func choose(_ command: String) throws {
        try operation("File")
        let item = try awaitState("Missing File > \(command)") {
            menuItems(of: menuBarItem("File")).first {
                text($0, "AXTitle") == command && ["true","1"].contains(text($0, "AXEnabled") ?? "")
            }
        }
        keyLog.append("AXPress (\(command))")
        _ = AXUIElementPerformAction(item, "AXPress" as CFString)
    }
    func verifyMode(_ enabled: Bool) throws {
        try operation("File")
        let mark = marks(menuItems(of: menuBarItem("File")))[mode]
        try require(mark != nil && (mark != "") == enabled, "File > Direct Mode mark \(mark ?? "missing")")
        try closeMenus()
    }
    func history(undo: Bool) throws {
        try operation("Edit")
        let items = menuItems(of: menuBarItem("Edit"))
        for (command, wanted) in [("Undo", undo), ("Redo", false)] {
            guard let item = items.first(where: { text($0, "AXTitle")?.hasPrefix(command) == true }),
                  let state = text(item, "AXEnabled") else { throw Failure("No \(command) command") }
            try require(["1","true"].contains(state) == wanted, "Unexpected \(command) state \(state)")
        }
        try closeMenus()
    }
    func rename() throws {
        try require(isSelected(first), "Expected Alpine lake.png before renaming")
        try key(Key.returnKey, name: "Return (rename)")
        _ = try awaitState("Missing inline editor") { textFromFocus() == first ? true : nil }
        try type("Braies", name: "Braies")
        _ = try awaitState("Expected Braies.png") { textFromFocus() == renamed ? true : nil }
        try key(Key.returnKey, name: "Return (confirm)")
        _ = try awaitState("The new member is not selected") {
            !focusIsTextField() && isSelected(renamed) && !shown(first) ? true : nil
        }
    }
    try step("G08 cancel switching with a pending rename") {
        try rename()
        try choose(mode)
        let alert = try awaitState("Missing pending edit question") { sheet(withButton: ["Save"]) }
        let choices = Set(buttons(alert).map { $0.replacingOccurrences(of: "’", with: "'") })
        try require(choices.isSuperset(of: ["Save","Don't Save","Cancel"])
                    && formText(alert).contains { $0.contains("before turning on Direct Mode") },
                    "Pending edits have no resolution: \(choices)")
        capture("G08-pending")
        try pressFormButton("Cancel", on: alert) { sheets().isEmpty && isSelected(renamed) }
        try verifyMode(false)
        try history(undo: true)
        try require(try Data(contentsOf: document) == original, "Cancel wrote the change")
        return ["staged": renamed, "direct": false, "unchanged": true]
    }
    try step("G16 cancel Revert once and then confirm") {
        for answer in ["Cancel", "Revert"] {
            try choose("Revert to Saved")
            let alert = try awaitState("No confirmation for Revert") { sheet(withButton: ["Revert"]) }
            try require(formText(alert).contains { $0.contains("Field notes.zip") && $0.contains("version on disk") },
                        "Revert did not name the archive and version")
            if answer == "Cancel" { capture("G16") }
            try pressFormButton(answer, on: alert) { sheets().isEmpty }
            if answer == "Cancel" {
                try require(isSelected(renamed), "Cancel lost the rename")
                try history(undo: true)
            } else {
                _ = try awaitState("Revert did not load the saved document") { shown("README.txt") && !shown(renamed) ? true : nil }
                try history(undo: false)
            }
            try require(try Data(contentsOf: document) == original, "Revert wrote to the archive")
        }
        return ["canceled":true, "reverted":true, "unchanged":true]
    }
    try step("G08 confirm Direct Mode only on the second attempt") {
        for answer in ["Cancel", "Turn On"] {
            try choose(mode)
            let question = try awaitState("No Direct Mode question") { sheet(withButton: ["Turn On"]) }
            let message = formText(question).joined(separator: " ")
            try require(message.contains("Field notes.zip") && message.contains("same checks as Save")
                        && message.contains("Undo is not available"), "The Direct Mode warning is incomplete")
            if answer == "Turn On" { capture("G08") }
            try pressFormButton(answer, on: question) { sheets().isEmpty }
            try verifyMode(answer == "Turn On")
            try require(try Data(contentsOf: document) == original, "The question wrote to the archive")
        }
        return ["canceled":true, "direct":true, "unchanged":true]
    }
    try step("G21 publish just the rename and keep Direct Mode scoped to this document") {
        if !isSelected(first) {
            for _ in 0..<8 where !isSelected("Illustrations") {
                try key(Key.up, name: "Up (Illustrations)")
                if isSelected("Documents") { try key(Key.down, name: "Down (Illustrations)") }
            }
            try require(isSelected("Illustrations"), "Missing Illustrations after Revert")
            if !shown(first) { try key(Key.right, name: "Right (open Illustrations)") }
            _ = try awaitState("Alpine lake.png is missing after Revert") { shown(first) ? true : nil }
            try key(Key.down, name: "Down (Alpine lake.png)")
            _ = try awaitState("Missing Alpine lake selection") { isSelected(first) ? true : nil }
        }
        try rename()
        _ = try awaitState("Direct Mode did not publish the renamed archive", timeout: 30) {
            guard let written = try? Data(contentsOf: document), written != original,
                  isSelected(renamed), !shown(first), sheets().isEmpty else { return nil as Bool? }
            return true
        }
        let images = rowOrder().filter { $0.hasSuffix(".png") }
        try require(images == ["Blue hour.png", renamed, "First light.png"], "Unexpected order \(images)")
        try verifyMode(true)
        try history(undo: false)
        let window = try awaitState("No archive after the write") { archiveWindow() }
        report["direct_subtitle"] = text(window, "AXSubTitle") ?? ""
        report["direct_labels"] = formText(window).filter { $0.contains(mode) }
        try require(text(window, "AXSubTitle") == subtitle || formText(window).contains(subtitle),
                    "The document no longer identifies Direct Mode")
        capture("G21")
        let count = try python("""
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1]) as old, zipfile.ZipFile(sys.argv[2]) as new:
            before, after = old.namelist(), new.namelist()
            assert old.testzip() is None and new.testzip() is None
            assert len(before) == len(set(before)) == len(after) == len(set(after)) == 89
            source, target = 'Illustrations/Alpine lake.png', 'Illustrations/Braies.png'
            assert source in before and target not in before
            assert set(after) == (set(before) - {source}) | {target}
            for name in before:
                assert old.read(name) == new.read(target if name == source else name)
            print(len(after))
        """, [source.path, document.path])
        try require(count == "89" && (try? Data(contentsOf: source)) == original, "The original fixture changed")
        // Keep another window alive to distinguish closing a document
        // from quitting the process or resetting its portable home.
        let pid = application.processIdentifier
        try key(45, [.maskCommand, .maskAlternate], name: "Option-Command-N")
        let empty = try awaitState("Missing the second window") {
            guard let front = element(appElement, "AXFocusedWindow"), !CFEqual(front, window),
                  active(front), buttons(front).contains("Open Archive…") else { return nil as AXUIElement? }
            return front
        }
        try operation("Window")
        let titles = menuItems(of: menuBarItem("Window")).compactMap { text($0, "AXTitle") }
        let expected = ["\(document.lastPathComponent) (\(subtitle))", "\(document.lastPathComponent) – \(subtitle)"]
        guard let title = titles.first(where: expected.contains) else {
            throw Failure("The Window menu did not identify the document in Direct Mode: \(titles)")
        }
        _ = try moveHighlight(to: title, key: Key.down, name: "Down") {
            menuItems(of: menuBarItem("Window"))
        }
        try key(Key.returnKey, name: "Return (back to Field notes)")
        _ = try awaitState("Direct Mode lost the selection after a window change") {
            active(window) && isSelected(renamed) ? true : nil
        }
        try verifyMode(true)
        try key(Key.w, .maskCommand, name: "Command-W")
        // File > Close Archive clears the document in place. Reuse
        // that very window, keeping the other one idle throughout.
        _ = try awaitState("Close Archive did not clear the original document") {
            active(window) && windowTitle() == "Untitled" && buttons(window).contains("Open Archive…")
                && !shown("README.txt") && buttons(empty).contains("Open Archive…") ? true : nil
        }
        try key(Key.o, .maskCommand, name: "Command-O")
        _ = try awaitState("Missing Open") { sheet(withButton: ["Open"]) }
        pause(0.5)
        _ = try goTo(document.path, name: "Field notes.zip", then: "open the published ZIP")
        try key(Key.returnKey, name: "Return (Open)")
        _ = try awaitState("The saved document did not reopen in the same process") {
            active(window) && application.processIdentifier == pid && sheets().isEmpty && shown("README.txt") ? true : nil
        }
        // The untouched fixture has exactly the same document title and
        // README. Identify the published copy by the changed entry.
        if !shown(renamed) {
            for _ in 0..<4 where !isSelected("Illustrations") {
                let before = selectedArchiveLabels()
                try key(Key.down, name: "Down (reopened ZIP)")
                _ = try awaitState("The reopened list did not advance") {
                    selectedArchiveLabels() != before ? true : nil
                }
            }
            try require(isSelected("Illustrations"), "No Illustrations in the reopened document")
            try key(Key.right, name: "Right (verify the saved rename)")
        }
        _ = try awaitState("The reopened ZIP does not contain the published rename") {
            active(window) && shown(renamed) && !shown(first) && rowOrder().filter { $0.hasSuffix(".png") } == images ? true : nil
        }
        try verifyMode(false)
        capture("G21-reopened")
        return ["members":89, "name":renamed, "images":images, "undo":false, "redo":false,
                "same_process":true, "reopened_name":renamed, "direct_on_reopen":false]
    }
    report["untouched"] = try Data(contentsOf: source) == original
}

// Close a document with a staged rename through the red button and
// Command-W. Another empty window stays open throughout, so a closed
// document cannot be confused with a finished process.
func checkWorkspaceClose() throws {
    let source = fixtures.appendingPathComponent("Field notes.zip")
    let original = try Data(contentsOf: source)
    let manager = FileManager.default
    let project = fixtures.deletingLastPathComponent().appendingPathComponent("Projects", isDirectory: true)
    try manager.createDirectory(at: project, withIntermediateDirectories: false)
    let document = try startFieldNotes(range: false, project: project)
    try sizeWorkflowDocument()
    let first = "Alpine lake.png", renamed = "Braies.png"
    let pid = application.processIdentifier
    guard let window = archiveWindow() else { throw Failure("No document") }
    try key(45, [.maskCommand, .maskAlternate], name: "Option-Command-N")
    let empty = try awaitState("Missing the second window") {
        guard let front = element(appElement, "AXFocusedWindow"), !CFEqual(front, window),
              active(front), buttons(front).contains("Open Archive…") else { return nil as AXUIElement? }
        return front
    }
    try require(AXUIElementPerformAction(window, "AXRaise" as CFString) == .success, "Could not raise the document")
    _ = try awaitState("The document did not return to the front") { active(window) && isSelected(first) ? true : nil }

    func edited() -> Bool {
        if let state = text(window, "AXEdited") { return ["true", "1"].contains(state) }
        return text(window, "AXTitle")?.hasSuffix(" – Edited") == true || formText(window).contains("Edited")
    }
    func files() throws -> [String] { try manager.contentsOfDirectory(atPath: project.path).sorted() }
    func untouched(_ moment: String) throws {
        try require(try Data(contentsOf: document) == original && files() == [document.lastPathComponent],
                    "\(moment) changed the archive or left a file beside it")
    }
    func undoAvailable() throws {
        try operation("Edit")
        guard let undo = menuItems(of: menuBarItem("Edit")).first(where: { text($0, "AXTitle")?.hasPrefix("Undo") == true })
        else { throw Failure("No Undo command") }
        try require(["1", "true"].contains(text(undo, "AXEnabled") ?? ""), "The rename lost its Undo step")
        try closeMenus()
    }
    func rename() throws {
        try require(isSelected(first), "Expected Alpine lake.png before renaming")
        try key(Key.returnKey, name: "Return (rename)")
        _ = try awaitState("Missing inline editor") { textFromFocus() == first ? true : nil }
        try type("Braies", name: "Braies")
        _ = try awaitState("Expected Braies.png") { textFromFocus() == renamed ? true : nil }
        try key(Key.returnKey, name: "Return (confirm)")
        _ = try awaitState("The staged rename is not selected or the window is not marked as edited") {
            !focusIsTextField() && isSelected(renamed) && !shown(first) && edited() ? true : nil
        }
    }
    func requestClose(red: Bool) throws -> AXUIElement {
        if red {
            guard let close = element(window, "AXCloseButton") else { throw Failure("No close button") }
            keyLog.append("AXPress (close button)")
            // The sheet can appear before AppKit replies to the press.
            _ = AXUIElementPerformAction(close, "AXPress" as CFString)
        } else {
            try key(Key.w, .maskCommand, name: "Command-W")
        }
        let alert = try awaitState("Closing the edited document asked nothing") { sheet(withButton: ["Save"]) }
        let choices = Set(buttons(alert).map { $0.replacingOccurrences(of: "’", with: "'") })
        try require(choices == ["Save", "Don't Save", "Cancel"]
                    && formText(alert).contains { $0.contains(document.lastPathComponent) },
                    "The question does not name the archive and its three answers: \(choices)")
        return alert
    }
    func discard(_ alert: AXUIElement, then transition: @escaping () -> Bool) throws {
        guard let title = buttons(alert).first(where: { $0.hasPrefix("Don") }) else { throw Failure("No Don't Save") }
        try pressFormButton(title, on: alert, transition: transition)
    }
    func cleared() -> Bool {
        active(window) && windowTitle() == "Untitled" && buttons(window).contains("Open Archive…")
            && !shown("README.txt") && sheets().isEmpty
    }
    func reopen() throws {
        try key(Key.o, .maskCommand, name: "Command-O")
        _ = try awaitState("Missing Open") { sheet(withButton: ["Open"]) }
        pause(0.5)
        _ = try goTo(document.path, name: document.lastPathComponent, then: "open the archive again")
        try key(Key.returnKey, name: "Return (Open)")
        _ = try awaitState("The archive did not reopen") {
            application.processIdentifier == pid && sheets().isEmpty && shown("README.txt") ? true : nil
        }
        for _ in 0..<8 where !isSelected("Illustrations") {
            let before = selectedArchiveLabels()
            try key(Key.down, name: "Down (reopened archive)")
            _ = try awaitState("The reopened list did not advance") { selectedArchiveLabels() != before ? true : nil }
        }
        try require(isSelected("Illustrations"), "No Illustrations in the reopened archive")
        if !shown(first) && !shown(renamed) { try key(Key.right, name: "Right (open Illustrations)") }
        _ = try awaitState("Illustrations did not open") { shown(first) || shown(renamed) ? true : nil }
    }

    try step("G06 Escape keeps the rename, its selection and Undo") {
        try rename()
        for red in [true, false] {
            _ = try requestClose(red: red)
            if red { capture("G06") }
            try key(Key.escape, name: "Escape (Cancel)")
            _ = try awaitState("Escape did not return to the edited document") {
                active(window) && sheets().isEmpty && focusPlace() == "archive list"
                    && isSelected(renamed) && !shown(first) && edited() ? true : nil
            }
            try undoAvailable()
            try untouched("Escape")
        }
        return ["red_button": true, "command_w": true, "selected": renamed, "undo": true, "unchanged": true]
    }
    try step("G06 a save that fails leaves the window open") {
        defer { try? manager.setAttributes([.posixPermissions: 0o755], ofItemAtPath: project.path) }
        try manager.setAttributes([.posixPermissions: 0o555], ofItemAtPath: project.path)
        try require(!manager.isWritableFile(atPath: project.path), "The folder still accepts files")
        try pressFormButton("Save", on: requestClose(red: true)) { sheet(withButton: ["Save"]) == nil }
        let notice = "The changes were not saved. ArcForge kept the window open."
        let reason = "Permission denied"
        _ = try awaitState("The failed save was not reported in the window that stays open", timeout: 30) {
            let words = formText(window)
            return active(window) && sheets().isEmpty && words.contains(notice)
                && words.contains(where: { $0.contains(reason) })
                && isSelected(renamed) && !shown(first) && edited() ? true : nil
        }
        capture("G06-failed")
        // The request ended with the error. Another moment must not close
        // the window or repeat the save.
        pause(1.5)
        try require(active(window) && sheets().isEmpty && isSelected(renamed) && edited(),
                    "The document closed after its save had failed")
        try undoAvailable()
        try untouched("The failed save")
        return ["notice": notice, "reason": reason, "selected": renamed, "undo": true, "unchanged": true]
    }
    try step("G06 Don't Save discards the rename and writes nothing") {
        try discard(requestClose(red: false), then: cleared)
        _ = try awaitState("Don't Save did not clear the document") { cleared() ? true : nil }
        try untouched("Don't Save")
        try reopen()
        try require(shown(first) && !shown(renamed) && !edited(), "The discarded rename came back")
        return ["unchanged": true, "reopened": first, "same_process": application.processIdentifier == pid]
    }
    try step("G06 Save finishes before the window closes once") {
        try clickArchiveRow(first)
        _ = try awaitState("Could not select Alpine lake.png again") { isSelected(first) ? true : nil }
        try rename()
        try untouched("The second rename")
        func windows() -> [AXUIElement] { children(appElement, "AXWindows") }
        let before = windows().count
        try pressFormButton("Save", on: requestClose(red: true)) {
            !windows().contains { CFEqual($0, window) } || sheet(withButton: ["Save"]) == nil
        }
        _ = try awaitState("Save did not close the window", timeout: 30) {
            !windows().contains { CFEqual($0, window) } ? true : nil
        }
        // The new bytes must already be in place when the window is gone.
        let written = try Data(contentsOf: document)
        pause(1)
        try require(application.isRunning && application.processIdentifier == pid && windows().count == before - 1
                    && windows().contains { CFEqual($0, empty) } && sheets().isEmpty,
                    "Closing one document changed another window")
        try require(try written != original && Data(contentsOf: document) == written
                    && files() == [document.lastPathComponent], "The archive was not final when its window closed")
        let count = try python("""
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1]) as old, zipfile.ZipFile(sys.argv[2]) as new:
            before, after = old.namelist(), new.namelist()
            assert old.testzip() is None and new.testzip() is None
            assert len(before) == len(set(before)) == len(after) == len(set(after)) == 89
            source, target = 'Illustrations/Alpine lake.png', 'Illustrations/Braies.png'
            assert set(after) == (set(before) - {source}) | {target}
            for name in before:
                assert old.read(name) == new.read(target if name == source else name)
            print(len(after))
        """, [source.path, document.path])
        try require(count == "89", "Python did not read the saved ZIP")
        return ["members": 89, "name": renamed, "closed": 1, "other_window": true, "same_process": true]
    }
    try step("G06 Quit asks about each edited document") {
        let second = project.appendingPathComponent("Postcards.zip")
        try manager.copyItem(at: source, to: second)
        let archives = [document, second]
        let before = try archives.map { try Data(contentsOf: $0) }
        func bytes(_ index: Int) throws -> Data { try Data(contentsOf: archives[index]) }
        func opened(_ name: String) -> AXUIElement? {
            children(appElement, "AXWindows").first { text($0, "AXTitle")?.hasPrefix(name) == true }
        }
        // Later checks read the known window. Follow the active one here.
        func front() -> Bool { element(appElement, "AXFocusedWindow").map(active) == true }
        for (index, archive) in archives.enumerated() {
            if index > 0 {
                try key(45, [.maskCommand, .maskAlternate], name: "Option-Command-N")
                _ = try awaitState("Missing a window for \(archive.lastPathComponent)") {
                    front() && windowTitle() == "Untitled" && sheets().isEmpty ? true : nil
                }
            }
            try require(front() && windowTitle() == "Untitled", "Expected an empty window for \(archive.lastPathComponent)")
            try key(Key.o, .maskCommand, name: "Command-O")
            _ = try awaitState("Missing Open") { sheet(withButton: ["Open"]) }
            pause(0.5)
            _ = try goTo(archive.path, name: archive.lastPathComponent, then: "open \(archive.lastPathComponent)")
            try key(Key.returnKey, name: "Return (Open)")
            _ = try awaitState("\(archive.lastPathComponent) did not open") {
                windowTitle().hasPrefix(archive.lastPathComponent) && sheets().isEmpty && shown("README.txt") ? true : nil
            }
            try clickArchiveRow("README.txt")
            _ = try awaitState("Could not select README.txt") { isSelected("README.txt") ? true : nil }
            try key(Key.returnKey, name: "Return (rename)")
            _ = try awaitState("Missing inline editor") { textFromFocus() == "README.txt" ? true : nil }
            try type("Revised", name: "Revised")
            try key(Key.returnKey, name: "Return (confirm)")
            _ = try awaitState("The rename was not staged") { !focusIsTextField() && isSelected("Revised.txt") ? true : nil }
            try require(try bytes(index) == before[index], "The rename wrote \(archive.lastPathComponent)")
        }
        // The order of the questions is not part of the contract. Each one
        // names a single archive.
        func question() throws -> (AXUIElement, Int) {
            try awaitState("Quit asked nothing", timeout: 30) {
                for window in children(appElement, "AXWindows") {
                    knownArchiveWindow = window
                    if sheet(withButton: ["Save"]) != nil { break }
                }
                guard let alert = sheet(withButton: ["Save"]) else { return nil as (AXUIElement, Int)? }
                let words = formText(alert).joined(separator: " ")
                let named = archives.indices.filter { words.contains(archives[$0].lastPathComponent) }
                return named.count == 1 ? (alert, named[0]) : nil
            }
        }
        try key(Key.q, .maskCommand, name: "Command-Q")
        let (alert, saved) = try question()
        let kept = 1 - saved
        try pressFormButton("Save", on: alert) {
            (try? bytes(saved)) != before[saved]
        }
        let (_, asked) = try question()
        try require(asked == kept, "Quit asked twice about \(archives[asked].lastPathComponent)")
        try require(try bytes(saved) != before[saved] && bytes(kept) == before[kept],
                    "The first answer did not save precisely its own archive")
        try key(Key.escape, name: "Escape (Cancel Quit)")
        _ = try awaitState("Cancel did not return to the unsaved document") {
            front() && windowTitle().hasPrefix(archives[kept].lastPathComponent) && sheets().isEmpty
                && shown("Revised.txt") ? true : nil
        }
        pause(1.5)
        try require(application.isRunning && sheets().isEmpty && opened(archives[kept].lastPathComponent) != nil,
                    "Quit went on after Cancel")
        try require(try bytes(kept) == before[kept], "Cancel wrote the unsaved archive")
        let after = try bytes(saved)
        try key(Key.q, .maskCommand, name: "Command-Q again")
        let (last, again) = try question()
        try require(again == kept, "Quit asked about a saved archive")
        try discard(last) { !application.isRunning }
        _ = try awaitState("Don't Save did not complete Quit", timeout: 30) { application.isRunning ? nil : true }
        try require(try bytes(kept) == before[kept] && bytes(saved) == after
                    && files() == archives.map(\.lastPathComponent).sorted(), "Quit changed an archive after the answers")
        _ = try python("""
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1]) as archive:
            assert archive.testzip() is None
            names = archive.namelist()
            assert len(names) == 89 and 'Revised.txt' in names and 'README.txt' not in names
        """, [archives[saved].path])
        return ["questions": 3, "saved": 1, "canceled": true, "discarded": 1, "ended": true]
    }
    report["untouched"] = try Data(contentsOf: source) == original
}

// Make each edit in the real outline. Check the original file after every
// command, including both undos of a renamed new folder.
func checkWorkspaceMembers() throws {
    let source = try startFieldNotes(range: false)
    let original = try Data(contentsOf: source)
    try sizeWorkflowDocument()
    report["input"] = "Quartz keyboard and pointer input with AppKit accessibility checks"
    let folder = "Illustrations", first = "Alpine lake.png", second = "Blue hour.png", third = "First light.png"
    let names = [first, second, third]
    func intact() throws {
        try require(try Data(contentsOf: source) == original, "A staged edit wrote to the ZIP")
    }
    func select(_ name: String) throws {
        if !isSelected(name) { try clickArchiveRow(name) }
        _ = try awaitState("Could not select \(name)") {
            focusPlace() == "archive list" && selectedArchiveLabels() == [name] ? true : nil
        }
    }
    func undo(_ expected: @escaping () -> Bool) throws {
        try key(6, .maskCommand, name: "Command-Z")
        _ = try awaitState("Undo did not restore the expected rows") { expected() ? true : nil }
        try intact()
    }
    func images() -> [String] {
        rowOrder().map { $0.components(separatedBy: ", Copy of ").first ?? $0 }.filter { $0.hasSuffix(".png") }
    }
    try step("G18 paste the same image twice and undo each copy") {
        try select(first)
        try key(8, .maskCommand, name: "Command-C (Alpine lake.png)")
        try select(folder)
        let copy = "Alpine lake copy.png", another = "Alpine lake copy 2.png"
        for name in [copy, another] {
            try key(Key.v, .maskCommand, name: "Command-V (\(name))")
            _ = try awaitState("The new copy is not selected: \(name)") {
                selectedArchiveLabels() == [name + ", Copy of Illustrations/" + first + ", written when you save"]
                    && shown(first) && shown(copy) ? true : nil
            }
            try intact()
            if name == copy { capture("G18") }
        }
        try require(Set(images()) == Set(names + [copy, another]) && images().count == 5, "Incorrect copy names")
        capture("G18-second")
        try undo { shown(copy) && !shown(another) && images().count == 4 }
        try undo { images() == names }
        return ["copies": [copy, another], "undone": 2, "original": true]
    }
    try step("G20 create a folder, edit its name and undo both changes") {
        let generated = "untitled folder", final = "Prints"
        for cancel in [true, false] {
            try select(folder)
            try key(45, [.maskCommand, .maskShift], name: "Shift-Command-N")
            _ = try awaitState("No generated name in the inline editor") {
                focusIsTextField() && textFromFocus() == generated ? true : nil
            }
            if cancel {
                capture("G20")
                try key(Key.escape, name: "Escape (keep generated name)")
                _ = try awaitState("Escape removed the new folder") { !focusIsTextField() && isSelected(generated) ? true : nil }
            } else {
                try type(first, name: first)
                try require(textFromFocus() == first, "The generated name was not selected")
                try key(Key.returnKey, name: "Return (conflicting name)")
                _ = try awaitState("The conflicting folder name was not retained for correction") {
                    guard focusIsTextField(), textFromFocus() == first, let field = focused(),
                          let help = text(field, "AXHelp"), help.contains(first),
                          help.contains("already exists") else { return nil as Bool? }
                    return true
                }
                capture("G20-collision")
                try type(final, name: final)
                try require(textFromFocus() == final, "The conflicting name was not selected")
                try key(Key.returnKey, name: "Return (name folder)")
                _ = try awaitState("Missing named folder") { isSelected(final) && !shown(generated) ? true : nil }
                capture("G20-named")
                try undo { shown(generated) && !shown(final) }
            }
            try intact()
            try undo { !shown(generated) && !shown(final) && images() == names }
        }
        return ["escape": generated, "collision": first, "named": final, "undone": 2]
    }
    try step("G19 delete the middle image and restore its selection and preview") {
        try select(second)
        guard let window = archiveWindow() else { throw Failure("No document") }
        func preview(_ name: String) -> Bool {
            guard isSelected(name), focused().flatMap(label) == name, let win = archiveWindow(), let area = bounds(win) else { return false }
            let panel = descendants(win).filter {
                guard let frame = bounds($0) else { return false }
                return frame.midX > area.minX + area.width * 0.67 && area.intersects(frame)
            }
            return panel.contains { label($0) == name && text($0, "AXRole") == "AXStaticText" }
                && panel.contains { text($0, "AXRole") == "AXImage" && (bounds($0)?.width ?? 0) > 80 && (bounds($0)?.height ?? 0) > 60 }
        }
        _ = try awaitState("No original preview") { preview(second) ? true : nil }
        capture("G19-before")
        try key(51, name: "Delete (Blue hour.png)")
        _ = try awaitState("The middle image was not removed") { images() == [first, third] ? true : nil }
        try intact()
        _ = try awaitState("Delete did not move the selection and preview to First light.png") {
            selectedArchiveLabels() == [third] && formText(window).contains("1 pending deletion") && preview(third) ? true : nil
        }
        capture("G19")
        try undo { images() == names }
        _ = try awaitState("Undo did not restore Blue hour.png and its preview") {
            selectedArchiveLabels() == [second] && !formText(window).contains("1 pending deletion") && preview(second) ? true : nil
        }
        capture("G19-restored")
        return ["deleted": second, "next": third, "restored": second, "preview": true]
    }
    try intact()
    report["untouched"] = true
}

// G01. Both files live together in a fresh directory, so Command-A in
// Open cannot include the source ZIP or any other input.
func checkWorkspaceAdditions() throws {
    let source = try startFieldNotes(range: false)
    let original = try Data(contentsOf: source)
    try sizeWorkflowDocument()
    report["input"] = "Quartz keyboard and pointer input with AppKit accessibility checks"
    let names = ["Print guide.txt", "Trail log.txt"]
    let directory = source.deletingLastPathComponent().appendingPathComponent("Projects Two", isDirectory: true)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
    for name in names {
        try Data(name.utf8).write(to: directory.appendingPathComponent(name), options: .withoutOverwriting)
    }
    func intact() throws {
        try require(try Data(contentsOf: source) == original, "The ZIP changed before Save")
        for name in names {
            let bytes = try Data(contentsOf: directory.appendingPathComponent(name))
            try require(bytes == Data(name.utf8), "An input changed")
        }
    }
    let previous = "README.txt"
    try clickArchiveRow(previous)
    _ = try awaitState("Could not select the root member") { selectedArchiveLabels() == [previous] ? true : nil }
    let rows = rowOrder()
    func panel(_ titles: Set<String>) -> AXUIElement? {
        let dialogs = children(appElement, "AXWindows").filter { text($0, "AXSubrole") == "AXDialog" }
        return (sheets() + dialogs).first { !Set(buttons($0)).isDisjoint(with: titles) }
    }
    func review() throws -> AXUIElement {
        try key(2, .maskCommand, name: "Command-D")
        _ = try awaitState("Command-D did not open the file panel") { panel(["Open", "Choose", "Add"]) }
        pause(0.5)
        _ = try goTo(directory.appendingPathComponent(names[0]).path, name: names[0], then: "select the first file")
        let picker = try awaitState("No picker for the two additions") { panel(["Open", "Choose", "Add"]) }
        try key(0, .maskCommand, name: "Command-A (two files)")
        guard let action = buttons(picker).first(where: { ["Open", "Choose", "Add"].contains($0) }) else {
            throw Failure("No Open button")
        }
        try pressFormButton(action, on: picker) { panel(["Stage Changes"]) != nil }
        let dialog = try awaitState("Missing the Add review") { panel(["Stage Changes"]) }
        let details = formText(dialog).joined(separator: "\n")
        try require(names.allSatisfy { details.contains($0) } && details.contains("Archive folder · Archive root")
                    && details.contains("2 added, 0 replaced, 0 kept, 0 removed, 0 skipped"),
                    "The review did not describe the two additions at the root")
        try intact()
        return dialog
    }
    try step("G01 cancel both files and keep the original selection") {
        let dialog = try review()
        capture("G01")
        try pressFormButton("Cancel", on: dialog)
        _ = try awaitState("Cancel changed the rows or selection") {
            sheets().isEmpty && archiveHasKeyboard() && rowOrder() == rows && selectedArchiveLabels() == [previous] ? true : nil
        }
        try intact()
        return ["inputs": names, "selection": previous, "canceled": true]
    }
    try step("G01 stage two files with one Undo") {
        let dialog = try review()
        try pressFormButton("Stage Changes", on: dialog)
        let added = names.map { $0 + ", Added from disk, written when you save" }
        _ = try awaitState("Expected exactly two new rows marked as added") {
            let changed = rowOrder()
            return sheets().isEmpty && archiveHasKeyboard() && changed.count == rows.count + 2
                && Set(changed) == Set(rows + added) ? true : nil
        }
        capture("G01-staged")
        try intact()
        try key(6, .maskCommand, name: "Command-Z")
        _ = try awaitState("The two additions survived Undo") { rowOrder() == rows ? true : nil }
        try intact()
        return ["added": names, "undone": 1, "original": true]
    }
    report["untouched"] = true
}

// G17. Verify a draft and a staged comment independently from the ZIP.
func checkWorkspaceComment() throws {
    let source = try startFieldNotes(range: false)
    let original = try Data(contentsOf: source)
    let copy = source.deletingLastPathComponent().appendingPathComponent("Untouched.zip")
    try original.write(to: copy, options: .withoutOverwriting)
    try sizeWorkflowDocument()
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("No document") }
    report["input"] = "Quartz keyboard and pointer input with AppKit accessibility checks"
    func editor() -> AXUIElement? {
        descendants(win).first { label($0) == "Comment" && ["AXTextArea", "AXTextField"].contains(text($0, "AXRole") ?? "") }
    }
    func click(_ title: String) throws {
        let rect = try awaitState("Missing the Inspector control " + title) { () -> CGRect? in
            guard active(win), sheets().isEmpty else { return nil }
            let node = title == "Comment" ? editor() : descendants(win).first {
                text($0, "AXRole") == "AXButton" && label($0) == title && (bounds($0)?.midX ?? 0) > area.midX
                    && (bounds($0)?.midY ?? 0) > area.midY
            }
            guard let box = node.flatMap(bounds), area.contains(box), box.midX > area.midX,
                  box.width > 2, box.height > 2 else { return nil }
            return box
        }
        keyLog.append("Click " + title)
        try clickArchive(CGPoint(x: rect.midX, y: rect.midY))
    }
    func value() -> String? { editor().flatMap { text($0, "AXValue") } }
    func empty() -> Bool {
        guard let field = editor() else { return false }
        let current = text(field, "AXValue") ?? ""
        return current.isEmpty && !formText(win).contains("Changed. Save the archive to write the comment.")
    }
    func edited() -> Bool {
        if let edited = text(win, "AXEdited") { return ["true", "1"].contains(edited) }
        return text(win, "AXTitle")?.hasSuffix(" – Edited") == true || formText(win).contains("Edited")
    }
    func unchanged() throws {
        try require(try Data(contentsOf: source) == original, "The ZIP changed before Command-S")
    }
    let note = "Alpine field notes, September 2026."
    let final = "Café – sunrise"
    try step("G17 type a draft and undo in the field") {
        try key(0, [.maskAlternate, .maskCommand], name: "Option-Command-A")
        _ = try awaitState("Deselect All did not reveal the comment editor") {
            selectedArchiveLabels().isEmpty && editor() != nil && !edited() ? true : nil
        }
        try click("Comment")
        try paste(note, name: "archive comment")
        _ = try awaitState("The document did not mark the draft as edited") {
            value() == note && edited() && focusIsTextField() && formText(win).contains("35 of 65,535 bytes") ? true : nil
        }
        try unchanged()
        capture("G17")
        try key(6, .maskCommand, name: "Command-Z (undo text)")
        _ = try awaitState("Undo left the comment draft or changed focus") {
            focusIsTextField() && empty() && !edited() ? true : nil
        }
        try unchanged()
        return ["draft": note, "text_undo": true]
    }
    try step("G17 stage the comment and cancel the next draft") {
        try paste(note, name: "archive comment")
        _ = try awaitState("No edited text") { value() == note && edited() ? true : nil }
        try click("Save")
        _ = try awaitState("Save did not stage one comment") {
            value() == note && edited() && formText(win).contains("Changed. Save the archive to write the comment.") ? true : nil
        }
        capture("G17-staged")
        try unchanged()
        try click("Comment")
        try key(0, .maskCommand, name: "Command-A (replace comment)")
        try paste("Discard this", name: "draft")
        _ = try awaitState("The new draft is missing") { value() == "Discard this" ? true : nil }
        try click("Cancel")
        _ = try awaitState("Cancel did not restore the staged comment") {
            value() == note && edited() && formText(win).contains("Changed. Save the archive to write the comment.") ? true : nil
        }
        try unchanged()
        try key(6, .maskCommand, name: "Command-Z (undo staged comment)")
        _ = try awaitState("A single Undo did not clear the staged comment") { empty() && !edited() ? true : nil }
        try unchanged()
        return ["staged": note, "cancel": true, "undone": 1]
    }
    try step("G17 check the ZIP limit in bytes and cancel the long draft") {
        try click("Comment")
        func verify(_ bytes: Int, _ count: String, enabled: Bool) throws {
            _ = try awaitState("Unexpected comment count or Save state for \(bytes) bytes") { () -> Bool? in
                guard focusIsTextField(), value()?.utf8.count == bytes && edited(),
                      formText(win).contains(count + " of 65,535 bytes") else { return nil }
                func button(_ title: String, _ enabled: Bool) -> Bool {
                    let controls = descendants(win).filter {
                        guard text($0, "AXRole") == "AXButton", label($0) == title, let box = bounds($0)
                        else { return false }
                        return area.contains(box) && box.midX > area.midX && box.midY > area.midY
                    }
                    guard controls.count == 1, let state = text(controls[0], "AXEnabled") else { return false }
                    return (enabled ? ["true", "1"] : ["false", "0"]).contains(state)
                }
                return button("Save", enabled) && button("Cancel", true) ? true : nil
            }
        }
        try paste("Å", name: "one character, two bytes")
        try verify(2, "2", enabled: true)
        try paste(String(repeating: "a", count: 65533), name: "extend to 65535 UTF-8 bytes")
        try verify(65535, "65,535", enabled: true)
        capture("G17-at-limit")
        try type("a", name: "one additional byte")
        try verify(65536, "65,536", enabled: false)
        capture("G17-limit")
        try click("Cancel")
        _ = try awaitState("The long draft survived Cancel") { empty() && !edited() ? true : nil }
        try unchanged()
        return ["bytes": [2, 65535, 65536], "limit": 65535, "save_enabled": [true, true, false], "canceled": true]
    }
    try step("G17 save an unstaged UTF-8 draft and verify every ZIP member") {
        try click("Comment")
        try paste(final, name: "UTF-8 comment")
        _ = try awaitState("The UTF-8 draft is missing") { value() == final && edited() && formText(win).contains("17 of 65,535 bytes") ? true : nil }
        capture("G17-draft")
        try unchanged()
        try key(Key.s, .maskCommand, name: "Command-S (save draft)")
        _ = try awaitState("The draft was not committed") {
            value() == final && !edited() && (try? Data(contentsOf: source)) != original ? true : nil
        }
        let count = try python("""
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1]) as before, zipfile.ZipFile(sys.argv[2]) as after:
            expected = bytes.fromhex(sys.argv[3])
            assert before.comment == b'' and after.comment == expected, (
                len(before.comment), len(after.comment), after.comment[:24].hex(), len(expected))
            assert before.namelist() == after.namelist() and len(set(after.namelist())) == 89
            for name in before.namelist():
                assert before.read(name) == after.read(name)
            print(len(after.namelist()))
        """, [copy.path, source.path, final.utf8.map { String(format: "%02x", $0) }.joined()])
        try require(count == "89", "Incorrect saved ZIP")
        return ["comment": final, "bytes": final.utf8.count, "members": 89]
    }
    report["backup_unchanged"] = try Data(contentsOf: copy) == original
}

// G22. Exercise an encrypted enclosing entry, not a password on a child file.
func checkWorkspaceInside() throws {
    let name = "Field notes.zip", sent = "README.txt"
    let outer = fixtures.appendingPathComponent("Projects/Delivery.zip")
    let child = fixtures.appendingPathComponent(name)
    let fixturePassword = "pine"
    _ = try python("""
    import pathlib, subprocess, sys, zipfile
    outer, child = map(pathlib.Path, sys.argv[1:3])
    assert not outer.exists()
    subprocess.run(['/usr/bin/zip', '-q', '-j', '-P', sys.argv[3], str(outer), str(child)], check=True)
    with zipfile.ZipFile(outer) as parent:
        assert parent.namelist() == [child.name] and parent.getinfo(child.name).flag_bits & 1
        assert parent.read(child.name, pwd=sys.argv[3].encode()) == child.read_bytes()
    """, [outer.path, child.path, fixturePassword])
    let original = try Data(contentsOf: outer)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and pointer input with AppKit menu checks"
    report["fixture"] = outer.lastPathComponent
    report["appearance"] = "light"
    try start(outer, showing: [name])
    try sizeWorkflowDocument()
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("Missing parent document") }
    func inside() -> Bool {
        active(win) && sheets().isEmpty && shown(sent) && shown("Documents") && !shown(name)
    }
    func inParent() -> Bool {
        active(win) && sheets().isEmpty && selectedArchiveLabels() == [name] && !shown(sent)
    }
    let link = "Back to Delivery.zip"
    func overview() throws -> CGRect {
        try key(0, [.maskAlternate, .maskCommand], name: "Option-Command-A")
        return try awaitState("The overview did not explain the read-only child and offer the parent") {
            guard inside(), selectedArchiveLabels().isEmpty,
                  formText(win).contains("Read-only archive"),
                  formText(win).contains("This copy came from an encrypted entry. You can preview and extract its files."),
                  let node = descendants(win).first(where: { label($0) == link }),
                  let rect = bounds(node), area.contains(rect), rect.midX > area.midX else { return nil as CGRect? }
            return rect
        }
    }
    try step("G22 open an encrypted entry and inspect the read-only copy") {
        if !isSelected(name) { try key(Key.down, name: "Down") }
        _ = try awaitState("The parent did not select the ZIP") { inParent() ? true : nil }
        try key(Key.down, .maskCommand, name: "Command-Down")
        _ = try awaitState("Expected a secure password prompt without keychain opt-in") {
            guard let question = sheet(withButton: ["OK"]), buttons(question).contains("Cancel"),
                  let field = focused(), text(field, "AXSubrole") == "AXSecureTextField",
                  let remember = descendants(question).first(where: {
                      text($0, "AXRole") == "AXCheckBox" && label($0) == "Remember this password in my keychain"
                  }), text(remember, "AXValue") == "0" else { return nil as Bool? }
            return true
        }
        try type(fixturePassword, name: "fixture password")
        try key(Key.returnKey, name: "Return (unlock)")
        _ = try awaitState("The encrypted entry did not open") { inside() ? true : nil }
        for _ in 0..<8 where !isSelected(sent) { try key(Key.down, name: "Down") }
        _ = try awaitState("The child did not select README") { isSelected(sent) ? true : nil }
        try verifyMenuStates("View", ["Preview Selected": true])
        try verifyMenuStates("Archive", ["Test Archive": true, "Extract All…": true, "Extract Selected…": true,
                               "Export Listing": true, "Add Files…": false, "New Folder": false])
        try verifyMenuStates("Edit", ["Rename…": false, "Delete Selected": false])
        try verifyMenuStates("File", ["Save": false, "Save As…": false, "Direct Mode": false])
        _ = try overview()
        capture("G22")
        return ["entry":name, "read_only":true, "opt_in":false, "commands":12]
    }
    try step("G22 restore the exact member from the root, reopen and use the Inspector link") {
        try key(33, .maskCommand, name: "Command-[")
        _ = try awaitState("Back lost the selected entry") { inParent() ? true : nil }
        capture("G22-back")
        try key(30, .maskCommand, name: "Command-]")
        _ = try awaitState("Forward did not reopen the child") { inside() ? true : nil }
        let rect = try overview()
        keyLog.append("Click " + link)
        try clickArchive(CGPoint(x: rect.midX, y: rect.midY))
        _ = try awaitState("The Inspector link lost the selected entry") { inParent() ? true : nil }
        try require(try Data(contentsOf: outer) == original, "The encrypted ZIP changed")
        return ["back":name, "forward":sent, "link":link, "parent_unchanged":true]
    }
    report["untouched"] = true
}

// G23 and H19. Send the actual press, drag and release through the
// window. The displayed rows must agree with the pending edit and Undo.
func checkWorkspaceMovement() throws {
    let source = fixtures.appendingPathComponent("Projects/Movement.zip")
    let first = "Alpine lake.png", second = "Blue hour.png", notes = "Notes.txt"
    let folder = "Illustrations", photos = "Photos"
    _ = try python("""
    import sys, zipfile
    with zipfile.ZipFile(sys.argv[1]) as archive, zipfile.ZipFile(sys.argv[2], 'x') as out:
        for name in ['Alpine lake.png','Blue hour.png','First light.png']:
            path = 'Illustrations/' + name
            out.writestr(path, archive.read(path))
        out.writestr('Journal.txt', b'Journal')
        out.writestr('Notes.txt', b'Field notes')
        out.writestr('Photos/Alpine lake.png', archive.read('Illustrations/First light.png'))
    """, [fixtures.appendingPathComponent("Field notes.zip").path, source.path])
    let original = try Data(contentsOf: source)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and pointer input with AppKit accessibility checks"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    try start(source, showing: [folder, notes, photos])
    try sizeWorkflowDocument()
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("No document") }
    func drag(_ name: String, to destination: String, copy: Bool = false, hold: Bool = false) throws {
        func point(_ name: String) throws -> CGPoint {
            guard active(win), sheets().isEmpty, let list = contentsList().flatMap(bounds),
                  let row = archiveRows().first(where: { label($0) == name }), let rect = bounds(row) else {
                throw Failure("Missing drag row \(name)")
            }
            let point = CGPoint(x: rect.minX + 64, y: rect.midY)
            try require(rect.contains(point) && list.contains(point) && area.contains(point), "Offscreen drag")
            return point
        }
        let start = try point(name), end = try point(destination)
        func mouse(_ type: CGEventType, _ at: CGPoint) throws -> CGEvent {
            guard let event = CGEvent(mouseEventSource: eventSource, mouseType: type,
                                      mouseCursorPosition: at, mouseButton: .left) else {
                throw Failure("Missing mouse event for row drag")
            }
            event.setIntegerValueField(.mouseEventClickState, value: 1)
            if copy && type == .leftMouseUp { event.flags = .maskAlternate }
            return event
        }
        keyLog.append("Drag \(name) to \(destination)" + (copy ? ", Option at release" : ""))
        let release = try mouse(.leftMouseUp, end)
        try mouse(.mouseMoved, start).post(tap: .cghidEventTap)
        pause(0.12)
        try mouse(.leftMouseDown, start).post(tap: .cghidEventTap)
        defer { release.post(tap: .cghidEventTap) }
        pause(0.12)
        for i in 1...12 {
            let at = CGPoint(x: start.x, y: start.y + (end.y - start.y) * CGFloat(i) / 12)
            try mouse(.leftMouseDragged, at).post(tap: .cghidEventTap)
            pause(0.02)
        }
        if hold {
            _ = try awaitState("Illustrations did not open under the held pointer", interval: 0.1) {
                shown(first) && shown(second) ? true : nil
            }
            capture("G23")
        }
    }
    func captureResult(_ id: String) throws {
        let blank = CGPoint(x: area.midX, y: area.maxY - 72)
        guard let event = CGEvent(mouseEventSource: eventSource, mouseType: .mouseMoved,
                                  mouseCursorPosition: blank, mouseButton: .left) else {
            throw Failure("Could not move away from the destination")
        }
        event.post(tap: .cghidEventTap)
        pause(0.35)
        capture(id)
    }
    let base = [folder, first, second, "First light.png", "Journal.txt", notes, photos]
    let moved = [folder, first, second, "First light.png", notes + ", Moved from the top level", "Journal.txt", photos]
    func intact() throws { try require(try Data(contentsOf: source) == original, "Movement.zip changed") }
    func undo() throws {
        try key(6, .maskCommand, name: "Command-Z")
        _ = try awaitState("Undo did not put Notes back at the root") { rowOrder() == base ? true : nil }
        try intact()
    }
    try step("G23 spring open Illustrations, move Notes and undo once") {
        try require(!shown(first), "Expected a collapsed folder")
        try drag(notes, to: folder, hold: true)
        _ = try awaitState("The drop did not move Notes into Illustrations") {
            rowOrder() == moved ? true : nil
        }
        try intact()
        try captureResult("G23-moved")
        try undo()
        return ["moved":notes, "folder":folder, "undone":1]
    }
    try step("G23 copy at release and then use Cut and Paste") {
        try drag(notes, to: folder, copy: true)
        let copy = notes + ", Copy of " + notes + ", written when you save"
        var copied = base
        copied.insert(copy, at: 4)
        _ = try awaitState("Option at release did not copy Notes") { rowOrder() == copied ? true : nil }
        try captureResult("G23-copy")
        try undo()
        try clickArchiveRow(notes)
        _ = try awaitState("Notes was not selected") { selectedArchiveLabels() == [notes] ? true : nil }
        try key(7, .maskCommand, name: "Command-X")
        try clickArchiveRow(folder)
        _ = try awaitState("Illustrations was not selected") { selectedArchiveLabels() == [folder] ? true : nil }
        try key(Key.v, .maskCommand, name: "Command-V")
        _ = try awaitState("Paste did not move Notes") { rowOrder() == moved ? true : nil }
        try intact()
        try undo()
        return ["option_copy":true, "cut_paste":true, "undone":2]
    }
    try step("H19 refuse the entire conflicting move and keep both selected") {
        let selection = [first, second]
        try clickArchiveRow(first)
        _ = try awaitState("Alpine lake was not selected") { selectedArchiveLabels() == [first] ? true : nil }
        try key(Key.down, .maskShift, name: "Shift-Down")
        _ = try awaitState("Both images were not selected") { selectedArchiveLabels() == selection ? true : nil }
        try drag(second, to: photos)
        let panel = try awaitState("A conflicting move did not present an alert") { sheet(withButton: ["OK"]) }
        let message = formText(panel).joined(separator:" ")
        try require(message.contains("Photos/Alpine lake.png") && message.contains("Nothing was moved.")
                    && buttons(panel) == ["OK"], "The move conflict did not name the existing member")
        capture("H19")
        try key(Key.returnKey, name: "Return (OK)")
        _ = try awaitState("The conflict changed the selection or the folder") {
            active(win) && sheets().isEmpty && selectedArchiveLabels() == selection && rowOrder() == base ? true : nil
        }
        try captureResult("H19-return")
        try intact()
        return ["selected":selection, "occupied":"Photos/Alpine lake.png", "parent_unchanged":true]
    }
    report["untouched"] = true
}

// Sample the left dashed edges away from Finder's moving file icons.
// This replay uses the default blue accent and a 1092 by 666 point window.
func dropHighlights(_ file: URL, caption: CGPoint) throws -> [Int] {
    guard let source = CGImageSourceCreateWithURL(file as CFURL, nil),
          let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
          image.width == 1092, image.height == 666,
          let space = CGColorSpace(name: CGColorSpace.sRGB) else {
        throw Failure("Expected a complete 1× Finder drop frame")
    }
    let width = image.width, height = image.height
    var rgba = [UInt8](repeating: 0, count: width * height * 4)
    try rgba.withUnsafeMutableBytes { raw in
        guard let context = CGContext(data: raw.baseAddress, width: width, height: height,
                                      bitsPerComponent: 8, bytesPerRow: width * 4, space: space,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { throw Failure("Could not read the drop highlights") }
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
    }
    func blue(edge: Int, offsets: ClosedRange<Int>) -> Int {
        var count = 0
        for y in offsets where (0..<height).contains(y + Int(caption.y)) {
            for dx in -2...2 {
                let x = Int(caption.x) + edge + dx
                guard (0..<width).contains(x) else { continue }
                let i = ((y + Int(caption.y)) * width + x) * 4
                if Int(rgba[i + 2]) - Int(rgba[i]) > 60 && Int(rgba[i + 2]) - Int(rgba[i + 1]) > 25 { count += 1 }
            }
        }
        return count
    }
    return [blue(edge: -164, offsets: 17...59), blue(edge: -66, offsets: -272...(-180))]
}

func checkDropHighlights(_ output: URL, caption: CGPoint) throws -> [[Int]] {
    let counts = try ["A02-ready", "A02-held", "A02-away", "A02"].map {
        try dropHighlights(output.appendingPathComponent($0 + ".png"), caption: caption)
    }
    guard counts[0] == [0, 0],
          counts[1][0] > 10, counts[1][1] == 0,
          counts[2][0] == 0, counts[2][1] > 25,
          counts[3][0] > 10, counts[3][1] == 0
    else { throw Failure("Expected only the current drop target to be highlighted, got \(counts)") }
    return counts
}

// A02, A03 and A07 require two nonoverlapping windows. Only the
// disposable guest has the fixture directory and the wide display.
func checkWorkspaceFinderDrop(batch: Bool) throws {
    try require(
        disposableWorkspaceReplay() && display.size == CGSize(width: 1920, height: 1080)
            && NSScreen.main?.backingScaleFactor == 1, "Use a disposable Mac at 1920×1080 at 1×"
    )
    let source = try startFieldNotes(
        range: false,
        settingsOverride:
            #"{"appearance":"light","presets":[{"id":"0123456789abcdef0123456789abcdef","name":"Make ZIP","value":{"version":1,"kind":"create","format":"zip"}},{"id":"0123456789abcdef0123456789abcdeb","name":"Unpack","value":{"version":1,"kind":"extract"}}],"drop_bar_presets":{"0123456789abcdef0123456789abcdef":true,"0123456789abcdef0123456789abcdeb":true}}"#
    )
    report["input"] = "Finder selection and Quartz pointer drag"
    let before = try Data(contentsOf: source)
    try sizeWorkflowDocument()
    guard let win = archiveWindow(), let frame = bounds(win) else { throw Failure("No document") }
    var origin = CGPoint(x: 24, y: 105)
    guard let pos = AXValueCreate(.cgPoint, &origin),
        AXUIElementSetAttributeValue(win, "AXPosition" as CFString, pos) == .success
    else { throw Failure("AppKit could not move the document beside Finder") }
    let area = try awaitState("The document did not move") { () -> CGRect? in
        guard let box = bounds(win), box.minX < 50, box.size == frame.size else { return nil }
        return box
    }
    let folder = fixtures.appendingPathComponent("Proofs", isDirectory: true)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)

    let names = batch ? ["Alpine.zip", "Forest.zip", "Postcards.zip"] : ["Postcards.7z"]
    let files = names.map { folder.appendingPathComponent($0) }
    if batch {
        _ = try python(
            """
            import sys, zipfile
            for i, path in enumerate(sys.argv[1:]):
                with zipfile.ZipFile(path, "x") as f:
                    f.writestr("Card%d.txt" % i, "A printed postcard %d." % i)
            """, files.map(\.path))
    } else {
        try FileManager.default.copyItem(at: fixtures.appendingPathComponent(names[0]), to: files[0])
    }
    let inputs = try files.map { try Data(contentsOf: $0) }
    func intact() throws {
        let found = try FileManager.default.contentsOfDirectory(atPath: folder.path).filter { $0 != ".DS_Store" }
        try require(
            found.sorted() == names && (try files.map { try Data(contentsOf: $0) }) == inputs
                && (try Data(contentsOf: source)) == before, "Archives or directory changed")
    }
    func hit(_ point: CGPoint, owner: pid_t) -> Bool {
        var node: AXUIElement?
        var observed: pid_t = 0
        return AXUIElementCopyElementAtPosition(
            AXUIElementCreateSystemWide(),
            Float(point.x), Float(point.y), &node) == .success
            && node.map { AXUIElementGetPid($0, &observed) == .success && observed == owner } == true
    }

    func dragFromFinder(_ chosen: [URL], to goal: CGPoint) throws {
        let file = chosen[0]
        NSWorkspace.shared.activateFileViewerSelecting(chosen)
        let sourceFolder = file.deletingLastPathComponent().lastPathComponent
        let front = try awaitState("Finder did not focus the synthetic folder") {
            () -> (NSRunningApplication, AXUIElement)? in
            guard let finder = NSWorkspace.shared.frontmostApplication, finder.bundleIdentifier == "com.apple.finder",
                let window = element(AXUIElementCreateApplication(finder.processIdentifier), "AXFocusedWindow"),
                label(window) == sourceFolder
            else { return nil }
            return (finder, window)
        }

        let (finder, finderWindow) = front
        try post(18, .maskCommand, toArcForge: false)
        pause(0.5)
        var size = CGSize(width: 472, height: 408)
        var origin = CGPoint(x: display.maxX - size.width - 12, y: display.minY + 126)
        guard let sizeValue = AXValueCreate(.cgSize, &size), let position = AXValueCreate(.cgPoint, &origin) else {
            throw Failure("Could not encode the Finder source frame")
        }
        try require(
            AXUIElementSetAttributeValue(finderWindow, "AXSize" as CFString, sizeValue) == .success
                && AXUIElementSetAttributeValue(finderWindow, "AXPosition" as CFString, position) == .success,
            "Finder did not accept the source frame")

        let source: CGPoint = try awaitState("The selected Finder item had no visible drag grip") {
            guard NSWorkspace.shared.frontmostApplication?.processIdentifier == finder.processIdentifier,
                let finderFrame = bounds(finderWindow)
            else { return nil }
            let names = [file.lastPathComponent, file.deletingPathExtension().lastPathComponent]
            let target = file.resolvingSymlinksInPath()
            for item in descendants(finderWindow, limit: 900) {
                let url = (attribute(item, "AXURL") as? URL)?.resolvingSymlinksInPath()
                let labels = ["AXTitle", "AXDescription", "AXValue"].compactMap { text(item, $0) }
                let matches = labels.contains { title in names.contains { title == $0 || title.hasPrefix($0 + ", ") } }
                guard url == target || matches, let frame = bounds(item),
                    frame.width < finderFrame.width / 2, frame.height < finderFrame.height / 2
                else { continue }
                let point = CGPoint(x: frame.midX, y: frame.minY + frame.height / 3)
                if finderFrame.contains(point) && hit(point, owner: finder.processIdentifier) { return point }
            }
            return nil
        }

        _ = try awaitState("Finder did not select the expected archives") {
            finderBatchSelection(folder, outputs: chosen)
        }
        guard let finderBox = bounds(finderWindow), !finderBox.intersects(area), area.contains(goal),
            hit(goal, owner: application.processIdentifier), hit(source, owner: finder.processIdentifier)
        else { throw Failure("Unexpected window overlap") }
        let pointer = CGEventSource(stateID: .hidSystemState)
        func mouse(_ kind: CGEventType, at point: CGPoint) throws {
            guard
                let event = CGEvent(
                    mouseEventSource: pointer, mouseType: kind,
                    mouseCursorPosition: point, mouseButton: .left)
            else {
                throw Failure("Could not construct a Finder drag pointer event")
            }
            event.post(tap: .cghidEventTap)
            pause(0.08)
        }
        try mouse(.mouseMoved, at: source)
        try mouse(.leftMouseDown, at: source)
        var heldAt = source
        var released = false
        defer { if !released { try? mouse(.leftMouseUp, at: heldAt) } }
        func move(to end: CGPoint, steps: Int) throws {
            let start = heldAt
            for index in 1...steps {
                let fraction = CGFloat(index) / CGFloat(steps)
                heldAt = CGPoint(x: start.x + (end.x - start.x) * fraction, y: start.y + (end.y - start.y) * fraction)
                try mouse(.leftMouseDragged, at: heldAt)
            }
            pause(0.5)
        }
        try move(to: goal, steps: 18)
        if batch {
            capture("A02-held", frame: area)
            let away = CGPoint(x: goal.x + 112, y: goal.y - 282)
            guard area.contains(away), hit(away, owner: application.processIdentifier)
            else { throw Failure("Expected the regular drop area") }
            try move(to: away, steps: 8)
            capture("A02-away", frame: area)
            try move(to: goal, steps: 8)
            capture("A02", frame: area)
        }
        try mouse(.leftMouseUp, at: goal)
        released = true
        _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    }
    if batch {
        try checkTestTile()
    } else {
        try checkDroppedMember()
    }
    let expected = batch
        ? ["A02-ready", "A02-held", "A02-away", "A02", "A03-result", "A03"]
        : ["A07", "A07-review", "A07-staged", "A07-guard", "A07-canceled", "A07-opened"]
    try require(frames == expected, "Missing a Finder drop capture")
    report["untouched"] = true

    func checkTestTile() throws {
        try step("A02 select the Test tile from Finder") {
            try key(Key.w, .maskCommand, name: "Command-W")
            _ = try awaitState("No empty window") {
                active(win) && windowTitle() == "Untitled" && buttons(win).contains("Open Archive…") ? true : nil
            }
            pause(0.3)
            capture("A02-ready", frame: area)
            let candidate = descendants(win).first { label($0) == "Or drop on" }
            report["caption"] = candidate.flatMap(bounds).map { [$0.midX - area.minX, $0.maxY - area.minY] } ?? []
            guard let tile = candidate.flatMap(bounds) else { throw Failure("No drop caption") }
            // With two presets, Test sits one tile and gap left of the centered caption.
            let point = CGPoint(x: tile.midX - 112, y: tile.maxY + 38)
            try dragFromFinder(files, to: point)
            let caption = CGPoint(x: tile.midX - area.minX, y: tile.maxY - area.minY)
            let counts = try checkDropHighlights(output, caption: caption)
            return ["inputs": names, "highlight_pixels": counts]
        }
        try step("A03 inspect the batch result and Activity") {
            let alert = try awaitState("Missing combined Test report") { sheet(withButton: ["OK"]) }
            capture("A03-result", frame: area)
            let message = formText(alert).joined(separator: " ")
            try require(
                sheets().count == 1 && buttons(alert).filter { $0 == "OK" }.count == 1, "Expected one result and one OK")
            try require(
                message.contains("All 3 archives are intact.") && names.allSatisfy { message.contains($0) },
                "Incomplete report")
            try key(Key.returnKey, name: "OK")
            _ = try awaitState("The result did not close") { active(win) && sheets().isEmpty ? true : nil }
            try key(Key.zero, [.maskCommand, .maskAlternate], name: "Option-Command-0")
            let log = try awaitState("No Activity") {
                children(appElement, "AXWindows").first { text($0, "AXIdentifier") == "ArcForgeActivity" }
            }
            pause(0.3)
            let history = preferences.appendingPathComponent("activity.jsonl")
            let observations = try awaitState("Expected one completed test per archive path") { () -> [String]? in
                guard let lines = try? String(contentsOf: history, encoding: .utf8).split(separator: "\n"),
                    lines.count == names.count
                else { return nil }
                let paths = lines.compactMap { line -> String? in
                    guard let row = try? JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any],
                        row["kind"] as? String == "test", row["outcome"] as? String == "completed",
                        let path = row["source"] as? [String: String], let value = path["value"]
                    else { return nil }
                    return files.first(where: { $0.path.utf8.map { String(format: "%02x", $0) }.joined() == value })?
                        .lastPathComponent
                }
                return paths.sorted() == names ? paths.sorted() : nil
            }
            let board = NSPasteboard.general
            board.clearContents()
            try pressFormButton("Copy All", on: log)
            _ = try awaitState("Copy All omitted the batch") { () -> Bool? in
                guard let value = board.string(forType: .string), observations.allSatisfy({ value.contains($0) }) else {
                    return nil
                }
                return true
            }
            capture("A03", frame: bounds(log))
            try intact()
            return ["names": observations, "copied": true, "one_report": true]
        }
    }

    func checkDroppedMember() throws {
        let archive = files[0]
        let name = archive.lastPathComponent
        try clickArchiveRow("README.txt")
        _ = try awaitState("Missing the README selection") { selectedArchiveLabels() == ["README.txt"] ? true : nil }
        let initial = rowOrder()
        func choose() throws -> AXUIElement {
            let target = try awaitState("No contents area") { contentsList().flatMap(bounds) }
            try dragFromFinder(files, to: CGPoint(x: target.midX, y: target.maxY - 42))
            let alert = try awaitState("No choice for the dropped archive") { sheet(withButton: ["Open Archive"]) }
            let message = formText(alert).joined(separator: " ")
            try require(
                Set(buttons(alert)).isSuperset(of: ["Open Archive", "Add to Archive", "Cancel"])
                    && message.contains(name) && message.contains(source.lastPathComponent), "Wrong archive or choices")
            try intact()
            return alert
        }
        try step("A07 cancel a Finder archive drop") {
            let alert = try choose()
            capture("A07", frame: area)
            try pressFormButton("Cancel", on: alert)
            _ = try awaitState("A canceled drop changed the original selection") {
                active(win) && sheets().isEmpty && rowOrder() == initial && selectedArchiveLabels() == ["README.txt"]
                    ? true : nil
            }
            try intact()
            return ["member": "README.txt", "canceled": true]
        }
        let added = name + ", Added from disk, written when you save"
        try step("A07 stage the dropped archive as one file") {
            try pressFormButton("Add to Archive", on: choose())
            let review = try awaitState("No review for the whole archive") { sheet(withButton: ["Stage Changes"]) }
            let message = formText(review).joined(separator: " ")
            try require(
                message.contains(name) && message.contains("1 added, 0 replaced, 0 kept, 0 removed, 0 skipped")
                    && !message.contains("Postcard.txt"), "Expected one file")
            capture("A07-review", frame: area)
            try pressFormButton("Stage Changes", on: review)
            _ = try awaitState("Missing the archive itself in the listing") {
                sheets().isEmpty && rowOrder().count == initial.count + 1 && Set(rowOrder()) == Set(initial + [added])
                    ? true : nil
            }
            capture("A07-staged", frame: area)
            try intact()
            return ["added": name, "one_member": true]
        }
        try step("A07 cancel the switch while an edit is pending") {
            try pressFormButton("Open Archive", on: choose())
            let question = try awaitState("No pending edit question") { sheet(withButton: ["Save"]) }
            try require(
                Set(buttons(question)).isSuperset(of: ["Save", "Don't Save", "Cancel"]), "Missing a save action")
            capture("A07-guard", frame: area)
            try pressFormButton("Cancel", on: question)
            _ = try awaitState("Cancel lost the edit") {
                active(win) && sheets().isEmpty && windowTitle() == source.lastPathComponent + " – Edited"
                    && rowOrder().contains(added) && selectedArchiveLabels() == ["README.txt"] ? true : nil
            }
            _ = try awaitState("The resolved drop instruction is still on screen after canceling Open") {
                let values = formText(win)
                return values.contains("README.txt")
                    && !values.contains(where: {
                        $0.contains("Choose how to handle the dropped archive.")
                    }) ? true : nil
            }
            capture("A07-canceled", frame: area)
            try key(6, .maskCommand, name: "Command-Z")
            _ = try awaitState("Undo did not remove the addition") { rowOrder() == initial ? true : nil }
            try intact()
            return ["preserved": name, "undo": 1]
        }
        try step("A07 open the dropped archive after Undo") {
            try pressFormButton("Open Archive", on: choose())
            _ = try awaitState("No replacement archive") {
                active(win) && windowTitle() == name && rowOrder() == ["Postcard.txt"] ? true : nil
            }
            capture("A07-opened", frame: area)
            try intact()
            return ["archive": name, "member": "Postcard.txt"]
        }
    }
}

// A04, A05, A15 and A18. Use Finder's selection and Copy command. The fixtures
// have distinct basenames and stay in two private folders throughout.
func checkWorkspaceCollection() throws {
    let source = try startFieldNotes(range: false)
    let bytes = try Data(contentsOf: source)
    try sizeWorkflowDocument()
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("No document") }
    let root = fixtures.appendingPathComponent("Collection", isDirectory: true)
    let paths = ["Prints/Before.txt", "Prints/Guide.txt", "Plans/Itinerary.txt", "Plans/Sketch.txt"]
    let files = paths.map { root.appendingPathComponent($0) }
    for (i, file) in files.enumerated() {
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(paths[i].utf8).write(to: file, options: .withoutOverwriting)
    }
    let names = files.map(\.lastPathComponent)
    func copy(_ index: Int) throws {
        let target = files[index]
        let folder = target.deletingLastPathComponent()
        NSWorkspace.shared.activateFileViewerSelecting([target])
        _ = try awaitState("Finder did not select \(names[index])") {
            finderBatchSelection(folder, outputs: [target])
        }
        let board = NSPasteboard.general, previous = board.changeCount
        keyLog.append("Finder Command-C (\(names[index]))")
        try require(NSWorkspace.shared.frontmostApplication?.bundleIdentifier == "com.apple.finder", "Finder lost focus")
        try post(8, .maskCommand, toArcForge: false)
        _ = try awaitState("Finder did not copy the selected file") {
            guard board.changeCount != previous, let path = board.string(forType: .fileURL),
                  let url = URL(string: path), url.isFileURL,
                  url.resolvingSymlinksInPath().path == target.resolvingSymlinksInPath().path else { return nil as Bool? }
            return true
        }
        _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
        _ = try awaitState("The empty window did not regain focus") { active(win) ? true : nil }
    }
    func collected(_ expected: [String]) -> Bool {
        guard active(win), sheets().isEmpty, buttons(win).contains("Stop Collecting") else { return false }
        let values = formText(win)
        let count = expected.isEmpty ? "Nothing collected yet" :
            expected.count == 1 ? "1 item" : "\(expected.count) items"
        return values.contains(count) && Set(values).intersection(names) == Set(expected)
    }
    func begin() throws {
        try operation("File")
        _ = try moveHighlight(to: "Collect Copied Files", key: Key.down, name: "Down") {
            menuItems(of: menuBarItem("File"))
        }
        try key(Key.returnKey, name: "Return (Collect Copied Files)")
        _ = try awaitState("Expected an empty collection") { collected([]) ? true : nil }
        pause(1.25)
        try require(collected([]), "A file copied before Collect Mode was added")
    }
    func stop() throws {
        try pressFormButton("Stop Collecting", on: win) {
            active(win) && buttons(win).contains("Open Archive…") && !buttons(win).contains("Stop Collecting")
        }
    }
    try step("A05 Escape returns from Open to the same selection") {
        try clickArchiveRow("README.txt")
        _ = try awaitState("Missing selection") { selectedArchiveLabels() == ["README.txt"] ? true : nil }
        try key(Key.o, .maskCommand, name: "Command-O")
        _ = try awaitState("Missing native Open panel") { sheet(withButton: ["Open"]) }
        try key(Key.escape, name: "Escape (Open)")
        _ = try awaitState("Cancel lost the original document or selection") {
            active(win) && sheets().isEmpty && selectedArchiveLabels() == ["README.txt"] ? true : nil
        }
        capture("A05-return")
        return ["selection":selectedArchiveLabels(), "same_window":true]
    }
    let sample = root.appendingPathComponent("Sample.dat")
    let unknown = Data([0, 1, 2, 3, 0xfe, 0x80, 0x90])
    try unknown.write(to: sample, options: .withoutOverwriting)
    func pathDialog(_ target: URL) throws {
        guard let item = menuItems(of: menuBarItem("File")).first(where: {
            text($0, "AXTitle") == "Open by Path…"
        }) else { throw Failure("Expected Open by Path") }
        keyLog.append("AXPress (Open by Path)")
        try require(AXUIElementPerformAction(item, "AXPress" as CFString) == .success, "Could not open by path")
        _ = try awaitState("The path field has no focus") {
            sheet(withButton: ["Open"]) != nil && foreground() && focusIsTextField() ? true : nil
        }
        try key(0, .maskCommand, name: "Command-A (path)")
        try paste(target.path, name: target.lastPathComponent)
        _ = try awaitState("The path field changed the literal name") {
            focused().flatMap { text($0, "AXValue") } == target.path ? true : nil
        }
    }
    func original() throws {
        _ = try awaitState("The original selection or document changed") {
            active(win) && sheets().isEmpty && selectedArchiveLabels() == ["README.txt"]
                && windowTitle() == source.lastPathComponent ? true : nil
        }
        try require(try Data(contentsOf: source) == bytes, "The original ZIP changed")
    }
    try step("A15 dismiss an unrecognized file in the same window") {
        try pathDialog(sample)
        try key(Key.returnKey, name: "Return (Open)")
        let question = try awaitState("No explanation for Sample.dat") { sheet(withButton: ["Show in Finder"]) }
        let words = formText(question).joined(separator:" ")
        try require(words.contains("Sample.dat") && words.contains("ArcForge found no archive format it knows in this file.")
                    && !buttons(question).contains("Scan for Entries"), "The unknown format was misidentified")
        capture("A15")
        try key(Key.escape, name: "Escape (unknown format)")
        try original()
        try require(try Data(contentsOf: sample) == unknown, "Sample.dat changed")
        return ["unrecognized":sample.lastPathComponent, "selection":selectedArchiveLabels()]
    }
    try step("A18 cancel a literal path and then open that precise archive") {
        let quoted = root.appendingPathComponent("Field  \"plan\".zip")
        let other = fixtures.appendingPathComponent("Delivery.zip")
        let expected = try Data(contentsOf: other)
        try expected.write(to: quoted, options: .withoutOverwriting)
        try pathDialog(quoted)
        capture("A18")
        try key(Key.escape, name: "Escape (Open by Path)")
        try original()
        try pathDialog(quoted)
        try key(Key.returnKey, name: "Return (Open)")
        _ = try awaitState("The exact path did not open") {
            active(win) && sheets().isEmpty && windowTitle() == quoted.lastPathComponent
                && shown("Field notes.zip") && !shown("README.txt") ? true : nil
        }
        try require(try Data(contentsOf: quoted) == expected, "The ZIP at the literal path changed")
        capture("A18-opened")
        return ["name":quoted.lastPathComponent, "member":"Field notes.zip", "cancel_preserved_selection":true]
    }
    try step("A04 Copy files in Finder while Collect Mode is active") {
        try key(Key.w, .maskCommand, name: "Command-W")
        _ = try awaitState("Expected an empty document") {
            active(win) && windowTitle() == "Untitled" && buttons(win).contains("Open Archive…") ? true : nil
        }
        try copy(0)
        try begin()
        for i in 1...3 {
            try copy(i)
            _ = try awaitState("Missing collected file \(names[i])") { collected(Array(names[1...i])) ? true : nil }
        }
        capture("A04")
        return ["ignored":names[0], "copied":Array(names.dropFirst())]
    }
    try step("A04 Delete one row, cancel creation and stop collecting") {
        guard let row = descendants(win).first(where: { label($0) == names[3] }),
              let box = bounds(row), area.contains(box) else { throw Failure("Missing the row to remove") }
        try clickArchive(CGPoint(x: box.midX, y: box.midY))
        try key(Key.backspace, name: "Delete")
        let kept = Array(names[1...2])
        _ = try awaitState("Delete did not remove only Sketch.txt") { collected(kept) ? true : nil }
        try pressFormButton("Create Archive…", on: win)
        let total = "2 files, 35 B"
        let form = try awaitState("The new archive draft did not finish reading the two expected files") {
            (sheets() + children(appElement, "AXWindows")).first {
                let names = buttons($0)
                return names.contains("More Options") && names.contains(total)
            }
        }
        try pressFormButton(total, on: form) {
            Set(formText(form)).intersection(names) == Set(kept)
        }
        capture("A04-create")
        try key(Key.escape, name: "Escape (New Archive)")
        _ = try awaitState("Cancel lost the remaining collection") { collected(kept) ? true : nil }
        capture("A04-return")
        try stop()
        try begin()
        try stop()
        for (i, file) in files.enumerated() {
            try require(try Data(contentsOf: file) == Data(paths[i].utf8), "A source file changed")
        }
        try require(try Data(contentsOf: source) == bytes, "The original archive changed")
        return ["retained":kept, "restarted_empty":true, "sources_unchanged":files.count]
    }
    report["untouched"] = true
}

// H09–H13. Exercise the Archive commands on a private fixture.
// Only synthetic text goes into the two secure fields.
func checkWorkspacePolicies() throws {
    let source = fixtures.appendingPathComponent("Projects/Private.zip")
    let member = "Brief.txt"
    _ = try python("""
    import pathlib, subprocess, sys, zipfile
    target = pathlib.Path(sys.argv[1])
    assert not target.exists()
    items = ["Brief.txt", "Notes.txt", "Outline.txt"]
    for name in items:
        with (target.parent / name).open("xb") as item:
            item.write(name.encode())
    subprocess.run(["/usr/bin/zip", "-q", "-P", "pine", target.name, *items], cwd=target.parent, check=True)
    with zipfile.ZipFile(target) as archive:
        assert archive.namelist() == items and all(item.flag_bits & 1 for item in archive.infolist())
        assert all(archive.read(name,pwd=b"pine")==name.encode() for name in items)
    """, [source.path])
    let original = try Data(contentsOf: source)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
    let settings = preferences.appendingPathComponent("settings.json")
    try Data(#"{"appearance":"light"}"#.utf8).write(to: settings)
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["fixture"] = source.lastPathComponent
    report["appearance"] = "light"
    try start(source, showing: [member])
    try sizeWorkflowDocument()
    guard let win = archiveWindow() else { throw Failure("No document") }
    func choose(_ command: String) throws {
        try operation("Archive")
        let item = try awaitState("Missing Archive command \(command)") {
            menuItems(of: menuBarItem("Archive")).first {
                text($0, "AXTitle") == command && ["true","1"].contains(text($0,"AXEnabled") ?? "")
            }
        }
        keyLog.append("AXPress (\(command))")
        _ = AXUIElementPerformAction(item, "AXPress" as CFString)
    }
    func preference(_ key: String) -> String? {
        guard let data = try? Data(contentsOf: settings), let json = try? JSONSerialization.jsonObject(with: data) as? [String:Any]
        else { return nil }
        return json[key] as? String
    }
    func returned(edited: Bool = false) throws {
        _ = try awaitState("Unexpected document or pending changes") {
            guard active(win), sheets().isEmpty, shown(member) else { return nil as Bool? }
            let changed = text(win, "AXEdited").map { ["true","1"].contains($0) }
                ?? (text(win,"AXTitle")?.hasSuffix(" – Edited") == true || formText(win).contains("Edited"))
            return changed == edited ? true : nil
        }
        try require(try Data(contentsOf: source) == original, "The protected ZIP changed before Save")
    }
    try step("H09 set Standard and cancel the next limit change") {
        try choose("ZIP Write Limits…")
        let prompt = try awaitState("Missing ZIP Write Limits") { sheet(withButton: ["Use Standard"]) }
        try require(formText(prompt).contains { $0.contains("Active · No Limits") }, "Missing active limit")
        try pressFormButton("Use Standard", on: prompt) { sheets().isEmpty && preference("zip_write_profile") == "standard" }
        try choose("ZIP Write Limits…")
        let next = try awaitState("Missing ZIP Write Limits after a change") { sheet(withButton: ["Remove Limits"]) }
        try require(formText(next).contains { $0.contains("Active · Standard") }, "Wrong active profile")
        capture("H09")
        try key(Key.escape, name:"Escape (ZIP Write Limits)")
        try returned()
        try require(preference("zip_write_profile") == "standard", "Cancel changed write limits")
        return ["initial":"No Limits","retained":"Standard"]
    }
    try step("H10 inspect the four choices and change metadata to Ask") {
        try choose("macOS Metadata in Archives…")
        let prompt = try awaitState("Missing AppleDouble options") { sheet(withButton:["Apply to Files"]) }
        let choices = ["Apply to Files", "Keep as ._ Files", "Leave Out", "Ask"]
        try require(choices.allSatisfy(buttons(prompt).contains) &&
                    formText(prompt).contains { $0.contains("Active · Apply to Files") }, "Wrong Mac defaults")
        capture("H10")
        try pressFormButton("Ask", on: prompt) { sheets().isEmpty && preference("apple_double") == "ask" }
        try choose("macOS Metadata in Archives…")
        let next = try awaitState("Missing metadata after a change") { sheet(withButton: ["Ask"]) }
        try require(formText(next).contains { $0.contains("Active · Ask") }, "Wrong active metadata")
        try key(Key.escape, name:"Escape (Metadata)")
        try returned()
        try require(preference("apple_double") == "ask", "Cancel changed the metadata choice")
        return ["choices":choices,"initial":choices[0],"retained":"Ask"]
    }
    let change = "Change Password…", remove = "Remove Password…"
    func prompt() throws -> AXUIElement {
        try choose("Set Password…")
        let panel = try awaitState("Missing Change and Remove Password choices") { sheet(withButton:[change]) }
        try require(Set(buttons(panel)) == Set([change,remove,"Cancel"]) &&
                    formText(panel).contains { $0.contains("Private.zip") }, "Wrong actions for an encrypted ZIP")
        return panel
    }
    func removal() throws -> AXUIElement {
        let panel = try prompt()
        try pressFormButton(remove, on: panel) { sheet(withButton:["Stage Removal"]) != nil }
        let review = try awaitState("Missing removal review") { sheet(withButton:["Stage Removal"]) }
        let words = formText(review).joined(separator:" ")
        try require(words.contains("Private.zip") && words.contains("anyone with this archive") && words.contains("before saving")
                    && Set(buttons(review)) == Set(["Stage Removal","Cancel"]), "Missing removal consequences")
        return review
    }
    try step("H11 review the choice and cancel") {
        _ = try prompt()
        capture("H11")
        try key(Key.escape, name:"Escape (Set Password)")
        try returned()
        return ["actions":[change,remove],"unchanged":true]
    }
    try step("H13 Return cancels removal and explicit consent is undoable") {
        _ = try removal()
        capture("H13")
        try key(Key.returnKey, name:"Return (Cancel)")
        try returned()
        let panel = try removal()
        try pressFormButton("Stage Removal", on: panel) { sheets().isEmpty }
        try returned(edited:true)
        capture("H13-staged")
        try key(6,.maskCommand,name:"Command-Z")
        try returned()
        return ["return_canceled":true,"staged":true,"undone":true]
    }
    try step("H12 require matching fields to stage a change") {
        let panel = try prompt()
        let action = "Stage Change"
        try pressFormButton(change, on: panel) { sheet(withButton:[action]) != nil }
        let form = try awaitState("Missing password change") { sheet(withButton:[action]) }
        func canSubmit(_ expected: Bool) -> Bool {
            guard let item = descendants(form).first(where: { text($0,"AXRole") == "AXButton" && label($0) == action }),
                  let state = text(item,"AXEnabled") else { return false }
            return ["true","1"].contains(state) == expected
        }
        let fields = descendants(form).filter { text($0,"AXSubrole") == "AXSecureTextField" }
        try require(fields.count == 2 && !formText(form).contains("Remember this password in my keychain") &&
                    canSubmit(false) && focused().map { CFEqual($0,fields[0]) } == true, "No focused secure fields")
        try type("winter",name:"new fixture text")
        try key(Key.tab,name:"Tab (Verify)")
        _ = try awaitState("No focus on Verify") { focused().map { CFEqual($0,fields[1]) } == true ? true : nil }
        try type("winte",name:"incomplete confirmation")
        _ = try awaitState("The mismatch must disable staging") {
            canSubmit(false) && formText(form).contains("The passwords do not match.") ? true : nil
        }
        capture("H12-mismatch")
        try type("r",name:"finish confirmation")
        _ = try awaitState("The match did not enable staging") {
            canSubmit(true) && formText(form).contains("The passwords match.") ? true : nil
        }
        capture("H12")
        try key(Key.returnKey,name:"Return (Stage Change)")
        try returned(edited:true)
        try key(6,.maskCommand,name:"Command-Z")
        try returned()
        return ["secure_fields":fields.count, "mismatch_blocked":true, "matched":true, "undone":true]
    }
    try step("H13 and H12 cancel both actions in Direct Mode") {
        try operation("File")
        let mode = try awaitState("Missing File > Direct Mode") {
            menuItems(of: menuBarItem("File")).first {
                text($0, "AXTitle") == "Direct Mode" && ["true","1"].contains(text($0,"AXEnabled") ?? "")
            }
        }
        keyLog.append("AXPress (Direct Mode)")
        _ = AXUIElementPerformAction(mode, "AXPress" as CFString)
        let enable = try awaitState("No Direct Mode question") { sheet(withButton:["Turn On"]) }
        try pressFormButton("Turn On", on: enable) { sheets().isEmpty }
        try returned()
        let panel = try prompt()
        try require(formText(panel).contains { $0.contains("Direct Mode") }, "Missing Direct Mode warning")
        try pressFormButton(remove, on: panel) { sheet(withButton:["Remove Password"]) != nil }
        let review = try awaitState("Missing immediate removal") { sheet(withButton:["Remove Password"]) }
        let words = formText(review).joined(separator:" ")
        try require(words.contains("Private.zip") && words.contains("anyone with this archive") &&
                    words.contains("Direct Mode") && words.contains("cannot undo") &&
                    Set(buttons(review)) == Set(["Remove Password","Cancel"]), "Missing Direct Mode consequences")
        capture("H13-direct")
        try key(Key.returnKey, name:"Return (Cancel Direct Mode removal)")
        try returned()
        let another = try prompt()
        try pressFormButton(change, on: another) { sheet(withButton:["Save Change"]) != nil }
        let form = try awaitState("Missing immediate change") { sheet(withButton:["Save Change"]) }
        try require(formText(form).contains { $0.contains("Direct Mode saves this change immediately") &&
                    $0.contains("cannot undo") }, "Missing immediate save warning")
        capture("H12-direct")
        try key(Key.escape, name:"Escape (Save Change)")
        try returned()
        return ["direct":true, "return_canceled":true, "escape_canceled":true, "unchanged":true]
    }
    report["untouched"] = true
}

// H16, H17 and H26. The harness mounts a private second volume for this
// run. Only the copy in the fresh Originals folder is ever renamed.
func checkWorkspaceRelocation() throws {
    let files = FileManager.default
    let root = fixtures.deletingLastPathComponent()
    let originals = root.appendingPathComponent("Originals", isDirectory: true)
    let projects = root.appendingPathComponent("Travel SSD/Projects", isDirectory: true)
    try files.createDirectory(at: originals, withIntermediateDirectories: false)
    try files.createDirectory(at: projects, withIntermediateDirectories: false)
    _ = try python("""
    import os, sys
    assert os.stat(sys.argv[1]).st_dev != os.stat(sys.argv[2]).st_dev
    """, [originals.path, projects.path])
    let source = try startFieldNotes(range: false, project: originals)
    let original = try Data(contentsOf: source)
    let name = "Travel notes.zip"
    let renamed = originals.appendingPathComponent(name)
    let target = projects.appendingPathComponent(name)
    try sizeWorkflowDocument()
    func choose(_ command: String) throws {
        try operation("File")
        let item = try awaitState("Missing File command \(command)") {
            menuItems(of: menuBarItem("File")).first {
                text($0, "AXTitle") == command && ["true","1"].contains(text($0,"AXEnabled") ?? "")
            }
        }
        keyLog.append("AXPress (\(command))")
        _ = AXUIElementPerformAction(item, "AXPress" as CFString)
    }
    func checkRecent(_ url: URL) throws {
        let expected = [url.path, url.resolvingSymlinksInPath().path].map {
            $0.utf8.map { String(format: "%02x", $0) }.joined()
        }
        _ = try awaitState("The new archive did not replace its previous recent path") {
            guard let data = try? Data(contentsOf: preferences.appendingPathComponent("settings.json")),
                  let settings = (try? JSONSerialization.jsonObject(with: data)) as? [String:Any],
                  let recent = settings["recent_archives"] as? [[String:String]], recent.count == 1,
                  recent[0]["encoding"] == "unix-bytes-hex", let path = recent[0]["value"],
                  expected.contains(path.lowercased()) else { return nil as Bool? }
            return true
        }
    }
    try step("H17 cancel renaming the archive, then apply a new name") {
        try checkRecent(source)
        for cancel in [true, false] {
            try choose("Rename…")
            _ = try awaitState("No Rename panel with the current name") {
                sheet(withButton:["Save"]) != nil && focusIsTextField() && textFromFocus()?.hasPrefix("Field notes") == true ? true : nil
            }
            if cancel {
                capture("H17")
                try key(Key.escape, name:"Escape (Rename)")
                _ = try awaitState("Cancel changed the selection") { sheets().isEmpty && isSelected("Alpine lake.png") ? true : nil }
                try checkRecent(source)
                try require(try Data(contentsOf: source) == original && !files.fileExists(atPath: renamed.path), "Rename wrote on cancel")
            } else {
                try key(0,.maskCommand,name:"Command-A (archive name)")
                try paste(name, name:"Travel notes.zip")
                _ = try awaitState("The new file name was not accepted") { textFromFocus() == name ? true : nil }
                try key(Key.returnKey, name:"Return (Save)")
                _ = try awaitState("Rename did not open the renamed ZIP") {
                    sheets().isEmpty && shown("README.txt") && !files.fileExists(atPath: source.path)
                        && files.fileExists(atPath: renamed.path) ? true : nil
                }
                try checkRecent(renamed)
                try require(try Data(contentsOf: renamed) == original, "Rename changed the archive")
                capture("H17-renamed")
            }
        }
        return ["canceled":true, "renamed":name, "recent":true, "bytes":true]
    }
    defer { try? files.setAttributes([.posixPermissions: 0o755], ofItemAtPath: originals.path) }
    try step("H16 choose a second volume in Move To") {
        try choose("Move To…")
        _ = try awaitState("Missing Move To panel") { sheet(withButton:["Choose","Open"]) }
        pause(0.4)
        _ = try goTo(projects.path, name:"Projects", then:"open Projects")
        let picker = try awaitState("Move To did not reach Projects") {
            guard let panel = sheet(withButton:["Choose","Open"]), descendants(panel).contains(where: {
                text($0,"AXRole") == "AXPopUpButton" && [label($0), text($0,"AXValue")].contains("Projects")
            }) else { return nil as AXUIElement? }
            return panel
        }
        // Leave the user-specific sidebar out of the evidence.
        guard let frame = bounds(picker), frame.width > 440 else { throw Failure("No folder panel bounds") }
        capture("H16", frame: CGRect(x:frame.minX + 170, y:frame.minY,
                                     width:frame.width - 170, height:frame.height))
        try require(!files.fileExists(atPath:target.path), "Move To published while choosing")
        _ = try python("""
        import os,sys
        os.chmod(sys.argv[1],0o555)
        assert not os.access(sys.argv[1],os.W_OK)
        """, [originals.path])
        try pressFormButton(buttons(picker).contains("Choose") ? "Choose" : "Open", on:picker) {
            sheet(withButton:["Choose","Open"]) == nil
        }
        return ["volumes":2,"destination":"Projects","review_untouched":true]
    }
    try step("H26 a verified copy opens while Finder reveals the retained original") {
        let panel = try awaitState("No retained original warning") { sheet(withButton:["Show in Finder"]) }
        // The panel can return /private/tmp while the document uses /tmp.
        // Match each path to its own heading, even when both names are equal.
        let detail = formText(panel).first { $0.contains("verified") && $0.contains("Original location") } ?? ""
        let lines = detail.components(separatedBy:"\n")
        func identifies(_ heading:String, _ url:URL) -> Bool {
            guard let i = lines.firstIndex(of:heading), i+1 < lines.count,
                  lines[i+1].hasPrefix("/") else { return false }
            return URL(fileURLWithPath:lines[i+1]).resolvingSymlinksInPath().path == url.resolvingSymlinksInPath().path
        }
        try require(identifies("Original location",renamed) && identifies("New location",target)
                    && Set(buttons(panel)) == Set(["OK","Show in Finder"]), "The result must identify both locations")
        try checkRecent(target)
        try require(try Data(contentsOf: target) == original && Data(contentsOf: renamed) == original, "The files differ")
        capture("H26")
        try pressFormButton("Show in Finder", on: panel) { sheets().isEmpty }
        let selected = try awaitState("Finder did not reveal the original") {
            finderBatchSelection(originals, outputs: [renamed])
        }
        capture("H26-finder",frame:selected.0)
        try require(try Data(contentsOf: target) == original && Data(contentsOf: renamed) == original, "Show in Finder removed a copy")
        return ["same_bytes":true,"original":selected.1,"verified":true,"recent":"Projects"]
    }
    try require(try Data(contentsOf: fixtures.appendingPathComponent("Field notes.zip")) == original, "The template changed")
    report["untouched"] = true
}

// H23. Read the metadata of a MacBinary data fork without changing
// documents. Use the independent Mac fixtures for both fork digests.
func checkWorkspaceForks() throws {
    let source = fixtures.appendingPathComponent("macbinary3.bin")
    let original = try Data(contentsOf: source)
    let name = "Resume 1.txt", companion = "._" + name
    let files = FileManager.default
    let root = fixtures.deletingLastPathComponent()
    try files.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light","apple_double":"ask"}"#.utf8)
        .write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    try start(source, showing: [name])
    try sizeWorkflowDocument()
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("No MacBinary window") }
    try step("H23 select the data fork and reveal its metadata") {
        try clickArchiveRow(name)
        _ = try awaitState("Missing Overview") { selectedPage(appKitControls()) == "Overview" ? true : nil }
        _ = try awaitState("No metadata for the selected data fork") {
            let words = formText(win)
            return isSelected(name) && words.contains("macOS Metadata") &&
                words.contains("Stored in the archive in " + companion) ? true : nil
        }
        let point = CGPoint(x:area.maxX - 115, y:area.midY)
        guard active(win), area.contains(point), sheets().isEmpty,
              let move = CGEvent(mouseEventSource: eventSource, mouseType:.mouseMoved,
                                 mouseCursorPosition:point, mouseButton:.left) else { throw Failure("Missing Inspector") }
        move.post(tap:.cghidEventTap)
        pause(0.25)
        capture("H23-item")
        for _ in 0..<7 {
            guard active(win), sheets().isEmpty,
                  let wheel = CGEvent(scrollWheelEvent2Source:eventSource, units:.pixel, wheelCount:1,
                                      wheel1:-190,wheel2:0,wheel3:0) else { throw Failure("Cannot scroll") }
            wheel.location = point
            wheel.post(tap:.cghidEventTap)
            pause(0.4)
        }
        let words = formText(win)
        let expected = ["Resource Fork","“TEXT”","“ttxt”"]
        report["fork_text"] = words.filter { $0.contains("347") || $0.contains("TEXT") || $0.contains("ttxt") || $0.lowercased().contains("fork") }
        try require(expected.allSatisfy(words.contains) && words.contains { $0.contains("347") }
                    && isSelected(name) && archiveWindow().map { CFEqual($0,win) } == true, "Missing Mac metadata")
        capture("H23")
        return ["member":name, "companion":companion, "resource_bytes":347,"same_document":true]
    }
    for keep in [false,true] {
        let choice = keep ? "Keep as ._ Files" : "Apply to Files"
        let parent = root.appendingPathComponent(keep ? "Keep/Projects" : "Apply/Projects",isDirectory:true)
        try files.createDirectory(at:parent, withIntermediateDirectories:true)
        try step("H23 extract with " + choice) {
            try key(Key.r,.maskCommand,name:"Command-R")
            let form = try openProjectsPlan(in:parent)
            try pressFormButton("Extract", on:form)
            let prompt = try awaitState("The metadata question is missing") { sheet(withButton:[choice]) }
            try require(try files.contentsOfDirectory(atPath:parent.path).isEmpty,"Question wrote output")
            try pressFormButton(choice,on:prompt)
            let done = try awaitState("No extraction result") { sheet(withButton:["Done"]) }
            _ = try python("""
            import hashlib, subprocess, sys
            from pathlib import Path
            out, manifest = map(Path, sys.argv[1:3])
            expected = {row[1]:row[3] for line in manifest.read_text().splitlines() if (row:=line.split()) and row[0]=="fork"}
            sidecar = next(row[3] for line in manifest.read_text().splitlines() if (row:=line.split()) and
                           row[0]=="entry" and row[1]=="macbinary3.bin" and row[4]=="._Resume")
            paths = [p for p in out.rglob("*") if p.is_file()]
            assert all(not p.is_symlink() for p in paths)
            payload = next(p for p in paths if p.name == "Resume 1.txt")
            digest = lambda b: hashlib.sha256(b).hexdigest()
            assert digest(payload.read_bytes())==expected["data"]
            if sys.argv[3]=="keep":
                assert len(paths)==2 and digest((payload.parent / "._Resume 1.txt").read_bytes())==sidecar
                assert b"com.apple.ResourceFork" not in subprocess.check_output(["/usr/bin/xattr", str(payload)]).splitlines()
            else:
                def attribute(key):
                    return bytes.fromhex(subprocess.check_output(["/usr/bin/xattr","-px",key,str(payload)]).decode())
                assert len(paths)==1 and digest(attribute("com.apple.ResourceFork"))==expected["resource"]
                assert attribute("com.apple.FinderInfo")[:8]==b"TEXTttxt"
            """, [parent.path,fixtures.appendingPathComponent("mac-manifest.txt").path,keep ? "keep":"apply"])
            capture(keep ? "H23-keep" : "H23-apply")
            try pressFormButton("Done",on:done) { sheets().isEmpty && archiveHasKeyboard() }
            return ["choice":choice,"data_verified":true,"metadata_verified":true]
        }
    }
    try require(try Data(contentsOf:source) == original,"The MacBinary input changed")
    report["untouched"] = true
}

// H20. Both sets have the same basenames. Only folder commands may
// include the directory prefix in the archive paths.
func checkWorkspaceUpdates() throws {
    let source = fixtures.appendingPathComponent("Proofs.zip")
    let disk = fixtures.appendingPathComponent("Prints", isDirectory:true)
    let fresh = "Latest.txt", extra = "Extra.txt"
    let files = FileManager.default
    try files.createDirectory(at:preferences, withIntermediateDirectories:false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to:preferences.appendingPathComponent("settings.json"))
    _ = try python("""
    import os, sys, pathlib, zipfile
    with zipfile.ZipFile(sys.argv[1],"x") as archive:
        for path in ["Latest.txt","Prints/Latest.txt"]:
            archive.writestr(zipfile.ZipInfo(path, (2001,3,7,9,0,0)), b"older")
    parent = pathlib.Path(sys.argv[2])
    parent.mkdir()
    for name in ["Latest.txt","Extra.txt"]:
        path = parent / name
        path.write_bytes(name.encode())
        os.utime(path, (1700000000,1700000000))
    """, [source.path,disk.path])
    report["input"] = "Quartz keyboard and AppKit accessibility actions"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    let original = try Data(contentsOf:source)
    try start(source, showing:[fresh,"Prints"])
    try sizeWorkflowDocument()
    try clickArchiveRow(fresh)
    let rows = rowOrder()
    func intact() throws {
        try require(try Data(contentsOf:source) == original,"Review changed Proofs.zip")
        for name in [fresh,extra] {
            try require(try Data(contentsOf:disk.appendingPathComponent(name)) == Data(name.utf8),"An input changed")
        }
    }
    let commands = ["Update Files…","Update Folder…","Freshen Files…","Freshen Folder…","Synchronize Folder…"]
    func panel(_ titles: Set<String>) -> AXUIElement? {
        let dialogs = children(appElement,"AXWindows").filter { text($0,"AXSubrole") == "AXDialog" }
        return (sheets()+dialogs).first { !Set(buttons($0)).isDisjoint(with:titles) }
    }
    for (index,command) in commands.prefix(4).enumerated() {
        let folder = index % 2 == 1, freshen = index >= 2
        try step("H20 " + command) {
            try operation("Archive")
            func items() -> [AXUIElement] { menuItems(of:menuBarItem("Archive")) }
            let title = "Update from Disk"
            _ = try moveHighlight(to:title,key:Key.down,name:"Down",items)
            try key(Key.right,name:"Right (Update from Disk)")
            func modes() -> [AXUIElement] { menuItems(of:items().first { text($0,"AXTitle") == title }) }
            _ = try awaitState("The Update submenu did not open") { highlighted(modes()) }
            let enabled = modes().filter { ["true","1"].contains(text($0,"AXEnabled") ?? "") }
                .compactMap { text($0,"AXTitle") }.filter { !$0.isEmpty }
            try require(enabled == commands,"Wrong commands in the Update submenu")
            _ = try moveHighlight(to:command,key:Key.down,name:"Down",modes)
            if index == 0 {
                let boxes = (items()+modes()).compactMap(bounds).filter { !$0.isEmpty }
                let rect = boxes.reduce(CGRect.null) { $0.union($1) }
                try require(!rect.isNull && display.contains(rect),"No bounds for both menus")
                capture("H20",frame:rect.insetBy(dx:-4,dy:-6))
            }
            try key(Key.returnKey,name:"Return (\(command))")
            _ = try awaitState("Missing an input panel") { panel(["Open","Choose","Add"]) }
            pause(0.5)
            let input = folder ? disk : disk.appendingPathComponent(fresh)
            _ = try goTo(input.path, name:input.lastPathComponent,then:"select input")
            let picker = try awaitState("No picker after Go to Folder") { panel(["Open","Choose","Add"]) }
            if !folder { try key(0,.maskCommand,name:"Command-A (two files)") }
            guard let action = buttons(picker).first(where: { ["Open","Choose","Add"].contains($0) })
            else { throw Failure("No confirmation in the input panel") }
            try pressFormButton(action,on:picker) { panel(["Stage Changes"]) != nil }
            let review = try awaitState("Missing the review") { panel(["Stage Changes"]) }
            let detail = formText(review).joined(separator:"\n")
            let prefix = folder ? "Prints/" : ""
            let summary = freshen ? "0 added, 1 replaced" : "1 added, 1 replaced"
            let skipped = freshen ? "1 skipped" : "0 skipped"
            let planned = freshen ? "Skip" : "Add"
            try require(detail.contains(summary) && detail.contains(skipped)
                        && detail.contains("Replace · " + prefix + fresh)
                        && detail.contains(planned + " · " + prefix + extra)
                        && (folder || !detail.contains("Prints/")), "Wrong stage plan")
            try intact()
            capture(["H20-update","H20-update-folder","H20-freshen","H20-freshen-folder"][index])
            try pressFormButton("Cancel",on:review)
            _ = try awaitState("Cancel changed the rows or selection") {
                sheets().isEmpty && archiveHasKeyboard() && rowOrder()==rows && isSelected(fresh) ? true : nil
            }
            try intact()
            return ["command":command,"prefix":prefix,"new":freshen ? "skip":"add","replaced":1,"canceled":true]
        }
    }
    report["untouched"] = true
}

// H18. Only restore the test copy from the disposable guest's Projects
// directory. Never empty the Trash or act on a different selection.
func checkWorkspaceTrash(_ source: URL, _ before: Data, _ win: AXUIElement, _ area: CGRect,
                         row: (String) -> AXUIElement?, choose: (String, String, String?) throws -> Void) throws {
    let name = source.lastPathComponent
    let files = FileManager.default
    let trash = files.homeDirectoryForCurrentUser.appendingPathComponent(".Trash", isDirectory:true)
    let item = trash.appendingPathComponent(name)
    func recent(_ present: Bool) -> Bool {
        guard let data = try? Data(contentsOf:preferences.appendingPathComponent("settings.json")),
              let settings = (try? JSONSerialization.jsonObject(with:data)) as? [String:Any],
              settings["appearance"] as? String == "light" else { return false }
        if !present { return settings["recent_archives"] == nil && settings["recent_archive_bookmarks"] == nil }
        guard let list = settings["recent_archives"] as? [[String:String]] else { return false }
        let paths = [source.path,source.resolvingSymlinksInPath().path].map {
            $0.utf8.map { String(format:"%02x",$0) }.joined()
        }
        return list.count == 1 && list[0]["encoding"] == "unix-bytes-hex"
            && paths.contains(list[0]["value"]?.lowercased() ?? "")
    }
    try step("H18 move the open archive to the system Trash") {
        try choose("Expand Folder", "Projects", nil)
        _ = try awaitState("No open ZIP in Projects and Open Recent") { row(name) != nil && recent(true) ? true : nil }
        let prior = try files.contentsOfDirectory(atPath:trash.path)
        try require(!prior.contains(name),"The test name was already in the Trash")
        try choose("Move to Trash", name, "H18-menu")
        _ = try awaitState("The document did not close") {
            !shown("README.txt") && buttons(win).contains("Open Archive…") ? true : nil
        }
        _ = try awaitState("The archive remained in Recent") { recent(false) ? true : nil }
        _ = try awaitState("The trashed archive remained under Projects") {
            row("Projects") != nil && row(name) == nil ? true : nil
        }
        try require(!files.fileExists(atPath:source.path),"The archive was not moved")
        try require(try Data(contentsOf:item) == before,"Wrong bytes in the Trash")
        capture("H18-closed",frame:area)
        return ["archive":name,"removed_from_recent":true,"removed_from_files":true,"closed":true,"same_bytes":true]
    }
    try step("H18 use Finder's Put Back on just this ZIP") {
        NSWorkspace.shared.activateFileViewerSelecting([item])
        let finder = try awaitState("Finder did not open") { () -> AXUIElement? in
            guard let front = NSWorkspace.shared.frontmostApplication,
                  front.bundleIdentifier == "com.apple.finder" else { return nil }
            return AXUIElementCreateApplication(front.processIdentifier)
        }
        let target = try awaitState("Wrong Trash selection") { () -> CGRect? in
            guard let window = children(finder,"AXWindows").first(where:{ ["Trash",".Trash"].contains(label($0) ?? "") }),
                  let frame = bounds(window) else { return nil }
            for list in descendants(window,limit:1500) {
                let rows = children(list,"AXSelectedRows")
                let selection = rows.isEmpty ? children(list,"AXSelectedChildren") : rows
                guard selection.count == 1, let selected = selection.first else { continue }
                let nodes = descendants(selected,limit:80)
                let urls = Set(nodes.compactMap { attribute($0,"AXURL") as? URL })
                let labels = Set(nodes.flatMap { node in
                    ["AXTitle","AXDescription","AXValue"].compactMap { attribute(node,$0) as? String }
                })
                let result = observedBatchFiles([FinderItem(urls:urls,labels:labels)],in:trash,contents:(try? files.contentsOfDirectory(atPath:trash.path)) ?? [])
                guard result == [name], let rect = bounds(selected), frame.contains(rect) else { continue }
                return rect
            }
            return nil
        }
        let point = CGPoint(x:target.minX + min(65,target.width/2),y:target.midY)
        try clickArchive(point,flags:.maskControl)
        let menu = try awaitState("No Finder menu with Put Back") { contextMenu(at:point, in:finder) }
        guard let back = children(menu).first(where: {
            text($0,"AXTitle") == "Put Back" && ["1","true"].contains(text($0,"AXEnabled") ?? "")
        }), let menuFrame = bounds(menu) else { throw Failure("Put Back unavailable") }
        capture("H18",frame:menuFrame)
        try require(try Data(contentsOf:item) == before && !files.fileExists(atPath:source.path),"Archive changed")
        _ = AXUIElementPerformAction(back,"AXPress" as CFString)
        _ = try awaitState("Put Back did not restore the ZIP at the original location") {
            (try? Data(contentsOf:source)) == before && !files.fileExists(atPath:item.path) ? true : nil
        }
        try require(recent(false),"Put Back independently reopened the archive")
        return ["command":"Put Back","same_path":true,"same_bytes":true]
    }
    try step("H18 reopen the restored archive") {
        try start(source, showing:["README.txt"])
        try sizeWorkflowDocument()
        _ = try awaitState("The restored file did not return to Recent") { recent(true) ? true : nil }
        capture("H18-restored")
        return ["recent":name,"member":"README.txt"]
    }
    try require(try Data(contentsOf:source) == before && Data(contentsOf:fixtures.appendingPathComponent(name)) == before,
                "The archive or template changed")
    report["untouched"] = true
}

// I02. Exercise the app's own image helper and its cancellation path.
func checkWorkspacePreparing() throws {
    let source = fixtures.appendingPathComponent("Postcards.zip")
    _ = try python("""
    import sys, zipfile
    with zipfile.ZipFile(sys.argv[1],'x',compression=zipfile.ZIP_DEFLATED) as z:
        z.writestr('Cover.txt',b'Mountain views')
        for n in range(96000):
            z.writestr(f'Cards/{n//500:03d}/{n:05d}.txt',b'Blue hour')
    """,[source.path])
    let original = try Data(contentsOf:source)
    let manager = FileManager.default
    let volumes = """
    import subprocess
    for line in subprocess.check_output(['/sbin/mount'],text=True).splitlines():
        if '/arcforge-volumes-' in line: print('mounted')
    """
    try require(try python(volumes,[]).isEmpty,"An archive is already mounted")
    try manager.createDirectory(at:preferences,withIntermediateDirectories:false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to:preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard and accessibility actions in ArcForge"
    report["appearance"] = "light"
    report["fixture"] = source.lastPathComponent
    try start(source, showing:["Cover.txt"])
    try sizeWorkflowDocument()
    try step("I02 stop preparing the volume and keep browsing the original") {
        try operation("File")
        _ = try moveHighlight(to:"Open as Folder in Finder",key:Key.down,name:"Down",maximum:60) {
            menuItems(of:menuBarItem("File"))
        }
        try key(Key.returnKey,name:"Return (Open as Folder in Finder)")
        func availability(_ name:String) -> Bool? {
            guard let item = menuItems(of:menuBarItem("File")).first(where: { text($0,"AXTitle") == name }),
                  let state = text(item,"AXEnabled"), ["1","true","0","false"].contains(state) else { return nil }
            return ["1","true"].contains(state)
        }
        _ = try awaitState("Cancel Operation never became available", timeout:10) {
            availability("Cancel Operation") == true && availability("Open as Folder in Finder") == false ? true : nil
        }
        capture("I02")
        try key(47,.maskCommand,name:"Command-Period")
        _ = try awaitState("Cancel Operation did not end preparation",timeout:40) {
            guard let window = archiveWindow() else { return nil as Bool? }
            let labels = formText(window)
            return !labels.contains(where: { $0.contains("Opening archive as a folder") }) && !labels.contains("Stop") && foreground() ? true : nil
        }
        pause(0.5)
        try clickArchiveRow("Cover.txt")
        _ = try awaitState("The document did not accept a new selection") {
            selectedArchiveLabels() == ["Cover.txt"] && foreground() ? true : nil
        }
        try operation("File")
        try require(availability("Open as Folder in Finder") == true &&
                    availability("Cancel Operation") == false,"Preparation is still pending")
        try key(Key.escape,name:"Escape")
        try require(try python(volumes,[]).isEmpty,"A canceled volume appeared in Finder")
        try require(try Data(contentsOf:source) == original,"Cancellation changed the archive")
        return ["cancel_available":true,"stopped":true,"selected":"Cover.txt","mounted":false]
    }
    report["untouched"] = true
}

// J04–J10, J15, J16, J19 and J20. Use a disposable settings file, never system defaults.
func checkWorkspacePreferences() throws {
    let offline = fixtures.appendingPathComponent("Offline",isDirectory:true)
    let offlinePath = offline.path.utf8.map { String(format:"%02x",$0) }.joined()
    let source = try startFieldNotes(range:false,settingsOverride:
        #"{"appearance":"light","favorite_places":[{"label":"Offline","path":{"encoding":"unix-bytes-hex","value":"\#(offlinePath)"}}],"presets":[{"id":"0123456789abcdef0123456789abcdef","name":"Weekly","value":{"version":1,"kind":"create","format":"7z","threads":2}},{"id":"0123456789abcdef0123456789abcdeb","name":"Review copies","value":{"version":1,"kind":"extract"}}],"default_presets":{"create":"0123456789abcdef0123456789abcdef"}}"#)
    let before = try Data(contentsOf:source)
    try sizeWorkflowDocument()
    let (window,pages) = try openSettings()
    func editor() -> AXUIElement? {
        children(appElement,"AXWindows").first { text($0,"AXIdentifier") == "ArcForgePreset" }
    }
    func control(_ root:AXUIElement, _ id:String) -> AXUIElement? {
        descendants(root,limit:1600).first { text($0,"AXIdentifier") == id }
    }
    func page(_ title:String) throws {
        guard let index = settingsPages(pages).titles.firstIndex(of:title) else { throw Failure("No \(title) page") }
        try showSettingsPage(index,in:pages)
        _ = try awaitState("Not on \(title)") { text(window,"AXTitle") == title ? true : nil }
    }
    func preference(_ key:String) -> Any? {
        guard let data = try? Data(contentsOf:preferences.appendingPathComponent("settings.json")),
              let settings = try? JSONSerialization.jsonObject(with:data) as? [String:Any] else { return nil }
        return settings[key]
    }
    func savedPattern() throws -> String {
        let data = try Data(contentsOf:preferences.appendingPathComponent("settings.json"))
        guard let settings = try JSONSerialization.jsonObject(with:data) as? [String:Any],
              let list = settings["presets"] as? [[String:Any]], list.count == 2,
              list[0]["name"] as? String == "Weekly", let value = list[0]["value"] as? [String:Any],
              value["threads"] as? Int == 2 else { throw Failure("The saved preset changed unexpectedly") }
        return value["name_pattern"] as? String ?? ""
    }
    for (scene,title) in [("J04","Extracting"),("J05","Creating and Saving"),("J06","Opening Files"),
                          ("J07","Formats"),("J08","Places"),("J09","Filters"),("J10","Presets")] {
        try step("\(scene) inspect \(title)") {
            try page(title)
            let rows = descendants(window,limit:1500).compactMap { text($0,"AXIdentifier") }.filter { $0.hasPrefix("row.") }
            let required = [
                "J04":["Leave out the download mark","Apply to Files"],
                "J05":["Open New Archive with all options","ZIP write limits","No Limits"],
                "J06":["Filename encoding","Not archives","Applications you chose"],
                "J07":["Search Formats","Format","Extensions","ZIP","Details"],
                "J08":["Folders in Files","Add…","Move Up","Move Down","Name in Files"],
                "J09":["Saved filters","Edit…","Duplicate","Copy as JSON"],
                "J10":["For new archives","For extracting","Weekly","Edit…","Import…"]
            ]
            let visible = Set(formText(window))
            guard let labels = required[scene], labels.allSatisfy(visible.contains), !rows.isEmpty else {
                throw Failure("Missing controls on \(title)")
            }
            if scene == "J04" {
                try require(control(window,"row.20").flatMap { text($0,"AXValue") } == "0","The default drops the download mark")
                guard let toggle = control(window,"row.22"), text(toggle,"AXValue") == "0" else {
                    throw Failure("Expected a compact extraction by default")
                }
                _ = AXUIElementPerformAction(toggle,"AXPress" as CFString)
                _ = try awaitState("Extract did not retain the expanded sheet preference") {
                    preference("extraction_options") as? Bool == true ? true : nil
                }
            } else if scene == "J05" {
                guard let profile = control(window,"row.30"), let steps = control(window,"row.84"),
                      text(steps,"AXValue") == "0" else { throw Failure("Missing the initial new archive choices") }
                AXUIElementSetMessagingTimeout(profile,1)
                _ = AXUIElementPerformAction(profile,"AXPress" as CFString)
                let standard = try awaitState("Missing Standard ZIP write limits") {
                    descendants(profile).first { text($0,"AXRole") == "AXMenuItem" && label($0)?.hasPrefix("Standard") == true }
                }
                _ = AXUIElementPerformAction(standard,"AXPress" as CFString)
                _ = try awaitState("ZIP write limits are not Standard") {
                    preference("zip_write_profile") as? String == "standard" ? true : nil
                }
                try require(text(steps,"AXValue") == "0","Changing ZIP limits also changed the New Archive preference")
            }
            pause(0.5)
            capture(scene,frame:bounds(window))
            return ["page":title,"controls":rows]
        }
    }
    try step("J15 edit the creation pattern, cancel once and save once") {
        guard let table = control(window,"row.100"), let row = children(table,"AXRows").first,
              let area = bounds(row) else { throw Failure("No Weekly preset") }
        try clickArchive(CGPoint(x:area.minX+40,y:area.midY))
        let pattern = "Release-{name}"
        for cancel in [true,false] {
            try pressFormButton("Edit…",on:window) { editor() != nil }
            let form = try awaitState("No creation preset") { editor() }
            let field = try awaitState("No name pattern") { control(form,"row.8").flatMap(bounds) }
            try clickArchive(CGPoint(x:field.midX,y:field.midY))
            _ = try awaitState("Cancel did not restore the blank pattern") { focusIsTextField() && focused().flatMap { text($0,"AXIdentifier") } == "row.8" && (textFromFocus() ?? "").isEmpty ? true : nil }
            try paste(pattern,name:"Release-{name}")
            try key(Key.tab,name:"Tab (leave name pattern)")
            _ = try awaitState("The generated name did not appear before Save") {
                formText(form).contains(where: { $0.contains("Release-Photos.7z") }) ? true : nil
            }
            pause(0.5)
            if cancel { capture("J15",frame:bounds(form)) }
            try require(try savedPattern() == "","Leaving the field committed the pattern before Save")
            try pressFormButton(cancel ? "Cancel" : "Save",on:form) { editor() == nil }
            if cancel {
                try require(try savedPattern() == "","Cancel wrote the pattern")
            } else {
                _ = try awaitState("Save did not persist just the pattern") { (try? savedPattern()) == pattern ? true : nil }
            }
        }
        return ["example":"Release-Photos.7z","pattern":pattern,"canceled":true,"saved":true]
    }
    try step("J19 apply the extraction preset independently of the creation preset") {
        guard let filter = control(window,"row.100.filter").flatMap(bounds) else {
            throw Failure("No extraction presets filter")
        }
        try clickArchive(CGPoint(x:filter.minX + filter.width * 0.75,y:filter.midY))
        func checks(_ saved:Bool) -> Bool {
            guard let data = try? Data(contentsOf:preferences.appendingPathComponent("settings.json")),
                  let settings = try? JSONSerialization.jsonObject(with:data) as? [String:Any],
                  let presets = settings["presets"] as? [[String:Any]],presets.count == 2,
                  let weekly = presets[0]["value"] as? [String:Any],
                  weekly["name_pattern"] as? String == "Release-{name}", weekly["threads"] as? Int == 2,
                  let defaults = settings["default_presets"] as? [String:String],defaults["create"] == presets[0]["id"] as? String,
                  presets[1]["name"] as? String == "Review copies",let values = presets[1]["value"] as? [String:Any],
                  values["kind"] as? String == "extract",values["destination"] == nil else { return false }
            if saved {
                return values["placement"] as? String == "new_folder" && defaults["extract"] == presets[1]["id"] as? String
            }
            return values["placement"] == nil && defaults["extract"] == nil
        }
        func reviewRow() -> CGRect? {
            guard let table = control(window,"row.100"), let row = children(table,"AXRows").first,
                  formText(row).contains("Review copies") else { return nil }
            return bounds(row)
        }
        let area = try awaitState("No Review copies preset") { reviewRow() }
        try clickArchive(CGPoint(x:area.minX+40,y:area.midY))
        for cancel in [true,false] {
            try require(checks(false),"Unsaved extraction choices affected the next edit")
            try pressFormButton("Edit…",on:window) { editor() != nil }
            let form = try awaitState("No extraction preset editor") { editor() }
            guard let toggle = control(form,"row.2"), let placement = control(form,"row.5") else {
                throw Failure("Missing default or placement setting")
            }
            try require(text(toggle,"AXValue") == "0","Unexpected default extraction preset")
            _ = AXUIElementPerformAction(toggle,"AXPress" as CFString)
            _ = try awaitState("The switch did not change") {
                control(form,"row.2").flatMap { text($0,"AXValue") } == "1" ? true : nil
            }
            AXUIElementSetMessagingTimeout(placement,1)
            _ = AXUIElementPerformAction(placement,"AXPress" as CFString)
            let option = try awaitState("No folder option") {
                descendants(placement).first { text($0,"AXRole") == "AXMenuItem" && label($0)?.lowercased() == "a new folder there" }
            }
            _ = AXUIElementPerformAction(option,"AXPress" as CFString)
            _ = try awaitState("No placement preview") {
                formText(form).contains(where: { $0.lowercased() == "a new folder there" }) ? true : nil
            }
            pause(0.5)
            if cancel { capture("J19",frame:bounds(form)) }
            try require(checks(false),"Switching default or editing placement bypassed Save")
            try pressFormButton(cancel ? "Cancel" : "Save",on:form) { editor() == nil }
            _ = try awaitState("Extraction choices or defaults did not match the editor decision") {
                checks(!cancel) ? true : nil
            }
        }
        capture("J10-default",frame:bounds(window))
        return ["creation":"Weekly","extraction":"Review copies","placement":"new_folder","canceled":true,"saved":true]
    }
    func goToPage(_ title: String) throws {
        guard let index = settingsPages(pages).titles.firstIndex(of:title),
              let area = bounds(children(pages,"AXRows")[index]) else { throw Failure("No \(title) in the sidebar") }
        try clickArchive(CGPoint(x:area.midX,y:area.midY))
        _ = try awaitState("Not on \(title)") { text(window,"AXTitle") == title ? true : nil }
    }
    try step("J07 sort formats and search extensions without losing ZIP") {
        try goToPage("Formats")
        func list() -> AXUIElement? { control(window,"row.50") }
        func titles() -> [String] {
            guard let table = list() else { return [] }
            return children(table,"AXRows").compactMap { formText($0).first }
        }
        let row = try awaitState("No ZIP row") {
            list().flatMap { children($0,"AXRows").first { formText($0).contains("ZIP") } }.flatMap(bounds)
        }
        try clickArchive(CGPoint(x:row.minX+26,y:row.midY))
        func selectedZIP() -> Bool {
            guard let table = list(), let selected = children(table,"AXSelectedRows").first else { return false }
            return formText(selected).contains("ZIP") && !formText(selected).contains("ZIP64")
        }
        _ = try awaitState("ZIP did not select") { selectedZIP() ? true : nil }
        let initial = titles()
        let header = try awaitState("No Format header") {
            descendants(window,limit:1600).first { label($0) == "Format" || text($0,"AXValue") == "Format" }.flatMap(bounds)
        }
        try clickArchive(CGPoint(x:header.midX,y:header.midY))
        _ = try awaitState("Sorting lost ZIP or left the format order unchanged") {
            let sorted = titles()
            return sorted.count == initial.count && sorted != initial && selectedZIP() ? true : nil
        }
        guard let field = control(window,"row.50.search").flatMap(bounds) else { throw Failure("No Search Formats") }
        try clickArchive(CGPoint(x:field.midX,y:field.midY))
        try type("zip",name:"zip")
        _ = try awaitState("ZIP was lost when filtering by extension") {
            guard control(window,"row.50.search").flatMap({text($0,"AXValue")}) == "zip",
                  (1..<initial.count).contains(titles().count),selectedZIP() else { return nil as Bool? }
            return true
        }
        pause(0.5)
        capture("J07-zip",frame:bounds(window))
        return ["selected":"ZIP","sorted":true,"search":"zip","narrowed":true]
    }
    try step("J08 reorder Places, rename a favorite and keep an offline folder") {
        try goToPage("Places")
        let manager = FileManager.default
        let live = fixtures.appendingPathComponent("Contact sheets",isDirectory:true)
        try manager.createDirectory(at:live,withIntermediateDirectories:false)
        let sentinel = live.appendingPathComponent("Proof.txt")
        let bytes = Data("Do not change this folder.".utf8)
        try bytes.write(to:sentinel,options:.withoutOverwriting)
        func list() -> AXUIElement? { control(window,"row.60") }
        func places() -> [String] {
            guard let table = list() else { return [] }
            return children(table,"AXRows").compactMap {
                descendants($0).first { text($0,"AXRole") == "AXStaticText" }.flatMap { text($0,"AXValue") }
            }
        }
        try require(places() == ["Offline"],"Missing offline favorite")
        func folderPanel() -> AXUIElement? {
            (children(window,"AXSheets")+children(window)).first {
                text($0,"AXRole") == "AXSheet" && !Set(buttons($0)).isDisjoint(with:["Open","Choose"])
            }
        }
        try pressFormButton("Add…",on:window) { folderPanel() != nil }
        pause(0.5)
        _ = try goTo(live.path,name:"Contact sheets",then:"open Contact sheets")
        let panel = try awaitState("The folder chooser left Settings") { folderPanel() }
        try pressFormButton(buttons(panel).contains("Choose") ? "Choose" : "Open",on:panel) {
            folderPanel() == nil && places() == ["Offline","Contact sheets"]
        }
        guard let table = list(),let last = children(table,"AXRows").last.flatMap(bounds) else {
            throw Failure("No new favorite")
        }
        try clickArchive(CGPoint(x:last.minX+35,y:last.midY))
        try pressFormButton("Move Up",on:window) { places() == ["Contact sheets","Offline"] }
        guard let name = control(window,"row.61").flatMap(bounds) else { throw Failure("No Name in Files") }
        try clickArchive(CGPoint(x:name.midX,y:name.midY))
        try replaceField("Proofs")
        try key(Key.tab,name:"Tab (leave Name in Files)")
        func savedNames() -> [String] {
            (preference("favorite_places") as? [[String:Any]])?.compactMap { $0["label"] as? String } ?? []
        }
        _ = try awaitState("The reordered names did not persist") {
            places() == ["Proofs","Offline"] && savedNames() == places() ? true : nil
        }
        pause(0.5)
        capture("J08-offline",frame:bounds(window))
        try pressFormButton("Remove",on:window) { places() == ["Offline"] && savedNames() == ["Offline"] }
        try require(try Data(contentsOf:sentinel) == bytes && !manager.fileExists(atPath:offline.path),
                    "Removing a favorite affected a folder on disk")
        return ["picker_on_settings":true,"moved":true,"renamed":true,"offline_kept":true,"folder_intact":true]
    }
    try step("J09 duplicate a filter by value and copy its rules as JSON") {
        try goToPage("Filters")
        func table() -> AXUIElement? { control(window,"row.90") }
        let area = try awaitState("No Empty Folders filter") {
            table().flatMap { children($0,"AXRows").first { formText($0).contains("Empty Folders") } }.flatMap(bounds)
        }
        try clickArchive(CGPoint(x:area.minX+30,y:area.midY))
        try pressFormButton("Duplicate",on:window) {
            table().flatMap { children($0,"AXSelectedRows").first }.map { formText($0).contains("Empty Folders copy") } == true
        }
        func saved() -> NSDictionary? {
            guard let filters = preference("filters") as? [[String:Any]],
                  let orig = filters.first(where: { $0["name"] as? String == "Empty Folders" }),
                  let copy = filters.first(where: { $0["name"] as? String == "Empty Folders copy" }),
                  let originalID = orig["id"] as? String,let copyID = copy["id"] as? String,
                  originalID != copyID, let rules = orig["value"] as? NSDictionary,
                  let other = copy["value"] as? NSDictionary, rules == other else { return nil }
            return rules
        }
        let initial = try awaitState("The filter copy did not get a new ID with the same rules") { saved() }
        NSPasteboard.general.clearContents()
        try pressFormButton("Copy as JSON",on:window) {
            guard let copied = NSPasteboard.general.string(forType:.string)?.data(using:.utf8),
                  let rules = (try? JSONSerialization.jsonObject(with:copied)) as? NSDictionary else { return false }
            return rules == initial
        }
        pause(0.5)
        capture("J09-copy",frame:bounds(window))
        return ["different_id":true,"same_rules":true,"clipboard_verified":true]
    }
    try goToPage("Presets")
    let marker = "/tmp/ArcForge-J20-preview-only"
    func noProgram() throws {
        try require(!FileManager.default.fileExists(atPath:marker),"Unexpected imported program output")
    }
    try noProgram()
    func choose(_ name:String,_ json:String) throws {
        let file = fixtures.appendingPathComponent(name)
        if !FileManager.default.fileExists(atPath:file.path) {
            try Data(json.utf8).write(to:file,options:.withoutOverwriting)
        }
        try require(try Data(contentsOf:file) == Data(json.utf8),"The transfer file changed")
        func openPanel() -> AXUIElement? {
            (children(window,"AXSheets") + children(window)).first {
                text($0,"AXRole") == "AXSheet" && buttons($0).contains("Open")
            }
        }
        try pressFormButton("Import…",on:window) { openPanel() != nil }
        let panel = try awaitState("Missing the Open panel on Settings") { openPanel() }
        pause(0.5)
        _ = try goTo(file.path,name:name,then:"select \(name)")
        try pressFormButton("Open",on:panel) { openPanel() == nil }
    }
    try step("J16 reject one bad record and keep both names on a collision") {
        let url = preferences.appendingPathComponent("settings.json")
        let initial = try Data(contentsOf:url)
        let bad = #"{"version":1,"presets":[{"name":"Unused","preset":{"version":1,"kind":"create"}},{"name":"Broken","preset":{"version":1,"kind":"unknown"}}]}"#
        try choose("Invalid presets.json",bad)
        _ = try awaitState("No explanation for the refused file") {
            formText(window).contains { $0.contains("Nothing was imported") && $0.contains("Invalid presets.json") } ? true : nil
        }
        try require(try Data(contentsOf:url) == initial,"The first half of a refused file was imported")
        capture("J16-refused",frame:bounds(window))
        let good = #"{"version":1,"presets":[{"name":"Weekly","preset":{"version":1,"kind":"create","format":"zip"}},{"name":"Print handoff","preset":{"version":1,"kind":"create","after":{"version":1,"programs":[{"program":"/usr/bin/touch","arguments":["/tmp/ArcForge-J20-preview-only"]}]}}}]}"#
        func review() -> AXUIElement? {
            (children(window,"AXSheets") + children(window)).first {
                text($0,"AXRole") == "AXSheet" && buttons($0).contains("Import") && buttons($0).contains("Cancel")
            }
        }
        for cancel in [true,false] {
            try choose("Studio presets.json",good)
            let alert = try awaitState("No confirmation of imported names on Settings",timeout:6) { review() }
            let labels = formText(alert).joined(separator:" ")
            try require(["Weekly 2","Print handoff","Studio presets.json"].allSatisfy(labels.contains),
                        "The confirmation did not name the numbered copy and the second preset")
            try require(try Data(contentsOf:url) == initial,"The transfer was written before confirmation")
            if cancel {
                pause(0.5)
                capture("J16-review",frame:bounds(window))
                try key(Key.escape,name:"Escape (cancel import)")
                _ = try awaitState("Escape did not leave the review") { review() == nil ? true : nil }
                try require(try Data(contentsOf:url) == initial,"Cancel changed the current presets")
            } else {
                try pressFormButton("Import",on:alert) { review() == nil }
            }
        }
        _ = try awaitState("No names after import") {
            formText(window).contains { $0.contains("Imported") && $0.contains("Weekly 2") && $0.contains("Print handoff") } ? true : nil
        }
        _ = try awaitState("Missing either imported preset") {
            (preference("presets") as? [[String:Any]])?.compactMap { $0["name"] as? String } ==
                ["Weekly","Review copies","Weekly 2","Print handoff"] ? true : nil
        }
        _ = try awaitState("The confirmed batch did not select the numbered preset or keep both defaults") {
            guard let list = preference("presets") as? [[String:Any]], list.count == 4,
                  let defaults = preference("default_presets") as? [String:String],
                  defaults["create"] == list[0]["id"] as? String, defaults["extract"] == list[1]["id"] as? String,
                  let table = control(window,"row.100"), let row = children(table,"AXSelectedRows").first,
                  formText(row).contains("Weekly 2") else { return nil as Bool? }
            return true
        }
        try noProgram()
        capture("J16",frame:bounds(window))
        return ["canceled":true,"invalid_preserved":true,"defaults_kept":true,"selected":"Weekly 2","imported":["Weekly 2","Print handoff"]]
    }
    try step("J20 review an imported program, approve it locally and change its time limit") {
        func programMatches(approved:Bool,limit:Int = 600) -> Bool {
            guard let list = preference("presets") as? [[String:Any]],
                  let item = list.first(where: { $0["name"] as? String == "Print handoff" }),
                  let id = item["id"] as? String, let preset = item["value"] as? [String:Any],
                  let after = preset["after"] as? [String:Any],
                  let programs = after["programs"] as? [[String:Any]], programs.count == 1,
                  programs[0]["program"] as? String == "/usr/bin/touch",
                  programs[0]["time_limit_seconds"] as? Int == limit,
                  programs[0]["arguments"] as? [String] == [marker] else { return false }
            let permissions = preference("approved_preset_programs") as? [String:String]
            return (permissions?[id] != nil) == approved
        }
        let item = try awaitState("Missing the imported preset row") {
            guard let table = control(window,"row.100"),
                  let row = children(table,"AXRows").first(where: { formText($0).contains("Print handoff") })
            else { return nil as CGRect? }
            return bounds(row)
        }
        try clickArchive(CGPoint(x:item.minX+40,y:item.midY))
        func afterward() throws -> AXUIElement {
            try pressFormButton("Edit…",on:window) { editor() != nil }
            let form = try awaitState("Missing the imported preset editor") { editor() }
            guard let list = control(form,"pages"), let index = settingsPages(list).titles.firstIndex(of:"Afterward"),
                  let row = bounds(children(list,"AXRows")[index]) else { throw Failure("No Afterward page") }
            try clickArchive(CGPoint(x:row.midX,y:row.midY))
            _ = try awaitState("Missing the imported program or arguments") {
                formText(form).contains(where: { $0.contains(marker) }) ? true : nil
            }
            return form
        }
        for cancel in [true,false] {
            try require(programMatches(approved:false),"A preset arrived approved or with changed arguments")
            let form = try afterward()
            if cancel {
                pause(0.5)
                capture("J20",frame:bounds(form))
            }
            try pressFormButton("Allow These Programs",on:form) { !buttons(form).contains("Allow These Programs") }
            try require(programMatches(approved:false),"The approval bypassed Save")
            try noProgram()
            try pressFormButton(cancel ? "Cancel" : "Save",on:form) { editor() == nil }
            _ = try awaitState("Wrong approval after closing the editor") { programMatches(approved:!cancel) ? true : nil }
            try noProgram()
        }
        let form = try afterward()
        try require(!buttons(form).contains("Allow These Programs"),"The approval was lost on reopening")
        guard let program = control(form,"row.40").flatMap({ children($0,"AXRows").first }).flatMap(bounds) else {
            throw Failure("No program to edit")
        }
        try clickArchive(CGPoint(x:program.minX+40,y:program.midY))
        let limit = try awaitState("No time limit") { control(form,"row.42") }
        AXUIElementSetMessagingTimeout(limit,1)
        _ = AXUIElementPerformAction(limit,"AXPress" as CFString)
        let option = try awaitState("No time limit choices") {
            descendants(limit).first { text($0,"AXRole") == "AXMenuItem" && label($0) == "1 minute" }
        }
        _ = AXUIElementPerformAction(option,"AXPress" as CFString)
        _ = try awaitState("A changed limit did not require a new approval") {
            buttons(form).contains("Allow These Programs") && formText(form).contains("1 minute") ? true : nil
        }
        try require(programMatches(approved:true),"Editing the draft changed the saved approval")
        pause(0.5)
        capture("J20-edited",frame:bounds(form))
        try pressFormButton("Save",on:form) { editor() == nil }
        _ = try awaitState("The old approval still applies to a changed program") {
            programMatches(approved:false,limit:60) ? true : nil
        }
        try noProgram()
        return ["approved_after_save":true,"canceled":true,"revoked_after_edit":true,"time_limit_seconds":60,"program_ran":false]
    }
    try step("J06 review a different encoding for this archive and cancel") {
        try goToPage("Opening Files")
        guard let choice = control(window,"row.40"),text(choice,"AXValue")?.hasPrefix("Automatic") == true else {
            throw Failure("Expected automatic filename decoding")
        }
        let selected = selectedArchiveLabels()
        AXUIElementSetMessagingTimeout(choice,1)
        _ = AXUIElementPerformAction(choice,"AXPress" as CFString)
        let option = try awaitState("No CP850 in the filename encodings") {
            descendants(choice).first { text($0,"AXRole") == "AXMenuItem" && label($0)?.contains("850") == true }
        }
        _ = AXUIElementPerformAction(option,"AXPress" as CFString)
        _ = try awaitState("The encoding draft did not change") {
            // AppKit can expose the new title before sending its menu action.
            // Override becomes available when the document has the draft.
            guard let override = control(window,"row.41"),
                  ["true","1"].contains(text(override,"AXEnabled") ?? ""),
                  control(window,"row.40").flatMap({text($0,"AXValue")})?.contains("850") == true else { return nil as Bool? }
            return true
        }
        capture("J06-draft",frame:bounds(window))
        guard let button = control(window,"row.42").flatMap(bounds) else { throw Failure("No Review button") }
        try clickArchive(CGPoint(x:button.midX,y:button.midY))
        let review = try awaitState("The archive did not show a CP850 review") {
            guard let form = sheet(withButton:["Apply"]), buttons(form).contains("Cancel"),
                  formText(form).contains(where: { $0.contains("850") }),
                  formText(form).contains(where: { $0.contains("89 paths reviewed") }) else { return nil as AXUIElement? }
            return form
        }
        pause(0.5)
        capture("J06-review")
        try pressFormButton("Cancel",on:review) { sheets().isEmpty }
        _ = try awaitState("The document selection changed during review") {
            !selected.isEmpty && selectedArchiveLabels() == selected ? true : nil
        }
        return ["encoding":"CP850","canceled":true,"selection_kept":true]
    }
    try step("J04 use the saved layout and J19 default for a fresh extraction") {
        try key(Key.r,.maskCommand,name:"Command-R")
        _ = try awaitState("Missing the folder panel") { sheet(withButton:["Choose","Open"]) }
        pause(0.4)
        let projects = fixtures.appendingPathComponent("Projects",isDirectory:true)
        _ = try goTo(projects.path, name:"Projects", then:"open Projects")
        let picker = try awaitState("Missing Projects") {
            guard let panel = sheet(withButton:["Choose","Open"]), descendants(panel).contains(where: {
                text($0,"AXRole") == "AXPopUpButton" && [label($0),text($0,"AXValue")].contains("Projects")
            }) else { return nil as AXUIElement? }
            return panel
        }
        try pressFormButton(buttons(picker).contains("Choose") ? "Choose" : "Open",on:picker)
        let plan = try awaitState("The next extraction did not open expanded") { sheet(withButton:["Fewer Options"]) }
        try require(formText(plan).contains { $0.contains("Review copies") },"Missing the saved extraction default")
        capture("J04-expanded")
        try pressFormButton("Fewer Options", on:plan)
        let compact = try awaitState("The same sheet did not collapse") { sheet(withButton:["More Options"]) }
        try pressFormButton("Cancel",on:compact) { sheets().isEmpty }
        try require(preference("extraction_options") as? Bool == true, "Changing the sheet replaced the preference")
        try require(preference("zip_write_profile") as? String == "standard","The ZIP write profile changed")
        try require(!FileManager.default.fileExists(atPath:projects.appendingPathComponent("Field notes-extracted").path),"Cancel wrote the extraction")
        return ["next_sheet":"expanded","default":"Review copies","limit":"standard","cancel":true]
    }
    try require(try Data(contentsOf:source) == before,"The archive changed")
    report["untouched"] = true
}

func checkWorkspaceSave() throws {
    let source = try startFieldNotes(range: false)
    let original = try Data(contentsOf: source)
    let first = "Alpine lake.png", renamed = "Braies.png"
    let current = fixtures.appendingPathComponent("Newer.zip")
    let revised = fixtures.appendingPathComponent("Revised.zip")
    let previous = Data("previous file".utf8)

    func checkInspector(_ name: String, changed: Bool = false) throws {
        _ = try awaitState("The Inspector and the selected row disagree for \(name)") {
            guard isSelected(name), let window = archiveWindow(), let frame = bounds(window) else {
                return nil as Bool?
            }
            let nodes = descendants(window).filter { node in
                guard let rect = bounds(node) else { return false }
                return rect.midX > frame.minX + frame.width * 0.67 && frame.intersects(rect)
            }
            guard nodes.contains(where: {
                text($0, "AXRole") == "AXStaticText" && label($0) == name
            }) else { return nil }
            let image = nodes.contains { node in
                guard text(node, "AXRole") == "AXImage", let rect = bounds(node) else { return false }
                return rect.width > 80 && rect.height > 60
            }
            if changed {
                return !image && nodes.contains(where: {
                    label($0) == "Reopen the archive to preview this file."
                }) ? true : nil
            }
            return image ? true : nil
        }
    }

    func rejectDuplicate() throws -> String {
        try checkInspector(first)
        try key(Key.returnKey, name: "Return (rename)")
        _ = try awaitState("The inline editor did not appear on the selected member") {
            focusIsTextField() && textFromFocus()?.hasPrefix("Alpine lake") == true ? true : nil
        }
        try type("Blue hour", name: "Blue hour")
        _ = try awaitState("Typing over the stem did not preserve the extension") {
            textFromFocus() == "Blue hour.png" ? true : nil
        }
        try key(Key.returnKey, name: "Return (name already in use)")
        return try awaitState("The rejected name did not return with a collision explanation") {
            guard focusIsTextField(), textFromFocus() == "Blue hour.png", let field = focused(),
                  let help = text(field, "AXHelp"), help.contains("Blue hour.png"),
                  help.contains("already in use") else { return nil as String? }
            return help
        }
    }

    try step("G25 reject a duplicate, keep the proposed name and cancel") {
        let help = try rejectDuplicate()
        capture("G25")
        try key(Key.escape, name: "Escape (keep the original name)")
        _ = try awaitState("Escape did not leave the original pair intact") {
            !focusIsTextField() && shown(first) && shown("Blue hour.png") ? true : nil
        }
        try checkInspector(first)
        try require(try Data(contentsOf: source) == original, "The duplicate changed the archive")
        return ["help": help, "canceled": true]
    }
    try step("G03–G05 correct the duplicate, filter, undo and redo") {
        _ = try rejectDuplicate()
        // The rejected proposal is selected in full for correction.
        try type(renamed, name: renamed)
        _ = try awaitState("Typing a new name did not dismiss the collision explanation") {
            guard textFromFocus() == renamed, let field = focused() else { return nil as Bool? }
            return text(field, "AXHelp")?.contains("already in use") == true ? nil : true
        }
        capture("G03")
        try key(Key.returnKey, name: "Return (confirm)")
        _ = try awaitState("The rename was not staged") { shown(renamed) && !shown(first) ? true : nil }
        try checkInspector(renamed)
        let panel = try openAbout()
        try key(6, .maskCommand, name: "Command-Z with About in front of a staged rename")
        try require(element(appElement, "AXFocusedWindow").map { CFEqual($0, panel) } == true,
                    "About lost the keyboard")
        try key(Key.w, .maskCommand, name: "Command-W in About")
        _ = try awaitState("About changed the staged rename behind it") {
            archiveHasKeyboard() && shown(renamed) && !shown(first) ? true : nil
        }
        try checkInspector(renamed)
        let menu = try highlightViewItem("Only Staged Changes")
        try key(Key.returnKey, name: "Return (Only Staged Changes)")
        _ = try awaitState("Filtering did not isolate the rename") {
            shown(renamed) && !shown("Blue hour.png") && !shown("README.txt") ? true : nil
        }
        try checkInspector(renamed)
        capture("G04")
        try key(6, .maskCommand, name: "Command-Z")
        _ = try awaitState("Undo did not restore the full list and previous name") {
            shown(first) && !shown(renamed) && shown("Blue hour.png") ? true : nil
        }
        try checkInspector(first)
        capture("G05")
        try key(6, [.maskCommand, .maskShift], name: "Shift-Command-Z")
        _ = try awaitState("Redo did not stage the rename again") { shown(renamed) && !shown(first) ? true : nil }
        try checkInspector(renamed)
        try require(try Data(contentsOf: source) == original, "Editing the list wrote to the archive")
        return menu
    }

    _ = try python("""
    import sys, zipfile
    with zipfile.ZipFile(sys.argv[1], "a") as z:
        z.writestr("Concurrent.txt", b"Keep my work.\\n")
    """, [source.path])
    let changed = try Data(contentsOf: source)
    try require(changed != original, "The other edit was not written")
    let window = try awaitState("The document has no window") { archiveWindow() }
    let warning = "The archive changed on disk after it was opened."
    try step("G07 refuse to overwrite, then cancel discarding changes") {
        try key(Key.s, .maskCommand, name: "Command-S")
        _ = try awaitState("The changed source was not reported") {
            formText(window).contains { $0.contains(warning) } && shown(renamed) ? true : nil
        }
        try require(try Data(contentsOf: source) == changed, "Save overwrote another editor's revision")
        try checkInspector(renamed, changed: true)
        capture("G07")
        try pressFormButton("Reopen", on: window)
        let revert = try awaitState("Reopen did not ask before discarding the rename") {
            sheet(withButton: ["Revert"])
        }
        try require(formText(revert).contains { $0.contains(warning) }, "Revert did not identify the changed archive")
        capture("G07-revert")
        try pressFormButton("Cancel", on: revert)
        _ = try awaitState("Cancel lost the edit") { sheets().isEmpty && shown(renamed) ? true : nil }
        try require(try Data(contentsOf: source) == changed, "Cancel overwrote the new version")
        report["refused_overwrite"] = true
        return ["staged_edit_kept": true]
    }

    // Keep both versions. Restore only this fixture's original bytes to
    // allow the app to revalidate the staged rename against its own source.
    try FileManager.default.moveItem(at: source, to: current)
    try original.write(to: source, options: .withoutOverwriting)
    try previous.write(to: revised, options: .withoutOverwriting)
    try step("G15 review replacement and open the copy") {
        try pressFormButton("Reopen", on: window)
        _ = try awaitState("Reopening the original did not preserve the staged rename") {
            sheets().isEmpty && shown(renamed) && !formText(window).contains { $0.contains(warning) } ? true : nil
        }
        let review = try reviewReplacement(revised)
        try require(try Data(contentsOf: revised) == previous, "The review changed the destination")
        capture("G15")
        try pressFormButton("Replace File", on: review)
        _ = try awaitState("The saved copy did not reopen", timeout: 30) {
            windowTitle().contains(revised.lastPathComponent) && shown("README.txt") && sheets().isEmpty ? true : nil
        }
        try require(try Data(contentsOf: source) == original, "Save As changed the original")
        try require(try Data(contentsOf: current) == changed, "Save As changed the other editor's revision")
        try require(try Data(contentsOf: revised) != previous, "Save As left the placeholder")
        return ["reopened": revised.lastPathComponent]
    }
    try changed.write(to: source, options: .atomic)
    try step("H01 test the entire revised archive") {
        let count = try zipEntries(revised).count
        try require(count == 89, "Unexpected number of members in the revised archive")
        try key(17, .maskCommand, name: "Command-T")
        let verdict = try awaitState("Test Archive did not verify every member") {
            sheets().first { formText($0).contains("All \(count) entries in “Revised.zip” are intact.") }
        }
        capture("H01")
        try pressFormButton("OK", on: verdict)
        try require(try Data(contentsOf: source) == changed, "The other editor's source changed")
        report["tested_entries"] = count
        return ["verified": count]
    }
    try checkWorkspaceDamage()
}

func checkWorkspaceDamage() throws {
    let damaged = fixtures.appendingPathComponent("Field damage.zip")
    let original = try Data(contentsOf: damaged)
    let member = "Illustrations/First light.png"
    let file = "First light.png"
    let select = "Select Damaged Entries"
    report["fixture"] = ["Field notes.zip", damaged.lastPathComponent]
    try start(damaged, showing: ["Illustrations", "README.txt"])
    if assisted { try checkAssistedWindow("damage_window") }

    func selectedRows() -> [String] {
        rows().compactMap { name, row in
            ["selected", "value"].contains { ["true", "1"].contains(row[$0] as? String ?? "") } ? name : nil
        }.sorted()
    }

    func inspectorValues() -> [String] {
        guard let window = archiveWindow(), let frame = bounds(window) else { return [] }
        return descendants(window).filter { node in
            guard text(node, "AXRole") == "AXStaticText", let rect = bounds(node) else { return false }
            return rect.midX > frame.minX + frame.width * 0.67 && frame.intersects(rect)
        }.compactMap(label)
    }

    func testDamage() throws -> AXUIElement {
        try key(17, .maskCommand, name: "Command-T")
        let alert = try awaitState("The failed test did not offer to select the damaged member") {
            sheet(withButton: [select])
        }
        let words = formText(alert)
        try require(words.contains("“Field damage.zip” has a damaged entry.") && words.contains {
            $0.contains("88 other entries are intact.") && $0.contains(member + ": Invalid checksum")
        }, "The alert did not identify the exact member, reason and intact count")
        let actions = buttons(alert)
        try require(actions.contains("OK") && !actions.contains("Cancel") &&
                    !actions.contains(where: { $0.hasPrefix("Repair") }), "Unexpected actions for a damaged ZIP")
        return alert
    }
    try step("H02 report one damaged member and accept OK with Return") {
        for _ in 0..<8 where !isSelected("README.txt") { try key(Key.down, name: "Down") }
        try require(isSelected("README.txt") && selectedRows().count == 1, "Could not select the intact file")
        try require(!shown(file), "The damaged image should start inside a collapsed folder")
        let alert = try testDamage()
        try key(Key.escape, name: "Escape (no Cancel button)")
        try require(sheets().contains { CFEqual($0, alert) }, "Escape dismissed the damage report")
        capture("H02")
        try key(Key.returnKey, name: "Return (OK)")
        _ = try awaitState("Return did not leave the intact file selected with its verdict") {
            guard sheets().isEmpty, archiveHasKeyboard(), isSelected("README.txt"),
                  selectedRows().count == 1, !shown(file) else { return nil as Bool? }
            let inspector = inspectorValues()
            return inspector.contains("README.txt") && inspector.contains("Intact") ? true : nil
        }
        capture("H02-intact")
        return ["member": member, "other_intact": 88, "escape_kept_alert": true,
                "return_kept_selection": true, "previous": "README.txt", "verdict": "Intact"]
    }
    try step("H22 reveal the member and the failed checksum in the Inspector") {
        let alert = try testDamage()
        try pressFormButton(select, on: alert)
        let verdict = try awaitState("The damaged row or its Inspector result is missing") {
            guard sheets().isEmpty, archiveHasKeyboard(), isSelected(file), selectedRows().count == 1
                else { return nil as String? }
            let inspector = inspectorValues()
            guard inspector.contains(file), !inspector.contains("Intact") else { return nil }
            return inspector.first { $0 == "Damaged: Invalid checksum" }
        }
        capture("H22")
        try require(try Data(contentsOf: damaged) == original, "Test Archive changed the damaged file")
        return ["selected": file, "verdict": verdict, "untouched": true]
    }
}

struct FinderItem {
    let urls: Set<URL>
    let labels: Set<String>
}

// A Finder row without an AXURL must have an unambiguous file name.
// Map a hidden extension using the directory contents, not the expected
// selection. Every selected row has to account for exactly one file.
func observedBatchFiles(_ selected: [FinderItem], in folder: URL, contents: [String]) -> [String]? {
    var files = Set<String>()
    for item in selected {
        let file: String
        if let url = item.urls.first {
            guard item.urls.count == 1, url.deletingLastPathComponent().resolvingSymlinksInPath().path ==
                    folder.resolvingSymlinksInPath().path else { return nil }
            file = url.lastPathComponent
        } else {
            let matches = contents.filter { name in
                let stem = folder.appendingPathComponent(name).deletingPathExtension().lastPathComponent
                return item.labels.contains { label in
                    label == name || label == stem || label.hasPrefix(name + ", ") || label.hasPrefix(stem + ", ")
                }
            }
            guard matches.count == 1 else { return nil }
            file = matches[0]
        }
        guard files.insert(file).inserted else { return nil }
    }
    return files.sorted()
}

// Compare the actual report rows, including their parent paths and any
// duplicates. Retain the observed filenames for the Finder comparison.
func reportedBatchFiles(_ value: String, outputs: [URL]) -> [String]? {
    let rows = value.components(separatedBy: "\n")
    guard rows.sorted() == outputs.map(\.path).sorted() else { return nil }
    return rows.map { URL(fileURLWithPath: $0).lastPathComponent }.sorted()
}

// Read Finder's native selection without asking Finder to change it.
func finderBatchSelection(_ folder: URL, outputs: [URL]) -> (CGRect, [String])? {
    guard let front = NSWorkspace.shared.frontmostApplication, front.bundleIdentifier == "com.apple.finder"
    else { return nil }
    let finder = AXUIElementCreateApplication(front.processIdentifier)
    guard let window = children(finder, "AXWindows").first(where: { label($0) == folder.lastPathComponent }),
          let rect = bounds(window),
          let contents = try? FileManager.default.contentsOfDirectory(atPath: folder.path)
    else { return nil }
    for list in descendants(window, limit: 1500) {
        let rows = children(list, "AXSelectedRows")
        let selection = rows.isEmpty ? children(list, "AXSelectedChildren") : rows
        guard selection.count == outputs.count else { continue }
        let items = selection.map { row in
            let nodes = descendants(row, limit: 80)
            let urls = Set(nodes.compactMap { attribute($0, "AXURL") as? URL })
            let labels = Set(nodes.flatMap { item in
                ["AXTitle", "AXDescription", "AXValue"].compactMap { attribute(item, $0) as? String }
            })
            return FinderItem(urls: urls, labels: labels)
        }
        if let observed = observedBatchFiles(items, in: folder, contents: contents),
           observed == outputs.map(\.lastPathComponent).sorted(),
           let listing = bounds(list)?.intersection(rect), !listing.isEmpty {
            // Limit the evidence to Finder's file area. The sidebar can
            // include unrelated volumes, computers and account names.
            return (listing, observed)
        }
    }
    return nil
}

// F11–F13 and F22–F23. Exercise a late volume collision without replacing any
// input, old output or file that arrived while the question was open.
func checkWorkspaceSplit() throws {
    let finish = auditTool == "--workspace-split-large"
    let reveal = auditTool == "--workspace-split-open-stop"
    let directory = finish || reveal || auditTool == "--workspace-split-open-done"
    let stopWriting = auditTool == "--workspace-split-stop"
    let useFreeName = directory || stopWriting
    let source = try startFieldNotes(range: true)
    let selected = selectedArchiveLabels()
    let original = try Data(contentsOf: source)
    let project = fixtures.deletingLastPathComponent().appendingPathComponent("Projects", isDirectory: true)
    let files = FileManager.default
    try files.createDirectory(at: project, withIntermediateDirectories: false)
    func path(_ name: String) -> URL { project.appendingPathComponent(name) }
    let input = directory ? "Print" : "Print.raw", name = "Alpine prints.zip"
    let late = "Alpine prints (2).z01", opened = "Alpine prints (3).zip", other = "Alpine prints (3).z01"
    try sizeWorkflowDocument()
    if directory {
        _ = try python("""
        import pathlib, random, sys
        folder = pathlib.Path(sys.argv[1])
        folder.mkdir()
        for block in range(110):
            group = folder / f"Session {block:02}"
            group.mkdir()
            for item in range(1000):
                name = f"Alpine lake, evening light and clouds over the mountain ridge {item:04}.raw"
                (group / name).write_bytes(random.Random(block * 1000 + item).randbytes(220))
        """, [path(input).path])
    } else {
        _ = try python("""
        import random, sys
        with open(sys.argv[1], "xb") as file:
            randomizer = random.Random(1203)
            for _ in range(int(sys.argv[2])):
                file.write(randomizer.randbytes(100_000))
        """, [path(input).path, stopWriting ? "6000" : "1"])
    }
    for occupied in [name, "Alpine prints (1).z01"] {
        try Data(occupied.utf8).write(to: path(occupied), options: .withoutOverwriting)
    }
    func snapshot() throws -> [String: Data] {
        var result: [String: Data] = [:]
        for file in try files.contentsOfDirectory(atPath: project.path) where file != ".DS_Store" {
            if directory && file == input {
                let digest = try python("""
                import hashlib, pathlib, sys
                root = pathlib.Path(sys.argv[1])
                result = hashlib.sha256()
                count = 0
                for directory in sorted(root.iterdir()):
                    if directory.name == ".DS_Store":
                        continue
                    assert not directory.is_symlink() and directory.is_dir()
                    for child in sorted(directory.iterdir()):
                        if child.name == ".DS_Store":
                            continue
                        assert not child.is_symlink() and child.is_file()
                        result.update(str(child.relative_to(root)).encode())
                        result.update(child.read_bytes())
                        count += 1
                assert count == 110_000
                print(result.hexdigest())
                """, [path(file).path])
                result[file] = Data(digest.utf8)
            } else if stopWriting && file == input {
                // A memory-mapped snapshot could change along with the source.
                let digest = try python("""
                import hashlib, sys
                digest = hashlib.sha256()
                with open(sys.argv[1], "rb") as source:
                    for part in iter(lambda: source.read(1048576), b""):
                        digest.update(part)
                print(digest.hexdigest())
                """, [path(file).path])
                result[file] = Data(digest.utf8)
            } else {
                result[file] = try Data(contentsOf: path(file))
            }
        }
        return result
    }
    var before = try snapshot()
    func panel(_ titles: Set<String>) -> AXUIElement? {
        let stack = sheets()
        return (stack.flatMap { children($0, "AXSheets") } + stack + children(appElement, "AXWindows")).first {
            !Set(buttons($0)).isDisjoint(with: titles)
        }
    }
    func control(_ role: String, _ title: String) throws -> AXUIElement {
        try awaitState("Missing \(title) in New Archive") {
            guard let form = panel(["Create", "Continue"]) else { return nil as AXUIElement? }
            return descendants(form).first { text($0, "AXRole") == role && label($0) == title }
        }
    }
    func enter(_ field: String, value: String) throws {
        // The sheet can move while the file panel closes. Its first reported
        // Name position can land on More Options by the time the click arrives.
        var previous: CGRect?
        let point = try awaitState("Could not locate \(field) after the sheet settled") {
            guard panel(["Open", "Choose"]) == nil, let form = panel(["Create", "Continue"]),
                  let node = descendants(form).first(where: {
                      text($0, "AXRole") == "AXTextField" && label($0) == field
                  }), let frame = bounds(node), !frame.isEmpty else { previous = nil; return nil as CGPoint? }
            defer { previous = frame }
            var hit: AXUIElement?
            guard previous == frame,
                  AXUIElementCopyElementAtPosition(appElement, Float(frame.midX), Float(frame.midY), &hit) == .success,
                  let hit, CFEqual(hit, node) else { return nil }
            return CGPoint(x: frame.midX, y: frame.midY)
        }
        try clickArchive(point)
        _ = try awaitState("Could not edit \(field)") {
            focusIsTextField() && focused().flatMap(label) == field ? true : nil
        }
        try key(Key.right, .maskCommand, name: "Command-Right")
        try key(Key.left, [.maskCommand, .maskShift], name: "Command-Shift-Left")
        try paste(value, name: value)
        _ = try awaitState("Missing the entered \(field)") { textFromFocus() == value ? true : nil }
        try key(Key.tab, name: "Tab (commit \(field))")
    }
    try step(useFreeName ? "F12 prepare a split ZIP" : "F11 cancel a split ZIP name conflict and select the draft") {
        try key(45, .maskCommand, name: "Command-N")
        let add = directory ? "Add Folders…" : "Add Files…"
        let form = try awaitState("No creation sheet") { panel([add]) }
        try pressFormButton(add, on: form) { panel(["Open", "Choose"]) != nil }
        pause(0.4)
        _ = try goTo(path(input).path, name: input, then: "select \(input)")
        let picker = try awaitState("Missing the file panel") { panel(["Open", "Choose"]) }
        try pressFormButton(buttons(picker).contains("Open") ? "Open" : "Choose", on: picker) {
            guard panel(["Open", "Choose"]) == nil, let form = panel(["More Options"]) else { return false }
            if directory { return formText(form).contains { $0.contains("110,000 files, ") } }
            return formText(form).contains { $0.contains("1 file, ") }
        }
        try enter("Name", value: name)
        let short = try awaitState("No short form") { panel(["More Options"]) }
        try pressFormButton("More Options", on: short) { panel(["Fewer Options"]) != nil }
        for question in ["What is the archive for?", "Fast or small?", "Does it need a password?",
                         "One file, or several parts?"] {
            let form = try awaitState("Missing Continue") { panel(["Continue"]) }
            try pressFormButton("Continue", on: form) {
                guard let page = panel(["Fewer Options"]) else { return false }
                return formText(page).contains(question)
            }
        }
        let radio = try control("AXRadioButton", "Several parts")
        _ = AXUIElementPerformAction(radio, "AXPress" as CFString)
        let popup = try control("AXPopUpButton", "Size of a part")
        AXUIElementSetMessagingTimeout(popup, 1)
        _ = AXUIElementPerformAction(popup, "AXPress" as CFString)
        let item = try awaitState("Missing the custom part size") {
            descendants(popup).first { text($0, "AXRole") == "AXMenuItem" && label($0) == "Another size" }
        }
        _ = AXUIElementPerformAction(item, "AXPress" as CFString)
        try enter("Another size", value: directory ? "32 MiB" : stopWriting ? "16 MiB" : "64 KiB")
        if useFreeName { return ["input":input] }
        func explainsSet(_ form: AXUIElement) -> Bool {
            formText(form).contains { $0.contains("2 parts") && $0.contains("Alpine prints.z01")
                && $0.contains("Open “Alpine prints.zip”") }
        }
        _ = try awaitState("Parts did not identify the opening file") {
            guard let form = panel(["Continue"]), explainsSet(form) else { return nil as Bool? }
            return true
        }
        capture("F07")
        try key(Key.returnKey, .maskCommand, name: "Command-Return on Parts")
        let alert = try awaitState("No split ZIP question") { panel(["Use Free Name"]) }
        let message = formText(alert).joined(separator: " ")
        try require(message.contains(name) && message.contains("Alpine prints (2).zip")
                    && !buttons(alert).contains("Move to Trash") && buttons(alert).contains("Cancel"),
                    "Unexpected split ZIP proposal")
        capture("F11")
        try require(try snapshot() == before, "The first question changed the folder")
        try key(Key.escape, name: "Escape (keep original name)")
        _ = try awaitState("The complete draft name was not selected after Escape") {
            guard panel(["Use Free Name"]) == nil, textFromFocus() == name,
                  let field = focused(), text(field, "AXSelectedText") == name else { return nil as Bool? }
            return true
        }
        guard let save = panel(["Create"]), explainsSet(save) else { throw Failure("No split ZIP summary on Save") }
        capture("F11-canceled")
        return ["draft":name, "selected":true, "untouched":true, "parts_and_save":true]
    }
    if useFreeName {
        let title = finish ? "F23 open a split ZIP with a large directory" :
            directory ? "F22 stop opening and F13 keep the complete set" : "F12 stop a split ZIP before publication"
        try step(title) {
            try key(Key.returnKey, .maskCommand, name: "Command-Return on Parts")
            let question = try awaitState("Missing the occupied opening file") { panel(["Use Free Name"]) }
            try require(formText(question).contains { $0.contains("Alpine prints (2).zip") },
                        "The proposal did not skip both occupied names")
            guard let useName = descendants(question).first(where: {
                text($0, "AXRole") == "AXButton" && label($0) == "Use Free Name"
            }) else { throw Failure("Missing the free name action") }
            keyLog.append("AXPress (Use Free Name)")
            try require(AXUIElementPerformAction(useName, "AXPress" as CFString) == .success, "Could not start writing")
            if directory {
                let outputs = [path("Alpine prints (2).z01"), path("Alpine prints (2).zip")]
                guard let document = archiveWindow(), let area = bounds(document) else { throw Failure("No document") }
                func state(_ node: AXUIElement) -> String? {
                    [text(node, "AXValue"), label(node)].compactMap { $0 }.first {
                        $0.hasPrefix("Writing ZIP") || $0.hasPrefix("Verifying ZIP") || $0.contains("Opening it")
                    }
                }
                let status = try awaitState("No creation status", timeout: 45, interval: 0.04) {
                    descendants(document).first { state($0) != nil }
                }
                // Cache only the elements. Reread their current values before
                // canceling the short automatic open.
                // The disabled outline omits AXSelected during the job.
                // Check the three row names and the Inspector's independent
                // summary and item names, then the live selection on return.
                let rows = archiveRows().filter { label($0).map(selected.contains) == true }
                let details = descendants(document).filter {
                    guard text($0, "AXRole") != "AXRow", let item = label($0) else { return false }
                    return selected.contains(item) || item == "3 Items"
                }
                let meter = try awaitState("No split ZIP progress", timeout: 10, interval: 0.05) {
                    descendants(document).first { node in
                        [label(node), text(node, "AXValue")].compactMap { $0 }.contains {
                            $0.contains(outputs[1].lastPathComponent) && $0.contains("Create")
                        }
                    }
                }
                _ = try awaitState("The split ZIP was never published", timeout: 240, interval: 0.02) {
                    files.fileExists(atPath: outputs[1].path) ? true : nil
                }
                let phase: String
                if finish {
                    _ = try awaitState("The newly created ZIP did not open", timeout: 90) {
                        guard sheets().isEmpty, windowTitle() == outputs[1].lastPathComponent,
                              shown(input), selectedArchiveLabels().isEmpty else { return nil as Bool? }
                        return formText(document).contains("110111") ? true : nil
                    }
                    capture("F23-large", frame: area)
                    phase = "opened"
                } else {
                    phase = try awaitState("Opening the split ZIP was not visible", timeout: 6, interval: 0.01) {
                        guard let line = state(status), line == "The archive was created. Opening it…" else { return nil as String? }
                        return line
                    }
                    let progress = [label(meter), text(meter, "AXValue")].compactMap { $0 }
                    keyLog.append(String(progress.joined(separator: " ").prefix(160)))
                    try require(progress.contains("Create “Alpine prints (2).zip” · Opening the new archive") &&
                                !progress.contains { $0.contains("%") }, "Opening was not indeterminate")
                    let remaining = rows.compactMap { label($0) }
                    let summary = details.compactMap { label($0) }
                    keyLog.append("Opening with " + summary.joined(separator: ", "))
                    try require(text(document, "AXTitle") == source.lastPathComponent && remaining == selected &&
                                selected.count == 3 && summary == ["3 Items"] + selected && state(status) == phase,
                                "Opening replaced the current workspace")
                    capture("F22", frame: area)
                    try key(47, .maskCommand, name: "Command-Period")
                    let result = try awaitState("Missing the creation report after canceling the open") {
                        panel(["Show in Finder"])
                    }
                    let detail = formText(result).joined(separator: " ")
                    capture("F13")
                    try require(detail.contains("was created") && detail.contains("was not opened") && detail.contains("canceled") &&
                                outputs.allSatisfy { detail.contains($0.lastPathComponent) }, "Incorrect retained files")
                    if reveal {
                        try pressFormButton("Show in Finder", on: result)
                        let (rect, observed) = try awaitState("Finder did not select both ZIP files") {
                            finderBatchSelection(project, outputs: outputs)
                        }
                        capture("F13-finder", frame: rect)
                        report["finder_selected"] = observed
                        _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
                    } else {
                        try pressFormButton("Done", on: result)
                    }
                    _ = try awaitState("The original selection was not restored") {
                        archiveHasKeyboard() && sheets().isEmpty && windowTitle() == source.lastPathComponent &&
                            selected.count == 3 && selectedArchiveLabels() == selected ? true : nil
                    }
                }
                let history = preferences.appendingPathComponent("activity.jsonl")
                guard let bytes = try? Data(contentsOf: history),
                      let record = try? JSONSerialization.jsonObject(with: bytes) as? [String: Any],
                      record["kind"] as? String == "create", record["outcome"] as? String == "completed",
                      let target = record["destination"] as? [String: String],
                      target["value"] == outputs[1].path.utf8.map({ String(format: "%02x", $0) }).joined()
                else { throw Failure("Missing the completed creation in Activity") }
                let after = try snapshot()
                try require(Set(after.keys) == Set(before.keys).union(outputs.map(\.lastPathComponent)) &&
                            before.allSatisfy { after[$0.key] == $0.value } && after[outputs[0].lastPathComponent]?.count == 33_554_432,
                            "The source files or published volumes changed")
                try require(try Data(contentsOf: source) == original, "The original archive changed")
                for file in outputs { try files.copyItem(at: file, to: output.appendingPathComponent(file.lastPathComponent)) }
                return ["phase": phase, "published": true, "originals": true, "selected": selectedArchiveLabels()]
            }
            let writing = try awaitState("The split ZIP was not writing", interval: 0.03) {
                guard let window = archiveWindow(), sheets().isEmpty else { return nil as String? }
                return formText(window).first { $0.hasPrefix("Writing ZIP") || $0.hasPrefix("Verifying ZIP") }
            }
            capture("F12")
            try key(47, .maskCommand, name: "Command-Period")
            _ = try awaitState("The creation never stopped") {
                guard let window = archiveWindow(), archiveHasKeyboard(), sheets().isEmpty,
                      formText(window).contains("New Archive canceled.") else { return nil as Bool? }
                return true
            }
            let history = preferences.appendingPathComponent("activity.jsonl")
            _ = try awaitState("Missing the canceled creation in Activity") {
                guard let bytes = try? Data(contentsOf: history),
                      let record = try? JSONSerialization.jsonObject(with: bytes) as? [String: Any],
                      record["kind"] as? String == "create", record["outcome"] as? String == "canceled",
                      let target = record["destination"] as? [String: String],
                      target["value"] == path("Alpine prints (2).zip").path.utf8.map({ String(format: "%02x", $0) }).joined()
                else { return nil as Bool? }
                return true
            }
            let restored = selectedArchiveLabels()
            capture("F12-stopped")
            try require(selected.count == 3 && restored == selected && windowTitle() == source.lastPathComponent,
                        "The original selection changed")
            try require(try snapshot() == before && Data(contentsOf: source) == original,
                        "The canceled creation changed existing files or left a new part")
            return ["stop": writing, "selected": restored, "originals": true, "published": false]
        }
        report["untouched"] = true
        return
    }
    try step("F11 recheck a late part and F23 open the new split ZIP") {
        let save = try awaitState("Missing Save") { panel(["Create"]) }
        try pressFormButton("Create", on: save) { panel(["Use Free Name"]) != nil }
        let prompt = try awaitState("No second question") { panel(["Use Free Name"]) }
        let bytes = Data("arrived after the question".utf8)
        try bytes.write(to: path(late), options: .withoutOverwriting)
        before[late] = bytes
        try pressFormButton("Use Free Name", on: prompt) {
            guard let second = panel(["Use Free Name"]) else { return false }
            let message = formText(second).joined(separator: " ")
            return message.contains(late) && message.contains(opened)
        }
        let question = try awaitState("Missing the revised name") { panel(["Use Free Name"]) }
        try require(try snapshot() == before, "The revised proposal wrote a file")
        capture("F11-rechecked")
        try pressFormButton("Use Free Name", on: question)
        _ = try awaitState("The published split ZIP did not open") {
            sheets().isEmpty && windowTitle() == opened && shown(input) && selectedArchiveLabels().isEmpty ? true : nil
        }
        let result = try snapshot()
        try require(Set(result.keys) == Set(before.keys).union([opened, other]) && result[other]?.count == 65536
                    && before.allSatisfy { result[$0.key] == $0.value }, "Unexpected split ZIP outputs or changes")
        capture("F23")
        try operation("Edit")
        _ = try awaitState("The new document did not start with a clean history") {
            let items = menuItems(of: menuBarItem("Edit"))
            return ["Undo", "Redo"].allSatisfy { action in
                items.contains { text($0, "AXTitle") == action && ["0", "false"].contains(text($0, "AXEnabled") ?? "") }
            } ? true : nil
        }
        guard let edit = menuBarItem("Edit"), let menu = children(edit).first, let rect = bounds(menu)
        else { throw Failure("Missing the Edit menu bounds") }
        capture("F23-history", frame: rect)
        try closeMenus()
        _ = try chooseInspectorPage("Information")
        _ = try awaitState("Information omitted the split ZIP companion") {
            guard let win = archiveWindow(), selectedArchiveLabels().isEmpty else { return nil as Bool? }
            let values = formText(win)
            return ["Volume files", other, "volume 2 (\(opened))"].allSatisfy { field in
                values.contains { $0.contains(field) }
            } ? true : nil
        }
        capture("F23-information")
        try key(Key.f, .maskCommand, name: "Command-F")
        _ = try awaitState("No toolbar search") { focusPlace() == "toolbar search" ? true : nil }
        try paste("Print", name: "search query")
        _ = try awaitState("Missing the query") { textFromFocus() == "Print" ? true : nil }
        try key(6, .maskCommand, name: "Command-Z (undo paste)")
        _ = try awaitState("The search field did not undo the paste") {
            guard focusPlace() == "toolbar search", let field = focused() else { return nil as Bool? }
            return (attribute(field, "AXValue") as? String) == "" ? true : nil
        }
        try key(6, [.maskCommand, .maskShift], name: "Shift-Command-Z (redo paste)")
        _ = try awaitState("The search field did not redo the paste") { textFromFocus() == "Print" ? true : nil }
        try require(try snapshot() == result, "The search commands changed the published files")
        return ["opening":opened, "companion":other, "selected":selectedArchiveLabels(),
                "originals":true, "information":true, "clean_history":true, "text_history":true]
    }
    try require(try Data(contentsOf: source) == original, "The original archive changed")
    report["untouched"] = true
}

// The preset draft must leave Projects and the document intact. Only F16
// writes an archive, with separate copies of the inputs in Prints.
func checkWorkspaceCreation() throws {
    let free = auditTool == "--workspace-create-free"
    let seed = #"""
    {"appearance":"light",
     "presets":[{"id":"0123456789abcdef","name":"Travel ZIP","value":{"version":1,"kind":"create","format":"zip"}}],
     "filters":[{"id":"a1","name":"Without logs","value":{"version":1,"include":"everything","exclude":{"name":{"test":"glob","value":"*.log"}}}}]}
    """#
    let source = try startFieldNotes(range: false, settingsOverride: free ? seed : nil)
    let original = try Data(contentsOf: source)
    let folder = fixtures.deletingLastPathComponent().appendingPathComponent("Projects", isDirectory: true)
    try sizeWorkflowDocument()
    let inputs = ["Alpine lake.tiff", "Blue hour.tiff", "First light.tiff", "Pine valley.tiff"]
    _ = try python("""
    import pathlib, subprocess, sys, tempfile, zipfile
    root = pathlib.Path(sys.argv[2])
    root.mkdir()
    with zipfile.ZipFile(sys.argv[1]) as archive, tempfile.TemporaryDirectory() as work:
        source = pathlib.Path(work) / "Image.png"
        for index, name in enumerate(sys.argv[3:]):
            member = sys.argv[3 + index % 3].replace(".tiff", ".png")
            source.write_bytes(archive.read("Illustrations/" + member))
            subprocess.run(["/usr/bin/sips", "-s", "format", "tiff", str(source), "--out", str(root / name)],
                           stdout=subprocess.DEVNULL, check=True)
    """, [source.path, folder.path] + inputs)
    func snapshot() throws -> [String: Data] {
        var result: [String: Data] = [:]
        for name in try FileManager.default.contentsOfDirectory(atPath: folder.path) where name != ".DS_Store" {
            result[name] = try Data(contentsOf: folder.appendingPathComponent(name))
        }
        return result
    }
    let before = try snapshot()
    try require(Set(before.keys) == Set(inputs), "Unexpected initial files")
    func panel(_ titles: Set<String>) -> AXUIElement? {
        let stack = sheets()
        return (stack.flatMap { children($0, "AXSheets") } + stack + children(appElement, "AXWindows")).first {
            !Set(buttons($0)).isDisjoint(with: titles)
        }
    }
    func enabled(_ name: String, on form: AXUIElement) -> Bool? {
        guard let item = descendants(form).first(where: { text($0, "AXRole") == "AXButton" && label($0) == name }),
              let value = text(item, "AXEnabled") else { return nil }
        return ["1", "true"].contains(value)
    }
    func brief() throws -> AXUIElement {
        try awaitState("Missing the short New Archive form") { panel(["More Options"]) }
    }
    func row(_ n: Int, on form: AXUIElement) throws -> AXUIElement {
        try awaitState("Missing control \(n)") {
            descendants(form).first { text($0, "AXIdentifier") == "row.\(n)" }
        }
    }
    func toggle(_ n: Int, on form: AXUIElement) throws {
        let control = try row(n, on: form)
        let result = AXUIElementPerformAction(control, "AXPress" as CFString)
        try require([.success, .cannotComplete, .invalidUIElement, .failure].contains(result), "Could not press \(n)")
        pause(0.35)
    }
    try step("F14 start with an empty input list and select four TIFF files") {
        try key(45, .maskCommand, name: "Command-N")
        let empty = try brief()
        try require(enabled("Create", on: empty) == false && enabled("Add Files…", on: empty) == true
                    && enabled("Add Folders…", on: empty) == true && enabled("Start Empty", on: empty) == true,
                    "No way to add files or create an empty archive")
        capture("F14")
        try pressFormButton("Add Files…", on: empty) { panel(["Open","Choose"]) != nil }
        pause(0.4)
        _ = try goTo(folder.appendingPathComponent(inputs[0]).path, name: inputs[0], then: "select the first TIFF")
        let picker = try awaitState("Missing Open") { panel(["Open","Choose"]) }
        try key(0, .maskCommand, name: "Command-A (four TIFF files)")
        try pressFormButton(buttons(picker).contains("Open") ? "Open" : "Choose", on: picker) {
            guard panel(["Open","Choose"]) == nil, let form = panel(["More Options"]) else { return false }
            return formText(form).contains { $0.contains("4 files, ") }
        }
        let short = try brief()
        let values = formText(short)
        try require(inputs.allSatisfy(values.contains) && values.contains("Projects") && values.contains("Projects.zip")
                    && textFromFocus() == "Projects.zip" && focused().flatMap { text($0, "AXSelectedText") } == "Projects.zip",
                    "The suggested name, destination, selection or file list did not match the inputs")
        capture("F15")
        return ["inputs": inputs]
    }
    if free {
        try step("F17 keep the short ZIP route and only the four supported pages in Free") {
            func checkEdition(_ form: AXUIElement) throws {
                let hidden = ["Password", "Save as Preset…", "Preset", "Travel ZIP", "Several parts", "Recovery data",
                              "Parts", "Protection", "A backup that can be repaired"]
                let values = Set(formText(form))
                try require(values.isDisjoint(with: hidden)
                            && !descendants(form).contains { text($0, "AXIdentifier") == "row.15" },
                            "The Free form offered a paid option")
            }
            let expanded = try brief()
            if buttons(expanded).contains("Add Files…") { try toggle(90, on: expanded) }
            let compact = try brief()
            try checkEdition(compact)
            try require(enabled("Create", on: compact) == true && formText(compact).contains("Projects.zip"),
                        "Free cannot create the proposed ZIP")
            capture("F17")
            try pressFormButton("More Options", on: compact) { panel(["Fewer Options"]) != nil }
            let files = try awaitState("Missing Files") { panel(["Fewer Options"]) }
            try checkEdition(files)
            try require(inputs.allSatisfy(formText(files).contains), "Free lost an input")
            for title in ["What is the archive for?", "Fast or small?", "Where does it go?"] {
                let page = try awaitState("Missing Continue") { panel(["Continue"]) }
                try pressFormButton("Continue", on: page) {
                    guard let next = panel(["Fewer Options"]) else { return false }
                    return formText(next).contains(title)
                }
                let next = try awaitState("The form closed") { panel(["Fewer Options"]) }
                try checkEdition(next)
                if title == "What is the archive for?" {
                    let small = try awaitState("No compact purpose in Free") {
                        descendants(next).first { text($0, "AXRole") == "AXRadioButton" && label($0) == "As small as possible" }
                    }
                    _ = AXUIElementPerformAction(small, "AXPress" as CFString)
                    _ = try awaitState("Free did not choose TAR with XZ") { formText(next).contains("TAR, XZ") ? true : nil }
                    capture("F17-purpose")
                }
            }
            let save = try awaitState("No Save step") { panel(["Fewer Options"]) }
            try require(formText(save).contains("Projects.tar.xz") && enabled("Create", on: save) == true,
                        "The supported TAR did not update the name")
            capture("F17-save")
            try pressFormButton("Cancel", on: save) { sheets().isEmpty && isSelected("Alpine lake.png") }
            try require(try snapshot() == before, "Cancel created a TAR or changed a TIFF")
            return ["free":true, "zip":true, "small":"Projects.tar.xz", "pages":4]
        }
        try step("L14 identify RAR in the direct download without offering a purchase") {
            for heading in ["File", "Edit", "Archive"] {
                try operation(heading)
                let titles = menuItems(of: menuBarItem(heading)).compactMap { text($0, "AXTitle") }
                let leaked = ["preset", "by filter", "Travel ZIP", "Without logs", "buy", "trial", "restore purchases"]
                try require(!titles.isEmpty && !titles.contains { title in
                    leaked.contains(where: title.localizedCaseInsensitiveContains)
                }, "Missing or unexpected commands in \(heading): \(titles)")
                try closeMenus()
            }
            let rar = fixtures.appendingPathComponent("Field Data.rar")
            let bytes = try Data(contentsOf: rar)
            try key(31, .maskCommand, name: "Command-O")
            let picker = try awaitState("Missing Open") { panel(["Open"]) }
            _ = try goTo(rar.path, name: "Field Data.rar", then: "select RAR")
            try pressFormButton("Open", on: picker) { panel(["About ArcForge Pro"]) != nil }
            let notice = try awaitState("No Pro explanation") { panel(["About ArcForge Pro"]) }
            let values = formText(notice).joined(separator: " ")
            try require(values.contains("The format of this file is RAR") && values.contains("opens with ArcForge Pro")
                        && !["trial","buy","damaged","restore purchases"].contains(where: values.localizedCaseInsensitiveContains),
                        "The RAR alert failed to distinguish the GitHub edition from the store")
            capture("L14")
            try key(Key.escape, name: "Escape (close the offer)")
            _ = try awaitState("Closing the offer lost the document") { sheets().isEmpty && isSelected("Alpine lake.png") ? true : nil }
            try require(try Data(contentsOf: rar) == bytes, "The restricted file changed")
            let file = preferences.appendingPathComponent("settings.json")
            let stored = try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: Any]
            let expected = try JSONSerialization.jsonObject(with: Data(seed.utf8)) as? [String: Any]
            for kind in ["presets", "filters"] {
                guard let items = expected?[kind] as? NSArray, items.count == 1,
                      let saved = stored?[kind] as? NSArray, items == saved else {
                    throw Failure("Free changed the stored \(kind)")
                }
            }
            try require(stored?["recent_archives"] != nil, "The settings file was never rewritten")
            return ["identified":"RAR","action":"About ArcForge Pro","unchanged":true,"retained":["presets","filters"]]
        }
        try require(try snapshot() == before && Data(contentsOf: source) == original, "The Free draft changed its inputs")
        report["untouched"] = true
        return
    }
    try step("F15 collapse the list and turn on password protection") {
        let short = try brief()
        if buttons(short).contains("Add Files…") { try toggle(90, on: short) }
        let form = try brief()
        try require(enabled("Create", on: form) == true && !buttons(form).contains("Add Files…"),
                    "The inputs did not collapse to a ready draft")
        capture("F01-ready")
        try toggle(40, on: form)
        return ["compact":true]
    }
    try step("F02 reject a mismatch and retain the first password during correction") {
        func secureFields(_ form: AXUIElement) -> [AXUIElement] {
            descendants(form).filter { text($0, "AXSubrole") == "AXSecureTextField" }
        }
        func enter(_ index: Int, _ value: String) throws {
            let field = try awaitState("Missing the secure fields") {
                guard let short = panel(["More Options"]) else { return nil as AXUIElement? }
                let fields = secureFields(short)
                return fields.count == 2 ? fields[index] : nil
            }
            guard let rect = bounds(field) else { throw Failure("No secure field bounds") }
            try clickArchive(CGPoint(x: rect.midX, y: rect.midY))
            try require(focused().map { CFEqual(field, $0) } == true, "Secure field did not take focus")
            try key(0, .maskCommand, name: "Command-A (secure field)")
            try type(value, name: "synthetic input")
        }
        try enter(0,"lake")
        try enter(1,"hill")
        let rejected = try brief()
        try require(enabled("Create", on: rejected) == false && formText(rejected).contains(where: {
            $0.contains("do not match") || $0.contains("not the same")
        }), "Password mismatch did not block Create with a reason")
        try require(!buttons(rejected).contains("Use 7z"), "ZIP can handle the corrected password")
        capture("F02")
        try enter(1,"lake")
        let corrected = try brief()
        try require(enabled("Create", on: corrected) == true && formText(corrected).contains("The passwords match."),
                    "Correcting the second password did not unlock Create")
        capture("F02-matched")
        try pressFormButton("More Options", on: corrected) { panel(["Fewer Options"]) != nil }
        return ["blocked":true, "corrected":true]
    }
    func control(_ role: String, _ name: String) throws -> AXUIElement {
        try awaitState("Missing \(name) in New Archive") {
            guard let form = panel(["Create", "Continue", "Save Preset"]) else { return nil as AXUIElement? }
            return descendants(form).first { text($0, "AXRole") == role && label($0) == name }
        }
    }
    func chooseOption(_ name: String, _ option: String) throws {
        let popup = try control("AXPopUpButton", name)
        AXUIElementSetMessagingTimeout(popup, 1)
        _ = AXUIElementPerformAction(popup, "AXPress" as CFString)
        let item = try awaitState("Missing \(option) for \(name)") {
            descendants(popup).first { text($0, "AXRole") == "AXMenuItem" && label($0) == option }
        }
        _ = AXUIElementPerformAction(item, "AXPress" as CFString)
    }
    // Check actual clipping separately from the contents of the AX tree.
    // The top of Save and its summary need not fit at the same time.
    func revealSummary(_ form: AXUIElement, containing needle: String) throws {
        guard foreground(), let sheet = bounds(form),
              let body = descendants(form).filter({ text($0, "AXRole") == "AXScrollArea" })
                .compactMap(bounds).filter({ sheet.intersects($0) }).max(by: { $0.width < $1.width })
        else { throw Failure("No scroll area in New Archive") }
        let visible = sheet.intersection(body)
        let point = CGPoint(x: visible.midX, y: visible.midY)
        guard !visible.isEmpty,
              let move = CGEvent(mouseEventSource: eventSource, mouseType: .mouseMoved,
                                 mouseCursorPosition: point, mouseButton: .left),
              let wheel = CGEvent(scrollWheelEvent2Source: eventSource, units: .pixel,
                                  wheelCount: 1, wheel1: -640, wheel2: 0, wheel3: 0)
        else { throw Failure("Cannot reach the summary in New Archive") }
        move.post(tap: .cghidEventTap)
        pause(0.2)
        wheel.location = point
        wheel.post(tap: .cghidEventTap)
        keyLog.append("Scroll to the summary")
        pause(0.45)
        _ = try awaitState("The summary did not fit in the viewport") {
            descendants(form).contains { node in
                guard text(node, "AXRole") == "AXStaticText",
                      text(node, "AXValue")?.contains(needle) == true, let rect = bounds(node) else { return false }
                return rect.height > 4 && visible.insetBy(dx: -1, dy: -1).contains(rect)
            } ? true : nil
        }
    }
    func verifySave() throws -> AXUIElement {
        try awaitState("Missing the archive draft with all its choices") {
            guard let page = panel(["Save as Preset…"]), enabled("Create", on: page) == true else { return nil as AXUIElement? }
            let values = formText(page)
            guard ["Where does it go?", "Projects.zip", "Projects", "Password"].allSatisfy(values.contains),
                  values.contains(where: { $0.hasPrefix("4 files, ") }),
                  values.contains(where: { $0.contains("25 MiB") && $0.contains("Open “Projects.zip”") }) else { return nil }
            return page
        }
    }
    for (scene,question) in [("F03","What goes into the archive?"),("F04","What is the archive for?"),
                             ("F05","Fast or small?"),("F06","Does it need a password?"),
                             ("F07-review","One file, or several parts?"),("F08","Where does it go?")] {
        try step("\(scene) \(question)") {
            let form = try awaitState("No \(question)") {
                guard let page = panel(["Fewer Options"]), formText(page).contains(question) else { return nil as AXUIElement? }
                return page
            }
            switch scene {
            case "F03":
                let names = formText(form)
                try require(inputs.allSatisfy(names.contains), "The assistant lost input names")
            case "F04":
                let purpose = try control("AXRadioButton","Send it to anyone")
                try require(text(purpose, "AXValue") == "1" && formText(form).contains("ZIP"),
                            "Unexpected default writer")
            case "F05":
                try toggle(22, on: form)
                let level = try control("AXSlider","Compression")
                try require(text(level, "AXValue") == "6" && formText(form).contains("ZIP64")
                            && formText(form).contains("ZIP write limits"), "Missing ZIP compression options")
            case "F06":
                let remember = try row(43, on: form)
                let visible = formText(form)
                try require(text(remember, "AXValue") == "0" && visible.contains("The passwords match.")
                            && visible.contains("ZIP cannot hide names. 7z and RAR can.")
                            && descendants(form).filter { text($0, "AXSubrole") == "AXSecureTextField" }.count == 2,
                            "Changing pages lost protection or selected Keychain")
            case "F07-review":
                let parts = try control("AXRadioButton", "Several parts")
                _ = AXUIElementPerformAction(parts, "AXPress" as CFString)
                try chooseOption("Size of a part", "Another size")
                let field = try control("AXTextField","Another size")
                guard let rect = bounds(field) else { throw Failure("No size field") }
                try clickArchive(CGPoint(x: rect.midX,y: rect.midY))
                try require(focused().map { CFEqual(field, $0) } == true, "Size did not take focus")
                try key(Key.right, .maskCommand, name: "Command-Right")
                try key(Key.left, [.maskCommand, .maskShift], name: "Command-Shift-Left")
                try paste("25 MiB", name: "part size")
                _ = try awaitState("Missing the entered size") { textFromFocus() == "25 MiB" ? true : nil }
                try key(Key.tab, name: "Tab (confirm size)")
                _ = try awaitState("Part size did not apply") {
                    let values = formText(form)
                    return values.contains("Parts of 25 MiB") && values.contains(where: { $0.contains("Open “Projects.zip”") }) ? true : nil
                }
                let kind = try control("AXPopUpButton", "Kind of parts")
                try require(text(kind, "AXValue") == "Split ZIP (.z01, .z02, .zip)", "Expected native ZIP parts")
            default: _ = try verifySave()
            }
            capture(scene)
            if scene == "F08" {
                try revealSummary(form, containing: "Protected with a password.")
                capture("F08-summary")
            }
            if scene == "F03" { try key(Key.returnKey, name: "Return (Purpose)") }
            else if scene != "F08" { try pressFormButton("Continue", on: form) }
            return ["page":question]
        }
    }
    try step("F09 cancel just the preset, then save the reusable choices") {
        for action in ["Cancel", "Escape", "Close", "Save"] {
            let save = try verifySave()
            try pressFormButton("Save as Preset…", on: save)
            let naming = try awaitState("Missing the focused name of the preset") {
                guard let form = panel(["Save Preset"]), let field = focused(),
                      label(field) == "Preset name", let name = text(field, "AXSelectedText"), !name.isEmpty,
                      text(field, "AXValue") == name else { return nil as AXUIElement? }
                return form
            }
            let values = formText(naming)
            let include = try row(74, on: naming)
            try require(text(include, "AXValue") == "0" && enabled("Create", on: naming) == nil
                        && values.contains(where: { $0.contains("ZIP") && $0.contains("25 MiB") })
                        && values.contains("The preset will ask for a password each time."),
                        "The preset hid its choices or exposed the underlying Create action")
            try paste("Print Delivery", name: "preset name")
            _ = try awaitState("The preset name did not change") { textFromFocus() == "Print Delivery" ? true : nil }
            if action == "Save" {
                capture("F09")
                try key(Key.returnKey, name: "Return (Save Preset)")
            } else if action == "Cancel" {
                try toggle(74, on: naming)
                _ = try awaitState("The destination switch did not turn on") {
                    descendants(naming).contains {
                        text($0, "AXIdentifier") == "row.74" && text($0, "AXValue") == "1"
                    } ? true : nil
                }
                try pressFormButton("Cancel", on: naming)
            } else if action == "Close" {
                try key(13, .maskCommand, name: "Command-W (Cancel preset)")
            } else {
                try key(Key.escape, name: "Escape (Cancel preset)")
            }
            let restored = try verifySave()
            try require(formText(restored).contains("Saved as “Print Delivery”.") == (action == "Save"),
                        "The preset was saved at the wrong time")
            try require(try snapshot() == before, "Saving the preset touched a source or created output")
        }
        return ["draft_retained":true,"saved":true]
    }
    try step("F10 keep the password and parts through Fewer Options and Show") {
        let save = try verifySave()
        try pressFormButton("Fewer Options", on: save)
        let compact = try brief()
        let values = formText(compact)
        try require(values.contains("The passwords match.") && values.contains("Projects.zip")
                    && values.contains(where: { $0.contains("Also set") && $0.contains("25 MiB") })
                    && enabled("Create", on: compact) == true && enabled("Show", on: compact) == true,
                    "The compact form lost the password or the parts summary")
        try revealSummary(compact, containing: "Also set")
        capture("F10")
        try pressFormButton("Show", on: compact)
        _ = try awaitState("Show did not return to Parts") {
            guard let form = panel(["Continue"]), formText(form).contains("One file, or several parts?"),
                  formText(form).contains("25 MiB") else { return nil as Bool? }
            return true
        }
        return ["protected":true,"part_mib":25,"show":"Parts"]
    }
    func move(_ action: String, to title: String) throws {
        let form = try awaitState("Missing \(action)") { panel([action]) }
        try pressFormButton(action, on: form) {
            guard let page = panel(["Fewer Options"]) else { return false }
            return formText(page).contains(title)
        }
    }
    func selectPurpose(_ name: String) throws {
        let button = try control("AXRadioButton", name)
        _ = AXUIElementPerformAction(button, "AXPress" as CFString)
        _ = try awaitState("The purpose did not change to \(name)") {
            guard let page = panel(["Fewer Options"]) else { return nil as Bool? }
            return descendants(page).contains {
                text($0, "AXRole") == "AXRadioButton" && label($0) == name && text($0, "AXValue") == "1"
            } ? true : nil
        }
    }
    try step("F18 refuse unprotected TAR and restore ZIP without retyping the password") {
        try move("Back", to: "Does it need a password?")
        try move("Back", to: "Fast or small?")
        try move("Back", to: "What is the archive for?")
        try selectPurpose("For Linux and servers")
        try move("Continue", to: "Fast or small?")
        try move("Continue", to: "Does it need a password?")
        let blocked = try awaitState("No return to ZIP") { panel(["Use ZIP"]) }
        try require(enabled("Create", on: blocked) == false && formText(blocked).contains(where: {
            $0.contains("TAR with Zstandard has no password.")
        }), "The incompatible format did not explain the missing protection")
        capture("F18")
        try pressFormButton("Use ZIP", on: blocked) {
            guard let page = panel(["Fewer Options"]) else { return false }
            return enabled("Create", on: page) == true && formText(page).contains("The passwords match.")
        }
        try move("Continue", to: "One file, or several parts?")
        let zip = try awaitState("Missing ZIP parts") { panel(["Use RAR"]) }
        try require(formText(zip).contains("Only RAR has recovery data.") && formText(zip).contains("Parts of 25 MiB"),
                    "ZIP lost the part size or offered recovery")
        return ["blocked":true, "restored":"ZIP", "protected":true]
    }
    try step("F19 review RAR 5 recovery and optional spare parts") {
        try move("Back", to: "Does it need a password?")
        try move("Back", to: "Fast or small?")
        try move("Back", to: "What is the archive for?")
        try selectPurpose("A backup that can be repaired")
        try move("Continue", to: "Fast or small?")
        try move("Continue", to: "Does it need a password?")
        try move("Continue", to: "One file, or several parts?")
        let parts = try awaitState("Missing RAR 5 parts") { panel(["Fewer Options"]) }
        let visible = formText(parts)
        let recovery = try control("AXPopUpButton", "Recovery data")
        let spares = try control("AXPopUpButton", "Spare parts")
        try require(visible.contains("RAR 5") && visible.contains("Parts of 25 MiB")
                    && text(recovery, "AXValue") == "5%" && text(spares, "AXValue") == "None"
                    && visible.contains(where: { $0.contains(".rev") }) && enabled("Create", on: parts) == true,
                    "Unexpected RAR version, size or recovery defaults")
        capture("F19")
        try chooseOption("Spare parts", "30% of the parts")
        _ = try awaitState("Choosing spare volumes did not update the plan") {
            guard let form = panel(["Fewer Options"]) else { return nil as Bool? }
            return formText(form).contains("30% of the parts") ? true : nil
        }
        try move("Continue", to: "Where does it go?")
        let save = try awaitState("Missing the RAR output") { panel(["Save as Preset…"]) }
        let summary = formText(save)
        try require(summary.contains("Projects.rar") && summary.contains(where: {
            $0.contains("30%") && $0.contains("5%") && $0.contains("25 MiB")
        }), "Save lost the RAR recovery or spare parts")
        try require(!summary.contains("Saved as “Print Delivery”.") && summary.contains("Keep these choices for other archives"),
                    "Save still identifies the RAR choices as the saved ZIP preset")
        try revealSummary(save, containing: "5% recovery data.")
        capture("F19-save")
        return ["recovery_percent":5, "spares_percent":30, "part_mib":25]
    }
    try key(Key.escape, name: "Escape (Cancel)")
    _ = try awaitState("Cancel did not restore the selection") { sheets().isEmpty && isSelected("Alpine lake.png") ? true : nil }
    try require(try snapshot() == before && Data(contentsOf: source) == original, "The draft changed an input")
    try step("F16 show why a fifth input is left out and write exactly the other four") {
        let prints = folder.deletingLastPathComponent().appendingPathComponent("Prints", isDirectory: true)
        let unreadable = "Fog.tiff"
        let omitted = prints.appendingPathComponent(unreadable)
        let output = prints.appendingPathComponent("Prints.zip")
        let manager = FileManager.default
        try manager.createDirectory(at: prints, withIntermediateDirectories: false)
        for (file, bytes) in before { try bytes.write(to: prints.appendingPathComponent(file)) }
        let fifth = try Data(contentsOf: folder.appendingPathComponent(inputs[1]))
        try fifth.write(to: omitted)
        try manager.setAttributes([.posixPermissions: 0], ofItemAtPath: omitted.path)
        defer { try? manager.setAttributes([.posixPermissions: 0o600], ofItemAtPath: omitted.path) }
        try require(!manager.isReadableFile(atPath: omitted.path), "The fifth TIFF is still readable")
        try key(45, .maskCommand, name: "Command-N")
        let empty = try brief()
        try pressFormButton("Add Files…", on: empty) { panel(["Open","Choose"]) != nil }
        pause(0.4)
        _ = try goTo(prints.appendingPathComponent(inputs[0]).path, name: inputs[0], then: "select a TIFF in Prints")
        let picker = try awaitState("Missing Open") { panel(["Open","Choose"]) }
        try key(0, .maskCommand, name: "Command-A (five TIFF files)")
        try pressFormButton(buttons(picker).contains("Open") ? "Open" : "Choose", on: picker) {
            panel(["Open","Choose"]) == nil && panel(["Create Anyway"]) != nil
        }
        let short = try brief()
        try pressFormButton("More Options", on: short) { panel(["Show Them"]) != nil }
        let review = try awaitState("No omitted input") { panel(["Show Them"]) }
        try pressFormButton("Show Them", on: review) {
            guard let page = panel(["Create Anyway"]) else { return false }
            let values = formText(page)
            return values.contains(unreadable) && values.contains { $0.contains("Could not be read") }
        }
        let files = try awaitState("No way to create the rest") { panel(["Create Anyway"]) }
        let visible = formText(files)
        try require(visible.contains("1 item cannot be packed.") && !inputs.contains(where: visible.contains)
                    && enabled("Create Anyway", on: files) == true && !manager.fileExists(atPath: output.path),
                    "The review did not isolate the unreadable file before writing")
        capture("F16")
        try pressFormButton("Create Anyway", on: files) { manager.fileExists(atPath: output.path) }
        _ = try awaitState("No report of the skipped TIFF") {
            (sheets() + children(appElement,"AXWindows")).first { item in
                formText(item).contains { $0.contains(unreadable) && $0.contains("could not be read") }
            }
        }
        capture("F16-result")
        try require(!manager.isReadableFile(atPath: omitted.path), "Creation changed the permissions of the excluded TIFF")
        try manager.setAttributes([.posixPermissions: 0o600], ofItemAtPath: omitted.path)
        try require(try Data(contentsOf: omitted) == fifth, "The excluded TIFF changed")
        _ = try python("""
        import pathlib, sys, zipfile
        output, original = map(pathlib.Path, sys.argv[1:3])
        names = sys.argv[3:]
        assert {file.name for file in output.parent.iterdir() if file.name != ".DS_Store"} == {*names, "Fog.tiff", output.name}
        with zipfile.ZipFile(output) as archive:
            assert sorted(archive.namelist()) == sorted(names)
            for name in names:
                assert archive.read(name) == (original / name).read_bytes() == (output.parent / name).read_bytes()
        """, [output.path,folder.path] + inputs)
        return ["omitted":unreadable, "written":inputs, "kept":true]
    }
    try require(try snapshot() == before && Data(contentsOf: source) == original, "The original fixtures changed")
    report["untouched"] = true
}

func checkWorkspaceBatch() throws {
    let source = try startFieldNotes(range: true)
    let original = try Data(contentsOf: source)
    let folder = fixtures.appendingPathComponent("Field exports", isDirectory: true)
    let readings = fixtures.appendingPathComponent("Field readings", isDirectory: true)
    let taken = ["Rain.txt", "Route.csv"]
    let names = taken + ["Lake.tsv", "Wind.log"]
    let outputs = names.map { folder.appendingPathComponent($0 + (taken.contains($0) ? " (1).zip" : ".zip")) }
    func input(_ name: String) -> URL {
        (taken.contains(name) ? folder : readings).appendingPathComponent(name)
    }
    func snapshot() throws -> [URL: Data] {
        var files: [URL: Data] = [:]
        for directory in [folder, readings] {
            for name in try FileManager.default.contentsOfDirectory(atPath: directory.path) where name != ".DS_Store" {
                let url = directory.appendingPathComponent(name)
                files[url] = try Data(contentsOf: url)
            }
        }
        return files
    }
    let initial = try snapshot()
    let originals = names.map(input) + taken.map { folder.appendingPathComponent($0 + ".zip") }
    try require(Set(initial.keys) == Set(originals), "Unexpected initial batch files")
    func panel(_ titles: Set<String>) -> AXUIElement? {
        let stack = sheets()
        let nested = stack.flatMap { children($0, "AXSheets") }
        return (nested + stack + children(appElement, "AXWindows")).first {
            !Set(buttons($0)).isDisjoint(with: titles)
        }
    }
    func each(_ form: AXUIElement) -> AXUIElement? {
        // The native NSSwitch exposes different roles across AppKit
        // releases. Match the form row identifier and its accessible name.
        let matches = descendants(form).filter { node in
            text(node, "AXIdentifier") == "row.62"
                && ["AXTitle", "AXDescription", "AXLabel"].contains {
                    text(node, $0) == "One archive for each item"
                }
        }
        return matches.count == 1 ? matches.first : nil
    }
    try step("F20 choose four inputs and one archive for each") {
        try key(45, .maskCommand, name: "Command-N")
        var count = 0
        let groups = taken.map { [$0] } + [Array(names.dropFirst(taken.count))]
        for group in groups {
            let name = group[0]
            let form = try awaitState("New Archive did not offer Add Files") { panel(["Add Files…"]) }
            try require(panel(["Choose", "Open"]) == nil, "A picker was already open before Add Files")
            try pressFormButton("Add Files…", on: form) {
                guard let picker = panel(["Choose", "Open"]) else { return false }
                return buttons(picker).contains("Cancel")
            }
            pause(0.4)
            let path = try goTo(input(name).path, name: name, then: "select \(name)")
            try require(path["path_shown"] as? Bool == true && path["field_closed"] as? Bool == true,
                        "The system picker did not resolve \(name)")
            let picker = try awaitState("Missing the Open button for \(name)") { panel(["Open", "Choose"]) }
            if group.count > 1 {
                // Field readings contains just these inputs. Select them
                // together in the panel. Go to Folder can highlight a
                // sibling in the current directory yet leave Open disabled.
                try require(group.allSatisfy { input($0).deletingLastPathComponent() == readings },
                            "Select All requires the isolated readings folder")
                try key(0, .maskCommand, name: "Command-A (Lake.tsv and Wind.log)")
            }
            count += group.count
            let expected = count == 1 ? "1 file, " : "\(count) files, "
            try pressFormButton(buttons(picker).contains("Open") ? "Open" : "Choose", on: picker) {
                guard panel(["Open", "Choose"]) == nil, let form = panel(["Create"]) else { return false }
                return descendants(form).contains { item in
                    ["AXDescription", "AXTitle", "AXValue"].contains { text(item, $0)?.contains(expected) == true }
                }
            }
        }
        let short = try awaitState("Missing New Archive") { panel(["More Options"]) }
        capture("F01", frame: bounds(short))
        func onPage(_ question: String) -> Bool {
            guard let form = panel(["Fewer Options"]), !buttons(form).contains("More Options") else { return false }
            return formText(form).contains(question)
        }
        try pressFormButton("More Options", on: short) { onPage("What goes into the archive?") }
        for question in ["What is the archive for?", "Fast or small?", "Does it need a password?",
                         "One file, or several parts?", "Where does it go?"] {
            let form = try awaitState("Missing the next assistant page") { panel(["Continue"]) }
            try pressFormButton("Continue", on: form) { onPage(question) }
        }
        let box = try awaitState("Missing One archive for each item") { panel(["Create"]).flatMap(each) }
        try require((attribute(box, "AXValue") as? NSNumber)?.boolValue == false, "Separate outputs already selected")
        let switched = AXUIElementPerformAction(box, "AXPress" as CFString)
        try require([.success, .cannotComplete, .invalidUIElement, .failure].contains(switched),
                    "Could not choose separate outputs (\(switched.rawValue))")
        let ready = try awaitState("The separate batch is not ready") {
            guard let form = panel(["Create"]), let box = each(form),
                  (attribute(box, "AXValue") as? NSNumber)?.boolValue == true else { return nil as AXUIElement? }
            return form
        }
        capture("F20", frame: bounds(ready))
        try pressFormButton("Create", on: ready) { panel(["Use Free Names"]) != nil }
        return ["inputs": names]
    }
    try step("F21 cancel both collisions, then take both free names at once") {
        func collisions() throws -> AXUIElement {
            let alert = try awaitState("Missing the two taken names") { panel(["Use Free Names"]) }
            let rows = formText(alert).joined(separator: "\n")
            try require(rows.contains("2 names are taken.") && taken.allSatisfy { rows.contains($0 + ".zip") },
                        "The alert omitted a taken name")
            try require(try snapshot() == initial, "Files changed before consent")
            return alert
        }
        let alert = try collisions()
        capture("F21", frame: bounds(alert))
        // The assistant and the nested sheet both have a Cancel button.
        // Some AppKit versions expose both under the same AX subtree.
        // Send Escape to the front sheet, never press the first match.
        try require(buttons(alert).contains("Cancel"), "No way to cancel the collision review")
        try key(Key.escape, name: "Escape (Cancel the collision review)")
        _ = try awaitState("The collision review stayed open after Escape") {
            panel(["Use Free Names"]) == nil ? true : nil
        }
        let save = try awaitState("Cancel did not return to Save with separate archives selected") {
            guard let form = panel(["Create"]), formText(form).contains("Where does it go?"),
                  let box = each(form), (attribute(box, "AXValue") as? NSNumber)?.boolValue == true
            else { return nil as AXUIElement? }
            return form
        }
        try require(try snapshot() == initial, "Cancel changed the batch directory")
        capture("F21-cancel", frame: bounds(save))
        try pressFormButton("Create", on: save) { panel(["Use Free Names"]) != nil }
        try pressFormButton("Use Free Names", on: try collisions()) { panel(["Use Free Names"]) == nil }
        return ["kept": taken.map { $0 + ".zip" }, "cancel_unchanged": true]
    }
    try step("F24 show all four completed ZIP files in Finder and retain the selection") {
        let (result, reported) = try awaitState("The batch did not report all four created files", timeout: 40) {
            () -> (AXUIElement, [String])? in
            guard let form = panel(["Show in Finder"]), buttons(form).contains("Done") else { return nil }
            let areas = descendants(form).filter { text($0, "AXRole") == "AXTextArea" }
            guard areas.count == 1, let value = text(areas[0], "AXValue"),
                  let files = reportedBatchFiles(value, outputs: outputs) else { return nil }
            return (form, files)
        }
        capture("F24", frame: bounds(result))
        try pressFormButton("Show in Finder", on: result)
        let (rect, observed) = try awaitState("Finder did not select exactly the four batch outputs") {
            finderBatchSelection(folder, outputs: outputs)
        }
        capture("F24-finder", frame: rect)
        report["finder_selected"] = observed
        _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
        _ = try awaitState("The original document or its selection changed") {
            guard let document = archiveWindow() else { return nil as Bool? }
            return archiveHasKeyboard() && sheets().isEmpty && windowTitle().contains(source.lastPathComponent)
                && ["Alpine lake.png", "Blue hour.png", "First light.png"].allSatisfy(isSelected)
                && children(document).contains(where: { label($0)?.hasPrefix("3 selected · ") == true }) ? true : nil
        }
        try require(try Data(contentsOf: source) == original, "Creating the batch changed the original ZIP")
        capture("F24-return")
        return ["selection_retained": true, "reported": reported]
    }
}

// Only inspect the new picker surface. A dismissible sheet or the
// toolbar's own Share button is not evidence that services were offered.
func sharingServicesVisible(_ frame: CGRect) throws -> Bool {
    let services: Set<String> = ["airdrop", "mail", "messages", "notes", "reminders",
                                 "add to notes", "add to photos", "freeform"]
    func offered(_ lines: [String]) -> Bool {
        let names = Set(lines.map { $0.lowercased().trimmingCharacters(in: .whitespacesAndNewlines) })
        return names.intersection(services).count >= 2
    }
    let windows = children(appElement, "AXWindows")
    let visible = windows.flatMap { descendants($0, limit: 900) }.compactMap { node -> String? in
        guard let rect = bounds(node), frame.contains(CGPoint(x: rect.midX, y: rect.midY)) else { return nil }
        return label(node) ?? text(node, "AXValue")
    }
    if offered(visible) { return true }
    // AppKit sometimes hosts the picker outside the window's AX tree.
    // Read only the picker pixels and keep recipient names out of the report.
    capture("I25-picker", frame: frame)
    let file = output.appendingPathComponent("I25-picker.png")
    guard let source = CGImageSourceCreateWithURL(file as CFURL, nil),
          let screenshot = CGImageSourceCreateImageAtIndex(source, 0, nil)
    else { throw Failure("Could not read the sharing picker capture") }
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    try VNImageRequestHandler(cgImage: screenshot, options: [:]).perform([request])
    return offered((request.results ?? []).compactMap { $0.topCandidates(1).first?.string })
}

// I25. Only press the toolbar item, never a service. The disposable Mac
// has no account. Record the picker geometry without listing recipients.
func dismissSystemSharing() throws -> [String: Any] {
    let names = ["Alpine lake.png", "Blue hour.png", "First light.png"]
    guard let owner = archiveWindow(), let area = bounds(owner),
          let toolbar = children(owner).first(where: { text($0, "AXRole") == "AXToolbar" }),
          let share = descendants(toolbar).first(where: {
              ["AXButton", "AXCheckBox", "AXRadioButton", "AXMenuButton", "AXPopUpButton"].contains(text($0, "AXRole") ?? "")
                  && ["Share", "Share the saved archive"].contains(label($0) ?? "")
                  && ["true", "1"].contains(text($0, "AXEnabled") ?? "")
          }),
          let button = bounds(share), names.allSatisfy(isSelected), selectedPage(appKitControls()) == "Overview" else {
        throw Failure("No enabled Share item above the selected range")
    }
    let before = screenWindows()
    keyLog.append("AXPress (toolbar Share)")
    let result = AXUIElementPerformAction(share, "AXPress" as CFString)
    // On macOS 27.3 AXPress returned attributeUnsupported with the picker
    // already visible. Never press twice. Require a new picker owned by
    // this process, its placement, system services and dismissal below.
    try require([.success, .cannotComplete, .attributeUnsupported].contains(result),
                "Share rejected AXPress (\(result.rawValue))")
    report["share_press_status"] = result.rawValue
    func pickerFrame(_ window: [String: Any]?) -> CGRect? {
        guard let window, window["pid"] as? Int == Int(application.processIdentifier),
              let spec = window["bounds"] as? [String: Any],
              let frame = CGRect(dictionaryRepresentation: spec as CFDictionary),
              frame.width >= 160, frame.height >= 80, area.intersects(frame),
              frame.minX <= button.midX, frame.maxX >= button.midX,
              frame.minY >= button.midY - 12, frame.minY <= button.maxY + 28 else { return nil }
        return frame
    }
    report["share_button_frame"] = [button.minX, button.minY, button.width, button.height]
    let picker = try awaitState("Share did not present a picker below its toolbar button") {
        let windows = screenWindows().filter { before[$0.key] == nil && $0.value["pid"] as? Int == Int(application.processIdentifier) }
        report["share_window_frames"] = windows.values.compactMap { $0["bounds"] as? [String: Any] }
        return windows.first { pickerFrame($0.value) != nil }?.key
    }
    // The services can finish loading while AX or Vision reads the
    // popover. Require the same anchored window throughout and repeat
    // the service check if its bounds changed during that read.
    func currentFrame() throws -> CGRect {
        guard foreground(), sheets().isEmpty, let frame = pickerFrame(screenWindows()[picker]) else {
            throw Failure("The sharing picker lost focus, closed or moved away from Share")
        }
        return frame
    }
    var stable: (CGRect, Bool)?
    for _ in 0..<3 {
        pause(0.5)
        let frame = try currentFrame()
        let offered = try sharingServicesVisible(frame)
        if try currentFrame() == frame {
            stable = (frame, offered)
            break
        }
    }
    guard let (frame, offered) = stable else { throw Failure("The sharing picker kept resizing") }
    capture("I25", frame: area.union(frame))
    try key(Key.escape, name: "Escape (dismiss Share)")
    _ = try awaitState("Dismissing Share changed the window, pane or selection") {
        guard screenWindows()[picker] == nil, let current = archiveWindow(), CFEqual(owner, current),
              archiveHasKeyboard(), sheets().isEmpty, selectedPage(appKitControls()) == "Overview",
              names.allSatisfy(isSelected) else { return nil as Bool? }
        return true
    }
    try require(offered, "The popover did not offer recognizable system sharing services")
    return ["dismissed": true, "system_services": offered, "selected": names, "inspector": "Overview"]
}

// Make a complete Quartz click only after the active document and
// the visible bounds of the intended archive target have been checked.
func clickArchive(_ point: CGPoint, flags: CGEventFlags = []) throws {
    let events = try [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp].map { kind in
        guard let event = CGEvent(mouseEventSource: eventSource, mouseType: kind,
                                  mouseCursorPosition: point, mouseButton: .left) else {
            throw Failure("No pointer event")
        }
        event.flags = flags
        event.setIntegerValueField(.mouseEventClickState, value: 1)
        return event
    }
    postModifiers(flags, down: true)
    for event in events { event.post(tap: .cghidEventTap); pause(0.08) }
    postModifiers(flags, down: false)
    pause(0.35)
}

func openProjectsPlan(in projects: URL = fixtures.appendingPathComponent("Projects", isDirectory: true)) throws -> AXUIElement {
    _ = try awaitState("Missing the folder panel") { sheet(withButton: ["Choose", "Open"]) }
    pause(0.4)
    _ = try goTo(projects.path, name: "Projects", then: "open Projects")
    let picker = try awaitState("Missing the test destination") {
        guard let panel = sheet(withButton: ["Choose", "Open"]), descendants(panel).contains(where: {
            text($0, "AXRole") == "AXPopUpButton" && [label($0), text($0, "AXValue")].contains("Projects")
        }) else { return nil as AXUIElement? }
        return panel
    }
    try pressFormButton(buttons(picker).contains("Choose") ? "Choose" : "Open", on: picker)
    return try awaitState("No extraction plan") { sheet(withButton: ["More Options"]) }
}

// Compare the plan by physical entry, including decisions for both
// existing files in Projects. Leave the outputs untouched.
func reviewSelectedOutputs(_ expected: [String], scene: String, selectedRows: Int? = nil) throws {
    let short = try openProjectsPlan()
    let count = selectedRows ?? expected.count
    let title = count == 1 ? "Extract 1 Selected Item" : "Extract \(count) Selected Items"
    let values = formText(short)
    try require(values.contains(title) && values.contains("Directly in “Projects”"),
                "Wrong selection or output in the extraction plan")
    capture(scene + "-plan")
    try pressFormButton("Show All…", on: short)
    let paths = try showExtractionPaths(expected, button: "Review Conflicts…", scene: scene + "-path")
    let entries = formText(paths).first { $0.hasPrefix("Destination\n") }?
        .components(separatedBy: "\n").filter { $0.contains("  (entry ") }
    try require(entries?.sorted() == expected.sorted(), "Wrong physical entries in the plan")
    try pressFormButton("Back", on: paths)
    let restored = try awaitState("Back did not restore the plan") { sheet(withButton: ["More Options"]) }
    try pressFormButton("Cancel", on: restored)
}

func contextMenu(at point: CGPoint, in owner: AXUIElement? = nil) -> AXUIElement? {
    var hit: AXUIElement?
    guard AXUIElementCopyElementAtPosition(owner ?? appElement, Float(point.x + 18), Float(point.y + 15), &hit) == .success,
          var current = hit else { return nil }
    for _ in 0..<4 {
        if text(current, "AXRole") == "AXMenu" && !children(current).isEmpty { return current }
        guard let parent = element(current, "AXParent") else { return nil }
        current = parent
    }
    return nil
}

// B13 and B14. All changes are confined to a pinned copy of the fixture.
// Finder must reveal the original file, even with an archive member selected.
func checkWorkspaceFiles() throws {
    let project = fixtures.deletingLastPathComponent().appendingPathComponent("Projects", isDirectory: true)
    try FileManager.default.createDirectory(at: project, withIntermediateDirectories: false)
    let source = try startFieldNotes(range: false, project: project)
    let before = try Data(contentsOf: source)
    let extra = project.appendingPathComponent("Letters.zip")
    let letter = try Data(contentsOf: fixtures.appendingPathComponent("Delivery.zip"))
    try sizeWorkflowDocument()
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("No document") }
    report["input"] = "Quartz Control-click and keyboard input with AppKit accessibility actions"
    report["window_points"] = [area.width, area.height]
    let name = source.lastPathComponent
    let image = "Alpine lake.png"
    let reveal = "Reveal in Finder"
    let folderCommands = [reveal, "Refresh Folder", "Unpin Folder"]
    let moves = ["Rename Archive…", "Move to Trash"]
    let fileCommands = [reveal, "Show Archive Info"] + moves
    func row(_ title: String) -> AXUIElement? {
        guard let tree = filesTree() else { return nil }
        return descendants(tree).first {
            text($0, "AXRole") == "AXRow" && label($0)?.hasPrefix(title) == true
        }
    }
    func choose(_ title: String, on target: String, scene: String? = nil) throws {
        guard active(win), sheets().isEmpty, let tree = filesTree().flatMap(bounds),
              let rect = row(target).flatMap(bounds) else { throw Failure("No Files row for \(target)") }
        let point = CGPoint(x: rect.minX + 68, y: rect.midY)
        try require(tree.contains(point) && rect.contains(point), "Control-click would miss \(target)")
        keyLog.append("Control-click \(target)")
        try clickArchive(point, flags: .maskControl)
        let menu = try awaitState("No native menu for \(target)", timeout: 4) { contextMenu(at: point) }
        let enabled = children(menu).filter { ["1", "true"].contains(text($0, "AXEnabled") ?? "") }
        let titles = enabled.compactMap { text($0, "AXTitle") }
        let folder = target == "Projects"
        let required = folder ? folderCommands : fileCommands
        let excluded = folder ? moves + ["Show Archive Info"] : ["Unpin Folder", "Refresh Folder", "Open Archive"]
        guard required.allSatisfy(titles.contains), excluded.allSatisfy({ !titles.contains($0) }),
              let item = enabled.first(where: { text($0, "AXTitle") == title }) else {
            throw Failure("Wrong Files menu for \(target) or missing \(title): \(titles)")
        }
        if let scene { capture(scene, frame: area) }
        let result = AXUIElementPerformAction(item, "AXPress" as CFString)
        if title == "Refresh Folder" {
            try require(result == .success, "Refresh Folder did not accept AXPress")
        }
        _ = try awaitState("Menu remained open after \(title)") { contextMenu(at: point) == nil ? true : nil }
    }
    func unchanged() throws {
        try require(try Data(contentsOf: source) == before && Data(contentsOf: extra) == letter,
                    "The files in Projects changed")
    }
    func revealInFinder(_ target: URL) throws -> [String] {
        try choose(reveal, on: target.lastPathComponent)
        let (_, selected) = try awaitState("Finder did not select \(target.lastPathComponent)") {
            finderBatchSelection(target.deletingLastPathComponent(), outputs: [target])
        }
        _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
        _ = try awaitState("Returning from Finder lost the selected member") {
            active(win) && selectedArchiveLabels() == [image] ? true : nil
        }
        return selected
    }
    if auditTool == "--workspace-trash" {
        try checkWorkspaceTrash(source, before, win, area, row:row, choose:choose)
        return
    }
    try step("B13 refresh the pinned folder and preserve the archive selection") {
        try choose("Expand Folder", on: "Projects")
        _ = try awaitState("The open archive did not appear in Projects") { row(name) }
        try require(row("Letters.zip") == nil, "The extra file was already listed")
        try letter.write(to: extra, options: .withoutOverwriting)
        try choose("Refresh Folder", on: "Projects", scene: "B13")
        _ = try awaitState("Refresh lost the selection or did not list the new archive") {
            row("Letters.zip") != nil && row(name) != nil && selectedArchiveLabels() == [image] ? true : nil
        }
        try unchanged()
        let selected = try revealInFinder(project)
        return ["appeared": "Letters.zip", "selection": selectedArchiveLabels(), "finder": selected]
    }
    try step("B14 reveal the whole ZIP and then show Archive Info") {
        let selected = try revealInFinder(source)
        try choose("Show Archive Info", on: name, scene: "B14")
        _ = try awaitState("Archive Info did not clear the selected member") {
            selectedArchiveLabels().isEmpty && formText(win).contains("Archive info") && shown(image) ? true : nil
        }
        capture("B14-info", frame: area)
        try unchanged()
        return ["finder": selected, "selection": selectedArchiveLabels()]
    }
    try step("B14 cancel both whole-file actions before losing a staged deletion") {
        try clickArchiveRow(image)
        _ = try awaitState("Could not select the image") {
            archiveHasKeyboard() && selectedArchiveLabels() == [image] ? true : nil
        }
        try key(Key.backspace, name: "Delete")
        func staged() -> Bool { !shown(image) && shown("Blue hour.png") && formText(win).contains("1 pending deletion") }
        _ = try awaitState("Delete did not stage one removal") { staged() ? true : nil }
        for title in moves {
            try choose(title, on: name)
            let question = try awaitState("\(title) bypassed the save question") {
                sheet(withButton: ["Save"])
            }
            try require(formText(question).contains { $0.contains("save the changes") && $0.contains(name) },
                        "The question did not name the ZIP")
            if title == moves[0] { capture("B14-save", frame: area) }
            try pressFormButton("Cancel", on: question)
            _ = try awaitState("\(title) lost the staged change") {
                active(win) && sheets().isEmpty && staged() && row(name) != nil ? true : nil
            }
            try unchanged()
        }
        try key(6, .maskCommand, name: "Command-Z")
        _ = try awaitState("Undo did not restore the member") {
            shown(image) && !formText(win).contains("1 pending deletion") ? true : nil
        }
        return ["canceled": moves, "restored": image]
    }
    try step("B13 unpin Projects without moving the folder or closing its archive") {
        try choose("Unpin Folder", on: "Projects")
        _ = try awaitState("Unpin left the folder visible or closed its archive") {
            row("Projects") == nil && row(name) == nil && row("Letters.zip") == nil &&
                active(win) && shown(image) && windowTitle().hasPrefix(name) ? true : nil
        }
        try unchanged()
        capture("B13-unpinned", frame: area)
        return ["unpinned": "Projects", "intact": [name, "Letters.zip"]]
    }
    report["untouched"] = true
}

func openInDefaultApp(_ name: String) throws {
    _ = try awaitState("The row to open is not selected") {
        sheets().isEmpty && archiveHasKeyboard() && selectedArchiveLabels() == [name] ? true : nil
    }
    guard let win = archiveWindow(), active(win),
          let row = archiveRows().first(where: { label($0) == name }), let rect = bounds(row),
          let list = contentsList().flatMap(bounds) else { throw Failure("No row to open") }
    let point = CGPoint(x: rect.minX + 85, y: rect.midY)
    try require(rect.contains(point) && list.contains(point), "The row to open moved")
    try clickArchive(point, flags: .maskControl)
    let item = try awaitState("Missing Open in Default App") {
        contextMenu(at: point).flatMap { menu in
            children(menu).first {
                text($0, "AXTitle") == "Open in Default App" && ["1", "true"].contains(text($0, "AXEnabled") ?? "")
            }
        }
    }
    keyLog.append("AXPress (Open in Default App)")
    _ = AXUIElementPerformAction(item, "AXPress" as CFString)
}

func askToOpenDecrypted(_ name: String) throws -> AXUIElement {
    try openInDefaultApp(name)
    return try awaitState("The decrypted copy needs a warning with Cancel as the default") {
        guard let dialog = sheet(withButton: ["Open Copy"]),
              let primary = element(dialog, "AXDefaultButton"), label(primary) == "Cancel" else {
            return nil as AXUIElement?
        }
        let words = formText(dialog).joined(separator: " ")
        return words.contains("Decrypted Copy") && words.contains("unencrypted working copy")
            && words.contains("recent items") && !words.contains(name) ? dialog : nil
    }
}

// G10. Exercise the real default editor on a public image. The editor
// must receive only the working copy in this run's private directory.
func checkWorkspacePhoto() throws {
    guard disposableWorkspaceReplay(), let temporary = environment["TMPDIR"],
          URL(fileURLWithPath: temporary).lastPathComponent.hasPrefix("recovery.") else {
        throw Failure("Use a fresh G10 guest")
    }
    let scratch = URL(fileURLWithPath: temporary).resolvingSymlinksInPath()
    let source = try startFieldNotes(range: false)
    report["input"] = "Quartz and AppKit accessibility actions in ArcForge and Preview"
    let original = try Data(contentsOf: source)
    let name = "Blue hour.png", member = "Illustrations/" + name
    let before = scratch.appendingPathComponent("Original.zip")
    try original.write(to: before, options: .withoutOverwriting)
    try sizeWorkflowDocument()
    try clickArchiveRow(name)
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("No document") }
    func image(_ data: Data, width: Int, height: Int) -> Bool {
        guard let bitmap = NSBitmapImageRep(data: data) else { return false }
        return bitmap.pixelsWide == width && bitmap.pixelsHigh == height
    }
    func edited() -> Bool {
        if let edited = text(win, "AXEdited") { return ["true", "1"].contains(edited) }
        return text(win, "AXTitle")?.hasSuffix(" – Edited") == true || formText(win).contains("Edited")
    }
    try step("G10 accept a rotation from Preview and verify the saved ZIP") {
        try openInDefaultApp(name)
        func document() -> URL? {
            guard let editor = NSWorkspace.shared.frontmostApplication, editor.bundleIdentifier == "com.apple.Preview",
                  let window = element(AXUIElementCreateApplication(editor.processIdentifier), "AXFocusedWindow"),
                  let url = text(window, "AXDocument").flatMap(URL.init(string:)), url.isFileURL,
                  url.lastPathComponent == name else { return nil }
            let copy = url.resolvingSymlinksInPath()
            return copy.path.hasPrefix(scratch.path + "/arcforge-") ? copy : nil
        }
        let copy = try awaitState("Preview did not open the private working file", timeout: 25) { document() }
        try require(image(try Data(contentsOf: copy), width: 180, height: 160), "Unexpected photo dimensions")
        _ = try python("""
        import pathlib, sys, zipfile
        with zipfile.ZipFile(sys.argv[1]) as archive:
            assert archive.read(sys.argv[2]) == pathlib.Path(sys.argv[3]).read_bytes()
        """, [before.path, member, copy.path])
        for (code, action) in [(CGKeyCode(37), "Rotate Left"), (Key.s, "Save"), (Key.w, "Close")] {
            try require(document() == copy, "Preview changed the selected document")
            keyLog.append("Preview " + action)
            try post(code, .maskCommand, toArcForge: false)
            pause(0.35)
            if code == Key.s {
                _ = try awaitState("Preview did not save the rotation") {
                    guard let saved = try? Data(contentsOf: copy) else { return nil as Bool? }
                    return image(saved, width: 160, height: 180) ? true : nil
                }
            }
        }
        _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
        let changed = try awaitState("The editor did not report the saved change", timeout: 25) {
            sheet(withButton: ["Not Now"])
        }
        let message = formText(changed).joined(separator: " ")
        try require(message.contains(name) && message.contains(source.lastPathComponent)
                    && Set(buttons(changed)) == ["Update", "Stop Watching", "Not Now", "Cancel"],
                    "Missing the photo, owner or editor choices")
        let revision = try Data(contentsOf: copy)
        try require(image(revision, width: 160, height: 180), "The saved photo changed after Close")
        let expected = scratch.appendingPathComponent("Rotated.png")
        try revision.write(to: expected, options: .withoutOverwriting)
        try require(try Data(contentsOf: source) == original, "The ZIP changed before Update")
        pause(0.5)
        capture("G10-preview", frame: area)
        try pressFormButton("Update", on: changed)
        _ = try awaitState("Update did not stage the photo") {
            active(win) && sheets().isEmpty && edited() ? true : nil
        }
        try require(try Data(contentsOf: source) == original, "Update wrote the ZIP before Save")
        let staged = name + ", Replacement from disk, written when you save"
        try require(selectedArchiveLabels() == [staged], "Expected the selected photo to announce its pending replacement")
        try key(Key.s, .maskCommand, name: "Command-S (save the edited photo)")
        _ = try awaitState("The photo did not reach the archive") {
            active(win) && sheets().isEmpty && !edited() && (try? Data(contentsOf: source)) != original ? true : nil
        }
        let count = try python("""
        import pathlib, sys, zipfile
        with zipfile.ZipFile(sys.argv[1]) as before, zipfile.ZipFile(sys.argv[2]) as after:
            member = sys.argv[3]
            edited = pathlib.Path(sys.argv[4]).read_bytes()
            assert before.namelist() == after.namelist() and len(after.namelist()) == len(set(after.namelist())) == 89
            assert before.read(member) != edited and after.read(member) == edited
            for name in before.namelist():
                if name != member:
                    assert before.read(name) == after.read(name)
            print(len(after.namelist()))
        """, [before.path, source.path, member, expected.path])
        try require(count == "89", "Incorrect saved ZIP")
        if !shown(name) {
            try clickArchiveRow("Illustrations", disclosure: true)
        }
        try clickArchiveRow(name)
        _ = try awaitState("The saved entry is not selected in the same document") {
            active(win) && sheets().isEmpty && selectedArchiveLabels() == [name] && !edited() ? true : nil
        }
        // Keep the row tooltip away from the saved image.
        let title = CGPoint(x: area.midX, y: area.minY + 45)
        CGEvent(mouseEventSource: eventSource, mouseType: .mouseMoved, mouseCursorPosition: title, mouseButton: .left)?
            .post(tap: .cghidEventTap)
        pause(0.8)
        capture("G10-saved-photo", frame: area)
        try require(frames == ["G10-preview", "G10-saved-photo"], "Missing G10 frames")
        return ["member": member, "before": [180, 160], "after": [160, 180], "saved_bytes": revision.count,
                "members": 89, "unchanged": 88, "staged_before_save": true]
    }
}

// N08. Use only a public RAR fixture inside a fresh disposable desktop.
// Let TextEdit save the real handoff and require the exact copy after Cancel.
func checkWorkspacePrivateQuit() throws {
    let source = fixtures.appendingPathComponent("Private.rar")
    let name = "hello.txt"
    let original = try Data(contentsOf: source)
    let manager = FileManager.default
    let final = fixtures.appendingPathComponent("Kept.txt")
    guard disposableWorkspaceReplay(), let temporary = environment["TMPDIR"],
          URL(fileURLWithPath: temporary).lastPathComponent.hasPrefix("recovery."),
          !manager.fileExists(atPath: final.path) else { throw Failure("Use a fresh N08 guest") }
    let scratch = URL(fileURLWithPath: temporary).resolvingSymlinksInPath()
    let saved = "A revised public sample.\n"
    try manager.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(#"{"appearance":"light"}"#.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz and AppKit accessibility actions in ArcForge and TextEdit"
    report["fixture"] = source.lastPathComponent
    report["appearance"] = "light"
    try start(source, showing: [name])
    try sizeWorkflowDocument()
    try clickArchiveRow(name)
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("No document") }
    try step("N08 cancel Save, cancel Quit and keep a changed decrypted copy") {
        let prompt = try askToOpenDecrypted(name)
        try pressFormButton("Open Copy", on: prompt)
        _ = try awaitState("Expected the public fixture password field") {
            guard sheet(withButton: ["OK"]) != nil, let field = focused(),
                  text(field, "AXSubrole") == "AXSecureTextField" else { return nil as Bool? }
            return true
        }
        try type("password", name: "public RAR fixture password")
        try key(Key.returnKey, name: "Return (Open Copy)")
        func editedDocument() -> URL? {
            guard let editor = NSWorkspace.shared.frontmostApplication, editor.bundleIdentifier == "com.apple.TextEdit",
                  let window = element(AXUIElementCreateApplication(editor.processIdentifier), "AXFocusedWindow"),
                  let url = text(window, "AXDocument").flatMap(URL.init(string:)), url.isFileURL,
                  url.lastPathComponent == name else { return nil }
            let copy = url.resolvingSymlinksInPath()
            return copy.path.hasPrefix(scratch.path + "/arcforge-") ? copy : nil
        }
        let copy = try awaitState("TextEdit did not open the private working file", timeout: 25) { editedDocument() }
        try require(try Data(contentsOf: copy) == Data("Hello, RAR 5.0 fixture world.\n".utf8),
                    "TextEdit received the wrong file")
        NSPasteboard.general.clearContents()
        try require(NSPasteboard.general.setString(saved, forType: .string), "Could not prepare the public edit")
        for (code, action) in [(CGKeyCode(0), "Select All"), (Key.v, "Paste"), (Key.s, "Save"), (Key.w, "Close")] {
            try require(editedDocument() == copy, "TextEdit changed the selected document")
            keyLog.append("TextEdit " + action)
            try post(code, .maskCommand, toArcForge: false)
            pause(0.35)
            if code == Key.s {
                _ = try awaitState("TextEdit did not save the changed copy") {
                    (try? Data(contentsOf: copy)) == Data(saved.utf8) ? true : nil
                }
            }
        }
        _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
        func returned() throws {
            _ = try awaitState("The protected archive did not regain focus") {
                active(win) && sheets().isEmpty && selectedArchiveLabels() == [name] ? true : nil
            }
        }
        // Settle the ordinary editor notification before requesting Quit.
        // A later Cancel must leave that exact version available.
        let changed = try awaitState("The editor did not report the saved change", timeout: 25) {
            sheet(withButton: ["Not Now"])
        }
        let notice = formText(changed).joined(separator: " ")
        try require(notice.contains("a decrypted file from “Private.rar”") && !notice.contains(name)
                    && !buttons(changed).contains("Update in Archive"), "The read-only change exposed the filename or offered an update")
        capture("N08-change", frame: area)
        try pressFormButton("Not Now", on: changed)
        try returned()
        func question() throws -> AXUIElement {
            try awaitState("Missing the archive-only decrypted file question") {
                guard let alert = sheet(withButton: ["Keep…"]),
                      let primary = element(alert, "AXDefaultButton"), label(primary) == "Keep…",
                      Set(buttons(alert)) == ["Keep…", "Delete", "Cancel"] else { return nil as AXUIElement? }
                let message = formText(alert).joined(separator: " ")
                return message.contains("a decrypted file from “Private.rar”") && !message.contains(name)
                    && !message.contains(copy.path) ? alert : nil
            }
        }
        func keep(_ alert: AXUIElement) throws -> AXUIElement {
            try pressFormButton("Keep…", on: alert) { sheet(withButton: ["Save"]) != nil }
            return try awaitState("Expected the Save panel") { sheet(withButton: ["Save"]) }
        }
        try key(Key.q, .maskCommand, name: "Command-Q")
        let first = try question()
        capture("N08", frame: area)
        _ = try keep(first)
        try key(Key.escape, name: "Escape (Cancel Save)")
        _ = try question()
        try key(Key.escape, name: "Escape (Cancel Quit)")
        try returned()
        try require(try Data(contentsOf: copy) == Data(saved.utf8) && !manager.fileExists(atPath: final.path),
                    "Cancel disposed of the edit or wrote the destination")
        try key(Key.q, .maskCommand, name: "Command-Q again")
        let panel = try keep(question())
        _ = try awaitState("The Save panel chose an unexpected directory") {
            descendants(panel).contains { node in
                text(node, "AXRole") == "AXPopUpButton" &&
                    [label(node), text(node, "AXValue")].contains(fixtures.lastPathComponent)
            } ? true : nil
        }
        try replaceField("Kept")
        try key(Key.returnKey, name: "Return (Save)")
        _ = try awaitState("Keep did not complete Quit") { application.isRunning ? nil : true }
        try require(try Data(contentsOf: final) == Data(saved.utf8) && !manager.fileExists(atPath: copy.path)
                    && Data(contentsOf: source) == original, "Keep changed the source, lost the edit or left the copy")
        return ["archive_only":true, "kept_after_cancel":true, "saved":final.lastPathComponent,
                "saved_bytes":saved.utf8.count, "private_copy_removed":true]
    }
    report["untouched"] = true
}

// Control-click acts on the range when the pointer is over one of its
// rows. Moving outside the range temporarily targets just the other row.
func checkWorkspaceContext() throws {
    let source = try startFieldNotes(range: false)
    let before = try Data(contentsOf: source)
    try sizeWorkflowDocument()
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("No document") }
    report["input"] = "Quartz Control-click and keyboard input with AppKit accessibility actions"
    report["window_points"] = [area.width, area.height]
    let images = ["Alpine lake.png", "Blue hour.png", "First light.png"]
    var anchor: CGPoint?
    func popup() -> AXUIElement? {
        anchor.flatMap { contextMenu(at:$0) }
    }
    func open(_ name: String?, scene: String) throws -> AXUIElement {
        guard active(win), sheets().isEmpty, popup() == nil,
              let list = contentsList().flatMap(bounds) else { throw Failure("No active archive list") }
        let point: CGPoint
        if let name {
            guard let row = archiveRows().first(where: { label($0) == name }),
                  let rect = bounds(row) else { throw Failure("No visible \(name)") }
            point = CGPoint(x: rect.minX + 85, y: rect.midY)
        } else {
            let last = archiveRows().compactMap(bounds).map(\.maxY).max() ?? list.maxY
            point = CGPoint(x: list.minX + 85, y: last + 32)
        }
        try require(list.contains(point), "Control-click would miss the archive")
        anchor = point
        keyLog.append("Control-click \(name ?? "below the last row")")
        try clickArchive(point, flags: .maskControl)
        let menu = try awaitState("No native context menu in \(scene)", timeout: 4) { popup() }
        capture(scene, frame: area)
        return menu
    }
    func command(_ title: String, _ menu: AXUIElement) -> AXUIElement? {
        children(menu).first { text($0, "AXTitle") == title && ["1", "true"].contains(text($0, "AXEnabled") ?? "") }
    }
    func returned(_ selected: [String]) throws {
        _ = try awaitState("The menu did not return to the same selection and lead") {
            guard popup() == nil, active(win), sheets().isEmpty, focusPlace() == "archive list",
                  selectedArchiveLabels() == selected else { return nil as Bool? }
            return selected.isEmpty || focused().flatMap(label) == selected.last ? true : nil
        }
    }
    try step("B03 dismiss View with a different layout highlighted") {
        let layouts = ["as List", "as Outline", "as Columns", "as Icons", "as Flat List"]
        func checked() -> [String] {
            let menu = marks(menuItems(of: menuBarItem("View")))
            return layouts.filter { menu[$0] == "\u{2713}" }
        }
        let original = rowOrder()
        try operation("View")
        // The pointer can already be over a later command when View opens.
        // AppKit stops at the last command. Follow the actual highlight and
        // wait for each move before sending another arrow.
        func commands() -> [AXUIElement] { menuItems(of: menuBarItem("View")) }
        let titles = try awaitState("View did not expose the Icons command") {
            guard let menu = menuBarItem("View").flatMap({ children($0).first }),
                  command("as Icons", menu) != nil else { return nil as [String]? }
            return children(menu).compactMap { text($0, "AXTitle") }
        }
        guard let target = titles.firstIndex(of: "as Icons") else { throw Failure("No Icons layout") }
        var current = highlighted(commands())
        for _ in titles {
            if current == "as Icons" { break }
            let up = (current.flatMap { titles.firstIndex(of: $0) } ?? -1) > target
            try key(up ? Key.up : Key.down, name: up ? "Up in View" : "Down in View")
            let previous = current
            current = try awaitState("View did not move from \(previous ?? "the menu bar")", timeout: 3) {
                guard let next = highlighted(commands()), next != previous else { return nil as String? }
                return next
            }
        }
        try require(highlighted(commands()) == "as Icons", "View did not highlight the Icons layout")
        let chosen = checked()
        try require(chosen == ["as Outline"], "The active layout was not the sole checked layout")
        guard let menu = menuBarItem("View").flatMap({ children($0).first }), let box = bounds(menu) else {
            throw Failure("No View menu bounds")
        }
        capture("B03", frame: box)
        try key(Key.escape, name: "Escape (View)")
        try returned([images[0]])
        try require(highlighted(menuBarItems()) == nil && rowOrder() == original && checked() == chosen,
                    "Escape changed the view or left the menu open")
        return ["checked": chosen, "selection": selectedArchiveLabels()]
    }
    try step("B16 dismiss a file menu without opening or extracting") {
        let menu = try open(images[0], scene: "B16")
        let titles = ["Open as Archive", "Preview", "Extract Selected…"]
        try require(titles.allSatisfy { command($0, menu) != nil }, "Missing single-file commands")
        try key(Key.escape, name: "Escape (file menu)")
        try returned([images[0]])
        return ["commands": titles, "selection": selectedArchiveLabels()]
    }
    try step("B17 distinguish a selected row from an item outside the range") {
        for _ in 0..<2 { try key(Key.down, .maskShift, name: "Shift-Down") }
        try returned(images)
        let other = try open("README.txt", scene: "B17-other")
        try require(command("Preview", other) != nil && command("Extract Selected…", other) != nil,
                    "No single-file menu for the other row")
        try key(Key.escape, name: "Escape (other file)")
        try returned(images)
        let menu = try open(images[1], scene: "B17")
        guard command("Preview", menu) == nil, let extract = command("Extract Selected…", menu) else {
            throw Failure("Expected a range menu")
        }
        _ = AXUIElementPerformAction(extract, "AXPress" as CFString)
        let expected = ["Decide · Illustrations/Alpine lake.png  (entry 1)",
                        "Decide · Illustrations/Blue hour.png  (entry 2)",
                        "Create · Illustrations/First light.png  (entry 3)"]
        try reviewSelectedOutputs(expected, scene: "B17")
        try returned(images)
        return ["entries": expected, "selection": selectedArchiveLabels()]
    }
    try step("B21 Control-click the blank space below the archive rows") {
        let menu = try open(nil, scene: "B21")
        try require(command("New Folder", menu) != nil && command("Extract All…", menu) != nil
                    && children(menu).contains(where: { text($0, "AXTitle") == "Paste" })
                    && command("Extract Selected…", menu) == nil, "Wrong commands for blank space")
        try key(Key.escape, name: "Escape (folder menu)")
        try returned([])
        return ["focus": focusPlace(), "selection": selectedArchiveLabels()]
    }
    try step("B01 show the archive overview and request the entire archive") {
        _ = try awaitState("Missing archive information after the blank click") {
            formText(win).contains("Archive info") && archiveHasKeyboard() && selectedArchiveLabels().isEmpty ? true : nil
        }
        capture("B01", frame: area)
        try key(Key.r, .maskCommand, name: "Command-R")
        let plan = try openProjectsPlan()
        let values = formText(plan)
        try require(values.contains("Extract Archive") && !values.contains(where: { $0.contains("Selected Item") }),
                    "Command-R did not target the whole archive")
        capture("B01-plan", frame: area)
        try pressFormButton("Cancel", on: plan) { sheets().isEmpty && archiveHasKeyboard() }
        try returned([])
        return ["scope": "Extract Archive", "focus": focusPlace(), "selection": selectedArchiveLabels()]
    }
    try step("C20 count a folder once when its child is also selected") {
        let folder = "Illustrations"
        try clickArchiveRow(folder)
        try returned([folder])
        _ = try awaitState("The folder total did not match the three source records") {
            let fields = formText(win)
            return fields.contains("3 sample images") && fields.contains("Items") && fields.contains("3")
                && fields.contains { $0.contains("(8,707 bytes)") }
                && fields.contains { $0.contains("(1,850 bytes)") } ? true : nil
        }
        capture("C20-folder", frame: area)
        guard let row = archiveRows().first(where: { label($0) == images[1] }),
              let rect = bounds(row), let list = contentsList().flatMap(bounds) else {
            throw Failure("No visible child of Illustrations")
        }
        let point = CGPoint(x: rect.minX + 85, y: rect.midY)
        try require(active(win) && sheets().isEmpty && rect.contains(point) && list.contains(point),
                    "Command-click would miss Blue hour.png")
        keyLog.append("Command-click Blue hour.png")
        try clickArchive(point, flags: .maskCommand)
        let selected = [folder, images[1]]
        try returned(selected)
        _ = try awaitState("The child was counted twice in the selection") {
            formText(win).contains("2 selected · 8.5 KiB") ? true : nil
        }
        capture("C20-overlap", frame: area)
        try key(Key.r, [.maskCommand, .maskShift], name: "Shift-Command-R")
        let outputs = ["Decide · Illustrations/Alpine lake.png  (entry 1)",
                       "Decide · Illustrations/Blue hour.png  (entry 2)",
                       "Create · Illustrations/First light.png  (entry 3)"]
        try reviewSelectedOutputs(outputs, scene: "C20", selectedRows: selected.count)
        try returned(selected)
        return ["selection": selected, "entries": outputs, "bytes": 8707, "packed": 1850]
    }
    try step("C17 inspect Open With for Blue hour.png and cancel Other") {
        let photo = images[1]
        try clickArchiveRow(photo)
        try returned([photo])
        let menu = try open(photo, scene: "C17-row")
        guard command("Open With", menu) != nil else { throw Failure("No Open With submenu") }
        _ = try moveHighlight(to: "Open With", key: Key.down, name: "Down to Open With") { children(menu) }
        try key(Key.right, name: "Right (Open With)")
        func applications() -> [AXUIElement] {
            menuItems(of: command("Open With", menu))
        }
        let other = try awaitState("Missing the default PNG application or Other…") {
            let items = applications()
            guard items.contains(where: {
                text($0, "AXTitle")?.hasSuffix(" (default)") == true
                    && ["1","true"].contains(text($0, "AXEnabled") ?? "")
            }) else { return nil as AXUIElement? }
            return items.first {
                text($0, "AXTitle") == "Other…" && ["1","true"].contains(text($0, "AXEnabled") ?? "")
            }
        }
        capture("C17", frame: area)
        keyLog.append("AXPress (Other…)")
        _ = AXUIElementPerformAction(other, "AXPress" as CFString)
        let panel = try awaitState("Other did not open an application picker") {
            sheet(withButton: ["Choose","Open"])
        }
        try require(buttons(panel).contains("Cancel"), "No Cancel in the picker")
        try key(Key.escape, name: "Escape (application picker)")
        try returned([photo])
        return ["default_listed": true, "picker_canceled": true, "selection": selectedArchiveLabels()]
    }
    try step("C18 require explicit approval before opening a decrypted copy") {
        let root = output.appendingPathComponent("protected", isDirectory: true)
        let source = root.appendingPathComponent("Private.zip")
        let name = "Draft.txt"
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        _ = try python("""
        import pathlib, subprocess, sys, zipfile
        folder = pathlib.Path(sys.argv[1])
        name = sys.argv[2]
        data = b"Public test fixture for a private working copy.\\n"
        (folder / name).write_bytes(data)
        subprocess.run(["/usr/bin/zip", "-q", "-P", "fixture", "Private.zip", name],
                       cwd=folder, check=True)
        (folder / name).unlink()
        with zipfile.ZipFile(folder / "Private.zip") as z:
            assert z.getinfo(name).flag_bits & 1 and z.read(name, pwd=b"fixture") == data
        """, [root.path, name])
        let original = try Data(contentsOf: source)
        try start(source, showing: [name])
        try sizeWorkflowDocument()
        try clickArchiveRow(name)
        func selected() -> Bool {
            sheets().isEmpty && archiveHasKeyboard() && selectedArchiveLabels() == [name]
        }
        _ = try askToOpenDecrypted(name)
        guard let win = archiveWindow(), let frame = bounds(win) else { throw Failure("Missing protected document") }
        capture("C18", frame: frame)
        try key(Key.returnKey, name: "Return (Cancel)")
        _ = try awaitState("Return did not cancel before asking for a password") { selected() ? true : nil }
        let confirmed = try askToOpenDecrypted(name)
        try pressFormButton("Open Copy", on: confirmed)
        _ = try awaitState("Open Copy did not request the archive password") {
            guard let prompt = sheet(withButton: ["OK"]), let field = focused(),
                  text(field, "AXSubrole") == "AXSecureTextField",
                  buttons(prompt).contains("Cancel") else { return nil as Bool? }
            return true
        }
        try key(Key.escape, name: "Escape (Cancel the password)")
        _ = try awaitState("The document did not return after canceling the password") { selected() ? true : nil }
        try require(try Data(contentsOf: source) == original, "The protected archive changed")
        return ["cancel_default":true, "password_after_consent":true, "source_unchanged":true]
    }
    try require(try Data(contentsOf: source) == before, "The ZIP changed")
    report["untouched"] = true
}

func clickArchiveRow(_ name: String, disclosure: Bool = false) throws {
    // Restoring Overview can rebuild the accessibility tree between the
    // page change and the next click. Read both frames from the same list.
    let point = try awaitState("No visible \(name) in the active archive") { () -> CGPoint? in
        guard let win = archiveWindow(), active(win), sheets().isEmpty,
              let list = contentsList(), let frame = bounds(list),
              let row = descendants(list).first(where: { text($0, "AXRole") == "AXRow" && label($0) == name }),
              let rect = bounds(row) else { return nil }
        let point = CGPoint(x: rect.minX + (disclosure ? 12 : 85), y: rect.midY)
        return frame.contains(point) && rect.contains(point) ? point : nil
    }
    keyLog.append(disclosure ? "Disclosure (\(name))" : "Click \(name)")
    try clickArchive(point)
}

// Start and end inside the same document. Rows in the outline also
// appear in the Inspector and in Files, so measure only the AXRows.
func checkWorkspaceNavigation() throws {
    let source = try startFieldNotes(range: false)
    try sizeWorkflowDocument()
    let before = try Data(contentsOf: source)
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("No document") }
    report["input"] = "Quartz keyboard and pointer input"
    report["window_points"] = [area.width, area.height]
    let folder = "Illustrations", photo = "Blue hour.png"
    func lead(_ name: String) -> Bool {
        focusPlace() == "archive list" && focused().flatMap(label) == name && selectedArchiveLabels() == [name]
    }
    func enter(_ name: String, first: String) throws {
        try clickArchiveRow(name)
        _ = try awaitState("Could not select \(name)") { lead(name) ? true : nil }
        try key(Key.down, .maskCommand, name: "Command-Down")
        _ = try awaitState("Could not enter \(name)") { shown(first) && !shown("README.txt") ? true : nil }
    }
    func back() throws { try key(33, .maskCommand, name: "Command-[") }
    func forward() throws { try key(30, .maskCommand, name: "Command-]") }
    try step("B24 go back to the folder and forward to its selected child") {
        try enter(folder, first: "Alpine lake.png")
        try clickArchiveRow(photo)
        _ = try awaitState("Could not select the child") { lead(photo) ? true : nil }
        try back()
        _ = try awaitState("Back did not restore the folder") { shown("README.txt") && lead(folder) ? true : nil }
        capture("B24-back", frame: area)
        try forward()
        _ = try awaitState("Forward did not restore the child") { !shown("README.txt") && lead(photo) ? true : nil }
        capture("B24-forward", frame: area)
        try key(Key.up, .maskCommand, name: "Command-Up")
        _ = try awaitState("Enclosing Folder did not return to the root") { shown("Survey") ? true : nil }
        return ["back": folder, "forward": photo, "enclosing": "Field notes.zip"]
    }
    try step("B24 restore the same viewport and lead after visiting a parent") {
        try enter("Survey", first: "00.txt")
        try require(selectedArchiveLabels().isEmpty, "A new folder inherited a selection")
        try key(Key.up, name: "Up from an empty selection")
        _ = try awaitState("Up did not reach the last sample") { lead("79.txt") ? true : nil }
        for _ in 0..<7 { try key(Key.up, name: "Up") }
        let name = "72.txt"
        func top() -> CGFloat? {
            guard lead(name), let list = contentsList().flatMap(bounds),
                  let row = archiveRows().first(where: { label($0) == name }),
                  let rect = bounds(row), list.contains(CGPoint(x: rect.minX + 85, y: rect.midY)) else { return nil }
            return rect.minY - list.minY
        }
        let y = try awaitState("No visible lead in Survey") { top() }
        let visible = rowOrder()
        try require(!visible.contains("00.txt") && visible.contains("79.txt"), "Expected the end of Survey")
        capture("B24-survey", frame: area)
        guard let list = contentsList().flatMap(bounds),
              let root = descendants(win).first(where: {
                  label($0) == source.lastPathComponent && (bounds($0)?.midY ?? 0) > list.maxY
              }).flatMap(bounds), area.contains(root) else { throw Failure("Missing lower path bar") }
        keyLog.append("Click the archive in the lower path bar")
        try clickArchive(CGPoint(x: root.midX, y: root.midY))
        _ = try awaitState("The path did not return to the root") { shown("README.txt") ? true : nil }
        try back()
        let restored = try awaitState("Back did not restore the Survey position") {
            guard let actual = top(), abs(actual - y) <= 1, rowOrder() == visible else { return nil as CGFloat? }
            return actual
        }
        capture("B24-restored", frame: area)
        try key(Key.up, name: "Up")
        _ = try awaitState("Up did not continue from the restored lead") { lead("71.txt") ? true : nil }
        return ["lead": name, "before_y": y, "after_y": restored, "next": "71.txt"]
    }

    try step("M12 keep the active document, keyboard lead and scroll through full screen") {
        func top(_ name: String) -> CGFloat? {
            guard let list = contentsList().flatMap(bounds),
                  let row = archiveRows().first(where: { label($0) == name }),
                  let rect = bounds(row), list.contains(CGPoint(x: rect.minX + 85, y: rect.midY)) else { return nil }
            return rect.minY - list.minY
        }
        func owns(_ item: String) -> Bool {
            guard active(win), let current = archiveWindow(), CFEqual(current, win),
                  windowTitle() == source.lastPathComponent, lead(item) else { return false }
            return top(item) != nil
        }
        let item = "71.txt"
        let y = try awaitState("Missing the active row before full screen") { owns(item) ? top(item) : nil }
        let visible = rowOrder()
        func toggle(_ on: Bool, keeping name: String) throws -> CGRect {
            try key(Key.f, [.maskControl, .maskCommand], name: "Control-Command-F")
            let rect = try awaitState("Missing document full screen state \(on)", timeout: 15) {
                guard text(win, "AXFullScreen") == (on ? "true" : "false"),
                      let rect = bounds(win), owns(name) else { return nil as CGRect? }
                if on {
                    return rect.width >= display.width - 1 && rect.height > area.height ? rect : nil
                }
                return rect == area ? rect : nil
            }
            pause(1.5)
            try require(bounds(win) == rect && owns(name), "The active document moved after the transition")
            if on { try require(top("79.txt") != nil, "Full screen lost the end of Survey") }
            return rect
        }
        let full = try toggle(true, keeping: item)
        capture("M12", frame: full)
        let restored = try toggle(false, keeping: item)
        guard let after = top(item) else { throw Failure("Lost the lead after returning to the desktop") }
        capture("M12-restored", frame: restored)
        try require(abs(after - y) <= 1 && rowOrder() == visible,
                    "Full screen changed the visible rows or the lead offset from \(y) to \(after)")
        try key(Key.up, name: "Up after full screen")
        _ = try awaitState("The keyboard did not continue from the same row") { lead("70.txt") ? true : nil }
        let clicked = "50.txt"
        try require(!visible.contains(clicked), "Need a row above the desktop viewport")
        _ = try toggle(true, keeping: "70.txt")
        try clickArchiveRow(clicked)
        _ = try awaitState("Click did not move the lead in full screen") { owns(clicked) ? true : nil }
        _ = try toggle(false, keeping: clicked)
        capture("M12-click", frame: restored)
        return ["lead":item, "before_y":y, "after_y":after, "next":"70.txt", "clicked":clicked, "last":"79.txt",
                "full":[full.width, full.height], "restored":[restored.width, restored.height]]
    }

    try step("B19 sort by hidden CRC-32, reverse and return to archive order") {
        try key(Key.up, .maskCommand, name: "Command-Up")
        _ = try awaitState("Could not return from Survey") { shown(folder) ? true : nil }
        try enter(folder, first: "Alpine lake.png")
        try clickArchiveRow(photo)
        let original = ["Alpine lake.png", photo, "First light.png"]
        // Recorded CRCs in the fixture, independent of the order on screen.
        let ascending = ["First light.png", "Alpine lake.png", photo]
        let descending = Array(ascending.reversed())
        func verify(_ expected: [String]) throws {
            _ = try awaitState("Wrong order, selection or column visibility after sorting") {
                guard active(win), sheets().isEmpty, highlighted(menuBarItems()) == nil,
                      lead(photo), rowOrder() == expected else { return nil as Bool? }
                let headings = descendants(win, limit: 1500).filter { text($0, "AXRole") == "AXCell" }.compactMap(label)
                return headings.contains("Name") && !headings.contains("CRC-32") ? true : nil
            }
        }
        func sort(_ keyName: String, checked: [String], scene: String? = nil) throws {
            try operation("View")
            _ = try moveHighlight(to: "Sort By", key: Key.down, name: "Down") { menuItems(of: menuBarItem("View")) }
            try key(Key.right, name: "Right (Sort By)")
            _ = try awaitState("Missing Sort By submenu") { highlighted(sortByItems()) }
            let entries = sortByItems()
            let chosen = marks(entries).filter { $0.value == "\u{2713}" }.keys
            try require(Set(chosen) == Set(checked), "Unexpected checked sort keys \(chosen)")
            _ = try moveHighlight(to: keyName, key: Key.down, name: "Down") { sortByItems() }
            if let scene, let view = menuBarItem("View"), let menu = children(view).first,
               let parent = bounds(menu), let submenu = entries.first.flatMap({ element($0, "AXParent") }).flatMap(bounds) {
                capture(scene, frame: parent.union(submenu))
            }
            try key(Key.returnKey, name: "Return (\(keyName))")
        }
        try verify(original)
        try sort("CRC-32", checked: ["Archive Order"])
        try verify(ascending)
        capture("B19-ascending", frame: area)
        try sort("Descending", checked: ["CRC-32", "Ascending"], scene: "B19-menu")
        try verify(descending)
        capture("B19-descending", frame: area)
        try sort("Archive Order", checked: ["CRC-32", "Descending"])
        try verify(original)
        return ["ascending": ascending, "descending": descending, "original": original, "lead": photo]
    }
    try require(try Data(contentsOf: source) == before, "The ZIP changed")
    report["untouched"] = true
}

func checkWorkspaceFilter() throws {
    let source = try startFieldNotes(range: false)
    try sizeWorkflowDocument()
    let before = try Data(contentsOf: source)
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("No document") }
    report["input"] = "Quartz keyboard and pointer input with AppKit accessibility actions"
    report["window_points"] = [area.width, area.height]
    func editor() -> AXUIElement? {
        (children(appElement, "AXWindows") + sheets()).first {
            text($0, "AXTitle") == "Select by Filter" || label($0) == "Select by Filter"
        }
    }
    func openEditor() throws -> AXUIElement {
        try operation("Edit")
        _ = try moveHighlight(to: "Select by Filter…", key: Key.down, name: "Down") { menuItems(of: menuBarItem("Edit")) }
        try key(Key.returnKey, name: "Return (Select by Filter)")
        return try awaitState("Missing rule editor") { editor() }
    }
    let photos = ["Alpine lake.png", "Blue hour.png", "First light.png"]
    let paths = photos.map { "Illustrations/" + $0 }
    func control(_ form: AXUIElement, _ role: String, _ name: String) -> AXUIElement? {
        descendants(form, limit: 1500).first { text($0, "AXRole") == role && label($0) == name }
    }
    func waitForPreview(_ form: AXUIElement, value: String, paths expected: [String], invalid: Bool = false) throws {
        _ = try awaitState("Unexpected filter value, preview rows or availability for \(value)") {
            guard let field = control(form, "AXTextField", "Value"), text(field, "AXValue") == value,
                  let table = descendants(form, limit: 1500).first(where: {
                      text($0, "AXRole") == "AXTable" && (label($0) ?? "").hasPrefix("Affected entries")
                  }), descendants(table, limit: 1500).filter({ text($0, "AXRole") == "AXRow" }).compactMap(label) == expected
            else { return nil as Bool? }
            let validStates = invalid ? ["0", "false"] : ["1", "true"]
            for name in ["Select", "Extract…", "Delete"] {
                guard let button = control(form, "AXButton", name),
                      validStates.contains(text(button, "AXEnabled") ?? "") else { return nil }
            }
            if invalid {
                guard formText(form).contains(where: { $0.hasPrefix("Enter a nonnegative size") }),
                      let save = control(form, "AXButton", "Save Changes"),
                      validStates.contains(text(save, "AXEnabled") ?? "") else { return nil }
            }
            return true
        }
    }
    func ready(_ form: AXUIElement) throws {
        try waitForPreview(form, value: ".png", paths: paths)
    }
    try step("B18 open and cancel the rule editor with a file selected") {
        try clickArchiveRow("README.txt")
        let selection = ["README.txt"]
        _ = try awaitState("Could not select README") { selectedArchiveLabels() == selection ? true : nil }
        let form = try openEditor()
        guard let field = descendants(form, limit: 1500).first(where: {
            text($0, "AXRole") == "AXTextField" && label($0) == "Value"
        }).flatMap(bounds) else { throw Failure("No rule value") }
        try clickArchive(CGPoint(x: field.midX, y: field.midY))
        try type(".png", name: "name contains .png")
        try ready(form)
        guard let frame = bounds(form) else { throw Failure("Missing frame") }
        capture("B18", frame: frame)
        try key(Key.escape, name: "Escape")
        _ = try awaitState("Escape did not dismiss the editor") { editor() == nil && archiveHasKeyboard() ? true : nil }
        try require(selectedArchiveLabels() == selection, "Escape changed the selection")
        return ["selected": selection, "preview": paths]
    }
    try step("J14 reveal matches outside an archive search") {
        func toolbarQuery() -> String? {
            guard let toolbar = children(win).first(where: { text($0, "AXRole") == "AXToolbar" }),
                  let search = descendants(toolbar).first(where: { text($0, "AXSubrole") == "AXSearchField" }),
                  let value = attribute(search, "AXValue"), CFGetTypeID(value) == CFStringGetTypeID()
            else { return nil }
            // The common text helper treats both a failed read and an
            // empty string as nil. Only a successful read proves a reset.
            return value as? String
        }
        try key(Key.f, .maskCommand, name: "Command-F")
        _ = try awaitState("Missing archive search") { focusPlace() == "toolbar search" ? true : nil }
        try type("readme", name: "archive query")
        let query = try awaitState("Expected README only") {
            guard rowOrder() == ["README.txt"], let current = toolbarQuery(), current == "readme" else { return nil as String? }
            return current
        }
        let form = try openEditor()
        try ready(form)
        try pressFormButton("Select", on: form) { editor() == nil && archiveHasKeyboard() }
        _ = try awaitState("Expected the three PNG files after Select") {
            selectedArchiveLabels().count == 3 && shown("README.txt") && shown("Survey") ? true : nil
        }
        let cleared = try awaitState("The archive search or its focus survived Select") {
            guard focusPlace() == "archive list", selectedArchiveLabels() == photos,
                  let current = toolbarQuery(), current.isEmpty else { return nil as String? }
            return current
        }
        capture("J14-selected", frame: area)
        return ["selected": selectedArchiveLabels(), "before": query, "query": cleared, "focus": focusPlace()]
    }
    try step("J14 plan only the three physical matches and cancel extraction") {
        try clickArchiveRow("README.txt")
        _ = try awaitState("Could not replace the previous selection") { selectedArchiveLabels() == ["README.txt"] ? true : nil }
        let form = try openEditor()
        try ready(form)
        try pressFormButton("Extract…", on: form) { editor() == nil && sheet(withButton: ["Choose", "Open"]) != nil }
        let entries = ["Decide · Illustrations/Alpine lake.png  (entry 1)",
                       "Decide · Illustrations/Blue hour.png  (entry 2)",
                       "Create · Illustrations/First light.png  (entry 3)"]
        try reviewSelectedOutputs(entries, scene: "J14")
        _ = try awaitState("Cancel did not restore the matches") {
            sheets().isEmpty && selectedArchiveLabels() == photos && archiveHasKeyboard() ? true : nil
        }
        return ["entries": entries, "selected": selectedArchiveLabels()]
    }
    try step("J14 stage the three deletions and undo them in one step") {
        let form = try openEditor()
        try ready(form)
        try pressFormButton("Delete", on: form) { editor() == nil && archiveHasKeyboard() }
        _ = try awaitState("Expected exactly three pending deletions") {
            rowOrder() == ["Documents", "README.txt", "Survey"] && formText(win).contains("3 pending deletions") ? true : nil
        }
        capture("J14-staged", frame: area)
        try require(try Data(contentsOf: source) == before, "Delete rewrote the original ZIP")
        try key(6, .maskCommand, name: "Command-Z")
        let original = ["Documents", "Illustrations"] + photos + ["README.txt", "Survey"]
        _ = try awaitState("One Undo did not restore all the matches") {
            rowOrder() == original && !formText(win).contains("3 pending deletions") ? true : nil
        }
        capture("J14-undo", frame: area)
        let reopened = try openEditor()
        try ready(reopened)
        try key(Key.escape, name: "Escape")
        _ = try awaitState("Escape did not leave the editor") { editor() == nil && archiveHasKeyboard() ? true : nil }
        return ["restored": paths]
    }
    try step("J24 reject an invalid size, resume the draft and restore the saved rule") {
        let saved = "PNG illustrations"
        let rule = "Size is larger than"
        func edit(_ form: AXUIElement, _ name: String, _ value: String) throws {
            guard let field = control(form, "AXTextField", name).flatMap(bounds) else { throw Failure("No filter text field") }
            try clickArchive(CGPoint(x: field.midX, y: field.midY))
            _ = try awaitState("The filter field did not take focus") {
                focusIsTextField() && focused().flatMap(label) == name ? true : nil
            }
            try key(0, .maskCommand, name: "Command-A (filter field)")
            try type(value, name: name)
            try require(textFromFocus() == value, "The filter field did not keep its value")
        }
        let form = try openEditor()
        try ready(form)
        try edit(form, "Save as", saved)
        try key(Key.returnKey, name: "Return (save a filter)")
        _ = try awaitState("The filter was not saved") {
            guard let filter = control(form, "AXPopUpButton", "Filter") else { return nil as Bool? }
            return text(filter, "AXValue") == saved ? true : nil
        }
        guard let popup = control(form, "AXPopUpButton", "Rule") else { throw Failure("No Rule menu") }
        AXUIElementSetMessagingTimeout(popup, 1)
        _ = AXUIElementPerformAction(popup, "AXPress" as CFString)
        let item = try awaitState("No size condition") { control(popup, "AXMenuItem", rule) }
        keyLog.append("AXPress (size condition)")
        _ = AXUIElementPerformAction(item, "AXPress" as CFString)
        _ = try awaitState("The size condition did not take effect") {
            guard let choice = control(form, "AXPopUpButton", "Rule") else { return nil as Bool? }
            return text(choice, "AXValue") == rule ? true : nil
        }
        _ = try awaitState("The name rule did not change to an empty size rule") {
            guard formText(form).contains(where: { $0.contains("Size is larger than") && $0.contains("incomplete") }) else { return nil as Bool? }
            return true
        }
        try edit(form, "Value", "-1")
        try waitForPreview(form, value: "-1", paths: [], invalid: true)
        if let frame = bounds(form) { capture("J24", frame: frame) }
        try key(Key.escape, name: "Escape (invalid size)")
        _ = try awaitState("The invalid draft stayed open") { editor() == nil && archiveHasKeyboard() ? true : nil }
        let draft = try openEditor()
        try waitForPreview(draft, value: "-1", paths: [], invalid: true)
        if let frame = bounds(draft) { capture("J24-restored", frame: frame) }
        try edit(draft, "Value", "2 KiB")
        try waitForPreview(draft, value: "2 KiB", paths: [paths[0]])
        if let frame = bounds(draft) { capture("J24-corrected", frame: frame) }
        try pressFormButton("Start Over", on: draft)
        try ready(draft)
        if let frame = bounds(draft) { capture("J24-reset", frame: frame) }
        try key(Key.escape, name: "Escape (saved rule)")
        _ = try awaitState("The saved rule stayed open") { editor() == nil && archiveHasKeyboard() ? true : nil }
        return ["saved": saved, "resumed": "-1", "corrected": [paths[0]], "restored": paths]
    }
    try require(try Data(contentsOf: source) == before, "The ZIP changed")
    report["untouched"] = true
}

// Use physical rows in the outline. The same names in Files or in the
// Inspector must not count as matches or accept a click meant for a row.
func checkWorkspaceSearch() throws {
    let source = try startFieldNotes(range: false)
    let before = try Data(contentsOf: source)
    guard let win = archiveWindow(), let area = bounds(win) else { throw Failure("No document") }
    report["input"] = "Quartz keyboard and pointer input with AppKit accessibility actions"
    report["window_points"] = [area.width, area.height]
    let folder = "Illustrations", photo = "Alpine lake.png"
    let results = [folder, photo, "Blue hour.png", "First light.png"]
    func query(_ value: String) throws {
        try key(Key.f, .maskCommand, name: "Command-F")
        _ = try awaitState("No archive search field") { focusPlace() == "toolbar search" ? true : nil }
        try key(0, .maskCommand, name: "Command-A (query)")
        try type(value, name: "archive query")
        try require(textFromFocus() == value, "The archive query did not match \(value)")
    }
    func checkScope(_ selected: Bool) throws {
        try operation("Archive")
        let items = menuItems(of: menuBarItem("Archive"))
        func available(_ title: String) -> Bool? {
            guard let item = items.first(where: { text($0, "AXTitle") == title }),
                  let state = text(item, "AXEnabled") else { return nil }
            return ["true", "1"].contains(state)
        }
        let all = available("Extract All…"), selection = available("Extract Selected…")
        try closeMenus()
        try require(all == true && selection == selected,
                    "Unexpected extraction scope. All \(String(describing: all)), Selected \(String(describing: selection))")
    }
    try step("B09 collapse a selected child and reopen its folder") {
        try clickArchiveRow(folder, disclosure: true)
        _ = try awaitState("Collapsing did not clear the hidden child and focus the parent") {
            !shown(photo) && selectedArchiveLabels().isEmpty && focused().flatMap(label) == folder ? true : nil
        }
        capture("B09", frame: area)
        try clickArchiveRow(folder, disclosure: true)
        _ = try awaitState("Expanding restored the hidden selection") {
            shown(photo) && selectedArchiveLabels().isEmpty && focused().flatMap(label) == folder ? true : nil
        }
        return ["focus": folder, "selected": selectedArchiveLabels()]
    }
    try step("B10 find images and preserve their folder without selecting a match") {
        try query(".png")
        _ = try awaitState("Expected just the three images and their parent") {
            rowOrder() == results && selectedArchiveLabels().isEmpty ? true : nil
        }
        capture("B10", frame: area)
        return ["rows": rowOrder(), "query": textFromFocus() ?? "", "selected": selectedArchiveLabels()]
    }
    try step("B11 empty results cannot invoke Extract Selected") {
        try query("summit")
        _ = try awaitState("The unmatched search did not clear the rows") {
            textFromFocus() == "summit" && rowOrder().isEmpty && selectedArchiveLabels().isEmpty ? true : nil
        }
        capture("B11", frame: area)
        try checkScope(false)
        try require(textFromFocus() == "summit", "The menu changed the empty query")
        try key(Key.escape, name: "Escape (archive query)")
        _ = try awaitState("Escape did not restore the unfiltered list") {
            focusPlace() == "archive list" && shown("README.txt") && selectedArchiveLabels().isEmpty ? true : nil
        }
        return ["extract_all": true, "extract_selected": false, "restored": focusPlace()]
    }
    try step("B25 select one image, review its extraction and return to the same results") {
        try query(".png")
        _ = try awaitState("Could not repeat the search") { rowOrder() == results ? true : nil }
        try clickArchiveRow(photo, disclosure: false)
        _ = try awaitState("The result click changed the rows or selected another item") {
            rowOrder() == results && selectedArchiveLabels() == [photo] ? true : nil
        }
        capture("B25", frame: area)
        try checkScope(true)
        try key(Key.r, [.maskCommand, .maskShift], name: "Shift-Command-R")
        let expected = "Decide · Illustrations/Alpine lake.png  (entry 1)"
        try reviewSelectedOutputs([expected], scene: "B25")
        _ = try awaitState("Cancel did not restore the selected search result") {
            active(win) && sheets().isEmpty && rowOrder() == results && selectedArchiveLabels() == [photo] ? true : nil
        }
        try key(Key.f, .maskCommand, name: "Command-F (return)")
        try require(textFromFocus() == ".png", "The review changed the query")
        return ["selected": selectedArchiveLabels(), "rows": rowOrder(), "query": textFromFocus() ?? "",
                "reviewed": expected]
    }
    try require(try Data(contentsOf: source) == before, "Search modified the ZIP")
    report["untouched"] = true
}

// B12. Keep the two search fields populated while refreshing only a
// disposable pinned directory. No part of the home directory is expanded.
func checkSidebarSearch(_ project: URL) throws -> [String: Any] {
    func visibleFiles() -> [String] {
        filesRows().compactMap { row -> String? in
            guard let label = row["label"] as? String else { return nil }
            return ["Letters.zip", "Maps.zip", "New maps.zip"].first { label.hasPrefix($0) }
        }.sorted()
    }
    func filteredArchive() -> Bool {
        let names = rows().keys
        return names.contains { $0.contains("Alpine lake.png") }
            && !names.contains { $0.contains("Blue hour.png") || $0.contains("First light.png") }
    }
    for _ in 0..<12 where focusPlace() != "Files tree" { try key(Key.tab, name: "Tab") }
    try require(focusPlace() == "Files tree", "Tab did not enter Files")
    let roots = filesRows().compactMap { $0["label"] as? String }
    guard let index = roots.firstIndex(where: { $0.hasPrefix("Projects") }) else {
        throw Failure("No pinned Projects folder")
    }
    try key(Key.home, name: "Home")
    for _ in 0..<index { try key(Key.down, name: "Down") }
    try require(focused().flatMap(label)?.hasPrefix("Projects") == true, "Wrong folder before Right")
    try key(Key.right, name: "Right")
    _ = try awaitState("The two project archives did not appear") {
        visibleFiles() == ["Letters.zip", "Maps.zip"] ? true : nil
    }
    try key(Key.f, .maskCommand, name: "Command-F")
    _ = try awaitState("Find did not focus the archive query") { focusPlace() == "toolbar search" ? true : nil }
    try type("alpine", name: "archive query")
    _ = try awaitState("The archive filter changed the Files rows or showed extra images") {
        filteredArchive() && visibleFiles() == ["Letters.zip", "Maps.zip"] ? true : nil
    }
    try key(Key.f, [.maskAlternate, .maskCommand], name: "Option-Command-F")
    _ = try awaitState("Search in Files did not take focus") { focusPlace() == "Search Files" ? true : nil }
    try type("maps", name: "Files query")
    let before = try awaitState("The sidebar filter was not independent") {
        visibleFiles() == ["Maps.zip"] && filteredArchive() ? visibleFiles() : nil
    }
    guard let query = textFromFocus(), query == "maps", let window = archiveWindow() else {
        throw Failure("The Files field did not keep its query")
    }
    try key(Key.tab, name: "Tab")
    _ = try awaitState("Tab did not leave Search Files") {
        ["Search Files", "none"].contains(focusPlace()) ? nil : true
    }
    let extra = project.appendingPathComponent("New maps.zip")
    try FileManager.default.copyItem(at: fixtures.appendingPathComponent("Delivery.zip"), to: extra)
    let expected = ["Maps.zip", "New maps.zip"]
    try pressFormButton("Refresh Folder", on: window) { visibleFiles() == expected }
    try key(Key.f, .maskCommand, name: "Command-F (return)")
    _ = try awaitState("Find lost the archive query or the filtered directory") {
        focusPlace() == "toolbar search" && textFromFocus() == "alpine"
            && filteredArchive() && visibleFiles() == expected ? true : nil
    }
    return ["archive": textFromFocus() ?? "", "files": query, "before_refresh": before,
            "after_refresh": visibleFiles(), "restored": focusPlace()]
}

// B20 and M09. The page selector, the preview button and the document
// belong to different responders. Follow real keys through all three.
func checkInspectorKeyboard() throws {
    try makeFixture()
    let before = try Data(contentsOf: original)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
    let settings = #"{"appearance":"light","window":{"width":1180,"height":760}}"#
    try Data(settings.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    let access = defaults(["read", "-g", "AppleKeyboardUIMode"])
    func keyboardNavigation(_ enabled: Bool) throws {
        let value = enabled ? "2" : "0"
        try require(defaults(["write", "-g", "AppleKeyboardUIMode", "-int", value]).0 == 0 &&
                    defaults(["read", "-g", "AppleKeyboardUIMode"]) == (0, value),
                    "Could not set Keyboard navigation to \(value)")
    }
    defer {
        let restore = access.0 == 0 ? ["write", "-g", "AppleKeyboardUIMode", "-int", access.1]
                                    : ["delete", "-g", "AppleKeyboardUIMode"]
        if defaults(restore).0 != 0 || defaults(["read", "-g", "AppleKeyboardUIMode"]) != access {
            failures.append("Keyboard navigation did not return to the original setting")
        }
    }
    try keyboardNavigation(true)
    try start(original, showing: [guide, notes])
    _ = try sizeWorkspace(compact: true)
    guard let window = archiveWindow(), windowTitle() == archiveName else { throw Failure("No smoke archive") }
    func active() -> Bool {
        foreground() && element(appElement, "AXFocusedWindow").map { CFEqual($0, window) } == true
            && windowTitle() == archiveName && isSelected(guide) && !isSelected(notes)
    }
    // A settings notification can overlap the toolbar on a fresh guest.
    // Capture only the active document, including its native chrome.
    func captureDocument(_ name: String) throws {
        guard active(), let frame = bounds(window) else { throw Failure("Lost the document before \(name)") }
        let matches = screenWindows().filter { _, item in
            guard (item["pid"] as? NSNumber)?.int32Value == application.processIdentifier,
                  item["layer"] as? Int == 0, let geometry = item["bounds"] as? NSDictionary,
                  let rect = CGRect(dictionaryRepresentation: geometry) else { return false }
            return abs(rect.minX - frame.minX) < 2 && abs(rect.minY - frame.minY) < 2 &&
                abs(rect.width - frame.width) < 2 && abs(rect.height - frame.height) < 2
        }
        guard matches.count == 1, let id = matches.keys.first else { throw Failure("No unique window for \(name)") }
        let command = Process()
        command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        command.arguments = ["-x", "-o", "-l", String(id), output.appendingPathComponent(name + ".png").path]
        try command.run()
        command.waitUntilExit()
        try require(command.terminationStatus == 0, "Missing capture for \(name)")
        frames.append(name)
    }
    try key(Key.down, name: "Down")
    _ = try awaitState("Guide.txt in the list") { active() && focusPlace() == "archive list" ? true : nil }
    try step("B20 choose a page while the Inspector is hidden") {
        func page(_ expected: String?) throws {
            _ = try awaitState("Inspector page \(expected ?? "hidden")") { () -> Bool? in
                let controls = appKitControls()
                guard active(), controls["search_files"] != nil else { return nil }
                if let expected { return selectedPage(controls) == expected ? true : nil }
                return controls["page_control"] == nil && checksumPopUp() == nil ? true : nil
            }
        }
        try page("Overview")
        try key(34, .maskCommand, name: "Command-I (hide)")
        try page(nil)
        let detail = try chooseInspectorPage("Information")
        try page("Information")
        _ = try awaitState("The selected entry has no checksum control") { checksumPopUp() }
        try captureDocument("B20-information")
        try key(34, .maskCommand, name: "Command-I (hide Information)")
        try page(nil)
        try key(34, .maskCommand, name: "Command-I (restore Information)")
        try page("Information")
        _ = try chooseInspectorPage("Overview")
        try page("Overview")
        return ["selected": guide, "page": "Information", "menu": detail]
    }
    try step("M09 return to the Inspector button after closing Preview") {
        let name = "Open Preview Window"
        func buttonFocused() -> Bool {
            guard active(), let node = focused() else { return false }
            return text(node, "AXRole") == "AXButton" && label(node) == name && bounds(node) != nil
        }
        try require(active() && focusPlace() == "archive list", "The archive does not have the keyboard")
        try key(Key.right, [.maskAlternate, .maskCommand], name: "Option-Command-Right")
        _ = try awaitState("Focus Next Pane did not reach the Inspector") {
            focusPlace() == "AXGroup: Inspector" ? true : nil
        }
        var stops = [focusPlace()]
        try key(Key.tab, name: "Tab (Overview)")
        _ = try awaitState("The first Tab did not reach the selected Overview page") {
            active() && focusPlace() == "AXRadioButton: Overview" && selectedPage(appKitControls()) == "Overview" ? true : nil
        }
        stops.append(focusPlace())
        try key(Key.tab, name: "Tab (Open Preview Window)")
        _ = try awaitState("The second Tab did not reach the preview button") { buttonFocused() ? true : nil }
        stops.append(focusPlace())
        try captureDocument("M09-before")
        try key(Key.space, name: "Space (Open Preview Window)")
        let preview = try awaitState("Guide.txt did not open in Preview") { () -> AXUIElement? in
            guard let current = element(appElement, "AXFocusedWindow"), !CFEqual(window, current),
                  text(current, "AXTitle") == "\(guide) — Preview" else { return nil }
            return current
        }
        try key(Key.escape, name: "Escape (close Preview)")
        _ = try awaitState("The button did not regain the keyboard after Preview closed") { () -> Bool? in
            guard let windows = attribute(appElement, "AXWindows") as? [AXUIElement],
                  windows.contains(where: { CFEqual($0, window) }),
                  !windows.contains(where: { CFEqual($0, preview) }) else { return nil }
            return buttonFocused() ? true : nil
        }
        try captureDocument("M09-return")
        return ["stops": stops, "returned": focusPlace(), "selected": guide]
    }
    try step("M09 skip Inspector buttons with Keyboard navigation off") {
        try keyboardNavigation(false)
        try start(original, showing: [guide, notes])
        _ = try sizeWorkspace(compact: true)
        guard let document = archiveWindow(), windowTitle() == archiveName else { throw Failure("Missing document") }
        func sameDocument() -> Bool {
            foreground() && element(appElement, "AXFocusedWindow").map { CFEqual($0, document) } == true
                && windowTitle() == archiveName && isSelected(guide) && !isSelected(notes)
        }
        if !isSelected(guide) { try key(Key.down, name: "Down") }
        _ = try awaitState("The document did not reopen on Guide.txt") {
            sameDocument() && focusPlace() == "archive list" ? true : nil
        }
        try key(Key.right, [.maskAlternate, .maskCommand], name: "Option-Command-Right")
        _ = try awaitState("The Inspector group became unreachable") {
            sameDocument() && focusPlace() == "AXGroup: Inspector" ? true : nil
        }
        let button = try awaitState("Missing preview button in the accessibility tree") {
            descendants(document).first {
                text($0, "AXRole") == "AXButton" && label($0) == "Open Preview Window" && bounds($0) != nil
            }
        }
        var stops = [focusPlace()]
        for _ in 0..<12 {
            try key(Key.tab, name: "Tab (Keyboard navigation off)")
            let current = focusPlace()
            stops.append(current)
            try require(sameDocument() && current != "none" && current != "AXButton: Open Preview Window"
                        && !current.hasPrefix("AXRadioButton:"), "Unexpected Tab sequence \(stops)")
            if current == "archive list" { break }
        }
        try require(stops.last == "archive list", "Tab did not return to the archive list, \(stops)")
        keyLog.append("AXPress (Open Preview Window)")
        try require(AXUIElementPerformAction(button, "AXPress" as CFString) == .success,
                    "The accessibility action on the skipped button failed")
        let preview = try awaitState("Accessibility did not open Guide.txt") { () -> AXUIElement? in
            guard let current = element(appElement, "AXFocusedWindow"), !CFEqual(document, current),
                  text(current, "AXTitle") == "\(guide) — Preview" else { return nil }
            return current
        }
        try key(Key.escape, name: "Escape (close Preview)")
        _ = try awaitState("The original document did not return") { () -> Bool? in
            guard let windows = attribute(appElement, "AXWindows") as? [AXUIElement],
                  windows.contains(where: { CFEqual($0, document) }),
                  !windows.contains(where: { CFEqual($0, preview) }) else { return nil }
            return sameDocument() && focusPlace() == "archive list" ? true : nil
        }
        return ["stops": stops, "returned": focusPlace(), "selected": guide, "action": "AXPress"]
    }
    try require(try Data(contentsOf: original) == before, "Inspector navigation changed the archive")
    report["untouched"] = true
}

func prepareWorkspaceDisplay(_ appearance: String) throws {
    // AppKit restores its own frame. Restoring settings.json cannot size
    // the Mac window, and the hosted Mac can start at 1024 x 768 points.
    display = CGDisplayBounds(CGMainDisplayID())
    if appearance == "light" && display.width < 1180 {
        let screen = CGMainDisplayID()
        let modes = CGDisplayCopyAllDisplayModes(screen, nil) as? [CGDisplayMode] ?? []
        let wide = modes.filter { $0.isUsableForDesktopGUI() && $0.width >= 1280 && $0.height >= 800 }
        if let mode = wide.min(by: { $0.width < $1.width }) {
            var configuration: CGDisplayConfigRef?
            try require(CGBeginDisplayConfiguration(&configuration) == .success
                && CGConfigureDisplayWithDisplayMode(configuration, screen, mode, nil) == .success
                && CGCompleteDisplayConfiguration(configuration, .forAppOnly) == .success,
                "Could not set a temporary wide display mode")
            display = try awaitState("The temporary display mode did not settle") {
                let area = CGDisplayBounds(screen)
                return area.width >= 1280 && area.height >= 800 ? area : nil
            }
        }
    }
    report["display_points"] = [display.width, display.height]
    report["backing_scale"] = NSScreen.main?.backingScaleFactor ?? 1
}

func checkWorkspace(_ appearance: String) throws {
    let source = fixtures.appendingPathComponent("Field notes.zip")
    let original = try Data(contentsOf: source)
    let name = "Alpine lake.png"
    try prepareWorkspaceDisplay(appearance)
    let project = output.appendingPathComponent("Projects", isDirectory: true)
    try FileManager.default.createDirectory(at: project, withIntermediateDirectories: false)
    for (archive, title) in [("Delivery.zip", "Letters.zip"), ("Duplicates.zip", "Maps.zip")] {
        try FileManager.default.copyItem(at: fixtures.appendingPathComponent(archive),
                                         to: project.appendingPathComponent(title))
    }
    let settings = projectSettings(project, appearance: appearance)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
    try Data(settings.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    report["input"] = "Quartz keyboard events. View can use AXPress if Control-F2 also fails in TextEdit."
    report["fixture"] = source.lastPathComponent
    report["appearance"] = appearance

    func summary(_ count: Int) -> String? {
        guard let window = archiveWindow() else { return nil }
        return children(window).filter { text($0, "AXRole") == "AXStaticText" }
            .compactMap { text($0, "AXValue") ?? label($0) }
            .first { $0.hasPrefix("\(count) selected · ") }
    }

    // Only the applied view may supply the caption. Columns and Icons
    // use selected AccessKit list options. Table layouts use outline rows.
    func observation(_ mode: String, _ count: Int, hidden: Bool) -> [String: Any]? {
        guard let window = archiveWindow(), let frame = bounds(window), display.contains(frame.integral),
              let selection = summary(count) else { return nil }
        let nodes = descendants(window)
        guard nodes.contains(where: { text($0, "AXRole") == "AXStaticText" && label($0) == mode }) else { return nil }
        let role: String
        if mode == "Columns" || mode == "Icons" {
            role = "AXStaticText"
            guard nodes.contains(where: {
                text($0, "AXRole") == role && label($0) == name && bounds($0) != nil
                    && ["true", "1"].contains(text($0, "AXSelected") ?? "")
            }) else { return nil }
        } else {
            role = "AXRow"
            // List shows complete paths. The Outline and Flat List use
            // the leaf name. Match the precise label of the active view.
            let first = mode == "List" ? "Illustrations/\(name)" : name
            let expected = count == 1 ? [first] : [first, "Blue hour.png", "First light.png"]
            guard expected.allSatisfy(isSelected) else { return nil }
        }
        let controls = appKitControls()
        guard let pathBar = controls["path_bar"] as? [String: Any],
              let items = pathBar["items"] as? [[String: Any]] else { return nil }
        let path = items.compactMap { ($0["label"] ?? $0["value"]) as? String }
        guard path.contains(where: { $0.contains("Illustrations") }),
              count > 1 || path.last?.contains(name) == true else { return nil }

        if hidden {
            guard controls["page_control"] == nil && controls["search_files"] == nil else { return nil }
        } else {
            guard selectedPage(controls) == "Overview" else { return nil }
            if count == 1 {
                guard nodes.contains(where: {
                    guard text($0, "AXRole") == "AXImage", let image = bounds($0) else { return false }
                    return image.midX > frame.midX && image.width > 80 && image.height > 60
                }) else { return nil }
            } else {
                guard nodes.contains(where: { label($0) == "\(count) Items" }) else { return nil }
            }
        }
        return ["mode": mode, "selection": selection, "window_points": [frame.width, frame.height],
                "selected_role": role, "path": path, "keyboard": focusPlace(),
                "inspector": hidden ? "hidden" : (count == 1 ? "image" : "selection")]
    }

    func scene(_ id: String, _ mode: String, _ count: Int = 1, hidden: Bool = false) throws -> [String: Any] {
        _ = try awaitState("\(id) did not expose the selected rows, path and Inspector in \(mode)") {
            observation(mode, count, hidden: hidden)
        }
        pause(0.35)
        guard let detail = observation(mode, count, hidden: hidden),
              let frame = archiveWindow().flatMap(bounds) else {
            throw Failure("\(id) changed before capture")
        }
        capture(id, frame: frame)
        try require(frames.last == id, "Could not capture \(id)")
        return detail
    }

    try start(source, showing: ["README.txt"])
    let size = try sizeWorkspace(appearance)
    try step("B02 disclose Illustrations and select its first image") {
        for _ in 0..<8 where !isSelected("Illustrations") {
            try key(Key.down, name: "Down")
        }
        try require(isSelected("Illustrations"), "The arrow keys did not reach Illustrations")
        _ = try awaitState("The selected folder has no three-image sample") {
            guard let window = archiveWindow() else { return nil as Bool? }
            return formText(window).contains("3 sample images") ? true : nil
        }
        // The separate pixel check compares the actual completed thumbnails.
        pause(1.5)
        capture("C20")
        try key(Key.right, name: "Right")
        _ = try awaitState("The disclosure did not show Alpine lake.png") { shown(name) ? true : nil }
        try key(Key.down, name: "Down")
        _ = try awaitState("The first image was not selected") { isSelected(name) ? true : nil }
        return try scene("B02", "Outline")
    }
    let initial = summary(1)
    for (id, digit, mode) in [("B04", "1", "List"), ("B05", "3", "Columns"), ("B06", "4", "Icons"),
                              ("B07", "5", "Flat List"), ("B02-return", "2", "Outline")] {
        try step("\(id) as \(mode)") {
            try key(keyCodes[Character(digit)]!.0, .maskCommand, name: "Command-\(digit)")
            let detail = try scene(id, mode)
            try require(summary(1) == initial, "The selected member size changed in \(mode)")
            return detail
        }
    }
    try step("B26 enlarge list icons without moving the lead to another image") {
        func pitch() -> CGFloat? {
            let rows = archiveRows()
            func center(_ file: String) -> CGFloat? {
                rows.first { node in
                    let value = label(node) ?? ""
                    return value == file || value.hasPrefix(file + ", ")
                }.flatMap(bounds)?.midY
            }
            guard let first = center(name), let second = center("Blue hour.png") else { return nil }
            return second - first
        }
        func toggle(from large: Bool) throws {
            let title = "Large List Icons"
            _ = try highlightViewItem(title)
            let mark = marks(menuItems(of: menuBarItem("View")))[title]
            try require(mark?.isEmpty == !large, "The menu did not reflect the icon size")
            try key(Key.returnKey, name: "Return (Large List Icons)")
        }
        guard let normal = pitch(), (19...21).contains(normal) else {
            throw Failure("Expected two adjacent standard rows before enlarging the icons")
        }
        try toggle(from: false)
        let large: CGFloat = try awaitState("The selected outline row did not enlarge") {
            guard let height = pitch(), (35...37).contains(height), focusPlace() == "archive list",
                  summary(1) == initial else { return nil }
            return height
        }
        var detail = try scene("B26", "Outline")
        try toggle(from: true)
        _ = try awaitState("The expanded branch, image or keyboard position did not return") {
            guard let height = pitch(), abs(height - normal) <= 0.5,
                  observation("Outline", 1, hidden: false) != nil,
                  focusPlace() == "archive list", summary(1) == initial else { return nil as Bool? }
            return true
        }
        detail["pitch_points"] = [normal, large, pitch() ?? 0]
        return detail
    }
    try step("M14 retain keyboard focus and the selected preview through Accessibility changes") {
        let workspace = NSWorkspace.shared
        let helper = URL(fileURLWithPath: CommandLine.arguments[0])
            .deletingLastPathComponent().appendingPathComponent("motion")
        // Ask a fresh process for the effective options. A toggle's AXValue
        // can change before the setting takes effect, and a long-lived
        // NSWorkspace can still report its launch values.
        func read(_ option: String) throws -> Bool {
            let command = Process(), data = Pipe()
            command.executableURL = helper
            command.arguments = ["read", option]
            command.standardOutput = data
            try command.run()
            let raw = String(decoding: data.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            command.waitUntilExit()
            guard command.terminationStatus == 0, let result = Bool(raw) else {
                throw Failure("Could not read the effective value of \(option)")
            }
            return result
        }
        func checkDisplay(_ value: Bool) throws {
            let until = Date().addingTimeInterval(10)
            repeat {
                let contrast = try read("--contrast")
                let transparency = try read("--transparency")
                report["display_options"] = [
                    "requested": value, "increase_contrast": contrast,
                    "reduce_transparency": transparency,
                    "observer_contrast": workspace.accessibilityDisplayShouldIncreaseContrast,
                    "observer_transparency": workspace.accessibilityDisplayShouldReduceTransparency
                ]
                if contrast == value && transparency == value { return }
                pause(0.35)
            } while Date() < until
            throw Failure("Contrast and transparency did not both reach \(value)")
        }
        func change(_ value: Bool) throws {
            // Increase Contrast can also enable Reduce Transparency and
            // disable its switch. Set contrast first and read both values.
            for option in ["--contrast", "--transparency"] {
                let command = Process()
                command.executableURL = helper
                command.arguments = [String(value), option]
                try command.run()
                command.waitUntilExit()
                try require(command.terminationStatus == 0, "Could not set \(option) to \(value)")
            }
            try checkDisplay(value)
            // Settings hides its own window asynchronously. Finder can
            // become frontmost just after the first activation request.
            // Only reactivate the process. Never set its focused control.
            var nextActivation = Date.distantPast
            _ = try awaitState("File selection or list focus did not settle after changing display options to \(value)") {
                if !foreground() && Date() >= nextActivation {
                    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
                    nextActivation = Date().addingTimeInterval(1)
                }
                let same = summary(1) == initial
                let outline = observation("Outline", 1, hidden: false) != nil
                report["display_return"] = ["active": foreground(), "keyboard": focusPlace(),
                                             "outline": outline, "same_selection": same] as [String: Any]
                guard foreground(), focusPlace() == "archive list", outline, same else { return nil as Bool? }
                return true
            }
        }
        try checkDisplay(false)
        guard focusPlace() == "archive list", let document = archiveWindow() else {
            throw Failure("M14 requires the default display and list focus")
        }
        try change(true)
        var detail = try scene("M14", "Outline")
        detail["increase_contrast"] = try read("--contrast")
        detail["reduce_transparency"] = try read("--transparency")
        detail["effective_options"] = report["display_options"]
        try change(false)
        // A highlight alone cannot prove the table kept its keyboard target.
        try key(Key.down, name: "Down")
        _ = try awaitState("Down did not reach Blue hour") { isSelected("Blue hour.png") ? true : nil }
        try key(Key.up, name: "Up")
        _ = try awaitState("Up did not restore Alpine lake") {
            observation("Outline", 1, hidden: false) != nil && summary(1) == initial ? true : nil
        }
        // Opening System Settings can change the hosted display and the
        // document frame. Check continuity before resizing, then restore
        // the test dimensions for the divider and full-screen checks.
        try checkDisplay(false)
        guard focusPlace() == "archive list",
              let current = archiveWindow(), CFEqual(document, current), let frame = bounds(current) else {
            throw Failure("Changing contrast lost the document or keyboard focus")
        }
        detail["after_settings_points"] = [frame.width, frame.height]
        try prepareWorkspaceDisplay(appearance)
        if frame.size != size || !display.contains(frame) {
            try require(try sizeWorkspace(appearance) == size, "The original workspace size was not restored")
        }
        _ = try awaitState("The original window, selection or focus did not return after changing contrast") {
            guard let window = archiveWindow(), CFEqual(document, window), bounds(window)?.size == size,
                  focusPlace() == "archive list", summary(1) == initial,
                  observation("Outline", 1, hidden: false) != nil else { return nil as Bool? }
            return true
        }
        detail["restored"] = true
        detail["restored_window_points"] = [size.width, size.height]
        return detail
    }
    try step("M06 use toolbar search and return to the archive") {
        try key(Key.f, .maskCommand, name: "Command-F")
        _ = try awaitState("Search did not take focus") { focusPlace() == "toolbar search" ? true : nil }
        capture("M06-search")
        try key(Key.escape, name: "Escape")
        _ = try awaitState("Search did not return focus to the list") { focusPlace() == "archive list" ? true : nil }
        try require(isSelected(name), "Search changed the selection")
        return ["focus": focusPlace()]
    }
    try step("M04 hide and restore Files and Inspector") {
        guard let window = archiveWindow(),
              let path = children(window).first(where: { text($0, "AXRole") == "AXList" }),
              let count = children(window).first(where: {
                  text($0, "AXRole") == "AXStaticText" && (text($0, "AXValue") ?? label($0)) == initial
              }), bounds(window)?.size == size, let expandedBar = bounds(path), let expandedLabel = bounds(count)
        else { throw Failure("No native path and count controls") }
        try key(11, .maskCommand, name: "Command-B")
        try key(34, .maskCommand, name: "Command-I")
        _ = try awaitState("The hidden panes still expose controls") {
            let controls = appKitControls()
            return controls["search_files"] == nil && controls["page_control"] == nil ? true : nil
        }
        var detail = try scene("M04", "Outline", hidden: true)
        guard bounds(window)?.size == size, let bar = bounds(path), let labelFrame = bounds(count) else {
            throw Failure("The path or document frame changed while hiding the panes")
        }
        let hidden = (bar.minX, labelFrame.maxX)
        // Taking the difference between the two native frames cancels
        // their insets. Never infer the divider position from the image.
        let files = expandedBar.minX - hidden.0
        let inspector = hidden.1 - expandedLabel.maxX
        let center = size.width - files - inspector
        report["pane_widths_points"] = [files, center, inspector]
        try require(abs(files - size.width * 0.18) <= 2 && abs(inspector - size.width * 0.33) <= 2
                    && abs(center - size.width * 0.49) <= 3,
                    "Default dividers did not follow the window (\(files), \(center), \(inspector))")
        try key(11, .maskCommand, name: "Command-B")
        try key(34, .maskCommand, name: "Command-I")
        _ = try awaitState("The sidebar and Inspector did not return") {
            let controls = appKitControls()
            return controls["search_files"] != nil && controls["page_control"] != nil ? true : nil
        }
        pause(0.35)
        for left in [true, false] {
            let trace = try checkPaneReversal(window, path: path, count: count, collapsed: hidden, left: left)
            detail[left ? "sidebar_peak" : "inspector_peak"] = trace["peak_fraction"]
        }
        try require(summary(1) == initial && isSelected(name), "The restored panes lost the selection")
        return detail
    }
    func preview(_ file: String, fullScreen: Bool) -> CGRect? {
        guard let window = children(appElement, "AXWindows").first(where: {
            text($0, "AXTitle") == "\(file) — Preview"
        }), let rect = bounds(window), display.contains(rect.integral),
            text(window, "AXFullScreen") == (fullScreen ? "true" : "false") else { return nil }
        return rect
    }

    // The title is correct while the picture still loads, and Quick Look
    // draws it without an image element. Look for a color of the picture
    // in the window itself.
    func awaitPicture(_ file: String, fullScreen: Bool, color: [Int]) throws -> TimeInterval {
        let started = Date()
        let sample = FileManager.default.temporaryDirectory
            .appendingPathComponent("arcforge-picture-\(UUID().uuidString).png")
        defer { try? FileManager.default.removeItem(at: sample) }
        _ = try awaitState("The preview did not draw \(file)", timeout: 15) {
            guard let area = preview(file, fullScreen: fullScreen)?.integral else { return nil as Bool? }
            let rect = [area.minX, area.minY, area.width, area.height].map { String(Int($0)) }
            let command = Process()
            command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
            command.arguments = ["-x", "-t", "png", "-R" + rect.joined(separator: ","), sample.path]
            guard (try? command.run()) != nil else { return nil }
            command.waitUntilExit()
            guard command.terminationStatus == 0, let data = try? Data(contentsOf: sample),
                  let image = NSBitmapImageRep(data: data)?.cgImage,
                  let space = CGColorSpace(name: CGColorSpace.sRGB) else { return nil }
            let width = image.width, height = image.height
            var rgba = [UInt8](repeating: 0, count: width * height * 4)
            let drawn = rgba.withUnsafeMutableBytes { raw in
                guard let context = CGContext(data: raw.baseAddress, width: width, height: height,
                                              bitsPerComponent: 8, bytesPerRow: width * 4, space: space,
                                              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
                else { return false }
                context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
                return true
            }
            guard drawn else { return nil }
            var matches = 0
            for y in stride(from: 0, to: height, by: 4) {
                for x in stride(from: 0, to: width, by: 4) {
                    let at = (y * width + x) * 4
                    if (0..<3).allSatisfy({ abs(Int(rgba[at + $0]) - color[$0]) <= 12 }) { matches += 1 }
                }
            }
            return matches >= 200 ? true : nil
        }
        return Date().timeIntervalSince(started)
    }

    func waitForList(_ file: String) throws {
        _ = try awaitState("The preview did not return to \(file)", timeout: 12) {
            let open = children(appElement, "AXWindows").contains {
                text($0, "AXTitle")?.hasSuffix("— Preview") == true
            }
            return !open && archiveHasKeyboard() && isSelected(file) ? true : nil
        }
    }

    try step("C10 Space opens the image and returns to the same row") {
        let frame = archiveWindow().flatMap(bounds)
        let before = archiveRows().first(where: { label($0)?.hasPrefix(name) == true }).flatMap(bounds)
        try key(Key.space, name: "Space")
        _ = try awaitState("Space did not open the selected image", timeout: 15) {
            preview(name, fullScreen: false)
        }
        let loading = try awaitPicture(name, fullScreen: false, color: [36, 85, 143])
        pause(0.7)
        guard let rect = preview(name, fullScreen: false) else { throw Failure("Preview disappeared") }
        capture("C10", frame: rect)
        try key(Key.escape, name: "Escape")
        try waitForList(name)
        try require(archiveWindow().flatMap(bounds) == frame, "Space changed the document frame")
        guard let before, let after = archiveRows().first(where: { label($0)?.hasPrefix(name) == true }).flatMap(bounds)
        else { throw Failure("No selected row bounds after closing Preview") }
        try require(abs(before.midY - after.midY) <= 1, "The preview moved the scroll position")
        return ["row_y_before": before.midY, "row_y_after": after.midY, "picture_seconds": loading]
    }
    try step("C11 browse images in full screen, then exit one layer at a time") {
        guard let before = archiveWindow().flatMap(bounds) else { throw Failure("No document before full screen") }
        func recordDocument(_ stage: String) {
            if let frame = archiveWindow().flatMap(bounds) {
                report["document_\(stage)"] = [frame.minX, frame.minY, frame.width, frame.height]
            }
        }
        recordDocument("before_full_screen")
        try require(before.size == size, "Space changed the document size to \(before)")
        var detail = try highlightViewItem("Browse Images in Full Screen")
        try key(Key.returnKey, name: "Return")
        _ = try awaitState("The first image did not enter full screen", timeout: 15) {
            preview(name, fullScreen: true)
        }
        pause(1.0)
        recordDocument("in_full_screen")
        try key(Key.right, name: "Right")
        let second = "Blue hour.png"
        _ = try awaitState("Right did not move to Blue hour") { preview(second, fullScreen: true) }
        detail["picture_seconds"] = try awaitPicture(second, fullScreen: true, color: [30, 50, 201])
        pause(0.6)
        guard let rect = preview(second, fullScreen: true) else { throw Failure("Lost full screen") }
        capture("C11", frame: rect)
        try key(Key.escape, name: "Escape (full screen)")
        _ = try awaitState("Escape closed the window or left it full screen", timeout: 15) {
            preview(second, fullScreen: false)
        }
        recordDocument("at_full_screen_exit")
        pause(1.0)
        _ = try awaitState("The document did not return to \(before) after full screen") {
            guard let frame = archiveWindow().flatMap(bounds) else { return nil as Bool? }
            report["document_after_full_screen"] = [frame.minX, frame.minY, frame.width, frame.height]
            return frame == before ? true : nil
        }
        try key(Key.escape, name: "Escape (preview)")
        try waitForList(second)
        try require(archiveWindow().flatMap(bounds) == before, "Closing Preview changed the document frame")
        detail["last_image"] = second
        try key(Key.up, name: "Up")
        _ = try awaitState("Could not return to the first image") { observation("Outline", 1, hidden: false) }
        return detail
    }
    try step("C11 Space closes a full-screen preview in one step") {
        guard let before = archiveWindow().flatMap(bounds) else { throw Failure("No document before full screen") }
        let detail = try highlightViewItem("Browse Images in Full Screen")
        try key(Key.returnKey, name: "Return")
        _ = try awaitState("The selected image did not enter full screen", timeout: 15) {
            preview(name, fullScreen: true)
        }
        pause(1.0)
        try key(Key.space, name: "Space (close the full-screen preview)")
        try waitForList(name)
        _ = try awaitState("Space did not restore the document frame and selection") {
            archiveWindow().flatMap(bounds) == before && isSelected(name) ? true : nil
        }
        return detail
    }
    try step("D01 extend through First light.png") {
        try key(Key.down, .maskShift, name: "Shift-Down")
        try key(Key.down, .maskShift, name: "Shift-Down")
        _ = try awaitState("The range did not contain exactly the three illustrations") {
            [name, "Blue hour.png", "First light.png"].allSatisfy(isSelected) && summary(3) != nil ? true : nil
        }
        return try scene("D01-selection", "Outline", 3)
    }
    try step("I25 dismiss the sharing picker without choosing a service") {
        try dismissSystemSharing()
    }
    try step("B12 search in Files while the archive is filtered") {
        var detail = try checkSidebarSearch(project)
        let visible = try scene("B12", "Outline")
        try require(visible["keyboard"] as? String == "toolbar search" && textFromFocus() == "alpine",
                    "Refreshing the remaining image took the search focus")
        detail["inspector"] = visible["inspector"]
        return detail
    }
    let after = try Data(contentsOf: source)
    try require(original == after, "Browsing modified the archive")
    report["untouched"] = true
}

// The guest creates a unique disposable keychain. Check its search list
// again before starting ArcForge. Never read a field value or take a screen
// capture in this replay, including on failure.
func keychainFixture() throws {
    guard disposableWorkspaceReplay(), let path = environment["REPLAY_KEYCHAIN"],
          let phase = environment["KEYCHAIN_PHASE"] else { throw Failure("Use the disposable Keychain runner") }
    let store = URL(fileURLWithPath: path)
    let parent = store.deletingLastPathComponent()
    var folder = stat(), item = stat()
    try require(parent.lastPathComponent.hasPrefix("ArcForgeReplay-")
        && path == "/private/tmp/\(parent.lastPathComponent)/Workspace.keychain-db"
        && lstat(parent.path, &folder) == 0 && folder.st_uid == geteuid()
        && folder.st_mode & S_IFMT == S_IFDIR && folder.st_mode & 0o077 == 0
        && lstat(path, &item) == 0 && item.st_uid == geteuid() && item.st_mode & S_IFMT == S_IFREG,
        "Expected an isolated replay keychain")

    func checkStore() throws {
        for option in ["list-keychains", "default-keychain"] {
            let process = Process(), data = Pipe()
            process.executableURL = URL(fileURLWithPath: "/usr/bin/security")
            process.arguments = [option, "-d", "user"]
            process.standardOutput = data
            try process.run()
            let names = String(decoding: data.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            process.waitUntilExit()
            try require(process.terminationStatus == 0 && names == "\"\(path)\"",
                        "Expected only the dedicated fixture keychain")
        }
    }
    try require(["remember", "locked", "forget", "replace", "activity"].contains(phase), "Unknown phase")
    let first = fixtures.appendingPathComponent("Encrypted ZIP Fixture.zip")
    let second = fixtures.appendingPathComponent("Second.zip")
    let moved = fixtures.appendingPathComponent("Moved.zip")
    var source = first
    var name: String { source.lastPathComponent }
    let original = try Data(contentsOf: source)
    var processes = Set<pid_t>()

    func startFixture() throws {
        try checkStore()
        try start(source, showing: [phase == "replace" ? "Previous.txt" : "copy.txt"])
        try require(windowTitle() == name && processes.insert(application.processIdentifier).inserted,
                    "Expected the fixture in a new process")
    }
    func quitFixture() throws {
        try ready()
        try key(Key.q, .maskCommand, name: "Command-Q")
        _ = try awaitState("The document did not quit") { application.isRunning ? nil : true }
    }
    func ready() throws {
        _ = try awaitState("Wrong archive window") {
            if !foreground() { _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate() }
            return archiveHasKeyboard() && windowTitle() == name && sheets().isEmpty ? true : nil
        }
    }
    func testArchive() throws {
        // Reading the store takes a moment, in which a cold launch can
        // lose the front.
        try checkStore()
        try ready()
        try key(Key.t, .maskCommand, name: "Command-T")
    }
    func control(_ root: AXUIElement, _ title: String, role: String = "AXButton") -> AXUIElement? {
        descendants(root).first { text($0, "AXRole") == role && label($0) == title }
    }
    func press(_ node: AXUIElement) throws {
        try require(AXUIElementPerformAction(node, "AXPress" as CFString) == .success, "Could not press a fixture control")
        pause(0.35)
    }
    func verified() throws {
        let button = try awaitState("Expected integrity for all seven entries", timeout: 25) {
            guard let sheet = sheet(withButton: ["OK"]),
                  descendants(sheet).contains(where: { label($0) == "All 7 entries in “\(name)” are intact." })
            else { return nil as AXUIElement? }
            return control(sheet, "OK")
        }
        try press(button)
        pause(0.75)
        print("Verified all seven entries in the test ZIP")
    }
    func prompt(locked: Bool, title: String? = nil, rejected: Bool = false) throws -> AXUIElement {
        try awaitState("Expected a focused secure opt-in prompt with locked=\(locked)") {
            guard foreground(), let question = sheet(withButton: ["OK"]),
                  let field = focused(), text(field, "AXSubrole") == "AXSecureTextField",
                  descendants(question).contains(where: { CFEqual(field, $0) }),
                  let choice = control(question, "Remember this password in my keychain", role: "AXCheckBox"),
                  text(choice, "AXValue") == (rejected ? "1" : "0") else { return nil }
            let words = descendants(question).filter { text($0, "AXRole") == "AXStaticText" }.compactMap(label)
            guard words.contains("Enter the password for “\(title ?? name)”."),
                  words.contains(where: { $0.contains("The password remembered in the keychain does not open") }) == rejected,
                  words.contains(where: { $0.contains("The keychain is locked") }) == locked else { return nil }
            return choice
        }
    }
    func enter(remember: Bool) throws {
        let choice = try prompt(locked: !remember)
        // Enter the checked-in conformance value in the verified ArcForge
        // sheet only. The driver never interacts with system unlock dialogs.
        try type("arcforge-77", name: "public conformance fixture")
        if remember { try press(choice) }
        try require(text(choice, "AXValue") == (remember ? "1" : "0"), "Unexpected remember choice")
        try checkStore()
        try key(Key.returnKey, name: "Return")
        try verified()
    }
    func choose(_ title: String) throws {
        try ready()
        try operation("Archive")
        _ = try moveHighlight(to: title, key: Key.down, name: "Down", maximum: 48) {
            menuItems(of: menuBarItem("Archive"))
        }
        try checkStore()
        try key(Key.returnKey, name: "Return")
    }
    func confirmed(_ status: String) throws {
        _ = try awaitState("Missing confirmation of the Keychain operation") {
            guard let window = archiveWindow(), descendants(window).contains(where: { label($0) == status })
            else { return nil as Bool? }
            return true
        }
    }
    func cancelFromSettings() throws {
        try ready()
        let (settings, list) = try openSettings()
        guard let index = settingsPages(list).titles.firstIndex(of: "Passwords") else {
            throw Failure("Expected the Passwords page")
        }
        try showSettingsPage(index, in: list)
        func confirmation() -> AXUIElement? {
            let attached = children(settings, "AXSheets") + children(settings).filter { text($0, "AXRole") == "AXSheet" }
            return attached.first { control($0, "Forget All") != nil }
        }
        try checkStore()
        try pressFormButton("Forget All…", on: settings) { confirmation() != nil }
        _ = try awaitState("The Passwords page needs a sheet with Cancel as the default") {
            guard let dialog = confirmation(), let cancel = control(dialog, "Cancel"),
                  let primary = element(dialog, "AXDefaultButton"), CFEqual(cancel, primary)
            else { return nil as Bool? }
            return true
        }
        try key(Key.returnKey, name: "Return (Cancel in Passwords)")
        _ = try awaitState("Return did not leave the Passwords page intact") {
            guard confirmation() == nil, settingsPages(list).selected == index,
                  let owner = element(appElement, "AXFocusedWindow"), CFEqual(owner, settings)
            else { return nil as Bool? }
            return true
        }
        try closeSettings(showing: "copy.txt")
    }
    func forgetAll(cancel: Bool) throws {
        try choose("Forget All Remembered Passwords…")
        let confirmation = try awaitState("Expected a confirmation with Cancel as the default") {
            guard let dialog = sheet(withButton: ["Forget All"]), let cancel = control(dialog, "Cancel"),
                  let primary = element(dialog, "AXDefaultButton"), CFEqual(cancel, primary)
            else { return nil as AXUIElement? }
            return dialog
        }
        if cancel {
            try key(Key.returnKey, name: "Return (Cancel)")
        } else {
            guard let forget = control(confirmation, "Forget All") else { throw Failure("Missing Forget All action") }
            try checkStore()
            try press(forget)
            try confirmed("Forgot 2 archive passwords remembered in the keychain.")
        }
        pause(0.5)
    }

    // Each replacement is a different synthetic archive at the same path.
    // The title of the previous ZIP and its physical selection must survive
    // canceling the remembered-password sheet.
    func checkReplacements() throws {
        let previous = fixtures.appendingPathComponent("Previous.zip")
        let prior = try Data(contentsOf: previous)
        let target = fixtures.appendingPathComponent("Revised.7z")
        let a = try Data(contentsOf: fixtures.appendingPathComponent("Apricot.7z"))
        let b = try Data(contentsOf: fixtures.appendingPathComponent("Plum.7z"))
        try a.write(to: target, options: .withoutOverwriting)
        func open() throws {
            source = previous
            try startFixture()
            if !isSelected("Previous.txt") { try key(Key.down, name: "Down") }
            _ = try awaitState("The previous ZIP needs a selected row") {
                isSelected("Previous.txt") ? true : nil
            }
            try ready()
            guard let item = menuItems(of: menuBarItem("File")).first(where: {
                text($0, "AXTitle") == "Open by Path…"
            }) else { throw Failure("Expected Open by Path") }
            _ = AXUIElementPerformAction(item, "AXPress" as CFString)
            _ = try awaitState("Expected the Open by Path field") {
                sheet(withButton: ["Open"]) != nil && foreground() && focusIsTextField() ? true : nil
            }
            try paste(target.path, name: target.lastPathComponent)
            _ = try awaitState("The path did not reach Open by Path") {
                focused().flatMap { text($0, "AXValue") } == target.path ? true : nil
            }
            try checkStore()
            try key(Key.returnKey, name: "Return (Open)")
        }
        func accepted(_ recipe: String) throws {
            _ = try awaitState("The verified 7z did not replace the original ZIP", timeout: 25) {
                guard windowTitle() == target.lastPathComponent, sheets().isEmpty, shown(recipe + ".txt"),
                      archiveHasKeyboard() else { return nil as Bool? }
                return true
            }
            source = target
            pause(1)
            try quitFixture()
            try require(Data(contentsOf: target) == (recipe == "Apricot" ? a : b), "The revised archive changed")
        }
        func submit(_ recipe: String, replacing: Bool, save: Bool) throws {
            let choice = try prompt(locked: false, title: target.lastPathComponent, rejected: replacing)
            try type(recipe, name: "synthetic header fixture")
            if replacing != save { try press(choice) }
            try require(text(choice, "AXValue") == (save ? "1" : "0"), "Unexpected replacement choice")
            try checkStore()
            try key(Key.returnKey, name: "Return")
            try accepted(recipe)
        }

        try open()
        try submit("Apricot", replacing: false, save: true)
        try b.write(to: target, options: .atomic)
        try open()
        guard let owner = archiveWindow() else { throw Failure("Expected the previous archive") }
        _ = try prompt(locked: false, title: target.lastPathComponent, rejected: true)
        try key(Key.escape, name: "Escape")
        try ready()
        try require(archiveWindow().map { CFEqual($0, owner) } == true && isSelected("Previous.txt"),
                    "Cancel lost the previous selection")
        try quitFixture()
        // The rejected item was discarded even though the user canceled.
        try open()
        try submit("Plum", replacing: false, save: true)
        try a.write(to: target, options: .atomic)
        try open()
        try submit("Apricot", replacing: true, save: true)
        try open()
        try accepted("Apricot")
        try b.write(to: target, options: .atomic)
        try open()
        try submit("Plum", replacing: true, save: false)
        try open()
        _ = try prompt(locked: false, title: target.lastPathComponent)
        try key(Key.escape, name: "Escape")
        try quitFixture()
        try require(Data(contentsOf: previous) == prior && Data(contentsOf: target) == b, "Revised input changed")
    }

    if phase == "replace" {
        try checkReplacements()
        return
    }
    // E04. The archive that the Keychain remembers was replaced by one with
    // another password. A 7z has no check value, so only reading it shows
    // that. A larger extraction into the same folder comes first, which
    // leaves time to send this one to the background.
    func checkActivityRetry() throws {
        let manager = FileManager.default
        let previous = fixtures.appendingPathComponent("Previous.zip")
        let prior = try Data(contentsOf: previous)
        let survey = fixtures.appendingPathComponent("Survey.7z")
        let maps = fixtures.appendingPathComponent("Maps.zip")
        let old = try Data(contentsOf: fixtures.appendingPathComponent("Survey Apricot.7z"))
        let new = try Data(contentsOf: fixtures.appendingPathComponent("Survey Plum.7z"))
        let projects = fixtures.appendingPathComponent("Projects", isDirectory: true)
        let result = projects.appendingPathComponent("Survey-extracted", isDirectory: true)
        _ = try python("""
        import sys, zipfile
        with zipfile.ZipFile(sys.argv[1], "x") as archive:
            archive.writestr("Index.txt", "Maps")
            for n in range(40000):
                archive.writestr("Points/Zone %03d/Point %05d.txt" % (n // 100, n), str(n))
        """, [maps.path])

        func open(_ archive: URL, showing row: String) throws {
            guard let item = menuItems(of: menuBarItem("File")).first(where: {
                text($0, "AXTitle") == "Open by Path…"
            }) else { throw Failure("Expected Open by Path") }
            _ = AXUIElementPerformAction(item, "AXPress" as CFString)
            _ = try awaitState("Expected the Open by Path field") {
                sheet(withButton: ["Open"]) != nil && foreground() && focusIsTextField() ? true : nil
            }
            try paste(archive.path, name: archive.lastPathComponent)
            _ = try awaitState("The path did not reach Open by Path") {
                focused().flatMap { text($0, "AXValue") } == archive.path ? true : nil
            }
            try key(Key.returnKey, name: "Return (Open)")
            source = archive
            _ = try awaitState("\(archive.lastPathComponent) did not open", timeout: 25) {
                windowTitle() == name && sheets().isEmpty && archiveHasKeyboard() && shown(row) ? true : nil
            }
        }
        func pressFast(_ title: String, on form: AXUIElement) throws {
            guard let item = control(form, title) else { throw Failure("Missing \(title)") }
            keyLog.append("AXPress (\(title))")
            try require(AXUIElementPerformAction(item, "AXPress" as CFString) == .success, "Could not press \(title)")
        }
        func continueInBackground(_ plan: AXUIElement) throws {
            try pressFast("Extract", on: plan)
            let progress = try awaitState("The extraction ended before it could go to the background",
                                          timeout: 9, interval: 0.02) {
                sheets().first { buttons($0).contains("Continue in Background") }
            }
            try pressFast("Continue in Background", on: progress)
            _ = try awaitState("The document did not return") { sheets().isEmpty && archiveHasKeyboard() ? true : nil }
        }
        func intact(asking recipe: String?) throws {
            source = survey
            try checkStore()
            try start(survey, showing: ["Photos.bin", "Route.txt"])
            try testArchive()
            if let recipe {
                let choice = try prompt(locked: false)
                try type(recipe, name: "synthetic content fixture")
                try press(choice)
                try require(text(choice, "AXValue") == "1", "Remember was not chosen")
                try checkStore()
                try key(Key.returnKey, name: "Return")
            }
            let button = try awaitState("Expected both entries of Survey.7z to be intact", timeout: 90) {
                guard let sheet = sheet(withButton: ["OK"]),
                      descendants(sheet).contains(where: { label($0) == "All 2 entries in “Survey.7z” are intact." })
                else { return nil as AXUIElement? }
                return control(sheet, "OK")
            }
            try press(button)
            pause(0.75)
            try quitFixture()
        }
        // Survey.7z waits behind Maps.zip, and Previous.zip is in front
        // before its password is refused.
        func waitInBackground() throws -> AXUIElement {
            _ = try python("""
            import pathlib, shutil, sys
            folder = pathlib.Path(sys.argv[1])
            shutil.rmtree(folder, ignore_errors=True)
            folder.mkdir()
            """, [projects.path])
            source = maps
            try start(maps, showing: ["Index.txt", "Points"])
            try ready()
            try key(Key.r, .maskCommand, name: "Command-R")
            let plan = try openProjectsPlan(in: projects)
            try chooseExtractionOption("Directly in “Projects”", from: extractionPopup("Placement", on: plan))
            _ = try awaitState("The direct destination was never confirmed") {
                guard let form = sheet(withButton: ["More Options"]),
                      formText(form).contains("Directly in “Projects”") else { return nil as Bool? }
                return true
            }
            guard let direct = sheet(withButton: ["More Options"]) else { throw Failure("No extraction plan") }
            try continueInBackground(direct)
            try open(survey, showing: "Route.txt")
            try key(Key.r, .maskCommand, name: "Command-R")
            try continueInBackground(try openProjectsPlan(in: projects))
            try open(previous, showing: "Previous.txt")
            try key(Key.down, name: "Down")
            _ = try awaitState("The front archive needs a selected row") { isSelected("Previous.txt") ? true : nil }
            return try waitingJob()
        }
        func activity() throws -> AXUIElement {
            if !foreground() { _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate() }
            try key(Key.zero, [.maskAlternate, .maskCommand], name: "Option-Command-0")
            return try awaitState("Missing Activity") {
                guard let log = children(appElement, "AXWindows").first(where: {
                          text($0, "AXIdentifier") == "ArcForgeActivity" }),
                      let front = element(appElement, "AXFocusedWindow"), CFEqual(front, log)
                else { return nil }
                return log
            }
        }
        // Select the row of Survey.7z with the arrow keys, wherever other
        // jobs moved it. The table is a new one whenever the buttons change.
        func selectSurvey(_ log: AXUIElement, saying state: String, timeout: TimeInterval) throws {
            _ = try awaitState("Survey.7z does not show “\(state)” in Activity", timeout: timeout, interval: 0.4) {
                guard let table = descendants(log).first(where: { text($0, "AXRole") == "AXTable" }) else {
                    return nil as Bool?
                }
                let rows = children(table, "AXRows")
                guard let target = rows.firstIndex(where: { formText($0).contains("Survey.7z") }) else {
                    return nil as Bool?
                }
                let chosen = children(table, "AXSelectedRows").first
                let current = chosen.flatMap { row in rows.firstIndex { CFEqual($0, row) } }
                if current != target {
                    try? key((current ?? -1) < target ? Key.down : Key.up, name: "arrow in Activity")
                    return nil
                }
                return formText(rows[target]).contains(where: { $0.contains(state) }) ? true : nil
            }
        }
        func waitingJob() throws -> AXUIElement {
            let log = try activity()
            try selectSurvey(log, saying: "Waiting for password", timeout: 150)
            _ = try awaitState("Review is not available") {
                control(log, "Review…").flatMap { text($0, "AXEnabled") }.map { ["true", "1"].contains($0) } == true
                    ? true : nil
            }
            try require(!manager.fileExists(atPath: result.path), "The waiting job made its folder")
            return log
        }
        // The question is on the front document, names Survey.7z and never
        // assumes consent to change the Keychain.
        func review(_ log: AXUIElement, saying reason: String) throws -> AXUIElement {
            try pressFast("Review…", on: log)
            return try awaitState("Expected a focused, empty question about Survey.7z") {
                guard foreground(), windowTitle() == "Previous.zip", let question = sheet(withButton: ["OK"]),
                      let field = focused(), text(field, "AXSubrole") == "AXSecureTextField",
                      descendants(question).contains(where: { CFEqual(field, $0) }),
                      (text(field, "AXValue") ?? "").isEmpty,
                      let choice = control(question, "Remember this password in my keychain", role: "AXCheckBox"),
                      text(choice, "AXValue") == "0" else { return nil as AXUIElement? }
                let words = formText(question)
                return words.contains("Enter the password for “Survey.7z”.")
                    && words.contains(where: { $0.contains(reason) && $0.contains("waiting in Activity") }) ? choice : nil
            }
        }
        func answer(_ recipe: String, _ choice: AXUIElement, remember: Bool) throws {
            try type(recipe, name: "synthetic content fixture")
            if remember { try press(choice) }
            try require(text(choice, "AXValue") == (remember ? "1" : "0"), "Unexpected remember choice")
            try checkStore()
            try key(Key.returnKey, name: "Return")
            _ = try awaitState("The question did not close") { sheets().isEmpty ? true : nil }
        }
        func finished() throws {
            try selectSurvey(activity(), saying: "Extracted 2 files", timeout: 90)
            _ = try python("""
            import hashlib, pathlib, sys
            files = {p.name: p.read_bytes() for p in pathlib.Path(sys.argv[1]).iterdir()}
            noise = b"".join(hashlib.sha256(b"%d" % n).digest() for n in range(1 << 20))
            assert files == {"Photos.bin": noise, "Route.txt": b"First light\\n"}, sorted(files)
            """, [result.path])
            try key(Key.w, .maskCommand, name: "Command-W (close Activity)")
            _ = try awaitState("Closing Activity lost the selection of the front archive") {
                archiveHasKeyboard() && isSelected("Previous.txt") ? true : nil
            }
            try quitFixture()
        }

        try old.write(to: survey, options: .withoutOverwriting)
        try intact(asking: "Apricot")

        // The remembered password belongs to the archive that was here.
        try new.write(to: survey, options: .atomic)
        let remembered = "The password remembered in the keychain does not open"
        var log = try waitInBackground()
        // The only frames of this driver mode. Neither one shows an answer.
        capture("E04-activity", frame: bounds(log))
        _ = try review(log, saying: remembered)
        capture("E04-question")
        try key(Key.escape, name: "Escape")
        _ = try awaitState("Escape did not close the question") { sheets().isEmpty ? true : nil }
        log = try waitingJob()
        print("E04 a stale Keychain password waited in Activity, also after Cancel")
        try answer("Cherry", review(log, saying: remembered), remember: true)
        log = try waitingJob()
        print("E04 a wrong password left the job waiting")
        try answer("Plum", review(log, saying: "password"), remember: true)
        try finished()
        try intact(asking: nil)
        print("E04 the verified password finished the job and replaced the remembered one")

        // Without consent the Keychain keeps what it has.
        try old.write(to: survey, options: .atomic)
        log = try waitInBackground()
        try answer("Apricot", review(log, saying: remembered), remember: false)
        try finished()
        try new.write(to: survey, options: .atomic)
        try intact(asking: nil)
        print("E04 a password for one time left the Keychain alone")
        try require(Data(contentsOf: previous) == prior && Data(contentsOf: survey) == new, "An input changed")
    }

    if phase == "activity" {
        try checkActivityRetry()
        return
    }

    try startFixture()
    try testArchive()
    switch phase {
    case "remember":
        try enter(remember: true)
        try quitFixture()
        try FileManager.default.copyItem(at: first, to: second)
        source = second
        try startFixture()
        try testArchive()
        try enter(remember: true)
    case "locked":
        try enter(remember: false)
        print("J11 verified the fixture once while the test keychain was locked")
    case "forget":
        // The locked lookup left the original item intact. Forgetting the
        // first file keeps both this session and the second item's access.
        try verified()
        try choose("Forget Remembered Password")
        try confirmed("Forgot the password remembered in the keychain for “\(name)”.")
        try testArchive()
        try verified()
        try quitFixture()
        source = second
        try startFixture()
        try testArchive()
        try verified()
        try quitFixture()
        // Forget All must also remove the item whose file has moved.
        print("H21 kept the first session and the separate item for the second ZIP")
        try FileManager.default.moveItem(at: second, to: moved)
        source = first
        try startFixture()
        try testArchive()
        try enter(remember: true)
        try forgetAll(cancel: true)
        try cancelFromSettings()
        try quitFixture()
        try startFixture()
        try testArchive()
        try verified()
        try forgetAll(cancel: false)
        try testArchive()
        try verified()
        try quitFixture()
        try FileManager.default.moveItem(at: moved, to: second)
        for file in [first, second] {
            source = file
            try startFixture()
            try testArchive()
            _ = try prompt(locked: false)
            try key(Key.escape, name: "Escape")
            pause(0.5)
            try quitFixture()
        }
        print("J17 required passwords for both paths after Forget All")
    default: throw Failure("Unknown phase")
    }
    if application.isRunning { try quitFixture() }
    try require(Data(contentsOf: first) == original, "The first ZIP changed")
    try require(Data(contentsOf: second) == original, "The second ZIP changed")
}

if auditTool == "--workspace-keychain" {
    do {
        try keychainFixture()
        exit(0)
    } catch {
        if application.isRunning {
            application.terminate()
            application.waitUntilExit()
        }
        fputs("The Keychain fixture check failed.\n", stderr)
        exit(1)
    }
}

if ["--workspace-inspector", "--workspace-light", "--workspace-dark", "--workspace-extract", "--workspace-cancel", "--workspace-settings", "--workspace-help", "--workspace-installers",
    "--workspace-moved", "--workspace-denied", "--workspace-toolbar", "--workspace-columns", "--workspace-reading", "--workspace-budgets", "--workspace-checksum", "--workspace-dividers", "--workspace-search",
    "--workspace-context", "--workspace-private-quit", "--workspace-photo", "--workspace-navigation", "--workspace-filter", "--workspace-files", "--workspace-direct", "--workspace-close", "--workspace-members", "--workspace-additions", "--workspace-comment", "--workspace-inside", "--workspace-movement", "--workspace-drop-test", "--workspace-drop-open", "--workspace-collection", "--workspace-policies", "--workspace-relocation", "--workspace-forks", "--workspace-updates", "--workspace-trash", "--workspace-preparing", "--workspace-preferences", "--workspace-flat", "--workspace-creation", "--workspace-create-free", "--workspace-presets", "--workspace-empty", "--workspace-protection", "--workspace-sidecars", "--workspace-metadata", "--workspace-share", "--workspace-plan", "--workspace-waiting", "--workspace-waiting-stop", "--workspace-progress", "--workspace-progress-stop", "--workspace-progress-close", "--workspace-progress-switch", "--workspace-split-stop",
        "--workspace-split-open-stop", "--workspace-split-open-done", "--workspace-split-large", "--workspace-split",
    "--workspace-save", "--workspace-batch", "--workspace-documents", "--workspace-opening", "--workspace-records",
    "--workspace-transfer", "--workspace-nested", "--workspace-mail", "--workspace-listing",
    "--workspace-names", "--workspace-tools", "--workspace-recovery", "--workspace-repair", "--workspace-folders"].contains(auditTool) {
    do {
        let reader = assisted ? runningReader() : nil
        if assisted {
            try require(["--workspace-extract", "--workspace-cancel", "--workspace-save",
                         "--workspace-moved", "--workspace-denied"].contains(auditTool),
                        "Unsupported VoiceOver operation")
            try require(reader != nil, "VoiceOver did not start before opening the document")
        }
        // Each invocation has its own temporary display configuration.
        // Establish the wide desktop before launching the document.
        if ["--workspace-reading", "--workspace-budgets", "--workspace-checksum", "--workspace-dividers", "--workspace-context", "--workspace-private-quit", "--workspace-photo", "--workspace-navigation", "--workspace-filter",
            "--workspace-files", "--workspace-direct", "--workspace-close", "--workspace-members", "--workspace-additions", "--workspace-comment", "--workspace-inside", "--workspace-movement", "--workspace-drop-test", "--workspace-drop-open", "--workspace-collection", "--workspace-policies", "--workspace-relocation", "--workspace-forks", "--workspace-updates", "--workspace-trash", "--workspace-preparing", "--workspace-preferences", "--workspace-flat", "--workspace-creation", "--workspace-create-free", "--workspace-presets", "--workspace-empty", "--workspace-protection", "--workspace-sidecars", "--workspace-metadata", "--workspace-share", "--workspace-plan", "--workspace-waiting", "--workspace-waiting-stop", "--workspace-progress", "--workspace-progress-stop", "--workspace-progress-close", "--workspace-progress-switch", "--workspace-split-stop",
                "--workspace-split-open-stop", "--workspace-split-open-done", "--workspace-split-large", "--workspace-split"].contains(auditTool) {
            report["initial_display_points"] = [display.width, display.height]
            try prepareWorkspaceDisplay("light")
        }
        if auditTool == "--workspace-inspector" {
            try checkInspectorKeyboard()
        } else if auditTool == "--workspace-recovery" {
            try checkWorkspaceRecovery()
        } else if auditTool == "--workspace-installers" {
            try checkWorkspaceInstallers()
        } else if auditTool == "--workspace-help" {
            try checkWorkspaceHelp()
        } else if auditTool == "--workspace-settings" {
            try checkWorkspaceSettings()
        } else if auditTool == "--workspace-toolbar" {
            try require(disposableWorkspaceReplay(), "Customize Toolbar requires a dedicated disposable guest")
            try checkWorkspaceToolbar()
        } else if auditTool == "--workspace-dividers" {
            try checkWorkspaceDividers()
        } else if auditTool == "--workspace-checksum" {
            try checkWorkspaceChecksum()
        } else if auditTool == "--workspace-reading" {
            try checkWorkspaceReading()
        } else if auditTool == "--workspace-budgets" {
            try checkWorkspaceBudgets()
        } else if auditTool == "--workspace-columns" {
            try checkWorkspaceColumns()
        } else if auditTool == "--workspace-search" {
            try checkWorkspaceSearch()
        } else if auditTool == "--workspace-navigation" {
            try checkWorkspaceNavigation()
        } else if ["--workspace-split", "--workspace-split-stop",
            "--workspace-split-open-stop", "--workspace-split-open-done", "--workspace-split-large"].contains(auditTool) {
            try checkWorkspaceSplit()
        } else if auditTool == "--workspace-direct" {
            try checkWorkspaceDirect()
        } else if auditTool == "--workspace-close" {
            try checkWorkspaceClose()
        } else if auditTool == "--workspace-members" {
            try checkWorkspaceMembers()
        } else if auditTool == "--workspace-additions" {
            try checkWorkspaceAdditions()
        } else if auditTool == "--workspace-comment" {
            try checkWorkspaceComment()
        } else if auditTool == "--workspace-inside" {
            try checkWorkspaceInside()
        } else if auditTool == "--workspace-movement" {
            try checkWorkspaceMovement()
        } else if auditTool == "--workspace-drop-test" || auditTool == "--workspace-drop-open" {
            try checkWorkspaceFinderDrop(batch: auditTool == "--workspace-drop-test")
        } else if auditTool == "--workspace-collection" {
            try checkWorkspaceCollection()
        } else if auditTool == "--workspace-policies" {
            try checkWorkspacePolicies()
        } else if auditTool == "--workspace-relocation" {
            try checkWorkspaceRelocation()
        } else if auditTool == "--workspace-forks" {
            try checkWorkspaceForks()
        } else if auditTool == "--workspace-updates" {
            try checkWorkspaceUpdates()
        } else if auditTool == "--workspace-trash" {
            try checkWorkspaceFiles()
        } else if auditTool == "--workspace-preparing" {
            try checkWorkspacePreparing()
        } else if auditTool == "--workspace-preferences" {
            try checkWorkspacePreferences()
        } else if auditTool == "--workspace-flat" {
            try checkWorkspaceFlat()
        } else if auditTool == "--workspace-creation" || auditTool == "--workspace-create-free" {
            try checkWorkspaceCreation()
        } else if auditTool == "--workspace-presets" {
            try checkWorkspacePresets()
        } else if auditTool == "--workspace-empty" {
            try checkWorkspaceEmptyFolder()
        } else if auditTool == "--workspace-protection" {
            try checkWorkspaceProtection()
        } else if auditTool == "--workspace-share" {
            try checkWorkspaceShare()
        } else if auditTool == "--workspace-metadata" {
            try checkWorkspaceMetadata()
        } else if ["--workspace-progress", "--workspace-progress-stop", "--workspace-progress-close", "--workspace-progress-switch"].contains(auditTool) {
            try checkWorkspaceProgress()
        } else if auditTool == "--workspace-plan" {
            try checkWorkspacePlan()
        } else if ["--workspace-waiting", "--workspace-waiting-stop"].contains(auditTool) {
            try checkWorkspaceWaiting()
        } else if auditTool == "--workspace-filter" {
            try checkWorkspaceFilter()
        } else if auditTool == "--workspace-context" {
            try checkWorkspaceContext()
        } else if auditTool == "--workspace-private-quit" {
            try checkWorkspacePrivateQuit()
        } else if auditTool == "--workspace-photo" {
            try checkWorkspacePhoto()
        } else if auditTool == "--workspace-files" {
            try checkWorkspaceFiles()
        } else if auditTool == "--workspace-folders" {
            try checkWorkspaceFolders()
        } else if auditTool == "--workspace-repair" {
            try checkWorkspaceRepair()
        } else if auditTool == "--workspace-tools" {
            try checkWorkspaceTools()
        } else if auditTool == "--workspace-names" {
            try checkWorkspaceNames()
        } else if auditTool == "--workspace-listing" {
            try checkWorkspaceListing()
        } else if auditTool == "--workspace-mail" {
            try checkWorkspaceMail()
        } else if auditTool == "--workspace-nested" {
            try checkWorkspaceNested()
        } else if auditTool == "--workspace-transfer" {
            try checkWorkspaceTransfer()
        } else if auditTool == "--workspace-sidecars" {
            try checkWorkspaceSidecars()
        } else if auditTool == "--workspace-opening" {
            try checkWorkspaceOpening()
        } else if auditTool == "--workspace-records" {
            try checkWorkspaceRecords()
        } else if auditTool == "--workspace-documents" {
            try checkWorkspaceDocuments()
        } else if auditTool == "--workspace-batch" {
            try checkWorkspaceBatch()
        } else if auditTool == "--workspace-save" {
            try checkWorkspaceSave()
        } else if ["--workspace-extract", "--workspace-cancel", "--workspace-moved", "--workspace-denied"].contains(auditTool) {
            try checkWorkspaceExtraction(cancel: auditTool == "--workspace-cancel")
        } else {
            try checkWorkspace(auditTool == "--workspace-dark" ? "dark" : "light")
        }
        if let reader {
            try require(runningReader()?.processIdentifier == reader.processIdentifier,
                        "VoiceOver quit or restarted during the operation")
            report["voiceover_active"] = true
        }
        report["status"] = "passed"
    } catch {
        failures.append(String(describing: error))
        if appElement != nil {
            report["observed_rows"] = rowOrder()
            report["observed_window"] = appKitControls()
            report["observed_sheets"] = sheets().map { buttons($0) }
            if let window = archiveWindow() {
                report["observed_selection"] = descendants(window).filter {
                    text($0, "AXSelected") == "true" || label($0) == "Alpine lake.png"
                }.prefix(10).map { describe($0) }
            }
            if !["--workspace-folders", "--workspace-installers", "--workspace-drop-test", "--workspace-drop-open", "--workspace-collection"].contains(auditTool)
            && !stage.hasPrefix("J21 ") && !stage.hasPrefix("K05 ") { capture("workspace-failure") }
        }
    }
    if application.isRunning {
        application.terminate()
        application.waitUntilExit()
    }
    report["stage"] = stage
    report["runner_limits"] = runnerLimits
    report["steps"] = steps
    report["frames"] = frames
    report["failures"] = failures
    let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    try bytes.write(to: output.appendingPathComponent("replay.json"))
    for failure in failures { fputs(failure + "\n", stderr) }
    exit(failures.isEmpty ? 0 : 1)
}

do {
    try makeFixture()
    let originalBytes = try Data(contentsOf: original)
    let originalEntries = try zipEntries(original)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
    let settings = #"{"appearance":"light","window":{"width":1180,"height":760}}"#
    try Data(settings.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    application.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
    application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": preferences.path]) { _, new in new }
    application.standardOutput = FileHandle(forWritingAtPath: "/dev/null")
    try application.run()
    appElement = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(appElement, 0.8)

    try step("empty start") {
        let window = try awaitState("ArcForge did not expose a main window") { archiveWindow() }
        _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
        _ = try awaitState("ArcForge did not become the foreground application") { foreground() ? true : nil }
        let frame = try awaitState("The window did not fit the display") {
            bounds(window).flatMap { display.contains($0.integral) ? $0 : nil }
        }
        report["window_points"] = [frame.width, frame.height]
        _ = try awaitState("The empty workspace did not take keyboard focus") { archiveHasKeyboard() ? true : nil }
        pause(0.5)
        capture("01-empty-start")
        return ["title": windowTitle()]
    }

    let f2BeforeOpenPanel = try controlF2(in: appElement, toArcForge: true)

    try step("open with Command-O and the AppKit panel") {
        try key(Key.o, .maskCommand, name: "Command-O")
        let panel = try awaitState("Command-O did not show the owned Open panel") { sheet(withButton: ["Open"]) }
        let panelButtons = buttons(panel)
        capture("02-open-panel")
        let path = try goTo(original.path, name: "archive path", then: "go to the file")
        try key(Key.returnKey, name: "Return (Open)")
        _ = try awaitState("The Open panel did not open the ZIP") {
            archiveHasKeyboard() && sheets().isEmpty && windowTitle().contains(archiveName)
                && shown(guide) && shown(notes) ? true : nil
        }
        pause(0.4)
        capture("03-opened")
        return ["panel_buttons": panelButtons, "go_to_folder": path]
    }
    try step("focus after an archive opens", recover: {}) {
        let onList = (try? awaitState("focus on the list", timeout: 3) { focusIsTheListItself() ? true : nil }) != nil
        let selected = [guide, notes].filter(isSelected)
        try require(onList && selected.isEmpty,
                    "With \(selected) selected the focused element is \(describe(focused())), not the list (#728)")
        return ["focus": describe(focused()), "selected": selected]
    }
    audit("workspace-opened")

    // The same shortcut later opens View > Inspector and Sort By. Trying it
    // in a fresh window shows whether an earlier step gets in its way.
    try step("Control-F2 in a fresh window", recover: {}) {
        var seen: [String: Any] = ["before_the_open_panel": describe(f2BeforeOpenPanel)]
        keyLog.append("Control-F2")
        let first = try controlF2(in: appElement, toArcForge: true)
        seen["after_the_open_panel"] = describe(first)
        // On some runners TextEdit does not answer the key either. Then the
        // result says nothing about ArcForge and is only recorded.
        var onlyHere = false
        if first.heading == nil {
            seen["textedit"] = try controlF2InTextEdit()
            onlyHere = !textEditMissesControlF2
            seen["after_textedit"] = describe(try controlF2(in: appElement, toArcForge: true))
            if !onlyHere { runnerLimits.append("\(stage): the runner does not deliver Control-F2, also not to TextEdit") }
        }
        seen["judged"] = onlyHere ? "ArcForge only" : first.heading == nil ? "recorded, TextEdit too" : "pass"
        report["control_f2"] = seen
        try require(!onlyHere, "Control-F2 moves focus to the menu bar in TextEdit and not in ArcForge: \(seen)")
        return seen
    }

    try step("browse with the arrow keys") {
        try key(Key.down, name: "Down")
        let first = try awaitState("Down did not select the first row") {
            isSelected(guide) || isSelected(notes) ? (isSelected(guide) ? guide : notes) : nil
        }
        try key(Key.down, name: "Down")
        _ = try awaitState("The second Down did not select Notes.txt") { isSelected(notes) && !isSelected(guide) ? true : nil }
        try key(Key.up, name: "Up")
        _ = try awaitState("Up did not reselect Guide.txt") { isSelected(guide) && !isSelected(notes) ? true : nil }
        capture("04-browse")
        return ["first_selected": first, "rows": rows(), "selected_row": selectedRowState(),
                "pop_up_buttons": popUps()]
    }

    try step("Tab trail through the archive list", recover: {}) {
        // Shift-Tab from the selected row back to the archive-name button
        // in the location bar, then Tab once around the key view loop.
        var back: [[String: Any]] = []
        try require(focusPlace() == "archive list", "The trail does not start in the archive list: \(focusPlace())")
        for _ in 0..<6 where !isArchiveNameButton(focused()) {
            try key(Key.tab, .maskShift, name: "Shift-Tab")
            pause(0.3)
            back.append(focusStop("Shift-Tab"))
        }
        try require(isArchiveNameButton(focused()), "Shift-Tab did not reach the archive-name button: \(back)")
        var trail: [[String: Any]] = [focusStop("start")]
        var previous = focused()
        var loopClosed = false
        var stuck = false
        for index in 0..<20 {
            try key(Key.tab, name: "Tab")
            pause(0.3)
            let stop = focusStop("Tab")
            trail.append(stop)
            if index == 0 {
                pause(0.3)
                capture("05-tab-into-list")
            }
            let now = focused()
            if let now, isArchiveNameButton(now) { loopClosed = true; break }
            if let now, let previous, CFEqual(now, previous) { stuck = true; break }
            previous = now
        }
        let stops = Array(trail.dropFirst())
        let inList = stops.filter { $0["in_archive_contents"] as? Bool == true }
        let names = stops.filter { $0["is_archive_name"] as? Bool == true }
        let cells = stops.filter { $0["place"] as? String != "Files tree" && ["AXRow", "AXCell", "AXDisclosureTriangle", "AXColumn"].contains($0["role"] as? String ?? "") }
        let detail: [String: Any] = [
            "shift_tab": back, "trail": trail, "loop_closed": loopClosed, "stuck": stuck,
            "list_stops": inList.count, "archive_name_stops": names.count,
        ]
        try require(stops.first?["in_archive_contents"] as? Bool == true,
                    "One Tab from the archive name did not reach the archive list: \(detail)")
        try require(stops.count >= 2 && stops[1]["in_archive_contents"] as? Bool == false,
                    "The second Tab did not leave the archive list: \(detail)")
        try require(inList.count == 1, "The archive list was a Tab stop \(inList.count) times: \(detail)")
        try require(cells.count <= 1 && (cells.isEmpty || stops.first?["is_selected_row"] as? Bool == true),
                    "A row, cell or heading was a Tab stop: \(detail)")
        try require(back.count == 1, "Shift-Tab took \(back.count) presses to leave the archive list: \(detail)")
        let places = stops.compactMap { $0["place"] as? String }
        try require(places.filter { $0 == "Files tree" }.count == 1, "The Files tree is not one Tab stop: \(places)")
        try require(!stops.contains { ($0["label"] as? String)?.hasPrefix("No archives") == true },
                    "The empty-folder text is a Tab stop: \(places)")
        // The runner's default passes over the AppKit buttons; the placement
        // check walks the whole cycle with Full Keyboard Access off and on.
        let tree = places.firstIndex(of: "Files tree") ?? 0
        try require(Array(places.prefix(3)) == ["archive list", "Search Files", "AXButton: Pin Folder to Sidebar"]
                        && tree > 2 && places[2..<tree].allSatisfy { $0.hasPrefix("AXButton: ") },
                    "Tab does not go from the list to Search Files, the Files buttons and the Files tree: \(places)")
        try require(names.count <= 1 && (names.isEmpty || stops.last?["is_archive_name"] as? Bool == true),
                    "The archive name was a Tab stop twice: \(detail)")
        return detail.merging(["first_stop_is_selected_row": stops.first?["is_selected_row"] as? Bool ?? false]) { _, new in new }
    }

    try step("Files tree from the keyboard", recover: {}) {
        for _ in 0..<8 where focusPlace() != "Files tree" { try key(Key.tab, name: "Tab") }
        try require(focusPlace() == "Files tree", "Tab did not reach the Files tree: \(focusPlace())")
        // One element per list: no second, empty element with the same name.
        var named: [String: Any] = [:]
        for name in ["Archive contents", "Files"] {
            let nodes = nodesNamed(name).filter { text($0, "AXRole") != "AXStaticText" }
            named[name] = nodes.map { describe($0) }
            try require(nodes.count == 1 && text(nodes[0], "AXRole") == "AXOutline",
                        "\(name) is not one AXOutline: \(named[name] ?? "")")
        }
        let folders = ["Desktop", "Documents", "Downloads"]
        let names = { filesRows().compactMap { $0["label"] as? String } }
        func current() -> String? {
            isInside(filesTree(), focused()) ? label(focused()!) : nil
        }
        let before = filesRows()
        let beforeNames = names()
        try require(folders.allSatisfy { folder in beforeNames.contains { $0.hasPrefix(folder) } },
                    "The Files tree does not show the home folders: \(beforeNames)")
        try require(!beforeNames.contains { $0.hasPrefix("No archives") }, "The empty-folder text is a row")

        let trace = try FileTrace(output.appendingPathComponent("files-tree-fs-usage.log"), pid: application.processIdentifier)
        defer { trace.stop() }
        let idleStart = trace.lines(naming: folders).count
        pause(3)
        let whileIdle = Array(trace.lines(naming: folders).dropFirst(idleStart))
        let quietStart = trace.lines(naming: folders).count
        var moves: [[String: Any]] = []
        for (code, name, expected) in [
            (Key.home, "Home", beforeNames.first), (Key.down, "Down", beforeNames.dropFirst().first),
            (Key.down, "Down", beforeNames.dropFirst(2).first), (Key.up, "Up", beforeNames.dropFirst().first),
            (Key.end, "End", beforeNames.last), (Key.home, "Home", beforeNames.first),
        ] as [(CGKeyCode, String, String?)] {
            try key(code, name: "\(name) (Files)")
            let reached = (try? awaitState("Files row", timeout: 3) { current() == expected ? true : nil }) != nil
            pause(0.6)
            let prompts = promptWindows()
            moves.append(["key": name, "expected": expected ?? "none", "focus": current() ?? focusPlace(),
                          "reached": reached, "rows_unchanged": names() == beforeNames, "prompts": prompts])
        }
        let whileMoving = Array(trace.lines(naming: folders).dropFirst(quietStart))
        capture("06-files-tree")
        var detail: [String: Any] = ["elements": named, "rows": before, "moves": moves,
                                     "folder_calls_while_idle": whileIdle, "folder_calls_while_moving": whileMoving]
        try require(!moves.contains { $0["reached"] as? Bool != true || $0["rows_unchanged"] as? Bool != true },
                    "A key did not move as in a tree view, or changed the rows: \(detail)")
        try require(!moves.contains { !($0["prompts"] as? [String] ?? []).isEmpty }, "A prompt appeared: \(detail)")

        // The control: closing and opening Downloads must show up in the trace.
        for _ in 0..<beforeNames.count where current()?.hasPrefix("Downloads") != true {
            try key(Key.down, name: "Down (to Downloads)")
        }
        try require(current()?.hasPrefix("Downloads") == true, "Down did not reach Downloads: \(detail)")
        func notice() -> Bool { filesTree().map { tree in
            descendants(archiveWindow() ?? tree).contains {
                label($0)?.hasPrefix("No archives") == true && text($0, "AXRole") == "AXStaticText"
            } } ?? false }
        let controlStart = trace.lines(naming: folders).count
        var toggles: [[String: Any]] = [["key": "none", "notice_shown": notice(), "rows": names()]]
        // Each key must change the folder: start from a closed one.
        if notice() { try key(Key.left, name: "Left (start closed)"); pause(1) }
        try require(!notice(), "Downloads did not start closed: \(detail)")
        for (code, name, open) in [(Key.right, "Right", true), (Key.left, "Left", false),
                                   (Key.returnKey, "Return", true), (Key.returnKey, "Return", false),
                                   (Key.right, "Right", true)] as [(CGKeyCode, String, Bool)] {
            try key(code, name: "\(name) (Files)")
            let changed = (try? awaitState("Downloads toggle", timeout: 4) { notice() == open ? true : nil }) != nil
            toggles.append(["key": name, "expected_open": open, "changed": changed, "rows": names(), "prompts": promptWindows()])
        }
        pause(0.6)
        let whileOpening = Array(trace.lines(naming: folders).dropFirst(controlStart))
        detail["toggles"] = toggles
        detail["folder_calls_while_opening"] = Array(whileOpening.prefix(40))
        let opened = FileTrace.opens(whileMoving)
        let control = FileTrace.opens(whileOpening)
        detail["trace_proves_no_listing"] = opened.isEmpty && !control.isEmpty
        try require(!toggles.dropFirst().contains { $0["changed"] as? Bool != true },
                    "Left, Right or Return did not close and open Downloads: \(detail)")
        try require(opened.isEmpty, "Moving over the folders opened one of them: \(detail)")
        try require(!control.isEmpty, "The trace shows no call for opening Downloads, so it proves nothing: \(detail)")
        return detail
    }

    try step("AppKit controls in the window's AX tree", recover: {}) {
        let controls = try awaitState("The AppKit controls are not all in the window's AX tree: \(appKitControls())", timeout: 6) {
            () -> [String: Any]? in
            let found = appKitControls()
            return ["search_files", "refresh", "page_control", "path_bar"].allSatisfy { found[$0] != nil } ? found : nil
        }
        return controls
    }

    try step("View > Inspector > Information from the keyboard", recover: {
        for _ in 0..<3 { try key(Key.escape, name: "Escape (recover)") }
        try? closeMenus()
    }) {
        var detail = try chooseInspectorPage("Information")
        let popUp = try awaitState("The checksum pop-up is not in the AX tree on the Information page") { checksumPopUp() }
        let controls = appKitControls()
        try require(selectedPage(controls) == "Information",
                    "The page control is not on Information: \(controls["page_control"] ?? "missing")")
        pause(0.3)
        capture("07-inspector-information")
        audit("workspace-information")
        detail["checksum_pop_up"] = popUp
        detail["page_control"] = controls["page_control"]
        detail["back_to_overview"] = try chooseInspectorPage("Overview")
        _ = try awaitState("View > Inspector > Overview did not return to the overview") {
            selectedPage(appKitControls()) == "Overview" ? true : nil
        }
        return detail
    }

    try step("search with Command-F") {
        try key(Key.f, .maskCommand, name: "Command-F")
        let field = try awaitState("Command-F did not focus a search field") { focusIsTextField() ? describe(focused()) : nil }
        try type("notes", name: "notes")
        _ = try awaitState("The search did not filter the outline to Notes.txt") {
            shown(notes) && !shown(guide) ? true : nil
        }
        capture("08-search")
        try key(Key.escape, name: "Escape (clear)")
        _ = try awaitState("Escape did not restore both rows") { shown(notes) && shown(guide) ? true : nil }
        let place = (try? awaitState("focus in the list", timeout: 3) { focusPlace() == "archive list" ? focusPlace() : nil })
            ?? focusPlace()
        return ["field": field, "focus_after_escape": describe(focused()), "place_after_escape": place]
    }

    try step("return to the archive rows") {
        // After Escape, try Down at once, then the keys a keyboard user
        // would try next, recording where focus is after each.
        var attempts: [[String: Any]] = []
        var reached = false
        for (code, flags, name) in [
            (nil, CGEventFlags(), "none"),
            (Key.tab, CGEventFlags(), "Tab"),
            (Key.tab, CGEventFlags(), "Tab"),
            (Key.tab, CGEventFlags(), "Tab"),
            (Key.tab, CGEventFlags(), "Tab"),
            (Key.right, [.maskCommand, .maskAlternate], "Command-Option-Right (Focus Next Pane)"),
            (Key.right, [.maskCommand, .maskAlternate], "Command-Option-Right (Focus Next Pane)"),
        ] as [(CGKeyCode?, CGEventFlags, String)] {
            if let code { try key(code, flags, name: name) }
            let focus = describe(focused())
            let before = (isSelected(guide), isSelected(notes))
            try key(Key.down, name: "Down")
            let moved = (try? awaitState("selection change", timeout: 2) { () -> Bool? in
                let now = (isSelected(guide), isSelected(notes))
                return now != before && (now.0 || now.1) ? true : nil
            }) != nil
            attempts.append(["key": name, "focus_before_down": focus, "down_moved_selection": moved])
            if moved { reached = true; break }
        }
        try require(reached, "Down never moved the archive selection after leaving search: \(attempts)")
        if !isSelected(notes) {
            try key(Key.down, name: "Down")
        }
        _ = try awaitState("Notes.txt was not selected") { isSelected(notes) && !isSelected(guide) ? true : nil }
        report["down_works_right_after_search_escape"] = attempts.count == 1
        return ["attempts": attempts, "focus": describe(focused())]
    }

    try step("Escape and Tab leave the search fields", recover: {}) {
        try require(report["down_works_right_after_search_escape"] as? Bool == true,
                    "Down did not move the archive selection right after Escape in the search field")
        func lands(_ code: CGKeyCode, _ flags: CGEventFlags, _ name: String, on expected: String) throws -> [String: Any] {
            let from = focusPlace()
            try key(code, flags, name: name)
            let reached = (try? awaitState("focus move", timeout: 3) { focusPlace() == expected ? true : nil }) != nil
            return ["key": name, "from": from, "expected": expected, "to": focusPlace(), "ok": reached]
        }
        var moves: [[String: Any]] = []
        moves.append(try lands(Key.f, .maskCommand, "Command-F", on: "toolbar search"))
        moves.append(try lands(Key.escape, [], "Escape", on: "archive list"))
        moves.append(try lands(Key.f, .maskCommand, "Command-F", on: "toolbar search"))
        moves.append(try lands(Key.tab, [], "Tab", on: "archive list"))
        moves.append(try lands(Key.f, .maskCommand, "Command-F", on: "toolbar search"))
        moves.append(try lands(Key.tab, .maskShift, "Shift-Tab", on: "archive list"))
        moves.append(try lands(Key.tab, [], "Tab", on: "Search Files"))
        moves.append(try lands(Key.tab, .maskShift, "Shift-Tab", on: "archive list"))
        moves.append(try lands(Key.tab, [], "Tab", on: "Search Files"))
        moves.append(try lands(Key.tab, [], "Tab", on: "AXButton: Pin Folder to Sidebar"))
        moves.append(try lands(Key.f, .maskCommand, "Command-F", on: "toolbar search"))
        moves.append(try lands(Key.escape, [], "Escape", on: "archive list"))
        try require(!moves.contains { $0["ok"] as? Bool != true }, "A key left a search field for the wrong place: \(moves)")
        return ["moves": moves]
    }

    try step("focus after a search hides the selection", recover: {}) {
        for _ in 0..<3 where !isSelected(guide) { try key(Key.up, name: "Up") }
        try require(isSelected(guide), "Guide.txt is not selected before the search")
        try key(Key.f, .maskCommand, name: "Command-F")
        _ = try awaitState("Command-F did not focus a search field") { focusIsTextField() ? true : nil }
        try type("notes", name: "notes")
        _ = try awaitState("The search did not hide Guide.txt") { shown(notes) && !shown(guide) ? true : nil }
        pause(0.4)
        try key(Key.escape, name: "Escape (clear)")
        _ = try awaitState("Escape did not restore both rows") { shown(notes) && shown(guide) ? true : nil }
        let onList = (try? awaitState("focus on the list", timeout: 3) { focusIsTheListItself() ? true : nil }) != nil
        let focus = describe(focused())
        let selected = [guide, notes].filter(isSelected)
        try key(Key.down, name: "Down")
        pause(0.4)
        let afterDown = [guide, notes].filter(isSelected)
        try require(selected.isEmpty && onList, "With \(selected) selected the focused element is \(focus), not the list (#728)")
        try require(afterDown.count == 1, "Down selected \(afterDown)")
        return ["focus": focus, "selected": selected, "after_down": afterDown]
    }

    // A key acts only with its own modifiers (#729). The plain keys at the
    // end are the control: without them a dead keyboard would pass.
    try step("keys with an extra modifier do nothing", recover: {
        for _ in 0..<2 where !sheets().isEmpty { try key(Key.escape, name: "Escape (recover)") }
    }) {
        for _ in 0..<3 where !isSelected(notes) { try key(Key.down, name: "Down") }
        try require(isSelected(notes), "Notes.txt is not selected before the keys")
        let before = rows().keys.sorted()
        let title = windowTitle()
        var seen: [[String: Any]] = []
        for (code, flags, name) in [
            (Key.o, [.maskControl, .maskCommand], "Control-Command-O"), (Key.r, [.maskControl, .maskCommand], "Control-Command-R"),
            (Key.backspace, .maskAlternate, "Option-Delete"),
        ] as [(CGKeyCode, CGEventFlags, String)] {
            try key(code, flags, name: name)
            pause(1.2)
            seen.append(["key": name, "sheets": sheets().map(buttons), "rows": rows().keys.sorted(), "title": windowTitle()])
            if !sheets().isEmpty { try key(Key.escape, name: "Escape (close \(name))") ; pause(0.6) }
        }
        try key(Key.backspace, name: "Delete")
        pause(0.8)
        let deleted = rows().keys.sorted()
        try key(6, .maskCommand, name: "Command-Z")
        pause(0.8)
        let restored = rows().keys.sorted()
        try key(Key.o, .maskCommand, name: "Command-O")
        let panel = (try? awaitState("Open panel", timeout: 6) { sheet(withButton: ["Open"]) }) != nil
        try key(Key.escape, name: "Escape (close the panel)")
        _ = try awaitState("The Open panel did not close") { sheets().isEmpty && archiveHasKeyboard() ? true : nil }
        // The rename that follows starts from Notes.txt.
        for _ in 0..<3 where !isSelected(notes) { try key(Key.down, name: "Down") }
        let detail: [String: Any] = ["rows_before": before, "keys": seen, "delete": deleted, "undo": restored, "command_o_opens_the_panel": panel]
        try require(deleted != before && restored == before && panel, "The plain keys did not work, so this proves nothing: \(detail)")
        try require(!seen.contains { ($0["rows"] as? [String]) != before || !(($0["sheets"] as? [[String]]) ?? []).isEmpty || ($0["title"] as? String) != title },
                    "A key acted with an extra modifier (#729): \(detail)")
        return detail
    }

    try step("rename with Return") {
        if !isSelected(notes) { try key(Key.down, name: "Down (select Notes.txt)") }
        _ = try awaitState("Notes.txt is not selected before the rename") { isSelected(notes) && !isSelected(guide) ? true : nil }
        try key(Key.returnKey, name: "Return (rename)")
        let editor = try awaitState("Return did not open the inline rename field") {
            focusIsTextField() && (describe(focused())["value"] as? String)?.hasPrefix("Notes") == true
                ? describe(focused()) : nil
        }
        try key(Key.right, .maskCommand, name: "Command-Right")
        try key(Key.left, [.maskCommand, .maskShift], name: "Command-Shift-Left")
        try type(renamed, name: renamed)
        let typed = try awaitState("The rename field did not show the new name") {
            describe(focused())["value"] as? String == renamed ? renamed : nil
        }
        capture("09-rename-field")
        try key(Key.returnKey, name: "Return (confirm)")
        _ = try awaitState("The rename was not staged in the outline") {
            !focusIsTextField() && shown(renamed) && !shown(notes) && shown(guide) ? true : nil
        }
        try require(try Data(contentsOf: original) == originalBytes, "Staging the rename changed the source ZIP")
        pause(0.3)
        capture("10-rename-staged")
        return ["editor": editor, "typed": typed, "rows": rows()]
    }
    audit("workspace-staged-rename")

    try step("Settings with Command-Comma", recover: leaveSettings) {
        let (settings, pages) = try openSettings()
        let title = text(settings, "AXTitle") ?? ""
        let settingsButtons = buttons(settings)
        let popUps = popUpButtons(settings)
        let list = settingsPages(pages)
        audit("settings")
        capture("11-settings", frame: bounds(settings))
        try closeSettings(showing: renamed)
        try require(list.titles.first == "General" && title == "General", "Settings opened with \(title), and has the pages \(list.titles)")
        try require(!popUps.isEmpty, "Settings has no pop-up button")
        try requireNames(popUps, in: "Settings")
        return ["settings_title": title, "pages": list.titles, "settings_buttons": settingsButtons, "settings_pop_up_buttons": popUps]
    }

    try step("unsaved-changes alert from Command-W", recover: {
        try key(Key.escape, name: "Escape (recover)")
    }) {
        try key(Key.w, .maskCommand, name: "Command-W")
        let alert = try awaitState("Command-W with a staged rename did not ask about unsaved changes") {
            sheets().first
        }
        let choices = buttons(alert)
        pause(0.3)
        audit("unsaved-changes-alert")
        capture("12-unsaved-changes-alert")
        try key(Key.escape, name: "Escape (Cancel)")
        _ = try awaitState("Escape did not keep the archive open with its staged rename") {
            sheets().isEmpty && archiveHasKeyboard() && shown(renamed) && windowTitle().contains(archiveName) ? true : nil
        }
        return ["alert_buttons": choices]
    }

    try step("Save As with Command-Shift-S") {
        try key(Key.s, [.maskCommand, .maskShift], name: "Command-Shift-S")
        let panel = try awaitState("Command-Shift-S did not show the owned Save panel") { sheet(withButton: ["Save"]) }
        let panelButtons = buttons(panel)
        pause(0.4)
        let field = describe(focused())
        audit("save-as-panel")
        let panelPopUps = popUpButtons(panel)
        capture("13-save-as-panel")
        try key(Key.right, .maskCommand, name: "Command-Right")
        try key(Key.left, [.maskCommand, .maskShift], name: "Command-Shift-Left")
        try type(savedName, name: savedName)
        try key(Key.returnKey, name: "Return (Save)")
        _ = try awaitState("Save As did not publish and open the copy", timeout: 20) {
            FileManager.default.fileExists(atPath: saved.path) && sheets().isEmpty
                && windowTitle().contains(savedName) && shown(renamed) && shown(guide) ? true : nil
        }
        let entries = try zipEntries(saved)
        try require(entries == [guide: try sha256(contents[guide]!), renamed: try sha256(contents[notes]!)],
                    "The saved copy has unexpected entries: \(entries)")
        try require(try Data(contentsOf: original) == originalBytes && (try zipEntries(original)) == originalEntries,
                    "Save As changed the source ZIP")
        pause(0.3)
        capture("14-saved-copy")
        return ["panel_buttons": panelButtons, "panel_pop_up_buttons": panelPopUps, "name_field": field,
                "saved_entries": entries]
    }

    var extractionRecovered = false
    try step("Extract All with Command-R", recover: {
        extractionRecovered = true
        for _ in 0..<3 where !sheets().isEmpty || !archiveHasKeyboard() {
            try key(Key.escape, name: "Escape (recover)")
        }
    }) {
        try key(Key.r, .maskCommand, name: "Command-R")
        let panel = try awaitState("Command-R did not show the folder panel") { sheet(withButton: ["Open", "Choose"]) }
        let panelButtons = buttons(panel)
        pause(0.4)
        capture("15-extract-folder-panel")
        report["go_to_the_extraction_folder"] = try goTo(destination.path, name: "destination path", then: "go to the folder")
        let windowsBefore = screenWindows()
        try key(Key.returnKey, name: "Return (choose the folder)")
        // The options are a native AppKit sheet on the archive window, whose
        // Return key equivalent is Continue; an older build drew them in egui.
        let starts: Set<String> = ["Continue…", "Continue...", "Extract"]
        let options = try awaitState("The extraction options did not appear") { () -> (String, Bool)? in
            if let form = sheets().first(where: { !Set(buttons($0)).isDisjoint(with: starts) }) {
                return (buttons(form).first { starts.contains($0) }!, true)
            }
            guard sheets().isEmpty, let window = archiveWindow() else { return nil }
            return buttons(window).first { starts.contains($0) }.map { ($0, false) }
        }
        let start = options.0
        let nativeForm = options.1
        let formButtons = sheets().first.map(buttons) ?? []
        let formFocus = describe(focused())
        pause(0.4)
        audit("extraction-options")
        capture("16-extraction-options")
        // A blank system pop-up once covered the sheet and took Return.
        report["windows_with_the_extract_sheet"] = newWindows(since: windowsBefore)
        var order: [String] = []
        if nativeForm {
            try key(Key.returnKey, name: "Return (\(start))")
        } else {
            order = try tabTo(starts)
            try key(Key.space, name: "Space (\(start))")
        }
        var review: [String] = []
        if start != "Extract" {
            let shownReview = { sheets().first { sheet in
                let names = Set(buttons(sheet))
                return !names.contains("Continue…") && !names.isDisjoint(with: ["Extract", "Review Metadata…"])
            } }
            if (try? awaitState("review", timeout: 5, shownReview)) == nil {
                // Record it as a failure of the sheet, then go on: does a
                // second Return reach Continue?
                let windows = newWindows(since: windowsBefore)
                capture("failure-extract-return", frame: display)
                failures.append("Extract All with Command-R: Return did not press Continue in the Extract sheet; windows since it opened: \(windows)")
                try key(Key.returnKey, name: "Return (\(start), second try)")
            }
            let alert = try awaitState("Continue did not show the extraction review", shownReview)
            review = buttons(alert)
            pause(0.3)
            audit("extraction-review")
            capture("17-extraction-review")
            try key(Key.returnKey, name: "Return (default button)")
        }
        let written = try awaitState("The extraction did not write both files", timeout: 20) { () -> [String: URL]? in
            guard let enumerator = FileManager.default.enumerator(at: destination, includingPropertiesForKeys: nil)
            else { return nil }
            var found: [String: URL] = [:]
            for case let url as URL in enumerator where [guide, renamed].contains(url.lastPathComponent) {
                found[url.lastPathComponent] = url
            }
            return found.count == 2 ? found : nil
        }
        let reportButtons = try awaitState("No extraction report appeared", timeout: 20) { () -> [String]? in
            if let alert = sheets().first(where: { buttons($0).contains("Done") }) { return buttons(alert) }
            if let window = archiveWindow(), buttons(window).contains("Done") { return ["Done"] }
            return nil
        }
        pause(0.3)
        audit("extraction-report")
        capture("18-extraction-report")
        for (name, url) in written {
            let expected = name == guide ? contents[guide]! : contents[notes]!
            try require(try Data(contentsOf: url) == Data(expected.utf8), "\(name) has the wrong bytes")
        }
        if sheets().isEmpty {
            _ = try tabTo(["Done"])
            try key(Key.space, name: "Space (Done)")
        } else {
            try key(Key.returnKey, name: "Return (report default)")
        }
        _ = try awaitState("The report did not close back to the archive") {
            sheets().isEmpty && archiveHasKeyboard() && archiveWindow().map { !buttons($0).contains("Done") } == true
                ? true : nil
        }
        let relative = written.mapValues { String($0.path.dropFirst(destination.path.count + 1)) }
        return ["panel_buttons": panelButtons, "start": start, "native_form": nativeForm,
                "form_buttons": formButtons, "form_focus": formFocus, "tab_order": order, "review_buttons": review,
                "report_buttons": reportButtons, "written": relative]
    }

    try step("View > Sort By > Size from the keyboard", recover: {
        for _ in 0..<3 { try key(Key.escape, name: "Escape (recover)") }
        try? closeMenus()
    }) {
        let before = rowOrder()
        try require(before.count == 2 && before[0].hasPrefix(guide), "Unexpected row order before sorting: \(before)")
        var detail = try openSortBy()
        detail["marks_before"] = marks(sortByItems())
        _ = try moveHighlight(to: "Size", key: Key.down, name: "Down") { sortByItems() }
        pause(0.3)
        capture("19-sort-by-menu", frame: display)
        try key(Key.returnKey, name: "Return (Size)")
        let after = try awaitState("The rows did not reorder by size") { () -> [String]? in
            let order = rowOrder()
            return order.count == 2 && order[0].hasPrefix(renamed) && order[1].hasPrefix(guide) ? order : nil
        }
        _ = try awaitState("The menus did not close after Size") { highlighted(menuBarItems()) == nil ? true : nil }
        let closedMarks = marks(sortByItems())
        // Open the submenu again so AppKit validates it, then read the marks.
        detail["reopen"] = try openSortBy()
        let openMarks = marks(sortByItems())
        pause(0.3)
        capture("20-sorted-by-size", frame: display)
        try closeMenus()
        try require(openMarks["Size"] == "\u{2713}", "Size is not checked in Sort By: \(openMarks)")
        try require(openMarks["Ascending"] == "\u{2713}" && openMarks["Descending"] != "\u{2713}",
                    "Ascending is not the checked direction: \(openMarks)")
        detail["order_before"] = before
        detail["order_after"] = after
        detail["marks_closed"] = closedMarks
        detail["marks_open"] = openMarks
        return detail
    }

    try step("close with Command-W") {
        try key(Key.w, .maskCommand, name: "Command-W")
        _ = try awaitState("Command-W did not close the saved archive") {
            sheets().isEmpty && archiveHasKeyboard() && !windowTitle().contains(savedName)
                && !shown(guide) ? true : nil
        }
        try require(try Data(contentsOf: original) == originalBytes, "The source ZIP changed")
        pause(0.4)
        capture("21-closed")
        return ["title": windowTitle(), "extraction_recovered": extractionRecovered]
    }
    report["status"] = failures.isEmpty ? "passed" : "failed"
} catch {
    failures.append(String(describing: error))
    capture("failure-final", frame: display)
}
if application.isRunning {
    application.terminate()
    application.waitUntilExit()
}

// The filename review sheet and the pages of New Archive have pop-up
// buttons, and a keyboard reaches the buttons that lead there only with Full
// Keyboard Access. An application reads that setting at launch, so ArcForge
// starts anew with it, and the runner's value returns at the end.
func defaults(_ arguments: [String]) -> (Int32, String) {
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/bin/defaults")
    command.arguments = arguments
    let pipe = Pipe()
    command.standardOutput = pipe
    command.standardError = FileHandle(forWritingAtPath: "/dev/null")
    guard (try? command.run()) != nil else { return (-1, "") }
    command.waitUntilExit()
    return (command.terminationStatus, String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        .trimmingCharacters(in: .whitespacesAndNewlines))
}

/// Start ArcForge anew with an archive and wait until it has the keyboard.
func start(_ archive: URL, showing names: [String], recovery: Bool = false,
           installer: (bundle: URL, home: URL)? = nil) throws {
    if application.isRunning {
        application.terminate()
        application.waitUntilExit()
    }
    application = Process()
    application.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
    application.arguments = [archive.path]
    application.environment = environment.merging([
        "ARCFORGE_PORTABLE_HOME": preferences.path, "ARCFORGE_TRACE_PREVIEW_FRAMES": "1",
        "ARCFORGE_TRACE_WORKSPACE_KEYS": "1",
    ]) { _, new in new }
    if let installer {
        application.executableURL = installer.bundle.appendingPathComponent("Contents/MacOS/arcforge")
        application.environment?["HOME"] = installer.home.path
        application.environment?["PATH"] = "/usr/bin:/bin:/usr/sbin:/sbin"
        try require(application.environment?["HOME"] == installer.home.path, "Missing private installer home")
    }
    application.standardOutput = FileHandle(forWritingAtPath: "/dev/null")
    if auditTool == "--workspace-keychain" { application.standardError = FileHandle.nullDevice }
    try application.run()
    appElement = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(appElement, 0.8)
    // A cold direct launch can leave an inactive Untitled window until
    // activation. Wait for the toolbar before asking for the document.
    _ = try awaitState("ArcForge did not create its archive window", timeout: 30) { archiveWindow() }
    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    if recovery { return }
    _ = try awaitState("ArcForge did not list \(archive.lastPathComponent)", timeout: 30) {
        names.allSatisfy(shown) ? true : nil
    }
    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    _ = try awaitState("ArcForge did not become the foreground application") {
        foreground() && archiveHasKeyboard() ? true : nil
    }
    pause(1)
}

/// An archive with one folder, which already exists beside it with one of
/// the files, so that the extraction asks about it. The other file is large
/// enough to keep the progress sheet open while Tab is pressed.
func makeConflictFixture() throws -> URL {
    let folder = fixtures.appendingPathComponent("Conflict", isDirectory: true)
    try FileManager.default.createDirectory(at: folder.appendingPathComponent("Docs"), withIntermediateDirectories: true)
    try Data("The file that was here first.\n".utf8).write(to: folder.appendingPathComponent("Docs/Guide.txt"))
    let archive = folder.appendingPathComponent("Conflict.zip")
    _ = try python("""
    import os, sys, zipfile
    with zipfile.ZipFile(sys.argv[1], "x") as archive:
        archive.writestr(zipfile.ZipInfo("Docs/Guide.txt", (2026, 1, 15, 10, 30, 0)), "From the archive.\\n")
        block = os.urandom(1 << 20)
        with archive.open(zipfile.ZipInfo("Docs/Large.bin", (2026, 1, 15, 10, 30, 0)), "w", force_zip64=True) as entry:
            for _ in range(4096):
                entry.write(block)
    """, [archive.path])
    return archive
}

let keyboardAccess = defaults(["read", "-g", "AppleKeyboardUIMode"])
_ = defaults(["write", "-g", "AppleKeyboardUIMode", "-int", "2"])
do {
    let escapeSheets: () throws -> Void = {
        for _ in 0..<4 where !sheets().isEmpty || !archiveHasKeyboard() {
            try key(Key.escape, name: "Escape (recover)")
            pause(0.4)
        }
    }
    try step("start again with Full Keyboard Access") {
        try start(original, showing: [guide, notes])
        return ["keyboard_access_before": keyboardAccess.0 == 0 ? keyboardAccess.1 : "not set",
                "full_keyboard_access": NSApplication.shared.isFullKeyboardAccessEnabled]
    }

    try step("Tab through Settings", recover: leaveSettings) {
        let (settings, pages) = try openSettings()
        var orders: [String: [String]] = [:]
        var missed: [String: [String]] = [:]
        var columns: [String] = []
        let titles = settingsPages(pages).titles
        for (index, title) in titles.enumerated() {
            try showSettingsPage(index, in: pages)
            let order = try tabOrder(in: settings)
            orders[title] = order.visited
            if title == "Columns" { columns = order.columns }
            if !order.missed.isEmpty { missed[title] = order.missed }
            try require(focused().map { CFEqual($0, pages) } == true, "Tab does not return to the list of pages from \(title): \(order.visited)")
        }
        try closeSettings(showing: notes)
        try require(titles.count >= 7, "Settings has only the pages \(titles)")
        try require(missed.isEmpty, "Tab does not reach \(missed) in Settings; it visits \(orders)")
        try require(!columns.isEmpty, "Tab never reached the checkable columns table")
        return ["tab_order": orders, "columns_toggled_and_restored": columns]
    }

    try step("filename review", recover: {
        try leaveSettings()
        try escapeSheets()
    }) {
        let pages = try openSettings().pages
        guard let opening = settingsPages(pages).titles.firstIndex(of: "Opening Files") else {
            throw Failure("Settings has no page Opening Files: \(settingsPages(pages).titles)")
        }
        try showSettingsPage(opening, in: pages)
        _ = try tabTo(["Review…"], maximum: 12)
        try key(Key.space, name: "Space (Review…)")
        let form = try awaitState("The filename review did not open") { sheet(withButton: ["Apply"]) }
        pause(0.5)
        let popUps = popUpButtons(form)
        let areas = tablesAndTexts(form)
        let formButtons = buttons(form)
        let focus = describe(focused())
        let beside = textBesideScrollBars(form)
        audit("filename-review")
        capture("22-filename-review")
        let order = try tabOrder(in: form)
        try key(Key.escape, name: "Escape (Cancel)")
        _ = try awaitState("Escape did not close the filename review") {
            sheets().isEmpty && archiveHasKeyboard() ? true : nil
        }
        try require(popUps.count == 2, "The filename review does not have two pop-up buttons: \(popUps)")
        try requireNames(popUps, in: "The filename review")
        try requireNamed(["AXTable: Paths", "AXTextArea: Selected path"], in: areas, of: "The filename review")
        try requireClear(beside, of: "The filename review")
        try require(order.missed.isEmpty,
                    "Tab does not reach \(order.missed) in the filename review; it visits \(order.visited)")
        return ["opened_from": "Settings > Opening Files > Review…",
                "sheet_buttons": formButtons, "pop_up_buttons": popUps, "tables_and_text_areas": areas,
                "focus": focus, "tab_order": order.visited, "text_and_scroll_bar": beside]
    }

    // The menu bar is not part of this check, and Control-F2 fails on some
    // runners, so this one command is chosen through accessibility.
    try step("Tab through Open by Path", recover: escapeSheets) {
        let file = try awaitState("The File menu is not in the AX tree") { () -> AXUIElement? in
            guard let bar = element(appElement, "AXMenuBar") else { return nil }
            return children(bar).first { text($0, "AXTitle") == "File" }
        }
        guard let item = children(file).flatMap({ children($0) }).first(where: { text($0, "AXTitle") == "Open by Path…" }) else {
            throw Failure("The File menu has no Open by Path…")
        }
        keyLog.append("AXPress on File > Open by Path…")
        _ = AXUIElementPerformAction(item, "AXPress" as CFString)
        let alert = try awaitState("Open by Path did not show its alert") { sheet(withButton: ["Open"]) }
        pause(0.4)
        try type("x", name: "x")
        let order = try tabOrder(in: alert)
        capture("24-open-by-path")
        try escapeSheets()
        try require(order.missed.isEmpty,
                    "Tab does not reach \(order.missed) in Open by Path; it visits \(order.visited)")
        return ["tab_order": order.visited]
    }

    try step("Tab through the extraction options", recover: escapeSheets) {
        try key(Key.r, .maskCommand, name: "Command-R")
        _ = try awaitState("Command-R did not show the folder panel") { sheet(withButton: ["Open", "Choose"]) }
        pause(0.8)
        try key(Key.returnKey, name: "Return (choose the folder)")
        _ = try awaitState("The simple extraction sheet did not appear") { sheet(withButton: ["More Options"]) }
        _ = try tabTo(["More Options"])
        try key(Key.space, name: "Space (More Options)")
        let form = try awaitState("The extraction options did not appear") { sheet(withButton: ["Continue…"]) }
        pause(0.4)
        let popUps = popUpButtons(form)
        let order = try tabOrder(in: form)
        try escapeSheets()
        try requireNames(popUps, in: "The extraction options")
        try require(order.missed.isEmpty,
                    "Tab does not reach \(order.missed) in the extraction options; it visits \(order.visited)")
        return ["tab_order": order.visited, "pop_up_buttons": popUps]
    }

    try step("Tab through every page of New Archive", recover: escapeSheets) {
        try key(45, .maskCommand, name: "Command-N")
        let brief = try awaitState("Command-N did not open New Archive") { sheet(withButton: ["More Options"]) }
        try requireNames(popUpButtons(brief), in: "The short New Archive form")
        audit("new-archive-simple")
        capture("23-new-archive-simple")
        _ = try tabTo(["More Options"], maximum: 40)
        try key(Key.space, name: "Space (More Options)")
        let form = try awaitState("More Options did not open the steps") { sheet(withButton: ["Continue"]) }
        var pages: [String: Any] = [:]
        for page in ["Files", "Purpose", "Compression", "Protection", "Parts", "Save"] {
            pause(0.5)
            audit("new-archive-\(page.lowercased())")
            capture("23-new-archive-\(page.lowercased())")
            let popUps = popUpButtons(form)
            try requireNames(popUps, in: "The page \(page) of New Archive")
            let order = try tabOrder(in: form, maximum: 40)
            try require(order.missed.isEmpty,
                        "Tab does not reach \(order.missed) on \(page) of New Archive; it visits \(order.visited)")
            pages[page] = ["tab_order": order.visited, "pop_up_buttons": popUps]
            if page != "Save" {
                _ = try tabTo(["Continue"], maximum: 40)
                try key(Key.space, name: "Space (Continue)")
            }
        }
        return pages
    }

    // The fields for a new password. Nothing is written.
    try step("Tab through the password fields of New Archive", recover: escapeSheets) {
        let form = try awaitState("New Archive closed") { sheet(withButton: ["Continue"]) }
        for _ in 0..<2 {
            _ = try tabTo(["Back"], maximum: 40)
            try key(Key.space, name: "Space (Back)")
            pause(0.5)
        }
        _ = try tabTo(["No password"], maximum: 40)
        try key(Key.down, name: "Down (A password for the files)")
        _ = try awaitState("The page has no password fields") {
            descendants(form, limit: 1500).first { text($0, "AXSubrole") == "AXSecureTextField" }
        }
        capture("25-new-archive-password")
        audit("new-archive-password")
        let order = try tabOrder(in: form, maximum: 40)
        try key(Key.escape, name: "Escape (leave New Archive)")
        _ = try awaitState("Escape did not leave New Archive") { sheets().isEmpty && archiveHasKeyboard() ? true : nil }
        try require(order.missed.isEmpty,
                    "Tab does not reach \(order.missed) beside the password; it visits \(order.visited)")
        return ["tab_order": order.visited]
    }
    var conflictsShown = false
    try step("Tab through the extraction conflicts", recover: escapeSheets) {
        let archive = try makeConflictFixture()
        try start(archive, showing: ["Docs"])
        try key(Key.r, .maskCommand, name: "Command-R")
        _ = try awaitState("Command-R did not show the folder panel") { sheet(withButton: ["Open", "Choose"]) }
        pause(0.4)
        _ = try goTo(archive.deletingLastPathComponent().path, name: "destination path", then: "go to the folder")
        try key(Key.returnKey, name: "Return (choose the folder)")
        _ = try awaitState("The simple extraction sheet did not appear") { sheet(withButton: ["More Options"]) }
        _ = try tabTo(["More Options"])
        try key(Key.space, name: "Space (More Options)")
        _ = try awaitState("The extraction options did not appear") { sheet(withButton: ["Continue…"]) }
        pause(0.4)
        try key(Key.returnKey, name: "Return (Continue…)")
        _ = try awaitState("Continue did not show the extraction review") {
            sheet(withButton: ["Continue…"]) == nil ? sheet(withButton: ["Extract"]) : nil
        }
        pause(0.4)
        try key(Key.returnKey, name: "Return (Extract)")
        let form = try awaitState("The extraction did not ask about the existing file") { sheet(withButton: ["Keep both"]) }
        conflictsShown = true
        pause(0.4)
        let popUps = popUpButtons(form)
        let areas = tablesAndTexts(form)
        let beside = textBesideScrollBars(form)
        audit("extraction-conflicts")
        capture("26-extraction-conflicts")
        let order = try tabOrder(in: form)
        try requireNames(popUps, in: "The conflict sheet")
        let labels = descendants(form).filter { text($0, "AXRole") == "AXStaticText" }
            .compactMap { text($0, "AXValue") }
        try require(labels.contains("0 of 1 chosen") && labels.contains("Choose an action"),
                    "The conflict count or pending action is missing.")
        try require(popUps.contains { $0["name"] == "Action for selection" && $0["value"] == "Choose an action" },
                    "The selected row and its action menu must show the same prompt.")
        try requireNamed(["AXTable: Items that need a choice", "AXTextArea: Note"], in: areas, of: "The conflict sheet")
        try requireClear(beside, of: "The conflict sheet")
        try require(order.missed.isEmpty,
                    "Tab does not reach \(order.missed) in the conflict sheet; it visits \(order.visited)")
        return ["tab_order": order.visited, "pop_up_buttons": popUps, "tables_and_text_areas": areas, "text_and_scroll_bar": beside]
    }

    if conflictsShown, sheet(withButton: ["Keep both"]) != nil {
        try step("Tab through the extraction progress", recover: escapeSheets) {
            _ = try tabTo(["Keep both"], maximum: 12)
            try key(Key.space, name: "Space (Keep both)")
            pause(0.3)
            try key(Key.returnKey, name: "Return (Extract)")
            let form = try awaitState("The progress sheet did not appear") { sheet(withButton: ["Cancel Extraction"]) }
            // The bar is the share of the bytes, 0 to 1000.
            func progress() -> String {
                let nodes = descendants(form, limit: 200)
                let bar = nodes.first { text($0, "AXRole") == "AXProgressIndicator" }
                let counts = nodes.compactMap { text($0, "AXValue") }.first { $0.contains("entries ·") }
                return "\(bar.flatMap { text($0, "AXValue") } ?? "no value") of \(bar.flatMap { text($0, "AXMaxValue") } ?? "?"); \(counts ?? "no counts")"
            }
            var samples = [progress()]
            let order = try tabOrder(in: form, maximum: 6)
            pause(0.5)
            samples.append(progress())
            capture("27-extraction-progress")
            samples.append(progress())
            let during = sheet(withButton: ["Cancel Extraction"]) != nil
            try key(Key.space, name: "Space (Cancel Extraction)")
            let after = try awaitState("The extraction did not stop", timeout: 30) { () -> [String]? in
                guard sheet(withButton: ["Cancel Extraction"]) == nil else { return nil }
                return sheets().first.map(buttons) ?? []
            }
            try require(during, "The extraction ended before Tab was checked")
            try require(order.missed.isEmpty,
                        "Tab does not reach \(order.missed) in the progress sheet; it visits \(order.visited)")
            return ["tab_order": order.visited, "sheet_after_cancel": after, "progress": samples]
        }
    } else {
        failures.append("The progress sheet was not checked, because the conflict sheet is not open")
    }
    if !failures.isEmpty { report["status"] = "failed" }
} catch {
    failures.append(String(describing: error))
    report["status"] = "failed"
    capture("failure-full-keyboard-access", frame: display)
}
_ = keyboardAccess.0 == 0
    ? defaults(["write", "-g", "AppleKeyboardUIMode", "-int", keyboardAccess.1])
    : defaults(["delete", "-g", "AppleKeyboardUIMode"])
report["stage"] = stage
report["steps"] = steps
report["frames"] = frames
report["audits"] = audits
report["failures"] = failures
report["runner_limits"] = runnerLimits
if application.isRunning {
    application.terminate()
    application.waitUntilExit()
}
let data = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
try data.write(to: output.appendingPathComponent("replay.json"))
if !failures.isEmpty {
    fputs(failures.joined(separator: "\n") + "\n", stderr)
    exit(1)
}
