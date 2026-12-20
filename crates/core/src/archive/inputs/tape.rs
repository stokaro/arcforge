//! Private FIFO for a creation plan and its independent read-back evidence.
//! Short jobs never touch the temporary volume. Large jobs keep one page
//! of owned records at either end and the length and digest of each page
//! that spilled. Validate a whole page before any disk path in it is used.
use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, Write};

use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

use super::super::free_space::{check_needed, volume_space};
use super::super::source::ListedFolder;
use super::super::tar::{SPACE_CHECK, spill_file};
use super::ArchiveError;

const PAGE: usize = 1024 * 1024;
const MAX_PAGE_BYTES: usize = 8 * PAGE;
// A hard budget for the in-memory page directory, including during
// replay. Each page normally represents about 1 MiB of input objects.
const MAX_PAGES: usize = 8 * PAGE / size_of::<Seal>();

struct Seal {
    bytes: usize,
    digest: [u8; 32],
}

struct Spill {
    file: File,
    pages: VecDeque<Seal>,
    unchecked: u64,
    // This must outlive the file on Windows.
    _folder: ListedFolder,
}

impl Spill {
    fn new() -> Result<Self, ArchiveError> {
        let (folder, file) = spill_file("tar-creation")?;
        Ok(Self {
            file,
            pages: VecDeque::new(),
            unchecked: 0,
            _folder: folder,
        })
    }

    fn append(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        if self.pages.len() >= MAX_PAGES || bytes.len() > MAX_PAGE_BYTES {
            return Err(too_large());
        }
        let length = bytes.len() as u64;
        if self.unchecked + length > SPACE_CHECK {
            check_needed(volume_space(&self.file), SPACE_CHECK)?;
            self.unchecked = 0;
        }
        self.file.write_all(bytes)?;
        self.unchecked += length;
        self.pages.push_back(Seal {
            bytes: bytes.len(),
            digest: Sha256::digest(bytes).into(),
        });
        Ok(())
    }

    fn read_page<T: DeserializeOwned>(&mut self) -> Result<Option<Vec<T>>, ArchiveError> {
        let Some(seal) = self.pages.pop_front() else {
            return Ok(None);
        };
        let mut bytes = vec![0; seal.bytes];
        self.file.read_exact(&mut bytes)?;
        if <[u8; 32]>::from(Sha256::digest(&bytes)) != seal.digest {
            return Err(ArchiveError::Io(
                "the private TAR creation records changed".into(),
            ));
        }
        Ok(Some(serde_json::from_slice(&bytes).map_err(invalid)?))
    }
}

fn scratch_inside(sources: &[std::path::PathBuf], scratch: &std::path::Path) -> bool {
    let scratch = match scratch.canonicalize() {
        Ok(path) => path,
        // A new recovery root will be created inside its existing parent.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let Some(parent) = scratch.parent().and_then(|p| p.canonicalize().ok()) else {
                return true;
            };
            parent
        }
        Err(_) => return true,
    };
    sources.iter().any(|source| {
        // A selected link is archived as a link. Do not follow it.
        if !source.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return false;
        }
        let Ok(path) = source.canonicalize() else {
            return true;
        };
        if scratch.starts_with(&path) {
            return true;
        }
        // Also recognize aliases such as a bind mount of a selected path.
        let Ok(handle) = same_file::Handle::from_path(&path) else {
            return true;
        };
        scratch
            .ancestors()
            .any(|p| same_file::Handle::from_path(p).is_ok_and(|ancestor| ancestor == handle))
    })
}

fn too_large() -> ArchiveError {
    ArchiveError::LimitExceeded("memory for TAR creation records".into())
}

fn invalid(error: serde_json::Error) -> ArchiveError {
    ArchiveError::Io(format!("the private TAR creation records: {error}"))
}

pub(in crate::archive) struct Tape<T> {
    current: Vec<T>,
    used: usize,
    limit: usize,
    spill: Option<Spill>,
}

impl<T: Serialize + DeserializeOwned> Tape<T> {
    pub(in crate::archive) fn new() -> Self {
        Self {
            current: Vec::new(),
            used: 0,
            limit: page_size(),
            spill: None,
        }
    }

    pub(in crate::archive) fn for_sources(sources: &[std::path::PathBuf]) -> Self {
        // Creating scratch below a selected folder changes its stamp and
        // could even include our own session in the scan. Use the reviewed
        // plan's in-memory storage for both passes in that case.
        if crate::archive::temporary::process_storage()
            .is_ok_and(|mut roots| roots.all(|root| !scratch_inside(sources, &root)))
        {
            Self::new()
        } else {
            Self::in_memory(0)
        }
    }

