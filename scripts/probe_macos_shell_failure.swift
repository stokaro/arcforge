// Replay of a failed AppKit shell attach (#664) on a disposable macOS desktop.
//
// Usage: probe_macos_shell_failure ARCFORGE_BINARY FIXTURE.zip OUTPUT_DIR
//
// The binary must be a `native-capture` build, which reads
// ARCFORGE_CAPTURE_SHELL_FAILURE and reports the attach as failed. The probe
// records the warning alert, answers OK with the pointer, records the window
// with its drawn menu bar, opens Help, chooses Copy Diagnostics, and checks
// the copied report for the failure line. It uses only the pointer: a runner
// may not make an unbundled binary the active application, and a click
// reaches the window either way. It reads the screen with
// Vision text recognition and never changes system settings. Run it only on
// a hosted runner or in a disposable VM.
import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import Vision

struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

let arguments = CommandLine.arguments
guard arguments.count == 4 else {
    FileHandle.standardError.write("usage: probe_macos_shell_failure BINARY FIXTURE OUTPUT\n".data(using: .utf8)!)
    exit(2)
}
let binary = URL(fileURLWithPath: arguments[1])
let fixture = URL(fileURLWithPath: arguments[2])
let output = URL(fileURLWithPath: arguments[3], isDirectory: true)
try? FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)

let reason = "the AppKit window containing the desktop view was not found"
var report: [String: Any] = [
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "input": "Core Graphics HID pointer and keyboard events",
    "steps": [[String: Any]](),
]

func writeReport() {
    let bytes = try? JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    try? bytes?.write(to: output.appendingPathComponent("replay.json"), options: .atomic)
}

func step(_ name: String, _ details: [String: Any]) {
    var steps = report["steps"] as? [[String: Any]] ?? []
    steps.append(details.merging(["step": name]) { old, _ in old })
    report["steps"] = steps
    writeReport()
}

func pause(_ seconds: TimeInterval) {
    RunLoop.current.run(until: Date().addingTimeInterval(seconds))
}

let application = Process()

/// The process's visible windows at the normal level: the document window
/// and an attached sheet, as Quartz reports them.
func ownedWindows() -> [[String: Any]] {
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
        as? [[String: Any]] ?? []
    return windows.filter {
        ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == application.processIdentifier
            && ($0[kCGWindowLayer as String] as? NSNumber)?.intValue ?? -1 >= 0
    }
}

func bounds(_ window: [String: Any]) -> CGRect? {
    guard let value = window[kCGWindowBounds as String] as? [String: NSNumber],
          let x = value["X"], let y = value["Y"], let width = value["Width"], let height = value["Height"]
    else { return nil }
    return CGRect(x: x.doubleValue, y: y.doubleValue, width: width.doubleValue, height: height.doubleValue)
}

/// The union of the app's windows, in global display points.
func appFrame() -> CGRect? {
    ownedWindows().compactMap(bounds).filter { $0.width >= 200 && $0.height >= 100 }
        .reduce(nil) { frame, rect in frame.map { $0.union(rect) } ?? rect }
}

struct Text {
    let string: String
    /// Global display points.
    let frame: CGRect
}

/// Capture `area` of the display to `name` and recognize its text.
func capture(_ name: String, area: CGRect) throws -> [Text] {
    let area = area.integral
    let path = output.appendingPathComponent(name).path
    let rect = [area.minX, area.minY, area.width, area.height].map { String(Int($0)) }.joined(separator: ",")
    let shot = Process()
    shot.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    shot.arguments = ["-x", "-R", rect, path]
    try shot.run()
    shot.waitUntilExit()
    guard shot.terminationStatus == 0,
          let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil),
          let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else {
        throw Failure("screencapture did not write \(name)")
    }
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.usesLanguageCorrection = false
    try VNImageRequestHandler(cgImage: image, options: [:]).perform([request])
    return (request.results ?? []).compactMap { observation in
        guard let candidate = observation.topCandidates(1).first else { return nil }
        let box = observation.boundingBox
        let frame = CGRect(
            x: area.minX + box.minX * area.width,
            y: area.minY + (1 - box.maxY) * area.height,
            width: box.width * area.width,
            height: box.height * area.height)
        return Text(string: candidate.string, frame: frame)
    }
}

func waitFor(_ what: String, timeout: TimeInterval, _ name: String,
             _ found: ([Text]) -> Bool) throws -> [Text] {
    let deadline = Date().addingTimeInterval(timeout)
    var last: [Text] = []
    while Date() < deadline {
        if let frame = appFrame() {
            last = try capture(name, area: frame.insetBy(dx: -8, dy: -8))
            if found(last) { return last }
        }
        pause(0.5)
    }
    throw Failure("\(what) did not appear; recognized \(last.map(\.string))")
}

func frontmost() -> Bool {
    NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
}

/// The first button titled `title` under `element`, depth first.
func axButton(_ element: AXUIElement, _ title: String, depth: Int = 0) -> AXUIElement? {
    guard depth < 10 else { return nil }
    var role: CFTypeRef?
    var name: CFTypeRef?
    AXUIElementCopyAttributeValue(element, kAXRoleAttribute as CFString, &role)
    AXUIElementCopyAttributeValue(element, kAXTitleAttribute as CFString, &name)
    if role as? String == kAXButtonRole as String, name as? String == title { return element }
    var children: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, kAXChildrenAttribute as CFString, &children) == .success,
          let list = children as? [AXUIElement] else { return nil }
    return list.lazy.compactMap { axButton($0, title, depth: depth + 1) }.first
}

