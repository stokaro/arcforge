// Copyright 2022 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

use crate::node::PlatformNode;
use accesskit::{ActionHandler, ActionRequest};
use accesskit_consumer::{FullNodeId, NodeRef, Tree};
use hashbrown::HashMap;
use objc2::rc::{Id, WeakId};
use objc2_app_kit::*;
use objc2_foundation::MainThreadMarker;
use std::fmt::Debug;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

/// ArcForge addition: how long a row reports a state that the application has
/// not confirmed. The application can refuse the request.
const DISCLOSURE_REQUEST_LIMIT: Duration = Duration::from_secs(1);

pub(crate) trait ActionHandlerNoMut {
    fn do_action(&self, request: ActionRequest);
}

pub(crate) struct ActionHandlerWrapper<H: ActionHandler>(RefCell<H>);

impl<H: 'static + ActionHandler> ActionHandlerWrapper<H> {
    pub(crate) fn new(inner: H) -> Self {
        Self(RefCell::new(inner))
    }
}

impl<H: ActionHandler> ActionHandlerNoMut for ActionHandlerWrapper<H> {
    fn do_action(&self, request: ActionRequest) {
        self.0.borrow_mut().do_action(request)
    }
}

/// ArcForge addition: an outline row that a client has opened or closed, until
/// the application's tree has the new state.
#[derive(Clone, Copy, Debug)]
struct DisclosureRequest {
    row: FullNodeId,
    disclosed: bool,
    time: Instant,
}

pub(crate) struct Context {
    pub(crate) view: WeakId<NSView>,
    pub(crate) tree: RefCell<Tree>,
    pub(crate) action_handler: Rc<dyn ActionHandlerNoMut>,
    platform_nodes: RefCell<HashMap<FullNodeId, Id<PlatformNode>>>,
    disclosure_request: Cell<Option<DisclosureRequest>>,
    pub(crate) mtm: MainThreadMarker,
}

impl Debug for Context {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Context")
            .field("view", &self.view)
            .field("tree", &self.tree)
            .field("action_handler", &"ActionHandler")
            .field("platform_nodes", &self.platform_nodes)
            .field("disclosure_request", &self.disclosure_request)
            .field("mtm", &self.mtm)
            .finish()
    }
}

impl Context {
    pub(crate) fn new(
        view: WeakId<NSView>,
        tree: Tree,
        action_handler: Rc<dyn ActionHandlerNoMut>,
        mtm: MainThreadMarker,
    ) -> Rc<Self> {
        Rc::new(Self {
            view,
            tree: RefCell::new(tree),
            action_handler,
            platform_nodes: RefCell::new(HashMap::new()),
            disclosure_request: Cell::new(None),
            mtm,
        })
    }

    pub(crate) fn get_or_create_platform_node(self: &Rc<Self>, id: FullNodeId) -> Id<PlatformNode> {
        let mut platform_nodes = self.platform_nodes.borrow_mut();
        if let Some(result) = platform_nodes.get(&id) {
            return result.clone();
        }

        let result = PlatformNode::new(Rc::downgrade(self), id);
        platform_nodes.insert(id, result.clone());
        result
    }

    pub(crate) fn remove_platform_node(&self, id: FullNodeId) -> Option<Id<PlatformNode>> {
        let mut platform_nodes = self.platform_nodes.borrow_mut();
        platform_nodes.remove(&id)
    }

    pub(crate) fn do_action(&self, request: ActionRequest) {
        self.action_handler.do_action(request);
    }

    /// ArcForge addition: whether a row is open. VoiceOver reads the state back
    /// as soon as its request returns, before the application's next update. If
    /// it finds the old state, it asks again, and that request undoes the
    /// first one.
    pub(crate) fn is_disclosed(&self, row: &NodeRef) -> Option<bool> {
        let expanded = row.data().is_expanded()?;
        let requested = self.disclosure_request.get().filter(|request| {
            request.row == row.id() && request.time.elapsed() < DISCLOSURE_REQUEST_LIMIT
        });
        Some(requested.map_or(expanded, |request| request.disclosed))
    }

    pub(crate) fn disclosure_requested(&self, row: FullNodeId, disclosed: bool) {
        self.disclosure_request.set(Some(DisclosureRequest {
            row,
            disclosed,
            time: Instant::now(),
        }));
    }

    /// The application has given the row a new state, which counts from now on.
    pub(crate) fn disclosure_changed(&self, row: FullNodeId) {
        if self
            .disclosure_request
            .get()
            .is_some_and(|request| request.row == row)
        {
            self.disclosure_request.set(None);
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        let platform_nodes = self.platform_nodes.borrow();
        for platform_node in platform_nodes.values() {
            platform_node.post_destroyed();
        }
    }
}
