import AppKit
import ApplicationServices
import Foundation
import Vision

struct ProbeError: Error, CustomStringConvertible {
    let description: String
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ProbeError(description: message) }
}

func pause(_ seconds: TimeInterval) {
    RunLoop.current.run(until: Date().addingTimeInterval(seconds))
}

func capture(_ url: URL, frame: CGRect) throws {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    let region = [frame.minX, frame.minY, frame.width, frame.height].map { String(Int($0.rounded())) }
    process.arguments = ["-x", "-R", region.joined(separator: ","), url.path]
    try process.run()
    process.waitUntilExit()
    try require(process.terminationStatus == 0, "Capture failed for \(url.lastPathComponent)")
}

struct Label {
    let text: String
    let box: CGRect

    var normalized: String {
        text.lowercased().filter { $0.isLetter || $0.isNumber }
    }

}

func labels(in image: URL) throws -> [Label] {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    try VNImageRequestHandler(url: image).perform([request])
    return (request.results ?? []).compactMap { observation in
        observation.topCandidates(1).first.map { Label(text: $0.string, box: observation.boundingBox) }
    }
}

func waitForFrame(_ image: URL, frame: CGRect, condition: ([Label]) -> Bool) throws -> [Label] {
    var seen: [Label] = []
    let deadline = Date().addingTimeInterval(8)
    repeat {
        try capture(image, frame: frame)
        seen = try labels(in: image)
        if condition(seen) { return seen }
        pause(0.18)
    } while Date() < deadline
    throw ProbeError(description: "Visible workspace did not settle. Read: \(seen.map(\.text))")
}

func press(_ virtualKey: CGKeyCode, flags: CGEventFlags = []) {
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: virtualKey, keyDown: down)
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
        pause(0.05)
    }
    pause(0.24)
}

func focusArchive(in frame: CGRect, pid: pid_t) throws {
    let position = CGPoint(x: frame.midX, y: frame.minY + frame.height * 0.70)
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        guard let event = CGEvent(mouseEventSource: nil, mouseType: type,
                                  mouseCursorPosition: position, mouseButton: .left) else {
            throw ProbeError(description: "Could not create the workspace focus click")
        }
        event.post(tap: .cghidEventTap)
        pause(0.08)
    }
    try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == pid,
                "The ArcForge window lost keyboard focus before Select All")
}

func windowFrame(for application: Process, size: CGSize, display: CGRect) throws -> (CGRect, CGWindowID, Bool) {
    let app = AXUIElementCreateApplication(application.processIdentifier)
    var value: CFTypeRef?
    let deadline = Date().addingTimeInterval(12)
    repeat {
        _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
        if AXUIElementCopyAttributeValue(app, "AXMainWindow" as CFString, &value) == .success { break }
        pause(0.12)
    } while Date() < deadline
    guard let value, CFGetTypeID(value) == AXUIElementGetTypeID() else {
        throw ProbeError(description: "ArcForge's AppKit window did not appear")
    }
    let window = value as! AXUIElement
    var before: CFTypeRef?
    var initialSize = CGSize.zero
    if AXUIElementCopyAttributeValue(window, "AXSize" as CFString, &before) == .success,
       let before, CFGetTypeID(before) == AXValueGetTypeID() {
        AXValueGetValue(before as! AXValue, .cgSize, &initialSize)
    }
    let restoredSize = abs(initialSize.width - size.width) <= 2 && abs(initialSize.height - size.height) <= 2
    var dimensions = size
    var origin = CGPoint(x: display.midX - size.width / 2, y: display.midY - size.height / 2)
    if !restoredSize {
        try require(AXUIElementSetAttributeValue(window, "AXSize" as CFString, AXValueCreate(.cgSize, &dimensions)!) == .success,
                    "Could not set the AppKit window size")
    }
    try require(AXUIElementSetAttributeValue(window, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!) == .success,
                "Could not center the AppKit window")
    pause(1.0)
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                            kCGNullWindowID) as? [[String: Any]] ?? []
    guard let info = windows.first(where: {
        $0[kCGWindowOwnerPID as String] as? Int32 == application.processIdentifier &&
        $0[kCGWindowLayer as String] as? Int == 0
    }), let id = (info[kCGWindowNumber as String] as? NSNumber)?.uint32Value,
        let bounds = info[kCGWindowBounds as String] as? [String: NSNumber],
        let x = bounds["X"], let y = bounds["Y"], let width = bounds["Width"], let height = bounds["Height"] else {
        throw ProbeError(description: "Cannot resolve the visible ArcForge window bounds")
    }
    try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier &&
                abs(width.doubleValue - size.width) <= 2 && abs(height.doubleValue - size.height) <= 2,
                "The focused window did not take the requested size (\(width) × \(height))")
    return (CGRect(x: x.doubleValue, y: y.doubleValue, width: width.doubleValue, height: height.doubleValue), id, restoredSize)
}


func overviewLabels(_ labels: [Label]) -> [Label]? {
    let inspector = labels.filter { (0.70...0.98).contains($0.box.midX) && (0.14...0.92).contains($0.box.midY) }
    if let full = inspector.first(where: { $0.normalized == "archiveinfo" }) { return [full] }
    guard let archive = inspector.first(where: { $0.normalized == "archive" }),
          let info = inspector.first(where: { $0.normalized == "info" }),
          archive.box.minY >= info.box.midY,
          archive.box.midY - info.box.midY < 0.13 else { return nil }
    return [archive, info]
}

