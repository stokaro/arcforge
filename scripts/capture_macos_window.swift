// Actual macOS window evidence, including native chrome or an owned native panel.
// This tool never requests or changes screen-recording permission. Workspace
// client pixels are separate; the Open-panel scene requires a real OS capture.
import AppKit
import ApplicationServices
import CoreGraphics
import Darwin
import Foundation
import Vision

func output(_ value: [String: Any]) {
    let bytes = try! JSONSerialization.data(withJSONObject: value, options: [.prettyPrinted, .sortedKeys])
    FileHandle.standardOutput.write(bytes)
    FileHandle.standardOutput.write(Data([10]))
}

func modeDescription(_ mode: CGDisplayMode) -> [String: Any] {
    return [
        "mode_id": mode.ioDisplayModeID,
        "width": mode.width,
        "height": mode.height,
        "pixel_width": mode.pixelWidth,
        "pixel_height": mode.pixelHeight,
        "refresh_hz": mode.refreshRate,
        "usable_for_desktop": mode.isUsableForDesktopGUI(),
    ]
}

func displayBounds(_ display: CGDirectDisplayID) -> [Double] {
    let bounds = CGDisplayBounds(display)
    return [Double(bounds.origin.x), Double(bounds.origin.y), Double(bounds.width), Double(bounds.height)]
}

func describeDesktop() {
    let display = CGMainDisplayID()
    guard let mode = CGDisplayCopyDisplayMode(display) else {
        output(["status": "unavailable", "reason": "CoreGraphics did not report the current display mode"])
        return
    }
    output([
        "status": "observed",
        "process_id": ProcessInfo.processInfo.processIdentifier,
        "display_id": display,
        "mode": modeDescription(mode),
        "bounds": displayBounds(display),
        "can_post_quartz_events": CGPreflightPostEventAccess(),
    ])
}

func fitDesktop() {
    guard ProcessInfo.processInfo.environment["GITHUB_ACTIONS"] == "true" else {
        output(["status": "not-requested", "reason": "mode selection is restricted to ephemeral CI"])
        return
    }
    let display = CGMainDisplayID()
    guard let before = CGDisplayCopyDisplayMode(display),
          let modes = CGDisplayCopyAllDisplayModes(display, nil) as? [CGDisplayMode] else {
        output(["status": "unavailable", "reason": "CoreGraphics did not return display modes"])
        return
    }
    var report: [String: Any] = [
        "api": "CGDisplayCopyAllDisplayModes + CGConfigureDisplayWithDisplayMode + CGCompleteDisplayConfiguration",
        "requested_configuration_scope": "current-login-session",
        "permanent_configuration_changed": false,
        "process_id": ProcessInfo.processInfo.processIdentifier,
        "display_id": display,
        "requested_scene_points": [1280, 800],
        "minimum_desktop_mode": [1440, 900],
        "preferred_desktop_mode": [1600, 1000],
        "before": modeDescription(before),
        "before_bounds": displayBounds(display),
        "available_modes": modes.prefix(256).map(modeDescription),
        "available_modes_truncated": modes.count > 256,
    ]
    // Leave space for the actual menu bar, Dock and native window decorations.
    // These are supported display modes, not virtual/constructed image sizes.
    if before.width >= 1600 && before.height >= 1000
        && CGDisplayBounds(display).width >= 1600 && CGDisplayBounds(display).height >= 1000 {
        report["status"] = "already-sufficient"
        report["after"] = modeDescription(before)
        report["after_bounds"] = displayBounds(display)
        output(report)
        return
    }
    let candidates = modes.filter {
        $0.isUsableForDesktopGUI() && $0.width >= 1440 && $0.height >= 900
            && $0.pixelWidth > 0 && $0.pixelHeight > 0
            && $0.pixelWidth <= 8192 && $0.pixelHeight <= 8192
            && $0.pixelWidth * $0.pixelHeight <= 16 * 1024 * 1024
    }.sorted {
        let leftPreferred = $0.width >= 1600 && $0.height >= 1000
        let rightPreferred = $1.width >= 1600 && $1.height >= 1000
        if leftPreferred != rightPreferred { return leftPreferred }
        let leftArea = $0.width * $0.height
        let rightArea = $1.width * $1.height
        if leftArea != rightArea { return leftArea < rightArea }
        return $0.pixelWidth * $0.pixelHeight < $1.pixelWidth * $1.pixelHeight
    }
    guard let selected = candidates.first else {
        report["status"] = "unavailable"
        report["reason"] = "runner exposes no supported larger desktop mode"
        report["after"] = modeDescription(before)
        report["after_bounds"] = displayBounds(display)
        output(report)
        return
    }
    applyDisplayMode(display, selected, minimum: (1440, 900), report: &report)
    output(report)
}

