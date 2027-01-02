// Exercise the packaged Finder Services through Finder's own menu.
// Run on the isolated native CI desktop, with Accessibility and input access.
// --share instead exercises I17 on an explicitly disposable virtual Mac.
// --spotlight <path> opens the I19 fixture found by macos_spotlight_check.py.

import AppKit
import ApplicationServices
import Foundation

struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

func wait<T>(_ message: String, timeout: TimeInterval = 20, _ read: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(timeout)
    repeat {
        if let value = read() { return value }
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
    } while Date() < deadline
    throw Failure(message)
}

func attribute(_ element: AXUIElement, _ key: String) -> CFTypeRef? {
    var value: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, key as CFString, &value) == .success ? value : nil
}

func tree(_ root: AXUIElement) -> [AXUIElement] {
    var nodes = [root]
    var offset = 0
    while offset < nodes.count && nodes.count < 1500 {
        nodes += attribute(nodes[offset], "AXChildren") as? [AXUIElement] ?? []
        offset += 1
    }
    return nodes
}

func title(_ element: AXUIElement) -> String { attribute(element, "AXTitle") as? String ?? "" }
func role(_ element: AXUIElement) -> String { attribute(element, "AXRole") as? String ?? "" }

func point(_ element: AXUIElement) -> CGPoint? {
    guard let origin = attribute(element, "AXPosition"), let size = attribute(element, "AXSize"),
          CFGetTypeID(origin) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID()
    else { return nil }
    var position = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(origin as! AXValue, .cgPoint, &position),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions),
          dimensions.width > 0, dimensions.height > 0 else { return nil }
    return CGPoint(x: position.x + dimensions.width / 2, y: position.y + dimensions.height / 2)
}

func mouse(_ type: CGEventType, _ at: CGPoint) {
    CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: at, mouseButton: .left)?
        .post(tap: .cghidEventTap)
}

func click(_ element: AXUIElement) throws {
    guard let target = point(element) else { throw Failure("No visible position for \(title(element))") }
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] { mouse(type, target) }
}

func run(_ tool: String, _ arguments: [String]) throws {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: tool)
    process.arguments = arguments
    try process.run()
    process.waitUntilExit()
    guard process.terminationStatus == 0 else { throw Failure("\(tool) failed") }
}

let environment = ProcessInfo.processInfo.environment
let share = CommandLine.arguments.count == 4 && CommandLine.arguments[3] == "--share"
let spotlight = CommandLine.arguments.count == 5 && CommandLine.arguments[3] == "--spotlight"
func disposableGuest() -> Bool {
    guard environment["ARCFORGE_DISPOSABLE_MAC"] == "1" else { return false }
    var virtual: Int32 = 0
    var size = MemoryLayout<Int32>.size
    guard sysctlbyname("kern.hv_vmm_present", &virtual, &size, nil, 0) == 0, virtual == 1 else { return false }
    var model = [CChar](repeating: 0, count: 128)
    size = model.count
    return sysctlbyname("hw.model", &model, &size, nil, 0) == 0 && model.starts(with: "VirtualMac".utf8CString.dropLast())
}
let hosted = CommandLine.arguments.count == 3 && environment["GITHUB_ACTIONS"] == "true"
    && environment["RUNNER_ENVIRONMENT"] == "github-hosted"
