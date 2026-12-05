import AppKit
import ApplicationServices
import Foundation
import ImageIO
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

func screenWindows() -> [[String: Any]] {
    CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
        as? [[String: Any]] ?? []
}

func windowBounds(_ info: [String: Any]) -> CGRect? {
    guard let bounds = info[kCGWindowBounds as String] as? [String: NSNumber],
          let x = bounds["X"], let y = bounds["Y"], let width = bounds["Width"], let height = bounds["Height"] else { return nil }
    return CGRect(x: x.doubleValue, y: y.doubleValue, width: width.doubleValue, height: height.doubleValue)
}

func capture(_ url: URL, frame: CGRect, window: CGWindowID, directWindow: Bool = false) throws {
    let current = screenWindows().first { ($0[kCGWindowNumber as String] as? NSNumber)?.uint32Value == window }
    guard let current, let actual = windowBounds(current), display.contains(actual), frame.contains(actual) else {
        throw ProbeError(description: "The captured window left its verified Retina bounds")
    }
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    if directWindow {
        process.arguments = ["-x", "-o", "-l", String(window), url.path]
    } else {
        let region = [frame.minX, frame.minY, frame.width, frame.height].map { String(Int($0.rounded())) }
        process.arguments = ["-x", "-R", region.joined(separator: ","), url.path]
    }
    try process.run()
    process.waitUntilExit()
    try require(process.terminationStatus == 0, "Capture failed for \(url.lastPathComponent)")
    if !directWindow {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
              let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else {
            throw ProbeError(description: "No pixels in \(url.lastPathComponent)")
        }
        try require(image.width == Int(frame.width.rounded()) * 2 &&
                    image.height == Int(frame.height.rounded()) * 2,
                    "Expected a 2× compositor capture; observed \(image.width) × \(image.height)")
    }
}

struct Label {
    let text: String
    let box: CGRect

    var normalized: String {
        text.lowercased().filter { $0.isLetter || $0.isNumber }
    }

