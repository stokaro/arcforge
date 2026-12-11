// What does ArcForge post after Load Full Preview, and what does VoiceOver say (#762)?
//
// Usage on a hosted runner: probe_macos_preview_announcement APP ARCHIVE OUTPUT
//
// The archive has Large.txt, over the automatic preview limit. The notifications
// of the application and the phrases of VoiceOver are recorded for 6 s on one
// clock, in ms after the key. A drawn window in an own process then repeats
// the sequence: the button goes, the group Inspector gets the focus, and
// the two status announcements come in a given order, after a given time and
// with a given priority.

import AppKit
import ApplicationServices
import Foundation

func pause(_ seconds: TimeInterval) { RunLoop.main.run(until: Date().addingTimeInterval(seconds)) }

// MARK: - The drawn window

final class Item: NSAccessibilityElement {
    weak var canvas: Canvas?
    let kind: NSAccessibility.Role
    let name: String
    let box: NSRect
    init(_ kind: NSAccessibility.Role, _ name: String, _ box: NSRect, _ canvas: Canvas) {
        (self.kind, self.name, self.box, self.canvas) = (kind, name, box, canvas)
        super.init()
    }
    override func isAccessibilityElement() -> Bool { true }
    override func isAccessibilityEnabled() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { kind }
    override func accessibilityTitle() -> String? { name }
    override func accessibilityFrame() -> NSRect { canvas.map { NSAccessibility.screenRect(fromView: $0, rect: box) } ?? .zero }
    override func accessibilityParent() -> Any? { kind == .button ? canvas?.group : canvas.map { NSAccessibility.unignoredAncestor(of: $0) as Any } }
    override func accessibilityChildren() -> [Any]? { kind == .group ? canvas?.inside : [] }
    override func isAccessibilityFocused() -> Bool { canvas?.focused === self }
    override func setAccessibilityFocused(_ value: Bool) { if value { canvas?.focus(self) } }
    override func accessibilityPerformPress() -> Bool {
        guard kind == .button else { return false }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.016) { [weak self] in self?.canvas?.load() }
        return true
    }
}
final class Canvas: NSView {
    var group: Item!
    var button: Item?
    var other: Item!
    weak var focused: Item?
    /// "focus-first" or "status-first", the delay and the priority.
    var order = "", delay = 0.0, priority = 50
    var inside: [Any] { [button, other].compactMap { $0 } }
    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override func isAccessibilityElement() -> Bool { false }
    override func accessibilityChildren() -> [Any]? { [group!] }
    override var accessibilityFocusedUIElement: Any? { focused }
    override func accessibilityHitTest(_ point: NSPoint) -> Any? {
        for item in [button, other, group].compactMap({ $0 }) where item.accessibilityFrame().contains(point) { return item }
        return nil
    }
    func focus(_ item: Item) {
        focused = item
        NSAccessibility.post(element: item, notification: .focusedUIElementChanged)
    }
    func say(_ text: String, _ priority: Int) {
        NSAccessibility.post(element: window!, notification: .announcementRequested,
                             userInfo: [.announcement: text, .priority: NSNumber(value: priority)])
    }
    func load() {
        let gone = button
        button = nil
        needsDisplay = true
        let result = { [self] in say("Previewed 31457280 bytes", priority) }
        if order == "status-first" {
            say("Reading the preview", 50)
            if delay == 0 { result() }
            focus(group)
        } else {
            focus(group)
            say("Reading the preview", 50)
            if delay == 0 { result() }
        }
        if let gone { NSAccessibility.post(element: gone, notification: .uiElementDestroyed) }
        if delay > 0 { DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: result) }
    }
    override func draw(_: NSRect) {
        NSColor.windowBackgroundColor.setFill()
        bounds.fill()
        for item in [button, other].compactMap({ $0 }) { (item.name as NSString).draw(at: item.box.origin, withAttributes: [.foregroundColor: NSColor.labelColor]) }
    }
}
func showWindow(_ order: String, _ delay: Double, _ priority: Int) -> Never {
    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    let window = NSWindow(contentRect: NSRect(x: 300, y: 400, width: 500, height: 240), styleMask: [.titled, .closable], backing: .buffered, defer: false)
    window.title = "Announcement"
    let canvas = Canvas(frame: NSRect(x: 0, y: 0, width: 500, height: 240))
    (canvas.order, canvas.delay, canvas.priority) = (order, delay, priority)
    canvas.group = Item(.group, "Inspector", NSRect(x: 10, y: 10, width: 480, height: 220), canvas)
    canvas.button = Item(.button, "Load Full Preview", NSRect(x: 40, y: 40, width: 160, height: 24), canvas)
    canvas.other = Item(.button, "Filename and archive metadata", NSRect(x: 40, y: 120, width: 240, height: 24), canvas)
    canvas.focused = canvas.button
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
guard environment["GITHUB_ACTIONS"] == "true", environment["RUNNER_ENVIRONMENT"] == "github-hosted", arguments.count >= 4 else {
    fputs("Pass the app, the archive and the output directory on a hosted runner\n", stderr)
    exit(2)
}
if arguments[1] == "--window" { showWindow(arguments[2], Double(arguments[3])!, Int(arguments[4])!) }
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

var notices: [(Date, String)] = []
var observer: AXObserver?
func observe(_ pid: pid_t, _ button: AXUIElement?) {
    if let observer { CFRunLoopRemoveSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(observer), .defaultMode) }
    observer = nil
    AXObserverCreateWithInfoCallback(pid, { _, node, name, info, _ in
        let now = Date()
        let facts = info as NSDictionary
        let kind = (name as String).replacingOccurrences(of: "AX", with: "")
        if let text = facts["AXAnnouncementKey"] as? String {
            notices.append((now, "\(kind) \"\(text)\" priority \(facts["AXPriorityKey"] ?? "none")"))
        } else {
            notices.append((now, "\(kind) \(role(node)) \(title(node))"))
        }
    }, &observer)
    guard let observer else { return }
    let app = AXUIElementCreateApplication(pid)
    for name in ["AXAnnouncementRequested", "AXFocusedUIElementChanged", "AXLayoutChanged", "AXValueChanged", "AXTitleChanged", "AXUIElementDestroyed"] {
        AXObserverAddNotification(observer, app, name as CFString, nil)
    }
    if let button { AXObserverAddNotification(observer, button, "AXUIElementDestroyed" as CFString, nil) }
    CFRunLoopAddSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(observer), .defaultMode)
}

