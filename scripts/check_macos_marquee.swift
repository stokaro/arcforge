import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

struct ProbeError: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func bounds(_ node: AXUIElement) -> CGRect? {
    guard let position = attribute(node, "AXPosition"), let size = attribute(node, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID() else {
        return nil
    }
    var origin = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &origin),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions) else { return nil }
    return CGRect(origin: origin, size: dimensions)
}

func probeDisplayID() -> CGDirectDisplayID {
    ProcessInfo.processInfo.environment["ARCFORGE_PROBE_DISPLAY_ID"].flatMap(UInt32.init) ?? CGMainDisplayID()
}

// Let NSWorkspace deliver changes to the foreground application during
// setup and between gestures. Never reactivate an app during a gesture.
func pause(_ seconds: Double) { RunLoop.main.run(until: Date().addingTimeInterval(seconds)) }

let fixtureRows = ProcessInfo.processInfo.environment["ARCFORGE_PROBE_ROWS"].flatMap(Int.init) ?? 100

struct Row {
    var index: Int
    var frame: CGRect
}

final class Scene {
    let app: Process
    let ax: AXUIElement
    let output: URL
    let display = CGDisplayBounds(probeDisplayID())
    var frame = CGRect.zero
    var windowID = kCGNullWindowID
    var window: AXUIElement?
    var pressedAt: CGPoint?
    var step = "prepare"
    var trace: [[String: Any]] = []

    init(_ app: Process, output: URL) {
        self.app = app
        self.output = output
        ax = AXUIElementCreateApplication(app.processIdentifier)
        AXUIElementSetMessagingTimeout(ax, 0.6)
    }

    func ownedWindow() -> (CGWindowID, CGRect)? {
        // The bundled app can own additional layer-zero surfaces. Identify
        // the one main window through both Accessibility and WindowServer.
        guard let main = attribute(ax, "AXMainWindow"), CFGetTypeID(main) == AXUIElementGetTypeID(),
              let expected = bounds(main as! AXUIElement),
              (attribute(main as! AXUIElement, "AXSheets") as? [AXUIElement] ?? []).isEmpty else { return nil }
        let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
            as? [[String: Any]] ?? []
        let only = all.filter {
            guard let geometry = $0[kCGWindowBounds as String] as? NSDictionary,
                  let rect = CGRect(dictionaryRepresentation: geometry) else { return false }
            return rect.integral == expected.integral
                && ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == app.processIdentifier
                && ($0[kCGWindowLayer as String] as? NSNumber)?.intValue == 0
                && (($0[kCGWindowAlpha as String] as? NSNumber)?.doubleValue ?? 0) >= 0.99
        }
        guard only.count == 1, let info = only.first,
              let id = (info[kCGWindowNumber as String] as? NSNumber)?.uint32Value,
              let dictionary = info[kCGWindowBounds as String] as? NSDictionary,
              let rect = CGRect(dictionaryRepresentation: dictionary) else { return nil }
        return (id, rect)
    }

    func prepare() throws {
        let deadline = Date().addingTimeInterval(10)
        while Date() < deadline && app.isRunning {
            if NSWorkspace.shared.frontmostApplication?.processIdentifier != app.processIdentifier {
                _ = NSRunningApplication(processIdentifier: app.processIdentifier)?.activate()
            }
            if let candidate = attribute(ax, "AXMainWindow"), CFGetTypeID(candidate) == AXUIElementGetTypeID(),
               let (_, rect) = ownedWindow(), rect.width >= 900, rect.height >= 440,
               NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
               (attribute(candidate as! AXUIElement, "AXTitle") as? String)?.contains("marquee-demo.zip") == true {
                window = (candidate as! AXUIElement)
                break
            }
            pause(0.10)
        }
        guard let window else { throw ProbeError("ArcForge did not expose one visible main window") }
        _ = NSRunningApplication(processIdentifier: app.processIdentifier)?.activate()
        pause(1)
        var size = CGSize(width: min(1120, display.width - 80), height: min(700, display.height - 140))
        guard size.width >= 900, size.height >= 440 else { throw ProbeError("The desktop is too small") }
        var origin = CGPoint(x: display.midX - size.width / 2, y: display.midY - size.height / 2)
        guard let position = AXValueCreate(.cgPoint, &origin), let dimensions = AXValueCreate(.cgSize, &size),
              AXUIElementSetAttributeValue(window, "AXPosition" as CFString, position) == .success else {
            throw ProbeError("Accessibility could not move the ArcForge probe window")
        }
        pause(0.5)
        guard AXUIElementSetAttributeValue(window, "AXSize" as CFString, dimensions) == .success,
              AXUIElementSetAttributeValue(window, "AXPosition" as CFString, position) == .success else {
            throw ProbeError("Accessibility could not center the ArcForge probe window")
        }
        for _ in 0..<4 {
            pause(0.85)
            if let (_, rect) = ownedWindow(), rect.size == size && display.insetBy(dx: 4, dy: 35).contains(rect) { break }
            guard AXUIElementSetAttributeValue(window, "AXSize" as CFString, dimensions) == .success,
                  AXUIElementSetAttributeValue(window, "AXPosition" as CFString, position) == .success else {
                throw ProbeError("Could not place the loaded document")
            }
        }
        pause(0.4)
        guard let (id, rect) = ownedWindow(), rect.size == size, display.insetBy(dx: 4, dy: 35).contains(rect) else {
            throw ProbeError("No verified vertical pointer travel at \(String(describing: ownedWindow()?.1))")
        }
        windowID = id
        frame = rect
        try checkWindow()
    }

