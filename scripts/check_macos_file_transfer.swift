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
//    Free can copy out to Finder. Cut leaves the clipboard empty and
//    neither a Finder paste nor a paste from another archive stages an edit.
// 4. An archive ArcForge cannot change (a TAR) refuses the paste and stays
//    unchanged.
// 5. A quit from outside asks about staged changes or exits cleanly in Free.
//
// The edition comes from the bundle's BUILD-INFO.json. ArcForge Unpacker
// has no Copy or Paste of rows, so the check refuses it.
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
    if !condition { throw failed(message) }
}

/// A precondition of the whole check, before there is an output folder.
func expect(_ condition: Bool, _ message: String) throws {
    if !condition { throw Failure(message) }
}

func pause(_ seconds: TimeInterval) {
    RunLoop.main.run(until: Date().addingTimeInterval(seconds))
}

func awaitState<T>(_ description: String, timeout: TimeInterval = 30, quiet: Bool = false, _ state: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(timeout)
    while Date() < deadline {
        if let result = state() { return result }
        pause(0.1)
    }
    throw quiet ? Failure(description) : failed(description)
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
try expect(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
           "Run this only on a disposable hosted runner")
try expect(AXIsProcessTrusted() && CGPreflightPostEventAccess(), "Accessibility or input permission is unavailable")
try expect(CommandLine.arguments.count == 3, "Pass ArcForge.app and a new directory")

let app = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let buildInfo = app.appendingPathComponent("Contents/Resources/BUILD-INFO.json")
let package = try JSONSerialization.jsonObject(with: Data(contentsOf: buildInfo)) as? [String: Any]
let variant = package?["variant"] as? String
let storeEdition = variant == "app-store"
try expect(["free", "full", "app-store"].contains(variant ?? ""), "Unexpected edition for row transfer")
if !storeEdition {
    try expect(environment["GITHUB_SHA"] != nil && package?["source_commit"] as? String == environment["GITHUB_SHA"],
               "The direct package is from another revision")
}
/// The full and App Store editions move entries; the free one does not.
let moves = variant != "free"
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true).resolvingSymlinksInPath()
let fileManager = FileManager.default
try fileManager.createDirectory(at: output, withIntermediateDirectories: true)
var steps: [[String: Any]] = []
var failures: [String] = []
var frames: [String] = []
var windows: [Window] = []
/// Windows that did not quit when asked and were stopped.
var killed: [String] = []
/// The sessions as the windows stopped in the current step left them.
var leftWhenStopped: [String] = []
var failureCount = 0

/// A failure, with the screen and the ArcForge windows as they are now,
/// before any window quits.
func failed(_ message: String) -> Failure {
    failureCount += 1
    frame("failed-\(failureCount)")
    let state = windows.filter { $0.process.isRunning }.flatMap { ["\($0.archive.lastPathComponent):"] + $0.describe() }
    try? Data(([message] + state).joined(separator: "\n").utf8)
        .write(to: output.appendingPathComponent("failed-\(failureCount).txt"))
    return Failure(message)
}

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
let pending = output.appendingPathComponent("Pending.zip")
try makeArchive(pending, [("pending.txt", "pending\n")])
let locked = output.appendingPathComponent("Locked.tar")
try Data("kept\n".utf8).write(to: output.appendingPathComponent("kept.txt"))
_ = try run("/usr/bin/tar", ["-cf", locked.path, "kept.txt"], in: output)

/// A Store open event grants a specific archive to the new process.
/// Direct editions keep their portable settings and command-line path.
enum Instance {
    case direct(Process)
    case store(NSRunningApplication)

    init(_ archive: URL) throws {
        if storeEdition {
            let identifier = "com.stokaro.arcforge"
            let previous = Set(NSRunningApplication.runningApplications(withBundleIdentifier: identifier)
                .map(\.processIdentifier))
            _ = try run("/usr/bin/open", ["-n", "-a", app.path, archive.path])
            self = .store(try awaitState("Launch Services did not start a new ArcForge") {
                NSRunningApplication.runningApplications(withBundleIdentifier: identifier).first {
                    !previous.contains($0.processIdentifier) &&
                        $0.bundleURL?.resolvingSymlinksInPath().path == app.resolvingSymlinksInPath().path
                }
            })
        } else {
            let process = Process()
            process.executableURL = app.appendingPathComponent("Contents/MacOS/arcforge")
            process.arguments = [archive.path]
            process.environment = environment.merging([
                "ARCFORGE_PORTABLE_HOME": home.path, "TMPDIR": temporaryFolder.path + "/",
            ]) { $1 }
            process.standardOutput = FileHandle.nullDevice
            process.standardError = FileHandle.nullDevice
            try process.run()
            self = .direct(process)
        }
    }

