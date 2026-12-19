// The read-only index of a ZIP, TAR or gzip-compressed TAR archive.
//
// This is probe code: it reads enough of each format to measure an FSKit
// volume. The product would use ArcForge's archive core instead.

import Foundation
import zlib

enum EntryKind {
    case directory
    case file
    case symlink
}

/// Where the bytes of an entry come from.
enum EntrySource {
    /// A folder that the archive implies but does not store.
    case none
    /// A ZIP member: its local header, method and compressed size.
    case zip(headerOffset: UInt64, method: UInt16, compressedSize: UInt64)
    /// A TAR member: the offset of its data in the uncompressed TAR stream.
    case tar(dataOffset: UInt64)
}

final class Entry {
    let id: UInt64
    let name: Data
    let parent: UInt64
    var kind: EntryKind
    var size: UInt64 = 0
    var mtime: Int64 = 0
    var mode: UInt16
    var source: EntrySource = .none
    var linkTarget: Data?
    var encrypted = false
    var children: [UInt64] = []
    var childIndex: [Data: UInt64] = [:]

    init(id: UInt64, name: Data, parent: UInt64, kind: EntryKind, mode: UInt16) {
        self.id = id
        self.name = name
        self.parent = parent
        self.kind = kind
        self.mode = mode
    }
}

struct IndexStatistics {
    var members = 0
    var unsafeNames = 0
    var duplicates = 0
    var escapingLinks = 0
    var encrypted = 0
    var legacyNames = 0
    var skippedTypes = 0
}

enum ArchiveFormat: String {
    case zip
    case tar
    case tarGzip = "tar.gz"
}

enum IndexError: Error {
    case notAnArchive
    case damaged(String)
}

final class ArchiveIndex {
    static let rootID: UInt64 = 2

    let format: ArchiveFormat
    private(set) var entries: [Entry] = []
    var statistics = IndexStatistics()
    var totalSize: UInt64 = 0
    /// Random access to the TAR stream of a .tar.gz, built while indexing.
    var gzip: GzipIndex?

    init(format: ArchiveFormat, rootTime: Int64) {
        self.format = format
        let root = Entry(id: Self.rootID, name: Data("/".utf8), parent: 1, kind: .directory, mode: 0o755)
        root.mtime = rootTime
        entries.append(root)
    }

    func entry(_ id: UInt64) -> Entry? {
        guard id >= Self.rootID else { return nil }
        let index = Int(id - Self.rootID)
        return index < entries.count ? entries[index] : nil
    }

    // MARK: Building the tree

    /// Splits a stored path into safe components. Returns nil for a path
    /// that climbs out of the archive with "..".
    static func components(_ path: Data) -> [Data]? {
        var result: [Data] = []
        for part in path.split(separator: UInt8(ascii: "/"), omittingEmptySubsequences: true) {
            let component = Data(part)
            if component == Data(".".utf8) { continue }
            if component == Data("..".utf8) { return nil }
            if component.contains(0) { return nil }
            result.append(component)
        }
        return result
    }

    private func directory(for components: ArraySlice<Data>, time: Int64) -> Entry? {
        var current = entries[0]
        for component in components {
            if let id = current.childIndex[component], let next = entry(id) {
                guard next.kind == .directory else { return nil }
                current = next
                continue
            }
            let created = Entry(id: Self.rootID + UInt64(entries.count), name: component,
                                parent: current.id, kind: .directory, mode: 0o755)
            created.mtime = time
            entries.append(created)
            current.children.append(created.id)
            current.childIndex[component] = created.id
            current = created
        }
        return current
    }

