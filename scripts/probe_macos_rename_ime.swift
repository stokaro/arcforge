// Replays Japanese input in inline Rename and in the archive search field.
//
// Usage on a hosted runner: probe_macos_rename_ime [EXECUTABLE ARCHIVE OUTPUT]
// Pass --dead-keys before the three paths to replay a US/ABC dead key.
// Pass --voiceover-captions to capture the system caption panel on the same display.
// Pass --password-ime with the path to one synthetic input file in place of the archive.
// Without arguments it reports the permissions and the input sources.
//
// A native window gets the same keys first. It shows how many times Return
// has to be pressed until a candidate is confirmed, and how many times
// Escape until a reading is gone. ArcForge is compared with that. The input
// source is switched at different moments, each in a new process: before
// the program starts, with the list focused, and with the field open. It is
// switched with the system shortcut, as a user does, and by this tool with
// TISSelectInputSource, which a field that is already active can miss.

import AppKit
import ApplicationServices
import Carbon
import Foundation

func sourceID(_ source: TISInputSource) -> String? {
    guard let value = TISGetInputSourceProperty(source, kTISPropertyInputSourceID) else {
        return nil
    }
    return Unmanaged<CFString>.fromOpaque(value).takeUnretainedValue() as String
}

let romajiParentID = "com.apple.inputmethod.Kotoeri.RomajiTyping"

func keyboardInputSources(includeDisabled: Bool) -> [TISInputSource]? {
    let properties = [kTISPropertyInputSourceCategory as String: kTISCategoryKeyboardInputSource]
    guard let list = TISCreateInputSourceList(properties as CFDictionary, includeDisabled) else {
        return nil
    }
    return list.takeRetainedValue() as NSArray as? [TISInputSource]
}

func romajiInputSources(includeDisabled: Bool) -> [TISInputSource]? {
    keyboardInputSources(includeDisabled: includeDisabled)?.filter {
        sourceID($0) == "\(romajiParentID).Japanese"
    }
}

func preflight() throws {
    let installed = romajiInputSources(includeDisabled: true)
    let enabled = romajiInputSources(includeDisabled: false)
    let report: [String: Any] = [
        "can_post_keyboard_input": CGPreflightPostEventAccess(),
        "can_read_accessibility": AXIsProcessTrusted(),
        "can_record_test_window": CGPreflightScreenCaptureAccess(),
        "can_read_input_sources": installed != nil && enabled != nil,
        "current_input_source": currentSource().flatMap(sourceID) ?? "",
        "romaji_parent_enabled": keyboardInputSources(includeDisabled: false)?
            .contains(where: { sourceID($0) == romajiParentID }) ?? false,
        "installed_romaji_sources": installed?.compactMap(sourceID) ?? [],
        "enabled_romaji_sources": enabled?.compactMap(sourceID) ?? [],
    ]
    let data = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    FileHandle.standardOutput.write(data)
    print("")
}

struct ProbeError: Error, CustomStringConvertible {
    let description: String
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ProbeError(description: message) }
}

func pause(_ seconds: TimeInterval) {
    RunLoop.current.run(until: Date().addingTimeInterval(seconds))
}

func capture(_ url: URL, frame: CGRect) throws {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    let region = [frame.minX, frame.minY, frame.width, frame.height].map { String(Int($0.rounded())) }
    process.arguments = ["-x", "-R", region.joined(separator: ","), url.path]
    try process.run()
    process.waitUntilExit()
    try require(process.terminationStatus == 0, "Capture failed")
}

func press(_ virtualKey: CGKeyCode, flags: CGEventFlags = []) {
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: virtualKey, keyDown: down)
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
        pause(0.05)
    }
    pause(0.24)
}

func windowFrame(for application: Process, size: CGSize, display: CGRect) throws -> (CGRect, CGWindowID, Bool) {
    let app = AXUIElementCreateApplication(application.processIdentifier)
    var value: CFTypeRef?
    let deadline = Date().addingTimeInterval(12)
    repeat {
        _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
        if AXUIElementCopyAttributeValue(app, "AXMainWindow" as CFString, &value) == .success { break }
        pause(0.12)
    } while Date() < deadline
    guard let value, CFGetTypeID(value) == AXUIElementGetTypeID() else {
        throw ProbeError(description: "ArcForge's AppKit window did not appear")
    }
    let window = value as! AXUIElement
    var before: CFTypeRef?
    var initialSize = CGSize.zero
    if AXUIElementCopyAttributeValue(window, "AXSize" as CFString, &before) == .success,
       let before, CFGetTypeID(before) == AXValueGetTypeID() {
        AXValueGetValue(before as! AXValue, .cgSize, &initialSize)
    }
    let restoredSize = abs(initialSize.width - size.width) <= 2 && abs(initialSize.height - size.height) <= 2
    var dimensions = size
    var origin = CGPoint(x: display.midX - size.width / 2, y: display.midY - size.height / 2)
    if !restoredSize {
        try require(AXUIElementSetAttributeValue(window, "AXSize" as CFString, AXValueCreate(.cgSize, &dimensions)!) == .success,
                    "Could not set the AppKit window size")
    }
    try require(AXUIElementSetAttributeValue(window, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!) == .success,
                "Could not center the AppKit window")
    pause(1.0)
    // The window server and the activation can take a few seconds.
    let until = Date().addingTimeInterval(10)
    var state = "no window"
    var clickedWindow = false
    while Date() < until {
        let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                                kCGNullWindowID) as? [[String: Any]] ?? []
        let info = windows.first {
            $0[kCGWindowOwnerPID as String] as? Int32 == application.processIdentifier && $0[kCGWindowLayer as String] as? Int == 0
        }
        let front = NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
        if let info, let id = (info[kCGWindowNumber as String] as? NSNumber)?.uint32Value,
           let bounds = info[kCGWindowBounds as String] as? NSDictionary, let box = CGRect(dictionaryRepresentation: bounds) {
            if front && abs(box.width - size.width) <= 2 && abs(box.height - size.height) <= 2 { return (box, id, restoredSize) }
            let foreground = NSWorkspace.shared.frontmostApplication?.localizedName ?? "none"
            state = "\(box), active \(front), foreground \(foreground)"
            if !front && !clickedWindow {
                let position = CGPoint(x: box.midX, y: box.maxY - 52)
                let visibleOwner = windows.first { window in
                    guard let bounds = window[kCGWindowBounds as String] as? NSDictionary,
                          let rectangle = CGRect(dictionaryRepresentation: bounds) else { return false }
                    return rectangle.contains(position)
                        && (window[kCGWindowAlpha as String] as? Double ?? 1) > 0
                }
                if visibleOwner?[kCGWindowOwnerPID as String] as? Int32 == application.processIdentifier {
                    click(position)
                    clickedWindow = true
                }
            }
        }
        if !front { _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate() }
        pause(0.5)
    }
    throw ProbeError(description: "The window did not become active with \(size): \(state)")
}



func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else { return nil }
    return value
}

func children(_ node: AXUIElement) -> [AXUIElement] { attribute(node, "AXChildren") as? [AXUIElement] ?? [] }

func descendants(_ root: AXUIElement) -> [AXUIElement] {
    var found = children(root)
    var index = 0
    while index < found.count && found.count < 2000 {
        found += children(found[index])
        index += 1
    }
    return found
}

func label(_ node: AXUIElement) -> String {
    for key in ["AXTitle", "AXDescription"] {
        if let text = attribute(node, key) as? String, !text.isEmpty { return text }
    }
    return ""
}

func point(_ element: AXUIElement, leadingOffset: CGFloat? = nil) throws -> CGPoint {
    guard let origin = attribute(element, "AXPosition"), CFGetTypeID(origin) == AXValueGetTypeID(),
        let size = attribute(element, "AXSize"), CFGetTypeID(size) == AXValueGetTypeID() else {
        throw ProbeError(description: "The accessibility element has no screen bounds")
    }
    var position = CGPoint.zero
    var bounds = CGSize.zero
    AXValueGetValue(origin as! AXValue, .cgPoint, &position)
    AXValueGetValue(size as! AXValue, .cgSize, &bounds)
    try require(bounds.width > 0 && bounds.height > 0, "The button has no visible hit area")
    let x = min(leadingOffset ?? bounds.width / 2, bounds.width / 2)
    return CGPoint(x: position.x + x, y: position.y + bounds.height / 2)
}

