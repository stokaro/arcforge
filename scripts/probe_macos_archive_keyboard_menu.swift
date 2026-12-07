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
    for index in 0..<768 {
        guard index < nodes.count else { break }
        let children = attribute(nodes[index], "AXChildren") as? [AXUIElement] ?? []
        nodes += children.prefix(max(0, 768 - nodes.count))
    }
    return nodes
}

func awaitState<T>(_ description: String, _ state: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(12)
    while Date() < deadline {
        if let result = state() { return result }
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
    }
    throw Failure(description)
}

func pause(_ seconds: TimeInterval) {
    RunLoop.main.run(until: Date().addingTimeInterval(seconds))
}

func element(_ parent: AXUIElement, _ name: String) -> AXUIElement? {
    guard let value = attribute(parent, name), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
    return (value as! AXUIElement)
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

let environment = ProcessInfo.processInfo.environment
try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
            "Use the isolated hosted desktop")
try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(),
            "Native desktop permissions unavailable")
try require(CommandLine.arguments.count == 4, "Pass ArcForge, the output directory, and the window observer")

let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let fixture = output.appendingPathComponent("ArchiveKeyboard.zip")
let initial = try Data(contentsOf: fixture)
let display = CGDisplayBounds(CGMainDisplayID())
let application = Process()
var stage = "launch"
var workspaceFrame: CGRect?
var report: [String: Any] = [
    "status": "failed",
    "source_commit": environment["SOURCE"] ?? "unknown",
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "architecture": "arm64",
    "display_points": [display.width, display.height],
    "backing_scale": NSScreen.main?.backingScaleFactor ?? 1,
]
func foreground() -> Bool {
    application.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
}

func key(_ code: CGKeyCode, _ flags: CGEventFlags = []) throws {
    try require(foreground(), "ArcForge lost foreground focus before input")
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else {
            throw Failure("Could not construct a Quartz keyboard event")
        }
        event.flags = flags
        event.post(tap: .cghidEventTap)
        pause(0.06)
    }
}

func capture(_ name: String, frame: CGRect) throws -> URL {
    let area = frame.integral.intersection(display)
    try require(!area.isNull && area.width > 0 && area.height > 0, "Invalid desktop capture area")
    let rect = [area.minX, area.minY, area.width, area.height].map { String(Int($0)) }.joined(separator: ",")
    let file = output.appendingPathComponent(name + ".png")
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    command.arguments = ["-x", "-t", "png", "-R" + rect, file.path]
    try command.run()
    command.waitUntilExit()
    try require(command.terminationStatus == 0, "The composed AppKit capture failed")
    return file
}

func captureMenu(_ name: String, matching menuIds: Set<UInt32>) throws {
    let image = output.appendingPathComponent(name + ".png")
    let captured = try awaitState("The native menu was not visible for " + name) { () -> Data? in
        let command = Process()
        let pipe = Pipe()
        command.executableURL = URL(fileURLWithPath: CommandLine.arguments[3])
        command.arguments = [String(application.processIdentifier), image.path, "--menu"]
        command.standardOutput = pipe
        guard (try? command.run()) != nil else { return nil }
        let bytes = pipe.fileHandleForReading.readDataToEndOfFile()
        command.waitUntilExit()
        guard command.terminationStatus == 0, FileManager.default.fileExists(atPath: image.path),
              let result = try? JSONSerialization.jsonObject(with: bytes) as? [String: Any],
              result["status"] as? String == "captured",
              let windowId = result["window_id"] as? NSNumber,
              menuIds.contains(windowId.uint32Value) else { return nil }
        return bytes
    }
    try captured.write(to: output.appendingPathComponent(name + ".json"))
}

func menuWindowIds() -> Set<UInt32> {
    let windows = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
    ) as? [[String: Any]] ?? []
    return Set(windows.compactMap { window in
        guard let owner = window[kCGWindowOwnerPID as String] as? NSNumber,
              owner.int32Value == application.processIdentifier,
              let layer = window[kCGWindowLayer as String] as? NSNumber,
              layer.intValue >= 20,
              let number = window[kCGWindowNumber as String] as? NSNumber else { return nil }
        return number.uint32Value
    })
}

