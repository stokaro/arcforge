//! The store of the app, where Pro and Ultimate are tried and bought (#1162), as
//! the window knows it. The shell has the store itself; the window asks it for
//! the trial and has it open its window.
//!
//! An app without a store has no command for it. What the user has is not asked
//! here but in the core ([`arcforge_core::level`]), which the store sets.

use std::sync::Arc;
use std::time::SystemTime;

use arcforge_core::Level;

use super::new_archive::platform_case;
use super::{ArchiveWorkspace, counted};

/// A file that the user opened and that needs a higher level.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Wanted {
    pub level: Level,
    /// The format of the file, as the list of formats names it.
    pub format: String,
}

/// What the shell gives each window ([`ArchiveWorkspace::set_store`]). The window
/// calls it on the event loop, so an answer must be at hand.
pub trait Store: Send + Sync {
    /// Open the window with what each level has and costs, or bring it to the
    /// front. `wanted` is `None` when the command was chosen.
    fn show(&self, wanted: Option<Wanted>);

    /// Whether everything can still be tried.
    fn trial(&self) -> Trial;
}

/// The trial of everything for a limited time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Trial {
    /// Never started on this account, so it can be offered.
    Available { days: u16 },
    /// Everything is there until this moment.
    Running { until: SystemTime },
    /// It ended, or Ultimate was bought, or the store has not answered yet.
    Over,
}

/// What can be offered for a file above the level.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Offer {
    /// The app has no store: the build on GitHub.
    #[default]
    Page,
    Store,
    /// Everything can be tried for this many days.
    Trial(u16),
}

impl Offer {
    /// The button for it.
    pub(super) fn label(self, level: Level) -> String {
        let product = level.product();
        match self {
            Self::Page => format!("About {product}"),
            Self::Store => format!("See {product}…"),
            Self::Trial(days) => platform_case(&format!(
                "Try Free for {}…",
                counted(days.into(), "Day", "Days")
            )),
        }
    }

    /// What the text of the alert says about it, after the format of the file.
    pub(super) fn sentence(self, level: Level) -> String {
        match self {
            Self::Page | Self::Store => String::new(),
            Self::Trial(days) => format!(
                " You can try {} for {} without paying.",
                level.product(),
                counted(days.into(), "day", "days")
            ),
        }
    }
}

impl ArchiveWorkspace {
    /// Offer the store of the app. Without this call no menu has it.
    pub fn set_store(&mut self, store: Arc<dyn Store>) {
        self.store = Some(store);
    }

    pub(super) fn level_offer(&self) -> Offer {
        match self.store.as_ref().map(|store| store.trial()) {
            None => Offer::Page,
            Some(Trial::Available { days }) => Offer::Trial(days),
            Some(Trial::Running { .. } | Trial::Over) => Offer::Store,
        }
    }

    /// Open the window of the store for the command.
    pub(super) fn show_levels(&self) {
        if let Some(store) = &self.store {
            store.show(None);
        }
    }

    /// Show what opens a file above the level: the store, or the page about the
    /// levels.
    pub(super) fn show_level(&mut self, wanted: Wanted) {
        match &self.store {
            Some(store) => store.show(Some(wanted)),
            None => self.open_levels_page(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::WorkspaceCommand;

    #[derive(Default)]
    struct Shown(Mutex<Vec<Option<Wanted>>>);

    impl Store for Shown {
        fn show(&self, wanted: Option<Wanted>) {
            self.0.lock().unwrap().push(wanted);
        }

        fn trial(&self) -> Trial {
            Trial::Over
        }
    }

    #[test]
    fn the_command_for_the_levels_is_there_only_with_a_store() {
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        assert!(!workspace.offers(&WorkspaceCommand::ShowLevels));
        workspace.dispatch_command(WorkspaceCommand::ShowLevels, &context);

        let store = Arc::new(Shown::default());
        workspace.set_store(store.clone());
        assert!(workspace.offers(&WorkspaceCommand::ShowLevels));
        workspace.dispatch_command(WorkspaceCommand::ShowLevels, &context);
        assert_eq!(*store.0.lock().unwrap(), [None]);
    }
}
