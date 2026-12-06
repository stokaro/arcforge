import AppKit
import ApplicationServices
import CoreMedia
import Darwin
import ImageIO
import ScreenCaptureKit

struct ProbeError: Error, CustomStringConvertible {
    let description: String
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ProbeError(description: message) }
}

func pause(_ seconds: TimeInterval) {
    RunLoop.current.run(until: Date().addingTimeInterval(seconds))
}

func screenWindows() -> [[String: Any]] {
    CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
        as? [[String: Any]] ?? []
}

func windowBounds(_ info: [String: Any]) -> CGRect? {
    guard let bounds = info[kCGWindowBounds as String] as? [String: NSNumber],
          let x = bounds["X"], let y = bounds["Y"], let width = bounds["Width"], let height = bounds["Height"] else { return nil }
    return CGRect(x: x.doubleValue, y: y.doubleValue, width: width.doubleValue, height: height.doubleValue)
}

func accessibilityFrame(_ window: AXUIElement) -> CGRect? {
    var position: CFTypeRef?
    var dimensions: CFTypeRef?
    guard AXUIElementCopyAttributeValue(window, "AXPosition" as CFString, &position) == .success,
          AXUIElementCopyAttributeValue(window, "AXSize" as CFString, &dimensions) == .success,
          let position, let dimensions, CFGetTypeID(position) == AXValueGetTypeID(),
          CFGetTypeID(dimensions) == AXValueGetTypeID() else { return nil }
    var point = CGPoint.zero
    var size = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &point),
          AXValueGetValue(dimensions as! AXValue, .cgSize, &size) else { return nil }
    return CGRect(origin: point, size: size)
}

func matches(_ size: CGSize, _ target: CGSize) -> Bool {
    abs(size.width - target.width) <= 2 && abs(size.height - target.height) <= 2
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
    let initiallyRestored = accessibilityFrame(window).map { matches($0.size, size) } ?? false
    var lastFrame: CGRect?
    var resized = false
    for _ in 0..<4 {
        if let current = accessibilityFrame(window),
           !display.contains(current) || !display.contains(CGRect(origin: current.origin, size: size)) {
            // AppKit clamps a resize to the current screen edge. Make room for the larger
            // rectangle before asking it to resize, even when the current frame already fits.
            var origin = CGPoint(x: display.midX - max(size.width, current.width) / 2,
                                 y: display.midY - max(size.height, current.height) / 2)
            let status = AXUIElementSetAttributeValue(window, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!)
            try require(status == .success, "Could not move ArcForge onto the Retina display")
            pause(0.1)
        }
        if accessibilityFrame(window).map({ matches($0.size, size) }) != true {
            var dimensions = size
            let status = AXUIElementSetAttributeValue(window, "AXSize" as CFString, AXValueCreate(.cgSize, &dimensions)!)
            try require(status == .success, "Could not set the AppKit window size")
            resized = true
        }
        let settled = Date().addingTimeInterval(0.8)
        repeat {
            if let ax = accessibilityFrame(window) {
                lastFrame = ax
                if matches(ax.size, size),
                   NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier,
                   let info = screenWindows().first(where: {
                       guard $0[kCGWindowOwnerPID as String] as? Int32 == application.processIdentifier,
                             $0[kCGWindowLayer as String] as? Int == 0, let actual = windowBounds($0) else { return false }
                       return abs(actual.minX - ax.minX) <= 2 && abs(actual.minY - ax.minY) <= 2 &&
                              matches(actual.size, ax.size) && matches(actual.size, size) && display.contains(actual)
                   }), let id = (info[kCGWindowNumber as String] as? NSNumber)?.uint32Value,
                   let actual = windowBounds(info) {
                    return (actual, id, initiallyRestored && !resized)
                }
            }
            pause(0.1)
        } while Date() < settled
    }
    throw ProbeError(description: "ArcForge did not settle at \(size) on Retina; last AX frame \(String(describing: lastFrame))")
}

func axValue(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else { return nil }
    return value
}

func axChildren(_ element: AXUIElement) -> [AXUIElement] {
    axValue(element, "AXChildren") as? [AXUIElement] ?? []
}