func keyboardMenu(_ name: String) throws {
    let baseline = menuWindowIds()
    try key(0x6d, .maskShift)
    let added = try awaitState("No new AppKit menu window appeared") {
        let ids = menuWindowIds().subtracting(baseline)
        return ids.isEmpty ? nil : ids
    }
    try captureMenu(name, matching: added)
    try key(53) // Escape dismisses the active menu.
    _ = try awaitState("Escape did not dismiss the AppKit menu") {
        foreground() && menuWindowIds().isDisjoint(with: added) ? true : nil
    }
}

defer {
    if application.isRunning { application.terminate() }
    let bytes = try? JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    try? bytes?.write(to: output.appendingPathComponent("replay.json"))
}

do {
    let settings = output.appendingPathComponent("settings", isDirectory: true)
    try FileManager.default.createDirectory(at: settings, withIntermediateDirectories: true)
    let preferences: [String: Any] = [
        "appearance": "light", "favorites_visible": false, "inspector_visible": true,
        "pane_sizes": ["favorites": 240, "inspector": 330],
    ]
    try JSONSerialization.data(withJSONObject: preferences).write(to: settings.appendingPathComponent("settings.json"))
    application.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
    application.arguments = [fixture.path]
    application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": settings.path]) { _, new in new }
    try application.run()
    let app = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 0.7)
    let window = try awaitState("ArcForge did not expose a main window") { element(app, "AXMainWindow") }
    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    let frame = try awaitState("Focused ArcForge archive window is unavailable") {
        guard foreground(), (attribute(window, "AXTitle") as? String)?.contains(fixture.lastPathComponent) == true
        else { return nil as CGRect? }
        return bounds(window).flatMap { display.contains($0.integral) ? $0 : nil }
    }
    report["workspace_points"] = [frame.width, frame.height]
    workspaceFrame = frame

    stage = "open the archive background menu"
    try keyboardMenu("01-background-menu")
    stage = "select the first file with Down Arrow"
    try key(125)
    stage = "open the selected file menu"
    try keyboardMenu("02-entry-menu")
    _ = try capture("03-workspace-after-escape", frame: frame)

    stage = "focus the Name column heading"
    let header = try awaitState("The Name column heading was not visible through AppKit accessibility") {
        descendants(window).first { node in
            guard let rect = bounds(node), frame.contains(rect), rect.midY < frame.minY + 190,
                  rect.midX < frame.midX else { return false }
            return ["AXTitle", "AXDescription", "AXValue"].contains { attribute(node, $0) as? String == "Name" }
        }
    }
    let focusResult = AXUIElementSetAttributeValue(header, kAXFocusedAttribute as CFString, kCFBooleanTrue)
    try require(focusResult == .success, "Could not focus the Name heading through AppKit accessibility")
    _ = try awaitState("The Name heading did not receive keyboard focus") {
        attribute(header, "AXFocused") as? Bool == true ? true : nil
    }
    stage = "open the Name column menu"
    try keyboardMenu("04-column-menu")
    _ = try awaitState("Escape did not restore focus to the Name heading") {
        attribute(header, "AXFocused") as? Bool == true ? true : nil
    }
    report["column_header_focus_restored"] = true
    _ = try capture("05-heading-after-escape", frame: frame)
    let after = try Data(contentsOf: fixture)
    try require(after == initial, "Opening the archive menus modified the archive")
    report["status"] = "passed"
    report["archive_unchanged"] = true
    report["both_menus_dismissed_with_escape"] = true
} catch {
    if let frame = workspaceFrame {
        _ = try? capture("00-failure", frame: frame)
    }
    report["stage"] = stage
    report["reason"] = String(describing: error)
    let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    try bytes.write(to: output.appendingPathComponent("replay.json"))
    if application.isRunning { application.terminate() }
    fputs(String(describing: error) + "\n", stderr)
    exit(1)
}
