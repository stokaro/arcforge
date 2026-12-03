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
let fixture = output.appendingPathComponent("Startup.zip").path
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

func point(_ node: AXUIElement, _ name: String) throws -> CGPoint {
    guard let value = attribute(node, name as String), CFGetTypeID(value) == AXValueGetTypeID() else {
        throw Failure("Missing \(name) for startup button")
    }
    var point = CGPoint.zero
    guard AXValueGetValue(value as! AXValue, .cgPoint, &point) else { throw Failure("Invalid \(name)") }
    return point
}

func click(_ button: AXUIElement, verticalOffset: CGFloat = 0) throws {
    let origin = try point(button, "AXPosition")
    guard let value = attribute(button, "AXSize"), CFGetTypeID(value) == AXValueGetTypeID() else {
        throw Failure("Missing startup button size")
    }
    var size = CGSize.zero
    guard AXValueGetValue(value as! AXValue, .cgSize, &size), size.width > 0, size.height > 0 else {
        throw Failure("Invalid startup button size")
    }
    let center = CGPoint(x: origin.x + size.width / 2, y: origin.y + size.height / 2 + verticalOffset)
    for kind in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        guard let event = CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: center, mouseButton: .left) else {
            throw Failure("Could not construct a Quartz pointer event")
        }
        event.post(tap: .cghidEventTap)
        Thread.sleep(forTimeInterval: 0.06)
    }
}

var failure: String?
do {
    try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
                "Use the isolated hosted desktop")
    try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(),
                "The hosted runner must allow Accessibility, Quartz input, and capture")
    application.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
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
    var origin = CGPoint(x: 0, y: 28)
    guard let position = AXValueCreate(.cgPoint, &origin) else { throw Failure("Invalid window position") }
    try require(AXUIElementSetAttributeValue(window, "AXPosition" as CFString, position) == .success,
                "Could not position ArcForge")

    func startupButton() -> AXUIElement? {
        descendants(window).first {
            attribute($0, "AXIdentifier") as? String == "ArcForge.StartupOpenArchive"
        } ?? find(window, role: "AXButton", label: "Open Archive…")
    }
    func creationButton() -> AXUIElement? {
        descendants(window).first {
            attribute($0, "AXIdentifier") as? String == "ArcForge.StartupNewArchive"
        }
    }
    func creationSheet() -> AXUIElement? {
        let sheet = (attribute(window, "AXSheets") as? [AXUIElement])?.first ?? find(window, role: "AXSheet")
        return sheet.flatMap { find($0, role: "AXButton", label: "Add Files…") == nil ? nil : $0 }
    }
    func openPanel() -> AXUIElement? {
        let sheet = (attribute(window, "AXSheets") as? [AXUIElement])?.first ?? find(window, role: "AXSheet")
        return sheet.flatMap { find($0, role: "AXButton", label: "Open") == nil ? nil : $0 }
    }
    func enabledStartupButton() throws -> AXUIElement {
        try awaitState("The native Open Archive button is missing or disabled") {
            guard let button = startupButton(), attribute(button, "AXEnabled") as? Bool == true else { return nil }
            return button
        }
    }

    let button: AXUIElement
    do {
        button = try enabledStartupButton()
    } catch {
        report["exposed_buttons"] = descendants(window).filter {
            attribute($0, "AXRole") as? String == "AXButton"
        }.map { node in
            ["AXTitle", "AXDescription", "AXIdentifier", "AXEnabled"].reduce(into: [String: String]()) { entry, key in
                if let value = attribute(node, key) { entry[key] = String(describing: value) }
            }
        }
        throw error
    }
    let create = try awaitState("The native New Archive button is missing or disabled") {
        guard let create = creationButton(), attribute(create, "AXEnabled") as? Bool == true else { return nil as AXUIElement? }
        return create
    }
    try require(try point(create, "AXPosition").y > point(button, "AXPosition").y,
                "The two startup controls must be ordered vertically")
    report["both_startup_buttons_exposed"] = true
    try capture("01-empty-workspace")
    try click(create)
    _ = try awaitState("New Archive did not show the AppKit creation sheet", creationSheet)
    report["pointer_opens_creation_sheet"] = true
    try capture("05-new-archive-sheet")
    try key(53)
    _ = try awaitState("Escape did not return to the empty workspace") {
        creationSheet() == nil && creationButton().flatMap { attribute($0, "AXEnabled") as? Bool } == true ? true : nil
    }
    report["creation_cancel_restores_startup"] = true
    try key(45, .maskCommand)
    _ = try awaitState("Command-N did not show the same creation sheet", creationSheet)
    report["command_n_opens_creation_sheet"] = true
    try key(53)
    let openAfterCreation = try enabledStartupButton()
    try click(openAfterCreation)
    _ = try awaitState("Clicking Open Archive did not show an AppKit file chooser", openPanel)
    report["pointer_opens_chooser"] = true
    try capture("02-open-panel")
    try key(53)
    _ = try awaitState("Escape did not dismiss the file chooser") { openPanel() == nil ? true : nil }
    let keyButton = try enabledStartupButton()
    try click(keyButton, verticalOffset: -64)
    _ = try awaitState("The renderer did not take focus away from the startup button") {
        attribute(keyButton, "AXFocused") as? Bool == true ? nil : true
    }
    var didFocus = false
    for _ in 0..<18 where !didFocus {
        try key(48)
        RunLoop.main.run(until: Date().addingTimeInterval(0.10))
        didFocus = attribute(keyButton, "AXFocused") as? Bool == true
    }
    try require(didFocus, "Tab did not give the AppKit startup button keyboard focus")
    report["tab_focuses_open"] = true
    try capture("03-keyboard-focus")
    try key(49)
    _ = try awaitState("Space did not activate the focused startup button", openPanel)
    report["space_opens_chooser"] = true

    try key(5, [.maskCommand, .maskShift])
    Thread.sleep(forTimeInterval: 0.4)
    NSPasteboard.general.clearContents()
    try require(NSPasteboard.general.setString(fixture, forType: .string), "Could not copy the synthetic fixture path")
    try key(9, .maskCommand)
    Thread.sleep(forTimeInterval: 1.0)
    try key(36)
    Thread.sleep(forTimeInterval: 0.8)
    try key(36)
    _ = try awaitState("Choosing the ZIP did not restore the populated workspace") {
        openPanel() == nil && (attribute(window, "AXTitle") as? String)?.contains("Startup.zip") == true && startupButton() == nil && creationButton() == nil
            ? true : nil
    }
    report["choice_opens_archive_and_hides_startup_button"] = true
    try capture("04-archive-info")
    report["status"] = "passed"
} catch {
    failure = String(describing: error)
    report["reason"] = failure
    if foreground() { try? capture("failure") }
}
if application.isRunning { application.terminate(); application.waitUntilExit() }
let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
try bytes.write(to: output.appendingPathComponent("appkit-startup-create.json"))
if let failure { fputs(failure + "\n", stderr); exit(1) }