var results: [[String: Any]] = []
func save(_ entry: [String: Any]) {
    results.append(entry)
    let report: [String: Any] = ["os": ProcessInfo.processInfo.operatingSystemVersionString, "cases": results]
    if let data = try? JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys]) {
        try? data.write(to: output.appendingPathComponent("preview-announcement.json"))
    }
    print("* \(entry["case"] ?? "") | cursor: \(entry["cursor"] ?? "") | focus: \(entry["focus_before"] ?? "") -> \(entry["focus_after"] ?? "")")
    (entry["timeline"] as? [String] ?? []).forEach { print("    \($0)") }
}
func focus(_ app: AXUIElement) -> String {
    guard let node = read(app, "AXFocusedUIElement"), CFGetTypeID(node) == AXUIElementGetTypeID() else { return "none" }
    let element = node as! AXUIElement
    return "\(role(element)) \(title(element))"
}
/// Presses the key and records 6 s.
func record(_ name: String, _ app: AXUIElement, _ code: CGKeyCode, _ flags: CGEventFlags) {
    var entry: [String: Any] = ["case": name, "cursor": cursor(), "focus_before": focus(app)]
    pause(5) // The hint of the button comes some seconds after its name.
    notices = []
    _ = phrases.take()
    let start = Date()
    send(code, flags)
    pause(6 - Date().timeIntervalSince(start))
    let all = notices.map { ($0.0, "posted  \($0.1)") } + phrases.take().map { ($0.0, "SPOKEN  \($0.1)") }
    entry["timeline"] = all.sorted { $0.0 < $1.0 }.map { String(format: "%5d ms  %@", Int($0.0.timeIntervalSince(start) * 1000), $0.1) }
    entry["focus_after"] = focus(app)
    save(entry)
}
func cursorTo(_ node: AXUIElement, _ name: String) {
    guard let point = center(node) else { return }
    for _ in 0..<3 where !cursor().contains(name) {
        CGWarpMouseCursorPosition(point)
        CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: point, mouseButton: .left)?.post(tap: .cghidEventTap)
        pause(0.5)
        send(96, vo.union(.maskShift), extra: .maskSecondaryFn)
        pause(1.5)
    }
}
var voiceOverRuns = false
func startVoiceOver() {
    if voiceOverRuns { return }
    _ = run("/System/Library/CoreServices/VoiceOver.app/Contents/MacOS/VoiceOverStarter", [], timeout: 15)
    voiceOverRuns = true
    pause(8)
    phrases.start()
}

