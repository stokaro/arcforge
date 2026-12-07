import AppKit
import ApplicationServices
import Foundation
import Vision

struct ProbeFailure: Error, CustomStringConvertible {
    let description: String
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ProbeFailure(description: message) }
}

func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var result: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, name as CFString, &result) == .success ? result : nil
}

func popups(in root: AXUIElement) -> [AXUIElement] {
    var queue = [root]
    var visited = Set<AXUIElement>()
    var result: [AXUIElement] = []
    while let element = queue.popLast(), visited.count < 150 {
        guard visited.insert(element).inserted else { continue }
        if attribute(element, kAXRoleAttribute as String) as? String == kAXPopUpButtonRole {
            result.append(element)
        } else {
            queue.append(contentsOf: attribute(element, kAXChildrenAttribute as String) as? [AXUIElement] ?? [])
        }
    }
    return result
}

func popupCenter(_ popup: AXUIElement) throws -> CGPoint {
    guard let pos = attribute(popup, kAXPositionAttribute as String),
          let dim = attribute(popup, kAXSizeAttribute as String),
          CFGetTypeID(pos) == AXValueGetTypeID(), CFGetTypeID(dim) == AXValueGetTypeID() else {
        throw ProbeFailure(description: "The AppKit pop-up did not expose a frame.")
    }
    var point = CGPoint.zero
    var size = CGSize.zero
    try require(AXValueGetValue(pos as! AXValue, .cgPoint, &point)
                && AXValueGetValue(dim as! AXValue, .cgSize, &size), "Could not read the pop-up frame.")
    return CGPoint(x: point.x + size.width / 2, y: point.y + size.height / 2)
}

func windows() -> [[String: Any]] {
    CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
        as? [[String: Any]] ?? []
}

func number(_ window: [String: Any]) -> UInt32? {
    (window[kCGWindowNumber as String] as? NSNumber)?.uint32Value
}

