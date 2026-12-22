// Random access into the TAR stream of a .tar.gz.
//
// gzip has no index. The one pass that lists the archive records an access
// point at a deflate block boundary every `spacing` bytes of output: the
// compressed offset, the bit position and the last 32 KiB of output. A later
// read starts at the nearest point before it instead of at the start of the
// file. The technique is the one described in zlib's zran example.

import Foundation
import zlib

final class GzipIndex {
    struct Point {
        let output: UInt64
        let input: UInt64
        let bits: Int32
        let window: Data
    }

    static let spacing: UInt64 = 4 << 20
    static let windowSize = 32 << 10

    let fd: Int32
    let fileSize: UInt64
    private(set) var points: [Point] = []
    private(set) var totalOut: UInt64 = 0
    private let lock = NSLock()
    /// Inflaters left where the last reads ended, keyed by output offset,
    /// so that a sequential read continues without starting over.
    private var cursors: [UInt64: Inflater] = [:]
    private(set) var decodedForReads: UInt64 = 0
    /// Behave like a solid 7z or RAR block: no access points and one
    /// decoder, which starts again for an earlier offset.
    var solid = false

    init(fd: Int32, fileSize: UInt64) {
        self.fd = fd
        self.fileSize = fileSize
    }

    func add(_ point: Point) {
        points.append(point)
    }

    func finish(totalOut: UInt64) {
        self.totalOut = totalOut
    }

    var windowBytes: Int { points.reduce(0) { $0 + $1.window.count } }

    /// Reads `count` bytes of the TAR stream at `offset` into `buffer`.
    func read(at offset: UInt64, count: Int, into buffer: UnsafeMutableRawPointer) throws -> Int {
        lock.lock()
        defer { lock.unlock() }
        // Start from whichever is closest before the offset: an inflater
        // left by an earlier read, or an access point.
        var start: Point?
        if !solid {
            for point in points where point.output <= offset { start = point }
        }
        let nearestCursor = cursors.keys.filter { $0 <= offset }.max()
        let inflater: Inflater
        if let key = nearestCursor, key >= (start?.output ?? 0), let cursor = cursors.removeValue(forKey: key) {
            inflater = cursor
        } else if let point = start {
            inflater = try Inflater(fd: fd, fileSize: fileSize, point: point)
        } else {
            inflater = try Inflater(fd: fd, fileSize: fileSize)
        }
        do {
            // Decode and drop the bytes before the requested offset.
            let scratch = UnsafeMutableRawPointer.allocate(byteCount: 1 << 16, alignment: 16)
            defer { scratch.deallocate() }
            while inflater.totalOut < offset {
                let want = Int(min(UInt64(1 << 16), offset - inflater.totalOut))
                let got = try inflater.produce(into: scratch, count: want)
                decodedForReads += UInt64(got)
                if got == 0 { break }
            }
        }
        var done = 0
        while done < count {
            let got = try inflater.produce(into: buffer + done, count: count - done)
            if got == 0 { break }
            done += got
        }
        decodedForReads += UInt64(done)
        if !inflater.ended {
            if solid { cursors.removeAll() }
            if cursors.count >= 8, let oldest = cursors.keys.min() { cursors.removeValue(forKey: oldest) }
            cursors[inflater.totalOut] = inflater
        }
        return done
    }
}

final class Inflater {
    private var stream = z_stream()
    private let fd: Int32
    private let fileSize: UInt64
    private let input: UnsafeMutablePointer<UInt8>
    private let inputCapacity = 1 << 16
    /// The next byte of the file to read into the input buffer.
    private var inputOffset: UInt64
    private var raw: Bool
    private(set) var ended = false
    private(set) var totalOut: UInt64
    private let window: UnsafeMutablePointer<UInt8>
    private var windowFill = 0
    private var windowEnd = 0

    /// Starts at the beginning of the gzip file.
    init(fd: Int32, fileSize: UInt64) throws {
        self.fd = fd
        self.fileSize = fileSize
        input = .allocate(capacity: inputCapacity)
        window = .allocate(capacity: GzipIndex.windowSize)
        inputOffset = 0
        totalOut = 0
        raw = false
        guard inflateInit2_(&stream, 47, ZLIB_VERSION, Int32(MemoryLayout<z_stream>.size)) == Z_OK else {
            throw IndexError.damaged("inflateInit")
        }
    }

    /// Resumes raw inflation at an access point.
    init(fd: Int32, fileSize: UInt64, point: GzipIndex.Point) throws {
        self.fd = fd
        self.fileSize = fileSize
        input = .allocate(capacity: inputCapacity)
        window = .allocate(capacity: GzipIndex.windowSize)
        inputOffset = point.input
        totalOut = point.output
        raw = true
        guard inflateInit2_(&stream, -15, ZLIB_VERSION, Int32(MemoryLayout<z_stream>.size)) == Z_OK else {
            throw IndexError.damaged("inflateInit")
        }
        if point.bits > 0 {
            let byte = try readExactly(fd, 1, at: point.input - 1)[0]
            inflatePrime(&stream, point.bits, Int32(byte) >> (8 - point.bits))
        }
        point.window.withUnsafeBytes {
            _ = inflateSetDictionary(&stream, $0.bindMemory(to: Bytef.self).baseAddress, uInt($0.count))
        }
    }

    deinit {
        inflateEnd(&stream)
        input.deallocate()
        window.deallocate()
    }

