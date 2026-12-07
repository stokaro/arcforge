import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import Vision

let checkpointTitle = "VoiceOver verification window"
let checkpointLabel = "ArcForge accessibility checkpoint"
let voiceOverIdentifier = "com.apple.VoiceOver"

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ProbeFailure(message: message) }
}

struct ProbeFailure: Error, CustomStringConvertible {
    let message: String
    var description: String { message }
}

func pause(_ seconds: TimeInterval) {
    RunLoop.current.run(until: Date().addingTimeInterval(seconds))
}

func runCheckpoint() {
    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    app.finishLaunching()
    let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 460, height: 190),
        styleMask: [.titled, .closable], backing: .buffered, defer: false
    )
    window.title = checkpointTitle
    let button = NSButton(title: checkpointLabel, target: window, action: #selector(NSWindow.performClose(_:)))
    button.frame = NSRect(x: 55, y: 75, width: 350, height: 42)
    window.contentView?.addSubview(button)
    window.initialFirstResponder = button
    window.center()
    window.makeKeyAndOrderFront(nil)
    _ = window.makeFirstResponder(button)
    app.activate()
    withExtendedLifetime(window) { app.run() }
}

func key(_ code: CGKeyCode, _ flags: CGEventFlags = []) -> Bool {
    guard let down = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: true),
          let up = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: false) else {
        return false
    }
    let modifiers: [(CGKeyCode, CGEventFlags)] = [
        (59, .maskControl), (58, .maskAlternate), (55, .maskCommand), (56, .maskShift), (63, .maskSecondaryFn),
    ].filter { flags.contains($0.1) }
    // Deliver modifier transitions in addition to the flags on the main key.
    // Screen readers may track active modifiers independently of key events.
    var active: CGEventFlags = []
    for (key, flag) in modifiers {
        active.insert(flag)
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: true) else { continue }
        event.type = .flagsChanged
        event.flags = active
        event.post(tap: .cghidEventTap)
        pause(0.03)
    }
    down.flags = flags
    up.flags = flags
    down.post(tap: .cghidEventTap)
    pause(0.06)
    up.post(tap: .cghidEventTap)
    for (key, flag) in modifiers.reversed() {
        active.remove(flag)
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: false) else { continue }
        event.type = .flagsChanged
        event.flags = active
        event.post(tap: .cghidEventTap)
        pause(0.03)
    }
    return true
}

func axAttribute(_ element: AXUIElement, _ key: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, key as CFString, &value) == .success ? value : nil
}

func axElement(_ root: AXUIElement, _ key: String) -> AXUIElement? {
    guard let value = axAttribute(root, key), CFGetTypeID(value) == AXUIElementGetTypeID() else {
        return nil
    }
    return (value as! AXUIElement)
}

func namedUtilityElement(_ root: AXUIElement, _ name: String, role: String? = nil) -> AXUIElement? {
    var queue = [root]
    var seen = Set<AXUIElement>()
    while let element = queue.popLast(), seen.count < 330 {
        guard seen.insert(element).inserted else { continue }
        if role == nil || axAttribute(element, kAXRoleAttribute as String) as? String == role {
            let names = [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute]
            if names.contains(where: {
                (axAttribute(element, $0 as String) as? String)?.caseInsensitiveCompare(name) == .orderedSame
            }) { return element }
        }
        if let children = axAttribute(element, kAXChildrenAttribute as String) as? [AXUIElement] {
            queue.append(contentsOf: children.reversed())
        }
    }
    return nil
}

func pressUtilityElement(_ element: AXUIElement, pid: pid_t) -> Bool {
    guard activePID() == pid else { return false }
    if AXUIElementPerformAction(element, kAXPressAction as CFString) == .success { return true }
    guard let pos = axAttribute(element, kAXPositionAttribute as String),
          let dim = axAttribute(element, kAXSizeAttribute as String),
          CFGetTypeID(pos) == AXValueGetTypeID(), CFGetTypeID(dim) == AXValueGetTypeID() else { return false }
    var point = CGPoint.zero
    var size = CGSize.zero
    guard AXValueGetValue(pos as! AXValue, .cgPoint, &point), AXValueGetValue(dim as! AXValue, .cgSize, &size),
          size.width > 0, size.height > 0 else { return false }
    point.x += size.width / 2
    point.y += size.height / 2
    var hit: AXUIElement?
    var actual: pid_t = 0
    guard AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(point.x), Float(point.y), &hit) == .success,
          let hit, AXUIElementGetPid(hit, &actual) == .success, actual == pid, activePID() == pid,
          let down = CGEvent(mouseEventSource: nil, mouseType: .leftMouseDown, mouseCursorPosition: point, mouseButton: .left),
          let up = CGEvent(mouseEventSource: nil, mouseType: .leftMouseUp, mouseCursorPosition: point, mouseButton: .left) else {
        return false
    }
    down.post(tap: .cghidEventTap)
    up.post(tap: .cghidEventTap)
    return true
}

