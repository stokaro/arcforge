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

func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}

func related(_ element: AXUIElement, _ name: String) -> AXUIElement? {
    guard let value = attribute(element, name), CFGetTypeID(value) == AXUIElementGetTypeID() else {
        return nil
    }
    return (value as! AXUIElement)
}

func bounds(_ element: AXUIElement) -> CGRect? {
    guard let position = attribute(element, "AXPosition"), let size = attribute(element, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID()
    else { return nil }
    var origin = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &origin),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions),
          dimensions.width > 0, dimensions.height > 0 else { return nil }
    return CGRect(origin: origin, size: dimensions)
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

func hasName(_ element: AXUIElement, _ name: String) -> Bool {
    ["AXTitle", "AXDescription", "AXValue"].contains { attribute(element, $0) as? String == name }
}

func pressCommand(_ app: AXUIElement, _ menuName: String, _ command: String) throws {
    let menu = try wait("The \(menuName) menu did not appear") {
        related(app, "AXMenuBar").flatMap { bar in
            descendants(bar).first {
                attribute($0, "AXRole") as? String == "AXMenuBarItem" && hasName($0, menuName)
            }
        }
    }
    try require(AXUIElementPerformAction(menu, kAXPressAction as CFString) == .success,
                "Could not open the \(menuName) menu")
    let item = try wait("The \(command) menu command did not appear") {
        descendants(menu).first {
            attribute($0, "AXRole") as? String == "AXMenuItem" && hasName($0, command)
        }
    }
    guard let itemBounds = bounds(item) else { throw Failure("Could not locate the \(command) menu command") }
    try click(itemBounds)
}

func wait<T>(_ description: String, _ check: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(14)
    repeat {
        if let value = check() { return value }
        RunLoop.main.run(until: Date().addingTimeInterval(0.10))
    } while Date() < deadline
    throw Failure(description)
}

func values(_ rect: CGRect) -> [Double] {
    [rect.minX, rect.minY, rect.width, rect.height]
}

let environment = ProcessInfo.processInfo.environment
try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
            "The replay requires an isolated hosted desktop")
try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(),
            "Native desktop permissions unavailable")
try require(CommandLine.arguments.count == 4, "Pass ArcForge, a fixture, and an output directory")

let output = URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true)
let input = URL(fileURLWithPath: CommandLine.arguments[2])
let display = CGDisplayBounds(CGMainDisplayID())
let app = Process()
let appearance = environment["ARCFORGE_REPLAY_APPEARANCE"] ?? "light"
var report: [String: Any] = [
    "status": "failed",
    "source_commit": environment["REPLAY_SOURCE"] ?? "unknown",
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "appearance": appearance,
    "display_points": values(display),
    "backing_scale": NSScreen.main?.backingScaleFactor ?? 1,
]
var failure: String?

func isForeground() -> Bool {
    app.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier
}

func key(_ code: CGKeyCode, _ flags: CGEventFlags = []) throws {
    try require(isForeground(), "ArcForge lost foreground focus before key input")
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else {
            throw Failure("Could not construct a Quartz keyboard event")
        }
        event.flags = flags
        event.post(tap: .cghidEventTap)
        RunLoop.main.run(until: Date().addingTimeInterval(0.06))
    }
}

func click(_ rect: CGRect) throws {
    try require(isForeground(), "ArcForge lost foreground focus before pointer input")
    let point = CGPoint(x: rect.midX, y: rect.midY)
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        guard let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point,
                                  mouseButton: .left) else {
            throw Failure("Could not construct a Quartz mouse event")
        }
        event.post(tap: .cghidEventTap)
        RunLoop.main.run(until: Date().addingTimeInterval(0.06))
    }
}

func capture(_ name: String, _ rect: CGRect) throws {
    let area = rect.integral
    try require(display.contains(area), "The actual window does not fit the active desktop")
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    let region = values(area).map { String(Int($0)) }.joined(separator: ",")
    command.arguments = ["-x", "-t", "png", "-R" + region, output.appendingPathComponent(name + ".png").path]
    try command.run()
    command.waitUntilExit()
    try require(command.terminationStatus == 0, "The native screenshot failed")
}

func paintedName(_ name: String, in area: CGRect) -> CGRect? {
    let region = area.integral
    do {
        try capture("row-observation", region)
        let frame = output.appendingPathComponent("row-observation.png")
        let request = VNRecognizeTextRequest()
        request.usesLanguageCorrection = false
        try VNImageRequestHandler(url: frame).perform([request])
        let hits = request.results ?? []
        guard let hit = hits.first(where: {
            $0.topCandidates(1).first?.string.filter { !$0.isWhitespace } == name
        }) else {
            report["last_ocr_candidates"] = hits.compactMap { $0.topCandidates(1).first?.string }
            return nil
        }
        let box = hit.boundingBox
        return CGRect(x: region.minX + box.minX * region.width,
                      y: region.minY + (1 - box.maxY) * region.height,
                      width: box.width * region.width, height: box.height * region.height)
    } catch {
        return nil
    }
}