func click(_ location: CGPoint) {
    for kind: CGEventType in [.mouseMoved, .leftMouseDown, .leftMouseUp] {
        CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: location, mouseButton: .left)?
            .post(tap: .cghidEventTap)
        pause(0.10)
    }
}

func currentSource() -> TISInputSource? {
    TISCopyCurrentKeyboardInputSource()?.takeRetainedValue()
}

// MARK: - The native reference

/// A text field and a search field. The marked state of the focused field
/// is written to a file ten times a second.
func showNativeWindow(_ state: URL) -> Never {
    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    let window = NSWindow(contentRect: NSRect(x: 200, y: 300, width: 600, height: 300),
                          styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
    window.title = "Native input"
    let name = NSTextField(string: "notes.txt")
    name.frame = NSRect(x: 20, y: 240, width: 400, height: 24)
    let search = NSSearchField(frame: NSRect(x: 20, y: 190, width: 400, height: 24))
    window.contentView!.addSubview(name)
    window.contentView!.addSubview(search)
    name.nextKeyView = search
    search.nextKeyView = name
    let menu = NSMenu()
    let heading = NSMenuItem(title: "Native", action: nil, keyEquivalent: "")
    heading.submenu = NSMenu(title: "Native")
    menu.addItem(heading)
    app.mainMenu = menu
    window.makeKeyAndOrderFront(nil)
    window.makeFirstResponder(name)
    name.currentEditor()?.selectedRange = NSRange(location: 0, length: 5)
    app.activate(ignoringOtherApps: true)
    let timer = Timer(timeInterval: 0.1, repeats: true) { _ in
        guard let editor = window.firstResponder as? NSTextView else { return }
        let field = editor.delegate === search ? "search" : "name"
        let line = "\(field)|\(editor.hasMarkedText())|\(editor.string)"
        try? Data(line.utf8).write(to: state, options: .atomic)
    }
    RunLoop.main.add(timer, forMode: .common)
    app.run()
    exit(0)
}

// MARK: - One process under test

final class Session {
    let process = Process()
    let ax: AXUIElement
    let frame: CGRect

    init(_ executable: URL, _ arguments: [String], _ environment: [String: String], size: CGSize,
         captureOnLaunchFailure: URL? = nil) throws {
        process.executableURL = executable
        process.arguments = arguments
        process.environment = environment
        try process.run()
        ax = AXUIElementCreateApplication(process.processIdentifier)
        AXUIElementSetMessagingTimeout(ax, 2)
        do {
            frame = try windowFrame(for: process, size: size, display: CGDisplayBounds(CGMainDisplayID())).0
        } catch {
            if let captureOnLaunchFailure {
                try? capture(captureOnLaunchFailure, frame: CGDisplayBounds(CGMainDisplayID()))
            }
            if process.isRunning { process.terminate() }
            process.waitUntilExit()
            throw error
        }
    }
    func end() {
        if process.isRunning { process.terminate() }
        process.waitUntilExit()
    }
    func rows() -> [String: AXUIElement] {
        guard let window = attribute(ax, "AXMainWindow") else { return [:] }
        let list = descendants(window as! AXUIElement).first {
            attribute($0, "AXRole") as? String == "AXOutline" && label($0) == "Archive contents"
        }
        var found: [String: AXUIElement] = [:]
        for row in list.map(descendants) ?? [] where attribute(row, "AXRole") as? String == "AXRow" {
            // The name of a renamed row ends with ", Renamed from notes.txt".
            found[label(row).components(separatedBy: ", Renamed from ")[0]] = row
        }
        return found
    }
    func names() -> [String] { rows().keys.sorted() }
    /// The text of the focused field with its reading, and which field.
    func field() -> (text: String, name: String)? {
        guard let focus = attribute(ax, "AXFocusedUIElement"), CFGetTypeID(focus) == AXUIElementGetTypeID() else { return nil }
        let node = focus as! AXUIElement
        guard attribute(node, "AXRole") as? String == "AXTextField" else { return nil }
        let search = attribute(node, "AXSubrole") as? String == "AXSearchField"
        return (attribute(node, "AXValue") as? String ?? "", search ? "search" : label(node))
    }
    func text() -> String { field()?.text ?? "no field" }
    func wait(_ what: String, _ seconds: TimeInterval = 8, _ condition: () -> Bool) throws {
        let deadline = Date().addingTimeInterval(seconds)
        repeat {
            if condition() { return }
            pause(0.13)
        } while Date() < deadline
        throw ProbeError(description: "\(what); field \(text()), rows \(names())")
    }
    var retries: [String] = []
    func openNameEditor(_ name: String) throws {
        for attempt in 1...3 {
            guard let row = rows()[name] else { throw ProbeError(description: "No row \(name) in \(names())") }
            click(try point(row))
            let selected = attribute(rows()[name] ?? row, "AXSelected") as? Bool ?? false
            press(36) // Return opens the inline rename field on macOS.
            do {
                try wait("Return did not open the name field", 3) { self.field()?.text == name }
                pause(0.4)
                return
            } catch {
                let front = NSWorkspace.shared.frontmostApplication?.localizedName ?? "none"
                retries.append("attempt \(attempt): row selected \(selected) after the click, \(rowSelected(name)) after Return, active \(front), \(focusAndField())")
                if attempt == 3 { throw ProbeError(description: "\(error); \(retries)") }
            }
        }
    }
    /// The focused element, and whether a name field is in the tree at all:
    /// the field can be open while the window reports no focus.
    func focusAndField() -> String {
        let focus = attribute(ax, "AXFocusedUIElement").map { value -> String in
            let node = value as! AXUIElement
            return "\(attribute(node, "AXRole") as? String ?? "?") \(label(node))"
        } ?? "no focused element"
        let fields = attribute(ax, "AXMainWindow").map { descendants($0 as! AXUIElement) }?
            .filter { attribute($0, "AXRole") as? String == "AXTextField" }
            .map { attribute($0, "AXValue") as? String ?? "" } ?? []
        return "\(focus), text fields \(fields)"
    }
    func rowSelected(_ name: String) -> Bool { rows()[name].flatMap { attribute($0, "AXSelected") as? Bool } ?? false }
    func openSearch() throws {
        press(3, flags: .maskCommand)
        try wait("Command-F did not focus the search field") { self.field()?.name == "search" }
        try require(text().isEmpty, "The search field is not empty: \(text())")
    }
}

/// The windows over the desktop that have the candidates.
func panels() -> [[String: Any]] {
    let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    return all.compactMap { info in
        let owner = info[kCGWindowOwnerName as String] as? String ?? ""
        let layer = info[kCGWindowLayer as String] as? Int ?? 0
        guard layer > 0, !["Window Server", "Dock", "Control Center", "SystemUIServer", "Spotlight"].contains(owner) else { return nil }
        return ["owner": owner, "layer": layer, "bounds": info[kCGWindowBounds as String] ?? [:]]
    }
}
func typeKana() { for key in [40, 0, 45, 0] { press(CGKeyCode(key)) } }

// MARK: - The replay

func replay(_ executable: URL, fixture: URL, output: URL, environment: [String: String]) throws {
    try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "The display must be isolated")
    try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
                "Native desktop permissions unavailable")
    let reference = try Data(contentsOf: fixture)
    NSApplication.shared.setActivationPolicy(.accessory)
    let size = CGSize(width: 900, height: 660)

    guard let original = currentSource() ?? TISCopyCurrentKeyboardLayoutInputSource()?.takeRetainedValue() else {
        throw ProbeError(description: "No restorable keyboard input source")
    }
    let parentWasEnabled = keyboardInputSources(includeDisabled: false)?.contains { sourceID($0) == romajiParentID } ?? false
    guard let parent = keyboardInputSources(includeDisabled: true)?.first(where: { sourceID($0) == romajiParentID }) else {
        throw ProbeError(description: "The Japanese Romaji parent input method is unavailable")
    }
    if !parentWasEnabled { try require(TISEnableInputSource(parent) == noErr, "Could not enable the Japanese Romaji parent") }
    guard let selected = romajiInputSources(includeDisabled: true)?.first, let selectedID = sourceID(selected) else {
        throw ProbeError(description: "Japanese Romaji input is unavailable")
    }
    let modeWasEnabled = !(romajiInputSources(includeDisabled: false) ?? []).isEmpty
    if !modeWasEnabled { try require(TISEnableInputSource(selected) == noErr, "Could not enable Japanese Romaji input") }
    defer {
        _ = TISSelectInputSource(original)
        if !modeWasEnabled { _ = TISDisableInputSource(selected) }
        if !parentWasEnabled { _ = TISDisableInputSource(parent) }
    }
    func active() -> String { currentSource().flatMap(sourceID) ?? "none" }
    func useEnglish() {
        _ = TISSelectInputSource(original)
        pause(0.8)
    }
    /// With the system shortcut for the previous input source, or from here.
    func useJapanese(shortcut: Bool = false) throws {
        var status: OSStatus = noErr
        if shortcut {
            // Control goes down and up as its own key, as on a keyboard.
            let keys = CGEventSource(stateID: .hidSystemState)
            func post(_ key: CGKeyCode, _ down: Bool, _ flags: CGEventFlags, modifier: Bool = false) {
                let event = CGEvent(keyboardEventSource: keys, virtualKey: key, keyDown: down)
                if modifier { event?.type = .flagsChanged }
                event?.flags = flags
                event?.post(tap: .cghidEventTap)
                pause(0.06)
            }
            post(59, true, .maskControl, modifier: true)
            post(49, true, .maskControl)
            post(49, false, .maskControl)
            post(59, false, [], modifier: true)
        } else {
            status = TISSelectInputSource(selected)
        }
        pause(0.8)
        try require(active() == selectedID, "Japanese did not become active (shortcut \(shortcut), status \(status), current \(active()))")
        pause(2) // the input method runs in its own process
    }
    // The shortcut goes to the previous source, so use both once.
    try useJapanese()
    useEnglish()

    var report: [String: Any] = [
        "source": environment["REPLAY_SOURCE"] ?? "unknown", "platform": ProcessInfo.processInfo.operatingSystemVersionString,
        "input_source": selectedID, "original_source": sourceID(original) ?? "",
    ]
    func save() throws {
        try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
            .write(to: output.appendingPathComponent("replay.json"))
    }

    // The native reference.
    var native: [String: Any] = [:]
    var returns = ["name": 1, "search": 1]
    var escapes = ["name": 1, "search": 1]
    let stateFile = output.appendingPathComponent("native-state.txt")
    func state() -> (field: String, marked: Bool, text: String) {
        let parts = ((try? String(contentsOf: stateFile, encoding: .utf8)) ?? "").components(separatedBy: "|")
        return parts.count == 3 ? (parts[0], parts[1] == "true", parts[2]) : ("", false, "")
    }
    for moment in ["with the field open, from the tool", "with the field open, shortcut", "before the start"] {
        let before = moment == "before the start"
        useEnglish()
        if before { try useJapanese() }
        let session = try Session(URL(fileURLWithPath: CommandLine.arguments[0]), ["--native", stateFile.path], environment,
                                  size: CGSize(width: 600, height: 340))
        defer { session.end() }
        pause(1)
        var entry: [String: Any] = [:]
        do {
            if !before { try useJapanese(shortcut: moment.hasSuffix("shortcut")) }
        } catch {
            native[moment] = ["error": String(describing: error)]
            continue
        }
        for field in ["name", "search"] {
            var steps: [String] = []
            func step(_ key: String) { pause(0.6); steps.append("\(key): \(state())") }
            step("start")
            typeKana(); step("kana")
            let composed = state().marked
            var count = 0
            while state().marked && count < 4 { press(53); count += 1; step("Escape") }
            if composed { escapes[field] = count }
            typeKana(); step("kana")
            press(49); step("Space")
            press(49); step("Space")
            if before { try? capture(output.appendingPathComponent("native-\(field).png"), frame: session.frame) }
            count = 0
            while state().marked && count < 4 { press(36); count += 1; step("Return") }
            if composed { returns[field] = count }
            entry[field] = ["steps": steps, "composed": composed] as [String: Any]
            press(48)
            pause(0.5)
        }
        native[moment] = entry
    }
    native["returns_to_confirm"] = returns
    native["escapes_to_cancel"] = escapes
    report["native"] = native
    try save()

    // ArcForge.
    var launches = 0
    var starts: [String] = []
    func openArcForge() throws -> Session {
        launches += 1
        let home = output.appendingPathComponent("settings-\(launches)", isDirectory: true)
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        let settings: [String: Any] = ["appearance": "light", "favorites_visible": false, "inspector_visible": true,
                                       "window": ["width": size.width, "height": size.height]]
        try JSONSerialization.data(withJSONObject: settings).write(to: home.appendingPathComponent("settings.json"))
        let session = try Session(executable, [fixture.path], environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { _, new in new }, size: size)
        try session.wait("The archive did not open", 20) { session.names().contains("notes.txt") }
        starts.append(session.focusAndField())
        return session
    }

    // When is the input method used in the name field? Each case composes in
    // three editors in a row, closed with Escape, and once in Search.
    var moments: [String: Any] = [:]
    // The cases that a user can produce must work. The switch from this tool
    // is only recorded, because the native name field misses it too.
    var missed: [String] = []
    for moment in ["before the start", "with the list focused, shortcut", "with the list focused, shortcut, again",
                   "with the field open, shortcut", "with the field open, shortcut, again", "with the list focused, shortcut, third time",
                   "with the list focused, from the tool", "with the list focused, from the tool, again", "with the field open, from the tool"] {
        var entry: [String: Any] = [:]
        var pictures = 0
        do {
            useEnglish()
            if moment == "before the start" { try useJapanese() }
            let session = try openArcForge()
            defer { session.end() }
            let shortcut = moment.contains("shortcut")
            func shoot(_ what: String) {
                pictures += 1
                try? capture(output.appendingPathComponent("moment-\(launches)-\(what).png"), frame: session.frame)
            }
            defer {
                if entry["editors"] == nil || session.field() != nil { shoot("at-the-end") }
                entry["at_the_end"] = ["field": session.text(), "focus": attribute(session.ax, "AXFocusedUIElement").map { label($0 as! AXUIElement) } ?? "none",
                                       "selected": session.names().filter { session.rowSelected($0) }] as [String: Any]
            }
            defer { entry["retries"] = session.retries }
            if moment.hasPrefix("with the list focused") {
                click(try point(session.rows()["other.txt"]!))
                try useJapanese(shortcut: shortcut)
            }
            var editors: [[String: Any]] = []
            for number in 1...3 {
                try session.openNameEditor("notes.txt")
                if number == 1 && moment.hasPrefix("with the field open") { try useJapanese(shortcut: shortcut) }
                typeKana()
                pause(0.6)
                editors.append(["kana": session.text(), "source": active(), "candidate_windows": panels().count])
                if number == 1 { shoot("name-field") }
                for _ in 0..<5 where session.field() != nil { press(53); pause(0.4) }
            }
            entry["editors"] = editors
            try session.openSearch()
            typeKana()
            pause(0.6)
            entry["search"] = session.text()
        } catch {
            entry["error"] = String(describing: error)
        }
        let texts = (entry["editors"] as? [[String: Any]] ?? []).map { $0["kana"] as? String ?? "" } + [entry["search"] as? String ?? "nothing"]
        let composed = texts.count == 4 && texts.allSatisfy { $0.hasPrefix("かな") || $0.hasPrefix("仮名") || $0.hasPrefix("カナ") }
        entry["composed_everywhere"] = composed
        if !composed && !moment.contains("from the tool") { missed.append("\(moment): \(texts)") }
        moments[moment] = entry
        report["moments"] = moments
        try save()
        print("\(moment): \(entry)")
    }

    // The scenes, with the source selected before the start.
    useEnglish()
    try useJapanese()
    let session = try openArcForge()
    defer { session.end() }
    let all = session.names()
    var scenes: [[String: Any]] = []
    var facts: [String: Any] = [:]
    func shoot(_ name: String) { try? capture(output.appendingPathComponent(name + ".png"), frame: session.frame) }
    /// One scene. A failure is recorded and the next scene starts without a
    /// focused field.
    func scene(_ name: String, _ body: () throws -> Void) {
        facts = [:]
        var entry: [String: Any] = ["scene": name]
        do {
            try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == session.process.processIdentifier,
                        "ArcForge is not the active application")
            try require(active() == selectedID, "The input source is \(active())")
            try body()
            entry["ok"] = true
        } catch {
            entry["ok"] = false
            entry["error"] = String(describing: error)
            entry["panels"] = panels()
            shoot("failed-\(scenes.count + 1)")
        }
        entry["facts"] = facts
        scenes.append(entry)
        print("\(name): \(entry["ok"]!) \(entry["error"] ?? "")")
        for _ in 0..<5 where session.field() != nil { press(53); pause(0.4) }
    }
    /// Live conversion can show a candidate at once. Every text is one of
    /// these three, and each of them is in the name of one entry.
    let spellings = ["かな", "仮名", "カナ"]
    func compose(_ ending: String) throws {
        typeKana()
        try session.wait("The reading did not appear") { spellings.contains { session.text() == $0 + ending } }
        facts["reading"] = session.text()
    }
    /// Space goes to the next candidate, and the second one opens the list
    /// of candidates.
    func chooseCandidate(_ ending: String, capture name: String) throws -> String {
        let reading = session.text()
        var shown: [String] = []
        for number in 1...8 {
            press(49)
            pause(0.7)
            shown.append(session.text())
            if number > 1 && session.text() != reading && spellings.contains(where: { session.text() == $0 + ending }) { break }
        }
        facts["after_space"] = shown
        facts["candidate_windows"] = panels()
        shoot(name)
        let candidate = session.text()
        try require(candidate != reading && spellings.contains { candidate == $0 + ending }, "Space did not choose another candidate: \(reading), \(shown)")
        return candidate
    }
    /// As many Returns as the native field needs to confirm the candidate.
    func confirm(_ field: String, _ candidate: String) throws {
        for number in 1...max(returns[field]!, 1) {
            press(36)
            pause(0.8)
            try require(session.text() == candidate, "Return \(number) of \(returns[field]!) left \(session.text()) in place of \(candidate), rows \(session.names())")
        }
    }

    scene("Rename: a click elsewhere cancels the reading") {
        try session.openNameEditor("notes.txt")
        try compose(".txt")
        facts["candidate_windows"] = panels()
        shoot("01-rename-reading")
        click(try point(session.rows()["other.txt"]!))
        try session.wait("The reading did not leave the workspace") { session.field() == nil && session.names() == all }
        pause(1)
        try require(session.names() == all, "The click staged a name: \(session.names())")
        shoot("02-rename-click-away")
    }
    scene("Rename: Escape cancels the reading and then closes the field") {
        try session.openNameEditor("notes.txt")
        try compose(".txt")
        var after: [String] = []
        for _ in 0..<max(escapes["name"]!, 1) { press(53); pause(0.6); after.append(session.text()) }
        facts["after_escape"] = after
        try require(session.text() == "notes.txt", "Escape did not restore the name in the open field: \(after)")
        shoot("03-rename-escape")
        press(53)
        try session.wait("The next Escape did not close the field") { session.field() == nil && session.names() == all }
    }
    scene("Rename: Return confirms the candidate, and Escape discards it") {
        try session.openNameEditor("notes.txt")
        try compose(".txt")
        let candidate = try chooseCandidate(".txt", capture: "04-rename-candidates")
        try confirm("name", candidate)
        shoot("05-rename-confirmed")
        press(53)
        try session.wait("Escape did not close the field") { session.field() == nil }
        pause(1)
        try require(session.names() == all, "Escape staged a name: \(session.names())")
    }
    scene("Rename: Return confirms the candidate, and the next Return stages the name") {
        try session.openNameEditor("notes.txt")
        try compose(".txt")
        let candidate = try chooseCandidate(".txt", capture: "06-rename-candidates-again")
        try confirm("name", candidate)
        press(36)
        try session.wait("The next Return did not stage \(candidate)") {
            session.field() == nil && session.names().contains(candidate) && !session.names().contains("notes.txt")
        }
        facts["staged"] = candidate
        shoot("07-rename-staged")
        press(6, flags: .maskCommand)
        try session.wait("Command-Z did not undo the rename") { session.names() == all }
    }
    scene("Search: Return confirms the candidate, and Escape leaves") {
        try session.openSearch()
        try compose("")
        pause(1)
        facts["rows_during_the_reading"] = session.names()
        shoot("08-search-reading")
        let candidate = try chooseCandidate("", capture: "09-search-candidates")
        facts["rows_during_the_candidate"] = session.names()
        try confirm("search", candidate)
        let wanted = all.filter { $0.contains(candidate) }
        try session.wait("The list does not have the rows with \(candidate), \(wanted)") { session.names() == wanted }
        shoot("10-search-confirmed")
        press(53)
        try session.wait("Escape did not clear the search") { session.names() == all }
        facts["focus_after_escape"] = session.field()?.name ?? "not a text field"
    }
    scene("Search: Escape cancels the reading and stays in the field") {
        try session.openSearch()
        try compose("")
        var after: [String] = []
        for _ in 0..<max(escapes["search"]!, 1) { press(53); pause(0.6); after.append(session.text()) }
        facts["after_escape"] = after
        try require(session.text().isEmpty && session.field()?.name == "search", "Escape did not cancel the reading in the search field: \(after)")
        pause(0.8)
        shoot("11-search-escape")
        try require(session.names() == all, "The canceled reading filters the list: \(session.names())")
    }
    let unchanged = try Data(contentsOf: fixture) == reference
    report["missed_by_the_input_method"] = missed
    let passed = unchanged && missed.isEmpty && session.process.isRunning && scenes.allSatisfy { $0["ok"] as? Bool == true }
    report["status"] = passed ? "passed" : "failed"
    report["rows"] = all
    report["retries"] = session.retries
    report["focus_after_each_start"] = starts
    report["scenes"] = scenes
    report["archive_unchanged"] = unchanged
    report["still_running"] = session.process.isRunning
    try save()
    try require(passed, "A scene failed or the archive changed")
}

