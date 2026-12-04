import AppKit
import ApplicationServices
import Foundation
import Vision

struct CaptureFailure: Error, CustomStringConvertible {
    let description: String
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw CaptureFailure(description: message) }
}

let environment = ProcessInfo.processInfo.environment
try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "The display must be isolated")
try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
            "Native desktop permissions unavailable")
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let application = Process()
application.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
application.arguments = [output.appendingPathComponent("checksum-demo.zip").path]
application.environment = environment.merging([
    "ARCFORGE_PORTABLE_HOME": output.appendingPathComponent("settings").path
]) { _, scene in scene }
let nativeApp = NSApplication.shared
nativeApp.setActivationPolicy(.accessory)
guard let screen = NSScreen.main else {
    throw CaptureFailure(description: "No desktop for the composed capture")
}
// Give the AppKit material and rounded corners a neutral native desktop
// surface without changing the wallpaper or the archive window's pixels.
let backdrop = NSWindow(contentRect: screen.frame, styleMask: .borderless,
                        backing: .buffered, defer: false)
backdrop.level = NSWindow.Level(rawValue: NSWindow.Level.normal.rawValue - 1)
backdrop.backgroundColor = NSColor(srgbRed: 0.94, green: 0.945, blue: 0.95, alpha: 1)
backdrop.isOpaque = true
backdrop.hasShadow = false
backdrop.ignoresMouseEvents = true
backdrop.orderFrontRegardless()
try application.run()

func pause(_ seconds: TimeInterval) {
    RunLoop.current.run(until: Date().addingTimeInterval(seconds))
}

func capture(_ url: URL, region: String) throws {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    process.arguments = ["-x", "-R", region, url.path]
    try process.run()
    process.waitUntilExit()
    try require(process.terminationStatus == 0, "Display region capture failed")
}

func recognized(_ url: URL) throws -> [VNRecognizedTextObservation] {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    try VNImageRequestHandler(url: url).perform([request])
    return request.results ?? []
}

func click(_ point: CGPoint) {
    CGEvent(mouseEventSource: nil, mouseType: .mouseMoved,
            mouseCursorPosition: point, mouseButton: .left)?.post(tap: .cghidEventTap)
    pause(0.10)
    for type in [CGEventType.leftMouseDown, .leftMouseUp] {
        let event = CGEvent(mouseEventSource: nil, mouseType: type,
                            mouseCursorPosition: point, mouseButton: .left)
        event?.post(tap: .cghidEventTap)
        pause(0.12)
    }
}

func locate(_ label: String, frame: CGRect, region: String, xRange: ClosedRange<Double>) throws -> CGPoint? {
    let image = output.appendingPathComponent("selection-check.png")
    try capture(image, region: region)
    for observation in try recognized(image) where xRange.contains(observation.boundingBox.midX) {
        guard let text = observation.topCandidates(1).first,
              let range = text.string.range(of: label, options: [.caseInsensitive, .anchored]) else { continue }
        let box = (try? text.boundingBox(for: range)?.boundingBox) ?? observation.boundingBox
        return CGPoint(x: frame.minX + box.midX * frame.width, y: frame.minY + (1 - box.midY) * frame.height)
    }
    return nil
}

func awaitLabel(_ label: String, frame: CGRect, region: String, xRange: ClosedRange<Double>) throws -> CGPoint {
    let deadline = Date().addingTimeInterval(18)
    repeat {
        if let match = try locate(label, frame: frame, region: region, xRange: xRange) { return match }
        pause(0.2)
    } while Date() < deadline
    throw CaptureFailure(description: "Cannot locate " + label)
}

