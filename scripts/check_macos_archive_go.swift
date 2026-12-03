import AppKit
import ApplicationServices
import Foundation
import Vision

struct ProbeFailure: Error, CustomStringConvertible { let description: String }
func checked(_ value: Bool, _ message: String) throws {
    if !value { throw ProbeFailure(description: message) }
}
func wait<T>(_ message: String, _ get: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(10)
    while Date() < deadline {
        if let result = get() { return result }
        RunLoop.current.run(until: Date().addingTimeInterval(0.10))
    }
    throw ProbeFailure(description: message)
}
func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var result: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, name as CFString, &result) == .success ? result : nil
}
func elements(_ element: AXUIElement, _ name: String = "AXChildren") -> [AXUIElement] {
    attribute(element, name) as? [AXUIElement] ?? []
}
func menuItem(_ element: AXUIElement, _ title: String, depth: Int = 0) -> AXUIElement? {
    if attribute(element, "AXTitle") as? String == title { return element }
    guard depth < 4 else { return nil }
    for child in elements(element) {
        if let item = menuItem(child, title, depth: depth + 1) { return item }
    }
    return nil
}
let args = CommandLine.arguments
try checked(args.count == 5 && AXIsProcessTrusted() && CGPreflightScreenCaptureAccess(), "Accessibility and screen capture are required for owned window evidence")
let output = URL(fileURLWithPath: args[2], isDirectory: true)
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: false)
let preferenceRoot = output.appendingPathComponent("settings", isDirectory: true)
try FileManager.default.createDirectory(at: preferenceRoot, withIntermediateDirectories: false)
try Data(#"{"appearance":"light"}"#.utf8).write(to: preferenceRoot.appendingPathComponent("settings.json"))
let app = Process()
app.executableURL = URL(fileURLWithPath: args[1])
app.arguments = [args[4]]
let logPath = output.appendingPathComponent("arcforge.log")
FileManager.default.createFile(atPath: logPath.path, contents: nil)
let log = try FileHandle(forWritingTo: logPath)
app.standardError = log
app.standardOutput = log
app.environment = ProcessInfo.processInfo.environment.merging(["ARCFORGE_PORTABLE_HOME": preferenceRoot.path]) { _, new in new }
try app.run()
defer { if app.isRunning { app.terminate() } }
let target = AXUIElementCreateApplication(app.processIdentifier)
let previous = NSWorkspace.shared.frontmostApplication
_ = NSRunningApplication(processIdentifier: app.processIdentifier)?.activate()
defer { _ = previous?.activate() }
let window = try wait("ArcForge did not expose a single native window") { () -> (UInt32, CGRect)? in
    let visible = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    let matching = visible.filter { ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == app.processIdentifier && ($0[kCGWindowLayer as String] as? NSNumber)?.intValue == 0 }
    guard matching.count == 1, let info = matching.first, let id = (info[kCGWindowNumber as String] as? NSNumber)?.uint32Value,
          let bounds = info[kCGWindowBounds as String] as? NSDictionary, let frame = CGRect(dictionaryRepresentation: bounds) else { return nil }
    return (id, frame)
}
func capture(_ name: String) throws -> [Int] {
    let url = output.appendingPathComponent(name + ".png")
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    process.arguments = ["-x", "-o", "-l", String(window.0), url.path]
    try process.run()
    process.waitUntilExit()
    guard process.terminationStatus == 0,
          let bitmap = NSBitmapImageRep(data: try Data(contentsOf: url)) else { throw ProbeFailure(description: "The native ArcForge window did not capture") }
    return [bitmap.pixelsWide, bitmap.pixelsHigh]
}
func findGoItem(_ title: String) throws -> AXUIElement {
    try wait("Go did not expose \(title)") {
        guard let value = attribute(target, "AXMenuBar"), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
        let bar = value as! AXUIElement
        guard let view = elements(bar).first(where: { attribute($0, "AXTitle") as? String == "Go" }) else { return nil }
        return menuItem(view, title)
    }
}
func press(_ title: String) throws {
    let item = try findGoItem(title)
    try checked(AXUIElementPerformAction(item, kAXPressAction as CFString) == .success, "Could not invoke \(title)")
}

func words() -> [(String, CGRect)] {
    guard (try? capture("latest")) != nil else { return [] }
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    let url = output.appendingPathComponent("latest.png")
    let recognizer = VNImageRequestHandler(url: url)
    guard (try? recognizer.perform([request])) != nil else { return [] }
    return (request.results ?? []).compactMap { observation in
        observation.topCandidates(1).first.map { ($0.string.lowercased(), observation.boundingBox) }
    }
}
func waitRows(_ present: String, missing: String? = nil) throws {
    _ = try wait("Missing \(present), or still showing \(missing ?? "no earlier row")") {
        let labels = words().map(\.0)
        return labels.contains(where: { $0.contains(present) }) && !(missing.map { absent in
            labels.contains(where: { $0.contains(absent) })
        } ?? false) ? true : nil
    }
}
func clickRow(_ name: String) throws {
    let result = try wait("Missing folder row \(name)") {
        words().first { $0.0 == name && $0.1.minX > 0.17 && $0.1.minX < 0.58 && $0.1.minY < 0.85 }
    }
    let point = CGPoint(x: window.1.minX + result.1.midX * window.1.width,
                        y: window.1.minY + (1 - result.1.midY) * window.1.height)
    for eventType in [CGEventType.leftMouseDown, .leftMouseUp] {
        guard let event = CGEvent(mouseEventSource: nil, mouseType: eventType, mouseCursorPosition: point, mouseButton: .left) else {
            throw ProbeFailure(description: "Unable to create the pointer event")
        }
        event.post(tap: .cghidEventTap)
    }
}
func key(_ keyCode: CGKeyCode, flags: CGEventFlags) throws {
    try checked(NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
                "The ArcForge window is not the active application")
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: keyCode, keyDown: down) else {
            throw ProbeFailure(description: "Unable to create the key event")
        }
        event.flags = flags
        event.post(tap: .cghidEventTap)
    }
}
func enabled(_ title: String) throws -> Bool {
    let item = try findGoItem(title)
    return attribute(item, "AXEnabled") as? Bool ?? false
}
try waitRows("root.txt")
let dimensions = try capture("01-archive-root")
let initialOpen = try enabled("Open Folder")
let initialParent = try enabled("Enclosing Folder")
try checked(!initialOpen && !initialParent, "Go items should be disabled at the root before selection")
try clickRow("shelf")
_ = try wait("Open Folder did not enable for the selected folder") { (try? enabled("Open Folder")) == true ? true : nil }
try key(125, flags: .maskCommand)
try waitRows("child.txt", missing: "root.txt")
_ = try capture("02-command-down-opened-folder")
try clickRow("branch")
_ = try wait("Open Folder did not enable for the selected subfolder") { (try? enabled("Open Folder")) == true ? true : nil }
try press("Open Folder")
try waitRows("leaf.txt", missing: "child.txt")
_ = try capture("03-appkit-menu-opened-nested-folder")
let nestedParent = try enabled("Enclosing Folder")
try checked(nestedParent, "Enclosing Folder should be enabled below the root")
try key(126, flags: .maskCommand)
try waitRows("child.txt", missing: "leaf.txt")
_ = try capture("04-command-up-ascended-one-level")
try press("Enclosing Folder")
try waitRows("root.txt", missing: "child.txt")
_ = try capture("05-appkit-menu-ascended-to-root")
let report: [String: Any] = ["source_commit": args[3], "window_pixels": dimensions,
    "window_points": [window.1.width, window.1.height], "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "scale": Double(dimensions[0]) / window.1.width,
    "input": "CGEvent keyboard and pointer input; Accessibility AXPress on the existing AppKit Go menu",
    "root_open_enabled": initialOpen, "root_enclosing_enabled": initialParent, "nested_enclosing_enabled": nestedParent]
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys]).write(to: output.appendingPathComponent("replay.json"))
