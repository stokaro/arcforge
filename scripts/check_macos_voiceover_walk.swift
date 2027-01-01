// Walk the VoiceOver cursor through every control of ArcForge's windows (#1203).
//
// Moves the cursor with VoiceOver's own commands, goes into each group and
// writes down what VoiceOver calls each stop. Then it compares the stops with
// the accessibility tree. The check fails when
//
// - a stop has a role but no name, such as “heading” or “image”,
// - VoiceOver calls a divider collapsed while the panes beside it are open,
//   or a divider has two stops,
// - a control of the tree was never a stop, or
// - a phrase that a scene requires was not said.
//
// It only reads and opens forms, which it cancels. The archive is not changed.
//
// Usage on a disposable Mac, with the Full app and Field notes.zip:
//   ARCFORGE_DISPOSABLE_MAC=1 check_macos_voiceover_walk ARCFORGE ARCHIVE OUTPUT.json [SCENE…]
// VoiceOver has to allow AppleScript before. The notes in
// docs/verification/macos-workspace.md have the commands.

import AppKit
import ApplicationServices
import Foundation

setvbuf(stdout, nil, _IOLBF, 0)

func pause(_ seconds: TimeInterval) { RunLoop.main.run(until: Date().addingTimeInterval(seconds)) }

// MARK: The accessibility tree

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func string(_ node: AXUIElement, _ name: String) -> String? {
    guard let value = attribute(node, name) else { return nil }
    if CFGetTypeID(value) == CFStringGetTypeID() { return (value as! String).isEmpty ? nil : (value as! String) }
    return (value as? NSNumber)?.stringValue
}

func element(_ node: AXUIElement, _ name: String) -> AXUIElement? {
    guard let value = attribute(node, name), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
    return (value as! AXUIElement)
}

func children(_ node: AXUIElement) -> [AXUIElement] { attribute(node, "AXChildren") as? [AXUIElement] ?? [] }

func role(_ node: AXUIElement) -> String { string(node, "AXRole") ?? "" }

func name(_ node: AXUIElement) -> String? {
    string(node, "AXTitle") ?? string(node, "AXDescription") ?? string(node, "AXPlaceholderValue")
}

