import CoreGraphics
import Darwin
import Foundation

// Research-only provider for the byte interval of a synthetic Stored ZIP
// member, or the same interval in its checked private spool.
private final class FileRange {
    private let file: FileHandle
    private let start: Int64
    let size: Int64
    private let lock = NSLock()
    private var bytesRead = 0
    private var reads = 0
    private var largestRequest = 0
    private var readFailed = false

    init(path: String, start: Int64, size: Int64) throws {
        file = try FileHandle(forReadingFrom: URL(fileURLWithPath: path))
        let fileSize = try file.seekToEnd()
        guard start >= 0, size > 0, UInt64(start) <= fileSize, UInt64(size) <= fileSize - UInt64(start)
        else { throw ProbeError.invalidRange }
        self.start = start
        self.size = size
    }

    func read(into buffer: UnsafeMutableRawPointer, at offset: Int64, count: Int) -> Int {
        lock.lock()
        defer { lock.unlock() }
        guard offset >= 0, offset <= size, count >= 0 else {
            readFailed = true
            return 0
        }
        let length = Int(min(size - offset, Int64(count)))
        guard length > 0 else { return 0 }
        reads += 1
        largestRequest = max(largestRequest, count)
        var filled = 0
        while filled < length {
            let got = pread(file.fileDescriptor, buffer.advanced(by: filled), length - filled,
                            start + offset + Int64(filled))
            if got < 0 && errno == EINTR { continue }
            guard got > 0 else {
                readFailed = true
                return filled
            }
            bytesRead += got
            filled += got
        }
        return filled
    }

    func sample() throws -> [String: Int] {
        lock.lock()
        defer { lock.unlock() }
        guard !readFailed else { throw ProbeError.readFailed }
        let sample = ["read_bytes": bytesRead, "reads": reads, "largest_request": largestRequest]
        bytesRead = 0
        reads = 0
        largestRequest = 0
        return sample
    }
}

private enum ProbeError: Error {
    case usage, invalidRange, readFailed, invalidDocument, invalidPage, invalidBuffer
    case invalidPixels(page: Int, column: Int, red: UInt8, green: UInt8, blue: UInt8)
}

private func render(_ document: CGPDFDocument, page number: Int, expectedChannel: Int,
                    side: Int) throws -> Int? {
    guard let page = document.page(at: number),
          let image = CGContext(data: nil, width: side, height: side, bitsPerComponent: 8,
                                bytesPerRow: side * 4, space: CGColorSpaceCreateDeviceRGB(),
                                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
                                    | CGBitmapInfo.byteOrder32Big.rawValue)
    else { throw ProbeError.invalidPage }
    let area = CGRect(x: 0, y: 0, width: side, height: side)
    image.setFillColor(red: 1, green: 1, blue: 1, alpha: 1)
    image.fill(area)
    let pageSize = page.getBoxRect(.mediaBox).size
    // Core Graphics centers a smaller page in a larger drawing rectangle.
    // Scale the context so that both renderers fill the benchmark raster.
    image.scaleBy(x: area.width / pageSize.width, y: area.height / pageSize.height)
    let pageArea = CGRect(origin: .zero, size: pageSize)
    image.concatenate(page.getDrawingTransform(.mediaBox, rect: pageArea, rotate: 0,
                                               preserveAspectRatio: true))
    image.drawPDFPage(page)
    guard let data = image.data else { throw ProbeError.invalidBuffer }
    func pixel(_ x: Int, _ y: Int) -> UnsafePointer<UInt8> {
        .init(data.assumingMemoryBound(to: UInt8.self).advanced(by: (y * side + x) * 4))
    }
    func matches(_ pixel: UnsafePointer<UInt8>) -> Bool {
        pixel[expectedChannel] > 170
            && (0..<3).filter({ $0 != expectedChannel }).allSatisfy({ pixel[$0] < 80 })
    }
    let center = pixel(side / 2, side / 2)
    guard matches(center) else {
        throw ProbeError.invalidPixels(page: number, column: side / 2,
                                       red: center[0], green: center[1], blue: center[2])
    }
    // The scan fixtures draw across the page. A checked center pixel can
    // miss a blank portion, so count a grid of samples for the scan.
    guard expectedChannel == 1 else { return nil }
    let step = side / 8
    var matching = 0
    for y in stride(from: step / 2, to: side, by: step) {
        for x in stride(from: step / 2, to: side, by: step) {
            if matches(pixel(x, y)) { matching += 1 }
        }
    }
    return matching
}

private func observe(_ source: FileRange, includeScan: Bool, side: Int) throws -> [[String: Any]] {
    var callbacks = CGDataProviderDirectCallbacks(
        version: 0, getBytePointer: nil, releaseBytePointer: nil,
        getBytesAtPosition: { info, buffer, offset, count in
            guard let info else { return 0 }
            return Unmanaged<FileRange>.fromOpaque(info).takeUnretainedValue()
                .read(into: buffer, at: offset, count: count)
        },
        releaseInfo: nil
    )
    return try withExtendedLifetime(source) {
        let start = DispatchTime.now()
        let info = Unmanaged.passUnretained(source).toOpaque()
        guard let provider = CGDataProvider(directInfo: info, size: source.size, callbacks: &callbacks),
              let document = CGPDFDocument(provider), document.numberOfPages == 3
        else { throw ProbeError.invalidDocument }
        func sample(_ name: String, _ start: DispatchTime) throws -> [String: Any] {
            var result: [String: Any] = try source.sample()
            result["phase"] = name
            result["milliseconds"] = Double(DispatchTime.now().uptimeNanoseconds - start.uptimeNanoseconds)
                / 1_000_000
            return result
        }
        var result = [try sample("open", start)]
        var pages = [("first", 1, 0), ("last", 3, 2), ("first_again", 1, 0)]
        if includeScan { pages.append(("scan", 2, 1)) }
        for (name, page, channel) in pages {
            let started = DispatchTime.now()
            let matching = try render(document, page: page, expectedChannel: channel, side: side)
            var phase = try sample(name, started)
            if let matching {
                phase["green_samples"] = matching
                phase["scan_samples"] = 64
                phase["outcome"] = matching == 64 ? "rendered" : "partial"
            }
            result.append(phase)
        }
        return result
    }
}

do {
    let args = CommandLine.arguments
    let flags = Set(args.dropFirst(4))
    guard args.count >= 4, flags.count == args.count - 4,
          flags.isSubset(of: ["--scan", "--raster-1024"]),
          let start = Int64(args[2]), let size = Int64(args[3])
    else { throw ProbeError.usage }
    let samples = try observe(
        FileRange(path: args[1], start: start, size: size),
        includeScan: flags.contains("--scan"),
        side: flags.contains("--raster-1024") ? 1024 : 512
    )
    let data = try JSONSerialization.data(withJSONObject: samples, options: [.sortedKeys])
    print(String(decoding: data, as: UTF8.self))
} catch {
    FileHandle.standardError.write(Data("PDF range probe: \(error)\n".utf8))
    exit(1)
}
