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
    case usage, invalidRange, readFailed, invalidDocument, invalidPage, invalidPixels
}

private func render(_ document: CGPDFDocument, page number: Int, expectedChannel: Int) throws {
    let side = 512
    guard let page = document.page(at: number),
          let image = CGContext(data: nil, width: side, height: side, bitsPerComponent: 8,
                                bytesPerRow: side * 4, space: CGColorSpaceCreateDeviceRGB(),
                                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
                                    | CGBitmapInfo.byteOrder32Big.rawValue)
    else { throw ProbeError.invalidPage }
    let area = CGRect(x: 0, y: 0, width: side, height: side)
    image.setFillColor(red: 1, green: 1, blue: 1, alpha: 1)
    image.fill(area)
    image.concatenate(page.getDrawingTransform(.mediaBox, rect: area, rotate: 0,
                                               preserveAspectRatio: true))
    image.drawPDFPage(page)
    guard let data = image.data else { throw ProbeError.invalidPixels }
    let pixel = data.assumingMemoryBound(to: UInt8.self)
        .advanced(by: (side / 2 * side + side / 2) * 4)
    guard pixel[expectedChannel] > 170,
          (0..<3).filter({ $0 != expectedChannel }).allSatisfy({ pixel[$0] < 80 })
    else { throw ProbeError.invalidPixels }
}

private func observe(_ source: FileRange, includeScan: Bool) throws -> [[String: Any]] {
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
            try render(document, page: page, expectedChannel: channel)
            result.append(try sample(name, started))
        }
        return result
    }
}

do {
    let args = CommandLine.arguments
    let includeScan = args.count == 5 && args[4] == "--scan"
    guard args.count == 4 || includeScan, let start = Int64(args[2]), let size = Int64(args[3])
    else { throw ProbeError.usage }
    let samples = try observe(FileRange(path: args[1], start: start, size: size), includeScan: includeScan)
    let data = try JSONSerialization.data(withJSONObject: samples, options: [.sortedKeys])
    print(String(decoding: data, as: UTF8.self))
} catch {
    FileHandle.standardError.write(Data("PDF range probe: \(error)\n".utf8))
    exit(1)
}
