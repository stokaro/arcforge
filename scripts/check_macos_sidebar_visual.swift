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
func luminance(_ bitmap: NSBitmapImageRep, _ x: Int, _ y: Int) -> Double {
    let scale = Double(bitmap.pixelsWide) / rect.width
    let px = Int(Double(x) * scale), py = Int(Double(y) * scale)
    guard let c = bitmap.colorAt(x: px, y: py)?.usingColorSpace(.deviceRGB) else { return 1 }
    return (c.redComponent + c.greenComponent + c.blueComponent) / 3
}
let divider = 230
// Stay over the list while its thumb settles, but move between rows so a
// path tooltip does not cover the screenshot.
for y in [380, 405, 430, 455] {
    try post(.mouseMoved, CGPoint(x: 120, y: y))
    pause(0.105)
}
let idle = try capture("01-idle")
let thumb = (divider - 22..<divider - 2).filter { x in
    (228...260).allSatisfy { luminance(idle, x, $0) < 0.75 }
}
try require((5...7).contains(thumb.count), "Idle thumb width was \(thumb.count) pt at \(thumb)")
try require(luminance(idle, thumb[thumb.count / 2], 510) > 0.76, "The idle track is visible")
try post(.mouseMoved, CGPoint(x: thumb[thumb.count / 2], y: 245))
pause(0.42)
let hovered = try capture("02-hovered")
let expanded = (divider - 25..<divider - 2).filter { x in
    (228...260).allSatisfy { luminance(hovered, x, $0) < 0.55 }
}
try require((10...12).contains(expanded.count), "Hovered thumb width was \(expanded.count) pt at \(expanded)")
let track = luminance(hovered, thumb[thumb.count / 2], 510)
let rest = luminance(idle, thumb[thumb.count / 2], 510)
let hoveredThumb = luminance(hovered, thumb[thumb.count / 2], 245)
try require(track < rest - 0.10 && track > hoveredThumb + 0.12, "The hovered track did not separate the knob from the background")
let start = CGPoint(x: divider, y: 367)
let crossed = CGPoint(x: 120, y: 367)
try post(.mouseMoved, start)
pause(0.12)
try post(.leftMouseDown, start)
do {
    defer { try? post(.leftMouseUp, crossed) }
    pause(0.07)
    try post(.leftMouseDragged, crossed)
    pause(0.55)
    let collapsed = try capture("03-collapsed-while-held")
    try require((490...530).allSatisfy { y in
        luminance(collapsed, divider - 1, y) > luminance(idle, divider - 1, y) + 0.04
    }, "The Files divider did not disappear before release")
}
let evidence: [String: Any] = ["status": "captured", "commit": env["GITHUB_SHA"] ?? "unknown",
    "window_points": [rect.width, rect.height], "os_version": ProcessInfo.processInfo.operatingSystemVersionString,
    "idle_width_pt": thumb.count, "hover_width_pt": expanded.count, "hover_track_luminance": track,
    "divider_start_pt": divider, "pointer_at_collapse_pt": 120]
try JSONSerialization.data(withJSONObject: evidence, options: [.prettyPrinted, .sortedKeys]).write(to: out.appendingPathComponent("sidebar.json"))
