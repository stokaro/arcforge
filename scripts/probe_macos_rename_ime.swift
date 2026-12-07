import AppKit
import ApplicationServices
import Carbon
import Foundation

func sourceID(_ source: TISInputSource) -> String? {
    guard let value = TISGetInputSourceProperty(source, kTISPropertyInputSourceID) else {
        return nil
    }
    return Unmanaged<CFString>.fromOpaque(value).takeUnretainedValue() as String
}

let romajiParentID = "com.apple.inputmethod.Kotoeri.RomajiTyping"

func keyboardInputSources(includeDisabled: Bool) -> [TISInputSource]? {
    let properties = [kTISPropertyInputSourceCategory as String: kTISCategoryKeyboardInputSource]
    guard let list = TISCreateInputSourceList(properties as CFDictionary, includeDisabled) else {
        return nil
    }
    return list.takeRetainedValue() as NSArray as? [TISInputSource]
}

func romajiInputSources(includeDisabled: Bool) -> [TISInputSource]? {
    keyboardInputSources(includeDisabled: includeDisabled)?.filter {
        sourceID($0) == "\(romajiParentID).Japanese"
    }
}

func preflight() throws {
    let installed = romajiInputSources(includeDisabled: true)
    let enabled = romajiInputSources(includeDisabled: false)
    let report: [String: Any] = [
        "can_post_keyboard_input": CGPreflightPostEventAccess(),
        "can_read_accessibility": AXIsProcessTrusted(),
        "can_record_test_window": CGPreflightScreenCaptureAccess(),
        "can_read_input_sources": installed != nil && enabled != nil,
        "current_input_source": currentSource().flatMap(sourceID) ?? "",
        "romaji_parent_enabled": keyboardInputSources(includeDisabled: false)?
            .contains(where: { sourceID($0) == romajiParentID }) ?? false,
        "installed_romaji_sources": installed?.compactMap(sourceID) ?? [],
        "enabled_romaji_sources": enabled?.compactMap(sourceID) ?? [],
    ]
    let data = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    FileHandle.standardOutput.write(data)
    print("")
}

struct ProbeError: Error, CustomStringConvertible {
    let description: String
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ProbeError(description: message) }
}

func pause(_ seconds: TimeInterval) {
    RunLoop.current.run(until: Date().addingTimeInterval(seconds))
}

func capture(_ url: URL, frame: CGRect) throws {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    let region = [frame.minX, frame.minY, frame.width, frame.height].map { String(Int($0.rounded())) }
    process.arguments = ["-x", "-R", region.joined(separator: ","), url.path]
    try process.run()
    process.waitUntilExit()
    try require(process.terminationStatus == 0, "Capture failed for \(url.lastPathComponent)")
}

func press(_ virtualKey: CGKeyCode, flags: CGEventFlags = []) {
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: virtualKey, keyDown: down)
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
        pause(0.05)
    }
    pause(0.24)
}

func windowFrame(for application: Process, size: CGSize, display: CGRect) throws -> (CGRect, CGWindowID, Bool) {
    let app = AXUIElementCreateApplication(application.processIdentifier)
    var value: CFTypeRef?
    let deadline = Date().addingTimeInterval(12)
    repeat {
        _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
        if AXUIElementCopyAttributeValue(app, "AXMainWindow" as CFString, &value) == .success { break }
        pause(0.12)
    } while Date() < deadline
    guard let value, CFGetTypeID(value) == AXUIElementGetTypeID() else {
        throw ProbeError(description: "ArcForge's AppKit window did not appear")
    }
    let window = value as! AXUIElement
    var before: CFTypeRef?
    var initialSize = CGSize.zero
    if AXUIElementCopyAttributeValue(window, "AXSize" as CFString, &before) == .success,
       let before, CFGetTypeID(before) == AXValueGetTypeID() {
        AXValueGetValue(before as! AXValue, .cgSize, &initialSize)
    }
    let restoredSize = abs(initialSize.width - size.width) <= 2 && abs(initialSize.height - size.height) <= 2
    var dimensions = size
    var origin = CGPoint(x: display.midX - size.width / 2, y: display.midY - size.height / 2)
    if !restoredSize {
        try require(AXUIElementSetAttributeValue(window, "AXSize" as CFString, AXValueCreate(.cgSize, &dimensions)!) == .success,
                    "Could not set the AppKit window size")
    }
    try require(AXUIElementSetAttributeValue(window, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!) == .success,
                "Could not center the AppKit window")
    pause(1.0)
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                            kCGNullWindowID) as? [[String: Any]] ?? []
    guard let info = windows.first(where: {
        $0[kCGWindowOwnerPID as String] as? Int32 == application.processIdentifier &&
        $0[kCGWindowLayer as String] as? Int == 0
    }), let id = (info[kCGWindowNumber as String] as? NSNumber)?.uint32Value,
        let bounds = info[kCGWindowBounds as String] as? [String: NSNumber],
        let x = bounds["X"], let y = bounds["Y"], let width = bounds["Width"], let height = bounds["Height"] else {
        throw ProbeError(description: "Cannot resolve the visible ArcForge window bounds")
    }
    try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier &&
                abs(width.doubleValue - size.width) <= 2 && abs(height.doubleValue - size.height) <= 2,
                "The focused window did not take the requested size (\(width) × \(height))")
    return (CGRect(x: x.doubleValue, y: y.doubleValue, width: width.doubleValue, height: height.doubleValue), id, restoredSize)
}



