//! Package parts backed by resolver-bound companion files. Multiple
//! chunks in a single volume share an identity and an open-handle budget.
use super::input::{Window, WindowReader};
use super::model::Contents;
use crate::archive::{
    ArchiveError,
    source::{PartFile, Parts, ReadMeter},
    tar::input::ReadBudget,
};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::sync::Arc;

type Chosen = Result<Arc<PartFile>, Box<ArchiveError>>;

/// A run of bytes in one of the files that hold a part.
#[derive(Clone, Debug)]
pub(super) struct Span {
    pub file: Arc<PartFile>,
    pub start: u64,
    pub length: u64,
}

/// A part that goes on in other files, in order.
pub(super) type Spans = Arc<[Span]>;

/// Read the bytes from `at` on, counted over all spans.
pub(super) fn read_at(
    spans: &[Span],
    mut at: u64,
    buffer: &mut [u8],
) -> Result<usize, ArchiveError> {
    for span in spans {
        if at < span.length {
            let left = usize::try_from(span.length - at).unwrap_or(usize::MAX);
            let count = left.min(buffer.len());
            return span.file.read_at(span.start + at, &mut buffer[..count]);
        }
        at -= span.length;
    }
    Ok(0)
}

#[derive(Debug, Default)]
pub(super) struct Files {
    pub parts: Option<Arc<Parts>>,
    pub members: Vec<Chosen>,
    /// The parts that go on after the file in `members`.
    pub spans: BTreeMap<usize, Spans>,
    /// The data files of an installer. Zero when the files are no volumes.
    pub volumes: u32,
}

impl Files {
    pub fn file(&self, index: usize) -> Result<&Arc<PartFile>, ArchiveError> {
        self.members[index]
            .as_ref()
            .map_err(|error| (**error).clone())
    }
    /// The bytes of a part, or of the start of its window.
    pub fn reader(&self, index: usize, window: Window) -> Result<WindowReader, ArchiveError> {
        Ok(match self.spans.get(&index) {
            Some(spans) => WindowReader::spans(spans, window),
            None => WindowReader::sidecar(self.file(index)?, window),
        })
    }
    /// Check the files that hold one part.
    pub fn check_part(&self, index: usize) -> Result<(), ArchiveError> {
        match self.spans.get(&index) {
            Some(spans) => spans
                .iter()
                .try_for_each(|span| span.file.check_unchanged()),
            None => self.file(index)?.check_unchanged(),
        }
    }
    pub fn check(&self) -> Result<(), ArchiveError> {
        if let Some(parts) = &self.parts {
            parts.check_unchanged()?;
        }
        Ok(())
    }
    pub fn include_in(&self, revision: &mut sha2::Sha256) {
        use sha2::Digest;
        let further = self.spans.values().flat_map(|spans| spans.iter().skip(1));
        let members = self.members.iter().map(|chosen| chosen.as_ref().ok());
        for file in members.chain(further.map(|span| Some(&span.file))) {
            let Some(file) = file else {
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

/// The stored bytes of a part, wherever they are, without their encryption.
pub(super) fn part_reader(
    contents: &Contents,
    index: usize,
    file: &Arc<File>,
    meter: Option<&ReadMeter>,
    budget: &ReadBudget,
) -> Result<WindowReader, ArchiveError> {
    let window = contents.parts[index].window;
    let reader = match &contents.external {
        Some(files) => files.reader(index, window)?,
        None => WindowReader::new(file, window, meter),
    };
    Ok(match &contents.protection {
        Some(protection) => {
            reader.decrypting(protection.decrypt(index, &budget.cancel, budget.deadline)?)
        }
        None => reader,
    })
}

/// What the decoder of an installer's part takes, from the first bytes of
/// the part, and how many of them were read. `None` for another decoder, and
/// for an encrypted part without its password.
pub(super) fn setup_memory(
    contents: &Contents,
    index: usize,
    file: &Arc<File>,
    meter: Option<&ReadMeter>,
    budget: &ReadBudget,
) -> Result<(Option<u64>, u64), ArchiveError> {
    let part = &contents.parts[index];
    let header = part
        .layers
        .first()
        .and_then(|layer| Some((*layer, layer.setup_header()?)));
    let Some((layer, length)) = header else {
        return Ok((None, 0));
    };
    if budget.max_read < length {
        return Err(ArchiveError::LimitExceeded(budget.read_limit.to_string()));
    }
    let mut reader = match part_reader(contents, index, file, meter, budget) {
        Err(ArchiveError::PasswordRequired { .. } | ArchiveError::WrongPassword { .. }) => {
            return Ok((None, 0));
        }
        reader => reader?.take(length),
    };
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    let size = part.known_end().unwrap_or(u64::MAX);
    Ok((layer.setup_memory(&bytes, size), bytes.len() as u64))
}
