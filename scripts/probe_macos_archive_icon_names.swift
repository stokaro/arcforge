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
try require(CommandLine.arguments.count == 3, "Pass ArcForge and an output directory")

let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let fixture = output.appendingPathComponent("Icon Names.zip")
let initial = try Data(contentsOf: fixture)
let display = CGDisplayBounds(CGMainDisplayID())
let application = Process()
var stage = "launch"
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

func click(_ control: AXUIElement, in window: CGRect, clicks: Int) throws {
    try require(foreground(), "ArcForge lost foreground focus before clicking")
    guard let rect = bounds(control), window.contains(rect) else {
        throw Failure("The control has no visible bounds in the archive window")
    }
    let point = CGPoint(x: rect.midX, y: rect.midY)
    CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: point,
            mouseButton: .left)?.post(tap: .cghidEventTap)
    pause(0.10)
    for click in 1...clicks {
        for kind in [CGEventType.leftMouseDown, .leftMouseUp] {
            guard let event = CGEvent(mouseEventSource: nil, mouseType: kind,
                                      mouseCursorPosition: point, mouseButton: .left)
            else { throw Failure("Could not construct a Quartz click") }
            event.setIntegerValueField(.mouseEventClickState, value: Int64(click))
            event.post(tap: .cghidEventTap)
            pause(0.06)
        }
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

var failure: String?
do {
    let preferences = output.appendingPathComponent("settings", isDirectory: true)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
    let settings = #"{"appearance":"light","favorites_visible":true,"inspector_visible":true,"window":{"width":900,"height":660},"pane_sizes":{"favorites":185,"inspector":300}}"#
    try Data(settings.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    application.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
    application.arguments = [fixture.path]
    application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": preferences.path]) { _, new in new }
    try application.run()
    let app = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 0.7)
    let workspace = try awaitState("ArcForge did not expose a main window") { element(app, "AXMainWindow") }
    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    let frame = try awaitState("The archive window was not visible") {
        guard foreground(), (attribute(workspace, "AXTitle") as? String)?.contains(fixture.lastPathComponent) == true
        else { return nil as CGRect? }
        return bounds(workspace).flatMap { display.contains($0.integral) ? $0 : nil }
    }
    report["workspace_points"] = [frame.width, frame.height]

    stage = "open the folder by its name in Icons"
    try key(21, .maskCommand)
    let folder = try awaitState("Icons did not expose its rendered folder name") {
        guard find(workspace, role: "AXStaticText", label: "Icons") != nil else { return nil as AXUIElement? }
        return find(workspace, role: "AXStaticText", label: "Travel")
    }
    report["folder_label_bounds"] = bounds(folder).map { [$0.minX, $0.minY, $0.width, $0.height] }
    try click(folder, in: frame, clicks: 2)

    stage = "select the file by its name in Icons"
    let file = try awaitState("The folder's file name did not appear after the double click") {
        find(workspace, role: "AXStaticText", label: "City.txt")
    }
    report["file_label_bounds"] = bounds(file).map { [$0.minX, $0.minY, $0.width, $0.height] }
    try click(file, in: frame, clicks: 1)
    _ = try awaitState("The selected file's verified preview did not appear") {
        find(workspace, role: "AXStaticText", label: "19 bytes · CRC32 verified")
    }
    _ = try capture("01-icon-name-selected", frame: frame)
    try key(49)
    let child = try awaitState("The selected file's detached Preview did not receive focus") {
        guard let child = element(app, "AXFocusedWindow"), !CFEqual(child, workspace),
              (attribute(child, "AXTitle") as? String) == "City.txt — Preview" else { return nil as AXUIElement? }
        return child
    }
    if let frame = bounds(child) { _ = try capture("02-detached-preview", frame: frame) }
    try key(53)
    _ = try awaitState("Escape did not restore focus to the archive") {
        element(app, "AXFocusedWindow").map { CFEqual($0, workspace) ? true : nil } ?? nil
    }
    try require(Data(contentsOf: fixture) == initial, "The archive changed during the replay")
    report["archive_unchanged"] = true
    report["status"] = "passed"
} catch {
    failure = "\(stage): \(error)"
    report["reason"] = failure
    if application.isRunning,
       let window = element(AXUIElementCreateApplication(application.processIdentifier), "AXMainWindow") {
        report["accessible_roles"] = descendants(window).prefix(120).map {
            ["role": attribute($0, "AXRole") as? String ?? "", "title": attribute($0, "AXTitle") as? String ?? "",
             "value": attribute($0, "AXValue") as? String ?? ""]
        }
        if let frame = bounds(window) { _ = try? capture("failure", frame: frame) }
    }
}
if application.isRunning { application.terminate(); application.waitUntilExit() }
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("replay.json"))
if let failure { fputs(failure + "\n", stderr); exit(1) }
