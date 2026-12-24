//! The files that an archive is read from. A file that ArcForge writes must
//! not take the place of one of them: the archive would be gone, and with it
//! what was to be written.

use std::collections::{BTreeSet, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::source::FileKey;
use super::{ArchiveError, ArchiveSnapshot};

/// The file that was opened, the other volumes of its set, the files beside
/// it that it needs, and the same of the archives that it is in.
#[derive(Clone, Debug, Default)]
pub(super) struct SourceFiles {
    paths: BTreeSet<PathBuf>,
    /// Files whose identity the open recorded.
    shared: Vec<FileKey>,
    outer: Option<Arc<Self>>,
}

impl SourceFiles {
    pub fn of(snapshot: &ArchiveSnapshot) -> Self {
        let mut paths = BTreeSet::from_iter(snapshot.session.volume_files());
        // A stream that another program lends has no path.
        if !snapshot.path.as_os_str().is_empty() {
            paths.insert(snapshot.path.clone());
        }
        let origin = snapshot.origin.as_ref();
        if let Some(origin) = origin {
            paths.extend(origin.source.set_files());
        }
        let shared = snapshot.session.shared_inputs();
        Self {
            paths,
            shared: shared
                .into_iter()
                .flat_map(|parts| parts.files())
                .map(|part| part.key())
                .collect(),
            outer: origin.and_then(|origin| origin.outer.clone()),
        }
    }

    /// The same files without the one at `path`.
    pub fn without(mut self, path: &Path) -> Self {
        self.paths.remove(path);
        self
    }

    /// Which files these are now. A file that cannot be opened is not there
    /// to be replaced.
    pub fn keys(&self) -> HashSet<FileKey> {
        let mut keys = HashSet::new();
        let mut next = Some(self);
        while let Some(files) = next {
            let paths = files.paths.iter();
            keys.extend(paths.filter_map(|path| FileKey::at_path(path).ok()));
            keys.extend(&files.shared);
            next = files.outer.as_deref();
        }
        keys
    }

    /// Refuse to replace `file` when it is one of these, under any name.
    pub fn refuse(&self, file: &File) -> Result<(), ArchiveError> {
        let keys = self.keys();
        if !keys.is_empty() && keys.contains(&FileKey::of(file)?) {
            return Err(ArchiveError::InvalidDestination(
                "the archive is read from this file, and a new file in its place would destroy the archive. Choose another name".into(),
            ));
        }
        Ok(())
    }

    /// Refuse to replace what is at `path` when it is one of these files or
    /// a link to one.
    pub fn refuse_path(&self, path: &Path) -> Result<(), ArchiveError> {
        match super::source::open_regular(path) {
            Ok(file) => self.refuse(&file),
            // It is not there, or it is no file that an archive is read from.
            Err(_) => Ok(()),
        }
    }
}
