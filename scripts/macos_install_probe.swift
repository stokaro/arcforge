// Launch Services, window and Trash queries for
// scripts/check_macos_dmg_install.py. Each command prints one JSON object.
//
//   handlers TYPE...    the default app and every app that opens each type
//   files PATH...       the content type, default app and apps for each file
//   window PID TITLE    the on-screen window of PID with that title, if any
//   windows [PID...]    every on-screen window of those processes, or of
//                       every process, at any layer, as alerts are above
//                       ordinary windows
//   trash PATH          move PATH to the Trash, as Finder's Move to Trash does
//   ui PID              the text of every Accessibility element of PID's
//                       windows: role, title, description, value
//   show PID TITLE      scroll the first button of PID titled TITLE into view
//   press PID TITLE     press that button, scrolled into view first
//   credentials PID     fill in PID's password prompt: $ARCFORGE_PROMPT_USER
//                       in its name field, unless it already holds it, and
//                       $ARCFORGE_PROMPT_PASSWORD in its password field
//   verify-password USER
//                       check $ARCFORGE_PROMPT_PASSWORD for the local USER
//                       through Open Directory
//   act PID ACTION ROLE TEXT
//                       the first Accessibility element of PID's windows
//                       with that role whose title, description, value or
//                       identifier is TEXT, or starts with TEXT before a
//                       final `*`: perform ACTION on it, such as AXPress or
//                       AXShowMenu, after scrolling it into view unless it
//                       is a menu item; with ACTION `read`, only describe
//                       it, a check box's value included. A check box
//                       without a title of its own, as in a table of
//                       System Preferences, is found by the text beside it
//                       in its cell or row. AXShowMenu waits
//                       while the menu is open, so it reports error -25204
//                       (cannot complete) once the messaging timeout passes
//   drag PID TITLE X1 Y1 X2 Y2
//                       drag with the mouse from one screen point to another
//                       inside PID's window TITLE, as a user drags an icon;
//                       drop only if that window is still at the end point,
//                       and cancel the drag otherwise
//
// It changes nothing but the Trash command's path and what the
// Accessibility commands press or type. Build with
// `xcrun swiftc scripts/macos_install_probe.swift -o probe`.

import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import OpenDirectory
import UniformTypeIdentifiers

func emit(_ value: [String: Any]) {
    let bytes = try! JSONSerialization.data(withJSONObject: value, options: [.prettyPrinted, .sortedKeys])
    FileHandle.standardOutput.write(bytes)
    FileHandle.standardOutput.write(Data([10]))
}

func fail(_ reason: String) -> Never {
    emit(["status": "failed", "reason": reason])
    exit(2)
}

func attribute(_ element: AXUIElement, _ name: String) -> AnyObject? {
    var value: AnyObject?
    guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else {
        return nil
    }
    return value
}

func text(_ element: AXUIElement, _ name: String) -> String? {
    guard let value = attribute(element, name) as? String, !value.isEmpty else {
        return nil
    }
    return value
}

func windows(of pid: pid_t) -> [AXUIElement] {
    (attribute(AXUIElementCreateApplication(pid), kAXWindowsAttribute) as? [AXUIElement]) ?? []
}

/// Every element under the application's windows, depth first, with a
/// bound so a huge tree cannot hang the check.
func elements(of pid: pid_t, limit: Int = 6000) -> [(AXUIElement, Int)] {
    elements(under: windows(of: pid), limit: limit)
}

func elements(under roots: [AXUIElement], limit: Int = 6000) -> [(AXUIElement, Int)] {
    var found: [(AXUIElement, Int)] = []
    var stack: [(AXUIElement, Int)] = roots.reversed().map { ($0, 0) }
    while let (element, depth) = stack.popLast(), found.count < limit {
        found.append((element, depth))
        if depth < 60, let children = attribute(element, kAXChildrenAttribute) as? [AXUIElement] {
            stack.append(contentsOf: children.reversed().map { ($0, depth + 1) })
        }
    }
    return found
}

