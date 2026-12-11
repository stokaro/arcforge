import AppKit
import ApplicationServices
import CoreImage
import CoreMedia
import Foundation
import ImageIO
import ScreenCaptureKit

struct ProbeFailure: Error, CustomStringConvertible { let description: String }
func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ProbeFailure(description: message) }
}
func pause(_ seconds: Double) { Thread.sleep(forTimeInterval: seconds) }
func diagnostic(_ message: String) {
    FileHandle.standardError.write(Data((message + "\n").utf8))
}

struct Frame: Codable {
    let presentationSeconds: Double
    let receivedSeconds: Double
    let filesBodyEdge: Double?
    let filesHeaderEdge: Double?
    let inspectorBodyEdge: Double?
    let inspectorTabLeadingEdge: Double?
    let inspectorVerticalSeams: [Double]
}
struct Input: Codable {
    let uptimeSeconds: Double
    let x: Double
    let phase: String
    let pane: String
}

struct Callback: Codable {
    let status: Int
    let complete: Bool
    let presentationSeconds: Double?
    let receivedSeconds: Double
    let workSeconds: Double
    let cpuSeconds: Double?
    let bufferLockSeconds: Double?
}

func uptime() -> Double { Double(DispatchTime.now().uptimeNanoseconds) / 1e9 }
func threadCPUTime() -> Double? {
    var time = timespec()
    guard clock_gettime(CLOCK_THREAD_CPUTIME_ID, &time) == 0 else { return nil }
    return Double(time.tv_sec) + Double(time.tv_nsec) / 1e9
}
func bodyRows(height: Int, scale: Double) -> [Double] {
    Array(stride(from: 385.0, through: Double(height) / scale - 28, by: 3))
}
func pixelRow(_ y: Double, scale: Double, height: Int) -> Int {
    min(max(Int((y * scale).rounded()), 0), height - 1)
}

// Keep only the rows the existing detector reads. No CVPixelBuffer is held
// by this mode after returning the sample to the capture stream.
struct RowSample {
    let bytes: Data
    let rowOffsets: [Int: Int]
    let pixelWidth: Int
    let pixelHeight: Int
    let presentation: Double
    let received: Double
}

final class FrameRecorder: NSObject, SCStreamOutput, @unchecked Sendable {
    private let lock = NSLock()
    private var frames = [Frame]()
    private let widthInPoints: Double
    private let evidence: URL
    private let deferAnalysis: Bool
    private var samples = [RowSample]()
    private var callbacks = [Callback]()
    private var droppedSamples = 0
    private var referenceOffsetByPane: [String: Double] = [:]
    private var worstByPane: [String: (gap: Double, buffer: CVPixelBuffer)] = [:]

    init(widthInPoints: Double, evidence: URL, deferAnalysis: Bool) {
        self.widthInPoints = widthInPoints
        self.evidence = evidence
        self.deferAnalysis = deferAnalysis
    }

