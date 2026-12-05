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
    try require(abs(width.doubleValue - size.width) <= 2 && abs(height.doubleValue - size.height) <= 2,
                "The window did not take the requested size (\(width) × \(height))")
    let focusDeadline = Date().addingTimeInterval(8)
    while NSWorkspace.shared.frontmostApplication?.processIdentifier != application.processIdentifier
        && Date() < focusDeadline {
        _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
        pause(0.20)
    }
    try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier,
                "The sized ArcForge window did not become the foreground application")
    return (CGRect(x: x.doubleValue, y: y.doubleValue, width: width.doubleValue, height: height.doubleValue), id, restoredSize)
}


func click(_ label: Label, in frame: CGRect) {
    let point = CGPoint(x: frame.minX + label.box.midX * frame.width,
                        y: frame.minY + (1 - label.box.midY) * frame.height)
    for kind in [CGEventType.leftMouseDown, .leftMouseUp] {
        CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: point,
                mouseButton: .left)?.post(tap: .cghidEventTap)
        pause(0.08)
    }
}

func type(_ text: String) {
    let units = Array(text.utf16)
    for isDown in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: isDown)
        event?.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
        event?.post(tap: .cghidEventTap)
    }
}

func label(_ text: String, in labels: [Label]) -> Label? {
    labels.first { $0.normalized == text }
}

let environment = ProcessInfo.processInfo.environment
try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "The display must be isolated")
try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
            "Native desktop permissions unavailable")
try require(CommandLine.arguments.count == 5, "Pass binary, archive, disk input and output")
let executable = URL(fileURLWithPath: CommandLine.arguments[1])
let fixture = URL(fileURLWithPath: CommandLine.arguments[2])
let diskInput = CommandLine.arguments[3]
let output = URL(fileURLWithPath: CommandLine.arguments[4], isDirectory: true)
let before = try Data(contentsOf: fixture)
NSApplication.shared.setActivationPolicy(.accessory)
let display = CGDisplayBounds(CGMainDisplayID())
let size = CGSize(width: 940, height: 660)
let preferences = output.appendingPathComponent("settings", isDirectory: true)
try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
let settings: [String: Any] = [
    "appearance": "light",
    "window": ["width": size.width, "height": size.height],
    "pane_sizes": ["favorites": 184, "inspector": 300],
]
try JSONSerialization.data(withJSONObject: settings).write(to: preferences.appendingPathComponent("settings.json"))

let application = Process()
application.executableURL = executable
application.arguments = [fixture.path]
application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": preferences.path]) { _, new in new }
try application.run()
defer {
    if application.isRunning { application.terminate() }
    application.waitUntilExit()
}
let (frame, _, _) = try windowFrame(for: application, size: size, display: display)
let original = try waitForFrame(output.appendingPathComponent("01-original.png"), frame: frame) {
    $0.contains { $0.normalized == "scope" && $0.box.minX < 0.6 }
}
let scope = original.first { $0.normalized == "scope" && $0.box.minX < 0.6 }!
click(scope, in: frame)
press(2, flags: .maskCommand)
_ = try waitForFrame(output.appendingPathComponent("02-picker.png"), frame: frame) {
    label("cancel", in: $0) != nil
}
press(5, flags: [.maskCommand, .maskShift])
type(diskInput)
press(36)
press(36)
let review = try waitForFrame(output.appendingPathComponent("03-review.png"), frame: frame) {
    label("stagechanges", in: $0) != nil
}
click(label("stagechanges", in: review)!, in: frame)
let staged = try waitForFrame(output.appendingPathComponent("04-staged.png"), frame: frame) {
    $0.contains { $0.normalized.contains("aftersave") && $0.box.midX > 0.67 }
}
try require(try Data(contentsOf: fixture) == before, "Staging modified the source ZIP")
let report: [String: Any] = [
    "product_commit": environment["ARCFORGE_PROBE_SOURCE"] ?? "unknown",
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "scale": NSScreen.main?.backingScaleFactor ?? 1,
    "window_points": [frame.width, frame.height],
    "unchanged_source": true,
    "capture": "Composed desktop region including macOS window chrome",
    "staged_labels": staged.map(\.text),
]
let json = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
try json.write(to: output.appendingPathComponent("evidence.json"))
