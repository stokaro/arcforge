//! A document in memory, for tests.

use std::sync::Arc;

use crate::archive::ArchiveError;
use crate::archive::source::{ReadSource, SourceIdentity};

/// A file in memory.
#[derive(Debug)]
pub(super) struct Memory {
    bytes: Vec<u8>,
    identity: SourceIdentity,
}

impl Memory {
    pub fn of(bytes: Vec<u8>) -> Arc<dyn ReadSource> {
        Arc::new(Self {
            bytes,
            identity: SourceIdentity { layers: Vec::new() },
        })
    }
}

impl ReadSource for Memory {
    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        let rest = self.bytes.get(offset as usize..).unwrap_or_default();
        let count = rest.len().min(buffer.len());
        buffer[..count].copy_from_slice(&rest[..count]);
        Ok(count)
    }

    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        Ok(())
    }
}
