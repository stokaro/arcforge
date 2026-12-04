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

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func descendants(_ root: AXUIElement) -> [AXUIElement] {
    var nodes = [root]
    var index = 0
    while index < min(nodes.count, 1000) {
        nodes += attribute(nodes[index], "AXChildren") as? [AXUIElement] ?? []
        index += 1
    }
    return nodes
}

func find(_ root: AXUIElement, role: String, label: String? = nil) -> AXUIElement? {
    descendants(root).first { node in
        guard attribute(node, "AXRole") as? String == role else { return false }
        guard let label else { return true }
        return ["AXTitle", "AXDescription", "AXValue"].contains {
            attribute(node, $0) as? String == label
        }
    }
}

func awaitState<T>(_ description: String, _ state: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(12)
    while Date() < deadline {
        if let result = state() { return result }
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
    }
    throw Failure(description)
}

func press(_ element: AXUIElement, _ label: String) throws {
    try require(AXUIElementPerformAction(element, kAXPressAction as CFString) == .success,
                "Could not press \(label)")
}

let environment = ProcessInfo.processInfo.environment
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let original = output.appendingPathComponent("Original.zip")
let second = output.appendingPathComponent("Second.zip")
let application = Process()
var report: [String: Any] = ["status": "failed", "source_commit": environment["REPLAY_SOURCE"] ?? ""]

func foreground() -> Bool {
    application.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
}

func key(_ code: CGKeyCode, _ flags: CGEventFlags = []) throws {
    try require(foreground(), "ArcForge lost the foreground before a keyboard event")
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else {
            throw Failure("Could not construct a Quartz keyboard event")
        }
        event.flags = flags
        event.post(tap: .cghidEventTap)
        Thread.sleep(forTimeInterval: 0.06)
    }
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

struct Row {
    let index: Int
    let frame: CGRect
}

func firstRow(_ window: AXUIElement) -> Row? {
    guard let area = bounds(window) else { return nil }
    return descendants(window).compactMap { node -> Row? in
        let role = attribute(node, "AXRole") as? String
        guard role == "AXCell" || role == "AXRow" || role == "AXStaticText",
              let label = ["AXTitle", "AXDescription", "AXValue"].compactMap({
                  attribute(node, $0) as? String
              }).first(where: { $0.hasPrefix("entry-") && $0.hasSuffix(".txt") }),
              let index = Int(label.dropFirst("entry-".count).dropLast(".txt".count)),
              let frame = bounds(node), frame.height > 0, area.contains(frame.origin),
              frame.midY >= area.minY + 100, frame.midY < area.maxY - 30
        else { return nil }
        return Row(index: index, frame: frame)
    }.min { $0.index != $1.index ? $0.index < $1.index : $0.frame.minY < $1.frame.minY }
}

func scroll(over row: Row) throws {
    let point = CGPoint(x: row.frame.midX, y: row.frame.midY)
    guard let move = CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: point, mouseButton: .left) else {
        throw Failure("Could not move the pointer over the archive outline")
    }
    move.post(tap: .cghidEventTap)
    for _ in 0..<18 {
        try require(foreground(), "ArcForge lost the foreground during scrolling")
        guard let wheel = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1,
                                  wheel1: -60, wheel2: 0, wheel3: 0) else {
            throw Failure("Could not construct a Quartz wheel event")
        }
        wheel.location = point
        wheel.post(tap: .cghidEventTap)
        Thread.sleep(forTimeInterval: 0.05)
    }
}

func capture(_ name: String, window: AXUIElement) throws {
    try require(foreground(), "ArcForge lost the foreground before capture")
    guard let frame = bounds(window)?.integral,
          CGDisplayBounds(CGMainDisplayID()).contains(frame) else {
        throw Failure("The AppKit window does not fit the active display")
    }
    let rect = [frame.minX, frame.minY, frame.width, frame.height].map { String(Int($0)) }.joined(separator: ",")
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    command.arguments = ["-x", "-t", "png", "-R" + rect, output.appendingPathComponent(name + ".png").path]
    try command.run()
    command.waitUntilExit()
    try require(command.terminationStatus == 0, "The composed AppKit capture failed")
}

