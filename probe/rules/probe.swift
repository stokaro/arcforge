// A small application with the entitlements of ArcForge's App Store variant.
// It gets a file or a folder through an open event, as from Finder, and
// records which file operations the sandbox allows with that grant.
import AppKit
import Darwin

let home = NSHomeDirectory()
let command = ProcessInfo.processInfo.environment["PROBE"] ?? CommandLine.arguments.dropFirst().first ?? "none"
var lines: [[String: Any]] = []

func note(_ name: String, _ value: Any) {
    lines.append(["step": name, "result": value])
}
func err(_ result: Int32) -> String { result < 0 ? "errno \(errno) \(String(cString: strerror(errno)))" : "ok" }
func finish() -> Never {
    let data = try! JSONSerialization.data(withJSONObject: lines, options: [.prettyPrinted, .sortedKeys])
    try! data.write(to: URL(fileURLWithPath: home + "/result-\(command).json"))
    exit(0)
}
func xattrs(_ path: String) -> [String: String] {
    var found: [String: String] = [:]
    let size = listxattr(path, nil, 0, 0)
    guard size > 0 else { return found }
    var names = [CChar](repeating: 0, count: size)
    listxattr(path, &names, size, 0)
    for name in String(decoding: names.map { UInt8(bitPattern: $0) }, as: UTF8.self).split(separator: "\0").map(String.init) {
        let length = getxattr(path, name, nil, 0, 0, 0)
        var value = [UInt8](repeating: 0, count: max(length, 1))
        getxattr(path, name, &value, length, 0, 0)
        found[name] = name == "com.apple.quarantine" ? String(decoding: value.prefix(length), as: UTF8.self) : "\(length) bytes"
    }
    return found
}
func describe(_ path: String) -> [String: Any] {
    var info = stat()
    guard lstat(path, &info) == 0 else { return ["stat": "errno \(errno)"] }
    return ["inode": info.st_ino, "device": info.st_dev, "mode": String(info.st_mode, radix: 8), "size": info.st_size, "xattrs": xattrs(path)]
}
func read(_ path: String) -> String {
    let fd = open(path, O_RDONLY)
    if fd < 0 { return err(-1) }
    defer { close(fd) }
    var buffer = [UInt8](repeating: 0, count: 64)
    let count = Darwin.read(fd, &buffer, 64)
    return count < 0 ? err(-1) : String(decoding: buffer.prefix(count), as: UTF8.self)
}
@discardableResult
func write(_ path: String, _ text: String, mode: mode_t = 0o644, flags: Int32 = O_CREAT | O_WRONLY | O_TRUNC) -> String {
    let fd = open(path, flags, mode)
    if fd < 0 { return err(-1) }
    defer { close(fd) }
    let bytes = Array(text.utf8)
    return Darwin.write(fd, bytes, bytes.count) < 0 ? err(-1) : "ok"
}
func staging(_ url: URL) -> URL? {
    do {
        let folder = try FileManager.default.url(for: .itemReplacementDirectory, in: .userDomainMask, appropriateFor: url, create: true)
        note("replacement folder", folder.path)
        note("replacement folder is", describe(folder.path))
        return folder
    } catch {
        note("replacement folder", "refused: \(error)")
        return nil
    }
}

func can(_ path: String) -> String { "read \(err(access(path, R_OK))), write \(err(access(path, W_OK)))" }

/// The download mark through the system's own interface.
func mark(_ path: String) -> String {
    var url = URL(fileURLWithPath: path)
    var values = URLResourceValues()
    values.quarantineProperties = [kLSQuarantineAgentNameKey as String: "Safari", kLSQuarantineTypeKey as String: kLSQuarantineTypeWebDownload as String]
    do { try url.setResourceValues(values) } catch { return "refused: \(error)" }
    return "\(xattrs(path))"
}
func marks(_ path: String) {
    note("new file", describe(path))
    note("  setxattr quarantine", err(setxattr(path, "com.apple.quarantine", "0081;6b1c0000;Safari;", 21, 0, 0))); note("  now", xattrs(path))
    note("  quarantineProperties", mark(path))
    note("  read back", { () -> String in (try? URL(fileURLWithPath: path).resourceValues(forKeys: [.quarantinePropertiesKey]).quarantineProperties).map { "\($0 ?? [:])" } ?? "none" }())
    note("  setxattr after it", err(setxattr(path, "com.apple.quarantine", "0081;6b1c0000;Safari;", 21, 0, 0))); note("  now", xattrs(path))
}
/// An application that only says that it was started.
func bundle(_ folder: String, _ name: String) {
    let root = "\(folder)/\(name).app"
    try? FileManager.default.createDirectory(atPath: root + "/Contents/MacOS", withIntermediateDirectories: true)
    write(root + "/Contents/Info.plist", "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>com.stokaro.hello.\(name)</string><key>CFBundleExecutable</key><string>hello</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>\n")
    write(root + "/Contents/MacOS/hello", "#!/bin/sh\ntouch /tmp/arcforge-ran-\(name)\n", mode: 0o755)
}

