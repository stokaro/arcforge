import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import ImageIO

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
let fixture = output.appendingPathComponent("Large Photos.zip")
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

func click(_ control: AXUIElement, in window: CGRect) throws {
    try require(foreground(), "ArcForge lost foreground focus before clicking")
    guard let rect = bounds(control), window.contains(rect) else {
        throw Failure("The control has no visible bounds in the archive window")
    }
    for kind in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        guard let event = CGEvent(mouseEventSource: nil, mouseType: kind,
                                  mouseCursorPosition: CGPoint(x: rect.midX, y: rect.midY),
                                  mouseButton: .left) else { throw Failure("Could not construct a Quartz click") }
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

func visiblePage(_ path: URL, in frame: CGRect, color: (Int, Int, Int)) -> CGPoint? {
    guard let source = CGImageSourceCreateWithURL(path as CFURL, nil),
          let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
          let colorSpace = CGColorSpace(name: CGColorSpace.sRGB),
          let context = CGContext(data: nil, width: image.width, height: image.height,
                                  bitsPerComponent: 8, bytesPerRow: image.width * 4, space: colorSpace,
                                  bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue),
          let pixels = context.data?.assumingMemoryBound(to: UInt8.self)
    else { return nil }
    context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
    var count = 0, sumX = 0, sumY = 0
    for y in stride(from: 0, to: image.height, by: 2) {
        for x in stride(from: 0, to: image.width, by: 2) {
            let index = y * context.bytesPerRow + x * 4
            if abs(Int(pixels[index]) - color.0) <= 8 && abs(Int(pixels[index + 1]) - color.1) <= 8
                && abs(Int(pixels[index + 2]) - color.2) <= 8 {
                count += 1
                sumX += x
                sumY += y
            }
        }
    }
    guard count > 180 else { return nil }
    let area = frame.integral.intersection(display)
    return CGPoint(x: area.minX + CGFloat(sumX) / CGFloat(count * image.width) * area.width,
                   y: area.minY + CGFloat(sumY) / CGFloat(count * image.height) * area.height)
}


defer {
    if application.isRunning { application.terminate() }
    let bytes = try? JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    try? bytes?.write(to: output.appendingPathComponent("replay.json"))
}

do {
    let settings = output.appendingPathComponent("settings", isDirectory: true)
    try FileManager.default.createDirectory(at: settings, withIntermediateDirectories: true)
    let preferences = #"{"appearance":"light","favorites_visible":true,"inspector_visible":true,"window":{"width":1040,"height":700},"pane_sizes":{"favorites":200,"inspector":330}}"#
    try Data(preferences.utf8).write(to: settings.appendingPathComponent("settings.json"))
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
    stage = "select the large JPEG"
    let row = try awaitState("A visible Baseline.jpg target is absent from the archive outline") {
        ["AXStaticText", "AXCell", "AXRow"].lazy.compactMap {
            find(window, role: $0, label: "Baseline.jpg")
        }.first { node in
            bounds(node).map { frame.contains($0) } ?? false
        }
    }
    try click(row, in: frame)
    stage = "render the large JPEG in Inspector"
    _ = try awaitState("The JPEG's gold endpoint is not visible in Inspector") {
        guard let file = try? capture("01-large-jpeg", frame: frame),
              let point = visiblePage(file, in: frame, color: (224, 199, 74)),
              point.x > frame.maxX - 330 else { return nil as CGPoint? }
        return point
    }
    try require(foreground(), "ArcForge lost focus in the composed frame")
    let after = try Data(contentsOf: fixture)
    try require(after == initial, "Opening the preview modified the archive")
    report["crc_status_exposed"] = find(window, role: "AXStaticText", label: "Previewed 848723 bytes · CRC32 verified") != nil
    report["status"] = "passed"
    report["archive_unchanged"] = true
    report["entry_bytes"] = 848723
    report["entry_dimensions"] = [8000, 6000]
} catch {
    report["stage"] = stage
    report["reason"] = String(describing: error)
    let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    try bytes.write(to: output.appendingPathComponent("replay.json"))
    if application.isRunning { application.terminate() }
    fputs(String(describing: error) + "\n", stderr)
    exit(1)
}