/// Press the alert button `title` through accessibility, which needs no
/// active application.
func axPress(_ title: String) throws {
    let app = AXUIElementCreateApplication(application.processIdentifier)
    var windows: CFTypeRef?
    guard AXUIElementCopyAttributeValue(app, kAXWindowsAttribute as CFString, &windows) == .success,
          let list = windows as? [AXUIElement],
          let button = list.lazy.compactMap({ axButton($0, title) }).first else {
        throw Failure("no \(title) button in the accessibility tree")
    }
    let result = AXUIElementPerformAction(button, kAXPressAction as CFString)
    guard result == .success else { throw Failure("pressing \(title) failed: \(result.rawValue)") }
}

func click(_ point: CGPoint) throws {
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        guard let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point,
                                  mouseButton: .left) else {
            throw Failure("could not create a pointer event")
        }
        event.post(tap: .cghidEventTap)
        pause(0.12)
    }
}

func has(_ texts: [Text], _ needle: String) -> Bool {
    texts.contains { $0.string.localizedCaseInsensitiveContains(needle) }
}

/// The center of `word` in the topmost recognized line that contains it.
/// Text recognition joins a menu bar's headings into one line, so the
/// center is interpolated from the word's place in that line.
func wordCenter(_ texts: [Text], _ word: String) -> CGPoint? {
    let lines = texts.filter { $0.string.split(separator: " ").contains(Substring(word)) }
    guard let line = lines.min(by: { $0.frame.minY < $1.frame.minY }),
          let range = line.string.range(of: word) else { return nil }
    let count = Double(line.string.count)
    let start = Double(line.string.distance(from: line.string.startIndex, to: range.lowerBound))
    let middle = (start + Double(word.count) / 2) / count
    return CGPoint(x: line.frame.minX + line.frame.width * middle, y: line.frame.midY)
}

guard AXIsProcessTrusted(), CGPreflightPostEventAccess(), CGPreflightScreenCaptureAccess() else {
    report["status"] = "blocked"
    report["reason"] = "the desktop denied accessibility, event posting or screen capture"
    writeReport()
    exit(2)
}

let settings = output.appendingPathComponent("settings", isDirectory: true)
try? FileManager.default.createDirectory(at: settings, withIntermediateDirectories: true)
application.executableURL = binary
application.arguments = [fixture.path]
application.environment = ProcessInfo.processInfo.environment.merging([
    "ARCFORGE_CAPTURE_SHELL_FAILURE": "1",
    "ARCFORGE_PORTABLE_HOME": settings.path,
]) { _, new in new }
let log = output.appendingPathComponent("arcforge.log")
FileManager.default.createFile(atPath: log.path, contents: nil)
let logHandle = try FileHandle(forWritingTo: log)
application.standardOutput = logHandle
application.standardError = logHandle

do {
    try application.run()
    pause(2)
    NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()

    let alert = try waitFor("the warning alert", timeout: 60, "1-shell-failure-alert.png") {
        has($0, "menus and toolbar") && has($0, "Quit ArcForge")
    }
    step("alert", [
        "texts": alert.map(\.string),
        "names_reason": has(alert, "desktop view was not found"),
        "windows": ownedWindows().count,
    ])

    // A click on an inactive application's alert may only bring it
    // forward, so click OK until the alert closes. Text recognition can
    // miss the two-letter label, and macOS 26 does not bring the unbundled
    // binary forward for a click on the alert; then accessibility presses
    // OK.
    var window: [Text] = []
    var clicks = 0
    var answer = "pointer"
    func recapture() throws {
        pause(1)
        if let frame = appFrame() {
            window = try capture("2-drawn-menu-bar.png", area: frame.insetBy(dx: -8, dy: -8))
        }
    }
    if let ok = alert.first(where: { $0.string == "OK" }) {
        while clicks < 3 && (clicks == 0 || has(window, "Quit ArcForge")) {
            try click(CGPoint(x: ok.frame.midX, y: ok.frame.midY))
            clicks += 1
            try recapture()
        }
    } else {
        answer = "accessibility press"
        try axPress("OK")
        try recapture()
    }
    step("ok", [
        "texts": window.map(\.string), "running": application.isRunning,
        "clicks": clicks, "frontmost": frontmost(), "answer": answer,
    ])
    guard !has(window, "Quit ArcForge") else { throw Failure("OK did not close the alert") }

    // The drawn menu bar's Help heading is the topmost "Help" in the window.
    guard let help = wordCenter(window, "Help") else {
        throw Failure("no Help heading among \(window.map(\.string))")
    }
    try click(help)
    let menu = try waitFor("the Help menu", timeout: 10, "3-help-menu.png") { has($0, "Copy Diagnostics") }
    step("help", ["texts": menu.map(\.string)])

    NSPasteboard.general.clearContents()
    guard let copy = menu.first(where: { $0.string.localizedCaseInsensitiveContains("Copy Diagnostics") }) else {
        throw Failure("no Copy Diagnostics item")
    }
    try click(CGPoint(x: copy.frame.midX, y: copy.frame.midY))
    var diagnostics = ""
    for _ in 0..<40 where diagnostics.isEmpty {
        pause(0.25)
        diagnostics = NSPasteboard.general.string(forType: .string) ?? ""
    }
    try diagnostics.write(to: output.appendingPathComponent("diagnostics.txt"), atomically: true, encoding: .utf8)
    let line = "Native shell: unavailable (\(reason))"
    step("diagnostics", ["contains_failure_line": diagnostics.contains(line), "line": line])
    guard diagnostics.contains(line) else { throw Failure("Copy Diagnostics lacks \(line)") }
    report["status"] = "passed"
} catch {
    report["status"] = "failed"
    report["reason"] = "\(error)"
}
if application.isRunning { application.terminate() }
application.waitUntilExit()
writeReport()
exit(report["status"] as? String == "passed" ? 0 : 1)
