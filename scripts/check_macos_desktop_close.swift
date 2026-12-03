import AppKit
import ApplicationServices
import Foundation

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
func findFileItem(_ title: String) throws -> AXUIElement {
    try wait("File did not expose \(title)") {
        guard let value = attribute(target, "AXMenuBar"), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
        let bar = value as! AXUIElement
        guard let view = elements(bar).first(where: { attribute($0, "AXTitle") as? String == "File" }) else { return nil }
        return menuItem(view, title)
    }
}
func press(_ title: String) throws {
    let item = try findFileItem(title)
    try checked(AXUIElementPerformAction(item, kAXPressAction as CFString) == .success, "Could not invoke \(title)")
}
func windowTitle() -> String? {
    guard let win = elements(target, "AXWindows").first else { return nil }
    return attribute(win, "AXTitle") as? String
}
_ = try wait("The original archive did not open") { windowTitle()?.contains("Shortcuts.zip") == true ? true : nil }
_ = try findFileItem("Close Archive")
let dimensions = try capture("01-appkit-open-archive")
try press("Close Archive")
_ = try wait("File > Close Archive did not restore the empty workspace") { windowTitle() == "Untitled" ? true : nil }
_ = try capture("02-appkit-closed-archive")
let report: [String: Any] = ["source_commit": args[3], "window_pixels": dimensions,
    "window_points": [window.1.width, window.1.height], "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "scale": Double(dimensions[0]) / window.1.width, "input": "Accessibility AXPress on the AppKit File > Close Archive item"]
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys]).write(to: output.appendingPathComponent("replay.json"))
