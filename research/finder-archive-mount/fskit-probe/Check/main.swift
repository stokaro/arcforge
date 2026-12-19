// Checks the module's archive readers without FSKit, against a manifest
// that make_fixtures.py writes, and times them as a baseline for reads
// through a mounted volume.
//
//   archive-check ARCHIVE MANIFEST.json     list and read every entry
//   archive-check ARCHIVE --read PATH       time reading one entry

import CryptoKit
import Foundation

func fail(_ text: String) -> Never {
    FileHandle.standardError.write(Data("error: \(text)\n".utf8))
    exit(1)
}

let arguments = CommandLine.arguments
guard arguments.count >= 3 else { fail("usage: archive-check ARCHIVE (MANIFEST | --read PATH)") }
let path = arguments[1]
let fd = open(path, O_RDONLY)
guard fd >= 0 else { fail("cannot open \(path)") }
var info = stat()
fstat(fd, &info)
let started = Date()
let index: ArchiveIndex
do {
    index = try ArchiveIndex.open(fd: fd, fileSize: UInt64(info.st_size), rootTime: 0)
} catch {
    fail("\(error)")
}
let loadSeconds = Date().timeIntervalSince(started)
let cacheFolder = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("archive-check-\(getpid())")
try? FileManager.default.createDirectory(at: cacheFolder, withIntermediateDirectories: true)
defer { try? FileManager.default.removeItem(at: cacheFolder) }

func find(_ path: String) -> Entry? {
    guard let parts = ArchiveIndex.components(Data(path.utf8)) else { return nil }
    var current = index.entry(ArchiveIndex.rootID)
    for part in parts {
        guard let id = current?.childIndex[part] else { return nil }
        current = index.entry(id)
    }
    return current
}

func content(_ entry: Entry) throws -> EntryContent {
    switch (index.format, entry.source) {
    case (.zip, .zip(let header, let method, let compressed)):
        let start = try ZipReader.dataOffset(fd: fd, headerOffset: header)
        if method == 0 { return StoredContent(fd: fd, start: start, size: entry.size) }
        if entry.size <= 1 << 20 {
            return try SmallDeflatedContent(fd: fd, headerOffset: header, compressedSize: compressed, size: entry.size)
        }
        return try DeflatedContent(fd: fd, start: start, compressedSize: compressed, size: entry.size,
                                   cacheFolder: cacheFolder)
    case (.tar, .tar(let start)):
        return StoredContent(fd: fd, start: start, size: entry.size)
    case (.tarGzip, .tar(let start)):
        return TarGzipContent(gzip: index.gzip!, start: start, size: entry.size)
    default:
        throw IndexError.damaged("no content")
    }
}

/// Reads the whole entry in chunks of varying size, as the kernel would.
func digest(_ entry: Entry, chunk: Int) throws -> String {
    let source = try content(entry)
    var hasher = SHA256()
    let buffer = UnsafeMutableRawPointer.allocate(byteCount: 1 << 20, alignment: 16)
    defer { buffer.deallocate() }
    var offset: UInt64 = 0
    var step = chunk
    while offset < entry.size {
        let got = try source.read(at: offset, count: step, into: buffer)
        if got == 0 { throw IndexError.damaged("short entry") }
        hasher.update(bufferPointer: UnsafeRawBufferPointer(start: buffer, count: got))
        offset += UInt64(got)
        step = step == (1 << 20) ? 4096 : min(1 << 20, step * 4)
    }
    return hasher.finalize().map { String(format: "%02x", $0) }.joined()
}

var summary: [String: Any] = [
    "archive": path,
    "format": index.format.rawValue,
    "entries": index.entries.count - 1,
    "load_seconds": loadSeconds,
    "unsafe_names": index.statistics.unsafeNames,
    "duplicates": index.statistics.duplicates,
    "escaping_links": index.statistics.escapingLinks,
    "encrypted": index.statistics.encrypted,
    "legacy_names": index.statistics.legacyNames,
]
if let gzip = index.gzip {
    summary["gzip_points"] = gzip.points.count
    summary["gzip_window_bytes"] = gzip.windowBytes
}

if arguments[2] == "--read" {
    guard arguments.count >= 4, let entry = find(arguments[3]) else { fail("no entry \(arguments.dropFirst(3))") }
    let readStarted = Date()
    let hash = try digest(entry, chunk: 1 << 20)
    summary["read_path"] = arguments[3]
    summary["read_seconds"] = Date().timeIntervalSince(readStarted)
    summary["read_bytes"] = entry.size
    summary["sha256"] = hash
    if let gzip = index.gzip { summary["gzip_decoded_for_reads"] = gzip.decodedForReads }
} else {
    let manifestData = try Data(contentsOf: URL(fileURLWithPath: arguments[2]))
    let manifest = try JSONSerialization.jsonObject(with: manifestData) as! [String: Any]
    let expected = manifest["entries"] as! [[String: Any]]
    var problems: [String] = []
    var checked = 0
    for (n, record) in expected.enumerated() {
        let name = record["path"] as! String
        let kind = record["kind"] as! String
        guard let entry = find(name) else {
            if kind != "absent" { problems.append("missing \(name)") }
            continue
        }
        if kind == "absent" { problems.append("present but should be hidden: \(name)"); continue }
        let actualKind: String
        switch entry.kind {
        case .directory: actualKind = "dir"
        case .file: actualKind = entry.encrypted ? "encrypted" : "file"
        case .symlink: actualKind = "link"
        }
        guard actualKind == kind else { problems.append("\(name): \(actualKind), expected \(kind)"); continue }
        if kind == "file" {
            let size = (record["size"] as! NSNumber).uint64Value
            if entry.size != size { problems.append("\(name): size \(entry.size), expected \(size)"); continue }
            let hash = try digest(entry, chunk: [4096, 1 << 16, 1 << 20][n % 3])
            if hash != record["sha256"] as! String { problems.append("\(name): content differs") }
        }
        if kind == "link", let link = record["link"] as? String {
            if entry.linkTarget != Data(link.utf8) { problems.append("\(name): link target differs") }
        }
        checked += 1
    }
    if let total = manifest["visible_entries"] as? Int, total != index.entries.count - 1 {
        problems.append("\(index.entries.count - 1) entries, expected \(total)")
    }
    summary["checked"] = checked
    summary["problems"] = problems
    if !problems.isEmpty {
        print(String(decoding: try JSONSerialization.data(withJSONObject: summary, options: [.prettyPrinted, .sortedKeys]), as: UTF8.self))
        exit(1)
    }
}
print(String(decoding: try JSONSerialization.data(withJSONObject: summary, options: [.prettyPrinted, .sortedKeys]), as: UTF8.self))