    var processIdentifier: pid_t {
        switch self {
        case .direct(let child): child.processIdentifier
        case .store(let running): running.processIdentifier
        }
    }

    var isRunning: Bool {
        switch self {
        case .direct(let child): child.isRunning
        case .store(let running): !running.isTerminated
        }
    }

    func stop() {
        switch self {
        case .direct(let child):
            child.terminate()
            child.waitUntilExit()
        case .store(let running):
            running.forceTerminate()
            _ = try? awaitState("ArcForge did not stop", timeout: 5, quiet: true) {
                running.isTerminated ? true : nil
            }
        }
    }
}

/// One running ArcForge with its archive.
final class Window {
    let process: Instance
    let element: AXUIElement
    let archive: URL

    init(_ archive: URL) throws {
        self.archive = archive
        process = try Instance(archive)
        element = AXUIElementCreateApplication(process.processIdentifier)
        AXUIElementSetMessagingTimeout(element, 5)
        windows.append(self)
        do {
            if storeEdition {
                // Launch Services can first expose an inactive Untitled
                // window. Give that process focus before testing the open.
                _ = try awaitState("ArcForge did not create its document window", timeout: 60) {
                    (attribute(element, "AXWindows") as? [AXUIElement] ?? []).first {
                        attribute($0, "AXSubrole") as? String == "AXStandardWindow"
                    }
                }
                try activate()
            }
            _ = try awaitState("the window of \(archive.lastPathComponent) did not open") { window() }
            // The archive title can precede StoreKit's verified entitlement.
            // Send Cut or Paste only when Add is available in this ZIP.
            if storeEdition && archive.pathExtension == "zip" {
                _ = try awaitState("Add did not become available in \(archive.lastPathComponent)") {
                    window().flatMap { root in
                        descendants(root).first { role($0) == "AXButton" && name($0) == "Add" && enabled($0) }
                    }
                }
            }
        } catch {
            quit()
            throw error
        }
    }

    /// The buttons and texts of the window and its dialogs, for a failure.
    func describe() -> [String] {
        let roots = (attribute(element, "AXWindows") as? [AXUIElement] ?? [])
        return roots.flatMap { root in
            ["window \(name(root))"] + descendants(root).compactMap { node -> String? in
                let kind = role(node)
                guard ["AXButton", "AXStaticText", "AXMenuButton", "AXRow"].contains(kind) else { return nil }
                let value = attribute(node, "AXValue") as? String ?? ""
                return "  \(kind) \(name(node)) \(value) \(enabled(node) ? "" : "(disabled)")"
            }
        }
    }

    /// The archive window; its title gains “– Edited” with staged edits.
    func window() -> AXUIElement? {
        let title = archive.lastPathComponent
        return (attribute(element, "AXWindows") as? [AXUIElement] ?? []).first {
            name($0) == title || name($0).hasPrefix("\(title) – ")
        }
    }

    func activate() throws {
        _ = try awaitState("\(archive.lastPathComponent) is not in front") { () -> Bool? in
            NSRunningApplication(processIdentifier: process.processIdentifier)?.activate()
            return NSWorkspace.shared.frontmostApplication?.processIdentifier == process.processIdentifier ? true : nil
        }
        pause(0.5)
    }

    /// Save can move into More on a compact display.
    func staged() -> Bool {
        guard let window = window() else { return false }
        if let edited = attribute(window, "AXEdited") as? NSNumber { return edited.boolValue }
        if name(window).hasSuffix(" – Edited") { return true }
        return descendants(window).contains { name($0) == "Save" && enabled($0) }
    }

    func showsMember(_ member: String) -> Bool {
        guard let root = window(), name(root) == archive.lastPathComponent else { return false }
        return descendants(root).contains {
            guard role($0) == "AXRow" else { return false }
            // AppKit and the embedded outline can put the filename on
            // the row, the first cell, or a static text inside the cell.
            return descendants($0).contains { part in
                guard ["AXRow", "AXCell", "AXStaticText"].contains(role(part)) else { return false }
                let values = [name(part), attribute(part, "AXValue") as? String ?? ""]
                return values.contains { $0 == member || $0.hasPrefix(member + ", ") }
            }
        }
    }

