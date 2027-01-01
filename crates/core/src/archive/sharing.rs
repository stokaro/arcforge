//! A single saved document for the Mac sharing picker. A file URL must
//! never name a nested working copy, a volume of a set or a replacement.

use super::{ArchiveError, ArchiveSnapshot, inputs::InputStamp, source::open_for_reading};
use std::path::{Path, PathBuf};

pub struct SavedArchiveFile {
    path: PathBuf,
    opened: InputStamp,
}

fn inspect(path: &Path) -> Result<InputStamp, ArchiveError> {
    let file = open_for_reading(path, false)?;
    stamp(&file)
}

fn stamp(file: &std::fs::File) -> Result<InputStamp, ArchiveError> {
    let metadata = cap_std::fs::Metadata::from_just_metadata(file.metadata()?);
    if !metadata.is_file() {
        return Err(ArchiveError::SourceChanged);
    }
    Ok(InputStamp::from_file(file, &metadata)?)
}

impl ArchiveSnapshot {
    /// Derive eligibility from the original open, including after Undo.
    #[must_use]
    pub fn saved_file_for_sharing(&self) -> Option<SavedArchiveFile> {
        if self.missing_source().is_some()
            || self.capabilities().format.id == super::RECOVERED_FORMAT
        {
            return None;
        }
        let files = self.source_files();
        let [path] = files.as_slice() else {
            return None;
        };
        // A direct open can skip check_backing(). Its host window still
        // reopens the original object and checks the retained handle.
        let opened = if let Some(origin) = &self.origin {
            stamp(&origin.source.host_window()?.ok()?.file).ok()?
        } else {
            // A published save has no origin. Ask the writer's session
            // whether the handle is the file it actually published.
            let file = open_for_reading(path, false).ok()?;
            let opened = stamp(&file).ok()?;
            let host = super::source::HostFile::from_open(path.clone(), file, None, false).ok()?;
            if !self.session.matches_host_file(&host) {
                return None;
            }
            opened
        };
        Some(SavedArchiveFile {
            path: path.clone(),
            opened,
        })
    }
}

impl SavedArchiveFile {
    fn check(&self, path: &Path) -> Result<(), ArchiveError> {
        let current = inspect(path)?;
        if !current.has_identity_of(self.opened) || !current.unwritten_since(&self.opened) {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(())
    }

    /// Bind an identity-preserving system reference on a worker. Verify
    /// both its resolved target and the document path before handing it on.
    pub fn bind<T>(
        &self,
        reference: impl FnOnce(&Path) -> Option<(T, PathBuf)>,
    ) -> Result<Option<T>, ArchiveError> {
        self.check(&self.path)?;
        let Some((item, resolved)) = reference(&self.path) else {
            return Ok(None);
        };
        self.check(&resolved)?;
        self.check(&self.path)?;
        Ok(Some(item))
    }
}
