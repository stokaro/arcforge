// Exercise native large previews in a disposable macOS GUI runner.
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

func elements(
    _ root: AXUIElement,
    matching label: (String) -> Bool,
    role: String? = nil,
    depth: Int = 0
) -> [AXUIElement] {
    guard depth < 30 else { return [] }
    let labels = [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute]
        .compactMap { attr(root, $0) as? String }
    var matches: [AXUIElement] = []
    if labels.contains(where: label) && (role == nil || attr(root, kAXRoleAttribute) as? String == role) {
        matches.append(root)
    }
    for item in attr(root, kAXChildrenAttribute) as? [AXUIElement] ?? [] {
        matches.append(contentsOf: elements(item, matching: label, role: role, depth: depth + 1))
    }
    return matches
}

func elements(_ root: AXUIElement, named name: String, role: String? = nil) -> [AXUIElement] {
    elements(root, matching: { $0 == name }, role: role)
}

func focused(_ app: AXUIElement) -> AXUIElement? {
    guard let value = attr(app, kAXFocusedWindowAttribute), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
    return unsafeBitCast(value, to: AXUIElement.self)
}

func title(_ element: AXUIElement) -> String? { attr(element, kAXTitleAttribute) as? String }

func bounds(_ element: AXUIElement) -> CGRect? {
    guard let pos = attr(element, kAXPositionAttribute), let size = attr(element, kAXSizeAttribute),
          CFGetTypeID(pos) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID()
    else { return nil }
    var point = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(unsafeBitCast(pos, to: AXValue.self), .cgPoint, &point),
          AXValueGetValue(unsafeBitCast(size, to: AXValue.self), .cgSize, &dimensions),
          dimensions.width > 0, dimensions.height > 0
    else { return nil }
    return CGRect(origin: point, size: dimensions)
}

func center(_ element: AXUIElement) -> CGPoint? {
    bounds(element).map { CGPoint(x: $0.midX, y: $0.midY) }
}

func wait<T>(_ label: String, seconds: TimeInterval = 30, _ probe: () -> T?) throws -> T {
    let end = Date().addingTimeInterval(seconds)
    repeat {
        if let value = probe() { return value }
        RunLoop.current.run(until: Date().addingTimeInterval(0.15))
    } while Date() < end
    throw ReplayFailure("timed out waiting for \(label)")
}

@discardableResult
func click(_ point: CGPoint) -> TimeInterval {
    for type in [CGEventType.mouseMoved, .leftMouseDown] {
        let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: point, mouseButton: .left)
        if type == .leftMouseDown { event?.setIntegerValueField(.mouseEventClickState, value: 1) }
        event?.post(tap: .cghidEventTap)
        Thread.sleep(forTimeInterval: 0.04)
    }
    let released = ProcessInfo.processInfo.systemUptime
    let up = CGEvent(mouseEventSource: nil, mouseType: .leftMouseUp, mouseCursorPosition: point, mouseButton: .left)
    up?.setIntegerValueField(.mouseEventClickState, value: 1)
    up?.post(tap: .cghidEventTap)
    return released
}

func key(_ code: CGKeyCode, flags: CGEventFlags = []) {
    let source = CGEventSource(stateID: .hidSystemState)
    if flags.contains(.maskCommand) {
        let event = CGEvent(keyboardEventSource: source, virtualKey: 55, keyDown: true)
        event?.type = .flagsChanged
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
    }
    defer {
        if flags.contains(.maskCommand) {
            let event = CGEvent(keyboardEventSource: source, virtualKey: 55, keyDown: false)
            event?.type = .flagsChanged
            event?.flags = []
            event?.post(tap: .cghidEventTap)
        }
    }
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: down)
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
        if down { Thread.sleep(forTimeInterval: 0.04) }
    }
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

func files(in root: URL, named name: String) -> [URL] {
    let names = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil)
    var results: [URL] = []
    while let path = names?.nextObject() as? URL {
        if path.lastPathComponent == name { results.append(path) }
    }
    return results
}

func onDesktop<T>(
    archiveName: String,
    _ body: (AXUIElement, Int32, URL, URL, URL) throws -> T
) throws -> T {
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
    let archive = root.appendingPathComponent(archiveName)
    let log = output.appendingPathComponent("app.log")
    _ = FileManager.default.createFile(atPath: log.path, contents: nil)
    let stream = try FileHandle(forWritingTo: log)
    let app = Process()
    app.executableURL = env["ARCFORGE_REPLAY_APPLICATION"].map { URL(fileURLWithPath: $0) }
        ?? root.appendingPathComponent("ArcForge.app/Contents/MacOS/arcforge")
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
    return try body(desktop, pid, output, scratch, log)
}

