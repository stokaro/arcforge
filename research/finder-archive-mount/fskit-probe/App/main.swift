// The probe's host application. It contains the FSKit module, mounts an
// archive with it and opens the volume in Finder.
//
//   ArchiveMount mount ARCHIVE [MOUNTPOINT]   mount with /sbin/mount (macOS 26)
//   ArchiveMount mount-api ARCHIVE            mount with FSClient (macOS 27)
//   ArchiveMount unmount MOUNTPOINT
//   ArchiveMount extensions                   list the FSKit modules
//
// Without arguments it runs as an application: an archive opened with it
// (double-click, Open With, `open -a`) is mounted and shown in Finder.

import AppKit
import FSKit
import Foundation

let moduleID = "com.stokaro.arcforge.probe.mount.fs"

struct ProbeError: Error, CustomStringConvertible {
    let description: String
}

func logLine(_ text: String) {
    let line = "\(ISO8601DateFormatter().string(from: Date())) \(text)\n"
    FileHandle.standardError.write(Data(line.utf8))
    let logs = FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("Logs", isDirectory: true)
    try? FileManager.default.createDirectory(at: logs, withIntermediateDirectories: true)
    let file = logs.appendingPathComponent("ArchiveMountProbe.log")
    if let handle = try? FileHandle(forWritingTo: file) {
        handle.seekToEndOfFile()
        handle.write(Data(line.utf8))
        try? handle.close()
    } else {
        try? Data(line.utf8).write(to: file)
    }
}

func volumeName(_ archive: URL) -> String {
    var name = archive.lastPathComponent
    for suffix in [".tar.gz", ".tgz", ".zip", ".tar"] where name.lowercased().hasSuffix(suffix) {
        name = String(name.dropLast(suffix.count))
        break
    }
    return name.isEmpty ? "Archive" : name
}

/// Runs a program and returns its status and combined output.
func run(_ path: String, _ arguments: [String]) throws -> (Int32, String) {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: path)
    process.arguments = arguments
    let pipe = Pipe()
    process.standardOutput = pipe
    process.standardError = pipe
    try process.run()
    let output = pipe.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    return (process.terminationStatus, String(decoding: output, as: UTF8.self))
}

/// macOS 26: FSKit has no mount call for applications, so mount(8) does it.
func mountWithCommand(_ archive: URL, at requested: URL?) throws -> (URL, Double) {
    let mountpoint = requested ?? FileManager.default.temporaryDirectory
        .appendingPathComponent("ArcForge Mounts", isDirectory: true)
        .appendingPathComponent(UUID().uuidString, isDirectory: true)
        .appendingPathComponent(volumeName(archive), isDirectory: true)
    try FileManager.default.createDirectory(at: mountpoint, withIntermediateDirectories: true)
    let started = Date()
    let (status, output) = try run("/sbin/mount", ["-F", "-t", "arcforgefs", "-o", "rdonly,nosuid,nodev",
                                                    archive.path, mountpoint.path])
    let seconds = Date().timeIntervalSince(started)
    guard status == 0 else {
        try? FileManager.default.removeItem(at: mountpoint)
        throw ProbeError(description: "mount exited with \(status): \(output.trimmingCharacters(in: .whitespacesAndNewlines))")
    }
    return (mountpoint, seconds)
}

/// macOS 27: FSClient mounts into /Volumes. Needs com.apple.developer.fskit.mount.
func mountWithAPI(_ archive: URL) async throws -> (URL, Double) {
    guard #available(macOS 27.0, *) else {
        throw ProbeError(description: "FSClient.mountSingleVolume needs macOS 27")
    }
    let started = Date()
    let resource = FSPathURLResource(url: archive, writable: false)
    let url = try await FSClient.shared.mountSingleVolume(resource: resource, bundleID: moduleID, options: ["-o", "rdonly"])
    return (url, Date().timeIntervalSince(started))
}

func listExtensions() async throws {
    let modules = try await FSClient.shared.installedExtensions
    for module in modules {
        print("\(module.bundleIdentifier) enabled=\(module.isEnabled)")
    }
    if modules.isEmpty { print("no FSKit modules") }
}

func openInFinder(_ mountpoint: URL) -> Double {
    let started = Date()
    NSWorkspace.shared.open(mountpoint)
    return Date().timeIntervalSince(started)
}

final class Delegate: NSObject, NSApplicationDelegate {
    func application(_ application: NSApplication, open urls: [URL]) {
        for url in urls {
            do {
                let (mountpoint, seconds) = try mountWithCommand(url, at: nil)
                logLine("mounted \(url.path) at \(mountpoint.path) in \(String(format: "%.3f", seconds)) s")
                _ = openInFinder(mountpoint)
            } catch {
                logLine("mount \(url.path) failed: \(error)")
                let alert = NSAlert()
                alert.messageText = "The archive could not be opened in Finder."
                alert.informativeText = "\(error)"
                alert.runModal()
            }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) { NSApp.terminate(nil) }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 10) { NSApp.terminate(nil) }
    }
}

func main() async -> Int32 {
    let arguments = Array(CommandLine.arguments.dropFirst())
    guard let command = arguments.first, !command.hasPrefix("-psn") else {
        let delegate = Delegate()
        await MainActor.run {
            NSApplication.shared.delegate = delegate
            NSApplication.shared.run()
        }
        return 0
    }
    do {
        switch command {
        case "mount" where arguments.count >= 2:
            let archive = URL(fileURLWithPath: arguments[1]).standardizedFileURL
            let requested = arguments.count >= 3 ? URL(fileURLWithPath: arguments[2]) : nil
            let (mountpoint, seconds) = try mountWithCommand(archive, at: requested)
            print("{\"mountpoint\": \"\(mountpoint.path)\", \"mount_seconds\": \(seconds)}")
        case "mount-api" where arguments.count >= 2:
            let archive = URL(fileURLWithPath: arguments[1]).standardizedFileURL
            let (mountpoint, seconds) = try await mountWithAPI(archive)
            print("{\"mountpoint\": \"\(mountpoint.path)\", \"mount_seconds\": \(seconds)}")
        case "unmount" where arguments.count >= 2:
            let (status, output) = try run("/sbin/umount", [arguments[1]])
            print(output, terminator: "")
            return status
        case "extensions":
            try await listExtensions()
        default:
            print("usage: ArchiveMount mount ARCHIVE [MOUNTPOINT] | mount-api ARCHIVE | unmount MOUNTPOINT | extensions")
            return 2
        }
    } catch {
        FileHandle.standardError.write(Data("error: \(error)\n".utf8))
        return 1
    }
    return 0
}

exit(await main())