/// Switch `display` to `selected` for this login session and record the
/// result in `report`. The mode must be observed with bounds of at least
/// `minimum` points within two seconds.
func applyDisplayMode(_ display: CGDirectDisplayID, _ selected: CGDisplayMode,
                      minimum: (Int, Int), report: inout [String: Any]) {
    report["selected"] = modeDescription(selected)
    // CGDisplaySetDisplayMode reverts when its calling process exits. The app
    // starts after this helper exits, so retain the supported mode for this
    // ephemeral CI login session without changing permanent display settings.
    var configuration: CGDisplayConfigRef?
    let beginResult = CGBeginDisplayConfiguration(&configuration)
    report["begin_configuration_result"] = beginResult.rawValue
    guard beginResult == .success, let configuration = configuration else {
        report["status"] = "unavailable"
        report["reason"] = "CoreGraphics could not begin the display configuration transaction"
        report["after_bounds"] = displayBounds(display)
        return
    }
    let configureResult = CGConfigureDisplayWithDisplayMode(configuration, display, selected, nil)
    report["configure_mode_result"] = configureResult.rawValue
    guard configureResult == .success else {
        _ = CGCancelDisplayConfiguration(configuration)
        report["status"] = "unavailable"
        report["reason"] = "CoreGraphics declined the supported display mode"
        report["after_bounds"] = displayBounds(display)
        return
    }
    // The configuration token is consumed even if completing the transaction fails.
    let result = CGCompleteDisplayConfiguration(configuration, .forSession)
    report["coregraphics_result"] = result.rawValue
    if result != .success {
        report["status"] = "unavailable"
        report["reason"] = "CoreGraphics declined the supported display-mode change"
    } else {
        report["applied_configuration_scope"] = "current-login-session"
        let deadline = Date().addingTimeInterval(2)
        while Date() < deadline {
            if let observed = CGDisplayCopyDisplayMode(display),
               observed.ioDisplayModeID == selected.ioDisplayModeID,
               CGDisplayBounds(display).width >= CGFloat(minimum.0),
               CGDisplayBounds(display).height >= CGFloat(minimum.1) {
                break
            }
            RunLoop.current.run(until: Date().addingTimeInterval(0.05))
        }
        report["status"] = "changed"
    }
    if let after = CGDisplayCopyDisplayMode(display) {
        report["after"] = modeDescription(after)
        if result == .success && (after.ioDisplayModeID != selected.ioDisplayModeID
            || CGDisplayBounds(display).width < CGFloat(minimum.0)
            || CGDisplayBounds(display).height < CGFloat(minimum.1)) {
            report["status"] = "unavailable"
            report["reason"] = "requested display mode was not observed within two seconds"
        }
    } else {
        report["status"] = "unavailable"
        report["reason"] = "CoreGraphics did not report the resulting display mode"
    }
    report["after_bounds"] = displayBounds(display)
}

/// Choose a HiDPI mode (two pixels per point) for the type capture, so text
/// is measured at the scale of a Retina display. CI runners list such modes
/// only with kCGDisplayShowDuplicateLowResolutionModes, if at all.
func hidpiDesktop() {
    guard ProcessInfo.processInfo.environment["GITHUB_ACTIONS"] == "true" else {
        output(["status": "not-requested", "reason": "mode selection is restricted to ephemeral CI"])
        return
    }
    let display = CGMainDisplayID()
    let options = [kCGDisplayShowDuplicateLowResolutionModes: kCFBooleanTrue] as CFDictionary
    guard let before = CGDisplayCopyDisplayMode(display),
          let modes = CGDisplayCopyAllDisplayModes(display, options) as? [CGDisplayMode] else {
        output(["status": "unavailable", "reason": "CoreGraphics did not return display modes"])
        return
    }
    var report: [String: Any] = [
        "api": "CGDisplayCopyAllDisplayModes(kCGDisplayShowDuplicateLowResolutionModes) + CGConfigureDisplayWithDisplayMode",
        "requested_configuration_scope": "current-login-session",
        "permanent_configuration_changed": false,
        "process_id": ProcessInfo.processInfo.processIdentifier,
        "display_id": display,
        "before": modeDescription(before),
        "before_bounds": displayBounds(display),
        "available_modes": modes.prefix(256).map(modeDescription),
        "available_modes_truncated": modes.count > 256,
    ]
    if before.pixelWidth == 2 * before.width && before.pixelHeight == 2 * before.height {
        report["status"] = "already-hidpi"
        report["after"] = modeDescription(before)
        report["after_bounds"] = displayBounds(display)
        output(report)
        return
    }
    let candidates = modes.filter {
        $0.isUsableForDesktopGUI() && $0.width >= 1024 && $0.height >= 640
            && $0.pixelWidth == 2 * $0.width && $0.pixelHeight == 2 * $0.height
            && $0.pixelWidth * $0.pixelHeight <= 16 * 1024 * 1024
    }.sorted { $0.width * $0.height > $1.width * $1.height }
    guard let selected = candidates.first else {
        report["status"] = "unavailable"
        report["reason"] = "runner exposes no HiDPI desktop mode"
        report["after"] = modeDescription(before)
        report["after_bounds"] = displayBounds(display)
        output(report)
        return
    }
    applyDisplayMode(display, selected, minimum: (selected.width, selected.height), report: &report)
    output(report)
}

