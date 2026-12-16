//! Package parts backed by resolver-bound companion files. Multiple
//! chunks in a single volume share an identity and an open-handle budget.
use crate::archive::{
    ArchiveError,
    source::{PartFile, Parts},
};
use std::sync::Arc;

type Chosen = Result<Arc<PartFile>, Box<ArchiveError>>;

#[derive(Debug)]
pub(super) struct Files {
    pub parts: Option<Arc<Parts>>,
    pub members: Vec<Chosen>,
}

impl Files {
    pub fn file(&self, index: usize) -> Result<&Arc<PartFile>, ArchiveError> {
        self.members[index]
            .as_ref()
            .map_err(|error| (**error).clone())
    }
    pub fn check(&self) -> Result<(), ArchiveError> {
        if let Some(parts) = &self.parts {
            parts.check_unchanged()?;
        }
        Ok(())
    }
    pub fn include_in(&self, revision: &mut sha2::Sha256) {
        use sha2::Digest;
        for result in &self.members {
            let Ok(file) = result else {
                revision.update([0]);
                continue;
            };
            revision.update([1]);
            revision.update(file.len().to_le_bytes());
            revision.update(file.path().as_os_str().as_encoded_bytes());
            if let Some(time) = file
                .modified()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            {
                revision.update(time.as_nanos().to_le_bytes());
            }
        }
    }
}
