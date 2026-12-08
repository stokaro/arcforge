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
try require(CommandLine.arguments.count == 4, "Pass ArcForge, a fixture ZIP, and an output directory")

let output = URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true)
let fixture = URL(fileURLWithPath: CommandLine.arguments[2])
let originalBytes = try Data(contentsOf: fixture)
let display = CGDisplayBounds(CGMainDisplayID())
let app = Process()
let preferences = output.appendingPathComponent("settings", isDirectory: true)
let appearance = environment["ARCFORGE_FILTER_APPEARANCE"] ?? "light"
var report: [String: Any] = [
    "status": "failed",
    "source_commit": environment["REPLAY_SOURCE"] ?? "unknown",
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "architecture": "arm64",
    "appearance": appearance,
    "display_points": [display.width, display.height],
    "backing_scale": NSScreen.main?.backingScaleFactor ?? 1,
]
var stage = "launch"

func foreground() -> Bool {
    app.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier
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

func capture(_ name: String, frame: CGRect) throws {
    try require(foreground(), "ArcForge lost foreground focus before capture")
    let area = frame.integral
    try require(display.contains(area), "The ArcForge window is not fully visible")
    let coordinates = [area.minX, area.minY, area.width, area.height].map { String(Int($0)) }
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    command.arguments = ["-x", "-t", "png", "-R" + coordinates.joined(separator: ","),
                         output.appendingPathComponent(name + ".png").path]
    try command.run()
    command.waitUntilExit()
    try require(command.terminationStatus == 0, "The composed AppKit capture failed")
}

func writeReport() throws {
    report["stage"] = stage
    let contents = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    try contents.write(to: output.appendingPathComponent("replay.json"))
}

do {
    try require(["light", "dark"].contains(appearance), "Pass the light or dark appearance")
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
    let settings = #"{"appearance":"\#(appearance)","window":{"width":1040,"height":680}}"#
    try Data(settings.utf8).write(to: preferences.appendingPathComponent("settings.json"))

    app.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
    app.arguments = [fixture.path]
    app.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": preferences.path]) { _, new in new }
    try app.run()
    defer {
        if app.isRunning { app.terminate() }
        app.waitUntilExit()
    }
    let accessibility = AXUIElementCreateApplication(app.processIdentifier)
    AXUIElementSetMessagingTimeout(accessibility, 0.7)
    _ = NSRunningApplication(processIdentifier: app.processIdentifier)?.activate()

    let window = try awaitState("The fixture window did not take focus") {
        guard foreground(), let window = element(accessibility, "AXFocusedWindow"),
              (attribute(window, "AXTitle") as? String)?.contains(fixture.lastPathComponent) == true
        else { return nil as AXUIElement? }
        return window
    }
    let frame = try awaitState("The fixture window did not fit the active display") {
        bounds(window).flatMap { display.contains($0.integral) ? $0 : nil }
    }
    report["window_points"] = [frame.width, frame.height]

    func visibleRows() -> [String] {
        let nodes = descendants(window)
        return ["Guide.txt", "Readme.txt"].filter { name in
            nodes.contains { node in
                guard let role = attribute(node, "AXRole") as? String,
                      ["AXRow", "AXCell", "AXStaticText"].contains(role)
                else { return false }
                return ["AXTitle", "AXDescription", "AXValue"].contains { attribute(node, $0) as? String == name }
            }
        }
    }

    func focusedEditor() -> AXUIElement? {
        guard let node = element(accessibility, "AXFocusedUIElement"),
              let role = attribute(node, "AXRole") as? String,
              ["AXTextField", "AXSearchField", "AXTextArea", "AXComboBox"].contains(role)
        else { return nil }
        return node
    }

    stage = "initial outline"
    let initial = try awaitState("The unfiltered workspace did not expose both fixture rows") {
        let rows = visibleRows()
        return rows == ["Guide.txt", "Readme.txt"] ? rows : nil
    }
    report["initial_rows"] = initial

    stage = "focus the AppKit archive search field"
    try key(3, .maskCommand)
    let field = try awaitState("Command-F did not focus a text editor") { focusedEditor() }
    report["search_editor_role"] = attribute(field, "AXRole") as? String
    report["search_editor_subrole"] = attribute(field, "AXSubrole") as? String

    stage = "type the archive query"
    let readmeKeys: [CGKeyCode] = [15, 14, 0, 2, 46, 14]
    for letter in readmeKeys { try key(letter) }
    let filtered = try awaitState("The readme query did not retain only Readme.txt") {
        guard let editor = focusedEditor(), (attribute(editor, "AXValue") as? String) == "readme",
              visibleRows() == ["Readme.txt"]
        else { return nil as [String]? }
        return ["Readme.txt"]
    }
    report["query"] = "readme"
    report["filtered_rows"] = filtered
    try capture("01-filtered-archive", frame: frame)

    stage = "clear the query"
    try key(0, .maskCommand)
    try key(51)
    let restored = try awaitState("Clearing the AppKit field did not restore both rows") {
        guard let editor = focusedEditor(), (attribute(editor, "AXValue") as? String) == "",
              visibleRows() == initial
        else { return nil as [String]? }
        return initial
    }
    report["restored_rows"] = restored
    try capture("02-filter-cleared", frame: frame)

    let unchanged = try Data(contentsOf: fixture) == originalBytes
    report["archive_unchanged"] = unchanged
    try require(unchanged, "The filter replay modified the source ZIP")
    stage = "complete"
    report["status"] = "passed"
    try writeReport()
} catch {
    report["error"] = String(describing: error)
    try writeReport()
    FileHandle.standardError.write(Data("\(stage): \(error)\n".utf8))
    exit(1)
}
