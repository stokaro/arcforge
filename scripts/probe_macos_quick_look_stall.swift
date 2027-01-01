// Find out whether a bare QLPreviewView stalls on this macOS. No ArcForge code
// runs here. Each round closes a view and attaches another one to the same
// document at once. When the page does not appear, compare a refresh of that
// view with a new view after a pause.
//
//     probe Pages.pdf OUTPUT-FOLDER 350
//
// Use the large Pages.pdf of `macos_workspace.py documents` and a disposable
// Mac with a grant for screen capture. The first page has to be red.
import AppKit
import Quartz

final class Item: NSObject, QLPreviewItem {
    let previewItemURL: URL?
    init(_ url: URL) { previewItemURL = url }
}

setvbuf(stdout, nil, _IOLBF, 0)
let arguments = CommandLine.arguments
guard arguments.count == 4, let rounds = Int(arguments[3]), rounds > 0 else {
    print("usage: probe FILE OUTPUT ROUNDS")
    exit(2)
}
let file = URL(fileURLWithPath: arguments[1])
let frame = URL(fileURLWithPath: arguments[2]).appendingPathComponent("last.png")
let app = NSApplication.shared
app.setActivationPolicy(.regular)
let window = NSWindow(contentRect: NSRect(x: 120, y: 120, width: 780, height: 540),
                      styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
window.title = "Quick Look probe"
let content = window.contentView!
content.wantsLayer = true
window.makeKeyAndOrderFront(nil)
app.activate(ignoringOtherApps: true)

func spin(_ seconds: TimeInterval) {
    let end = Date().addingTimeInterval(seconds)
    while Date() < end {
        while let event = app.nextEvent(matching: .any, until: Date().addingTimeInterval(0.02),
                                        inMode: .default, dequeue: true) {
            app.sendEvent(event)
        }
    }
}

func showsRedPage() -> Bool {
    let command = Process()
    command.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    command.arguments = ["-x", "-o", "-l", String(window.windowNumber), frame.path]
    guard (try? command.run()) != nil else { return false }
    command.waitUntilExit()
    guard let data = try? Data(contentsOf: frame), let image = NSBitmapImageRep(data: data) else { return false }
    var red = 0
    var samples = 0
    for y in stride(from: image.pixelsHigh / 4, to: image.pixelsHigh * 3 / 4, by: 16) {
        for x in stride(from: image.pixelsWide / 4, to: image.pixelsWide * 3 / 4, by: 16) {
            samples += 1
            guard let color = image.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB) else { continue }
            if color.redComponent > 0.70 && color.greenComponent < 0.25 && color.blueComponent < 0.25 { red += 1 }
        }
    }
    return samples > 0 && red * 3 > samples
}

func painted(within limit: TimeInterval) -> Bool {
    let end = Date().addingTimeInterval(limit)
    repeat {
        if showsRedPage() { return true }
        spin(0.15)
    } while Date() < end
    return false
}

func spinning(_ view: NSView) -> Bool {
    !view.isHidden && (view is NSProgressIndicator || view.subviews.contains(where: spinning))
}

func attach() -> QLPreviewView {
    let view = QLPreviewView(frame: content.bounds, style: .normal)!
    view.shouldCloseWithWindow = false
    content.addSubview(view)
    view.previewItem = Item(file)
    return view
}

spin(0.5)
var view = attach()
var stalls = 0, withSpinner = 0, refreshes = 0, refreshed = 0, reopened = 0
if !painted(within: 20) { print("the first view of this process stalled") }
for round in 1...rounds {
    view.close()
    view.removeFromSuperview()
    view = attach()
    if painted(within: 8) { continue }
    stalls += 1
    if spinning(view) { withSpinner += 1 }
    if round % 2 == 0 {
        refreshes += 1
        view.refreshPreviewItem()
        spin(0.7)
        if painted(within: 8) && !spinning(view) {
            refreshed += 1
            continue
        }
    }
    view.close()
    view.removeFromSuperview()
    spin(0.3)
    view = attach()
    if painted(within: 8) { reopened += 1 }
    print("round \(round) stalled")
}
view.close()
print("\(rounds) rounds, \(stalls) stalls, \(withSpinner) with a spinner, "
    + "\(refreshed) of \(refreshes) refreshes and \(reopened) of \(stalls - refreshed) new views recovered")
