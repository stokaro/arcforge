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
    for key in ["AXTitle", "AXDescription", "AXValue", "AXHelp", "AXIdentifier"] {
        if let value = attribute(root, key) as? String,
           value == name || value == "\(name) (Space)" {
            return root
        }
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



let environment = ProcessInfo.processInfo.environment
try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "The display must be isolated")
try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
            "Native desktop permissions unavailable")
try require(CommandLine.arguments.count == 4, "Pass the executable, fixture and output directory")
let executable = URL(fileURLWithPath: CommandLine.arguments[1])
let fixture = URL(fileURLWithPath: CommandLine.arguments[2])
let output = URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true)
let log = output.appendingPathComponent("app.log")
FileManager.default.createFile(atPath: log.path, contents: nil)
let logger = try FileHandle(forWritingTo: log)
let appearance = environment["ARCFORGE_PROBE_APPEARANCE"] ?? "light"
let reference = try Data(contentsOf: fixture)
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
let size = CGSize(width: 1100, height: 730)
let application = Process()
var report: [String: Any] = [
    "product_commit": environment["ARCFORGE_PROBE_SOURCE"] ?? "unknown",
    "platform": ProcessInfo.processInfo.operatingSystemVersionString,
    "backing_scale": screen.backingScaleFactor,
    "appearance": appearance,
    "reduce_motion": NSWorkspace.shared.accessibilityDisplayShouldReduceMotion,
]
var failure: String?
func logged(_ line: String) -> Int {
    ((try? String(contentsOf: log, encoding: .utf8)) ?? "")
       .split(separator: "\n").filter { $0.contains(line) }.count
}
func wait(_ problem: String, condition: () -> Bool) throws {
    let deadline = Date().addingTimeInterval(10)
    while !condition() && Date() < deadline {
        pause(0.10)
    }
    try require(condition(), problem)
}
do {
    let preferences = output.appendingPathComponent("settings", isDirectory: true)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
    let settings: [String: Any] = [
        "appearance": appearance,
        "window": ["width": size.width, "height": size.height],
        "pane_sizes": ["favorites": 220, "inspector": 330],
    ]
    try JSONSerialization.data(withJSONObject: settings).write(to: preferences.appendingPathComponent("settings.json"))
    application.executableURL = executable
    application.arguments = [fixture.path]
    application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": preferences.path]) { _, current in current }
    application.standardError = logger
    try application.run()
    let (frame, _, _) = try windowFrame(for: application, size: size, display: display)
    let ax = AXUIElementCreateApplication(application.processIdentifier)
    guard let main = attribute(ax, "AXMainWindow"), CFGetTypeID(main) == AXUIElementGetTypeID() else {
        throw ProbeError(description: "The workspace accessibility window disappeared")
    }
    let workspace = main as! AXUIElement
    let row = try waitForElement(workspace, named: "Image.png")
    click(try point(row))
    try capture(output.appendingPathComponent("00-selected.png"), frame: frame)
    for (cycle, dismissKey) in [53, 49].enumerated() {
        let suffix = cycle == 0 ? "escape" : "space"
        let callbacks = logged("arcforge quick look: source frame")
        press(49)
        try wait("Space did not open the system Quick Look panel") {
            logged("arcforge quick look: system panel") == cycle + 1
        }
        try wait("Quick Look did not receive focus") {
            attribute(ax, "AXFocusedWindow").map { !CFEqual($0, workspace) } == true
        }
        let visible = try waitForFrame(output.appendingPathComponent("01-quick-look-\(suffix).png"), frame: display) {
            $0.contains { $0.normalized == "imagepng" }
        }
        report["visible_label_\(suffix)"] = visible.contains { $0.normalized == "imagepng" }
        let openCallbacks = logged("arcforge quick look: source frame")
        if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
            try require(openCallbacks > callbacks, "Quick Look did not ask for the visible row")
        }
        press(CGKeyCode(dismissKey))
        try wait("Dismissing Quick Look did not restore the archive window's focus") {
            attribute(ax, "AXFocusedWindow").map { CFEqual($0, workspace) } == true
        }
        if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
            try wait("Quick Look did not ask where to return the image") {
                logged("arcforge quick look: source frame") > openCallbacks
            }
        }
        try capture(output.appendingPathComponent("02-returned-\(suffix).png"), frame: frame)
    }
    let text = try waitForElement(workspace, named: "README.txt")
    click(try point(text))
    press(49)
    _ = try waitForElement(ax, named: "README.txt — Preview")
    try capture(output.appendingPathComponent("03-text-preview.png"), frame: display)
    press(53)
    let finalFixture = try Data(contentsOf: fixture)
    try require(finalFixture == reference, "The source fixture changed")
    report["points"] = [frame.width, frame.height]
    report["restored_workspace_focus"] = true
    report["passed"] = true
} catch {
    failure = String(describing: error)
    report["passed"] = false
    report["error"] = failure
    try? capture(output.appendingPathComponent("failure.png"), frame: display)
}
report["source_frames"] = logged("arcforge quick look: source frame")
report["transition_images"] = logged("arcforge quick look: transition image")
if application.isRunning {
    application.terminate()
    application.waitUntilExit()
}
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("replay.json"))
try require(failure == nil, failure ?? "")
