// Manual test #682 in a disposable macOS VM with two displays: a virtual 2×
// display (the main display, standing in for a built-in Retina panel) and
// the VM's own 1× display to its right, made by probe_macos_display_pair.m.
// The replay follows the issue's steps with Quartz pointer and keyboard
// events and records, for every step, the window's display, frame in points,
// the backing scale of its capture, and sizes of rows, toolbar and Inspector.
//
//     xcrun swift scripts/check_macos_display_moves.swift APP OUTPUT [--workspace]
//
// --workspace also checks M07, M14 and M15 in a fresh disposable guest.
// Compile set_hosted_macos_reduce_motion.swift as ./motion for that run.
//
// Runs only in a virtual Mac with Accessibility, synthetic event and screen
// capture access, such as a clone of the test VM images.
import AppKit
import ApplicationServices
import Foundation
import ImageIO

struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw Failure(message) }
}

func pause(_ seconds: TimeInterval) { RunLoop.main.run(until: Date().addingTimeInterval(seconds)) }

func sysctlString(_ name: String) -> String {
    var size = 0
    guard sysctlbyname(name, nil, &size, nil, 0) == 0, size > 0 else { return "" }
    var buffer = [CChar](repeating: 0, count: size)
    guard sysctlbyname(name, &buffer, &size, nil, 0) == 0 else { return "" }
    return String(cString: buffer)
}

func sysctlInt(_ name: String) -> Int32 {
    var value: Int32 = 0
    var size = MemoryLayout<Int32>.size
    return sysctlbyname(name, &value, &size, nil, 0) == 0 ? value : 0
}

let arguments = CommandLine.arguments
let workspaceReplay = arguments.count == 4 && arguments[3] == "--workspace"
try require(arguments.count == 3 || workspaceReplay, "usage: check_macos_display_moves.swift APP OUTPUT [--workspace]")
try require(sysctlString("hw.model").hasPrefix("VirtualMac") && sysctlInt("kern.hv_vmm_present") == 1,
            "The display replay runs only in a disposable macOS virtual machine")
try require(AXIsProcessTrusted() && CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess(),
            "Accessibility, synthetic events and screen capture access are required")
let appURL = URL(fileURLWithPath: arguments[1]).standardizedFileURL
let output = URL(fileURLWithPath: arguments[2], isDirectory: true)
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)

// MARK: Displays

struct Display {
    let id: CGDirectDisplayID
    let bounds: CGRect
    let scale: CGFloat
    let name: String
    var json: [String: Any] {
        ["display_id": id, "name": name, "scale": scale, "main": CGDisplayIsMain(id) != 0,
         "bounds_points": [bounds.minX, bounds.minY, bounds.width, bounds.height],
         "pixels": [Int(bounds.width * scale), Int(bounds.height * scale)]]
    }
}

func displays() -> [Display] {
    NSScreen.screens.compactMap { screen in
        guard let number = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber else { return nil }
        let id = number.uint32Value
        return Display(id: id, bounds: CGDisplayBounds(id), scale: screen.backingScaleFactor, name: screen.localizedName)
    }
}

let layout = displays()
guard let retina = layout.first(where: { $0.scale == 2 }), let standard = layout.first(where: { $0.scale == 1 }),
      layout.count == 2 else {
    throw Failure("Expected one 2× and one 1× display, found \(layout.map { $0.json })")
}
try require(CGDisplayIsMain(retina.id) != 0 && standard.bounds.minX == retina.bounds.maxX,
            "The 2× display must be the main display with the 1× display to its right")

func displayName(_ display: Display) -> String { display.id == retina.id ? "retina" : "standard" }

// MARK: Accessibility

func attribute(_ node: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &value) == .success ? value : nil
}

func text(_ node: AXUIElement, _ name: String) -> String? {
    guard let value = attribute(node, name) else { return nil }
    if CFGetTypeID(value) == CFStringGetTypeID() {
        let string = value as! String
        return string.isEmpty ? nil : string
    }
    if CFGetTypeID(value) == CFNumberGetTypeID() { return (value as! NSNumber).stringValue }
    if CFGetTypeID(value) == CFBooleanGetTypeID() { return CFBooleanGetValue((value as! CFBoolean)) ? "true" : "false" }
    return nil
}

func element(_ node: AXUIElement, _ name: String) -> AXUIElement? {
    guard let value = attribute(node, name), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
    return (value as! AXUIElement)
}

func children(_ node: AXUIElement, _ name: String = "AXChildren") -> [AXUIElement] {
    attribute(node, name) as? [AXUIElement] ?? []
}

func descendants(_ root: AXUIElement, limit: Int = 4000) -> [AXUIElement] {
    var nodes = [root]
    var index = 0
    while index < nodes.count && nodes.count < limit {
        if text(nodes[index], "AXRole") != "AXMenuBar" { nodes += children(nodes[index]) }
        index += 1
    }
    return nodes
}

func label(_ node: AXUIElement) -> String? {
    if let title = text(node, "AXTitle") { return title }
    if let description = text(node, "AXDescription") { return description }
    let role = text(node, "AXRole")
    if role == "AXStaticText" || role == "AXRow", let value = text(node, "AXValue"),
       !["true", "false", "0", "1"].contains(value) {
        return value
    }
    if role == "AXRow" {
        for child in descendants(node, limit: 40).dropFirst() {
            if let name = text(child, "AXTitle") ?? text(child, "AXDescription")
                ?? (text(child, "AXRole") == "AXStaticText" ? text(child, "AXValue") : nil) {
                return name
            }
        }
    }
    return nil
}

func bounds(_ node: AXUIElement) -> CGRect? {
    guard let position = attribute(node, "AXPosition"), let size = attribute(node, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID() else { return nil }
    var origin = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &origin),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions), dimensions.width > 0, dimensions.height > 0 else { return nil }
    return CGRect(origin: origin, size: dimensions)
}

func box(_ rect: CGRect?) -> [Double] {
    guard let rect else { return [] }
    return [rect.minX, rect.minY, rect.width, rect.height].map { (Double($0) * 2).rounded() / 2 }
}

// MARK: Input

let eventSource = CGEventSource(stateID: .hidSystemState)
let modifierKeys: [(CGEventFlags, CGKeyCode)] = [(.maskControl, 59), (.maskAlternate, 58), (.maskShift, 56), (.maskCommand, 55)]

