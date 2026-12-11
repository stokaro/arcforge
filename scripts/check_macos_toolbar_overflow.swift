// Compare the toolbar's overflow menu with the buttons that are not in the
// toolbar, in the packaged macOS application (#777).
//
// The toolbar shows icons and text here, so one group of buttons leaves it at
// 1050 points and two at 900. At each width the check opens the menu with a
// click. The menu must have each hidden button and no other, and an item is
// enabled when its button is. The state of the buttons comes from the window
// at a width where the toolbar has all of them.
//
// Usage: check_macos_toolbar_overflow ARCFORGE_APP NEW_DIRECTORY
// Run it only on a disposable hosted runner: it clicks on the real desktop
// and changes ArcForge's saved toolbar.

import AppKit
import ApplicationServices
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

func awaitState<T>(_ description: String, timeout: TimeInterval = 20, _ state: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(timeout)
    while Date() < deadline {
        if let result = state() { return result }
        pause(0.1)
    }
    throw Failure(description)
}

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func elements(_ node: AXUIElement) -> [AXUIElement] { attribute(node, "AXChildren") as? [AXUIElement] ?? [] }

func descendants(_ root: AXUIElement) -> [AXUIElement] {
    var nodes = [root]
    var index = 0
    while index < nodes.count && nodes.count < 1000 {
        nodes += elements(nodes[index])
        index += 1
    }
    return nodes
}

func role(_ node: AXUIElement) -> String { attribute(node, "AXRole") as? String ?? "" }

func name(_ node: AXUIElement) -> String {
    for key in ["AXTitle", "AXDescription"] {
        if let text = attribute(node, key) as? String, !text.isEmpty { return text }
    }
    return ""
}

func enabled(_ node: AXUIElement) -> Bool { (attribute(node, "AXEnabled") as? NSNumber)?.boolValue ?? false }

func bounds(_ node: AXUIElement) -> CGRect? {
    guard let position = attribute(node, "AXPosition"), let size = attribute(node, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID() else { return nil }
    var frame = CGRect.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &frame.origin),
          AXValueGetValue(size as! AXValue, .cgSize, &frame.size),
          frame.width > 0, frame.height > 0 else { return nil }
    return frame
}

let environment = ProcessInfo.processInfo.environment
try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
            "Run this only on a disposable hosted runner")
try require(AXIsProcessTrusted() && CGPreflightPostEventAccess(), "Accessibility or input permission is unavailable")
try require(CommandLine.arguments.count == 3, "Pass ArcForge.app and a new directory")

/// The two groups that leave the toolbar, as their items are named.
let groups = [("Archive", ["Extract", "Save", "Test", "Move"]), ("Files", ["Add", "View", "Delete", "New Folder"])]
let app = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let home = output.appendingPathComponent("home", isDirectory: true)
let archive = output.appendingPathComponent("Overflow.zip")
let process = Process()
var steps: [[String: Any]] = []
var failures: [String] = []

try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
let settings = #"{"appearance":"light","window":{"width":1180,"height":700}}"#
try Data(settings.utf8).write(to: home.appendingPathComponent("settings.json"))
let source = output.appendingPathComponent("Report.txt")
try Data("overflow\n".utf8).write(to: source)
let zip = Process()
zip.executableURL = URL(fileURLWithPath: "/usr/bin/zip")
zip.arguments = ["-q", "-j", archive.path, source.path]
try zip.run()
zip.waitUntilExit()
try require(zip.terminationStatus == 0, "zip did not make the archive")

try makeRoom()
process.executableURL = app.appendingPathComponent("Contents/MacOS/arcforge")
process.arguments = [archive.path]
process.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { $1 }
process.standardOutput = FileHandle.nullDevice
process.standardError = FileHandle.nullDevice
try process.run()
let arcforge = AXUIElementCreateApplication(process.processIdentifier)
AXUIElementSetMessagingTimeout(arcforge, 5)

func window() -> AXUIElement? {
    (attribute(arcforge, "AXWindows") as? [AXUIElement] ?? []).first { name($0) == archive.lastPathComponent }
}

func toolbar() -> [AXUIElement] {
    window().flatMap { elements($0).first { role($0) == "AXToolbar" } }.map(descendants) ?? []
}

/// The buttons in the toolbar: their names, and whether each is enabled.
func buttons() -> [String: Bool] {
    let names = Set(groups.flatMap(\.1))
    return Dictionary(toolbar().map { (name($0), enabled($0)) }.filter { names.contains($0.0) }, uniquingKeysWith: { $0 || $1 })
}

func overflowButton() -> AXUIElement? {
    toolbar().first { role($0) == "AXPopUpButton" && name($0).lowercased().hasPrefix("more") }
}

/// The overflow menu, when it is open.
func overflowMenu() -> AXUIElement? {
    (elements(arcforge) + toolbar()).first { role($0) == "AXMenu" && bounds($0) != nil && !elements($0).isEmpty }
}

