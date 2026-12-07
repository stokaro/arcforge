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
let request = output.appendingPathComponent("backdrop-request")
let ready = output.appendingPathComponent("backdrop-ready")
let arguments = CommandLine.arguments
let displayID = CGDirectDisplayID(environment["ARCFORGE_PROBE_DISPLAY_ID"] ?? "") ?? 0
let display = CGDisplayBounds(displayID)
let screen = try wait("The configured Retina screen was unavailable") {
    NSScreen.screens.first { screen in
        (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value == displayID
    }
}
try require(screen.backingScaleFactor == 2, "The target screen must render at 2×")

if arguments[1] == "--backdrop" {
    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    let background = NSWindow(contentRect: screen.frame, styleMask: .borderless, backing: .buffered, defer: false)
    background.hasShadow = false
    background.isOpaque = true
    background.level = NSWindow.Level(rawValue: NSWindow.Level.normal.rawValue - 1)
    background.setFrame(screen.frame, display: true)
    background.backgroundColor = NSColor(srgbRed: 0.94, green: 0.94, blue: 0.94, alpha: 1)
    background.orderFrontRegardless()

    let focusFrame = CGRect(x: screen.frame.maxX - 240, y: screen.frame.minY + 100, width: 130, height: 70)
    let focusWindow = NSWindow(contentRect: focusFrame, styleMask: [.titled], backing: .buffered, defer: false)
    focusWindow.title = "Material control"
    focusWindow.makeKeyAndOrderFront(nil)
    app.activate()

    let timer = Timer.scheduledTimer(withTimeInterval: 0.08, repeats: true) { _ in
        guard let value = try? String(contentsOf: request, encoding: .utf8),
              value != (try? String(contentsOf: ready, encoding: .utf8)) else { return }
        let level: CGFloat = value == "light" ? 0.94 : 0.10
        MainActor.assumeIsolated {
            background.backgroundColor = NSColor(srgbRed: level, green: level, blue: level, alpha: 1)
            background.display()
        }
        try? value.write(to: ready, atomically: true, encoding: .utf8)
    }
    withExtendedLifetime((background, focusWindow, timer)) { app.run() }
    exit(0)
}

if arguments[1] == "--native-material-control" {
    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 440, height: 360),
                          styleMask: [.titled, .closable, .fullSizeContentView],
                          backing: .buffered, defer: false)
    window.title = "Native sidebar material"
    window.titlebarAppearsTransparent = true
    window.isOpaque = false
    window.backgroundColor = .clear
    let appearance: NSAppearance.Name = environment["ARCFORGE_PROBE_APPEARANCE"] == "dark" ? .darkAqua : .aqua
    window.appearance = NSAppearance(named: appearance)
    let effect = NSVisualEffectView()
    effect.material = .sidebar
    effect.blendingMode = .behindWindow
    effect.state = .followsWindowActiveState
    window.contentView = effect
    window.makeKeyAndOrderFront(nil)
    app.activate()
    withExtendedLifetime(window) { app.run() }
    exit(0)
}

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

func luma(_ bitmap: NSBitmapImageRep, atX x: Double, y: Double) throws -> Double {
    let centerX = Int(Double(bitmap.pixelsWide) * x)
    let centerY = Int(Double(bitmap.pixelsHigh) * y)
    var pixels: [Double] = []
    for dx in stride(from: -6, to: 7, by: 3) {
        for dy in stride(from: -6, to: 7, by: 3) {
            guard let color = bitmap.colorAt(x: centerX + dx, y: centerY + dy)?.usingColorSpace(.sRGB) else {
                throw ProbeFailure(description: "Could not sample composed sRGB pixels")
            }
            pixels.append((0.2126 * color.redComponent + 0.7152 * color.greenComponent + 0.0722 * color.blueComponent) * 255)
        }
    }
    return pixels.sorted()[pixels.count / 2]
}

