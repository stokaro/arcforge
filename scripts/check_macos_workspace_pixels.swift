// Check original screen captures, independently of VoiceOver labels and the
// selected row. Compare only the synthetic fixtures in macos_workspace.py.
import Foundation
import CoreGraphics
import ImageIO

struct Sample {
    var count = 0
    var x = 0
    var y = 0

    mutating func add(_ column: Int, _ row: Int) {
        count += 1
        x += column
        y += row
    }
    var centerX: Int { x / max(count, 1) }
    var centerY: Int { y / max(count, 1) }
}

struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ message: String) { description = message }
}

let study = [
    (36, 85, 143), (55, 126, 180), (111, 179, 202),
    (44, 109, 91), (105, 154, 103), (176, 189, 125),
    (173, 92, 72), (217, 156, 83), (232, 205, 145),
]

// M14 has a single selected 20-point row between Files and the Inspector.
// The foreground stroke is one point inside both long edges. Look for
// matching strips of the selection fill on either side of each stroke.
// This also rejects an ordinary solid selection with a light row above it.
func hasFocusOutline(_ rgba: [UInt8], width: Int, height: Int) -> Bool {
    let columns = Array(stride(from: width / 4, to: width * 3 / 5, by: 4))
    for scale in [1, 2] where height >= 20 * scale {
        let line = width * 4 * scale
        for top in 0...(height - 20 * scale) {
            var matches = 0
            for x in columns {
                let edge = (top * width + x) * 4
                // Use the strongest channel, including with a graphite accent.
                for channel in 0..<3 {
                    let start = edge + channel
                    let fill = Int(rgba[start])
                    let ink = Int(rgba[start + line])
                    guard abs(fill - ink) >= 100,
                          abs(Int(rgba[start + 2 * line]) - fill) < 24,
                          abs(Int(rgba[start + 17 * line]) - fill) < 24,
                          abs(Int(rgba[start + 18 * line]) - ink) < 24,
                          abs(Int(rgba[start + 19 * line]) - fill) < 24 else { continue }
                    matches += 1
                    break
                }
            }
            if matches > 30 && matches * 4 >= columns.count * 3 { return true }
        }
    }
    return false
}

