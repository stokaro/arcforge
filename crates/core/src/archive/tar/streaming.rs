//! A TAR read once from its start, member by member, for an extraction of
//! the whole archive into a new folder that writes each entry as it
//! arrives (#871). A compressed TAR is decoded once, and no index of the
//! members is kept: what a member is, is known when its header is read.
//!
//! The members are read as a listing reads them, and damage after complete
//! members ends the pass as it ends a listing: the members before it count,
//! the damaged one does not. Damage before the first complete member is an
//! error, as it is for an open.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use same_file::Handle;
use sha2::{Digest, Sha256};

use super::super::native_names::planned_link;
use super::super::stream::{
    DecodeBudget, StreamFailure, StreamFormat, XzWindows, declared_memory,
    read_facts_with_xz_windows,
};
use super::super::{
    ArchiveEntry, ArchiveError, ArchiveLimits, CancellationToken, DownloadMark, EntryId, EntryKind,
    FilenamePolicy, SkipReason, StreamLimits,
};
use super::entries::{MemberEntry, member_entry, resolve, trim_current};
use super::input::{FileInput, PipeInput, ReadBudget, TarInput};
use super::parse::{self, End, Member, MemberKind, Piece, Role, WalkBudget, Walker};
use super::session::Stamp;
use super::sparse::MapStore;
use super::{HEAD_BYTES, TarVariant, header, hex};
use crate::{BuildVariant, EditionFeature};

enum Input {
    Raw(FileInput),
    Pipe(PipeInput),
}

impl Input {
    fn get(&mut self) -> &mut dyn TarInput {
        match self {
            Self::Raw(input) => input,
            Self::Pipe(input) => input,
        }
    }

    fn position(&self) -> u64 {
        match self {
            Self::Raw(input) => input.position(),
            Self::Pipe(input) => input.position(),
        }
    }

    fn bytes_read(&self) -> u64 {
        match self {
            Self::Raw(input) => input.bytes_read(),
            Self::Pipe(input) => input.bytes_read(),
        }
    }
}

/// One pass over a TAR.
pub(in crate::archive) struct TarStream {
    path: PathBuf,
    file: File,
    identity: Handle,
    stamp: Stamp,
    head: Vec<u8>,
    outer: Option<StreamFormat>,
    input: Input,
    walker: Walker,
    policy: FilenamePolicy,
    next_id: EntryId,
    /// The file member whose content the caller reads next.
    current: Option<Member>,
    /// The header offset and header CRC of each complete member, which the
    /// metadata revision covers, as an open's does.
    complete: Vec<(u64, u32)>,
    any_gnu: bool,
    any_pax: bool,
    /// Where the archive is damaged, and why, after complete members.
    damage: Option<(u64, String)>,
    /// The archive is damaged in the data of its first member.
    early: bool,
    ended: bool,
    /// Bytes reading the compressed stream's facts took.
    facts_read: u64,
}

/// An entry as the pass read it.
pub(in crate::archive) struct StreamedMember {
    pub entry: ArchiveEntry,
    pub skip: Option<SkipReason>,
    /// For a hard link without data, the name it links to, read as the
    /// entry's own name is and without a trailing slash. The entry is a
    /// special entry until the link is resolved, with the link's mode.
    pub hard_link: Option<String>,
    /// A plain file named `._name`, whose bytes a listing reads to learn
    /// whether it holds macOS metadata. Any other member never does.
    pub apple_double: bool,
}

/// What the pass read next.
pub(in crate::archive) enum Next {
    /// An entry. A file's data is read with [`TarStream::copy`], or passed
    /// with the next call.
    Entry(Box<StreamedMember>),
    /// The archive is damaged after complete members; see
    /// [`TarStream::damage`]. Nothing more is read.
    Damaged,
    /// The end of the archive.
    End,
}

/// What the pass found once it ended.
#[derive(Debug)]
pub(in crate::archive) struct Ended {
    /// The revision an open of the same file has.
    pub metadata_revision: String,
    /// Where the archive is damaged and why, when it is: after the last
    /// complete member, or in the compressed stream's own check.
    pub damage: Option<(u64, String)>,
    /// Whether the data of the complete members can be wrong too.
    pub doubt: bool,
    /// The archive, which no stream holds, ends without the blocks that end it.
    pub no_end_marker: bool,
    /// Bytes read from the file.
    pub bytes_read: u64,
    /// Bytes of the TAR passed: the decoded bytes of a compressed TAR.
    pub tar_bytes: u64,
}

