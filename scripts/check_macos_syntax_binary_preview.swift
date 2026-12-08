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
let appearance = environment["ARCFORGE_PROBE_APPEARANCE"] ?? "light"
try require(["light", "dark"].contains(appearance), "Unknown appearance")
let fixture = output.appendingPathComponent("Preview Samples.zip")
let initial = try Data(contentsOf: fixture)
let display = CGDisplayBounds(CGMainDisplayID())
let application = Process()
var stage = "launch"
var report: [String: Any] = [
    "status": "failed",
    "source_commit": environment["SOURCE"] ?? "unknown",
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "architecture": "arm64",
    "appearance": appearance,
    "input": "Quartz HID primary clicks",
    "display_points": [display.width, display.height],
    "backing_scale": NSScreen.main?.backingScaleFactor ?? 1,
]

func foreground() -> Bool {
    application.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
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


func colorCounts(_ file: URL, scale: Double) -> [String: Int] {
    guard let source = CGImageSourceCreateWithURL(file as CFURL, nil),
          let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
          let space = CGColorSpace(name: CGColorSpace.sRGB) else { return [:] }
    let region = CGRect(x: Double(image.width) - 426 * scale, y: 120 * scale,
                        width: 410 * scale, height: 245 * scale)
    guard let sample = image.cropping(to: region),
          let context = CGContext(data: nil, width: sample.width, height: sample.height,
                                  bitsPerComponent: 8, bytesPerRow: sample.width * 4,
                                  space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue),
          let pixels = context.data?.assumingMemoryBound(to: UInt8.self) else { return [:] }
    context.draw(sample, in: CGRect(x: 0, y: 0, width: sample.width, height: sample.height))
    let colors = appearance == "dark" ? ["keyword": [215, 166, 245], "string": [155, 218, 170]]
                                      : ["keyword": [114, 40, 164], "string": [23, 101, 59]]
    return colors.mapValues { color in
        stride(from: 0, to: sample.width * sample.height * 4, by: 4).count { offset in
            (0..<3).allSatisfy { abs(Int(pixels[offset + $0]) - color[$0]) <= 18 }
        }
    }
}

var failure: String?
do {
    let preferences = output.appendingPathComponent("settings", isDirectory: true)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
    let settings = """
    {"appearance":"\(appearance)","favorites_visible":true,"inspector_visible":true,
    "window":{"width":1280,"height":800},"pane_sizes":{"favorites":230,"inspector":440}}
    """
    try Data(settings.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    application.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
    application.arguments = [fixture.path]
    application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": preferences.path]) { _, new in new }
    try application.run()
    let app = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 0.7)
    let workspace = try awaitState("ArcForge did not expose a main window") { element(app, "AXMainWindow") }
    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    let frame = try awaitState("The archive did not fit the active display") {
        guard foreground(), (attribute(workspace, "AXTitle") as? String)?.contains(fixture.lastPathComponent) == true
        else { return nil as CGRect? }
        return bounds(workspace).flatMap { display.contains($0.integral) ? $0 : nil }
    }
    report["workspace_points"] = [frame.width, frame.height]

    func label(_ node: AXUIElement, _ attributeName: String) -> String {
        attribute(node, attributeName) as? String ?? ""
    }

    func row(_ name: String) throws -> AXUIElement {
        try awaitState("Missing visible archive row \(name)") {
            ["AXRow", "AXCell", "AXStaticText"].lazy.compactMap {
                find(workspace, role: $0, label: name)
            }.first
        }
    }

    stage = "syntax colors"
    try click(try row("Sample.go"), in: frame)
    let scale = NSScreen.main?.backingScaleFactor ?? 1
    let colors = try awaitState("Go did not render visibly distinct keyword and string colors") {
        guard let file = try? capture("01-syntax", frame: frame) else { return nil as [String: Int]? }
        let observed = colorCounts(file, scale: scale)
        report["inspector_syntax_color_pixels"] = observed
        return (observed["keyword"] ?? 0) >= 8 && (observed["string"] ?? 0) >= 8 ? observed : nil
    }
    report["inspector_syntax_color_pixels"] = colors

    stage = "unsupported file"
    try click(try row("Payload.bin"), in: frame)
    _ = try awaitState("The unsupported-file explanation was absent") {
        find(workspace, role: "AXStaticText", label: "Preview unavailable for this file.")
    }
    let action = try awaitState("The View in Hex link was absent") {
        ["AXLink", "AXButton", "AXStaticText"].lazy.compactMap {
            find(workspace, role: $0, label: "View in Hex")
        }.first
    }
    _ = try capture("02a-initial-unsupported-file", frame: frame)
    // The accessible description can precede the large icon worker's reply.
    let region = CGRect(x: frame.maxX - 346, y: frame.minY + 163, width: 250, height: 245)
    var priorArtwork: Data?
    var unchangedFrames = 0
    _ = try awaitState("The unsupported-file artwork did not settle") {
        guard let file = try? capture("02b-icon-observation", frame: region),
              let png = CGImageSourceCreateWithURL(file as CFURL, nil),
              let icon = CGImageSourceCreateImageAtIndex(png, 0, nil),
              let pixels = icon.dataProvider?.data as Data? else { return nil as Bool? }
        unchangedFrames = pixels == priorArtwork ? unchangedFrames + 1 : 0
        priorArtwork = pixels
        if unchangedFrames >= 5 { return true }
        pause(0.15)
        return nil
    }
    _ = try capture("02-unsupported-file", frame: frame)
    try click(action, in: frame)

    stage = "verified Hex bytes"
    _ = try awaitState("Hex did not display the binary fixture payload") {
        descendants(workspace).first { node in
            ["AXTitle", "AXDescription", "AXValue"].contains { key in
                label(node, key).localizedCaseInsensitiveContains("80 81 82 83")
            }
        }
    }
    _ = try capture("03-hex", frame: frame)
    let unchanged = try Data(contentsOf: fixture) == initial
    try require(unchanged, "The ZIP changed during the replay")
    report["unsupported_file_offered_hex"] = true
    report["hex_matched_binary_fixture"] = true
    report["archive_unchanged"] = unchanged
    report["status"] = "passed"
} catch {
    failure = String(describing: error)
    report["reason"] = failure
    _ = try? capture("failure", frame: display)
}
if application.isRunning { application.terminate(); application.waitUntilExit() }
report["stage"] = stage
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("replay.json"))
if let failure { fputs(failure + "\n", stderr); exit(1) }
