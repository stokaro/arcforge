import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

struct ReplayFailure: Error, CustomStringConvertible {
    let description: String
}

func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw ReplayFailure(description: message) }
}

func pause(_ seconds: TimeInterval) {
    RunLoop.current.run(until: Date().addingTimeInterval(seconds))
}

func wait<T>(_ message: String, seconds: TimeInterval = 6, for value: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(seconds)
    repeat {
        if let result = value() { return result }
        pause(0.1)
    } while Date() < deadline
    throw ReplayFailure(description: message)
}

func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else { return nil }
    return value
}

func element(_ parent: AXUIElement, _ name: String) -> AXUIElement? {
    guard let value = attribute(parent, name), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
    return (value as! AXUIElement)
}

func string(_ element: AXUIElement, _ name: String) -> String? {
    attribute(element, name) as? String
}

func children(_ element: AXUIElement) -> [AXUIElement] {
    attribute(element, "AXChildren") as? [AXUIElement] ?? []
}

func tree(_ element: AXUIElement, depth: Int = 7, limit: Int = 100) -> [AXUIElement] {
    var result: [AXUIElement] = []
    var pending = [(element, depth)]
    while result.count < limit, let (node, remaining) = pending.popLast() {
        result.append(node)
        if remaining > 1 {
            pending.append(contentsOf: children(node).prefix(50).reversed().map { ($0, remaining - 1) })
        }
    }
    return result
}

func bounds(_ element: AXUIElement) -> CGRect? {
    guard let position = attribute(element, "AXPosition"), CFGetTypeID(position) == AXValueGetTypeID(),
          let size = attribute(element, "AXSize"), CFGetTypeID(size) == AXValueGetTypeID() else { return nil }
    var point = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &point),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions) else { return nil }
    let rect = CGRect(origin: point, size: dimensions)
    return rect.isEmpty ? nil : rect
}

func snapshot(_ root: AXUIElement, at url: URL) throws {
    let nodes: [[String: Any]] = tree(root, limit: 400).map { node in
        let fields = ["AXRole", "AXSubrole", "AXTitle", "AXDescription", "AXIdentifier", "AXPlaceholderValue", "AXValue"]
        var attributes: [String: Any] = [:]
        for field in fields { attributes[field] = string(node, field) }
        if let rect = bounds(node) {
            attributes["bounds"] = [rect.minX, rect.minY, rect.width, rect.height]
        }
        return attributes
    }
    try JSONSerialization.data(withJSONObject: nodes, options: [.prettyPrinted, .sortedKeys]).write(to: url)
}

func capture(_ window: AXUIElement, at url: URL) throws {
    guard let frame = bounds(window) else { throw ReplayFailure(description: "No window bounds") }
    let region = [frame.minX, frame.minY, frame.width, frame.height].map { String(Int($0.rounded())) }
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    process.arguments = ["-x", "-R", region.joined(separator: ","), url.path]
    try process.run()
    process.waitUntilExit()
    try require(process.terminationStatus == 0, "Could not capture \(url.lastPathComponent)")
}

func viewItem(_ app: AXUIElement, _ title: String) throws -> AXUIElement {
    let view = try wait("View menu is unavailable") {
        element(app, "AXMenuBar").flatMap { children($0).first { string($0, "AXTitle") == "View" } }
    }
    try click(view, name: "View")
    return try wait("View does not expose a visible \(title)") {
        tree(view, depth: 4).first { string($0, "AXTitle") == title && bounds($0) != nil }
    }
}

func quit(_ application: Process) throws {
    guard let running = NSRunningApplication(processIdentifier: application.processIdentifier) else {
        throw ReplayFailure(description: "ArcForge exited before Quit")
    }
    try require(running.terminate(), "ArcForge did not accept Quit")
    _ = try wait("ArcForge ignored Quit") { application.isRunning ? nil : true }
    try require(application.terminationReason == .exit && application.terminationStatus == 0,
                "ArcForge quit abnormally: \(application.terminationReason), status \(application.terminationStatus)")
}