impl TarStream {
    /// Start a pass over the TAR at `path`, raw or compressed, under the
    /// open's metadata limits and the extraction's read, time and memory
    /// limits. The memory the compressed stream needs is checked before
    /// anything is read from it.
    pub(in crate::archive) fn open(
        path: &Path,
        policy: &FilenamePolicy,
        open: &ArchiveLimits,
        (limits, cancel, started): (&StreamLimits, &CancellationToken, Instant),
    ) -> Result<Self, ArchiveError> {
        cancel.check()?;
        let mut file = super::super::source::open_regular(path)?;
        let identity = Handle::from_file(file.try_clone()?)?;
        let stamp = Stamp::of(&file)?;
        let mut head = Vec::new();
        (&mut file).take(HEAD_BYTES).read_to_end(&mut head)?;
        file.rewind()?;
        let raw = header::looks_like_header(&head);
        if raw && !BuildVariant::CURRENT.has(EditionFeature::EveryFormat) {
            return Err(super::super::registry::unrecognized());
        }
        let mut outer = if raw {
            None
        } else {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            Some(
                StreamFormat::detect(&name, &head)
                    .ok_or_else(|| ArchiveError::InvalidArchive("not a TAR archive".into()))?,
            )
        };
        let deadline = limits.deadline(started);
        let mut budget = ReadBudget {
            max_read: limits.max_read_bytes,
            read_limit: "entry input bytes".into(),
            deadline,
            time_limit: "extraction time".into(),
            cancel: cancel.clone(),
            memory: limits.decoder_memory,
            recorded_size: None,
        };
        let mut facts_read = 0;
        let input = match outer {
            None => {
                let mut input = FileInput::new(file.try_clone()?, stamp.length, budget)?;
                // Every byte is read in order, in large reads.
                input.read_through(stamp.length);
                Input::Raw(input)
            }
            Some(format) => {
                let header_budget = DecodeBudget {
                    max_output: 0,
                    output_limit: "stream header output bytes",
                    max_input: limits.max_read_bytes,
                    input_limit: "stream header input bytes",
                    deadline,
                    time_limit: "stream header time",
                    cancel,
                    memory: limits.decoder_memory,
                    recorded_size: None,
                };
                let facts = read_facts_with_xz_windows(
                    format,
                    &mut file,
                    &header_budget,
                    &mut |_| {},
                    Some(XzWindows::Bounded),
                )?;
                let format = facts.format;
                outer = Some(format);
                file.rewind()?;
                // The memory of every part of the stream, before any of it
                // is decoded, as an extraction from an open archive checks.
                let memory_budget = DecodeBudget {
                    max_output: u64::MAX,
                    output_limit: "decoded TAR bytes",
                    input_limit: "entry input bytes",
                    time_limit: "extraction time",
                    max_input: limits.max_read_bytes,
                    recorded_size: facts.size,
                    ..header_budget
                };
                let declared = declared_memory(
                    format,
                    &mut file,
                    &memory_budget,
                    &mut facts_read,
                    XzWindows::Bounded,
                )?;
                if let Some(needed) = declared
                    .map(|declared| memory_budget.memory_for(format, declared))
                    .or(facts.decoder_memory)
                {
                    limits.decoder_memory.check(needed)?;
                }
                file.rewind()?;
                budget.recorded_size = facts.size;
                budget.max_read = budget.max_read.saturating_sub(facts_read);
                Input::Pipe(PipeInput::spawn(
                    file.try_clone()?,
                    format,
                    &budget,
                    facts.dictionary_window,
                )?)
            }
        };
        Ok(Self {
            path: path.to_owned(),
            file,
            identity,
            stamp,
            head,
            outer,
            input,
            walker: Walker::new(WalkBudget {
                max_metadata: open.max_metadata_bytes,
                max_members: open.max_entries,
            }),
            policy: policy.clone(),
            next_id: 0,
            current: None,
            complete: Vec::new(),
            any_gnu: false,
            any_pax: false,
            damage: None,
            early: false,
            ended: false,
            facts_read,
        })
    }

