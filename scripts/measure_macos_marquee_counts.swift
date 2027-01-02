// Streams the ArcForge window during a held marquee and reads, frame by
// frame, the count of the Inspector and the count of the path bar (#1216).
// It moves the pointer, so run it only in a disposable Mac:
//
//   python3 scripts/generate_ui_fixture.py marquee-demo.zip --long-outline 200
//   python3 scripts/macos_test_vm.py run 27 --put ARCFORGE --put marquee-demo.zip \
//     --put scripts/measure_macos_marquee_counts.swift --get out -- \
//     'swiftc -O measure_macos_marquee_counts.swift -o counts &&
//      ./counts "$PWD/ARCFORGE" "$PWD/marquee-demo.zip" "$PWD/out"'
//
// out/counts.tsv has a line for each frame; its last column is how far the
// path bar is ahead.
import AppKit
import ApplicationServices
import CoreMedia
import ScreenCaptureKit
import Vision

func fail(_ text: String) -> Never { print("FAIL \(text)"); exit(1) }
func pause(_ s: Double) { RunLoop.main.run(until: Date().addingTimeInterval(s)) }

final class Sink: NSObject, SCStreamOutput {
    struct Frame { var time: Double; var image: CGImage }
    var frames: [Frame] = []
    let lock = NSLock()
    let context = CIContext()
    func stream(_ stream: SCStream, didOutputSampleBuffer buffer: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen, let pixels = buffer.imageBuffer,
              let info = (CMSampleBufferGetSampleAttachmentsArray(buffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]])?.first,
              let status = info[.status] as? Int, status == SCFrameStatus.complete.rawValue else { return }
        let image = CIImage(cvPixelBuffer: pixels)
        guard let made = context.createCGImage(image, from: image.extent) else { return }
        lock.lock(); frames.append(Frame(time: buffer.presentationTimeStamp.seconds, image: made)); lock.unlock()
    }
}

func read(_ image: CGImage, _ rect: CGRect) -> String {
    guard let crop = image.cropping(to: rect) else { return "" }
    let w = crop.width * 4, h = crop.height * 4
    let c = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    c.interpolationQuality = .high
    c.draw(crop, in: CGRect(x: 0, y: 0, width: w, height: h))
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.usesLanguageCorrection = false
    try? VNImageRequestHandler(cgImage: c.makeImage()!).perform([request])
    return (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: " ")
}
func number(_ text: String, _ word: String) -> Int? {
    guard let end = text.range(of: word, options: .caseInsensitive) else { return nil }
    return Int(text[..<end.lowerBound].trimmingCharacters(in: .whitespaces).split(separator: " ").last.map(String.init) ?? "")
}

let args = CommandLine.arguments
let out = URL(fileURLWithPath: args[3])
try? FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
let app = Process()
app.executableURL = URL(fileURLWithPath: args[1])
app.arguments = [args[2]]
try app.run()
func axWindow() -> AXUIElement? {
    var value: CFTypeRef?
    AXUIElementCopyAttributeValue(AXUIElementCreateApplication(app.processIdentifier), "AXWindows" as CFString, &value)
    return (value as? [AXUIElement])?.first
}
var window: AXUIElement?
for _ in 0..<60 { window = axWindow(); if window != nil { break }; pause(0.5) }
guard let window else { fail("no window") }
NSRunningApplication(processIdentifier: app.processIdentifier)?.activate()
var origin = CGPoint(x: 80, y: 60), size = CGSize(width: 1120, height: 700)
AXUIElementSetAttributeValue(window, "AXPosition" as CFString, AXValueCreate(.cgPoint, &origin)!)
AXUIElementSetAttributeValue(window, "AXSize" as CFString, AXValueCreate(.cgSize, &size)!)
pause(4)

let sink = Sink()
var stream: SCStream?
Task {
    do {
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let target = content.windows.filter({ $0.owningApplication?.processID == app.processIdentifier })
            .max(by: { $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height }) else { fail("no capture window") }
        print("window \(target.frame)")
        let config = SCStreamConfiguration()
        config.width = Int(target.frame.width); config.height = Int(target.frame.height)
        config.minimumFrameInterval = CMTime(value: 1, timescale: 120)
        config.queueDepth = 8; config.showsCursor = false
        let made = SCStream(filter: SCContentFilter(desktopIndependentWindow: target), configuration: config, delegate: nil)
        try made.addStreamOutput(sink, type: .screen, sampleHandlerQueue: DispatchQueue(label: "frames"))
        try await made.startCapture()
        stream = made
    } catch { fail("capture: \(error)") }
}
for _ in 0..<60 where stream == nil { pause(0.25) }
func post(_ type: CGEventType, _ x: Double, _ y: Double) {
    CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: CGPoint(x: origin.x + x, y: origin.y + y), mouseButton: .left)!.post(tap: .cghidEventTap)
}
post(.mouseMoved, 540, 141); pause(0.3)
post(.leftMouseDown, 540, 141); pause(0.1)
for step in 1...12 { post(.leftMouseDragged, 540 - Double(step) * 2, 141 + Double(step) * 50); pause(0.03) }
post(.leftMouseDragged, 510, 745); pause(4)
post(.leftMouseUp, 510, 745); pause(1)
let done = DispatchSemaphore(value: 0)
Task { try? await stream?.stopCapture(); done.signal() }
while done.wait(timeout: .now()) == .timedOut { pause(0.05) }
app.terminate()

let first = sink.frames.first?.time ?? 0
var lines = ["ms\tinspector\tpath\tdelta"], tally: [Int: Int] = [:], previous = first, saved = 0
for (index, frame) in sink.frames.enumerated() {
    let a = read(frame.image, CGRect(x: 840, y: 116, width: 190, height: 26))
    let b = read(frame.image, CGRect(x: 590, y: 676, width: 158, height: 22))
    let i = number(a, "item"), p = number(b, "selected")
    let ms = Int((frame.time - first) * 1000)
    lines.append("\(ms)\t\(i.map(String.init) ?? "?\(a)")\t\(p.map(String.init) ?? "?\(b)")\t\(i != nil && p != nil ? String(p! - i!) : "-")")
    if let i, let p { tally[p - i, default: 0] += 1
        if p != i, saved < 3 { saved += 1
            let png = NSBitmapImageRep(cgImage: frame.image).representation(using: .png, properties: [:])!
            try? png.write(to: out.appendingPathComponent("frame-\(index).png")) } }
    previous = frame.time
}
try lines.joined(separator: "\n").write(to: out.appendingPathComponent("counts.tsv"), atomically: true, encoding: .utf8)
print("frames \(sink.frames.count), path minus inspector: \(tally.sorted { $0.key < $1.key })")
