//! Extraction and test streams for RAR.
//!
//! rars extracts through callbacks: it walks the members in archive order
//! and asks for a writer for each one it should decode. ArcForge's
//! [`EntryStream`] asks for one entry at a time instead. A producer thread
//! bridges the two: it runs one controlled extraction over every entry the
//! caller announced in `preflight_entries`, from the first wanted member on,
//! and sends each member's bytes through a bounded channel. `copy_entry`
//! takes the bytes of the entry it was asked for.
//!
//! A solid archive is therefore decoded once from its start for a whole
//! selection, as RAR itself extracts it. Members between the wanted ones are
//! decoded and discarded in a solid archive, counted as they are decoded,
//! and skipped without reading in a non-solid one. An entry asked for out
//! of archive order, or asked for again, starts a new producer from the
//! start: correct, and as fast as the format allows, which for a solid
//! archive means decoding the members before it again.
//!
//! A producer that is no longer wanted is canceled and left to end by
//! itself, never waited for: it may be blocked in a read of the archive
//! that nothing here can wake. It ends at its next write or check and then
//! drops its handle of the archive and its decoder state; it holds no
//! temporary file.

use std::collections::BTreeSet;
use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rars::{ArchiveReadOptions, ExtractionDecision, ExtractionErrorAction, ReadCancellation};

use super::super::registry::EntryStream;
use super::super::{
    ArchiveError, ArchivePassword, CancellationToken, DownloadMark, EntryId, StreamLimits,
    StreamProgress, StreamTotals, StreamedEntry,
};
use super::{DICTIONARY_MAX, MemberKind, RarSession, has_data, map_error, member_kind, volumes};

/// Bytes a member's writer collects before it sends them on.
const CHUNK_BYTES: usize = 256 * 1024;
/// Chunks in flight between the decoder and the caller's sink.
const CHANNEL_CHUNKS: usize = 8;
/// How often a wait for the producer checks cancellation and reports
/// progress, so decoding that is discarded, such as the members before an
/// entry in a solid archive, can be canceled at once.
const WAIT_SLICE: Duration = Duration::from_millis(20);

enum Message {
    Data(usize, Vec<u8>),
    /// The member's checksum passed and all its bytes were sent.
    Done(usize),
    /// The member failed on its own data; the producer goes on.
    Failed(usize, ArchiveError),
    /// The extraction ended, after every member it was asked for or with
    /// the error that stopped it.
    End(Result<(), ArchiveError>),
}

/// A member's writer: sends what rars decodes, and `Done` when rars flushes
/// it, which rars does once, after the checksum passed.
struct ChannelWriter {
    index: usize,
    buffer: Vec<u8>,
    sender: SyncSender<Message>,
    turns: Arc<Turns>,
}

impl ChannelWriter {
    fn send(&mut self, message: Message) -> io::Result<()> {
        self.sender
            .send(message)
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "the reader went away"))
    }
}

impl Write for ChannelWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.buffer.extend_from_slice(bytes);
        if self.buffer.len() >= CHUNK_BYTES {
            let chunk = std::mem::replace(&mut self.buffer, Vec::with_capacity(CHUNK_BYTES));
            self.send(Message::Data(self.index, chunk))?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.buffer.is_empty() {
            let chunk = std::mem::take(&mut self.buffer);
            self.send(Message::Data(self.index, chunk))?;
        }
        self.turns.done(self.index);
        self.send(Message::Done(self.index))
    }
}

/// Which members rars was given a writer for, and which of them passed their
/// checksum: what tells the member of an error from another one with the
/// same name.
struct Turns {
    members: Vec<AtomicU8>,
    /// One after the last member with a writer.
    opened: AtomicUsize,
    /// One after the last member that failed.
    failed: AtomicUsize,
}

impl Turns {
    const OPENED: u8 = 1;
    const DONE: u8 = 2;

    fn new(members: usize) -> Self {
        Self {
            members: std::iter::repeat_with(AtomicU8::default)
                .take(members)
                .collect(),
            opened: AtomicUsize::new(0),
            failed: AtomicUsize::new(0),
        }
    }

    fn set(&self, index: usize, state: u8) {
        if let Some(member) = self.members.get(index) {
            member.store(state, Ordering::Relaxed);
        }
    }

    fn open(&self, index: usize) {
        self.set(index, Self::OPENED);
        self.opened.fetch_max(index + 1, Ordering::Relaxed);
    }

