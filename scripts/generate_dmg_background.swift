// Draw the background of the macOS disk image window: an arrow from
// ArcForge to the Applications folder and a caption, on a transparent
// canvas. Finder fills the window with the white the .DS_Store names under
// the picture, in light and in dark appearance (macOS 15 and 26), so the
// colors are chosen for white. Writes the 1x and 2x PNGs and the
// two-resolution TIFF Finder reads (tiffutil -cathidpicheck).
//
// Usage: xcrun swift scripts/generate_dmg_background.swift OUTPUT_DIR
//
// The geometry must match the layout in xtask/src/package/dmg.rs: a
// 640 x 400 point window, 128-point icons centered at (170, 185) and
// (470, 185) from the top left.

import AppKit
import Foundation

let width = 640.0
let height = 400.0
let iconY = 185.0
let arrowStart = 262.0
let arrowEnd = 378.0
let captionY = 318.0
let caption = "Drag ArcForge to the Applications folder."
let status = "Unsigned development build · not notarized by Apple"

// The arrow in the system's gray (3.3:1 on white, enough for a graphic);
// the text darker, 5.1:1 on white, so the small caption stays readable.
let ink = NSColor(srgbRed: 0x8e / 255.0, green: 0x8e / 255.0, blue: 0x93 / 255.0, alpha: 1)
let textInk = NSColor(srgbRed: 0x6e / 255.0, green: 0x6e / 255.0, blue: 0x73 / 255.0, alpha: 1)

func render(scale: Int) -> NSBitmapImageRep {
    let pixelsWide = Int(width) * scale
    let pixelsHigh = Int(height) * scale
    guard let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: pixelsWide, pixelsHigh: pixelsHigh,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
    else { fatalError("cannot allocate the bitmap") }
    bitmap.size = NSSize(width: width, height: height)
    let context = NSGraphicsContext(bitmapImageRep: bitmap)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = context
    // Top-left origin, as Finder positions icons.
    let flip = NSAffineTransform()
    flip.translateX(by: 0, yBy: height)
    flip.scaleX(by: 1, yBy: -1)
    flip.concat()

    NSColor.clear.setFill()
    NSRect(x: 0, y: 0, width: width, height: height).fill()

    ink.withAlphaComponent(0.85).setStroke()
    let shaft = NSBezierPath()
    shaft.lineWidth = 3
    shaft.lineCapStyle = .round
    shaft.lineJoinStyle = .round
    shaft.move(to: NSPoint(x: arrowStart, y: iconY))
    shaft.line(to: NSPoint(x: arrowEnd, y: iconY))
    shaft.move(to: NSPoint(x: arrowEnd - 14, y: iconY - 14))
    shaft.line(to: NSPoint(x: arrowEnd, y: iconY))
    shaft.line(to: NSPoint(x: arrowEnd - 14, y: iconY + 14))
    shaft.stroke()

    func centered(_ text: String, size: CGFloat, weight: NSFont.Weight, y: CGFloat) {
        let paragraph = NSMutableParagraphStyle()
        paragraph.alignment = .center
        let attributes: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: size, weight: weight),
            .foregroundColor: textInk,
            .paragraphStyle: paragraph,
        ]
        let string = NSAttributedString(string: text, attributes: attributes)
        let bounds = string.boundingRect(
            with: NSSize(width: width - 80, height: 100), options: [.usesLineFragmentOrigin])
        // Text draws upright in the flipped context.
        NSGraphicsContext.saveGraphicsState()
        let upright = NSAffineTransform()
        upright.translateX(by: 0, yBy: y + bounds.height)
        upright.scaleX(by: 1, yBy: -1)
        upright.concat()
        string.draw(
            with: NSRect(x: 40, y: 0, width: width - 80, height: bounds.height),
            options: [.usesLineFragmentOrigin])
        NSGraphicsContext.restoreGraphicsState()
    }
    centered(caption, size: 13, weight: .regular, y: captionY)
    centered(status, size: 11, weight: .regular, y: captionY + 24)

    NSGraphicsContext.restoreGraphicsState()
    return bitmap
}

let arguments = CommandLine.arguments
guard arguments.count == 2 else {
    FileHandle.standardError.write("usage: generate_dmg_background.swift OUTPUT_DIR\n".data(using: .utf8)!)
    exit(2)
}
let output = URL(fileURLWithPath: arguments[1], isDirectory: true)
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
var images: [String] = []
for (scale, name) in [(1, "background-unsigned.png"), (2, "background-unsigned@2x.png")] {
    let url = output.appendingPathComponent(name)
    guard let png = render(scale: scale).representation(using: .png, properties: [:]) else {
        fatalError("cannot encode \(name)")
    }
    try png.write(to: url)
    images.append(url.path)
}
let tiff = output.appendingPathComponent("background-unsigned.tiff").path
let process = Process()
process.executableURL = URL(fileURLWithPath: "/usr/bin/tiffutil")
process.arguments = ["-cathidpicheck"] + images + ["-out", tiff]
try process.run()
process.waitUntilExit()
guard process.terminationStatus == 0 else { fatalError("tiffutil failed") }
print("Wrote \(images.joined(separator: ", ")) and \(tiff)")
