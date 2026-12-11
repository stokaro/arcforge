// Copyright 2023 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

use accesskit::Role;
use accesskit_consumer::{common_filter, FilterResult, NodeRef};

// ArcForge change: a pane is a group on macOS, and VoiceOver stops at every
// group. A pane without a name would be an empty stop, so its contents take its
// place, as they do for a generic container.
//
// A tooltip is no element on macOS. As a child of the control it belongs to, it
// made VoiceOver call the control a group while the tooltip was on screen.
pub(crate) fn filter(node: &NodeRef) -> FilterResult {
    if !node.is_focused() && is_in_tooltip(node) {
        return FilterResult::ExcludeSubtree;
    }
    let result = common_filter(node);
    if result == FilterResult::Include
        && node.role() == Role::Pane
        && !node.is_focused()
        && node.label().is_none()
    {
        return FilterResult::ExcludeNode;
    }
    result
}

fn is_in_tooltip(node: &NodeRef) -> bool {
    let mut around = Some(*node);
    while let Some(node) = around {
        if node.role() == Role::Tooltip {
            return true;
        }
        around = node.parent();
    }
    false
}
