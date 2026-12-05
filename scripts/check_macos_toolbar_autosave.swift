import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

struct ReplayFailure: Error, CustomStringConvertible {
    let description: String
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ReplayFailure(description: message) }
}

func pause(_ seconds: TimeInterval) {
    RunLoop.current.run(until: Date().addingTimeInterval(seconds))
}

func wait<T>(_ message: String, for value: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(6)
    repeat {
        if let result = value() { return result }
        pause(0.1)
    } while Date() < deadline
    throw ReplayFailure(description: message)
}

func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else { return nil }
    return value
}

func element(_ parent: AXUIElement, _ name: String) -> AXUIElement? {
    guard let value = attribute(parent, name), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
    return (value as! AXUIElement)
}

func string(_ element: AXUIElement, _ name: String) -> String? {
    attribute(element, name) as? String
}

func children(_ element: AXUIElement) -> [AXUIElement] {
    attribute(element, "AXChildren") as? [AXUIElement] ?? []
}

func tree(_ element: AXUIElement, depth: Int = 7) -> [AXUIElement] {
    guard depth > 0 else { return [] }
    return [element] + children(element).prefix(50).flatMap { tree($0, depth: depth - 1) }
}

func bounds(_ element: AXUIElement) -> CGRect? {
    guard let position = attribute(element, "AXPosition"), CFGetTypeID(position) == AXValueGetTypeID(),
          let size = attribute(element, "AXSize"), CFGetTypeID(size) == AXValueGetTypeID() else { return nil }
    var point = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &point),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions) else { return nil }
    let rect = CGRect(origin: point, size: dimensions)
    return rect.isEmpty ? nil : rect
}

func snapshot(_ root: AXUIElement, at url: URL) throws {
    let nodes: [[String: Any]] = tree(root).prefix(400).map { node in
        let fields = ["AXRole", "AXSubrole", "AXTitle", "AXDescription", "AXIdentifier", "AXPlaceholderValue"]
        var attributes: [String: Any] = [:]
        for field in fields { attributes[field] = string(node, field) }
        if let rect = bounds(node) {
            attributes["bounds"] = [rect.minX, rect.minY, rect.width, rect.height]
        }
        return attributes
    }
    try JSONSerialization.data(withJSONObject: nodes, options: [.prettyPrinted, .sortedKeys]).write(to: url)
}

func capture(_ window: AXUIElement, at url: URL) throws {
    guard let frame = bounds(window) else { throw ReplayFailure(description: "No window bounds") }
    let region = [frame.minX, frame.minY, frame.width, frame.height].map { String(Int($0.rounded())) }
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    process.arguments = ["-x", "-R", region.joined(separator: ","), url.path]
    try process.run()
    process.waitUntilExit()
    try require(process.terminationStatus == 0, "Could not capture \(url.lastPathComponent)")
}

func press(_ element: AXUIElement, _ name: String) throws {
    try require(AXUIElementPerformAction(element, kAXPressAction as CFString) == .success, "Could not press \(name)")
}

func viewItem(_ app: AXUIElement, _ title: String) throws -> AXUIElement {
    let view = try wait("View menu is unavailable") {
        element(app, "AXMenuBar").flatMap { children($0).first { string($0, "AXTitle") == "View" } }
    }
    try press(view, "View")
    return try wait("View does not expose \(title)") {
        tree(view, depth: 4).first { string($0, "AXTitle") == title }
    }
}

func quit(_ application: Process) throws {
    guard let running = NSRunningApplication(processIdentifier: application.processIdentifier) else {
        throw ReplayFailure(description: "ArcForge exited before Quit")
    }
    try require(running.terminate(), "ArcForge did not accept Quit")
    _ = try wait("ArcForge ignored Quit") { application.isRunning ? nil : true }
}

func openWorkspace(_ executable: URL, fixture: URL, settings: URL) throws -> (Process, AXUIElement, AXUIElement) {
    let application = Process()
    application.executableURL = executable
    application.arguments = [fixture.path]
    application.environment = ProcessInfo.processInfo.environment.merging([
        "ARCFORGE_PORTABLE_HOME": settings.path,
    ]) { _, current in current }
    try application.run()
    do {
        let app = AXUIElementCreateApplication(application.processIdentifier)
        let window = try wait("ArcForge did not expose a native main window") {
            _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
            return element(app, "AXMainWindow")
        }
        _ = try wait("The archive and native toolbar did not become ready") {
            NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier &&
                string(window, "AXTitle")?.contains(fixture.lastPathComponent) == true &&
                toolbar(window) != nil ? true : nil
        }
        return (application, app, window)
    } catch {
        if application.isRunning { application.terminate() }
        throw error
    }
}

