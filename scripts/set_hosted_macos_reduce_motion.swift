import AppKit
import ApplicationServices
import Foundation

struct MotionError: Error, CustomStringConvertible {
    let description: String
}

func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success else {
        return nil
    }
    return value
}

func descendants(in root: AXUIElement) -> [AXUIElement] {
    // Visit the windows before the application's menus consume the search budget.
    var pending = [root]
    pending.append(contentsOf: (attribute(root, "AXWindows") as? [AXUIElement] ?? []).reversed())
    var visited = Set<AXUIElement>()
    var result: [AXUIElement] = []
    while let element = pending.popLast(), visited.count < 600 {
        guard visited.insert(element).inserted else { continue }
        result.append(element)
        if let children = attribute(element, "AXChildren") as? [AXUIElement] {
            pending.append(contentsOf: children.reversed())
        }
    }
    return result
}

func isToggle(_ element: AXUIElement) -> Bool {
    let role = attribute(element, "AXRole") as? String
    return role == "AXCheckBox" || role == "AXSwitch" ||
        (role == "AXButton" && attribute(element, "AXValue") is NSNumber)
}

func labels(_ element: AXUIElement) -> [String] {
    ["AXTitle", "AXDescription", "AXHelp", "AXIdentifier"].compactMap {
        attribute(element, $0) as? String
    } + (attribute(element, "AXUserInputLabels") as? [String] ?? [])
}

func toggle(in root: AXUIElement) -> AXUIElement? {
    let nodes = descendants(in: root)
    let describesToggle: (AXUIElement) -> Bool = { element in
        let names = labels(element) + [attribute(element, "AXValue") as? String ?? ""]
        return names.contains { value in
            let normalized = value.lowercased().filter(\.isLetter)
            return normalized.hasSuffix(setting.lowercased().filter(\.isLetter))
        }
    }
    if let named = nodes.first(where: { isToggle($0) && describesToggle($0) }) {
        return named
    }
    for label in nodes where describesToggle(label) {
        guard let parent = attribute(label, "AXParent"), CFGetTypeID(parent) == AXUIElementGetTypeID() else {
            continue
        }
        let nearby = descendants(in: parent as! AXUIElement).filter(isToggle)
        if nearby.count == 1 { return nearby[0] }
    }
    return nil
}

func poll<T>(for seconds: TimeInterval, _ body: () -> T?) -> T? {
    let deadline = ProcessInfo.processInfo.systemUptime + seconds
    repeat {
        if let result = body() { return result }
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.1))
    } while ProcessInfo.processInfo.systemUptime < deadline
    return nil
}

func click(_ control: AXUIElement, in application: NSRunningApplication) -> Bool {
    guard CGPreflightPostEventAccess(),
          let position = attribute(control, "AXPosition"), CFGetTypeID(position) == AXValueGetTypeID(),
          let size = attribute(control, "AXSize"), CFGetTypeID(size) == AXValueGetTypeID()
    else { return false }
    var origin = CGPoint.zero
    var dimensions = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &origin),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions),
          dimensions.width > 0, dimensions.height > 0
    else { return false }
    _ = application.activate()
    guard poll(for: 3, {
        NSWorkspace.shared.frontmostApplication?.processIdentifier == application.processIdentifier ? true : nil
    }) == true else { return false }
    let center = CGPoint(x: origin.x + dimensions.width / 2, y: origin.y + dimensions.height / 2)
    for type in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: center, mouseButton: .left)?.post(tap: .cghidEventTap)
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.10))
    }
    return true
}