    fn done(&self, index: usize) {
        self.set(index, Self::DONE);
    }

    /// The index in `members`, the listing, of `member`, which failed. rars
    /// raises these errors in archive order, but possibly after it has
    /// selected later members, so the search starts after the last failure
    /// and prefers a member that has a writer and no result yet.
    fn fail(&self, members: &[rars::ArchiveMember], member: &rars::ArchiveMember) -> usize {
        let from = self.failed.load(Ordering::Relaxed);
        let opened = self.opened.load(Ordering::Relaxed);
        let mut found = None;
        for (index, listed) in members.iter().enumerate().skip(from) {
            if found.is_some() && index >= opened {
                break;
            }
            if !is_listed_as(member, listed) {
                continue;
            }
            let state = self
                .members
                .get(index)
                .map_or(0, |state| state.load(Ordering::Relaxed));
            match state {
                Self::OPENED => {
                    found = Some(index);
                    break;
                }
                Self::DONE => {}
                _ => found = found.or(Some(index)),
            }
        }
        let index = found.unwrap_or(from);
        self.failed.store(index + 1, Ordering::Relaxed);
        index
    }
}

/// Whether `listed` is the listing's entry for `member` of an error. The
/// error of a member that is split between volumes has its first part, which
/// does not know the sizes and the checksums of the whole.
fn is_listed_as(member: &rars::ArchiveMember, listed: &rars::ArchiveMember) -> bool {
    listed == member
        || (member.meta.is_split_after
            && listed.meta.name == member.meta.name
            && listed.meta.is_directory == member.meta.is_directory)
}

/// Where rars writes a member of a solid archive that it decodes only for
/// the history of the members after it: the bytes are counted as they are
/// decoded, so a wait for a later entry shows them advancing, and dropped.
struct Discarded {
    index: usize,
    turns: Arc<Turns>,
    decoded: Arc<AtomicU64>,
    /// A test's stall, which the first write waits in.
    #[cfg(test)]
    stall: Option<Arc<test_hooks::Stall>>,
}

impl Write for Discarded {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        #[cfg(test)]
        if let Some(stall) = self.stall.take() {
            stall.hold();
        }
        self.decoded
            .fetch_add(bytes.len() as u64, Ordering::Relaxed);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.turns.done(self.index);
        Ok(())
    }
}

/// One controlled extraction on its own thread.
struct Producer {
    receiver: Option<Receiver<Message>>,
    /// Observes the caller's token; cancelling it stops this producer only.
    own: ReadCancellation,
    /// Never joined; see the module's notes.
    thread: Option<JoinHandle<()>>,
    /// A test's stall, which takes the thread when this producer drops.
    #[cfg(test)]
    stall: Option<Arc<test_hooks::Stall>>,
    /// The last member index whose bytes or verdict arrived.
    position: Option<usize>,
    /// Whether a member failed, so that those after it in a solid archive
    /// may lack a part of their history.
    damaged: bool,
    /// The members this producer will deliver.
    wanted: BTreeSet<usize>,
    ended: bool,
    /// The password the thread decrypts with.
    password: Option<ArchivePassword>,
}

