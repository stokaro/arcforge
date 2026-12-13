// Exercise the native PDF handoff in a disposable macOS GUI runner.
import AppKit
import ApplicationServices
import Darwin
import Foundation

struct ReplayFailure: LocalizedError {
    var errorDescription: String?
    init(_ reason: String) { errorDescription = reason }
}

func attr(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var result: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, name as CFString, &result) == .success else { return nil }
    return result
}

func elements(_ root: AXUIElement, named name: String, role: String? = nil, depth: Int = 0) -> [AXUIElement] {
    guard depth < 30 else { return [] }
    let labels = [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute]
        .compactMap { attr(root, $0) as? String }
    var matches: [AXUIElement] = []
    if labels.contains(name) && (role == nil || attr(root, kAXRoleAttribute) as? String == role) {
        matches.append(root)
    }
    for item in attr(root, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
        matches.append(contentsOf: elements(item, named: name, role: role, depth: depth + 1))
    }
    return matches
}

func focused(_ app: AXUIElement) -> AXUIElement? {
    guard let value = attr(app, kAXFocusedWindowAttribute), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
    return unsafeBitCast(value, to: AXUIElement.self)
}

func title(_ element: AXUIElement) -> String? { attr(element, kAXTitleAttribute) as? String }

func center(_ element: AXUIElement) -> CGPoint? {
    guard let pos = attr(element, kAXPositionAttribute), let size = attr(element, kAXSizeAttribute),
          CFGetTypeID(pos) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID()
    else { return nil }
    var point = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(unsafeBitCast(pos, to: AXValue.self), .cgPoint, &point),
          AXValueGetValue(unsafeBitCast(size, to: AXValue.self), .cgSize, &dimensions),
          dimensions.width > 0, dimensions.height > 0
    else { return nil }
    return CGPoint(x: point.x + dimensions.width / 2, y: point.y + dimensions.height / 2)
}

func wait<T>(_ label: String, seconds: TimeInterval = 30, _ probe: () -> T?) throws -> T {
    let end = Date().addingTimeInterval(seconds)
    repeat {
        if let value = probe() { return value }
        RunLoop.current.run(until: Date().addingTimeInterval(0.15))
    } while Date() < end
    throw ReplayFailure("timed out waiting for \(label)")
}

func click(_ point: CGPoint) {
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left)
        if type != .mouseMoved { event?.setIntegerValueField(.mouseEventClickState, value: 1) }
        event?.post(tap: .cghidEventTap)
        Thread.sleep(forTimeInterval: 0.04)
    }
}

func key(_ code: CGKeyCode) {
    CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: true)?.post(tap: .cghidEventTap)
    CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: false)?.post(tap: .cghidEventTap)
}

func capture(_ window: Int, to path: URL) -> NSBitmapImageRep? {
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    command.arguments = ["-x", "-o", "-l", String(window), path.path]
    command.standardOutput = FileHandle.nullDevice
    command.standardError = FileHandle.nullDevice
    do {
        try command.run()
        command.waitUntilExit()
    } catch { return nil }
    guard command.terminationStatus == 0, let data = try? Data(contentsOf: path) else { return nil }
    return NSBitmapImageRep(data: data)
}

func showsRedPage(_ image: NSBitmapImageRep) -> Bool {
    // Sample the central page area, excluding the thumbnail column and title bar.
    var red = 0
    var samples = 0
    for y in stride(from: image.pixelsHigh / 4, to: image.pixelsHigh * 3 / 4, by: 16) {
        for x in stride(from: image.pixelsWide / 4, to: image.pixelsWide * 3 / 4, by: 16) {
            samples += 1
            guard let color = image.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB) else { continue }
            if color.redComponent > 0.70 && color.greenComponent < 0.25 && color.blueComponent < 0.25 {
                red += 1
            }
        }
    }
    return samples > 0 && red * 4 > samples * 3
}

func visibleWindows() -> [[String: Any]] {
    let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
    return CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] ?? []
}

func visible(_ id: Int) -> Bool {
    visibleWindows().contains { ($0[kCGWindowNumber as String] as? NSNumber)?.intValue == id }
}

func windowID(pid: Int32, title: String) -> Int? {
    visibleWindows().first {
        ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid
            && $0[kCGWindowName as String] as? String == title
    }.flatMap { ($0[kCGWindowNumber as String] as? NSNumber)?.intValue }
}

func files(in root: URL) -> [URL] {
    let names = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil)
    var results: [URL] = []
    while let path = names?.nextObject() as? URL {
        if path.lastPathComponent == "Preview.pdf" { results.append(path) }
    }
    return results
}

