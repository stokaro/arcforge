import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

struct ProbeFailure: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func elements(_ node: AXUIElement) -> [AXUIElement] {
    var result = [node]
    var index = 0
    while index < min(result.count, 1000) {
        result += attribute(result[index], "AXChildren") as? [AXUIElement] ?? []
        index += 1
    }
    return result
}

func named(_ node: AXUIElement, _ name: String, role: String) -> AXUIElement? {
    elements(node).first { item in
        attribute(item, "AXRole") as? String == role &&
            ["AXTitle", "AXDescription", "AXValue"].contains { attribute(item, $0) as? String == name }
    }
}

func point(_ node: AXUIElement) -> CGPoint? {
    guard let position = attribute(node, "AXPosition"), let size = attribute(node, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID()
    else { return nil }
    var origin = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &origin),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions), dimensions.height > 8
    else { return nil }
    return CGPoint(x: origin.x + dimensions.width / 2, y: origin.y + dimensions.height / 2)
}

func awaitState<T>(_ description: String, _ state: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(12)
    while Date() < deadline {
        if let result = state() { return result }
        Thread.sleep(forTimeInterval: 0.1)
    }
    throw ProbeFailure(description)
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ProbeFailure(message) }
}

let env = ProcessInfo.processInfo.environment
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
var report: [String: Any] = ["status": "failed", "harness_commit": env["GITHUB_SHA"] ?? ""]
let toolAccess = AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess()
let application = Process()
let marker = "AlphaMarker.txt"
let rootMarker = "RootMarker.txt"

func foreground() -> Bool {
    application.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
}

func shortcut(_ code: CGKeyCode, _ flags: CGEventFlags) throws {
    try require(foreground(), "ArcForge lost the foreground before a keyboard event")
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
        else { throw ProbeFailure("Could not construct a Quartz keyboard event") }
        event.flags = flags
        event.post(tap: .cghidEventTap)
    }
}

func capture(_ name: String, region: String) throws {
    try require(foreground(), "ArcForge lost the foreground before capture")
    let capture = Process()
    capture.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    capture.arguments = ["-x", "-t", "png", "-R" + region, output.appendingPathComponent(name + ".png").path]
    try capture.run()
    capture.waitUntilExit()
    try require(capture.terminationStatus == 0, "The composed macOS capture failed")
}

var failure: String?
do {
    try require(env["GITHUB_ACTIONS"] == "true" && env["RUNNER_ENVIRONMENT"] == "github-hosted", "Use a hosted macOS desktop")
    try require(toolAccess, "The macOS runner must allow Accessibility, Quartz input, and capture")
    application.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
    application.arguments = [output.appendingPathComponent("Navigation.zip").path]
    application.environment = env.merging(["ARCFORGE_PORTABLE_HOME": output.appendingPathComponent("settings").path]) { _, new in new }
    try application.run()
    let app = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 0.7)
    let window = try awaitState("ArcForge did not expose a main window") {
        attribute(app, "AXMainWindow").map { $0 as! AXUIElement }
    }
    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    _ = try awaitState("ArcForge never became active") { foreground() ? true : nil }
    var origin = CGPoint(x: 16, y: 35)
    guard let position = AXValueCreate(.cgPoint, &origin) else { throw ProbeFailure("Invalid position") }
    try require(AXUIElementSetAttributeValue(window, "AXPosition" as CFString, position) == .success, "Could not position ArcForge")
    func row(_ name: String) -> AXUIElement? { named(window, name, role: "AXRow") ?? named(window, name, role: "AXCell") }
    let first = try awaitState("Could not find the Alpha folder") { row("Alpha").flatMap(point) }
    try require(foreground(), "ArcForge lost the foreground before a folder click")
    for count: Int64 in [1, 2] {
        for kind: CGEventType in [.leftMouseDown, .leftMouseUp] {
            guard let event = CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: first, mouseButton: .left)
            else { throw ProbeFailure("Could not construct a Quartz click") }
            event.setIntegerValueField(.mouseEventClickState, value: count)
            event.post(tap: .cghidEventTap)
            Thread.sleep(forTimeInterval: 0.04)
        }
    }
    _ = try awaitState("Double-click did not open Alpha") { row(marker) != nil && row(rootMarker) == nil ? true : nil }
    guard let go = named(app, "Go", role: "AXMenuBarItem") else { throw ProbeFailure("AppKit Go menu is missing") }
    try require(AXUIElementPerformAction(go, kAXPressAction as CFString) == .success, "Could not open Go")
    let back = try awaitState("Back is missing from Go") { named(go, "Back", role: "AXMenuItem") }
    let forward = try awaitState("Forward is missing from Go") { named(go, "Forward", role: "AXMenuItem") }
    let menu: [[String: Any]] = [("Back", back), ("Forward", forward)].map { name, item in
        ["title": name, "enabled": attribute(item, "AXEnabled") as? Bool ?? false,
         "key": attribute(item, "AXMenuItemCmdChar") as? String ?? ""]
    }
    report["menu"] = menu
    try require(menu[0]["enabled"] as? Bool == true && menu[1]["enabled"] as? Bool == false,
                "The submenu does not reflect the last history position")
    try require(menu[0]["key"] as? String == "[" && menu[1]["key"] as? String == "]", "AppKit equivalents changed")
    let display = CGDisplayBounds(CGMainDisplayID())
    let captureWidth = min(980, Int(display.width))
    try capture("01-appkit-go", region: "0,0,\(captureWidth),360")
    try shortcut(53, [])
    Thread.sleep(forTimeInterval: 0.2)
    try shortcut(123, .maskAlternate)
    Thread.sleep(forTimeInterval: 0.4)
    try require(row(marker) != nil && row(rootMarker) == nil, "Option+Left changed the macOS history")
    try shortcut(33, .maskCommand)
    _ = try awaitState("Command+[ did not go back") { row(rootMarker) != nil && row(marker) == nil ? true : nil }
    try shortcut(30, .maskCommand)
    _ = try awaitState("Command+] did not go forward") { row(marker) != nil && row(rootMarker) == nil ? true : nil }
    try capture("02-appkit-forward", region: "0,0,\(captureWidth),360")
    report["input"] = "Quartz events with a foreground ArcForge AppKit window"
    report["status"] = "captured"
} catch {
    failure = String(describing: error)
    report["reason"] = failure
}
if application.isRunning { application.terminate(); application.waitUntilExit() }
let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
try bytes.write(to: output.appendingPathComponent("history.json"))
if let failure { fputs(failure + "\n", stderr); exit(1) }