func toolbar(_ window: AXUIElement) -> AXUIElement? {
    element(window, "AXToolbar") ?? tree(window, depth: 3).first { string($0, "AXRole") == "AXToolbar" }
}

func searchField(_ window: AXUIElement) -> AXUIElement? {
    toolbar(window).flatMap { tree($0).first {
        string($0, "AXSubrole") == "AXSearchField" || string($0, "AXPlaceholderValue") == "Search"
    } }
}

func doneButton(_ window: AXUIElement) -> AXUIElement? {
    tree(window).first { string($0, "AXRole") == "AXButton" && string($0, "AXTitle") == "Done" }
}

func drag(_ start: CGPoint, to end: CGPoint) throws {
    func post(_ kind: CGEventType, _ point: CGPoint) throws {
        guard let event = CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: point, mouseButton: .left) else {
            throw ReplayFailure(description: "Could not create pointer event")
        }
        event.post(tap: .cghidEventTap)
    }
    try post(.mouseMoved, start)
    try post(.leftMouseDown, start)
    for step in 1...14 {
        let portion = Double(step) / 14
        try post(.leftMouseDragged, CGPoint(x: start.x + portion * (end.x - start.x),
                                           y: start.y + portion * (end.y - start.y)))
        pause(0.025)
    }
    try post(.leftMouseUp, end)
}

let environment = ProcessInfo.processInfo.environment
try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "Use an isolated hosted desktop")
try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
            "Native desktop permissions unavailable")
try require(CommandLine.arguments.count == 4, "Pass the packaged executable, original fixture, and output directory")
let executable = URL(fileURLWithPath: CommandLine.arguments[1])
let fixture = URL(fileURLWithPath: CommandLine.arguments[2])
let output = URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true)
let originalArchive = try Data(contentsOf: fixture)
let settings = output.appendingPathComponent("settings", isDirectory: true)
try FileManager.default.createDirectory(at: settings, withIntermediateDirectories: false)
let display = CGDisplayBounds(CGMainDisplayID())
let size: [String: Double] = ["width": min(1400, display.width - 100), "height": min(740, display.height - 100)]
try JSONSerialization.data(withJSONObject: ["window": size, "appearance": "light"])
    .write(to: settings.appendingPathComponent("settings.json"))

func save(_ window: AXUIElement, _ name: String) throws {
    try snapshot(window, at: output.appendingPathComponent(name + ".json"))
    try capture(window, at: output.appendingPathComponent(name + ".png"))
}

func run() throws {
    let (app, target, window) = try openWorkspace(executable, fixture: fixture, settings: settings)
    defer { if app.isRunning { app.terminate() } }
    _ = try wait("The packaged toolbar has no visible Search item") { searchField(window) }
    try save(window, "01-default")
    try press(viewItem(target, "Customize Toolbar…"), "Customize Toolbar")
    let done: AXUIElement
    do {
        done = try wait("The native toolbar palette did not open") { doneButton(window) }
    } catch {
        try save(window, "02-palette-diagnostic")
        throw error
    }
    try save(window, "02-palette")
    guard let search = searchField(window), let field = bounds(search), let frame = bounds(window) else {
        throw ReplayFailure(description: "The active palette did not expose a visible toolbar Search field")
    }
    try drag(CGPoint(x: field.midX, y: field.midY), to: CGPoint(x: frame.midX, y: frame.midY))
    try press(done, "Done")
    _ = try wait("Search was still in the toolbar after customization") { searchField(window) == nil ? true : nil }
    try press(viewItem(target, "Toolbar Text Only"), "Toolbar Text Only")
    try save(window, "03-customized")
    try quit(app)

    let (restarted, newTarget, newWindow) = try openWorkspace(executable, fixture: fixture, settings: settings)
    defer { if restarted.isRunning { restarted.terminate() } }
    try save(newWindow, "04-restarted")
    try require(searchField(newWindow) == nil, "The removed Search item returned after relaunch")
    let textOnly = try viewItem(newTarget, "Toolbar Text Only")
    let mark = string(textOnly, "AXMenuItemMarkChar")
    try require(mark?.isEmpty == false, "The native View menu did not mark Text Only after relaunch")
    try press(textOnly, "Toolbar Text Only")
    try press(viewItem(newTarget, "Customize Toolbar…"), "Customize Toolbar")
    let restoredPalette = try wait("The palette could not reopen after relaunch") { doneButton(newWindow) }
    try save(newWindow, "05-reopened-palette")
    try press(restoredPalette, "Done")
    try quit(restarted)
    let archiveUnchanged = try Data(contentsOf: fixture) == originalArchive
    try require(archiveUnchanged, "The archive changed during toolbar customization")
}

do {
    try run()
} catch {
    FileHandle.standardError.write(Data("Toolbar replay: \(error)\n".utf8))
    exit(1)
}
