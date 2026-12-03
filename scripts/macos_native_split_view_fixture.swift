import AppKit

@main
struct NativeSplitViewFixture {
    @MainActor static func main() {
        let app = NSApplication.shared
        app.setActivationPolicy(.regular)
        let rect = NSRect(x: 0, y: 0, width: 944, height: 600)
        let window = NSWindow(contentRect: rect,
                              styleMask: [.titled, .closable, .miniaturizable, .resizable],
                              backing: .buffered, defer: false)
        window.title = "Native split-view fixture"
        window.appearance = NSAppearance(named: .aqua)
        let split = NSSplitView(frame: rect)
        split.isVertical = true
        split.dividerStyle = .thin

        func pane(_ color: NSColor) -> NSView {
            let view = NSView()
            view.wantsLayer = true
            view.layer?.backgroundColor = color.cgColor
            return view
        }
        let files = pane(NSColor(white: 0.94, alpha: 1))
        let archive = pane(.white)
        let inspector = pane(NSColor(white: 0.96, alpha: 1))
        for (index, view) in [files, archive, inspector].enumerated() {
            split.addArrangedSubview(view)
            split.setHoldingPriority(index == 1 ? .defaultLow : .defaultHigh, forSubviewAt: index)
        }
        window.contentView = split
        window.center()
        window.makeKeyAndOrderFront(nil)
        split.layoutSubtreeIfNeeded()
        split.setPosition(230, ofDividerAt: 0)
        split.setPosition(644, ofDividerAt: 1)
        app.activate()
        app.run()
    }
}
