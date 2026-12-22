// Run only on a test desktop with permission to observe and drive the window.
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

func pause(_ seconds: TimeInterval) {
    RunLoop.main.run(until: Date().addingTimeInterval(seconds))
}

func awaitState<T>(_ description: String, timeout: TimeInterval = 15, _ state: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(timeout)
    while Date() < deadline {
        if let result = state() { return result }
        pause(0.15)
    }
    throw Failure(description)
}

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func text(_ node: AXUIElement, _ name: String) -> String? {
    guard let value = attribute(node, name) else { return nil }
    if let string = value as? String { return string.isEmpty ? nil : string }
    return (value as? NSNumber)?.stringValue
}

func elements(_ node: AXUIElement, _ name: String = "AXChildren") -> [AXUIElement] {
    attribute(node, name) as? [AXUIElement] ?? []
}

func descendants(_ root: AXUIElement, limit: Int = 3000) -> [AXUIElement] {
    var nodes = [root]
    var index = 0
    while index < nodes.count && nodes.count < limit {
        nodes += elements(nodes[index])
        index += 1
    }
    return nodes
}

func role(_ node: AXUIElement) -> String { text(node, "AXRole") ?? "" }

func bounds(_ node: AXUIElement) -> CGRect? {
    guard let position = attribute(node, "AXPosition"), let size = attribute(node, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID() else { return nil }
    var frame = CGRect.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &frame.origin),
          AXValueGetValue(size as! AXValue, .cgSize, &frame.size),
          frame.width > 0, frame.height > 0 else { return nil }
    return frame
}

func capture(_ file: URL, _ rect: CGRect) throws {
    let area = rect.integral.intersection(CGDisplayBounds(CGMainDisplayID()))
    let region = [area.minX, area.minY, area.width, area.height].map { String(Int($0)) }.joined(separator: ",")
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    command.arguments = ["-x", "-R" + region, file.path]
    try command.run()
    command.waitUntilExit()
    try require(command.terminationStatus == 0, "Could not capture the workspace.")
}

func observe(_ folder: URL) throws {
    try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(),
                "The test desktop needs Accessibility, input and Screen Recording.")
    let app = Process()
    let file = { (name: String) in folder.appendingPathComponent(name) }
    app.executableURL = file("arcforge")
    app.arguments = ["--show-alerts", file("shown.jsonl").path, file("answers.jsonl").path,
                     "--", file("Workshop.zip").path]
    try app.run()
    defer { if app.isRunning { app.terminate() } }
    let pid = app.processIdentifier
    let element = AXUIElementCreateApplication(pid)
    let window = try awaitState("ArcForge did not show a window.", timeout: 45) {
        elements(element, "AXWindows").first { bounds($0) != nil }
    }
    pause(1.8)
    _ = NSRunningApplication(processIdentifier: pid)?.activate(options: [.activateAllWindows])
    let foreground = { NSWorkspace.shared.frontmostApplication?.processIdentifier == pid }
    _ = try awaitState("ArcForge is not in front.") { foreground() ? true : nil }
    guard let frame = bounds(window) else { throw Failure("No workspace bounds.") }
    let display = CGDisplayBounds(CGMainDisplayID())
    print("Display \(display), backing scale \(NSScreen.main?.backingScaleFactor ?? 0), window \(frame)")
    let source = CGEventSource(stateID: .hidSystemState)
    let point = CGPoint(x: frame.minX + 370, y: frame.minY + 205)
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: point,
                mouseButton: .left)?.post(tap: .cghidEventTap)
        pause(0.08)
    }
    var count = 0
    do {
        for (name, action) in [("01-level", "Level 1"), ("02-dictionary", "Choose File…")] {
            for code: CGKeyCode in [36, 53] {
                let labels = try awaitState("Missing \(name) actions.") { () -> [String]? in
                    let nodes = elements(element, "AXWindows").flatMap { descendants($0) }
                    let buttons = nodes.filter { role($0) == "AXButton" }.compactMap { text($0, "AXTitle") }
                    return buttons.contains(action) && buttons.contains("Cancel") ? buttons : nil
                }
                print(name, code, labels)
                pause(0.7)
                try require(foreground(), "The dialog lost focus.")
                if code == 36 { try capture(file(name + ".png"), bounds(window) ?? frame) }
                for down in [true, false] {
                    CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: down)?.post(tap: .cghidEventTap)
                    pause(0.05)
                }
                count += 1
                _ = try awaitState("No answer from ArcForge.") {
                    guard let reply = try? String(contentsOf: file("answers.jsonl"), encoding: .utf8) else { return nil as Bool? }
                    return reply.split(separator: "\n").count == count ? true : nil
                }
                pause(0.3)
            }
        }
        _ = try awaitState("ArcForge did not stop.") { app.isRunning ? nil : true }
        try require(app.terminationStatus == 0, "ArcForge exited with an error.")
    } catch {
        try? capture(file("failure.png"), frame)
        throw error
    }
}

do {
    try observe(URL(fileURLWithPath: CommandLine.arguments[1]).standardizedFileURL)
} catch {
    print(error)
    exit(1)
}
