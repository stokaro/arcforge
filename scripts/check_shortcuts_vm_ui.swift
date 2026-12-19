// The interface steps of check_shortcuts_vm.py, through the Accessibility
// API. The check compiles this file in a disposable test VM and runs it
// there; never run it on a Mac in use.
//
//   prompts BUTTON...  In each window of Shortcuts' consent service, press
//                      the first of the named buttons it has. Prints one JSON
//                      object per window: its texts, its buttons and what was
//                      pressed. These are Shortcuts' own questions, such as
//                      "Allow “af-make-check” to access your “out” folder?".
//   focus-search       Put the keyboard focus in the action search field of
//                      the front Shortcuts window, a shortcut's editor.

import AppKit
import ApplicationServices
import Foundation

let consentServices: Set<String> = [
    "com.apple.WorkflowKit.ShortcutsViewService",
    "com.apple.shortcuts.ShortcutsViewService",
    "com.apple.ShortcutsViewService",
]

func attribute(_ element: AXUIElement, _ name: String) -> AnyObject? {
    var value: AnyObject?
    AXUIElementCopyAttributeValue(element, name as CFString, &value)
    return value
}

func string(_ element: AXUIElement, _ name: String) -> String? {
    guard let text = attribute(element, name) as? String, !text.isEmpty else { return nil }
    return text
}

func walk(_ element: AXUIElement, depth: Int = 0, _ visit: (AXUIElement) -> Void) {
    visit(element)
    guard depth < 30 else { return }
    for child in (attribute(element, kAXChildrenAttribute) as? [AXUIElement]) ?? [] {
        walk(child, depth: depth + 1, visit)
    }
}

func emit(_ object: [String: Any]) {
    if let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]),
       let line = String(data: data, encoding: .utf8) {
        print(line)
    }
}

func prompts(_ wanted: [String]) -> Int32 {
    for app in NSWorkspace.shared.runningApplications {
        let identifier = app.bundleIdentifier ?? ""
        guard consentServices.contains(identifier) || (app.localizedName ?? "").contains("ShortcutsView") else {
            continue
        }
        let process = AXUIElementCreateApplication(app.processIdentifier)
        for window in (attribute(process, kAXWindowsAttribute) as? [AXUIElement]) ?? [] {
            var texts: [String] = []
            var buttons: [(String, AXUIElement)] = []
            walk(window) { element in
                switch string(element, kAXRoleAttribute) {
                case "AXButton":
                    let title = string(element, kAXTitleAttribute) ?? string(element, kAXDescriptionAttribute) ?? ""
                    buttons.append((title, element))
                case "AXStaticText":
                    if let text = string(element, kAXValueAttribute) { texts.append(text) }
                default:
                    break
                }
            }
            if texts.isEmpty && buttons.isEmpty { continue }
            var pressed: Any = NSNull()
            var result: Any = NSNull()
            for name in wanted {
                if let button = buttons.first(where: { $0.0 == name }) {
                    pressed = name
                    result = Int(AXUIElementPerformAction(button.1, kAXPressAction as CFString).rawValue)
                    break
                }
            }
            emit([
                "process": identifier,
                "texts": texts,
                "buttons": buttons.map(\.0).filter { !$0.isEmpty },
                "pressed": pressed,
                "result": result,
            ])
        }
    }
    return 0
}

func focusSearch() -> Int32 {
    guard let app = NSWorkspace.shared.runningApplications.first(where: { $0.bundleIdentifier == "com.apple.shortcuts" }) else {
        FileHandle.standardError.write("Shortcuts is not running\n".data(using: .utf8)!)
        return 1
    }
    let process = AXUIElementCreateApplication(app.processIdentifier)
    guard let window = attribute(process, kAXFocusedWindowAttribute) else {
        FileHandle.standardError.write("Shortcuts has no focused window\n".data(using: .utf8)!)
        return 1
    }
    var field: AXUIElement?
    walk(window as! AXUIElement) { element in
        // macOS 26 shows "Search Actions" in it; macOS 15 marks it only as a search field.
        guard field == nil, string(element, kAXRoleAttribute) == "AXTextField",
              string(element, kAXSubroleAttribute) == "AXSearchField"
                || (string(element, kAXPlaceholderValueAttribute) ?? "").hasPrefix("Search") else { return }
        field = element
    }
    guard let field else {
        FileHandle.standardError.write("the front Shortcuts window has no search field\n".data(using: .utf8)!)
        return 1
    }
    let status = AXUIElementSetAttributeValue(field, kAXFocusedAttribute as CFString, kCFBooleanTrue)
    guard status == .success else {
        FileHandle.standardError.write("the search field refused the focus: \(status.rawValue)\n".data(using: .utf8)!)
        return 1
    }
    return 0
}

let arguments = Array(CommandLine.arguments.dropFirst())
switch arguments.first {
case "prompts":
    exit(prompts(Array(arguments.dropFirst())))
case "focus-search":
    exit(focusSearch())
default:
    FileHandle.standardError.write("usage: check_shortcuts_vm_ui prompts BUTTON... | focus-search\n".data(using: .utf8)!)
    exit(2)
}