func describe(_ element: AXUIElement, _ depth: Int) -> [String: Any]? {
    var entry: [String: Any] = ["depth": depth, "role": text(element, kAXRoleAttribute) ?? ""]
    for (key, name) in [
        ("subrole", kAXSubroleAttribute), ("title", kAXTitleAttribute),
        ("description", kAXDescriptionAttribute), ("value", kAXValueAttribute),
        ("identifier", kAXIdentifierAttribute),
    ] {
        if let value = text(element, name) {
            entry[key] = value
        }
    }
    if let bounds = frame(element) {
        entry["frame"] = ["x": bounds.minX, "y": bounds.minY, "width": bounds.width, "height": bounds.height]
    }
    let role = entry["role"] as? String ?? ""
    let interesting = entry.keys.contains { ["title", "description", "value"].contains($0) }
        || ["AXWindow", "AXSheet", "AXButton", "AXSecureTextField", "AXTextField"].contains(role)
    return interesting ? entry : nil
}

func frame(_ element: AXUIElement) -> CGRect? {
    guard let position = attribute(element, kAXPositionAttribute),
          let size = attribute(element, kAXSizeAttribute),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID()
    else {
        return nil
    }
    var point = CGPoint.zero
    var extent = CGSize.zero
    AXValueGetValue(position as! AXValue, .cgPoint, &point)
    AXValueGetValue(size as! AXValue, .cgSize, &extent)
    return CGRect(origin: point, size: extent)
}

/// The on-screen windows at a point, front to back, up to the layer below
/// the Dock, whose window covers the whole screen. Alerts are in between.
func windows(at point: CGPoint) -> [[String: Any]] {
    let all = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
    ) as? [[String: Any]] ?? []
    let below = Int(CGWindowLevelForKey(.dockWindow))
    return all.filter {
        guard let layer = ($0[kCGWindowLayer as String] as? NSNumber)?.intValue, 0..<below ~= layer,
              let bounds = $0[kCGWindowBounds as String] as? NSDictionary,
              let frame = CGRect(dictionaryRepresentation: bounds)
        else { return false }
        return frame.contains(point)
    }.map { window in
        [
            "pid": (window[kCGWindowOwnerPID as String] as? NSNumber)?.intValue as Any? ?? NSNull(),
            "window_id": (window[kCGWindowNumber as String] as? NSNumber)?.intValue as Any? ?? NSNull(),
            "name": window[kCGWindowName as String] as? String as Any? ?? NSNull(),
            "bounds": window[kCGWindowBounds as String] ?? NSNull(),
        ]
    }
}

/// Scroll the element into the middle of its scroll area. System Settings
/// accepts AXScrollToVisible without scrolling, so the area's vertical
/// scroll bar is moved until the element is inside the area's frame.
func scrollIntoView(_ element: AXUIElement) -> Bool {
    AXUIElementPerformAction(element, "AXScrollToVisible" as CFString)
    var ancestor = attribute(element, kAXParentAttribute)
    var hops = 0
    while let current = ancestor, CFGetTypeID(current) == AXUIElementGetTypeID() {
        if text(current as! AXUIElement, kAXRoleAttribute) == "AXScrollArea" {
            break
        }
        hops += 1
        if hops > 100 {
            ancestor = nil
            break
        }
        ancestor = attribute(current as! AXUIElement, kAXParentAttribute)
    }
    guard let found = ancestor, CFGetTypeID(found) == AXUIElementGetTypeID() else {
        return true
    }
    let area = found as! AXUIElement
    guard let areaFrame = frame(area),
          let barValue = attribute(area, kAXVerticalScrollBarAttribute),
          CFGetTypeID(barValue) == AXUIElementGetTypeID()
    else {
        return frame(element).map { _ in true } ?? false
    }
    let bar = barValue as! AXUIElement
    for _ in 0..<60 {
        guard let target = frame(element) else {
            return false
        }
        let inside = target.minY >= areaFrame.minY && target.maxY <= areaFrame.maxY
        let off = target.midY - areaFrame.midY
        if inside && abs(off) < areaFrame.height / 4 {
            return true
        }
        let current = (attribute(bar, kAXValueAttribute) as? NSNumber)?.doubleValue ?? 0
        let step = off > 0 ? 0.02 : -0.02
        let next = min(max(current + step, 0), 1)
        if next == current {
            return inside
        }
        AXUIElementSetAttributeValue(bar, kAXValueAttribute as CFString, next as CFNumber)
        usleep(50_000)
    }
    return frame(element).map { $0.minY >= areaFrame.minY && $0.maxY <= areaFrame.maxY } ?? false
}

func buttonTitle(_ element: AXUIElement) -> String? {
    text(element, kAXTitleAttribute) ?? text(element, kAXDescriptionAttribute)
}