    /// The archive's download mark, as an extraction of the opened archive
    /// reads it.
    pub(in crate::archive) fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        Ok(DownloadMark::read(&self.file, &self.path)?)
    }

    /// Where the archive is damaged and why, once [`Next::Damaged`] was
    /// read or a copy found the damage.
    pub(in crate::archive) fn damage(&self) -> Option<&(u64, String)> {
        self.damage.as_ref()
    }

    /// Whether a copy found the archive damaged before any member was
    /// complete: an open fails on it, or reads the file another way.
    pub(in crate::archive) fn damaged_early(&self) -> bool {
        self.early
    }

    /// The next entry. What is left of the entry before is passed first;
    /// a folder, link or other entry without content is passed whole, so
    /// that it is complete when it is returned.
    pub(in crate::archive) fn next(&mut self) -> Result<Next, ArchiveError> {
        if self.ended || self.damage.is_some() {
            return Ok(if self.ended { Next::End } else { Next::Damaged });
        }
        if let Some(member) = self.current.take() {
            if let Err(error) = self.pass(&member) {
                return self.damaged(member.header_offset, error);
            }
            self.completed(&member);
        }
        loop {
            let start = self.input.position();
            let member = match self.walker.next(self.input.get()) {
                Ok(Some(member)) => member,
                Ok(None) => {
                    self.ended = true;
                    return Ok(Next::End);
                }
                Err(error) => return self.damaged(start, error),
            };
            if member.role != Role::Entry {
                // A global header, a volume label or the archive's own
                // folder names no output.
                if let Err(error) = self.pass(&member) {
                    return self.damaged(member.header_offset, error);
                }
                self.completed(&member);
                continue;
            }
            let id = self.next_id;
            let choice = self.policy.choice_for(id);
            let MemberEntry { mut entry, skip } = member_entry(&member, id, choice, self.outer);
            let hard_link =
                (member.kind == MemberKind::HardLink && member.stored_size == 0).then(|| {
                    // As a listing resolves it: the link has its own mode.
                    entry.posix_permissions = member.mode;
                    let name = resolve(
                        trim_current(&member.link),
                        member.link_declared_utf8,
                        choice,
                    );
                    let native = planned_link(trim_current(&member.link), &name);
                    let name = native.unwrap_or(name.display);
                    name.trim_end_matches('/').to_owned()
                });
            let streamed = StreamedMember {
                apple_double: parse::apple_double_name(&member),
                hard_link,
                skip,
                entry,
            };
            if streamed.entry.kind == EntryKind::File {
                self.current = Some(member);
            } else {
                if let Err(error) = self.pass(&member) {
                    return self.damaged(member.header_offset, error);
                }
                self.completed(&member);
            }
            self.next_id += 1;
            return Ok(Next::Entry(Box::new(streamed)));
        }
    }

    /// Whether the file entry that [`Self::next`] returned has holes.
    pub(in crate::archive) fn has_holes(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|member| member.sparse.is_some())
    }

    /// Copy the content of the file entry [`Self::next`] returned into
    /// `sink`, chunk by chunk. Damage found here is recorded, as
    /// [`Self::damage`] and [`Self::damaged_early`] say, and returned as
    /// the error.
    pub(in crate::archive) fn copy(
        &mut self,
        sink: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
    ) -> Result<u64, ArchiveError> {
        self.copy_with(|input, member, maps| parse::copy_content(input, member, maps, sink))
    }

    /// [`Self::copy`] with each hole as one piece.
    pub(in crate::archive) fn copy_pieces(
        &mut self,
        sink: &mut dyn FnMut(Piece<'_>) -> Result<(), ArchiveError>,
    ) -> Result<u64, ArchiveError> {
        self.copy_with(|input, member, maps| parse::copy_pieces(input, member, maps, sink))
    }

    fn copy_with(
        &mut self,
        copy: impl FnOnce(&mut dyn TarInput, &Member, &MapStore) -> Result<u64, ArchiveError>,
    ) -> Result<u64, ArchiveError> {
        let member = self.current.take().ok_or_else(|| {
            ArchiveError::Unsupported("only a file entry has content to read".into())
        })?;
        let result = copy(self.input.get(), &member, &self.walker.maps)
            .and_then(|written| self.pass(&member).map(|()| written));
        match result {
            Ok(written) => {
                self.completed(&member);
                Ok(written)
            }
            Err(ArchiveError::InvalidArchive(reason)) => {
                if self.complete.is_empty() {
                    self.early = true;
                } else {
                    self.damage = Some((member.header_offset, reason.clone()));
                }
                Err(ArchiveError::InvalidArchive(reason))
            }
            Err(error) => Err(error),
        }
    }

    /// Pass what is left of `member`, to the end of its padded data.
    fn pass(&mut self, member: &Member) -> Result<(), ArchiveError> {
        let input = self.input.get();
        let mut left = member.end_offset().saturating_sub(input.position());
        while left > 0 {
            input.check()?;
            let step = left.min(input.skip_step());
            if input.skip(step)? != step {
                return Err(parse::truncated(member.header_offset));
            }
            left -= step;
        }
        Ok(())
    }

    fn completed(&mut self, member: &Member) {
        self.any_gnu |= member.gnu;
        self.any_pax |= member.pax || member.role == Role::Global;
        self.complete
            .push((member.header_offset, member.header_crc));
    }

    /// Damage at `offset` ends the pass after complete members; before the
    /// first one, it is the error.
    fn damaged(&mut self, offset: u64, error: ArchiveError) -> Result<Next, ArchiveError> {
        match error {
            ArchiveError::InvalidArchive(reason) if !self.complete.is_empty() => {
                self.damage = Some((offset, reason));
                Ok(Next::Damaged)
            }
            error => Err(error),
        }
    }

    /// End the pass after [`Next::End`] or [`Next::Damaged`]: a compressed
    /// stream is decoded to its end for its own check, and the file must
    /// be as it was when the pass started.
    pub(in crate::archive) fn finish(mut self) -> Result<Ended, ArchiveError> {
        let mut damage = self.damage.take();
        let mut doubt = false;
        if let Input::Pipe(pipe) = &mut self.input {
            let result = pipe.finish()?;
            doubt = matches!(&result, Err(failure) if failure.leaves_doubt());
            match result {
                Ok(_) => {}
                Err(
                    failure @ (StreamFailure::Truncated
                    | StreamFailure::CheckMismatch { .. }
                    | StreamFailure::Damaged { .. }),
                ) if !self.complete.is_empty() => {
                    // The damage that ended the pass is the one to name.
                    damage.get_or_insert_with(|| (self.walker.end_offset, failure.to_string()));
                }
                Err(failure) => return Err(failure.into()),
            }
        }
        if Stamp::of(&self.file)? != self.stamp
            || Handle::from_file(self.file.try_clone()?).map_err(|_| ArchiveError::SourceChanged)?
                != self.identity
        {
            return Err(ArchiveError::SourceChanged);
        }
        let variant = if self.any_gnu {
            TarVariant::Gnu
        } else if self.any_pax {
            TarVariant::Pax
        } else {
            TarVariant::Ustar
        };
        // As an open computes it, from the same bytes.
        let mut revision = Sha256::new();
        revision.update(variant.id());
        if let Some(format) = self.outer {
            revision.update(format.id());
        }
        revision.update(self.stamp.length.to_le_bytes());
        if let Some(modified) = self
            .stamp
            .modified
            .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        {
            revision.update(modified.as_nanos().to_le_bytes());
        }
        revision.update(&self.head);
        for (offset, crc) in &self.complete {
            revision.update(offset.to_le_bytes());
            revision.update(crc.to_le_bytes());
        }
        Ok(Ended {
            metadata_revision: hex(&revision.finalize()),
            no_end_marker: self.outer.is_none()
                && damage.is_none()
                && self.walker.end == Some(End::Missing),
            damage,
            doubt,
            bytes_read: self.head.len() as u64 + self.facts_read + self.input.bytes_read(),
            tar_bytes: self.input.position(),
        })
    }
}