impl Producer {
    /// `discarded` counts the bytes of the members rars decodes only for
    /// the history of the wanted ones, as it decodes them.
    fn spawn(
        session: &RarSession,
        wanted: BTreeSet<usize>,
        cancel: &CancellationToken,
        discarded: Arc<AtomicU64>,
    ) -> Result<Self, ArchiveError> {
        #[cfg(test)]
        crate::archive::extraction::decode_passes::started();
        let solid = session.facts.solid;
        let archive = session.archive.clone();
        let volume_set = session.volumes.clone();
        let members = session.members.clone();
        // The thread holds its own handle to the session's password; the
        // bytes are not copied.
        let password = session.password();
        let used = password.as_ref().map(ArchivePassword::share);
        let last = wanted.last().copied().unwrap_or(0);
        let own = ReadCancellation::from_flag(cancel.shared_flag()).child();
        let token = own.clone();
        let set = wanted.clone();
        let (sender, receiver) = mpsc::sync_channel(CHANNEL_CHUNKS);
        #[cfg(test)]
        let stall = test_hooks::stall_for(&session.path);
        #[cfg(test)]
        let mut first_stall = stall.clone();
        let thread = thread::Builder::new()
            .name("rar-extract".into())
            .spawn(move || {
                let errors = sender.clone();
                let turns = Arc::new(Turns::new(members.len()));
                let on_error = |member: &rars::ArchiveMember, error: &rars::Error| {
                    let at = turns.fail(&members, member);
                    let failure = map_error(error, Some(at as EntryId));
                    if errors.send(Message::Failed(at, failure)).is_err() {
                        return Ok(ExtractionErrorAction::Abort);
                    }
                    Ok(ExtractionErrorAction::Continue)
                };
                // The handler in the read options, unlike a handler passed
                // with the selector, lets rars go on past a damaged member of
                // a solid archive with the solid state it has, as UnRAR does.
                let mut options = ArchiveReadOptions::new()
                    .with_cancellation(&token)
                    // Skipping a solid member means decoding it; the user
                    // started this work, sees its progress and can cancel it.
                    .with_solid_skip_budget(u64::MAX)
                    // The stream checked the window each wanted member
                    // needs, and in a solid archive the members before it.
                    .with_max_rar50_dictionary_bytes(DICTIONARY_MAX)
                    .with_member_error_handler(&on_error);
                options.password = password.as_ref().map(ArchivePassword::expose);
                if let Some(volume_set) = volume_set {
                    let wanted: BTreeSet<usize> = set
                        .iter()
                        .copied()
                        .filter(|&index| members.get(index).is_some_and(has_data))
                        .collect();
                    // rars decodes the files before them in a solid set
                    // anyway; asking for those too lets them be counted. A
                    // link's target is a few bytes and goes uncounted.
                    let mut walked = wanted.clone();
                    if solid {
                        let last = wanted.last().copied().unwrap_or(0);
                        walked.extend((0..last).filter(|&index| {
                            members
                                .get(index)
                                .is_some_and(|member| member_kind(member) == MemberKind::File)
                        }));
                    }
                    let current = std::cell::Cell::new(0usize);
                    let writer = |index: usize| {
                        turns.open(index);
                        ChannelWriter {
                            index,
                            buffer: Vec::new(),
                            sender: sender.clone(),
                            turns: Arc::clone(&turns),
                        }
                    };
                    let result = volumes::walk_set(
                        &volume_set,
                        &members,
                        &walked,
                        options,
                        &mut |index| {
                            current.set(index);
                            if wanted.contains(&index) {
                                return Ok(Box::new(writer(index)));
                            }
                            turns.open(index);
                            Ok(Box::new(Discarded {
                                index,
                                turns: Arc::clone(&turns),
                                decoded: Arc::clone(&discarded),
                                #[cfg(test)]
                                stall: first_stall.take(),
                            }))
                        },
                        &mut |index, target| {
                            current.set(index);
                            let mut out = writer(index);
                            out.write_all(target)?;
                            out.flush()?;
                            Ok(())
                        },
                    );
                    let at = current.get();
                    let result = result.map_err(|error| map_error(&error, Some(at as EntryId)));
                    let _ = errors.send(Message::End(result));
                    return;
                }
                let mut next = 0usize;
                let current = std::cell::Cell::new(0usize);
                let result = archive.extract_with_control(options, |member| {
                    let index = next;
                    next += 1;
                    current.set(index);
                    if index > last {
                        return Ok(ExtractionDecision::Stop);
                    }
                    if members.get(index).map(|listed| &listed.meta.name) != Some(&member.meta.name)
                    {
                        return Err(rars::Error::InvalidHeader(
                            "member order differs from the opened listing",
                        ));
                    }
                    if set.contains(&index) && has_data(member) {
                        turns.open(index);
                        Ok(ExtractionDecision::Extract(Box::new(ChannelWriter {
                            index,
                            buffer: Vec::new(),
                            sender: sender.clone(),
                            turns: Arc::clone(&turns),
                        })))
                    } else if solid && has_data(member) {
                        // rars decodes it for the history of the members
                        // after it, as it would to skip it, into a writer
                        // that counts its bytes.
                        turns.open(index);
                        Ok(ExtractionDecision::Extract(Box::new(Discarded {
                            index,
                            turns: Arc::clone(&turns),
                            decoded: Arc::clone(&discarded),
                            #[cfg(test)]
                            stall: first_stall.take(),
                        })))
                    } else {
                        Ok(ExtractionDecision::Skip)
                    }
                });
                let at = current.get();
                let result = result
                    .map(|_| ())
                    .map_err(|error| map_error(&error, Some(at as EntryId)));
                let _ = errors.send(Message::End(result));
            })
            .map_err(|error| ArchiveError::Io(error.to_string()))?;
        Ok(Self {
            receiver: Some(receiver),
            own,
            thread: Some(thread),
            #[cfg(test)]
            stall,
            position: None,
            damaged: false,
            wanted,
            ended: false,
            password: used,
        })
    }

