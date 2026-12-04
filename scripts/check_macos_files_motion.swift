import AppKit
import ApplicationServices
import CoreMedia
import Foundation
import ImageIO
import ScreenCaptureKit
import UniformTypeIdentifiers

struct ProbeFailure: Error, CustomStringConvertible {
    let description: String
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ProbeFailure(description: message) }
}

struct CapturedFrame {
    let width: Int
    let height: Int
    let stride: Int
    let bytes: Data
    let edge: Double

    func save(_ path: URL) throws {
        guard
            let provider = CGDataProvider(data: bytes as CFData),
            let colorSpace = CGColorSpace(name: CGColorSpace.sRGB),
            let image = CGImage(
                width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: stride,
                space: colorSpace,
                bitmapInfo: CGBitmapInfo.byteOrder32Little.union(CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipFirst.rawValue)),
                provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent
            ),
            let destination = CGImageDestinationCreateWithURL(path as CFURL, UTType.png.identifier as CFString, 1, nil)
        else { throw ProbeFailure(description: "Could not encode the captured window frame") }
        CGImageDestinationAddImage(destination, image, nil)
        try require(CGImageDestinationFinalize(destination), "Could not write the captured window frame")
    }
}

final class FrameRecorder: NSObject, SCStreamOutput, @unchecked Sendable {
    enum Phase { case initiallyOpen, closing, reopening }
    private let lock = NSLock()
    private let widthInPoints: Double
    private var phase = Phase.initiallyOpen
    private var open: CapturedFrame?
    private var intermediate: CapturedFrame?
    private var afterClose = false
    private var afterReopen = false
    private var closingEdges = [Double]()

    init(widthInPoints: Double) { self.widthInPoints = widthInPoints }
    func begin(_ phase: Phase) { lock.withLock { self.phase = phase } }
    var evidence: (CapturedFrame?, CapturedFrame?, Bool, Bool, [Double]) {
        lock.withLock { (open, intermediate, afterClose, afterReopen, closingEdges) }
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen,
              let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              attachments.first?[.status] as? Int == SCFrameStatus.complete.rawValue,
              let buffer = sample.imageBuffer,
              CVPixelBufferLockBaseAddress(buffer, .readOnly) == kCVReturnSuccess else { return }
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let data = CVPixelBufferGetBaseAddress(buffer) else { return }
        let width = CVPixelBufferGetWidth(buffer)
        let height = CVPixelBufferGetHeight(buffer)
        let stride = CVPixelBufferGetBytesPerRow(buffer)
        let scale = Double(width) / widthInPoints
        let pixels = data.assumingMemoryBound(to: UInt8.self)
        func intensity(_ x: Int, _ y: Int) -> Double {
            let offset = stride * Int((Double(y) * scale).rounded()) + 4 * x
            return Double(Int(pixels[offset]) + Int(pixels[offset + 1]) + Int(pixels[offset + 2])) / 3.0
        }
        let rows = [355, 372, 392, 423]
        guard Int(424 * scale) < height else { return }
        var best = Double(8)
        var edge: Double?
        for x in Int(70 * scale)...Int(246 * scale) {
            let contrast = rows.map { y in
                (intensity(x - 1, y) + intensity(x + 1, y)) / 2 - intensity(x, y)
            }.sorted()
            if contrast[1] > best {
                best = contrast[1]
                edge = Double(x + 1) / scale
            }
        }
        func frame(at edge: Double) -> CapturedFrame {
            CapturedFrame(width: width, height: height, stride: stride,
                          bytes: Data(bytes: data, count: stride * height), edge: edge)
        }
        lock.withLock {
            switch phase {
            case .initiallyOpen:
                if let edge, (192...242).contains(edge) { open = frame(at: edge) }
            case .closing:
                if let edge {
                    if closingEdges.last != edge { closingEdges.append(edge) }
                    if (81...161).contains(edge),
                       abs(edge - 124) < (intermediate.map { abs($0.edge - 124) } ?? .infinity) {
                        intermediate = frame(at: edge)
                    }
                } else if intermediate != nil {
                    afterClose = true
                }
            case .reopening:
                if let edge, let open, abs(edge - open.edge) <= 1 { afterReopen = true }
            }
        }
    }
}

struct MotionReport: Encodable {
    let sourceCommit: String
    let osVersion: String
    let backingScale: Float
    let windowPixels: [Int]
    let openDivider: Double
    let capturedDivider: Double
    let closingDividers: [Double]
    let widthRecovered: Bool
}

@main
struct Driver {
    @MainActor static func main() async throws {
        let env = ProcessInfo.processInfo.environment
        let args = CommandLine.arguments
        try require(args.count == 4 && env["GITHUB_ACTIONS"] == "true" && env["RUNNER_ENVIRONMENT"] == "github-hosted",
                    "Requires an isolated hosted desktop")
        try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
                    "Native desktop permissions unavailable")
        try require(!NSWorkspace.shared.accessibilityDisplayShouldReduceMotion, "The runner requests reduced motion")
        let out = URL(fileURLWithPath: args[2], isDirectory: true)
        let app = Process()
        app.executableURL = URL(fileURLWithPath: args[1])
        app.environment = env.merging(["ARCFORGE_PORTABLE_HOME": out.appendingPathComponent("settings").path]) { _, new in new }
        try app.run()
        defer { if app.isRunning { app.terminate() } }

