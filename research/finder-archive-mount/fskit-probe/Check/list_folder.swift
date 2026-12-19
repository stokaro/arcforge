import Foundation
// Lists a folder with five resource keys, which FileManager reads with
// getattrlistbulk, three times, and prints the count and the time.
//
//   swiftc -O -target arm64-apple-macos26.0 list_folder.swift -o list-folder
//   ./list-folder MOUNTPOINT/many
let url = URL(fileURLWithPath: CommandLine.arguments[1])
let keys: [URLResourceKey] = [.nameKey, .fileSizeKey, .contentModificationDateKey, .isDirectoryKey, .localizedTypeDescriptionKey]
for round in 1...3 {
    let start = Date()
    let items = try FileManager.default.contentsOfDirectory(at: url, includingPropertiesForKeys: keys)
    var bytes = 0
    for item in items { bytes += (try? item.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0 }
    print("round \(round): \(items.count) items, \(bytes) bytes, \(String(format: "%.3f", Date().timeIntervalSince(start))) s")
}
