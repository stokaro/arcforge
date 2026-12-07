import ApplicationServices
import Foundation

let voiceOver = "/System/Library/CoreServices/VoiceOver.app"
let status: [String: Any] = [
    "os": ProcessInfo.processInfo.operatingSystemVersionString,
    "voiceover_installed": FileManager.default.fileExists(atPath: voiceOver),
    "can_observe_window_pixels": CGPreflightScreenCaptureAccess(),
    "can_post_keyboard_input": CGPreflightPostEventAccess(),
    "can_read_accessibility_tree": AXIsProcessTrusted(),
]
let data = try JSONSerialization.data(withJSONObject: status, options: [.prettyPrinted, .sortedKeys])
FileHandle.standardOutput.write(data)
FileHandle.standardOutput.write(Data("\n".utf8))