    var snapshot: [Frame] {
        lock.withLock { frames }
    }
    var callbackSnapshot: [Callback] { lock.withLock { callbacks } }
    var dropped: Int { lock.withLock { droppedSamples } }
    var ready: Bool {
        func hasAllEdges(_ frame: Frame) -> Bool {
            frame.filesBodyEdge != nil && frame.inspectorBodyEdge != nil && frame.inspectorTabLeadingEdge != nil
        }
        if deferAnalysis {
            return lock.withLock { samples.last }.map { hasAllEdges(measure($0)) } ?? false
        }
        return lock.withLock { frames.contains(where: hasAllEdges) }
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen,
              let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              let status = attachments.first?[.status] as? Int else { return }
        let received = uptime()
        let startedCPU = threadCPUTime()
        let presentation = sample.presentationTimeStamp.seconds
        let complete = status == SCFrameStatus.complete.rawValue
        var bufferLockSeconds: Double?
        defer {
            let work = uptime() - received
            let cpu = startedCPU.flatMap { start in threadCPUTime().map { $0 - start } }
            lock.withLock {
                callbacks.append(Callback(status: status, complete: complete,
                                          presentationSeconds: presentation.isFinite ? presentation : nil,
                                          receivedSeconds: received, workSeconds: work,
                                          cpuSeconds: cpu, bufferLockSeconds: bufferLockSeconds))
            }
        }
        guard presentation.isFinite, complete, let buffer = sample.imageBuffer else { return }
        let beforeLock = uptime()
        let lockResult = CVPixelBufferLockBaseAddress(buffer, .readOnly)
        bufferLockSeconds = uptime() - beforeLock
        guard lockResult == kCVReturnSuccess else { return }
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let data = CVPixelBufferGetBaseAddress(buffer) else { return }
        let bytesPerRow = CVPixelBufferGetBytesPerRow(buffer)
        let pixelWidth = CVPixelBufferGetWidth(buffer)
        let pixelHeight = CVPixelBufferGetHeight(buffer)
        let scale = Double(pixelWidth) / widthInPoints
        if deferAnalysis {
            guard lock.withLock({ samples.count < 600 }) else {
                lock.withLock { droppedSamples += 1 }
                return
            }
            let coordinates = bodyRows(height: pixelHeight, scale: scale)
                + [4, 8, 12, 16, 40, 44, 47, 50, 405, 430, 456, 478, 503]
                + Array(stride(from: 52.0, through: 108.0, by: 2))
            let rows = Set(coordinates.map { pixelRow($0, scale: scale, height: pixelHeight) }).sorted()
            let rowSize = pixelWidth * 4
            var packed = Data(count: rows.count * rowSize)
            packed.withUnsafeMutableBytes { destination in
                guard let target = destination.baseAddress else { return }
                for (index, row) in rows.enumerated() {
                    target.advanced(by: index * rowSize).copyMemory(from: data.advanced(by: row * bytesPerRow), byteCount: rowSize)
                }
            }
            let offsets = Dictionary(uniqueKeysWithValues: rows.enumerated().map { ($0.element, $0.offset * rowSize) })
            lock.withLock {
                samples.append(RowSample(bytes: packed, rowOffsets: offsets, pixelWidth: pixelWidth, pixelHeight: pixelHeight,
                                         presentation: presentation, received: received))
            }
            return
        }
        let frame = measure(pixelWidth: pixelWidth, pixelHeight: pixelHeight, presentation: presentation, received: received) { x, y in
            let offset = bytesPerRow * pixelRow(y, scale: scale, height: pixelHeight) + 4 * x
            let bytes = data.assumingMemoryBound(to: UInt8.self)
            return (Int(bytes[offset]), Int(bytes[offset + 1]), Int(bytes[offset + 2]))
        }
        lock.withLock { frames.append(frame) }
        retainLargestGap(frame, buffer: buffer)
    }

    func finishDeferredAnalysis() {
        let captured = lock.withLock {
            let taken = samples
            samples = []
            return taken
        }
        let measured = captured.map { measure($0) }
        lock.withLock { frames.append(contentsOf: measured) }
    }

    private func measure(_ sample: RowSample) -> Frame {
        let scale = Double(sample.pixelWidth) / widthInPoints
        return sample.bytes.withUnsafeBytes { bytes in
            let data = bytes.bindMemory(to: UInt8.self)
            return measure(pixelWidth: sample.pixelWidth, pixelHeight: sample.pixelHeight,
                           presentation: sample.presentation, received: sample.received) { x, y in
                let row = pixelRow(y, scale: scale, height: sample.pixelHeight)
                let offset = sample.rowOffsets[row]! + 4 * x
                return (Int(data[offset]), Int(data[offset + 1]), Int(data[offset + 2]))
            }
        }
    }