func windowBounds(_ window: [String: Any]) -> CGRect? {
    guard let bounds = window[kCGWindowBounds as String] as? [String: NSNumber],
          let x = bounds["X"], let y = bounds["Y"],
          let width = bounds["Width"], let height = bounds["Height"] else { return nil }
    return CGRect(x: x.doubleValue, y: y.doubleValue, width: width.doubleValue, height: height.doubleValue)
}

/// Post one precise scroll phase on the disposable hosted desktop. Confirm
/// the exact ArcForge window, foreground process, and hit-tested accessibility
/// owner before using the system event tap.
/// Post one precise trackpad scroll event to ArcForge's outline. The
/// accessibility hit test asks the app for the element at the point, which
/// can take long enough to break up a gesture, so a session runs it for a
/// gesture's first event and checks the window list for the rest.
func postScroll(pid: Int32, windowID: UInt32, point: CGPoint, phase: String, delta: Int32,
                hitTest: Bool) -> [String: Any] {
    let touch: UInt32
    let momentum: UInt32
    switch phase {
    case "touch-began": (touch, momentum) = (CGScrollPhase.began.rawValue, 0)
    case "touch-changed": (touch, momentum) = (CGScrollPhase.changed.rawValue, 0)
    case "touch-ended": (touch, momentum) = (CGScrollPhase.ended.rawValue, 0)
    case "momentum-began": (touch, momentum) = (0, CGMomentumScrollPhase.begin.rawValue)
    case "momentum-changed": (touch, momentum) = (0, 2) // kCGMomentumScrollPhaseContinue
    case "momentum-ended": (touch, momentum) = (0, CGMomentumScrollPhase.end.rawValue)
    default:
        return ["status": "invalid", "reason": "unknown scroll phase"]
    }
    guard (-16_000...16_000).contains(delta) else {
        return ["status": "invalid", "reason": "the pixel delta is out of range"]
    }
    let windows = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
    ) as? [[String: Any]] ?? []
    let ownedWindowsAtPoint = windows.filter { window in
        let opacity = (window[kCGWindowAlpha as String] as? NSNumber)?.doubleValue ?? 0
        return (window[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid
            && opacity >= 0.99 && windowBounds(window)?.contains(point) == true
    }
    let topOwnedID = (ownedWindowsAtPoint.first?[kCGWindowNumber as String] as? NSNumber)?.uint32Value
    guard topOwnedID == windowID else {
        return ["status": "blocked",
                "reason": "the expected window is not the top ArcForge window at the outline point",
                "expected_window_id": windowID,
                "top_owned_window_id": topOwnedID.map { $0 as Any } ?? NSNull(),
                "owned_windows_at_point": ownedWindowsAtPoint.count]
    }
    guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else {
        return ["status": "blocked", "reason": "ArcForge is not the active application",
                "active_process_matches": false]
    }
    if hitTest {
        let system = AXUIElementCreateSystemWide()
        var target: AXUIElement?
        let hit = AXUIElementCopyElementAtPosition(system, Float(point.x), Float(point.y), &target)
        var hitPID: pid_t = 0
        guard hit == .success, let target,
              AXUIElementGetPid(target, &hitPID) == .success, hitPID == pid else {
            return ["status": "blocked",
                    "reason": "the desktop hit test did not confirm ArcForge at the outline point",
                    "hit_test_status": hit.rawValue,
                    "hit_process_matches": hitPID == pid]
        }
    }
    guard let event = CGEvent(scrollWheelEvent2Source: nil, units: .pixel,
                              wheelCount: 1, wheel1: delta, wheel2: 0, wheel3: 0) else {
        return ["status": "unavailable", "reason": "Core Graphics did not create the precise scroll event"]
    }
    event.location = point
    event.setIntegerValueField(.scrollWheelEventScrollPhase, value: Int64(touch))
    event.setIntegerValueField(.scrollWheelEventMomentumPhase, value: Int64(momentum))
    event.post(tap: .cghidEventTap)
    return ["status": "posted", "process_id": pid, "window_id": windowID,
            "phase": phase, "pixel_delta": delta,
            "hit_test": hitTest ? "accessibility" : "window list",
            "posted_uptime_seconds": ProcessInfo.processInfo.systemUptime]
}

/// A value for JSON, or null.
func orNull<T>(_ value: T?) -> Any {
    return value.map { $0 as Any } ?? NSNull()
}

func ownedWindowDescription(_ window: [String: Any]) -> [String: Any] {
    var description: [String: Any] = [
        "id": (window[kCGWindowNumber as String] as? NSNumber)?.intValue ?? 0,
        "pid": (window[kCGWindowOwnerPID as String] as? NSNumber)?.intValue ?? 0,
        "owner": window[kCGWindowOwnerName as String] as? String ?? "",
        "layer": (window[kCGWindowLayer as String] as? NSNumber)?.intValue ?? 0,
        "alpha": (window[kCGWindowAlpha as String] as? NSNumber)?.doubleValue ?? 0,
    ]
    if let bounds = windowBounds(window) {
        description["bounds"] = [bounds.origin.x, bounds.origin.y, bounds.width, bounds.height].map { Double($0) }
    }
    return description
}

func onScreenWindows() -> [[String: Any]] {
    return CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
    ) as? [[String: Any]] ?? []
}

