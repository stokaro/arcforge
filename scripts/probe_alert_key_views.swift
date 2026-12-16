import AppKit

guard ProcessInfo.processInfo.environment["RUNNER_ENVIRONMENT"] == "github-hosted" else { exit(2) }
let app = NSApplication.shared
app.setActivationPolicy(.regular)
let w = NSWindow(contentRect: NSRect(x: 100,y: 130,width: 700,height: 470),styleMask: [.titled,.resizable],backing:.buffered,defer:false)
w.title = "Keyboard probe"
w.makeKeyAndOrderFront(nil)
app.activate(ignoringOtherApps:true)
func describe(_ obj:NSResponder?) -> String {
    guard let obj else { return "nil" }
    return String(describing:type(of:obj)) + ((obj as? NSButton).map { "[\($0.title)]" } ?? "")
}
func step(_ t: Double=0.25) { RunLoop.main.run(until: Date().addingTimeInterval(t)) }
final class Review: NSTextView {
    override func keyDown(with event:NSEvent) {
        print("review received", event.keyCode, event.modifierFlags.rawValue)
        if event.keyCode == 48, let win = window {
            if event.modifierFlags.contains(.shift) {
                win.selectKeyView(preceding:self)
            } else {
                win.selectKeyView(following:self)
            }
            print("responder just after Tab", describe(win.firstResponder))
        } else { super.keyDown(with:event) }
    }
}
step()
for lines in [3,65] {
    let a=NSAlert()
    a.messageText="Check list"
    for title in ["Choose Destination…","Options…","Cancel"] { a.addButton(withTitle:title) }
    let frame=NSRect(x:0,y:0,width:460,height:132)
    let scroll=NSScrollView(frame:frame)
    scroll.hasVerticalScroller=true
    scroll.autohidesScrollers=true
    let txt=Review(frame:frame)
    txt.isEditable=false
    txt.isSelectable=true
    txt.isVerticallyResizable=true
    txt.isHorizontallyResizable=false
    txt.maxSize=NSSize(width:460,height:1000000)
    txt.string=(1...lines).map{"File \($0)"}.joined(separator:"\n")
    scroll.documentView=txt
    a.accessoryView=scroll
    a.beginSheetModal(for:w){ _ in }
    step(0.7)
    let sheet=a.window
    let def=sheet.defaultButtonCell?.controlView
    print("full nav",app.isFullKeyboardAccessEnabled,"contents",lines,"initial",describe(sheet.firstResponder),"default",describe(def),def?.canBecomeKeyView ?? false)
    var next: NSView?=txt
    for _ in 0..<7 {
        print("view",describe(next),"prev valid",describe(next?.previousValidKeyView),"next valid",describe(next?.nextValidKeyView),"next",describe(next?.nextKeyView))
        next=next?.nextValidKeyView
        if next === txt || next == nil { break }
    }
    for method in ["keyboard","next","after-scroll","default"] {
        _=sheet.makeFirstResponder(txt)
        step()
        print("before",method,describe(sheet.firstResponder))
        if method=="keyboard" {
            for down in [true,false] { CGEvent(keyboardEventSource:nil,virtualKey:48,keyDown:down)?.post(tap:.cghidEventTap); step(0.05) }
        } else if method=="next" { sheet.selectKeyView(following:txt) }
        else if method=="after-scroll" {sheet.selectKeyView(following:scroll)}
        else if let def,def.canBecomeKeyView { print("default assigned",sheet.makeFirstResponder(def)) }
        step()
        print("after",method,describe(sheet.firstResponder))
    }
    w.endSheet(sheet)
    step()
}