    pub(in crate::archive) fn can_spill(&self) -> bool {
        self.limit != usize::MAX
    }

    pub(in crate::archive) fn in_memory(capacity: usize) -> Self {
        Self {
            current: Vec::with_capacity(capacity),
            used: 0,
            limit: usize::MAX,
            spill: None,
        }
    }

    pub(in crate::archive) fn push(&mut self, row: T, heap: usize) -> Result<(), ArchiveError> {
        let size = size_of::<T>().checked_add(heap).ok_or_else(too_large)?;
        if size > PAGE && self.limit != usize::MAX {
            return Err(too_large());
        }
        if !self.current.is_empty() && self.used + size > self.limit {
            self.flush_page()?;
        }
        self.current.push(row);
        self.used += size;
        Ok(())
    }

    /// A completed sorted run cannot reuse the write buffer. Release it
    /// before the run waits for its merge or for a child directory.
    pub(super) fn finish_run(&mut self) -> Result<(), ArchiveError> {
        self.flush_page()?;
        self.current = Vec::new();
        Ok(())
    }

    fn flush_page(&mut self) -> Result<(), ArchiveError> {
        if self.current.is_empty() {
            return Ok(());
        }
        let spill = match &mut self.spill {
            Some(spill) => spill,
            empty => empty.insert(Spill::new()?),
        };
        let bytes = serde_json::to_vec(&self.current).map_err(invalid)?;
        spill.append(&bytes)?;
        self.current.clear();
        self.used = 0;
        Ok(())
    }

    pub(in crate::archive) fn rows(
        mut self,
    ) -> Result<impl Iterator<Item = Result<T, ArchiveError>>, ArchiveError> {
        if let Some(spill) = &mut self.spill {
            spill.file.flush()?;
            spill.file.rewind()?;
        }
        let mut page = Vec::new().into_iter();
        let mut tail = self.current.into_iter();
        Ok(std::iter::from_fn(move || {
            loop {
                if let Some(row) = page.next() {
                    return Some(Ok(row));
                }
                let Some(spill) = &mut self.spill else {
                    return tail.next().map(Ok);
                };
                match spill.read_page::<T>() {
                    Ok(Some(rows)) => page = rows.into_iter(),
                    Ok(None) => self.spill = None,
                    Err(error) => return Some(Err(error)),
                }
            }
        }))
    }
}

pub(super) fn page_size() -> usize {
    #[cfg(test)]
    if let Some(size) = TEST_PAGE.get() {
        return size;
    }
    PAGE
}

#[cfg(test)]
thread_local! {
    static TEST_PAGE: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(in crate::archive) fn with_small_pages<T>(job: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_PAGE.set(None);
        }
    }
    let _reset = Reset;
    TEST_PAGE.set(Some(1));
    job()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ends_preserve_order_and_release_their_scratch_folder() {
        with_small_pages(|| {
            let mut queue = Tape::new();
            for id in 0..5_u64 {
                queue.push(id, 0).unwrap();
            }
            let folder = queue.spill.as_ref().unwrap()._folder.path().to_path_buf();
            assert!(folder.is_dir());
            assert_eq!(
                queue
                    .rows()
                    .unwrap()
                    .collect::<Result<Vec<_>, _>>()
                    .unwrap(),
                vec![0, 1, 2, 3, 4]
            );
            assert!(!folder.exists());
        });
    }

    #[test]
    fn a_changed_page_is_rejected_before_yielding_a_path_and_the_spill_is_removed() {
        with_small_pages(|| {
            let mut queue = Tape::new();
            queue.push("notes".to_owned(), 5).unwrap();
            queue.push("guide".to_owned(), 5).unwrap();
            let spill = queue.spill.as_mut().unwrap();
            let folder = spill._folder.path().to_path_buf();
            spill.file.rewind().unwrap();
            spill.file.write_all(br#"["other"]"#).unwrap();
            assert!(matches!(
                queue.rows().unwrap().next(),
                Some(Err(ArchiveError::Io(_)))
            ));
            assert!(!folder.exists());
        });
    }

    #[test]
    fn completed_runs_release_the_write_page_before_merging() {
        let mut run = Tape::new();
        run.push(1_u32, 0).unwrap();
        run.finish_run().unwrap();
        assert_eq!(run.current.capacity(), 0);
        assert_eq!(run.rows().unwrap().next().unwrap().unwrap(), 1);
    }

    #[test]
    fn oversized_record_never_uses_an_unbounded_page() {
        let mut queue = Tape::new();
        assert!(matches!(
            queue.push(5_u64, PAGE),
            Err(ArchiveError::LimitExceeded(_))
        ));
        assert!(queue.spill.is_none());
    }
}