    private func measure(pixelWidth: Int, pixelHeight: Int, presentation: Double, received: Double,
                         color: (Int, Double) -> (blue: Int, green: Int, red: Int)) -> Frame {
        let scale = Double(pixelWidth) / widthInPoints
        func intensity(_ x: Int, _ y: Double) -> Double {
            let c = color(x, y)
            return Double(c.blue + c.green + c.red) / 3.0
        }
        func pixels(_ lower: Double, _ upper: Double) -> ClosedRange<Int> {
            let first = min(max(Int((lower * scale).rounded()), 2), pixelWidth - 3)
            let last = min(max(Int((upper * scale).rounded()), first), pixelWidth - 3)
            return first...last
        }
        let files = pixels(158, 310)
        let inspector = pixels(widthInPoints - 465, widthInPoints - 282)
        let bodyRows = bodyRows(height: pixelHeight, scale: scale)
        func hasStripes(_ x: Int) -> Bool {
            guard !bodyRows.isEmpty else { return false }
            let values = bodyRows.map { intensity(x, $0) }.sorted()
            return values[values.count * 3 / 4] - values[values.count / 4] > 4
        }
        // Continuation rows in the archive have alternating backgrounds. Work
        // outward from inside the archive, past its small horizontal inset.
        func archiveEdge(_ path: [Int]) -> Double? {
            var sawRows = false
            var emptyPixels = 0
            for x in path {
                if hasStripes(x) {
                    sawRows = true
                    emptyPixels = 0
                } else if sawRows {
                    emptyPixels += 1
                    if emptyPixels == max(3, Int(scale * 3)) {
                        let direction = (path.first ?? 0) < (path.last ?? 0) ? 1 : -1
                        return Double(x - direction * (emptyPixels - 1)) / scale
                    }
                }
            }
            return nil
        }
        func seams(_ band: ClosedRange<Int>, rows: [Double], threshold: Double) -> [Double] {
            let delta = max(1, Int(scale.rounded()))
            let edges = band.compactMap { x -> (Int, Double)? in
                let scores = rows.map { y in
                    abs(intensity(max(0, x - delta), y) - intensity(min(pixelWidth - 1, x + delta), y))
                }.sorted()
                let score = scores[scores.count / 2]
                return score > threshold ? (x, score) : nil
            }
            var peaks: [(Int, Double)] = []
            for edge in edges.sorted(by: { $0.1 > $1.1 }) {
                if peaks.allSatisfy({ abs($0.0 - edge.0) > max(3, Int(3 * scale)) }) {
                    peaks.append(edge)
                }
            }
            return peaks.prefix(5).map { Double($0.0) / scale }
        }
        func filesHeaderHairline() -> Double? {
            // The Retina divider is one darker backing pixel. Measuring a
            // difference across it can miss it and find the toolbar icon.
            let rows = [4.0, 8, 12, 16, 40, 44, 47, 50]
            let peak = files.map { x -> (x: Int, score: Double) in
                let contrasts = rows.map { y in
                    min(intensity(x - 1, y), intensity(x + 1, y)) - intensity(x, y)
                }.sorted()
                return (x, contrasts[contrasts.count / 2])
            }.max { $0.score < $1.score }
            guard let peak, peak.score > 5 else { return nil }
            return Double(peak.x) / scale
        }
        func inspectorTab() -> Double? {
            // Count filled blue runs wide enough for the native selected
            // segment. The toolbar's blue circular button is much narrower.
            for y in stride(from: 52.0, through: 108.0, by: 2) {
                var start: Int?
                for x in pixels(widthInPoints - 500, widthInPoints - 75) {
                    let c = color(x, y)
                    if c.blue - c.red > 100 && c.green - c.red > 35 {
                        start = start ?? x
                        if let start, Double(x - start) / scale >= 68 {
                            return Double(start) / scale
                        }
                    } else {
                        start = nil
                    }
                }
            }
            return nil
        }
        let filesBody = archiveEdge(Array(files.reversed()))
        let inspectorBody = archiveEdge(Array(inspector))
        let filesHeader = filesHeaderHairline()
        let tabs = inspectorTab()
        let material = seams(inspector, rows: [405, 430, 456, 478, 503], threshold: 9)
        return Frame(presentationSeconds: presentation, receivedSeconds: received,
                     filesBodyEdge: filesBody, filesHeaderEdge: filesHeader,
                     inspectorBodyEdge: inspectorBody, inspectorTabLeadingEdge: tabs,
                     inspectorVerticalSeams: material)
    }