func archiveRow(_ window: AXUIElement, named name: String) -> AXUIElement? {
    elements(window, matching: { $0 == name || $0.hasPrefix(name + ", ") }, role: kAXRowRole).first
}

func selected(_ row: AXUIElement) -> Bool {
    (attr(row, kAXSelectedAttribute) as? NSNumber)?.boolValue ?? false
}

func openPreview(_ desktop: AXUIElement, pid: Int32, entry: String) throws {
    let row = try wait("archive row \(entry)", seconds: 40) {
        focused(desktop).flatMap { archiveRow($0, named: entry).flatMap(center) }
    }
    click(row)
    let _: Bool = try wait("selection of \(entry)") {
        guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid,
              let window = focused(desktop), let row = archiveRow(window, named: entry),
              selected(row) else { return nil }
        return true
    }
    key(49)
}

func replayPdf() throws {
    try onDesktop(archiveName: "Pages.zip") { desktop, pid, output, scratch, log in
        try openPreview(desktop, pid: pid, entry: "Pages.pdf")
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
            let paths = files(in: scratch, named: "Preview.pdf")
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
}

func previewFrame(
    _ desktop: AXUIElement,
    pid: Int32,
    entry: String,
    containing label: (String) -> Bool
) -> (Int, AXUIElement)? {
    guard let window = focused(desktop), title(window) == "\(entry) — Preview",
          let id = windowID(pid: pid, title: "\(entry) — Preview"),
          !elements(window, matching: label).isEmpty
    else { return nil }
    return (id, window)
}

@discardableResult
func press(_ button: String, in window: AXUIElement) throws -> TimeInterval {
    guard let position = elements(window, named: button, role: kAXButtonRole).compactMap(center).first
    else { throw ReplayFailure("missing button \(button)") }
    return click(position)
}

func imageCoverage(_ image: NSBitmapImageRep, green: Bool) -> Double {
    var match = 0
    var samples = 0
    for y in stride(from: image.pixelsHigh / 10, to: image.pixelsHigh, by: 12) {
        for x in stride(from: 0, to: image.pixelsWide, by: 12) {
            samples += 1
            guard let color = image.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB) else { continue }
            let r = color.redComponent, g = color.greenComponent, b = color.blueComponent
            if green ? (g > 0.48 && r < 0.25 && b < 0.28) : (r > 0.67 && g < 0.25 && b < 0.25) {
                match += 1
            }
        }
    }
    return Double(match) / Double(max(1, samples))
}