    /// Adds one member. Returns the entry, or nil when it was skipped.
    @discardableResult
    func add(path: Data, kind: EntryKind, size: UInt64, mtime: Int64, mode: UInt16,
             source: EntrySource, linkTarget: Data? = nil) -> Entry? {
        statistics.members += 1
        guard let parts = Self.components(path) else {
            statistics.unsafeNames += 1
            return nil
        }
        guard let last = parts.last else {
            return nil  // the root itself
        }
        guard last.count <= 255 else {
            statistics.unsafeNames += 1
            return nil
        }
        guard let parent = directory(for: parts.dropLast(), time: mtime) else {
            statistics.duplicates += 1
            return nil
        }
        if let existing = parent.childIndex[last], let entry = entry(existing) {
            if kind == .directory && entry.kind == .directory {
                entry.mtime = mtime
                entry.mode = mode
                return entry
            }
            statistics.duplicates += 1
            return nil
        }
        if kind == .symlink, let target = linkTarget, Self.leavesArchive(target, depth: parts.count - 1) {
            statistics.escapingLinks += 1
            return nil
        }
        let entry = Entry(id: Self.rootID + UInt64(entries.count), name: last, parent: parent.id,
                          kind: kind, mode: mode)
        entry.size = size
        entry.mtime = mtime
        entry.source = source
        entry.linkTarget = linkTarget
        entries.append(entry)
        parent.children.append(entry.id)
        parent.childIndex[last] = entry.id
        if kind == .file { totalSize += size }
        return entry
    }

    /// Whether a link target, resolved from a folder `depth` levels below
    /// the root, points outside the archive.
    static func leavesArchive(_ target: Data, depth: Int) -> Bool {
        if target.first == UInt8(ascii: "/") { return true }
        var level = depth
        for part in target.split(separator: UInt8(ascii: "/"), omittingEmptySubsequences: true) {
            if part.elementsEqual("..".utf8) {
                level -= 1
                if level < 0 { return true }
            } else if !part.elementsEqual(".".utf8) {
                level += 1
            }
        }
        return false
    }

    // MARK: Opening

    static func open(fd: Int32, fileSize: UInt64, rootTime: Int64) throws -> ArchiveIndex {
        var head = [UInt8](repeating: 0, count: 512)
        let got = pread(fd, &head, 512, 0)
        guard got >= 4 else { throw IndexError.notAnArchive }
        if head[0] == 0x50 && head[1] == 0x4b {
            let index = ArchiveIndex(format: .zip, rootTime: rootTime)
            try ZipReader(fd: fd, fileSize: fileSize, index: index).read()
            return index
        }
        if head[0] == 0x1f && head[1] == 0x8b {
            let index = ArchiveIndex(format: .tarGzip, rootTime: rootTime)
            let gzip = GzipIndex(fd: fd, fileSize: fileSize)
            let stream = try GzipSequentialStream(index: gzip)
            try TarReader(stream: stream, index: index).read()
            gzip.finish(totalOut: stream.position)
            index.gzip = gzip
            return index
        }
        if got == 512 && TarReader.isHeader(head) {
            let index = ArchiveIndex(format: .tar, rootTime: rootTime)
            try TarReader(stream: FileStream(fd: fd, size: fileSize), index: index).read()
            return index
        }
        throw IndexError.notAnArchive
    }
}

// MARK: - ZIP

private func le16(_ bytes: UnsafeRawBufferPointer, _ at: Int) -> UInt16 {
    UInt16(bytes[at]) | UInt16(bytes[at + 1]) << 8
}

private func le32(_ bytes: UnsafeRawBufferPointer, _ at: Int) -> UInt32 {
    UInt32(le16(bytes, at)) | UInt32(le16(bytes, at + 2)) << 16
}

private func le64(_ bytes: UnsafeRawBufferPointer, _ at: Int) -> UInt64 {
    UInt64(le32(bytes, at)) | UInt64(le32(bytes, at + 4)) << 32
}

func readExactly(_ fd: Int32, _ count: Int, at offset: UInt64) throws -> Data {
    var data = Data(count: count)
    let got = data.withUnsafeMutableBytes { pread(fd, $0.baseAddress, count, off_t(offset)) }
    guard got == count else { throw IndexError.damaged("short read at \(offset)") }
    return data
}

