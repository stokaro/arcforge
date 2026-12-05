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
let fixture = output.appendingPathComponent("Preview Limits.zip")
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

func capturePage(_ name: String, frame: CGRect, color: (Int, Int, Int)) throws -> CGPoint {
    try awaitState("The composed window did not show the marker for " + name) {
        guard let path = try? capture(name, frame: frame) else { return nil }
        return visiblePage(path, in: frame, color: color)
    }
}

func scroll(_ point: CGPoint) throws {
    try require(foreground(), "ArcForge lost foreground focus before scrolling")
    guard let move = CGEvent(mouseEventSource: nil, mouseType: .mouseMoved,
                             mouseCursorPosition: point, mouseButton: .left) else {
        throw Failure("Could not move the pointer over the PDF preview")
    }
    move.post(tap: .cghidEventTap)
    pause(0.2)
    for _ in 0..<18 {
        guard let wheel = CGEvent(scrollWheelEvent2Source: nil, units: .pixel,
                                  wheelCount: 1, wheel1: -110, wheel2: 0, wheel3: 0) else {
            throw Failure("Could not create the Quartz scroll event")
        }
        wheel.location = point
        wheel.post(tap: .cghidEventTap)
        pause(0.045)
    }
}

let firstColor = (29, 61, 126)
let fourthColor = (112, 32, 118)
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

    func text(_ window: AXUIElement, _ label: String) -> AXUIElement? {
        find(window, role: "AXStaticText", label: label)
    }

    let frame = try awaitState("The archive did not fit the active display") {
        guard foreground(), (attribute(workspace, "AXTitle") as? String)?.contains(fixture.lastPathComponent) == true
        else { return nil as CGRect? }
        return bounds(workspace).flatMap { display.contains($0.integral) ? $0 : nil }
    }
    report["workspace_points"] = [frame.width, frame.height]

    func detached(_ label: String) throws -> AXUIElement {
        let control = try awaitState("The native Open Preview Window button was not available") {
            descendants(workspace).first {
                attribute($0, "AXIdentifier") as? String == "ArcForge.InspectorPreview"
            }
        }
        try click(control, in: frame)
        return try awaitState("The detached Preview did not receive focus for " + label) {
            guard let child = element(app, "AXFocusedWindow"), !CFEqual(child, workspace),
                  (attribute(child, "AXTitle") as? String) == "\(label) — Preview" else { return nil }
            return child
        }
    }

    func closeDetached(_ label: String) throws {
        try key(53)
        _ = try awaitState("Escape did not restore the archive window") {
            guard let focused = element(app, "AXFocusedWindow"), CFEqual(focused, workspace) else { return nil as Bool? }
            let windows = attribute(app, "AXWindows") as? [AXUIElement] ?? []
            return windows.contains { attribute($0, "AXTitle") as? String == "\(label) — Preview" } ? nil : true
        }
    }

    stage = "automatic size boundary"
    _ = try awaitState("The archive did not publish its preview rows") {
        ["AXRow", "AXCell", "AXStaticText"].lazy.compactMap {
            find(workspace, role: $0, label: "At 25 MiB.txt")
        }.first
    }
    try key(125)
    _ = try awaitState("The 25 MiB text did not finish its automatic preview") {
        text(workspace, "26214400 bytes · CRC32 verified")
    }
    _ = try capture("01-automatic-preview", frame: frame)

    stage = "opt-in size boundary"
    try key(125)
    let load = try awaitState("Load Full Preview did not appear") {
        find(workspace, role: "AXButton", label: "Load Full Preview")
    }
    try require(text(workspace, "26214401 bytes · CRC32 verified") == nil, "The large file loaded without opt-in")
    _ = try capture("02-load-full-preview", frame: frame)
    try click(load, in: frame)
    _ = try awaitState("The explicit load did not verify every byte") {
        text(workspace, "26214401 bytes · CRC32 verified")
    }
    _ = try capture("03-verified-full-preview", frame: frame)
    _ = try detached("Over 25 MiB.txt")
    try key(0, .maskCommand)
    try key(8, .maskCommand)
    let expected = try Data(contentsOf: output.appendingPathComponent("expected-over-limit.txt"))
    _ = try awaitState("The detached Preview clipboard did not match the ZIP entry") {
        guard let value = NSPasteboard.general.string(forType: .string), Data(value.utf8) == expected
        else { return nil as Bool? }
        return true
    }
    report["copied_bytes"] = expected.count
    try closeDetached("Over 25 MiB.txt")

    stage = "PDF Inspector"
    let pdfRow = try awaitState("The PDF archive row was not exposed") {
        ["AXRow", "AXCell", "AXStaticText"].lazy.compactMap {
            find(workspace, role: $0, label: "Preview pages.pdf")
        }.first
    }
    try click(pdfRow, in: frame)
    let inline = try capturePage("04-inspector-pdf-first", frame: frame, color: firstColor)
    try scroll(inline)
    _ = try capturePage("05-inspector-pdf-fourth", frame: frame, color: fourthColor)
    report["inspector_pdf_fourth"] = true

    stage = "detached PDF"
    let preview = try detached("Preview pages.pdf")
    let childFrame = try awaitState("Detached Preview frame unavailable") { bounds(preview) }
    report["detached_points"] = [childFrame.width, childFrame.height]
    let separate = try capturePage("06-detached-pdf-first", frame: childFrame, color: firstColor)
    try scroll(separate)
    _ = try capturePage("07-detached-pdf-fourth", frame: childFrame, color: fourthColor)
    report["detached_pdf_fourth"] = true
    try closeDetached("Preview pages.pdf")

    stage = "over the explicit size limit"
    let tooLargeRow = try awaitState("The over-limit archive row was not exposed") {
        ["AXRow", "AXCell", "AXStaticText"].lazy.compactMap {
            find(workspace, role: $0, label: "Too large.bin")
        }.first
    }
    try click(tooLargeRow, in: frame)
    _ = try awaitState("The over-limit entry did not explain why it could not render") {
        text(workspace, "This file is too large to preview.")
    }
    try require(find(workspace, role: "AXButton", label: "Load Full Preview") == nil,
                "The over-limit entry still exposed an opt-in button")
    _ = try capture("08-preview-unavailable", frame: frame)

    stage = "source validation"
    let unchanged = try Data(contentsOf: fixture) == initial
    try require(unchanged, "The ZIP changed during the replay")
    report["archive_unchanged"] = unchanged
    report["status"] = "passed"
} catch {
    failure = String(describing: error)
    report["reason"] = failure
    _ = try? capture("failure", frame: display)
}
if application.isRunning { application.terminate(); application.waitUntilExit() }
NSPasteboard.general.clearContents()
report["stage"] = stage
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("replay.json"))
if let failure { fputs(failure + "\n", stderr); exit(1) }
