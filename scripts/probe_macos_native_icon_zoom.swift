import AppKit
import ApplicationServices
import Foundation
import ImageIO
import Vision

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
    try require(process.terminationStatus == 0, "Capture failed for \(url.lastPathComponent)")
}

struct Label {
    let text: String
    let box: CGRect

    var normalized: String {
        text.lowercased().filter { $0.isLetter || $0.isNumber }
    }

}

func labels(in image: URL) throws -> [Label] {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    try VNImageRequestHandler(url: image).perform([request])
    return (request.results ?? []).compactMap { observation in
        observation.topCandidates(1).first.map { Label(text: $0.string, box: observation.boundingBox) }
    }
}

func waitForFrame(_ image: URL, frame: CGRect, condition: ([Label]) -> Bool) throws -> [Label] {
    var seen: [Label] = []
    let deadline = Date().addingTimeInterval(8)
    repeat {
        try capture(image, frame: frame)
        seen = try labels(in: image)
        if condition(seen) { return seen }
        pause(0.18)
    } while Date() < deadline
    throw ProbeError(description: "Visible workspace did not settle. Read: \(seen.map(\.text))")
}

func press(_ virtualKey: CGKeyCode, flags: CGEventFlags = [], interval: TimeInterval = 0.05) {
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: virtualKey, keyDown: down)
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
        pause(interval)
    }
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
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                            kCGNullWindowID) as? [[String: Any]] ?? []
    guard let info = windows.first(where: {
        $0[kCGWindowOwnerPID as String] as? Int32 == application.processIdentifier &&
        $0[kCGWindowLayer as String] as? Int == 0
    }), let id = (info[kCGWindowNumber as String] as? NSNumber)?.uint32Value,
        let bounds = info[kCGWindowBounds as String] as? [String: NSNumber],
        let x = bounds["X"], let y = bounds["Y"], let width = bounds["Width"], let height = bounds["Height"] else {
        throw ProbeError(description: "Cannot resolve the visible ArcForge window bounds")
    }
    try require(abs(width.doubleValue - size.width) <= 2 && abs(height.doubleValue - size.height) <= 2,
                "The window did not take the requested size (\(width) × \(height))")
    let focusDeadline = Date().addingTimeInterval(8)
    while NSWorkspace.shared.frontmostApplication?.processIdentifier != application.processIdentifier
        && Date() < focusDeadline {
        _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
        pause(0.20)
    }
    try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier,
                "The sized ArcForge window did not become the foreground application")
    return (CGRect(x: x.doubleValue, y: y.doubleValue, width: width.doubleValue, height: height.doubleValue), id, restoredSize)
}


let rowNames = ["guidetxt", "notestxt", "readmetxt"]

func fileRows(_ labels: [Label]) -> [Label]? {
    let rows = rowNames.compactMap { name in
        labels.first(where: { $0.normalized == name && $0.box.midX < 0.60 })
    }
    return rows.count == rowNames.count ? rows : nil
}

struct IconSample: Codable {
    let row: String
    let bounds_px: [Int]
    let changed_pixels: Int
}

func measureIcons(_ url: URL, rows: [Label]) throws -> [IconSample] {
    guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
          let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
          let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) else {
        throw ProbeError(description: "Could not read the PNG frame")
    }
    let width = Double(image.width)
    let height = Double(image.height)
    let stride = image.width * 4
    var bitmap = [UInt8](repeating: 0, count: stride * image.height)
    let decoded = bitmap.withUnsafeMutableBytes { pixels in
        guard let context = CGContext(data: pixels.baseAddress, width: image.width, height: image.height,
                                      bitsPerComponent: 8, bytesPerRow: stride, space: colorSpace,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return true
    }
    try require(decoded, "Could not decode the composed frame to RGBA")
    return try rows.map { row in
        let textHeight = row.box.height * height
        let leadingEdge = row.box.minX * width
        let middle = (1 - row.box.midY) * height
        let left = Int(leadingEdge - 1.90 * textHeight)
        let right = Int(leadingEdge - 0.55 * textHeight)
        let top = Int(middle - 0.73 * textHeight)
        let bottom = Int(middle + 0.73 * textHeight)
        let referenceX = Int(leadingEdge - 0.25 * textHeight)
        try require(left >= 0 && right > left && right < referenceX && referenceX < image.width &&
                    top >= 0 && bottom > top && bottom < image.height,
                    "Invalid icon bounds for \(row.text)")
        var changed = 0
        for y in top...bottom {
            let background = y * stride + referenceX * 4
            for x in left...right {
                let pixel = y * stride + x * 4
                let difference = abs(Int(bitmap[pixel]) - Int(bitmap[background]))
                    + abs(Int(bitmap[pixel + 1]) - Int(bitmap[background + 1]))
                    + abs(Int(bitmap[pixel + 2]) - Int(bitmap[background + 2]))
                if difference > 41 { changed += 1 }
            }
        }
        return IconSample(row: row.text, bounds_px: [left, top, right - left, bottom - top], changed_pixels: changed)
    }
}

