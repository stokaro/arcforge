// A read-only FSKit volume over an archive index.
//
// It uses the FSKit operations protocols of macOS 26 (the "Operations"
// names). macOS 27 deprecates them for the "Handler" protocols.

import Foundation
import FSKit
import os

let log = Logger(subsystem: "com.stokaro.arcforge.probe.mount", category: "volume")

final class ArchiveItem: FSItem {
    let entryID: UInt64

    init(entryID: UInt64) {
        self.entryID = entryID
        super.init()
    }
}

/// Counters that show what Finder, Quick Look and Spotlight ask for. The
/// volume serves them as JSON in a hidden file at its root.
struct VolumeCounters: Codable {
    var lookups = 0
    var lookupMisses = 0
    var missesByKind: [String: Int] = [:]
    var missSamples: [String] = []
    var enumerations = 0
    var enumeratedEntries = 0
    var attributeRequests = 0
    var reads = 0
    var bytesRead: UInt64 = 0
    var filesRead = 0
    var readSamples: [String] = []
    var xattrGets = 0
    var xattrNames: [String: Int] = [:]
    var xattrLists = 0
    var xattrNameLists = 0
    var refusedWrites = 0
    var refusedByOperation: [String: Int] = [:]
    var controlLookups: [String: Int] = [:]
    var opens = 0
    var reclaims = 0
}

/// One directory request, in the order of arrival.
struct ListingCall {
    let time: Double
    let directory: UInt64
    let cookie: UInt64
    let packed: Int
    let attributes: Bool
}

/// Implementing supportedXattrNames(for:) is what turns limited extended
/// attributes on, so only this volume has the method.
final class LimitedArchiveVolume: ArchiveVolume {
    @objc(supportedXattrNamesForItem:)
    func supportedXattrNames(for item: FSItem) -> [FSFileName] {
        count { $0.xattrNameLists += 1 }
        return quarantine == nil ? [] : [FSFileName(data: Self.quarantineName)]
    }
}

