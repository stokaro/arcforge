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
    try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier &&
                abs(width.doubleValue - size.width) <= 2 && abs(height.doubleValue - size.height) <= 2,
                "The focused window did not take the requested size (\(width) × \(height))")
    return (CGRect(x: x.doubleValue, y: y.doubleValue, width: width.doubleValue, height: height.doubleValue), id, restoredSize)
}



func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else { return nil }
    return value
}

func elements(_ root: AXUIElement, named name: String) -> AXUIElement? {
    for key in ["AXTitle", "AXDescription", "AXValue"] {
        if attribute(root, key) as? String == name { return root }
    }
    for child in attribute(root, "AXChildren") as? [AXUIElement] ?? [] {
        if let match = elements(child, named: name) { return match }
    }
    return nil
}

func point(_ element: AXUIElement) throws -> CGPoint {
    guard let origin = attribute(element, "AXPosition"), CFGetTypeID(origin) == AXValueGetTypeID(),
        let size = attribute(element, "AXSize"), CFGetTypeID(size) == AXValueGetTypeID() else {
        throw ProbeError(description: "The accessibility element has no screen bounds")
    }
    var position = CGPoint.zero
    var bounds = CGSize.zero
    AXValueGetValue(origin as! AXValue, .cgPoint, &position)
    AXValueGetValue(size as! AXValue, .cgSize, &bounds)
    try require(bounds.width > 0 && bounds.height > 0, "The button has no visible hit area")
    return CGPoint(x: position.x + bounds.width / 2, y: position.y + bounds.height / 2)
}

func click(_ location: CGPoint) {
    for kind: CGEventType in [.mouseMoved, .leftMouseDown, .leftMouseUp] {
        CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: location, mouseButton: .left)?
            .post(tap: .cghidEventTap)
        pause(0.10)
    }
}

func waitForElement(_ root: AXUIElement, named name: String) throws -> AXUIElement {
    let deadline = Date().addingTimeInterval(10)
    repeat {
        if let match = elements(root, named: name) { return match }
        pause(0.16)
    } while Date() < deadline
    throw ProbeError(description: "Accessibility never exposed \(name)")
}


func drag(from: CGPoint, to: CGPoint, passing waypoint: CGPoint? = nil) {
    print("Drag from \(from) to \(to), waypoint \(String(describing: waypoint))")
    CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: from, mouseButton: .left)?.post(tap: .cghidEventTap)
    pause(0.10)
    CGEvent(mouseEventSource: nil, mouseType: .leftMouseDown, mouseCursorPosition: from, mouseButton: .left)?.post(tap: .cghidEventTap)
    pause(0.18)
    var origin = from
    for target in [waypoint, to].compactMap({ $0 }) {
        for step in 1...28 {
            let fraction = CGFloat(step) / 28
            let point = CGPoint(x: origin.x + (target.x - origin.x) * fraction, y: origin.y + (target.y - origin.y) * fraction)
            CGEvent(mouseEventSource: nil, mouseType: .leftMouseDragged, mouseCursorPosition: point, mouseButton: .left)?.post(tap: .cghidEventTap)
            pause(0.022)
        }
        origin = target
        pause(0.25)
    }
    pause(0.20)
    CGEvent(mouseEventSource: nil, mouseType: .leftMouseUp, mouseCursorPosition: to, mouseButton: .left)?.post(tap: .cghidEventTap)
    pause(0.28)
}

func shownFrame(_ process: Process) throws -> CGRect {
    let deadline = Date().addingTimeInterval(10)
    repeat {
        let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
        if let info = windows.first(where: { $0[kCGWindowOwnerPID as String] as? Int32 == process.processIdentifier }),
           let bounds = info[kCGWindowBounds as String] as? [String: NSNumber],
           let x = bounds["X"], let y = bounds["Y"], let width = bounds["Width"], let height = bounds["Height"] {
            return CGRect(x: x.doubleValue, y: y.doubleValue, width: width.doubleValue, height: height.doubleValue)
        }
        pause(0.15)
    } while Date() < deadline
    throw ProbeError(description: "Native drag source window did not appear")
}

