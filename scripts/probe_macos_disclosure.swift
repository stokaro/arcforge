// Why does VO-Backslash not leave a folder of the archive list open?
//
// Usage on a hosted runner: probe_macos_disclosure APP ARCHIVE OUTPUT
//
// ArcForge: the row's AXDisclosing is read every 20 ms after a direct
// AXDisclosing = true, after a press of the button beside the row, after both,
// and after VO-Backslash. The row notifications and the announcements are
// recorded with their times.
//
// A drawn list in an own process answers what ArcForge's rows answer, and logs
// each setter and each press that VoiceOver makes after VO-Backslash:
//   at-once  the row reports the requested state at once, the list changes
//            50 ms later, and a button is beside the row
//   later    the row and the list change 50 ms later, with the button
//   alone    like "later", without the button
//   fast     like "later", but the change comes after 10 ms, as in ArcForge
//
// The step fails when VO-Backslash does not change a row of ArcForge exactly
// once, or when the row does not keep the new state.

import AppKit
import ApplicationServices
import Foundation

func pause(_ seconds: TimeInterval) { RunLoop.main.run(until: Date().addingTimeInterval(seconds)) }

// MARK: - The drawn list

let logPath = ProcessInfo.processInfo.environment["DISCLOSURE_LOG"]
func note(_ line: String) {
    guard let logPath, let file = FileHandle(forWritingAtPath: logPath) else { return }
    file.seekToEndOfFile()
    file.write(Data("\(Date().timeIntervalSince1970) \(line)\n".utf8))
    try? file.close()
}

let allowedForAll: Set<String> = [
    "accessibilityParent", "accessibilityChildren", "accessibilityChildrenInNavigationOrder", "accessibilitySelectedChildren",
    "accessibilityFrame", "accessibilityRole", "accessibilitySubrole", "isAccessibilityEnabled", "accessibilityWindow",
    "accessibilityTopLevelUIElement", "accessibilityRoleDescription", "accessibilityIdentifier", "accessibilityTitle",
    "accessibilityHelp", "accessibilityValue", "isAccessibilityElement", "isAccessibilityFocused", "isAccessibilitySelectorAllowed:",
]

class Element: NSAccessibilityElement {
    weak var list: List?
    var allowed: Set<String> = []
    override func isAccessibilityElement() -> Bool { true }
    override func isAccessibilityEnabled() -> Bool { true }
    override func isAccessibilitySelectorAllowed(_ selector: Selector) -> Bool {
        let name = NSStringFromSelector(selector)
        return allowedForAll.contains(name) || allowed.contains(name)
    }
}

final class Row: Element {
    let name: String
    let isFolder: Bool
    init(_ name: String, folder: Bool, _ list: List) {
        self.name = name
        isFolder = folder
        super.init()
        self.list = list
        allowed = ["isAccessibilitySelected", "setAccessibilitySelected:", "setAccessibilityFocused:", "accessibilityPerformPress",
                   "accessibilityDisclosureLevel", "accessibilityIndex"]
        if folder { allowed.formUnion(["isAccessibilityDisclosed", "setAccessibilityDisclosed:", "accessibilityDisclosedRows"]) }
    }
    var position: Int { list?.shown.firstIndex { $0 === self } ?? 0 }
    override func accessibilityRole() -> NSAccessibility.Role? { .row }
    override func accessibilitySubrole() -> NSAccessibility.Subrole? { .outlineRow }
    override func accessibilityTitle() -> String? { name }
    override func accessibilityParent() -> Any? { list }
    override func accessibilityFrame() -> NSRect { list?.frame(position) ?? .zero }
    override func accessibilityChildren() -> [Any]? { [] }
    override func accessibilityIndex() -> Int { position }
    override func accessibilityDisclosureLevel() -> Int { name == "Child.txt" ? 1 : 0 }
    override func isAccessibilityDisclosed() -> Bool {
        let value = isFolder && list?.reported == true
        if isFolder { note("reads AXDisclosing of \(name): \(value)") }
        return value
    }
    override func setAccessibilityDisclosed(_ value: Bool) {
        note("SETS AXDisclosing of \(name) to \(value)")
        if isFolder { list?.request(value) }
    }
    override func accessibilityDisclosedRows() -> Any? { isFolder && list?.open == true ? list.map { [$0.rows[1]] } : nil }
    override func isAccessibilitySelected() -> Bool { list?.chosen === self }
    override func setAccessibilitySelected(_ value: Bool) {
        note("SETS AXSelected of \(name) to \(value)")
        if value { list?.choose(self) }
    }
    override func isAccessibilityFocused() -> Bool { list?.chosen === self }
    override func setAccessibilityFocused(_ value: Bool) {
        note("SETS AXFocused of \(name) to \(value)")
        if value { list?.choose(self) }
    }
    override func accessibilityPerformPress() -> Bool { note("PRESSES the row \(name)"); return true }
}

