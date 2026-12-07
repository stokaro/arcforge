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
func postOutlineScroll() {
    let arguments = CommandLine.arguments
    let environment = ProcessInfo.processInfo.environment
    guard environment["GITHUB_ACTIONS"] == "true",
          environment["RUNNER_ENVIRONMENT"] == "github-hosted",
          CGPreflightPostEventAccess() else {
        output(["status": "blocked", "reason": "hosted Quartz event posting is unavailable"])
        return
    }
    guard arguments.count == 8,
          let pid = Int32(arguments[2]), pid > 0,
          let windowID = UInt32(arguments[3]), windowID != kCGNullWindowID,
          let x = Double(arguments[4]), x.isFinite,
          let y = Double(arguments[5]), y.isFinite,
          let delta = Int32(arguments[7]), (-16_000...16_000).contains(delta) else {
        output(["status": "invalid", "reason": "expected PID, window ID, screen x and y, phase and pixel delta"])
        return
    }
    let phase = arguments[6]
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
        output(["status": "invalid", "reason": "unknown scroll phase"])
        return
    }
    let point = CGPoint(x: x, y: y)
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
        output(["status": "blocked",
                "reason": "the expected window is not the top ArcForge window at the outline point",
                "expected_window_id": windowID,
                "top_owned_window_id": topOwnedID.map { $0 as Any } ?? NSNull(),
                "owned_windows_at_point": ownedWindowsAtPoint.count])
        return
    }
    let system = AXUIElementCreateSystemWide()
    var target: AXUIElement?
    let hit = AXUIElementCopyElementAtPosition(system, Float(x), Float(y), &target)
    var hitPID: pid_t = 0
    guard hit == .success, let target,
          AXUIElementGetPid(target, &hitPID) == .success, hitPID == pid,
          NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else {
        output(["status": "blocked",
                "reason": "the desktop hit test did not confirm active ArcForge at the outline point",
                "hit_test_status": hit.rawValue,
                "hit_process_matches": hitPID == pid,
                "active_process_matches": NSWorkspace.shared.frontmostApplication?.processIdentifier == pid])
        return
    }
    guard let event = CGEvent(scrollWheelEvent2Source: nil, units: .pixel,
                              wheelCount: 1, wheel1: delta, wheel2: 0, wheel3: 0) else {
        output(["status": "unavailable", "reason": "Core Graphics did not create the precise scroll event"])
        return
    }
    event.location = point
    event.setIntegerValueField(.scrollWheelEventScrollPhase, value: Int64(touch))
    event.setIntegerValueField(.scrollWheelEventMomentumPhase, value: Int64(momentum))
    event.post(tap: .cghidEventTap)
    output(["status": "posted", "process_id": pid, "window_id": windowID,
            "phase": phase, "pixel_delta": delta, "hit_process_matches": true])
}