let env = ProcessInfo.processInfo.environment
try require(env["RUNNER_ENVIRONMENT"] == "github-hosted", "The display must be isolated")
try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(), "Missing desktop automation permissions")
try require(CommandLine.arguments.count == 6, "Pass ArcForge, original, incoming, native drag source, and output")
let args = CommandLine.arguments
let original = URL(fileURLWithPath: args[2])
let incoming = URL(fileURLWithPath: args[3])
let originalBytes = try Data(contentsOf: original)
let incomingBytes = try Data(contentsOf: incoming)
let output = URL(fileURLWithPath: args[5], isDirectory: true)
let preferences = output.appendingPathComponent("settings", isDirectory: true)
try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
let size = CGSize(width: 940, height: 670)
let settings: [String: Any] = ["appearance": "light", "window": ["width": size.width, "height": size.height]]
try JSONSerialization.data(withJSONObject: settings).write(to: preferences.appendingPathComponent("settings.json"))
NSApplication.shared.setActivationPolicy(.accessory)
let display = CGDisplayBounds(CGMainDisplayID())
func startArchive() throws -> Process {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: args[1])
    process.arguments = [original.path]
    process.environment = env.merging(["ARCFORGE_PORTABLE_HOME": preferences.path]) { _, value in value }
    try process.run()
    return process
}
var app = try startArchive()
let source = Process()
var report: [String: Any] = [
    "product_commit": env["ARCFORGE_PROBE_SOURCE"] ?? "unknown",
    "platform": ProcessInfo.processInfo.operatingSystemVersionString,
    "architecture": "ARM64",
    "scale": NSScreen.main?.backingScaleFactor ?? 1,
]
var failure: String?
do {
    var (frame, _, _) = try windowFrame(for: app, size: size, display: display)
    var ax = AXUIElementCreateApplication(app.processIdentifier)
    _ = try waitForElement(ax, named: "Guide.txt")
    source.executableURL = URL(fileURLWithPath: args[4])
    source.arguments = [incoming.path]
    try source.run()
    let sourceFrame = try shownFrame(source)
    let start = CGPoint(x: sourceFrame.midX, y: sourceFrame.midY + 10)
    let choice = { (name: String, target: CGPoint, waypoint: CGPoint?) throws in
        drag(from: start, to: target, passing: waypoint)
        _ = try waitForFrame(output.appendingPathComponent(name), frame: frame) { labels in
            let seen = labels.map(\.normalized).joined()
            return seen.contains("incomingzip") && seen.contains("openarchive") && seen.contains("addtoarchive") && seen.contains("cancel")
        }
    }

    if let region = env["ARCFORGE_DROP_REGION"] {
        let x = region == "files" ? frame.minX + 90 : frame.midX
        try choice("01-choice.png", CGPoint(x: x, y: frame.midY), nil)
        let open = try waitForElement(ax, named: "Open Archive")
        click(try point(open))
        _ = try waitForFrame(output.appendingPathComponent("02-opened-incoming.png"), frame: frame) { labels in
            let text = labels.map(\.normalized).joined()
            return text.contains("incomingzip") && text.contains("replacement") && !text.contains("addtoarchive")
        }
        try require(try Data(contentsOf: original) == originalBytes && Data(contentsOf: incoming) == incomingBytes, "A ZIP changed on disk")
        report["status"] = "passed"
        report["region"] = region
        report["actions"] = ["click-opens-incoming"]
    } else {
    try choice("01-drop-over-inspector.png", CGPoint(x: frame.maxX - 100, y: frame.midY), nil)
    press(53)
    _ = try waitForElement(ax, named: "Guide.txt")
    try choice("02-drop-over-contents.png", CGPoint(x: frame.midX, y: frame.midY), nil)
    let add = try waitForElement(ax, named: "Add to Archive")
    try require(AXUIElementPerformAction(add, kAXPressAction as CFString) == .success, "Could not choose Add to Archive")
    _ = try waitForFrame(output.appendingPathComponent("03-add-review.png"), frame: frame) { labels in
        labels.map(\.normalized).joined().contains("stagechanges")
    }
    let cancelReview = try waitForElement(ax, named: "Cancel")
    click(try point(cancelReview))
    _ = try waitForFrame(output.appendingPathComponent("03b-review-canceled.png"), frame: frame) { labels in
        let text = labels.map(\.normalized).joined()
        return text.contains("guidetxt") && !text.contains("stagechanges")
    }

    app.terminate()
    app.waitUntilExit()
    app = try startArchive()
    (frame, _, _) = try windowFrame(for: app, size: size, display: display)
    ax = AXUIElementCreateApplication(app.processIdentifier)
    _ = try waitForElement(ax, named: "Guide.txt")
    try choice("04-drop-over-files.png", CGPoint(x: frame.minX + 90, y: frame.midY), CGPoint(x: frame.midX, y: frame.midY))
    press(36)
    _ = try waitForElement(ax, named: "Replacement.txt")
    try capture(output.appendingPathComponent("05-opened-incoming.png"), frame: frame)
    try require(try Data(contentsOf: original) == originalBytes && Data(contentsOf: incoming) == incomingBytes, "A ZIP changed on disk")
    report["status"] = "passed"
    report["actions"] = ["escape-keeps-original", "add-opens-review", "return-opens-incoming"]
    }
} catch {
    report["status"] = "failed"
    report["reason"] = String(describing: error)
    failure = String(describing: error)
}
if source.isRunning { source.terminate(); source.waitUntilExit() }
if app.isRunning { app.terminate(); app.waitUntilExit() }
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("replay.json"))
if let failure { fputs(failure + "\n", stderr); exit(1) }