func accessibilityString(_ element: AXUIElement, _ attribute: String) -> String? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success else { return nil }
    return value as? String
}

func accessibilityFrame(_ element: AXUIElement) -> [Double]? {
    var position: CFTypeRef?
    var size: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, kAXPositionAttribute as CFString, &position) == .success,
          AXUIElementCopyAttributeValue(element, kAXSizeAttribute as CFString, &size) == .success,
          let position, let size,
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID() else {
        return nil
    }
    var origin = CGPoint.zero
    var extent = CGSize.zero
    // SAFETY of the casts: both type IDs were checked to be AXValue above.
    guard AXValueGetValue(position as! AXValue, .cgPoint, &origin),
          AXValueGetValue(size as! AXValue, .cgSize, &extent) else { return nil }
    return [origin.x, origin.y, extent.width, extent.height].map { Double($0) }
}

func onHostedRunner() -> Bool {
    let environment = ProcessInfo.processInfo.environment
    return environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted"
}

/// Press the left mouse button once at a screen point on the disposable
/// hosted desktop, after confirming that the expected window is on screen
/// there and that the accessibility hit test at the point finds a button
/// with the expected title. Window stacking alone does not tell: the Dock
/// keeps a transparent full-screen window above Quick Look's panel. Records
/// the windows at the point, the hit test and the application in front,
/// before the click.
func postClick() {
    let arguments = CommandLine.arguments
    guard hostedEventPosting() else {
        output(["status": "blocked", "reason": "hosted Quartz event posting is unavailable"])
        return
    }
    guard arguments.count == 6,
          let x = Double(arguments[2]), x.isFinite,
          let y = Double(arguments[3]), y.isFinite,
          let windowID = Int(arguments[4]), windowID > 0 else {
        output(["status": "invalid", "reason": "expected screen x and y, the window ID and the button title"])
        return
    }
    let title = arguments[5]
    let point = CGPoint(x: x, y: y)
    let atPoint = onScreenWindows().filter { windowBounds($0)?.contains(point) == true }
    let windows = atPoint.map(ownedWindowDescription)
    guard atPoint.contains(where: { ($0[kCGWindowNumber as String] as? NSNumber)?.intValue == windowID }) else {
        output(["status": "blocked", "reason": "the expected window is not on screen at the point",
                "expected_window_id": windowID, "windows_at_point": windows])
        return
    }
    var hit: [String: Any] = [:]
    var element: AXUIElement?
    let status = AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(x), Float(y), &element)
    hit["status"] = Int(status.rawValue)
    var button: AXUIElement?
    if status == .success, var current = element {
        hit["role"] = orNull(accessibilityString(current, kAXRoleAttribute))
        hit["title"] = orNull(accessibilityString(current, kAXTitleAttribute))
        hit["frame"] = orNull(accessibilityFrame(current))
        var pid: pid_t = 0
        if AXUIElementGetPid(current, &pid) == .success { hit["pid"] = Int(pid) }
        // The element at the point, or one of its nearest ancestors, such
        // as a button around its label.
        for level in 0..<4 {
            if accessibilityString(current, kAXRoleAttribute) == kAXButtonRole,
               accessibilityString(current, kAXTitleAttribute) == title
                || accessibilityString(current, kAXDescriptionAttribute) == title {
                button = current
                hit["button_level"] = level
                hit["button_frame"] = orNull(accessibilityFrame(current))
                break
            }
            var parent: CFTypeRef?
            guard AXUIElementCopyAttributeValue(current, kAXParentAttribute as CFString, &parent) == .success,
                  let parent, CFGetTypeID(parent) == AXUIElementGetTypeID() else { break }
            // SAFETY of the cast: the type ID was checked above.
            current = parent as! AXUIElement
        }
    }
    guard button != nil else {
        output(["status": "blocked", "reason": "the accessibility hit test at the point found no button with the title",
                "windows_at_point": windows, "hit_test": hit])
        return
    }
    let front = NSWorkspace.shared.frontmostApplication
    let frontDescription: [String: Any] = [
        "pid": front.map { Int($0.processIdentifier) } ?? 0,
        "bundle_id": front?.bundleIdentifier ?? "",
    ]
    let source = CGEventSource(stateID: .hidSystemState)
    for (type, pause) in [(CGEventType.mouseMoved, 0.2), (.leftMouseDown, 0.08), (.leftMouseUp, 0.0)] {
        guard let event = CGEvent(mouseEventSource: source, mouseType: type,
                                  mouseCursorPosition: point, mouseButton: .left) else {
            output(["status": "unavailable", "reason": "Core Graphics did not create the mouse event"])
            return
        }
        if type != .mouseMoved {
            event.setIntegerValueField(.mouseEventClickState, value: 1)
        }
        event.post(tap: .cghidEventTap)
        Thread.sleep(forTimeInterval: pause)
    }
    output(["status": "clicked", "point": [x, y], "windows_at_point": windows, "hit_test": hit,
            "front_before_click": frontDescription])
}