do {
    let archiveBytes = try Data(contentsOf: input)
    let settings = output.appendingPathComponent("settings")
    try FileManager.default.createDirectory(at: settings, withIntermediateDirectories: false)
    let preferences: [String: Any] = [
        "window": ["width": 900, "height": 660],
        "pane_sizes": ["favorites": 185, "inspector": 300],
        "favorites_visible": true,
        "inspector_visible": true,
        "appearance": appearance,
    ]
    try JSONSerialization.data(withJSONObject: preferences).write(to: settings.appendingPathComponent("settings.json"))
    app.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
    app.arguments = [input.path]
    app.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": settings.path]) { _, new in new }
    let logPath = output.appendingPathComponent("application.log")
    _ = FileManager.default.createFile(atPath: logPath.path, contents: nil)
    let log = try FileHandle(forWritingTo: logPath)
    app.standardOutput = log
    app.standardError = log
    try app.run()
    defer {
        if app.isRunning { app.terminate() }
        try? log.close()
    }
    let ax = AXUIElementCreateApplication(app.processIdentifier)
    AXUIElementSetMessagingTimeout(ax, 0.6)
    let window = try wait("ArcForge did not expose a main window") { related(ax, "AXMainWindow") }
    _ = NSRunningApplication(processIdentifier: app.processIdentifier)?.activate()
    _ = try wait("ArcForge did not become foreground") { isForeground() ? true : nil }
    if let initial = bounds(window) {
        report["initial_workspace_points"] = values(initial)
    }
    var compact = CGSize(width: 900, height: 660)
    guard let axSize = AXValueCreate(.cgSize, &compact),
          AXUIElementSetAttributeValue(window, "AXSize" as CFString, axSize) == .success
    else { throw Failure("AppKit did not accept the compact window size") }
    let frame = try wait("The Mac window did not settle at a compact width") {
        guard let actual = bounds(window), (880...920).contains(actual.width) else { return nil as CGRect? }
        return actual
    }
    report["workspace_points"] = values(frame)
    let rows = CGRect(x: frame.minX + 180, y: frame.minY + 92,
                      width: frame.width - 472, height: 65)
    // Keep the parent observation independent of the child lane and avoid
    // grouping the nearby folder and file labels into one Vision result.
    let parentFile = CGRect(x: rows.minX, y: frame.minY + 117, width: 190, height: 28)
    _ = try wait("The fixture archive did not open") {
        (attribute(window, "AXTitle") as? String)?.contains(input.lastPathComponent) == true
            ? true : nil
    }
    try pressCommand(ax, "View", "as Columns")
    try capture("00-compact-workspace", frame)
    report["root_named_controls"] = descendants(window).prefix(120).compactMap { node in
        let names = ["AXTitle", "AXDescription", "AXValue"].compactMap { attribute(node, $0) as? String }
        guard !names.isEmpty else { return nil as [String: Any]? }
        let name = names.joined(separator: " | ")
        return ["name": name, "bounds": bounds(node).map(values) ?? []]
    }
    let folder = try wait("Columns did not show the root folder") { paintedName("Docs", in: rows) }
    let before = try wait("Columns did not show the root entry") { paintedName("Top.txt", in: parentFile) }
    try capture("01-root-column", frame)
    try click(folder)
    let child = try wait("The child column did not open") { paintedName("Column.txt", in: rows) }
    try capture("02-parent-and-child", frame)
    let after = try wait("The parent column row disappeared") { paintedName("Top.txt", in: parentFile) }
    report["parent_before"] = values(before)
    report["parent_after"] = values(after)
    report["child"] = values(child)
    try require(abs(before.minX - after.minX) <= 2, "Opening the child moved the parent column")
    try require(child.minX > after.minX, "The child was not drawn to the right of the parent")

    try click(child)
    try key(49)
    let preview = try wait("The selected file's Preview did not open") {
        guard let current = related(ax, "AXFocusedWindow"),
              attribute(current, "AXTitle") as? String == "Column.txt — Preview" else { return nil as CGRect? }
        return bounds(current)
    }
    try capture("03-detached-preview", preview)
    try key(53)
    _ = try wait("Escape did not restore the workspace") {
        guard let current = related(ax, "AXFocusedWindow"), CFEqual(current, window) else { return nil as Bool? }
        return true
    }
    try require(try Data(contentsOf: input) == archiveBytes, "The replay changed its source ZIP")
    report["focus_restored"] = true
    report["archive_unchanged"] = true
    report["status"] = "passed"
} catch {
    failure = String(describing: error)
    report["reason"] = failure
}
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("replay.json"))
if let failure {
    FileHandle.standardError.write(Data((failure + "\n").utf8))
    exit(EXIT_FAILURE)
}