let backdrop = Process()
let application = Process()
let nativeControl = Process()
var report: [String: Any] = ["status": "failed", "source_commit": environment["REPLAY_SOURCE"] ?? "",
                             "appearance": environment["ARCFORGE_PROBE_APPEARANCE"] ?? "",
                             "backing_scale": screen.backingScaleFactor,
                             "os": ProcessInfo.processInfo.operatingSystemVersionString]
var frames: [String: [String: Double]] = [:]
var failure: String?
do {
    try require(CGPreflightScreenCaptureAccess() && CGPreflightPostEventAccess() && AXIsProcessTrusted(),
                "The hosted observer needs capture, pointer input, and accessibility")
    try require(!NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency, "The host must allow translucent materials")
    try "light".write(to: request, atomically: true, encoding: .utf8)
    backdrop.executableURL = URL(fileURLWithPath: arguments[0])
    backdrop.arguments = ["--backdrop", output.path]
    try backdrop.run()
    _ = try wait("The backdrop did not report readiness") {
        (try? String(contentsOf: ready, encoding: .utf8)) == "light" ? true : nil
    }
    application.executableURL = URL(fileURLWithPath: arguments[1])
    application.environment = environment.merging([
        "ARCFORGE_PORTABLE_HOME": output.appendingPathComponent("settings").path,
    ]) { _, new in new }
    try application.run()
    let ax = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(ax, 0.7)
    let window = try wait("ArcForge did not expose a main window") {
        attribute(ax, "AXMainWindow").map { $0 as! AXUIElement }
    }
    var desiredSize = CGSize(width: 900, height: 660)
    var desiredOrigin = CGPoint(x: display.minX + 80, y: display.minY + 60)
    try require(AXUIElementSetAttributeValue(window, "AXSize" as CFString, AXValueCreate(.cgSize, &desiredSize)!) == .success &&
                AXUIElementSetAttributeValue(window, "AXPosition" as CFString, AXValueCreate(.cgPoint, &desiredOrigin)!) == .success,
                "Could not place the archive window on the Retina display")
    let frame = try wait("The archive window did not settle on the Retina display") {
        bounds(window).flatMap { display.contains($0.integral) && $0.size == desiredSize ? $0 : nil }
    }
    report["window_points"] = [frame.width, frame.height]
    let backdropRect = CGRect(x: frame.maxX + 42, y: frame.midY, width: 24, height: 24)
    try require(display.contains(backdropRect), "The background control patch is outside the display")

    func activate(_ process: Process) throws {
        _ = NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
        _ = try wait("The intended process did not take foreground focus") {
            NSWorkspace.shared.frontmostApplication?.processIdentifier == process.processIdentifier ? true : nil
        }
    }

    func focusBackdrop(outside subjectFrame: CGRect) throws {
        let owner = AXUIElementCreateApplication(backdrop.processIdentifier)
        AXUIElementSetMessagingTimeout(owner, 0.7)
        let controlWindow = try wait("The backdrop did not expose its activation window") {
            let windows = attribute(owner, "AXWindows") as? [AXUIElement] ?? []
            return windows.first { attribute($0, "AXTitle") as? String == "Material control" }
        }
        var location = CGPoint(x: display.maxX - 185, y: display.minY + 120)
        try require(AXUIElementSetAttributeValue(controlWindow, "AXPosition" as CFString,
                                                AXValueCreate(.cgPoint, &location)!) == .success,
                    "Could not move the activation window onto the Retina display")
        let control = try wait("The activation window must stay outside the ArcForge capture") {
            guard let actual = bounds(controlWindow) else { return nil as CGRect? }
            report["activation_window_points"] = [actual.minX, actual.minY, actual.width, actual.height]
            return display.contains(actual) && !subjectFrame.intersects(actual) ? actual : nil
        }
        let point = CGPoint(x: control.midX, y: control.midY)
        CGWarpMouseCursorPosition(point)
        for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
            guard let event = CGEvent(mouseEventSource: nil, mouseType: type,
                                      mouseCursorPosition: point, mouseButton: .left) else {
                throw ProbeFailure(description: "Could not construct a pointer event for the backdrop window")
            }
            event.post(tap: .cghidEventTap)
            RunLoop.main.run(until: Date().addingTimeInterval(0.08))
        }
        _ = try wait("Clicking the control window did not deactivate ArcForge") {
            NSWorkspace.shared.frontmostApplication?.processIdentifier == backdrop.processIdentifier ? true : nil
        }
    }

    func collect(_ name: String, front: Process) throws {
        RunLoop.main.run(until: Date().addingTimeInterval(0.45))
        let control = try capture(name + "-backdrop", rect: backdropRect)
        let bitmap = try capture(name, rect: frame)
        try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == front.processIdentifier,
                    "The foreground process changed during the composed capture")
        frames[name] = try ["backdrop": luma(control, atX: 0.5, y: 0.5),
                            "files": luma(bitmap, atX: 0.092, y: 0.65),
                            "files-left-edge": luma(bitmap, atX: 0.005, y: 0.65),
                            "files-top-edge": luma(bitmap, atX: 0.12, y: 0.008),
                            "files-bottom-edge": luma(bitmap, atX: 0.12, y: 0.995),
                            "archive": luma(bitmap, atX: 0.48, y: 0.74),
                            "inspector": luma(bitmap, atX: 0.84, y: 0.65)]
    }

    for color in ["light", "dark"] {
        try color.write(to: request, atomically: true, encoding: .utf8)
        _ = try wait("The backdrop did not update to \(color)") {
            (try? String(contentsOf: ready, encoding: .utf8)) == color ? true : nil
        }
        try activate(application)
        try collect(color + "-active", front: application)
        try focusBackdrop(outside: frame)
        try collect(color + "-inactive", front: backdrop)
    }
    try activate(application)
    try collect("dark-reactivated", front: application)
    try require(frames["light-active"]!["backdrop"]! > 210 && frames["dark-active"]!["backdrop"]! < 55,
                "The visual control did not switch from the light to the dark backdrop")
    for backdrop in ["light", "dark"] {
        let active = frames[backdrop + "-active"]!
        let inactive = frames[backdrop + "-inactive"]!
        try require(abs(active["backdrop"]! - inactive["backdrop"]!) < 3,
                    "The background changed when focus switched")
    }
    // Check whether the same WindowServer session composes an unmodified AppKit
    // effect. A flat ArcForge sample alone cannot attribute the flat material.
    application.terminate()
    application.waitUntilExit()
    nativeControl.executableURL = URL(fileURLWithPath: arguments[0])
    nativeControl.arguments = ["--native-material-control", output.path]
    try nativeControl.run()
    let nativeAX = AXUIElementCreateApplication(nativeControl.processIdentifier)
    AXUIElementSetMessagingTimeout(nativeAX, 0.7)
    let nativeWindow = try wait("The plain AppKit effect did not open a window") {
        let windows = attribute(nativeAX, "AXWindows") as? [AXUIElement] ?? []
        return windows.first { attribute($0, "AXTitle") as? String == "Native sidebar material" }
    }
    var nativePosition = CGPoint(x: display.minX + 80, y: display.minY + 120)
    try require(AXUIElementSetAttributeValue(nativeWindow, "AXPosition" as CFString,
                                            AXValueCreate(.cgPoint, &nativePosition)!) == .success,
                "Could not put the plain AppKit effect on the Retina display")
    let nativeFrame = try wait("The plain AppKit effect window did not fit on the Retina display") {
        bounds(nativeWindow).flatMap { display.contains($0) ? $0 : nil }
    }
    func focusNativeControl() throws {
        let titlebar = CGPoint(x: nativeFrame.midX, y: nativeFrame.minY + 10)
        CGWarpMouseCursorPosition(titlebar)
        for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
            guard let event = CGEvent(mouseEventSource: nil, mouseType: type,
                                      mouseCursorPosition: titlebar, mouseButton: .left) else {
                throw ProbeFailure(description: "Could not construct a pointer event for the plain AppKit window")
            }
            event.post(tap: .cghidEventTap)
            RunLoop.main.run(until: Date().addingTimeInterval(0.08))
        }
        _ = try wait("The plain AppKit effect did not receive focus") {
            NSWorkspace.shared.frontmostApplication?.processIdentifier == nativeControl.processIdentifier ? true : nil
        }
    }
    func collectNative(_ name: String, front: Process) throws {
        RunLoop.main.run(until: Date().addingTimeInterval(0.45))
        let control = try capture(name, rect: nativeFrame)
        let background = try capture(name + "-backdrop", rect: backdropRect)
        try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == front.processIdentifier,
                    "The foreground process changed during the native control capture")
        frames[name] = try ["sidebar": luma(control, atX: 0.5, y: 0.65),
                            "backdrop": luma(background, atX: 0.5, y: 0.5)]
    }
    for color in ["light", "dark"] {
        try color.write(to: request, atomically: true, encoding: .utf8)
        _ = try wait("The backdrop did not update for the AppKit control") {
            (try? String(contentsOf: ready, encoding: .utf8)) == color ? true : nil
        }
        try focusNativeControl()
        try collectNative(color + "-native-control", front: nativeControl)
        try focusBackdrop(outside: nativeFrame)
        try collectNative(color + "-native-control-inactive", front: backdrop)
    }
    try focusNativeControl()
    try collectNative("dark-native-control-reactivated", front: nativeControl)
    let controlBright = frames["light-native-control"]!
    let controlDim = frames["dark-native-control"]!
    try require(controlBright["backdrop"]! > 210 && controlDim["backdrop"]! < 55,
                "The visual control did not change the backdrop of the plain AppKit effect")
    try require(abs(controlBright["sidebar"]! - controlDim["sidebar"]!) > 3,
                "The unmodified AppKit material did not respond to the backing colors on this host")
    let nativeFocusDeltas = ["light", "dark"].map { color in
        abs(frames[color + "-native-control"]!["sidebar"]! - frames[color + "-native-control-inactive"]!["sidebar"]!)
    }
    try require(nativeFocusDeltas.max()! > 2, "The native material did not respond to deactivation on either backdrop")
    try require(abs(controlDim["sidebar"]! - frames["dark-native-control-reactivated"]!["sidebar"]!) < 3,
                "The native material did not recover its active tint")
    let bright = frames["light-active"]!
    let dim = frames["dark-active"]!
    try require(abs(bright["archive"]! - dim["archive"]!) < 4, "The table background changed with the backdrop")
    for edge in ["files-left-edge", "files-top-edge", "files-bottom-edge"] {
        try require(abs(bright[edge]! - dim[edge]!) < 4, "The \(edge) still exposed the backdrop")
    }
    for pane in ["files", "inspector"] {
        try require(abs(bright[pane]! - dim[pane]!) > 3, "The \(pane) pane did not follow the backing colors")
        let focusDeltas = ["light", "dark"].map { color in
            abs(frames[color + "-active"]![pane]! - frames[color + "-inactive"]![pane]!)
        }
        let reactivated = frames["dark-reactivated"]![pane]!
        try require(focusDeltas.max()! > 2, "The \(pane) pane did not respond to deactivation on either backdrop")
        try require(abs(dim[pane]! - reactivated) < 3, "The \(pane) pane did not return to its active tint")
    }
    report["status"] = "passed"
} catch {
    failure = String(describing: error)
    report["reason"] = failure
}
for process in [application, nativeControl, backdrop] where process.isRunning {
    process.terminate()
    process.waitUntilExit()
}
report["sampled_luma"] = frames
let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
try bytes.write(to: output.appendingPathComponent("replay.json"))
if let failure { fputs(failure + "\n", stderr); exit(1) }