    /// The file offset of the next compressed byte inflate will consume.
    var consumed: UInt64 { inputOffset - UInt64(stream.avail_in) }

    private func refill() throws {
        guard stream.avail_in == 0 else { return }
        let want = Int(min(UInt64(inputCapacity), fileSize - inputOffset))
        guard want > 0 else { return }
        let got = pread(fd, input, want, off_t(inputOffset))
        guard got > 0 else { throw IndexError.damaged("read failed") }
        inputOffset += UInt64(got)
        stream.next_in = input
        stream.avail_in = uInt(got)
    }

    /// Skips `count` compressed bytes, the trailer of a gzip member read raw.
    private func skipInput(_ count: Int) throws {
        var left = count
        while left > 0 {
            try refill()
            guard stream.avail_in > 0 else { return }
            let step = min(left, Int(stream.avail_in))
            stream.next_in += step
            stream.avail_in -= uInt(step)
            left -= step
        }
    }

    /// Produces up to `count` bytes. With `onBlockEnd`, it stops at each
    /// deflate block boundary and reports it with the output position.
    func produce(into buffer: UnsafeMutableRawPointer, count: Int,
                 onBlockEnd: ((Inflater, Int32) -> Void)? = nil) throws -> Int {
        var produced = 0
        while produced < count && !ended {
            try refill()
            stream.next_out = (buffer + produced).assumingMemoryBound(to: Bytef.self)
            stream.avail_out = uInt(count - produced)
            let result = inflate(&stream, onBlockEnd == nil ? Z_NO_FLUSH : Z_BLOCK)
            let made = (count - produced) - Int(stream.avail_out)
            remember(buffer + produced, made)
            produced += made
            totalOut += UInt64(made)
            if result == Z_STREAM_END {
                if raw {
                    try skipInput(8)
                    raw = false
                }
                // Another gzip member may follow.
                try refill()
                if stream.avail_in >= 2 && stream.next_in[0] == 0x1f && stream.next_in[1] == 0x8b {
                    inflateReset2(&stream, 47)
                } else {
                    ended = true
                }
                continue
            }
            if result == Z_BUF_ERROR && stream.avail_in == 0 && inputOffset >= fileSize {
                throw IndexError.damaged("truncated gzip")
            }
            guard result == Z_OK || result == Z_BUF_ERROR else {
                throw IndexError.damaged("inflate \(result)")
            }
            if let report = onBlockEnd, stream.data_type & 128 != 0, stream.data_type & 64 == 0 {
                report(self, stream.data_type & 7)
            }
        }
        return produced
    }

    private func remember(_ bytes: UnsafeMutableRawPointer, _ count: Int) {
        guard count > 0 else { return }
        let size = GzipIndex.windowSize
        var source = bytes.assumingMemoryBound(to: UInt8.self)
        var left = count
        if left > size {
            source += left - size
            left = size
        }
        while left > 0 {
            let step = min(left, size - windowEnd)
            (window + windowEnd).update(from: source, count: step)
            windowEnd = (windowEnd + step) % size
            source += step
            left -= step
        }
        windowFill = min(size, windowFill + count)
    }

    /// The last 32 KiB of output, oldest byte first.
    func currentWindow() -> Data {
        let size = GzipIndex.windowSize
        var out = Data(count: windowFill)
        out.withUnsafeMutableBytes { target in
            let base = target.bindMemory(to: UInt8.self).baseAddress!
            let start = (windowEnd - windowFill + size) % size
            let first = min(windowFill, size - start)
            base.update(from: window + start, count: first)
            if first < windowFill { (base + first).update(from: window, count: windowFill - first) }
        }
        return out
    }
}

/// The first pass over a .tar.gz: a sequential stream for the TAR reader
/// that records access points as it goes.
final class GzipSequentialStream: SequentialStream {
    let index: GzipIndex
    private let inflater: Inflater
    private var lastPoint: UInt64 = 0
    private let scratch = UnsafeMutableRawPointer.allocate(byteCount: 1 << 16, alignment: 16)

    init(index: GzipIndex) throws {
        self.index = index
        inflater = try Inflater(fd: index.fd, fileSize: index.fileSize)
    }

    deinit {
        scratch.deallocate()
    }

    var position: UInt64 { inflater.totalOut }

    private func pull(into buffer: UnsafeMutableRawPointer, count: Int) throws -> Int {
        var done = 0
        while done < count {
            let got = try inflater.produce(into: buffer + done, count: count - done) { [self] inflater, bits in
                if inflater.totalOut - lastPoint >= GzipIndex.spacing || index.points.isEmpty {
                    // Not at the very start: the first point has no history to lose.
                    if inflater.totalOut > 0 {
                        index.add(.init(output: inflater.totalOut, input: inflater.consumed, bits: bits,
                                        window: inflater.currentWindow()))
                        lastPoint = inflater.totalOut
                    }
                }
            }
            if got == 0 { break }
            done += got
        }
        return done
    }

    func read(_ count: Int) throws -> Data? {
        var data = Data(count: count)
        let got = try data.withUnsafeMutableBytes { try pull(into: $0.baseAddress!, count: count) }
        return got == count ? data : nil
    }

    func skip(_ count: UInt64) throws {
        var left = count
        while left > 0 {
            let got = try pull(into: scratch, count: Int(min(left, 1 << 16)))
            if got == 0 { throw IndexError.damaged("TAR member past the end") }
            left -= UInt64(got)
        }
    }
}
