// Edit the already opened synthetic ZIP entry in TextEdit and verify its Save.
import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

struct ReplayFailure: Error, CustomStringConvertible {
    let description: String
}

func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}

func element(_ parent: AXUIElement, _ name: String) -> AXUIElement? {
    guard let value = attribute(parent, name), CFGetTypeID(value) == AXUIElementGetTypeID() else {
        return nil
    }
    return value as! AXUIElement?
}

func waitFor<T>(_ description: String, deadline: TimeInterval, _ observe: () -> T?) throws -> T {
    repeat {
        if let result = observe() { return result }
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.05))
    } while ProcessInfo.processInfo.systemUptime < deadline
    throw ReplayFailure(description: "Timed out waiting for \(description)")
}

func fileNumber(_ file: URL) throws -> NSNumber {
    let attributes = try FileManager.default.attributesOfItem(atPath: file.path)
    guard let number = attributes[.systemFileNumber] as? NSNumber else {
        throw ReplayFailure(description: "Could not read the editor copy's file identity")
    }
    return number
}

func replay(_ path: String, _ suffix: String, workspacePID: pid_t) throws -> [String: Any] {
    guard AXIsProcessTrusted(), CGPreflightPostEventAccess() else {
        throw ReplayFailure(description: "TextEdit replay requires Accessibility and Quartz input access")
    }
    let file = URL(fileURLWithPath: path).resolvingSymlinksInPath()
    let original = try String(contentsOf: file, encoding: .utf8)
    let before = try fileNumber(file)
    let expected = original + suffix
    let deadline = ProcessInfo.processInfo.systemUptime + 25

    func documentMatches(_ window: AXUIElement) -> Bool {
        guard let document = attribute(window, kAXDocumentAttribute) as? String,
              let url = URL(string: document), url.isFileURL else { return false }
        return url.resolvingSymlinksInPath().path == file.path
    }

    let (editor, application, window) = try waitFor("TextEdit to open the handed-off document", deadline: deadline) {
        for editor in NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.TextEdit") {
            let application = AXUIElementCreateApplication(editor.processIdentifier)
            AXUIElementSetMessagingTimeout(application, 0.8)
            let windows = attribute(application, kAXWindowsAttribute) as? [AXUIElement] ?? []
            if let window = windows.first(where: documentMatches) {
                return (editor, application, window)
            }
        }
        return nil
    }
    defer { _ = NSRunningApplication(processIdentifier: workspacePID)?.activate() }

    _ = AXUIElementPerformAction(window, kAXRaiseAction as CFString)
    _ = editor.activate()
    func editorFocus() -> AXUIElement? {
        guard NSWorkspace.shared.frontmostApplication?.processIdentifier == editor.processIdentifier,
              let focused = element(application, kAXFocusedWindowAttribute), documentMatches(focused),
              let area = element(application, kAXFocusedUIElementAttribute),
              attribute(area, kAXRoleAttribute) as? String == kAXTextAreaRole else { return nil }
        return area
    }
    _ = try waitFor("focus on the original text in the handed-off document", deadline: deadline) {
        guard let area = editorFocus(), attribute(area, kAXValueAttribute) as? String == original else {
            return nil as Bool?
        }
        return true
    }

    func key(_ code: CGKeyCode, flags: CGEventFlags = [], text: String? = nil) throws {
        // TextEdit may replace the accessibility element or briefly move
        // focus during a keyboard action. Recheck the focused document path
        // before each event and let TextEdit restore focus to that window.
        if editorFocus() == nil {
            _ = AXUIElementPerformAction(window, kAXRaiseAction as CFString)
            _ = editor.activate()
            let focusDeadline = min(deadline, ProcessInfo.processInfo.systemUptime + 4)
            _ = try waitFor("TextEdit focus on the handed-off document before key \(code)",
                            deadline: focusDeadline, editorFocus)
        }
        for down in [true, false] {
            guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else {
                throw ReplayFailure(description: "Could not form the TextEdit keyboard event")
            }
            event.flags = flags
            if let text {
                let units = Array(text.utf16)
                event.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
            }
            event.postToPid(editor.processIdentifier)
        }
    }

    try key(125, flags: .maskCommand) // Command-Down, end of the document.
    for (index, line) in suffix.split(separator: "\n", omittingEmptySubsequences: false).enumerated() {
        if index != 0 { try key(36) } // Return.
        if !line.isEmpty { try key(0, text: String(line)) }
    }
    _ = try waitFor("the inserted text in TextEdit", deadline: deadline) {
        guard let area = editorFocus(), attribute(area, kAXValueAttribute) as? String == expected else {
            return nil as Bool?
        }
        return true
    }
    guard try Data(contentsOf: file) == Data(original.utf8) else {
        throw ReplayFailure(description: "The document changed on disk before the explicit TextEdit save")
    }
    try key(1, flags: .maskCommand) // Command-S.
    _ = try waitFor("TextEdit to save the expected bytes to the handed-off path", deadline: deadline) {
        (try? Data(contentsOf: file)) == Data(expected.utf8) ? true : nil
    }
    let after = try fileNumber(file)
    guard after != before else {
        throw ReplayFailure(description: "TextEdit saved in place instead of replacing the handed-off file")
    }
    let closeDeadline = ProcessInfo.processInfo.systemUptime + 5
    var closeAttempted = false
    var closeRequested = false
    _ = try waitFor("the saved TextEdit document to close", deadline: closeDeadline) {
        if editor.isTerminated { return true }
        guard let open = attribute(application, kAXWindowsAttribute) as? [AXUIElement] else {
            return nil
        }
        guard let savedWindow = open.first(where: documentMatches) else {
            return closeAttempted && !open.contains(where: { CFEqual($0, window) }) ? true : nil
        }
        // TextEdit can replace the accessibility objects during Save. Read
        // the close button from the current window for the verified path.
        if !closeRequested, let close = element(savedWindow, kAXCloseButtonAttribute) {
            closeAttempted = true
            closeRequested = AXUIElementPerformAction(close, kAXPressAction as CFString) == .success
        }
        return nil
    }
    return [
        "status": "saved",
        "application": "com.apple.TextEdit",
        "native_document_path_matched": true,
        "replacement_observed": true,
        "saved_bytes": expected.utf8.count,
    ]
}

do {
    let arguments = CommandLine.arguments
    guard arguments.count == 4, let workspace = Int32(arguments[3]), workspace > 0 else {
        throw ReplayFailure(description: "Pass the handed-off file, the expected text suffix, and the ArcForge PID")
    }
    let report = try replay(arguments[1], arguments[2], workspacePID: workspace)
    FileHandle.standardOutput.write(try JSONSerialization.data(withJSONObject: report))
} catch {
    FileHandle.standardError.write(Data("\(error)\n".utf8))
    exit(1)
}
