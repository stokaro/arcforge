//! The actions after an archive operation in the window (#64).

use std::sync::Arc;

use arcforge_core::archive::post_action::{PostActionHost, PostActions};

use super::ArchiveWorkspace;

impl ArchiveWorkspace {
    pub(super) fn post_action_host(&self) -> Option<Arc<dyn PostActionHost + Send + Sync>> {
        self.post_action_host.clone()
    }

    pub(super) fn run_post_actions(&mut self, _actions: PostActions, _context: &egui::Context) {}
}