func check(_ url: URL, inspector: Bool, blue: Bool, folder: Bool = false) throws -> [Int] {
    guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
          let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
          image.width > 0, image.height > 0, image.width <= 8192, image.height <= 8192,
          let space = CGColorSpace(name: CGColorSpace.sRGB) else {
        throw Failure("Could not read \(url.lastPathComponent)")
    }
    let width = image.width, height = image.height
    let passes = url.lastPathComponent == "C06.png"
    let member = url.lastPathComponent.hasPrefix("G19")
    // The sample PDF has a blue strip on the outbound ticket and
    // an orange one on the return ticket, separated by a missing page.
    let colors: [(Int, Int, Int)]
    if member { colors = [(30, 50, 201), (237, 167, 63)] }
    else if passes { colors = [(38, 115, 191), (204, 89, 51)] }
    else if folder { colors = study + [(30, 50, 201), (237, 167, 63)] }
    else if blue { colors = [(30, 50, 201)] }
    else { colors = study }
    var samples = [Sample](repeating: Sample(), count: colors.count)
    var rgba = [UInt8](repeating: 0, count: width * height * 4)
    try rgba.withUnsafeMutableBytes { raw in
        guard let context = CGContext(data: raw.baseAddress, width: width, height: height,
                                      bitsPerComponent: 8, bytesPerRow: width * 4, space: space,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { throw Failure("Could not read the capture colors") }
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
    }
    // A thumbnail in Icons belongs to the archive list. Only a picture in
    // the Inspector can satisfy the right-side check in the document views.
    if url.lastPathComponent == "M14.png", !hasFocusOutline(rgba, width: width, height: height) {
        throw Failure("M14.png lacks the inset keyboard outline across the selected row")
    }
    let start = inspector ? width * 2 / 3 : 0
    for y in stride(from: 0, to: height, by: 2) {
        for x in stride(from: start, to: width, by: 2) {
            let at = (y * width + x) * 4
            let red = Int(rgba[at]), green = Int(rgba[at + 1]), blue = Int(rgba[at + 2])
            for (index, color) in colors.enumerated() {
                if abs(red - color.0) <= 12 && abs(green - color.1) <= 12 && abs(blue - color.2) <= 12 {
                    samples[index].add(x, y)
                    break
                }
            }
        }
    }
    let counts = samples.map(\.count)
    if member {
        // Blue hour, First light after Delete, then Blue hour again.
        // Exclude the other picture as well as requiring a full preview.
        let expected = url.lastPathComponent == "G19.png" ? 1 : 0
        guard counts[expected] >= 1000, counts[1 - expected] < 12 else {
            throw Failure("\(url.lastPathComponent) has the wrong Inspector picture, samples \(counts)")
        }
        return counts
    }
    if url.lastPathComponent == "C15.png" {
        // The truncated PNG keeps the top row and part of the second.
        // Neither the complete study nor an empty frame should pass.
        guard counts.prefix(6).allSatisfy({ $0 >= 50 }),
              counts.suffix(3).allSatisfy({ $0 < 12 }),
              (0..<3).allSatisfy({ samples[$0].centerY < samples[$0 + 3].centerY }),
              samples[2].centerX - samples[0].centerX >= 65 else {
            throw Failure("Expected two surviving rows of the partial picture, samples \(counts)")
        }
        return counts
    }
    guard samples.allSatisfy({ $0.count >= (folder ? 12 : (blue ? 1000 : 50)) }) else {
        throw Failure("\(url.lastPathComponent) lacks the expected colors, samples \(counts)")
    }
    if passes {
        guard abs(samples[0].centerX - samples[1].centerX) <= width / 40,
              samples[1].centerY - samples[0].centerY >= height / 10 else {
            throw Failure("The two tickets must appear in page order with room for page two")
        }
    } else if !blue {
        // The nine tiles must be arranged in the original three by three
        // grid, independent of how much margin the viewer leaves.
        for i in 0..<3 {
            let row = i * 3
            guard samples[row].centerX < samples[row + 1].centerX,
                  samples[row + 1].centerX < samples[row + 2].centerX,
                  samples[i].centerY < samples[i + 3].centerY,
                  samples[i + 3].centerY < samples[i + 6].centerY,
                  samples[row + 2].centerX - samples[row].centerX >= (folder ? 28 : 65)
            else { throw Failure("\(url.lastPathComponent) has no full-size color study grid") }
        }
    }
    if folder {
        guard samples[9].count >= 300, samples[10].count >= 300,
              samples[9].centerX > samples[4].centerX + 40,
              samples[10].centerY > samples[4].centerY + 40 else {
            throw Failure("The folder must show Blue hour beside Alpine lake and First light below it")
        }
    }
    return counts
}

do {
    let args = CommandLine.arguments
    guard args.count == 2 || (args.count == 3 && ["--reading", "--checksum", "--members"].contains(args[2])) else {
        throw Failure("Pass a workspace replay directory and optionally --reading, --checksum or --members")
    }
    let root = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
    var results = [String: [Int]]()
    if args.count == 3 && args[2] == "--members" {
        for scene in ["G19-before", "G19", "G19-restored"] {
            results[scene] = try check(root.appendingPathComponent(scene + ".png"), inspector: true, blue: false)
        }
    } else if args.count == 3 && args[2] == "--reading" {
        results["C06"] = try check(root.appendingPathComponent("C06.png"), inspector: true, blue: false)
        results["C15"] = try check(root.appendingPathComponent("C15.png"), inspector: true, blue: false)
    } else if args.count == 3 && args[2] == "--checksum" {
        results["C29"] = try check(root.appendingPathComponent("C29-preview.png"), inspector: false, blue: false)
    } else {
        results["C20"] = try check(root.appendingPathComponent("C20.png"), inspector: true, blue: false, folder: true)
        for scene in ["B02", "B04", "B05", "B06", "B07", "B02-return", "B12", "B26", "C10", "C11", "M14"] {
            results[scene] = try check(root.appendingPathComponent(scene + ".png"),
                                       inspector: scene.hasPrefix("B") || scene == "M14", blue: scene == "C11")
        }
    }
    let report = try JSONSerialization.data(withJSONObject: results, options: [.prettyPrinted, .sortedKeys])
    try report.write(to: root.appendingPathComponent("preview-pixels.json"))
} catch {
    fputs("\(error)\n", stderr)
    exit(1)
}