guard hosted || ((share || spotlight) && disposableGuest()),
      AXIsProcessTrusted(), CGPreflightPostEventAccess(), CGPreflightScreenCaptureAccess() else {
    throw Failure("Use an isolated hosted desktop or pass --share or --spotlight in a disposable Mac VM.")
}
let bundle = URL(fileURLWithPath: CommandLine.arguments[1]).resolvingSymlinksInPath()
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true).standardizedFileURL
let manager = FileManager.default
try manager.createDirectory(at: output, withIntermediateDirectories: true)
let workspace = NSWorkspace.shared
let bundleID = Bundle(url: bundle)?.bundleIdentifier ?? "com.stokaro.arcforge"
if spotlight {
    do {
        try checkSpotlight(URL(fileURLWithPath: CommandLine.arguments[4]))
        exit(0)
    } catch {
        try? capture("I19-failed")
        throw error
    }
}
let files = output.appendingPathComponent("Selection", isDirectory: true)
try manager.createDirectory(at: files, withIntermediateDirectories: true)
let archive = files.appendingPathComponent("-Finder café 日本.zip")
let second = files.appendingPathComponent("Second Finder file.txt")
let first = files.appendingPathComponent("-First Finder file.txt")
if !share {
    try Data("Finder service fixture\n".utf8).write(to: first)
    try Data("A second selected file\n".utf8).write(to: second)
    try run("/usr/bin/zip", ["-q", "-j", archive.path, first.path])
}
let original = share ? nil : try Data(contentsOf: archive)
let previousDefault = share ? nil : workspace.urlForApplication(toOpen: archive)
let registrar = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
func running() -> NSRunningApplication? {
    NSRunningApplication.runningApplications(withBundleIdentifier: bundleID)
        .first { $0.bundleURL?.resolvingSymlinksInPath().path == bundle.path }
}
func capture(_ name: String) throws {
    try run("/usr/sbin/screencapture", ["-x", output.appendingPathComponent("\(name).png").path])
}
// Record the actual document or draft, excluding the Finder sidebar,
// desktop, notifications and other documents in the guest.
func captureWindow(_ name: String, _ window: AXUIElement, _ process: NSRunningApplication) throws {
    let owner = AXUIElementCreateApplication(process.processIdentifier)
    let identifier = try wait("No focused ArcForge window for \(name)") { () -> UInt32? in
        guard workspace.frontmostApplication?.processIdentifier == process.processIdentifier,
              let focused = attribute(owner, "AXFocusedWindow") as! AXUIElement?, CFEqual(window, focused),
              let center = point(window), let size = attribute(window, "AXSize"),
              CFGetTypeID(size) == AXValueGetTypeID() else { return nil }
        var dimensions = CGSize.zero
        guard AXValueGetValue(size as! AXValue, .cgSize, &dimensions) else { return nil }
        let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                                 kCGNullWindowID) as? [[String: Any]] ?? []
        return windows.first { info in
            guard (info[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value == process.processIdentifier,
                  let geometry = info[kCGWindowBounds as String] as? NSDictionary,
                  let rect = CGRect(dictionaryRepresentation: geometry) else { return false }
            return abs(rect.midX - center.x) < 2 && abs(rect.midY - center.y) < 2 &&
                abs(rect.width - dimensions.width) < 2 && abs(rect.height - dimensions.height) < 2
        }.flatMap { ($0[kCGWindowNumber as String] as? NSNumber)?.uint32Value }
    }
    try run("/usr/sbin/screencapture", ["-x", "-o", "-l", String(identifier),
                                      output.appendingPathComponent("\(name).png").path])
}
func selectInFinder(_ selection: [URL], _ action: String) throws -> (NSRunningApplication, AXUIElement) {
    if share {
        try run("/usr/bin/open", [files.path])
    } else {
        workspace.activateFileViewerSelecting(selection)
    }
    let finder = try wait("Finder did not activate for \(action)") {
        let front = workspace.frontmostApplication
        return front?.bundleIdentifier == "com.apple.finder" ? front : nil
    }
    let app = AXUIElementCreateApplication(finder.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 1)
    if share {
        _ = try wait("Finder did not open the TIFF folder") { () -> Bool? in
            let windows = attribute(app, "AXWindows") as? [AXUIElement] ?? []
            guard let window = windows.first, title(window) == files.lastPathComponent,
                  workspace.frontmostApplication?.processIdentifier == finder.processIdentifier else { return nil }
            return selection.allSatisfy { includesText($0.deletingPathExtension().lastPathComponent, in: window) } ? true : nil
        }
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: down)
            event?.flags = .maskCommand
            event?.post(tap: .cghidEventTap)
        }
    }
    _ = try wait("Finder did not select the fixture files for \(action)") { () -> Bool? in
        let windows = attribute(app, "AXWindows") as? [AXUIElement] ?? []
        guard let window = windows.first(where: { title($0) == files.lastPathComponent }) else { return nil }
        let nodes = tree(window)
        let selected = nodes.filter { (attribute($0, "AXSelected") as? NSNumber)?.boolValue == true }
            + nodes.flatMap {
                (attribute($0, "AXSelectedRows") as? [AXUIElement] ?? [])
                    + (attribute($0, "AXSelectedChildren") as? [AXUIElement] ?? [])
            }
        let selectionNodes = selected.flatMap(tree)
        return selection.allSatisfy { file in
            selectionNodes.contains { node in
                if let url = attribute(node, "AXURL") as? URL { return url.path == file.path }
                let names = [file.lastPathComponent, file.deletingPathExtension().lastPathComponent]
                let labels = ["AXTitle", "AXDescription", "AXValue"].compactMap { attribute(node, $0) as? String }
                return labels.contains { label in names.contains { label == $0 || label.hasPrefix($0 + ", ") } }
            }
        } ? true : nil
    }
    return (finder, app)
}
func finderServices(_ selection: [URL], _ action: String) throws -> (AXUIElement, AXUIElement) {
    let (finder, app) = try selectInFinder(selection, action)
    let bar = try wait("Finder did not provide its menu bar") {
        attribute(app, "AXMenuBar") as! AXUIElement?
    }
    let services = try wait("Finder's Services submenu is missing") { () -> AXUIElement? in
        if workspace.frontmostApplication?.processIdentifier != finder.processIdentifier {
            // Canceling an AppKit sheet can complete by activating its
            // owning application after Finder has selected the files.
            _ = finder.activate()
            return nil
        }
        guard let menu = tree(bar).first(where: { role($0) == "AXMenuBarItem" && title($0) == "Finder" }) else {
            return nil
        }
        if let services = tree(menu).first(where: {
            role($0) == "AXMenuItem" && title($0) == "Services" && point($0) != nil
        }) {
            return services
        }
        // Address Finder's own menu rather than clicking a menu-bar position
        // that another application can take while it becomes active.
        AXUIElementSetMessagingTimeout(menu, 0.5)
        AXUIElementPerformAction(menu, kAXPressAction as CFString)
        return nil
    }
    if let target = point(services) { mouse(.mouseMoved, target) }
    // Finder can report a menu item before its submenu has settled. Only
    // click a position that belongs to the active Finder across samples.
    var previous: CGPoint?
    var samples = 0
    let command = try wait("Finder did not present a stable \(action) command") { () -> AXUIElement? in
        guard workspace.frontmostApplication?.processIdentifier == finder.processIdentifier,
              let item = tree(services).first(where: { title($0) == action && availableMenuItem($0) }),
              let position = point(item) else {
            previous = nil
            samples = 0
            return nil
        }
        samples = position == previous ? samples + 1 : 1
        previous = position
        return samples >= 3 ? item : nil
    }
    return (services, command)
}
func availableMenuItem(_ item: AXUIElement) -> Bool {
    role(item) == "AXMenuItem" && point(item) != nil
        && (attribute(item, "AXEnabled") as? NSNumber)?.boolValue == true
}
func button(_ titleText: String, in root: AXUIElement) -> AXUIElement? {
    tree(root).first { role($0) == "AXButton" && title($0) == titleText && point($0) != nil }
}
func includesText(_ needle: String, in root: AXUIElement) -> Bool {
    tree(root).contains {
        title($0).contains(needle) || (attribute($0, "AXDescription") as? String)?.contains(needle) == true
            || (attribute($0, "AXValue") as? String)?.contains(needle) == true
    }
}

