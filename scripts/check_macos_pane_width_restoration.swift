import AppKit
import ApplicationServices
import Foundation

struct ProbeFailure: Error, CustomStringConvertible { let description: String }
func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ProbeFailure(description: message) }
}
// NSWorkspace delivers foreground application changes on the main run loop.
func pause(_ seconds: Double) { RunLoop.main.run(until: Date().addingTimeInterval(seconds)) }

let env = ProcessInfo.processInfo.environment
let args = CommandLine.arguments
try require((3...4).contains(args.count) && env["GITHUB_ACTIONS"] == "true" && env["RUNNER_ENVIRONMENT"] == "github-hosted", "Requires an isolated hosted desktop")
try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(), "Native desktop permissions unavailable")
let app = Process()
let out = URL(fileURLWithPath: args[2], isDirectory: true)
app.executableURL = URL(fileURLWithPath: args[1])
if args.count == 4 { app.arguments = [args[3]] }
app.environment = env.merging(["ARCFORGE_PORTABLE_HOME": out.appendingPathComponent("settings").path]) { _, new in new }
try app.run()
defer { if app.isRunning { app.terminate(); app.waitUntilExit() } }
let target = AXUIElementCreateApplication(app.processIdentifier)
func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}
func window() -> (CGWindowID, CGRect)? {
    guard let main = attribute(target, "AXMainWindow"), CFGetTypeID(main) == AXUIElementGetTypeID() else { return nil }
    let node = main as! AXUIElement
    var position = CGPoint.zero
    var size = CGSize.zero
    guard let origin = attribute(node, "AXPosition"), CFGetTypeID(origin) == AXValueGetTypeID(),
          let dimensions = attribute(node, "AXSize"), CFGetTypeID(dimensions) == AXValueGetTypeID(),
          AXValueGetValue(origin as! AXValue, .cgPoint, &position),
          AXValueGetValue(dimensions as! AXValue, .cgSize, &size),
          (attribute(node, "AXSheets") as? [AXUIElement] ?? []).isEmpty else { return nil }
    let expected = CGRect(origin: position, size: size)
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    let owned = windows.filter {
        guard let geometry = $0[kCGWindowBounds as String] as? NSDictionary,
              let rect = CGRect(dictionaryRepresentation: geometry) else { return false }
        return rect.integral == expected.integral
            && ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == app.processIdentifier
            && ($0[kCGWindowLayer as String] as? NSNumber)?.intValue == 0
    }
    guard owned.count == 1, let info = owned.first,
          let id = (info[kCGWindowNumber as String] as? NSNumber)?.uint32Value,
          let geometry = info[kCGWindowBounds as String] as? NSDictionary,
          let frame = CGRect(dictionaryRepresentation: geometry) else { return nil }
    return (id, frame)
}
var ax: CFTypeRef?
for _ in 0..<90 {
    if NSWorkspace.shared.frontmostApplication?.processIdentifier != app.processIdentifier {
        _ = NSRunningApplication(processIdentifier: app.processIdentifier)?.activate()
    }
    if AXUIElementCopyAttributeValue(target, "AXMainWindow" as CFString, &ax) == .success,
       let current = ax, CFGetTypeID(current) == AXUIElementGetTypeID(), window() != nil,
       NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
       args.count != 4 || attribute(current as! AXUIElement, "AXTitle") as? String == URL(fileURLWithPath: args[3]).lastPathComponent {
        break
    }
    ax = nil
    pause(0.10)
}
guard let ax, CFGetTypeID(ax) == AXUIElementGetTypeID() else { throw ProbeFailure(description: "The app did not create its main window") }
let nativeWindow = ax as! AXUIElement
let displayID = env["ARCFORGE_PROBE_DISPLAY_ID"].flatMap(UInt32.init) ?? CGMainDisplayID()
let display = CGDisplayBounds(displayID)
let backingScale = NSScreen.screens.first {
    ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value == displayID
}?.backingScaleFactor ?? 0
var size = CGSize(width: min(1174, display.width - 80), height: min(700, display.height - 140))
var origin = CGPoint(x: display.midX - size.width / 2, y: display.midY - size.height / 2)
_ = NSRunningApplication(processIdentifier: app.processIdentifier)?.activate()
pause(1.0)
// Move to the target display before resizing so the size is not clamped
// by the smaller default display.
try require(AXUIElementSetAttributeValue(nativeWindow, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!) == .success, "Could not move the app window")
pause(0.5)
try require(AXUIElementSetAttributeValue(nativeWindow, "AXSize" as CFString, AXValueCreate(.cgSize, &size)!) == .success, "Could not size the app window")
try require(AXUIElementSetAttributeValue(nativeWindow, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!) == .success, "Could not center the app window")
for _ in 0..<4 {
    pause(0.85)
    if let (_, rect) = window(), rect.size == size && display.contains(rect) { break }
    // AppKit can finish restoring a saved frame after the initial resize.
    try require(AXUIElementSetAttributeValue(nativeWindow, "AXSize" as CFString, AXValueCreate(.cgSize, &size)!) == .success, "Could not resize the loaded document")
    try require(AXUIElementSetAttributeValue(nativeWindow, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!) == .success, "Could not position the loaded document")
}
pause(0.4)
guard let (id, rect) = window() else { throw ProbeFailure(description: "No visible app window") }
try require(display.contains(rect) && rect.size == size, "The app window is not on the requested display at the requested size: \(rect)")
func checkFrame() throws {
    try require(window()?.0 == id && NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier, "The verified ArcForge window disappeared or lost focus")
}
func post(_ type: CGEventType, _ local: CGPoint) throws {
    try checkFrame()
    try require(window()?.1 == rect, "The verified ArcForge window moved during the divider drag")
    let point = CGPoint(x: rect.minX + local.x, y: rect.minY + local.y)
    try require(rect.contains(point) && display.contains(point), "Pointer location escaped the probe window")
    if type == .leftMouseDown {
        var hit: AXUIElement?
        var pid: pid_t = 0
        try require(AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(point.x), Float(point.y), &hit) == .success && hit != nil && AXUIElementGetPid(hit!, &pid) == .success && pid == app.processIdentifier, "ArcForge did not own the divider input point")
    }
    guard let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left) else {
        throw ProbeFailure(description: "Could not make a Quartz pointer event")
    }
    event.flags = []
    event.setIntegerValueField(.mouseEventClickState, value: 1)
    event.post(tap: .cghidEventTap)
}
func capture(_ name: String) throws -> NSBitmapImageRep {
    try checkFrame()
    let url = out.appendingPathComponent(name + ".png")
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    command.arguments = ["-x", "-o", "-l", String(id), url.path]
    try command.run()
    for _ in 0..<200 where command.isRunning { pause(0.01) }
    if command.isRunning { command.terminate(); throw ProbeFailure(description: "Capture timed out") }
    guard command.terminationStatus == 0, let bitmap = NSBitmapImageRep(data: try Data(contentsOf: url)) else { throw ProbeFailure(description: "Native capture failed") }
    return bitmap
}
func edge(_ bitmap: NSBitmapImageRep, around x: Double, rows: [Int], frame: CGRect) throws -> Double {
    let scale = Double(bitmap.pixelsWide) / frame.width
    let estimate = Int((x * scale).rounded())
    let radius = Int((5.0 * scale).rounded())
    func luminance(_ px: Int, _ py: Int) -> Double {
        guard let c = bitmap.colorAt(x: px, y: py)?.usingColorSpace(.deviceRGB) else { return 1 }
        return (c.redComponent + c.greenComponent + c.blueComponent) / 3
    }
    let offsets = (estimate - radius)..<(estimate + radius)
    let scores = offsets.map { px in
        let contrast = rows.map { y in
            let py = Int(Double(y) * scale)
            return (luminance(px - 1, py) + luminance(px + 1, py)) / 2 - luminance(px, py)
        }.sorted()
        return (px, contrast[contrast.count / 2])
    }
    guard let strongest = scores.max(by: { $0.1 < $1.1 }), strongest.1 > 0.035 else {
        throw ProbeFailure(description: "No divider at \(x) in rows \(rows)")
    }
    return Double(strongest.0 + 1) / scale
}

