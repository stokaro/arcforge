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
app.environment = env.merging(["ARCFORGE_PORTABLE_HOME": out.appendingPathComponent("settings").path, "ARCFORGE_DIVIDER_TRACE": out.appendingPathComponent("timing.csv").path]) { _, new in new }
try app.run()
defer {
    if app.isRunning {
        app.terminate()
        for _ in 0..<100 where app.isRunning { pause(0.01) }
    }
}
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
func setWindowGeometry(_ attribute: String, _ value: AXValue) throws {
    var result: AXError = .failure
    for _ in 0..<12 {
        result = AXUIElementSetAttributeValue(nativeWindow, attribute as CFString, value)
        if result == .success { return }
        if result != .cannotComplete {
            break
        }
        pause(0.20)
    }
    throw ProbeFailure(description: "Could not set \(attribute) before the drag, AX error \(result.rawValue)")
}
_ = NSRunningApplication(processIdentifier: app.processIdentifier)?.activate()
_ = AXUIElementPerformAction(nativeWindow, kAXRaiseAction as CFString)
try setWindowGeometry("AXSize", AXValueCreate(.cgSize, &size)!)
try setWindowGeometry("AXPosition", AXValueCreate(.cgPoint, &origin)!)
pause(0.8)
guard let (id, rect) = window() else { throw ProbeFailure(description: "No visible app window") }
func checkFrame() throws {
    try require(window()?.0 == id && NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier, "The verified ArcForge window disappeared or lost focus")
}
func post(_ type: CGEventType, _ local: CGPoint, validate: Bool = true) throws {
    if validate {
        try checkFrame()
        try require(window()?.1 == rect, "The verified ArcForge window moved during the divider drag")
    }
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
    try checkFrame()
    let region = [rect.minX, rect.minY, rect.width, rect.height]
        .map { String(Int($0.rounded())) }.joined(separator: ",")
    let desktop = Process()
    desktop.executableURL = command.executableURL
    desktop.arguments = ["-x", "-R" + region, out.appendingPathComponent(name + "-desktop.png").path]
    do {
        try desktop.run()
        for _ in 0..<200 where desktop.isRunning { pause(0.01) }
        if desktop.isRunning {
            desktop.terminate()
            FileHandle.standardError.write(Data("Desktop-region capture timed out.\n".utf8))
        } else if desktop.terminationStatus != 0 {
            FileHandle.standardError.write(Data("Desktop-region capture failed.\n".utf8))
        }
    } catch {
        FileHandle.standardError.write(Data("Desktop-region capture could not start: \(error)\n".utf8))
    }
    try checkFrame()
    return bitmap
}

let before = try capture("before")
var pointer = CGPoint(x: 230, y: 76)
try post(.mouseMoved, pointer)
pause(0.10)
try post(.leftMouseDown, pointer)
defer { try? post(.leftMouseUp, pointer, validate: false) }
pause(0.13)
var events = ["sequence,clock_ms,pointer_x,phase,scheduled_ms,post_call_ms"]
let interval: UInt64 = 8_333_333
let startedAt = DispatchTime.now()
var next = startedAt
for (phase, widths) in [
    ("inward-one", Array(stride(from: 229, through: 174, by: -1))),
    ("outward", Array(175...244)),
    ("inward-two", Array(stride(from: 243, through: 180, by: -1))),
    ("return", Array(181...211)),
] {
    for x in widths {
        let seq = events.count - 1
        let now = DispatchTime.now()
        if next > now {
            pause(Double(next.uptimeNanoseconds - now.uptimeNanoseconds) / 1e9)
        }
        pointer.x = Double(x)
        let postedAt = DispatchTime.now()
        try post(.leftMouseDragged, pointer, validate: false)
        let returnedAt = DispatchTime.now()
        let sent = Double(postedAt.uptimeNanoseconds - startedAt.uptimeNanoseconds) / 1e6
        let scheduled = Double(next.uptimeNanoseconds - startedAt.uptimeNanoseconds) / 1e6
        let duration = Double(returnedAt.uptimeNanoseconds - postedAt.uptimeNanoseconds) / 1e6
        events.append("\(seq),\(sent),\(x),\(phase),\(scheduled),\(duration)")
        next = postedAt + .nanoseconds(Int(interval))
    }
}
try post(.leftMouseUp, pointer)
pause(0.20)
let after = try capture("after")
try events.joined(separator: "\n").write(to: out.appendingPathComponent("input.csv"), atomically: true, encoding: .utf8)
try require(FileManager.default.fileExists(atPath: out.appendingPathComponent("timing.csv").path), "ArcForge did not report a finished drag")
let evidence = ["app_source": env["ARCFORGE_PROBE_SOURCE"] ?? "unknown",
                "probe_commit": env["GITHUB_SHA"] ?? "unknown",
                "variant": env["ARCFORGE_DIVIDER_GEOMETRY_CHANGED_ONLY"] == nil ? "baseline" : "changed-only",
                "os_version": ProcessInfo.processInfo.operatingSystemVersionString,
                "capture_scale": String(Double(before.pixelsWide) / rect.width),
                "after_width_px": String(after.pixelsWide)]
try JSONSerialization.data(withJSONObject: evidence, options: [.prettyPrinted, .sortedKeys])
    .write(to: out.appendingPathComponent("metadata.json"))
