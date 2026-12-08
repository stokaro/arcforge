import AppKit
import ApplicationServices
import Foundation

private let initialTitle = "Archive announcement checkpoint"
private let changedTitle = "Archive announcement posted"
private let phrase = "ArcForge announcement checkpoint."
private let announcement = kAXAnnouncementRequestedNotification as CFString
private let titleChanged = kAXTitleChangedNotification as CFString

private struct ProbeError: Error, CustomStringConvertible {
    let description: String
}

private func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ProbeError(description: message) }
}

private func wait(seconds: TimeInterval, _ predicate: () -> Bool) -> Bool {
    let deadline = ProcessInfo.processInfo.systemUptime + seconds
    while ProcessInfo.processInfo.systemUptime < deadline {
        if predicate() { return true }
        RunLoop.current.run(until: Date().addingTimeInterval(0.06))
    }
    return predicate()
}

private func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}

private func focusedWindow(_ app: AXUIElement) -> AXUIElement? {
    guard let value = attribute(app, kAXFocusedWindowAttribute as String),
          CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
    return unsafeDowncast(value, to: AXUIElement.self)
}

private func workspaceContains(_ window: AXUIElement, _ text: String) -> Bool {
    var pending = [window]
    var remaining = 550
    while let element = pending.popLast(), remaining > 0 {
        remaining -= 1
        for key in [kAXTitleAttribute, kAXValueAttribute, kAXDescriptionAttribute] {
            if let value = attribute(element, key as String) as? String, value.contains(text) {
                return true
            }
        }
        if let children = attribute(element, kAXChildrenAttribute as String) as? [AXUIElement] {
            pending.append(contentsOf: children.reversed())
        }
    }
    return false
}

private final class Records {
    var events = [[String: Any]]()
}

@MainActor
private func runControl(marker: URL) {
    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    app.finishLaunching()
    let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 420, height: 160),
        styleMask: [.titled, .closable], backing: .buffered, defer: false
    )
    window.title = initialTitle
    window.center()
    window.makeKeyAndOrderFront(nil)
    app.activate()
    let timer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { timer in
        if FileManager.default.fileExists(atPath: marker.path) {
            timer.invalidate()
            MainActor.assumeIsolated {
                NSAccessibility.post(element: window, notification: .announcementRequested, userInfo: [
                    .announcement: phrase,
                    .priority: NSAccessibilityPriorityLevel.medium.rawValue,
                ])
                window.title = changedTitle
            }
        }
    }
    withExtendedLifetime((timer, window)) { app.run() }
}

private func closeArchive(pid: pid_t) throws {
    try require(CGPreflightPostEventAccess(), "The hosted desktop does not permit keyboard input.")
    try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == pid,
                "ArcForge lost keyboard focus before Command-W.")
    guard let commandDown = CGEvent(keyboardEventSource: nil, virtualKey: 55, keyDown: true),
          let down = CGEvent(keyboardEventSource: nil, virtualKey: 13, keyDown: true),
          let up = CGEvent(keyboardEventSource: nil, virtualKey: 13, keyDown: false),
          let commandUp = CGEvent(keyboardEventSource: nil, virtualKey: 55, keyDown: false) else {
        throw ProbeError(description: "Could not create Command-W keyboard events.")
    }
    for event in [commandDown, down, up] { event.flags = .maskCommand }
    commandDown.type = .flagsChanged
    commandUp.type = .flagsChanged
    for event in [commandDown, down, up, commandUp] { event.post(tap: .cghidEventTap) }
}