func replay() throws {
    let env = ProcessInfo.processInfo.environment
    guard env["GITHUB_ACTIONS"] == "true", env["RUNNER_ENVIRONMENT"] == "github-hosted",
          AXIsProcessTrusted(), CGPreflightPostEventAccess(), CGPreflightScreenCaptureAccess()
    else { throw ReplayFailure("needs the authorized disposable GUI runner") }
    let root = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
    let output = root.appendingPathComponent("out")
    let scratch = root.appendingPathComponent("scratch")
    for folder in [output, scratch] {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
    }
    let display = CGMainDisplayID()
    guard let mode = CGDisplayCopyDisplayMode(display) else { throw ReplayFailure("display mode unavailable") }
    print("Display: \(mode.width) × \(mode.height) pt, \(mode.pixelWidth) × \(mode.pixelHeight) px")
    let archive = root.appendingPathComponent("Pages.zip")
    let log = output.appendingPathComponent("app.log")
    _ = FileManager.default.createFile(atPath: log.path, contents: nil)
    let stream = try FileHandle(forWritingTo: log)
    let app = Process()
    app.executableURL = root.appendingPathComponent("ArcForge.app/Contents/MacOS/arcforge")
    app.arguments = [archive.path]
    app.environment = env.merging(["TMPDIR": scratch.path + "/"]) { _, new in new }
    app.standardOutput = stream
    app.standardError = stream
    try app.run()
    defer {
        if app.isRunning { app.terminate(); app.waitUntilExit() }
        try? stream.close()
    }
    let pid = app.processIdentifier
    let desktop = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(desktop, 2)
    _ = NSRunningApplication(processIdentifier: pid)?.activate(options: [.activateAllWindows])
    let row = try wait("archive row", seconds: 40) {
        focused(desktop).flatMap { elements($0, named: "Pages.pdf").compactMap(center).first }
    }
    click(row)
    key(49)
    let preview = try wait("focused original-byte preview and Quick Look button") { () -> (Int, CGPoint)? in
        guard let window = focused(desktop), let name = title(window), name.contains("Pages.pdf"),
              let id = windowID(pid: pid, title: name),
              let button = elements(window, named: "Open in Quick Look", role: kAXButtonRole).compactMap(center).first
        else { return nil }
        return (id, button)
    }
    guard capture(preview.0, to: output.appendingPathComponent("01-byte-preview.png")) != nil else {
        throw ReplayFailure("could not capture the byte preview")
    }
    print("The PDF byte window owns native focus before opening Quick Look.")
    click(preview.1)
    let id = try wait("native Quick Look panel", seconds: 30) { () -> Int? in
        guard let trace = try? String(contentsOf: log, encoding: .utf8) else { return nil }
        guard let marker = trace.range(of: "arcforge quick look: system panel ", options: .backwards),
              let window = Int(trace[marker.upperBound...].prefix(while: { $0.isNumber })), visible(window)
        else { return nil }
        return window
    }
    let path = try wait("read-only PDF file") { () -> URL? in
        let paths = files(in: scratch)
        guard paths.count == 1, let flags = try? paths[0].resourceValues(forKeys: [.fileSizeKey]).fileSize,
             flags > 64 * 1024 * 1024 else { return nil }
        return paths[0]
    }
    let permissions = try FileManager.default.attributesOfItem(atPath: path.path)[.posixPermissions] as? NSNumber
    guard permissions?.intValue == 0o400 else { throw ReplayFailure("handed-off PDF must be owner-readable") }
    let _: Bool = try wait("the red PDF page in Quick Look", seconds: 20) {
        guard let frame = capture(id, to: output.appendingPathComponent("02-quick-look-pdf.png")),
              showsRedPage(frame) else { return nil }
        return true
    }
    key(53)
    do {
        let _: Bool = try wait("Quick Look closed and the byte preview retained", seconds: 6) {
            guard !visible(id), let window = focused(desktop) else { return nil }
            return title(window)?.contains("Pages.pdf") == true ? true : nil
        }
    } catch {
        let focusedTitle = focused(desktop).flatMap(title) ?? "none"
        let active = NSWorkspace.shared.frontmostApplication?.processIdentifier == pid
        let viewStillVisible = visible(preview.0)
        let panelStillVisible = visible(id)
        let fileStillExists = FileManager.default.fileExists(atPath: path.path)
        print("After Escape: app active=\(active), focus=\(focusedTitle), preview visible=\(viewStillVisible), panel visible=\(panelStillVisible), file exists=\(fileStillExists)")
        throw error
    }
    let _: Bool = try wait("temporary file released", seconds: 12) {
        FileManager.default.fileExists(atPath: path.path) ? nil : true
    }
    print("The native panel rendered the large PDF, returned to the byte window, and released the file.")
}

do { try replay() } catch {
    FileHandle.standardError.write(Data("Quick Look PDF replay: \(error.localizedDescription)\n".utf8))
    exit(1)
}