/// Everything a save needs, with a grant for `url` only.
func file(_ url: URL) {
    let path = url.path, parent = url.deletingLastPathComponent().path, leaf = url.lastPathComponent
    note("access granted", can(path)); note("access folder", can(parent)); note("access not granted", can(parent + "/other.txt")); note("access absent", can(parent + "/absent"))
    note("access container", can(home)); note("access /Applications", can("/Applications")); note("access /Users/Shared", can("/Users/Shared"))
    note("granted", describe(path)); note("read", read(path))
    for (name, flags) in [("O_RDONLY", O_RDONLY), ("O_SEARCH", O_SEARCH), ("O_EVTONLY", O_EVTONLY), ("O_RDONLY|O_DIRECTORY|O_CLOEXEC", O_RDONLY | O_DIRECTORY | O_CLOEXEC)] {
        let fd = open(parent, flags)
        note("open folder \(name)", err(fd))
        if fd >= 0 {
            var info = stat()
            note("  fstatat granted", err(fstatat(fd, leaf, &info, AT_SYMLINK_NOFOLLOW)))
            let inner = openat(fd, leaf, O_RDONLY | O_NOFOLLOW)
            note("  openat granted", err(inner)); if inner >= 0 { close(inner) }
            let other = openat(fd, "other.txt", O_RDONLY | O_NOFOLLOW)
            note("  openat not granted", err(other)); if other >= 0 { close(other) }
            let new = openat(fd, ".arcforge-save-1", O_CREAT | O_EXCL | O_WRONLY, 0o600)
            note("  create sibling", err(new)); if new >= 0 { close(new) }
            note("  fsync folder", err(fsync(fd)))
            note("  F_FULLFSYNC folder", err(fcntl(fd, F_FULLFSYNC)))
            close(fd)
        }
    }
    var info = stat()
    note("stat not granted", err(lstat(parent + "/other.txt", &info)))
    note("list folder", (try? FileManager.default.contentsOfDirectory(atPath: parent)).map { "\($0)" } ?? "refused")
    note("create safe-save sibling", write(path + ".sb-1a2b3c4d-Ab12Cd", "x", flags: O_CREAT | O_EXCL | O_WRONLY))
    note("statfs", { var s = statfs(); return err(statfs(path, &s)) + " free \(s.f_bavail)" }())
    note("F_GETPATH", { () -> String in let fd = open(path, O_RDONLY); var b = [CChar](repeating: 0, count: 1024); _ = fcntl(fd, F_GETPATH, &b); close(fd); return String(cString: b) }())
    note("flock granted", { () -> String in let fd = open(path, O_RDWR); if fd < 0 { return err(-1) }; let r = flock(fd, LOCK_EX | LOCK_NB); let e = err(r); close(fd); return e }())

    guard let stage = staging(url) else { return }
    note("same device", { () -> Bool in var a = stat(), b = stat(); stat(stage.path, &a); stat(path, &b); return a.st_dev == b.st_dev }())
    // 1. rename over the granted file, by path and from a folder handle.
    note("write stage", write(stage.path + "/one", "one", mode: 0o600))
    note("stage is", describe(stage.path + "/one"))
    note("rename over", err(rename(stage.path + "/one", path)))
    note("after rename", describe(path)); note("read after rename", read(path))
    // 2. again, to see whether the grant survives a replacement.
    write(stage.path + "/two", "two")
    note("second rename over", err(rename(stage.path + "/two", path))); note("read", read(path))
    // 3. swap, so that the old file comes back to the stage.
    write(stage.path + "/three", "three")
    note("swap", err(renamex_np(stage.path + "/three", path, UInt32(RENAME_SWAP))))
    note("read after swap", read(path)); note("old file in the stage", read(stage.path + "/three"))
    note("swap back", err(renamex_np(stage.path + "/three", path, UInt32(RENAME_SWAP)))); note("read after swap back", read(path))
    note("unlink old in stage", err(unlink(stage.path + "/three")))
    // 4. with folder handles, as the core does.
    write(stage.path + "/four", "four")
    let from = open(stage.path, O_RDONLY | O_DIRECTORY), to = open(parent, O_SEARCH)
    note("renameat with O_SEARCH", to < 0 ? "no handle" : err(renameat(from, "four", to, leaf)))
    note("renameat with AT_FDCWD", { write(stage.path + "/five", "five"); return err(renameat(from, "five", AT_FDCWD, path)) }())
    // 5. exclusive creation of the granted name after removing it.
    note("unlink granted", err(unlink(path)))
    write(stage.path + "/six", "six")
    note("rename exclusive", err(renamex_np(stage.path + "/six", path, UInt32(RENAME_EXCL)))); note("read", read(path))
    note("link granted from stage", { write(stage.path + "/seven", "seven"); unlink(path); return err(link(stage.path + "/seven", path)) }())
    note("link count", { () -> Int in var i = stat(); lstat(path, &i); return Int(i.st_nlink) }())
    unlink(path)
    note("create granted absent", write(path, "eleven", flags: O_CREAT | O_EXCL | O_WRONLY)); note("create granted again", write(path, "x", flags: O_CREAT | O_EXCL | O_WRONLY))
    write(stage.path + "/marked", "marked"); marks(stage.path + "/marked")
    note("rename marked over", err(rename(stage.path + "/marked", path))); note("marked is", describe(path))
    write(stage.path + "/marked", "marked"); note("  quarantineProperties", mark(stage.path + "/marked"))
    note("rename marked over", err(rename(stage.path + "/marked", path))); note("marked is", describe(path))
    note("  quarantineProperties in place", mark(path))
    // 6. what NSDocument uses.
    try? FileManager.default.removeItem(atPath: stage.path + "/eight")
    write(stage.path + "/eight", "eight")
    do {
        let result = try FileManager.default.replaceItemAt(url, withItemAt: stage.appendingPathComponent("eight"))
        note("replaceItemAt", result?.path ?? "nil")
    } catch { note("replaceItemAt", "refused: \(error)") }
    note("after replaceItemAt", describe(path)); note("read", read(path))
    // 7. attributes of the granted file.
    note("chmod", err(chmod(path, 0o755))); note("utimes", err(utimes(path, nil)))
    note("set xattr", err(setxattr(path, "com.stokaro.probe", "x", 1, 0, 0)))
    note("remove quarantine", err(removexattr(path, "com.apple.quarantine", 0)))
    note("set quarantine", err(setxattr(path, "com.apple.quarantine", "0081;00000000;Safari;", 21, 0, 0)))
    note("finally", describe(path))
    let file = open(path, O_RDWR)
    note("F_FULLFSYNC file", err(fcntl(file, F_FULLFSYNC))); note("F_BARRIERFSYNC file", err(fcntl(file, F_BARRIERFSYNC))); close(file)
    close(from); if to >= 0 { close(to) }
    // 8. the archive file itself.
    note("rename beside", err(rename(path, parent + "/renamed.zip")))
    note("rename into the container", err(rename(path, home + "/moved.zip")))
    if access(home + "/moved.zip", F_OK) == 0 { note("rename back", err(rename(home + "/moved.zip", path))) }
    var trashed: NSURL?
    do { try FileManager.default.trashItem(at: url, resultingItemURL: &trashed); note("trash", trashed?.path ?? "ok") } catch { note("trash", "refused: \(error)") }
    note("replacement folder removed", err({ try? FileManager.default.removeItem(at: stage); return 0 }()))
}