func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else { return nil }
    return value
}

func elements(_ root: AXUIElement, named name: String) -> AXUIElement? {
    for key in ["AXTitle", "AXDescription", "AXValue"] {
        if attribute(root, key) as? String == name { return root }
    }
    for child in attribute(root, "AXChildren") as? [AXUIElement] ?? [] {
        if let match = elements(child, named: name) { return match }
    }
    return nil
}

func point(_ element: AXUIElement) throws -> CGPoint {
    guard let origin = attribute(element, "AXPosition"), CFGetTypeID(origin) == AXValueGetTypeID(),
        let size = attribute(element, "AXSize"), CFGetTypeID(size) == AXValueGetTypeID() else {
        throw ProbeError(description: "The accessibility element has no screen bounds")
    }
    var position = CGPoint.zero
    var bounds = CGSize.zero
    AXValueGetValue(origin as! AXValue, .cgPoint, &position)
    AXValueGetValue(size as! AXValue, .cgSize, &bounds)
    try require(bounds.width > 0 && bounds.height > 0, "The button has no visible hit area")
    return CGPoint(x: position.x + bounds.width / 2, y: position.y + bounds.height / 2)
}

func click(_ location: CGPoint) {
    for kind: CGEventType in [.mouseMoved, .leftMouseDown, .leftMouseUp] {
        CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: location, mouseButton: .left)?
            .post(tap: .cghidEventTap)
        pause(0.10)
    }
}

func waitForElement(_ root: AXUIElement, named name: String) throws -> AXUIElement {
    let deadline = Date().addingTimeInterval(10)
    repeat {
        if let match = elements(root, named: name) { return match }
        pause(0.16)
    } while Date() < deadline
    throw ProbeError(description: "Accessibility never exposed \(name)")
}

func focusedRename(_ root: AXUIElement) -> String? {
    guard let focus = attribute(root, "AXFocusedUIElement"),
          CFGetTypeID(focus) == AXUIElementGetTypeID() else { return nil }
    let editor = focus as! AXUIElement
    guard attribute(editor, "AXRole") as? String == "AXTextField" else { return nil }
    return attribute(editor, "AXValue") as? String
}

func waitForRename(_ root: AXUIElement, condition: (String) -> Bool) throws -> String {
    let deadline = Date().addingTimeInterval(8)
    repeat {
        if let value = focusedRename(root), condition(value) { return value }
        pause(0.13)
    } while Date() < deadline
    throw ProbeError(description: "Unexpected focused rename value: \(focusedRename(root) ?? "none")")
}

func currentSource() -> TISInputSource? {
    TISCopyCurrentKeyboardInputSource()?.takeRetainedValue()
}