enum Key {
    static let o: CGKeyCode = 31, g: CGKeyCode = 5, v: CGKeyCode = 9, q: CGKeyCode = 12, w: CGKeyCode = 13
    static let comma: CGKeyCode = 43, space: CGKeyCode = 49, returnKey: CGKeyCode = 36, escape: CGKeyCode = 53
    static let left: CGKeyCode = 123, right: CGKeyCode = 124, down: CGKeyCode = 125, up: CGKeyCode = 126
}

func postModifiers(_ flags: CGEventFlags, down: Bool) {
    let held = modifierKeys.filter { flags.contains($0.0) }
    var state: CGEventFlags = down ? [] : CGEventFlags(held.map { $0.0 })
    for (flag, key) in down ? held : held.reversed() {
        if down { state.insert(flag) } else { state.remove(flag) }
        let event = CGEvent(keyboardEventSource: eventSource, virtualKey: key, keyDown: down)
        event?.type = .flagsChanged
        event?.flags = state
        event?.post(tap: .cghidEventTap)
        pause(0.02)
    }
}

var application: NSRunningApplication!

func key(_ code: CGKeyCode, _ flags: CGEventFlags = []) throws {
    try require(application != nil && NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier,
                "ArcForge is not the frontmost application before a key press")
    postModifiers(flags, down: true)
    defer { postModifiers(flags, down: false) }
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: eventSource, virtualKey: code, keyDown: down)
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
        pause(0.03)
    }
    pause(0.25)
}

func mouse(_ type: CGEventType, _ point: CGPoint) {
    let event = CGEvent(mouseEventSource: eventSource, mouseType: type, mouseCursorPosition: point, mouseButton: .left)
    event?.setIntegerValueField(.mouseEventClickState, value: 1)
    event?.post(tap: .cghidEventTap)
}

/// Press at one point, move in steps to another and release there. The
/// window's frame is sampled after each step.
func drag(from start: CGPoint, to end: CGPoint, steps: Int = 60, window: AXUIElement? = nil) -> [[String: Any]] {
    var samples: [[String: Any]] = []
    mouse(.mouseMoved, start)
    pause(0.2)
    mouse(.leftMouseDown, start)
    pause(0.2)
    for step in 1...steps {
        let fraction = Double(step) / Double(steps)
        let point = CGPoint(x: start.x + (end.x - start.x) * fraction, y: start.y + (end.y - start.y) * fraction)
        mouse(.leftMouseDragged, point)
        pause(0.016)
        if let window, step % 6 == 0 { samples.append(["pointer": [point.x, point.y], "frame": box(bounds(window))]) }
    }
    pause(0.25)
    mouse(.leftMouseUp, end)
    pause(0.1)
    return samples
}

func scroll(at point: CGPoint, lines: Int32, units: CGScrollEventUnit = .line) {
    mouse(.mouseMoved, point)
    pause(0.15)
    let step: Int32 = units == .pixel ? 20 : 1
    for _ in 0..<abs(lines) {
        let event = CGEvent(scrollWheelEvent2Source: eventSource, units: units, wheelCount: 1, wheel1: lines < 0 ? -step : step, wheel2: 0, wheel3: 0)
        event?.location = point
        event?.post(tap: .cghidEventTap)
        pause(0.05)
    }
    pause(0.4)
}

// MARK: Processes and captures

@discardableResult
func run(_ executable: String, _ arguments: [String]) -> (status: Int32, output: String) {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: executable)
    process.arguments = arguments
    let pipe = Pipe()
    process.standardOutput = pipe
    process.standardError = pipe
    do { try process.run() } catch { return (-1, "\(error)") }
    let data = pipe.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    return (process.terminationStatus, String(decoding: data, as: UTF8.self))
}