func owner(_ window: [String: Any]) -> Int32? {
    (window[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value
}

func bounds(_ window: [String: Any]) -> CGRect? {
    (window[kCGWindowBounds as String] as? [String: Any]).flatMap { CGRect(dictionaryRepresentation: $0 as CFDictionary) }
}

func run() throws {
    let arguments = CommandLine.arguments
    guard arguments.count == 4, let pid = Int32(arguments[1]), pid > 0,
          let sheetID = UInt32(arguments[2]), sheetID > 0 else {
        throw ProbeFailure(description: "Expected ArcForge PID, conflict sheet window number, and an output path.")
    }
    let environment = ProcessInfo.processInfo.environment
    try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted"
                && CGPreflightScreenCaptureAccess() && CGPreflightPostEventAccess() && AXIsProcessTrusted(),
                "The hosted desktop does not permit the native conflict observation.")
    func foreground() -> Bool { NSWorkspace.shared.frontmostApplication?.processIdentifier == pid }
    let originalWindows = windows()
    guard let sheet = originalWindows.first(where: { number($0) == sheetID && owner($0) == pid }),
          let sheetFrame = bounds(sheet), foreground() else {
        throw ProbeFailure(description: "The expected ArcForge conflict sheet is not in the foreground.")
    }
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, 0.6)
    let controls = popups(in: app).filter { element in
        guard let point = try? popupCenter(element) else { return false }
        return sheetFrame.contains(point) && [kAXTitleAttribute, kAXDescriptionAttribute].contains {
            attribute(element, $0 as String) as? String == "Action for selection"
        }
    }
    // AppKit sometimes exposes sheet controls to hit testing while skipping
    // them in the process root's AXChildren. The fallback point is derived
    // from the native sheet's pop-up frame and still requires the AX role.
    let candidate = controls.count == 1 ? try popupCenter(controls[0])
        : CGPoint(x: sheetFrame.minX + 267, y: sheetFrame.maxY - 70.5)
    var hit: AXUIElement?
    var hitPID: pid_t = 0
    let system = AXUIElementCreateSystemWide()
    try require(AXUIElementCopyElementAtPosition(system, Float(candidate.x), Float(candidate.y), &hit) == .success
                && hit.map { AXUIElementGetPid($0, &hitPID) == .success } == true && hitPID == pid && foreground(),
                "The conflict pop-up is not the active input target.")
    var hitElement = hit
    var observedRoles: [String] = []
    var control: AXUIElement?
    for _ in 0..<4 {
        guard let element = hitElement else { break }
        let role = attribute(element, kAXRoleAttribute as String) as? String ?? "Unknown"
        observedRoles.append(role)
        if [kAXPopUpButtonRole, kAXMenuButtonRole].contains(role) {
            control = element
            break
        }
        if let parent = attribute(element, kAXParentAttribute as String),
           CFGetTypeID(parent) == AXUIElementGetTypeID() {
            hitElement = (parent as! AXUIElement)
        } else {
            hitElement = nil
        }
    }
    guard let control else {
        throw ProbeFailure(description: "The conflict choice hit has no native pop-up role (\(observedRoles)).")
    }
    let center = try popupCenter(control)
    guard let press = CGEvent(mouseEventSource: nil, mouseType: .leftMouseDown, mouseCursorPosition: center, mouseButton: .left),
          let release = CGEvent(mouseEventSource: nil, mouseType: .leftMouseUp, mouseCursorPosition: center, mouseButton: .left) else {
        throw ProbeFailure(description: "Quartz could not create the pop-up click.")
    }
    let previousIDs = Set(originalWindows.compactMap(number))
    let level = Int(CGWindowLevelForKey(.popUpMenuWindow))
    press.post(tap: .cghidEventTap)
    release.post(tap: .cghidEventTap)
    var outstandingMenu: UInt32?
    func dismiss() {
        guard let id = outstandingMenu, foreground(), windows().contains(where: {
            number($0) == id && owner($0) == pid
        }) else { return }
        CGEvent(keyboardEventSource: nil, virtualKey: 53, keyDown: true)?.post(tap: .cghidEventTap)
        CGEvent(keyboardEventSource: nil, virtualKey: 53, keyDown: false)?.post(tap: .cghidEventTap)
    }
    defer { dismiss() }
    let deadline = Date().addingTimeInterval(3)
    var openMenu: [String: Any]?
    repeat {
        try require(foreground(), "ArcForge lost foreground focus while opening its menu.")
        openMenu = windows().first { window in
            guard let id = number(window), let frame = bounds(window), owner(window) == pid else { return false }
            return !previousIDs.contains(id) && frame.width > 90 && frame.height > 55
                && frame.insetBy(dx: -16, dy: -16).contains(center)
                && (window[kCGWindowLayer as String] as? NSNumber)?.intValue == level
                && (window[kCGWindowAlpha as String] as? NSNumber)?.doubleValue == 1
        }
        if openMenu == nil { Thread.sleep(forTimeInterval: 0.05) }
    } while openMenu == nil && Date() < deadline
    guard let openMenu, let menuID = number(openMenu), let frame = bounds(openMenu)?.integral else {
        throw ProbeFailure(description: "WindowServer did not show an owned pop-up menu at the input target.")
    }
    outstandingMenu = menuID
    let output = URL(fileURLWithPath: arguments[3])
    try require(!FileManager.default.fileExists(atPath: output.path), "The capture path already exists.")
    let dimensions = [frame.minX, frame.minY, frame.width, frame.height].map { Int($0) }
    let capture = Process()
    capture.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    capture.arguments = ["-x", "-R", dimensions.map(String.init).joined(separator: ","), output.path]
    try capture.run()
    capture.waitUntilExit()
    try require(capture.terminationStatus == 0 && foreground() && windows().contains {
        number($0) == menuID && owner($0) == pid && bounds($0)?.integral == frame
    }, "The same native pop-up did not remain visible during capture.")
    let text = VNRecognizeTextRequest()
    text.recognitionLevel = .accurate
    try VNImageRequestHandler(url: output).perform([text])
    let visible = (text.results ?? []).compactMap { $0.topCandidates(1).first?.string }
    let choices = ["Replace", "Replace if newer", "Keep both", "Skip"]
    let labels = visible.map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }
    let observed = choices.filter { choice in
        let label = choice.lowercased()
        // Vision can transcribe the native checkmark together with its label.
        return labels.contains { $0 == label || $0.hasSuffix(" " + label) }
    }
    try require(observed == choices, "The open menu pixels showed these conflict actions: \(observed).")
    dismiss()
    let closeDeadline = Date().addingTimeInterval(2)
    while Date() < closeDeadline && windows().contains(where: { number($0) == menuID && owner($0) == pid }) {
        Thread.sleep(forTimeInterval: 0.05)
    }
    try require(foreground() && !windows().contains { number($0) == menuID && owner($0) == pid }
                && windows().contains { number($0) == sheetID && owner($0) == pid },
                "Escape did not dismiss only the native choice menu.")
    let report: [String: Any] = ["status": "captured", "backend": "AppKit NSPopUpButton", "process_id": pid,
                                 "sheet_id": sheetID, "menu_id": menuID, "choices": observed,
                                 "bounds_points": dimensions, "escape_dismissed_menu_only": true]
    let data = try JSONSerialization.data(withJSONObject: report, options: [.sortedKeys])
    print(String(decoding: data, as: UTF8.self))
}

do {
    try run()
} catch {
    FileHandle.standardError.write(Data("\(error)\n".utf8))
    exit(1)
}
