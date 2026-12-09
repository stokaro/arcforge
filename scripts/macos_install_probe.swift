// Launch Services, window and Trash queries for
// scripts/check_macos_dmg_install.py. Each command prints one JSON object.
//
//   handlers TYPE...    the default app and every app that opens each type
//   files PATH...       the content type, default app and apps for each file
//   window PID TITLE    the on-screen window of PID with that title, if any
//   trash PATH          move PATH to the Trash, as Finder's Move to Trash does
//
// It changes nothing but the Trash command's path. Build with
// `xcrun swiftc scripts/macos_install_probe.swift -o probe`.

import AppKit
import CoreGraphics
import Foundation
import UniformTypeIdentifiers

func emit(_ value: [String: Any]) {
    let bytes = try! JSONSerialization.data(withJSONObject: value, options: [.prettyPrinted, .sortedKeys])
    FileHandle.standardOutput.write(bytes)
    FileHandle.standardOutput.write(Data([10]))
}

func fail(_ reason: String) -> Never {
    emit(["status": "failed", "reason": reason])
    exit(2)
}

let arguments = Array(CommandLine.arguments.dropFirst())
guard let command = arguments.first else {
    fail("expected handlers, files, window or trash")
}
let workspace = NSWorkspace.shared

switch command {
case "handlers":
    var types: [String: Any] = [:]
    for identifier in arguments.dropFirst() {
        guard let type = UTType(identifier) else {
            types[identifier] = ["known": false]
            continue
        }
        types[identifier] = [
            "known": true,
            "declared": type.isDeclared,
            "dynamic": type.isDynamic,
            "default": workspace.urlForApplication(toOpen: type)?.path as Any? ?? NSNull(),
            "handlers": workspace.urlsForApplications(toOpen: type).map(\.path).sorted(),
        ]
    }
    emit(["status": "observed", "types": types])
case "files":
    var files: [String: Any] = [:]
    for path in arguments.dropFirst() {
        let url = URL(fileURLWithPath: path)
        let type = try? url.resourceValues(forKeys: [.contentTypeKey]).contentType
        files[url.lastPathComponent] = [
            "content_type": type?.identifier as Any? ?? NSNull(),
            "default": workspace.urlForApplication(toOpen: url)?.path as Any? ?? NSNull(),
            "handlers": workspace.urlsForApplications(toOpen: url).map(\.path).sorted(),
        ]
    }
    emit(["status": "observed", "files": files])
case "window":
    guard arguments.count == 3, let pid = Int32(arguments[1]) else {
        fail("window takes a process ID and a title")
    }
    let windows = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
    ) as? [[String: Any]] ?? []
    let matching = windows.filter {
        ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid
            && ($0[kCGWindowLayer as String] as? NSNumber)?.intValue == 0
            && ($0[kCGWindowName as String] as? String) == arguments[2]
    }
    emit([
        "status": matching.count == 1 ? "observed" : "absent",
        "matching": matching.count,
        "window_id": (matching.first?[kCGWindowNumber as String] as? NSNumber)?.intValue as Any? ?? NSNull(),
        "bounds": matching.first?[kCGWindowBounds as String] ?? NSNull(),
        "screen_recording": CGPreflightScreenCaptureAccess(),
    ])
case "trash":
    guard arguments.count == 2 else {
        fail("trash takes one path")
    }
    var resulting: NSURL?
    do {
        try FileManager.default.trashItem(at: URL(fileURLWithPath: arguments[1]), resultingItemURL: &resulting)
        emit(["status": "trashed", "trashed_to": resulting?.path as Any? ?? NSNull()])
    } catch {
        fail("\(error)")
    }
default:
    fail("unknown command \(command)")
}