func axDescendants(_ element: AXUIElement, depth: Int) -> [AXUIElement] {
    guard depth > 0 else { return [] }
    let children = axChildren(element)
    return children + children.flatMap { axDescendants($0, depth: depth - 1) }
}

func mouse(_ kind: CGEventType, at point: CGPoint) throws {
    guard let event = CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: point, mouseButton: .left) else {
        throw ProbeError(description: "Quartz could not create the requested pointer event")
    }
    event.flags = []
    event.setIntegerValueField(.mouseEventClickState, value: 1)
    event.post(tap: .cghidEventTap)
}

func hostSeconds() -> Double { CMClockGetTime(CMClockGetHostTimeClock()).seconds }

enum Pane: Int, CaseIterable {
    case sidebar, inspector

    var control: String {
        switch self {
        case .sidebar: "Sidebar"
        case .inspector: "Inspector"
        }
    }

    var other: Pane { self == .sidebar ? .inspector : .sidebar }
}

struct MotionFrame: Codable {
    let presentation: Double
    let received: Double
    let bufferLockMs: Double
    let analysisCpuMs: Double
    let paneWidths: [Double]
    let frameId: Int?
}

struct Transition: Codable {
    let pane: String
    let opened: Bool
    let inputTime: Double
    let startPoints: Double
    let endPoints: Double
    let intermediateWidths: [Double]
    let changedFrameIntervalsMs: [Double]
    let oppositeWidthRangePoints: Double
    let endpointPresentedMs: Double
    let endpointDeliveredMs: Double
}

final class MotionObserver: NSObject, SCStreamOutput, @unchecked Sendable {
    private let lock = NSLock()
    private var frames = [MotionFrame]()
    private let scale: Double
    private let expectedSize: CGSize
    private let readFrameIds = ProcessInfo.processInfo.environment["ARCFORGE_PROBE_FRAME_DIRECTORY"] != nil

    init(scale: Double, size: CGSize) {
        self.scale = scale
        expectedSize = size
    }

    var snapshot: [MotionFrame] { lock.withLock { frames } }

    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
        let received = hostSeconds()
        let presentation = sample.presentationTimeStamp.seconds
        guard type == .screen, presentation.isFinite,
              let info = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              info.first?[.status] as? Int == SCFrameStatus.complete.rawValue,
              let buffer = sample.imageBuffer,
              CVPixelBufferGetWidth(buffer) == Int(expectedSize.width),
              CVPixelBufferGetHeight(buffer) == Int(expectedSize.height) else { return }
        let lockStarted = hostSeconds()
        guard CVPixelBufferLockBaseAddress(buffer, .readOnly) == kCVReturnSuccess else { return }
        let bufferLockMs = (hostSeconds() - lockStarted) * 1000
        let cpuStarted = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)
        guard let data = CVPixelBufferGetBaseAddress(buffer)?.assumingMemoryBound(to: UInt8.self) else {
            CVPixelBufferUnlockBaseAddress(buffer, .readOnly)
            return
        }
        let width = CVPixelBufferGetWidth(buffer)
        let height = CVPixelBufferGetHeight(buffer)
        let stride = CVPixelBufferGetBytesPerRow(buffer)
        // These empty-workspace rows cross neither the startup buttons nor the Files footer.
        let rows = [0.774, 0.792, 0.812, 0.832, 0.852, 0.871].map { Int(Double(height) * $0) }
        func pixel(_ x: Int, row: Int) -> Int {
            let at = stride * row + x * 4
            return (Int(data[at]) + Int(data[at + 1]) + Int(data[at + 2])) / 3
        }
        func frameId() -> Int? {
            guard readFrameIds else { return nil }
            // Read the middle of each cell. A few possible offsets account for
            // the content layer inset within the window captured by ScreenCaptureKit.
            let left = Double(width) / 2 - 48 * scale
            let row = height - Int((49 * scale).rounded())
            let tolerance = Int((8 * scale).rounded())
            let offsets = [0] + (1...max(tolerance, 1)).flatMap { [$0, -$0] }
            for dy in [0, -tolerance / 2, tolerance / 2, -tolerance, tolerance] {
                guard (0..<height).contains(row + dy) else { continue }
                for dx in offsets {
                    var code: UInt32 = 0
                    for cell in 0..<32 {
                        let x = Int((left + (Double(cell) + 0.5) * 3 * scale).rounded()) + dx
                        guard (0..<width).contains(x) else { break }
                        let level = pixel(x, row: row + dy)
                        if level > 224 {
                            code = (code << 1) | 1
                        } else if level < 32 {
                            code <<= 1
                        } else {
                            break
                        }
                        if cell == 11 && code != 0xb69 { break }
                    }
                    guard code >> 20 == 0xb69 else { continue }
                    let id = (code >> 8) & 0x0fff
                    let check = ((id & 0xff) ^ ((id >> 8) * 17) ^ 0x5d) & 0xff
                    if id > 0 && code & 0xff == check { return Int(id) }
                }
            }
            return nil
        }
        func seam(_ range: Range<Int>) -> Int? {
            var best = 7
            var winner: Int?
            for x in range {
                var score = Int.max
                for row in rows {
                    let center = 2 * pixel(x, row: row)
                    let neighbors = pixel(x - 4, row: row) + pixel(x + 4, row: row)
                    score = min(score, abs(center - neighbors) / 2)
                    if score <= best { break }
                }
                if score > best {
                    best = score
                    winner = x
                }
            }
            return winner
        }
        let left = seam(8..<(width * 44 / 100))
        let right = seam((width * 54 / 100)..<(width - 8))
        let composedFrameId = frameId()
        CVPixelBufferUnlockBaseAddress(buffer, .readOnly)
        let cpuFinished = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)
        let frame = MotionFrame(presentation: presentation, received: received, bufferLockMs: bufferLockMs,
                                analysisCpuMs: Double(cpuFinished - cpuStarted) / 1e6, paneWidths: [
            left.map { Double($0 + 1) / scale } ?? 0,
            right.map { Double(width - $0) / scale } ?? 0,
        ], frameId: composedFrameId)
        lock.withLock { frames.append(frame) }
    }
}

