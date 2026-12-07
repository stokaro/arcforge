import AppKit
import ApplicationServices
import Carbon
import Foundation

func sourceID(_ source: TISInputSource) -> String? {
    guard let value = TISGetInputSourceProperty(source, kTISPropertyInputSourceID) else {
        return nil
    }
    return Unmanaged<CFString>.fromOpaque(value).takeUnretainedValue() as String
}

func romajiInputSources(includeDisabled: Bool) -> [TISInputSource]? {
    let properties = [kTISPropertyInputSourceCategory as String: kTISCategoryKeyboardInputSource]
    guard let list = TISCreateInputSourceList(properties as CFDictionary, includeDisabled) else {
        return nil
    }
    let sources = list.takeRetainedValue() as NSArray
    return (sources as? [TISInputSource] ?? []).filter {
        guard let id = sourceID($0) else { return false }
        return id == "com.apple.inputmethod.Kotoeri.Japanese" || id.hasSuffix(".RomajiTyping.Japanese")
    }
}

func preflight() throws {
    let installed = romajiInputSources(includeDisabled: true)
    let enabled = romajiInputSources(includeDisabled: false)
    let report: [String: Any] = [
        "can_post_keyboard_input": CGPreflightPostEventAccess(),
        "can_read_accessibility": AXIsProcessTrusted(),
        "can_record_test_window": CGPreflightScreenCaptureAccess(),
        "can_read_input_sources": installed != nil && enabled != nil,
        "installed_romaji_sources": installed?.compactMap(sourceID) ?? [],
        "enabled_romaji_sources": enabled?.compactMap(sourceID) ?? [],
    ]
    let data = try JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
    FileHandle.standardOutput.write(data)
    print("")
}

try preflight()
