import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import ImageIO
import Vision

struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw Failure(message) }
}

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func descendants(_ root: AXUIElement) -> [AXUIElement] {
    var nodes = [root]
    for index in 0..<768 {
        guard index < nodes.count else { break }
        let children = attribute(nodes[index], "AXChildren") as? [AXUIElement] ?? []
        nodes += children.prefix(max(0, 768 - nodes.count))
    }
    return nodes
}

func awaitState<T>(_ description: String, _ state: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(12)
    while Date() < deadline {
        if let result = state() { return result }
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
    }
    throw Failure(description)
}

func pause(_ seconds: TimeInterval) {
    RunLoop.main.run(until: Date().addingTimeInterval(seconds))
}

func element(_ parent: AXUIElement, _ name: String) -> AXUIElement? {
    guard let value = attribute(parent, name), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
    return (value as! AXUIElement)
}

func bounds(_ node: AXUIElement) -> CGRect? {
    guard let position = attribute(node, "AXPosition"), let size = attribute(node, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID()
    else { return nil }
    var origin = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &origin),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions),
          dimensions.width > 0, dimensions.height > 0 else { return nil }
    return CGRect(origin: origin, size: dimensions)
}

let environment = ProcessInfo.processInfo.environment
try require(environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted",
            "Use the isolated hosted desktop")
try require(CommandLine.arguments.count == 3, "Pass ArcForge and the output directory")

let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let fixture = output.appendingPathComponent("ArchivePointer.zip")
let display = CGDisplayBounds(CGMainDisplayID())
let application = Process()
var stage = "launch"
var workspaceFrame: CGRect?
var report: [String: Any] = [
    "status": "failed",
    "source_commit": environment["SOURCE"] ?? "unknown",
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "input": "Core Graphics HID pointer and keyboard events",
    "display_points": [display.width, display.height],
    "backing_scale": NSScreen.main?.backingScaleFactor ?? 1,
]
func foreground() -> Bool {
    application.isRunning && NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier
}

func key(_ code: CGKeyCode, _ flags: CGEventFlags = []) throws {
    try require(foreground(), "ArcForge lost foreground focus before input")
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else {
            throw Failure("Could not construct a Quartz keyboard event")
        }
        event.flags = flags
        event.post(tap: .cghidEventTap)
        pause(0.06)
    }
}

func capture(_ name: String, frame: CGRect) throws -> URL {
    let area = frame.integral.intersection(display)
    try require(!area.isNull && area.width > 0 && area.height > 0, "Invalid desktop capture area")
    let rect = [area.minX, area.minY, area.width, area.height].map { String(Int($0)) }.joined(separator: ",")
    let file = output.appendingPathComponent(name + ".png")
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    command.arguments = ["-x", "-t", "png", "-R" + rect, file.path]
    try command.run()
    command.waitUntilExit()
    try require(command.terminationStatus == 0, "The composed AppKit capture failed")
    return file
}

struct Surface {
    let id: UInt32
    let frame: CGRect
    let layer: Int
}

func appSurfaces() -> [Surface] {
    let list = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
    ) as? [[String: Any]] ?? []
    return list.compactMap { window in
        guard let owner = window[kCGWindowOwnerPID as String] as? NSNumber,
              owner.int32Value == application.processIdentifier,
              let id = window[kCGWindowNumber as String] as? NSNumber,
              let layer = window[kCGWindowLayer as String] as? NSNumber,
              let dictionary = window[kCGWindowBounds as String] as? [String: Any],
              let frame = CGRect(dictionaryRepresentation: dictionary as CFDictionary),
              frame.width > 4, frame.height > 4 else { return nil }
        return Surface(id: id.uint32Value, frame: frame, layer: layer.intValue)
    }
}

func appHit(at point: CGPoint) -> Bool {
    var element: AXUIElement?
    var pid: pid_t = 0
    return AXUIElementCopyElementAtPosition(
        AXUIElementCreateSystemWide(), Float(point.x), Float(point.y), &element
    ) == .success && element.map { AXUIElementGetPid($0, &pid) == .success } == true
        && pid == application.processIdentifier
}