class ArchiveVolume: FSVolume, FSVolume.Operations, FSVolume.ReadWriteOperations,
                           FSVolume.XattrOperations, FSVolume.OpenCloseOperations {
    static let statsName = Data(".arcforge-probe-stats".utf8)
    /// Empty files at the root that ask Spotlight and Quick Look to stay
    /// away. The archive's options name those that exist.
    static let controls = [".metadata_never_index", ".ql_disablethumbnails", ".ql_disablecache"]

    let index: ArchiveIndex
    let fd: Int32
    let archivePath: String
    let quarantine: Data?
    let loadSeconds: Double
    let cacheFolder: URL
    let owner = (uid: getuid(), gid: getgid())

    private var items: [UInt64: ArchiveItem] = [:]
    private var contents: [UInt64: EntryContent] = [:]
    private var dataOffsets: [UInt64: UInt64] = [:]
    private var readByEntry: [UInt64: UInt64] = [:]
    private var counters = VolumeCounters()
    private let lock = NSLock()
    private let statsID: UInt64
    private let options: Set<String>
    /// The most entries to return for one directory request.
    private let batch: Int
    private let started = Date()
    private var listings: [ListingCall] = []

    required init(index: ArchiveIndex, fd: Int32, archivePath: String, name: String, quarantine: Data?,
         loadSeconds: Double, options: Set<String>) {
        self.options = options
        batch = options.compactMap { $0.hasPrefix("batch=") ? Int($0.dropFirst(6)) : nil }.first ?? .max
        index.gzip?.solid = options.contains("solid")
        self.index = index
        self.fd = fd
        self.archivePath = archivePath
        self.quarantine = quarantine
        self.loadSeconds = loadSeconds
        statsID = ArchiveIndex.rootID + UInt64(index.entries.count)
        cacheFolder = FileManager.default.temporaryDirectory.appendingPathComponent("arcforge-mount-\(getpid())-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: cacheFolder, withIntermediateDirectories: true)
        super.init(volumeID: FSVolume.Identifier(uuid: UUID()), volumeName: FSFileName(string: name))
    }

    deinit {
        try? FileManager.default.removeItem(at: cacheFolder)
    }

    fileprivate func count(_ body: (inout VolumeCounters) -> Void) {
        lock.lock()
        body(&counters)
        lock.unlock()
    }

    private func refuse(_ operation: String) -> POSIXError {
        count {
            $0.refusedWrites += 1
            $0.refusedByOperation[operation, default: 0] += 1
        }
        return POSIXError(.EROFS)
    }

    private func item(for id: UInt64) -> ArchiveItem {
        lock.lock()
        defer { lock.unlock() }
        if let existing = items[id] { return existing }
        let created = ArchiveItem(entryID: id)
        items[id] = created
        return created
    }

    // MARK: Volume

    var supportedVolumeCapabilities: FSVolume.SupportedCapabilities {
        let capabilities = FSVolume.SupportedCapabilities()
        capabilities.supportsSymbolicLinks = true
        capabilities.supportsHardLinks = false
        capabilities.supportsPersistentObjectIDs = true
        capabilities.supportsFastStatFS = true
        capabilities.supports2TBFiles = true
        capabilities.supports64BitObjectIDs = true
        capabilities.supportsHiddenFiles = false
        capabilities.doesNotSupportImmutableFiles = true
        capabilities.doesNotSupportSettingFilePermissions = true
        // An archive can hold "Read Me" and "README"; both stay visible.
        capabilities.caseFormat = .sensitive
        // Options to find out which capability changes what Finder does.
        if options.contains("no-persistent-ids") { capabilities.supportsPersistentObjectIDs = false }
        if options.contains("case-insensitive") { capabilities.caseFormat = .insensitiveCasePreserving }
        if options.contains("all-capabilities") {
            capabilities.supportsHardLinks = true
            capabilities.supportsJournal = true
            capabilities.supportsActiveJournal = true
            capabilities.supportsSparseFiles = true
            capabilities.supportsZeroRuns = true
            capabilities.supportsHiddenFiles = true
            capabilities.supportsDocumentID = true
            capabilities.supportsSharedSpace = true
            capabilities.supportsVolumeGroups = true
            capabilities.doesNotSupportSettingFilePermissions = false
            capabilities.doesNotSupportImmutableFiles = false
        }
        return capabilities
    }

    var volumeStatistics: FSStatFSResult {
        let result = FSStatFSResult(fileSystemTypeName: "arcforgefs")
        result.blockSize = 4096
        result.ioSize = 1 << 20
        result.totalBlocks = (index.totalSize + 4095) / 4096
        result.usedBlocks = result.totalBlocks
        result.availableBlocks = 0
        result.freeBlocks = 0
        result.totalBytes = result.totalBlocks * 4096
        result.usedBytes = result.totalBytes
        result.availableBytes = 0
        result.freeBytes = 0
        result.totalFiles = UInt64(index.entries.count)
        result.freeFiles = 0
        return result
    }

    var maximumLinkCount: Int { 1 }
    var maximumNameLength: Int { 255 }
    var restrictsOwnershipChanges: Bool { true }
    var truncatesLongNames: Bool { false }
    var maximumFileSizeInBits: Int { 64 }

    /// Ask FSKit for a read-only mount (macOS 26.4 and later).
    var requestedMountOptions: FSVolume.MountOptions { [.readOnly] }

    func activate(options: FSTaskOptions, replyHandler reply: @escaping (FSItem?, (any Error)?) -> Void) {
        log.info("activate \(options.taskOptions, privacy: .public)")
        reply(item(for: ArchiveIndex.rootID), nil)
    }

    func deactivate(options: FSDeactivateOptions = [], replyHandler reply: @escaping ((any Error)?) -> Void) {
        log.info("deactivate")
        reply(nil)
    }

    func mount(options: FSTaskOptions, replyHandler reply: @escaping ((any Error)?) -> Void) {
        log.info("mount \(options.taskOptions, privacy: .public)")
        reply(nil)
    }

    func unmount(replyHandler reply: @escaping () -> Void) {
        log.info("unmount")
        // For volumes whose extended attributes cannot carry the counters.
        try? statsJSON().write(to: FileManager.default.temporaryDirectory.appendingPathComponent("last-stats.json"))
        lock.lock()
        contents.removeAll()
        lock.unlock()
        reply()
    }

    func synchronize(flags: FSSyncFlags, replyHandler reply: @escaping ((any Error)?) -> Void) {
        reply(nil)
    }

    // MARK: Items

    private func attributes(of id: UInt64, wanted: FSItem.GetAttributesRequest?) -> FSItem.Attributes {
        let attributes = FSItem.Attributes()
        attributes.uid = owner.uid
        attributes.gid = owner.gid
        attributes.fileID = FSItem.Identifier(rawValue: id) ?? .invalid
        attributes.linkCount = 1
        attributes.flags = 0
        if options.contains("limited-xattr") { attributes.supportsLimitedXAttrs = true }
        if id == statsID {
            attributes.type = .file
            attributes.mode = 0o444
            attributes.size = 65536
            attributes.allocSize = 65536
            attributes.parentID = .rootDirectory
            return attributes
        }
        if id > statsID {
            attributes.type = .file
            attributes.mode = 0o444
            attributes.parentID = .rootDirectory
            return attributes
        }
        guard let entry = index.entry(id) else { return attributes }
        var time = timespec(tv_sec: Int(entry.mtime), tv_nsec: 0)
        switch entry.kind {
        case .directory:
            attributes.type = .directory
            attributes.linkCount = 2
            attributes.size = UInt64(entry.children.count + 2) * 32
        case .file:
            attributes.type = .file
            attributes.size = entry.size
        case .symlink:
            attributes.type = .symlink
            attributes.size = UInt64(entry.linkTarget?.count ?? 0)
        }
        attributes.allocSize = (attributes.size + 4095) / 4096 * 4096
        // An entry ArcForge cannot read without a password stays visible
        // but unreadable.
        attributes.mode = entry.encrypted ? 0 : UInt32(entry.mode & 0o777)
        attributes.parentID = id == ArchiveIndex.rootID ? .parentOfRoot : (FSItem.Identifier(rawValue: entry.parent) ?? .invalid)
        attributes.modifyTime = time
        attributes.changeTime = time
        attributes.birthTime = time
        attributes.accessTime = time
        time.tv_sec = 0
        attributes.backupTime = time
        attributes.addedTime = time
        return attributes
    }

    func getAttributes(_ desiredAttributes: FSItem.GetAttributesRequest, of item: FSItem,
                       replyHandler reply: @escaping (FSItem.Attributes?, (any Error)?) -> Void) {
        guard let archiveItem = item as? ArchiveItem else { return reply(nil, POSIXError(.EINVAL)) }
        count { $0.attributeRequests += 1 }
        reply(attributes(of: archiveItem.entryID, wanted: desiredAttributes), nil)
    }

    func setAttributes(_ newAttributes: FSItem.SetAttributesRequest, on item: FSItem,
                       replyHandler reply: @escaping (FSItem.Attributes?, (any Error)?) -> Void) {
        reply(nil, refuse("setAttributes"))
    }

    private static func missKind(_ name: Data) -> String {
        let text = String(decoding: name, as: UTF8.self)
        if text == ".DS_Store" { return ".DS_Store" }
        if text.hasPrefix("._") { return "._ (AppleDouble)" }
        if text.hasPrefix(".") { return "other dot name" }
        return "other"
    }

    func lookupItem(named name: FSFileName, inDirectory directory: FSItem,
                    replyHandler reply: @escaping (FSItem?, FSFileName?, (any Error)?) -> Void) {
        guard let parent = directory as? ArchiveItem else { return reply(nil, nil, POSIXError(.EINVAL)) }
        count { $0.lookups += 1 }
        if parent.entryID == ArchiveIndex.rootID && name.data == Self.statsName {
            return reply(item(for: statsID), name, nil)
        }
        if parent.entryID == ArchiveIndex.rootID,
           let control = Self.controls.firstIndex(where: { Data($0.utf8) == name.data && options.contains($0) }) {
            count { $0.controlLookups[Self.controls[control], default: 0] += 1 }
            return reply(item(for: statsID + 1 + UInt64(control)), name, nil)
        }
        guard let entry = index.entry(parent.entryID), let id = entry.childIndex[name.data] else {
            count {
                $0.lookupMisses += 1
                $0.missesByKind[Self.missKind(name.data), default: 0] += 1
                if $0.missSamples.count < 40 { $0.missSamples.append(String(decoding: name.data, as: UTF8.self)) }
            }
            return reply(nil, nil, POSIXError(.ENOENT))
        }
        reply(item(for: id), name, nil)
    }

    func reclaimItem(_ item: FSItem, replyHandler reply: @escaping ((any Error)?) -> Void) {
        guard let archiveItem = item as? ArchiveItem else { return reply(nil) }
        lock.lock()
        items.removeValue(forKey: archiveItem.entryID)
        contents.removeValue(forKey: archiveItem.entryID)
        counters.reclaims += 1
        lock.unlock()
        reply(nil)
    }

    func readSymbolicLink(_ item: FSItem, replyHandler reply: @escaping (FSFileName?, (any Error)?) -> Void) {
        guard let archiveItem = item as? ArchiveItem, let entry = index.entry(archiveItem.entryID),
              let target = entry.linkTarget else {
            return reply(nil, POSIXError(.EINVAL))
        }
        reply(FSFileName(data: target), nil)
    }

    func createItem(named name: FSFileName, type: FSItem.ItemType, inDirectory directory: FSItem,
                    attributes newAttributes: FSItem.SetAttributesRequest,
                    replyHandler reply: @escaping (FSItem?, FSFileName?, (any Error)?) -> Void) {
        reply(nil, nil, refuse("create \(String(decoding: name.data, as: UTF8.self))"))
    }

    func createSymbolicLink(named name: FSFileName, inDirectory directory: FSItem,
                            attributes newAttributes: FSItem.SetAttributesRequest, linkContents contents: FSFileName,
                            replyHandler reply: @escaping (FSItem?, FSFileName?, (any Error)?) -> Void) {
        reply(nil, nil, refuse("createSymbolicLink"))
    }

    func createLink(to item: FSItem, named name: FSFileName, inDirectory directory: FSItem,
                    replyHandler reply: @escaping (FSFileName?, (any Error)?) -> Void) {
        reply(nil, refuse("createLink"))
    }

    func removeItem(_ item: FSItem, named name: FSFileName, fromDirectory directory: FSItem,
                    replyHandler reply: @escaping ((any Error)?) -> Void) {
        reply(refuse("remove"))
    }

    func renameItem(_ item: FSItem, inDirectory sourceDirectory: FSItem, named sourceName: FSFileName,
                    to destinationName: FSFileName, inDirectory destinationDirectory: FSItem, overItem: FSItem?,
                    replyHandler reply: @escaping (FSFileName?, (any Error)?) -> Void) {
        reply(nil, refuse("rename"))
    }

    func enumerateDirectory(_ directory: FSItem, startingAt cookie: FSDirectoryCookie, verifier: FSDirectoryVerifier,
                            attributes: FSItem.GetAttributesRequest?, packer: FSDirectoryEntryPacker,
                            replyHandler reply: @escaping (FSDirectoryVerifier, (any Error)?) -> Void) {
        guard let archiveItem = directory as? ArchiveItem, let entry = index.entry(archiveItem.entryID) else {
            return reply(FSDirectoryVerifier(0), POSIXError(.EINVAL))
        }
        count { $0.enumerations += 1 }
        // Positions: 0 is ".", 1 is "..", 2 + i is child i. With attributes,
        // "." and ".." are not packed.
        var position = Int(cookie.rawValue)
        if attributes != nil && position < 2 { position = 2 }
        let verifierValue = FSDirectoryVerifier(1)
        var packed = 0
        while packed < batch {
            let next = FSDirectoryCookie(UInt64(position + 1))
            var ok: Bool
            if position == 0 {
                ok = packer.packEntry(name: FSFileName(string: "."), itemType: .directory,
                                      itemID: FSItem.Identifier(rawValue: entry.id) ?? .invalid,
                                      nextCookie: next, attributes: nil)
            } else if position == 1 {
                let parentID = entry.id == ArchiveIndex.rootID ? entry.id : entry.parent
                ok = packer.packEntry(name: FSFileName(string: ".."), itemType: .directory,
                                      itemID: FSItem.Identifier(rawValue: parentID) ?? .invalid,
                                      nextCookie: next, attributes: nil)
            } else if position - 2 < entry.children.count {
                let childID = entry.children[position - 2]
                guard let child = index.entry(childID) else { break }
                let type: FSItem.ItemType = child.kind == .directory ? .directory : (child.kind == .symlink ? .symlink : .file)
                ok = packer.packEntry(name: FSFileName(data: child.name), itemType: type,
                                      itemID: FSItem.Identifier(rawValue: childID) ?? .invalid, nextCookie: next,
                                      attributes: attributes == nil ? nil : self.attributes(of: childID, wanted: attributes))
            } else {
                break
            }
            if !ok { break }
            packed += 1
            position += 1
        }
        count { $0.enumeratedEntries += packed }
        lock.lock()
        if listings.count < 200_000 {
            listings.append(ListingCall(time: Date().timeIntervalSince(started), directory: archiveItem.entryID,
                                        cookie: cookie.rawValue, packed: packed, attributes: attributes != nil))
        }
        lock.unlock()
        reply(verifierValue, nil)
    }

    // MARK: Open and close

    var isOpenCloseInhibited: Bool {
        get { false }
        set {}
    }

    func openItem(_ item: FSItem, modes: FSVolume.OpenModes, replyHandler reply: @escaping ((any Error)?) -> Void) {
        if modes.contains(.write) { return reply(refuse("open for writing")) }
        count { $0.opens += 1 }
        reply(nil)
    }

    func closeItem(_ item: FSItem, modes: FSVolume.OpenModes, replyHandler reply: @escaping ((any Error)?) -> Void) {
        reply(nil)
    }

    // MARK: Read and write

    private func content(for entry: Entry) throws -> EntryContent {
        lock.lock()
        if let existing = contents[entry.id] {
            lock.unlock()
            return existing
        }
        lock.unlock()
        let created: EntryContent
        switch (index.format, entry.source) {
        case (.zip, .zip(let header, let method, let compressed)):
            let start = try ZipReader.dataOffset(fd: fd, headerOffset: header)
            switch method {
            case 0: created = StoredContent(fd: fd, start: start, size: entry.size)
            case 8 where entry.size <= 1 << 20:
                created = try SmallDeflatedContent(fd: fd, headerOffset: header, compressedSize: compressed,
                                                   size: entry.size)
            case 8: created = try DeflatedContent(fd: fd, start: start, compressedSize: compressed,
                                                  size: entry.size, cacheFolder: cacheFolder)
            default: throw POSIXError(.ENOTSUP)
            }
        case (.tar, .tar(let start)):
            created = StoredContent(fd: fd, start: start, size: entry.size)
        case (.tarGzip, .tar(let start)):
            guard let gzip = index.gzip else { throw POSIXError(.EIO) }
            created = TarGzipContent(gzip: gzip, start: start, size: entry.size)
        default:
            throw POSIXError(.EIO)
        }
        lock.lock()
        defer { lock.unlock() }
        if let raced = contents[entry.id] { return raced }
        contents[entry.id] = created
        return created
    }

    func read(from item: FSItem, at offset: off_t, length: Int, into buffer: FSMutableFileDataBuffer,
              replyHandler reply: @escaping (Int, (any Error)?) -> Void) {
        guard let archiveItem = item as? ArchiveItem else { return reply(0, POSIXError(.EINVAL)) }
        if archiveItem.entryID == statsID {
            let data = statsJSON()
            var copied = 0
            if offset < data.count {
                copied = min(length, data.count - Int(offset))
                buffer.withUnsafeMutableBytes { target in
                    data.withUnsafeBytes { source in
                        target.baseAddress!.copyMemory(from: source.baseAddress! + Int(offset), byteCount: copied)
                    }
                }
            }
            return reply(copied, nil)
        }
        guard let entry = index.entry(archiveItem.entryID), entry.kind == .file else {
            return reply(0, archiveItem.entryID > statsID ? nil : POSIXError(.EISDIR))
        }
        if entry.encrypted { return reply(0, POSIXError(.EACCES)) }
        do {
            let source = try content(for: entry)
            var got = 0
            var failure: Error?
            buffer.withUnsafeMutableBytes { target in
                do {
                    got = try source.read(at: UInt64(offset), count: min(length, target.count), into: target.baseAddress!)
                } catch {
                    failure = error
                }
            }
            if let failure { throw failure }
            lock.lock()
            counters.reads += 1
            counters.bytesRead += UInt64(got)
            if readByEntry[entry.id] == nil {
                counters.filesRead += 1
                if counters.readSamples.count < 40 {
                    counters.readSamples.append(String(decoding: entry.name, as: UTF8.self))
                }
            }
            readByEntry[entry.id, default: 0] += UInt64(got)
            lock.unlock()
            reply(got, nil)
        } catch {
            log.error("read \(String(decoding: entry.name, as: UTF8.self), privacy: .public): \(error, privacy: .public)")
            reply(0, error)
        }
    }

    func write(contents: Data, to item: FSItem, at offset: off_t,
               replyHandler reply: @escaping (Int, (any Error)?) -> Void) {
        reply(0, refuse("write"))
    }

    // MARK: Extended attributes

    var xattrOperationsInhibited: Bool {
        get { options.contains("no-xattr") }
        set {}
    }


    fileprivate static let quarantineName = Data("com.apple.quarantine".utf8)
    /// The kernel keeps file data of the volume in its cache, so reads of
    /// the statistics file return the first snapshot. Extended attributes
    /// reach the module on every call: this one returns fresh counters.
    private static let statsXattrName = Data("org.arcforge.probe.stats".utf8)

    func getXattr(named name: FSFileName, of item: FSItem, replyHandler reply: @escaping (Data?, (any Error)?) -> Void) {
        if name.data == Self.statsXattrName, (item as? ArchiveItem)?.entryID == ArchiveIndex.rootID {
            var data = statsJSON()
            while data.last == 0x20 || data.last == 0x0a { data.removeLast() }
            return reply(data, nil)
        }
        // Pages of the listing trace: time, directory, cookie, entries, attributes.
        let text = String(decoding: name.data, as: UTF8.self)
        if text.hasPrefix("org.arcforge.probe.trace."), let page = Int(text.split(separator: ".").last ?? "") {
            lock.lock()
            let rows = listings.dropFirst(page * 1000).prefix(1000)
            lock.unlock()
            if rows.isEmpty { return reply(nil, POSIXError(.ENOATTR)) }
            let lines = rows.map { String(format: "%.4f %llu %llu %d %d", $0.time, $0.directory, $0.cookie, $0.packed, $0.attributes ? 1 : 0) }
            return reply(Data(lines.joined(separator: "\n").utf8), nil)
        }
        count {
            $0.xattrGets += 1
            $0.xattrNames[String(decoding: name.data, as: UTF8.self), default: 0] += 1
        }
        // Every item carries the archive's download mark, as files that
        // Archive Utility extracts do.
        if name.data == Self.quarantineName, let quarantine {
            return reply(quarantine, nil)
        }
        reply(nil, POSIXError(.ENOATTR))
    }

    func setXattr(named name: FSFileName, to value: Data?, on item: FSItem, policy: FSVolume.SetXattrPolicy,
                  replyHandler reply: @escaping ((any Error)?) -> Void) {
        reply(refuse("setXattr \(String(decoding: name.data, as: UTF8.self))"))
    }

    func listXattrs(of item: FSItem, replyHandler reply: @escaping ([FSFileName]?, (any Error)?) -> Void) {
        count { $0.xattrLists += 1 }
        reply(quarantine == nil ? [] : [FSFileName(data: Self.quarantineName)], nil)
    }

    // MARK: Statistics

    private func statsJSON() -> Data {
        lock.lock()
        let snapshot = counters
        let cached = contents.values.reduce(UInt64(0)) { $0 + $1.cachedBytes }
        let liveItems = items.count
        let liveContents = contents.count
        lock.unlock()
        var usage = rusage()
        getrusage(RUSAGE_SELF, &usage)
        var report: [String: Any] = [
            "archive": archivePath,
            "format": index.format.rawValue,
            "entries": index.entries.count - 1,
            "load_seconds": loadSeconds,
            "uncompressed_bytes": index.totalSize,
            "unsafe_names": index.statistics.unsafeNames,
            "duplicates": index.statistics.duplicates,
            "escaping_links": index.statistics.escapingLinks,
            "encrypted": index.statistics.encrypted,
            "legacy_names": index.statistics.legacyNames,
            "skipped_types": index.statistics.skippedTypes,
            "live_items": liveItems,
            "live_contents": liveContents,
            "cached_bytes": cached,
            "max_rss_bytes": usage.ru_maxrss,
            "pid": getpid(),
            "cache_folder": cacheFolder.path,
            "options": options.sorted(),
            "listing_calls": listings.count,
        ]
        if let gzip = index.gzip {
            report["gzip_points"] = gzip.points.count
            report["gzip_window_bytes"] = gzip.windowBytes
            report["gzip_decoded_for_reads"] = gzip.decodedForReads
            report["tar_bytes"] = gzip.totalOut
        }
        if let encoded = try? JSONEncoder().encode(snapshot),
           let object = try? JSONSerialization.jsonObject(with: encoded) {
            report["counters"] = object
        }
        var data = (try? JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])) ?? Data()
        data.append(contentsOf: [UInt8](repeating: 0x20, count: max(0, 65535 - data.count)))
        data.append(0x0a)
        return data
    }
}
