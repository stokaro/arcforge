// Copyright 2026 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

use std::{cell::Cell, rc::Rc};

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use objc2::rc::Id;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, msg_send_id};
use objc2_app_kit::{NSView, NSWindow};
use objc2_foundation::{NSPoint, NSRect, NSSize};

#[derive(Default)]
pub struct HandlerEvents {
    pub tree_requested: Cell<bool>,
    pub dropped: Cell<bool>,
}

pub struct NoTree(pub Rc<HandlerEvents>);

impl ActivationHandler for NoTree {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.0.tree_requested.set(true);
        None
    }
}

impl Drop for NoTree {
    fn drop(&mut self) {
        self.0.dropped.set(true);
    }
}

pub struct NoActions;

impl ActionHandler for NoActions {
    fn do_action(&mut self, _request: ActionRequest) {}
}

pub fn new_view() -> Id<NSView> {
    unsafe { msg_send_id![class!(NSView), new] }
}

// ArcForge addition. A frame is in screen coordinates, so it needs a window.
// The window is never shown.
pub fn new_window() -> (Id<NSWindow>, Id<NSView>) {
    let area = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(200.0, 200.0));
    let window: Id<NSWindow> = unsafe {
        const BORDERLESS: usize = 0;
        const BUFFERED: usize = 2;
        let window: Id<NSWindow> = msg_send_id![
            msg_send_id![class!(NSWindow), alloc],
            initWithContentRect: area,
            styleMask: BORDERLESS,
            backing: BUFFERED,
            defer: true
        ];
        let _: () = msg_send![&*window, setReleasedWhenClosed: false];
        window
    };
    let view = new_view();
    window.setContentView(Some(&view));
    (window, view)
}

// KVO overrides the `class` method to hide its own subclass.
pub fn class_name(view: &NSView) -> String {
    let object: &AnyObject = view;
    object.class().name().to_owned()
}
