// Reading the bytes of one entry. Nothing is decoded before a program reads
// the entry, and only as far as it reads.

import Foundation
import zlib

protocol EntryContent: AnyObject {
    func read(at offset: UInt64, count: Int, into buffer: UnsafeMutableRawPointer) throws -> Int
    /// Bytes this entry keeps on disk for later reads.
    var cachedBytes: UInt64 { get }
}

/// A stored ZIP member or a TAR member: the bytes are in the archive as is.
final class StoredContent: EntryContent {
    let fd: Int32
    let start: UInt64
    let size: UInt64

    init(fd: Int32, start: UInt64, size: UInt64) {
        self.fd = fd
        self.start = start
        self.size = size
    }

    var cachedBytes: UInt64 { 0 }

    func read(at offset: UInt64, count: Int, into buffer: UnsafeMutableRawPointer) throws -> Int {
        guard offset < size else { return 0 }
        let want = Int(min(UInt64(count), size - offset))
        let got = pread(fd, buffer, want, off_t(start + offset))
        guard got >= 0 else { throw POSIXError(POSIXError.Code(rawValue: errno) ?? .EIO) }
        return got
    }
}

/// A member of a .tar.gz, read through the access points of the stream.
final class TarGzipContent: EntryContent {
    let gzip: GzipIndex
    let start: UInt64
    let size: UInt64

    init(gzip: GzipIndex, start: UInt64, size: UInt64) {
        self.gzip = gzip
        self.start = start
        self.size = size
    }

    var cachedBytes: UInt64 { 0 }

    func read(at offset: UInt64, count: Int, into buffer: UnsafeMutableRawPointer) throws -> Int {
        guard offset < size else { return 0 }
        let want = Int(min(UInt64(count), size - offset))
        return try gzip.read(at: start + offset, count: want, into: buffer)
    }
}

/// A small deflated ZIP member, inflated whole into memory at the first read.
final class SmallDeflatedContent: EntryContent {
    private let data: Data

    init(fd: Int32, headerOffset: UInt64, compressedSize: UInt64, size: UInt64) throws {
        data = try ZipReader.smallContent(fd: fd, headerOffset: headerOffset, method: 8,
                                          compressedSize: compressedSize, size: size)
    }

    var cachedBytes: UInt64 { 0 }

    func read(at offset: UInt64, count: Int, into buffer: UnsafeMutableRawPointer) throws -> Int {
        guard offset < UInt64(data.count) else { return 0 }
        let want = min(count, data.count - Int(offset))
        data.withUnsafeBytes { buffer.copyMemory(from: $0.baseAddress! + Int(offset), byteCount: want) }
        return want
    }
}

/// A deflated ZIP member. Inflated forward as reads need it; the inflated
/// bytes go to an unlinked file in the extension's temporary folder, so a
/// read of an earlier range does not decode again. The file goes away with
/// this object.
final class DeflatedContent: EntryContent {
    private let fd: Int32
    private var inputOffset: UInt64
    private let inputEnd: UInt64
    let size: UInt64
    private var stream = z_stream()
    private let input = UnsafeMutablePointer<UInt8>.allocate(capacity: 1 << 16)
    private let scratch = UnsafeMutableRawPointer.allocate(byteCount: 1 << 18, alignment: 16)
    private let cache: Int32
    private var decoded: UInt64 = 0
    private var finished = false
    private let lock = NSLock()

    init(fd: Int32, start: UInt64, compressedSize: UInt64, size: UInt64, cacheFolder: URL) throws {
        self.fd = fd
        inputOffset = start
        inputEnd = start + compressedSize
        self.size = size
        var template = Array(cacheFolder.appendingPathComponent("entry.XXXXXX").path.utf8CString)
        cache = mkstemp(&template)
        guard cache >= 0 else { throw POSIXError(POSIXError.Code(rawValue: errno) ?? .EIO) }
        unlink(template)
        guard inflateInit2_(&stream, -15, ZLIB_VERSION, Int32(MemoryLayout<z_stream>.size)) == Z_OK else {
            throw POSIXError(.EIO)
        }
    }

    deinit {
        inflateEnd(&stream)
        input.deallocate()
        scratch.deallocate()
        close(cache)
    }

    var cachedBytes: UInt64 {
        lock.lock()
        defer { lock.unlock() }
        return decoded
    }

    private func decode(until end: UInt64) throws {
        while decoded < end && !finished {
            if stream.avail_in == 0 {
                let want = Int(min(UInt64(1 << 16), inputEnd - inputOffset))
                if want > 0 {
                    let got = pread(fd, input, want, off_t(inputOffset))
                    guard got > 0 else { throw POSIXError(.EIO) }
                    inputOffset += UInt64(got)
                    stream.next_in = input
                    stream.avail_in = uInt(got)
                }
            }
            stream.next_out = scratch.assumingMemoryBound(to: Bytef.self)
            stream.avail_out = uInt(1 << 18)
            let result = inflate(&stream, Z_NO_FLUSH)
            let made = (1 << 18) - Int(stream.avail_out)
            if made > 0 {
                guard pwrite(cache, scratch, made, off_t(decoded)) == made else { throw POSIXError(.EIO) }
                decoded += UInt64(made)
            }
            if result == Z_STREAM_END {
                finished = true
            } else if result != Z_OK && !(result == Z_BUF_ERROR && made > 0) {
                throw POSIXError(.EIO)
            }
        }
    }

    func read(at offset: UInt64, count: Int, into buffer: UnsafeMutableRawPointer) throws -> Int {
        lock.lock()
        defer { lock.unlock() }
        guard offset < size else { return 0 }
        let want = Int(min(UInt64(count), size - offset))
        try decode(until: offset + UInt64(want))
        let got = pread(cache, buffer, want, off_t(offset))
        guard got >= 0 else { throw POSIXError(.EIO) }
        return got
    }
}
