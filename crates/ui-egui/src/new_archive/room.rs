//! Whether the place can take a new archive in parts. A WIM is one file
//! before it is cut, so its disk needs room for that file and one part, and
//! has to allow a file of that size. The core knows this before anything is
//! written, and the page Save says it as soon as there is a place.

use std::path::PathBuf;
use std::sync::Arc;

use arcforge_core::archive::{
    ArchiveError, CancellationToken, CreateOptions, NewArchiveInputs, StreamLimits, check_creation,
};

use super::aside::{Aside, Question};
use crate::native_path;

/// Why the place cannot take the parts, or nothing.
pub(super) type Room = Aside<RoomQuestion>;

/// What the answer depends on.
pub(super) struct RoomQuestion {
    pub inputs: Arc<NewArchiveInputs>,
    pub folder: PathBuf,
    pub extension: String,
    pub options: CreateOptions,
    pub encrypted: bool,
}

impl PartialEq for RoomQuestion {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inputs, &other.inputs)
            && self.folder == other.folder
            && self.extension == other.extension
            && self.options == other.options
            && self.encrypted == other.encrypted
    }
}

impl Question for RoomQuestion {
    type Answer = Option<String>;
    const THREAD: &'static str = "arcforge-room";

    fn answer(&self, cancel: &CancellationToken) -> Option<String> {
        // Whether the real name is taken is another question.
        let name = format!("Room for parts {}.{}", std::process::id(), self.extension);
        let found = check_creation(
            &self.inputs,
            &self.folder.join(name),
            &self.options,
            self.encrypted,
            &StreamLimits::user_started(),
            cancel,
        );
        match found {
            Err(
                error @ (ArchiveError::InsufficientSpace { .. }
                | ArchiveError::InvalidDestination(_)),
            ) => Some(native_path::archive_error(&error)),
            // Create says the rest. A folder may still need access.
            _ => None,
        }
    }
}
