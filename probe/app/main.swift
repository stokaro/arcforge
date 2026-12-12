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
    if let title = text(node, "AXTitle") { return title }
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
    if let value = text(node, "AXValue") { entry["value"] = String(value.prefix(120)) }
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
        ("/", 44, false), (",", 43, false),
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
    static let a: CGKeyCode = 0
    static let f: CGKeyCode = 3
    static let g: CGKeyCode = 5
    static let o: CGKeyCode = 31
    static let r: CGKeyCode = 15
    static let s: CGKeyCode = 1
    static let v: CGKeyCode = 9
    static let w: CGKeyCode = 13
    static let f2: CGKeyCode = 120
    static let z: CGKeyCode = 6
    static let period: CGKeyCode = 47
}


let environment = ProcessInfo.processInfo.environment
try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
            "Run this only on a disposable hosted runner")
try require(AXIsProcessTrusted() && CGPreflightPostEventAccess(), "Accessibility or input permission is unavailable")
let output = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let fixtures = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let bundle = "/Applications/ArcForge.app"
let display = CGDisplayBounds(CGMainDisplayID())
let container = URL(fileURLWithPath: NSHomeDirectory() + "/Library/Containers/com.stokaro.arcforge/Data", isDirectory: true)
var appPid: pid_t = 0
var scenarios: [[String: Any]] = []

