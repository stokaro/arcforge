// Replays Japanese input in inline Rename and in the archive search field.
//
// Usage on a hosted runner: probe_macos_rename_ime [EXECUTABLE ARCHIVE OUTPUT]
// Pass --dead-keys before the three paths to replay a US/ABC dead key.
// Pass --voiceover-captions to capture the system caption panel on the same display.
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

func point(_ element: AXUIElement) throws -> CGPoint {
    guard let origin = attribute(element, "AXPosition"), CFGetTypeID(origin) == AXValueGetTypeID(),
        let size = attribute(element, "AXSize"), CFGetTypeID(size) == AXValueGetTypeID() else {
        throw ProbeError(description: "The accessibility element has no screen bounds")
    }
    var position = CGPoint.zero
    var bounds = CGSize.zero
    AXValueGetValue(origin as! AXValue, .cgPoint, &position)
    AXValueGetValue(size as! AXValue, .cgSize, &bounds)
    try require(bounds.width > 0 && bounds.height > 0, "The button has no visible hit area")
    return CGPoint(x: position.x + bounds.width / 2, y: position.y + bounds.height / 2)
}

func click(_ location: CGPoint) {
    for kind: CGEventType in [.mouseMoved, .leftMouseDown, .leftMouseUp] {
        let event = CGEvent(mouseEventSource: nil, mouseType: kind,
                            mouseCursorPosition: location, mouseButton: .left)
        // The rotor's modifiers must not turn a synthesized click into a
        // Control-click after switching from VoiceOver Utility.
        event?.flags = []
        event?.post(tap: .cghidEventTap)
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

    init(_ executable: URL, _ arguments: [String], _ environment: [String: String], size: CGSize) throws {
        process.executableURL = executable
        process.arguments = arguments
        process.environment = environment
        try process.run()
        ax = AXUIElementCreateApplication(process.processIdentifier)
        AXUIElementSetMessagingTimeout(ax, 2)
        do {
            frame = try windowFrame(for: process, size: size, display: CGDisplayBounds(CGMainDisplayID())).0
        } catch {
            process.terminate()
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
    func openWorkspace(_ pass: String) throws -> Session {
        let home = output.appendingPathComponent("settings-\(pass)", isDirectory: true)
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        let settings: [String: Any] = ["appearance": "light", "favorites_visible": false, "inspector_visible": true,
                                       "window": ["width": size.width, "height": size.height]]
        try JSONSerialization.data(withJSONObject: settings).write(to: home.appendingPathComponent("settings.json"))
        return try Session(executable, [fixture.path],
                           environment.merging(["ARCFORGE_PORTABLE_HOME": home.path]) { _, new in new }, size: size)
    }
    var session = try openWorkspace("normal")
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
        func keyboardFocusIsOnTarget() -> Bool {
            guard let focus = attribute(session.ax, "AXFocusedUIElement"), CFGetTypeID(focus) == AXUIElementGetTypeID() else { return false }
            let element = focus as! AXUIElement
            return CFEqual(node, element) || (label(element) == name && attribute(element, "AXRole") as? String == role)
        }
        let focused = AXUIElementSetAttributeValue(node, "AXFocused" as CFString, kCFBooleanTrue)
        pause(0.7)
        if !keyboardFocusIsOnTarget() {
            for _ in 0..<18 where !keyboardFocusIsOnTarget() { press(48) }
        }
        try require(keyboardFocusIsOnTarget(), "Keyboard focus could not reach \(name): \(focused.rawValue), \(session.focusAndField())")
        voiceOverKey(118, shift: true, function: true) // VO-Shift-F4 routes the cursor to keyboard focus.
        pause(0.9)
    }
    func checksumValue() -> String {
        find("Checksum algorithm", "AXPopUpButton").flatMap { attribute($0, "AXValue") as? String } ?? ""
    }
    func captureChecksAndPreviews(_ pass: String) throws {
        try select("readme.txt")
        guard let information = find("Information", "AXRadioButton") else {
            throw ProbeError(description: "The workspace does not expose the Information tab")
        }
        try click(point(information))
        try session.wait("The fresh inspector did not show the default CRC32 checksum") { checksumValue() == "CRC32" }
        report["stage"] = "\(pass): capture both checksum values and the native popup"
        try moveVoiceOverCursor("Checksum algorithm", "AXPopUpButton")
        try shoot("\(pass)-03-crc32-button")
        for attempt in 1...2 where checksumValue() != "SHA-256" {
            voiceOverKey(49)
            pause(0.7)
            try shoot("\(pass)-04-menu-\(attempt)")
            for index in 0..<attempt {
                press(125) // Down moves through CRC32 and SHA-256.
                try shoot("\(pass)-05-menu-\(attempt)-down-\(index + 1)")
            }
            press(36)
            pause(0.5)
        }
        try session.wait("Return did not choose SHA-256") { checksumValue() == "SHA-256" }
        try shoot("\(pass)-06-sha256-button")
        report["\(pass)_checksum_selected"] = checksumValue()

        report["stage"] = "\(pass): capture the actual preview announcement three times"
        guard let overview = find("Overview", "AXRadioButton") else {
            throw ProbeError(description: "The workspace does not expose the Overview tab")
        }
        try click(point(overview))
        for attempt in 1...3 {
            try select("readme.txt")
            try select("large.txt")
            // A row selection leaves VoiceOver interacting with the native
            // outline. Exit that interaction before routing to the egui button.
            voiceOverKey(126, shift: true)
            pause(0.8)
            try moveVoiceOverCursor("Load Full Preview", "AXButton")
            pause(4)
            try shoot("\(pass)-preview-\(attempt)-before")
            let recording = Process()
            let movie = output.appendingPathComponent("\(pass)-preview-\(attempt).mov")
            recording.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
            recording.arguments = ["-x", "-D", "1", "-v", "-V", "7", movie.path]
            try recording.run()
            defer {
                if recording.isRunning {
                    recording.terminate()
                    recording.waitUntilExit()
                }
            }
            pause(0.7)
            var started = Date()
            voiceOverKey(49)
            let activationDeadline = Date().addingTimeInterval(1)
            while find("Load Full Preview", "AXButton") != nil && Date() < activationDeadline {
                pause(0.1)
            }
            if find("Load Full Preview", "AXButton") != nil {
                // Check the announcement independently if VoiceOver cannot
                // activate the button. The report keeps this trial distinct.
                try shoot("\(pass)-preview-\(attempt)-voiceover-activation-failed")
                guard let load = find("Load Full Preview", "AXButton") else {
                    throw ProbeError(description: "The preview action disappeared before pointer activation")
                }
                report["\(pass)_preview_\(attempt)_activation"] = "pointer after VO-Space did not activate"
                started = Date()
                try click(point(load))
            } else {
                report["\(pass)_preview_\(attempt)_activation"] = "VO-Space"
            }
            var sample = 1
            while Date().timeIntervalSince(started) < 5 {
                let elapsed = Int(1000 * Date().timeIntervalSince(started))
                try shoot(String(format: "\(pass)-preview-%d-frame-%02d-%04d-ms", attempt, sample, elapsed))
                sample += 1
                pause(0.3)
            }
            try session.wait("Load Full Preview was not activated") {
                find("Load Full Preview", "AXButton") == nil && session.rowSelected("large.txt")
            }
            try session.wait("The screen recording did not finish", 4) { !recording.isRunning }
            let movieBytes = try? movie.resourceValues(forKeys: [.fileSizeKey]).fileSize
            report["\(pass)_preview_\(attempt)_video"] = [
                "status": Int(recording.terminationStatus), "size": movieBytes ?? 0,
            ]
            report["\(pass)_preview_\(attempt)_frames"] = sample - 1
            try save()
        }

    }

    func chooseLowVerbosity() throws {
        let bundleID = "com.apple.VoiceOverUtility"
        let utility = URL(fileURLWithPath: "/System/Applications/Utilities/VoiceOver Utility.app")
        try require(NSWorkspace.shared.open(utility), "Could not launch VoiceOver Utility")
        var app: NSRunningApplication?
        try session.wait("VoiceOver Utility did not open", 20) {
            app = NSRunningApplication.runningApplications(withBundleIdentifier: bundleID).first
            return app != nil
        }
        guard let app else { throw ProbeError(description: "VoiceOver Utility disappeared") }
        let root = AXUIElementCreateApplication(app.processIdentifier)
        AXUIElementSetMessagingTimeout(root, 1)
        func nodes() -> [AXUIElement] {
            (attribute(root, "AXWindows") as? [AXUIElement] ?? []).flatMap(descendants)
        }
        func semanticName(_ node: AXUIElement) -> [String] {
            ["AXTitle", "AXDescription", "AXValue"].compactMap { attribute(node, $0) as? String }
        }
        func item(_ title: String) -> AXUIElement? {
            nodes().first { semanticName($0).contains(title) && (try? point($0)) != nil }
        }
        try session.wait("VoiceOver Utility did not present a window", 24) { !nodes().isEmpty }
        if NSWorkspace.shared.frontmostApplication?.processIdentifier != app.processIdentifier {
            _ = app.activate()
        }
        try session.wait("VoiceOver Utility did not receive foreground focus") {
            NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier
        }
        report["utility_frontmost"] = NSWorkspace.shared.frontmostApplication?.bundleIdentifier ?? "none"
        report["utility_categories"] = nodes().filter {
            ["AXStaticText", "AXRow", "AXButton", "AXRadioButton"].contains(attribute($0, "AXRole") as? String ?? "")
        }.prefix(50).map(semanticName)
        try shoot("verbosity-utility-opened")
        try session.wait("VoiceOver Utility did not expose the Verbosity category") { item("Verbosity") != nil }
        guard let category = item("Verbosity") else { throw ProbeError(description: "Verbosity category disappeared") }
        try click(point(category))
        pause(0.7)
        func verbosity() -> AXUIElement? {
            nodes().first { node in
                attribute(node, "AXRole") as? String == "AXPopUpButton"
                    && semanticName(node).contains { ["High", "Medium", "Low"].contains($0) }
            }
        }
        if verbosity() == nil,
           let speech = nodes().first(where: {
               ["AXRadioButton", "AXTabButton"].contains(attribute($0, "AXRole") as? String ?? "")
                   && semanticName($0).contains("Speech")
           }) {
            try click(point(speech))
        }
        try shoot("verbosity-utility")
        try session.wait("VoiceOver Utility did not expose its speech verbosity picker") { verbosity() != nil }
        guard let picker = verbosity() else { throw ProbeError(description: "Speech verbosity picker disappeared") }
        report["normal_speech_verbosity"] = attribute(picker, "AXValue") as? String ?? "unknown"
        if !semanticName(picker).contains("Low") {
            try click(point(picker))
            func lowItem() -> AXUIElement? {
                (descendants(picker) + nodes()).first { node in
                    attribute(node, "AXRole") as? String == "AXMenuItem" && semanticName(node).contains("Low")
                }
            }
            try session.wait("The speech verbosity menu did not offer Low") { lowItem() != nil }
            guard let low = lowItem() else { throw ProbeError(description: "Low verbosity disappeared") }
            try click(point(low))
        }
        try session.wait("Speech verbosity did not change to Low") {
            verbosity().map { semanticName($0).contains("Low") } == true
        }
        try shoot("verbosity-low-confirmed")
        report["low_speech_verbosity"] = "Low"
        _ = app.terminate()
        _ = NSRunningApplication(processIdentifier: session.process.processIdentifier)?.activate()
        try session.wait("ArcForge did not regain the foreground after VoiceOver Utility") {
            NSWorkspace.shared.frontmostApplication?.processIdentifier == session.process.processIdentifier
        }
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

        let lowOnly = environment["ARCFORGE_VOICEOVER_LOW_ONLY"] == "1"
        if !lowOnly {
            try captureChecksAndPreviews("normal")
        }
        report["stage"] = "select low speech verbosity in VoiceOver Utility"
        try chooseLowVerbosity()
        if !lowOnly {
            report["stage"] = "open a fresh workspace with low speech verbosity"
            session.end()
            session = try openWorkspace("low")
            try session.wait("The archive rows did not appear at Low verbosity", 20) {
                session.names() == ["large.txt", "readme.txt"]
            }
        }
        try captureChecksAndPreviews("low")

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
} else {
    try require(CommandLine.arguments.count == 4, "Pass the executable, fixture and output directory")
    try replay(
        URL(fileURLWithPath: CommandLine.arguments[1]),
        fixture: URL(fileURLWithPath: CommandLine.arguments[2]),
        output: URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true),
        environment: ProcessInfo.processInfo.environment
    )
}