// 1. ArcForge, with VO-Space on the button and with a plain Space.
for turn in 1...4 {
    let home = output.appendingPathComponent("settings-\(turn)", isDirectory: true)
    try? FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
    try? Data("{\"appearance\":\"light\"}".utf8).write(to: home.appendingPathComponent("settings.json"))
    let process = Process()
    process.executableURL = URL(fileURLWithPath: executable)
    process.arguments = [archive]
    process.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { _, new in new }
    guard (try? process.run()) != nil else { continue }
    defer { process.terminate(); process.waitUntilExit(); pause(1) }
    let app = AXUIElementCreateApplication(process.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 1)
    let deadline = Date().addingTimeInterval(40)
    while Date() < deadline && find(app, "AXRow", ["Large.txt"]) == nil { pause(0.3) }
    startVoiceOver()
    NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
    pause(2)
    guard let row = find(app, "AXRow", ["Large.txt"]) else { save(["case": "no row Large.txt"]); continue }
    AXUIElementSetAttributeValue(row, "AXFocused" as CFString, kCFBooleanTrue)
    pause(3)
    guard let button = find(app, "AXButton", ["Load Full Preview"]) else { save(["case": "no button Load Full Preview"]); continue }
    observe(process.processIdentifier, button)
    let plain = turn % 2 == 0
    if plain { AXUIElementSetAttributeValue(button, "AXFocused" as CFString, kCFBooleanTrue); pause(1.5) }
    cursorTo(button, "Load Full Preview")
    record("ArcForge, \(plain ? "Space" : "VO-Space"), \((turn + 1) / 2)", app, 49, plain ? [] : vo)
}

// 2. The drawn window with the same sequence.
for (order, delay, priority) in [("status-first", 0.15, 50), ("status-first", 0.15, 90), ("focus-first", 0.15, 50), ("focus-first", 0.15, 90),
                                 ("status-first", 0.0, 50), ("status-first", 0.0, 90), ("focus-first", 0.0, 50), ("focus-first", 0.0, 90),
                                 ("status-first", 0.6, 50), ("status-first", 0.6, 90), ("status-first", 2.0, 50), ("status-first", 2.0, 90)] {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: arguments[0])
    process.arguments = ["--window", order, "\(delay)", "\(priority)"]
    guard (try? process.run()) != nil else { continue }
    defer { process.terminate(); process.waitUntilExit(); pause(1) }
    pause(2)
    let app = AXUIElementCreateApplication(process.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 1)
    NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
    pause(2)
    guard let button = find(app, "AXButton", ["Load Full Preview"]) else { save(["case": "no button in the drawn window"]); continue }
    observe(process.processIdentifier, button)
    cursorTo(button, "Load Full Preview")
    record("drawn window, \(order), result after \(delay) s, priority \(priority)", app, 49, vo)
}
phrases.process.terminate()
_ = run("/usr/bin/osascript", ["-e", "tell application \"VoiceOver\" to quit"])