func checkSpotlight(_ result: URL) throws {
    guard result.lastPathComponent == "plain.tar.xz" else { throw Failure("Expected the Spotlight fixture") }
    let original = try Data(contentsOf: result)
    try run("/usr/bin/open", ["-a", bundle.path, result.path])
    let process = try wait("The archive did not open in ArcForge") { () -> NSRunningApplication? in
        guard let app = running(), app.isFinishedLaunching,
              workspace.frontmostApplication?.processIdentifier == app.processIdentifier else { return nil }
        return app
    }
    let owner = AXUIElementCreateApplication(process.processIdentifier)
    func focusedResult() -> AXUIElement? {
        guard workspace.frontmostApplication?.processIdentifier == process.processIdentifier,
              let window = attribute(owner, "AXFocusedWindow") as! AXUIElement?,
              title(window) == result.lastPathComponent else { return nil }
        return window
    }
    let document = try wait("Spotlight opened the wrong archive", focusedResult)
    func rows() -> [AXUIElement] {
        guard let window = focusedResult(), CFEqual(document, window),
              let table = tree(window).first(where: {
                  ["AXTable", "AXOutline"].contains(role($0))
                      && [title($0), attribute($0, "AXDescription") as? String].contains("Archive contents")
              }) else { return [] }
        return tree(table).filter { role($0) == "AXRow" && point($0) != nil }
    }
    func key(_ code: CGKeyCode, _ flags: CGEventFlags = []) throws {
        guard let window = focusedResult(), CFEqual(document, window) else {
            throw Failure("The Spotlight document lost focus before the next key")
        }
        for down in [true, false] {
            guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else {
                throw Failure("Failed to create a key event")
            }
            event.flags = flags
            event.post(tap: .cghidEventTap)
        }
    }
    func unfiltered() -> Bool? {
        let visible = rows()
        return visible.contains { includesText("Reports", in: $0) }
            && visible.contains { includesText("notes.txt", in: $0) } ? true : nil
    }
    _ = try wait("Missing original archive rows", unfiltered)
    try key(3, .maskCommand) // Command-F
    _ = try wait("Find did not focus the search field") { () -> Bool? in
        guard let field = attribute(owner, "AXFocusedUIElement") as! AXUIElement?,
              ["AXSearchField", "AXTextField"].contains(role(field)) else { return nil }
        return true
    }
    let query = "Itinerary.txt"
    NSPasteboard.general.clearContents()
    guard NSPasteboard.general.setString(query, forType: .string) else { throw Failure("Could not paste the query") }
    try key(9, .maskCommand) // Command-V
    _ = try wait("The result did not filter to the nested entry") { () -> Bool? in
        let visible = rows()
        return visible.contains { includesText(query, in: $0) }
            && !visible.contains { includesText("notes.txt", in: $0) } ? true : nil
    }
    try captureWindow("I19-result", document, process)
    try key(53) // Escape
    _ = try wait("Escape did not restore the original rows", unfiltered)
    try key(13, .maskCommand) // Command-W
    // Close Archive leaves the same window ready for a new document.
    _ = try wait("The archive did not return to Untitled") { () -> Bool? in
        guard let window = attribute(owner, "AXFocusedWindow") as! AXUIElement?,
              CFEqual(document, window), title(window) == "Untitled",
              button("Open Archive…", in: window) != nil else { return nil }
        return true
    }
    guard try Data(contentsOf: result) == original else { throw Failure("Search changed the Spotlight result") }
}