    /// Free has no Save button. Check the original window and file too.
    func checkRefusedPaste(original: Data) throws {
        pause(2)
        guard let root = window(), process.isRunning, name(root) == archive.lastPathComponent,
              NSWorkspace.shared.frontmostApplication?.processIdentifier == process.processIdentifier,
              sheet() == nil, !staged(), digest(archive) == original else {
            throw Failure("Free did not leave \(archive.lastPathComponent) open and unchanged")
        }
        guard let toolbar = elements(root).first(where: { role($0) == "AXToolbar" }),
              let bar = attribute(element, "AXMenuBar"),
              let archiveMenu = elements(bar as! AXUIElement).first(where: { name($0) == "Archive" }),
              descendants(archiveMenu).contains(where: { name($0) == "Test Archive" && enabled($0) }) else {
            throw Failure("No active archive controls in Free")
        }
        let edits = (descendants(toolbar) + descendants(archiveMenu)).filter {
            ["Add", "Save", "New Folder", "Delete"].contains(name($0))
        }
        try require(edits.isEmpty, "Free exposed editing controls after Paste")
    }

    /// The button of the Add review: an app-modal alert or a sheet whose
    /// default button is Stage Changes.
    func reviewButton(_ title: String) -> AXUIElement? {
        let windows = attribute(element, "AXWindows") as? [AXUIElement] ?? []
        let dialogs = windows.filter { attribute($0, "AXSubrole") as? String == "AXDialog" }
            + (window().map { elements($0).filter { role($0) == "AXSheet" } } ?? [])
        for dialog in dialogs {
            let buttons = descendants(dialog).filter { role($0) == "AXButton" }
            if buttons.contains(where: { name($0) == "Stage Changes" }) {
                return buttons.first { name($0) == title }
            }
        }
        return nil
    }

    func sheet() -> AXUIElement? { reviewButton("Stage Changes") }

    /// A button of any of this ArcForge's windows, sheets and alerts.
    func button(_ matches: (String) -> Bool) -> AXUIElement? {
        for window in attribute(element, "AXWindows") as? [AXUIElement] ?? [] {
            if let button = descendants(window).first(where: { role($0) == "AXButton" && matches(name($0)) }) {
                return button
            }
        }
        return nil
    }

    func quit() {
        guard process.isRunning else { return }
        // A review left open would hold the quit.
        if let cancel = reviewButton("Cancel") {
            AXUIElementPerformAction(cancel, "AXPress" as CFString)
            pause(0.5)
        }
        NSRunningApplication(processIdentifier: process.processIdentifier)?.terminate()
        _ = try? awaitState("ArcForge does not quit", timeout: 10, quiet: true) { process.isRunning ? nil : true }
        if process.isRunning {
            killed.append(archive.lastPathComponent)
            process.stop()
            do {
                leftWhenStopped += try sessionContents()
            } catch {
                failures.append("Could not inspect the stopped session: \(error)")
            }
            forgetLeftovers()
        }
    }
}

/// The two direct processes must see the same sessions for the move.
/// Keep them separate from every other check on this desktop.
let temporaryFolder = storeEdition
    ? fileManager.homeDirectoryForCurrentUser.appendingPathComponent("Library/Containers/com.stokaro.arcforge/Data/tmp")
    : output.appendingPathComponent("temporary", isDirectory: true)
if !storeEdition { try fileManager.createDirectory(at: temporaryFolder, withIntermediateDirectories: false) }
let temporaryRoot = temporaryFolder.appendingPathComponent("arcforge-\(getuid())")

/// What the sessions in the temporary root hold, two levels down.
func sessionContents() throws -> [String] {
    let names: [String]
    do {
        names = try fileManager.contentsOfDirectory(atPath: temporaryRoot.path)
    } catch let error as CocoaError where error.code == .fileReadNoSuchFile {
        return []
    }
    return try names.sorted().flatMap { session -> [String] in
        guard session.hasPrefix("session-") else { return [session] }
        let folder = temporaryRoot.appendingPathComponent(session)
        let inside = try fileManager.contentsOfDirectory(atPath: folder.path)
        return [session] + inside.sorted().map { "\(session)/\($0)" }
    }
}