let arguments = Array(CommandLine.arguments.dropFirst())
// A busy app answers each Accessibility message within two seconds or not
// at all, so one slow app cannot stall a whole tree walk.
AXUIElementSetMessagingTimeout(AXUIElementCreateSystemWide(), 2.0)
guard let command = arguments.first else {
    fail("expected handlers, files, window, windows, trash, ui, show, press, act, credentials, verify-password or drag")
}
let workspace = NSWorkspace.shared

switch command {
case "handlers":
    var types: [String: Any] = [:]
    for identifier in arguments.dropFirst() {
        guard let type = UTType(identifier) else {
            types[identifier] = ["known": false]
            continue
        }
        types[identifier] = [
            "known": true,
            "declared": type.isDeclared,
            "dynamic": type.isDynamic,
            "default": workspace.urlForApplication(toOpen: type)?.path as Any? ?? NSNull(),
            "handlers": workspace.urlsForApplications(toOpen: type).map(\.path).sorted(),
        ]
    }
    emit(["status": "observed", "types": types])
case "files":
    var files: [String: Any] = [:]
    for path in arguments.dropFirst() {
        let url = URL(fileURLWithPath: path)
        let type = try? url.resourceValues(forKeys: [.contentTypeKey]).contentType
        files[url.lastPathComponent] = [
            "content_type": type?.identifier as Any? ?? NSNull(),
            "default": workspace.urlForApplication(toOpen: url)?.path as Any? ?? NSNull(),
            "handlers": workspace.urlsForApplications(toOpen: url).map(\.path).sorted(),
        ]
    }
    emit(["status": "observed", "files": files])
case "window":
    guard arguments.count == 3, let pid = Int32(arguments[1]) else {
        fail("window takes a process ID and a title")
    }
    let windows = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
    ) as? [[String: Any]] ?? []
    let matching = windows.filter {
        ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid
            && ($0[kCGWindowLayer as String] as? NSNumber)?.intValue == 0
            && ($0[kCGWindowName as String] as? String) == arguments[2]
    }
    emit([
        "status": matching.count == 1 ? "observed" : "absent",
        "matching": matching.count,
        "window_id": (matching.first?[kCGWindowNumber as String] as? NSNumber)?.intValue as Any? ?? NSNull(),
        "bounds": matching.first?[kCGWindowBounds as String] ?? NSNull(),
        "screen_recording": CGPreflightScreenCaptureAccess(),
    ])
case "windows":
    let pids = arguments.dropFirst().compactMap { Int32($0) }
    guard pids.count == arguments.count - 1 else {
        fail("windows takes process IDs")
    }
    let windows = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
    ) as? [[String: Any]] ?? []
    let owned = windows.filter {
        guard let pid = ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value else { return false }
        return pids.isEmpty || pids.contains(pid)
    }
    emit([
        "status": "observed",
        "windows": owned.map { window -> [String: Any] in
            [
                "pid": (window[kCGWindowOwnerPID as String] as? NSNumber)?.intValue as Any? ?? NSNull(),
                "owner": window[kCGWindowOwnerName as String] as? String as Any? ?? NSNull(),
                "window_id": (window[kCGWindowNumber as String] as? NSNumber)?.intValue as Any? ?? NSNull(),
                "layer": (window[kCGWindowLayer as String] as? NSNumber)?.intValue as Any? ?? NSNull(),
                "name": window[kCGWindowName as String] as? String as Any? ?? NSNull(),
                "bounds": window[kCGWindowBounds as String] ?? NSNull(),
            ]
        },
    ])
case "trash":
    guard arguments.count == 2 else {
        fail("trash takes one path")
    }
    var resulting: NSURL?
    do {
        try FileManager.default.trashItem(at: URL(fileURLWithPath: arguments[1]), resultingItemURL: &resulting)
        emit(["status": "trashed", "trashed_to": resulting?.path as Any? ?? NSNull()])
    } catch {
        fail("\(error)")
    }
case "ui":
    guard arguments.count == 2, let pid = Int32(arguments[1]) else {
        fail("ui takes a process ID")
    }
    emit([
        "status": "observed",
        "trusted": AXIsProcessTrusted(),
        "elements": elements(of: pid).compactMap { describe($0.0, $0.1) },
    ])
