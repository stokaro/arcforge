// Exercise the packaged Finder Services through Finder's own menu.
// Run on the isolated native CI desktop, with Accessibility and input access.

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
guard environment["GITHUB_ACTIONS"] == "true", environment["RUNNER_ENVIRONMENT"] == "github-hosted",
      AXIsProcessTrusted(), CGPreflightPostEventAccess(), CGPreflightScreenCaptureAccess(),
      CommandLine.arguments.count == 3 else {
    throw Failure("Pass ArcForge.app and a new output directory on an isolated hosted desktop with native input and capture.")
}
let bundle = URL(fileURLWithPath: CommandLine.arguments[1]).resolvingSymlinksInPath()
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let manager = FileManager.default
try manager.createDirectory(at: output, withIntermediateDirectories: true)
let files = output.appendingPathComponent("Selection", isDirectory: true)
try manager.createDirectory(at: files, withIntermediateDirectories: true)
let archive = files.appendingPathComponent("-Finder café 日本.zip")
let second = files.appendingPathComponent("Second Finder file.txt")
let first = files.appendingPathComponent("-First Finder file.txt")
try Data("Finder service fixture\n".utf8).write(to: first)
try Data("A second selected file\n".utf8).write(to: second)
try run("/usr/bin/zip", ["-q", "-j", archive.path, first.path])
let original = try Data(contentsOf: archive)
let workspace = NSWorkspace.shared
let previousDefault = workspace.urlForApplication(toOpen: archive)
let registrar = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
let bundleID = Bundle(url: bundle)?.bundleIdentifier ?? "com.stokaro.arcforge"
func running() -> NSRunningApplication? {
    NSRunningApplication.runningApplications(withBundleIdentifier: bundleID)
        .first { $0.bundleURL?.resolvingSymlinksInPath().path == bundle.path }
}
func capture(_ name: String) throws {
    try run("/usr/sbin/screencapture", ["-x", output.appendingPathComponent("\(name).png").path])
}
func finderServices(_ selection: [URL], _ action: String) throws -> (AXUIElement, AXUIElement) {
    workspace.activateFileViewerSelecting(selection)
    let finder = try wait("Finder did not activate for \(action)") {
        let front = workspace.frontmostApplication
        return front?.bundleIdentifier == "com.apple.finder" ? front : nil
    }
    let app = AXUIElementCreateApplication(finder.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 1)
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
NSUpdateDynamicServices()
do {
    let (_, test) = try finderServices([archive], "Test with ArcForge")
    try capture("01-finder-archive-services")
    try click(test)
    let process = try wait("The Finder service did not launch the packaged ArcForge") { running() }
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
} catch {
    try? capture("failed")
    throw error
}