var samples: [[String: Any]] = []
let rows = [361, 377, 392, 423]
let width = rect.width
func save(_ entry: [String: Any]) throws {
    samples.append(entry)
    let evidence: [String: Any] = ["commit": env["GITHUB_SHA"] ?? "unknown",
        "app_source": env["PRODUCT_SOURCE"] ?? "unknown",
        "reduce_motion": NSWorkspace.shared.accessibilityDisplayShouldReduceMotion,
        "display_backing_scale": backingScale, "window_points": [rect.width, rect.height],
        "os_version": ProcessInfo.processInfo.operatingSystemVersionString, "transitions": samples]
    try JSONSerialization.data(withJSONObject: evidence, options: [.prettyPrinted, .sortedKeys])
        .write(to: out.appendingPathComponent("sidebar.json"))
}
func recordOpen(_ scene: String, left: Bool, paneWidth: Double, pointerDistance: Double?, opposite: Double) throws {
    let image = try capture(scene)
    let expectedEdge = left ? paneWidth : width - paneWidth + 1
    let body = try edge(image, around: expectedEdge, rows: rows, frame: rect)
    let other = try edge(image, around: opposite, rows: rows, frame: rect)
    try require(abs(body - expectedEdge) <= 1.5, "\(scene): pane edge \(body) did not follow \(expectedEdge)")
    try require(abs(other - opposite) <= 1.5, "\(scene): opposite pane moved")
    var entry: [String: Any] = ["scene": scene, "expected_edge": expectedEdge, "body_edge": body, "opposite_edge": other,
        "held": pointerDistance != nil, "scale": Double(image.pixelsWide) / width]
    if let pointerDistance { entry["pointer_distance_pt"] = pointerDistance }
    if left {
        let title = try edge(image, around: expectedEdge, rows: [7, 11, 40, 45], frame: rect)
        try require(abs(title - body) <= 1, "\(scene): titlebar edge \(title) separated from the Files edge \(body)")
        entry["titlebar_edge"] = title
    }
    try save(entry)
}
func recordClosed(_ scene: String, oldEdge: Double, pointerDistance: Double, opposite: Double) throws {
    let bitmap = try capture(scene)
    let scale = Double(bitmap.pixelsWide) / width
    let x = Int((oldEdge * scale).rounded())
    // The empty workspace recenters after collapse. Sample the old edge
    // below the centered Open button and its label.
    for y in [465, 478, 492, 518] {
        let row = Int(Double(y) * scale)
        let samples = (x - 3...x + 3).map { px -> Double in
            guard let color = bitmap.colorAt(x: px, y: row)?.usingColorSpace(.deviceRGB) else { return -1 }
            return color.redComponent
        }
        try require(samples.allSatisfy { $0 > 0.70 }
            && samples.max()! - samples.min()! <= 0.025, "The old divider remains visible during \(scene)")
    }
    let other = try edge(bitmap, around: opposite, rows: rows, frame: rect)
    try require(abs(other - opposite) <= 1.5, "\(scene): opposite pane moved")
    try save(["scene": scene, "divider_visible": false, "opposite_edge": other,
        "pointer_distance_pt": pointerDistance, "held": true, "scale": scale])
}
func replay(left: Bool) throws {
    let name = left ? "files" : "inspector"
    let opposite = left ? width - 300 + 1 : 230.0
    let minimum = left ? 160.0 : 280.0
    let starting = left ? 230.0 : 300.0
    let resize1 = left ? 219.0 : 291.0
    let resize2 = left ? 195.0 : 285.0
    let narrow = left ? 125.0 : 200.0
    let closeAt = left ? 72.0 : 130.0
    let returnAt = left ? 86.0 : 154.0
    // Reopen Files past its former cap and use that width for the next collapse.
    let final = left ? min(480.0, width - 580.0) : 298.0
    func point(_ distance: Double) -> CGPoint {
        CGPoint(x: left ? distance : width - distance, y: 76)
    }
    var pointer = point(starting)
    try recordOpen("\(name)-01-open", left: left, paneWidth: starting, pointerDistance: nil, opposite: opposite)
    try post(.mouseMoved, pointer)
    pause(0.13)
    try post(.leftMouseDown, pointer)
    pause(0.15)
    var held = true
    defer { if held { try? post(.leftMouseUp, pointer) } }
    for (stage, distance, expected) in [("02-first-resize", resize1, resize1),
        ("03-live-resize", resize2, resize2), ("04-minimum", narrow, minimum)] {
        pointer = point(distance)
        try post(.leftMouseDragged, pointer)
        pause(0.10)
        try recordOpen("\(name)-\(stage)", left: left, paneWidth: expected, pointerDistance: distance, opposite: opposite)
    }
    pointer = point(closeAt)
    try post(.leftMouseDragged, pointer)
    pause(0.10)
    try recordClosed("\(name)-05-collapsed-while-held", oldEdge: left ? minimum : width - minimum + 1,
        pointerDistance: closeAt, opposite: opposite)
    for (stage, distance, expected) in [("06-reopened-while-held", returnAt, minimum),
        ("07-resized-after-reopen", final, final)] {
        pointer = point(distance)
        try post(.leftMouseDragged, pointer)
        pause(0.10)
        try recordOpen("\(name)-\(stage)", left: left, paneWidth: expected, pointerDistance: distance, opposite: opposite)
    }
    try post(.leftMouseUp, pointer)
    held = false
    pause(0.10)
    try recordOpen("\(name)-08-released-open", left: left, paneWidth: final, pointerDistance: nil, opposite: opposite)

    // Start from a different width than the original window fixture, then
    // collapse, reverse, collapse again, and release. A separate View
    // shortcut must restore the width at the start of this second drag.
    pause(0.55)
    try post(.leftMouseDown, pointer)
    held = true
    pause(0.09)
    for distance in [closeAt, returnAt, closeAt] {
        pointer = point(distance)
        try post(.leftMouseDragged, pointer)
        pause(0.15)
    }
    try recordClosed("\(name)-09-recollapsed", oldEdge: left ? minimum : width - minimum + 1,
        pointerDistance: closeAt, opposite: opposite)
    try post(.leftMouseUp, pointer)
    held = false
    pause(0.25)

    let key: CGKeyCode = left ? 11 : 34 // B or I in the native View menu.
    guard let down = CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: true),
          let up = CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: false) else {
        throw ProbeFailure(description: "Could not make a Quartz keyboard event")
    }
    down.flags = .maskCommand
    up.flags = .maskCommand
    try checkFrame()
    down.post(tap: .cghidEventTap)
    up.post(tap: .cghidEventTap)
    pause(0.55)
    try recordOpen("\(name)-10-menu-reopened", left: left, paneWidth: final, pointerDistance: nil, opposite: opposite)

    // Restore the original divider stop for the other pane's measurement.
    pause(0.55)
    pointer = point(final)
    try post(.mouseMoved, pointer)
    pause(0.08)
    try post(.leftMouseDown, pointer)
    held = true
    pause(0.08)
    pointer = point(starting)
    try post(.leftMouseDragged, pointer)
    pause(0.09)
    try post(.leftMouseUp, pointer)
    held = false
    pause(0.10)
}

try replay(left: true)
try replay(left: false)
