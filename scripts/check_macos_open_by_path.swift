import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw Failure(message) }
}

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func descendants(_ root: AXUIElement) -> [AXUIElement] {
    var nodes = [root]
    var index = 0
    while index < min(nodes.count, 1000) {
        nodes += attribute(nodes[index], "AXChildren") as? [AXUIElement] ?? []
        index += 1
    }
    return nodes
}

func find(_ root: AXUIElement, role: String, label: String? = nil) -> AXUIElement? {
    descendants(root).first { node in
        guard attribute(node, "AXRole") as? String == role else { return false }
        guard let label else { return true }
        return ["AXTitle", "AXDescription", "AXValue"].contains {
            attribute(node, $0) as? String == label
        }
    }
}

func awaitState<T>(_ description: String, _ state: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(12)
    while Date() < deadline {
        if let result = state() { return result }
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
    }
    throw Failure(description)
}

func press(_ element: AXUIElement, _ label: String) throws {
    try require(AXUIElementPerformAction(element, kAXPressAction as CFString) == .success,
                "Could not press \(label)")
}

let environment = ProcessInfo.processInfo.environment
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let first = output.appendingPathComponent("First.zip").path
let second = output.appendingPathComponent("Second Archive.zip").path
let application = Process()
var report: [String: Any] = ["status": "failed", "harness_commit": environment["GITHUB_SHA"] ?? ""]

func foreground() -> Bool {
    application.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
}

func key(_ code: CGKeyCode, _ flags: CGEventFlags = []) throws {
    try require(foreground(), "ArcForge lost the foreground before a keyboard event")
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
        else { throw Failure("Could not construct a Quartz keyboard event") }
        event.flags = flags
        event.post(tap: .cghidEventTap)
        Thread.sleep(forTimeInterval: 0.06)
    }
}

func capture(_ name: String) throws {
    try require(foreground(), "ArcForge lost the foreground before capture")
    let display = CGDisplayBounds(CGMainDisplayID())
    let width = min(Int(display.width), 1280)
    let height = min(Int(display.height), 740)
    let capture = Process()
    capture.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    capture.arguments = [
        "-x", "-t", "png", "-R0,22,\(width),\(height - 22)",
        output.appendingPathComponent(name + ".png").path,
    ]
    try capture.run()
    capture.waitUntilExit()
    try require(capture.terminationStatus == 0, "The composed macOS capture failed")
}

var failure: String?
do {
    try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
                "Use the isolated hosted desktop")
    try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(),
                "The hosted runner must allow Accessibility, Quartz input, and capture")
    application.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
    application.arguments = [first]
    application.environment = environment.merging([
        "ARCFORGE_PORTABLE_HOME": output.appendingPathComponent("settings").path,
    ]) { _, new in new }
    try application.run()
    let app = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 0.7)
    let window = try awaitState("ArcForge did not expose a main window") {
        attribute(app, "AXMainWindow").map { $0 as! AXUIElement }
    }
    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    _ = try awaitState("ArcForge never became active") { foreground() ? true : nil }
    var origin = CGPoint(x: 16, y: 35)
    guard let position = AXValueCreate(.cgPoint, &origin) else { throw Failure("Invalid position") }
    try require(AXUIElementSetAttributeValue(window, "AXPosition" as CFString, position) == .success,
                "Could not position ArcForge")
    _ = try awaitState("Initial archive did not open") {
        (attribute(window, "AXTitle") as? String)?.contains("First.zip") == true ? true : nil
    }

    func sheet() -> AXUIElement? {
        (attribute(window, "AXSheets") as? [AXUIElement])?.first ?? find(window, role: "AXSheet")
    }

    func openPrompt() throws -> AXUIElement {
        let file = try awaitState("AppKit File menu is missing") { find(app, role: "AXMenuBarItem", label: "File") }
        try press(file, "File")
        let command = try awaitState("Open by Path is missing from File") {
            find(file, role: "AXMenuItem", label: "Open by Path…")
        }
        try press(command, "Open by Path")
        return try awaitState("Open by Path did not attach a native sheet", sheet)
    }

    let firstSheet = try openPrompt()
    let field = try awaitState("The native path text field is missing") { find(firstSheet, role: "AXTextField") }
    let open = try awaitState("The native Open button is missing") { find(firstSheet, role: "AXButton", label: "Open") }
    try require(attribute(field, "AXValue") as? String == first, "The initial path is incorrect")
    try key(0, .maskCommand)
    try key(51)
    _ = try awaitState("Typing did not reach the focused path field, or Open stayed enabled with an empty field") {
        attribute(field, "AXValue") as? String == "" && attribute(open, "AXEnabled") as? Bool == false ? true : nil
    }
    report["focused_and_empty_disables_open"] = true
    NSPasteboard.general.clearContents()
    try require(NSPasteboard.general.setString(second, forType: .string), "Could not put the fixture path on the clipboard")
    try key(9, .maskCommand)
    _ = try awaitState("Pasting the new path did not enable Open") {
        attribute(field, "AXValue") as? String == second && attribute(open, "AXEnabled") as? Bool == true ? true : nil
    }
    try capture("01-path-sheet")
    try key(53)
    _ = try awaitState("Escape did not dismiss the sheet and restore the first archive") {
        sheet() == nil && (attribute(window, "AXTitle") as? String)?.contains("First.zip") == true ? true : nil
    }
    report["escape_keeps_archive"] = true
    let reopenedSheet = try openPrompt()
    let reopenedField = try awaitState("The reopened native path field is missing") { find(reopenedSheet, role: "AXTextField") }
    try require(attribute(reopenedField, "AXValue") as? String == second, "Escape did not preserve the path draft")
    report["escape_keeps_draft"] = true
    try key(36)
    _ = try awaitState("Return did not open the second archive") {
        sheet() == nil && (attribute(window, "AXTitle") as? String)?.contains("Second Archive.zip") == true ? true : nil
    }
    try capture("02-second-archive")
    report["return_opens_archive"] = true
    report["status"] = "passed"
} catch {
    failure = String(describing: error)
    report["reason"] = failure
    if foreground() { try? capture("failure") }
}
if application.isRunning { application.terminate(); application.waitUntilExit() }
let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
try bytes.write(to: output.appendingPathComponent("appkit-open-by-path.json"))
if let failure { fputs(failure + "\n", stderr); exit(1) }