func post(_ type: CGEventType, at point: CGPoint, button: CGMouseButton) throws {
    try require(foreground() && display.contains(point), "ArcForge lost the isolated desktop")
    guard let event = CGEvent(mouseEventSource: nil, mouseType: type,
                              mouseCursorPosition: point, mouseButton: button) else {
        throw Failure("Core Graphics did not construct \(type)")
    }
    event.flags = []
    event.post(tap: .cghidEventTap)
    pause(0.06)
}

func between(_ a: CGPoint, _ b: CGPoint, _ progress: CGFloat) -> CGPoint {
    CGPoint(x: a.x + (b.x - a.x) * progress, y: a.y + (b.y - a.y) * progress)
}

func buttonAtRow(_ row: CGRect) -> CGPoint {
    CGPoint(x: row.minX + min(row.width / 4, 70), y: row.midY)
}

func leftClick(_ point: CGPoint) throws {
    try require(appHit(at: point), "The desktop did not hit an ArcForge row")
    try post(.leftMouseDown, at: point, button: .left)
    try post(.leftMouseUp, at: point, button: .left)
}

func selected(_ row: AXUIElement) -> Bool {
    // Rows are outline rows with AXSelected (#688); earlier builds exposed a
    // toggle as AXValue.
    (attribute(row, "AXSelected") as? NSNumber)?.boolValue
        ?? (attribute(row, "AXValue") as? NSNumber)?.boolValue ?? false
}

func namedRow(_ window: AXUIElement, _ name: String) -> AXUIElement? {
    descendants(window).first { node in
        guard attribute(node, "AXRole") as? String == "AXRow" else { return false }
        let labels = ["AXTitle", "AXDescription", "AXValue"].compactMap { attribute(node, $0) as? String }
        return labels.contains { $0 == name || $0.hasPrefix(name + ", ") }
    }
}

func rowBounds(_ window: AXUIElement, _ name: String, inside frame: CGRect) throws -> CGRect {
    try awaitState("The visible archive row \(name) was unavailable") {
        guard let row = namedRow(window, name), let rect = bounds(row),
              frame.contains(rect.center) else { return nil as CGRect? }
        return rect.intersection(frame)
    }
}

extension CGRect {
    var center: CGPoint { CGPoint(x: midX, y: midY) }
}

func menuAfter(_ baseline: Set<UInt32>) throws -> Surface {
    try awaitState("No native popup appeared after secondary-button input") {
        appSurfaces().first { $0.layer == Int(CGWindowLevelForKey(.popUpMenuWindow))
                             && !baseline.contains($0.id) }
    }
}

func menuItem(_ label: String, in menu: Surface, picture: URL) throws -> CGPoint {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.usesLanguageCorrection = false
    try VNImageRequestHandler(url: picture).perform([request])
    let matches = request.results?.filter {
        $0.topCandidates(1).first?.string.trimmingCharacters(in: .whitespaces) == label
    } ?? []
    try require(matches.count == 1, "The native popup did not contain exactly one visible \(label)")
    let box = matches[0].boundingBox
    let area = menu.frame.integral.intersection(display)
    let target = CGPoint(x: area.minX + box.midX * area.width, y: area.minY + (1 - box.midY) * area.height)
    try require(menu.frame.contains(target), "The recognized item was outside its native popup")
    return target
}