func replayDeadKeys(_ executable: URL, fixture: URL, output: URL, environment: [String: String]) throws {
    try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "The display must be isolated")
    try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
                "Native desktop permissions unavailable")
    guard let original = currentSource(),
          let layout = keyboardInputSources(includeDisabled: false)?.first(where: {
              ["com.apple.keylayout.ABC", "com.apple.keylayout.US"].contains(sourceID($0) ?? "")
          }),
          let layoutID = sourceID(layout) else {
        throw ProbeError(description: "No restorable ABC or US keyboard layout")
    }
    defer { _ = TISSelectInputSource(original) }
    try require(TISSelectInputSource(layout) == noErr, "Could not select the ABC or US layout")
    pause(1)
    try require(currentSource().flatMap(sourceID) == layoutID, "The selected layout is not active")

    let originalBytes = try Data(contentsOf: fixture)
    NSApplication.shared.setActivationPolicy(.accessory)
    let size = CGSize(width: 900, height: 660)
    let home = output.appendingPathComponent("settings", isDirectory: true)
    try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
    let settings: [String: Any] = ["appearance": "light", "favorites_visible": false, "inspector_visible": true,
                                   "window": ["width": size.width, "height": size.height]]
    try JSONSerialization.data(withJSONObject: settings).write(to: home.appendingPathComponent("settings.json"))
    let session = try Session(executable, [fixture.path],
                              environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { _, new in new }, size: size)
    defer { session.end() }

    let initialRows = ["café reference.txt", "readme.txt"]
    var report: [String: Any] = [
        "status": "failed", "platform": ProcessInfo.processInfo.operatingSystemVersionString,
        "input_source": layoutID, "driver_commit": environment["GITHUB_SHA"] ?? "",
        "product_commit": environment["REPLAY_SOURCE"] ?? "", "product_run": environment["REPLAY_PRODUCT_RUN"] ?? "",
        "capture_scale": NSScreen.main?.backingScaleFactor ?? 0,
    ]
    func save() throws {
        try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
            .write(to: output.appendingPathComponent("replay.json"))
    }
    func shoot(_ name: String) throws {
        try capture(output.appendingPathComponent(name + ".png"), frame: session.frame)
    }
    func typePrefix() {
        press(8) // C
        press(0) // A
        press(3) // F
    }
    do {
        report["stage"] = "open fixture"
        try session.wait("The expected archive rows did not appear", 20) { session.names() == initialRows }
        try require(currentSource().flatMap(sourceID) == layoutID, "Launching ArcForge changed the input source")

        report["stage"] = "show the dead key in Search"
        try session.openSearch()
        typePrefix()
        try session.wait("Search did not receive caf") { session.field()?.name == "search" && session.text() == "caf" }
        try shoot("01-search-before-accent")
        press(14, flags: .maskAlternate)
        try require(session.field()?.name == "search", "The dead key moved focus out of Search")
        report["search_value_during_accent"] = session.text()
        try shoot("02-search-accent")
        press(14)
        try session.wait("Search did not compose café or filter the expected row") {
            session.field()?.name == "search" && session.text() == "café" && session.names() == ["café reference.txt"]
        }
        report["search_composed"] = session.text()
        try shoot("03-search-composed")
        for _ in 0..<3 where session.field()?.name == "search" { press(53) }
        try session.wait("Escape did not leave Search and restore both rows") {
            session.field()?.name != "search" && session.names() == initialRows
        }

        report["stage"] = "compose in inline Rename"
        try session.openNameEditor("readme.txt")
        typePrefix()
        try session.wait("Rename did not replace just the basename") { session.text() == "caf.txt" }
        press(14, flags: .maskAlternate)
        try require(session.field() != nil && session.names().contains("readme.txt"),
                    "The dead key closed Rename or staged a change")
        report["rename_value_during_accent"] = session.text()
        try shoot("04-rename-accent")
        press(14)
        try session.wait("Rename did not compose café.txt") { session.text() == "café.txt" }
        report["rename_composed"] = session.text()
        press(36)
        try session.wait("Return did not stage café.txt") {
            session.field() == nil && session.names() == ["café reference.txt", "café.txt"]
        }
        try shoot("05-rename-staged")

        report["stage"] = "compare native NSSearchField composition appearance"
        let nativeState = output.appendingPathComponent("native-dead-key-state.txt")
        let native = try Session(URL(fileURLWithPath: CommandLine.arguments[0]), ["--native", nativeState.path], environment,
                                 size: CGSize(width: 600, height: 340))
        defer { native.end() }
        func recordedState() -> [String] {
            ((try? String(contentsOf: nativeState, encoding: .utf8)) ?? "").components(separatedBy: "|")
        }
        press(48)
        try native.wait("Tab did not enter the native search field") { recordedState() == ["search", "false", ""] }
        typePrefix()
        try native.wait("The native search field did not receive caf") { recordedState() == ["search", "false", "caf"] }
        press(14, flags: .maskAlternate)
        try native.wait("Option-E did not start native composition") {
            let state = recordedState()
            return state.first == "search" && state.dropFirst().first == "true"
        }
        try capture(output.appendingPathComponent("06-native-search-accent.png"), frame: native.frame)
        report["native_search_value_during_accent"] = recordedState().last ?? ""
        press(14)
        try native.wait("The native search field did not compose café") { recordedState() == ["search", "false", "café"] }
        report["native_search_composed"] = "café"

        report["stage"] = "verify the unchanged source"
        try require(try Data(contentsOf: fixture) == originalBytes, "The fixture archive changed on disk")
        report["archive_unchanged"] = true
        report["status"] = "passed"
        report.removeValue(forKey: "stage")
    } catch {
        report["error"] = String(describing: error)
        try? shoot("failure")
        try save()
        throw error
    }
    try save()
}