func openWorkspace(_ executable: URL, fixture: URL, settings: URL) throws -> (Process, AXUIElement, AXUIElement) {
    let application = Process()
    application.executableURL = executable
    application.arguments = [fixture.path]
    application.environment = ProcessInfo.processInfo.environment.merging([
        "ARCFORGE_PORTABLE_HOME": settings.path,
    ]) { _, current in current }
    let log = output.appendingPathComponent("application-\(UUID().uuidString).log")
    try Data().write(to: log)
    let stream = try FileHandle(forWritingTo: log)
    defer { try? stream.close() }
    application.standardOutput = stream
    application.standardError = stream
    try application.run()
    do {
        let app = AXUIElementCreateApplication(application.processIdentifier)
        _ = AXUIElementSetMessagingTimeout(app, 0.5)
        let window = try wait("ArcForge did not expose the native archive window", seconds: 25) {
            guard application.isRunning else { return nil as AXUIElement? }
            _ = NSRunningApplication(processIdentifier: application.processIdentifier)?.activate()
            let windows = attribute(app, "AXWindows") as? [AXUIElement] ?? []
            return windows.first { string($0, "AXRole") == "AXWindow" &&
                string($0, "AXTitle")?.contains(fixture.lastPathComponent) == true }
        }
        if let frame = bounds(window), !display.contains(frame) {
            var origin = CGPoint(x: display.midX - frame.width / 2, y: display.midY - frame.height / 2)
            guard let position = AXValueCreate(.cgPoint, &origin) else {
                throw ReplayFailure(description: "Could not convert the target window position")
            }
            try require(AXUIElementSetAttributeValue(window, "AXPosition" as CFString, position) == .success,
                        "Could not move ArcForge onto the selected display")
        }
        _ = try wait("The archive and native toolbar did not become ready in the selected display") {
            NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier &&
                string(window, "AXTitle")?.contains(fixture.lastPathComponent) == true &&
                bounds(window).map { display.contains($0) } == true && usableToolbar(window) ? true : nil
        }
        return (application, app, window)
    } catch {
        if application.isRunning {
            application.terminate()
            throw error
        }
        throw ReplayFailure(description: "ArcForge exited during launch with status \(application.terminationStatus)")
    }
}

func toolbar(_ window: AXUIElement) -> AXUIElement? {
    element(window, "AXToolbar") ?? tree(window, depth: 3).first { string($0, "AXRole") == "AXToolbar" }
}

func searchField(_ window: AXUIElement) -> AXUIElement? {
    toolbar(window).flatMap { tree($0).first {
        string($0, "AXSubrole") == "AXSearchField" || string($0, "AXPlaceholderValue") == "Search"
    } }
}

func usableToolbar(_ window: AXUIElement) -> Bool {
    guard let bar = toolbar(window) else { return false }
    return tree(bar).contains { string($0, "AXRole") == "AXButton" && bounds($0) != nil }
}

func waitForSearch(_ window: AXUIElement, visible: Bool) throws {
    var consecutive = 0
    _ = try wait("The stable toolbar did not reach Search visibility \(visible)") {
        let matches = usableToolbar(window) && doneButton(window) == nil && (searchField(window) != nil) == visible
        consecutive = matches ? consecutive + 1 : 0
        return consecutive >= 3 ? true : nil
    }
}

func doneButton(_ window: AXUIElement) -> AXUIElement? {
    tree(window, limit: 180).first { string($0, "AXRole") == "AXButton" && string($0, "AXTitle") == "Done" }
}

func postMouse(_ kind: CGEventType, _ point: CGPoint) throws {
    guard let event = CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: point, mouseButton: .left) else {
        throw ReplayFailure(description: "Could not create pointer event")
    }
    event.post(tap: .cghidEventTap)
}

func click(_ element: AXUIElement, name: String) throws {
    guard let rect = bounds(element) else { throw ReplayFailure(description: "No bounds for \(name)") }
    let center = CGPoint(x: rect.midX, y: rect.midY)
    try postMouse(.mouseMoved, center)
    pause(0.10)
    try postMouse(.leftMouseDown, center)
    pause(0.06)
    try postMouse(.leftMouseUp, center)
}

