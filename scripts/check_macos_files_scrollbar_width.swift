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
    try require(window()?.0 == id && window()?.1 == rect && NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier, "The verified ArcForge window moved or lost focus")
}
func post(_ type: CGEventType, _ local: CGPoint) throws {
    try checkFrame()
    let point = CGPoint(x: rect.minX + local.x, y: rect.minY + local.y)
    try require(rect.contains(point) && display.contains(point), "Pointer location escaped the probe window")
    if type == .leftMouseDown {
        var hit: AXUIElement?
        var pid: pid_t = 0
        try require(AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(point.x), Float(point.y), &hit) == .success && hit != nil && AXUIElementGetPid(hit!, &pid) == .success && pid == app.processIdentifier, "ArcForge did not own the scrollbar input point")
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
func luminance(_ bitmap: NSBitmapImageRep, _ x: Int, _ y: Int) -> Double {
    let scale = Double(bitmap.pixelsWide) / rect.width
    let px = Int(Double(x) * scale), py = Int(Double(y) * scale)
    guard let c = bitmap.colorAt(x: px, y: py)?.usingColorSpace(.deviceRGB) else { return 1 }
    return (c.redComponent + c.greenComponent + c.blueComponent) / 3
}

try require(NSScroller.preferredScrollerStyle == .overlay, "The runner is not using overlay scrollbars")
let divider = 230
func width(_ bitmap: NSBitmapImageRep, _ rows: ClosedRange<Int>, below cutoff: Double) -> [Int] {
    (divider - 22..<divider - 2).filter { x in
        rows.allSatisfy { luminance(bitmap, x, $0) < cutoff }
    }
}

for y in [380, 405, 430, 455, 425] {
    try post(.mouseMoved, CGPoint(x: 210, y: y))
    pause(0.105)
}
let idle = try capture("01-idle")
let idleColumns = width(idle, 228...260, below: 0.75)
try require(idleColumns.count == 6, "Idle thumb columns: \(idleColumns)")
let x = idleColumns[idleColumns.count / 2]
func trackMatchesBackground(_ bitmap: NSBitmapImageRep, _ y: Int) -> Bool {
    abs(luminance(bitmap, x, y) - luminance(bitmap, divider - 24, y)) < 0.03
}
try require(trackMatchesBackground(idle, 420), "The idle track is visible")

let start = CGPoint(x: x, y: 245)
try post(.mouseMoved, start)
pause(0.42)
let hover = try capture("02-hovered")
let hoverColumns = width(hover, 228...260, below: 0.55)
try require(hoverColumns == idleColumns, "Hovered thumb columns: \(hoverColumns)")
try require(trackMatchesBackground(hover, 420), "Hover changed the track")
guard let oldTop = (56...245).first(where: { luminance(hover, x, $0) < 0.55 }) else {
    throw ProbeFailure(description: "Cannot locate the start of the hovered thumb")
}

let end = CGPoint(x: x, y: 305)
try post(.leftMouseDown, start)
defer { try? post(.leftMouseUp, end) }
pause(0.10)
try post(.leftMouseDragged, end)
pause(0.32)
let drag = try capture("03-dragged")
let dragColumns = width(drag, 288...320, below: 0.55)
try require(dragColumns == idleColumns, "Dragged thumb columns: \(dragColumns)")
guard let newTop = (56...305).first(where: { luminance(drag, x, $0) < 0.55 }) else {
    throw ProbeFailure(description: "Cannot locate the start of the dragged thumb")
}
try require(newTop >= oldTop + 40, "Dragging the thumb moved it from \(oldTop) to \(newTop)")
try require(trackMatchesBackground(drag, 110), "Dragging changed the track")

let evidence: [String: Any] = [
    "status": "captured", "source_commit": env["ARCFORGE_PROBE_SOURCE"] ?? "unknown",
    "probe_commit": env["GITHUB_SHA"] ?? "unknown",
    "window_points": [rect.width, rect.height], "capture_pixels": [idle.pixelsWide, idle.pixelsHigh],
    "os_version": ProcessInfo.processInfo.operatingSystemVersionString, "appearance": "light",
    "scroller_style": "overlay",
    "idle_width_pt": idleColumns.count, "hover_width_pt": hoverColumns.count, "drag_width_pt": dragColumns.count,
    "hover_thumb_top_pt": oldTop, "drag_thumb_top_pt": newTop
]
try JSONSerialization.data(withJSONObject: evidence, options: [.prettyPrinted, .sortedKeys])
    .write(to: out.appendingPathComponent("sidebar.json"))
