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

func pixelLuma(_ bitmap: NSBitmapImageRep, x: Int, y: Int) throws -> Double {
    guard let color = bitmap.colorAt(x: x, y: y)?.usingColorSpace(.sRGB) else {
        throw ProbeFailure(description: "Could not sample composed sRGB pixels")
    }
    return (0.2126 * color.redComponent + 0.7152 * color.greenComponent + 0.0722 * color.blueComponent) * 255
}

func median(_ samples: [Double]) -> Double { samples.sorted()[samples.count / 2] }

func luma(_ bitmap: NSBitmapImageRep, atX x: Double, y: Double) throws -> Double {
    let centerX = Int(Double(bitmap.pixelsWide) * x)
    let centerY = Int(Double(bitmap.pixelsHigh) * y)
    var pixels: [Double] = []
    for dx in stride(from: -6, to: 7, by: 3) {
        for dy in stride(from: -6, to: 7, by: 3) {
            pixels.append(try pixelLuma(bitmap, x: centerX + dx, y: centerY + dy))
        }
    }
    return median(pixels)
}

func largestEdgeChanges(bright: NSBitmapImageRep, dim: NSBitmapImageRep) throws -> [String: Double] {
    let width = bright.pixelsWide
    let height = bright.pixelsHigh
    try require(dim.pixelsWide == width && dim.pixelsHigh == height && width >= 1600 && height >= 1200,
                "The edge sweep needs matching 2× window images")
    // Sweep each row or column separately across the straight parts of the
    // window. This catches a single exposed pixel without including the area
    // outside AppKit's rounded window corners.
    let strips = [
        ("left", true, 3..<32, 110..<(height - 110)),
        ("right", true, (width - 32)..<(width - 3), 130..<(height - 110)),
        ("top", false, 3..<32, 110..<Int(Double(width) * 0.18)),
        ("bottom", false, (height - 32)..<(height - 3), 110..<Int(Double(width) * 0.18)),
    ]
    var result: [String: Double] = [:]
    for (name, vertical, cross, along) in strips {
        let changes = try cross.map { coordinate in
            try median(along.map { offset in
                let (x, y) = vertical ? (coordinate, offset) : (offset, coordinate)
                return abs(try pixelLuma(bright, x: x, y: y) - pixelLuma(dim, x: x, y: y))
            })
        }
        result[name] = changes.max()!
    }
    return result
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
            // A Command-modified click can move an inactive window without
            // activating it. Keep pointer input separate from the pane shortcuts.
            event.flags = []
            event.post(tap: .cghidEventTap)
            RunLoop.main.run(until: Date().addingTimeInterval(0.08))
        }
        _ = try wait("Clicking the control window did not deactivate ArcForge") {
            NSWorkspace.shared.frontmostApplication?.processIdentifier == backdrop.processIdentifier ? true : nil
        }
    }

    func requireOwnerFocus() throws {
        _ = try wait("The captured ArcForge window did not take keyboard focus") {
            guard let focused = attribute(ax, "AXFocusedWindow"), CFEqual(focused, window) else {
                return nil as Bool?
            }
            return true
        }
    }

    var activeImages: [String: NSBitmapImageRep] = [:]
    func collect(_ name: String, front: Process) throws {
        if front == application { try requireOwnerFocus() }
        RunLoop.main.run(until: Date().addingTimeInterval(0.45))
        let control = try capture(name + "-backdrop", rect: backdropRect)
        let bitmap = try capture(name, rect: frame)
        try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == front.processIdentifier,
                    "The foreground process changed during the composed capture")
        if front == application {
            try require(CFEqual(attribute(ax, "AXFocusedWindow") ?? ax, window),
                        "The captured window lost keyboard focus during the composed capture")
            if name == "light-active" || name == "dark-active" { activeImages[name] = bitmap }
        }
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
    func viewCommand(_ title: String) -> AXUIElement? {
        func find(_ node: AXUIElement, _ depth: Int) -> AXUIElement? {
            guard depth > 0 else { return nil }
            if attribute(node, "AXRole") as? String == "AXMenuItem"
                && attribute(node, "AXTitle") as? String == title {
                return node
            }
            let children = attribute(node, "AXChildren") as? [AXUIElement] ?? []
            return children.lazy.compactMap { find($0, depth - 1) }.first
        }
        guard let menuBar = attribute(ax, "AXMenuBar"),
              CFGetTypeID(menuBar) == AXUIElementGetTypeID() else { return nil }
        return find(menuBar as! AXUIElement, 7)
    }

    func changePane(key: CGKeyCode, before: String, after: String, scene: String) throws {
        try requireOwnerFocus()
        _ = try wait("View did not expose \(before)") { viewCommand(before) }
        for down in [true, false] {
            guard let event = CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: down) else {
                throw ProbeFailure(description: "Could not construct a pane keyboard event")
            }
            event.flags = .maskCommand
            event.post(tap: .cghidEventTap)
        }
        _ = try wait("View did not update to \(after)") { viewCommand(after) }
        try collect(scene, front: application)
    }

    try changePane(key: 11, before: "Hide Sidebar", after: "Show Sidebar", scene: "files-hidden")
    try changePane(key: 11, before: "Show Sidebar", after: "Hide Sidebar", scene: "files-restored")
    try changePane(key: 34, before: "Hide Inspector", after: "Show Inspector", scene: "inspector-hidden")
    try changePane(key: 34, before: "Show Inspector", after: "Hide Inspector", scene: "inspector-restored")

    let edgeChange = try largestEdgeChanges(bright: activeImages["light-active"]!, dim: activeImages["dark-active"]!)
    report["largest_edge_median_delta"] = edgeChange
    let measuredBackdropChange = frames["light-active"]!["backdrop"]! - frames["dark-active"]!["backdrop"]!
    // An exposed edge tracks the backing colors almost as strongly as the
    // desktop control. AppKit's shadow may vary while the backing remains
    // filled. In the inactive window it returns to the opaque archive color.
    for (edge, change) in edgeChange {
        try require(change < measuredBackdropChange * 0.5, "The \(edge) edge followed the desktop control")
    }
    for frame in ["light-inactive", "dark-inactive"] {
        let values = frames[frame]!
        for edge in ["files-left-edge", "files-top-edge", "files-bottom-edge"] {
            try require(abs(values[edge]! - values["archive"]!) < 4,
                        "The inactive \(edge) did not match the archive backing")
        }
    }
    for (pane, hidden, restored) in [("files", "files-hidden", "files-restored"),
                                     ("inspector", "inspector-hidden", "inspector-restored")] {
        try require(abs(frames[hidden]![pane]! - frames[hidden]!["archive"]!) < 4,
                    "The archive did not cover the hidden \(pane) pane")
        try require(abs(frames[restored]![pane]! - frames["dark-active"]![pane]!) < 3,
                    "The \(pane) pane did not return to its active material")
    }

    let bright = frames["light-active"]!
    let dim = frames["dark-active"]!
    try require(abs(bright["archive"]! - dim["archive"]!) < 4, "The table background changed with the backdrop")
    for pane in ["files", "inspector"] {
        try require(abs(bright[pane]! - dim[pane]!) > 3, "The \(pane) pane did not follow the backing colors")
        let focusDeltas = ["light", "dark"].map { color in
            abs(frames[color + "-active"]![pane]! - frames[color + "-inactive"]![pane]!)
        }
        let reactivated = frames["dark-reactivated"]![pane]!
        try require(focusDeltas.max()! > 2, "The \(pane) pane did not respond to deactivation on either backdrop")
        try require(abs(dim[pane]! - reactivated) < 3, "The \(pane) pane did not return to its active tint")
    }
    report["workspace_checks_passed"] = true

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
        _ = AXUIElementPerformAction(nativeWindow, kAXRaiseAction as CFString)
        _ = NSRunningApplication(processIdentifier: nativeControl.processIdentifier)?.activate()
        let titlebar = CGPoint(x: nativeFrame.midX, y: nativeFrame.minY + 12)
        CGWarpMouseCursorPosition(titlebar)
        for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
            guard let event = CGEvent(mouseEventSource: nil, mouseType: type,
                                      mouseCursorPosition: titlebar, mouseButton: .left) else {
                throw ProbeFailure(description: "Could not construct a pointer event for the plain AppKit window")
            }
            // A Command-modified click can move an inactive window without
            // activating it. Keep pointer input separate from the pane shortcuts.
            event.flags = []
            event.post(tap: .cghidEventTap)
            RunLoop.main.run(until: Date().addingTimeInterval(0.08))
        }
        _ = try wait("The plain AppKit effect did not receive focus") {
            guard NSWorkspace.shared.frontmostApplication?.processIdentifier == nativeControl.processIdentifier,
                  let focused = attribute(nativeAX, "AXFocusedWindow"), CFEqual(focused, nativeWindow) else {
                return nil as Bool?
            }
            return true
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
    for (workspace, control) in [
        ("light-active", "light-native-control"), ("dark-active", "dark-native-control"),
        ("light-inactive", "light-native-control-inactive"), ("dark-inactive", "dark-native-control-inactive"),
        ("dark-reactivated", "dark-native-control-reactivated"),
    ] {
        for pane in ["files", "inspector"] {
            let difference = abs(frames[workspace]![pane]! - frames[control]!["sidebar"]!)
            try require(difference < 3, "The \(pane) pane differs from the native reference in \(workspace)")
        }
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