guard running() == nil else { throw Failure("Test must start with the packaged application closed") }
try run(registrar, ["-f", bundle.path])
defer {
    if let app = running() {
        _ = app.terminate()
        if (try? wait("ArcForge did not quit after the replay", timeout: 5, {
            app.isTerminated ? true : nil
        })) == nil {
            _ = app.forceTerminate()
            _ = try? wait("ArcForge did not terminate", timeout: 5) { app.isTerminated ? true : nil }
        }
    }
    try? run(registrar, ["-u", bundle.path])
}
func checkServices() throws {
    let (_, test) = try finderServices([archive], "Test with ArcForge")
    try capture("01-finder-archive-services")
    try click(test)
    let process: NSRunningApplication
    do {
        process = try wait("The Finder service did not launch the packaged ArcForge") { running() }
    } catch {
        let others = NSRunningApplication.runningApplications(withBundleIdentifier: bundleID)
            .compactMap { $0.bundleURL?.path }
        throw others.isEmpty ? error
            : Failure("Finder launched another copy of ArcForge: \(others.joined(separator: ", "))")
    }
    let app = AXUIElementCreateApplication(process.processIdentifier)
    let verified = "The entry in “\(archive.lastPathComponent)” is intact."
    let closeTest = try wait("The cold Finder command did not verify the selected archive") {
        includesText(verified, in: app) ? button("OK", in: app) : nil
    }
    try capture("02-finder-test-result")
    try click(closeTest)
    // Posting the mouse-up does not mean AppKit has finished dismissing
    // the sheet. Do not send Finder another request until it has (#1181).
    _ = try wait("The Test result stayed open before Extract") { () -> Bool? in
        guard let windows = attribute(app, "AXWindows") as? [AXUIElement],
              !windows.isEmpty else { return nil }
        return !includesText(verified, in: app) && !windows.contains(where: {
            tree($0).contains { role($0) == "AXSheet" }
        }) ? true : nil
    }

    let (_, extract) = try finderServices([archive], "Extract with ArcForge")
    try click(extract)
    let cancelExtract = try wait("The warm Extract command did not present a destination chooser") {
        includesText("Choose a folder for extraction", in: app) ? button("Cancel", in: app) : nil
    }
    try capture("03-finder-extract-destination")
    try click(cancelExtract)
    _ = try wait("The canceled destination chooser stayed open") {
        includesText("Choose a folder for extraction", in: app) ? nil : true
    }

    let (services, compress) = try finderServices([first, second], "Compress with ArcForge")
    guard !tree(services).contains(where: {
        ["Extract with ArcForge", "Test with ArcForge"].contains(title($0)) && availableMenuItem($0)
    })
    else { throw Failure("Finder offered an archive action for plain text files") }
    try click(compress)
    _ = try wait("The warm Compress command did not show both selected files") {
        button("More Options", in: app) != nil && includesText("2 files, ", in: app)
            ? button("Create", in: app) : nil
    }
    try capture("04-finder-compress-selection")
    let cancelCompress = try wait("New Archive did not offer Cancel") { button("Cancel", in: app) }
    try click(cancelCompress)
    _ = try wait("New Archive did not close") {
        button("Create", in: app) == nil ? true : nil
    }
    _ = try wait("ArcForge did not regain focus after New Archive closed") {
        workspace.frontmostApplication?.processIdentifier == process.processIdentifier ? true : nil
    }
    let help = try wait("ArcForge did not offer its Help menu") { () -> AXUIElement? in
        let bar = attribute(app, "AXMenuBar") as! AXUIElement?
        return bar.flatMap { tree($0).first { role($0) == "AXMenuBarItem" && title($0) == "Help" } }
    }
    try click(help)
    // macOS puts a search field on top of an open Help menu a moment later,
    // and the items move down. A click at the first place would miss.
    var place: CGPoint?
    var steady = 0
    let setup = try wait("Help did not offer Desktop Setup") { () -> AXUIElement? in
        let item = tree(help).first { title($0) == "Desktop Setup…" && availableMenuItem($0) }
        let now = item.flatMap(point)
        steady = now != nil && now == place ? steady + 1 : 0
        place = now
        return steady >= 5 ? item : nil
    }
    try click(setup)
    let closeSetup = try wait("Desktop Setup did not report the packaged Finder Services") {
        includesText("Finder Services are included.", in: app) ? button("OK", in: app) : nil
    }
    try capture("05-desktop-setup")
    try click(closeSetup)
    guard try Data(contentsOf: archive) == original,
          workspace.urlForApplication(toOpen: archive) == previousDefault else {
        throw Failure("The Finder actions changed the source archive or its default application")
    }
    print("Finder Services passed: cold Test, warm Extract, warm multi-file Compress, and Desktop Setup.")
}