func voiceOverKey(_ key: CGKeyCode, shift: Bool = false, command: Bool = false, function: Bool = false) {
    let source = CGEventSource(stateID: .hidSystemState)
    var modifiers: [(CGKeyCode, CGEventFlags)] = [(59, .maskControl), (58, .maskAlternate)]
    if shift { modifiers.append((56, .maskShift)) }
    if command { modifiers.append((55, .maskCommand)) }
    var flags: CGEventFlags = []
    func post(_ key: CGKeyCode, down: Bool, modifier: Bool) {
        let event = CGEvent(keyboardEventSource: source, virtualKey: key, keyDown: down)
        if modifier { event?.type = .flagsChanged }
        event?.flags = function && !modifier ? flags.union(.maskSecondaryFn) : flags
        event?.post(tap: .cghidEventTap)
        pause(0.06)
    }
    for (code, flag) in modifiers {
        flags.insert(flag)
        post(code, down: true, modifier: true)
    }
    post(key, down: true, modifier: false)
    post(key, down: false, modifier: false)
    for (code, flag) in modifiers.reversed() {
        flags.remove(flag)
        post(code, down: false, modifier: true)
    }
}

func replayVoiceOverCaptions(_ executable: URL, fixture: URL, output: URL, environment: [String: String]) throws {
    try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "The display must be isolated")
    try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
                "Native desktop permissions unavailable")
    func voiceOverProcess() -> NSRunningApplication? {
        NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.VoiceOver").first
    }
    try require(voiceOverProcess() == nil, "VoiceOver unexpectedly started before the replay")

    NSApplication.shared.setActivationPolicy(.accessory)
    let originalBytes = try Data(contentsOf: fixture)
    let size = CGSize(width: 900, height: 660)
    let home = output.appendingPathComponent("settings", isDirectory: true)
    try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
    let settings: [String: Any] = ["appearance": "light", "favorites_visible": false, "inspector_visible": true,
                                   "window": ["width": size.width, "height": size.height]]
    try JSONSerialization.data(withJSONObject: settings).write(to: home.appendingPathComponent("settings.json"))
    let session = try Session(executable, [fixture.path],
                              environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { _, new in new }, size: size)
    defer { session.end() }
    let display = CGDisplayBounds(CGMainDisplayID())
    var report: [String: Any] = [
        "status": "incomplete", "platform": ProcessInfo.processInfo.operatingSystemVersionString,
        "driver_commit": environment["GITHUB_SHA"] ?? "", "product_commit": environment["REPLAY_SOURCE"] ?? "",
        "capture_scale": NSScreen.main?.backingScaleFactor ?? 0, "visual_caption_review": "pending",
        "braille": "not tested",
    ]
    func shoot(_ name: String) throws {
        try capture(output.appendingPathComponent(name + ".png"), frame: display)
    }
    func save() throws {
        try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
            .write(to: output.appendingPathComponent("captions.json"))
    }
    func find(_ name: String, _ role: String) -> AXUIElement? {
        guard let window = attribute(session.ax, "AXMainWindow"), CFGetTypeID(window) == AXUIElementGetTypeID() else { return nil }
        return descendants(window as! AXUIElement).first {
            attribute($0, "AXRole") as? String == role && label($0) == name
        }
    }
    func select(_ name: String) throws {
        guard let row = session.rows()[name] else { throw ProbeError(description: "Missing row \(name)") }
        try click(point(row))
        try session.wait("Could not select \(name)") { session.rowSelected(name) }
    }
    func moveVoiceOverCursor(_ name: String, _ role: String) throws {
        try session.wait("Could not find \(name)") { find(name, role) != nil }
        guard let node = find(name, role) else { throw ProbeError(description: "\(name) disappeared") }
        let location = try point(node)
        try require(session.frame.contains(location), "\(name) is outside the visible workspace")
        CGWarpMouseCursorPosition(location)
        CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: location, mouseButton: .left)?
            .post(tap: .cghidEventTap)
        pause(0.4)
        voiceOverKey(96, shift: true, function: true) // VO-Shift-F5 moves its cursor to the pointer.
        pause(0.7)
    }
    func checksumValue() -> String {
        find("Checksum algorithm", "AXPopUpButton").flatMap { attribute($0, "AXValue") as? String } ?? ""
    }
    var startedVoiceOver = false
    defer {
        if startedVoiceOver && voiceOverProcess() != nil {
            press(96, flags: [.maskCommand, .maskSecondaryFn])
        }
    }
    do {
        report["stage"] = "start VoiceOver and show the caption panel"
        try session.wait("The expected archive rows did not appear", 20) { session.names() == ["large.txt", "readme.txt"] }
        try select("readme.txt")
        guard let information = find("Information", "AXRadioButton") else {
            throw ProbeError(description: "The workspace does not expose the Information tab")
        }
        try click(point(information))
        try session.wait("Information did not show the CRC32 control") { checksumValue() == "CRC32" }
        let starter = Process()
        starter.executableURL = URL(fileURLWithPath: "/System/Library/CoreServices/VoiceOver.app/Contents/MacOS/VoiceOverStarter")
        try starter.run()
        startedVoiceOver = true
        try session.wait("VoiceOver did not start", 20) { voiceOverProcess() != nil }
        pause(3)
        _ = NSRunningApplication(processIdentifier: session.process.processIdentifier)?.activate()
        try session.wait("ArcForge did not regain the foreground") {
            NSWorkspace.shared.frontmostApplication?.processIdentifier == session.process.processIdentifier
        }
        try shoot("01-voiceover-before-caption-toggle")
        voiceOverKey(109, command: true, function: true) // VO-Command-F10 toggles captions.
        pause(1)
        try shoot("02-voiceover-after-caption-toggle")

        report["stage"] = "capture both checksum values and the native popup"
        try moveVoiceOverCursor("Checksum algorithm", "AXPopUpButton")
        try shoot("03-crc32-button")
        for attempt in 1...2 where checksumValue() != "SHA-256" {
            voiceOverKey(49)
            pause(0.7)
            try shoot("04-menu-\(attempt)")
            for index in 0..<attempt {
                press(125) // Down moves through CRC32 and SHA-256.
                try shoot("05-menu-\(attempt)-down-\(index + 1)")
            }
            press(36)
            pause(0.5)
        }
        try session.wait("Return did not choose SHA-256") { checksumValue() == "SHA-256" }
        try shoot("06-sha256-button")
        report["checksum_selected"] = checksumValue()

        report["stage"] = "capture the actual preview announcement three times"
        guard let overview = find("Overview", "AXRadioButton") else {
            throw ProbeError(description: "The workspace does not expose the Overview tab")
        }
        try click(point(overview))
        for attempt in 1...3 {
            try select("readme.txt")
            try select("large.txt")
            try moveVoiceOverCursor("Load Full Preview", "AXButton")
            pause(4)
            try shoot("preview-\(attempt)-before")
            let started = Date()
            voiceOverKey(49)
            var sample = 1
            while Date().timeIntervalSince(started) < 5 {
                let elapsed = Int(1000 * Date().timeIntervalSince(started))
                try shoot(String(format: "preview-%d-frame-%02d-%04d-ms", attempt, sample, elapsed))
                sample += 1
                pause(0.3)
            }
            try session.wait("Load Full Preview was not activated") {
                find("Load Full Preview", "AXButton") == nil && session.rowSelected("large.txt")
            }
            report["preview_\(attempt)_frames"] = sample - 1
        }

        report["stage"] = "capture the offered rotor lists"
        voiceOverKey(32) // VO-U.
        pause(0.75)
        for index in 0..<10 {
            try shoot(String(format: "rotor-%02d", index))
            press(124)
        }
        press(53)
        try require(try Data(contentsOf: fixture) == originalBytes, "The fixture archive changed on disk")
        report["archive_unchanged"] = true
        report["status"] = "captured"
        report.removeValue(forKey: "stage")
    } catch {
        report["error"] = String(describing: error)
        try? shoot("failure")
        try save()
        throw error
    }
    try save()
}