/// With a grant for the folder.
func folder(_ url: URL) {
    let root = url.path
    note("list", (try? FileManager.default.contentsOfDirectory(atPath: root)).map { "\($0.sorted())" } ?? "refused")
    note("create", write(root + "/.arcforge-save-1", "new", mode: 0o600))
    note("rename over", err(rename(root + "/.arcforge-save-1", root + "/sample.zip"))); note("read", read(root + "/sample.zip"))
    note("rename beside", err(rename(root + "/sample.zip", root + "/renamed.zip"))); rename(root + "/renamed.zip", root + "/sample.zip")
    note("link", err(link(root + "/sample.zip", root + "/linked.zip")))
    note("symlink", err(symlink("sample.zip", root + "/symbolic")))
    note("mkdir", err(mkdir(root + "/new", 0o755))); note("nested", write(root + "/new/deep.txt", "deep"))
    note("script", write(root + "/new/script.sh", "#!/bin/sh\necho ran\n", mode: 0o755))
    note("script is", describe(root + "/new/script.sh"))
    try? FileManager.default.copyItem(atPath: "/usr/bin/true", toPath: root + "/new/program")
    note("program is", describe(root + "/new/program"))
    note("own quarantine removed", err(removexattr(root + "/new/script.sh", "com.apple.quarantine", 0)))
    note("script after", describe(root + "/new/script.sh"))
    for program in [root + "/new/script.sh", root + "/old-script.sh", "/usr/bin/true", "/bin/echo"] {
        let process = Process(); process.executableURL = URL(fileURLWithPath: program)
        do { try process.run(); process.waitUntilExit(); note("run \(program)", "exit \(process.terminationStatus)") } catch { note("run \(program)", "refused: \(error.localizedDescription)") }
    }
    note("access folder", can(root)); note("access inner", can(root + "/new")); note("access around", can(url.deletingLastPathComponent().path))
    write(root + "/new/marked.sh", "#!/bin/sh\necho ran\n", mode: 0o755); marks(root + "/new/marked.sh")
    write(root + "/new/marked-first.sh", "#!/bin/sh\necho ran\n", mode: 0o755); note("marked first", mark(root + "/new/marked-first.sh"))
    let name = Bundle.main.bundleIdentifier!.split(separator: ".").last!
    bundle(root + "/new", "\(name)-plain"); bundle(root + "/new", "\(name)-marked")
    for item in ["", "/Contents/MacOS/hello", "/Contents/Info.plist"] { note("mark app\(item)", mark(root + "/new/\(name)-marked.app" + item)) }
    var trashed: NSURL?
    do { try FileManager.default.trashItem(at: url.appendingPathComponent("linked.zip"), resultingItemURL: &trashed); note("trash", trashed?.path ?? "ok") } catch { note("trash", "refused: \(error)") }
}