func enableCaptionInUtility(output: URL, report: inout [String: Any]) throws {
    let path = "/System/Applications/Utilities/VoiceOver Utility.app"
    let identifier = "com.apple.VoiceOverUtility"
    try require(NSRunningApplication.runningApplications(withBundleIdentifier: identifier).isEmpty,
                "A VoiceOver Utility window was already open on this runner.")
    let launch = Process()
    launch.executableURL = URL(fileURLWithPath: "/usr/bin/open")
    launch.arguments = ["-a", path]
    try launch.run()
    launch.waitUntilExit()
    try require(launch.terminationStatus == 0, "Could not open Apple's VoiceOver Utility.")
    report["caption_setup_stage"] = "launch"
    let launchDeadline = Date().addingTimeInterval(4)
    var utility: NSRunningApplication?
    repeat {
        utility = NSRunningApplication.runningApplications(withBundleIdentifier: identifier)
            .first { $0.bundleURL?.path == path }
        if utility == nil { pause(0.1) }
    } while utility == nil && Date() < launchDeadline
    guard let utility else { throw ProbeFailure(message: "The expected Apple VoiceOver Utility did not launch.") }
    defer { _ = utility.terminate() }
    let pid = utility.processIdentifier
    _ = utility.activate()
    let focusDeadline = Date().addingTimeInterval(4)
    while activePID() != pid && Date() < focusDeadline { pause(0.1) }
    report["caption_setup_utility_foreground"] = activePID() == pid
    let root = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(root, 0.4)
    func find(_ name: String, role: String? = nil) -> AXUIElement? {
        let deadline = Date().addingTimeInterval(3)
        repeat {
            if activePID() == pid, let item = namedUtilityElement(root, name, role: role) { return item }
            pause(0.1)
        } while Date() < deadline
        return nil
    }
    report["caption_setup_stage"] = "visuals"
    guard let visuals = find("Visuals"), pressUtilityElement(visuals, pid: pid) else {
        let visible = voiceWindows(utility)
        report["caption_setup_utility_windows"] = visible.count
        _ = saving(output.appendingPathComponent("voiceover-utility"), windows: visible)
        throw ProbeFailure(message: "VoiceOver Utility did not expose its Visuals category.")
    }
    report["caption_setup_stage"] = "panels-and-menus"
    guard let panels = find("Panels and Menus"), pressUtilityElement(panels, pid: pid) else {
        throw ProbeFailure(message: "VoiceOver Utility did not expose the Panels and Menus tab.")
    }
    report["caption_setup_stage"] = "caption-checkbox"
    guard let check = find("Show caption panel", role: kAXCheckBoxRole) else {
        throw ProbeFailure(message: "VoiceOver Utility did not expose Show caption panel.")
    }
    func checked() -> Bool { (axAttribute(check, kAXValueAttribute as String) as? NSNumber)?.intValue == 1 }
    report["caption_checked_before"] = checked()
    if !checked() {
        try require(pressUtilityElement(check, pid: pid), "Could not activate Show caption panel.")
    }
    let deadline = Date().addingTimeInterval(2)
    while !checked() && Date() < deadline { pause(0.1) }
    try require(checked(), "The caption checkbox did not stay selected.")
    report["caption_setup_stage"] = "caption-enabled"
}

func activePID() -> pid_t? {
    NSWorkspace.shared.frontmostApplication?.processIdentifier
}

func runningVoiceOver() -> NSRunningApplication? {
    NSRunningApplication.runningApplications(withBundleIdentifier: voiceOverIdentifier).first
}