    func checkWindow() throws {
        guard app.isRunning, NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
              let (id, rect) = ownedWindow(), id == windowID, rect == frame else {
            throw ProbeError("Foreground \(NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier), expected \(frame), saw \(String(describing: ownedWindow()?.1))")
        }
    }

    func rows() -> [Row] {
        guard let window else { return [] }
        var queue = [window]
        var found: [Int: Row] = [:]
        var cursor = 0
        while cursor < min(1000, queue.count) {
            let node = queue[cursor]
            cursor += 1
            if attribute(node, "AXRole") as? String == "AXRow" {
                let labels = ["AXTitle", "AXDescription", "AXValue"].compactMap { attribute(node, $0) as? String }
                for label in labels where label.hasPrefix("entry-") && label.hasSuffix(".txt") {
                    if let index = Int(label.dropFirst(6).dropLast(4)), let rect = bounds(node),
                       frame.contains(CGPoint(x: rect.midX, y: rect.midY)), rect.height > 8 {
                        found[index] = Row(index: index, frame: rect)
                    }
                    break
                }
            }
            if let children = attribute(node, "AXChildren") as? [AXUIElement] { queue.append(contentsOf: children) }
        }
        return found.values.sorted { $0.index < $1.index }
    }

    func waitRows(_ reason: String, matching: ([Row]) -> Bool) throws -> [Row] {
        let deadline = Date().addingTimeInterval(7)
        var last: [Row] = []
        while Date() < deadline {
            try checkWindow()
            last = rows()
            if matching(last) { return last }
            pause(0.08)
        }
        throw ProbeError("\(reason). Last AX rows: \(last.map(\.index))")
    }