func visibleFrame(_ id: CGWindowID, ownedBy pid: Int32) -> CGRect? {
    screenWindows().first {
        ($0[kCGWindowNumber as String] as? NSNumber)?.uint32Value == id &&
        ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid
    }.flatMap(windowBounds)
}

func windowOwned(_ id: CGWindowID, by pid: Int32, expected frame: CGRect) -> Bool {
    NSWorkspace.shared.frontmostApplication?.processIdentifier == pid && visibleFrame(id, ownedBy: pid) == frame
}

@MainActor
func waitForStableFrame(_ id: CGWindowID, pid: Int32, display: CGRect, size: CGSize) async throws -> CGRect {
    var previous: CGRect?
    var consecutive = 0
    var lastActivation = -Double.infinity
    for _ in 0..<40 {
        if NSWorkspace.shared.frontmostApplication?.processIdentifier != pid {
            if hostSeconds() - lastActivation > 0.5 {
                _ = NSRunningApplication(processIdentifier: pid)?.activate()
                lastActivation = hostSeconds()
            }
            consecutive = 0
        } else if let frame = visibleFrame(id, ownedBy: pid), matches(frame.size, size), display.contains(frame) {
            consecutive = frame == previous ? consecutive + 1 : 0
            previous = frame
            if consecutive >= 4 { return frame }
        } else {
            consecutive = 0
        }
        try await Task.sleep(for: .milliseconds(100))
    }
    throw ProbeError(description: "The packaged window did not settle on Retina; last frame \(String(describing: previous))")
}

func capture(_ url: URL, frame: CGRect, window: CGWindowID, pid: Int32) throws {
    try require(windowOwned(window, by: pid, expected: frame),
                "Capture lost the active ArcForge window. Expected \(frame), observed \(String(describing: visibleFrame(window, ownedBy: pid))); foreground \(NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0), expected \(pid)")
    let snapshot = Process()
    snapshot.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    snapshot.arguments = ["-x", "-o", "-l", String(window), url.path]
    try snapshot.run()
    snapshot.waitUntilExit()
    guard snapshot.terminationStatus == 0,
          windowOwned(window, by: pid, expected: frame),
          let source = CGImageSourceCreateWithURL(url as CFURL, nil),
          let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
    else { throw ProbeError(description: "Failed to get the composed ArcForge window") }
    try require(image.width == Int(frame.width.rounded()) * 2 && image.height == Int(frame.height.rounded()) * 2,
                "The composed ArcForge capture is not 2×")
}

