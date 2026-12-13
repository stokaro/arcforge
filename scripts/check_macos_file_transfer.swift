// Copy and paste files between ArcForge, Finder and a second ArcForge
// window with real input, in the packaged macOS application (#55).
//
// 1. Finder copies a file; Command-V in an archive window stages it as Add
//    does, and the save writes it.
// 2. Command-C in an archive window extracts nothing until Finder comes to
//    the front; then the files are on the clipboard, and Command-V in Finder
//    pastes the folder with its contents.
// 3. Command-X in one ArcForge window and Command-V in a second one: the
//    first keeps its rows while the paste is only staged, and Cancel in the
//    second window's review stages nothing. Once the second window saves,
//    the first stages the removal, and its own save writes it.
// 4. An archive ArcForge cannot change (a TAR) refuses the paste and stays
//    unchanged.
//
// Usage: check_macos_file_transfer ARCFORGE_APP NEW_DIRECTORY
// Run it only on a disposable hosted runner: it types on the real desktop,
// replaces the clipboard and opens Finder windows.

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

func awaitState<T>(_ description: String, timeout: TimeInterval = 30, _ state: () -> T?) throws -> T {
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
    while index < nodes.count && nodes.count < 2000 {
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

func key(_ code: CGKeyCode, _ flags: CGEventFlags = []) {
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: CGEventSource(stateID: .hidSystemState), virtualKey: code, keyDown: down)
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
        pause(0.05)
    }
    pause(0.4)
}

let keyA: CGKeyCode = 0, keyS: CGKeyCode = 1, keyX: CGKeyCode = 7, keyC: CGKeyCode = 8, keyV: CGKeyCode = 9
let keyReturn: CGKeyCode = 36, keyEscape: CGKeyCode = 53

let environment = ProcessInfo.processInfo.environment
try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
            "Run this only on a disposable hosted runner")
try require(AXIsProcessTrusted() && CGPreflightPostEventAccess(), "Accessibility or input permission is unavailable")
try require(CommandLine.arguments.count == 3, "Pass ArcForge.app and a new directory")

let app = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true).resolvingSymlinksInPath()
let fileManager = FileManager.default
try fileManager.createDirectory(at: output, withIntermediateDirectories: true)
var steps: [[String: Any]] = []
var failures: [String] = []
var frames: [String] = []

/// The whole screen, with the native sheets, Finder and both windows.
func frame(_ name: String) {
    let file = output.appendingPathComponent("\(name).png")
    let capture = Process()
    capture.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    capture.arguments = ["-x", file.path]
    if (try? capture.run()) != nil {
        capture.waitUntilExit()
        if capture.terminationStatus == 0 { frames.append(file.lastPathComponent) }
    }
}

func run(_ tool: String, _ arguments: [String], in directory: URL? = nil) throws -> String {
    let process = Process()
    let pipe = Pipe()
    process.executableURL = URL(fileURLWithPath: tool)
    process.arguments = arguments
    process.currentDirectoryURL = directory
    process.standardOutput = pipe
    process.standardError = FileHandle.nullDevice
    try process.run()
    let data = pipe.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    try require(process.terminationStatus == 0, "\(tool) \(arguments) failed")
    return String(decoding: data, as: UTF8.self)
}

/// A ZIP with these members and their text, made with /usr/bin/zip.
func makeArchive(_ archive: URL, _ members: [(String, String)]) throws {
    let source = output.appendingPathComponent("source-\(archive.deletingPathExtension().lastPathComponent)")
    for (path, text) in members {
        let file = source.appendingPathComponent(path)
        try fileManager.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(text.utf8).write(to: file)
    }
    _ = try run("/usr/bin/zip", ["-q", "-r", archive.path] + members.map(\.0), in: source)
}

/// The member names, read with unzip, which reports an archive with none as
/// "Empty zipfile." and fails.
func members(_ archive: URL) throws -> [String] {
    let process = Process()
    let pipe = Pipe()
    process.executableURL = URL(fileURLWithPath: "/usr/bin/unzip")
    process.arguments = ["-Z1", archive.path]
    process.standardOutput = pipe
    process.standardError = pipe
    try process.run()
    let text = String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
    process.waitUntilExit()
    if process.terminationStatus != 0 && text.contains("Empty zipfile") { return [] }
    try require(process.terminationStatus == 0, "unzip cannot read \(archive.lastPathComponent): \(text)")
    return text.split(separator: "\n").map(String.init).sorted()
}

func digest(_ file: URL) -> Data? { try? Data(contentsOf: file) }