func reportIcons(_ samples: [IconSample]) throws -> Any {
    try JSONSerialization.jsonObject(with: JSONEncoder().encode(samples))
}

if CommandLine.arguments.count == 3 && CommandLine.arguments[1] == "--inspect-frame" {
    let url = URL(fileURLWithPath: CommandLine.arguments[2])
    guard let rows = fileRows(try labels(in: url)) else {
        throw ProbeError(description: "The three fixture rows are missing")
    }
    let encoded = try JSONEncoder().encode(measureIcons(url, rows: rows))
    print(String(decoding: encoded, as: UTF8.self))
    exit(EXIT_SUCCESS)
}

let environment = ProcessInfo.processInfo.environment
try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "The display must be isolated")
try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
            "Native desktop permissions unavailable")
try require(CommandLine.arguments.count == 4, "Pass the executable, ZIP fixture and output directory")
let executable = URL(fileURLWithPath: CommandLine.arguments[1])
let fixture = URL(fileURLWithPath: CommandLine.arguments[2])
let output = URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true)
NSApplication.shared.setActivationPolicy(.accessory)
guard let screen = NSScreen.main else { throw ProbeError(description: "No desktop for composed capture") }
let display = CGDisplayBounds(CGMainDisplayID())
let backdrop = NSWindow(contentRect: screen.frame, styleMask: .borderless, backing: .buffered, defer: false)
backdrop.level = NSWindow.Level(rawValue: NSWindow.Level.normal.rawValue - 1)
backdrop.backgroundColor = NSColor(srgbRed: 0.94, green: 0.945, blue: 0.95, alpha: 1)
backdrop.isOpaque = true
backdrop.hasShadow = false
backdrop.ignoresMouseEvents = true
backdrop.orderFrontRegardless()