/// Buttons with a title in a process's accessibility tree, with their
/// frames in screen points, on the hosted desktop only.
func findButtons() {
    let arguments = CommandLine.arguments
    guard onHostedRunner() else {
        output(["status": "blocked", "reason": "accessibility queries run on hosted CI runners only"])
        return
    }
    guard arguments.count == 4, let pid = Int32(arguments[3]), pid > 0 else {
        output(["status": "invalid", "reason": "expected the button title and a process ID"])
        return
    }
    let title = arguments[2]
    let application = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(application, 2)
    var found: [[String: Any]] = []
    var visited = 0
    func walk(_ element: AXUIElement, depth: Int) {
        guard depth < 40, visited < 5000 else { return }
        visited += 1
        if accessibilityString(element, kAXRoleAttribute) == kAXButtonRole,
           accessibilityString(element, kAXTitleAttribute) == title
            || accessibilityString(element, kAXDescriptionAttribute) == title {
            found.append(["frame": orNull(accessibilityFrame(element)), "depth": depth])
        }
        var children: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXChildrenAttribute as CFString, &children) == .success,
              let children = children as? [AXUIElement] else { return }
        for child in children {
            walk(child, depth: depth + 1)
        }
    }
    walk(application, depth: 0)
    output(["status": "observed", "trusted": AXIsProcessTrusted(), "visited": visited, "buttons": found])
}

/// The text Vision recognizes in a captured PNG with where it is: each
/// line and each of its words, as rectangles relative to the image with
/// the origin at the top left. Unlike --recognize-text it reads text down
/// to a small fraction of the image height, such as a small control's
/// label in a panel capture, and doubles a small image first.
func findText(_ path: String) {
    guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil),
          let original = CGImageSourceCreateImageAtIndex(source, 0, nil) else {
        output(["status": "unavailable", "reason": "the image could not be read"])
        return
    }
    var image = original
    let factor = original.height < 1200 ? 2 : 1
    if factor > 1, let context = CGContext(
        data: nil, width: original.width * factor, height: original.height * factor,
        bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) {
        context.interpolationQuality = .high
        context.draw(original, in: CGRect(x: 0, y: 0, width: original.width * factor, height: original.height * factor))
        image = context.makeImage() ?? original
    }
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.usesLanguageCorrection = false
    // The default ignores text under 1/32 of the image height.
    request.minimumTextHeight = 0.005
    do {
        try VNImageRequestHandler(cgImage: image, options: [:]).perform([request])
    } catch {
        output(["status": "unavailable", "reason": "\(error)"])
        return
    }
    func box(_ rect: CGRect) -> [Double] {
        return [rect.minX, 1 - rect.maxY, rect.width, rect.height].map { Double($0) }
    }
    var observations: [[String: Any]] = []
    for observation in request.results ?? [] {
        guard let candidate = observation.topCandidates(1).first else { continue }
        let text = candidate.string
        var words: [[String: Any]] = []
        var start: String.Index?
        var index = text.startIndex
        while true {
            let atEnd = index == text.endIndex
            if atEnd || text[index].isWhitespace {
                if let first = start, let quad = try? candidate.boundingBox(for: first..<index) {
                    words.append(["text": String(text[first..<index]), "box": box(quad.boundingBox)])
                }
                start = nil
            } else if start == nil {
                start = index
            }
            if atEnd { break }
            index = text.index(after: index)
        }
        observations.append([
            "text": text, "confidence": Double(candidate.confidence),
            "box": box(observation.boundingBox), "words": words,
        ])
    }
    output(["status": "observed", "image": ["width": original.width, "height": original.height],
            "scaled": factor, "observations": observations])
}

