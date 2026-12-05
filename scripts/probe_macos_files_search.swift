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

let environment = ProcessInfo.processInfo.environment
try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "The display must be isolated")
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
    let (frame, _, _) = try windowFrame(for: application, size: size, display: display)
    let ax = AXUIElementCreateApplication(application.processIdentifier)
    _ = try waitForElement(ax, named: "Guide.txt")
    let cycle: CGEventFlags = [.maskCommand, .maskAlternate]
    press(124, flags: cycle) // Right: archive to Inspector
    let inspectorFrame = output.appendingPathComponent("01-inspector.png")
    try capture(inspectorFrame, frame: frame)
    if let focus = attribute(ax, "AXFocusedUIElement"), CFGetTypeID(focus) == AXUIElementGetTypeID() {
        let focusedElement = focus as! AXUIElement
        let names = ["AXTitle", "AXDescription", "AXLabel"].compactMap { attribute(focusedElement, $0) as? String }
        report["inspector_focus"] = names
    }
    press(125) // Down inside Inspector must leave the archive untouched.
    let afterArrow = try waitForFrame(inspectorFrame, frame: frame) {
        $0.contains { $0.normalized == "archiveinfo" }
    }
    try require(afterArrow.contains { $0.normalized == "archiveinfo" },
                "The archive information should be visible before selection")
    press(124, flags: cycle) // Right: Inspector wraps to Files
    for key in [45, 14, 14, 2, 37, 14] { press(CGKeyCode(key)) } // needle
    let focusedFrame = output.appendingPathComponent("02-files.png")
    try capture(focusedFrame, frame: frame)
    if let focus = attribute(ax, "AXFocusedUIElement"), CFGetTypeID(focus) == AXUIElementGetTypeID() {
        let focusedElement = focus as! AXUIElement
        for key in ["AXRole", "AXTitle", "AXDescription", "AXValue", "AXPlaceholderValue"] {
            report[key] = attribute(focusedElement, key) as? String
        }
    }
    let visible = try labels(in: focusedFrame)
    report["labels"] = visible.map(\.text)
    // The focus query can see the AppKit editor even though walking the
    // renderer's accessibility children cannot enumerate the search field.
    try require(report["AXDescription"] as? String == "Search Files"
        && report["AXValue"] as? String == "needle", "Files did not take keyboard focus")
    try require(visible.contains {
        $0.normalized.hasSuffix("needle") && $0.box.midX < 0.30 && $0.box.midY < 0.25
    }, "Typed query was absent from the Files footer")
    _ = try waitForElement(ax, named: "Guide.txt")
    try require(elements(ax, named: "Notes.txt") != nil, "Files changed the archive table")
    press(123, flags: cycle) // Left: Files to Inspector; release native editor.
    press(123, flags: cycle) // Left: Inspector to archive.
    press(125) // Down: select the first archive row.
    let archiveFrame = output.appendingPathComponent("03-archive.png")
    _ = try waitForFrame(archiveFrame, frame: frame) { labels in
        labels.contains { $0.normalized == "guidetxt" && $0.box.midX > 0.66 }
    }
    try require((report["inspector_focus"] as? [String])?.contains("Inspector") == true,
        "The Inspector did not receive accessibility focus")
    guard let bar = attribute(ax, "AXMenuBar"), CFGetTypeID(bar) == AXUIElementGetTypeID() else {
        throw ProbeError(description: "AppKit did not expose its menu bar")
    }
    let view = try waitForElement(bar as! AXUIElement, named: "View")
    click(try point(view))
    let previous = try waitForElement(view, named: "Focus Previous Pane")
    _ = try waitForElement(view, named: "Focus Next Pane")
    try capture(output.appendingPathComponent("04-view-menu.png"),
        frame: CGRect(x: display.minX, y: display.minY, width: display.width, height: min(660, display.height)))
    let pressResult = AXUIElementPerformAction(previous, kAXPressAction as CFString)
    if pressResult != .success {
        click(try point(previous))
    }
    let deadline = Date().addingTimeInterval(6)
    var menuFocus: String?
    repeat {
        if let returnFocus = attribute(ax, "AXFocusedUIElement"),
           CFGetTypeID(returnFocus) == AXUIElementGetTypeID() {
            menuFocus = attribute(returnFocus as! AXUIElement, "AXDescription") as? String
        }
        if menuFocus == "Search Files" { break }
        pause(0.10)
    } while Date() < deadline
    try capture(output.appendingPathComponent("05-menu-result.png"), frame: frame)
    report["menu_press_result"] = pressResult.rawValue
    if let menuFocus { report["menu_result_focus"] = menuFocus }
    try require(menuFocus == "Search Files",
        "Focus Previous Pane did not focus Files. Focused element: \(menuFocus ?? "unknown")")
    report["view_menu"] = "previous-pane-focuses-files"
    try require(try Data(contentsOf: fixture) == reference, "Fixture changed")
    report["query"] = "needle"
    report["status"] = "passed"
} catch {
    report["status"] = "failed"
    report["reason"] = String(describing: error)
    failure = String(describing: error)
}
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("replay.json"))
if let failure { fputs(failure + "\n", stderr); exit(1) }