var report: [String: Any] = [
    "product_commit": environment["ARCFORGE_PROBE_SOURCE"] ?? "unknown",
    "platform": ProcessInfo.processInfo.operatingSystemVersionString,
    "backing_scale": screen.backingScaleFactor,
    "capture": "Composed desktop region including macOS window chrome",
]
let size = CGSize(width: 900, height: 660)
var failures: [String] = []
let appearance = environment["ARCFORGE_PROBE_APPEARANCE"] ?? "light"
do {
    let preferences = output.appendingPathComponent(appearance, isDirectory: true)
    try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
    let settings: [String: Any] = [
        "appearance": appearance,
        "window": ["width": size.width, "height": size.height],
        "pane_sizes": ["favorites": 220, "inspector": 360],
    ]
    try JSONSerialization.data(withJSONObject: settings).write(to: preferences.appendingPathComponent("settings.json"))
    let application = Process()
    let before = try Data(contentsOf: fixture)
    application.executableURL = executable
    application.arguments = [fixture.path]
    application.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": preferences.path]) { _, current in current }
    try application.run()
    defer {
        if application.isRunning { application.terminate() }
        application.waitUntilExit()
    }
    let (frame, _, _) = try windowFrame(for: application, size: size, display: display)
    CGWarpMouseCursorPosition(CGPoint(x: frame.midX, y: frame.maxY + 5))
    let normalImage = output.appendingPathComponent("01-normal.png")
    let normalLabels = try waitForFrame(normalImage, frame: frame) { labels in
        guard let rows = fileRows(labels), let icons = try? measureIcons(normalImage, rows: rows) else { return false }
        return icons.allSatisfy { $0.changed_pixels >= 12 }
    }
    guard let normal = fileRows(normalLabels) else { throw ProbeError(description: "No normal fixture rows") }
    let normalIcons = try measureIcons(normalImage, rows: normal)
    let compactImage = output.appendingPathComponent("02-compact.png")
    var zoomCommands = 0
    var compactLabels: [Label] = []
    // Wait for redraws between groups so the runner cannot coalesce events
    // while AppKit updates the toolbar layout.
    for _ in 0..<4 {
        for _ in 0..<7 { press(24, flags: .maskCommand, interval: 0.250) }
        zoomCommands += 7
        compactLabels = try waitForFrame(compactImage, frame: frame) { fileRows($0) != nil }
        if let rows = fileRows(compactLabels), rows[0].box.width / normal[0].box.width >= 2.05 { break }
    }
    // At higher magnification the word can be wider than the full card.
    // Match the magnification of the reproduced wrap before checking margins.
    for _ in 0..<3 {
        guard let rows = fileRows(compactLabels) else { break }
        let previousRatio = rows[0].box.width / normal[0].box.width
        if previousRatio <= 2.35 { break }
        press(27, flags: .maskCommand, interval: 0.250)
        compactLabels = try waitForFrame(compactImage, frame: frame) { labels in
            guard let rows = fileRows(labels) else { return false }
            return rows[0].box.width / normal[0].box.width < previousRatio * 0.98
        }
    }
    report["zoom_in_commands"] = zoomCommands
    guard let zoomedRows = fileRows(compactLabels),
          (2.05...2.35).contains(zoomedRows[0].box.width / normal[0].box.width) else {
        throw ProbeError(description: "The enlarged archive rows did not reach the replay magnification")
    }
    let compact = zoomedRows
    let headingText = compactLabels
        .filter { $0.box.minX > 0.80 && (0.50...0.77).contains($0.box.midY) }
        .sorted { $0.box.midY > $1.box.midY }
        .map(\.text).joined(separator: " ").lowercased()
    try require(headingText.contains("archive info"), "The compact heading is not readable: \(headingText)")
    let compressedLabel = compactLabels.first {
        $0.box.minX > 0.80 && $0.text.trimmingCharacters(in: .whitespacesAndNewlines)
            .caseInsensitiveCompare("Compressed") == .orderedSame
    }
    try require(compressedLabel != nil, "The compact property card does not show Compressed as a whole word")
    let compactIcons = try measureIcons(compactImage, rows: compact)
    press(29, flags: .maskCommand, interval: 0.075)
    let restoredImage = output.appendingPathComponent("03-restored.png")
    let restoredLabels = try waitForFrame(restoredImage, frame: frame) { labels in
        guard let rows = fileRows(labels) else { return false }
        return abs(rows[0].box.width / normal[0].box.width - 1.0) < 0.06
    }
    guard let restored = fileRows(restoredLabels) else { throw ProbeError(description: "No restored fixture rows") }
    let restoredIcons = try measureIcons(restoredImage, rows: restored)
    let unchanged = try Data(contentsOf: fixture) == before
    try require(unchanged, "The archive fixture changed")
    report[appearance] = [
        "points": [frame.width, frame.height],
        "label_width_ratio": compact[0].box.width / normal[0].box.width,
        "restored_label_width_ratio": restored[0].box.width / normal[0].box.width,
        "normal_icons": try reportIcons(normalIcons),
        "compact_heading_ocr": headingText,
        "compact_compressed_label_ocr": compressedLabel?.text ?? "",
        "compact_icons": try reportIcons(compactIcons),
        "restored_icons": try reportIcons(restoredIcons),
        "archive_unchanged": unchanged,
    ]
    try require(compactIcons.allSatisfy { $0.changed_pixels >= 12 }, "A file icon is missing in the first compact frame")
    try require(restoredIcons.allSatisfy { $0.changed_pixels >= 12 }, "A file icon is missing after returning to normal zoom")
} catch {
    failures.append("\(appearance): \(error)")
}
report["failures"] = failures
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("replay.json"))
try require(failures.isEmpty, failures.joined(separator: "\n"))
