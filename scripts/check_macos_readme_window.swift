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
application.arguments = [output.appendingPathComponent("workspace-demo.zip").path]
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

func click(_ label: String, frame: CGRect, image: URL, region: String, disclosure: Bool = false) throws {
    try capture(image, region: region)
    let labels = try recognized(image)
    let candidates = labels.filter { (0.18...0.61).contains($0.boundingBox.midX) && $0.boundingBox.midY >= 0.6 }
    let textBox = try candidates.lazy.compactMap { observation -> CGRect? in
        guard let text = observation.topCandidates(1).first, text.string.hasSuffix(label),
              let range = text.string.range(of: label, options: .backwards) else { return nil }
        return try text.boundingBox(for: range)?.boundingBox
    }.first
    guard let labelBox = textBox else {
        throw CaptureFailure(description: "Cannot locate \(label) in the archive table: \(labels.compactMap { $0.topCandidates(1).first?.string })")
    }
    let labelX = disclosure ? labelBox.minX * frame.width - 32 : labelBox.midX * frame.width
    let point = CGPoint(x: frame.minX + labelX, y: frame.minY + (1 - labelBox.midY) * frame.height)
    for eventType in [CGEventType.leftMouseDown, .leftMouseUp] {
        let event = CGEvent(mouseEventSource: nil, mouseType: eventType, mouseCursorPosition: point, mouseButton: .left)
        event?.post(tap: .cghidEventTap)
    }
    pause(1)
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
    let check = output.appendingPathComponent("selection-check.png")
    try click("Documents", frame: frame, image: check, region: region, disclosure: true)
    try click("Guide.txt", frame: frame, image: check, region: region)
    CGWarpMouseCursorPosition(CGPoint(x: frame.midX, y: frame.maxY + 4))
    pause(0.5)
    let destination = output.appendingPathComponent("01-text-preview.png")
    try capture(destination, region: region)
    let previewText = try recognized(destination).filter { $0.boundingBox.midX > 0.70 }
        .compactMap { $0.topCandidates(1).first?.string }.joined()
    let normalized = previewText.lowercased().filter { $0.isLetter || $0.isNumber }
    try require(normalized.contains("guidetxt") && normalized.contains("crc32verified")
                    && normalized.contains("thesourcearchivestaysunchanged"),
                "Missing the text preview in the rendered inspector: \(previewText)")
    try FileManager.default.removeItem(at: check)
    let report: [String: Any] = [
        "platform": ProcessInfo.processInfo.operatingSystemVersionString, "appearance": "Light",
        "backing_scale": NSScreen.main?.backingScaleFactor ?? 1, "window_points": [width, height],
        "capture": "Composed display region, screencapture -x -R", "backdrop": "Neutral AppKit window below ArcForge", "archive": "workspace-demo.zip",
        "entry": "Documents/Guide.txt", "reduce_transparency": NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency,
    ]
    try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
        .write(to: output.appendingPathComponent("capture.json"))
}

try captureWorkspace()