func replayPasswordIME(_ executable: URL, fixture: URL, output: URL, environment: [String: String]) throws {
    try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "The display must be isolated")
    try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
                "Native desktop permissions unavailable")
    guard let original = currentSource(),
          let parent = keyboardInputSources(includeDisabled: true)?.first(where: { sourceID($0) == romajiParentID }) else {
        throw ProbeError(description: "The Japanese Romaji keyboard source is unavailable")
    }
    let parentWasEnabled = keyboardInputSources(includeDisabled: false)?.contains { sourceID($0) == romajiParentID } ?? false
    if !parentWasEnabled {
        try require(TISEnableInputSource(parent) == noErr, "Could not enable the Romaji input method")
    }
    defer { if !parentWasEnabled { _ = TISDisableInputSource(parent) } }
    guard let japanese = romajiInputSources(includeDisabled: true)?.first, let japaneseID = sourceID(japanese) else {
        throw ProbeError(description: "The Japanese Romaji input mode is unavailable")
    }
    let modeWasEnabled = !(romajiInputSources(includeDisabled: false) ?? []).isEmpty
    if !modeWasEnabled {
        try require(TISEnableInputSource(japanese) == noErr, "Could not enable the Japanese input mode")
    }
    defer {
        _ = TISSelectInputSource(original)
        if !modeWasEnabled { _ = TISDisableInputSource(japanese) }
        NSPasteboard.general.clearContents()
    }

    let input = try Data(contentsOf: fixture)
    let marker = String(decoding: input, as: UTF8.self).trimmingCharacters(in: .newlines)
    let archive = fixture.deletingLastPathComponent().appendingPathComponent("Locked.rar")
    let secret = "日本" // Published, disposable test data.
    let size = CGSize(width: 900, height: 660)
    let display = CGDisplayBounds(CGMainDisplayID())
    NSApplication.shared.setActivationPolicy(.accessory)
    var report: [String: Any] = [
        "status": "incomplete", "platform": ProcessInfo.processInfo.operatingSystemVersionString,
        "driver_commit": environment["GITHUB_SHA"] ?? "", "product_commit": environment["REPLAY_SOURCE"] ?? "",
        "input_source": japaneseID, "capture_scale": NSScreen.main?.backingScaleFactor ?? 0,
    ]
    func save() throws {
        try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
            .write(to: output.appendingPathComponent("password-ime.json"))
    }
    func shoot(_ name: String) throws {
        try capture(output.appendingPathComponent(name + ".png"), frame: display)
    }
    func start(_ args: [String], homeName: String) throws -> Session {
        let home = output.appendingPathComponent(homeName, isDirectory: true)
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        let settings: [String: Any] = [
            "appearance": "light", "favorites_visible": false, "inspector_visible": true,
            "window": ["width": size.width, "height": size.height],
        ]
        try JSONSerialization.data(withJSONObject: settings).write(to: home.appendingPathComponent("settings.json"))
        return try Session(executable, args, environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { _, new in new },
                           size: size, captureOnLaunchFailure: output.appendingPathComponent("launch-\(homeName).png"))
    }
    func windowNodes(_ session: Session) -> [AXUIElement] {
        let roots = attribute(session.ax, "AXWindows") as? [AXUIElement] ?? []
        return roots.flatMap(descendants)
    }
    func containsText(_ session: Session, _ expected: String) -> Bool {
        windowNodes(session).contains {
            (attribute($0, "AXValue") as? String)?.contains(expected) == true || label($0).contains(expected)
        }
    }
    func focusedValue(_ session: Session) -> String {
        guard let value = attribute(session.ax, "AXFocusedUIElement"), CFGetTypeID(value) == AXUIElementGetTypeID() else { return "" }
        return attribute(value as! AXUIElement, "AXValue") as? String ?? ""
    }
    func visibleNode(_ session: Session, names: Set<String>, role: String) -> AXUIElement? {
        windowNodes(session).first {
            attribute($0, "AXRole") as? String == role && names.contains(label($0).trimmingCharacters(in: CharacterSet(charactersIn: "…:")))
                && ((try? point($0)).map(display.contains) ?? false)
        }
    }
    func button(_ session: Session, _ names: Set<String>) -> AXUIElement? {
        visibleNode(session, names: names, role: "AXButton")
    }
    func choose(_ session: Session, _ names: Set<String>) throws {
        try session.wait("The expected action \(names.sorted()) is unavailable") {
            button(session, names).flatMap { attribute($0, "AXEnabled") as? Bool } == true
        }
        guard let action = button(session, names) else { throw ProbeError(description: "The action closed") }
        try click(point(action))
    }
    func passwordField(_ session: Session, named name: String = "Password") -> AXUIElement? {
        visibleNode(session, names: [name], role: "AXTextField")
    }
    func secure(_ session: Session, _ name: String = "Password") -> Bool {
        passwordField(session, named: name).flatMap { attribute($0, "AXSubrole") as? String } == "AXSecureTextField"
    }
    func focusPassword(_ session: Session, _ name: String = "Password") throws {
        guard let field = passwordField(session, named: name) else { throw ProbeError(description: "The password field disappeared") }
        try click(point(field))
    }
    func setShown(_ session: Session, _ shown: Bool) throws {
        guard let control = visibleNode(session, names: ["Show Password"], role: "AXCheckBox") else {
            throw ProbeError(description: "Show Password is missing from the sheet")
        }
        // The Japanese candidate window can cover the label. The check
        // box indicator at the leading edge remains exposed.
        try click(point(control, leadingOffset: 8))
        try session.wait("Show Password did not switch both fields") {
            passwordField(session) != nil && passwordField(session, named: "Verify") != nil
                && secure(session) != shown && secure(session, "Verify") != shown
        }
    }
    func paste(_ value: String) throws {
        NSPasteboard.general.clearContents()
        try require(NSPasteboard.general.setString(value, forType: .string), "Could not prepare the test clipboard")
        press(9, flags: .maskCommand)
    }
    func goTo(_ path: URL, in session: Session) throws {
        press(5, flags: [.maskCommand, .maskShift])
        pause(0.5)
        try paste(path.path)
        try session.wait("The native location field did not receive the fixture path") {
            focusedValue(session).contains(path.lastPathComponent)
        }
        press(36)
        pause(0.7)
    }
    func selectJapaneseFromInputMenu(_ session: Session) throws {
        let processes = NSWorkspace.shared.runningApplications.filter {
            $0.bundleIdentifier == "com.apple.systemuiserver"
                || $0.bundleIdentifier == "com.apple.controlcenter"
                || $0.executableURL?.lastPathComponent == "TextInputMenuAgent"
        }
        let roots = processes.flatMap { process -> [AXUIElement] in
            let root = AXUIElementCreateApplication(process.processIdentifier)
            AXUIElementSetMessagingTimeout(root, 1)
            return [root] + ["AXExtrasMenuBar", "AXMenuBar"].compactMap { key in
                guard let bar = attribute(root, key), CFGetTypeID(bar) == AXUIElementGetTypeID() else { return nil }
                return (bar as! AXUIElement)
            }
        }
        func titles(_ node: AXUIElement) -> [String] {
            ["AXTitle", "AXDescription", "AXHelp", "AXIdentifier"].compactMap { attribute(node, $0) as? String }
        }
        let extras = roots.flatMap(descendants).filter { attribute($0, "AXRole") as? String == "AXMenuBarItem" }
        report["system_menu_items"] = extras.map(titles)
        guard let input = extras.first(where: { node in
            guard (try? point(node)) != nil else { return false }
            return titles(node).contains { title in
                let value = title.lowercased()
                return value.contains("input menu") || value.contains("text input") || value.contains("textinput")
                    || value.contains("keyboard input") || value == "u.s." || value == "us"
            }
        }) else { throw ProbeError(description: "The macOS Input menu did not appear in accessibility") }
        try click(point(input))
        try shoot("02-macos-input-menu")
        func japaneseMenuItem() -> AXUIElement? {
            let choices = descendants(input).filter { attribute($0, "AXRole") as? String == "AXMenuItem" }
            report["input_menu_choices"] = choices.map(titles).filter { !$0.isEmpty }
            return choices.first { item in
                titles(item).contains { title in
                    let value = title.lowercased()
                    return value == "japanese" || value == "hiragana"
                        || (value.hasPrefix("japanese") && value.contains("romaji"))
                }
            }
        }
        try session.wait("The Input menu did not expose Japanese Romaji") { japaneseMenuItem() != nil }
        guard let item = japaneseMenuItem() else { throw ProbeError(description: "The Japanese menu item disappeared") }
        try require(attribute(item, "AXEnabled") as? Bool == true,
                    "macOS disabled the Japanese source while the revealed password is focused")
        if let location = try? point(item) {
            click(location)
        } else {
            try require(AXUIElementPerformAction(item, "AXPress" as CFString) == .success,
                        "The Japanese item could not be activated in the native Input menu")
        }
        pause(0.7)
        try require(currentSource().flatMap(sourceID) == japaneseID,
                    "The Input menu did not select Japanese Romaji for the revealed field")
        try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == session.process.processIdentifier,
                    "ArcForge did not regain keyboard focus after closing the Input menu")
        report["visible_input_source_method"] = "macOS Input menu"
    }
    func compose(_ session: Session, after prefix: String) throws {
        for key: CGKeyCode in [45, 34, 4, 31, 45] { press(key) } // n i h o n
        press(49)
        pause(0.3)
        for _ in 0..<6 where session.text() != prefix + secret { press(49); pause(0.3) }
        try session.wait("The native password editor did not show the Japanese candidate") {
            session.text() == prefix + secret
        }
    }

    do {
        report["stage"] = "choose the input file through New Archive"
        let creation = try start([], homeName: "settings-create")
        defer {
            if creation.process.isRunning {
                if report["stage"] != nil { try? shoot("failure") }
                creation.end()
            }
        }
        press(45, flags: .maskCommand) // Command-N.
        try choose(creation, ["Add Files"])
        try creation.wait("The native source picker did not open") { button(creation, ["Open", "Choose", "Add"]) != nil }
        try goTo(fixture, in: creation)
        try choose(creation, ["Open", "Choose", "Add"])
        try choose(creation, ["Review Contents"])

        report["stage"] = "review a new RAR and open its native password sheet"
        try choose(creation, ["Choose Destination"])
        try creation.wait("The native Save panel did not open") { button(creation, ["Save"]) != nil }
        try goTo(archive.deletingLastPathComponent(), in: creation)
        try creation.wait("The native Save As name field did not take focus") {
            focusedValue(creation).hasSuffix(".zip")
        }
        press(0, flags: .maskCommand)
        try paste(archive.lastPathComponent)
        try creation.wait("Save As did not receive Locked.rar") { focusedValue(creation) == archive.lastPathComponent }
        press(36) // The Save panel's default action while its name field has focus.
        for _ in 0..<6 where button(creation, ["Options"]) == nil {
            pause(0.75)
            if button(creation, ["Options"]) == nil { press(36) }
        }
        try choose(creation, ["Options"])
        try choose(creation, ["Password"])
        try choose(creation, ["Encrypt Files"])
        try creation.wait("The two secure password fields did not open") {
            secure(creation) && secure(creation, "Verify")
        }
        try require(!FileManager.default.fileExists(atPath: archive.path), "The archive was written before password confirmation")
        try require(button(creation, ["OK"]).flatMap { attribute($0, "AXEnabled") as? Bool } == false,
                    "OK is available with two empty password fields")

        report["stage"] = "check hidden typing and visible composition"
        try focusPassword(creation)
        // A secure AppKit editor can decline the IME switch. The revealed
        // value, after the same hardware keys as the issue, must still be abc.
        report["secure_input_source_switch_status"] = TISSelectInputSource(japanese)
        pause(0.7)
        report["secure_input_source"] = currentSource().flatMap(sourceID) ?? ""
        for key: CGKeyCode in [0, 11, 8] { press(key) } // a b c
        try shoot("01-hidden-ascii")
        try setShown(creation, true)
        try focusPassword(creation)
        try require(creation.text() == "abc", "The secure editor did not keep the three ASCII keystrokes")
        report["hidden_ascii_verified"] = true
        press(0, flags: .maskCommand)
        press(51)
        try require(TISSelectInputSource(original) == noErr, "Could not reset the layout before opening the Input menu")
        pause(0.4)
        try focusPassword(creation)
        try selectJapaneseFromInputMenu(creation)
        report["visible_input_source_before_keys"] = currentSource().flatMap(sourceID) ?? ""
        try shoot("02-source-in-visible-password")
        try compose(creation, after: "")
        report["candidate_windows_before_return"] = panels()
        try shoot("02-japanese-candidate")
        var afterReturn: [[[String: Any]]] = []
        for count in 1...2 {
            press(36)
            try require(passwordField(creation) != nil && creation.text() == secret,
                        "Return closed the editor or lost the confirmed word")
            try shoot("03-confirm-return-\(count)")
            afterReturn.append(panels())
        }
        report["candidate_windows_after_return"] = afterReturn
        report["confirmation_count_requires_visual_review"] = true

        report["stage"] = "cancel composition and toggle secure presentation"
        for key: CGKeyCode in [45, 34, 4, 31, 45] { press(key) }
        try creation.wait("The second reading did not appear in the visible editor") { creation.text() != secret }
        try shoot("04-before-escape")
        for _ in 0..<3 where creation.text() != secret { press(53) }
        try require(passwordField(creation) != nil && creation.text() == secret,
                    "Escape dismissed the password prompt or changed the earlier word")
        try shoot("04-after-escape")
        try compose(creation, after: secret)
        report["candidate_windows_before_hide"] = panels()
        try shoot("05-candidate-before-hide")
        try setShown(creation, false)
        try shoot("05-hidden-during-composition")
        try setShown(creation, true)
        try focusPassword(creation)
        try require([secret, secret + secret].contains(creation.text()),
                    "Toggling Show Password changed text outside the pending word")
        report["escape_preserved_confirmed_text"] = true
        report["toggle_before_and_after_frames_require_visual_review"] = true
        try shoot("06-show-again")

        report["stage"] = "accept matching passwords and write the archive"
        try require(TISSelectInputSource(original) == noErr, "Could not restore the original input source")
        try focusPassword(creation)
        press(0, flags: .maskCommand)
        try paste(secret)
        try require(button(creation, ["OK"]).flatMap { attribute($0, "AXEnabled") as? Bool } == false,
                    "OK is available while confirmation is empty")
        try focusPassword(creation, "Verify")
        try paste(secret)
        try creation.wait("Matching values did not enable OK") {
            button(creation, ["OK"]).flatMap { attribute($0, "AXEnabled") as? Bool } == true
                && containsText(creation, "The passwords match.")
        }
        try shoot("07-matching-passwords")
        try choose(creation, ["OK"])
        try choose(creation, ["Choose Destination", "Create Archive"])
        func savePanelButton() -> AXUIElement? {
            let windows = attribute(creation.ax, "AXWindows") as? [AXUIElement] ?? []
            let sheets = windows.flatMap { window in
                (attribute(window, "AXSheets") as? [AXUIElement] ?? [])
                    + children(window).filter { attribute($0, "AXRole") as? String == "AXSheet" }
            }
            return sheets.flatMap(descendants).first {
                attribute($0, "AXRole") as? String == "AXButton" && label($0) == "Save"
                    && attribute($0, "AXEnabled") as? Bool == true
                    && ((try? point($0)).map(display.contains) ?? false)
            }
        }
        try creation.wait("The enabled native Save sheet or completed archive did not appear", 12) {
            savePanelButton() != nil || FileManager.default.fileExists(atPath: archive.path)
        }
        if savePanelButton() != nil {
            try goTo(archive.deletingLastPathComponent(), in: creation)
            try creation.wait("The reviewed RAR name did not appear in the Save sheet") {
                focusedValue(creation) == archive.lastPathComponent && savePanelButton() != nil
            }
            try shoot("08-reviewed-rar-save-panel")
            guard let save = savePanelButton() else { throw ProbeError(description: "The Save sheet closed") }
            try click(point(save))
        }
        try creation.wait("The encrypted RAR was not written and opened", 25) {
            FileManager.default.fileExists(atPath: archive.path) && creation.names() == [fixture.lastPathComponent]
                && containsText(creation, "Created Locked.rar")
        }
        try shoot("08-created")
        let storedArchive = try Data(contentsOf: archive)
        let verifier = Process()
        verifier.executableURL = executable.deletingLastPathComponent().appendingPathComponent("arcforge-cli")
        verifier.arguments = ["test", "--password-stdin", "--", archive.path]
        let passwordInput = Pipe()
        verifier.standardInput = passwordInput
        verifier.standardOutput = FileHandle.nullDevice
        try verifier.run()
        try passwordInput.fileHandleForWriting.write(contentsOf: Data((secret + "\n").utf8))
        try passwordInput.fileHandleForWriting.close()
        verifier.waitUntilExit()
        try require(verifier.terminationStatus == 0, "The packaged CLI could not verify the encrypted archive with the chosen password")
        report["archive_verified_by_packaged_cli"] = true
        creation.end()

        report["stage"] = "reopen without retained credentials and unlock the preview"
        let reopened = try start([archive.path], homeName: "settings-reopen")
        defer {
            if report["stage"] != nil { try? shoot("failure") }
            reopened.end()
        }
        try reopened.wait("The encrypted file did not appear", 20) { reopened.names() == [fixture.lastPathComponent] }
        guard let row = reopened.rows()[fixture.lastPathComponent] else { throw ProbeError(description: "The encrypted row disappeared") }
        try click(point(row))
        try choose(reopened, ["Enter Password"])
        try reopened.wait("The reopened preview did not ask for a secure password") { secure(reopened) }
        try focusPassword(reopened)
        try paste(secret)
        try choose(reopened, ["OK"])
        try reopened.wait("The unlocked preview did not show the original member", 20) {
            containsText(reopened, marker)
        }
        try shoot("09-reopened-preview")
        try require(try Data(contentsOf: fixture) == input, "The file supplied to New Archive changed")
        try require(try Data(contentsOf: archive) == storedArchive, "Preview changed the encrypted archive")
        report["original_input_and_encrypted_archive_unchanged"] = true
        report["status"] = "captured"
        report.removeValue(forKey: "stage")
    } catch {
        report["error"] = String(describing: error)
        if !FileManager.default.fileExists(atPath: output.appendingPathComponent("failure.png").path) {
            try? shoot("failure")
        }
        try save()
        throw error
    }
    try save()
}