func windowID(for frame: CGRect) -> CGWindowID? {
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    return windows.first { info in
        guard (info[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == application.processIdentifier,
              (info[kCGWindowLayer as String] as? NSNumber)?.intValue == 0,
              let geometry = info[kCGWindowBounds as String] as? NSDictionary,
              let rect = CGRect(dictionaryRepresentation: geometry) else { return false }
        return abs(rect.minX - frame.minX) < 2 && abs(rect.minY - frame.minY) < 2 &&
            abs(rect.width - frame.width) < 2 && abs(rect.height - frame.height) < 2
    }.flatMap { ($0[kCGWindowNumber as String] as? NSNumber)?.uint32Value }
}

struct Pixels {
    let width: Int, height: Int
    let luma: [UInt8]
}

func load(_ url: URL, enlarge: Int = 1) -> Pixels? {
    guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
          let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else { return nil }
    let width = image.width * enlarge, height = image.height * enlarge
    var rgba = [UInt8](repeating: 0, count: width * height * 4)
    guard let context = CGContext(data: &rgba, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                  space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return nil }
    context.interpolationQuality = .high
    context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
    var luma = [UInt8](repeating: 0, count: width * height)
    for index in 0..<(width * height) {
        let r = Int(rgba[index * 4]), g = Int(rgba[index * 4 + 1]), b = Int(rgba[index * 4 + 2])
        luma[index] = UInt8((r * 299 + g * 587 + b * 114) / 1000)
    }
    return Pixels(width: width, height: height, luma: luma)
}

/// How much detail a 2× capture has inside each pair of device pixels
/// compared with across pairs. A window drawn at 2× gives about 1; one drawn
/// at 1× and enlarged by WindowServer gives clearly less, because each
/// pair repeats or blends one source pixel.
func pairDetail(_ pixels: Pixels) -> Double {
    var inside = 0.0, across = 0.0
    for y in stride(from: 0, to: pixels.height, by: 1) {
        let row = y * pixels.width
        var x = 0
        while x + 2 < pixels.width {
            inside += Double(abs(Int(pixels.luma[row + x]) - Int(pixels.luma[row + x + 1])))
            across += Double(abs(Int(pixels.luma[row + x + 1]) - Int(pixels.luma[row + x + 2])))
            x += 2
        }
    }
    return across > 0 ? (inside / across * 1000).rounded() / 1000 : 0
}

func differingPixels(_ a: Pixels, _ b: Pixels) -> Int {
    guard a.width == b.width, a.height == b.height else { return -1 }
    var count = 0
    for index in 0..<a.luma.count where abs(Int(a.luma[index]) - Int(b.luma[index])) > 8 { count += 1 }
    return count
}

/// Capture one window with its title bar and without its shadow.
func capture(_ window: AXUIElement, _ name: String) throws -> [String: Any] {
    guard let frame = bounds(window), let id = windowID(for: frame) else { throw Failure("No window to capture for \(name)") }
    let url = output.appendingPathComponent(name + ".png")
    let result = run("/usr/sbin/screencapture", ["-x", "-o", "-l", String(id), url.path])
    try require(result.status == 0, "screencapture failed for \(name): \(result.output)")
    guard let pixels = load(url) else { throw Failure("Could not read \(name).png") }
    let scale = (Double(pixels.width) / Double(frame.width) * 100).rounded() / 100
    var entry: [String: Any] = ["file": name + ".png", "pixels": [pixels.width, pixels.height], "window_points": box(frame),
                                "capture_scale": scale]
    if scale == 2 { entry["pair_detail"] = pairDetail(pixels) }
    return entry
}

func captureDisplays(_ name: String) -> [String] {
    // Whole displays are mostly wallpaper: screencapture writes them as JPEG.
    let files = [retina, standard].map { output.appendingPathComponent("\(name)-\(displayName($0)).jpg") }
    let ordered = displays().sorted { CGDisplayIsMain($0.id) != 0 && CGDisplayIsMain($1.id) == 0 }
    // screencapture writes one file per display, main display first.
    let paths = ordered.map { display in files[display.id == retina.id ? 0 : 1].path }
    _ = run("/usr/sbin/screencapture", ["-x", "-t", "jpg"] + paths)
    return files.map { $0.lastPathComponent }
}

// MARK: The application's windows

func appElement() -> AXUIElement { AXUIElementCreateApplication(application.processIdentifier) }

func windows() -> [AXUIElement] { children(appElement(), "AXWindows") }

func archiveWindow() -> AXUIElement? {
    windows().first { window in
        guard let toolbar = children(window).first(where: { text($0, "AXRole") == "AXToolbar" }) else { return false }
        return descendants(toolbar).contains { label($0) == "Extract" }
    }
}

func settingsWindow() -> AXUIElement? { windows().first { text($0, "AXIdentifier") == "ArcForgeSettings" } }

func previewWindow() -> AXUIElement? { windows().first { (text($0, "AXTitle") ?? "").hasSuffix("— Preview") } }

func awaitState<T>(_ description: String, timeout: TimeInterval = 15, _ state: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(timeout)
    while Date() < deadline {
        if let result = state() { return result }
        pause(0.15)
    }
    throw Failure("Timed out waiting for \(description)")
}

func activate() {
    application.activate(options: [])
    pause(0.4)
}

func raise(_ window: AXUIElement) {
    activate()
    AXUIElementPerformAction(window, kAXRaiseAction as CFString)
    AXUIElementSetAttributeValue(window, kAXMainAttribute as CFString, kCFBooleanTrue)
    pause(0.4)
}

/// The display that holds most of the frame.
func displayOf(_ frame: CGRect) -> Display {
    [retina, standard].max { a, b in
        let first = a.bounds.intersection(frame), second = b.bounds.intersection(frame)
        return (first.isNull ? 0 : first.width * first.height) < (second.isNull ? 0 : second.width * second.height)
    }!
}

/// A point on the title bar that belongs to the window itself, not to a
/// control: the bar over the Files pane in the archive window, otherwise
/// a free part of the title bar.
func grabPoint(_ window: AXUIElement) throws -> CGPoint {
    guard let frame = bounds(window) else { throw Failure("The window has no frame") }
    let controls: Set<String> = ["AXButton", "AXCheckBox", "AXTextField", "AXMenuButton", "AXRadioButton", "AXPopUpButton",
                                 "AXSegmentedControl", "AXSearchField", "AXImage", "AXStaticText"]
    let system = AXUIElementCreateSystemWide()
    for y in [frame.minY + 12, frame.minY + 6] {
        for fraction in [0.12, 0.15, 0.3, 0.5, 0.4, 0.6, 0.7, 0.2, 0.8] {
            let point = CGPoint(x: frame.minX + frame.width * fraction, y: y)
            var hit: AXUIElement?
            guard AXUIElementCopyElementAtPosition(system, Float(point.x), Float(point.y), &hit) == .success, let hit else { continue }
            var pid: pid_t = 0
            AXUIElementGetPid(hit, &pid)
            let role = text(hit, "AXRole") ?? ""
            if pid == application.processIdentifier && !controls.contains(role) { return point }
        }
    }
    throw Failure("No free point on the title bar of \(text(window, "AXTitle") ?? "the window")")
}

/// Drag a window by its title bar so that its top left corner lands at `origin`.
func move(_ window: AXUIElement, to origin: CGPoint) throws -> [String: Any] {
    raise(window)
    guard let frame = bounds(window) else { throw Failure("The window has no frame") }
    let start = try grabPoint(window)
    let end = CGPoint(x: start.x + origin.x - frame.minX, y: start.y + origin.y - frame.minY)
    let samples = drag(from: start, to: end, window: window)
    // Captures right after the release and after a short wait show whether
    // a frame of the wrong size stays.
    pause(0.15)
    var settle: [Pixels] = []
    var attempts: [String] = []
    for (index, delay) in [0.0, 0.5, 1.5].enumerated() {
        pause(delay)
        guard let landed = bounds(window) else { attempts.append("no frame"); continue }
        guard let id = windowID(for: landed) else { attempts.append("no window id for \(box(landed))"); continue }
        let url = output.appendingPathComponent("settle-\(index).png")
        let result = run("/usr/sbin/screencapture", ["-x", "-o", "-l", String(id), url.path])
        if let pixels = load(url) { settle.append(pixels) } else { attempts.append("capture \(result.status): \(result.output)") }
        try? FileManager.default.removeItem(at: url)
    }
    let landed = bounds(window) ?? .null
    return ["from": [start.x, start.y], "to": [end.x, end.y], "frame_before": box(frame), "frame_after": box(landed),
            "display_after": displayName(displayOf(landed)), "samples": samples,
            "settle_sizes": settle.map { [$0.width, $0.height] }, "settle_failures": attempts,
            "settle_changed_pixels": settle.count == 3 ? [differingPixels(settle[0], settle[1]), differingPixels(settle[1], settle[2])] : []]
}

// MARK: The archive list

func contentsList() -> AXUIElement? {
    guard let window = archiveWindow() else { return nil }
    return descendants(window).first {
        ["AXOutline", "AXTable"].contains(text($0, "AXRole") ?? "") && label($0) == "Archive contents" && bounds($0) != nil
    }
}

func archiveRows() -> [AXUIElement] {
    guard let list = contentsList() else { return [] }
    return descendants(list).filter { text($0, "AXRole") == "AXRow" }
}

func rowState() -> [String: Any] {
    guard let list = contentsList(), let area = bounds(list) else { return [:] }
    let rows = archiveRows().compactMap { row -> (String, CGRect, Bool)? in
        guard let name = label(row), let frame = bounds(row) else { return nil }
        return (name, frame, text(row, "AXSelected") == "true")
    }.sorted { $0.1.minY < $1.1.minY }
    let visible = rows.filter { $0.1.minY >= area.minY - 1 && $0.1.maxY <= area.maxY + 1 }
    var heights: [Double] = []
    for index in 1..<max(1, visible.count) { heights.append(Double(visible[index].1.minY - visible[index - 1].1.minY)) }
    // The outline exposes only the rows on screen. The Inspector's Preview
    // shows the selected report's text, "Entry N", wherever its row is.
    let previewed = archiveWindow().map { descendants($0) }?.compactMap { text($0, "AXValue") }
        .filter { $0.range(of: #"^Entry \d+$"#, options: .regularExpression) != nil } ?? []
    return ["selected": rows.filter { $0.2 }.map { $0.0 }, "inspector_preview": previewed, "first_visible": visible.first?.0 ?? "",
            "visible_rows": visible.count, "row_pitch_points": heights.isEmpty ? 0 : heights.sorted()[heights.count / 2]]
}

/// Whether the second report is the selection: its row when the row is on
/// screen, otherwise the Inspector's Preview of it.
func secondReportSelected(_ state: [String: Any]) -> Bool {
    let selected = (state["selected"] as? [String]) ?? []
    if !selected.isEmpty { return selected == ["Report number 2 with a long name.txt"] }
    return (state["inspector_preview"] as? [String]) == ["Entry 2"]
}

func select(_ name: String) throws {
    for direction in [Key.up, Key.down] {
        var previous = ""
        for _ in 0..<60 {
            let selected = (rowState()["selected"] as? [String]) ?? []
            if selected == [name] || selected.first?.hasPrefix(name + ",") == true { return }
            if let current = selected.first, current == previous { break }
            previous = selected.first ?? ""
            try key(direction)
        }
    }
    throw Failure("Could not select \(name) with the arrow keys")
}

func layoutPoints(_ window: AXUIElement) -> [String: Any] {
    let nodes = descendants(window)
    let toolbar = nodes.first { text($0, "AXRole") == "AXToolbar" }.flatMap(bounds)
    let splitters = nodes.filter { text($0, "AXRole") == "AXSplitter" }.compactMap(bounds).map { $0.minX }.sorted()
    let frame = bounds(window) ?? .zero
    var entry: [String: Any] = ["toolbar_height": toolbar.map { Double($0.height) } ?? 0, "window": box(frame)]
    if splitters.count >= 2 {
        entry["files_width"] = Double(splitters[0] - frame.minX)
        entry["inspector_width"] = Double(frame.maxX - splitters[splitters.count - 1])
    }
    entry["rows"] = rowState()
    return entry
}

func cpuSeconds() -> Double {
    let result = run("/bin/ps", ["-o", "time=", "-p", String(application.processIdentifier)])
    let parts = result.output.trimmingCharacters(in: .whitespacesAndNewlines).split(separator: ":").compactMap { Double($0) }
    return parts.reduce(0) { $0 * 60 + $1 }
}

/// CPU time ArcForge uses while idle: a redraw loop keeps it busy.
func idleCPU(_ seconds: Double = 3) -> Double {
    let before = cpuSeconds()
    pause(seconds)
    return ((cpuSeconds() - before) / seconds * 1000).rounded() / 1000
}

// MARK: Replay

var report: [String: Any] = [
    "status": "failed",
    "model": sysctlString("hw.model"),
    "macos": ProcessInfo.processInfo.operatingSystemVersionString,
    "architecture": sysctlString("hw.machine"),
    "displays": [retina.json, standard.json],
    "input": "Quartz pointer drags on the title bar and window edge, Quartz key events; Accessibility observes",
]
var steps: [[String: Any]] = []
var problems: [String] = []
var stage = "start"

func problem(_ text: String) {
    problems.append(text)
    FileHandle.standardError.write(Data("PROBLEM: \(text)\n".utf8))
}

func record(_ name: String, _ observed: [String: Any]) {
    steps.append(["step": name, "observed": observed])
    save()
}

func save() {
    report["steps"] = steps
    report["problems"] = problems
    report["stage"] = stage
    if let data = try? JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys]) {
        try? data.write(to: output.appendingPathComponent("replay.json"))
    }
}

func expect(_ window: AXUIElement, on display: Display, _ step: String, frame: [String: Any]) {
    guard let landed = bounds(window) else { problem("\(step): the window has no frame"); return }
    let actual = displayOf(landed)
    if actual.id != display.id { problem("\(step): the window is on the \(displayName(actual)) display") }
    if !display.bounds.contains(landed) { problem("\(step): the window is not completely on the \(displayName(display)) display: \(box(landed))") }
    if let scale = frame["capture_scale"] as? Double, scale != Double(display.scale) {
        problem("\(step): the capture has scale \(scale) on the \(displayName(display)) display")
    }
    if let detail = frame["pair_detail"] as? Double, detail < 0.8 {
        problem("\(step): the 2× capture has little detail inside pixel pairs (\(detail)), as from an enlarged 1× frame")
    }
}

func launch() throws -> AXUIElement {
    let opened = run("/usr/bin/open", [appURL.path])
    try require(opened.status == 0, "open failed: \(opened.output)")
    application = try awaitState("ArcForge to start", timeout: 30) {
        NSWorkspace.shared.runningApplications.first { $0.bundleURL?.standardizedFileURL == appURL }
    }
    let window = try awaitState("the ArcForge window", timeout: 30) { windows().first { bounds($0) != nil } }
    pause(2)
    activate()
    return window
}

func quit() throws {
    activate()
    try key(Key.q, .maskCommand)
    _ = try awaitState("ArcForge to quit", timeout: 20) { application.isTerminated ? true : nil }
}

let fixture = NSString(string: "~/Desktop/monitor-test/Monitor test archive with a long name.zip").expandingTildeInPath
let archiveTitle = "Monitor test archive with a long name.zip"
let report1 = "Report number 1 with a long name.txt"
let report2 = "Report number 2 with a long name.txt"

func workspaceDisplays(_ window: AXUIElement, original: [String: Any]) throws {
    let helper = URL(fileURLWithPath: "motion").standardizedFileURL.path
    func setDisplay(_ enabled: Bool) throws {
        var failures: [String] = []
        for option in ["--contrast", "--transparency"] {
            let result = run(helper, [String(enabled), option])
            if result.status != 0 { failures.append("\(option) failed: \(result.output.prefix(300))") }
        }
        raise(window)
        try require(failures.isEmpty, failures.joined(separator: "\n"))
        _ = try awaitState("system contrast and transparency \(enabled)") {
            let system = NSWorkspace.shared
            return system.accessibilityDisplayShouldIncreaseContrast == enabled
                && system.accessibilityDisplayShouldReduceTransparency == enabled ? true : nil
        }
    }

    func selected(_ name: String, preview: String, pitch: Double) throws -> [String: Any] {
        try awaitState("\(name), \(preview) and \(pitch) point rows") {
            let rows = rowState()
            guard rows["selected"] as? [String] == [name], rows["inspector_preview"] as? [String] == [preview],
                  let height = rows["row_pitch_points"] as? Double, abs(height - pitch) <= 1 else { return nil }
            return rows
        }
    }
    stage = "M14 change the display while a report has focus"
    try require(!NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast
                && !NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency, "Use a fresh clone for M14")
    var restoreDisplay = true
    defer {
        if restoreDisplay {
            do { try setDisplay(false) } catch { problem("Could not restore the display: \(error)") }
        }
    }
    // AppKit can discard an AXSize assignment when Reduce Transparency
    // changes the menu bar height. Exercise a user's live resize here,
    // independently of the fixed-size keyboard replay. Keep the width
    // for the pane comparisons on both displays in M15.
    raise(window)
    guard let startFrame = bounds(window) else { throw Failure("M14: no starting frame") }
    let bottom = CGPoint(x: startFrame.maxX - 2, y: startFrame.maxY - 2)
    _ = drag(from: bottom, to: CGPoint(x: bottom.x, y: bottom.y - 72), steps: 24)
    let resized: CGRect = try awaitState("M14 live resize before changing contrast") {
        guard let frame = bounds(window), frame.width == startFrame.width,
              frame.height < startFrame.height - 30 else { return nil }
        return frame
    }
    func preservedFrame() throws -> CGRect {
        // A one-point change in desktop origin is normal on macOS 27.
        // Never set the size or move the window to make this comparison.
        guard let frame = bounds(window), frame.size == resized.size,
              frame.minX == resized.minX, abs(frame.minY - resized.minY) <= 1 else {
            throw Failure("M14: the resized frame changed from \(box(resized)) to \(box(bounds(window)))")
        }
        return frame
    }
    try setDisplay(true)
    let highContrast = try selected(report1, preview: "Entry 1", pitch: 20)
    let contrastFrame = try capture(window, "M14-contrast")
    expect(window, on: standard, "M14", frame: contrastFrame)
    let during = try preservedFrame()
    try key(Key.down)
    _ = try selected(report2, preview: "Entry 2", pitch: 20)
    try key(Key.up)
    _ = try selected(report1, preview: "Entry 1", pitch: 20)
    try setDisplay(false)
    restoreDisplay = false
    _ = try selected(report1, preview: "Entry 1", pitch: 20)
    let restored = try preservedFrame()
    record("M14 contrast, reduced transparency and keyboard return", [
        "rows": highContrast, "frame": contrastFrame, "original": box(startFrame),
        "resized": box(resized), "during": box(during), "restored": box(restored),
    ])

    func setLargeIcons(_ enabled: Bool) throws {
        guard let bar = element(appElement(), "AXMenuBar"),
              let view = children(bar).first(where: { text($0, "AXTitle") == "View" }) else {
            throw Failure("View menu is unavailable")
        }
        // AppKit may hold AXPress until menu tracking ends. In either
        // case observe the highlighted menu and the resulting row pitch.
        let opened = AXUIElementPerformAction(view, kAXPressAction as CFString)
        try require(opened == .success || opened == .cannotComplete, "Could not press View")
        var menuOpen = true
        defer { if menuOpen { try? key(Key.escape) } }
        let item = try awaitState("Large List Icons") { () -> AXUIElement? in
            guard text(view, "AXSelected") == "true" else { return nil }
            return children(view).first.flatMap { menu in children(menu).first { text($0, "AXTitle") == "Large List Icons" } }
        }
        let marked = text(item, "AXMenuItemMarkChar") != nil
        guard marked != enabled else { return }
        try require(AXUIElementPerformAction(item, kAXPressAction as CFString) == .success, "Could not toggle Large List Icons")
        menuOpen = false
        pause(0.5)
    }
    func checkLarge(_ display: Display) throws {
        let name = displayName(display)
        _ = try selected(report1, preview: "Entry 1", pitch: 36)
        let layout = layoutPoints(window)
        for key in ["files_width", "inspector_width", "toolbar_height"] {
            guard let before = original[key] as? Double, let now = layout[key] as? Double,
                  before > 0, abs(before - now) <= 0.5 else { throw Failure("M15: \(key) changed on \(name)") }
        }
        let frame = try capture(window, "M15-large-\(name)")
        expect(window, on: display, "M15", frame: frame)
        guard let row = archiveRows().first(where: { label($0) == report2 }).flatMap(bounds),
              let list = contentsList().flatMap(bounds) else { throw Failure("M15: no visible second report") }
        // Hit the lower portion that did not belong to this row at the original pitch.
        let target = CGPoint(x: list.minX + 80, y: row.maxY - 4)
        try require(row.contains(target) && list.contains(target), "M15: hit target is outside the visible row")
        mouse(.mouseMoved, target)
        mouse(.leftMouseDown, target)
        mouse(.leftMouseUp, target)
        let afterClick = try selected(report2, preview: "Entry 2", pitch: 36)
        try key(Key.up)
        _ = try selected(report1, preview: "Entry 1", pitch: 36)
        record("M15 large icons on \(name)", ["frame": frame, "layout": layout, "clicked": afterClick])
    }
    stage = "M15 preserve panes and large list icons between displays"
    guard let start = bounds(window)?.origin else { throw Failure("M15: no starting window frame") }
    var restoreIcons = true
    defer {
        if restoreIcons {
            do { try setLargeIcons(false) } catch { problem("Could not restore the icon size: \(error)") }
        }
    }
    try setLargeIcons(true)
    try checkLarge(standard)
    _ = try move(window, to: CGPoint(x: retina.bounds.minX + 80, y: retina.bounds.minY + 60))
    try checkLarge(retina)
    _ = try move(window, to: start)
    try setLargeIcons(false)
    _ = try selected(report1, preview: "Entry 1", pitch: 20)
    restoreIcons = false

    stage = "M07 long names in a compact workspace"
    guard let wide = bounds(window) else { throw Failure("No document bounds before M07") }
    func resize(_ width: CGFloat) throws {
        guard let frame = bounds(window) else { throw Failure("No document bounds during M07") }
        // The real pointer drag in step 6 deliberately tests interactive
        // resizing. Here a few points of pointer hysteresis change the
        // elision width, so request the same exact geometry every time.
        var size = CGSize(width: width, height: frame.height)
        guard let dimensions = AXValueCreate(.cgSize, &size),
              AXUIElementSetAttributeValue(window, "AXSize" as CFString, dimensions) == .success else {
            throw Failure("AppKit rejected the M07 size")
        }
        _ = try awaitState("M07 window width \(width)") {
            guard let actual = bounds(window) else { return nil as CGRect? }
            return abs(actual.width - width) <= 0.5 ? actual : nil
        }
        pause(0.5)
    }
    try resize(900)
    // At 200% UI zoom the native 900-point window has 450 layout points.
    // The automatic layout can squeeze Files below its ordinary drag stop.
    for _ in 0..<10 { try key(24, .maskCommand) } // Command-=
    pause(0.7)
    let compact = layoutPoints(window)
    let beforeHover = try capture(window, "M07-compact")
    _ = try selected(report1, preview: "Entry 1", pitch: 40)
    guard let width = compact["files_width"] as? Double, width > 0, width / 2 < 100,
          let list = contentsList().flatMap(bounds),
          let row = archiveRows().first(where: { label($0) == report1 }),
          let rect = bounds(row), let help = text(row, "AXHelp"), help.contains(report1) else {
        throw Failure("M07 missing narrow Files, full selected name or accessible path")
    }
    let target = CGPoint(x: list.minX + 130, y: rect.midY)
    try require(list.contains(target) && rect.contains(target), "M07 missing visible name cell")
    mouse(.mouseMoved, target)
    pause(1.2)
    let hovered = try capture(window, "M07-hover")
    guard let a = load(output.appendingPathComponent("M07-compact.png")),
          let b = load(output.appendingPathComponent("M07-hover.png")) else {
        throw Failure("M07 could not inspect the hover state")
    }
    // Measure the strip immediately below the pointer. A change to the
    // highlighted row or title bar alone must not count as a tooltip.
    guard let frame = bounds(window), a.width == b.width, a.height == b.height,
          abs(frame.width - CGFloat(a.width)) < 1 else { throw Failure("M07 expected matching 1× captures") }
    let x = Int(target.x - frame.minX), y = Int(rect.maxY - frame.minY)
    let columns = max(0, x - 100)..<min(a.width, x + 550)
    let lines = max(0, y + 1)..<min(a.height, y + 100)
    var changed = 0, wideLines = 0
    for line in lines {
        let count = columns.filter { col in
            let i = line * a.width + col
            return abs(Int(a.luma[i]) - Int(b.luma[i])) > 8
        }.count
        changed += count
        if count >= 160 { wideLines += 1 }
    }
    try require(wideLines >= 8, "M07 no visible tooltip below the name (\(changed) changed pixels)")
    mouse(.mouseMoved, CGPoint(x: wide.minX + 5, y: wide.midY))
    try key(Key.down)
    let next = try selected(report2, preview: "Entry 2", pitch: 40)
    try key(Key.up)
    _ = try selected(report1, preview: "Entry 1", pitch: 40)
    try key(29, .maskCommand) // Command-0
    try resize(wide.width)
    _ = try selected(report1, preview: "Entry 1", pitch: 20)
    record(stage, ["layout": compact, "files_layout_points": width / 2, "help": help,
                   "before": beforeHover, "hovered": hovered, "changed_pixels": changed, "next": next])
}

do {
    // The fixture exactly as the issue makes it.
    stage = "fixture"
    let made = run("/bin/zsh", ["-c", """
        mkdir -p ~/Desktop/monitor-test/files/Documents
        for n in 1 2 3 4 5 6 7 8; do echo "Entry $n" > ~/Desktop/monitor-test/files/Documents/"Report number $n with a long name.txt"; done
        cp /System/Library/Desktop\\ Pictures/*.heic ~/Desktop/monitor-test/files/ 2>/dev/null || true
        (cd ~/Desktop/monitor-test/files && zip -q -r "../Monitor test archive with a long name.zip" .)
        """])
    try require(made.status == 0 && FileManager.default.fileExists(atPath: fixture), "Could not make the fixture: \(made.output)")
    let listing = run("/usr/bin/zipinfo", ["-1", fixture]).output.split(separator: "\n")
    let fixtureDigest = run("/usr/bin/shasum", ["-a", "256", fixture]).output.split(separator: " ").first.map(String.init) ?? ""
    report["fixture"] = ["name": archiveTitle, "entries": listing.count, "sha256": fixtureDigest,
                         "pictures": listing.filter { $0.hasSuffix(".heic") }.count]
    save()

    // 1. Start on the 2× display and open the archive with Command-O.
    stage = "1 start and open"
    var window = try launch()
    let started = bounds(window) ?? .null
    if displayOf(started).id != retina.id { problem("1: ArcForge started on the \(displayName(displayOf(started))) display") }
    try key(Key.o, .maskCommand)
    pause(1.5)
    try key(Key.g, [.maskCommand, .maskShift])
    pause(0.8)
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(fixture, forType: .string)
    try key(Key.v, .maskCommand)
    pause(0.8)
    try key(Key.returnKey)
    pause(1.2)
    try key(Key.returnKey)
    window = try awaitState("the archive window", timeout: 30) {
        archiveWindow().flatMap { (text($0, "AXTitle") ?? "").contains(archiveTitle) && !archiveRows().isEmpty ? $0 : nil }
    }
    NSPasteboard.general.clearContents()
    record("1 start on the 2× display and open with Command-O", ["start_frame": box(started),
        "start_display": displayName(displayOf(started)), "title": text(window, "AXTitle") ?? ""])

    // 2. Expand Documents, select a text entry, Inspector with its Preview.
    stage = "2 select a text entry"
    raise(window)
    try select("Documents")
    if !archiveRows().contains(where: { label($0) == report1 }) {
        try key(Key.right)
        _ = try awaitState("Documents to expand") { archiveRows().contains { label($0) == report1 } ? true : nil }
    }
    try select(report1)
    pause(1)
    let inspector = descendants(window).first { text($0, "AXRole") == "AXCheckBox" && label($0) == "Inspector" }
    let previewText = descendants(window).contains { (text($0, "AXValue") ?? "").contains("Entry 1") }
    record("2 expand Documents, select a text entry, Inspector", ["inspector_on": inspector.flatMap { text($0, "AXValue") } ?? "unknown",
        "preview_text_seen": previewText, "rows": rowState()])

    // 3. The window on the 2× display.
    stage = "3 capture on 2×"
    let frame3 = try capture(window, "03-main-on-retina")
    expect(window, on: retina, "3", frame: frame3)
    let points3 = layoutPoints(window)
    record("3 window on the 2× display", ["frame": frame3, "layout": points3, "idle_cpu": idleCPU()])

    // 4. Drag by the title bar completely onto the 1× display.
    stage = "4 drag to 1×"
    let move4 = try move(window, to: CGPoint(x: standard.bounds.minX + 300, y: standard.bounds.minY + 120))
    if let changed = move4["settle_changed_pixels"] as? [Int], changed.contains(where: { $0 != 0 }) {
        problem("4: the window still changed after the drop: \(changed)")
    }
    record("4 drag by the title bar onto the 1× display", move4)

    // 5. The window on the 1× display.
    stage = "5 capture on 1×"
    let frame5 = try capture(window, "05-main-on-standard")
    expect(window, on: standard, "5", frame: frame5)
    let points5 = layoutPoints(window)
    // The same measure on the 1× capture enlarged to 2×, as WindowServer
    // would show a window that kept drawing at 1× on the 2× display.
    let enlarged = load(output.appendingPathComponent("05-main-on-standard.png"), enlarge: 2).map(pairDetail) ?? -1
    for keyName in ["toolbar_height", "files_width", "inspector_width"] {
        if let a = points3[keyName] as? Double, let b = points5[keyName] as? Double, abs(a - b) > 0.5 {
            problem("5: \(keyName) changed from \(a) to \(b) points")
        }
    }
    let pitch3 = (points3["rows"] as? [String: Any])?["row_pitch_points"] as? Double ?? 0
    let pitch5 = (points5["rows"] as? [String: Any])?["row_pitch_points"] as? Double ?? 0
    if abs(pitch3 - pitch5) > 0.5 { problem("5: the row pitch changed from \(pitch3) to \(pitch5) points") }
    record("5 window on the 1× display", ["frame": frame5, "layout": points5, "idle_cpu": idleCPU(),
        "pair_detail_of_this_capture_enlarged_to_2x": enlarged])

    if workspaceReplay { try workspaceDisplays(window, original: points3) }

    // 6. Resize narrower and wider, select another row, scroll the list.
    stage = "6 resize, select, scroll"
    raise(window)
    var edge = bounds(window)!
    // Narrower, and as short as the window gets, so that the fixture's rows
    // need scrolling: macOS 15 has fewer desktop pictures than macOS 26.
    let narrower = drag(from: CGPoint(x: edge.maxX - 2, y: edge.maxY - 2), to: CGPoint(x: edge.maxX - 302, y: edge.maxY - 402), steps: 30, window: window)
    pause(0.8)
    let frameNarrow = try capture(window, "06a-main-narrower-on-standard")
    let narrowLayout = layoutPoints(window)
    edge = bounds(window)!
    let wider = drag(from: CGPoint(x: edge.maxX - 2, y: edge.maxY - 2), to: CGPoint(x: edge.maxX + 298, y: edge.maxY - 2), steps: 30, window: window)
    pause(0.8)
    let widerLayout = layoutPoints(window)
    raise(window)
    try key(Key.down)
    _ = try awaitState("\(report2) selected") { ((rowState()["selected"] as? [String]) ?? []) == [report2] ? true : nil }
    let beforeScroll = rowState()
    // A synthetic wheel event follows the natural scrolling setting on some
    // releases; the list starts at the top, so try the other sign too.
    var afterScroll = beforeScroll
    var wheel = ""
    for (lines, units) in [(Int32(-4), CGScrollEventUnit.line), (4, .line), (-6, .pixel), (6, .pixel)]
    where (afterScroll["first_visible"] as? String) == (beforeScroll["first_visible"] as? String) {
        if let list = contentsList().flatMap(bounds) { scroll(at: CGPoint(x: list.midX, y: list.midY), lines: lines, units: units) }
        afterScroll = rowState()
        wheel = "\(lines) \(units == .line ? "lines" : "x 20 pixels")"
    }
    if (afterScroll["first_visible"] as? String) == (beforeScroll["first_visible"] as? String) {
        problem("6: the list did not scroll")
    }
    edge = bounds(window)!
    _ = drag(from: CGPoint(x: edge.maxX - 2, y: edge.maxY - 2), to: CGPoint(x: edge.maxX - 122, y: edge.maxY - 2), steps: 15)
    pause(0.6)
    edge = bounds(window)!
    _ = drag(from: CGPoint(x: edge.maxX - 2, y: edge.maxY - 2), to: CGPoint(x: edge.maxX + 118, y: edge.maxY - 2), steps: 15)
    pause(0.8)
    let afterResize = rowState()
    if (afterResize["first_visible"] as? String) != (afterScroll["first_visible"] as? String) {
        problem("6: the scroll position changed on resize: \(afterScroll["first_visible"] ?? "") to \(afterResize["first_visible"] ?? "")")
    }
    if !secondReportSelected(afterResize) { problem("6: the selection changed on resize: \(afterResize["selected"] ?? []) \(afterResize["inspector_preview"] ?? [])") }
    let frame6 = try capture(window, "06b-main-scrolled-on-standard")
    record("6 resize, select another row, scroll", ["narrower_samples": narrower, "narrower_frame": frameNarrow,
        "narrower_layout": narrowLayout, "wider_samples": wider, "wider_layout": widerLayout,
        "rows_before_scroll": beforeScroll, "rows_after_scroll": afterScroll, "wheel": wheel, "rows_after_resize": afterResize,
        "frame": frame6, "idle_cpu": idleCPU()])

    // 7. Straddle both displays.
    stage = "7 straddle"
    let width = bounds(window)!.width
    let move7 = try move(window, to: CGPoint(x: retina.bounds.maxX - width / 2, y: 120))
    let frame7 = try capture(window, "07-main-straddling")
    let straddled = bounds(window)!
    let shownOn = (frame7["capture_scale"] as? Double) == 2 ? "retina" : "standard"
    let rows7 = rowState()
    if !secondReportSelected(rows7) { problem("7: the selection changed: \(rows7["selected"] ?? []) \(rows7["inspector_preview"] ?? [])") }
    record("7 straddle both displays", ["move": move7, "frame": frame7, "rendered_for": shownOn,
        "on_retina_points": retina.bounds.intersection(straddled).width, "on_standard_points": standard.bounds.intersection(straddled).width,
        "rows": rows7, "displays": captureDisplays("07-displays"), "idle_cpu": idleCPU()])

    // 8. Completely back on the 2× display.
    stage = "8 back to 2×"
    let move8 = try move(window, to: CGPoint(x: retina.bounds.minX + 80, y: retina.bounds.minY + 60))
    let frame8 = try capture(window, "08-main-back-on-retina")
    expect(window, on: retina, "8", frame: frame8)
    let points8 = layoutPoints(window)
    let rows8 = points8["rows"] as? [String: Any] ?? [:]
    if !secondReportSelected(rows8) { problem("8: the selection changed: \(rows8["selected"] ?? []) \(rows8["inspector_preview"] ?? [])") }
    if (rows8["first_visible"] as? String) != (afterScroll["first_visible"] as? String) {
        problem("8: the scroll position changed: \(rows8["first_visible"] ?? "")")
    }
    record("8 back on the 2× display", ["move": move8, "frame": frame8, "layout": points8, "idle_cpu": idleCPU()])

    // 9. Quit on the 1× display and start again.
    stage = "9 restart"
    _ = try move(window, to: CGPoint(x: standard.bounds.minX + 300, y: standard.bounds.minY + 120))
    let beforeQuit = bounds(window) ?? .null
    try quit()
    window = try launch()
    let afterStart = bounds(window) ?? .null
    let frame9 = try capture(window, "09-main-after-restart")
    expect(window, on: displayOf(afterStart), "9", frame: frame9)
    record("9 quit on the 1× display and start again", ["frame_before_quit": box(beforeQuit),
        "frame_after_start": box(afterStart), "display_after_start": displayName(displayOf(afterStart)),
        "title": text(window, "AXTitle") ?? "", "frame": frame9, "displays": captureDisplays("09-displays")])

    // 10. Settings and the detached Preview window.
    stage = "10 secondary windows"
    if displayOf(afterStart).id != retina.id {
        _ = try move(window, to: CGPoint(x: retina.bounds.minX + 80, y: retina.bounds.minY + 60))
    }
    if !(text(window, "AXTitle") ?? "").contains(archiveTitle) {
        raise(window)
        try key(Key.o, .maskCommand)
        pause(1.5)
        try key(Key.g, [.maskCommand, .maskShift])
        pause(0.8)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(fixture, forType: .string)
        try key(Key.v, .maskCommand)
        pause(0.8)
        try key(Key.returnKey)
        pause(1.2)
        try key(Key.returnKey)
        NSPasteboard.general.clearContents()
    }
    window = try awaitState("the archive window", timeout: 30) {
        archiveWindow().flatMap { (text($0, "AXTitle") ?? "").contains(archiveTitle) && !archiveRows().isEmpty ? $0 : nil }
    }
    var secondary: [String: Any] = [:]
    for kind in ["settings", "preview"] {
        raise(window)
        if kind == "settings" {
            try key(Key.comma, .maskCommand)
        } else {
            try select("Documents")
            if !archiveRows().contains(where: { label($0) == report1 }) {
                try key(Key.right)
                _ = try awaitState("Documents to expand") { archiveRows().contains { label($0) == report1 } ? true : nil }
            }
            try select(report1)
            try key(Key.space)
        }
        let other = try awaitState("the \(kind) window") { kind == "settings" ? settingsWindow() : previewWindow() }
        pause(1)
        let start = bounds(other) ?? .null
        let startFrame = try capture(other, "10-\(kind)-1-start")
        let away = try move(other, to: CGPoint(x: standard.bounds.minX + 200, y: standard.bounds.minY + 120))
        let onStandard = try capture(other, "10-\(kind)-2-on-standard")
        expect(other, on: standard, "10 \(kind)", frame: onStandard)
        let back = try move(other, to: CGPoint(x: retina.bounds.minX + 120, y: retina.bounds.minY + 90))
        let onRetina = try capture(other, "10-\(kind)-3-back-on-retina")
        expect(other, on: retina, "10 \(kind)", frame: onRetina)
        secondary[kind] = ["start_frame": box(start), "start_display": displayName(displayOf(start)), "start": startFrame,
                           "move_to_standard": away, "on_standard": onStandard, "move_back": back, "on_retina": onRetina]
        raise(other)
        try key(Key.w, .maskCommand)
        _ = try? awaitState("the \(kind) window to close", timeout: 5) { (kind == "settings" ? settingsWindow() : previewWindow()) == nil ? true : nil }
    }
    record("10 Settings and the Preview window", secondary)

    let digest = run("/usr/bin/shasum", ["-a", "256", fixture]).output.split(separator: " ").first.map(String.init) ?? ""
    if digest != fixtureDigest { problem("The test archive changed during the replay") }
    stage = "done"
    report["status"] = problems.isEmpty ? "passed" : "problems"
} catch {
    report["reason"] = "\(error)"
    report["failure_displays"] = captureDisplays("failure")
}
save()
if let application, !application.isTerminated { application.terminate() }
exit(report["status"] as? String == "passed" ? 0 : 1)