func recordExtractionVoiceOver(pid: pid_t, screenshot: String) {
    let environment = ProcessInfo.processInfo.environment
    guard environment["ARCFORGE_PROBE_VOICEOVER"] == "1",
          environment["GITHUB_ACTIONS"] == "true", environment["RUNNER_ENVIRONMENT"] == "github-hosted",
          URL(fileURLWithPath: screenshot).lastPathComponent == "112-extract-progress-native-window.png" else {
        return
    }

    let directory = URL(fileURLWithPath: screenshot).deletingLastPathComponent()
    let speechDeadline = ProcessInfo.processInfo.systemUptime + 10
    var record: [String: Any] = [
        "process_id": pid,
        "voiceover_started": false,
        "focused_application_verified": false,
        "caption_captured": false,
    ]
    defer {
        if let json = try? JSONSerialization.data(withJSONObject: record, options: [.prettyPrinted, .sortedKeys]) {
            try? json.write(to: directory.appendingPathComponent("extraction-voiceover.json"))
        }
    }

    guard CGPreflightPostEventAccess(), AXIsProcessTrusted(),
          let app = NSRunningApplication(processIdentifier: pid) else {
        record["reason"] = "Hosted keyboard or accessibility permission is unavailable."
        return
    }
    let voiceOverIdentifier = "com.apple.VoiceOver"
    func runningVoiceOver() -> NSRunningApplication? {
        NSRunningApplication.runningApplications(withBundleIdentifier: voiceOverIdentifier).first
    }
    func wait(_ time: TimeInterval) {
        RunLoop.current.run(until: Date().addingTimeInterval(time))
    }
    func focusArcForge() -> Bool {
        _ = app.activate()
        for _ in 0..<10 {
            if NSWorkspace.shared.frontmostApplication?.processIdentifier == pid { return true }
            wait(0.05)
        }
        return false
    }
    func press(_ code: CGKeyCode, with flags: CGEventFlags) {
        for down in [true, false] {
            guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else {
                continue
            }
            event.flags = flags
            event.post(tap: .cghidEventTap)
        }
    }

    guard focusArcForge() else {
        record["reason"] = "ArcForge could not take keyboard focus on the hosted desktop."
        return
    }
    let earlierVoiceOver = runningVoiceOver()
    if earlierVoiceOver == nil {
        press(96, with: [.maskCommand, .maskSecondaryFn]) // Command-F5 starts VoiceOver.
        for _ in 0..<28 {
            if runningVoiceOver() != nil { break }
            wait(0.12)
        }
    }
    guard let voiceOver = runningVoiceOver() else {
        record["reason"] = "Command-F5 did not start VoiceOver on the hosted desktop."
        return
    }
    record["voiceover_started"] = true
    defer {
        if earlierVoiceOver == nil {
            _ = voiceOver.terminate()
            _ = focusArcForge()
        }
    }

    func attribute(_ element: AXUIElement, _ key: String) -> CFTypeRef? {
        var value: CFTypeRef?
        return AXUIElementCopyAttributeValue(element, key as CFString, &value) == .success ? value : nil
    }
    func descendants(_ root: AXUIElement) -> [AXUIElement] {
        var nodes = [root]
        for index in 0..<128 {
            guard index < nodes.count else { break }
            let children = attribute(nodes[index], kAXChildrenAttribute as String) as? [AXUIElement] ?? []
            nodes += children.prefix(max(0, 128 - nodes.count))
        }
        return nodes
    }
    func title(_ element: AXUIElement) -> String {
        attribute(element, kAXTitleAttribute as String) as? String ?? ""
    }
    func role(_ element: AXUIElement) -> String {
        attribute(element, kAXRoleAttribute as String) as? String ?? ""
    }

    // Apple's documented Return action dismisses the welcome dialog and enables
    // VoiceOver. Interact only with an affirmative button in VoiceOver itself.
    let voiceAccessibility = AXUIElementCreateApplication(voiceOver.processIdentifier)
    AXUIElementSetMessagingTimeout(voiceAccessibility, 0.5)
    let welcomeButtons = Set(["Use VoiceOver", "Turn On VoiceOver", "Continue Using VoiceOver"])
    let welcomeStart = Date()
    while Date().timeIntervalSince(welcomeStart) < 1.5 {
        let windows = attribute(voiceAccessibility, kAXWindowsAttribute as String) as? [AXUIElement] ?? []
        if let allow = windows.flatMap(descendants).first(where: {
            role($0) == (kAXButtonRole as String) && welcomeButtons.contains(title($0))
        }) {
            var owner: pid_t = 0
            guard AXUIElementGetPid(allow, &owner) == .success, owner == voiceOver.processIdentifier else {
                break
            }
            record["welcome_button"] = title(allow)
            record["welcome_dismissed"] = AXUIElementPerformAction(allow, kAXPressAction as CFString) == .success
            wait(0.35)
            break
        }
        wait(0.12)
    }
    func acceptQuickStart() -> Bool {
        guard let foreground = NSWorkspace.shared.frontmostApplication,
              foreground.bundleIdentifier == "com.apple.VoiceOverQuickstart",
              foreground.bundleURL?.path.hasPrefix("/System/Library/") == true else { return false }
        press(36, with: []) // Apple's documented Return confirms the welcome dialog.
        wait(0.5)
        record["quickstart_return_sent"] = true
        return true
    }
    _ = acceptQuickStart()
    guard focusArcForge() else {
        record["reason"] = "Could not return from VoiceOver to the observed ArcForge dialog."
        return
    }
    record["focused_application_verified"] = true

    func candidates() -> [[String: Any]] {
        let windows = CGWindowListCopyWindowInfo(
            [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
        ) as? [[String: Any]] ?? []
        return windows.filter { window in
            guard (window[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == voiceOver.processIdentifier,
                  let bounds = windowBounds(window) else { return false }
            return bounds.width >= 150 && bounds.height >= 20
        }
    }
    func readCaption() -> Bool {
        let windows = candidates()
        record["voiceover_visible_window_count"] = windows.count
        for candidate in windows.prefix(3) {
            guard ProcessInfo.processInfo.systemUptime < speechDeadline else { break }
            guard let window = candidate[kCGWindowNumber as String] as? NSNumber,
                  let bounds = windowBounds(candidate) else { continue }
            let windowTitle = candidate[kCGWindowName as String] as? String ?? ""
            let namedCaption = windowTitle.localizedCaseInsensitiveContains("caption")
            guard namedCaption || bounds.width >= 3 * bounds.height else { continue }
            let image = directory.appendingPathComponent("extraction-voiceover-candidate.png")
            defer { try? FileManager.default.removeItem(at: image) }
            let capture = Process()
            capture.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
            capture.arguments = ["-x", "-o", "-l", window.stringValue, image.path]
            guard (try? capture.run()) != nil else { continue }
            while capture.isRunning && ProcessInfo.processInfo.systemUptime < speechDeadline {
                wait(0.03)
            }
            if capture.isRunning {
                capture.terminate()
                continue
            }
            guard capture.terminationStatus == 0,
                  let data = try? Data(contentsOf: image), let bitmap = NSBitmapImageRep(data: data),
                  bitmap.pixelsHigh > 0 else { continue }
            let ratio = Double(bitmap.pixelsWide) / Double(bitmap.pixelsHigh)
            guard abs(ratio - bounds.width / bounds.height) < 0.15 else { continue }
            let request = VNRecognizeTextRequest()
            request.recognitionLevel = .accurate
            guard (try? VNImageRequestHandler(url: image).perform([request])) != nil else { continue }
            let text = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: " ")
            guard text.range(of: #"Cancel\s+Extraction"#, options: [.caseInsensitive, .regularExpression]) != nil else {
                continue
            }
            let caption = directory.appendingPathComponent("extraction-voiceover-caption.png")
            guard (try? FileManager.default.moveItem(at: image, to: caption)) != nil else { continue }
            record["caption_captured"] = true
            record["cancel_caption_verified"] = true
            record["button_role_in_caption"] = text.range(
                of: #"\bbutton\b"#, options: [.caseInsensitive, .regularExpression]
            ) != nil
            record["caption_window_id"] = window.uint32Value
            record["caption_window_title"] = windowTitle
            record["caption_bounds"] = [bounds.width, bounds.height]
            return true
        }
        return false
    }

    let namedCaption = candidates().contains { window in
        let name = window[kCGWindowName as String] as? String ?? ""
        return name.localizedCaseInsensitiveContains("caption")
    }
    if !namedCaption {
        // The first caption shortcut can put the separate Apple welcome
        // process in front. Retry only after confirming that exact window.
        let captionShortcut: CGEventFlags = [.maskControl, .maskAlternate, .maskCommand, .maskSecondaryFn]
        press(109, with: captionShortcut)
        wait(0.4)
        if acceptQuickStart(), focusArcForge() {
            press(109, with: captionShortcut)
            wait(0.4)
        }
    }
    let voiceOverModifiers: CGEventFlags = [.maskControl, .maskAlternate]
    // Tab can reach the Cancel button when keyboard navigation is enabled.
    for _ in 0..<2 {
        guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else { break }
        press(48, with: [])
        wait(0.12)
    }
    guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else {
        record["reason"] = "VoiceOver took the foreground before the sheet could be read."
        return
    }
    press(118, with: voiceOverModifiers.union(.maskSecondaryFn)) // VO-F4 reads the keyboard focus.
    wait(0.35)
    if readCaption() { return }

    // A sheet may be a VoiceOver group. Interact with it and read the actual
    // VoiceOver cursor after each move until its caption names Cancel.
    guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else {
        record["reason"] = "The sheet lost foreground focus during caption capture."
        return
    }
    press(125, with: voiceOverModifiers.union(.maskShift)) // VO-Shift-Down enters a group.
    wait(0.25)
    for count in 0..<8 {
        guard ProcessInfo.processInfo.systemUptime < speechDeadline,
              NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else { break }
        if count > 0 { press(124, with: voiceOverModifiers) } // VO-Right moves to the next control.
        press(99, with: voiceOverModifiers.union(.maskSecondaryFn)) // VO-F3 reads its cursor.
        wait(0.25)
        record["group_positions_read"] = count + 1
        if readCaption() { return }
    }
    record["reason"] = "VoiceOver did not provide a verified caption containing Cancel Extraction."

}

if CommandLine.arguments.dropFirst().first == "--outline-scroll" {
    postOutlineScroll()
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
    recordExtractionVoiceOver(pid: pid, screenshot: CommandLine.arguments[2])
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
