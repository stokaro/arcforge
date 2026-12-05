import AppKit
import CoreGraphics
import Foundation

guard CommandLine.arguments.count == 2,
      let scale = Double(CommandLine.arguments[1]) else { exit(2) }
let application = NSApplication.shared
application.setActivationPolicy(.accessory)
application.finishLaunching()
let displayID = CGMainDisplayID()
let screens: [[String: Any]] = NSScreen.screens.map { screen in
    [
        "id": (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value ?? 0,
        "scale": screen.backingScaleFactor,
        "frame": NSStringFromRect(screen.frame),
    ]
}
let primary = NSScreen.screens.first
let primaryID = (primary?.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value
let valid = primaryID == displayID && primary?.backingScaleFactor == CGFloat(scale)
let report: [String: Any] = ["primary_display_id": displayID, "screens": screens, "valid": valid]
let bytes = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
FileHandle.standardOutput.write(bytes)
FileHandle.standardOutput.write(Data([10]))
exit(valid ? 0 : 1)