/// Code page 437, the ZIP default for names without the UTF-8 flag.
private let cp437High: [UInt16] = [
    0x00C7, 0x00FC, 0x00E9, 0x00E2, 0x00E4, 0x00E0, 0x00E5, 0x00E7, 0x00EA, 0x00EB, 0x00E8, 0x00EF, 0x00EE, 0x00EC, 0x00C4, 0x00C5,
    0x00C9, 0x00E6, 0x00C6, 0x00F4, 0x00F6, 0x00F2, 0x00FB, 0x00F9, 0x00FF, 0x00D6, 0x00DC, 0x00A2, 0x00A3, 0x00A5, 0x20A7, 0x0192,
    0x00E1, 0x00ED, 0x00F3, 0x00FA, 0x00F1, 0x00D1, 0x00AA, 0x00BA, 0x00BF, 0x2310, 0x00AC, 0x00BD, 0x00BC, 0x00A1, 0x00AB, 0x00BB,
    0x2591, 0x2592, 0x2593, 0x2502, 0x2524, 0x2561, 0x2562, 0x2556, 0x2555, 0x2563, 0x2551, 0x2557, 0x255D, 0x255C, 0x255B, 0x2510,
    0x2514, 0x2534, 0x252C, 0x251C, 0x2500, 0x253C, 0x255E, 0x255F, 0x255A, 0x2554, 0x2569, 0x2566, 0x2560, 0x2550, 0x256C, 0x2567,
    0x2568, 0x2564, 0x2565, 0x2559, 0x2558, 0x2552, 0x2553, 0x256B, 0x256A, 0x2518, 0x250C, 0x2588, 0x2584, 0x258C, 0x2590, 0x2580,
    0x03B1, 0x00DF, 0x0393, 0x03C0, 0x03A3, 0x03C3, 0x00B5, 0x03C4, 0x03A6, 0x0398, 0x03A9, 0x03B4, 0x221E, 0x03C6, 0x03B5, 0x2229,
    0x2261, 0x00B1, 0x2265, 0x2264, 0x2320, 0x2321, 0x00F7, 0x2248, 0x00B0, 0x2219, 0x00B7, 0x221A, 0x207F, 0x00B2, 0x25A0, 0x00A0,
]

private func cp437ToUTF8(_ raw: Data) -> Data {
    var scalars = String.UnicodeScalarView()
    for byte in raw {
        let value = byte < 0x80 ? UInt32(byte) : UInt32(cp437High[Int(byte) - 0x80])
        scalars.append(Unicode.Scalar(value)!)
    }
    return Data(String(scalars).utf8)
}

private func dosTime(date: UInt16, time: UInt16) -> Int64 {
    var parts = tm()
    parts.tm_year = Int32((date >> 9) & 0x7f) + 80
    parts.tm_mon = Int32((date >> 5) & 0x0f) - 1
    parts.tm_mday = Int32(date & 0x1f)
    parts.tm_hour = Int32(time >> 11)
    parts.tm_min = Int32((time >> 5) & 0x3f)
    parts.tm_sec = Int32(time & 0x1f) * 2
    parts.tm_isdst = -1
    return Int64(mktime(&parts))
}

struct ZipReader {
    let fd: Int32
    let fileSize: UInt64
    let index: ArchiveIndex