func checkShare() throws {
    let plugin = bundle.appendingPathComponent("Contents/PlugIns/ArcForgeShare.appex")
    let identifier = "com.stokaro.arcforge.share"
    guard let extensionBundle = Bundle(url: plugin), extensionBundle.bundleIdentifier == identifier,
          let entry = extensionBundle.infoDictionary?["NSExtension"] as? [String: Any],
          let attributes = entry["NSExtensionAttributes"] as? [String: Any],
          let rule = attributes["NSExtensionActivationRule"] as? String else {
        throw Failure("No packaged ArcForge sharing extension")
    }
    let predicate = NSPredicate(format: rule)
    func offered(_ type: String) -> Bool {
        predicate.evaluate(with: ["extensionItems": [["attachments": [["registeredTypeIdentifiers": [type]]]]]])
    }
    guard offered("public.file-url"), !offered("public.plain-text"), !offered("public.url") else {
        throw Failure("Share must accept local files and exclude plain text and web links")
    }
    var originals: [URL: Data] = [:]
    for index in 1...4 {
        guard let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 16, pixelsHigh: 16,
                  bitsPerSample: 8, samplesPerPixel: 3, hasAlpha: false, isPlanar: false,
                  colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else {
            throw Failure("Could not allocate a TIFF fixture")
        }
        for y in 0..<16 {
            for x in 0..<16 {
                bitmap.setColor(NSColor(deviceRed: CGFloat(index) / 5, green: 0.6, blue: 0.3, alpha: 1), atX: x, y: y)
            }
        }
        guard let image = bitmap.tiffRepresentation else { throw Failure("Could not encode the TIFF") }
        let url = files.appendingPathComponent("Field \(index).tiff")
        try image.write(to: url, options: .withoutOverwriting)
        originals[url] = image
    }
    let expected = originals.keys.map(\.lastPathComponent).sorted()
    let existing = output.appendingPathComponent("Existing.zip")
    try run("/usr/bin/zip", ["-q", "-j", existing.path, files.appendingPathComponent("Field 1.tiff").path])
    let bytes = try Data(contentsOf: existing)
    try run("/usr/bin/open", ["-a", bundle.path, existing.path])
    let tool = "/usr/bin/pluginkit"
    try run(tool, ["-a", plugin.path])
    defer { try? run(tool, ["-e", "ignore", "-i", identifier]) }
    try run(tool, ["-e", "use", "-i", identifier])
    try run(tool, ["-m", "-i", identifier])
    // Close the normal document before testing the service-only launch.
    // This also avoids a relaunch while a service-only process is exiting.
    for stage in ["warm", "cold"] {
        var existingPID: pid_t?
        if stage == "warm" {
            existingPID = try wait("No regular ArcForge window before the warm share") { () -> pid_t? in
                guard let process = running(), process.isFinishedLaunching,
                      workspace.frontmostApplication?.processIdentifier == process.processIdentifier else { return nil }
                let owner = AXUIElementCreateApplication(process.processIdentifier)
                guard let windows = attribute(owner, "AXWindows") as? [AXUIElement],
                      windows.contains(where: { point($0) != nil && includesText("Field 1.tiff", in: $0) }),
                      button("Create", in: owner) == nil else { return nil }
                return process.processIdentifier
            }
        }
        let (finder, app) = try selectInFinder(originals.keys.sorted { $0.path < $1.path }, "Share")
        let command = try wait("No Share button in the Finder toolbar") { () -> AXUIElement? in
            let windows = attribute(app, "AXWindows") as? [AXUIElement] ?? []
            guard let window = windows.first, title(window) == files.lastPathComponent,
                  let toolbar = tree(window).first(where: { role($0) == "AXToolbar" }) else { return nil }
            return tree(toolbar).first { node in
                ["AXButton", "AXMenuButton"].contains(role(node))
                    && [title(node), attribute(node, "AXDescription") as? String].contains("Share")
                    && point(node) != nil
            }
        }
        guard workspace.frontmostApplication?.processIdentifier == finder.processIdentifier else {
            throw Failure("Finder lost focus before Share")
        }
        // Finder rearranges the toolbar as the folder finishes loading.
        // Address the button itself even when its frame is moving.
        guard AXUIElementPerformAction(command, kAXPressAction as CFString) == .success else {
            throw Failure("Finder did not accept the Share button press")
        }
        let receiver = try wait("The Finder picker did not offer ArcForge") { () -> AXUIElement? in
            let windows = attribute(app, "AXWindows") as? [AXUIElement] ?? []
            return windows.flatMap(tree).first { node in
                ["AXButton", "AXMenuItem", "AXRadioButton"].contains(role(node))
                    && [title(node), attribute(node, "AXDescription") as? String].contains("ArcForge")
                    && point(node) != nil
            }
        }
        try capture("I17-\(stage)-picker")
        guard workspace.frontmostApplication?.processIdentifier == finder.processIdentifier else {
            throw Failure("Finder lost focus in the \(stage) share picker")
        }
        guard running()?.processIdentifier == existingPID else { throw Failure("Unexpected app state before \(stage) share") }
        // Only invoke the local ArcForge extension by its exact accessible name.
        guard AXUIElementPerformAction(receiver, kAXPressAction as CFString) == .success else {
            throw Failure("The ArcForge sharing service did not accept the selection")
        }
        let process = try wait("No ArcForge process after Share") { running() }
        if let existingPID, existingPID != process.processIdentifier { throw Failure("Warm share relaunched ArcForge") }
        let owner = AXUIElementCreateApplication(process.processIdentifier)
        func draft() -> AXUIElement? {
            let windows = attribute(owner, "AXWindows") as? [AXUIElement] ?? []
            let drafts = windows.filter { button("Create", in: $0) != nil }
            guard drafts.count == 1, let window = drafts.first, button("More Options", in: window) != nil else { return nil }
            return window
        }
        let summary = try wait("Expected a single new archive with four inputs on \(stage) launch", timeout: 45) { () -> AXUIElement? in
            guard let window = draft() else { return nil }
            return tree(window).first { node in
                ["AXDescription", "AXTitle", "AXValue"].contains {
                    (attribute(node, $0) as? String)?.hasPrefix("4 files, ") == true
                }
            }
        }
        guard let form = draft() else { throw Failure("The shared draft closed before capture") }
        try captureWindow("I17-\(stage)-draft", form, process)
        guard AXUIElementPerformAction(summary, kAXPressAction as CFString) == .success else {
            throw Failure("Could not expand the shared files")
        }
        let cancel = try wait("The draft did not list the four exact TIFF names") { () -> AXUIElement? in
            guard let window = draft() else { return nil }
            for table in tree(window) where role(table) == "AXTable" {
                let rows = attribute(table, "AXRows") as? [AXUIElement] ?? []
                let names = rows.compactMap { row in
                    tree(row).filter { role($0) == "AXStaticText" }.compactMap { attribute($0, "AXValue") as? String }.first
                }
                if rows.count == expected.count && names.sorted() == expected { return button("Cancel", in: window) }
            }
            return nil
        }
        try captureWindow("I17-\(stage)-files", form, process)
        try click(cancel)
        _ = try wait("The canceled share stayed open") { button("Create", in: owner) == nil ? true : nil }
        for _ in 0..<10 {
            RunLoop.main.run(until: Date().addingTimeInterval(0.1))
            guard button("Create", in: owner) == nil else { throw Failure("A second draft appeared after Cancel") }
        }
        guard try manager.contentsOfDirectory(atPath: files.path).filter({ $0 != ".DS_Store" }).sorted() == expected,
              try Data(contentsOf: existing) == bytes,
              try originals.allSatisfy({ try Data(contentsOf: $0.key) == $0.value }) else {
            throw Failure("Cancel changed the source directory or one of the TIFFs")
        }
        if stage == "warm" {
            guard includesText("Field 1.tiff", in: owner) else { throw Failure("Warm share lost the document") }
            _ = process.terminate()
            _ = try wait("ArcForge did not quit before the cold share") { process.isTerminated ? true : nil }
        }
        print("I17 \(stage) passed, one draft, four unchanged TIFFs.")
    }
}

NSUpdateDynamicServices()
do {
    if share { try checkShare() } else { try checkServices() }
} catch {
    try? capture("failed")
    throw error
}