/// The hosted display can be 1024 points wide. A larger mode lasts only as long
/// as this program runs.
func makeRoom() throws {
    let display = CGMainDisplayID()
    if CGDisplayBounds(display).width >= 1280 { return }
    let modes = CGDisplayCopyAllDisplayModes(display, nil) as? [CGDisplayMode] ?? []
    let wide = modes.filter { $0.isUsableForDesktopGUI() && $0.width >= 1280 && $0.height >= 800 }
    guard let mode = wide.min(by: { $0.width < $1.width }) else { throw Failure("the display has no mode 1280 points wide") }
    var configuration: CGDisplayConfigRef?
    try require(CGBeginDisplayConfiguration(&configuration) == .success
        && CGConfigureDisplayWithDisplayMode(configuration, display, mode, nil) == .success
        && CGCompleteDisplayConfiguration(configuration, .forAppOnly) == .success, "the display keeps its mode")
    _ = try awaitState("the display is not 1280 points wide") { CGDisplayBounds(display).width >= 1280 ? true : nil }
}

func resize(_ width: CGFloat) throws {
    let current = try awaitState("there is no window") { window() }
    var size = CGSize(width: width, height: 700)
    guard let value = AXValueCreate(.cgSize, &size) else { throw Failure("no size") }
    AXUIElementSetAttributeValue(current, "AXSize" as CFString, value)
    _ = try awaitState("the window is not \(width) points wide") { bounds(current)?.width == width ? true : nil }
    // The toolbar moves its items after the window has its new size.
    var last: [String: Bool]?
    var same = 0
    _ = try awaitState("the toolbar does not settle") { () -> Bool? in
        let now = buttons()
        same = now == last ? same + 1 : 0
        last = now
        return same >= 8 ? true : nil
    }
}

func click(_ node: AXUIElement) throws {
    guard let frame = bounds(node) else { throw Failure("\(name(node)) has no frame") }
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        CGEvent(mouseEventSource: CGEventSource(stateID: .hidSystemState), mouseType: type,
                mouseCursorPosition: CGPoint(x: frame.midX, y: frame.midY), mouseButton: .left)?.post(tap: .cghidEventTap)
        pause(0.1)
    }
}

func closeMenu() throws {
    for _ in 0..<4 where overflowMenu() != nil {
        for down in [true, false] {
            CGEvent(keyboardEventSource: CGEventSource(stateID: .hidSystemState), virtualKey: 53, keyDown: down)?.post(tap: .cghidEventTap)
        }
        pause(0.3)
    }
    try require(overflowMenu() == nil, "the overflow menu stays open")
}

func check() throws {
    _ = try awaitState("the archive's window did not open") { window() }
    _ = try awaitState("ArcForge is not in front") {
        NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
        return NSWorkspace.shared.frontmostApplication?.processIdentifier == process.processIdentifier ? true : nil
    }
    let item = try awaitState("View has no Toolbar Icons and Text") { () -> AXUIElement? in
        guard let bar = attribute(arcforge, "AXMenuBar") else { return nil }
        return descendants(bar as! AXUIElement).first { role($0) == "AXMenuItem" && name($0) == "Toolbar Icons and Text" }
    }
    AXUIElementPerformAction(item, "AXPress" as CFString)
    var corner = CGPoint(x: 40, y: 60)
    if let current = window(), let value = AXValueCreate(.cgPoint, &corner) {
        AXUIElementSetAttributeValue(current, "AXPosition" as CFString, value)
    }
    try resize(1180)
    let all = try awaitState("the toolbar does not have every button at 1180 points") { () -> [String: Bool]? in
        let now = buttons()
        return now.count == 8 && now["Extract"] == true ? now : nil
    }
    try require(all["Save"] == false, "Save is enabled, with nothing to save")
    steps.append(["width": 1180, "buttons": all])

    for (width, wanted) in [(1050.0, ["Files"]), (900.0, ["Archive", "Files"]), (1050.0, ["Files"])] {
        try resize(width)
        let visible = buttons()
        let hidden = groups.filter { $0.1.allSatisfy { visible[$0] == nil } }
        try require(hidden.map(\.0) == wanted, "at \(width) points \(hidden.map(\.0)) left the toolbar, not \(wanted)")
        try click(awaitState("the toolbar has no overflow button") { overflowButton() })
        let menu = try awaitState("the overflow menu did not open", timeout: 5) { overflowMenu() }
        var found: [String: [String: Bool]] = [:]
        for item in elements(menu) {
            let parts = elements(item).first.map(elements) ?? []
            found[name(item)] = Dictionary(parts.map { (name($0), enabled($0)) }, uniquingKeysWith: { $0 && $1 })
        }
        try closeMenu()
        let expected = Dictionary(uniqueKeysWithValues: hidden.map { group in
            (group.0, Dictionary(uniqueKeysWithValues: group.1.map { ($0, all[$0] ?? false) }))
        })
        steps.append(["width": width, "buttons": visible, "menu": found, "expected": expected])
        if found != expected { failures.append("at \(width) points the menu has \(found), not \(expected)") }
    }
}

do { try check() } catch { failures.append("\(error)") }
NSRunningApplication(processIdentifier: process.processIdentifier)?.terminate()
_ = try? awaitState("ArcForge does not quit", timeout: 8) { process.isRunning ? nil : true }
if process.isRunning {
    process.terminate()
    failures.append("ArcForge did not quit")
}
let report: [String: Any] = [
    "check": "The toolbar's overflow menu and the buttons that are not in the toolbar",
    "macos": ProcessInfo.processInfo.operatingSystemVersionString,
    "steps": steps,
    "failures": failures,
    "result": failures.isEmpty ? "passed" : "failed",
]
let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
try bytes.write(to: output.appendingPathComponent("report.json"))
print(String(decoding: bytes, as: UTF8.self))
exit(failures.isEmpty ? 0 : 1)