    func post(_ type: CGEventType, _ point: CGPoint) throws {
        guard display.contains(point),
              let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left) else {
            throw ProbeError("Could not construct a Quartz mouse event on the main display")
        }
        event.flags = []
        event.setIntegerValueField(.mouseEventClickState, value: 1)
        event.post(tap: .cghidEventTap)
        pressedAt = type == .leftMouseUp || type == .mouseMoved ? nil : point
    }

    func checkPointer(at point: CGPoint) throws {
        guard let actual = CGEvent(source: nil)?.location, hypot(point.x - actual.x, point.y - actual.y) <= 2 else {
            throw ProbeError("The WindowServer pointer did not reach the requested point")
        }
    }

    func captureFile(_ name: String, keep: Bool) throws -> URL {
        try checkWindow()
        let file = output.appendingPathComponent(keep ? name + ".png" : "sampling/frame.png")
        if !keep && FileManager.default.fileExists(atPath: file.path) { try FileManager.default.removeItem(at: file) }
        let command = Process()
        command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        command.arguments = ["-x", "-o", "-l", String(windowID), file.path]
        try command.run()
        let deadline = Date().addingTimeInterval(2.5)
        while command.isRunning && Date() < deadline { pause(0.015) }
        if command.isRunning {
            command.terminate()
            throw ProbeError("The native window capture timed out")
        }
        guard command.terminationStatus == 0 else { throw ProbeError("The native window capture failed") }
        return file
    }

    func selectedRows(in file: URL, geometry: [Row]) throws -> [Int] {
        guard let bitmap = NSBitmapImageRep(data: try Data(contentsOf: file)) else {
            throw ProbeError("Could not read native window pixels")
        }
        let scaleX = Double(bitmap.pixelsWide) / frame.width
        let scaleY = Double(bitmap.pixelsHigh) / frame.height
        guard abs(scaleX - scaleY) < 0.01, (0.99...2.01).contains(scaleX) else {
            throw ProbeError("The capture does not match the observed window scale")
        }
        // AX provides row labels and geometry. AccessKit's macOS AXRow mapping
        // does not expose AXSelected, so read the focused blue strip from the
        // composed pixels in the fixture's blank margin before the file icon.
        return geometry.filter { row in
            let y = Int((row.frame.midY - frame.minY) * scaleY)
            let blues = [4.0, 7.0, 10.0, 13.0].filter { margin in
                let x = Int((row.frame.minX + margin - frame.minX) * scaleX)
                guard (0..<bitmap.pixelsWide).contains(x), (0..<bitmap.pixelsHigh).contains(y),
                      let color = bitmap.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB) else { return false }
                return color.blueComponent - color.redComponent > 0.35
                    && color.blueComponent - color.greenComponent > 0.20
            }
            return blues.count >= 3
        }.map(\.index)
    }

    // The native status line counts the entire selection. The table only
    // exposes the rows in and immediately around the viewport.
    func selectionCount() throws -> Int {
        guard let window else { throw ProbeError("No window for the selection count") }
        for node in attribute(window, "AXChildren") as? [AXUIElement] ?? []
            where attribute(node, "AXRole") as? String == "AXStaticText" {
            for key in ["AXValue", "AXTitle", "AXDescription"] {
                guard let text = attribute(node, key) as? String,
                      let count = Int(text.prefix(while: \.isNumber)),
                      text.hasPrefix("\(count) selected · ") else { continue }
                return count
            }
        }
        throw ProbeError("Missing the native selection count")
    }

    @discardableResult
    func capture(_ name: String, _ reading: [Row], keep: Bool = true) throws -> [Int] {
        let selected = try selectedRows(in: captureFile(name, keep: keep), geometry: reading)
        if keep {
            let pointer = CGEvent(source: nil)?.location ?? .zero
            trace.append(["stage": name, "visible_rows_before_frame": reading.map(\.index),
                          "visible_rows_after_frame": rows().map(\.index),
                          "selected_pixels_at_before_row_centers": selected, "pointer": [pointer.x, pointer.y],
                          "window_bounds": [frame.minX, frame.minY, frame.width, frame.height]])
        }
        return selected
    }

    // M11 starts the reverse gesture near the bottom of the archive.
    // The distance traveled on the way down depends on frame delivery.
    // Scrolling only after the stability check keeps both tests independent.
    func scrollToBottom(_ released: [Row]) throws -> [Row] {
        step = "prepare-up"
        let row = released[released.count / 2].frame
        let point = CGPoint(x: row.midX, y: row.midY)
        try checkWindow()
        try post(.mouseMoved, point)
        pause(0.2)
        let count = try selectionCount()
        for _ in 0..<20 {
            try checkWindow()
            try checkPointer(at: point)
            guard let wheel = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1,
                                      wheel1: -400, wheel2: 0, wheel3: 0) else {
                throw ProbeError("Could not scroll to the last row")
            }
            wheel.location = point
            wheel.post(tap: .cghidEventTap)
            pause(0.18)
            if rows().last?.index == fixtureRows - 1 { break }
        }
        pause(0.5)
        let bottom = try waitRows("Missing the end of the Outline before the upward drag") {
            $0.count >= 12 && $0.last?.index == fixtureRows - 1
        }
        guard try selectionCount() == count else { throw ProbeError("Scrolling changed the selection") }
        return bottom
    }

    func drag(_ initial: [Row], down: Bool) throws -> [Row] {
        let name = down ? "down" : "up"
        step = name + "-in-list"
        // The last AX rows include clipped padding and the horizontal bar
        // overlays the bottom of the table. Start clear of that hit area.
        let start = initial[down ? 1 : initial.count - 5]
        let end = initial[down ? initial.count / 2 : initial.count / 2 - 1]
        let press = CGPoint(x: start.frame.midX, y: start.frame.midY)
        try post(.mouseMoved, press)
        pause(0.12)
        try checkPointer(at: press)
        try checkWindow()
        var hit: AXUIElement?
        var hitPID: pid_t = 0
        guard AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(press.x), Float(press.y), &hit) == .success,
              let hit, AXUIElementGetPid(hit, &hitPID) == .success, hitPID == app.processIdentifier else {
            throw ProbeError("Accessibility hit testing did not confirm ArcForge at the starting row")
        }
        try post(.leftMouseDown, press)
        defer { if let point = pressedAt { try? post(.leftMouseUp, point) } }
        pause(0.08)
        let middle = CGPoint(x: press.x + 18, y: end.frame.midY)
        try post(.leftMouseDragged, middle)
        let expected = Array(min(start.index, end.index)...max(start.index, end.index))
        let deadline = Date().addingTimeInterval(5)
        var inside: [Row] = []
        while Date() < deadline {
            inside = rows()
            if try capture("sampling", inside, keep: false) == expected { break }
            pause(0.08)
        }
        guard try capture(name + "-01-in-list", inside) == expected,
              try selectionCount() == expected.count else {
            throw ProbeError("The in-list rectangle did not select the rows between the pressed and dragged points")
        }
        trace[trace.count - 1]["selected_count"] = expected.count
        step = name + "-held-outside"
        let outside = CGPoint(x: middle.x, y: down ? frame.maxY + 18 : frame.minY - 18)
        guard !frame.contains(outside) else { throw ProbeError("The test point is still within the native window") }
        try post(.leftMouseDragged, outside)
        // Avoid accessibility queries while the list is moving. Walking the
        // virtual rows is slower than the drag and can reach the end before
        // we release the button, hiding a failure to stop on mouse-up.
        let outsideStart = ProcessInfo.processInfo.systemUptime
        pause(down ? 2.22 : 1.66)
        let startingRow = inside[0].index
        try checkPointer(at: outside)
        let held = try captureFile(name + "-02-outside-window", keep: true)
        try checkPointer(at: outside)
        step = name + "-released-outside"
        try post(.leftMouseUp, outside)
        let hold = ProcessInfo.processInfo.systemUptime - outsideStart
        let heldSelectedCount = try selectedRows(in: held, geometry: inside).count
        trace.append(["stage": name + "-02-outside-window",
                      "counter_used_row_positions_only": true, "selected_pixel_bands": heldSelectedCount,
                      "pointer": [outside.x, outside.y], "button_held_seconds": hold,
                      "window_bounds": [frame.minX, frame.minY, frame.width, frame.height]])
        guard heldSelectedCount >= 3 else { throw ProbeError("The rendered selection was lost while the pointer was outside") }
        pause(0.18)
        let released = rows()
        let selected = try capture(name + "-03-released", released)
        guard let first = released.first, let last = released.last, selected.count >= 3,
              down ? last.index < fixtureRows - 2 : first.index > 1 else {
            throw ProbeError("Selection was lost or reached the end before release could be verified")
        }
        let scroll = down ? first.index - startingRow : startingRow - first.index
        guard scroll >= initial.count else {
            throw ProbeError("The pointer was outside for \(hold) seconds and scrolled \(scroll) rows, fewer than the \(initial.count) in one viewport")
        }
        let count = try selectionCount()
        // A partly clipped row can still be selected beyond the last
        // accessible row center. Include the anchor even after it scrolls out.
        let span = abs((down ? last.index : first.index) - start.index) + 1
        guard (span...span + 1).contains(count), count > selected.count else {
            throw ProbeError("The count \(count) does not cover the selection from entry \(start.index) to the edge")
        }
        trace[trace.count - 1]["selected_count"] = count
        let began = ProcessInfo.processInfo.systemUptime
        var samples = 0
        repeat {
            pause(0.22)
            try checkWindow()
            try checkPointer(at: outside)
            let later = rows()
            guard later.map(\.index) == released.map(\.index), try selectionCount() == count,
                  try capture("sampling", later, keep: false) == selected else {
                throw ProbeError("Selection or scrolling continued after mouse-up outside the window")
            }
            samples += 1
        } while samples < 3 || ProcessInfo.processInfo.systemUptime - began < 2
        try checkPointer(at: outside)
        trace.append(["stage": name + "-04-stable", "samples": samples, "count": count,
                      "stable_seconds": ProcessInfo.processInfo.systemUptime - began,
                      "pointer": [outside.x, outside.y]])
        return released
    }
}

