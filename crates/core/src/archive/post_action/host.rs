//! What the platform does for a plan. The desktop and the command line each
//! supply their own; tests use a fake one, so no test ever moves a real file
//! to the Trash.

use std::path::{Path, PathBuf};

use crate::archive::CancellationToken;

/// The actions only the platform can do.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostFeature {
    Reveal,
    Notify,
    Trash,
}

/// Where an item is in the Trash, when the system says.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Trashed {
    pub location: Option<PathBuf>,
}

/// The text of a notification. It names the archive, never what is in it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Notice {
    pub title: String,
    pub body: String,
}

/// The platform's part of the post-actions. Every method may block, and is
/// called off the interface thread. An error is a sentence for the user.
pub trait PostActionHost {
    /// Why this host cannot do `feature`, or `None` when it can. A plan
    /// that needs it is refused before the archive work starts.
    fn unavailable(&self, feature: HostFeature) -> Option<String>;

    /// Show the items selected in the platform's file manager. There is at
    /// least one; a file manager that selects one item shows the first.
    fn reveal(&self, paths: &[PathBuf]) -> Result<(), String>;

    /// Show `notice`. A host that waits for the user, such as for the
    /// permission to show it, gives up once `cancel` is cancelled.
    fn notify(&self, notice: &Notice, cancel: &CancellationToken) -> Result<(), String>;

    /// Move one file or folder to the Trash, or the Recycle Bin.
    ///
    /// It must fail when the item cannot go there, for example on a volume
    /// without a Trash. It must never delete the item for good, also not
    /// after a question, and never follow a link at `path`. After an error
    /// the item is where it was.
    fn trash(&self, path: &Path) -> Result<Trashed, String>;
}