func forgetLeftovers() {
    // Never delete sessions from a sandbox container.
    guard !storeEdition, !windows.contains(where: { $0.process.isRunning }) else { return }
    let root = temporaryRoot
    let sessions = (try? fileManager.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)) ?? []
    for session in sessions where session.lastPathComponent.hasPrefix("session-") {
        try? fileManager.removeItem(at: session)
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
    // The default button and Cancel, as a click gives them: keys depend on
    // which control of the alert has the keyboard.
    let button = try awaitState("\(title): the review has no button") {
        window.reviewButton(accept ? "Stage Changes" : "Cancel")
    }
    let pressed = AXUIElementPerformAction(button, "AXPress" as CFString)
    try require(pressed == .success, "\(title): the button did not take the press (\(pressed.rawValue))")
    _ = try awaitState("\(title): the review stays open", timeout: 10) { window.sheet() == nil ? true : nil }
}

func save(_ window: Window, _ title: String) throws {
    try window.activate()
    key(keyS, .maskCommand)
    _ = try awaitState("\(title): the save did not finish") { window.staged() ? nil : true }
}

/// Run a step. A window that did not quit when asked fails it, as the
/// Dock's Quit or logging out would have hung.
func step(_ title: String, _ body: () throws -> [String: Any]) {
    let stopped = killed.count
    leftWhenStopped = []
    var result: [String: Any]
    do {
        result = try body()
        if killed.count > stopped {
            result["error"] = "ArcForge did not quit when asked: \(killed[stopped...].joined(separator: ", "))"
        }
    } catch {
        result = ["error": "\(error)"]
    }
    do {
        let sessions = try sessionContents()
        result["sessions_after"] = sessions
        if storeEdition && sessions.contains(where: { $0.hasPrefix("session-") }) {
            throw Failure("ArcForge left an active session after quitting")
        }
    } catch {
        result["error"] = [result["error"] as? String, "\(error)"].compactMap { $0 }.joined(separator: "\n")
    }
    result["step"] = title
    result["result"] = result["error"] == nil ? "passed" : "failed"
    result["sessions_when_stopped"] = leftWhenStopped
    if let error = result["error"] { failures.append("\(title): \(error)") }
    steps.append(result)
}

// The checks before this one in the job may have stopped an ArcForge,
// whose session the first window here would offer to delete; that
// question is not the review this check answers.
// The XCTest host for the local StoreKit session shares the app's bundle
// identifier. A second instance of the package being tested is still a failure.
let running = NSRunningApplication.runningApplications(withBundleIdentifier: Bundle(url: app)?.bundleIdentifier ?? "")
try expect(!running.contains { !storeEdition || $0.bundleURL?.resolvingSymlinksInPath().path == app.resolvingSymlinksInPath().path },
           "Another ArcForge is running. This check needs the desktop to itself.")
let staleSessions = try sessionContents().filter { $0.hasPrefix("session-") && !$0.contains("/") }
try expect(staleSessions.isEmpty, "The replay needs a clean temporary directory")

step(moves ? "Finder copies a file and ArcForge pastes it as Add" : "Free refuses a Finder paste into a ZIP") {
    let before = try Data(contentsOf: target)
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
    try require(pasteboardFiles().contains { $0.resolvingSymlinksInPath().path == outside.path },
                "The Finder file disappeared from the pasteboard before Paste")
    key(keyV, .maskCommand)
    if !moves {
        try window.checkRefusedPaste(original: before)
        return ["archive": try members(target), "paste_refused": true]
    }
    try finishReview(window, accept: true, "Paste")
    _ = try awaitState("the paste was not staged") { window.staged() ? true : nil }
    try save(window, "Paste")
    let written = try members(target)
    try require(written == ["Outside.txt", "target.txt"], "Target.zip holds \(written)")
    return ["clipboard": copied.map(\.path), "archive": written]
}