    func read() throws {
        let tailSize = Int(min(fileSize, 65_557))
        let tail = try readExactly(fd, tailSize, at: fileSize - UInt64(tailSize))
        var eocd = -1
        tail.withUnsafeBytes { bytes in
            var at = tailSize - 22
            while at >= 0 {
                if le32(bytes, at) == 0x0605_4b50 { eocd = at; break }
                at -= 1
            }
        }
        guard eocd >= 0 else { throw IndexError.damaged("no end of central directory") }
        var count = UInt64(0), cdSize = UInt64(0), cdOffset = UInt64(0)
        var locator = -1
        tail.withUnsafeBytes { bytes in
            count = UInt64(le16(bytes, eocd + 10))
            cdSize = UInt64(le32(bytes, eocd + 12))
            cdOffset = UInt64(le32(bytes, eocd + 16))
            if eocd >= 20 && le32(bytes, eocd - 20) == 0x0706_4b50 { locator = eocd - 20 }
        }
        if locator >= 0 {
            let recordOffset = tail.withUnsafeBytes { le64($0, locator + 8) }
            let record = try readExactly(fd, 56, at: recordOffset)
            try record.withUnsafeBytes { bytes in
                guard le32(bytes, 0) == 0x0606_4b50 else { throw IndexError.damaged("bad ZIP64 record") }
                count = le64(bytes, 32)
                cdSize = le64(bytes, 40)
                cdOffset = le64(bytes, 48)
            }
        }
        guard cdOffset + cdSize <= fileSize else { throw IndexError.damaged("central directory past the end") }
        let directory = try readExactly(fd, Int(cdSize), at: cdOffset)
        try directory.withUnsafeBytes { bytes in
            var at = 0
            for _ in 0..<count {
                guard at + 46 <= bytes.count, le32(bytes, at) == 0x0201_4b50 else {
                    throw IndexError.damaged("bad central directory header")
                }
                let madeBy = le16(bytes, at + 4)
                let flags = le16(bytes, at + 8)
                let method = le16(bytes, at + 10)
                let time = le16(bytes, at + 12)
                let date = le16(bytes, at + 14)
                var compressed = UInt64(le32(bytes, at + 20))
                var size = UInt64(le32(bytes, at + 24))
                let nameLength = Int(le16(bytes, at + 28))
                let extraLength = Int(le16(bytes, at + 30))
                let commentLength = Int(le16(bytes, at + 32))
                let external = le32(bytes, at + 38)
                var header = UInt64(le32(bytes, at + 42))
                let nameStart = at + 46
                guard nameStart + nameLength + extraLength <= bytes.count else {
                    throw IndexError.damaged("name past the central directory")
                }
                var name = Data(bytes[nameStart..<(nameStart + nameLength)])
                var mtime = dosTime(date: date, time: time)
                var extra = nameStart + nameLength
                let extraEnd = extra + extraLength
                while extra + 4 <= extraEnd {
                    let tag = le16(bytes, extra)
                    let length = Int(le16(bytes, extra + 2))
                    let body = extra + 4
                    guard body + length <= extraEnd else { break }
                    if tag == 0x0001 {
                        var field = body
                        if size == 0xffff_ffff && field + 8 <= body + length { size = le64(bytes, field); field += 8 }
                        if compressed == 0xffff_ffff && field + 8 <= body + length { compressed = le64(bytes, field); field += 8 }
                        if header == 0xffff_ffff && field + 8 <= body + length { header = le64(bytes, field) }
                    } else if tag == 0x5455 && length >= 5 && bytes[body] & 1 != 0 {
                        mtime = Int64(Int32(bitPattern: le32(bytes, body + 1)))
                    } else if tag == 0x7075 && length > 5 && bytes[body] == 1 {
                        let expected = le32(bytes, body + 1)
                        let actual = name.withUnsafeBytes { UInt32(crc32(0, $0.bindMemory(to: Bytef.self).baseAddress, uInt($0.count))) }
                        if expected == actual {
                            name = Data(bytes[(body + 5)..<(body + length)])
                        }
                    }
                    extra = body + length
                }
                if flags & 0x0800 == 0 && name.contains(where: { $0 >= 0x80 }) {
                    name = cp437ToUTF8(name)
                    index.statistics.legacyNames += 1
                }
                let unixMode = madeBy >> 8 == 3 ? UInt16(truncatingIfNeeded: external >> 16) : 0
                var kind = EntryKind.file
                if name.last == UInt8(ascii: "/") || external & 0x10 != 0 || unixMode & 0o170000 == 0o040000 {
                    kind = .directory
                } else if unixMode & 0o170000 == 0o120000 {
                    kind = .symlink
                }
                var mode = unixMode & 0o777
                if mode == 0 { mode = kind == .directory ? 0o755 : 0o644 }
                let encrypted = flags & 1 != 0 || method == 99
                let source = EntrySource.zip(headerOffset: header, method: method, compressedSize: compressed)
                if kind == .symlink {
                    // The target is the member's content.
                    guard !encrypted, size <= 4096,
                          let target = try? ZipReader.smallContent(fd: fd, headerOffset: header, method: method,
                                                                   compressedSize: compressed, size: size) else {
                        index.statistics.skippedTypes += 1
                        at = extraEnd + commentLength
                        continue
                    }
                    index.add(path: name, kind: .symlink, size: UInt64(target.count), mtime: mtime, mode: 0o755,
                              source: .none, linkTarget: target)
                } else if let entry = index.add(path: name, kind: kind, size: kind == .file ? size : 0,
                                                mtime: mtime, mode: mode, source: kind == .file ? source : .none) {
                    if encrypted && kind == .file {
                        entry.encrypted = true
                        index.statistics.encrypted += 1
                    }
                }
                at = extraEnd + commentLength
            }
        }
    }