    private func retainLargestGap(_ frame: Frame, buffer: CVPixelBuffer) {
        // Preserve the actual window image of the most extreme measured
        // disagreement for visual inspection of both the detector and UI.
        for (pane, delta) in [("files", frame.filesHeaderEdge.flatMap { h in frame.filesBodyEdge.map { h - $0 } }),
                              ("inspector", frame.inspectorTabLeadingEdge.flatMap { t in frame.inspectorBodyEdge.map { t - $0 } })] {
            lock.withLock {
                if let delta {
                    let reference = referenceOffsetByPane[pane] ?? delta
                    referenceOffsetByPane[pane] = reference
                    let skew = abs(delta - reference)
                    if worstByPane[pane].map({ skew > $0.gap }) ?? true {
                        worstByPane[pane] = (skew, buffer)
                    }
                }
            }
        }
    }

    func saveObservedExtremes() {
        let context = CIContext()
        for (pane, result) in lock.withLock({ worstByPane }) {
            let source = CIImage(cvPixelBuffer: result.buffer)
            guard let image = context.createCGImage(source, from: source.extent),
                  let destination = CGImageDestinationCreateWithURL(
                    evidence.appendingPathComponent("\(pane)-largest-observed-gap.png") as CFURL,
                    "public.png" as CFString, 1, nil) else { continue }
            CGImageDestinationAddImage(destination, image, nil)
            _ = CGImageDestinationFinalize(destination)
        }
    }
}

struct MotionReport: Codable {
    let appSource: String
    let osVersion: String
    let backingScale: Float
    let displayRefreshRate: Double
    let reduceMotion: Bool
    let windowWidth: Double
    let windowHeight: Double
    let observer: String
    let observerDroppedSamples: Int
    let observerCallbacks: [Callback]
    let input: [Input]
    let frames: [Frame]
}

@main
struct Driver {
    @MainActor static func main() async {
        do {
            try await run()
        } catch {
            FileHandle.standardError.write(Data("\(error)\n".utf8))
            exit(EXIT_FAILURE)
        }
    }