final class Triangle: Element {
    override func accessibilityRole() -> NSAccessibility.Role? { .button }
    override func accessibilityTitle() -> String? { list?.open == true ? "Collapse Folder" : "Expand Folder" }
    override func accessibilityParent() -> Any? { list }
    override func accessibilityFrame() -> NSRect {
        let row = list?.frame(0) ?? .zero
        return NSRect(x: row.minX + 4, y: row.minY, width: 14, height: row.height)
    }
    override func accessibilityPerformPress() -> Bool {
        note("PRESSES the button \(accessibilityTitle() ?? "")")
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in self?.list?.toggle() }
        return true
    }
}

final class List: Element {
    weak var canvas: Canvas?
    var rows: [Row] = []
    var triangle: Triangle?
    var chosen: Row?
    /// What the list shows, and what the row answers.
    var open = false
    var reported = false
    let atOnce: Bool
    let delay: Double
    init(_ variant: String, _ canvas: Canvas) {
        atOnce = variant == "at-once"
        delay = variant == "fast" ? 0.01 : 0.05
        super.init()
        self.canvas = canvas
        allowed = ["accessibilityRows", "accessibilitySelectedRows"]
        rows = [Row("Folder", folder: true, self), Row("Child.txt", folder: false, self), Row("Other.txt", folder: false, self)]
        if variant != "alone" {
            triangle = Triangle()
            triangle?.list = self
            triangle?.allowed = ["accessibilityPerformPress", "setAccessibilityFocused:"]
        }
        chosen = rows[0]
    }
    var shown: [Row] { open ? rows : [rows[0], rows[2]] }
    func frame(_ position: Int) -> NSRect {
        guard let canvas else { return .zero }
        return NSAccessibility.screenRect(fromView: canvas, rect: NSRect(x: 0, y: CGFloat(position) * 24, width: canvas.bounds.width, height: 24))
    }
    func request(_ value: Bool) {
        guard value != reported else { return note("   nothing to change") }
        if atOnce { reported = value }
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [self] in if open != value { toggle() } }
    }
    func toggle() {
        open.toggle()
        reported = open
        note("   the list is \(open ? "OPEN" : "CLOSED")")
        canvas?.needsDisplay = true
        NSAccessibility.post(element: rows[0], notification: open ? .rowExpanded : .rowCollapsed)
    }
    func choose(_ row: Row) {
        guard chosen !== row else { return }
        chosen = row
        canvas?.needsDisplay = true
        NSAccessibility.post(element: row, notification: .focusedUIElementChanged)
        NSAccessibility.post(element: self, notification: .selectedRowsChanged)
    }
    override func accessibilityRole() -> NSAccessibility.Role? { .outline }
    override func accessibilityTitle() -> String? { "Test list" }
    override func accessibilityParent() -> Any? { canvas.map { NSAccessibility.unignoredAncestor(of: $0) as Any } }
    override func accessibilityFrame() -> NSRect { canvas.map { NSAccessibility.screenRect(fromView: $0, rect: $0.bounds) } ?? .zero }
    override func accessibilityChildren() -> [Any]? {
        var all: [Any] = shown
        if let triangle { all.insert(triangle, at: 1) }
        return all
    }
    override func accessibilityRows() -> [Any]? { shown }
    override func accessibilitySelectedRows() -> [Any]? { chosen.map { [$0] } ?? [] }
    override func accessibilitySelectedChildren() -> [Any]? { accessibilitySelectedRows() }
}