case "show", "press":
    guard arguments.count == 3, let pid = Int32(arguments[1]) else {
        fail("\(command) takes a process ID and a title")
    }
    let buttons = elements(of: pid).map(\.0).filter { text($0, kAXRoleAttribute) == "AXButton" }
    guard let button = buttons.first(where: { buttonTitle($0) == arguments[2] }) else {
        emit([
            "status": "absent",
            "trusted": AXIsProcessTrusted(),
            "buttons": buttons.compactMap(buttonTitle),
        ])
        exit(1)
    }
    let shown = scrollIntoView(button)
    if command == "show" {
        emit(["status": shown ? "shown" : "hidden", "frame": frame(button).map { ["x": $0.minX, "y": $0.minY, "width": $0.width, "height": $0.height] } as Any? ?? NSNull()])
    } else {
        let pressed = AXUIElementPerformAction(button, kAXPressAction as CFString)
        emit(["status": pressed == .success ? "pressed" : "refused", "error": pressed.rawValue])
    }
case "act":
    guard arguments.count == 5, let pid = Int32(arguments[1]) else {
        fail("act takes a process ID, an action, a role and a text")
    }
    let (action, role, wanted) = (arguments[2], arguments[3], arguments[4])
    let names = [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute, kAXIdentifierAttribute]
    func matches(_ value: String?) -> Bool {
        guard let value = value else { return false }
        return wanted.hasSuffix("*") ? value.hasPrefix(String(wanted.dropLast())) : value == wanted
    }
    /// The static texts in the cell or row of an untitled check box.
    func label(_ element: AXUIElement) -> [String] {
        guard text(element, kAXRoleAttribute) == "AXCheckBox",
              text(element, kAXTitleAttribute) == nil, text(element, kAXDescriptionAttribute) == nil
        else { return [] }
        var parent = attribute(element, kAXParentAttribute)
        for _ in 0..<2 {
            guard let current = parent, CFGetTypeID(current) == AXUIElementGetTypeID() else { break }
            let node = current as! AXUIElement
            let texts = elements(under: [node], limit: 40).map(\.0)
                .filter { text($0, kAXRoleAttribute) == "AXStaticText" }
                .compactMap { text($0, kAXValueAttribute) }
            if !texts.isEmpty {
                return texts
            }
            parent = attribute(node, kAXParentAttribute)
        }
        return []
    }
    let matching = elements(of: pid).map(\.0).filter { element in
        text(element, kAXRoleAttribute) == role
            && (names.contains { matches(text(element, $0)) } || label(element).contains(where: matches))
    }
    guard let element = matching.first else {
        emit(["status": "absent", "trusted": AXIsProcessTrusted()])
        exit(1)
    }
    var result: [String: Any] = [
        "matching": matching.count, "element": describe(element, 0) ?? [:], "label": label(element),
    ]
    // A check box's value is a number, which `describe` leaves out.
    if let number = attribute(element, kAXValueAttribute) as? NSNumber {
        result["number"] = number.intValue
    }
    if action == "read" {
        result["status"] = "observed"
    } else {
        if role != "AXMenuItem" {
            _ = scrollIntoView(element)
        }
        let performed = AXUIElementPerformAction(element, action as CFString)
        result["status"] = performed == .success ? "performed" : "refused"
        result["error"] = performed.rawValue
    }
    emit(result)