let env = ProcessInfo.processInfo.environment
let args = CommandLine.arguments
func disposableGuest() -> Bool {
    guard env["ARCFORGE_DISPOSABLE_MAC"] == "1" else { return false }
    var virtual: Int32 = 0
    var size = MemoryLayout<Int32>.size
    guard sysctlbyname("kern.hv_vmm_present", &virtual, &size, nil, 0) == 0, virtual == 1 else { return false }
    var model = [CChar](repeating: 0, count: 128)
    size = model.count
    return sysctlbyname("hw.model", &model, &size, nil, 0) == 0 && model.starts(with: "VirtualMac".utf8CString.dropLast())
}
let hosted = env["GITHUB_ACTIONS"] == "true" && env["RUNNER_ENVIRONMENT"] == "github-hosted"
guard args.count == 3, hosted || disposableGuest() else {
    fputs("Use a hosted runner or a dedicated disposable Mac with APPLICATION OUTPUT arguments.\n", stderr)
    exit(2)
}
let output = URL(fileURLWithPath: args[2], isDirectory: true)
var report: [String: Any] = ["harness_commit": env["GITHUB_SHA"] ?? "unknown",
    "bundle_source_commit": env["PRODUCT_SOURCE"] ?? "unknown",
    "reduce_motion": NSWorkspace.shared.accessibilityDisplayShouldReduceMotion,
    "display_id": Int(probeDisplayID()),
    "backing_scale": NSScreen.screens.first {
        ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value == probeDisplayID()
    }?.backingScaleFactor ?? 0,
    "fixture_sha256": env["ARCFORGE_FIXTURE_SHA256"] ?? "unknown",
    "os_version": ProcessInfo.processInfo.operatingSystemVersionString,
    "permissions": ["accessibility": AXIsProcessTrusted(), "quartz_post": CGPreflightPostEventAccess(),
                    "screen_capture": CGPreflightScreenCaptureAccess()]]
