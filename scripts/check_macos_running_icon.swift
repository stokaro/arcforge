import AppKit
import ApplicationServices
import CoreGraphics

struct ProbeError: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

let environment = ProcessInfo.processInfo.environment
guard environment["GITHUB_ACTIONS"] == "true", environment["RUNNER_ENVIRONMENT"] == "github-hosted",
      AXIsProcessTrusted(), CGPreflightScreenCaptureAccess(), CGPreflightPostEventAccess()
else { throw ProbeError("An isolated hosted macOS desktop with capture and input access is required.") }

let bundle = URL(fileURLWithPath: CommandLine.arguments[1]).standardizedFileURL
let output = URL(fileURLWithPath: CommandLine.arguments[2], isDirectory: true)
let workspace = NSWorkspace.shared
func awaitState<T>(_ description: String, _ query: () -> T?) throws -> T {
    let deadline = Date().addingTimeInterval(10)
    while Date() < deadline {
        if let result = query() { return result }
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
    }
    throw ProbeError(description)
}
func capture(_ name: String, _ frame: CGRect) throws {
    let task = Process()
    task.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    task.arguments = [
        "-x", "-t", "png", "-R\(Int(frame.minX)),\(Int(frame.minY)),\(Int(frame.width)),\(Int(frame.height))",
        output.appendingPathComponent(name).path,
    ]
    try task.run()
    task.waitUntilExit()
    guard task.terminationStatus == 0 else { throw ProbeError("Failed to capture \(name)") }
}
func event(_ code: CGKeyCode, down: Bool, command: Bool) throws {
    guard let input = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
    else { throw ProbeError("Could not construct a Quartz event.") }
    input.flags = command ? .maskCommand : []
    input.post(tap: .cghidEventTap)
    Thread.sleep(forTimeInterval: 0.09)
}

let finder = workspace.icon(forFile: bundle.path)
var bounds = CGRect(x: 0, y: 0, width: 512, height: 512)
guard let image = finder.cgImage(forProposedRect: &bounds, context: nil, hints: nil),
      let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
else { throw ProbeError("Finder bundle icon could not be rendered.") }
try png.write(to: output.appendingPathComponent("01-finder-bundle-icon.png"))
let config = NSWorkspace.OpenConfiguration()
config.activates = true
config.createsNewApplicationInstance = true
config.environment["ARCFORGE_PORTABLE_HOME"] = output.appendingPathComponent("settings").path
var running: NSRunningApplication?
var launchError: Error?
workspace.openApplication(at: bundle, configuration: config) { app, error in
    running = app
    launchError = error
}
let app = try awaitState("Could not launch the packaged app.") {
    running?.isFinishedLaunching == true ? running : nil
}
defer { _ = app.terminate() }
guard app.bundleURL?.standardizedFileURL == bundle, launchError == nil else {
    throw ProbeError("The launch result did not match the packaged application.")
}
_ = try awaitState("ArcForge never became the active regular application.") {
    workspace.frontmostApplication?.processIdentifier == app.processIdentifier && app.activationPolicy == .regular
        ? true : nil
}
let display = CGDisplayBounds(CGMainDisplayID())
let dockPoint = CGPoint(x: display.midX, y: display.maxY - 1)
if let move = CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: dockPoint, mouseButton: .left) {
    move.post(tap: .cghidEventTap)
}
Thread.sleep(forTimeInterval: 1.0)
try capture("02-running-dock.png", CGRect(x: display.minX, y: display.maxY - 112, width: display.width, height: 112))
try event(55, down: true, command: true)
defer { try? event(55, down: false, command: false) }
try event(48, down: true, command: true)
try event(48, down: false, command: true)
Thread.sleep(forTimeInterval: 0.6)
try capture("03-app-switcher.png", CGRect(x: display.minX, y: display.midY - 150, width: display.width, height: 300))