func hostedEventPosting() -> Bool {
    return onHostedRunner() && CGPreflightPostEventAccess()
}

func outputLine(_ value: [String: Any]) {
    let bytes = try! JSONSerialization.data(withJSONObject: value, options: [.sortedKeys])
    FileHandle.standardOutput.write(bytes)
    FileHandle.standardOutput.write(Data([10]))
}

/// Post the scroll events that standard input names, one "PHASE DELTA" line
/// each, and answer each with one JSON line. One process for the whole
/// sequence keeps the events of a gesture as close together as the check
/// allows.
func runOutlineScrollSession() {
    let arguments = CommandLine.arguments
    guard hostedEventPosting() else {
        outputLine(["status": "blocked", "reason": "hosted Quartz event posting is unavailable"])
        return
    }
    guard arguments.count == 6,
          let pid = Int32(arguments[2]), pid > 0,
          let windowID = UInt32(arguments[3]), windowID != kCGNullWindowID,
          let x = Double(arguments[4]), x.isFinite,
          let y = Double(arguments[5]), y.isFinite else {
        outputLine(["status": "invalid", "reason": "expected PID, window ID, and screen x and y"])
        return
    }
    outputLine(["status": "ready"])
    var first = true
    while let line = readLine() {
        let fields = line.split(separator: " ")
        guard fields.count == 2, let delta = Int32(fields[1]) else {
            outputLine(["status": "invalid", "reason": "expected PHASE DELTA"])
            return
        }
        let phase = String(fields[0])
        outputLine(postScroll(pid: pid, windowID: windowID, point: CGPoint(x: x, y: y),
                              phase: phase, delta: delta,
                              hitTest: first || phase == "touch-began"))
        first = false
    }
}

if CommandLine.arguments.dropFirst().first == "--outline-scroll-session" {
    runOutlineScrollSession()
    exit(0)
}

if CommandLine.arguments.dropFirst().first == "--click" {
    postClick()
    exit(0)
}

if CommandLine.arguments.dropFirst().first == "--find-button" {
    findButtons()
    exit(0)
}

if CommandLine.arguments.count == 3 && CommandLine.arguments[1] == "--find-text" {
    findText(CommandLine.arguments[2])
    exit(0)
}

/// The on-screen windows from front to back with their owner, layer and
/// bounds, without titles, which need screen-recording permission.
if CommandLine.arguments.count == 2 && CommandLine.arguments[1] == "--windows" {
    output(["status": "observed", "windows": onScreenWindows().map(ownedWindowDescription)])
    exit(0)
}

if CommandLine.arguments.count == 2 && CommandLine.arguments[1] == "--fit-desktop" {
    fitDesktop()
    exit(0)
}

if CommandLine.arguments.count == 2 && CommandLine.arguments[1] == "--hidpi-desktop" {
    hidpiDesktop()
    exit(0)
}

if CommandLine.arguments.count == 2 && CommandLine.arguments[1] == "--describe-desktop" {
    describeDesktop()
    exit(0)
}

/// The text Vision recognizes in a captured PNG, so a check can tell which
/// file a panel shows when the panel's title is drawn rather than set as
/// its window title, as in the Quick Look panel.
if CommandLine.arguments.count == 3 && CommandLine.arguments[1] == "--recognize-text" {
    let url = URL(fileURLWithPath: CommandLine.arguments[2])
    guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
          let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else {
        output(["status": "unavailable", "reason": "the image could not be read"])
        exit(0)
    }
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.usesLanguageCorrection = false
    do {
        try VNImageRequestHandler(cgImage: image, options: [:]).perform([request])
    } catch {
        output(["status": "unavailable", "reason": "\(error)"])
        exit(0)
    }
    let texts = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }
    output(["status": "observed", "texts": texts])
    exit(0)
}

