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

let size = CGSize(width: 900, height: 660)
let application = Process()
var report: [String: Any] = [
    "product_commit": environment["ARCFORGE_PROBE_SOURCE"] ?? "unknown",
    "platform": ProcessInfo.processInfo.operatingSystemVersionString,
    "backing_scale": screen.backingScaleFactor,
    "appearance": appearance,
]
var failure: String?
do {
    let preferences = output.appendingPathComponent("settings", isDirectory: true)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
    let settings: [String: Any] = [
        "appearance": appearance,
        "window": ["width": size.width, "height": size.height],
        "pane_sizes": ["favorites": 220, "inspector": 300],
    ]
    try JSONSerialization.data(withJSONObject: settings).write(to: preferences.appendingPathComponent("settings.json"))
    application.executableURL = executable
    application.arguments = [fixture.path]
    application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": preferences.path]) { _, current in current }
    try application.run()
    let (frame, _, _) = try windowFrame(for: application, size: size, display: display)
    let ax = AXUIElementCreateApplication(application.processIdentifier)
    guard let main = attribute(ax, "AXMainWindow"), CFGetTypeID(main) == AXUIElementGetTypeID() else {
        throw ProbeError(description: "The workspace accessibility window disappeared")
    }
    let workspace = main as! AXUIElement
    _ = try waitForElement(workspace, named: "Guide.txt")
    press(125)
    _ = try waitForElement(workspace, named: "ArcForge.InspectorPreview")
    try capture(output.appendingPathComponent("00-selected-at-normal-zoom.png"), frame: frame)
    for _ in 0..<14 { press(24, flags: .maskCommand) }
    try capture(output.appendingPathComponent("01-compact-inspector.png"), frame: frame)

    let action = try waitForElement(workspace, named: "Open Preview Window")
    try require(attribute(action, "AXRole") as? String == "AXButton", "The preview action is not a button")
    try require(attribute(action, "AXIdentifier") as? String == "ArcForge.InspectorPreview",
                "The preview action is not the installed AppKit button")
    let location = try point(action)
    try require(frame.contains(location) && location.x > frame.minX + frame.width * 0.77 && location.y < frame.midY,
                "The AppKit action fell outside the compact Inspector")
    click(location)
    let title = "Guide.txt — Preview"
    let preview = try waitForElement(ax, named: title)
    try require(attribute(preview, "AXRole") as? String == "AXWindow", "Preview is not a separate window")
    _ = try waitForFrame(output.appendingPathComponent("02-detached-preview.png"), frame: display) {
        $0.contains { $0.normalized == "guidetxtpreview" }
    }
    press(53)
    let deadline = Date().addingTimeInterval(6)
    while (elements(ax, named: title) != nil ||
           attribute(ax, "AXFocusedWindow").map { CFEqual($0, workspace) } != true) && Date() < deadline {
        pause(0.15)
    }
    try require(elements(ax, named: title) == nil, "Escape did not close the detached Preview")
    try require(attribute(ax, "AXFocusedWindow").map { CFEqual($0, workspace) } == true,
                "Preview dismissal did not restore the archive window's focus")
    _ = try waitForElement(workspace, named: "Open Preview Window")
    try capture(output.appendingPathComponent("03-returned-to-inspector.png"), frame: frame)
    let finalFixture = try Data(contentsOf: fixture)
    try require(finalFixture == reference, "The source fixture changed")
    report["points"] = [frame.width, frame.height]
    report["control"] = [location.x - frame.minX, location.y - frame.minY]
    report["restored_workspace_focus"] = true
    report["passed"] = true
} catch {
    failure = String(describing: error)
    report["passed"] = false
    report["error"] = failure
    try? capture(output.appendingPathComponent("failure.png"), frame: display)
    if application.isRunning {
        let ax = AXUIElementCreateApplication(application.processIdentifier)
        var nodes = [ax]
        var cursor = 0
        var controls: [[String: String]] = []
        while cursor < min(nodes.count, 400) {
            let item = nodes[cursor]
            nodes += attribute(item, "AXChildren") as? [AXUIElement] ?? []
            let values = ["AXRole", "AXTitle", "AXDescription", "AXHelp", "AXIdentifier"]
            if let role = attribute(item, "AXRole") as? String, ["AXButton", "AXWindow", "AXMenuItem"].contains(role) {
                controls.append(Dictionary(uniqueKeysWithValues: values.compactMap { key in
                    (attribute(item, key) as? String).map { (key, $0) }
                }))
            }
            cursor += 1
        }
        report["controls"] = controls
    }
}
if application.isRunning {
    application.terminate()
    application.waitUntilExit()
}
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("replay.json"))
try require(failure == nil, failure ?? "")
