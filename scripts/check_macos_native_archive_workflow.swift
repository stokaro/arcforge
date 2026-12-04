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


func pause(_ seconds: TimeInterval) {
    RunLoop.main.run(until: Date().addingTimeInterval(seconds))
}

func element(_ parent: AXUIElement, _ name: String) -> AXUIElement? {
    guard let value = attribute(parent, name), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
    return (value as! AXUIElement)
}

func bounds(_ node: AXUIElement) -> CGRect? {
    guard let position = attribute(node, "AXPosition"), let size = attribute(node, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID()
    else { return nil }
    var origin = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &origin),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions),
          dimensions.width > 0, dimensions.height > 0 else { return nil }
    return CGRect(origin: origin, size: dimensions)
}

let environment = ProcessInfo.processInfo.environment
try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
            "Use the isolated hosted desktop")
try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(),
            "Native desktop permissions unavailable")
try require(CommandLine.arguments.count == 3, "Pass ArcForge and an output directory")

let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let original = output.appendingPathComponent("Desktop smoke.zip")
let saved = output.appendingPathComponent("Desktop smoke edited.zip")
let expectedText = "ArcForge native desktop smoke test.\n"
let originalBytes = try Data(contentsOf: original)
let display = CGDisplayBounds(CGMainDisplayID())
let application = Process()
let preferences = output.appendingPathComponent("settings", isDirectory: true)
var report: [String: Any] = [
    "status": "failed",
    "source_commit": environment["REPLAY_SOURCE"] ?? "unknown",
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "display_points": [display.width, display.height],
    "backing_scale": NSScreen.main?.backingScaleFactor ?? 1,
]
var steps: [String: Any] = [:]
var stage = "launch"
var failure: String?

func foreground() -> Bool {
    application.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
}

func key(_ code: CGKeyCode, _ flags: CGEventFlags = []) throws {
    try require(foreground(), "ArcForge lost foreground focus before input")
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else {
            throw Failure("Could not construct a Quartz keyboard event")
        }
        event.flags = flags
        event.post(tap: .cghidEventTap)
        pause(0.06)
    }
    pause(0.18)
}

func capture(_ name: String, frame: CGRect) throws {
    let area = frame.integral.intersection(display)
    try require(!area.isNull && area.width > 0 && area.height > 0, "Invalid desktop capture area")
    let rect = [area.minX, area.minY, area.width, area.height].map { String(Int($0)) }.joined(separator: ",")
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    command.arguments = ["-x", "-t", "png", "-R" + rect, output.appendingPathComponent(name + ".png").path]
    try command.run()
    command.waitUntilExit()
    try require(command.terminationStatus == 0, "The composed AppKit capture failed")
}

func paste(_ text: String) throws {
    NSPasteboard.general.clearContents()
    try require(NSPasteboard.general.setString(text, forType: .string), "Could not set the fixture clipboard")
    try key(9, .maskCommand)
}

