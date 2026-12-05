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


let startupNames = ["dropanarchiveheretoopen", "openarchive", "newarchive"]

func matchingLabels(_ labels: [Label]) -> [Label]? {
    let matches = startupNames.compactMap { name in
        labels.first { $0.normalized == name && (0.25...0.7).contains($0.box.midX) }
    }
    guard matches.count == startupNames.count,
          matches.allSatisfy({ (0.06...0.91).contains($0.box.midY) }),
          matches[0].box.minY > matches[1].box.maxY,
          matches[1].box.minY > matches[2].box.maxY else { return nil }
    return matches
}

func startupLabels(_ image: URL, frame: CGRect) throws -> [Label] {
    let text = try waitForFrame(image, frame: frame) { matchingLabels($0) != nil }
    guard let controls = matchingLabels(text) else {
        throw ProbeError(description: "Startup controls are outside the visible workspace")
    }
    return controls
}

func record(_ label: Label) -> [String: Any] {
    ["label": label.text, "normalized_screen_bounds": [label.box.minX, label.box.minY, label.box.width, label.box.height]]
}

func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var result: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, name as CFString, &result) == .success ? result : nil
}

func descendants(of element: AXUIElement, depth: Int) -> [AXUIElement] {
    guard depth > 0 else { return [] }
    let children = attribute(element, "AXChildren") as? [AXUIElement] ?? []
    return children + children.flatMap { descendants(of: $0, depth: depth - 1) }
}

func nativeButtons(in application: Process, within frame: CGRect) throws -> [[String: Any]] {
    let app = AXUIElementCreateApplication(application.processIdentifier)
    guard let value = attribute(app, "AXMainWindow"), CFGetTypeID(value) == AXUIElementGetTypeID() else {
        throw ProbeError(description: "The AppKit window is missing from accessibility")
    }
    let controls = descendants(of: value as! AXUIElement, depth: 8)
    return try ["ArcForge.StartupOpenArchive", "ArcForge.StartupNewArchive"].map { identifier in
        guard let button = controls.first(where: { attribute($0, "AXIdentifier") as? String == identifier }),
              attribute(button, "AXRole") as? String == "AXButton",
              attribute(button, "AXEnabled") as? Bool == true,
              let position = attribute(button, "AXPosition"), CFGetTypeID(position) == AXValueGetTypeID(),
              let size = attribute(button, "AXSize"), CFGetTypeID(size) == AXValueGetTypeID() else {
            throw ProbeError(description: "Cannot find the enabled AppKit startup button \(identifier)")
        }
        var origin = CGPoint.zero
        var dimensions = CGSize.zero
        try require(AXValueGetValue(position as! AXValue, .cgPoint, &origin) &&
                    AXValueGetValue(size as! AXValue, .cgSize, &dimensions), "Cannot read startup button geometry")
        let bounds = CGRect(origin: origin, size: dimensions)
        try require(!bounds.isEmpty && frame.contains(bounds), "\(identifier) extends outside the window")
        return ["identifier": identifier, "enabled": true,
                "window_relative_points": [bounds.minX - frame.minX, bounds.minY - frame.minY, bounds.width, bounds.height]]
    }
}

let environment = ProcessInfo.processInfo.environment
try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "The display must be isolated")
try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
            "Native desktop permissions unavailable")
try require(CommandLine.arguments.count == 3, "Pass the executable and output directory")
let executable = URL(fileURLWithPath: CommandLine.arguments[1])
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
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
    application.executableURL = executable
    application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": preferences.path]) { _, current in current }
    try application.run()
    defer {
        if application.isRunning { application.terminate() }
        application.waitUntilExit()
    }
    let (frame, _, _) = try windowFrame(for: application, size: size, display: display)
    CGWarpMouseCursorPosition(CGPoint(x: frame.midX, y: frame.maxY + 5))
    let defaultImage = output.appendingPathComponent("\(appearance)-default.png")
    let normal = try startupLabels(defaultImage, frame: frame)
    let normalAccessibility = try nativeButtons(in: application, within: frame)
    for _ in 0..<14 { press(24, flags: .maskCommand) }
    let compactImage = output.appendingPathComponent("\(appearance)-compact.png")
    let compact = try startupLabels(compactImage, frame: frame)
    let compactAccessibility = try nativeButtons(in: application, within: frame)
    let ratio = compact[0].box.height / normal[0].box.height
    try require(ratio >= 1.65, "The drop hint did not grow after fourteen Zoom In commands (\(ratio))")
    report[appearance] = [
        "points": [frame.width, frame.height],
        "hint_height_ratio": ratio,
        "before": normal.map(record),
        "after": compact.map(record),
        "native_buttons_before": normalAccessibility,
        "native_buttons_after": compactAccessibility,
    ]
} catch {
    failures.append("\(appearance): \(error)")
}
report["failures"] = failures
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("replay.json"))
try require(failures.isEmpty, failures.joined(separator: "\n"))