func replay(_ executable: URL, fixture: URL, output: URL, environment: [String: String]) throws {
    try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "The display must be isolated")
    try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
                "Native desktop permissions unavailable")
    let reference = try Data(contentsOf: fixture)
    let preferences = output.appendingPathComponent("settings", isDirectory: true)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
    let size = CGSize(width: 900, height: 660)
    let settings: [String: Any] = [
        "appearance": "light", "favorites_visible": false, "inspector_visible": true,
        "window": ["width": size.width, "height": size.height],
    ]
    try JSONSerialization.data(withJSONObject: settings).write(to: preferences.appendingPathComponent("settings.json"))
    NSApplication.shared.setActivationPolicy(.accessory)
    let application = Process()
    application.executableURL = executable
    application.arguments = [fixture.path]
    application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": preferences.path]) { _, current in current }
    try application.run()
    defer {
        if application.isRunning { application.terminate() }
        application.waitUntilExit()
    }
    let (frame, _, _) = try windowFrame(for: application, size: size, display: CGDisplayBounds(CGMainDisplayID()))
    let ax = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(ax, 2)
    _ = try waitForElement(ax, named: "notes.txt")
    try preflight()
    guard let original = currentSource() ?? TISCopyCurrentKeyboardLayoutInputSource()?.takeRetainedValue() else {
        throw ProbeError(description: "No restorable keyboard input source after focusing ArcForge")
    }
    let parentWasEnabled = keyboardInputSources(includeDisabled: false)?
        .contains { sourceID($0) == romajiParentID } ?? false
    guard let parent = keyboardInputSources(includeDisabled: true)?
        .first(where: { sourceID($0) == romajiParentID }) else {
        throw ProbeError(description: "The Japanese Romaji parent input method is unavailable")
    }
    if !parentWasEnabled {
        let status = TISEnableInputSource(parent)
        try require(status == noErr, "Could not enable the Japanese Romaji parent (TIS status \(status))")
    }
    defer {
        _ = TISSelectInputSource(original)
        if !parentWasEnabled { _ = TISDisableInputSource(parent) }
    }
    let enabled = romajiInputSources(includeDisabled: false) ?? []
    guard let selected = enabled.first ?? romajiInputSources(includeDisabled: true)?.first,
          let selectedID = sourceID(selected) else {
        throw ProbeError(description: "Japanese Romaji input is unavailable after focusing ArcForge")
    }
    let needsEnable = enabled.isEmpty
    if needsEnable {
        try require(TISEnableInputSource(selected) == noErr, "Could not enable Japanese Romaji input")
    }
    defer {
        if needsEnable {
            _ = TISSelectInputSource(original)
            _ = TISDisableInputSource(selected)
        }
    }

    func openNameEditor() throws {
        try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier,
                    "ArcForge lost the keyboard")
        click(try point(waitForElement(ax, named: "notes.txt")))
        press(36) // Return opens the inline rename field on macOS.
        _ = try waitForRename(ax) { $0 == "notes.txt" }
    }

    func composeKana(_ turn: String) throws -> String {
        let active = currentSource().flatMap(sourceID) ?? "none"
        print("\(turn) input source: \(active)")
        try require(active == selectedID, "Japanese Romaji input is required during \(turn)")
        for key in [40, 0, 45, 0] { press(CGKeyCode(key)) }
        do {
            return try waitForRename(ax) { $0 == "かな.txt" }
        } catch {
            try? capture(output.appendingPathComponent("unexpected-\(turn).png"), frame: frame)
            throw ProbeError(description: "\(turn): \(error)")
        }
    }

    try openNameEditor()
    let selectionStatus = TISSelectInputSource(selected)
    pause(0.5)
    if currentSource().flatMap(sourceID) != selectedID {
        // Use the system input-source shortcut with the actual name field focused.
        press(49, flags: .maskControl)
        pause(0.5)
    }
    try require(currentSource().flatMap(sourceID) == selectedID,
                "Japanese Romaji source did not activate (TIS status \(selectionStatus), current \(currentSource().flatMap(sourceID) ?? "none"))")

    // The freshly enabled input method runs in its own process. Give the
    // session time to finish activating it before the first physical key.
    pause(2)
    // Select Hiragana explicitly. The source can otherwise use its Romaji mode.
    // https://support.apple.com/guide/japanese-input-method/jpimf6ffb247/mac
    press(38, flags: [.maskControl, .maskShift])
    pause(0.5)
    let pending = try composeKana("initial-composition")
    try capture(output.appendingPathComponent("01-pending-candidate.png"), frame: frame)
    click(try point(waitForElement(ax, named: "other.txt")))
    _ = try waitForElement(ax, named: "notes.txt")
    try require(focusedRename(ax) == nil && elements(ax, named: pending) == nil,
                "The unfinished candidate did not leave the workspace")
    try capture(output.appendingPathComponent("02-click-away.png"), frame: frame)

    try openNameEditor()
    _ = try composeKana("next-composition")
    press(36)
    let committed = try waitForRename(ax) { $0 == pending }
    try capture(output.appendingPathComponent("03-confirmed-candidate.png"), frame: frame)
    press(36)
    _ = try waitForElement(ax, named: committed)
    try require(focusedRename(ax) == nil && elements(ax, named: "notes.txt") == nil,
                "The second Return did not stage the confirmed name")
    try capture(output.appendingPathComponent("04-staged-name.png"), frame: frame)
    try require(try Data(contentsOf: fixture) == reference, "Inline rename changed the source ZIP")
    let report: [String: Any] = [
        "status": "passed", "source": environment["ARCFORGE_PROBE_SOURCE"] ?? "unknown",
        "platform": ProcessInfo.processInfo.operatingSystemVersionString,
        "input_source": selectedID, "pending_value": pending, "staged_value": committed,
        "click_away_preserved_original_name": true, "archive_unchanged": true,
    ]
    try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
        .write(to: output.appendingPathComponent("replay.json"))
}

if CommandLine.arguments.count == 1 {
    try preflight()
} else {
    try require(CommandLine.arguments.count == 4, "Pass the executable, fixture and output directory")
    try replay(
        URL(fileURLWithPath: CommandLine.arguments[1]),
        fixture: URL(fileURLWithPath: CommandLine.arguments[2]),
        output: URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true),
        environment: ProcessInfo.processInfo.environment
    )
}
