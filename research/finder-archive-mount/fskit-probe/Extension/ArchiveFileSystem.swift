// The FSKit module: one archive file is one volume.

import Foundation
import FSKit
import os

@main
struct ArchiveFSExtension: UnaryFileSystemExtension {
    var fileSystem: FSUnaryFileSystem & FSUnaryFileSystemOperations {
        ArchiveFileSystem()
    }
}

final class ArchiveFileSystem: FSUnaryFileSystem, FSUnaryFileSystemOperations {
    private var resource: FSPathURLResource?
    private var fd: Int32 = -1

    private static func volumeName(_ url: URL) -> String {
        var name = url.lastPathComponent
        for suffix in [".tar.gz", ".tgz", ".zip", ".tar"] where name.lowercased().hasSuffix(suffix) {
            name = String(name.dropLast(suffix.count))
            break
        }
        return name.isEmpty ? "Archive" : name
    }

    func probeResource(resource: FSResource, replyHandler reply: @escaping (FSProbeResult?, (any Error)?) -> Void) {
        guard let pathResource = resource as? FSPathURLResource else {
            return reply(FSProbeResult.notRecognized, nil)
        }
        let url = pathResource.url
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let probe = open(url.path, O_RDONLY)
        guard probe >= 0 else { return reply(FSProbeResult.notRecognized, nil) }
        defer { close(probe) }
        var head = [UInt8](repeating: 0, count: 512)
        let got = pread(probe, &head, 512, 0)
        let zip = got >= 4 && head[0] == 0x50 && head[1] == 0x4b
        let gzip = got >= 2 && head[0] == 0x1f && head[1] == 0x8b
        let tar = got == 512 && TarReader.isHeader(head)
        guard zip || gzip || tar else { return reply(FSProbeResult.notRecognized, nil) }
        reply(FSProbeResult.usable(name: Self.volumeName(url), containerID: FSContainerIdentifier(uuid: UUID())), nil)
    }

    func loadResource(resource: FSResource, options: FSTaskOptions,
                      replyHandler reply: @escaping (FSVolume?, (any Error)?) -> Void) {
        log.info("loadResource \(options.taskOptions, privacy: .public)")
        guard let pathResource = resource as? FSPathURLResource else { return reply(nil, POSIXError(.EINVAL)) }
        if options.taskOptions.contains("-f") { return reply(nil, POSIXError(.ENOTSUP)) }
        let url = pathResource.url
        guard url.startAccessingSecurityScopedResource() else {
            log.error("no security scope for \(url.path, privacy: .public)")
            return reply(nil, POSIXError(.EACCES))
        }
        let started = Date()
        let descriptor = open(url.path, O_RDONLY)
        guard descriptor >= 0 else {
            url.stopAccessingSecurityScopedResource()
            return reply(nil, POSIXError(POSIXError.Code(rawValue: errno) ?? .EIO))
        }
        var info = stat()
        fstat(descriptor, &info)
        var quarantine: Data?
        let length = fgetxattr(descriptor, "com.apple.quarantine", nil, 0, 0, 0)
        if length > 0 {
            var value = Data(count: length)
            let read = value.withUnsafeMutableBytes { fgetxattr(descriptor, "com.apple.quarantine", $0.baseAddress, length, 0, 0) }
            if read == length { quarantine = value }
        }
        // Settings of an experiment, separated by commas.
        var options: Set<String> = []
        var value = [UInt8](repeating: 0, count: 512)
        let count = fgetxattr(descriptor, "org.arcforge.probe.options", &value, value.count, 0, 0)
        if count > 0 {
            options = Set(String(decoding: value[..<count], as: UTF8.self).split(separator: ",").map(String.init))
        }
        do {
            let index = try ArchiveIndex.open(fd: descriptor, fileSize: UInt64(info.st_size),
                                              rootTime: Int64(info.st_mtimespec.tv_sec))
            let seconds = Date().timeIntervalSince(started)
            log.info("indexed \(index.entries.count - 1) entries in \(seconds, format: .fixed(precision: 3)) s")
            let kind = options.contains("limited-xattr") ? LimitedArchiveVolume.self : ArchiveVolume.self
            let volume = kind.init(index: index, fd: descriptor, archivePath: url.path,
                                       name: Self.volumeName(url), quarantine: quarantine, loadSeconds: seconds,
                                       options: options)
            self.resource = pathResource
            fd = descriptor
            containerStatus = .ready
            reply(volume, nil)
        } catch {
            log.error("index failed: \(String(describing: error), privacy: .public)")
            close(descriptor)
            url.stopAccessingSecurityScopedResource()
            reply(nil, POSIXError(.EFTYPE))
        }
    }

    func unloadResource(resource: FSResource, options: FSTaskOptions,
                        replyHandler reply: @escaping ((any Error)?) -> Void) {
        log.info("unloadResource")
        if fd >= 0 { close(fd); fd = -1 }
        self.resource?.url.stopAccessingSecurityScopedResource()
        self.resource = nil
        reply(nil)
    }
}