func drag(_ start: CGPoint, to end: CGPoint) throws {
    try postMouse(.mouseMoved, start)
    try postMouse(.leftMouseDown, start)
    pause(0.10)
    for step in 1...20 {
        let portion = Double(step) / 20
        try postMouse(.leftMouseDragged, CGPoint(x: start.x + portion * (end.x - start.x),
                                                y: start.y + portion * (end.y - start.y)))
        pause(0.035)
    }
    pause(0.12)
    try postMouse(.leftMouseUp, end)
}

func key(_ code: CGKeyCode, flags: CGEventFlags = []) throws {
    for down in [true, false] {
        guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else {
            throw ReplayFailure(description: "Could not create key event \(code)")
        }
        event.flags = flags
        event.post(tap: .cghidEventTap)
        pause(0.05)
    }
}

func escape() throws { try key(53) }

func verifyDisplayMode(_ title: String, app: AXUIElement, saveTo url: URL) throws {
    let selected = try viewItem(app, title)
    guard let menu = element(selected, "AXParent") else { throw ReplayFailure(description: "No native View menu") }
    let modes = ["Toolbar Icons Only", "Toolbar Icons and Text", "Toolbar Text Only"]
    let marks = children(menu).compactMap { item -> (String, String)? in
        guard let name = string(item, "AXTitle"), modes.contains(name) else { return nil }
        return (name, string(item, "AXMenuItemMarkChar") ?? "")
    }
    let states = Dictionary(uniqueKeysWithValues: marks)
    try JSONSerialization.data(withJSONObject: states, options: [.prettyPrinted, .sortedKeys]).write(to: url)
    try escape()
    try require(states.count == modes.count && states[title].map { ["✓", "✔"].contains($0) } == true &&
                states.filter { !$0.value.isEmpty }.count == 1,
                "Expected exactly \(title) checked in View; observed \(states)")
}

let environment = ProcessInfo.processInfo.environment
try require(environment["RUNNER_ENVIRONMENT"] == "github-hosted", "Use an isolated hosted desktop")
try require(CGPreflightPostEventAccess() && CGPreflightScreenCaptureAccess() && AXIsProcessTrusted(),
            "Native desktop permissions unavailable")
try require(CommandLine.arguments.count == 4, "Pass the packaged executable, original fixture, and output directory")
let executable = URL(fileURLWithPath: CommandLine.arguments[1])
let fixture = URL(fileURLWithPath: CommandLine.arguments[2])
let output = URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true)
let originalArchive = try Data(contentsOf: fixture)
let settings = output.appendingPathComponent("settings", isDirectory: true)
try FileManager.default.createDirectory(at: settings, withIntermediateDirectories: false)
let displayID = environment["ARCFORGE_PROBE_DISPLAY_ID"].flatMap(UInt32.init) ?? CGMainDisplayID()
let display = CGDisplayBounds(displayID)
let selectedScreen = NSScreen.screens.first {
    ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value == displayID
}
let backingScale = selectedScreen?.backingScaleFactor ?? 0
let expectedScale = environment["ARCFORGE_PROBE_DISPLAY_ID"] == nil ? 1.0 : 2.0
try require(backingScale == expectedScale, "Expected \(expectedScale)×, observed \(backingScale)×")
let appearance = environment["ARCFORGE_PROBE_APPEARANCE"] ?? "light"
let size: [String: Double] = ["width": min(1280, display.width - 100), "height": min(740, display.height - 100)]
let profile = settings.appendingPathComponent("settings.json")
try JSONSerialization.data(withJSONObject: ["window": size, "appearance": appearance, "future_option": "keep"])
    .write(to: profile)

func readProfile() -> [String: Any]? {
    guard let data = try? Data(contentsOf: profile) else { return nil }
    return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
}

