import AppKit
import ApplicationServices
import CoreMedia
import Foundation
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
    let bodyEdge: Double?
    let titleEdge: Double?
}
struct Input: Codable {
    let uptimeSeconds: Double
    let x: Double
    let phase: String
}

final class FrameRecorder: NSObject, SCStreamOutput, @unchecked Sendable {
    private let lock = NSLock()
    private var frames = [Frame]()
    private let widthInPoints: Double

    init(widthInPoints: Double) { self.widthInPoints = widthInPoints }

    var snapshot: [Frame] {
        lock.withLock { frames }
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen,
              let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              let status = attachments.first?[.status] as? Int,
              status == SCFrameStatus.complete.rawValue,
              let buffer = sample.imageBuffer,
              CVPixelBufferLockBaseAddress(buffer, .readOnly) == kCVReturnSuccess else { return }
        let received = Double(DispatchTime.now().uptimeNanoseconds) / 1e9
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let data = CVPixelBufferGetBaseAddress(buffer) else { return }
        let scale = Double(CVPixelBufferGetWidth(buffer)) / widthInPoints
        let stride = CVPixelBufferGetBytesPerRow(buffer)
        let bytes = data.assumingMemoryBound(to: UInt8.self)
        func intensity(_ x: Int, _ y: Int) -> Double {
            let offset = stride * Int((Double(y) * scale).rounded()) + 4 * x
            return Double(Int(bytes[offset]) + Int(bytes[offset + 1]) + Int(bytes[offset + 2])) / 3.0
        }
        func edge(_ range: ClosedRange<Double>, _ rows: [Int]) -> Double? {
            let start = Int((range.lowerBound * scale).rounded())
            let finish = Int((range.upperBound * scale).rounded())
            var best = Double(8)
            var found: Int?
            for x in start...finish {
                let scores = rows.map { y in
                    (intensity(x - 1, y) + intensity(x + 1, y)) / 2 - intensity(x, y)
                }.sorted()
                if scores[1] > best {
                    best = scores[1]
                    found = x + 1
                }
            }
            return found.map { Double($0) / scale }
        }
        let body = edge(166...253, [361, 377, 392, 423])
        let title = edge(166...253, [7, 11, 40, 45])
        let presented = sample.presentationTimeStamp.seconds
        guard presented.isFinite else { return }
        lock.withLock {
            frames.append(Frame(presentationSeconds: presented, receivedSeconds: received, bodyEdge: body, titleEdge: title))
        }
    }
}

struct MotionReport: Codable {
    let appSource: String
    let probeCommit: String
    let controlUpdates: String
    let osVersion: String
    let backingScale: Float
    let displayRefreshRate: Double
    let input: [Input]
    let frames: [Frame]
}

