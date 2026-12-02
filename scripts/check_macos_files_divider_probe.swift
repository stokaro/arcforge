import AppKit
import ApplicationServices
import Foundation

struct ProbeFailure: Error, CustomStringConvertible { let description: String }
func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ProbeFailure(description: message) }
}
func pause(_ seconds: Double) { Thread.sleep(forTimeInterval: seconds) }

let env = ProcessInfo.processInfo.environment
let args = CommandLine.arguments
try require(args.count == 3 && env["GITHUB_ACTIONS"] == "true" && env["RUNNER_ENVIRONMENT"] == "github-hosted", "Requires an isolated hosted desktop")
try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(), "Native desktop permissions unavailable")
let app = Process()
let out = URL(fileURLWithPath: args[2], isDirectory: true)
app.executableURL = URL(fileURLWithPath: args[1])
app.environment = env.merging(["ARCFORGE_PORTABLE_HOME": out.appendingPathComponent("settings").path]) { _, new in new }
try app.run()
defer { if app.isRunning { app.terminate() } }
func window() -> (CGWindowID, CGRect)? {
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    let owned = windows.filter {
        ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == app.processIdentifier
        && ($0[kCGWindowLayer as String] as? NSNumber)?.intValue == 0
    }
    guard owned.count == 1, let info = owned.first,
          let id = (info[kCGWindowNumber as String] as? NSNumber)?.uint32Value,
          let geometry = info[kCGWindowBounds as String] as? NSDictionary,
          let frame = CGRect(dictionaryRepresentation: geometry) else { return nil }
    return (id, frame)
}
let target = AXUIElementCreateApplication(app.processIdentifier)
var ax: CFTypeRef?
for _ in 0..<90 {
    if AXUIElementCopyAttributeValue(target, "AXMainWindow" as CFString, &ax) == .success && window() != nil { break }
    pause(0.10)
}
guard let ax, CFGetTypeID(ax) == AXUIElementGetTypeID() else { throw ProbeFailure(description: "The app did not create its main window") }
let nativeWindow = ax as! AXUIElement
let display = CGDisplayBounds(CGMainDisplayID())
var size = CGSize(width: min(1120, display.width - 80), height: min(700, display.height - 140))
var origin = CGPoint(x: display.midX - size.width / 2, y: display.midY - size.height / 2)
_ = NSRunningApplication(processIdentifier: app.processIdentifier)?.activate()
try require(AXUIElementSetAttributeValue(nativeWindow, "AXSize" as CFString, AXValueCreate(.cgSize, &size)!) == .success, "Could not size the app window")
try require(AXUIElementSetAttributeValue(nativeWindow, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!) == .success, "Could not center the app window")
pause(0.8)
guard let (id, rect) = window() else { throw ProbeFailure(description: "No visible app window") }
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
func record(_ name: String, expected: Double) throws {
    guard let (_, measured) = window() else { throw ProbeFailure(description: "Missing probe window") }
    let image = try capture(name)
    let top = try edge(image, around: expected, rows: [7, 11, 40, 45], frame: measured)
    let body = try edge(image, around: expected, rows: [361, 377, 392, 423], frame: measured)
    samples.append(["scene": name, "window_width": measured.width,
                    "expected_edge": expected, "titlebar_edge": top, "body_edge": body,
                    "scale": Double(image.pixelsWide) / measured.width])
    let evidence: [String: Any] = ["commit": env["GITHUB_SHA"] ?? "unknown",
                                    "os_version": ProcessInfo.processInfo.operatingSystemVersionString,
                                    "app_source": env["ARCFORGE_PROBE_SOURCE"] ?? "unknown",
                                    "transitions": samples]
    try JSONSerialization.data(withJSONObject: evidence, options: [.prettyPrinted, .sortedKeys])
        .write(to: out.appendingPathComponent("sidebar.json"))
    try require(abs(top - body) <= 1, "\(name): titlebar edge \(top) separated from the Files edge \(body)")
    try require(abs(body - expected) <= 1.5, "\(name): Files edge \(body) did not follow \(expected)")
}

func recordClosed(_ name: String, pointerX: Double?) throws {
    let bitmap = try capture(name)
    let scale = Double(bitmap.pixelsWide) / rect.width
    let x = Int((160.0 * scale).rounded())
    for y in [361, 377, 392, 423] {
        let row = Int(Double(y) * scale)
        let samples = (x - 3...x + 3).map { px -> Double in
            guard let color = bitmap.colorAt(x: px, y: row)?.usingColorSpace(.deviceRGB) else { return -1 }
            return color.redComponent
        }
        try require(samples.allSatisfy { $0 > 0.70 }
            && samples.max()! - samples.min()! <= 0.025, "The old Files divider remains visible during \(name)")
    }
    let right = try edge(bitmap, around: rect.width - 300, rows: [361, 377, 392, 423], frame: rect)
    try require(abs(right - (rect.width - 300)) <= 2, "The Inspector moved when Files closed")
    var entry: [String: Any] = ["scene": name, "files_divider_visible": false, "inspector_left": right,
        "held": pointerX != nil, "scale": scale]
    if let pointerX { entry["pointer_x_pt"] = pointerX }
    samples.append(entry)
    let evidence: [String: Any] = ["commit": env["GITHUB_SHA"] ?? "unknown",
        "app_source": env["ARCFORGE_PROBE_SOURCE"] ?? "unknown",
        "os_version": ProcessInfo.processInfo.operatingSystemVersionString, "transitions": samples]
    try JSONSerialization.data(withJSONObject: evidence, options: [.prettyPrinted, .sortedKeys])
        .write(to: out.appendingPathComponent("sidebar.json"))
}

let start = CGPoint(x: 229, y: 76)
try record("01-open", expected: 230)
try post(.mouseMoved, start)
pause(0.10)
try post(.leftMouseDown, start)
pause(0.15)
var last = start
var held = true
defer { if held { try? post(.leftMouseUp, last) } }
for (name, x, expected) in [
    ("02-grabbed", 219.0, 219.0),
    ("03-resizing", 195.0, 195.0),
    ("04-minimum", 125.0, 160.0),
    ("05-near-midpoint", 86.0, 160.0),
    ("06-reversed-while-held", 185.0, 185.0),
    ("07-returned-to-minimum", 86.0, 160.0),
] {
    last = CGPoint(x: x, y: start.y)
    try post(.leftMouseDragged, last)
    pause(0.10)
    try record(name, expected: expected)
}
last = CGPoint(x: 72, y: start.y)
try post(.leftMouseDragged, last)
pause(0.10)
try recordClosed("08-collapsed-while-held", pointerX: last.x)
try post(.leftMouseUp, last)
held = false
pause(0.08)
try recordClosed("09-collapsed-after-release", pointerX: nil)
for down in [true, false] {
    guard let event = CGEvent(keyboardEventSource: nil, virtualKey: 11, keyDown: down) else {
        throw ProbeFailure(description: "Could not make a Quartz keyboard event")
    }
    event.flags = .maskCommand
    event.post(tap: .cghidEventTap)
}
pause(0.55)
try record("10-reopened-from-view-shortcut", expected: 160)