step("ArcForge copies a folder and Finder pastes it") {
    let original = try Data(contentsOf: out)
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
    if storeEdition {
        // Prove the directory we inspect for cleanup actually held this transfer.
        let root = temporaryRoot.resolvingSymlinksInPath().pathComponents
        let path = offered[0].resolvingSymlinksInPath().pathComponents
        guard path.starts(with: root), path.count > root.count,
              path[root.count].hasPrefix("session-") else {
            throw failed("The Finder copy is outside the app's private session")
        }
        try require(try sessionContents().contains(path[root.count]), "The live session was not visible")
    }
    key(keyV, .maskCommand)
    let pasted = inbox.appendingPathComponent("Docs")
    _ = try awaitState("Finder did not paste the folder") {
        digest(pasted.appendingPathComponent("Images/logo.png")) == Data("logo\n".utf8) ? true : nil
    }
    try require(digest(pasted.appendingPathComponent("guide.txt")) == Data("guide\n".utf8), "guide.txt differs")
    pause(0.8)
    frame("pasted-in-finder")
    // I24. A successful paste must outlive the session that supplied it.
    window.quit()
    try require(!window.process.isRunning && !fileManager.fileExists(atPath: offered[0].path),
                "The clipboard copy still exists after Quit")
    try require(digest(out) == original, "Copy changed Out.zip")
    try require(digest(pasted.appendingPathComponent("Images/logo.png")) == Data("logo\n".utf8)
                && digest(pasted.appendingPathComponent("guide.txt")) == Data("guide\n".utf8),
                "The Finder folder depended on the expired clipboard copy")
    return ["clipboard": offered.map(\.path), "independent_after_quit": true,
            "pasted": try run("/usr/bin/find", [pasted.path]).split(separator: "\n").count]
}

step(moves ? "A cut moves between ArcForge windows only after the save"
     : "Free offers Copy but refuses Cut and Paste into another ZIP") {
    let original = try Data(contentsOf: move)
    let targetBefore = try Data(contentsOf: target)
    let source = try Window(move)
    defer { source.quit() }
    try source.activate()
    NSPasteboard.general.clearContents()
    key(keyA, .maskCommand)
    let beforeCut = NSPasteboard.general.changeCount
    key(keyX, .maskCommand)
    let other = try Window(target)
    defer { other.quit() }
    if !moves {
        // The free edition has no Cut of rows: nothing to prepare.
        try other.activate()
        pause(3)
        try require(pasteboardFiles().isEmpty, "Cut put \(pasteboardFiles()) on the clipboard")
        try require(!source.staged(), "Cut staged a change in the source")
        try source.activate()
        try require(NSPasteboard.general.changeCount == beforeCut, "Cut changed the clipboard in Free")
        key(keyC, .maskCommand)
        _ = try awaitState("Copy did not publish the selected path in Free") {
            NSPasteboard.general.changeCount != beforeCut
                && NSPasteboard.general.string(forType: .string) == "notes.txt" ? true : nil
        }
    }
    // The first window has lost the focus: it prepares the files.
    try other.activate()
    _ = try awaitState("the \(moves ? "cut" : "copied") files are not on the clipboard") {
        pasteboardFiles().contains { $0.lastPathComponent == "notes.txt" } ? true : nil
    }
    key(keyV, .maskCommand)
    if !moves {
        try other.checkRefusedPaste(original: targetBefore)
        try require(!source.staged() && digest(move) == original, "Cut or Copy changed the source in Free")
        try source.activate()
        frame("copy-source-unchanged")
        return ["target": try members(target), "source": try members(move),
                "cut_refused": true, "paste_refused": true]
    }
    try finishReview(other, accept: false, "Cancel")
    try require(!other.staged() && !source.staged(), "Cancel staged a change")
    try require(digest(move) == original && digest(target) == targetBefore, "Cancel changed an archive")
    key(keyV, .maskCommand)
    try finishReview(other, accept: true, "Move")
    _ = try awaitState("the paste was not staged") { other.staged() ? true : nil }
    pause(2)
    try require(!source.staged(), "the source staged the removal before the target saved")
    try require(digest(move) == original && digest(target) == targetBefore, "A ZIP changed before Save")
    try save(other, "Target save")
    let expected = ["notes.txt": "notes\n", "target.txt": "target\n", "Outside.txt": "from Finder\n"]
    try require(try members(target) == expected.keys.sorted(), "Target.zip has unexpected entries")
    for (entry, payload) in expected {
        let bytes = try run("/usr/bin/unzip", ["-p", target.path, entry])
        try require(bytes == payload, "Target.zip saved different bytes for \(entry)")
    }
    let savedTarget = try Data(contentsOf: target)
    _ = try awaitState("the source did not stage the removal") { source.staged() ? true : nil }
    try source.activate()
    frame("cut-removal-staged")
    try require(digest(move) == original, "Move.zip changed before its own save")
    try save(source, "Source save")
    let left = try members(move)
    try require(left.isEmpty, "Move.zip still holds \(left)")
    try require(digest(target) == savedTarget, "Saving the source changed the destination")
    return ["target": try members(target), "source": left, "verified_saved_payloads": true]
}