    /// The next message. While the producer works on something else, such
    /// as decoding the members before the wanted one, `waiting` runs every
    /// [`WAIT_SLICE`] to check cancellation and report progress.
    fn receive(
        &mut self,
        waiting: &mut dyn FnMut() -> Result<(), ArchiveError>,
    ) -> Result<Option<Message>, ArchiveError> {
        let Some(receiver) = self.receiver.as_ref() else {
            return Ok(None);
        };
        let message = loop {
            match receiver.recv_timeout(WAIT_SLICE) {
                Ok(message) => break message,
                Err(mpsc::RecvTimeoutError::Timeout) => waiting()?,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
            }
        };
        match message {
            Message::End(_) => self.ended = true,
            Message::Failed(..) => self.damaged = true,
            Message::Data(..) | Message::Done(_) => {}
        }
        Ok(Some(message))
    }

    /// Whether this producer can still deliver `index`.
    fn can_deliver(&self, index: usize) -> bool {
        !self.ended
            && self.wanted.contains(&index)
            && self.position.is_none_or(|position| index > position)
    }
}

impl Drop for Producer {
    fn drop(&mut self) {
        self.own.cancel();
        // Dropping the receiver fails the producer's next send, so a writer
        // blocked on a full channel returns at once.
        self.receiver.take();
        // The thread is not joined: a canceled read returns now, and the
        // thread ends at its next write or check, even when it is blocked
        // in a read of the archive.
        let thread = self.thread.take();
        #[cfg(test)]
        if let Some(stall) = &self.stall {
            stall.left_running(thread);
            return;
        }
        drop(thread);
    }
}

pub(in crate::archive) struct RarEntries<'a> {
    session: &'a RarSession,
    limits: StreamLimits,
    cancel: CancellationToken,
    started: Instant,
    totals: StreamTotals,
    failure: Option<ArchiveError>,
    /// The entries announced by `preflight_entries`, not yet delivered.
    pending: BTreeSet<usize>,
    /// The most that the members whose data the caller said it will read
    /// without announcing them need (`will_read`), as Test and Hash do.
    will_need: u64,
    producer: Option<Producer>,
    /// Whether the last entry failed on its own data, so the stream may
    /// go on with others.
    resumable: bool,
    /// The session's read count when the stream began.
    read_before: u64,
    /// Bytes decoded only to reach wanted entries, by every producer of
    /// this stream.
    discarded: Arc<AtomicU64>,
    /// The `discarded` count this stream last reported. It is kept across
    /// entries, so the first report happens even when the producer counted
    /// the members before an entry before `pump` began to wait for it.
    reported_discarded: u64,
}

impl<'a> RarEntries<'a> {
    pub(super) fn new(
        session: &'a RarSession,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Self {
        Self {
            session,
            limits: limits.clone(),
            cancel: cancel.clone(),
            started: Instant::now(),
            totals: StreamTotals::default(),
            failure: None,
            pending: BTreeSet::new(),
            will_need: 0,
            producer: None,
            resumable: false,
            read_before: session.read.load(Ordering::Relaxed),
            discarded: Arc::new(AtomicU64::new(0)),
            reported_discarded: 0,
        }
    }

    /// Archive bytes rars has read for this stream, decoding skipped solid
    /// data included.
    fn bytes_read(&self) -> u64 {
        self.session
            .read
            .load(Ordering::Relaxed)
            .saturating_sub(self.read_before)
    }