func replayImageBrowser() throws {
    let archiveName = "Image Browser.zip"
    let red = "01 Gallery Red.png"
    let green = "04 Gallery Green.png"
    let broken = "05 Gallery Broken.png"
    try onDesktop(archiveName: archiveName) { desktop, pid, output, _, _ in
        var passed = false
        defer {
            if !passed, let window = focused(desktop), let name = title(window),
               let id = windowID(pid: pid, title: name) {
                _ = capture(id, to: output.appendingPathComponent("failure.png"))
            }
        }
        let root = try wait("archive and hidden candidate before filtering") { () -> AXUIElement? in
            guard let window = focused(desktop), title(window)?.contains(archiveName) == true,
                  archiveRow(window, named: "02 Hidden Blue.png") != nil else { return nil }
            return window
        }
        _ = NSRunningApplication(processIdentifier: pid)?.activate(options: [.activateAllWindows])
        key(3, flags: .maskCommand) // Command-F
        let _: Bool = try wait("keyboard focus in the archive search field") {
            guard let raw = attr(desktop, kAXFocusedUIElementAttribute),
                  CFGetTypeID(raw) == AXUIElementGetTypeID(),
                  let role = attr(unsafeBitCast(raw, to: AXUIElement.self), kAXRoleAttribute) as? String,
                  ["AXTextField", "AXSearchField", "AXTextArea", "AXComboBox"].contains(role)
            else { return nil }
            return true
        }
        let searchKeys: [CGKeyCode] = [5, 0, 37, 37, 14, 15, 16] // gallery
        for letter in searchKeys { key(letter) }
        let redRow = try wait("the archive search to suppress the blue image") { () -> CGPoint? in
            guard archiveRow(root, named: "02 Hidden Blue.png") == nil,
                  archiveRow(root, named: "03 Gallery Notes.txt") != nil else { return nil }
            return archiveRow(root, named: red).flatMap(center)
        }
        click(redRow)
        let _: Bool = try wait("selection of the red image") {
            guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid,
                  let row = archiveRow(root, named: red), selected(row) else { return nil }
            return true
        }
        let menu = try wait("the native View menu") { () -> AXUIElement? in
            guard let raw = attr(desktop, kAXMenuBarAttribute), CFGetTypeID(raw) == AXUIElementGetTypeID()
            else { return nil }
            return elements(unsafeBitCast(raw, to: AXUIElement.self), named: "View", role: "AXMenuBarItem").first
        }
        guard AXUIElementPerformAction(menu, kAXPressAction as CFString) == .success else {
            throw ReplayFailure("could not open View")
        }
        let browse = try wait("Browse Images in Full Screen") {
            elements(menu, named: "Browse Images in Full Screen", role: kAXMenuItemRole).first
        }
        guard AXUIElementPerformAction(browse, kAXPressAction as CFString) == .success else {
            throw ReplayFailure("could not start the image browser")
        }

        func imageWindow(_ entry: String, fullScreen: Bool = true) -> (Int, AXUIElement)? {
            guard let view = previewFrame(desktop, pid: pid, entry: entry, containing: { $0 == "Zoom In" }),
                  (attr(view.1, "AXFullScreen") as? NSNumber)?.boolValue == fullScreen else { return nil }
            return view
        }
        func measure(_ id: Int, _ frame: String, green: Bool = false) -> Double? {
            capture(id, to: output.appendingPathComponent(frame + ".png")).map { imageCoverage($0, green: green) }
        }
        let start = try wait("a full-screen red preview") { imageWindow(red) }
        let fitted = try wait("the fitted red pixels") { () -> Double? in
            guard let area = measure(start.0, "01-fullscreen-fit"), area > 0.4 else { return nil }
            return area
        }
        try press("Zoom In", in: start.1)
        let _: Double = try wait("more image pixels after Zoom In") {
            guard let area = measure(start.0, "02-fullscreen-zoom"), area > fitted + 0.12 else { return nil }
            return area
        }
        try press("Fit", in: start.1)
        let _: Double = try wait("the fitted area after Fit") {
            guard let area = measure(start.0, "03-fit-restored"), abs(area - fitted) < 0.04 else { return nil }
            return area
        }
        key(124) // Right Arrow
        let next = try wait("the visible green image after the text row and the filtered image") { imageWindow(green) }
        guard next.0 == start.0 else { throw ReplayFailure("navigation opened another native window") }
        let _: Double = try wait("green pixels from the newly selected file") {
            guard let area = measure(next.0, "04-next-visible-image", green: true),
                  abs(area - fitted) < 0.06 else { return nil }
            return area
        }
        key(124)
        let _: Bool = try wait("the image-named text bytes in the original fullscreen preview") {
            guard let raw = previewFrame(desktop, pid: pid, entry: broken, containing: {
                $0.contains("This member has an image name and plain text bytes.")
            }), raw.0 == start.0, (attr(raw.1, "AXFullScreen") as? NSNumber)?.boolValue == true,
                  elements(raw.1, named: "Archive image").isEmpty else { return nil }
            return true
        }
        key(123) // Left Arrow
        let _: Bool = try wait("the green image after Left Arrow") { imageWindow(green)?.0 == start.0 ? true : nil }
        key(53) // Escape
        let _: Bool = try wait("the original preview in a normal window after Escape") {
            imageWindow(green, fullScreen: false)?.0 == start.0 ? true : nil
        }
        key(53)
        let _: Bool = try wait("focus and the last image selection back in the archive") {
            let previewVisible = visibleWindows().contains {
                ($0[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == pid
                    && ($0[kCGWindowName as String] as? String)?.hasSuffix(" — Preview") == true
            }
            guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid,
                  let workspace = focused(desktop), title(workspace)?.contains(archiveName) == true,
                  !previewVisible,
                  let row = archiveRow(workspace, named: green), selected(row), !visible(start.0)
            else { return nil }
            return true
        }
        passed = true
        print("Verified native full screen, zoom and fit, filtered image order, raw fallback, and restored archive selection.")
    }
}

func exposeEarlierRow(_ desktop: AXUIElement, preview: AXUIElement, archive: String) throws -> CGPoint {
    guard let windows = attr(desktop, kAXWindowsAttribute) as? [AXUIElement],
          let archiveWindow = windows.first(where: { title($0) == archive }),
          let row = archiveRow(archiveWindow, named: "Earlier.txt"),
          let rect = bounds(row), let previewBounds = bounds(preview)
    else { throw ReplayFailure("could not locate the archive row and detached preview") }
    let candidates = [0.12, 0.45, 0.85].map { fraction in
        CGPoint(x: rect.minX + rect.width * fraction, y: rect.midY)
    }
    if let exposed = candidates.first(where: { !previewBounds.contains($0) }) {
        return exposed
    }

    // Place the detached window before starting the timed preparation.
    let screen = CGDisplayBounds(CGMainDisplayID())
    var target = CGPoint(x: screen.maxX - previewBounds.width - 20, y: screen.minY + 60)
    guard let position = AXValueCreate(.cgPoint, &target),
          AXUIElementSetAttributeValue(preview, kAXPositionAttribute as CFString, position) == .success
    else { throw ReplayFailure("could not move the detached preview off the archive row") }
    return try wait("an unobstructed archive row") {
        guard let moved = bounds(preview) else { return nil }
        return candidates.first(where: { !moved.contains($0) })
    }
}

enum DuringPreparation {
    case finish, stop, replaceSource, switchSelection

    // Only the unknown-length gzip has no predecessor.
    var solid: Bool { self != .finish }
}

func replayStream(_ action: DuringPreparation) throws {
    let archive = action.solid ? "Solid.7z" : "Unknown.txt.gz"
    let entry = action.solid ? "Preview.txt" : "Unknown.txt"
    let size: UInt64 = (action.solid ? 96 : 192) << 20
    try onDesktop(archiveName: archive) {
        desktop, pid, output, scratch, _ in
        let folder = URL(fileURLWithPath: FileManager.default.currentDirectoryPath, isDirectory: true)
        let source = folder.appendingPathComponent(archive)
        let replacement = folder.appendingPathComponent("Replacement.7z")
        if action == .replaceSource {
            try FileManager.default.copyItem(at: source, to: replacement)
        }
        try openPreview(desktop, pid: pid, entry: entry)
        let before = try wait("explicit preparation") {
            previewFrame(desktop, pid: pid, entry: entry) { $0 == "Prepare Paged Preview" }
        }
        if !action.solid, elements(before.1, named: "File size: Unknown").isEmpty {
            throw ReplayFailure("initial decoded gzip length should be unknown")
        }
        let selectionPoint = action == .switchSelection
            ? try exposeEarlierRow(desktop, preview: before.1, archive: archive) : nil
        guard capture(before.0, to: output.appendingPathComponent("01-prepare.png")) != nil else {
            throw ReplayFailure("could not capture the preparation action")
        }
        guard files(in: scratch, named: "preview").isEmpty else {
            throw ReplayFailure("opening the preview prepared a copy automatically")
        }
        try press("Prepare Paged Preview", in: before.1)
        let progress: (Int, AXUIElement)
        do {
            progress = try wait("real preview byte progress", seconds: 12) {
                guard let frame = previewFrame(desktop, pid: pid, entry: entry, containing: { label in
                    action.solid ? label.hasPrefix("Reaching the file…") && label.contains("decoded")
                          : label.hasPrefix("Reading preview…") && !label.contains(" of ")
                }), !files(in: scratch, named: "preview").isEmpty
                else { return nil as (Int, AXUIElement)? }
                return frame
            }
        } catch {
            if let window = focused(desktop), let name = title(window),
               let id = windowID(pid: pid, title: name) {
                _ = capture(id, to: output.appendingPathComponent("failed-progress.png"))
            }
            throw error
        }
        guard capture(progress.0, to: output.appendingPathComponent("02-progress.png")) != nil else {
            throw ReplayFailure("could not capture preparation progress")
        }
        func requireStillDecoding() throws {
            let spools = files(in: scratch, named: "preview")
            guard !elements(progress.1, matching: { $0.hasPrefix("Reaching the file…") }).isEmpty,
                  spools.count == 1,
                  let length = try spools[0].resourceValues(forKeys: [.fileSizeKey]).fileSize,
                  length == 0
            else { throw ReplayFailure("preparation advanced past the earlier solid member before the action") }
        }
        if action == .replaceSource {
            try requireStillDecoding()
            guard Darwin.rename(replacement.path, source.path) == 0 else {
                throw ReplayFailure("could not replace the synthetic source")
            }
            let reopen = try wait("source change banner, closed preview and removed scratch") { () -> Int? in
                guard !visible(progress.0), files(in: scratch, named: "preview").isEmpty,
                      let window = focused(desktop), let name = title(window),
                      !elements(window, named: "Reopen", role: kAXButtonRole).isEmpty
                else { return nil }
                return windowID(pid: pid, title: name)
            }
            guard capture(reopen, to: output.appendingPathComponent("03-source-changed.png")) != nil else {
                throw ReplayFailure("could not capture the source change")
            }
            print("Replacing the archive closed the stale preview and removed its temporary copy.")
            return
        }
        if let position = selectionPoint {
            try requireStillDecoding()
            click(position)
            let closed = try wait("selection changed with stale preview and scratch removed") { () -> Int? in
                guard !visible(progress.0), files(in: scratch, named: "preview").isEmpty,
                      let window = focused(desktop), title(window) == archive,
                      let row = archiveRow(window, named: "Earlier.txt"), selected(row)
                else { return nil }
                return windowID(pid: pid, title: archive)
            }
            guard capture(closed, to: output.appendingPathComponent("03-selection-changed.png")) != nil else {
                throw ReplayFailure("could not capture the changed selection")
            }
            print("Changing the selection closed the stale preview and removed its temporary copy.")
            return
        }
        if action == .stop {
            try requireStillDecoding()
            let released = try press("Stop", in: progress.1)
            let stopped = try wait("Stop returned the preparation action and cancellation status") {
                guard !elements(desktop, named: "Preview canceled.").isEmpty
                else { return nil as (Int, AXUIElement)? }
                return previewFrame(desktop, pid: pid, entry: entry) { $0 == "Prepare Paged Preview" }
            }
            let _: Bool = try wait("canceled scratch removed") {
                files(in: scratch, named: "preview").isEmpty ? true : nil
            }
            print("Scratch cleanup observed within \(ProcessInfo.processInfo.systemUptime - released) seconds of the Stop click")
            guard capture(stopped.0, to: output.appendingPathComponent("03-stopped.png")) != nil else {
                throw ReplayFailure("could not capture the canceled preview")
            }
            try press("Prepare Paged Preview", in: stopped.1)
        }
        let done = try wait("a verified byte page", seconds: 55) {
            previewFrame(desktop, pid: pid, entry: entry) { $0 == "Data verified" }
        }
        let paths = files(in: scratch, named: "preview")
        guard paths.count == 1, let length = try paths[0].resourceValues(forKeys: [.fileSizeKey]).fileSize,
              UInt64(length) == size else { throw ReplayFailure("wrong prepared file size") }
        let stream = try FileHandle(forReadingFrom: paths[0])
        let first = try stream.read(upToCount: 11)
        try stream.close()
        guard first == Data("Block 0000\n".utf8) else { throw ReplayFailure("wrong prepared byte prefix") }
        guard capture(done.0, to: output.appendingPathComponent("04-verified.png")) != nil else {
            throw ReplayFailure("could not capture the verified preview")
        }
        key(53)
        let _: Bool = try wait("preview closed with no scratch copy") {
            !visible(done.0) && files(in: scratch, named: "preview").isEmpty ? true : nil
        }
        print("Verified \(size) bytes for \(entry). Closing the preview released the scratch copy.")
    }
}

do {
    switch CommandLine.arguments.dropFirst().first {
    case nil, "pdf": try replayPdf()
    case "solid": try replayStream(.stop)
    case "gzip": try replayStream(.finish)
    case "replace": try replayStream(.replaceSource)
    case "switch": try replayStream(.switchSelection)
    case "image-browser": try replayImageBrowser()
    default: throw ReplayFailure("expected pdf, solid, gzip, replace, switch or image-browser")
    }
} catch {
    FileHandle.standardError.write(Data("Large preview replay: \(error.localizedDescription)\n".utf8))
    exit(1)
}