func remember(_ urls: [URL]) {
    var kept: [String: Data] = [:]
    for url in urls {
        for (name, options) in [("scope", URL.BookmarkCreationOptions.withSecurityScope), ("plain", [])] {
            do { kept[name + " " + url.path] = try url.bookmarkData(options: options); note("bookmark \(name) \(url.lastPathComponent)", "\(kept[name + " " + url.path]!.count) bytes") }
            catch { note("bookmark \(name) \(url.lastPathComponent)", "refused: \(error)") }
        }
    }
    try! PropertyListSerialization.data(fromPropertyList: kept, format: .binary, options: 0).write(to: URL(fileURLWithPath: home + "/bookmarks"))
}

/// A later start, without any grant.
func recall() {
    let kept = try! PropertyListSerialization.propertyList(from: Data(contentsOf: URL(fileURLWithPath: home + "/bookmarks")), format: nil) as! [String: Data]
    for (name, data) in kept.sorted(by: { $0.key < $1.key }) {
        let path = String(name.drop { $0 != " " }.dropFirst())
        note("before \(name)", read(path))
        var stale = false
        do {
            let began = Date()
            let url = try URL(resolvingBookmarkData: data, options: name.hasPrefix("scope") ? [.withSecurityScope, .withoutUI, .withoutMounting] : [.withoutUI, .withoutMounting], relativeTo: nil, bookmarkDataIsStale: &stale)
            note("resolved \(name)", "\(url.path) stale \(stale) in \(Int(Date().timeIntervalSince(began) * 1000)) ms")
            note("  read without start", read(url.path))
            note("  start", url.startAccessingSecurityScopedResource())
            var isFolder: ObjCBool = false
            _ = FileManager.default.fileExists(atPath: url.path, isDirectory: &isFolder)
            if isFolder.boolValue {
                note("  list", (try? FileManager.default.contentsOfDirectory(atPath: url.path)).map { "\($0.sorted())" } ?? "refused")
                note("  create", write(url.path + "/after-restart", "x"))
                unlink(url.path + "/after-restart")
            } else {
                note("  read", read(url.path))
                if let stage = try? FileManager.default.url(for: .itemReplacementDirectory, in: .userDomainMask, appropriateFor: url, create: true) {
                    write(stage.path + "/next", "saved after a restart")
                    note("  rename over", err(rename(stage.path + "/next", url.path))); note("  read", read(url.path))
                }
                if stale { note("  new bookmark", (try? url.bookmarkData(options: .withSecurityScope)) != nil) }
            }
            url.stopAccessingSecurityScopedResource()
            note("  read after stop", isFolder.boolValue ? ((try? FileManager.default.contentsOfDirectory(atPath: url.path)) != nil ? "listed" : "refused") : read(url.path))
        } catch { note("resolved \(name)", "refused: \(error)") }
    }
}

final class Delegate: NSObject, NSApplicationDelegate {
    func application(_ application: NSApplication, open urls: [URL]) {
        note("urls", urls.map(\.path))
        switch command {
        case "file": file(urls[0])
        case "folder": folder(urls[0])
        case "remember": remember(urls)
        default: note("unknown", command)
        }
        finish()
    }
    func applicationDidFinishLaunching(_ notification: Notification) {
        if command == "recall" { recall(); finish() }
        DispatchQueue.main.asyncAfter(deadline: .now() + 15) { note("timeout", "no open event"); finish() }
    }
}
let delegate = Delegate()
NSApplication.shared.delegate = delegate
NSApplication.shared.setActivationPolicy(.accessory)
NSApplication.shared.run()
