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

private func observe(executable: String, output: URL) throws {
    var report: [String: Any] = [
        "status": "incomplete",
        "os": ProcessInfo.processInfo.operatingSystemVersionString,
        "checkout": ProcessInfo.processInfo.environment["GITHUB_SHA"] ?? "",
        "trusted_ax_client": AXIsProcessTrusted(),
    ]
    defer {
        if let bytes = try? JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys]) {
            try? bytes.write(to: output.appendingPathComponent("announcement-checkpoint.json"))
        }
    }
    do {
        try require(AXIsProcessTrusted(), "The hosted desktop did not authorize the AX observer.")
        let marker = output.appendingPathComponent("post-marker")
        let child = Process()
        child.executableURL = URL(fileURLWithPath: executable)
        child.arguments = ["--control", marker.path]
        try child.run()
        defer { if child.isRunning { child.terminate() } }

        let pid = child.processIdentifier
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 0.5)
        var window: AXUIElement?
        let ready = wait(seconds: 8) {
            guard child.isRunning, let current = focusedWindow(app) else { return false }
            guard attribute(current, kAXTitleAttribute as String) as? String == initialTitle else { return false }
            window = current
            return true
        }
        guard ready, let target = window else {
            throw ProbeError(description: "The checkpoint window never became accessible.")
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

        try Data().write(to: marker, options: .withoutOverwriting)
        _ = wait(seconds: 5) {
            records.events.contains { $0["text"] as? String == phrase }
                && records.events.contains { $0["notification"] as? String == titleChanged as String }
        }
        report["checkpoint_posted"] = attribute(target, kAXTitleAttribute as String) as? String == changedTitle
        report["events"] = records.events
        try require(titleResult == .success && announcementResult == .success,
                    "The checkpoint window did not support both AX observer registrations.")
        let matched = records.events.filter { event in
            event["notification"] as? String == announcement as String
                && event["text"] as? String == phrase
                && event["priority"] as? Int == NSAccessibilityPriorityLevel.medium.rawValue
                && event["pid"] as? Int32 == pid
        }
        try require(matched.count == 1, "The AX client did not receive exactly one checkpoint announcement with its priority.")
        try require(records.events.contains { $0["notification"] as? String == titleChanged as String },
                    "The AX client did not receive the checkpoint's title change.")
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
    try require(arguments.count == 2, "Pass the control executable and an output directory.")
    do {
        try observe(executable: arguments[0], output: URL(fileURLWithPath: arguments[1], isDirectory: true))
    } catch {
        fputs("\(error)\n", stderr)
        exit(1)
    }
}