    @MainActor static func run() async throws {
        let env = ProcessInfo.processInfo.environment
        let args = CommandLine.arguments
        try require(args.count == 4 && env["GITHUB_ACTIONS"] == "true" && env["RUNNER_ENVIRONMENT"] == "github-hosted", "Run on the hosted replay with its verified package")
        try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(), "Native desktop permissions unavailable")
        let app = Process()
        let out = URL(fileURLWithPath: args[2], isDirectory: true)
        app.executableURL = URL(fileURLWithPath: args[1])
        let archive = URL(fileURLWithPath: args[3])
        app.arguments = [archive.path]
        app.environment = env.merging(["ARCFORGE_PORTABLE_HOME": out.appendingPathComponent("settings").path]) { _, new in new }
        try app.run()
        defer { if app.isRunning { app.terminate() } }
        func windowEntries(_ id: CGWindowID?) -> [[String: Any]] {
            let options: CGWindowListOption = id == nil
                ? [.optionOnScreenOnly, .excludeDesktopElements] : [.optionIncludingWindow]
            let windows = CGWindowListCopyWindowInfo(options, id ?? kCGNullWindowID) as? [[String: Any]] ?? []
            return windows.filter {
                ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == app.processIdentifier
            }
        }
        func window(_ id: CGWindowID? = nil) -> (CGWindowID, CGRect)? {
            let owned = windowEntries(id).filter {
                ($0[kCGWindowLayer as String] as? NSNumber)?.intValue == 0
                && (id == nil || ($0[kCGWindowNumber as String] as? NSNumber)?.uint32Value == id)
            }
            guard owned.count == 1, let info = owned.first,
                  let id = (info[kCGWindowNumber as String] as? NSNumber)?.uint32Value,
                  let geometry = info[kCGWindowBounds as String] as? NSDictionary,
                  let frame = CGRect(dictionaryRepresentation: geometry),
                  (info[kCGWindowName as String] as? String)?.contains(archive.lastPathComponent) == true else { return nil }
            return (id, frame)
        }
        let target = AXUIElementCreateApplication(app.processIdentifier)
        var ax: CFTypeRef?
        for _ in 0..<90 {
            if AXUIElementCopyAttributeValue(target, "AXMainWindow" as CFString, &ax) == .success && window() != nil { break }
            pause(0.10)
        }
        guard let ax, CFGetTypeID(ax) == AXUIElementGetTypeID() else { throw ProbeFailure(description: "The app did not create its main window") }
        let nativeWindow = ax as! AXUIElement
        guard let displayID = env["ARCFORGE_PROBE_DISPLAY_ID"].flatMap(UInt32.init),
              CGDisplayIsActive(displayID) != 0,
              let screen = NSScreen.screens.first(where: {
                  ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value == displayID
              }), screen.backingScaleFactor == 2 else {
            throw ProbeFailure(description: "The active 2× AppKit display is unavailable")
        }
        let display = CGDisplayBounds(displayID)
        var size = CGSize(width: 994, height: 676)
        var origin = CGPoint(x: display.midX - size.width / 2, y: display.midY - size.height / 2)
        _ = NSRunningApplication(processIdentifier: app.processIdentifier)?.activate()
        try require(AXUIElementSetAttributeValue(nativeWindow, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!) == .success, "Could not center the app window")
        try await Task.sleep(for: .milliseconds(500))
        try require(AXUIElementSetAttributeValue(nativeWindow, "AXSize" as CFString, AXValueCreate(.cgSize, &size)!) == .success, "Could not size the app window")
        pause(0.8)
        guard let (id, rect) = window(), display.contains(rect),
              rect.size == size else { throw ProbeFailure(description: "The verified app window did not move to the Retina display") }
        func state(_ label: String) -> String {
            let front = NSWorkspace.shared.frontmostApplication
            let onScreen = windowEntries(nil).map {
                "\($0[kCGWindowNumber as String] ?? 0):layer\($0[kCGWindowLayer as String] ?? "?")"
            }.joined(separator: ",")
            return "\(label): ArcForge pid \(app.processIdentifier), foreground pid \(front?.processIdentifier ?? 0) (\(front?.bundleIdentifier ?? "unavailable")), on-screen windows [\(onScreen)], verified window \(window(id)?.0 ?? 0), expected window \(id)"
        }
        func checkFrame(_ phase: String) throws {
            try require(window(id)?.0 == id && NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier, state(phase))
        }
        func post(_ type: CGEventType, _ local: CGPoint, validate: Bool = true) throws {
            if type == .leftMouseDragged {
                try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
                            "ArcForge lost the foreground during the divider drag")
            }
            if validate {
                try checkFrame("before pointer event \(type.rawValue)")
                try require(window(id)?.1 == rect, "The verified ArcForge window moved during the divider drag")
            }
            let point = CGPoint(x: rect.minX + local.x, y: rect.minY + local.y)
            try require(rect.contains(point) && display.contains(point), "Pointer location escaped the probe window")
            if type == .leftMouseDown {
                var hit: AXUIElement?
                var pid: pid_t = 0
                try require(AXUIElementCopyElementAtPosition(AXUIElementCreateSystemWide(), Float(point.x), Float(point.y), &hit) == .success && hit != nil && AXUIElementGetPid(hit!, &pid) == .success && pid == app.processIdentifier, "ArcForge did not own the divider input point")
            }
            guard let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left) else {
                throw ProbeFailure(description: "Could not make a Quartz pointer event")
            }
            event.flags = []
            event.setIntegerValueField(.mouseEventClickState, value: 1)
            event.post(tap: .cghidEventTap)
        }

        diagnostic(state("before capture setup"))
        let shareable = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        guard let capturedWindow = shareable.windows.first(where: { $0.windowID == id }) else {
            throw ProbeFailure(description: "ScreenCaptureKit cannot see the ArcForge probe window")
        }
        let filter = SCContentFilter(desktopIndependentWindow: capturedWindow)
        try require(filter.pointPixelScale == 2, "ScreenCaptureKit must capture this window at 2×")
        let config = SCStreamConfiguration()
        config.width = Int((rect.width * Double(filter.pointPixelScale)).rounded())
        config.height = Int((rect.height * Double(filter.pointPixelScale)).rounded())
        config.minimumFrameInterval = .zero
        config.queueDepth = 5
        config.showsCursor = false
        config.ignoreShadowsSingleWindow = true
        config.pixelFormat = kCVPixelFormatType_32BGRA
        let deferred = env["ARCFORGE_PROBE_OBSERVER"] == "deferred"
        let recorder = FrameRecorder(widthInPoints: rect.width, evidence: out, deferAnalysis: deferred)
        let stream = SCStream(filter: filter, configuration: config, delegate: nil)
        let sampleQueue = DispatchQueue(label: "ArcForge divider samples")
        try stream.addStreamOutput(recorder, type: .screen, sampleHandlerQueue: sampleQueue)
        try await stream.startCapture()
        for _ in 0..<20 {
            if recorder.ready { break }
            try await Task.sleep(for: .milliseconds(50))
        }
        diagnostic(state("after capture start"))
        _ = AXUIElementPerformAction(nativeWindow, kAXRaiseAction as CFString)
        _ = NSRunningApplication(processIdentifier: app.processIdentifier)?.activate()
        try await Task.sleep(for: .milliseconds(100))
        if NSWorkspace.shared.frontmostApplication?.processIdentifier != app.processIdentifier {
            // The only click used to activate the window is over owned,
            // empty archive content in the isolated hosted desktop.
            let focus = CGPoint(x: rect.width / 2, y: 145)
            try post(.leftMouseDown, focus, validate: false)
            try post(.leftMouseUp, focus, validate: false)
        }
        for _ in 0..<30 {
            if window(id)?.0 == id && NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier { break }
            try await Task.sleep(for: .milliseconds(100))
        }
        diagnostic(state("before drag"))
        try checkFrame("before drag")
        try require(recorder.ready, "ScreenCaptureKit did not record the loaded window")

        var events = [Input]()
        for (pane, start, travel) in [("files", 220.0, -56.0), ("inspector", rect.width - 360, 65.0)] {
            var pointer = CGPoint(x: start, y: 210)
            try post(.mouseMoved, pointer)
            try await Task.sleep(for: .milliseconds(130))
            try post(.leftMouseDown, pointer)
            do {
                defer { try? post(.leftMouseUp, pointer, validate: false) }
                try await Task.sleep(for: .milliseconds(90))
                let interval = DispatchTimeInterval.nanoseconds(8_333_333)
                var next = DispatchTime.now()
                let inward = travel
                let outward = -travel * 0.9
                for (phase, first, last) in [("inward", 0.0, inward), ("outward", inward, outward),
                                             ("return-inward", outward, inward), ("return", inward, 0.0)] {
                    for step in 1...31 {
                        let now = DispatchTime.now()
                        if next > now {
                            pause(Double(next.uptimeNanoseconds - now.uptimeNanoseconds) / 1e9)
                        }
                        pointer.x = start + first + (last - first) * Double(step) / 31.0
                        let postedAt = DispatchTime.now()
                        events.append(Input(uptimeSeconds: Double(postedAt.uptimeNanoseconds) / 1e9,
                                            x: pointer.x, phase: phase, pane: pane))
                        try post(.leftMouseDragged, pointer, validate: false)
                        next = postedAt + interval
                    }
                }
            }
            try await Task.sleep(for: .milliseconds(350))
        }
        try await stream.stopCapture()
        // Drain callbacks enqueued before stop before analyzing their row data.
        sampleQueue.sync {}
        recorder.finishDeferredAnalysis()
        recorder.saveObservedExtremes()
        let frames = recorder.snapshot
        let report = MotionReport(appSource: env["ARCFORGE_PROBE_SOURCE"] ?? "unknown",
                                  osVersion: ProcessInfo.processInfo.operatingSystemVersionString,
                                  backingScale: filter.pointPixelScale,
                                  displayRefreshRate: CGDisplayCopyDisplayMode(displayID)?.refreshRate ?? 0,
                                  reduceMotion: NSWorkspace.shared.accessibilityDisplayShouldReduceMotion,
                                  windowWidth: rect.width, windowHeight: rect.height,
                                  observer: deferred ? "deferred" : "inline",
                                  observerDroppedSamples: recorder.dropped,
                                  observerCallbacks: recorder.callbackSnapshot,
                                  input: events, frames: frames)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        try encoder.encode(report).write(to: out.appendingPathComponent("motion.json"))
        try require(recorder.dropped == 0, "The deferred observer exceeded its frame storage budget")
        diagnostic(state("after drag"))
        try checkFrame("after drag")
        if env["ARCFORGE_PROBE_AUXILIARY_WINDOWS"] == "1" {
            try await exerciseAuxiliaryWindows(app: app, mainWindow: id, output: out)
        }
        for (pane, edge) in [("files", \Frame.filesBodyEdge), ("inspector", \Frame.inspectorBodyEdge)] {
            let inputs = events.filter { $0.pane == pane }
            guard let start = inputs.first?.uptimeSeconds, let end = inputs.last?.uptimeSeconds else {
                throw ProbeFailure(description: "No recorded input for the \(pane) divider")
            }
            let samples = frames.filter { (start...end).contains($0.presentationSeconds) }
                .compactMap { $0[keyPath: edge] }
            try require(samples.count >= 30, "Too few composed ArcForge frames exposed the \(pane) divider")
            try require((samples.max() ?? 0) - (samples.min() ?? 0) > 30, "The \(pane) divider did not visibly resize")
        }
        let pairedFiles = frames.filter { $0.filesHeaderEdge != nil && $0.filesBodyEdge != nil }
        try require(pairedFiles.count >= 30, "Too few composed frames show the Files toolbar hairline and archive edge")
    }
}