final class Canvas: NSView {
    var list: List?
    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override func isAccessibilityElement() -> Bool { false }
    override func accessibilityChildren() -> [Any]? { list.map { [$0] } ?? [] }
    override var accessibilityFocusedUIElement: Any? { list?.chosen }
    override func accessibilityHitTest(_ point: NSPoint) -> Any? {
        guard let list else { return nil }
        if let triangle = list.triangle, triangle.accessibilityFrame().contains(point) { return triangle }
        return list.shown.first { $0.accessibilityFrame().contains(point) } ?? list
    }
    override func draw(_: NSRect) {
        NSColor.textBackgroundColor.setFill()
        bounds.fill()
        for (index, row) in (list?.shown ?? []).enumerated() {
            let rect = NSRect(x: 0, y: CGFloat(index) * 24, width: bounds.width, height: 24)
            if row === list?.chosen { NSColor.selectedTextBackgroundColor.setFill(); rect.fill() }
            (row.name as NSString).draw(at: NSPoint(x: 24, y: rect.minY + 4), withAttributes: [.foregroundColor: NSColor.textColor])
        }
    }
}

func showList(_ variant: String) -> Never {
    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    let window = NSWindow(contentRect: NSRect(x: 300, y: 400, width: 500, height: 240), styleMask: [.titled, .closable], backing: .buffered, defer: false)
    window.title = "Disclosure"
    let canvas = Canvas(frame: NSRect(x: 0, y: 0, width: 500, height: 240))
    canvas.list = List(variant, canvas)
    window.contentView!.addSubview(canvas)
    window.makeKeyAndOrderFront(nil)
    window.makeFirstResponder(canvas)
    app.activate(ignoringOtherApps: true)
    app.run()
    exit(0)
}

// MARK: - The check

let environment = ProcessInfo.processInfo.environment
let arguments = CommandLine.arguments
guard environment["GITHUB_ACTIONS"] == "true", environment["RUNNER_ENVIRONMENT"] == "github-hosted", arguments.count >= 3 else {
    fputs("Pass the app, the archive and the output directory on a hosted runner\n", stderr)
    exit(2)
}
if arguments[1] == "--list" { showList(arguments[2]) }
let executable = arguments[1] + "/Contents/MacOS/arcforge"
let archive = arguments[2]
let output = URL(fileURLWithPath: arguments[3], isDirectory: true)

func run(_ executable: String, _ arguments: [String], timeout: TimeInterval = 8) -> (Int32, String) {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: executable)
    process.arguments = arguments
    let pipe = Pipe()
    process.standardOutput = pipe
    process.standardError = pipe
    do { try process.run() } catch { return (-1, String(describing: error)) }
    let deadline = Date().addingTimeInterval(timeout)
    while process.isRunning && Date() < deadline { pause(0.02) }
    if process.isRunning { process.terminate(); return (-2, "timed out") }
    let text = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
    return (process.terminationStatus, text.trimmingCharacters(in: .whitespacesAndNewlines))
}
func ask(_ what: String) -> String {
    let answer = run("/usr/bin/osascript", ["-e", "tell application \"VoiceOver\" to return \(what)"])
    return answer.0 == 0 ? answer.1 : "error \(answer.0): \(answer.1)"
}
func cursor() -> String { ask("text under cursor of vo cursor") }
func phrase() -> String { ask("content of last phrase") }

let source = CGEventSource(stateID: .hidSystemState)
let modifierKeys: [(CGEventFlags, CGKeyCode)] = [(.maskControl, 59), (.maskAlternate, 58), (.maskShift, 56), (.maskCommand, 55)]
let vo: CGEventFlags = [.maskControl, .maskAlternate]
func send(_ code: CGKeyCode, _ flags: CGEventFlags, extra: CGEventFlags = []) {
    var state: CGEventFlags = []
    func post(_ key: CGKeyCode, _ down: Bool, modifier: Bool) {
        let event = CGEvent(keyboardEventSource: source, virtualKey: key, keyDown: down)
        if modifier { event?.type = .flagsChanged }
        event?.flags = modifier ? state : state.union(extra)
        event?.post(tap: .cghidEventTap)
        pause(0.03)
    }
    let held = modifierKeys.filter { flags.contains($0.0) }
    for (flag, key) in held { state.insert(flag); post(key, true, modifier: true) }
    post(code, true, modifier: false)
    post(code, false, modifier: false)
    for (flag, key) in held.reversed() { state.remove(flag); post(key, false, modifier: true) }
}