if CommandLine.arguments.count == 1 {
    try preflight()
} else if CommandLine.arguments[1] == "--native", CommandLine.arguments.count == 3,
          ProcessInfo.processInfo.environment["RUNNER_ENVIRONMENT"] == "github-hosted" {
    showNativeWindow(URL(fileURLWithPath: CommandLine.arguments[2]))
} else if CommandLine.arguments[1] == "--dead-keys", CommandLine.arguments.count == 5 {
    try replayDeadKeys(
        URL(fileURLWithPath: CommandLine.arguments[2]),
        fixture: URL(fileURLWithPath: CommandLine.arguments[3]),
        output: URL(fileURLWithPath: CommandLine.arguments[4], isDirectory: true),
        environment: ProcessInfo.processInfo.environment
    )
} else if CommandLine.arguments[1] == "--voiceover-captions", CommandLine.arguments.count == 5 {
    try replayVoiceOverCaptions(
        URL(fileURLWithPath: CommandLine.arguments[2]),
        fixture: URL(fileURLWithPath: CommandLine.arguments[3]),
        output: URL(fileURLWithPath: CommandLine.arguments[4], isDirectory: true),
        environment: ProcessInfo.processInfo.environment
    )
} else if CommandLine.arguments[1] == "--password-ime", CommandLine.arguments.count == 5 {
    try replayPasswordIME(
        URL(fileURLWithPath: CommandLine.arguments[2]),
        fixture: URL(fileURLWithPath: CommandLine.arguments[3]),
        output: URL(fileURLWithPath: CommandLine.arguments[4], isDirectory: true),
        environment: ProcessInfo.processInfo.environment
    )
} else {
    try require(CommandLine.arguments.count == 4, "Pass the executable, fixture and output directory")
    try replay(
        URL(fileURLWithPath: CommandLine.arguments[1]),
        fixture: URL(fileURLWithPath: CommandLine.arguments[2]),
        output: URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true),
        environment: ProcessInfo.processInfo.environment
    )
}