func surfaceLuma(_ name: String, x: Double, y: Double) throws -> Double {
    let url = output.appendingPathComponent(name + ".png")
    let data = try Data(contentsOf: url)
    guard let bitmap = NSBitmapImageRep(data: data) else {
        throw ReplayFailure(description: "Could not read the composed image \(name)")
    }
    let centerX = Int(Double(bitmap.pixelsWide) * x)
    let centerY = Int(Double(bitmap.pixelsHigh) * y)
    var values: [Double] = []
    for dx in -3...3 {
        for dy in -3...3 {
            if let color = bitmap.colorAt(x: centerX + dx, y: centerY + dy)?.usingColorSpace(.sRGB) {
                values.append(0.2126 * color.redComponent + 0.7152 * color.greenComponent + 0.0722 * color.blueComponent)
            }
        }
    }
    try require(values.count == 49, "Could not read all sample pixels from \(name)")
    return values.sorted()[24]
}

func verifyFoldersFirst(_ expected: Bool, app: AXUIElement) throws {
    let item = try viewItem(app, "Folders First")
    let marked = (string(item, "AXMenuItemMarkChar") ?? "").isEmpty == false
    try escape()
    try require(marked == expected, "Expected Folders First checked=\(expected), got \(marked)")
}

func checkWorkspaceReset(app: AXUIElement, window: AXUIElement) throws {
    try key(43, flags: .maskCommand)
    let panel = try wait("Command-comma did not focus the native Settings window") {
        element(app, "AXFocusedWindow").flatMap { string($0, "AXTitle") == "ArcForge Settings" ? $0 : nil }
    }
    if let frame = bounds(panel), !display.contains(frame) {
        var center = CGPoint(x: display.midX - frame.width / 2, y: display.midY - frame.height / 2)
        guard let position = AXValueCreate(.cgPoint, &center) else {
            throw ReplayFailure(description: "Could not convert the Settings position")
        }
        try require(AXUIElementSetAttributeValue(panel, "AXPosition" as CFString, position) == .success,
                    "Could not move the native Settings window to the selected display")
    }
    try save(panel, "08-native-settings")
    let reset = try wait("No native workspace Reset button") {
        tree(panel).first { string($0, "AXRole") == "AXButton" &&
            string($0, "AXTitle") == "Reset Workspace Settings…" && bounds($0) != nil }
    }
    func presentReset() throws -> AXUIElement {
        try click(reset, name: "Reset Workspace Settings")
        return try wait("No Reset confirmation owned by native Settings") {
            children(panel).first { string($0, "AXRole") == "AXSheet" && tree($0).contains {
                string($0, "AXRole") == "AXButton" && string($0, "AXTitle") == "Reset Settings"
            } }
        }
    }
    _ = try presentReset()
    try save(panel, "09-reset-sheet")
    try escape()
    _ = try wait("Escape did not dismiss the owned Reset confirmation") {
        children(panel).contains { string($0, "AXRole") == "AXSheet" } ? nil : true
    }
    try require(readProfile()?["folders_first"] as? Bool == true, "Cancel discarded the saved workspace preference")
    let confirmSheet = try presentReset()
    let confirm = try wait("No visible Reset Settings action") {
        tree(confirmSheet).first { string($0, "AXRole") == "AXButton" &&
            string($0, "AXTitle") == "Reset Settings" && bounds($0) != nil }
    }
    try click(confirm, name: "Reset Settings")
    _ = try wait("Reset did not remove the owned preference and retain the future key") {
        guard let updated = readProfile(), updated["future_option"] as? String == "keep",
              updated["folders_first"] == nil else { return nil as Bool? }
        return true
    }
    if let focused = element(app, "AXFocusedWindow"), string(focused, "AXTitle") == "ArcForge Settings" {
        try escape()
    }
    _ = try wait("Escape did not restore focus to the archive") {
        element(app, "AXFocusedWindow").flatMap {
            string($0, "AXTitle")?.contains(fixture.lastPathComponent) == true ? true : nil
        }
    }
    try verifyFoldersFirst(false, app: app)
    try save(window, "10-reset-restored-workspace")
    try key(43, flags: .maskCommand)
    let restoredPanel = try wait("System Settings appearance was not observable after Reset") {
        element(app, "AXFocusedWindow").flatMap { string($0, "AXTitle") == "ArcForge Settings" ? $0 : nil }
    }
    try save(restoredPanel, "11-settings-after-reset")
    try escape()
}