func toolbarPoint(_ pane: Pane, window: AXUIElement, frame: CGRect) throws -> CGPoint {
    guard let toolbar = axChildren(window).first(where: { axValue($0, "AXRole") as? String == "AXToolbar" })
    else { throw ProbeError(description: "The native toolbar is missing") }
    let elements = axDescendants(toolbar, depth: 6)
    let acceptedLabels = [pane.control, "Show \(pane.control)", "Hide \(pane.control)", "Toggle \(pane.control)"]
        .map { $0.lowercased() }
    let roles = ["AXButton", "AXCheckBox", "AXToggleButton"]
    func names(_ element: AXUIElement) -> [String] {
        ["AXTitle", "AXDescription", "AXLabel", "AXHelp", "AXIdentifier"].compactMap {
            (axValue(element, $0) as? String)?.lowercased()
        }
    }
    for element in elements {
        guard roles.contains(axValue(element, "AXRole") as? String ?? ""),
              (axValue(element, "AXEnabled") as? Bool) != false,
              names(element).contains(where: acceptedLabels.contains),
              let bounds = accessibilityFrame(element), bounds.width > 0, bounds.height > 0,
              frame.contains(bounds) else { continue }
        return CGPoint(x: bounds.midX, y: bounds.midY)
    }
    throw ProbeError(description: "Could not locate \(pane.control) in the native toolbar. Labels: \(elements.flatMap(names))")
}

func sampleTransition(_ pane: Pane, opened: Bool, initial: [Double], point: CGPoint,
                      pid: Int32, observer: MotionObserver) async throws -> Transition {
    let index = pane.rawValue
    guard let before = observer.snapshot.last else { throw ProbeError(description: "No frame before input") }
    let target: Double = opened ? initial[index] : 0
    let near: (Double, Double) -> Bool = { abs($0 - $1) <= 1 }
    try require(near(before.paneWidths[index], opened ? 0 : initial[index]),
                "\(pane.control) did not start at the expected width: \(before.paneWidths)")

    try mouse(.mouseMoved, at: point)
    try await Task.sleep(for: .milliseconds(90))
    var hit: AXUIElement?
    var hitPid: pid_t = 0
    try require(AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(point.x), Float(point.y), &hit) == .success &&
                hit != nil && AXUIElementGetPid(hit!, &hitPid) == .success && hitPid == pid,
                "The verified ArcForge toolbar did not own the pointer location")
    try mouse(.leftMouseDown, at: point)
    pause(0.06)
    let start = hostSeconds()
    try mouse(.leftMouseUp, at: point)
    try await Task.sleep(for: .milliseconds(1450))

    let delivered = observer.snapshot.filter { $0.received >= start }
    try require(delivered.allSatisfy { $0.presentation <= $0.received + 0.02 && $0.received - $0.presentation < 30 },
                "The stream timestamps did not match the host clock")
    let frames = delivered.filter { $0.presentation >= start }
    guard let final = frames.last, near(final.paneWidths[index], target) else {
        throw ProbeError(description: "\(pane.control) did not reach \(target) points; last widths \(frames.last?.paneWidths ?? [])")
    }
    var changed = [MotionFrame]()
    for frame in frames {
        let prior = changed.last ?? before
        if abs(frame.paneWidths[index] - prior.paneWidths[index]) >= 0.5 {
            changed.append(frame)
        }
    }
    let intermediate = changed.map { $0.paneWidths[index] }.filter {
        !near($0, target) && !near($0, before.paneWidths[index])
    }
    let intervals = zip(changed, changed.dropFirst()).map { first, second in
        (second.presentation - first.presentation) * 1000
    }
    let opposite = ([before] + frames).map { $0.paneWidths[pane.other.rawValue] }
    guard let endpoint = frames.first(where: { near($0.paneWidths[index], target) }),
          let minimum = opposite.min(), let maximum = opposite.max() else {
        throw ProbeError(description: "No frames measured the opposite pane and the endpoint")
    }
    return Transition(pane: pane.control, opened: opened, inputTime: start,
                      startPoints: before.paneWidths[index], endPoints: final.paneWidths[index],
                      intermediateWidths: intermediate, changedFrameIntervalsMs: intervals,
                      oppositeWidthRangePoints: maximum - minimum,
                      endpointPresentedMs: (endpoint.presentation - start) * 1000,
                      endpointDeliveredMs: (endpoint.received - start) * 1000)
}

