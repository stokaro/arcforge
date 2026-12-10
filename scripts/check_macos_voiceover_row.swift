// Ask VoiceOver what it says for a focused ArcForge archive row (#41).
//
// Opens a two-entry ZIP, starts VoiceOver, moves the archive selection with
// Quartz Down-arrow events and reads VoiceOver's last phrase through its
// AppleScript interface (`content of last phrase`). The AppleScript route
// works only after VoiceOver's "Allow VoiceOver to be controlled with
// AppleScript" setting is on, which a runner can set only with SIP disabled;
// the report records every failure as it happened. The tool never presses a
// control and stops VoiceOver before it exits.
//
// Usage: check_macos_voiceover_row ARCFORGE ARCHIVE OUTPUT.json

import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

func pause(_ seconds: TimeInterval) {
    RunLoop.main.run(until: Date().addingTimeInterval(seconds))
}

func run(_ executable: String, _ arguments: [String], timeout: TimeInterval = 10) -> (Int32, String) {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: executable)
    process.arguments = arguments
    let pipe = Pipe()
    process.standardOutput = pipe
    process.standardError = pipe
    do { try process.run() } catch { return (-1, String(describing: error)) }
    let deadline = Date().addingTimeInterval(timeout)
    while process.isRunning && Date() < deadline { pause(0.1) }
    if process.isRunning {
        process.terminate()
        return (-2, "timed out after \(Int(timeout)) s")
    }
    let text = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
    return (process.terminationStatus, text.trimmingCharacters(in: .whitespacesAndNewlines))
}

func appleScript(_ source: String) -> (Int32, String) {
    run("/usr/bin/osascript", ["-e", source], timeout: 8)
}

func lastPhrase() -> (Int32, String) {
    appleScript("tell application \"VoiceOver\" to return content of last phrase")
}

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func rowLabels(_ app: AXUIElement) -> [String] {
    guard let window = attribute(app, "AXMainWindow"), CFGetTypeID(window) == AXUIElementGetTypeID() else { return [] }
    var nodes = [window as! AXUIElement]
    var labels: [String] = []
    var index = 0
    while index < nodes.count && nodes.count < 4000 {
        let node = nodes[index]
        if attribute(node, "AXRole") as? String == "AXRow" {
            for name in ["AXTitle", "AXDescription", "AXValue"] {
                if let value = attribute(node, name) as? String, !value.isEmpty { labels.append(value); break }
            }
        }
        nodes += attribute(node, "AXChildren") as? [AXUIElement] ?? []
        index += 1
    }
    return labels
}

let environment = ProcessInfo.processInfo.environment
guard environment["GITHUB_ACTIONS"] == "true", environment["RUNNER_ENVIRONMENT"] == "github-hosted",
      CommandLine.arguments.count == 4 else {
    fputs("usage on a hosted runner: check_macos_voiceover_row ARCFORGE ARCHIVE OUTPUT.json\n", stderr)
    exit(2)
}
let output = URL(fileURLWithPath: CommandLine.arguments[3])
var report: [String: Any] = [
    "status": "unverified",
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "sip": run("/usr/bin/csrutil", ["status"]).1,
    "accessibility_trusted": AXIsProcessTrusted(),
    "can_post_events": CGPreflightPostEventAccess(),
]
var events: [[String: Any]] = []
func note(_ what: String, _ detail: Any) {
    events.append(["t": String(format: "%.2f", Date().timeIntervalSince1970), "what": what, "detail": detail])
}