let app = Process()
var scene: Scene?
do {
    guard AXIsProcessTrusted(), CGPreflightPostEventAccess(), CGPreflightScreenCaptureAccess() else {
        throw ProbeError("The isolated runner lacks native desktop observation or input access")
    }
    let settings = output.appendingPathComponent("settings", isDirectory: true)
    try FileManager.default.createDirectory(at: settings, withIntermediateDirectories: false)
    try FileManager.default.createDirectory(at: output.appendingPathComponent("sampling"), withIntermediateDirectories: false)
    try Data("{\"appearance\":\"light\"}".utf8).write(to: settings.appendingPathComponent("settings.json"))
    app.executableURL = URL(fileURLWithPath: args[1])
    app.arguments = [output.appendingPathComponent("marquee-demo.zip").path]
    app.environment = env.merging(["ARCFORGE_PORTABLE_HOME": settings.path]) { _, new in new }
    try app.run()
    let check = Scene(app, output: output)
    scene = check
    try check.prepare()
    let initial = try check.waitRows("The first visible Outline rows did not load") { rows in
        rows.first?.index == 0 && rows.count >= 12
    }
    guard try check.capture("00-initial", initial).isEmpty else {
        throw ProbeError("The initial archive was not unselected")
    }
    let down = try check.drag(initial, down: true)
    let bottom = try check.scrollToBottom(down)
    _ = try check.drag(bottom, down: false)
    report["status"] = "captured"
} catch {
    report["status"] = "failed"
    report["reason"] = String(describing: error)
    report["stage"] = scene?.step ?? "setup"
    if let scene, scene.windowID != kCGNullWindowID { _ = try? scene.capture("unexpected", scene.rows()) }
    fputs("\(error)\n", stderr)
}
if let scene {
    report["window_points"] = [scene.frame.width, scene.frame.height]
    report["display_origin_points"] = [scene.display.minX, scene.display.minY]
    report["display_points"] = [scene.display.width, scene.display.height]
    report["trace"] = scene.trace
}
if app.isRunning { app.terminate(); app.waitUntilExit() }
let data = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
try data.write(to: output.appendingPathComponent("marquee.json"))
exit(report["status"] as? String == "captured" ? 0 : 1)