let environment = ProcessInfo.processInfo.environment
// The display-move replay runs inside a fresh Tart clone. Require both
// the explicit opt-in and the same hardware checks as the display probe.
func disposableDisplayGuest() -> Bool {
    guard environment["ARCFORGE_DISPOSABLE_MAC"] == "1" else { return false }
    var virtual: Int32 = 0
    var size = MemoryLayout<Int32>.size
    guard sysctlbyname("kern.hv_vmm_present", &virtual, &size, nil, 0) == 0, virtual == 1 else { return false }
    var model = [CChar](repeating: 0, count: 128)
    size = model.count
    return sysctlbyname("hw.model", &model, &size, nil, 0) == 0 && model.starts(with: "VirtualMac".utf8CString.dropLast())
}
let hosted = environment["GITHUB_ACTIONS"] == "true" && environment["RUNNER_ENVIRONMENT"] == "github-hosted"
guard hosted || disposableDisplayGuest(),
      CommandLine.arguments.count == 2 || (CommandLine.arguments.count == 3
          && ["--contrast", "--transparency"].contains(CommandLine.arguments[2])) else {
    throw MotionError(description: "Run only in an isolated GitHub-hosted session or disposable Mac test VM.")
}
let workspace = NSWorkspace.shared
// Keep the original one-argument form for the Reduce Motion replay.
let contrast = CommandLine.arguments.last == "--contrast"
let transparency = CommandLine.arguments.last == "--transparency"
let setting = contrast ? "Increase Contrast" : (transparency ? "Reduce Transparency" : "Reduce Motion")
func currentValue() -> Bool {
    if contrast { return workspace.accessibilityDisplayShouldIncreaseContrast }
    if transparency { return workspace.accessibilityDisplayShouldReduceTransparency }
    return workspace.accessibilityDisplayShouldReduceMotion
}
let argument = CommandLine.arguments[1]
if argument == "read" {
    print(currentValue())
    exit(EXIT_SUCCESS)
}
guard let requested = Bool(argument), AXIsProcessTrusted() else {
    throw MotionError(description: "Set true or false from a process with Accessibility access.")
}
if currentValue() == requested {
    print(requested)
    exit(EXIT_SUCCESS)
}

let settingsBundle = "com.apple.systempreferences"
// Display contains this setting on older releases. Newer releases also expose
// a distinct Motion pane under Accessibility.
let anchors = contrast || transparency ? ["Display"] : ["Display", "Motion"]
// A cold System Settings launch can show its home screen before the
// requested pane loads. Reopen the original pane once after launch.
for anchor in anchors + ["Display"] {
    let url = URL(string: "x-apple.systempreferences:com.apple.Accessibility-Settings.extension?\(anchor)")!
    guard workspace.open(url) else { continue }
    let result: (AXUIElement, NSRunningApplication)? = poll(for: 9) {
        guard let app = NSRunningApplication.runningApplications(withBundleIdentifier: settingsBundle).first else {
            return nil
        }
        let target = AXUIElementCreateApplication(app.processIdentifier)
        AXUIElementSetMessagingTimeout(target, 0.5)
        return toggle(in: target).map { ($0, app) }
    }
    if let (control, settings) = result {
        let matches: () -> Bool = {
            currentValue() == requested
                || (attribute(control, "AXValue") as? NSNumber)?.boolValue == requested
        }
        let status = AXUIElementPerformAction(control, kAXPressAction as CFString)
        var observed = poll(for: 3, { matches() ? true : nil }) == true
        if !observed && click(control, in: settings) {
            observed = poll(for: 8, { matches() ? true : nil }) == true
        }
        guard observed else {
            throw MotionError(description: "The \(setting) switch did not change to \(requested) after AXPress (\(status.rawValue)) and pointer input.")
        }
        // The workflow checks the effective value from a fresh process.
        settings.hide()
        print(requested)
        exit(EXIT_SUCCESS)
    }
    if let app = NSRunningApplication.runningApplications(withBundleIdentifier: settingsBundle).first {
        let target = AXUIElementCreateApplication(app.processIdentifier)
        let nodes = descendants(in: target)
        let switches = nodes.filter(isToggle).count
        let summary = "Settings after \(anchor) request: \(nodes.count) elements, \(switches) toggles, active=\(app.isActive)\n"
        FileHandle.standardError.write(Data(summary.utf8))
    }
}
FileHandle.standardError.write(Data("\(setting) did not appear in the requested Accessibility panes.\n".utf8))
exit(EXIT_FAILURE)