func save(_ window: AXUIElement, _ name: String) throws {
    try snapshot(window, at: output.appendingPathComponent(name + ".json"))
    try capture(window, at: output.appendingPathComponent(name + ".png"))
}

func openPalette(_ app: AXUIElement, window: AXUIElement, name: String) throws -> AXUIElement {
    let panel = try viewItem(app, "Customize Toolbar…")
    try click(panel, name: "Customize Toolbar")
    do {
        return try wait("The native palette did not open after clicking Customize Toolbar") {
            children(window).first { string($0, "AXSubrole") == "AXToolbarConfig" }
        }
    } catch {
        try save(window, name + "-diagnostic")
        throw error
    }
}

func choosePaletteMode(_ title: String, palette: AXUIElement) throws {
    let show = try wait("The palette does not expose the Show pop-up") {
        tree(palette).first { string($0, "AXRole") == "AXPopUpButton" }
    }
    if string(show, "AXValue") == title { return }
    try click(show, name: "Show")
    let mode = try wait("The Show pop-up does not expose \(title)") {
        tree(show).first { string($0, "AXRole") == "AXMenuItem" && string($0, "AXTitle") == title && bounds($0) != nil }
    }
    try click(mode, name: title)
    _ = try wait("The AppKit pop-up did not report \(title)") {
        string(show, "AXValue") == title ? true : nil
    }
}

func finishPalette(_ window: AXUIElement) throws {
    guard let done = doneButton(window) else { throw ReplayFailure(description: "No Done button in the palette") }
    try click(done, name: "Done")
}

func run() throws {
    let settingsOnly = environment["ARCFORGE_PROBE_SETTINGS_ONLY"] == "1"
    let (app, target, window) = try openWorkspace(executable, fixture: fixture, settings: settings)
    defer { if app.isRunning { app.terminate() } }
    try waitForSearch(window, visible: true)
    try verifyFoldersFirst(false, app: target)
    try click(viewItem(target, "Folders First"), name: "Folders First")
    _ = try wait("Folders First was not saved through View") {
        readProfile()?["folders_first"] as? Bool == true ? true : nil
    }
    if settingsOnly {
        try save(window, "07-reset-relaunched")
        try checkWorkspaceReset(app: target, window: window)
        try quit(app)
        try publishReport(toolbarReplayed: false)
        return
    }
    try save(window, "01-default")
    try verifyDisplayMode("Toolbar Icons Only", app: target, saveTo: output.appendingPathComponent("01-default-mode.json"))
    let palette = try openPalette(target, window: window, name: "02-palette")
    try save(window, "02-palette")
    guard let search = searchField(window), let field = bounds(search), let sheet = bounds(palette),
          let frame = bounds(window), sheet.maxY + 40 < frame.maxY else {
        throw ReplayFailure(description: "Could not resolve Search and the outside of its toolbar palette")
    }
    try drag(CGPoint(x: field.midX, y: field.midY), to: CGPoint(x: field.midX, y: sheet.maxY + 40))
    do {
        try choosePaletteMode("Text Only", palette: palette)
    } catch {
        try save(window, "03-mode-diagnostic")
        throw error
    }
    try finishPalette(window)
    do {
        try waitForSearch(window, visible: false)
    } catch {
        try save(window, "03-remove-diagnostic")
        throw error
    }
    print("Search removed through the AppKit palette")
    try verifyDisplayMode("Toolbar Text Only", app: target, saveTo: output.appendingPathComponent("03-customized-mode.json"))
    try save(window, "03-customized")
    try quit(app)

    let (restarted, newTarget, newWindow) = try openWorkspace(executable, fixture: fixture, settings: settings)
    defer { if restarted.isRunning { restarted.terminate() } }
    try save(newWindow, "04-restarted")
    try waitForSearch(newWindow, visible: false)
    try verifyFoldersFirst(true, app: newTarget)
    try verifyDisplayMode("Toolbar Text Only", app: newTarget, saveTo: output.appendingPathComponent("04-restarted-mode.json"))
    let resetPalette = try openPalette(newTarget, window: newWindow, name: "05-reset-palette")
    try save(newWindow, "05-reset-palette")
    guard let defaultSet = tree(resetPalette).first(where: { string($0, "AXDescription") == "default set of toolbar items" }),
          let set = bounds(defaultSet), let bar = toolbar(newWindow).flatMap(bounds) else {
        throw ReplayFailure(description: "Could not locate the native draggable default set")
    }
    try drag(CGPoint(x: set.midX, y: set.midY), to: CGPoint(x: bar.midX, y: bar.midY))
    try choosePaletteMode("Icon Only", palette: resetPalette)
    try finishPalette(newWindow)
    do {
        try waitForSearch(newWindow, visible: true)
    } catch {
        try save(newWindow, "06-reset-diagnostic")
        throw error
    }
    print("The default-set drag restored Search")
    try verifyDisplayMode("Toolbar Icons Only", app: newTarget, saveTo: output.appendingPathComponent("06-restored-mode.json"))
    try save(newWindow, "06-restored")
    try quit(restarted)

    let (final, finalTarget, finalWindow) = try openWorkspace(executable, fixture: fixture, settings: settings)
    defer { if final.isRunning { final.terminate() } }
    try waitForSearch(finalWindow, visible: true)
    try verifyDisplayMode("Toolbar Icons Only", app: finalTarget, saveTo: output.appendingPathComponent("07-reset-relaunched-mode.json"))
    try save(finalWindow, "07-reset-relaunched")
    try verifyFoldersFirst(true, app: finalTarget)
    try checkWorkspaceReset(app: finalTarget, window: finalWindow)
    try quit(final)
    try publishReport(toolbarReplayed: true)
}