func captureWorkspace() throws {
    defer { if application.isRunning { application.terminate() } }
    let appAX = AXUIElementCreateApplication(application.processIdentifier)
    var value: CFTypeRef?
    for _ in 0..<90 {
        if AXUIElementCopyAttributeValue(appAX, "AXMainWindow" as CFString, &value) == .success { break }
        pause(0.1)
    }
    guard let value, CFGetTypeID(value) == AXUIElementGetTypeID() else {
        throw CaptureFailure(description: "ArcForge's AppKit window did not appear")
    }
    let window = value as! AXUIElement
    let display = CGDisplayBounds(CGMainDisplayID())
    var size = CGSize(width: min(1280, display.width - 48), height: min(800, display.height - 100))
    var origin = CGPoint(x: display.midX - size.width / 2, y: display.midY - size.height / 2)
    try require(AXUIElementSetAttributeValue(window, "AXSize" as CFString, AXValueCreate(.cgSize, &size)!) == .success,
                "Could not set the AppKit window size")
    try require(AXUIElementSetAttributeValue(window, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!) == .success,
                "Could not center the AppKit window")
    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    pause(2)
    try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier,
                "ArcForge is not the active application")
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    guard let info = windows.first(where: {
        $0[kCGWindowOwnerPID as String] as? Int32 == application.processIdentifier && $0[kCGWindowLayer as String] as? Int == 0
    }), let bounds = info[kCGWindowBounds as String] as? [String: NSNumber],
        let x = bounds["X"], let y = bounds["Y"], let width = bounds["Width"], let height = bounds["Height"] else {
        throw CaptureFailure(description: "Cannot resolve the visible ArcForge window bounds")
    }
    let frame = CGRect(x: x.doubleValue, y: y.doubleValue, width: width.doubleValue, height: height.doubleValue)
    let region = [x, y, width, height].map { String(Int($0.doubleValue.rounded())) }.joined(separator: ",")
    click(try awaitLabel("Checksum.txt", frame: frame, region: region, xRange: 0.20...0.55))
    pause(0.5)
    let inspector: ClosedRange<Double> = 0.68...0.995
    // AppKit labels the center inspector segment with an Info symbol.
    click(CGPoint(x: frame.maxX - 385 / 2, y: frame.minY + 75))
    let picker = try awaitLabel("CRC32", frame: frame, region: region, xRange: inspector)
    click(picker)
    let option = try awaitLabel("SHA-256", frame: frame, region: region, xRange: inspector)
    CGEvent(mouseEventSource: nil, mouseType: .mouseMoved,
            mouseCursorPosition: option, mouseButton: .left)?.post(tap: .cghidEventTap)
    pause(0.25)
    try capture(output.appendingPathComponent("00-checksum-menu.png"), region: region)
    // The AppKit popup is tracking the hovered item. Commit it through its
    // keyboard handler so the native nested loop receives a complete event.
    for isDown in [true, false] {
        CGEvent(keyboardEventSource: nil, virtualKey: 36, keyDown: isDown)?.post(tap: .cghidEventTap)
        pause(0.12)
    }
    let compute = try awaitLabel("Compute", frame: frame, region: region, xRange: inspector)
    click(compute)
    let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    let deadline = Date().addingTimeInterval(12)
    repeat {
        pause(0.35)
        click(CGPoint(x: frame.maxX - 23, y: compute.y))
        if NSPasteboard.general.string(forType: .string) == expected { break }
    } while Date() < deadline
    try require(NSPasteboard.general.string(forType: .string) == expected,
                "The SHA-256 clipboard value did not match the fixture")
    CGWarpMouseCursorPosition(CGPoint(x: frame.midX, y: frame.maxY + 4))
    pause(0.4)
    try capture(output.appendingPathComponent("01-inspector-sha256.png"), region: region)
    try FileManager.default.removeItem(at: output.appendingPathComponent("selection-check.png"))
    let report: [String: Any] = [
        "platform": ProcessInfo.processInfo.operatingSystemVersionString, "appearance": "Light",
        "backing_scale": screen.backingScaleFactor, "window_points": [width, height],
        "capture": "Composed display region, screencapture -x -R", "archive": "checksum-demo.zip",
        "entry": "Checksum.txt", "method": "AppKit window and Quartz input, matching system clipboard",
    ]
    try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
        .write(to: output.appendingPathComponent("capture.json"))
}

try captureWorkspace()