func overview(_ image: URL, frame: CGRect) throws -> [Label] {
    let recognized = try waitForFrame(image, frame: frame) { overviewLabels($0) != nil }
    return overviewLabels(recognized) ?? []
}

func record(_ label: Label) -> [String: Any] {
    ["label": label.text, "normalized_screen_bounds": [label.box.minX, label.box.minY, label.box.width, label.box.height]]
}

let environment = ProcessInfo.processInfo.environment
try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "The display must be isolated")
try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
            "Native desktop permissions unavailable")
try require(CommandLine.arguments.count == 4, "Pass the executable, ZIP fixture and output directory")
let executable = URL(fileURLWithPath: CommandLine.arguments[1])
let fixture = URL(fileURLWithPath: CommandLine.arguments[2])
let output = URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true)
NSApplication.shared.setActivationPolicy(.accessory)
guard let screen = NSScreen.main else { throw ProbeError(description: "No desktop for composed capture") }
let display = CGDisplayBounds(CGMainDisplayID())
let backdrop = NSWindow(contentRect: screen.frame, styleMask: .borderless, backing: .buffered, defer: false)
backdrop.level = NSWindow.Level(rawValue: NSWindow.Level.normal.rawValue - 1)
backdrop.backgroundColor = NSColor(srgbRed: 0.94, green: 0.945, blue: 0.95, alpha: 1)
backdrop.isOpaque = true
backdrop.hasShadow = false
backdrop.ignoresMouseEvents = true
backdrop.orderFrontRegardless()

var report: [String: Any] = [
    "product_commit": environment["ARCFORGE_PROBE_SOURCE"] ?? "unknown",
    "platform": ProcessInfo.processInfo.operatingSystemVersionString,
    "backing_scale": screen.backingScaleFactor,
    "zoom_in_commands": 14,
    "capture": "Composed desktop region including macOS window chrome",
]
let size = CGSize(width: 900, height: 660)
var failures: [String] = []
let appearance = environment["ARCFORGE_PROBE_APPEARANCE"] ?? "light"
do {
    let preferences = output.appendingPathComponent(appearance, isDirectory: true)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
    let settings: [String: Any] = [
        "appearance": appearance,
        "window": ["width": size.width, "height": size.height],
        "pane_sizes": ["favorites": 220, "inspector": 360],
    ]
    try JSONSerialization.data(withJSONObject: settings).write(to: preferences.appendingPathComponent("settings.json"))
    let application = Process()
    let before = try Data(contentsOf: fixture)
    application.executableURL = executable
    application.arguments = [fixture.path]
    application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": preferences.path]) { _, current in current }
    try application.run()
    defer {
        if application.isRunning { application.terminate() }
        application.waitUntilExit()
    }
    let (frame, _, _) = try windowFrame(for: application, size: size, display: display)
    CGWarpMouseCursorPosition(CGPoint(x: frame.midX, y: frame.maxY + 5))
    let normal = try overview(output.appendingPathComponent("01-overview.png"), frame: frame)
    for _ in 0..<14 { press(24, flags: .maskCommand) }
    let compact = try overview(output.appendingPathComponent("02-compact-overview.png"), frame: frame)
    let ratio = compact[0].box.height / normal[0].box.height
    try require(ratio >= 1.48, "The compact heading did not grow after fourteen Zoom In commands (\(ratio))")
    try focusArchive(in: frame, pid: application.processIdentifier)
    press(0, flags: .maskCommand)
    let selected = try waitForFrame(output.appendingPathComponent("03-compact-selected.png"), frame: frame) { labels in
        let inspector = labels.map(\.normalized)
        return overviewLabels(labels) == nil && inspector.contains(where: {
            $0.contains("crc32verified") || $0 == "32bytes"
        })
    }
    for _ in 0..<14 { press(27, flags: .maskCommand) }
    let restored = try waitForFrame(output.appendingPathComponent("04-selected.png"), frame: frame) { labels in
        let inspector = labels.filter { $0.box.minX > 0.60 && $0.box.midY > 0.63 }
        // Vision can report one line as several horizontally adjacent observations.
        let text = inspector.map(\.normalized).joined()
        return text.contains("arcforgecolumnsettingsreplay") && text.contains("crc32verified") &&
            overviewLabels(labels) == nil
    }
    let unchanged = try Data(contentsOf: fixture) == before
    try require(unchanged, "The archive fixture changed")
    report[appearance] = [
        "points": [frame.width, frame.height],
        "heading_height_ratio": ratio,
        "normal_overview": normal.map(record),
        "compact_overview": compact.map(record),
        "compact_selected": selected.filter { $0.box.midX > 0.67 }.map(record),
        "restored_selection": restored.filter { $0.box.minX > 0.60 }.map(record),
        "verified_preview": true,
        "archive_unchanged": unchanged,
    ]
} catch {
    failures.append("\(appearance): \(error)")
}
report["failures"] = failures
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("replay.json"))
try require(failures.isEmpty, failures.joined(separator: "\n"))
