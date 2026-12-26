//! The reads of an open: their limits, their progress and the bytes they
//! have taken so far.

use std::cell::Cell;
use std::fs::File;
use std::sync::Arc;
use std::time::Instant;

use super::super::source::ReadMeter;
use super::super::tar::input::{ReadBudget, TarInput};
use super::super::{
    ArchiveError, ArchiveLimits, CancellationToken, OpenPhase, OpenProgress, OpenProgressSink,
};
use super::input::{Part, PartInput, Window, open_part};

const TIME_LIMIT: &str = "package listing time";
/// How much work on data in memory passes between two looks at Cancel and the
/// time limit: a few milliseconds.
const WORK_STEP: u64 = 1024 * 1024;

pub(super) struct Opening<'a> {
    pub file: Arc<File>,
    pub length: u64,
    /// The file's name, for a compressed stream without a signature.
    pub name: String,
    /// The first bytes of the file.
    pub head: Vec<u8>,
    pub limits: &'a ArchiveLimits,
    pub cancel: &'a CancellationToken,
    pub progress: &'a OpenProgressSink,
    pub meter: ReadMeter,
    deadline: Option<Instant>,
    metadata_left: Cell<u64>,
    members: Cell<u64>,
    /// Work since the last look at Cancel and the time limit.
    work: Cell<u64>,
}

impl<'a> Opening<'a> {
    pub(super) fn new(
        file: Arc<File>,
        (length, name, head): (u64, String, Vec<u8>),
        limits: &'a ArchiveLimits,
        cancel: &'a CancellationToken,
        progress: &'a OpenProgressSink,
        meter: ReadMeter,
    ) -> Self {
        Self {
            file,
            length,
            name,
            head,
            limits,
            cancel,
            progress,
            meter,
            deadline: Instant::now().checked_add(limits.operation_timeout),
            metadata_left: Cell::new(limits.max_metadata_bytes),
            members: Cell::new(0),
            work: Cell::new(0),
        }
    }

    /// Stop after Cancel or past the time limit. Every read does this too.
    pub(super) fn check(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if self
            .deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return Err(ArchiveError::LimitExceeded(TIME_LIMIT.into()));
        }
        Ok(())
    }

    /// [`Self::check`] now and then in a loop that reads nothing. `bytes` is
    /// about what one step of it goes through.
    pub(super) fn work(&self, bytes: u64) -> Result<(), ArchiveError> {
        let done = self.work.get().saturating_add(bytes);
        if done < WORK_STEP {
            self.work.set(done);
            return Ok(());
        }
        self.work.set(0);
        self.check()
    }

    pub(super) fn budget(&self) -> ReadBudget {
        ReadBudget {
            max_read: self
                .limits
                .max_read_bytes
                .saturating_sub(self.meter.total()),
            read_limit: "package input bytes".into(),
            deadline: self.deadline,
            time_limit: TIME_LIMIT.into(),
            cancel: self.cancel.clone(),
            memory: self.limits.decoder_memory,
            recorded_size: None,
        }
    }

    /// Count `bytes` of names, headers and tables held in memory.
    pub(super) fn charge(&self, bytes: u64) -> Result<(), ArchiveError> {
        let left = self
            .metadata_left
            .get()
            .checked_sub(bytes)
            .ok_or_else(|| ArchiveError::LimitExceeded("package metadata bytes".into()))?;
        self.metadata_left.set(left);
        Ok(())
    }

    /// What is left for names, headers and tables.
    pub(super) fn metadata_left(&self) -> u64 {
        self.metadata_left.get()
    }

    /// Count one more member.
    pub(super) fn member(&self) -> Result<(), ArchiveError> {
        self.count_members(1)
    }

    pub(super) fn count_members(&self, count: u64) -> Result<(), ArchiveError> {
        let members = self.members.get().saturating_add(count);
        if members > self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("entry count".into()));
        }
        self.members.set(members);
        Ok(())
    }

    /// How many more members the limits allow.
    pub(super) fn members_left(&self) -> u64 {
        self.limits.max_entries.saturating_sub(self.members.get())
    }

    /// Open a part for one pass from its start to its end.
    pub(super) fn open(&self, part: &Part) -> Result<PartInput, ArchiveError> {
        open_part(
            &self.file,
            part,
            &self.budget(),
            Some(&self.meter),
            part.digest.is_some(),
        )
    }

    /// Report how far into the file the open is, and how much a decoder has
    /// given, when there is one.
    pub(super) fn report(&self, input: &dyn TarInput, decoded: bool) {
        self.report_members(input, decoded, 0);
    }

    /// [`Self::report`], with members found that are not counted yet.
    pub(super) fn report_members(&self, input: &dyn TarInput, decoded: bool, found: u64) {
        self.progress.report(
            OpenProgress {
                entries: self.members.get() + found,
                ..OpenProgress::bytes(
                    OpenPhase::Reading,
                    input.source_position().min(self.length),
                    Some(self.length),
                )
            }
            .decoded(if decoded { input.position() } else { 0 }, None),
        );
    }

    /// The whole of `window`, held in memory and charged as metadata.
    pub(super) fn read(&self, window: Window) -> Result<Vec<u8>, ArchiveError> {
        self.load(&Part::stored(window), 0, window.length)
    }

    /// `size` bytes at `offset` of a part's content, held in memory and
    /// charged as metadata. The buffer grows with what is there, so a size
    /// the data does not have takes no memory.
    pub(super) fn load(
        &self,
        part: &Part,
        offset: u64,
        size: u64,
    ) -> Result<Vec<u8>, ArchiveError> {
        self.charge(size)?;
        let mut input = open_part(&self.file, part, &self.budget(), Some(&self.meter), false)?;
        input.forward_to(offset, &mut |_| {})?;
        read_sized(input.input(), size)
    }
}

/// Read `size` bytes. Memory grows with the bytes that are there.
pub(super) fn read_sized(input: &mut dyn TarInput, size: u64) -> Result<Vec<u8>, ArchiveError> {
    const STEP: u64 = 256 * 1024;
    let mut bytes = Vec::new();
    let mut left = size;
    while left > 0 {
        let step = left.min(STEP) as usize;
        let at = bytes.len();
        bytes.resize(at + step, 0);
        if input.read_full(&mut bytes[at..])? != step {
            return Err(ArchiveError::InvalidArchive(
                "the data ends inside a header or a name".into(),
            ));
        }
        left -= step as u64;
    }
    Ok(bytes)
}