func read(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}
func title(_ node: AXUIElement) -> String {
    for name in ["AXTitle", "AXDescription"] { if let text = read(node, name) as? String, !text.isEmpty { return text } }
    return ""
}
func role(_ node: AXUIElement) -> String { read(node, "AXRole") as? String ?? "" }
func find(_ root: AXUIElement, _ wanted: String, _ names: [String]) -> AXUIElement? {
    var (all, next) = ([root], 0)
    while next < all.count && all.count < 1500 {
        if role(all[next]) == wanted && names.contains(title(all[next])) { return all[next] }
        all += read(all[next], "AXChildren") as? [AXUIElement] ?? []
        next += 1
    }
    return nil
}
func disclosing(_ node: AXUIElement) -> String { (read(node, "AXDisclosing") as? Bool).map { $0 ? "open" : "closed" } ?? "missing" }
func center(_ node: AXUIElement) -> CGPoint? {
    var (origin, size) = (CGPoint.zero, CGSize.zero)
    guard let position = read(node, "AXPosition"), let extent = read(node, "AXSize"),
          AXValueGetValue(position as! AXValue, .cgPoint, &origin), AXValueGetValue(extent as! AXValue, .cgSize, &size) else { return nil }
    return CGPoint(x: origin.x + min(size.width / 2, 120), y: origin.y + size.height / 2)
}