func closeApp(_ app: Process) {
    guard app.isRunning else { return }
    if NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier {
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: nil, virtualKey: 12, keyDown: down)
            event?.flags = .maskCommand
            event?.post(tap: .cghidEventTap)
            pause(0.06)
        }
    } else {
        _ = NSRunningApplication(processIdentifier: app.processIdentifier)?.terminate()
    }
    let deadline = hostSeconds() + 4
    while app.isRunning && hostSeconds() < deadline {
        pause(0.08)
    }
    if app.isRunning { app.terminate() }
    app.waitUntilExit()
}

struct MotionReport: Codable {
    let sourceCommit: String
    let clock: String
    let operatingSystem: String
    let scale: CGFloat
    let sizePoints: [Double]
    let reduceMotion: Bool
    let transitions: [Transition]
    let issues: [String]
    let frames: [MotionFrame]
}

@main
struct EmptyMotionReplay {
    @MainActor static func main() async throws {
        let arguments = CommandLine.arguments
        let environment = ProcessInfo.processInfo.environment
        guard arguments.count == 4, let reduced = Bool(arguments[3]), environment["GITHUB_ACTIONS"] == "true",
              environment["RUNNER_ENVIRONMENT"] == "github-hosted",
              let displayID = environment["ARCFORGE_PROBE_DISPLAY_ID"].flatMap(UInt32.init),
              let source = environment["PRODUCT_SOURCE"] else {
            throw ProbeError(description: "Run against a verified package on an isolated hosted Retina display")
        }
        try require(CGPreflightPostEventAccess() && AXIsProcessTrusted(), "Native input is unavailable")
        try require(NSWorkspace.shared.accessibilityDisplayShouldReduceMotion == reduced,
                    "The effective Reduce Motion value did not match the workflow's setting")
        let display = CGDisplayBounds(displayID)
        let displayScale = NSScreen.screens.first {
            ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value == displayID
        }?.backingScaleFactor
        try require(displayScale == 2, "The AppKit window requires measured Retina 2×")

        let size = CGSize(width: 1040, height: 660)
        let output = URL(fileURLWithPath: arguments[2], isDirectory: true)
        let preferences = output.appendingPathComponent("settings", isDirectory: true)
        try FileManager.default.createDirectory(at: preferences, withIntermediateDirectories: true)
        let settings: [String: Any] = [
            "appearance": "light",
            "window": ["width": size.width, "height": size.height],
            "pane_sizes": ["favorites": 220, "inspector": 360],
        ]
        try JSONSerialization.data(withJSONObject: settings).write(to: preferences.appendingPathComponent("settings.json"))
        let app = Process()
        app.executableURL = URL(fileURLWithPath: arguments[1])
        app.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": preferences.path]) { _, new in new }
        try app.run()
        defer { closeApp(app) }
        let (_, windowID, _) = try windowFrame(for: app, size: size, display: display)
        let pid = app.processIdentifier
        let frame = try await waitForStableFrame(windowID, pid: pid, display: display, size: size)
        let ax = AXUIElementCreateApplication(pid)
        guard let value = axValue(ax, "AXMainWindow"), CFGetTypeID(value) == AXUIElementGetTypeID() else {
            throw ProbeError(description: "ArcForge's empty window is unavailable")
        }
        let window = value as! AXUIElement
        let shareable = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        guard let captured = shareable.windows.first(where: { $0.windowID == windowID }) else {
            throw ProbeError(description: "ScreenCaptureKit cannot see the empty ArcForge window")
        }
        let filter = SCContentFilter(desktopIndependentWindow: captured)
        try require(filter.pointPixelScale == 2, "ScreenCaptureKit did not observe 2×")
        let config = SCStreamConfiguration()
        config.width = Int(frame.width * 2)
        config.height = Int(frame.height * 2)
        config.minimumFrameInterval = CMTime(value: 1, timescale: 60)
        config.queueDepth = 5
        config.ignoreShadowsSingleWindow = true
        config.showsCursor = false
        config.pixelFormat = kCVPixelFormatType_32BGRA
        let observer = MotionObserver(scale: 2, size: CGSize(width: config.width, height: config.height))
        let stream = SCStream(filter: filter, configuration: config, delegate: nil)
        try stream.addStreamOutput(observer, type: .screen, sampleHandlerQueue: DispatchQueue(label: "ArcForge pane samples"))
        try capture(output.appendingPathComponent("01-empty-window.png"), frame: frame, window: windowID, pid: pid)
        try await stream.startCapture()
        let readyFrame = try await waitForStableFrame(windowID, pid: pid, display: display, size: size)
        try require(readyFrame == frame, "The window changed geometry during ScreenCaptureKit startup")
        var transitions = [Transition]()
        var issues = [String]()
        defer {
            let report = MotionReport(sourceCommit: source, clock: "macos-host",
                                      operatingSystem: ProcessInfo.processInfo.operatingSystemVersionString,
                                      scale: displayScale ?? 0, sizePoints: [frame.width, frame.height],
                                      reduceMotion: reduced, transitions: transitions, issues: issues, frames: observer.snapshot)
            let encoder = JSONEncoder()
            encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
            if let data = try? encoder.encode(report) { try? data.write(to: output.appendingPathComponent("motion.json")) }
        }
        for _ in 0..<30 {
            if windowOwned(windowID, by: pid, expected: frame), observer.snapshot.last?.paneWidths.allSatisfy({ $0 > 100 }) == true {
                break
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        guard let initial = observer.snapshot.last?.paneWidths,
              (180...260).contains(initial[0]), (300...405).contains(initial[1]) else {
            throw ProbeError(description: "Could not measure both initial dividers: \(observer.snapshot.last?.paneWidths ?? [])")
        }

        for pane in Pane.allCases {
            for opened in [false, true] {
                try require(windowOwned(windowID, by: pid, expected: frame), "ArcForge lost the active window")
                let point = try toolbarPoint(pane, window: window, frame: frame)
                let phase = opened ? "opened" : "closed"
                let step: Transition
                do {
                    step = try await sampleTransition(pane, opened: opened, initial: initial, point: point,
                                                      pid: pid, observer: observer)
                } catch {
                    issues.append("\(pane.control) \(phase) failed after Quartz click: \(error)")
                    try await stream.stopCapture()
                    try await Task.sleep(for: .milliseconds(500))
                    try? capture(output.appendingPathComponent("02-unexpected-window.png"),
                                 frame: frame, window: windowID, pid: pid)
                    throw error
                }
                transitions.append(step)
                let intermediate = Set(step.intermediateWidths).count
                let subject = "\(pane.control) \(phase) with Reduce Motion \(reduced)"
                print("\(subject): \(intermediate) intermediate widths; endpoint \(step.endPoints) points")
                if step.oppositeWidthRangePoints > 1.5 {
                    issues.append("Opposite pane moved during \(subject)")
                }
                if reduced && intermediate > 0 {
                    issues.append("Intermediate widths appeared for \(subject)")
                }
                if !reduced && intermediate < 3 {
                    issues.append("Too few intermediate widths for \(subject)")
                }
            }
        }
        try await stream.stopCapture()
        try await Task.sleep(for: .milliseconds(500))
        try capture(output.appendingPathComponent("02-restored-window.png"), frame: frame, window: windowID, pid: pid)
        // Preserve the comparison even when an animated transition fails the
        // earlier three-intermediate-position gate.
        for issue in issues { print(issue) }
    }
}