    fn check(&self) -> Result<(), ArchiveError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        self.cancel.check()?;
        if self.started.elapsed() >= self.limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded("extraction time".into()));
        }
        if self.bytes_read() > self.limits.max_read_bytes {
            return Err(ArchiveError::LimitExceeded("archive bytes read".into()));
        }
        Ok(())
    }

    fn poison<T>(&mut self, result: Result<T, ArchiveError>) -> Result<T, ArchiveError> {
        if let Err(error) = &result {
            self.failure = Some(error.clone());
            self.producer = None;
        }
        result
    }

    /// Keep a producer that will deliver `index`: the running one, or a new
    /// one for `index` and every announced entry after it. When `index` was
    /// not announced, as in Test and Hash, which ask for entries one by one
    /// in archive order, the new producer reads every later file as well,
    /// so a solid archive is decoded once rather than from its start for
    /// each entry. The bounded channel keeps it at most a few chunks ahead
    /// of the caller, and it stops when the stream ends.
    fn ensure_producer(&mut self, index: usize) -> Result<(), ArchiveError> {
        if self
            .producer
            .as_ref()
            .is_none_or(|producer| !producer.can_deliver(index))
        {
            // Cancel the old producer before the new one reads the source.
            self.producer = None;
            let mut wanted: BTreeSet<usize> = if self.pending.contains(&index) {
                self.pending.range(index..).copied().collect()
            } else {
                // A later file that cannot be read, such as one whose
                // dictionary is past RAR 7's or whose window needs more
                // memory than the stream may take, would stop the producer
                // for the others. In a solid archive every file after such
                // a window needs at least as much, so none is decoded.
                (index..self.session.members.len())
                    .filter(|&later| {
                        has_data(&self.session.members[later])
                            && self.session.check_readable(later as EntryId).is_ok()
                            && self
                                .session
                                .check_memory(later, self.limits.decoder_memory)
                                .is_ok()
                    })
                    .collect()
            };
            wanted.insert(index);
            // The producer reads through the handle the archive was opened
            // with; the path must still name that file.
            self.session.reopen()?;
            self.producer = Some(Producer::spawn(
                self.session,
                wanted,
                &self.cancel,
                Arc::clone(&self.discarded),
            )?);
        }
        Ok(())
    }

    fn read(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.resumable = false;
        self.check()?;
        // Refusing one entry, such as a link or an encrypted file, leaves
        // the producer as it was.
        let member = self.session.check_readable(entry).inspect_err(|_| {
            self.resumable = true;
        })?;
        let size = member.meta.unpacked_size;
        if self.totals.entries >= self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("streamed entry count".into()));
        }
        if size > self.limits.max_entry_bytes {
            return Err(ArchiveError::LimitExceeded(
                "per-entry streamed output bytes".into(),
            ));
        }
        if self
            .totals
            .bytes_written
            .checked_add(size)
            .is_none_or(|total| total > self.limits.max_total_bytes)
        {
            return Err(ArchiveError::LimitExceeded(
                "cumulative streamed output bytes".into(),
            ));
        }
        // A hard link or copy reads the file it names.
        let index = self.session.data_index(entry)?;
        // A window past what the work may take stops it, with the amount,
        // before anything of the entry is decoded. When the caller said
        // which members it will read without announcing them, as Test and
        // Hash do, the amount is the most that this file and any of those
        // need: in a solid stream each later file needs more, and a hard
        // link or copy may read an earlier file's data, so a refusal for
        // this file alone would be followed by another. The members read
        // already passed the same check.
        let needed = self.session.window_need(index).max(self.will_need);
        super::check_window(needed, self.limits.decoder_memory)?;
        self.ensure_producer(index)?;
        #[cfg(test)]
        test_hooks::let_the_producer_count_ahead(&self.discarded);
        let mut producer = self.producer.take().expect("a producer was just set");
        let pumped = pump(
            &mut producer,
            Wanted {
                index,
                entry,
                size,
                before: self.totals.bytes_written,
                deadline: self.started.checked_add(self.limits.operation_timeout),
                read: Arc::clone(&self.session.read),
                read_limit: self.read_before.saturating_add(self.limits.max_read_bytes),
                discarded: Arc::clone(&self.discarded),
            },
            &self.cancel,
            &mut self.reported_discarded,
            sink,
            progress,
        );
        // Nothing says that a member without a checksum is right when the
        // decoder went past damage to reach it.
        let verdict = match pumped.verdict {
            Verdict::Verified
                if producer.damaged
                    && !super::data_is_checked(member)
                    && self.session.reads_in_order() =>
            {
                Verdict::EntryFailed(super::after_damage(entry))
            }
            verdict => verdict,
        };
        self.producer = Some(producer);
        self.totals.bytes_written = self.totals.bytes_written.saturating_add(pumped.written);
        match verdict {
            Verdict::Verified => {
                self.pending.remove(&index);
                self.totals.entries += 1;
                if let Some(producer) = &self.producer {
                    self.session
                        .password_proven(index, producer.password.as_ref());
                }
                Ok(StreamedEntry {
                    entry_id: entry,
                    bytes_written: pumped.written,
                    // rars accepts a RAR 5 member with no checksum, or one
                    // of a kind it does not know, without checking it.
                    crc32_verified: super::data_is_checked(member),
                })
            }
            Verdict::EntryFailed(error) => {
                self.pending.remove(&index);
                self.resumable = true;
                Err(self.session.password_failure(error))
            }
            Verdict::Fatal(error) => Err(self.session.password_failure(error)),
        }
    }
}

