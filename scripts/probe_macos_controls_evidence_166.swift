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

func elementBounds(_ element: AXUIElement) throws -> CGRect {
    guard let origin = attribute(element, "AXPosition"), CFGetTypeID(origin) == AXValueGetTypeID(),
        let size = attribute(element, "AXSize"), CFGetTypeID(size) == AXValueGetTypeID() else {
        throw ProbeError(description: "The accessibility element has no screen bounds")
    }
    var position = CGPoint.zero
    var bounds = CGSize.zero
    AXValueGetValue(origin as! AXValue, .cgPoint, &position)
    AXValueGetValue(size as! AXValue, .cgSize, &bounds)
    try require(bounds.width > 0 && bounds.height > 0, "The button has no visible hit area")
    return CGRect(origin: position, size: bounds)
}

func point(_ element: AXUIElement) throws -> CGPoint {
    let rect = try elementBounds(element)
    return CGPoint(x: rect.midX, y: rect.midY)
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
try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
            "The display must be isolated")
try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
            "Native desktop permissions unavailable")
try require(CommandLine.arguments.count == 4, "Pass the executable, fixture and output directory")
let executable = URL(fileURLWithPath: CommandLine.arguments[1])
let fixture = URL(fileURLWithPath: CommandLine.arguments[2])
let output = URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true)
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

var report: [String: Any] = [
    "product_commit": environment["ARCFORGE_PROBE_SOURCE"] ?? "unknown",
    "platform": ProcessInfo.processInfo.operatingSystemVersionString,
    "backing_scale": screen.backingScaleFactor,
]
var failure: String?

do {
    let preferences = output.appendingPathComponent("settings", isDirectory: true)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
    let settings: [String: Any] = [
        "appearance": "light",
        "favorites_visible": true,
        "inspector_visible": true,
        "window": ["width": size.width, "height": size.height],
        "pane_sizes": ["favorites": 220, "inspector": 300],
    ]
    try JSONSerialization.data(withJSONObject: settings).write(to: preferences.appendingPathComponent("settings.json"))
    let application = Process()
    application.executableURL = executable
    application.arguments = [fixture.path]
    application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": preferences.path]) { _, current in current }
    try application.run()
    defer {
        if application.isRunning { application.terminate() }
        application.waitUntilExit()
    }
    _ = try windowFrame(for: application, size: size, display: display)
    let ax = AXUIElementCreateApplication(application.processIdentifier)
    _ = try waitForElement(ax, named: "Guide.txt")
    guard let bar = attribute(ax, "AXMenuBar"), CFGetTypeID(bar) == AXUIElementGetTypeID() else {
        throw ProbeError(description: "AppKit did not expose its menu bar")
    }
    func verifyForeground() throws {
        try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier,
                    "ArcForge no longer owns the foreground")
    }
    try verifyForeground()
    let view = try waitForElement(bar as! AXUIElement, named: "View")
    click(try point(view))
    let appearance = try waitForElement(view, named: "Appearance")
    try verifyForeground()
    let target = try point(appearance)
    CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: target, mouseButton: .left)?
        .post(tap: .cghidEventTap)
    pause(0.7)
    for title in ["System", "Light", "Dark"] {
        let item = try waitForElement(appearance, named: title)
        try require(display.contains(try point(item)), "The Appearance submenu is not visible")
    }
    let light = try waitForElement(appearance, named: "Light")
    try require((attribute(light, "AXMenuItemMarkChar") as? String)?.isEmpty == false,
                "The saved Light setting is not marked")
    try capture(output.appendingPathComponent("01-appearance-submenu.png"),
                frame: CGRect(x: display.minX, y: display.minY, width: display.width, height: min(660, display.height)))
    report["appearance_choices"] = ["System", "Light", "Dark"]
    report["appearance_light_marked"] = true
    try verifyForeground()
    press(53)
    press(53)
    press(43, flags: .maskCommand)
    let settingsWindow = try waitForElement(ax, named: "ArcForge Settings")
    try require(attribute(settingsWindow, "AXRole") as? String == "AXWindow", "Settings is not a native window")
    let entry = try waitForElement(settingsWindow, named: "Command Availability…")
    try verifyForeground()
    click(try point(entry))
    func attachedSheet() -> AXUIElement? {
        let children = attribute(settingsWindow, "AXChildren") as? [AXUIElement] ?? []
        let sheets = attribute(settingsWindow, "AXSheets") as? [AXUIElement] ?? []
        return (children + sheets).first(where: { attribute($0, "AXRole") as? String == "AXSheet" })
    }
    let deadline = Date().addingTimeInterval(6)
    while attachedSheet() == nil && Date() < deadline { pause(0.1) }
    guard let sheet = attachedSheet() else {
        throw ProbeError(description: "The settings window did not own a native Command Availability sheet")
    }
    let done = try waitForElement(sheet, named: "Done")
    _ = try waitForElement(sheet, named: "Command Availability")
    let window = try elementBounds(settingsWindow)
    let sheetBounds = try elementBounds(sheet)
    let region = window.union(sheetBounds).insetBy(dx: -16, dy: -16).intersection(display)
    try capture(output.appendingPathComponent("02-command-availability-sheet.png"), frame: region)
    report["catalog_owned_sheet"] = true
    try verifyForeground()
    click(try point(done))
    let closeDeadline = Date().addingTimeInterval(4)
    while attachedSheet() != nil && Date() < closeDeadline { pause(0.1) }
    try require(attachedSheet() == nil, "The catalog remained open after Done")
    report["catalog_sheet_closed"] = true
    try require(try Data(contentsOf: fixture) == reference, "Fixture changed")
    report["archive_unchanged"] = true
    report["status"] = "passed"
} catch {
    report["status"] = "failed"
    report["reason"] = String(describing: error)
    failure = String(describing: error)
}
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("replay.json"))
if let failure { fputs(failure + "\n", stderr); exit(1) }
