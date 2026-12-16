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
func step(_ t: Double = 0.12) {
    let end = Date().addingTimeInterval(t)
    while Date() < end {
        if let event = app.nextEvent(matching: .any, until: end, inMode: .default, dequeue: true) {
            app.sendEvent(event)
        }
    }
}
func tab(_ shift:Bool) {
    for down in [true,false] {
        let ev = CGEvent(keyboardEventSource:nil,virtualKey:48,keyDown:down)
        ev?.flags = shift ? .maskShift : []
        ev?.post(tap:.cghidEventTap)
        step(0.08)
    }
    step(0.15)
}
final class ReviewBox: NSScrollView {
    var behavior = "bare"
    override var acceptsFirstResponder: Bool {
        if behavior == "explicit" { return true }
        return super.acceptsFirstResponder
    }
    override func becomeFirstResponder() -> Bool {
        print("scroll becomes",behavior,window?.keyViewSelectionDirection.rawValue ?? 42)
        if let window,let doc=documentView,
           (behavior=="always" || (["previous","explicit"].contains(behavior) && window.keyViewSelectionDirection == .selectingPrevious)) {
            return window.makeFirstResponder(doc)
        }
        return super.becomeFirstResponder()
    }
}
final class Review: NSTextView {
    override func becomeFirstResponder() -> Bool {
        print("list becomes",window?.keyViewSelectionDirection.rawValue ?? 42)
        return super.becomeFirstResponder()
    }
    var native = false
    override func keyDown(with event:NSEvent) {
        print("review received", event.keyCode, event.modifierFlags.rawValue)
        if !native, event.keyCode == 48, let win = window {
            let from:NSView? = event.modifierFlags.contains(.shift) ? previousValidKeyView : nextValidKeyView
            let anchor:NSView = (from === enclosingScrollView) ? (from ?? self) : self
            if event.modifierFlags.contains(.shift) {
                win.selectKeyView(preceding:anchor)
            } else {
                win.selectKeyView(following:anchor)
            }
            print("responder just after Tab", describe(win.firstResponder))
        } else { super.keyDown(with:event) }
    }
}
step()
for behavior in ["baseline","previous","always","explicit"] {
for lines in [3,65] {
    let a=NSAlert()
    a.messageText="Check list"
    for title in ["Choose Destination…","Options…","Cancel"] { a.addButton(withTitle:title) }
    let frame=NSRect(x:0,y:0,width:460,height:132)
    let scroll=ReviewBox(frame:frame)
    scroll.behavior=behavior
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
    txt.native=behavior=="native"
    let wrapper=NSView(frame:frame)
    if behavior=="wrapper" { wrapper.addSubview(scroll); a.accessoryView=wrapper }
    else { a.accessoryView=scroll }
    a.beginSheetModal(for:w){ _ in }
    step(0.7)
    let sheet=a.window
    let def=sheet.defaultButtonCell?.controlView
    print("full nav",app.isFullKeyboardAccessEnabled,"contents",lines,"initial",describe(sheet.firstResponder),"default",describe(def),def?.canBecomeKeyView ?? false)
    if behavior=="link" { scroll.nextKeyView=txt; txt.nextKeyView=def }
    if behavior=="direct" { a.buttons.last?.nextKeyView=txt; txt.nextKeyView=def }
    if app.isFullKeyboardAccessEnabled {
        let cycle = [false,false,true,true,true,false]
        _=sheet.makeFirstResponder(a.buttons.last!)
        step()
        var steps=[describe(sheet.firstResponder)]
        for backwards in cycle {
            tab(backwards)
            steps.append((backwards ? "back " : "next ") + describe(sheet.firstResponder))
        }
        print("sequence", behavior,lines,steps.joined(separator:" | "))
        _=sheet.makeFirstResponder(txt)
        tab(true)
        print("back from text",behavior,lines,describe(sheet.firstResponder))
        if let def {
            _=sheet.makeFirstResponder(def)
            print("back link",behavior,lines,describe(def.previousValidKeyView))
            sheet.selectKeyView(preceding:def)
            print("back from primary",behavior,lines,describe(sheet.firstResponder))
        }
    } else {
        tab(false)
        print("ordinary",behavior,lines,describe(sheet.firstResponder))
    }
    w.endSheet(sheet)
    step()
}
}