/// The entry `pump` waits for.
struct Wanted {
    index: usize,
    entry: EntryId,
    size: u64,
    /// Bytes the stream wrote before this entry, for progress.
    before: u64,
    deadline: Option<Instant>,
    /// The session's read count, and the count at which reading must stop.
    read: Arc<AtomicU64>,
    read_limit: u64,
    /// Bytes decoded only to reach wanted entries.
    discarded: Arc<AtomicU64>,
}

enum Verdict {
    Verified,
    /// The entry's own data failed; other entries can still be read.
    EntryFailed(ArchiveError),
    Fatal(ArchiveError),
}

struct Pumped {
    written: u64,
    verdict: Verdict,
}

/// Copy the wanted entry's bytes from the producer into `sink`. `reported`
/// is the `discarded` count the stream last reported.
fn pump(
    producer: &mut Producer,
    wanted: Wanted,
    cancel: &CancellationToken,
    reported: &mut u64,
    sink: &mut dyn Write,
    progress: &mut dyn FnMut(StreamProgress),
) -> Pumped {
    let Wanted {
        index,
        entry,
        size,
        before,
        deadline,
        read,
        read_limit,
        discarded,
    } = wanted;
    let mut written = 0u64;
    let fatal = |written, error| Pumped {
        written,
        verdict: Verdict::Fatal(error),
    };
    let limits = || -> Result<(), ArchiveError> {
        cancel.check()?;
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return Err(ArchiveError::LimitExceeded("extraction time".into()));
        }
        if read.load(Ordering::Relaxed) > read_limit {
            return Err(ArchiveError::LimitExceeded("archive bytes read".into()));
        }
        Ok(())
    };
    let report = |discarded: u64, written: u64, progress: &mut dyn FnMut(StreamProgress)| {
        progress(StreamProgress {
            entry_id: entry,
            bytes_discarded: discarded,
            entry_bytes_written: written,
            total_bytes_written: before.saturating_add(written),
            entry_size: size,
        });
    };
    // Report the members decoded to reach the entry when their count grew
    // since the stream last reported it.
    let catch_up = |written: u64, reported: &mut u64, progress: &mut dyn FnMut(StreamProgress)| {
        let now = discarded.load(Ordering::Relaxed);
        if now != *reported {
            *reported = now;
            report(now, written, progress);
        }
    };
    loop {
        // While rars decodes the members before the entry, the wait checks
        // cancellation and reports how far it got; there is no cap on it.
        let mut waiting = || -> Result<(), ArchiveError> {
            cancel.check()?;
            catch_up(written, reported, progress);
            Ok(())
        };
        let message = match producer.receive(&mut waiting) {
            Ok(Some(message)) => message,
            Ok(None) => {
                return fatal(
                    written,
                    ArchiveError::Io("the RAR reader stopped without a result".into()),
                );
            }
            Err(error) => return fatal(written, error),
        };
        // A message that was already waiting skips the wait, so the members
        // decoded before it are reported here, before its own bytes.
        catch_up(written, reported, progress);
        match message {
            Message::Data(at, chunk) if at == index => {
                if let Err(error) = limits() {
                    return fatal(written, error);
                }
                if written.saturating_add(chunk.len() as u64) > size {
                    return Pumped {
                        written,
                        verdict: Verdict::EntryFailed(ArchiveError::InvalidArchive(format!(
                            "entry {entry} decodes to more than its recorded {size} bytes"
                        ))),
                    };
                }
                if let Err(error) = sink.write_all(&chunk) {
                    return fatal(written, error.into());
                }
                written += chunk.len() as u64;
                *reported = discarded.load(Ordering::Relaxed);
                report(*reported, written, progress);
            }
            Message::Done(at) if at == index => {
                producer.position = Some(at);
                if written != size {
                    return Pumped {
                        written,
                        verdict: Verdict::EntryFailed(ArchiveError::InvalidArchive(format!(
                            "entry {entry} decoded to {written} bytes instead of {size}"
                        ))),
                    };
                }
                return Pumped {
                    written,
                    verdict: Verdict::Verified,
                };
            }
            Message::Failed(at, error) if at == index => {
                producer.position = Some(at);
                let verdict = match error {
                    ArchiveError::Cancelled
                    | ArchiveError::LimitExceeded(_)
                    | ArchiveError::SourceChanged
                    | ArchiveError::Io(_) => Verdict::Fatal(error),
                    error => Verdict::EntryFailed(error),
                };
                return Pumped { written, verdict };
            }
            Message::Data(at, _) | Message::Done(at) | Message::Failed(at, _) => {
                producer.position = Some(at);
            }
            Message::End(Ok(())) => {
                return fatal(
                    written,
                    ArchiveError::InvalidArchive(format!(
                        "entry {entry} was not found while reading the archive"
                    )),
                );
            }
            Message::End(Err(error)) => return fatal(written, error),
        }
    }
}