func frame(_ node: AXUIElement) -> CGRect? {
    guard let position = attribute(node, "AXPosition"), let size = attribute(node, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID() else { return nil }
    var rect = CGRect.zero
    AXValueGetValue(position as! AXValue, .cgPoint, &rect.origin)
    AXValueGetValue(size as! AXValue, .cgSize, &rect.size)
    return rect
}

func descendants(_ node: AXUIElement, depth: Int = 0) -> [AXUIElement] {
    depth > 20 ? [] : [node] + children(node).flatMap { descendants($0, depth: depth + 1) }
}

/// The controls below `node` that a person can use, by name. Parts of a
/// control, such as the arrows of a scroll bar or the disclosure buttons of an
/// outline, belong to the whole.
func controls(_ node: AXUIElement) -> [(role: String, name: String?)] {
    let whole: Set<String> = ["AXScrollBar", "AXTextField", "AXOutline", "AXRow", "AXSlider", "AXPopUpButton", "AXMenuButton", "AXSheet"]
    let wanted: Set<String> = ["AXButton", "AXCheckBox", "AXRadioButton", "AXPopUpButton", "AXMenuButton", "AXTextField",
                               "AXTextArea", "AXLink", "AXSlider", "AXSplitter", "AXHeading", "AXImage"]
    let ignored: Set<String> = ["AXCloseButton", "AXMinimizeButton", "AXFullScreenButton", "AXZoomButton", "AXSortButton"]
    return children(node).flatMap { child -> [(role: String, name: String?)] in
        let kind = role(child)
        var found: [(role: String, name: String?)] = []
        if wanted.contains(kind), !ignored.contains(string(child, "AXSubrole") ?? ""), let box = frame(child), !box.isEmpty {
            found.append((kind, name(child)))
        }
        return whole.contains(kind) ? found : found + controls(child)
    }
}

// MARK: VoiceOver

struct Failure: Error { let reason: String }

/// The walk takes about ten minutes. Past this it says where it is and ends,
/// so that a job is not stopped with VoiceOver on and without a report.
let deadline = Date().addingTimeInterval(30 * 60)

/// What VoiceOver answers. It can take seconds to answer while it speaks.
func ask(_ request: String) -> String? {
    for _ in 0..<3 {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/osascript")
        process.arguments = ["-e", "with timeout of 5 seconds", "-e", "tell application \"VoiceOver\"", "-e", request,
                             "-e", "end tell", "-e", "end timeout"]
        let output = Pipe()
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        do { try process.run() } catch { return nil }
        // The timeout of AppleScript does not cover a VoiceOver that starts.
        let stop = DispatchWorkItem { process.terminate() }
        DispatchQueue.global().asyncAfter(deadline: .now() + 10, execute: stop)
        defer { stop.cancel() }
        let data = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        if process.terminationStatus == 0 {
            return String(decoding: data, as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
                .replacingOccurrences(of: "\n", with: " ")
        }
        pause(0.5)
    }
    return nil
}

/// What is under the VoiceOver cursor, and where.
struct Stop: Equatable {
    let text: String
    let bounds: String
}

/// Where the last answer found the cursor.
var place = Stop(text: "", bounds: "")

func cursor() throws -> Stop {
    if Date() > deadline { throw Failure(reason: "The walk took too long. It was at “\(place.text)”.") }
    // The answer is a list: the text, which can have commas, and four numbers.
    guard let answer = ask("return {text under cursor of vo cursor, bounds of vo cursor}") else {
        throw Failure(reason: "VoiceOver does not answer.")
    }
    let parts = answer.components(separatedBy: ", ")
    return Stop(text: parts.dropLast(4).joined(separator: ", "), bounds: parts.suffix(4).joined(separator: ", "))
}


/// The stop after a move, or nil at the end. A move can take a second. Going
/// into an empty list changes the level and not the stop, so only a move to
/// the side is repeated.
func move(_ direction: String) throws -> Stop? {
    let before = place
    for _ in 0..<(direction == "right" ? 2 : 1) {
        guard ask("tell vo cursor to move \(direction)") != nil else { continue }
        let end = Date().addingTimeInterval(1.5)
        while Date() < end {
            pause(0.1)
            place = try cursor()
            if place != before {
                // The text can follow the frame of the cursor.
                pause(0.1)
                place = try cursor()
                return place
            }
        }
    }
    return nil
}

// MARK: The walk

let roleWords: Set<String> = [
    "area", "browser", "button", "cell", "checkbox", "checked", "collapsed", "column", "default", "dimmed", "disclosure",
    "edit", "expanded", "field", "group", "heading", "horizontal", "image", "left", "link", "list", "menu", "off",
    "on", "outline", "pop", "radio", "right", "row", "secure", "selected", "slider", "splitter", "switch", "table", "text",
    "triangle", "unchecked", "up", "vertical",
]

/// Whether a stop has nothing but a role and a state. “Outline” is the name of
/// a view.
func isNameless(_ text: String) -> Bool {
    let words = text.lowercased().components(separatedBy: CharacterSet.alphanumerics.inverted).filter { !$0.isEmpty && Int($0) == nil }
    return text.isEmpty || !words.isEmpty && words.allSatisfy(roleWords.contains) && text != "Outline" && !text.hasPrefix("Edit…")
}

func isContainer(_ text: String) -> Bool {
    ["toolbar", "group", "table", "list", "scroll area"].contains { text.hasSuffix($0) }
}

var stops: [(depth: Int, stop: Stop)] = []

/// How many stops to read on a level that starts with `text`. The rows of a
/// list are alike, so the first ones stand for all. The cursor selects the
/// rows that it reads, and in a list of pages that opens another page.
func stopsToRead(_ text: String) -> Int {
    text.contains(" cell") ? 1 : text.hasSuffix("row") ? 6 : 80
}

func walk(_ depth: Int, from first: Stop, limit: Int) throws {
    var current = first
    for count in 1... {
        stops.append((depth, current))
        print(String(repeating: "  ", count: depth) + current.text)
        if depth < 6, stops.count < 400, isContainer(current.text), var inside = try move("into item") {
            // The cursor does not always enter a group at its first item. In
            // a list it starts at the selected row, and that one will do.
            for _ in 0..<80 {
                guard stopsToRead(inside.text) == 80, let earlier = try move("left") else { break }
                inside = earlier
            }
            try walk(depth + 1, from: inside, limit: stopsToRead(inside.text))
            if let back = try move("out of item") { current = back }
        }
        guard count < limit, let next = try move("right") else { return }
        current = next
    }
}

func walkWindow() throws {
    stops = []
    place = try cursor()
    for _ in 0..<12 { if try move("out of item") == nil { break } }
    // The first item is that of the page, and the list of pages is before it.
    _ = try move("to first item")
    for _ in 0..<80 { if try move("left") == nil { break } }
    try walk(0, from: place, limit: 80)
}

// MARK: ArcForge

let environment = ProcessInfo.processInfo.environment
let arguments = CommandLine.arguments
var model = [CChar](repeating: 0, count: 64)
var modelSize = model.count
sysctlbyname("hw.model", &model, &modelSize, nil, 0)
let hosted = environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted"
guard environment["ARCFORGE_DISPOSABLE_MAC"] == "1", hosted || String(cString: model).hasPrefix("VirtualMac"), arguments.count > 3 else {
    fputs("usage on a disposable Mac: ARCFORGE_DISPOSABLE_MAC=1 check_macos_voiceover_walk ARCFORGE ARCHIVE OUTPUT.json [SCENE…]\n", stderr)
    exit(2)
}

let application = Process()
application.executableURL = URL(fileURLWithPath: arguments[1])
application.arguments = [arguments[2]]
let home = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("voiceover-walk-\(ProcessInfo.processInfo.processIdentifier)")
var app = AXUIElementCreateSystemWide()

func windows() -> [AXUIElement] { attribute(app, "AXWindows") as? [AXUIElement] ?? [] }

/// The sheet or the window with the keyboard.
func front() throws -> AXUIElement {
    guard let window = element(app, "AXFocusedWindow") ?? element(app, "AXMainWindow") else { throw Failure(reason: "No window") }
    return children(window).first { role($0) == "AXSheet" } ?? window
}

func wait<T>(_ what: String, _ find: () -> T?) throws -> T {
    let end = Date().addingTimeInterval(15)
    while Date() < end {
        if let found = find() { return found }
        pause(0.25)
    }
    throw Failure(reason: "\(what) did not appear.")
}

func press(_ node: AXUIElement) throws {
    guard AXUIElementPerformAction(node, "AXPress" as CFString) == .success else {
        throw Failure(reason: "Could not press \(name(node) ?? role(node)).")
    }
    pause(1.5)
}

func control(_ kind: String, _ title: String) throws -> AXUIElement {
    try wait(title) { windows().flatMap { descendants($0) }.first { role($0) == kind && name($0) == title } }
}

func choose(_ menu: String, _ command: String) throws {
    try press(wait("\(menu) > \(command)") {
        element(app, "AXMenuBar").map(children)?.first { string($0, "AXTitle") == menu }
            .flatMap { children($0).first }.map(children)?
            .first { string($0, "AXTitle") == command && string($0, "AXEnabled") == "1" }
    })
}

func key(_ code: CGKeyCode) {
    for down in [true, false] {
        CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)?.post(tap: .cghidEventTap)
        pause(0.05)
    }
    pause(0.8)
}

let escape: CGKeyCode = 53, down: CGKeyCode = 125

var problems: [String] = []
var report: [String: Any] = ["os": ProcessInfo.processInfo.operatingSystemVersionString]
var scenes: [[String: Any]] = []

/// Walk what is in front, and compare it with the tree.
func check(_ scene: String, dividers: [String] = [], says required: [String] = []) throws {
    print("== \(scene)")
    let expected = controls(try front())
    try walkWindow()
    let texts = stops.map(\.stop.text)
    var found: [String] = []
    // The Passwords page has the least: the search field and a button. The
    // divider of a system split view does not count: macOS 26 does not show it here.
    let own = expected.filter { $0.role != "AXSplitter" }.count
    if own < 2 { found.append("has only \(own) controls in the tree") }
    // The divider of a system split view has no name in any application.
    found += texts.filter { isNameless($0) && !(dividers.isEmpty && $0 == "vertical splitter") }.map { "has no name: “\($0)”" }
    found += texts.filter { $0.contains("splitter") && $0.contains("collapsed") }.map { "is not collapsed: “\($0)”" }
    for control in expected where control.name == nil && control.role != "AXSplitter" {
        found.append("\(control.role) has no name in the tree")
    }
    // Each control needs a stop of its own. The longest names choose first,
    // so that “Open” does not take the stop of “Open Preview Window”.
    var free = texts
    for control in expected.sorted(by: { ($0.name ?? "").count > ($1.name ?? "").count }) {
        guard let name = control.name else { continue }
        if let stop = free.firstIndex(where: { $0.contains(name) }) {
            free.remove(at: stop)
        } else {
            found.append("was not reached: \(control.role) “\(name)”")
        }
    }
    let heard = texts.filter { $0.hasSuffix("divider vertical splitter") }.map { $0.components(separatedBy: " vertical")[0] }
    if heard != dividers { found.append("has the dividers \(heard) and not \(dividers)") }
    found += required.filter { !texts.contains($0) }.map { "did not say “\($0)”" }
    problems += found.map { "\(scene): \($0)" }
    scenes.append(["scene": scene, "controls": expected.count, "problems": found,
                   "stops": stops.map { ["depth": $0.depth, "text": $0.stop.text, "bounds": $0.stop.bounds] as [String: Any] }])
}

let both = ["Files divider", "Inspector divider"]
let all: [(name: String, run: () throws -> Void)] = [
    ("workspace", {
        try check("workspace", dividers: both, says: ["Files sidebar group", "Inspector group", "Archive group"])
        try press(control("AXButton", "Sidebar"))
        try check("closed sidebar", dividers: ["Inspector divider"])
        try press(control("AXButton", "Sidebar"))
    }),
    ("views", {
        for view in ["Columns", "Icons"] {
            try choose("View", "as \(view)")
            // The cursor selects what it reads.
            try check(view, dividers: both, says: ["Documents selected, folder", "README.txt selected"])
        }
        try choose("View", "as Flat List")
        // The first file is a picture.
        let list = try wait("The list") { windows().flatMap { descendants($0) }.first { role($0) == "AXOutline" && name($0) == "Archive contents" } }
        AXUIElementSetAttributeValue(list, "AXFocused" as CFString, kCFBooleanTrue)
        key(down)
        pause(2)
        try check("picture", dividers: both, says: ["Preview image"])
        try press(control("AXRadioButton", "Information"))
        try check("information", dividers: both, says: ["Information selected radio button, 2 of 3", "CRC32 Checksum algorithm pop up button"])
        try press(control("AXRadioButton", "Overview"))
        try choose("View", "as Outline")
    }),
    ("settings", {
        try choose("ArcForge", "Settings…")
        for page in ["General", "Columns", "Extracting", "Opening Files", "Places", "Filters", "Presets", "Passwords", "Advanced"] {
            let row = try wait(page) {
                windows().flatMap { descendants($0) }.first { row in
                    role(row) == "AXRow" && descendants(row).contains { string($0, "AXValue") == page }
                }
            }
            AXUIElementSetAttributeValue(row, "AXSelected" as CFString, kCFBooleanTrue)
            pause(1)
            // The cell of the page has its title alone, without its symbol.
            try check("settings \(page)", says: ["\(page) cell"])
        }
        key(escape)
    }),
    ("creation", {
        try choose("File", "New Archive…")
        try check("new archive", says: ["Files heading", "Not Chosen Folder pop up button"])
        try press(control("AXButton", "More Options"))
        try check("new archive, all options", says: ["What goes into the archive? heading"])
        key(escape)
    }),
    ("activity", {
        try choose("Window", "Activity")
        try check("activity", says: ["Activity empty  table"])
        key(escape)
    }),
]

do {
    try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
    application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { $1 }
    try application.run()
    app = AXUIElementCreateApplication(application.processIdentifier)
    _ = try wait("The archive") {
        element(app, "AXMainWindow").flatMap { window in descendants(window).first { name($0) == "Archive contents" } }
    }
    let starter = "/System/Library/CoreServices/VoiceOver.app/Contents/MacOS/VoiceOverStarter"
    let start = Process()
    // macOS 27 has no starter.
    let old = FileManager.default.fileExists(atPath: starter)
    start.executableURL = URL(fileURLWithPath: old ? starter : "/usr/bin/open")
    start.arguments = old ? [] : ["/System/Library/CoreServices/VoiceOver.app"]
    try start.run()
    start.waitUntilExit()
    pause(8)
    NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    _ = try wait("VoiceOver") { ask("return text under cursor of vo cursor") }
    pause(2)
    let chosen = Set(arguments.dropFirst(4))
    let unknown = chosen.subtracting(all.map(\.name))
    if !unknown.isEmpty { throw Failure(reason: "No such scene: \(unknown.sorted())") }
    for scene in all where chosen.isEmpty || chosen.contains(scene.name) { try scene.run() }
} catch let failure as Failure {
    problems.append(failure.reason)
} catch {
    problems.append(String(describing: error))
}
_ = ask("quit")
if application.isRunning {
    application.terminate()
    application.waitUntilExit()
}
try? FileManager.default.removeItem(at: home)
report["scenes"] = scenes
report["problems"] = problems
report["passed"] = problems.isEmpty
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys]).write(to: URL(fileURLWithPath: arguments[3]))
print("VoiceOver walk: \(scenes.count) scenes, \(problems.count) problems")
if !problems.isEmpty {
    fputs(problems.joined(separator: "\n") + "\n", stderr)
    exit(1)
}
