// Use one application through its accessibility tree, as a person would.
// Only for a disposable virtual machine or an isolated CI desktop.
//
//   use_macos_app PID menu File "Archive Folders" Photos.zip Eject
//   use_macos_app PID available File "Archive Folders" Photos.zip Eject
//   use_macos_app PID press "Try Again"
//   use_macos_app PID find "is still in use"     (prints the whole text)
//   use_macos_app PID main-row "Field notes.zip" "Coast.txt"
//   use_macos_app PID texts
//   use_macos_app PID move 40 60                 (the first window)

import ApplicationServices
import Foundation

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

func attribute(_ element: AXUIElement, _ key: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, key as CFString, &value) == .success ? value : nil
}

func children(_ element: AXUIElement) -> [AXUIElement] {
    attribute(element, "AXChildren") as? [AXUIElement] ?? []
}

func texts(_ element: AXUIElement) -> [String] {
    ["AXTitle", "AXDescription", "AXValue"].compactMap { attribute(element, $0) as? String }
}

func tree(_ roots: [AXUIElement]) -> [AXUIElement] {
    var nodes = roots
    var offset = 0
    while offset < nodes.count && nodes.count < 4000 {
        nodes += children(nodes[offset])
        offset += 1
    }
    return nodes
}

let arguments = Array(CommandLine.arguments.dropFirst())
guard arguments.count >= 2, let pid = pid_t(arguments[0]), AXIsProcessTrusted() else {
    fail("Pass a process ID and a command, with accessibility access.")
}
let app = AXUIElementCreateApplication(pid)
AXUIElementSetMessagingTimeout(app, 5)

func windows() -> [AXUIElement] {
    tree(attribute(app, "AXWindows") as? [AXUIElement] ?? [])
}

switch arguments[1] {
case "main-row":
    guard arguments.count == 4,
          let window = attribute(app, "AXMainWindow") as! AXUIElement?,
          attribute(window, "AXTitle") as? String == arguments[2],
          tree([window]).contains(where: { node in
              attribute(node, "AXRole") as? String == "AXRow"
                  && texts(node).contains { $0.hasPrefix(arguments[3]) }
          }) else { fail("The main window or its archive row did not match") }
case "menu", "available":
    guard var here = attribute(app, "AXMenuBar") as! AXUIElement? else { fail("No menu bar") }
    for name in arguments.dropFirst(2) {
        // A menu bar item or an item with a submenu holds one AXMenu.
        let items = children(here).flatMap { child in
            attribute(child, "AXRole") as? String == "AXMenu" ? children(child) : [child]
        }
        guard let next = items.first(where: { attribute($0, "AXTitle") as? String == name }) else {
            fail("No menu item \(name)")
        }
        here = next
    }
    guard attribute(here, "AXEnabled") as? Bool == true else { fail("The menu item is disabled") }
    if arguments[1] == "available" { break }
    // An alert can hold the answer back until somebody uses it.
    AXUIElementSetMessagingTimeout(here, 1)
    let result = AXUIElementPerformAction(here, "AXPress" as CFString)
    guard result == .success || result == .cannotComplete else { fail("Not pressed: \(result.rawValue)") }
case "press":
    let name = arguments[2]
    let found = windows().filter { texts($0).contains(name) }
    guard let button = found.first(where: { attribute($0, "AXRole") as? String == "AXButton" }) ?? found.first
    else { fail("Nothing is called \(name)") }
    AXUIElementSetMessagingTimeout(button, 1)
    let result = AXUIElementPerformAction(button, "AXPress" as CFString)
    guard result == .success || result == .cannotComplete else { fail("Not pressed: \(result.rawValue)") }
case "find":
    guard let text = windows().flatMap(texts).first(where: { $0.contains(arguments[2]) }) else {
        fail("No text with \(arguments[2])")
    }
    print(text)
case "texts":
    for text in windows().flatMap(texts) where !text.isEmpty { print(text) }
case "move":
    guard arguments.count == 4, let x = Double(arguments[2]), let y = Double(arguments[3]),
          let window = (attribute(app, "AXWindows") as? [AXUIElement])?.first
    else { fail("Pass a place for an open window") }
    var place = CGPoint(x: x, y: y)
    let value = AXValueCreate(.cgPoint, &place)!
    let result = AXUIElementSetAttributeValue(window, "AXPosition" as CFString, value)
    guard result == .success else { fail("Not moved: \(result.rawValue)") }
default:
    fail("Unknown command")
}