impl EntryStream for RarEntries<'_> {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        let result = (|| {
            self.check()?;
            // The most window an announced file needs, in a solid archive
            // with the files before it.
            let mut needed = None;
            for entry in entries {
                let member = self.session.member(entry)?;
                // A RAR 5 link has no data: its target is in its header.
                if member.meta.is_directory
                    || matches!(member_kind(member), MemberKind::Link { header: true, .. })
                {
                    continue;
                }
                self.session.check_readable(entry)?;
                // A hard link or copy reads the file it names. When the
                // extraction also writes that file, it links or copies the
                // written file, so the data is decoded once.
                let index = self.session.data_index(entry)?;
                needed = needed.max(Some(self.session.window_need(index)));
                self.pending.insert(index);
            }
            // Checked once, before the caller creates anything, so a
            // refusal names what the whole extraction needs: agreeing to it
            // lets every file be read without asking again.
            if let Some(needed) = needed {
                super::check_window(needed, self.limits.decoder_memory)?;
            }
            self.session.check_unchanged()?;
            self.session.reopen().map(drop)
        })();
        self.poison(result)
    }

    /// Keeps the most that the members whose data the producer reads for
    /// these entries need: a file it can read, within the stream's bound
    /// for one entry. Computed once, so each read checks it at no cost.
    fn will_read(&mut self, entries: &mut dyn Iterator<Item = EntryId>) {
        self.will_need = entries
            .filter(|&entry| {
                self.session
                    .check_readable(entry)
                    .is_ok_and(|member| member.meta.unpacked_size <= self.limits.max_entry_bytes)
            })
            .filter_map(|entry| self.session.data_index(entry).ok())
            .filter(|&index| self.session.members.get(index).is_some_and(has_data))
            .map(|index| self.session.window_need(index))
            .max()
            .unwrap_or(0);
    }

    fn copy_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        if member_kind(self.session.member(entry)?) == MemberKind::Directory {
            // A folder is only its header, whose CRC was checked when the
            // archive was opened.
            self.check()?;
            return Ok(StreamedEntry {
                entry_id: entry,
                bytes_written: 0,
                crc32_verified: true,
            });
        }
        let result = self.read(entry, sink, progress);
        if result.is_err() && !self.resumable {
            return self.poison(result);
        }
        result
    }

    fn verify_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        let member = self.session.member(entry)?;
        if let MemberKind::Link {
            target,
            header: true,
            ..
        } = member_kind(member)
        {
            // A RAR 5 link has no data and no checksum of its own: its
            // target is in its header, whose CRC32 was checked when the
            // archive was opened (a header that fails it is not listed).
            self.check()?;
            sink.write_all(&target)?;
            return Ok(StreamedEntry {
                entry_id: entry,
                bytes_written: target.len() as u64,
                crc32_verified: true,
            });
        }
        self.copy_entry(entry, sink, progress)
    }

    fn resume_after_entry_error(&mut self) -> bool {
        if self.resumable && self.failure.is_none() {
            self.resumable = false;
            true
        } else {
            false
        }
    }

    fn totals(&self) -> StreamTotals {
        StreamTotals {
            bytes_read: self.bytes_read(),
            bytes_discarded: self.discarded.load(Ordering::Relaxed),
            ..self.totals
        }
    }

    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        let file = self.session.file.handle();
        Ok(DownloadMark::read(&file, &self.session.path)?)
    }

    fn finish(mut self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        self.producer = None;
        self.check()?;
        self.session.check_unchanged()?;
        self.session.reopen()?;
        Ok(self.totals())
    }
}

