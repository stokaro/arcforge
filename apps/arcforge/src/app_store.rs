//! The trial and the purchases of the application from the Mac App Store
//! (#1162). The other builds sell nothing, and no menu has the command.

use std::sync::Arc;

use arcforge_store_macos as store;
use arcforge_ui_egui::{ArchiveWorkspace, Store, Trial, Wanted};

struct AppStore;

impl Store for AppStore {
    fn show(&self, wanted: Option<Wanted>) {
        store::show((wanted.as_ref()).map(|wanted| (wanted.level, wanted.format.as_str())));
    }

    fn trial(&self) -> Trial {
        match store::trial() {
            store::Trial::Available { days } => Trial::Available { days },
            store::Trial::Running { until } => Trial::Running { until },
            store::Trial::Over => Trial::Over,
        }
    }
}

/// Give a window the store, where this build has one.
pub(crate) fn install(workspace: &mut ArchiveWorkspace) {
    if store::SELLS {
        workspace.set_store(Arc::new(AppStore));
    }
}
