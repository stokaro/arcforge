import AppKit
import ApplicationServices
import Foundation
import Vision

struct ProbeFailure: Error, CustomStringConvertible {
    let description: String
}

func capture(_ window: UInt32, to url: URL) throws {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    process.arguments = ["-x", "-o", "-l", String(window), url.path]
    try process.run()
    process.waitUntilExit()
    if process.terminationStatus != 0 {
        throw ProbeFailure(description: "Could not capture ArcForge's composed window")
    }
}

func sidebarLines(in image: URL) throws -> [String] {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.regionOfInterest = CGRect(x: 0, y: 0, width: 0.19, height: 1)
    try VNImageRequestHandler(url: image).perform([request])
    return (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }
}

let environment = ProcessInfo.processInfo.environment
guard environment["RUNNER_ENVIRONMENT"] == "github-hosted", CGPreflightScreenCaptureAccess(),
      CommandLine.arguments.count == 4 else {
    throw ProbeFailure(description: "Run on an isolated macOS display with screen recording permission")
}
let executable = URL(fileURLWithPath: CommandLine.arguments[1])
let archive = URL(fileURLWithPath: CommandLine.arguments[2])
let output = URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true)
let profile = output.appendingPathComponent("settings", isDirectory: true)
let existing = output.appendingPathComponent("Existing", isDirectory: true)
try FileManager.default.createDirectory(at: profile, withIntermediateDirectories: false)
try FileManager.default.createDirectory(at: existing, withIntermediateDirectories: false)

func location(_ name: String, _ url: URL) -> [String: Any] {
    let hex = url.path.utf8.map { String(format: "%02x", $0) }.joined()
    return ["label": name, "path": ["encoding": "unix-bytes-hex", "value": hex]]
}

let settings: [String: Any] = [
    "window": ["width": 960, "height": 680], "pane_sizes": ["favorites": 180, "inspector": 300],
    "appearance": "light", "favorites_visible": true,
    "favorite_places": [location("Atlas", output.appendingPathComponent("Missing")),
                        location("A deliberately long folder name in a narrow pane", existing)],
]
try JSONSerialization.data(withJSONObject: settings).write(to: profile.appendingPathComponent("settings.json"))
let original = try Data(contentsOf: archive)
let app = Process()
app.executableURL = executable
app.arguments = [archive.path]
app.environment = environment.merging(["ARCFORGE_PORTABLE_HOME": profile.path]) { _, proposed in proposed }
try app.run()
defer {
    if app.isRunning { app.terminate() }
    app.waitUntilExit()
}

let frame = output.appendingPathComponent("current.png")
var report: [String: Any] = ["source_commit": environment["SOURCE"] ?? "unknown",
                             "platform": ProcessInfo.processInfo.operatingSystemVersionString,
                             "checking_observed": false, "unavailable_observed": false]
let deadline = Date().addingTimeInterval(15)
while app.isRunning && Date() < deadline {
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
        as? [[String: Any]] ?? []
    if let window = windows.first(where: { $0[kCGWindowOwnerPID as String] as? Int32 == app.processIdentifier
            && $0[kCGWindowLayer as String] as? Int == 0 }),
       let id = (window[kCGWindowNumber as String] as? NSNumber)?.uint32Value {
        try capture(id, to: frame)
        let lines = try sidebarLines(in: frame)
        report["last_visible_sidebar_lines"] = lines
        let text = lines.joined(separator: " ").lowercased()
        if text.contains("atlas"), text.contains("checking"), !(report["checking_observed"] as! Bool) {
            try FileManager.default.copyItem(at: frame, to: output.appendingPathComponent("01-checking.png"))
            report["checking_observed"] = true
        }
        if text.contains("atlas"), text.contains("location is") {
            try FileManager.default.copyItem(at: frame, to: output.appendingPathComponent("02-unavailable.png"))
            report["unavailable_observed"] = true
            break
        }
    }
    Thread.sleep(forTimeInterval: 0.1)
}
report["archive_unchanged"] = try Data(contentsOf: archive) == original
try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    .write(to: output.appendingPathComponent("replay.json"))
if report["unavailable_observed"] as? Bool != true || report["archive_unchanged"] as? Bool != true {
    throw ProbeFailure(description: "The missing pinned folder status was not observed with an unchanged archive")
}