func frontmostKind(checkpoint: pid_t) -> String {
    guard let frontmost = NSWorkspace.shared.frontmostApplication else { return "unavailable" }
    if frontmost.processIdentifier == checkpoint { return "checkpoint" }
    if let id = frontmost.bundleIdentifier, id.hasPrefix("com.apple.") { return id }
    return "other"
}

func voiceWindows(_ process: NSRunningApplication) -> [[String: Any]] {
    let visible = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
    ) as? [[String: Any]] ?? []
    return visible.filter {
        ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == process.processIdentifier
    }
}

func saving(_ file: URL, windows: [[String: Any]]) -> [String] {
    var findings = [String]()
    for (index, window) in windows.prefix(4).enumerated() {
        guard let id = window[kCGWindowNumber as String] as? NSNumber,
              let bounds = window[kCGWindowBounds as String] as? [String: NSNumber],
              let width = bounds["Width"]?.doubleValue, let height = bounds["Height"]?.doubleValue,
              width >= 100, height >= 16 else { continue }
        let png = file.appendingPathComponent(String(index)).appendingPathExtension("png")
        let command = Process()
        command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        command.arguments = ["-x", "-o", "-l", id.stringValue, png.path]
        guard (try? command.run()) != nil else { continue }
        let end = Date().addingTimeInterval(2)
        while command.isRunning && Date() < end { pause(0.03) }
        if command.isRunning { command.terminate(); continue }
        guard command.terminationStatus == 0,
              let bytes = try? Data(contentsOf: png),
              let image = NSBitmapImageRep(data: bytes), image.pixelsHigh != 0,
              abs(Double(image.pixelsWide) / Double(image.pixelsHigh) - width / height) < 0.15 else {
            try? FileManager.default.removeItem(at: png)
            continue
        }
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        guard (try? VNImageRequestHandler(url: png).perform([request])) != nil else { continue }
        let visibleText = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: " ")
        if visibleText.localizedCaseInsensitiveContains(checkpointLabel) {
            findings.append(png.lastPathComponent)
        }
    }
    return findings
}

