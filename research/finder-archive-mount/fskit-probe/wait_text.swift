// Waits until the screen shows text that matches a pattern, and prints the
// seconds. Exit status 1 after the time limit.
//
//   swiftc -O -target arm64-apple-macos26.0 wait_text.swift -o wait-text
//   ./wait-text 'file-0000' 300 [X,Y,W,H]
import AppKit
import Vision

let pattern = try NSRegularExpression(pattern: CommandLine.arguments[1])
let limit = Double(CommandLine.arguments[2])!
let area = CommandLine.arguments.count > 3 ? CommandLine.arguments[3] : nil
let path = NSTemporaryDirectory() + "wait-text-\(getpid()).png"
let start = Date()

func seen() throws -> Bool {
    let capture = Process()
    capture.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    capture.arguments = ["-x"] + (area.map { ["-R", $0] } ?? []) + [path]
    try capture.run()
    capture.waitUntilExit()
    guard let image = NSImage(contentsOfFile: path)?.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
        return false
    }
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.usesLanguageCorrection = false
    try VNImageRequestHandler(cgImage: image).perform([request])
    return (request.results ?? []).contains { found in
        guard let text = found.topCandidates(1).first?.string else { return false }
        return pattern.firstMatch(in: text, range: NSRange(text.startIndex..., in: text)) != nil
    }
}

while Date().timeIntervalSince(start) < limit {
    let taken = Date()
    if try seen() {
        // The text was there when the capture began.
        print(String(format: "%.1f", taken.timeIntervalSince(start)))
        exit(0)
    }
    usleep(200_000)
}
print("not seen in \(Int(limit)) s")
exit(1)