var failure: String?
do {
    try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
                "Use the isolated hosted desktop")
    try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(),
                "The hosted runner must allow Accessibility, Quartz input, and capture")
    let originalBytes = try Data(contentsOf: original)
    let secondBytes = try Data(contentsOf: second)
    application.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
    application.arguments = [original.path]
    application.environment = environment.merging([
        "ARCFORGE_PORTABLE_HOME": output.appendingPathComponent("settings").path,
    ]) { _, new in new }
    try application.run()
    let app = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 0.7)
    let window = try awaitState("ArcForge did not expose a main window") {
        attribute(app, "AXMainWindow").map { $0 as! AXUIElement }
    }
    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    _ = try awaitState("ArcForge did not become foreground") { foreground() ? true : nil }
    let display = CGDisplayBounds(CGMainDisplayID())
    var targetSize = CGSize(width: min(880, display.width - 36), height: min(540, display.height - 70))
    var origin = CGPoint(x: display.minX + 18, y: display.minY + 38)
    guard let point = AXValueCreate(.cgPoint, &origin), let size = AXValueCreate(.cgSize, &targetSize) else {
        throw Failure("Invalid window geometry")
    }
    try require(AXUIElementSetAttributeValue(window, "AXSize" as CFString, size) == .success &&
                AXUIElementSetAttributeValue(window, "AXPosition" as CFString, point) == .success,
                "Could not size and position ArcForge within the active display")
    let frame = try awaitState("The resized AppKit window did not fit the active display") {
        bounds(window).flatMap { display.contains($0.integral) ? $0 : nil }
    }
    report["display_dimensions"] = [Int(display.width), Int(display.height)]
    report["window_dimensions"] = [Int(frame.width), Int(frame.height)]

    func panel() -> AXUIElement? {
        let sheet = (attribute(window, "AXSheets") as? [AXUIElement])?.first ?? find(window, role: "AXSheet")
        return sheet.flatMap { find($0, role: "AXButton", label: "Open") == nil ? nil : $0 }
    }
    func openPanel() throws {
        try key(31, .maskCommand)
        _ = try awaitState("Command-O did not display the owned NSOpenPanel", panel)
    }
    func settledRow(_ message: String, matches: (Row) -> Bool) throws -> Row {
        var previous: Row?
        var same = 0
        return try awaitState(message) {
            guard let row = firstRow(window), matches(row) else { same = 0; previous = nil; return nil }
            same = previous?.index == row.index && previous?.frame.minY == row.frame.minY ? same + 1 : 0
            previous = row
            return same >= 3 ? row : nil
        }
    }

    let first = try settledRow("The first entry did not appear") { $0.index == 0 }
    try scroll(over: first)
    let before = try settledRow("The Outline did not scroll through its first screen") { $0.index > 10 }
    report["row_before_cancel"] = before.index
    try capture("01-scrolled-original", window: window)
    try openPanel()
    try capture("02-open-panel", window: window)
    try key(53)
    _ = try awaitState("Escape did not dismiss the owned panel") { panel() == nil && foreground() ? true : nil }
    let after = try settledRow("Cancel moved the Outline") { $0.index == before.index && $0.frame.minY == before.frame.minY }
    report["row_after_cancel"] = after.index
    report["row_y_after_cancel"] = after.frame.minY
    report["row_y_before_cancel"] = before.frame.minY
    try capture("03-cancel-keeps-position", window: window)

    try openPanel()
    try key(5, [.maskCommand, .maskShift])
    Thread.sleep(forTimeInterval: 0.4)
    NSPasteboard.general.clearContents()
    try require(NSPasteboard.general.setString(second.path, forType: .string), "Could not copy the synthetic fixture path")
    defer { NSPasteboard.general.clearContents() }
    try key(9, .maskCommand)
    Thread.sleep(forTimeInterval: 0.7)
    try key(36)
    Thread.sleep(forTimeInterval: 0.6)
    try key(36)
    _ = try awaitState("The replacement did not open") {
        panel() == nil && foreground() && (attribute(window, "AXTitle") as? String)?.contains("Second.zip") == true
            ? true : nil
    }
    let replacement = try settledRow("The replacement Outline did not start at row zero") {
        $0.index == 0 && $0.frame.minY == first.frame.minY
    }
    report["row_after_open"] = replacement.index
    report["row_y_after_open"] = replacement.frame.minY
    report["initial_row_y"] = first.frame.minY
    try capture("04-replacement-starts-at-first-entry", window: window)
    let unchanged = try Data(contentsOf: original) == originalBytes && Data(contentsOf: second) == secondBytes
    try require(unchanged, "The replay changed a synthetic input archive")
    report["fixtures_unchanged"] = true
    report["status"] = "passed"
} catch {
    failure = String(describing: error)
    report["reason"] = failure
}
if application.isRunning { application.terminate(); application.waitUntilExit() }
let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
try bytes.write(to: output.appendingPathComponent("replay.json"))
if let failure { fputs(failure + "\n", stderr); exit(1) }