/// The titles of a process's on-screen document windows, so a check can
/// tell which file an app opened. WindowServer reports titles only with
/// screen-recording permission; without it the titles are absent.
if CommandLine.arguments.count == 3 && CommandLine.arguments[1] == "--window-names",
   let pid = Int32(CommandLine.arguments[2]) {
    let windows = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
    ) as? [[String: Any]] ?? []
    let owned = windows.filter {
        ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid
            && ($0[kCGWindowLayer as String] as? NSNumber)?.intValue == 0
    }
    output([
        "status": "observed",
        "windows": owned.count,
        "names": owned.compactMap { $0[kCGWindowName as String] as? String },
        "screen_recording": CGPreflightScreenCaptureAccess(),
    ])
    exit(0)
}

let captureSheetRegion = CommandLine.arguments.count == 5 && CommandLine.arguments[4] == "--sheet-region"
let captureSheet = captureSheetRegion
    || (CommandLine.arguments.count == 5 && CommandLine.arguments[4] == "--sheet")
let captureWorkspaceRegion = CommandLine.arguments.count == 6 && CommandLine.arguments[4] == "--with-sheet"
let captureWorkspaceByWindow = CommandLine.arguments.count == 6 && CommandLine.arguments[4] == "--with-sheet-window"
let captureWorkspace = captureWorkspaceRegion || captureWorkspaceByWindow
// A context menu has no window number the app can report: AppKit owns the
// menu window. Select the process's one window at the pop-up menu level.
let captureMenu = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "--menu"
let menuLevel = Int(CGWindowLevelForKey(.popUpMenuWindow))
guard (3...4).contains(CommandLine.arguments.count) || captureSheet || captureWorkspace,
      let pid = Int32(CommandLine.arguments[1]) else {
    output(["status": "unavailable", "reason": "expected PID, PNG path and optional window ID [--sheet | --sheet-region | --with-sheet SHEET_ID | --with-sheet-window SHEET_ID], or --menu"])
    exit(2)
}
let requestedWindowID: UInt32?
if CommandLine.arguments.count >= 4 && !captureMenu {
    guard let parsed = UInt32(CommandLine.arguments[3]), parsed != kCGNullWindowID else {
        output(["status": "unavailable", "reason": "invalid requested CoreGraphics window ID"])
        exit(2)
    }
    requestedWindowID = parsed
} else {
    requestedWindowID = nil
}
let workspaceSheetID = captureWorkspace ? UInt32(CommandLine.arguments[5]) : nil
if captureWorkspace && (workspaceSheetID == nil || workspaceSheetID == kCGNullWindowID
    || workspaceSheetID == requestedWindowID) {
    output(["status": "unavailable", "reason": "invalid companion sheet ID"])
    exit(2)
}
func showsSheet(over parent: [String: Any], in windows: [[String: Any]]) -> Bool {
    guard let sheetID = workspaceSheetID, let parentBounds = windowBounds(parent) else { return false }
    for window in windows {
        let id = (window[kCGWindowNumber as String] as? NSNumber)?.uint32Value
        if id == requestedWindowID { return false }
        if id == sheetID {
            return (window[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid
                && ((window[kCGWindowAlpha as String] as? NSNumber)?.doubleValue ?? 0) >= 0.99
                && windowBounds(window).map { parentBounds.contains($0) } == true
        }
    }
    return false
}
guard CGPreflightScreenCaptureAccess() else {
    output(["status": "unavailable", "reason": "existing screen-recording permission is absent"])
    exit(0)
}
// Attachment and a window number precede WindowServer presentation. Observe the
// exact owned window until it is visible with stable bounds, rather than sleeping
// for an assumed sheet-animation duration or capturing some other app window.
let visibilityStarted = ProcessInfo.processInfo.systemUptime
let visibilityDeadline = visibilityStarted + 3
var selectedWindow: [String: Any]?
var previousBounds: [Double]?
var stableSince = visibilityStarted
var matchingWindows = 0
var lastCandidateBounds: Any = NSNull()
var lastCandidateAlpha: Any = NSNull()
while ProcessInfo.processInfo.systemUptime < visibilityDeadline {
    let now = ProcessInfo.processInfo.systemUptime
    let windows = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
    ) as? [[String: Any]] ?? []
    let candidates = windows.filter { window in
        guard (window[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid else {
            return false
        }
        if let requestedWindowID = requestedWindowID {
            return (window[kCGWindowNumber as String] as? NSNumber)?.uint32Value == requestedWindowID
        }
        let layer = (window[kCGWindowLayer as String] as? NSNumber)?.intValue
        return layer == (captureMenu ? menuLevel : 0)
    }
    matchingWindows = candidates.count
    lastCandidateBounds = candidates.first?[kCGWindowBounds as String] ?? NSNull()
    lastCandidateAlpha = candidates.first?[kCGWindowAlpha as String] ?? NSNull()
    if candidates.count == 1, let candidate = candidates.first,
       let bounds = candidate[kCGWindowBounds as String] as? [String: NSNumber],
       let x = bounds["X"]?.doubleValue, let y = bounds["Y"]?.doubleValue,
       let width = bounds["Width"]?.doubleValue, let height = bounds["Height"]?.doubleValue,
       (captureSheet || captureMenu ? width > 0 && height > 0 : width >= 320 && height >= 200),
       (!captureWorkspace || showsSheet(over: candidate, in: windows)),
       (candidate[kCGWindowAlpha as String] as? NSNumber)?.doubleValue ?? 0 >= 0.99 {
        let observed = [x, y, width, height]
        if observed != previousBounds {
            previousBounds = observed
            stableSince = now
        } else if now - stableSince >= 0.15 {
            selectedWindow = candidate
            break
        }
    } else {
        previousBounds = nil
        stableSince = now
    }
    RunLoop.current.run(until: Date().addingTimeInterval(0.05))
}
guard let window = selectedWindow,
      let windowID = window[kCGWindowNumber as String] as? NSNumber else {
    output([
        "status": "unavailable",
        "reason": "requested native window was not uniquely visible with stable bounds within three seconds",
        "matching_windows": matchingWindows,
        "process_id": pid,
        "last_candidate_bounds": lastCandidateBounds,
        "last_candidate_alpha": lastCandidateAlpha,
    ])
    exit(0)
}
// An AppKit extraction sheet's window ID yields its owned document
// composite. Unlike a display region, this excludes other apps' windows.
let captureWindowID = (captureWorkspaceByWindow ? workspaceSheetID : nil) ?? windowID.uint32Value
var captureArguments = ["-x", "-o", "-l", String(captureWindowID), CommandLine.arguments[2]]
var captureAPI = "/usr/sbin/screencapture -x -o -l"
var captureRegion: Any = NSNull()
if captureMenu || captureWorkspaceRegion || captureSheetRegion {
    // A menu or Add review sheet window number can identify a surface whose
    // window-ID screenshot returns the document window. For these captures
    // use the visible display region at the observed bounds.
    guard let bounds = window[kCGWindowBounds as String] as? [String: NSNumber],
          let x = bounds["X"], let y = bounds["Y"],
          let width = bounds["Width"], let height = bounds["Height"] else {
        output(["status": "unavailable", "reason": "the requested display region has no bounds", "process_id": pid])
        exit(0)
    }
    let region = [x, y, width, height].map { Int($0.doubleValue.rounded()) }
    captureRegion = region
    captureArguments = [
        "-x", "-R", region.map(String.init).joined(separator: ","), CommandLine.arguments[2],
    ]
    captureAPI = "/usr/sbin/screencapture -x -R"
}
let capture = Process()
capture.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
capture.arguments = captureArguments
do {
    try capture.run()
    let deadline = Date().addingTimeInterval(10)
    while capture.isRunning && Date() < deadline {
        Thread.sleep(forTimeInterval: 0.05)
    }
    if capture.isRunning {
        // Only our own optional screenshot subprocess is terminated on timeout.
        kill(capture.processIdentifier, SIGKILL)
        capture.waitUntilExit()
        output(["status": "unavailable", "reason": "screencapture exceeded ten seconds"])
        exit(0)
    }
    guard capture.terminationStatus == 0,
          FileManager.default.fileExists(atPath: CommandLine.arguments[2]) else {
        output([
            "status": "unavailable",
            "reason": "screencapture did not produce a PNG",
            "exit_code": capture.terminationStatus,
            "window_id": windowID,
        ])
        exit(0)
    }
    output([
        "status": "captured",
        "capture_kind": "native-window",
        "native_window_chrome": true,
        "shadow_included": false,
        "capture_api": captureAPI,
        "capture_region": captureRegion,
        "process_id": pid,
        "window_id": windowID,
        "selection": captureMenu ? "single-owned-pop-up-menu-window"
            : requestedWindowID == nil ? "single-ordinary-window" : "explicit-owned-window-id",
        "capture_presentation": captureWorkspace ? "workspace-with-sheet"
            : captureMenu ? "menu" : captureSheet ? "sheet" : "window",
        "visible_sheet_id": workspaceSheetID.map { $0 as Any } ?? NSNull(),
        "window_capture_id": captureRegion is NSNull ? captureWindowID as Any : NSNull(),
        "window_layer": window[kCGWindowLayer as String] ?? NSNull(),
        "visible_stable_bounds_seconds": 0.15,
        "visibility_wait_seconds": ProcessInfo.processInfo.systemUptime - visibilityStarted,
        "window_bounds": window[kCGWindowBounds as String] ?? NSNull(),
        "screen_recording_permission": "already granted; unchanged",
    ])
} catch {
    output(["status": "unavailable", "reason": "screencapture could not start: \(error)"])
}