case "credentials":
    guard arguments.count == 2, let pid = Int32(arguments[1]) else {
        fail("credentials takes a process ID")
    }
    let environment = ProcessInfo.processInfo.environment
    guard let user = environment["ARCFORGE_PROMPT_USER"], !user.isEmpty,
          let secret = environment["ARCFORGE_PROMPT_PASSWORD"], !secret.isEmpty
    else {
        fail("ARCFORGE_PROMPT_USER and ARCFORGE_PROMPT_PASSWORD must be set")
    }
    // Only the window that holds the password field: never a field of
    // another window of the same process, such as a search field.
    func isSecure(_ element: AXUIElement) -> Bool {
        text(element, kAXRoleAttribute) == "AXSecureTextField" || text(element, kAXSubroleAttribute) == "AXSecureTextField"
    }
    var fields: (AXUIElement, AXUIElement)?
    for window in windows(of: pid) {
        let all = elements(under: [window]).map(\.0)
        if let secure = all.first(where: isSecure),
           let plain = all.first(where: { text($0, kAXRoleAttribute) == "AXTextField" && !isSecure($0) }) {
            fields = (plain, secure)
            break
        }
    }
    guard let (userField, passwordField) = fields else {
        emit(["status": "absent", "trusted": AXIsProcessTrusted()])
        exit(1)
    }
    // macOS fills in the account's name; set it only if it differs.
    let filledIn = text(userField, kAXValueAttribute) == user
    var named = AXError.success
    if !filledIn {
        AXUIElementSetAttributeValue(userField, kAXFocusedAttribute as CFString, kCFBooleanTrue)
        named = AXUIElementSetAttributeValue(userField, kAXValueAttribute as CFString, user as CFString)
    }
    AXUIElementSetAttributeValue(passwordField, kAXFocusedAttribute as CFString, kCFBooleanTrue)
    let typed = AXUIElementSetAttributeValue(passwordField, kAXValueAttribute as CFString, secret as CFString)
    // The name reads back; the password field never gives its value.
    let readBack = text(userField, kAXValueAttribute) ?? ""
    emit([
        "status": named == .success && typed == .success && readBack == user ? "filled" : "refused",
        "user_error": named.rawValue,
        "user_filled_in_by_macos": filledIn,
        "user_read_back": readBack == user,
        "password_error": typed.rawValue,
    ])

case "verify-password":
    guard arguments.count == 2 else {
        fail("verify-password takes a user name")
    }
    guard let secret = ProcessInfo.processInfo.environment["ARCFORGE_PROMPT_PASSWORD"], !secret.isEmpty else {
        fail("ARCFORGE_PROMPT_PASSWORD must be set")
    }
    do {
        let node = try ODNode(session: ODSession.default(), type: ODNodeType(kODNodeTypeLocalNodes))
        let record = try node.record(withRecordType: kODRecordTypeUsers, name: arguments[1], attributes: nil)
        try record.verifyPassword(secret)
        emit(["status": "verified"])
    } catch {
        // The error names the reason, never the password.
        emit(["status": "rejected", "code": (error as NSError).code])
        exit(1)
    }

case "drag":
    let values = arguments.dropFirst(3).compactMap { Double($0) }
    guard arguments.count == 7, values.count == 4, let pid = Int(arguments[1]) else {
        fail("drag takes a process ID, a window title and two screen points")
    }
    let start = CGPoint(x: values[0], y: values[1])
    let end = CGPoint(x: values[2], y: values[3])
    guard let window = windows(at: end).first,
          window["pid"] as? Int == pid, window["name"] as? String == arguments[2]
    else {
        emit(["status": "not started", "at_end_point": windows(at: end)])
        exit(1)
    }
    let source = CGEventSource(stateID: .hidSystemState)
    func post(_ type: CGEventType, _ point: CGPoint) {
        CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: point, mouseButton: .left)?
            .post(tap: .cghidEventTap)
    }
    post(.mouseMoved, start)
    usleep(300_000)
    post(.leftMouseDown, start)
    usleep(300_000)
    // Small steps first, so Finder starts a drag rather than a click.
    let steps = 40
    for step in 1...steps {
        let fraction = Double(step) / Double(steps)
        post(.leftMouseDragged, CGPoint(x: start.x + (end.x - start.x) * fraction,
                                        y: start.y + (end.y - start.y) * fraction))
        usleep(25_000)
    }
    // Drop soon, as a user does. Finder opens a folder that a drag rests
    // on (spring-loading), and the drop then lands in whatever its new
    // window has at this point: an item of the sidebar, for one.
    usleep(100_000)
    let target = windows(at: end)
    let unchanged = target.first.map { NSDictionary(dictionary: $0) == NSDictionary(dictionary: window) } ?? false
    if !unchanged, let source = CGEventSource(stateID: .hidSystemState) {
        // Escape cancels a drag, and the release then drops nothing.
        for down in [true, false] {
            CGEvent(keyboardEventSource: source, virtualKey: 53, keyDown: down)?.post(tap: .cghidEventTap)
            usleep(100_000)
        }
        usleep(500_000)
    }
    post(.leftMouseUp, end)
    emit([
        "status": unchanged ? "dragged" : "canceled", "expected": window, "at_end_point": target,
        "trusted": AXIsProcessTrusted(), "post_events": CGPreflightPostEventAccess(),
    ])
default:
    fail("unknown command \(command)")
}