defer { NSPasteboard.general.clearContents() }
do {
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
    let settings = #"{"appearance":"light","window":{"width":1040,"height":700}}"#
    try Data(settings.utf8).write(to: preferences.appendingPathComponent("settings.json"))
    application.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
    application.environment = environment.merging([
        "ARCFORGE_PORTABLE_HOME": preferences.path,
    ]) { _, new in new }
    try application.run()
    let app = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 0.7)
    let window = try awaitState("ArcForge did not expose a main window") { element(app, "AXMainWindow") }
    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    _ = try awaitState("ArcForge did not become foreground") { foreground() ? true : nil }
    let frame = try awaitState("The AppKit window did not fit the active display") {
        bounds(window).flatMap { display.contains($0.integral) ? $0 : nil }
    }
    report["window_points"] = [frame.width, frame.height]

    func menuCommand(_ menuName: String, _ titles: [String], captureName: String? = nil) throws {
        let bar = try awaitState("The AppKit menu bar did not appear") { element(app, "AXMenuBar") }
        let menu = try awaitState("The \(menuName) menu did not appear") {
            find(bar, role: "AXMenuBarItem", label: menuName)
        }
        try press(menu, menuName)
        let item = try awaitState("The \(menuName) command \(titles) did not appear") {
            titles.lazy.compactMap { find(menu, role: "AXMenuItem", label: $0) }.first
        }
        if let captureName { try capture(captureName, frame: display) }
        try press(item, titles[0])
    }

    func sheetWithButton(_ label: String) -> AXUIElement? {
        let sheets = attribute(window, "AXSheets") as? [AXUIElement] ?? []
        return (sheets.first ?? find(window, role: "AXSheet")).flatMap {
            find($0, role: "AXButton", label: label) != nil ? $0 : nil
        }
    }

    func focused() -> Bool {
        guard let focused = element(app, "AXFocusedWindow") else { return false }
        return foreground() && CFEqual(focused, window)
    }

    func titleContains(_ value: String) -> Bool {
        (attribute(window, "AXTitle") as? String)?.contains(value) == true
    }

    func exposed(_ name: String) -> Bool {
        ["AXRow", "AXCell", "AXStaticText"].contains { find(window, role: $0, label: name) != nil }
    }

    func preview(_ file: String) throws -> AXUIElement {
        try key(49)
        return try awaitState("The detached \(file) Preview did not receive focus") {
            guard let child = element(app, "AXFocusedWindow"), !CFEqual(child, window),
                  (attribute(child, "AXTitle") as? String) == "\(file) — Preview" else { return nil }
            return child
        }
    }

    func closePreview(_ file: String) throws {
        try key(53)
        _ = try awaitState("Escape did not restore the archive window after \(file) Preview") {
            let windows = attribute(app, "AXWindows") as? [AXUIElement] ?? []
            let previewOpen = windows.contains { attribute($0, "AXTitle") as? String == "\(file) — Preview" }
            return !previewOpen && focused() ? true : nil
        }
    }

    stage = "file menu and system open"
    try menuCommand("File", ["Open…", "Open..."], captureName: "01-file-menu")
    _ = try awaitState("File → Open did not display the owned NSOpenPanel") { sheetWithButton("Open") }
    try capture("02-system-open", frame: frame)
    try key(5, [.maskCommand, .maskShift])
    pause(0.4)
    try paste(original.path)
    pause(0.65)
    try key(36)
    pause(0.55)
    try key(36)
    _ = try awaitState("The system picker did not open the ZIP") {
        focused() && titleContains(original.lastPathComponent) && exposed("Guide.txt") && exposed("Notes.txt")
            ? true : nil
    }
    steps["file_menu_and_owned_open_panel"] = true

    stage = "keyboard selection and detached preview"
    try key(125)
    let child = try preview("Guide.txt")
    try key(0, .maskCommand)
    try key(8, .maskCommand)
    _ = try awaitState("The preview clipboard did not match the ZIP entry") {
        NSPasteboard.general.string(forType: .string) == expectedText ? true : nil
    }
    try capture("03-detached-preview", frame: bounds(child).map { $0.union(frame) } ?? frame)
    steps["preview_clipboard_bytes"] = expectedText.utf8.count
    try closePreview("Guide.txt")
    try capture("04-workspace-focus", frame: frame)
    _ = try preview("Guide.txt")
    try closePreview("Guide.txt")
    steps["preview_focus_and_selection_restored"] = true

    stage = "stage deletion of Notes.txt"
    try key(125)
    _ = try preview("Notes.txt")
    try closePreview("Notes.txt")
    try menuCommand("Edit", ["Delete Selected"])
    _ = try awaitState("The deletion was not staged") { exposed("Guide.txt") && !exposed("Notes.txt") ? true : nil }

    stage = "cancel save as"
    try key(1, [.maskCommand, .maskShift])
    _ = try awaitState("Save As did not display the owned NSSavePanel") { sheetWithButton("Save") }
    try capture("05-system-save-as", frame: frame)
    try key(53)
    _ = try awaitState("Save As Cancel did not restore focus and keep the edit staged") {
        focused() && sheetWithButton("Save") == nil && exposed("Guide.txt") && !exposed("Notes.txt") ? true : nil
    }
    let unchangedAtCancel = try Data(contentsOf: original) == originalBytes
    try require(unchangedAtCancel && !FileManager.default.fileExists(atPath: saved.path),
                "Cancel changed the source ZIP or created the destination")
    steps["cancel_preserved_edit_and_source"] = true
    try capture("06-save-cancel-preserves-stage", frame: frame)

    stage = "complete save as"
    try key(1, [.maskCommand, .maskShift])
    _ = try awaitState("Save As did not display the owned NSSavePanel on retry") { sheetWithButton("Save") }
    try key(5, [.maskCommand, .maskShift])
    pause(0.36)
    try paste(output.path)
    pause(0.55)
    try key(36)
    pause(0.5)
    let savePanel = try awaitState("The save panel did not return from Go to Folder") { sheetWithButton("Save") }
    let nameField = try awaitState("The native Save As name field was not exposed") {
        let focusedElement = element(app, "AXFocusedUIElement")
        if let focusedElement, attribute(focusedElement, "AXRole") as? String == "AXTextField" {
            return focusedElement
        }
        return find(savePanel, role: "AXTextField")
    }
    try require(AXUIElementSetAttributeValue(nameField, "AXValue" as CFString, saved.lastPathComponent as CFString) == .success,
                "Could not enter the destination archive name in the system panel")
    let save = try awaitState("The native Save button disappeared") { find(savePanel, role: "AXButton", label: "Save") }
    try press(save, "Save")
    _ = try awaitState("The edited ZIP was not published and opened") {
        focused() && titleContains(saved.lastPathComponent) && FileManager.default.fileExists(atPath: saved.path)
            && exposed("Guide.txt") && !exposed("Notes.txt") ? true : nil
    }
    try capture("07-saved-copy", frame: frame)
    let unchanged = try Data(contentsOf: original) == originalBytes
    try require(unchanged, "Publishing the copy changed the synthetic source")
    steps["source_unchanged"] = true
    steps["successful_save_as"] = true
    report["status"] = "passed"
} catch {
    failure = String(describing: error)
    report["reason"] = failure
    try? capture("failure", frame: display)
}
if application.isRunning { application.terminate(); application.waitUntilExit() }
report["steps"] = steps
report["stage"] = stage
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("replay.json"))
if let failure { fputs(failure + "\n", stderr); exit(1) }