let home = output.appendingPathComponent("home", isDirectory: true)
try fileManager.createDirectory(at: home, withIntermediateDirectories: true)
let settings = #"{"appearance":"light","window":{"width":1180,"height":700}}"#
try Data(settings.utf8).write(to: home.appendingPathComponent("settings.json"))
let finder = output.appendingPathComponent("Finder", isDirectory: true)
let inbox = finder.appendingPathComponent("Inbox", isDirectory: true)
try fileManager.createDirectory(at: inbox, withIntermediateDirectories: true)
let outside = finder.appendingPathComponent("Outside.txt")
try Data("from Finder\n".utf8).write(to: outside)
let target = output.appendingPathComponent("Target.zip")
try makeArchive(target, [("target.txt", "target\n")])
let out = output.appendingPathComponent("Out.zip")
try makeArchive(out, [("Docs/guide.txt", "guide\n"), ("Docs/Images/logo.png", "logo\n")])
let move = output.appendingPathComponent("Move.zip")
try makeArchive(move, [("notes.txt", "notes\n")])
let locked = output.appendingPathComponent("Locked.tar")
try Data("kept\n".utf8).write(to: output.appendingPathComponent("kept.txt"))
_ = try run("/usr/bin/tar", ["-cf", locked.path, "kept.txt"], in: output)

/// One running ArcForge with its archive.
final class Window {
    let process = Process()
    let element: AXUIElement
    let archive: URL

    init(_ archive: URL) throws {
        self.archive = archive
        process.executableURL = app.appendingPathComponent("Contents/MacOS/arcforge")
        process.arguments = [archive.path]
        process.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { $1 }
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        try process.run()
        element = AXUIElementCreateApplication(process.processIdentifier)
        AXUIElementSetMessagingTimeout(element, 5)
        _ = try awaitState("the window of \(archive.lastPathComponent) did not open") { window() }
    }

    func window() -> AXUIElement? {
        (attribute(element, "AXWindows") as? [AXUIElement] ?? []).first { name($0) == archive.lastPathComponent }
    }

    func activate() throws {
        _ = try awaitState("\(archive.lastPathComponent) is not in front") { () -> Bool? in
            NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
            return NSWorkspace.shared.frontmostApplication?.processIdentifier == process.processIdentifier ? true : nil
        }
        pause(0.5)
    }

    /// Whether Save is enabled: the archive has staged edits.
    func staged() -> Bool {
        guard let window = window() else { return false }
        return descendants(window).contains { name($0) == "Save" && enabled($0) }
    }

    /// A sheet or dialog in front of the window, such as the Add review.
    func sheet() -> AXUIElement? {
        guard let window = window() else { return nil }
        return elements(window).first { role($0) == "AXSheet" }
            ?? (attribute(element, "AXWindows") as? [AXUIElement] ?? []).first { role($0) == "AXWindow" && attribute($0, "AXSubrole") as? String == "AXDialog" }
    }

    func quit() {
        guard process.isRunning else { return }
        NSRunningApplication(processIdentifier: process.processIdentifier)?.terminate()
        _ = try? awaitState("ArcForge does not quit", timeout: 10) { process.isRunning ? nil : true }
        if process.isRunning { process.terminate() }
    }
}

/// The file URLs on the general pasteboard.
func pasteboardFiles() -> [URL] {
    NSPasteboard.general.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
}

/// Bring a Finder window of `folder` to the front, with nothing selected.
func showInFinder(_ folder: URL) throws {
    _ = try run("/usr/bin/open", [folder.path])
    let finderApp = try awaitState("Finder is not running") {
        NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.finder").first
    }
    let finderElement = AXUIElementCreateApplication(finderApp.processIdentifier)
    _ = try awaitState("Finder has no window of \(folder.lastPathComponent) in front") { () -> Bool? in
        finderApp.activate()
        guard NSWorkspace.shared.frontmostApplication?.bundleIdentifier == "com.apple.finder",
              let front = attribute(finderElement, "AXFocusedWindow") else { return nil }
        return name(front as! AXUIElement) == folder.lastPathComponent ? true : nil
    }
    pause(0.8)
}

func finishReview(_ window: Window, accept: Bool, _ title: String) throws {
    _ = try awaitState("\(title): no review appeared") { window.sheet() }
    pause(0.5)
    frame("\(title.lowercased())-review")
    key(accept ? keyReturn : keyEscape)
    _ = try awaitState("\(title): the review stays open", timeout: 10) { window.sheet() == nil ? true : nil }
}

func save(_ window: Window, _ title: String) throws {
    try window.activate()
    key(keyS, .maskCommand)
    _ = try awaitState("\(title): the save did not finish") { window.staged() ? nil : true }
}

func step(_ title: String, _ body: () throws -> [String: Any]) {
    do {
        var result = try body()
        result["step"] = title
        result["result"] = "passed"
        steps.append(result)
    } catch {
        failures.append("\(title): \(error)")
        steps.append(["step": title, "result": "failed", "error": "\(error)"])
    }
}