func publishReport(toolbarReplayed: Bool) throws {
    let archiveUnchanged = try Data(contentsOf: fixture) == originalArchive
    try require(archiveUnchanged, "The archive changed during toolbar customization")
    let workspaceLuma = try surfaceLuma("07-reset-relaunched", x: 0.90, y: 0.42)
    let panelLuma = try surfaceLuma("08-native-settings", x: 0.90, y: 0.42)
    let sheetLuma = try surfaceLuma("09-reset-sheet", x: 0.71, y: 0.50)
    let systemWorkspace = try surfaceLuma("10-reset-restored-workspace", x: 0.90, y: 0.42)
    let systemPanel = try surfaceLuma("11-settings-after-reset", x: 0.90, y: 0.42)
    let dark = appearance == "dark"
    let aligned = (workspaceLuma < 0.5) == dark && (panelLuma < 0.5) == dark &&
        (sheetLuma < 0.5) == dark && (systemWorkspace < 0.5) == (systemPanel < 0.5)
    let report: [String: Any] = [
        "status": aligned ? "passed" : "appearance mismatch",
        "workspace_luma": workspaceLuma, "settings_luma": panelLuma, "reset_sheet_luma": sheetLuma,
        "system_workspace_luma": systemWorkspace, "system_settings_luma": systemPanel,
        "source_commit": environment["PRODUCT_SOURCE"] ?? "unknown",
        "appearance": appearance, "backing_scale": backingScale,
        "toolbar_layout_and_mode_persisted": toolbarReplayed, "toolbar_defaults_persisted": toolbarReplayed,
        "workspace_preference_persisted": toolbarReplayed, "cancel_preserved_workspace_preference": true,
        "reset_preserved_future_key_and_restored_archive_focus": true, "archive_unchanged": true,
    ]
    try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
        .write(to: output.appendingPathComponent("replay.json"))
    try require(aligned, "The native Settings panel or its Reset sheet did not follow \(appearance) appearance")
}

do {
    try run()
} catch {
    FileHandle.standardError.write(Data("Toolbar replay: \(error)\n".utf8))
    exit(1)
}