        func wait(_ message: String, _ predicate: () -> Bool) async throws {
            for _ in 0..<90 {
                if predicate() { return }
                try await Task.sleep(for: .milliseconds(100))
            }
            throw ProbeFailure(description: message)
        }
        let processAX = AXUIElementCreateApplication(app.processIdentifier)
        var nativeWindow: CFTypeRef?
        try await wait("Could not locate the main AppKit window") {
            AXUIElementCopyAttributeValue(processAX, "AXMainWindow" as CFString, &nativeWindow) == .success
                && nativeWindow != nil
        }
        guard let nativeWindow, CFGetTypeID(nativeWindow) == AXUIElementGetTypeID() else {
            throw ProbeFailure(description: "The main window is unavailable to accessibility")
        }
        let targetWindow = nativeWindow as! AXUIElement
        let display = CGDisplayBounds(CGMainDisplayID())
        var size = CGSize(width: min(1120, display.width - 80), height: min(700, display.height - 100))
        var origin = CGPoint(x: display.midX - size.width / 2, y: display.midY - size.height / 2)
        try require(size.height >= 480, "The hosted display is too small")
        try require(AXUIElementSetAttributeValue(targetWindow, "AXSize" as CFString, AXValueCreate(.cgSize, &size)!) == .success,
                    "Could not set the AppKit window size")
        try require(AXUIElementSetAttributeValue(targetWindow, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!) == .success,
                    "Could not center the AppKit window")

        let shareable = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        let windows = shareable.windows.filter { $0.owningApplication?.processID == app.processIdentifier && $0.windowLayer == 0 }
        guard windows.count == 1, let window = windows.first, window.frame.height >= 480 else {
            throw ProbeFailure(description: "ScreenCaptureKit cannot see exactly one ArcForge workspace")
        }
        let filter = SCContentFilter(desktopIndependentWindow: window)
        let config = SCStreamConfiguration()
        config.width = Int((window.frame.width * Double(filter.pointPixelScale)).rounded())
        config.height = Int((window.frame.height * Double(filter.pointPixelScale)).rounded())
        config.minimumFrameInterval = CMTime(value: 1, timescale: 120)
        config.queueDepth = 5
        config.showsCursor = false
        config.ignoreShadowsSingleWindow = true
        config.pixelFormat = kCVPixelFormatType_32BGRA
        config.colorSpaceName = CGColorSpace.sRGB
        let recorder = FrameRecorder(widthInPoints: window.frame.width)
        let stream = SCStream(filter: filter, configuration: config, delegate: nil)
        try stream.addStreamOutput(recorder, type: .screen, sampleHandlerQueue: DispatchQueue(label: "ArcForge Files motion"))
        try await stream.startCapture()
        _ = NSRunningApplication(processIdentifier: app.processIdentifier)?.activate()

        func toggle() throws {
            try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
                        "The verified ArcForge app lost focus")
            for down in [true, false] {
                guard let event = CGEvent(keyboardEventSource: nil, virtualKey: 11, keyDown: down) else {
                    throw ProbeFailure(description: "Could not create the Command+B event")
                }
                event.flags = .maskCommand
                event.post(tap: .cghidEventTap)
            }
        }
        try await wait("The initial Files divider or foreground window did not settle") {
            recorder.evidence.0 != nil && NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier
        }
        try await Task.sleep(for: .milliseconds(300))
        recorder.begin(.closing)
        try toggle()
        try await wait("Files did not close through a visible intermediate frame") { recorder.evidence.2 }
        // The last part of the closing divider is outside the sampling range.
        // Let that portion settle before testing the separate reopen command.
        try await Task.sleep(for: .milliseconds(300))
        recorder.begin(.reopening)
        try toggle()
        try await wait("Files did not recover its initial width") { recorder.evidence.3 }
        try await stream.stopCapture()
        let (open, closing, _, restored, edges) = recorder.evidence
        guard let open, let closing else { throw ProbeFailure(description: "Files capture is incomplete") }
        try open.save(out.appendingPathComponent("01-open.png"))
        try closing.save(out.appendingPathComponent("02-closing.png"))
        let report = MotionReport(sourceCommit: args[3], osVersion: ProcessInfo.processInfo.operatingSystemVersionString,
                                  backingScale: filter.pointPixelScale, windowPixels: [open.width, open.height],
                                  openDivider: open.edge, capturedDivider: closing.edge,
                                  closingDividers: edges, widthRecovered: restored)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        try encoder.encode(report).write(to: out.appendingPathComponent("motion.json"))
        try require(Set(edges).count >= 4, "Too few distinct animated divider positions")
    }
}
