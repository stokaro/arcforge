// Probe for #1159: run the Extract and Compress services of Finder to their
// end, and look at the permissions of what they write. Made from
// scripts/check_macos_finder_services.swift, which cancels both.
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

func run(_ tool: String, _ arguments: [String], in directory: URL? = nil) throws {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: tool)
    if let directory { process.currentDirectoryURL = directory }
    process.arguments = arguments
    try process.run()
    process.waitUntilExit()
    guard process.terminationStatus == 0 else { throw Failure("\(tool) failed") }
}

let environment = ProcessInfo.processInfo.environment
guard environment["GITHUB_ACTIONS"] == "true", environment["RUNNER_ENVIRONMENT"] == "github-hosted",
      AXIsProcessTrusted(), CGPreflightPostEventAccess(), CGPreflightScreenCaptureAccess(),
      CommandLine.arguments.count >= 3 else {
    throw Failure("Pass ArcForge.app and a new output directory on an isolated hosted desktop with native input and capture.")
}
let bundle = URL(fileURLWithPath: CommandLine.arguments[1]).resolvingSymlinksInPath()
let sandboxed = CommandLine.arguments.count == 4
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
// The first file can be run, so that the service has a mode to give back.
try manager.setAttributes([.posixPermissions: 0o755], ofItemAtPath: first.path)
// Finder extracts directly into the chosen directory. Give the fixture
// its own top-level folder, separate from the files used for compression.
let input = output.appendingPathComponent("Input", isDirectory: true)
let payload = input.appendingPathComponent("Finder payload", isDirectory: true)
try manager.createDirectory(at: payload, withIntermediateDirectories: true)
try manager.setAttributes([.posixPermissions: 0o755], ofItemAtPath: payload.path)
try manager.copyItem(at: first, to: payload.appendingPathComponent(first.lastPathComponent))
try run("/usr/bin/zip", ["-qr", archive.path, payload.lastPathComponent], in: input)
func mode(_ url: URL) throws -> String {
    let attributes = try manager.attributesOfItem(atPath: url.path)
    return String((attributes[.posixPermissions] as? NSNumber)?.intValue ?? 0, radix: 8)
}
func texts(_ root: AXUIElement) -> [String] {
    tree(root).flatMap { [title($0), attribute($0, "AXValue") as? String ?? ""] }.filter { !$0.isEmpty }
}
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
    let command = try wait("Finder did not offer \(action)") {
        tree(services).first { title($0) == action && availableMenuItem($0) }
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
        title($0).contains(needle) || (attribute($0, "AXValue") as? String)?.contains(needle) == true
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
    let verified = "All 2 entries in “\(archive.lastPathComponent)” are intact."
    let closeTest = try wait("The cold Finder command did not verify the selected archive") {
        includesText(verified, in: app) ? button("OK", in: app) : nil
    }
    try capture("02-finder-test-result")
    try click(closeTest)

    let (_, extract) = try finderServices([archive], "Extract with ArcForge")
    try click(extract)
    let choose = try wait("The warm Extract command did not present a destination chooser") {
        includesText("Choose a folder for extraction", in: app)
            ? button("Open", in: app) ?? button("Choose", in: app) : nil
    }
    try capture("03-finder-extract-destination")
    try click(choose)
    let goOn = try wait("The chosen folder did not open the options") { button("Continue…", in: app) }
    try capture("04-extraction-options")
    try click(goOn)
    let confirm = try wait("The options did not ask before the extraction") {
        includesText("Extract archive entries", in: app) ? button("Extract", in: app) : nil
    }
    try click(confirm)
    let done = try wait("The extraction did not end") {
        includesText("Extraction complete", in: app) ? button("Done", in: app) : nil
    }
    try capture("05-extraction-complete")
    try click(done)
    // The panel starts where the system wants, on a new account often Documents.
    let home = manager.homeDirectoryForCurrentUser
    let places = [files, output, home] + ["Documents", "Desktop", "Downloads"].map { home.appendingPathComponent($0) }
    let extracted = try wait("The extracted folder was not found in \(places.map(\.path))") { () -> URL? in
        places.lazy.flatMap { (try? manager.contentsOfDirectory(at: $0, includingPropertiesForKeys: nil)) ?? [] }
            .first { $0.lastPathComponent == payload.lastPathComponent }
    }
    print("Extracted to", extracted.path)
    let script = extracted.appendingPathComponent(first.lastPathComponent)
    guard try Data(contentsOf: script) == Data(contentsOf: first) else {
        throw Failure("The extracted script differs from the original")
    }
    let extractedModes = [try mode(extracted), try mode(script)]
    print("Extract with ArcForge: folder \(extractedModes[0]), file \(extractedModes[1])")
    guard extractedModes == ["755", "755"] else { throw Failure("Expected 755 for both") }

    if !sandboxed {
        let (_, compress) = try finderServices([first, second], "Compress with ArcForge")
        try click(compress)
        let create = try wait("The warm Compress command did not show both selected files") {
            includesText("What goes into the archive?", in: app) && includesText("2 files, ", in: app)
                ? button("Create", in: app) : nil
        }
        try capture("06-finder-compress-selection")
        try click(create)
        let made = try wait("Create did not write an archive", timeout: 30) { () -> URL? in
            let items = try? manager.contentsOfDirectory(at: files, includingPropertiesForKeys: nil)
            return items?.first { $0.pathExtension == "zip" && $0.lastPathComponent != archive.lastPathComponent }
        }
        try capture("07-archive-created")
        print("Compress with ArcForge: \(made.lastPathComponent) \(try mode(made))")
        guard try mode(made) == "644" else { throw Failure("Expected 644 for a new archive") }
    }
    guard try Data(contentsOf: archive) == original,
          workspace.urlForApplication(toOpen: archive) == previousDefault else {
        throw Failure("The Finder actions changed the source archive or its default application")
    }
    print("The services of Finder give the usual permissions.")
} catch {
    try? capture("failed")
    if let app = running() { print("ArcForge shows:", texts(AXUIElementCreateApplication(app.processIdentifier))) }
    throw error
}