/// One osascript asks for the last phrase without a break and writes each new
/// one. The time is when the line arrives here.
final class Phrases {
    let process = Process()
    private let lock = NSLock()
    private var lines: [(Date, String)] = []
    func start() {
        let script = """
        set previous to ""
        repeat
            try
                tell application "VoiceOver" to set phrase to content of last phrase
                if phrase is not previous then
                    log phrase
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
            let text = String(decoding: handle.availableData, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
            if text.isEmpty { return }
            lock.lock()
            lines.append((now, text))
            lock.unlock()
        }
        try? process.run()
    }
    func take() -> [(Date, String)] {
        lock.lock()
        defer { lock.unlock(); lines = [] }
        return lines
    }
}
let phrases = Phrases()

/// Row notifications and announcements of the running process, with times.
var notices: [(Date, String)] = []
var observer: AXObserver?
func observe(_ pid: pid_t) {
    if let observer { CFRunLoopRemoveSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(observer), .defaultMode) }
    observer = nil
    AXObserverCreateWithInfoCallback(pid, { _, node, name, info, _ in
        let text = (info as NSDictionary)["AXAnnouncementKey"] as? String
        notices.append((Date(), "\(name) \(text ?? title(node))"))
    }, &observer)
    guard let observer else { return }
    let app = AXUIElementCreateApplication(pid)
    for name in ["AXRowExpanded", "AXRowCollapsed", "AXAnnouncementRequested"] { AXObserverAddNotification(observer, app, name as CFString, nil) }
    CFRunLoopAddSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(observer), .defaultMode)
}

var results: [[String: Any]] = []
var problems: [String] = []
var unheard: [String] = []
func save(_ entry: [String: Any]) {
    results.append(entry)
    let report: [String: Any] = ["os": ProcessInfo.processInfo.operatingSystemVersionString, "cases": results, "problems": problems, "unheard": unheard]
    if let data = try? JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys]) {
        try? data.write(to: output.appendingPathComponent("disclosure.json"))
    }
    let line = ["case", "turn", "key", "cursor", "states", "notices", "calls", "heard"].compactMap { key in entry[key].map { "\(key): \($0)" } }
    print(line.joined(separator: " | "))
}
func after(_ start: Date, _ time: Date) -> Int { Int((time.timeIntervalSince(start) * 1000).rounded()) }

/// Does something and reads the row every 20 ms for 2 s. Only changes are kept.
func watch(_ row: AXUIElement, _ act: () -> Void) -> [String: Any] {
    notices = []
    var states = ["before: \(disclosing(row))"]
    let start = Date()
    act()
    var (last, reads) = ("", 0)
    while Date().timeIntervalSince(start) < 2 {
        let now = disclosing(row)
        reads += 1
        if now != last { states.append("\(after(start, Date())) ms: \(now)"); last = now }
        pause(0.02)
    }
    states.append("at the end: \(last)")
    return ["states": states, "reads": reads, "notices": notices.map { "\(after(start, $0.0)) ms: \($0.1)" }]
}

func startArcForge(_ number: Int) -> (Process, AXUIElement)? {
    let home = output.appendingPathComponent("settings-\(number)", isDirectory: true)
    try? FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
    let settings: [String: Any] = ["appearance": "light", "window": ["width": 1280, "height": 800]]
    try? JSONSerialization.data(withJSONObject: settings).write(to: home.appendingPathComponent("settings.json"))
    let process = Process()
    process.executableURL = URL(fileURLWithPath: executable)
    process.arguments = [archive]
    process.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { _, new in new }
    guard (try? process.run()) != nil else { return nil }
    let app = AXUIElementCreateApplication(process.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 1)
    let deadline = Date().addingTimeInterval(40)
    while Date() < deadline && find(app, "AXRow", ["Docs"]) == nil { pause(0.3) }
    NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
    pause(2)
    observe(process.processIdentifier)
    return (process, app)
}
func stop(_ process: Process) { process.terminate(); process.waitUntilExit(); pause(1) }
func disclose(_ row: AXUIElement, _ value: Bool) {
    AXUIElementSetAttributeValue(row, "AXDisclosing" as CFString, value ? kCFBooleanTrue : kCFBooleanFalse)
}
func pressButton(_ app: AXUIElement, _ name: String) {
    let button = find(app, "AXButton", ["Expand \(name)", "Collapse \(name)"])
    if let button { AXUIElementPerformAction(button, "AXPress" as CFString) } else { notices.append((Date(), "no button beside \(name)")) }
}

// 1. ArcForge without VoiceOver.
let withoutVoiceOver = environment["DISCLOSURE_PARTS"]?.contains("without") == true
for turn in withoutVoiceOver ? [1, 2] : [] {
    guard let (process, app) = startArcForge(turn) else { save(["case": "ArcForge did not start"]); continue }
    for name in ["Docs", "Downloads"] {
        guard let row = find(app, "AXRow", [name]) else { save(["case": "no row \(name)", "turn": turn]); continue }
        let button = find(app, "AXButton", ["Expand \(name)", "Collapse \(name)"])
        func measure(_ label: String, _ act: () -> Void) {
            save(watch(row, act).merging(["case": "ArcForge, \(name), no VoiceOver: \(label)", "turn": turn]) { old, _ in old })
            if disclosing(row) == "open" { disclose(row, false); pause(1) }
        }
        measure("AXDisclosing = true") { disclose(row, true) }
        guard let button else { save(["case": "no button beside \(name)", "turn": turn]); continue }
        measure("press of the button") { AXUIElementPerformAction(button, "AXPress" as CFString) }
        measure("AXDisclosing = true, then a press of the button at once") {
            disclose(row, true)
            AXUIElementPerformAction(button, "AXPress" as CFString)
        }
        measure("AXDisclosing = true, then a press of the button after 100 ms") {
            disclose(row, true)
            pause(0.1)
            pressButton(app, name)
        }
    }
    stop(process)
}

// 2. ArcForge with VoiceOver.
/// Brings the VoiceOver cursor to a row and returns what is under it.
func cursorTo(_ row: AXUIElement, _ name: String) -> String {
    AXUIElementSetAttributeValue(row, "AXFocused" as CFString, kCFBooleanTrue)
    pause(1.5)
    send(118, vo.union(.maskShift), extra: .maskSecondaryFn)
    pause(1.5)
    if !cursor().contains(name), let point = center(row) {
        CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: point, mouseButton: .left)?.post(tap: .cghidEventTap)
        pause(0.5)
        send(96, vo.union(.maskShift), extra: .maskSecondaryFn)
        pause(1.5)
    }
    return cursor()
}
var voiceOverRuns = false
func startVoiceOver() {
    if voiceOverRuns { return }
    _ = run("/System/Library/CoreServices/VoiceOver.app/Contents/MacOS/VoiceOverStarter", [], timeout: 15)
    voiceOverRuns = true
    pause(8)
    phrases.start()
}
for turn in 1...2 {
    guard let (process, app) = startArcForge(turn + 2) else { save(["case": "ArcForge did not start"]); continue }
    startVoiceOver()
    NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
    pause(2)
    for name in ["Docs", "Downloads"] {
        guard let row = find(app, "AXRow", [name]) else { save(["case": "no row \(name)", "turn": turn]); continue }
        let under = cursorTo(row, name)
        for key in ["first VO-Backslash", "second VO-Backslash"] {
            let opens = key.hasPrefix("first")
            pause(1)
            _ = phrases.take()
            let start = Date()
            var entry = watch(row) { send(42, vo) }
            pause(1.5)
            let heard = phrases.take()
            entry["heard"] = heard.map { "\(after(start, $0.0)) ms: \($0.1)" }
            entry["at_the_end"] = disclosing(row)
            let changes = notices.map { $0.1 }.filter { $0.hasPrefix("AXRow") }
            let wanted = "\(opens ? "AXRowExpanded" : "AXRowCollapsed") \(name)"
            if changes != [wanted] || disclosing(row) != (opens ? "open" : "closed") {
                problems.append("\(name), turn \(turn), \(key): \(changes), and the row is \(disclosing(row))")
            }
            if !heard.contains(where: { $0.1.contains(opens ? "expanded" : "collapsed") }) {
                unheard.append("\(name), turn \(turn), \(key): \(heard.map { $0.1 })")
            }
            save(entry.merging(["case": "ArcForge, \(name), VoiceOver", "turn": turn, "key": key, "cursor": under]) { old, _ in old })
            pause(1)
        }
    }
    stop(process)
}

// 3. The drawn list with VoiceOver.
for turn in 1...2 {
    for variant in (environment["DISCLOSURE_LISTS"] ?? "fast").components(separatedBy: ",") {
        let log = output.appendingPathComponent("list-\(variant)-\(turn).txt").path
        FileManager.default.createFile(atPath: log, contents: nil)
        let process = Process()
        process.executableURL = URL(fileURLWithPath: arguments[0])
        process.arguments = ["--list", variant]
        process.environment = environment.merging(["DISCLOSURE_LOG": log]) { _, new in new }
        guard (try? process.run()) != nil else { continue }
        let app = AXUIElementCreateApplication(process.processIdentifier)
        AXUIElementSetMessagingTimeout(app, 1)
        pause(2)
        startVoiceOver()
        NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
        pause(3)
        guard let row = find(app, "AXRow", ["Folder"]) else { save(["case": "no row in the list \(variant)", "turn": turn]); stop(process); continue }
        let under = cursorTo(row, "Folder")
        for key in ["first VO-Backslash", "second VO-Backslash"] {
            let start = Date()
            send(42, vo)
            pause(2.2)
            let heard = phrase()
            let lines = ((try? String(contentsOfFile: log, encoding: .utf8)) ?? "").split(separator: "\n").compactMap { line -> String? in
                let parts = line.split(separator: " ", maxSplits: 1)
                guard let time = Double(parts[0]), time >= start.timeIntervalSince1970, time < start.timeIntervalSince1970 + 2.2 else { return nil }
                return "\(Int((time - start.timeIntervalSince1970) * 1000)) ms: \(parts[1].trimmingCharacters(in: .whitespaces))"
            }
            // Read last, so that this request is not in the log above.
            let end = disclosing(row)
            save(["case": "drawn list, \(variant)", "turn": turn, "key": key, "cursor": under, "calls": lines, "heard": heard, "states": ["at the end: \(end)"]])
            pause(1)
        }
        stop(process)
    }
}
phrases.process.terminate()
_ = run("/usr/bin/osascript", ["-e", "tell application \"VoiceOver\" to quit"])
save(["case": "end"])
unheard.forEach { print("NOT HEARD: \($0)") }
problems.forEach { print("PROBLEM: \($0)") }
exit(problems.isEmpty ? 0 : 1)