    /// The content of a small member, such as a link target.
    static func smallContent(fd: Int32, headerOffset: UInt64, method: UInt16, compressedSize: UInt64,
                             size: UInt64) throws -> Data {
        let start = try dataOffset(fd: fd, headerOffset: headerOffset)
        let packed = try readExactly(fd, Int(compressedSize), at: start)
        if method == 0 { return packed }
        guard method == 8 else { throw IndexError.damaged("method \(method)") }
        var stream = z_stream()
        guard inflateInit2_(&stream, -15, ZLIB_VERSION, Int32(MemoryLayout<z_stream>.size)) == Z_OK else {
            throw IndexError.damaged("inflateInit")
        }
        defer { inflateEnd(&stream) }
        var out = Data(count: Int(size))
        let result: Int32 = packed.withUnsafeBytes { input in
            out.withUnsafeMutableBytes { output in
                stream.next_in = UnsafeMutablePointer(mutating: input.bindMemory(to: Bytef.self).baseAddress)
                stream.avail_in = uInt(input.count)
                stream.next_out = output.bindMemory(to: Bytef.self).baseAddress
                stream.avail_out = uInt(output.count)
                return inflate(&stream, Z_FINISH)
            }
        }
        guard result == Z_STREAM_END else { throw IndexError.damaged("inflate \(result)") }
        return out
    }

    static func dataOffset(fd: Int32, headerOffset: UInt64) throws -> UInt64 {
        let header = try readExactly(fd, 30, at: headerOffset)
        return try header.withUnsafeBytes { bytes in
            guard le32(bytes, 0) == 0x0403_4b50 else { throw IndexError.damaged("bad local header") }
            return headerOffset + 30 + UInt64(le16(bytes, 26)) + UInt64(le16(bytes, 28))
        }
    }
}

// MARK: - TAR

protocol SequentialStream: AnyObject {
    var position: UInt64 { get }
    /// Reads exactly `count` bytes, or returns nil at the end of the stream.
    func read(_ count: Int) throws -> Data?
    func skip(_ count: UInt64) throws
}

final class FileStream: SequentialStream {
    let fd: Int32
    let size: UInt64
    private(set) var position: UInt64 = 0

    init(fd: Int32, size: UInt64) {
        self.fd = fd
        self.size = size
    }

    func read(_ count: Int) throws -> Data? {
        guard position + UInt64(count) <= size else { return nil }
        let data = try readExactly(fd, count, at: position)
        position += UInt64(count)
        return data
    }

    func skip(_ count: UInt64) throws {
        position += count
    }
}

struct TarReader {
    let stream: SequentialStream
    let index: ArchiveIndex

    static func isHeader(_ block: [UInt8]) -> Bool {
        var sum = 0
        for (i, byte) in block.enumerated() { sum += (148..<156).contains(i) ? 32 : Int(byte) }
        return octal(block[148..<156]) == UInt64(sum) && sum != 256
    }

    static func octal<S: Sequence>(_ field: S) -> UInt64? where S.Element == UInt8 {
        let bytes = Array(field)
        if let first = bytes.first, first & 0x80 != 0 {
            var value = UInt64(first & 0x7f)
            for byte in bytes.dropFirst() { value = value << 8 | UInt64(byte) }
            return value
        }
        var value: UInt64 = 0
        var seen = false
        for byte in bytes {
            if byte == 0 || byte == 0x20 { if seen { break } else { continue } }
            guard (0x30...0x37).contains(byte) else { return nil }
            value = value * 8 + UInt64(byte - 0x30)
            seen = true
        }
        return value
    }

    private static func cString(_ field: ArraySlice<UInt8>) -> Data {
        Data(field.prefix(while: { $0 != 0 }))
    }

    private static func pax(_ data: Data) -> [String: Data] {
        var records: [String: Data] = [:]
        var at = data.startIndex
        while at < data.endIndex {
            guard let space = data[at...].firstIndex(of: 0x20),
                  let length = Int(String(decoding: data[at..<space], as: UTF8.self)),
                  length > 0, at + length <= data.endIndex else { break }
            let record = data[(space + 1)..<(at + length - 1)]
            if let equals = record.firstIndex(of: UInt8(ascii: "=")) {
                records[String(decoding: record[record.startIndex..<equals], as: UTF8.self)] = Data(record[(equals + 1)...])
            }
            at += length
        }
        return records
    }