func meanRGB(_ file: URL) throws -> [Double] {
    guard let source = CGImageSourceCreateWithURL(file as CFURL, nil),
          let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
    else { throw Failure("Could not read the recorded row sample") }
    var pixel = [UInt8](repeating: 0, count: 4)
    try pixel.withUnsafeMutableBytes { raw in
        guard let context = CGContext(data: raw.baseAddress, width: 1, height: 1,
                                      bitsPerComponent: 8, bytesPerRow: 4,
                                      space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { throw Failure("Could not sample the recorded row") }
        context.interpolationQuality = .high
        context.draw(image, in: CGRect(x: 0, y: 0, width: 1, height: 1))
    }
    return pixel.prefix(3).map(Double.init)
}

func change(_ before: [Double], _ after: [Double]) -> Double {
    zip(before, after).map { abs($0 - $1) }.max() ?? 0
}

func reportResult() {
    let bytes = try? JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    try? bytes?.write(to: output.appendingPathComponent("replay.json"), options: .atomic)
}

if !AXIsProcessTrusted() || !CGPreflightPostEventAccess() || !CGPreflightScreenCaptureAccess() {
    report["status"] = "blocked"
    report["reason"] = "The hosted desktop denied AX, Quartz event posting, or screen capture"
    reportResult()
    exit(2)
}

do {
    let initial = try Data(contentsOf: fixture)
    let settings = output.appendingPathComponent("settings", isDirectory: true)
    try FileManager.default.createDirectory(at: settings, withIntermediateDirectories: true)
    let preferences: [String: Any] = [
        "appearance": "light", "favorites_visible": false, "inspector_visible": true,
        "pane_sizes": ["favorites": 240, "inspector": 330],
    ]
    try JSONSerialization.data(withJSONObject: preferences).write(to: settings.appendingPathComponent("settings.json"))
    application.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
    application.arguments = [fixture.path]
    application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": settings.path]) { _, new in new }
    try application.run()
    let app = AXUIElementCreateApplication(application.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 0.7)
    let window = try awaitState("ArcForge did not expose a main window") { element(app, "AXMainWindow") }
    _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
    let frame = try awaitState("The focused ArcForge archive was unavailable") {
        guard foreground(), (attribute(window, "AXTitle") as? String)?.contains(fixture.lastPathComponent) == true
        else { return nil as CGRect? }
        return bounds(window).flatMap { display.contains($0.integral) ? $0 : nil }
    }
    workspaceFrame = frame
    report["workspace_points"] = [frame.width, frame.height]
    try key(19, .maskCommand) // Command+2, Outline.
    let alpha = "Alpha.txt"
    let beta = "Beta.txt"
    let folder = "Docs"

    stage = "secondary press on an unselected row"
    try leftClick(buttonAtRow(try rowBounds(window, alpha, inside: frame)))
    _ = try awaitState("The first row did not become selected") {
        namedRow(window, alpha).map(selected) == true ? true : nil
    }
    let betaRect = try rowBounds(window, beta, inside: frame)
    let origin = buttonAtRow(betaRect)
    try require(appHit(at: origin), "The desktop did not hit the second ArcForge row")
    let edge = CGRect(x: betaRect.minX + 1, y: betaRect.midY - 4, width: 4, height: 8)
    let middle = CGRect(x: betaRect.minX + 10, y: betaRect.midY - 4, width: 4, height: 8)
    let edgeBefore = try meanRGB(capture("00-edge-before", frame: edge))
    let interiorBefore = try meanRGB(capture("00-interior-before", frame: middle))
    let baseline = Set(appSurfaces().map(\.id))
    try post(.rightMouseDown, at: origin, button: .right)
    var rightHeld = true
    defer {
        if rightHeld, foreground() {
            try? post(.rightMouseUp, at: origin, button: .right)
            try? key(53)
        }
    }

    let menu = try menuAfter(baseline)
    try require(namedRow(window, alpha).map(selected) == true && namedRow(window, beta).map(selected) == false,
                "The AppKit menu changed the original selection")
    try require(!menu.frame.intersects(edge) && !menu.frame.intersects(middle),
                "The native menu obscured the clicked-row ring sample")
    let edgeAfter = try meanRGB(capture("01-edge-ring", frame: edge))
    let interiorAfter = try meanRGB(capture("01-interior-ring", frame: middle))
    let ringDelta = change(edgeBefore, edgeAfter)
    let insideDelta = change(interiorBefore, interiorAfter)
    report["clicked_row_edge_delta"] = ringDelta
    report["clicked_row_interior_delta"] = insideDelta
    try require(ringDelta >= 18 && ringDelta >= insideDelta + 10, "The clicked row did not show a distinct edge")
    _ = try capture("01-retained-selection-and-ring", frame: frame.union(menu.frame))
    let picture = try capture("02-native-menu", frame: menu.frame)
    let preview = try menuItem("Preview", in: menu, picture: picture)

    func targetPreview() -> AXUIElement? {
        let windows = attribute(app, "AXWindows") as? [AXUIElement] ?? []
        return windows.first { window in
            let title = attribute(window, "AXTitle") as? String ?? ""
            return title.contains(beta) && title.contains("Preview")
        }
    }

    stage = "select Preview while holding and releasing the secondary button"
    for step in 1...8 {
        try post(.rightMouseDragged, at: between(origin, preview, CGFloat(step) / 8), button: .right)
    }
    try require(targetPreview() == nil, "Preview opened before the secondary-button release")
    // The item is in the still-visible menu owned by the original process.
    try require(appSurfaces().contains { $0.id == menu.id && $0.frame.contains(preview) },
                "The menu changed before the release")
    try post(.rightMouseUp, at: preview, button: .right)
    rightHeld = false
    let previewWindow = try awaitState("The clicked row's detached Preview did not open and take focus") {
        guard !appSurfaces().contains(where: { $0.id == menu.id }),
              let preview = targetPreview(), let focused = element(app, "AXFocusedWindow"),
              CFEqual(preview, focused) else { return nil as AXUIElement? }
        return preview
    }
    if let bounds = bounds(previewWindow) { _ = try capture("03-preview-opened-from-menu", frame: frame.union(bounds)) }
    try key(53)
    _ = try awaitState("Preview did not dismiss and return to the archive") {
        guard targetPreview() == nil, foreground(), let focused = element(app, "AXFocusedWindow"),
              CFEqual(focused, window) else { return nil as Bool? }
        return namedRow(window, beta).map(selected) == true ? true : nil
    }

    stage = "release over the row, dismiss with Escape, and click another row"
    let reopenedAt = buttonAtRow(try rowBounds(window, beta, inside: frame))
    try require(appHit(at: reopenedAt), "The desktop did not hit the first ArcForge row")
    let previous = Set(appSurfaces().map(\.id))
    try post(.rightMouseDown, at: reopenedAt, button: .right)
    try post(.rightMouseUp, at: reopenedAt, button: .right)
    let secondMenu = try menuAfter(previous)
    try key(53)
    _ = try awaitState("Escape did not dismiss the native popup") {
        foreground() && !appSurfaces().contains { $0.id == secondMenu.id } ? true : nil
    }
    try require(!CGEventSource.buttonState(.combinedSessionState, button: .right),
                "The secondary mouse button remained held after Escape")
    try require(namedRow(window, beta).map(selected) == true && namedRow(window, alpha).map(selected) == false,
                "The short click and Escape changed the active selection")
    try leftClick(buttonAtRow(try rowBounds(window, alpha, inside: frame)))
    _ = try awaitState("The click after Escape did not change the selection to the first row") {
        namedRow(window, alpha).map(selected) == true && namedRow(window, beta).map(selected) == false ? true : nil
    }
    _ = try capture("04-selection-after-escape", frame: frame)

    stage = "stage a move with a primary drag after the popup"
    let dragFrom = buttonAtRow(try rowBounds(window, alpha, inside: frame))
    let dragTo = buttonAtRow(try rowBounds(window, folder, inside: frame))
    try require(appHit(at: dragFrom) && appHit(at: dragTo), "The drag endpoints are outside ArcForge rows")
    try post(.leftMouseDown, at: dragFrom, button: .left)
    var leftHeld = true
    defer { if leftHeld, foreground() { try? post(.leftMouseUp, at: dragTo, button: .left) } }
    for step in 1...12 {
        try post(.leftMouseDragged, at: between(dragFrom, dragTo, CGFloat(step) / 12), button: .left)
    }
    try post(.leftMouseUp, at: dragTo, button: .left)
    leftHeld = false
    _ = try awaitState("The archive did not finish staging one move") {
        descendants(window).contains { node in
            ["AXTitle", "AXDescription", "AXValue"].contains {
                attribute(node, $0) as? String == "1 pending rename or move"
            }
        } ? true : nil
    }
    try key(18, .maskCommand) // Command+1 shows full paths.
    _ = try awaitState("The move was not staged at Docs/Alpha.txt") {
        let moved = namedRow(window, "Docs/" + alpha)
        return moved != nil && namedRow(window, alpha) == nil ? true : nil
    }
    _ = try capture("05-staged-drag-move", frame: frame)
    let after = try Data(contentsOf: fixture)
    try require(after == initial, "The native pointer replay modified the original ZIP")
    report["status"] = "passed"
    report["selected_row_preserved"] = true
    report["target_preview_opened_on_release"] = true
    report["click_after_escape_selected_expected_row"] = true
    report["staged_move"] = "Docs/Alpha.txt"
    report["archive_unchanged"] = true
    reportResult()
    application.terminate()
} catch {
    if let frame = workspaceFrame { _ = try? capture("00-failure", frame: frame) }
    report["stage"] = stage
    report["reason"] = String(describing: error)
    reportResult()
    if application.isRunning { application.terminate() }
    fputs(String(describing: error) + "\n", stderr)
    exit(1)
}