@main
struct Driver {
    @MainActor static func main() async throws {
        let env = ProcessInfo.processInfo.environment
        let args = CommandLine.arguments
        try require(args.count == 3 && env["GITHUB_ACTIONS"] == "true" && env["RUNNER_ENVIRONMENT"] == "github-hosted", "Requires an isolated hosted desktop")
        try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(), "Native desktop permissions unavailable")
        let app = Process()
        let out = URL(fileURLWithPath: args[2], isDirectory: true)
        app.executableURL = URL(fileURLWithPath: args[1])
        app.environment = env.merging(["ARCFORGE_PORTABLE_HOME": out.appendingPathComponent("settings").path]) { _, new in new }
        try app.run()
        defer {
            if app.isRunning {
                app.terminate()
                for _ in 0..<100 where app.isRunning { pause(0.01) }
            }
        }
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
                  let frame = CGRect(dictionaryRepresentation: geometry) else { return nil }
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
        let display = CGDisplayBounds(CGMainDisplayID())
        var size = CGSize(width: min(1120, display.width - 80), height: min(700, display.height - 140))
        var origin = CGPoint(x: display.midX - size.width / 2, y: display.midY - size.height / 2)
        _ = NSRunningApplication(processIdentifier: app.processIdentifier)?.activate()
        try require(AXUIElementSetAttributeValue(nativeWindow, "AXSize" as CFString, AXValueCreate(.cgSize, &size)!) == .success, "Could not size the app window")
        try require(AXUIElementSetAttributeValue(nativeWindow, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!) == .success, "Could not center the app window")
        pause(0.8)
        guard let (id, rect) = window() else { throw ProbeFailure(description: "No visible app window") }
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
        let config = SCStreamConfiguration()
        config.width = Int((rect.width * Double(filter.pointPixelScale)).rounded())
        config.height = Int((rect.height * Double(filter.pointPixelScale)).rounded())
        config.minimumFrameInterval = .zero
        config.queueDepth = 5
        config.showsCursor = false
        config.ignoreShadowsSingleWindow = true
        config.pixelFormat = kCVPixelFormatType_32BGRA
        let recorder = FrameRecorder(widthInPoints: rect.width)
        let stream = SCStream(filter: filter, configuration: config, delegate: nil)
        try stream.addStreamOutput(recorder, type: .screen, sampleHandlerQueue: DispatchQueue(label: "ArcForge divider samples"))
        try await stream.startCapture()
        for _ in 0..<20 {
            if recorder.snapshot.contains(where: { $0.bodyEdge != nil }) { break }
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
        try require(recorder.snapshot.contains(where: { $0.bodyEdge != nil }), "ScreenCaptureKit did not record the starting divider")

        var pointer = CGPoint(x: 230, y: 76)
        try post(.mouseMoved, pointer)
        pause(0.10)
        try post(.leftMouseDown, pointer)
        defer { try? post(.leftMouseUp, pointer, validate: false) }
        pause(0.13)
        var events = [Input]()
        let interval: UInt64 = 8_333_333
        var next = DispatchTime.now()
        for (phase, widths) in [
            ("inward-one", Array(stride(from: 229, through: 174, by: -1))),
            ("outward", Array(175...244)),
            ("inward-two", Array(stride(from: 243, through: 180, by: -1))),
            ("return", Array(181...230))
        ] {
            for x in widths {
                let now = DispatchTime.now()
                if next > now {
                    pause(Double(next.uptimeNanoseconds - now.uptimeNanoseconds) / 1e9)
                }
                pointer.x = Double(x)
                let postedAt = DispatchTime.now()
                events.append(Input(uptimeSeconds: Double(postedAt.uptimeNanoseconds) / 1e9,
                                    x: Double(x), phase: phase))
                try post(.leftMouseDragged, pointer, validate: false)
                // A late wakeup must not turn following moves into a burst.
                next = postedAt + .nanoseconds(Int(interval))
            }
        }
        try post(.leftMouseUp, pointer, validate: false)
        try await Task.sleep(for: .milliseconds(400))
        try await stream.stopCapture()
        let frames = recorder.snapshot
        let report = MotionReport(appSource: env["ARCFORGE_PROBE_SOURCE"] ?? "unknown",
                                  probeCommit: env["GITHUB_SHA"] ?? "unknown",
                                  controlUpdates: env["ARCFORGE_DIVIDER_GEOMETRY_CHANGED_ONLY"] == nil ? "baseline" : "changed-only",
                                  osVersion: ProcessInfo.processInfo.operatingSystemVersionString,
                                  backingScale: filter.pointPixelScale,
                                  displayRefreshRate: CGDisplayCopyDisplayMode(CGMainDisplayID())?.refreshRate ?? 0,
                                  input: events, frames: frames)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        try encoder.encode(report).write(to: out.appendingPathComponent("motion.json"))
        diagnostic(state("after drag"))
        try checkFrame("after drag")
        try require(frames.compactMap(\.bodyEdge).count >= 30, "Too few composed ArcForge frames exposed the divider")
    }
}