func runObserver(_ output: URL) throws {
    var report: [String: Any] = [
        "status": "incomplete",
        "os": ProcessInfo.processInfo.operatingSystemVersionString,
    ]
    defer {
        if let bytes = try? JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys]) {
            try? bytes.write(to: output.appendingPathComponent("checkpoint.json"))
        }
    }
    try require(CGPreflightPostEventAccess() && AXIsProcessTrusted() && CGPreflightScreenCaptureAccess(),
                "The hosted desktop does not permit the checkpoint observation.")
    try require(runningVoiceOver() == nil, "VoiceOver was already running.")
    let child = Process()
    child.executableURL = URL(fileURLWithPath: CommandLine.arguments[2])
    child.arguments = ["--checkpoint"]
    try child.run()
    defer { if child.isRunning { child.terminate() } }
    let pid = child.processIdentifier
    let ax = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(ax, 0.5)
    func checkpointOwnsFocus() -> Bool {
        guard activePID() == pid else { return false }
        let window = axElement(ax, kAXFocusedWindowAttribute as String)
            ?? axElement(ax, kAXMainWindowAttribute as String)
        if let window, axAttribute(window, kAXTitleAttribute as String) as? String == checkpointTitle {
            return true
        }
        let visible = CGWindowListCopyWindowInfo(
            [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
        ) as? [[String: Any]] ?? []
        let owned = visible.filter {
            ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid
                && ($0[kCGWindowLayer as String] as? NSNumber)?.intValue == 0
        }
        return owned.count == 1
    }
    func activateCheckpoint() -> Bool {
        if checkpointOwnsFocus() { return true }
        _ = NSRunningApplication(processIdentifier: pid)?.activate()
        let deadline = Date().addingTimeInterval(1)
        while Date() < deadline {
            if checkpointOwnsFocus() { return true }
            pause(0.08)
        }
        return false
    }
    let deadline = Date().addingTimeInterval(5)
    while !checkpointOwnsFocus() && Date() < deadline { pause(0.08) }
    let active = activateCheckpoint()
    report["checkpoint_process_running"] = child.isRunning
    report["foreground_before_voiceover"] = frontmostKind(checkpoint: pid)
    try require(active, "The AppKit checkpoint never took foreground focus.")
    report["checkpoint_focused_before_voiceover"] = true
    try require(key(96, [.maskCommand, .maskSecondaryFn]), "Could not post Command-F5.")
    let startDeadline = Date().addingTimeInterval(4)
    while runningVoiceOver() == nil && Date() < startDeadline { pause(0.1) }
    guard let voiceOver = runningVoiceOver() else {
        throw ProbeFailure(message: "Command-F5 did not start VoiceOver.")
    }
    defer { _ = voiceOver.terminate() }
    pause(0.65)
    report["foreground_after_start"] = frontmostKind(checkpoint: pid)
    let opened = voiceWindows(voiceOver)
    report["windows_after_start"] = opened.count
    _ = saving(output.appendingPathComponent("voiceover-after-start"), windows: opened)
    // The clean hosted session can show VoiceOver's welcome window. The
    // documented Return activates VoiceOver without starting the tutorial.
    // Send it only to the just-started Apple VoiceOver app in the foreground.
    if activePID() == voiceOver.processIdentifier && !opened.isEmpty {
        report["return_on_voiceover_foreground"] = key(36)
        pause(0.7)
    }
    report["foreground_after_return"] = frontmostKind(checkpoint: pid)
    func acceptQuickStart() -> Bool {
        guard let frontmost = NSWorkspace.shared.frontmostApplication,
              frontmost.bundleIdentifier == "com.apple.VoiceOverQuickstart",
              frontmost.bundleURL?.path.hasPrefix("/System/Library/") == true else { return false }
        let pressedReturn = key(36)
        pause(0.65)
        report["quickstart_return_sent"] = pressedReturn
        report["foreground_after_quickstart"] = frontmostKind(checkpoint: pid)
        return pressedReturn
    }
    _ = acceptQuickStart()
    let voiceOverModifiers: CGEventFlags = [.maskControl, .maskAlternate]
    let pasteboard = NSPasteboard.general
    var readbacks = [[String: Any]]()
    for attempt in 1...4 {
        _ = acceptQuickStart()
        guard activateCheckpoint() else { break }
        let focused = axElement(ax, kAXFocusedUIElementAttribute as String)
        let role = focused.flatMap { axAttribute($0, kAXRoleAttribute as String) as? String } ?? ""
        let title = focused.flatMap { axAttribute($0, kAXTitleAttribute as String) as? String } ?? ""
        // VO-F4 reads the keyboard focus. VO-Shift-C copies VoiceOver's
        // latest spoken phrase, independent of any visible caption panel.
        _ = key(118, voiceOverModifiers.union(.maskSecondaryFn))
        pause(0.55)
        guard checkpointOwnsFocus() else { continue }
        let before = pasteboard.changeCount
        _ = key(8, voiceOverModifiers.union(.maskShift))
        pause(0.3)
        let clipboardChanged = pasteboard.changeCount != before
        let phrase = clipboardChanged ? pasteboard.string(forType: .string) ?? "" : ""
        let matchesLabel = phrase.localizedCaseInsensitiveContains(checkpointLabel)
        let matchesRole = phrase.localizedCaseInsensitiveContains("button")
        let current = checkpointOwnsFocus() && runningVoiceOver()?.processIdentifier == voiceOver.processIdentifier
        readbacks.append([
            "attempt": attempt, "focused_role": role, "fixture_button_focused": title == checkpointLabel,
            "clipboard_changed": clipboardChanged, "label_matched": matchesLabel, "role_matched": matchesRole,
            "foreground_and_reader_unchanged": current,
        ])
        report["readbacks"] = readbacks
        if current && role == kAXButtonRole && title == checkpointLabel && matchesLabel && matchesRole {
            report["status"] = "phrase-verified"
            report["phrase"] = String(phrase.prefix(200))
            return
        }
    }
    report["status"] = "phrase-unverified"
    throw ProbeFailure(message: "VoiceOver did not copy a fresh announcement for the focused AppKit checkpoint button.")
}

let env = ProcessInfo.processInfo.environment
try require(env["GITHUB_ACTIONS"] == "true" && env["RUNNER_ENVIRONMENT"] == "github-hosted",
            "The checkpoint runs only on a disposable GitHub-hosted desktop.")
if CommandLine.arguments.dropFirst().first == "--checkpoint" {
    runCheckpoint()
} else {
    try require(CommandLine.arguments.count == 3, "Pass an output directory and the checkpoint app executable.")
    do {
        try runObserver(URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true))
    } catch {
        fputs("\(error)\n", stderr)
        exit(1)
    }
}