private func observe(executable: String, output: URL, archive: URL? = nil) throws {
    let targetPhrase = archive == nil ? phrase : "Archive closed."
    var report: [String: Any] = [
        "status": "incomplete",
        "os": ProcessInfo.processInfo.operatingSystemVersionString,
        "checkout": ProcessInfo.processInfo.environment["GITHUB_SHA"] ?? "",
        "trusted_ax_client": AXIsProcessTrusted(),
        "mode": archive == nil ? "appkit-control" : "arcforge-close",
    ]
    defer {
        if let bytes = try? JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys]) {
            try? bytes.write(to: output.appendingPathComponent(archive == nil ? "announcement-checkpoint.json" : "archive-status.json"))
        }
    }
    do {
        try require(AXIsProcessTrusted(), "The hosted desktop did not authorize the AX observer.")
        let marker = output.appendingPathComponent("post-marker")
        let child = Process()
        child.executableURL = URL(fileURLWithPath: executable)
        let original: Data?
        if let archive {
            original = try Data(contentsOf: archive)
            let settings = output.appendingPathComponent("settings", isDirectory: true)
            try FileManager.default.createDirectory(at: settings, withIntermediateDirectories: false)
            var environment = ProcessInfo.processInfo.environment
            environment["ARCFORGE_PORTABLE_HOME"] = settings.path
            child.environment = environment
            child.arguments = [archive.path]
        } else {
            original = nil
            child.arguments = ["--control", marker.path]
        }
        try child.run()
        defer { if child.isRunning { child.terminate() } }

        let pid = child.processIdentifier
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 0.5)
        var window: AXUIElement?
        let ready = wait(seconds: 8) {
            guard child.isRunning, let current = focusedWindow(app) else { return false }
            guard let title = attribute(current, kAXTitleAttribute as String) as? String else { return false }
            if let archive {
                guard title.contains(archive.lastPathComponent) else { return false }
                guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid else {
                    _ = NSRunningApplication(processIdentifier: pid)?.activate()
                    return false
                }
            } else if title != initialTitle {
                return false
            }
            report["title_before"] = title
            window = current
            return true
        }
        guard ready, let target = window else {
            throw ProbeError(description: "The expected window never became accessible.")
        }

        if archive != nil {
            // AccessKit initializes its content tree when an accessibility
            // client traverses the view. Reading AppKit's window title
            // alone does not activate that adapter.
            let treeActive = wait(seconds: 6) { workspaceContains(target, "notes.txt") }
            report["archive_member_in_ax_tree"] = treeActive
            try require(treeActive, "The AX client did not reach ArcForge's archive content tree.")
        }
        let records = Records()
        let context = Unmanaged.passUnretained(records).toOpaque()
        var observer: AXObserver?
        let creation = AXObserverCreateWithInfoCallback(pid, { _, element, notice, info, context in
            guard let context else { return }
            let records = Unmanaged<Records>.fromOpaque(context).takeUnretainedValue()
            let fields = info as NSDictionary
            var owner: pid_t = 0
            AXUIElementGetPid(element, &owner)
            records.events.append([
                "notification": notice as String,
                "pid": owner,
                "text": fields[kAXAnnouncementKey as String] as? String ?? "",
                "priority": fields[kAXPriorityKey as String] as? Int ?? -1,
            ])
        }, &observer)
        report["observer_creation"] = creation.rawValue
        guard creation == .success, let observer else { throw ProbeError(description: "AXObserver creation failed.") }
        let titleResult = AXObserverAddNotification(observer, target, titleChanged, context)
        let announcementResult = AXObserverAddNotification(observer, target, announcement, context)
        report["title_registration"] = titleResult.rawValue
        report["announcement_registration"] = announcementResult.rawValue
        let source = AXObserverGetRunLoopSource(observer)
        CFRunLoopAddSource(CFRunLoopGetCurrent(), source, .defaultMode)
        defer { CFRunLoopRemoveSource(CFRunLoopGetCurrent(), source, .defaultMode) }

        if archive == nil {
            try Data().write(to: marker, options: .withoutOverwriting)
        } else {
            try closeArchive(pid: pid)
        }
        _ = wait(seconds: 5) {
            records.events.contains { $0["text"] as? String == targetPhrase }
                && records.events.contains { $0["notification"] as? String == titleChanged as String }
        }
        report["events"] = records.events
        let finalTitle = attribute(target, kAXTitleAttribute as String) as? String ?? ""
        report["title_after"] = finalTitle
        if let archive {
            let foreground = NSWorkspace.shared.frontmostApplication?.processIdentifier == pid
            let unchanged = try Data(contentsOf: archive) == original
            let sameWindow = focusedWindow(app).map { CFEqual($0, target) } ?? false
            report["foreground_preserved"] = foreground
            report["focused_window_preserved"] = sameWindow
            report["fixture_unchanged"] = unchanged
            report["closed_status_in_ax_tree"] = workspaceContains(target, targetPhrase)
            try require(foreground && sameWindow && unchanged && finalTitle == "Untitled",
                        "Command-W did not leave the same focused ArcForge window with the original fixture.")
        } else {
            report["checkpoint_posted"] = finalTitle == changedTitle
        }
        try require(titleResult == .success && announcementResult == .success,
                    "The window did not support both AX observer registrations.")
        let matched = records.events.filter { event in
            event["notification"] as? String == announcement as String
                && event["text"] as? String == targetPhrase
                && event["priority"] as? Int == NSAccessibilityPriorityLevel.medium.rawValue
                && event["pid"] as? Int32 == pid
        }
        try require(matched.count == 1, "The AX client did not receive exactly one expected announcement with its priority.")
        try require(records.events.contains { $0["notification"] as? String == titleChanged as String },
                    "The AX client did not receive the window title change.")
        report["status"] = "passed"
    } catch {
        report["error"] = String(describing: error)
        throw error
    }
}

let environment = ProcessInfo.processInfo.environment
try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
            "The announcement checkpoint requires a disposable hosted desktop.")
let arguments = Array(CommandLine.arguments.dropFirst())
if arguments.count == 2 && arguments[0] == "--control" {
    MainActor.assumeIsolated { runControl(marker: URL(fileURLWithPath: arguments[1])) }
} else {
    do {
        if arguments.count == 4 && arguments[0] == "--arcforge" {
            try observe(executable: arguments[1], output: URL(fileURLWithPath: arguments[3], isDirectory: true),
                        archive: URL(fileURLWithPath: arguments[2]))
        } else {
            try require(arguments.count == 2, "Pass the control executable and an output directory.")
            try observe(executable: arguments[0], output: URL(fileURLWithPath: arguments[1], isDirectory: true))
        }
    } catch {
        fputs("\(error)\n", stderr)
        exit(1)
    }
}