func python(_ source: String, _ arguments: [String]) throws -> String {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/bin/python3")
    process.arguments = ["-I", "-c", source] + arguments
    let pipe = Pipe()
    process.standardOutput = pipe
    process.standardError = pipe
    try process.run()
    process.waitUntilExit()
    let result = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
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


func foreground() -> Bool {
    appPid != 0 && NSWorkspace.shared.frontmostApplication?.processIdentifier == appPid
}

let eventSource = CGEventSource(stateID: .hidSystemState)
let modifierKeys: [(CGEventFlags, CGKeyCode)] = [
    (.maskControl, 59), (.maskAlternate, 58), (.maskShift, 56), (.maskCommand, 55),
]

/// Press or release the modifiers as key events of their own.
func postModifiers(_ flags: CGEventFlags, down: Bool) {
    let held = modifierKeys.filter { flags.contains($0.0) }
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

func post(_ code: CGKeyCode, _ flags: CGEventFlags, unicode: String? = nil, toArcForge: Bool = true) throws {
    try require(!toArcForge || foreground(), "ArcForge lost foreground focus before keyboard input")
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

func awaitState<T>(_ description: String, timeout: TimeInterval = 12, _ state: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(timeout)
    while Date() < deadline {
        if let result = state() { return result }
        pause(0.15)
    }
    throw Failure(description)
}


var appElement: AXUIElement!
var stage = "launch"

func mainWindow() -> AXUIElement? {
    if let window = element(appElement, "AXMainWindow") { return window }
    return children(appElement, "AXWindows").first { text($0, "AXSubrole") == "AXStandardWindow" }
}

func windowTitle() -> String { mainWindow().flatMap { text($0, "AXTitle") } ?? "" }

func focused() -> AXUIElement? { element(appElement, "AXFocusedUIElement") }

func focusedWindowIsMain() -> Bool {
    guard let window = element(appElement, "AXFocusedWindow"), let main = mainWindow() else { return false }
    return foreground() && CFEqual(window, main)
}

func sheets() -> [AXUIElement] {
    guard let window = mainWindow() else { return [] }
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


func nodesNamed(_ name: String) -> [AXUIElement] {
    guard let window = mainWindow() else { return [] }
    return descendants(window).filter { label($0) == name }
}

/// The archive list: the element named "Archive contents" that has a size.
func contentsList() -> AXUIElement? {
    nodesNamed("Archive contents").first {
        ["AXOutline", "AXTable"].contains(text($0, "AXRole") ?? "") && bounds($0) != nil
    }
}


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


func focusIsTextField() -> Bool {
    ["AXTextField", "AXSearchField", "AXTextArea", "AXComboBox"].contains(describe(focused())["role"] as? String ?? "")
}


func menuBarItems() -> [AXUIElement] { element(appElement, "AXMenuBar").map { children($0) } ?? [] }

func menuItems(of item: AXUIElement?) -> [AXUIElement] {
    guard let item, let menu = children(item).first else { return [] }
    return children(menu)
}


func menuBarItem(_ title: String) -> AXUIElement? { menuBarItems().first { text($0, "AXTitle") == title } }



func filesTree() -> AXUIElement? { nodesNamed("Files").first { text($0, "AXRole") == "AXOutline" } }

/// ArcForge's file system calls, to see which one the system refused when
/// the sandbox writes no line.
final class FileTrace {
    private let process = Process()
    private let file: URL
    init(_ file: URL, pid: pid_t) throws {
        self.file = file
        process.executableURL = URL(fileURLWithPath: "/usr/bin/script")
        process.arguments = ["-q", "-t", "0", file.path, "/usr/bin/sudo", "-n", "/usr/bin/fs_usage", "-w", "-f", "filesys", String(pid)]
        process.standardInput = FileHandle(forReadingAtPath: "/dev/null")
        process.standardOutput = FileHandle(forWritingAtPath: "/dev/null")
        try process.run()
        pause(3)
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
    /// Calls that ended with EPERM (1) or EACCES (13) on the fixtures or home.
    func refused() -> [String] {
        let data = (try? Data(contentsOf: file)) ?? Data()
        return String(decoding: data, as: UTF8.self).split(whereSeparator: \.isNewline).map(String.init)
            .filter { $0.range(of: #"\[\s*(1|13)\]"#, options: .regularExpression) != nil }
    }
}
var trace: FileTrace?
var order = 0

@discardableResult
func run(_ program: String, _ arguments: [String], timeout: TimeInterval = 60) -> (Int32, String) {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: program)
    process.arguments = arguments
    let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    FileManager.default.createFile(atPath: file.path, contents: nil)
    let handle = FileHandle(forWritingAtPath: file.path)!
    process.standardOutput = handle
    process.standardError = handle
    process.standardInput = FileHandle(forReadingAtPath: "/dev/null")
    guard (try? process.run()) != nil else { return (-1, "could not start \(program)") }
    let deadline = Date().addingTimeInterval(timeout)
    while process.isRunning && Date() < deadline { pause(0.1) }
    let late = process.isRunning
    if late { process.terminate(); pause(0.5) }
    let text = String(decoding: (try? Data(contentsOf: file)) ?? Data(), as: UTF8.self)
    try? FileManager.default.removeItem(at: file)
    if late { return (-2, text + "\n[stopped after \(Int(timeout)) s]") }
    return (process.terminationReason == .uncaughtSignal ? -100 - process.terminationStatus : process.terminationStatus, text)
}

func capture(_ name: String) {
    run("/usr/sbin/screencapture", ["-x", "-t", "png", output.appendingPathComponent(name + ".png").path], timeout: 15)
}

func digest(_ url: URL) -> String {
    (try? python("import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],'rb').read()).hexdigest())", [url.path])) ?? "unreadable"
}

func listing(_ folder: URL) -> [String] {
    guard let walk = FileManager.default.enumerator(atPath: folder.path) else { return ["unreadable"] }
    return walk.compactMap { $0 as? String }.sorted()
}

func texts(_ root: AXUIElement) -> [String] {
    var seen: [String] = []
    for node in descendants(root, limit: 1500) {
        let role = text(node, "AXRole") ?? ""
        guard ["AXStaticText", "AXButton", "AXTextField", "AXCheckBox", "AXPopUpButton", "AXRadioButton"].contains(role) else { continue }
        let value = [label(node), role == "AXStaticText" || role == "AXTextField" || role == "AXPopUpButton" ? text(node, "AXValue") : nil]
            .compactMap { $0 }.first
        if let value, !value.isEmpty { seen.append("\(role.dropFirst(2)): \(value.prefix(400))") }
    }
    return seen
}

func state() -> [String: Any] {
    guard appPid != 0, NSRunningApplication(processIdentifier: appPid) != nil else { return ["running": false] }
    return ["running": true, "title": windowTitle(), "rows": rows().keys.sorted(),
            "sheets": sheets().map(texts),
            "windows": children(appElement, "AXWindows").map { text($0, "AXTitle") ?? "" }]
}

/// Other processes' windows that could be a permission prompt, with text.
func prompts() -> [String] {
    let names = ["UserNotificationCenter", "CoreServicesUIAgent", "SecurityAgent", "universalAccessAuthWarn"]
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
    var found: [String] = []
    for entry in list {
        guard let owner = entry[kCGWindowOwnerName as String] as? String, names.contains(owner),
              let pid = entry[kCGWindowOwnerPID as String] as? pid_t else { continue }
        let app = AXUIElementCreateApplication(pid)
        found.append(owner + ": " + children(app, "AXWindows").flatMap(texts).joined(separator: " | "))
    }
    return found
}

func attach(timeout: TimeInterval = 40) throws {
    let running = try awaitState("ArcForge did not start", timeout: timeout) {
        NSWorkspace.shared.runningApplications.first { $0.bundleIdentifier == "com.stokaro.arcforge" && !$0.isTerminated }
    }
    appPid = running.processIdentifier
    appElement = AXUIElementCreateApplication(appPid)
    _ = try awaitState("ArcForge showed no window", timeout: timeout) { mainWindow() != nil || !children(appElement, "AXWindows").isEmpty ? true : nil }
    trace = try? FileTrace(output.appendingPathComponent(String(format: "%02d-calls.txt", order)), pid: appPid)
    running.activate()
    _ = try? awaitState("front", timeout: 5) { foreground() ? true : nil }
    pause(1)
    // A save that a kill interrupted is offered at the next start.
    for sheet in sheets() where buttons(sheet).contains("Recover…") {
        recoveries.append(texts(sheet))
        capture(String(format: "%02d-recovery-offer", order))
        if let discard = button("Discard", in: sheet) {
            _ = AXUIElementPerformAction(discard, "AXPress" as CFString)
            pause(2)
        }
    }
}

var recoveries: [[String]] = []

func quit() {
    guard appPid != 0 else { return }
    run("/bin/kill", ["-9", String(appPid)])
    pause(1)
    appPid = 0
}

let stamp: DateFormatter = {
    let format = DateFormatter()
    format.locale = Locale(identifier: "en_US_POSIX")
    format.dateFormat = "yyyy-MM-dd HH:mm:ss"
    return format
}()

/// The sandbox lines since `start`, for any process of ArcForge.
func denials(since start: Date) -> [String] {
    pause(2)
    let (_, log) = run("/usr/bin/sudo", ["-n", "/usr/bin/log", "show", "--style", "compact", "--info", "--debug",
                                        "--start", stamp.string(from: start.addingTimeInterval(-1)),
                                        "--predicate", "eventMessage CONTAINS \"deny(\" AND eventMessage CONTAINS \"arcforge\""], timeout: 120)
    return log.split(separator: "\n").map(String.init).filter { $0.contains("deny(") }
}

/// Run one scenario from a fresh start of ArcForge and keep what happened.
func scenario(_ name: String, _ body: () throws -> [String: Any]) {
    order += 1
    let start = Date()
    var entry: [String: Any] = ["name": name, "started": stamp.string(from: start)]
    recoveries = []
    do {
        entry["detail"] = try body()
        entry["result"] = "done"
    } catch {
        entry["result"] = "stopped: \(error)"
    }
    entry["state"] = state()
    entry["prompts"] = prompts()
    if !recoveries.isEmpty { entry["recovery_offers"] = recoveries }
    capture(String(format: "%02d-%@", order, name))
    trace?.stop()
    entry["refused_calls"] = trace?.refused() ?? []
    trace = nil
    let found = denials(since: start)
    entry["denials"] = found
    scenarios.append(entry)
    print("== \(name): \(entry["result"]!), \(found.count) denial lines")
    quit()
    save()
}

func save() {
    let data = try? JSONSerialization.data(withJSONObject: ["scenarios": scenarios, "os": ProcessInfo.processInfo.operatingSystemVersionString],
                                           options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
    try? data?.write(to: output.appendingPathComponent("report.json"))
}

/// A folder of its own for each scenario, outside the folders that macOS
/// guards with its privacy prompts.
func archive(_ folder: String, _ name: String = "sample.zip") throws -> URL {
    let place = fixtures.appendingPathComponent(folder, isDirectory: true)
    try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
    let file = place.appendingPathComponent(name)
    _ = try python("""
    import sys, zipfile
    with zipfile.ZipFile(sys.argv[1], "w") as archive:
        archive.writestr("Guide.txt", "guide\\n")
        archive.writestr("Notes.txt", "notes\\n")
    """, [file.path])
    return file
}

var starts = 0
func start() throws {
    // The application's own messages, for a step that went wrong.
    starts += 1
    let log = output.appendingPathComponent(String(format: "%02d-stderr-%d.txt", order, starts)).path
    run("/usr/bin/open", ["-a", bundle, "--stderr", log, "--stdout", log])
    try attach()
}

func shown(_ name: String) -> Bool { rowNamed(name, in: rows()) != nil }

func awaitRows() throws {
    _ = try awaitState("The archive did not open") { shown("Guide.txt") && shown("Notes.txt") ? true : nil }
    pause(0.5)
}

/// The panel of a sandboxed app belongs to another process; its controls
/// appear in ArcForge's sheet or as a window of its own.
func panel(_ names: Set<String>) throws -> [String] {
    try awaitState("No panel with \(names.sorted())", timeout: 15) { () -> [String]? in
        for root in sheets() + children(appElement, "AXWindows") {
            let found = buttons(root)
            if !Set(found).isDisjoint(with: names) && found.contains("Cancel") { return found }
        }
        return nil
    }
}

func openThroughPanel(_ file: URL) throws -> [String: Any] {
    try key(Key.o, .maskCommand, name: "Command-O")
    var detail: [String: Any] = ["panel_buttons": try panel(["Open"])]
    pause(0.5)
    detail["go_to"] = try goTo(file.path, name: "archive path", then: "go to the archive")
    try key(Key.returnKey, name: "Return (Open)")
    try awaitRows()
    return detail
}

func renameNotes() throws {
    for _ in 0..<4 where !(rowNamed("Notes.txt", in: rows())?["selected"] as? String == "true") {
        try key(Key.down, name: "Down")
        pause(0.3)
    }
    try require(rowNamed("Notes.txt", in: rows())?["selected"] as? String == "true", "Notes.txt is not selected: \(rows())")
    try key(Key.returnKey, name: "Return (rename)")
    _ = try awaitState("no rename field") { focusIsTextField() ? true : nil }
    try key(Key.right, .maskCommand, name: "Command-Right")
    try key(Key.left, [.maskCommand, .maskShift], name: "Command-Shift-Left")
    try type("Notes renamed.txt", name: "new name")
    try key(Key.returnKey, name: "Return (confirm)")
    _ = try awaitState("The rename was not staged") { shown("Notes renamed.txt") ? true : nil }
    pause(0.4)
}

/// Command-S after a rename: what the file and its folder hold afterward.
func saveInPlace(_ file: URL) throws -> [String: Any] {
    try renameNotes()
    let before = digest(file)
    try key(Key.s, .maskCommand, name: "Command-S")
    var seen: [[String]] = []
    for _ in 0..<12 {
        pause(0.5)
        let now = sheets().map(texts).flatMap { $0 }
        if !now.isEmpty, seen.last != now { seen.append(now) }
    }
    return ["sheets_after_save": seen, "archive_changed": digest(file) != before,
            "entries": (try? zipEntries(file))?.keys.sorted() ?? ["unreadable"],
            "folder_after": listing(file.deletingLastPathComponent())]
}

func menuPress(_ path: [String]) throws {
    var items = menuBarItems()
    for (depth, title) in path.enumerated() {
        guard let item = items.first(where: { text($0, "AXTitle") == title }) else {
            throw Failure("No menu item \(title) among \(items.compactMap { text($0, "AXTitle") })")
        }
        if depth == path.count - 1 {
            try require(text(item, "AXEnabled") != "false", "\(title) is disabled")
            _ = AXUIElementPerformAction(item, "AXPress" as CFString)
        } else {
            items = menuItems(of: item)
        }
    }
    pause(0.5)
}

/// Return through the extraction form, its review and its report, and keep
/// the text of every sheet on the way.
func finishExtraction(_ seconds: Int = 30) throws -> [[String]] {
    var seen: [[String]] = []
    var quiet = 0
    for _ in 0..<(seconds * 2) {
        pause(0.5)
        let now = sheets().map(texts).flatMap { $0 }
        if now.isEmpty { quiet += 1; if quiet > 10 { break }; continue }
        quiet = 0
        if seen.last == now { continue }
        seen.append(now)
        capture(String(format: "%02d-extraction-%d", order, seen.count))
        if now.contains("Button: Done") || now.contains("Button: OK") || now.contains("Button: Close") { break }
        if foreground() { try key(Key.returnKey, name: "Return") }
    }
    return seen
}


func presetSettings(_ settings: URL) {
    do {
        var values = (try? JSONSerialization.jsonObject(with: Data(contentsOf: settings)) as? [String: Any]) ?? [:]
        values["presets"] = [["id": "beside", "name": "Beside", "value":
            ["version": 1, "kind": "extract", "placement": "new_folder", "preserve_metadata": true, "destination": ["place": "beside"]] as [String: Any]] as [String: Any]]
        try FileManager.default.createDirectory(at: settings.deletingLastPathComponent(), withIntermediateDirectories: true)
        try JSONSerialization.data(withJSONObject: values).write(to: settings)
    } catch { print("preset not written: \(error)") }
}

/// The text the window itself shows: the status line at the bottom.
func windowTexts() -> [String] {
    (mainWindow().map(texts) ?? []).filter { $0.contains("rchive") || $0.contains("failed") || $0.contains("permitted") }
}

/// Presses Done in Gatekeeper's alerts; ending the agent alone lets macOS 15 show them again.
func closeAlerts() {
    for _ in 0..<5 {
        let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
        let pids = Set(list.compactMap { entry -> pid_t? in
            guard entry[kCGWindowOwnerName as String] as? String == "CoreServicesUIAgent" else { return nil }
            return entry[kCGWindowOwnerPID as String] as? pid_t
        })
        if pids.isEmpty { return }
        for pid in pids {
            for window in children(AXUIElementCreateApplication(pid), "AXWindows") {
                if let done = button("Done", in: window) {
                    _ = AXUIElementPerformAction(done, "AXPress" as CFString)
                }
            }
        }
        pause(1)
    }
    run("/usr/bin/killall", ["CoreServicesUIAgent"])
    pause(1)
}

func saveAs(_ file: URL) throws -> [String: Any] {
    try renameNotes()
    try key(Key.s, [.maskCommand, .maskShift], name: "Command-Shift-S")
    var detail: [String: Any] = ["save_panel": try panel(["Save"])]
    pause(0.6)
    try key(Key.right, .maskCommand, name: "Command-Right")
    try key(Key.left, [.maskCommand, .maskShift], name: "Command-Shift-Left")
    try type("copy.zip", name: "copy.zip")
    pause(0.4)
    capture(String(format: "%02d-save-panel", order))
    try key(Key.returnKey, name: "Return (Save)")
    pause(6)
    detail["window"] = windowTexts()
    detail["folder_after"] = listing(file.deletingLastPathComponent())
    return detail
}

func nodes(named name: String, role: String? = nil) -> [AXUIElement] {
    children(appElement, "AXWindows").flatMap { descendants($0) }
        .filter { label($0) == name && (role == nil || text($0, "AXRole") == role) }
}


func click(_ node: AXUIElement) {
    guard let frame = bounds(node) else { return }
    let point = CGPoint(x: frame.midX, y: frame.midY)
    for kind in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        let event = CGEvent(mouseEventSource: eventSource, mouseType: kind, mouseCursorPosition: point, mouseButton: .left)
        event?.post(tap: .cghidEventTap)
        pause(0.1)
    }
}


// The scenarios of #634.

let settingsFile = container.appendingPathComponent("Library/Application Support/ArcForge/settings.json")
let accessFile = settingsFile.deletingLastPathComponent().appendingPathComponent("folder-access.json")
let temporary = container.appendingPathComponent("tmp")

func roots() -> [AXUIElement] { sheets() + children(appElement, "AXWindows") }

func button(_ name: String, in root: AXUIElement) -> AXUIElement? {
    descendants(root, limit: 1500).first { text($0, "AXRole") == "AXButton" && label($0) == name }
}

/// The panel that asks for access, if it is on screen.
func question() -> AXUIElement? {
    roots().first { root in
        let found = Set(buttons(root))
        return found.contains("Allow") && found.contains("Cancel")
    }
}

enum Answer { case allow, cancel, goTo(String) }
var asked = 0

/// Wait for the panel, keep its text and a picture, and answer it.
func answer(_ answer: Answer, timeout: TimeInterval = 20) throws -> [String: Any] {
    let root = try awaitState("No panel asked for access", timeout: timeout) { question() }
    pause(1.2)
    asked += 1
    capture(String(format: "%02d-question-%d", order, asked))
    let all = texts(root)
    var detail: [String: Any] = [
        "message": all.filter { $0.contains("ArcForge") },
        "allow_enabled": button("Allow", in: root).flatMap { text($0, "AXEnabled") } ?? "?",
        "texts": all.count < 60 ? all : Array(all.prefix(60)),
    ]
    switch answer {
    case .cancel:
        try key(Key.escape, name: "Escape (Cancel)")
    case .goTo(let path):
        detail["go_to"] = try goTo(path, name: "path", then: "go there")
        detail["allow_enabled_after"] = question().flatMap { button("Allow", in: $0) }.flatMap { text($0, "AXEnabled") } ?? "?"
        capture(String(format: "%02d-question-%d-went", order, asked))
        try key(Key.returnKey, name: "Return (Allow)")
    case .allow:
        if let allow = button("Allow", in: root), text(allow, "AXEnabled") == "true" {
            detail["press"] = AXUIElementPerformAction(allow, "AXPress" as CFString).rawValue
        } else {
            try key(Key.returnKey, name: "Return (Allow)")
        }
    }
    let closed = (try? awaitState("the panel to close", timeout: 8) { question() == nil ? true : nil }) != nil
    detail["closed"] = closed
    if !closed {
        capture(String(format: "%02d-question-%d-still", order, asked))
        detail["still"] = roots().map(texts)
    }
    pause(0.8)
    return detail
}

/// Nothing asks for access within `seconds`.
func noQuestion(_ seconds: TimeInterval = 3) -> Bool {
    (try? awaitState("", timeout: seconds) { question() != nil ? true : nil }) == nil
}

/// Quit as the user does, which ends the archive and its access.
func restart(_ between: () throws -> Void = {}) throws {
    try menuPress(["ArcForge", "Quit ArcForge"])
    let running = NSRunningApplication(processIdentifier: appPid)
    let ended = (try? awaitState("", timeout: 15) { running?.isTerminated != false ? true : nil }) != nil
    trace?.stop()
    trace = nil
    if !ended { capture(String(format: "%02d-did-not-quit", order)); quit() }
    appPid = 0
    pause(1)
    try between()
    try start()
}

func keptFolders() -> [String] {
    guard let data = try? Data(contentsOf: accessFile),
          let file = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
          let folders = file["folders"] as? [[String: Any]] else { return ["unreadable or absent"] }
    return folders.map { ($0["path"] as? String) ?? "\($0["path"] ?? "?")" }
}

/// What is under the container's temporary folder: nothing of a finished job.
func leftovers() -> [String] {
    listing(temporary).filter { !$0.contains("com.apple") && !$0.hasSuffix(".metallib") }.prefix(60).map { $0 }
}

func attributes(_ url: URL) -> String {
    run("/bin/sh", ["-c", "stat -f '%Sp %z' \"$1\"; xattr -l \"$1\"", "sh", url.path]).1.trimmingCharacters(in: .whitespacesAndNewlines)
}

func statusLine() -> [String] {
    (mainWindow().map(texts) ?? []).filter { $0.hasPrefix("StaticText") && $0.count > 24 }
}

func summary(_ file: URL) -> [String: Any] {
    ["folder": listing(file.deletingLastPathComponent()), "sheets": sheets().map(texts), "status": statusLine(), "kept": keptFolders()]
}

/// Press Return through the extraction's sheets, answering questions with
/// `answers` in turn, and say what was on the way.
func extraction(_ answers: [Answer] = [], seconds: Int = 30) throws -> [String: Any] {
    var left = answers
    var questions: [[String: Any]] = []
    var seen: [[String]] = []
    var quiet = 0
    for _ in 0..<(seconds * 2) {
        pause(0.5)
        if question() != nil {
            guard !left.isEmpty else { seen.append(["unexpected question"] + texts(question()!)); capture(String(format: "%02d-unexpected", order)); break }
            let next = left.removeFirst()
            questions.append(try answer(next))
            quiet = 0
            // What the window shows right after the answer.
            for wait in [0.5, 1.5] {
                pause(wait)
                seen.append(["after \(next) +\(wait)s"] + (mainWindow().map(texts) ?? []).filter { !$0.hasPrefix("Button: ") } + sheets().flatMap(texts))
                capture(String(format: "%02d-answered-%.1f", order, wait))
            }
            if case .cancel = next { pause(1); seen.append(["after cancel"] + sheets().flatMap(texts)); capture(String(format: "%02d-after-cancel", order)); break }
            continue
        }
        let now = sheets().flatMap(texts)
        if now.isEmpty { quiet += 1; if quiet > 10 { break }; continue }
        quiet = 0
        if seen.last == now { continue }
        seen.append(now)
        let terminal = ["Done", "OK", "Close"].first { now.contains("Button: \($0)") }
        let names = terminal.map { [$0] } ?? ["Extract with Metadata", "Continue…"]
        let control = names.lazy.compactMap { name in sheets().lazy.compactMap { button(name, in: $0) }.first }.first
        if let control {
            try require(AXUIElementPerformAction(control, "AXPress" as CFString) == .success,
                        "The native extraction control did not accept the action")
        }
        if terminal != nil { break }
    }
    return ["questions": questions, "sheets": seen, "unanswered": left.count]
}

func splitZip(_ folder: String) throws -> URL {
    let place = fixtures.appendingPathComponent(folder, isDirectory: true)
    try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
    let (code, log) = run("/bin/sh", ["-ec", "cd \"$1\"; head -c 150000 /dev/urandom > Guide.txt; head -c 90000 /dev/urandom > Notes.txt; zip -q -s 64k sample.zip Guide.txt Notes.txt; rm Guide.txt Notes.txt", "sh", place.path])
    try require(code == 0, "zip -s failed: \(log)")
    return place.appendingPathComponent("sample.zip")
}

func rarSet(_ folder: String) throws -> URL {
    let place = fixtures.appendingPathComponent(folder, isDirectory: true)
    try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
    for number in 1...3 {
        try FileManager.default.copyItem(atPath: "tests/fixtures/rars/rar50/multivol.part\(number).rar", toPath: place.appendingPathComponent("multivol.part\(number).rar").path)
    }
    return place.appendingPathComponent("multivol.part1.rar")
}

/// Command-O and the panel, without waiting for an archive.
func choose(_ file: URL) throws {
    try key(Key.o, .maskCommand, name: "Command-O")
    _ = try panel(["Open"])
    pause(0.5)
    _ = try goTo(file.path, name: "archive path", then: "go to the archive")
    try key(Key.returnKey, name: "Return (Open)")
    pause(1)
}

func awaitAny(_ timeout: TimeInterval = 15) throws -> [String] {
    try awaitState("The archive did not open", timeout: timeout) { rows().isEmpty ? nil : rows().keys.sorted() }
}

func volumes(_ name: String, _ make: (String) throws -> URL) {
    scenario(name) {
        let file = try make(name)
        try start()
        try choose(file)
        var detail: [String: Any] = ["canceled": try answer(.cancel)]
        pause(1.5)
        detail["after_cancel"] = sheets().map(texts)
        capture(String(format: "%02d-volumes-canceled", order))
        detail["rows_after_cancel"] = rows().keys.sorted()
        try key(Key.escape, name: "Escape (the alert)")
        pause(1)
        try choose(file)
        detail["allowed"] = try answer(.allow)
        detail["rows"] = try awaitAny()
        capture(String(format: "%02d-volumes-open", order))
        detail["test"] = try testArchive()
        try restart()
        try choose(file)
        detail["asked_after_restart"] = !noQuestion(3)
        detail["rows_after_restart"] = try awaitAny()
        detail["test_after_restart"] = try testArchive()
        detail["kept"] = keptFolders()
        return detail
    }
}

/// File > Test Archive reads every byte of every volume.
func testArchive() throws -> [[String]] {
    try menuPress(["File", "Test Archive"])
    var seen: [[String]] = []
    for _ in 0..<20 {
        pause(0.5)
        let now = sheets().flatMap(texts)
        if !now.isEmpty, seen.last != now { seen.append(now) }
        if now.contains("Button: OK") || now.contains("Button: Done") || now.contains("Button: Close") { break }
    }
    seen.append(statusLine())
    if !sheets().isEmpty { try key(Key.returnKey, name: "Return (report)"); pause(0.5) }
    return seen
}

func write(presets: [[String: Any]]) throws {
    var values = (try? JSONSerialization.jsonObject(with: Data(contentsOf: settingsFile)) as? [String: Any]) ?? [:]
    values["presets"] = presets
    try FileManager.default.createDirectory(at: settingsFile.deletingLastPathComponent(), withIntermediateDirectories: true)
    try JSONSerialization.data(withJSONObject: values).write(to: settingsFile)
}

func preset(_ id: String, _ value: [String: Any]) -> [String: Any] {
    ["id": id, "name": id, "value": value.merging(["version": 1]) { old, _ in old }]
}

func folder(_ name: String) throws -> URL {
    let place = fixtures.appendingPathComponent(name, isDirectory: true)
    try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
    return place
}

func drag(from: CGPoint, to: CGPoint) {
    func send(_ kind: CGEventType, _ point: CGPoint) {
        CGEvent(mouseEventSource: eventSource, mouseType: kind, mouseCursorPosition: point, mouseButton: .left)?.post(tap: .cghidEventTap)
    }
    send(.mouseMoved, from); pause(0.2)
    send(.leftMouseDown, from); pause(0.4)
    for step in 1...30 {
        let part = CGFloat(step) / 30
        send(.leftMouseDragged, CGPoint(x: from.x + (to.x - from.x) * part, y: from.y + (to.y - from.y) * part))
        pause(0.04)
    }
    for _ in 0..<5 { send(.leftMouseDragged, CGPoint(x: to.x + 1, y: to.y)); pause(0.1) }
    send(.leftMouseUp, to); pause(0.5)
}

func place(_ window: AXUIElement, _ frame: CGRect) {
    var origin = frame.origin, size = frame.size
    if let value = AXValueCreate(.cgPoint, &origin) { AXUIElementSetAttributeValue(window, "AXPosition" as CFString, value) }
    if let value = AXValueCreate(.cgSize, &size) { AXUIElementSetAttributeValue(window, "AXSize" as CFString, value) }
    pause(0.5)
}

/// Drag `file` out of a Finder window onto `target` of ArcForge.
func dropFromFinder(_ file: URL, onto target: () -> CGPoint?) throws -> [String: Any] {
    run("/usr/bin/open", ["-R", file.path])
    let finder = try awaitState("no Finder", timeout: 10) { NSWorkspace.shared.runningApplications.first { $0.bundleIdentifier == "com.apple.finder" } }
    let app = AXUIElementCreateApplication(finder.processIdentifier)
    pause(2)
    let window = try awaitState("no Finder window", timeout: 10) { children(app, "AXWindows").first { descendants($0).contains { (label($0) ?? text($0, "AXValue")) == file.lastPathComponent } } }
    place(window, CGRect(x: 20, y: 60, width: 420, height: 420))
    if let main = mainWindow() { place(main, CGRect(x: 470, y: 60, width: display.width - 490, height: display.height - 160)) }
    NSRunningApplication(processIdentifier: appPid)?.activate()
    pause(1)
    finder.activate()
    pause(1)
    let item = try awaitState("the file is not in Finder") { descendants(window).last { (label($0) ?? text($0, "AXValue")) == file.lastPathComponent && bounds($0) != nil } }
    guard let from = bounds(item), let to = target() else { throw Failure("no place to drag") }
    capture(String(format: "%02d-before-drop", order))
    drag(from: CGPoint(x: from.midX, y: min(from.midY, from.minY + 20)), to: to)
    pause(2)
    let detail: [String: Any] = ["item": describe(item), "from": "\(from)", "to": "\(to)"]
    NSRunningApplication(processIdentifier: appPid)?.activate()
    _ = try? awaitState("front", timeout: 5) { foreground() ? true : nil }
    return detail
}

func middle() -> CGPoint? { mainWindow().flatMap(bounds).map { CGPoint(x: $0.midX + 40, y: $0.midY) } }

let quarantine = "0083;\(String(Int(Date().timeIntervalSince1970), radix: 16));Safari;11111111-2222-3333-4444-555555555555"

/// A ZIP with a script and an application that leave a mark when they run.
func programs(_ name: String) throws -> URL {
    let place = try folder(name)
    let (code, log) = run("/bin/sh", ["-ec", """
    work=$(mktemp -d); cd "$work"
    printf '#!/bin/sh\\necho ran\\n' > run.sh; chmod 755 run.sh; echo guide > Guide.txt
    mkdir -p Hello.app/Contents/MacOS
    cat > hello.c <<'C'
    #include <stdio.h>
    #include <stdlib.h>
    int main(void) { char path[1024]; snprintf(path, sizeof path, "%s/arcforge-hello", getenv("HOME")); FILE *f = fopen(path, "w"); if (!f) return 1; fputs("ran", f); fclose(f); return 0; }
    C
    clang -o Hello.app/Contents/MacOS/Hello hello.c
    printf '<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>CFBundleExecutable</key><string>Hello</string><key>CFBundleIdentifier</key><string>org.stokaro.probe.hello%s</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>' "$2" > Hello.app/Contents/Info.plist
    codesign --force --sign - Hello.app
    zip -q -r -y "$1/sample.zip" Guide.txt run.sh Hello.app
    """, "sh", place.path, String(abs(name.hashValue) % 100000)], timeout: 90)
    try require(code == 0, "the programs were not made: \(log)")
    return place.appendingPathComponent("sample.zip")
}

func runPrograms(_ folder: URL) -> [String: Any] {
    let mark = NSHomeDirectory() + "/arcforge-hello"
    try? FileManager.default.removeItem(atPath: mark)
    let script = run(folder.appendingPathComponent("run.sh").path, [], timeout: 10)
    let app = run("/usr/bin/open", [folder.appendingPathComponent("Hello.app").path], timeout: 15)
    pause(5)
    let asked = prompts()
    capture(String(format: "%02d-programs", order))
    closeAlerts()
    return ["script": "\(script)", "open_app": "\(app)", "app_ran": FileManager.default.fileExists(atPath: mark), "prompts": asked,
            "attributes": ["run.sh", "Guide.txt", "Hello.app", "Hello.app/Contents/MacOS/Hello"].map { $0 + ": " + attributes(folder.appendingPathComponent($0)) }]
}

let only = ProcessInfo.processInfo.environment["PROBE_ONLY"].map { Set($0.split(separator: ",").map(String.init)) } ?? []
let everyScenario = scenario
func step(_ name: String, _ body: () throws -> [String: Any]) {
    if only.isEmpty || only.contains(where: { name.hasPrefix($0) }) { everyScenario(name, body) }
}

try write(presets: [
    preset("Beside", ["kind": "extract", "placement": "new_folder", "preserve_metadata": true, "destination": ["place": "beside"]]),
    preset("Done", ["kind": "extract", "placement": "new_folder", "preserve_metadata": true,
                    "destination": ["place": "folder", "folder": try folder("inbox").path],
                    "after": ["version": 1, "sources": ["action": "move", "folder": try folder("done").path]]]),
    preset("Trash", ["kind": "extract", "placement": "new_folder", "preserve_metadata": true,
                     "destination": ["place": "folder", "folder": try folder("inbox").path],
                     "after": ["version": 1, "sources": ["action": "trash"]]]),
    preset("Release", ["kind": "create", "format": "rar", "volume_size": 65536, "destination": ["place": "folder", "folder": try folder("releases").path]]),
])

step("save-in-place") {
    let file = try archive("save")
    try start()
    _ = try openThroughPanel(file)
    var detail = try saveInPlace(file)
    detail["asked"] = !noQuestion(1)
    detail.merge(summary(file)) { _, new in new }
    detail["attributes"] = attributes(file)
    detail["leftovers"] = leftovers()
    // Once more from the saved archive.
    try key(Key.z, .maskCommand, name: "Command-Z")
    pause(1)
    detail["undo"] = rows().keys.sorted()
    return detail
}
step("save-as-new") {
    let file = try archive("save-as")
    try start()
    _ = try openThroughPanel(file)
    let before = digest(file)
    var detail = try saveAs(file)
    detail["asked"] = !noQuestion(1)
    detail.merge(summary(file)) { _, new in new }
    detail["source_unchanged"] = digest(file) == before
    detail["copy"] = (try? zipEntries(file.deletingLastPathComponent().appendingPathComponent("copy.zip")))?.keys.sorted() ?? ["none"]
    detail["leftovers"] = leftovers()
    return detail
}
step("save-as-replace") {
    let file = try archive("save-replace")
    let copy = try archive("save-replace", "copy.zip")
    let before = digest(copy)
    try start()
    _ = try openThroughPanel(file)
    var detail = try saveAs(file)
    if button("Replace", in: mainWindow()!) != nil || sheets().contains(where: { buttons($0).contains("Replace") }) { capture(String(format: "%02d-replace", order)) }
    for root in roots() { if let replace = button("Replace", in: root) { detail["replace"] = AXUIElementPerformAction(replace, "AXPress" as CFString).rawValue; break } }
    pause(3)
    // ArcForge asks once more before it replaces another file.
    detail["own_question"] = sheets().map(texts)
    capture(String(format: "%02d-replace-file", order))
    for root in roots() { if let replace = button("Replace File", in: root) { detail["replace_file"] = AXUIElementPerformAction(replace, "AXPress" as CFString).rawValue; break } }
    pause(4)
    detail["asked"] = !noQuestion(1)
    detail["sheets_after"] = sheets().map(texts)
    detail.merge(summary(file)) { _, new in new }
    detail["copy_changed"] = digest(copy) != before
    detail["copy"] = (try? zipEntries(copy))?.keys.sorted() ?? ["none"]
    return detail
}
step("save-fails") {
    // The user's own permissions refuse the replacement: the archive and the
    // edit stay.
    let file = try archive("save-fails")
    let place = file.deletingLastPathComponent()
    try start()
    _ = try openThroughPanel(file)
    let before = digest(file)
    run("/bin/chmod", ["555", place.path])
    defer { run("/bin/chmod", ["755", place.path]) }
    var detail = try saveInPlace(file)
    capture(String(format: "%02d-save-failed", order))
    detail["source_unchanged"] = digest(file) == before
    try? key(Key.escape, name: "Escape")
    pause(1)
    detail["rows"] = rows().keys.sorted()
    detail["title"] = windowTitle()
    detail["leftovers"] = leftovers()
    run("/bin/chmod", ["755", place.path])
    try key(Key.s, .maskCommand, name: "Command-S (again)")
    pause(4)
    detail["second_sheets"] = sheets().map(texts)
    detail["second"] = (try? zipEntries(file))?.keys.sorted() ?? ["unreadable"]
    return detail
}
step("extract-beside") {
    let file = try archive("beside")
    try start()
    _ = try openThroughPanel(file)
    let before = digest(file)
    try menuPress(["File", "Extract with Preset", "Beside"])
    var detail: [String: Any] = ["canceled": try extraction([.cancel])]
    detail["folder_after_cancel"] = listing(file.deletingLastPathComponent())
    try require(listing(file.deletingLastPathComponent()) == [file.lastPathComponent],
                "Cancel created or changed an extraction destination")
    func payloads() throws -> Bool {
        let folder = file.deletingLastPathComponent().appendingPathComponent("sample-extracted")
        return try Data(contentsOf: folder.appendingPathComponent("Guide.txt")) == Data("guide\n".utf8)
            && Data(contentsOf: folder.appendingPathComponent("Notes.txt")) == Data("notes\n".utf8)
            && listing(folder) == ["Guide.txt", "Notes.txt"]
    }
    detail["allowed"] = try extraction([.allow])
    let checked = try payloads()
    try require(checked, "Extract after Allow did not write the exact fixture")
    detail["payloads_after_allow"] = checked
    detail.merge(summary(file)) { _, new in new }
    detail["source_unchanged"] = digest(file) == before
    if !sheets().isEmpty { try key(Key.escape, name: "Escape") }
    pause(1)
    if !sheets().isEmpty {
        // Keep what was seen; the step cannot go on.
        detail["stuck"] = sheets().map(texts)
        detail["window"] = mainWindow().map(texts) ?? []
        quit()
        return detail
    }
    try restart {
        for name in listing(file.deletingLastPathComponent()) where !name.hasSuffix(".zip") && !name.contains("/") {
            try FileManager.default.removeItem(at: file.deletingLastPathComponent().appendingPathComponent(name))
        }
    }
    _ = try openThroughPanel(file)
    try menuPress(["File", "Extract with Preset", "Beside"])
    detail["after_restart"] = try extraction([])
    let checkedAfterRestart = try payloads()
    try require(checkedAfterRestart && digest(file) == before,
                "Extract after restart changed the archive or its extracted contents")
    detail["payloads_after_restart"] = checkedAfterRestart
    detail["folder_after_restart"] = listing(file.deletingLastPathComponent())
    detail["leftovers"] = leftovers()
    return detail
}
step("bookmark-replaced-folder") {
    // The folder the bookmark names was moved away, and another is in its
    // place: the permission is not for that one.
    let file = try archive("replaced")
    let place = file.deletingLastPathComponent()
    try start()
    _ = try openThroughPanel(file)
    try menuPress(["File", "Extract with Preset", "Beside"])
    var detail: [String: Any] = ["first": try extraction([.allow])]
    try restart {
        try FileManager.default.moveItem(at: place, to: place.deletingLastPathComponent().appendingPathComponent("replaced-moved"))
        _ = try archive("replaced")
    }
    _ = try openThroughPanel(file)
    try menuPress(["File", "Extract with Preset", "Beside"])
    detail["second"] = try extraction([.allow])
    detail["folder"] = listing(place)
    detail["moved_folder"] = listing(place.deletingLastPathComponent().appendingPathComponent("replaced-moved"))
    detail["kept"] = keptFolders()
    return detail
}
step("bookmark-broken") {
    let file = try archive("broken")
    try start()
    _ = try openThroughPanel(file)
    try menuPress(["File", "Extract with Preset", "Beside"])
    var detail: [String: Any] = ["first": try extraction([.allow])]
    try restart {
        var saved = try JSONSerialization.jsonObject(with: Data(contentsOf: accessFile)) as? [String: Any] ?? [:]
        let folders = (saved["folders"] as? [[String: Any]] ?? []).map { folder -> [String: Any] in
            var folder = folder
            if let bookmark = folder["bookmark"] as? String { folder["bookmark"] = String(bookmark.reversed()) }
            return folder
        }
        saved["folders"] = folders
        try JSONSerialization.data(withJSONObject: saved).write(to: accessFile)
        for name in listing(file.deletingLastPathComponent()) where !name.hasSuffix(".zip") && !name.contains("/") {
            try FileManager.default.removeItem(at: file.deletingLastPathComponent().appendingPathComponent(name))
        }
    }
    _ = try openThroughPanel(file)
    try menuPress(["File", "Extract with Preset", "Beside"])
    detail["second"] = try extraction([.allow])
    detail.merge(summary(file)) { _, new in new }
    return detail
}
step("cancel-extraction") {
    // The job has its folder from the bookmark only. Stop it half-way: the
    // cleanup still has access.
    let file = try archive("cancel", "large.zip")
    let place = file.deletingLastPathComponent()
    let (code, log) = run("/bin/sh", ["-ec", "cd \"$1\"; rm large.zip; mkdir in; for n in 1 2 3 4 5 6 7 8 9 10 11 12; do head -c 120000000 /dev/zero | tr '\\0' 'a' > in/Guide$n.txt; done; cd in; zip -q -1 ../large.zip *; cd ..; rm -r in", "sh", place.path], timeout: 180)
    try require(code == 0, log)
    let before = digest(file)
    try start()
    try choose(file)
    _ = try awaitAny()
    try menuPress(["File", "Extract with Preset", "Beside"])
    var detail: [String: Any] = ["first": try extraction([.allow], seconds: 60)]
    detail["folder_first"] = listing(place)
    try restart {
        for name in listing(place) where name != "large.zip" && !name.contains("/") { try FileManager.default.removeItem(at: place.appendingPathComponent(name)) }
    }
    try choose(file)
    _ = try awaitAny()
    try menuPress(["File", "Extract with Preset", "Beside"])
    pause(1.5)
    for name in ["Continue…", "Extract with Metadata"] {
        let found = try awaitState("no \(name)") { roots().compactMap { button(name, in: $0) }.first }
        _ = AXUIElementPerformAction(found, "AXPress" as CFString)
        pause(0.3)
    }
    var during: [String] = []
    for _ in 0..<100 {
        pause(0.1)
        let now = listing(place)
        if now.count > 1 { during = now; break }
    }
    detail["during"] = during
    try key(Key.period, .maskCommand, name: "Command-Period")
    pause(4)
    detail["sheets"] = sheets().map(texts)
    capture(String(format: "%02d-canceled", order))
    detail["folder"] = listing(place)
    detail["leftovers"] = leftovers()
    detail["archive_unchanged"] = digest(file) == before
    return detail
}
volumesStep("volumes-rar", rarSet)
volumesStep("volumes-split-zip", splitZip)
step("path-argument") {
    let file = try archive("path-argument")
    run("/usr/bin/open", ["-a", bundle, "--args", file.path])
    try attach()
    var detail: [String: Any] = ["canceled": try answer(.cancel)]
    pause(1)
    detail["after_cancel"] = statusLine()
    detail["sheets_after_cancel"] = sheets().map(texts)
    quit()
    run("/usr/bin/open", ["-a", bundle, "--args", file.path])
    try attach()
    let root = try awaitState("no second question", timeout: 15) { question() }
    pause(1)
    let direct = button("Allow", in: root).flatMap { text($0, "AXEnabled") } == "true"
    detail["preselected"] = direct
    detail["allowed"] = try answer(direct ? .allow : .goTo(file.path))
    try awaitRows()
    detail.merge(try saveInPlace(file)) { _, new in new }
    return detail
}
step("typed-path") {
    let file = try archive("typed-path")
    try start()
    try menuPress(["File", "Open by Path…"])
    _ = try awaitState("no path field") { focusIsTextField() ? true : nil }
    try paste(file.path, name: "typed path")
    capture(String(format: "%02d-typed", order))
    try key(Key.returnKey, name: "Return (Open)")
    let root = try awaitState("no question", timeout: 15) { question() }
    pause(1)
    let direct = button("Allow", in: root).flatMap { text($0, "AXEnabled") } == "true"
    var detail: [String: Any] = ["preselected": direct]
    // Another file is not what was asked for.
    _ = try archive("typed-path", "other.zip")
    detail["allowed"] = try answer(direct ? .allow : .goTo(file.path))
    try awaitRows()
    detail["opened"] = windowTitle()
    return detail
}
step("typed-path-other-file") {
    // The panel does not take another file.
    let file = try archive("typed-other")
    let other = try archive("typed-other", "other.zip")
    try start()
    try menuPress(["File", "Open by Path…"])
    _ = try awaitState("no path field") { focusIsTextField() ? true : nil }
    try paste(file.path, name: "typed path")
    try key(Key.returnKey, name: "Return (Open)")
    var detail: [String: Any] = ["other": try answer(.goTo(other.path))]
    pause(1)
    detail["sheets"] = roots().map(texts).map { Array($0.prefix(40)) }
    detail["rows"] = rows().keys.sorted()
    return detail
}
step("places") {
    let file = try archive("places-folder")
    let place = file.deletingLastPathComponent()
    try start()
    let pin = try awaitState("no Pin button") { nodes(named: "Pin Folder to Sidebar").first }
    detailClick(pin)
    _ = try awaitState("No folder panel", timeout: 15) { roots().contains { buttons($0).contains("Cancel") } ? true : nil }
    pause(1)
    _ = try goTo(place.path, name: "folder", then: "go to the folder")
    capture(String(format: "%02d-pin-panel", order))
    try key(Key.returnKey, name: "Return (Open)")
    pause(3)
    var detail: [String: Any] = ["files": filesRows(), "kept": keptFolders()]
    capture(String(format: "%02d-pinned", order))
    try restart()
    pause(2)
    detail["files_after_restart"] = filesRows()
    try open(place: "places-folder")
    detail["asked"] = !noQuestion(3)
    detail["files_open"] = filesRows()
    capture(String(format: "%02d-place-open", order))
    // A new file appears by itself.
    _ = try archive("places-folder", "later.zip")
    pause(6)
    detail["files_after_a_change"] = filesRows()
    if let row = filesRow("sample.zip") { detailClick(row, twice: true); pause(2) }
    detail["opened"] = rows().keys.sorted()
    detail["title"] = windowTitle()
    return detail
}
step("place-downloads") {
    let downloads = URL(fileURLWithPath: NSHomeDirectory() + "/Downloads")
    run("/bin/cp", [try archive("for-downloads").path, downloads.appendingPathComponent("sample.zip").path])
    try start()
    var detail: [String: Any] = ["files": filesRows()]
    try open(place: "Downloads")
    detail["prompts"] = prompts()
    detail["canceled"] = try answer(.cancel)
    detail["files_after_cancel"] = filesRows()
    detail["status"] = statusLine()
    capture(String(format: "%02d-downloads-canceled", order))
    try open(place: "Downloads")
    detail["allowed"] = try answer(.allow)
    pause(3)
    detail["prompts_after"] = prompts()
    detail["files_open"] = filesRows()
    capture(String(format: "%02d-downloads", order))
    try restart()
    try open(place: "Downloads")
    detail["asked_after_restart"] = !noQuestion(3)
    detail["prompts_after_restart"] = prompts()
    detail["files_after_restart"] = filesRows()
    return detail
}
step("rebuild-volumes") {
    let place = try folder("rebuild")
    for name in ["set.part01.rar", "set.part03.rar", "set.part04.rar", "set.part01.rev"] {
        try FileManager.default.copyItem(atPath: "probe/app/set/" + name, toPath: place.appendingPathComponent(name).path)
    }
    try start()
    try choose(place.appendingPathComponent("set.part01.rar"))
    var detail: [String: Any] = ["allowed": try answer(.allow)]
    pause(2)
    detail["alert"] = sheets().map(texts)
    capture(String(format: "%02d-missing-volume", order))
    func press(_ name: String) throws {
        let found = try awaitState("no button \(name) in \(sheets().map(texts))") { roots().compactMap { button(name, in: $0) }.first }
        _ = AXUIElementPerformAction(found, "AXPress" as CFString)
        pause(2)
    }
    try press("Rebuild Volumes…")
    detail["check"] = sheets().map(texts)
    capture(String(format: "%02d-rebuild-check", order))
    try press("Rebuild")
    pause(3)
    detail["asked"] = !noQuestion(1)
    detail["result"] = sheets().map(texts)
    detail["folder"] = listing(place)
    detail["rebuilt"] = digest(place.appendingPathComponent("set.part02.rar"))
    return detail
}
step("trash-rename-move") {
    let file = try archive("relocate")
    let target = try folder("relocate-target")
    try start()
    _ = try openThroughPanel(file)
    try menuPress(["File", "Rename…"])
    var detail: [String: Any] = ["rename_panel": try panel(["Save", "Rename", "Move"])]
    pause(0.8)
    capture(String(format: "%02d-rename-panel", order))
    try key(Key.right, .maskCommand, name: "Command-Right")
    try key(Key.left, [.maskCommand, .maskShift], name: "Command-Shift-Left")
    try type("renamed.zip", name: "renamed.zip")
    try key(Key.returnKey, name: "Return (Rename)")
    pause(3)
    detail["asked_for_rename"] = !noQuestion(1)
    detail["folder_after_rename"] = listing(file.deletingLastPathComponent())
    detail["title"] = windowTitle()
    detail["rename_sheets"] = sheets().map(texts)
    try menuPress(["File", "Move To…"])
    _ = try awaitState("No folder panel", timeout: 15) { roots().contains { buttons($0).contains("Cancel") } ? true : nil }
    pause(1)
    _ = try goTo(target.path, name: "folder", then: "go to the folder")
    try key(Key.returnKey, name: "Return (Move)")
    pause(3)
    detail["asked_for_move"] = !noQuestion(1)
    detail["target"] = listing(target)
    detail["move_sheets"] = sheets().map(texts)
    detail["title_after_move"] = windowTitle()
    // The toolbar's and the Archive menu's Move to Trash.
    let trash = menuBarItems().flatMap { deep($0) }.first { text($0, "AXTitle") == "Move to Trash" }
    if let trash { detail["trash_press"] = AXUIElementPerformAction(trash, "AXPress" as CFString).rawValue }
    else {
        let more = nodes(named: "Move Archive").first ?? nodes(named: "Move").first
        detail["move_button"] = describe(more)
        if let more { detailClick(more); pause(1); capture(String(format: "%02d-move-menu", order))
            if let item = children(appElement).flatMap({ deep($0) }).first(where: { text($0, "AXTitle") == "Move to Trash" }) ?? nodes(named: "Move to Trash").first {
                detail["trash_press"] = AXUIElementPerformAction(item, "AXPress" as CFString).rawValue
            }
        }
    }
    pause(3)
    for root in roots() { if let move = button("Move to Trash", in: root) { detail["confirm"] = texts(root); _ = AXUIElementPerformAction(move, "AXPress" as CFString); break } }
    pause(3)
    detail["asked_for_trash"] = !noQuestion(1)
    detail["target_after_trash"] = listing(target)
    detail["trash"] = run("/bin/ls", [NSHomeDirectory() + "/.Trash"]).1
    detail["trash_sheets"] = sheets().map(texts)
    return detail
}
step("preset-done") {
    let file = try archive("preset-done", "done-sample.zip")
    try start()
    _ = try openThroughPanel(file)
    try menuPress(["File", "Extract with Preset", "Done"])
    var detail: [String: Any] = ["extraction": try extraction([.allow, .allow])]
    pause(3)
    detail["inbox"] = listing(try folder("inbox"))
    detail["done"] = listing(try folder("done"))
    detail.merge(summary(file)) { _, new in new }
    return detail
}
step("preset-trash") {
    let file = try archive("preset-trash", "trash-sample.zip")
    try start()
    _ = try openThroughPanel(file)
    try menuPress(["File", "Extract with Preset", "Trash"])
    var detail: [String: Any] = ["extraction": try extraction([.allow])]
    pause(3)
    detail["inbox"] = listing(try folder("inbox"))
    detail["trash"] = run("/bin/ls", [NSHomeDirectory() + "/.Trash"]).1
    detail.merge(summary(file)) { _, new in new }
    return detail
}
step("new-archive-volumes") {
    let inputs = try folder("inputs")
    run("/bin/sh", ["-c", "cd \"$1\"; head -c 150000 /dev/urandom > Guide.txt; head -c 90000 /dev/urandom > Notes.txt", "sh", inputs.path])
    try start()
    var detail: [String: Any] = [:]
    func review(_ label: String) throws {
        try menuPress(["File", "New Archive with Preset", "Release"])
        _ = try awaitState("No panel for the files", timeout: 15) { roots().contains { buttons($0).contains("Cancel") } ? true : nil }
        pause(1)
        capture(String(format: "%02d-inputs-\(label)", order))
        var went: [String: Any] = [:]
        for _ in 0..<3 {
            pause(1.5)
            went = try goTo(inputs.path, name: "folder", then: "go to the folder")
            if went["field_appeared"] as? Bool == true { break }
        }
        pause(1)
        // Into the column with the files.
        try key(Key.right, name: "Right")
        pause(0.5)
        try key(Key.a, .maskCommand, name: "Command-A")
        pause(0.5)
        let open = try awaitState("no Open button") { roots().compactMap { button("Open", in: $0) }.first }
        _ = AXUIElementPerformAction(open, "AXPress" as CFString)
        pause(2)
        if let contents = roots().compactMap({ button("Review Contents…", in: $0) }).first {
            _ = AXUIElementPerformAction(contents, "AXPress" as CFString)
            pause(2)
        }
        detail["review_\(label)"] = sheets().map(texts)
        capture(String(format: "%02d-review-\(label)", order))
        guard let create = roots().compactMap({ button("Create Archive", in: $0) }).first else { throw Failure("no Create Archive: \(roots().map(texts))") }
        _ = AXUIElementPerformAction(create, "AXPress" as CFString)
    }
    try review("cancel")
    detail["canceled"] = try answer(.cancel)
    pause(1)
    detail["review_after_cancel"] = sheets().map(texts)
    capture(String(format: "%02d-after-cancel", order))
    detail["releases_after_cancel"] = listing(try folder("releases"))
    if let cancel = roots().compactMap({ button("Cancel", in: $0) }).first {
        _ = AXUIElementPerformAction(cancel, "AXPress" as CFString)
        pause(1)
    }
    try review("allow")
    detail["allowed"] = try answer(.allow)
    let releases = try folder("releases")
    _ = try? awaitState("no volumes", timeout: 30) { listing(releases).count >= 4 ? true : nil }
    pause(2)
    detail["releases"] = listing(releases)
    detail["sheets"] = sheets().map(texts)
    capture(String(format: "%02d-created", order))
    return detail
}
step("drop-archive") {
    let file = try archive("drop")
    try start()
    var detail = try dropFromFinder(file, onto: middle)
    pause(2)
    detail["rows"] = rows().keys.sorted()
    detail["asked"] = !noQuestion(2)
    detail["title"] = windowTitle()
    if shown("Guide.txt") { detail.merge(try saveInPlace(file)) { _, new in new } }
    return detail
}
step("drop-into-archive") {
    let file = try archive("drop-into")
    let added = file.deletingLastPathComponent().appendingPathComponent("Added.txt")
    try Data("added\n".utf8).write(to: added)
    try start()
    _ = try openThroughPanel(file)
    var detail = try dropFromFinder(added, onto: middle)
    pause(2)
    detail["sheets"] = sheets().map(texts)
    capture(String(format: "%02d-dropped", order))
    if !sheets().isEmpty { try key(Key.returnKey, name: "Return (Add)"); pause(2) }
    detail["rows"] = rows().keys.sorted()
    try key(Key.s, .maskCommand, name: "Command-S")
    pause(4)
    detail["entries"] = (try? zipEntries(file))?.keys.sorted() ?? ["unreadable"]
    detail["asked"] = !noQuestion(1)
    return detail
}
step("programs-without-mark") {
    let file = try programs("programs-plain")
    try start()
    try choose(file)
    _ = try awaitAny()
    try menuPress(["File", "Extract with Preset", "Beside"])
    var detail: [String: Any] = ["extraction": try extraction([.allow])]
    detail["run"] = runPrograms(file.deletingLastPathComponent().appendingPathComponent("sample-extracted"))
    detail["folder"] = listing(file.deletingLastPathComponent())
    return detail
}
step("programs-downloaded") {
    let file = try programs("programs-downloaded")
    run("/usr/bin/xattr", ["-w", "com.apple.quarantine", quarantine, file.path])
    try start()
    try choose(file)
    _ = try awaitAny()
    try menuPress(["File", "Extract with Preset", "Beside"])
    var detail: [String: Any] = ["extraction": try extraction([.allow])]
    detail["run"] = runPrograms(file.deletingLastPathComponent().appendingPathComponent("sample-extracted"))
    detail["archive_before"] = attributes(file)
    // A save keeps the mark of the archive.
    if !sheets().isEmpty { try key(Key.escape, name: "Escape") }
    for _ in 0..<6 where !(rowNamed("Guide.txt", in: rows())?["selected"] as? String == "true") { try key(Key.down, name: "Down") }
    try key(Key.backspace, .maskCommand, name: "Command-Backspace")
    pause(1)
    detail["rows"] = rows().keys.sorted()
    try key(Key.s, .maskCommand, name: "Command-S")
    pause(4)
    detail["archive_after"] = attributes(file)
    detail["entries"] = (try? zipEntries(file))?.keys.sorted() ?? ["unreadable"]
    return detail
}
step("exfat") {
    let image = fixtures.appendingPathComponent("probe.dmg")
    let made = run("/bin/sh", ["-ec", "hdiutil create -quiet -size 64m -fs ExFAT -volname PROBE \"$1\"; hdiutil attach -quiet \"$1\"", "sh", image.path], timeout: 90)
    try require(made.0 == 0, "no ExFAT volume: \(made.1)")
    defer { run("/usr/bin/hdiutil", ["detach", "-force", "/Volumes/PROBE"], timeout: 40) }
    let file = URL(fileURLWithPath: "/Volumes/PROBE/sample.zip")
    run("/bin/cp", [try archive("for-exfat").path, file.path])
    try start()
    _ = try openThroughPanel(file)
    var detail = try saveInPlace(file)
    detail["asked"] = !noQuestion(1)
    detail["prompts"] = prompts()
    try menuPress(["File", "Extract with Preset", "Beside"])
    detail["extraction"] = try extraction([.allow])
    detail["volume"] = listing(file.deletingLastPathComponent()).filter { !$0.hasPrefix(".") }
    quit()
    return detail
}
step("settings-no-programs") {
    try start()
    try key(Key.comma, .maskCommand, name: "Command-Comma")
    pause(2)
    let page = try awaitState("no Presets page") { children(appElement, "AXWindows").flatMap { descendants($0) }.first { label($0) == "Presets" && (bounds($0)?.width ?? 0) > 0 } }
    click(page)
    pause(1.5)
    capture(String(format: "%02d-presets", order))
    var detail: [String: Any] = ["texts": children(appElement, "AXWindows").flatMap(texts)]
    // The Afterward page of a preset that moves its archive.
    func labeled(_ name: String) throws -> AXUIElement {
        try awaitState("nothing named \(name)") { children(appElement, "AXWindows").flatMap { descendants($0) }.first { label($0) == name && (bounds($0)?.width ?? 0) > 0 } }
    }
    click(try labeled("For extracting"))
    pause(1)
    click(try labeled("Done"))
    pause(0.5)
    click(try labeled("Edit…"))
    pause(1.5)
    click(try labeled("Afterward"))
    pause(1.5)
    capture(String(format: "%02d-preset-afterward", order))
    detail["afterward"] = children(appElement, "AXWindows").flatMap(texts)
    return detail
}
save()
print("done")

func volumesStep(_ name: String, _ make: @escaping (String) throws -> URL) {
    if only.isEmpty || only.contains(where: { name.hasPrefix($0) }) { volumes(name, make) }
}

func deep(_ node: AXUIElement, _ depth: Int = 5) -> [AXUIElement] {
    depth == 0 ? [node] : [node] + children(node).flatMap { deep($0, depth - 1) }
}

func detailClick(_ node: AXUIElement, twice: Bool = false) {
    guard twice else { return click(node) }
    guard let frame = bounds(node) else { return }
    let point = CGPoint(x: frame.minX + min(frame.width / 2, 60), y: frame.midY)
    for count in 1...2 {
        for kind in [CGEventType.leftMouseDown, .leftMouseUp] {
            let event = CGEvent(mouseEventSource: eventSource, mouseType: kind, mouseCursorPosition: point, mouseButton: .left)
            event?.setIntegerValueField(.mouseEventClickState, value: Int64(count))
            event?.post(tap: .cghidEventTap)
            pause(0.05)
        }
    }
}

func filesRowNodes() -> [AXUIElement] {
    guard let tree = filesTree() else { return [] }
    return descendants(tree).filter { text($0, "AXRole") == "AXRow" }
}

func filesRows() -> [String] { filesRowNodes().compactMap(label) }

func filesRow(_ name: String) -> AXUIElement? {
    filesRowNodes().first { let shown = label($0) ?? ""; return shown == name || shown.hasPrefix(name + ",") }
}

/// Select a place in Files and open it with the Right arrow.
func open(place name: String) throws {
    let row = try awaitState("no place \(name) among \(filesRows())") { filesRow(name) }
    click(row)
    pause(0.6)
    try key(Key.right, name: "Right (open the place)")
    pause(0.8)
}