    func location(in frame: CGRect) -> CGPoint {
        CGPoint(x: frame.minX + box.midX * frame.width, y: frame.maxY - box.midY * frame.height)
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

func waitForFrame(_ image: URL, frame: CGRect, window: CGWindowID, condition: ([Label]) -> Bool) throws -> [Label] {
    var seen: [Label] = []
    let deadline = Date().addingTimeInterval(8)
    repeat {
        try capture(image, frame: frame, window: window)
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

func accessibilityFrame(_ window: AXUIElement) -> CGRect? {
    var position: CFTypeRef?
    var dimensions: CFTypeRef?
    guard AXUIElementCopyAttributeValue(window, "AXPosition" as CFString, &position) == .success,
          AXUIElementCopyAttributeValue(window, "AXSize" as CFString, &dimensions) == .success,
          let position, let dimensions, CFGetTypeID(position) == AXValueGetTypeID(),
          CFGetTypeID(dimensions) == AXValueGetTypeID() else { return nil }
    var point = CGPoint.zero
    var size = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &point),
          AXValueGetValue(dimensions as! AXValue, .cgSize, &size) else { return nil }
    return CGRect(origin: point, size: size)
}

func matches(_ size: CGSize, _ target: CGSize) -> Bool {
    abs(size.width - target.width) <= 2 && abs(size.height - target.height) <= 2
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
    let initiallyRestored = accessibilityFrame(window).map { matches($0.size, size) } ?? false
    var lastFrame: CGRect?
    var resized = false
    for _ in 0..<4 {
        if let current = accessibilityFrame(window),
           !display.contains(current) || !display.contains(CGRect(origin: current.origin, size: size)) {
            // AppKit clamps a resize to the current screen edge. Make room for the larger
            // rectangle before asking it to resize, even when the current frame already fits.
            var origin = CGPoint(x: display.midX - max(size.width, current.width) / 2,
                                 y: display.midY - max(size.height, current.height) / 2)
            let status = AXUIElementSetAttributeValue(window, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!)
            try require(status == .success, "Could not move ArcForge onto the Retina display")
            pause(0.1)
        }
        if accessibilityFrame(window).map({ matches($0.size, size) }) != true {
            var dimensions = size
            let status = AXUIElementSetAttributeValue(window, "AXSize" as CFString, AXValueCreate(.cgSize, &dimensions)!)
            try require(status == .success, "Could not set the AppKit window size")
            resized = true
        }
        let settled = Date().addingTimeInterval(0.8)
        repeat {
            if let ax = accessibilityFrame(window) {
                lastFrame = ax
                if matches(ax.size, size),
                   NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier,
                   let info = screenWindows().first(where: {
                       guard $0[kCGWindowOwnerPID as String] as? Int32 == application.processIdentifier,
                             $0[kCGWindowLayer as String] as? Int == 0, let actual = windowBounds($0) else { return false }
                       return abs(actual.minX - ax.minX) <= 2 && abs(actual.minY - ax.minY) <= 2 &&
                              matches(actual.size, ax.size) && matches(actual.size, size) && display.contains(actual)
                   }), let id = (info[kCGWindowNumber as String] as? NSNumber)?.uint32Value,
                   let actual = windowBounds(info) {
                    return (actual, id, initiallyRestored && !resized)
                }
            }
            pause(0.1)
        } while Date() < settled
    }
    throw ProbeError(description: "ArcForge did not settle at \(size) on Retina; last AX frame \(String(describing: lastFrame))")
}

func runScene(_ executable: URL, fixture: URL?, output: URL, appearance: String,
              size: CGSize, display: CGRect) throws -> [String: Any] {
    try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
    let preferences = output.appendingPathComponent("settings", isDirectory: true)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: false)
    let settings: [String: Any] = [
        "appearance": appearance,
        "window": ["width": size.width, "height": size.height],
        "pane_sizes": ["favorites": 220, "inspector": 360],
    ]
    try JSONSerialization.data(withJSONObject: settings).write(to: preferences.appendingPathComponent("settings.json"))
    let application = Process()
    application.executableURL = executable
    application.arguments = fixture.map { [$0.path] } ?? []
    application.environment = ProcessInfo.processInfo.environment.merging([
        "ARCFORGE_PORTABLE_HOME": preferences.path,
    ]) { _, current in current }
    try application.run()
    defer {
        // Let AppKit save the actual frame for the next launch at this size.
        if application.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier {
            press(12, flags: .maskCommand)
            let deadline = Date().addingTimeInterval(3)
            while application.isRunning && Date() < deadline { pause(0.1) }
        }
        if application.isRunning { application.terminate() }
        application.waitUntilExit()
    }
    let (frame, window, restoredSize) = try windowFrame(for: application, size: size, display: display)
    let outside = CGPoint(x: frame.midX, y: frame.maxY + 5)
    CGWarpMouseCursorPosition(outside)
    let readiness = output.appendingPathComponent("readiness.png")
    var report: [String: Any] = ["points": [frame.width, frame.height], "size_restored_without_resize": restoredSize]
    if fixture == nil {
        _ = try waitForFrame(output.appendingPathComponent("01-empty-workspace.png"), frame: frame, window: window) {
            let names = $0.map(\.normalized)
            return names.contains(where: { $0.contains("openarchive") }) &&
                   names.contains(where: { $0.contains("newarchive") })
        }
        return report
    }
    let initial: [Label]
    do {
        initial = try waitForFrame(readiness, frame: frame, window: window) {
            $0.contains(where: { $0.normalized == "photos" && $0.box.midX < 0.62 })
        }
    } catch {
        try capture(output.appendingPathComponent("04-window-diagnostic.png"), frame: frame, window: window, directWindow: true)
        throw ProbeError(description: "Archive before selection. Restored without AX resize: \(restoredSize). \(error)")
    }
    // Data, Documents, and Photos start in that order. Right expands Photos.
    for key: CGKeyCode in [125, 125, 125, 124, 125] { press(key) }
    let inspector = output.appendingPathComponent("02-image-inspector.png")
    func imageInspectorReady(_ labels: [Label]) -> Bool {
        let details = labels.filter { $0.box.midX > 0.63 }.map(\.normalized)
        return details.contains(where: { $0.contains("colorstudypng") }) &&
               details.contains(where: { $0.contains("pngimage") }) &&
               details.contains(where: { $0.contains("7782bytes") }) &&
               details.contains(where: { $0.contains("filenameandarchivemetadata") })
    }
    let selected: [Label]
    do {
        selected = try waitForFrame(inspector, frame: frame, window: window, condition: imageInspectorReady)
    } catch {
        // Compare both capture paths while ArcForge remains on the same frame.
        try capture(output.appendingPathComponent("04-window-diagnostic.png"), frame: frame, window: window, directWindow: true)
        try capture(output.appendingPathComponent("05-display-diagnostic.png"), frame: display, window: window)
        throw ProbeError(description: "Image selected. Restored without AX resize: \(restoredSize). \(error)")
    }
    report["metadata_disclosure_visible"] = selected.contains { $0.normalized.contains("filenameandarchivemetadata") }
    let headings = ["name", "modified", "size", "kind", "ratio"]
    let row = initial.first { $0.normalized == "photos" && $0.box.midX < 0.62 }!
    func columnNames(_ labels: [Label]) -> [String] {
        labels.filter { $0.box.midX > 0.21 && $0.box.midX < 0.70 &&
            $0.box.midY > row.box.midY + 0.06 && $0.box.midY < 0.93 }
            .map(\.normalized).filter { headings.contains($0) }
    }
    report["initial_columns"] = columnNames(selected)
    if size.width <= 960 && !columnNames(selected).contains("ratio") {
        let position = row.location(in: frame)
        CGWarpMouseCursorPosition(position)
        pause(0.15)
        for _ in 0..<8 {
            let event = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2,
                                wheel1: 0, wheel2: -110, wheel3: 0)
            event?.location = position
            event?.post(tap: .cghidEventTap)
            pause(0.08)
        }
        CGWarpMouseCursorPosition(outside)
        let trailing = output.appendingPathComponent("03-trailing-column.png")
        let scrolled = try waitForFrame(trailing, frame: frame, window: window) {
            columnNames($0).contains("ratio") && imageInspectorReady($0)
        }
        report["scrolled_columns"] = columnNames(scrolled)
        report["image_inspector_preserved_after_scroll"] = true
    }
    return report
}

let environment = ProcessInfo.processInfo.environment
try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted" && environment["GITHUB_ACTIONS"] == "true",
            "The display must be isolated")