// Exercise the real key equivalents and inspect the focused native windows
// after the motion trace. This also exposes any loss of Preview accessibility.
@MainActor
func exerciseAuxiliaryWindows(app: Process, mainWindow: CGWindowID, output: URL) async throws {
    let target = AXUIElementCreateApplication(app.processIdentifier)
    func key(_ code: CGKeyCode, modifiers: CGEventFlags = []) async throws {
        try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
                    "ArcForge is not the foreground owner for keyboard input")
        for down in [true, false] {
            guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else {
                throw ProbeFailure(description: "Could not make a Quartz keyboard event")
            }
            event.flags = modifiers
            event.post(tap: .cghidEventTap)
            if down { try await Task.sleep(for: .milliseconds(45)) }
        }
        try await Task.sleep(for: .milliseconds(190))
    }
    func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
        var object: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, name as CFString, &object) == .success else { return nil }
        return object
    }
    func visibleWindows() -> [(id: CGWindowID, title: String)] {
        let values = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
            as? [[String: Any]] ?? []
        return values.compactMap { info in
            guard (info[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == app.processIdentifier,
                  let id = (info[kCGWindowNumber as String] as? NSNumber)?.uint32Value,
                  let title = info[kCGWindowName as String] as? String else { return nil }
            return (id, title)
        }
    }
    func waitForWindow(_ matches: (String) -> Bool) async throws -> (CGWindowID, String) {
        for _ in 0..<90 {
            if let window = visibleWindows().first(where: { $0.id != mainWindow && matches($0.title) }) {
                return (window.id, window.title)
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw ProbeFailure(description: "Expected ArcForge child window did not appear. Owned titles: \(visibleWindows().map(\.title))")
    }
    func focusedTitle() -> String? {
        guard let focused = attribute(target, "AXFocusedWindow"), CFGetTypeID(focused) == AXUIElementGetTypeID() else {
            return nil
        }
        return attribute(focused as! AXUIElement, "AXTitle") as? String
    }
    func waitForArchive() async throws {
        for _ in 0..<90 {
            if visibleWindows().contains(where: { $0.id == mainWindow }),
               focusedTitle()?.contains("workspace-demo.zip") == true { return }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw ProbeFailure(description: "Keyboard focus did not return to the archive")
    }
    func capture(_ id: CGWindowID, into name: String) throws {
        let tool = Process()
        tool.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        tool.arguments = ["-x", "-o", "-l", String(id), output.appendingPathComponent(name).path]
        try tool.run()
        tool.waitUntilExit()
        try require(tool.terminationStatus == 0, "Could not capture \(name)")
    }
    func subtree(_ element: AXUIElement, depth: Int) -> [AXUIElement] {
        guard depth > 0 else { return [] }
        let children = attribute(element, "AXChildren") as? [AXUIElement] ?? []
        return [element] + children.prefix(100).flatMap { subtree($0, depth: depth - 1) }
    }
    func words(_ element: AXUIElement) -> [String] {
        ["AXTitle", "AXDescription", "AXValue"].compactMap { attribute(element, $0) as? String }
    }
    func selected(_ element: AXUIElement) -> Bool {
        ["AXValue", "AXSelected"].contains { name in
            (attribute(element, name) as? NSNumber)?.boolValue == true
        }
    }
    func waitForControls(_ titles: [String], in title: String) async throws -> [AXUIElement] {
        var labels: [String] = []
        for _ in 0..<45 {
            if let focused = attribute(target, "AXFocusedWindow"),
               CFGetTypeID(focused) == AXUIElementGetTypeID(), focusedTitle() == title {
                let tree = subtree(focused as! AXUIElement, depth: 14)
                labels = tree.flatMap(words)
                if titles.allSatisfy(labels.contains) { return tree }
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        throw ProbeFailure(description: "Missing accessible controls \(titles) in \(title). AX labels: \(labels.prefix(18))")
    }

    try await key(43, modifiers: .maskCommand)  // Cmd+comma
    // The title is the name of the page that is open.
    let settings = try await waitForWindow { $0 == "General" }
    let settingsFocus = focusedTitle() == settings.1
    try capture(settings.0, into: "native-settings.png")
    try await key(53)  // Escape
    try await waitForArchive()
    for _ in 0..<4 { try await key(125) }  // Down through Data, Documents, Photos, README
    try await key(49)  // Space opens the detached preview
    let preview = try await waitForWindow { $0.contains("README.txt") && $0.contains("Preview") }
    try await Task.sleep(for: .milliseconds(240))
    try capture(preview.0, into: "detached-preview.png")
    let previewFocus = focusedTitle() == preview.1
    let tabs = ["Text (UTF-8)", "Hex"]
    let textTree = try await waitForControls(tabs, in: preview.1)
    guard let hex = textTree.first(where: { words($0).contains("Hex") }) else {
        throw ProbeFailure(description: "The Hex control is missing from the Preview tree")
    }
    try require(!selected(hex), "Preview did not start in text view")
    try require(AXUIElementPerformAction(hex, kAXPressAction as CFString) == .success,
                "The Hex accessibility action was rejected")
    var hexActivated = false
    for _ in 0..<40 {
        if selected(hex) {
            hexActivated = true
            break
        }
        try await Task.sleep(for: .milliseconds(75))
    }
    try require(hexActivated, "AXPress did not activate Hex")
    try capture(preview.0, into: "detached-preview-hex.png")
    try await key(53)
    try await waitForArchive()
    guard let archiveTitle = focusedTitle() else {
        throw ProbeFailure(description: "The archive title is missing after closing Preview")
    }
    _ = try await waitForControls(["README.txt"], in: archiveTitle)
    try await key(49)
    let reopened = try await waitForWindow { $0 == preview.1 }
    _ = try await waitForControls(tabs, in: reopened.1)
    try await key(53)
    try await waitForArchive()
    let report: [String: Any] = [
        "settingsFocused": settingsFocus,
        "previewFocused": previewFocus,
        "previewExposesTabs": true,
        "previewHexActivated": hexActivated,
        "archiveControlsRetained": true,
        "reopenedPreviewExposesTabs": true,
        "archiveFocusRestored": true,
    ]
    let data = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    try data.write(to: output.appendingPathComponent("auxiliary-windows.json"))
    try require(settingsFocus && previewFocus, "The child window did not take keyboard focus")
}