let application = Process()
application.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
application.arguments = [CommandLine.arguments[2]]
let settings = output.deletingLastPathComponent().appendingPathComponent("voiceover-settings", isDirectory: true)
try? FileManager.default.createDirectory(at: settings, withIntermediateDirectories: true)
application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": settings.path]) { _, new in new }
var phrases: [String] = []
var spokeRow = false
do {
    try application.run()
    let app = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 0.8)
    let deadline = Date().addingTimeInterval(20)
    while Date() < deadline && rowLabels(app).count < 2 { pause(0.2) }
    note("archive rows", rowLabels(app))

    let starter = "/System/Library/CoreServices/VoiceOver.app/Contents/MacOS/VoiceOverStarter"
    let started = run(starter, [], timeout: 15)
    note("VoiceOverStarter", ["status": started.0, "output": started.1])
    var running = false
    for _ in 0..<40 {
        if NSWorkspace.shared.runningApplications.contains(where: { $0.bundleIdentifier == "com.apple.VoiceOver" }) {
            running = true
            break
        }
        pause(0.25)
    }
    note("VoiceOver process running", running)
    pause(3)
    let ready = lastPhrase()
    note("AppleScript after start", ["status": ready.0, "output": ready.1])

    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    pause(1.5)
    let frontmost = NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
    note("ArcForge frontmost", frontmost)
    func send(_ code: CGKeyCode, _ flags: CGEventFlags) {
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
            event?.flags = flags
            event?.post(tap: .cghidEventTap)
            pause(0.04)
        }
    }
    /// The phrases VoiceOver speaks in the next moments, in order.
    func listen(_ seconds: TimeInterval) -> [String] {
        var heard: [String] = []
        let until = Date().addingTimeInterval(seconds)
        while Date() < until {
            let phrase = lastPhrase()
            if phrase.0 == 0, !phrase.1.isEmpty, heard.last != phrase.1 { heard.append(phrase.1) }
            if phrase.0 != 0 && heard.isEmpty { heard.append("error \(phrase.0): \(phrase.1)") }
            pause(0.25)
        }
        return heard
    }
    func mentionsRow(_ heard: [String]) -> Bool {
        heard.contains { $0.contains("Guide.txt") || $0.contains("Notes.txt") }
    }
    // 1. Does VoiceOver follow the keyboard selection in the archive rows?
    var followed: [[String: Any]] = []
    for press in 0..<3 {
        send(125, [])
        let heard = listen(3)
        followed.append(["key": "Down \(press + 1)", "heard": heard])
        phrases += heard
    }
    note("keyboard Down arrows", followed)
    let followsSelection = followed.contains { mentionsRow($0["heard"] as? [String] ?? []) }
    report["speaks_row_on_keyboard_selection"] = followsSelection

    // 2. Can a VoiceOver user reach the rows with VoiceOver's own keys?
    // VO is Control-Option: VO-Right moves to the next item, VO-Shift-Down
    // starts interacting with a group and VO-Shift-Up stops.
    let vo: CGEventFlags = [.maskControl, .maskAlternate]
    var trail: [[String: Any]] = []
    var reachedRow = false
    var previous: [String] = []
    var repeats = 0
    for _ in 0..<70 {
        let interact = previous.contains { $0.contains("To interact") || $0.contains("interact with") }
        let action: String
        if interact {
            action = "VO-Shift-Down"
            send(125, vo.union(.maskShift))
        } else if repeats >= 2 {
            action = "VO-Shift-Up"
            send(126, vo.union(.maskShift))
            repeats = 0
        } else {
            action = "VO-Right"
            send(124, vo)
        }
        let heard = listen(1.6)
        trail.append(["key": action, "heard": heard])
        if mentionsRow(heard) { reachedRow = true; break }
        repeats = heard.isEmpty || heard == previous ? repeats + 1 : 0
        previous = heard
    }
    note("VoiceOver navigation", trail)
    report["voiceover_navigation_reached_row"] = reachedRow
    phrases += trail.flatMap { $0["heard"] as? [String] ?? [] }
    spokeRow = mentionsRow(phrases)
} catch {
    note("launch failed", String(describing: error))
}
let quit = appleScript("tell application \"VoiceOver\" to quit")
note("quit VoiceOver", ["status": quit.0, "output": quit.1])
if NSWorkspace.shared.runningApplications.contains(where: { $0.bundleIdentifier == "com.apple.VoiceOver" }) {
    // Command-F5 toggles VoiceOver off when AppleScript cannot reach it.
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: 96, keyDown: down)
        event?.flags = .maskCommand
        event?.post(tap: .cghidEventTap)
        pause(0.05)
    }
    pause(2)
}
if application.isRunning {
    application.terminate()
    application.waitUntilExit()
}
report["events"] = events
report["phrases"] = phrases
report["status"] = spokeRow ? "spoken" : "unverified"
let data = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
try data.write(to: output)
print("VoiceOver row speech: \(report["status"]!)")