try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
            "Native desktop permissions unavailable")
try require(CommandLine.arguments.count == 4, "Pass the packaged executable, fixture, and output")
let executable = URL(fileURLWithPath: CommandLine.arguments[1])
let fixture = URL(fileURLWithPath: CommandLine.arguments[2])
let output = URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true)
let input = try Data(contentsOf: fixture)
NSApplication.shared.setActivationPolicy(.accessory)
NSApplication.shared.finishLaunching()
let observedScreens: [[String: Any]] = NSScreen.screens.map { screen in
    ["display_id": (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value ?? 0,
     "backing_scale": screen.backingScaleFactor, "frame": NSStringFromRect(screen.frame)]
}
try JSONSerialization.data(withJSONObject: observedScreens, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("independent-appkit-screens.json"))
guard let rawDisplay = environment["ARCFORGE_PROBE_DISPLAY_ID"], let displayID = UInt32(rawDisplay),
      let screen = NSScreen.screens.first(where: {
          ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value == displayID
      }) else {
    throw ProbeError(description: "The requested Retina display is unavailable")
}
try require(screen.backingScaleFactor == 2, "The selected NSScreen must have a 2× backing scale")
let display = CGDisplayBounds(displayID)
let backdrop = NSWindow(contentRect: screen.frame, styleMask: .borderless, backing: .buffered, defer: false)
backdrop.level = NSWindow.Level(rawValue: NSWindow.Level.normal.rawValue - 1)
backdrop.backgroundColor = NSColor(srgbRed: 0.94, green: 0.945, blue: 0.95, alpha: 1)
backdrop.isOpaque = true
backdrop.hasShadow = false
backdrop.ignoresMouseEvents = true
backdrop.orderFrontRegardless()
var cases: [String: [String: Any]] = [:]
var failed = false
let appearance = environment["ARCFORGE_PROBE_APPEARANCE"] ?? "light"
do {
    for (width, height) in [(900, 660), (960, 660), (1280, 660)] {
        let size = CGSize(width: width, height: height)
        for (scene, archive) in [("empty", nil), ("archive", fixture)] as [(String, URL?)] {
            let key = "\(appearance)-\(width)-\(scene)"
            do {
                var result = try runScene(executable, fixture: archive, output: output.appendingPathComponent(key),
                                          appearance: appearance, size: size, display: display)
                result["status"] = "passed"
                cases[key] = result
            } catch {
                failed = true
                cases[key] = ["status": "failed", "error": String(describing: error)]
            }
        }
    }
}
let unchanged = try Data(contentsOf: fixture) == input
let report: [String: Any] = [
    "platform": ProcessInfo.processInfo.operatingSystemVersionString, "backing_scale": screen.backingScaleFactor,
    "product_commit": environment["ARCFORGE_PROBE_SOURCE"] ?? "unknown",
    "appearance": appearance,
    "renderer": environment["ARCFORGE_PROBE_RENDERER"] ?? "unknown",
    "display_points": [display.width, display.height], "capture": "Composed display region (screencapture -x -R)",
    "archive_unchanged": unchanged, "cases": cases,
]
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("replay.json"))
try require(!failed && unchanged, "One or more workspace scenes did not pass")
