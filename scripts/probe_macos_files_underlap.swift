import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

struct ProbeFailure: Error, CustomStringConvertible {
    var description: String
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ProbeFailure(description: message) }
}

func wait<T>(_ message: String, _ observe: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(12)
    while Date() < deadline {
        if let result = observe() { return result }
        RunLoop.main.run(until: Date().addingTimeInterval(0.12))
    }
    throw ProbeFailure(description: message)
}

let environment = ProcessInfo.processInfo.environment
try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
            "Use the isolated hosted desktop")
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let arguments = CommandLine.arguments
let displayID = CGDirectDisplayID(environment["ARCFORGE_PROBE_DISPLAY_ID"] ?? "") ?? 0
let display = CGDisplayBounds(displayID)
let screen = try wait("The configured Retina screen was unavailable") {
    NSScreen.screens.first { screen in
        (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value == displayID
    }
}
try require(screen.backingScaleFactor == 2, "The target screen must render at 2×")

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func bounds(_ node: AXUIElement) -> CGRect? {
    guard let position = attribute(node, "AXPosition"), let size = attribute(node, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID() else { return nil }
    var origin = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &origin),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions) else { return nil }
    return CGRect(origin: origin, size: dimensions)
}

func capture(_ name: String, rect: CGRect) throws -> NSBitmapImageRep {
    let area = rect.integral
    try require(display.contains(area), "The screenshot region exceeds the Retina screen")
    let path = output.appendingPathComponent(name + ".png")
    let rectArgument = [area.minX, area.minY, area.width, area.height].map { String(Int($0)) }.joined(separator: ",")
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    process.arguments = ["-x", "-t", "png", "-R" + rectArgument, path.path]
    try process.run()
    process.waitUntilExit()
    let pixels = try Data(contentsOf: path)
    guard process.terminationStatus == 0, let bitmap = NSBitmapImageRep(data: pixels),
          bitmap.pixelsWide == Int(area.width) * 2, bitmap.pixelsHigh == Int(area.height) * 2 else {
        throw ProbeFailure(description: "The composed region was not captured at 2×")
    }
    return bitmap
}

func changedPixels(_ first: NSBitmapImageRep, _ second: NSBitmapImageRep, in area: CGRect) throws -> Int {
    var count = 0
    for y in Int(2 * area.minY)..<Int(2 * area.maxY) {
        for x in Int(2 * area.minX)..<Int(2 * area.maxX) {
            guard let before = first.colorAt(x: x, y: y)?.usingColorSpace(.sRGB),
                  let after = second.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else {
                throw ProbeFailure(description: "Could not read the composed sidebar pixels")
            }
            let delta = max(abs(before.redComponent - after.redComponent),
                            abs(before.greenComponent - after.greenComponent),
                            abs(before.blueComponent - after.blueComponent))
            if delta > 0.02 { count += 1 }
        }
    }
    return count
}

let app = Process()
defer { if app.isRunning { app.terminate(); app.waitUntilExit() } }
try require(CGPreflightScreenCaptureAccess() && CGPreflightPostEventAccess() && AXIsProcessTrusted(),
            "The hosted observer needs capture, pointer input, and accessibility")
app.executableURL = URL(fileURLWithPath: arguments[1])
app.environment = environment.merging([
    "ARCFORGE_PORTABLE_HOME": output.appendingPathComponent("settings").path,
]) { _, new in new }
try app.run()
let ax = AXUIElementCreateApplication(app.processIdentifier)
AXUIElementSetMessagingTimeout(ax, 0.7)
let window = try wait("ArcForge did not expose a main window") {
    attribute(ax, "AXMainWindow").map { $0 as! AXUIElement }
}
var desiredSize = CGSize(width: 900, height: 660)
var desiredOrigin = CGPoint(x: display.minX + 80, y: display.minY + 60)
try require(AXUIElementSetAttributeValue(window, "AXSize" as CFString, AXValueCreate(.cgSize, &desiredSize)!) == .success &&
            AXUIElementSetAttributeValue(window, "AXPosition" as CFString, AXValueCreate(.cgPoint, &desiredOrigin)!) == .success,
            "Could not place the archive window on the Retina display")
_ = NSRunningApplication(processIdentifier: app.processIdentifier)?.activate()
let frame = try wait("The captured window did not settle with keyboard focus") {
    guard NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
          let focused = attribute(ax, "AXFocusedWindow"), CFEqual(focused, window) else { return nil as CGRect? }
    return bounds(window).flatMap { display.contains($0.integral) && $0.size == desiredSize ? $0 : nil }
}
let point = CGPoint(x: frame.minX + 128, y: frame.minY + 320)
func checkInput() throws {
    var hit: AXUIElement?
    var owner: pid_t = 0
    try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier
                && bounds(window) == frame
                && AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(point.x), Float(point.y), &hit) == .success
                && hit != nil && AXUIElementGetPid(hit!, &owner) == .success && owner == app.processIdentifier,
                "The ArcForge Files input window moved or lost focus")
}
CGWarpMouseCursorPosition(point)
RunLoop.main.run(until: Date().addingTimeInterval(0.65))
try checkInput()
let before = try capture("01-files-at-rest", rect: frame)
let title = CGRect(x: 87, y: 29, width: 90, height: 18)
let body = CGRect(x: 44, y: 110, width: 130, height: 360)
var samples: [[String: Int]] = []
for (index, delta) in [(0, -117), (1, -21), (2, -13)] {
    try checkInput()
    guard let event = CGEvent(scrollWheelEvent2Source: nil, units: .pixel,
                              wheelCount: 1, wheel1: Int32(delta), wheel2: 0, wheel3: 0) else {
        throw ProbeFailure(description: "Could not create the precise scroll event")
    }
    event.location = point
    event.flags = []
    event.post(tap: .cghidEventTap)
    RunLoop.main.run(until: Date().addingTimeInterval(0.32))
    let scrolled = try capture("0\(index + 2)-files-scrolled", rect: frame)
    samples.append(try ["titlebar_changed_pixels": changedPixels(before, scrolled, in: title),
                        "list_changed_pixels": changedPixels(before, scrolled, in: body)])
}
try checkInput()
let visibleUnderlap = samples.contains {
    $0["titlebar_changed_pixels"]! > 32 && $0["list_changed_pixels"]! > 500
}
let report: [String: Any] = [
    "status": visibleUnderlap ? "verified" : "failed",
    "source_commit": environment["REPLAY_SOURCE"] ?? "",
    "appearance": environment["ARCFORGE_PROBE_APPEARANCE"] ?? "",
    "scale": screen.backingScaleFactor, "window_points": [frame.width, frame.height],
    "system_reduce_transparency": NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency,
    "os": ProcessInfo.processInfo.operatingSystemVersionString, "samples": samples,
]
let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
try bytes.write(to: output.appendingPathComponent("replay.json"))
try require(visibleUnderlap, "No Files ink was composed beneath the actual titlebar after scrolling")
