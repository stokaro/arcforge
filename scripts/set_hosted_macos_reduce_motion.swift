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

func toggle(in root: AXUIElement) -> AXUIElement? {
    var pending = [root]
    var visited = Set<AXUIElement>()
    while let element = pending.popLast(), visited.count < 600 {
        guard visited.insert(element).inserted else { continue }
        let role = attribute(element, "AXRole") as? String
        let labels = ["AXTitle", "AXDescription", "AXHelp"].compactMap {
            attribute(element, $0) as? String
        }
        if (role == "AXCheckBox" || role == "AXSwitch" || role == "AXButton"),
           labels.contains(where: { $0.localizedCaseInsensitiveCompare("Reduce motion") == .orderedSame }) {
            return element
        }
        if let children = attribute(element, "AXChildren") as? [AXUIElement] {
            pending.append(contentsOf: children.reversed())
        }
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

let environment = ProcessInfo.processInfo.environment
guard environment["GITHUB_ACTIONS"] == "true",
      environment["RUNNER_ENVIRONMENT"] == "github-hosted",
      CommandLine.arguments.count == 2 else {
    throw MotionError(description: "Run only in an isolated GitHub-hosted desktop session.")
}
let workspace = NSWorkspace.shared
let argument = CommandLine.arguments[1]
if argument == "read" {
    print(workspace.accessibilityDisplayShouldReduceMotion)
    exit(EXIT_SUCCESS)
}
guard let requested = Bool(argument), AXIsProcessTrusted() else {
    throw MotionError(description: "Set true or false from a process with Accessibility access.")
}
if workspace.accessibilityDisplayShouldReduceMotion == requested {
    print(requested)
    exit(EXIT_SUCCESS)
}

let settingsBundle = "com.apple.systempreferences"
// Display contains this setting on older releases. Newer releases also expose
// a distinct Motion pane under Accessibility.
for anchor in ["Display", "Motion"] {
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
        let status = AXUIElementPerformAction(control, kAXPressAction as CFString)
        guard status == .success, poll(for: 10, {
            workspace.accessibilityDisplayShouldReduceMotion == requested ? true : nil
        }) != nil else {
            throw MotionError(description: "System Settings did not publish Reduce Motion=\(requested) after AXPress (\(status.rawValue)).")
        }
        settings.hide()
        print(requested)
        exit(EXIT_SUCCESS)
    }
}
throw MotionError(description: "Reduce Motion did not appear in the Accessibility Display or Motion pane.")