/// A test sets this on its thread to start waiting for an entry only once
/// the producer has counted the members before it, as happens on a loaded
/// machine when the decoder runs ahead of the caller.
#[cfg(test)]
pub(in crate::archive) mod test_hooks {
    use std::cell::Cell;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Condvar, Mutex, PoisonError};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    thread_local! {
        static AHEAD: Cell<bool> = const { Cell::new(false) };
    }

    /// While it is held, `read` on this thread waits for the producer.
    pub(in crate::archive) struct ProducerAhead(());

    pub(in crate::archive) fn producer_ahead() -> ProducerAhead {
        AHEAD.set(true);
        ProducerAhead(())
    }

    impl Drop for ProducerAhead {
        fn drop(&mut self) {
            AHEAD.set(false);
        }
    }

    /// The next producer of the archive at a path stops in its first write
    /// of a member it decodes only for the history, as in a read of a
    /// stalled share, and stays there without looking at Cancel until the
    /// test releases it. When it drops, its thread is kept here.
    #[derive(Default)]
    pub(in crate::archive) struct Stall {
        state: Mutex<StallState>,
        changed: Condvar,
    }

    #[derive(Default)]
    struct StallState {
        stalled: bool,
        released: bool,
        thread: Option<JoinHandle<()>>,
    }

    static STALLS: Mutex<Vec<(PathBuf, Arc<Stall>)>> = Mutex::new(Vec::new());

    /// Stall the next producer of the archive at `path`.
    pub(in crate::archive) fn stall_producer(path: &Path) -> Arc<Stall> {
        let stall = Arc::new(Stall::default());
        let mut stalls = STALLS.lock().unwrap_or_else(PoisonError::into_inner);
        stalls.retain(|(armed, _)| armed != path);
        stalls.push((path.to_path_buf(), Arc::clone(&stall)));
        stall
    }

    pub(super) fn stall_for(path: &Path) -> Option<Arc<Stall>> {
        let mut stalls = STALLS.lock().unwrap_or_else(PoisonError::into_inner);
        let index = stalls.iter().position(|(armed, _)| armed == path)?;
        Some(stalls.swap_remove(index).1)
    }

    impl Stall {
        fn state(&self) -> std::sync::MutexGuard<'_, StallState> {
            self.state.lock().unwrap_or_else(PoisonError::into_inner)
        }

        pub(super) fn hold(&self) {
            let mut state = self.state();
            state.stalled = true;
            self.changed.notify_all();
            drop(
                self.changed
                    .wait_while(state, |state| !state.released)
                    .unwrap_or_else(PoisonError::into_inner),
            );
        }

        pub(super) fn left_running(&self, thread: Option<JoinHandle<()>>) {
            self.state().thread = thread;
        }

        /// Wait up to `limit` for the producer to stop; whether it did.
        pub(in crate::archive) fn wait_stalled(&self, limit: Duration) -> bool {
            let (state, _) = self
                .changed
                .wait_timeout_while(self.state(), limit, |state| !state.stalled)
                .unwrap_or_else(PoisonError::into_inner);
            state.stalled
        }

        pub(in crate::archive) fn release(&self) {
            self.state().released = true;
            self.changed.notify_all();
        }

        /// The producer's thread, once the producer dropped.
        pub(in crate::archive) fn take_thread(&self) -> Option<JoinHandle<()>> {
            self.state().thread.take()
        }
    }

    pub(super) fn let_the_producer_count_ahead(discarded: &AtomicU64) {
        if !AHEAD.get() {
            return;
        }
        let deadline = Instant::now() + Duration::from_secs(120);
        while discarded.load(Ordering::Relaxed) == 0 {
            assert!(
                Instant::now() < deadline,
                "the producer counted nothing before the entry"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