step("An archive that cannot be changed refuses the paste") {
    let original = digest(locked)
    let window = try Window(locked)
    defer { window.quit() }
    try window.activate()
    _ = try awaitState("Locked.tar did not list kept.txt before Paste") {
        window.showsMember("kept.txt") ? true : nil
    }
    NSPasteboard.general.clearContents()
    try require(NSPasteboard.general.writeObjects([outside as NSURL]), "Could not put Outside.txt on the pasteboard")
    key(keyV, .maskCommand)
    pause(2)
    try require(window.process.isRunning &&
                NSWorkspace.shared.frontmostApplication?.processIdentifier == window.process.processIdentifier &&
                window.showsMember("kept.txt") && !window.showsMember("Outside.txt") &&
                window.sheet() == nil && !window.staged(), "the TAR changed or lost its window after Paste")
    try require(digest(locked) == original, "Locked.tar changed")
    frame("tar-refuses-paste")
    return ["verified_unchanged_member": "kept.txt"]
}

step(moves ? "Quit from outside asks about a minimized window's changes" : "Free quits after refusing Paste") {
    let original = try Data(contentsOf: pending)
    let window = try Window(pending)
    defer { window.quit() }
    try window.activate()
    NSPasteboard.general.clearContents()
    NSPasteboard.general.writeObjects([outside as NSURL])
    key(keyV, .maskCommand)
    if moves {
        try finishReview(window, accept: true, "Pending")
        _ = try awaitState("the paste was not staged") { window.staged() ? true : nil }
    } else {
        try window.checkRefusedPaste(original: original)
    }
    let main = try awaitState("Pending.zip has no window") { window.window() }
    let minimized = AXUIElementSetAttributeValue(main, "AXMinimized" as CFString, kCFBooleanTrue)
    try require(minimized == .success, "the window did not take the minimize (\(minimized.rawValue))")
    _ = try awaitState("the window did not minimize") {
        (attribute(main, "AXMinimized") as? NSNumber)?.boolValue == true ? true : nil
    }
    pause(1)
    // What the Dock's Quit and logging out send.
    NSRunningApplication(processIdentifier: window.process.processIdentifier)?.terminate()
    if !moves {
        _ = try awaitState("Free did not exit after refusing Paste", timeout: 15) {
            window.process.isRunning ? nil : true
        }
        try require(digest(pending) == original, "Quit changed Pending.zip")
        return ["clean_exit": true]
    }
    let discard = try awaitState("the quit did not ask about the staged changes", timeout: 15) {
        window.button { $0.hasPrefix("Don") && $0.hasSuffix("Save") }
    }
    pause(0.5)
    frame("quit-asks")
    let pressed = AXUIElementPerformAction(discard, "AXPress" as CFString)
    try require(pressed == .success, "Don't Save did not take the press (\(pressed.rawValue))")
    _ = try awaitState("ArcForge did not quit after Don't Save", timeout: 15) { window.process.isRunning ? nil : true }
    try require(digest(pending) == original, "Pending.zip changed")
    let left = try sessionContents().filter { $0.hasPrefix("session-") && !$0.contains("/") }
    try require(left.isEmpty, "the quit left \(left)")
    return [:]
}

let report: [String: Any] = [
    "check": "Copy and paste between ArcForge, Finder and a second ArcForge window",
    "macos": ProcessInfo.processInfo.operatingSystemVersionString,
    "variant": variant ?? "",
    "package_source_commit": package?["source_commit"] as? String ?? "",
    "stale_sessions_removed": staleSessions,
    "steps": steps,
    "frames": frames,
    "killed": killed,
    "failures": failures,
    "result": failures.isEmpty ? "passed" : "failed",
]
let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
try bytes.write(to: output.appendingPathComponent("report.json"))
print(failures.isEmpty ? "File transfer verification passed." : "File transfer verification failed. See report.json.")
exit(failures.isEmpty ? 0 : 1)