    func read() throws {
        var longName: Data?
        var longLink: Data?
        var paxRecords: [String: Data] = [:]
        var zeroBlocks = 0
        while let data = try stream.read(512) {
            let block = [UInt8](data)
            if block.allSatisfy({ $0 == 0 }) {
                zeroBlocks += 1
                if zeroBlocks == 2 { break }
                continue
            }
            zeroBlocks = 0
            guard TarReader.isHeader(block) else { throw IndexError.damaged("bad TAR header checksum") }
            var size = TarReader.octal(block[124..<136]) ?? 0
            let type = block[156]
            let dataOffset = stream.position
            let padded = (size + 511) / 512 * 512
            switch type {
            case UInt8(ascii: "L"), UInt8(ascii: "K"), UInt8(ascii: "x"):
                guard size <= 1 << 20, let body = try stream.read(Int(padded)) else {
                    throw IndexError.damaged("bad extended header")
                }
                let content = body.prefix(Int(size))
                if type == UInt8(ascii: "L") { longName = Data(content.prefix(while: { $0 != 0 })) }
                if type == UInt8(ascii: "K") { longLink = Data(content.prefix(while: { $0 != 0 })) }
                if type == UInt8(ascii: "x") { paxRecords = TarReader.pax(Data(content)) }
                continue
            case UInt8(ascii: "g"):
                try stream.skip(padded)
                continue
            default:
                break
            }
            var path = TarReader.cString(block[0..<100])
            let magic = Data(block[257..<263])
            if magic == Data("ustar\0".utf8) {
                let prefix = TarReader.cString(block[345..<500])
                if !prefix.isEmpty { path = prefix + Data("/".utf8) + path }
            }
            if let name = longName { path = name }
            if let name = paxRecords["path"] { path = name }
            var link = TarReader.cString(block[157..<257])
            if let name = longLink { link = name }
            if let name = paxRecords["linkpath"] { link = name }
            if let text = paxRecords["size"], let value = UInt64(String(decoding: text, as: UTF8.self)) { size = value }
            var mtime = Int64(TarReader.octal(block[136..<148]) ?? 0)
            if let text = paxRecords["mtime"], let value = Double(String(decoding: text, as: UTF8.self)) {
                mtime = Int64(value)
            }
            let mode = UInt16(truncatingIfNeeded: (TarReader.octal(block[100..<108]) ?? 0o644) & 0o777)
            longName = nil
            longLink = nil
            paxRecords = [:]
            let dataSize = type == UInt8(ascii: "1") || type == UInt8(ascii: "2") || type == UInt8(ascii: "5") ? 0 : size
            switch type {
            case 0, UInt8(ascii: "0"), UInt8(ascii: "7"):
                index.add(path: path, kind: .file, size: size, mtime: mtime, mode: mode,
                          source: .tar(dataOffset: dataOffset))
            case UInt8(ascii: "5"):
                index.add(path: path, kind: .directory, size: 0, mtime: mtime, mode: mode, source: .none)
            case UInt8(ascii: "2"):
                index.add(path: path, kind: .symlink, size: UInt64(link.count), mtime: mtime, mode: 0o755,
                          source: .none, linkTarget: link)
            case UInt8(ascii: "1"):
                // A hard link reads as a copy of the member it names.
                if let parts = ArchiveIndex.components(link), let target = lookup(parts),
                   target.kind == .file {
                    index.add(path: path, kind: .file, size: target.size, mtime: mtime, mode: mode,
                              source: target.source)
                } else {
                    index.statistics.skippedTypes += 1
                }
            default:
                index.statistics.skippedTypes += 1
            }
            try stream.skip((dataSize + 511) / 512 * 512)
        }
    }

    private func lookup(_ parts: [Data]) -> Entry? {
        var current = index.entry(ArchiveIndex.rootID)
        for part in parts {
            guard let id = current?.childIndex[part] else { return nil }
            current = index.entry(id)
        }
        return current
    }
}