step("Finder copies a file and ArcForge pastes it as Add") {
    _ = try run("/usr/bin/open", ["-R", outside.path])
    _ = try awaitState("Finder did not come to the front") {
        NSWorkspace.shared.frontmostApplication?.bundleIdentifier == "com.apple.finder" ? true : nil
    }
    pause(1)
    key(keyC, .maskCommand)
    let copied = try awaitState("Finder put no file on the clipboard") {
        pasteboardFiles().contains { $0.resolvingSymlinksInPath().path == outside.path } ? pasteboardFiles() : nil
    }
    let window = try Window(target)
    defer { window.quit() }
    try window.activate()
    key(keyV, .maskCommand)
    try finishReview(window, accept: true, "Paste")
    _ = try awaitState("the paste was not staged") { window.staged() ? true : nil }
    try save(window, "Paste")
    let written = try members(target)
    try require(written == ["Outside.txt", "target.txt"], "Target.zip holds \(written)")
    return ["clipboard": copied.map(\.path), "archive": written]
}

step("ArcForge copies a folder and Finder pastes it") {
    let window = try Window(out)
    defer { window.quit() }
    try window.activate()
    NSPasteboard.general.clearContents()
    key(keyA, .maskCommand)
    key(keyC, .maskCommand)
    pause(1.5)
    // Nothing is extracted while ArcForge has the focus.
    try require(pasteboardFiles().isEmpty, "files went on the clipboard before Finder came to the front")
    try showInFinder(inbox)
    let offered = try awaitState("ArcForge put no files on the clipboard") { () -> [URL]? in
        let files = pasteboardFiles()
        return files.isEmpty ? nil : files
    }
    try require(offered.count == 1 && offered[0].lastPathComponent == "Docs", "the clipboard holds \(offered)")
    key(keyV, .maskCommand)
    let pasted = inbox.appendingPathComponent("Docs")
    _ = try awaitState("Finder did not paste the folder") {
        digest(pasted.appendingPathComponent("Images/logo.png")) == Data("logo\n".utf8) ? true : nil
    }
    try require(digest(pasted.appendingPathComponent("guide.txt")) == Data("guide\n".utf8), "guide.txt differs")
    pause(0.8)
    frame("pasted-in-finder")
    return ["clipboard": offered.map(\.path), "pasted": try run("/usr/bin/find", [pasted.path]).split(separator: "\n").count]
}

step("A cut moves between ArcForge windows only after the save") {
    let original = digest(move)
    let source = try Window(move)
    defer { source.quit() }
    try source.activate()
    key(keyA, .maskCommand)
    key(keyX, .maskCommand)
    let other = try Window(target)
    defer { other.quit() }
    // The first window has lost the focus: it prepares the files.
    try other.activate()
    _ = try awaitState("the cut files are not on the clipboard") {
        pasteboardFiles().contains { $0.lastPathComponent == "notes.txt" } ? true : nil
    }
    key(keyV, .maskCommand)
    try finishReview(other, accept: false, "Cancel")
    try require(!other.staged(), "Cancel staged the paste")
    key(keyV, .maskCommand)
    try finishReview(other, accept: true, "Paste")
    _ = try awaitState("the paste was not staged") { other.staged() ? true : nil }
    pause(2)
    try require(!source.staged(), "the source staged the removal before the target saved")
    try require(digest(move) == original, "Move.zip changed")
    try save(other, "Target save")
    try require(try members(target).contains("notes.txt"), "Target.zip lacks notes.txt")
    _ = try awaitState("the source did not stage the removal") { source.staged() ? true : nil }
    try source.activate()
    frame("cut-removal-staged")
    try require(digest(move) == original, "Move.zip changed before its own save")
    try save(source, "Source save")
    let left = try members(move)
    try require(left.isEmpty, "Move.zip still holds \(left)")
    return ["target": try members(target), "source": left]
}

step("An archive that cannot be changed refuses the paste") {
    let original = digest(locked)
    let window = try Window(locked)
    defer { window.quit() }
    try window.activate()
    NSPasteboard.general.clearContents()
    NSPasteboard.general.writeObjects([outside as NSURL])
    key(keyV, .maskCommand)
    pause(2)
    try require(window.sheet() == nil && !window.staged(), "the TAR took the paste")
    try require(digest(locked) == original, "Locked.tar changed")
    frame("tar-refuses-paste")
    return [:]
}

let report: [String: Any] = [
    "check": "Copy and paste between ArcForge, Finder and a second ArcForge window",
    "macos": ProcessInfo.processInfo.operatingSystemVersionString,
    "steps": steps,
    "frames": frames,
    "failures": failures,
    "result": failures.isEmpty ? "passed" : "failed",
]
let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
try bytes.write(to: output.appendingPathComponent("report.json"))
print(String(decoding: bytes, as: UTF8.self))
exit(failures.isEmpty ? 0 : 1)
