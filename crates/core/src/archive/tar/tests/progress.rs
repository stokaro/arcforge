//! Progress and Cancel while a compressed TAR is listed (#544): a huge
//! member is passed in steps that report how far the source is, and a
//! listing whose decoder waits on a stalled read returns when canceled,
//! without waiting for that read.

use std::cell::RefCell;
use std::fs;
use std::io::{self, Read, Write};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::super::super::source::SourceFile;
use super::super::super::stream::StreamFormat;
use super::super::super::{
    ArchiveError, ArchiveLimits, CancellationToken, FilenamePolicy, OpenPhase, OpenProgress,
    OpenProgressSink, open_archive_with_progress,
};
use super::super::input::{PipeInput, ReadBudget};
use super::super::parse::{self, WalkBudget};
use super::fixtures::{Folder, Magic, Raw};

/// Gzip without compression, so the compressed file is as large as the TAR
/// and its position moves with the member being passed.
pub(super) fn gzip_stored(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::none());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

/// A TAR of one member of `size` bytes and a small one after it.
pub(super) fn one_huge_member(size: usize) -> Vec<u8> {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "huge.bin", &vec![0x5a; size]);
    raw.file(Magic::Ustar, "after.txt", b"after the huge member\n");
    raw.end()
}

pub(super) fn many_small_members(count: usize) -> Vec<u8> {
    let mut raw = Raw::default();
    for index in 0..count {
        raw.file(
            Magic::Ustar,
            &format!("small/file-{index:06}.txt"),
            format!("{index}\n").as_bytes(),
        );
    }
    raw.end()
}

pub(super) fn budget(cancel: &CancellationToken, deadline: Option<Instant>) -> ReadBudget {
    ReadBudget {
        max_read: u64::MAX,
        read_limit: "test input bytes".into(),
        deadline,
        time_limit: "test listing time".into(),
        cancel: cancel.clone(),
        memory: crate::archive::DecoderMemory::Available,
        recorded_size: None,
    }
}

pub(super) fn unlimited() -> WalkBudget {
    WalkBudget {
        max_metadata: u64::MAX,
        max_members: u64::MAX,
    }
}

/// What a [`StalledReader`] is doing, shared with the test.
#[derive(Default)]
pub(super) struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

#[derive(Default)]
struct GateState {
    /// A read is blocked at the stall point.
    stalled: bool,
    released: bool,
    /// The decoder ended and dropped the reader: no more I/O.
    dropped: bool,
}

impl Gate {
    fn update(&self, change: impl FnOnce(&mut GateState)) {
        change(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner));
        self.changed.notify_all();
    }

    /// Wait up to `limit` for `done`; whether it came.
    fn wait(&self, limit: Duration, done: impl Fn(&GateState) -> bool) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let (state, _) = self
            .changed
            .wait_timeout_while(state, limit, |state| !done(state))
            .unwrap_or_else(PoisonError::into_inner);
        done(&state)
    }

    pub(super) fn wait_stalled(&self, limit: Duration) -> bool {
        self.wait(limit, |state| state.stalled)
    }

    pub(super) fn wait_dropped(&self, limit: Duration) -> bool {
        self.wait(limit, |state| state.dropped)
    }

    pub(super) fn is_stalled(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.stalled && !state.released && !state.dropped
    }

    pub(super) fn release(&self) {
        self.update(|state| state.released = true);
    }
}

/// A compressed source that waits inside a read after delivering `stall_at`
/// bytes. Cancellation is invisible to the read until the test releases it.
pub(super) struct StalledReader<R = io::Cursor<Vec<u8>>> {
    reader: R,
    position: usize,
    stall: Option<(usize, Arc<Gate>)>,
}

impl StalledReader {
    pub(super) fn new(bytes: Vec<u8>, stall_at: usize) -> (Self, Arc<Gate>) {
        let gate = Arc::new(Gate::default());
        let reader = Self {
            reader: io::Cursor::new(bytes),
            position: 0,
            stall: Some((stall_at, Arc::clone(&gate))),
        };
        (reader, gate)
    }
}

impl<R: Read> Read for StalledReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let Some((stall_at, gate)) = &self.stall else {
            return self.reader.read(buffer);
        };
        let limit = if self.position < *stall_at {
            buffer.len().min(stall_at - self.position)
        } else {
            gate.update(|state| state.stalled = true);
            let state = gate.state.lock().unwrap_or_else(PoisonError::into_inner);
            drop(
                gate.changed
                    .wait_while(state, |state| !state.released)
                    .unwrap_or_else(PoisonError::into_inner),
            );
            buffer.len()
        };
        let count = self.reader.read(&mut buffer[..limit])?;
        self.position += count;
        Ok(count)
    }
}

impl<R> Drop for StalledReader<R> {
    fn drop(&mut self) {
        if let Some((_, gate)) = &self.stall {
            gate.update(|state| state.dropped = true);
        }
    }
}

thread_local! {
    static NEXT_FILE_STALL: RefCell<Option<(usize, Arc<Gate>)>> = const { RefCell::new(None) };
}

/// The probe gates the next decoder started on its own preparation thread.
/// The provider still opens and verifies the regular file before handing it over.
pub(in crate::archive::tar) fn observe_file_reads(file: SourceFile) -> impl Read + Send + 'static {
    StalledReader {
        reader: file,
        position: 0,
        stall: NEXT_FILE_STALL.take(),
    }
}

#[test]
fn a_huge_compressed_member_reports_the_source_while_it_is_passed() {
    let bytes = gzip_stored(&one_huge_member(24 * 1024 * 1024));
    let cancel = CancellationToken::new();
    let mut input = PipeInput::spawn_reader(
        io::Cursor::new(bytes.clone()),
        StreamFormat::Gzip,
        &budget(&cancel, None),
        None,
    )
    .unwrap();
    let mut reports = Vec::new();
    let mut decoded = Vec::new();
    let listing = parse::list(&mut input, unlimited(), true, &mut |at| {
        reports.push((at.source, at.members));
        decoded.push(at.tar);
    })
    .unwrap();
    assert_eq!(listing.members.len(), 2);
    // The decoded position moves with the source, apart from it.
    assert!(
        decoded.windows(2).all(|pair| pair[0] <= pair[1]),
        "{decoded:?}"
    );
    assert_eq!(
        decoded.last().copied(),
        Some(super::super::input::TarInput::position(&input))
    );
    // While the first member is passed nothing is complete, and the
    // compressed position moves through it.
    let during: Vec<u64> = reports
        .iter()
        .filter(|(_, members)| *members == 0)
        .map(|(bytes, _)| *bytes)
        .collect();
    assert!(
        during.len() >= 16,
        "{} reports inside the member",
        during.len()
    );
    assert!(
        during.windows(2).all(|pair| pair[0] <= pair[1]),
        "{during:?}"
    );
    assert!(during.first() < during.last(), "{during:?}");
    assert!(*during.last().unwrap() < bytes.len() as u64);
    assert_eq!(reports.last().copied(), Some((bytes.len() as u64, 2)));
}

#[test]
fn opening_a_huge_compressed_member_shows_reading_before_the_member_ends() {
    let bytes = gzip_stored(&one_huge_member(16 * 1024 * 1024));
    let folder = Folder::new();
    let path = folder.write("huge.tar.gz", &bytes);
    let samples: Arc<Mutex<Vec<OpenProgress>>> = Arc::default();
    let sink = {
        let samples = Arc::clone(&samples);
        OpenProgressSink::new(move |sample| samples.lock().unwrap().push(sample))
    };
    let snapshot = open_archive_with_progress(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
        None,
        &sink,
    )
    .unwrap();
    assert_eq!(snapshot.entries.len(), 2);
    let samples = samples.lock().unwrap();
    // The first report passes the sink at once: it comes from inside the
    // huge member, with the compressed bytes read so far of the file.
    let first = samples.first().copied().expect("the open reported");
    assert_eq!(first.phase, OpenPhase::Reading, "{samples:?}");
    assert_eq!(first.entries, 0, "{samples:?}");
    assert!(
        first.bytes > 0 && first.bytes < bytes.len() as u64,
        "{first:?}"
    );
    assert_eq!(first.total_bytes, Some(bytes.len() as u64));
}

/// A compressed TAR's open reports the TAR it decodes apart from the
/// compressed bytes it reads, with no total, as the stream does not record
/// its decoded size before its end (#564).
#[test]
fn opening_a_compressed_tar_reports_decoded_bytes_apart_from_the_file() {
    let tar = one_huge_member(8 * 1024 * 1024);
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&tar).unwrap();
    let bytes = encoder.finish().unwrap();
    let folder = Folder::new();
    let path = folder.write("huge.tar.gz", &bytes);
    let samples: Arc<Mutex<Vec<OpenProgress>>> = Arc::default();
    let sink = {
        let samples = Arc::clone(&samples);
        OpenProgressSink::every_report(move |sample| samples.lock().unwrap().push(sample))
    };
    open_archive_with_progress(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
        None,
        &sink,
    )
    .unwrap();
    let samples = samples.lock().unwrap();
    let reading: Vec<&OpenProgress> = samples
        .iter()
        .filter(|sample| sample.phase == OpenPhase::Reading)
        .collect();
    // Inside the huge member the decoded bytes go on in 1 MiB steps, far
    // past the few compressed bytes they come from.
    let inside: Vec<&&OpenProgress> = reading
        .iter()
        .filter(|sample| sample.entries == 0 && sample.decoded_bytes > 0)
        .collect();
    assert!(inside.len() >= 4, "{reading:?}");
    assert!(
        inside
            .iter()
            .any(|sample| sample.decoded_bytes > sample.bytes),
        "{inside:?}"
    );
    assert!(
        reading
            .windows(2)
            .all(|pair| pair[0].decoded_bytes <= pair[1].decoded_bytes),
        "{reading:?}"
    );
    assert!(
        reading
            .iter()
            .all(|sample| sample.total_decoded_bytes.is_none())
    );
    let last = reading.last().unwrap();
    assert_eq!(last.bytes, bytes.len() as u64);
    assert_eq!(last.decoded_bytes, tar.len() as u64);
}

/// A preview of the last member of a compressed TAR decodes everything
/// before it, and says so as it goes, before any byte of the member, of
/// the member's offset in the TAR (#564). An extraction of it reports the
/// same bytes as decoded to reach it.
#[test]
fn reaching_the_last_member_of_a_compressed_tar_reports_the_bytes_decoded() {
    use super::super::super::{
        StreamLimits, begin_stream, open_archive, preview_entry_payload_with_progress,
    };
    let tar = one_huge_member(8 * 1024 * 1024);
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&tar).unwrap();
    let folder = Folder::new();
    let path = folder.write("late.tar.gz", &encoder.finish().unwrap());
    let cancel = CancellationToken::new();
    let snapshot = open_archive(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &cancel,
    )
    .unwrap();
    let after = snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == "after.txt")
        .unwrap()
        .id;
    let contents = b"after the huge member\n";
    // The member's own header and the huge member before it.
    let offset = (512 + 8 * 1024 * 1024 + 512) as u64;
    let samples: Arc<Mutex<Vec<OpenProgress>>> = Arc::default();
    let sink = {
        let samples = Arc::clone(&samples);
        OpenProgressSink::every_report(move |sample| samples.lock().unwrap().push(sample))
    };
    let payload = preview_entry_payload_with_progress(
        &snapshot,
        after,
        &ArchiveLimits::user_started(),
        &cancel,
        &sink,
    )
    .unwrap();
    assert_eq!(payload.bytes.as_slice(), contents);
    let samples = samples.lock().unwrap();
    assert!(
        samples
            .iter()
            .all(|sample| sample.phase == OpenPhase::Copying
                && sample.total_bytes == Some(contents.len() as u64)
                && sample.total_decoded_bytes == Some(offset))
    );
    let first_read = samples
        .iter()
        .position(|sample| sample.bytes > 0)
        .expect("the member was read");
    let before = &samples[..first_read];
    assert!(before.len() >= 8, "{before:?}");
    assert!(before[0].decoded_bytes > 0 && before[0].decoded_bytes < offset);
    assert!(
        before
            .windows(2)
            .all(|pair| pair[0].decoded_bytes < pair[1].decoded_bytes),
        "{before:?}"
    );
    assert_eq!(before.last().unwrap().decoded_bytes, offset);
    let last = samples.last().unwrap();
    assert_eq!(
        (last.bytes, last.decoded_bytes),
        (contents.len() as u64, offset)
    );

    let mut stream = begin_stream(&snapshot, &StreamLimits::user_started(), &cancel).unwrap();
    let mut reports = Vec::new();
    let mut sink = Vec::new();
    stream
        .copy_entry(after, &mut sink, &mut |report| reports.push(report))
        .unwrap();
    assert_eq!(sink, contents);
    let first_written = reports
        .iter()
        .position(|report| report.entry_bytes_written > 0)
        .unwrap();
    assert!(first_written >= 8, "{reports:?}");
    assert!(reports[0].bytes_discarded > 0);
    assert_eq!(reports.last().unwrap().bytes_discarded, offset);
    assert_eq!(stream.finish().unwrap().bytes_discarded, offset);
}

#[test]
fn a_raw_tar_reports_reading_that_never_goes_back() {
    // Members passed with seeks: the position runs ahead of the bytes read.
    let mut raw = Raw::default();
    for index in 0..3 {
        raw.file(
            Magic::Ustar,
            &format!("part-{index}.bin"),
            &vec![0x33; 2 << 20],
        );
    }
    let bytes = raw.end();
    let folder = Folder::new();
    let path = folder.write("seeked.tar", &bytes);
    let samples: Arc<Mutex<Vec<OpenProgress>>> = Arc::default();
    let sink = {
        let samples = Arc::clone(&samples);
        OpenProgressSink::new(move |sample| samples.lock().unwrap().push(sample))
    };
    open_archive_with_progress(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
        None,
        &sink,
    )
    .unwrap();
    let samples = samples.lock().unwrap();
    let reading: Vec<u64> = samples
        .iter()
        .filter(|sample| sample.phase == OpenPhase::Reading)
        .map(|sample| sample.bytes)
        .collect();
    assert!(reading.len() >= 2, "{samples:?}");
    assert!(
        reading.windows(2).all(|pair| pair[0] <= pair[1]),
        "{reading:?}"
    );
    assert_eq!(reading.last().copied(), Some(bytes.len() as u64));
}

#[test]
fn a_listing_of_many_small_members_reports_as_members_are_found() {
    let count = 5000;
    // Compressed, the 5000 members take less than one decoder read of the
    // file, so only their count can bring reports before the end.
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&many_small_members(count)).unwrap();
    let bytes = encoder.finish().unwrap();
    assert!(bytes.len() < 64 * 1024, "{} compressed bytes", bytes.len());
    let cancel = CancellationToken::new();
    let mut input = PipeInput::spawn_reader(
        io::Cursor::new(bytes),
        StreamFormat::Gzip,
        &budget(&cancel, None),
        None,
    )
    .unwrap();
    let mut reports = Vec::new();
    parse::list(&mut input, unlimited(), true, &mut |at| {
        reports.push(at.members);
    })
    .unwrap();
    // At least one report for each thousand members, not one for each few
    // MiB of a file whose members are tiny.
    let before_end: Vec<u64> = reports
        .iter()
        .copied()
        .filter(|&members| members < count as u64)
        .collect();
    assert!(before_end.len() >= count / 1024, "{reports:?}");
    assert!(before_end.windows(2).all(|pair| pair[0] <= pair[1]));
}

/// List `reader`'s compressed TAR on a thread of its own and return the
/// channel its result and end time arrive on.
fn list_on_thread(
    reader: StalledReader,
    budget: &ReadBudget,
) -> mpsc::Receiver<(Result<(), ArchiveError>, Instant)> {
    let mut input = PipeInput::spawn_reader(reader, StreamFormat::Gzip, budget, None).unwrap();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let result = parse::list(&mut input, unlimited(), true, &mut |_| {}).map(|_| ());
        let ended = Instant::now();
        drop(input);
        let _ = sender.send((result, ended));
    });
    receiver
}

#[test]
fn cancel_ends_a_listing_whose_decoder_waits_on_a_stalled_read() {
    let bytes = gzip_stored(&one_huge_member(4 * 1024 * 1024));
    let (reader, gate) = StalledReader::new(bytes, 1024 * 1024);
    let cancel = CancellationToken::new();
    let done = list_on_thread(reader, &budget(&cancel, None));
    assert!(gate.wait_stalled(Duration::from_secs(60)), "no stall");
    let canceled = Instant::now();
    cancel.cancel();
    let outcome = done.recv_timeout(Duration::from_secs(10));
    let still_stalled = gate.is_stalled();
    // Let the stalled read return in any case, so the threads end.
    gate.release();
    let (result, ended) = outcome.expect("the listing waited for the stalled read");
    assert!(matches!(result, Err(ArchiveError::Cancelled)), "{result:?}");
    // It returned while the read was still blocked in the source...
    assert!(still_stalled);
    eprintln!("canceled listing returned after {:?}", ended - canceled);
    // ...and the decoder, once that read returns, ends and lets the source
    // go without anyone waiting for it.
    assert!(
        gate.wait_dropped(Duration::from_secs(30)),
        "the decoder kept the source"
    );
}

#[test]
fn a_stalled_read_ends_a_background_listing_at_its_deadline() {
    let bytes = gzip_stored(&one_huge_member(4 * 1024 * 1024));
    let (reader, gate) = StalledReader::new(bytes, 1024 * 1024);
    let deadline = Instant::now() + Duration::from_secs(2);
    let done = list_on_thread(reader, &budget(&CancellationToken::new(), Some(deadline)));
    // The decoder stalls well before the deadline, so only the reader's
    // own check can end the listing.
    assert!(gate.wait_stalled(Duration::from_secs(60)), "no stall");
    assert!(
        Instant::now() < deadline,
        "the stall came after the deadline"
    );
    let outcome = done.recv_timeout(Duration::from_secs(10));
    let still_stalled = gate.is_stalled();
    gate.release();
    let (result, _) = outcome.expect("the listing waited past its deadline");
    assert!(
        matches!(&result, Err(ArchiveError::LimitExceeded(limit)) if limit == "test listing time"),
        "{result:?}"
    );
    assert!(still_stalled);
    assert!(gate.wait_dropped(Duration::from_secs(30)));
}

/// Compressed bytes read `chunk` at a time, each read taking `delay`, as
/// from a slow disk or share.
struct Throttled {
    bytes: Vec<u8>,
    at: usize,
    chunk: usize,
    delay: Duration,
}

impl Read for Throttled {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        thread::sleep(self.delay);
        let count = buffer.len().min(self.chunk).min(self.bytes.len() - self.at);
        buffer[..count].copy_from_slice(&self.bytes[self.at..self.at + count]);
        self.at += count;
        Ok(count)
    }
}

/// List `bytes` from a throttled source through a sink, as an open does,
/// and print the row of what the sink passed on.
fn measure_throttled(scenario: &str, bytes: Vec<u8>, chunk: usize, delay: Duration) {
    use super::super::super::open_progress_measure::Probe;
    let total = bytes.len() as u64;
    let reader = Throttled {
        bytes,
        at: 0,
        chunk,
        delay,
    };
    let probe = Probe::start();
    let sink = probe.sink();
    let mut input = PipeInput::spawn_reader(
        reader,
        StreamFormat::Gzip,
        &budget(&CancellationToken::new(), None),
        None,
    )
    .unwrap();
    let result = parse::list(&mut input, unlimited(), true, &mut |at| {
        sink.report(
            OpenProgress {
                entries: at.members,
                ..OpenProgress::bytes(OpenPhase::Reading, at.source, Some(total))
            }
            .decoded(at.tar, None),
        );
    })
    .map(|listing| listing.members.len());
    let outcome = match &result {
        Ok(members) => format!("{members} members"),
        Err(error) => format!("error: {error}"),
    };
    println!("{}", probe.row(scenario, &outcome));
}

#[test]
#[ignore = "measurement: see open_progress_measure"]
fn measure_a_huge_member_from_a_slow_source() {
    // 64 KiB every 4 ms, about 16 MB/s: 64 MiB take about 4 s.
    let bytes = gzip_stored(&one_huge_member(64 * 1024 * 1024));
    measure_throttled(
        "tar.gz, one 64 MiB member, source at 16 MB/s",
        bytes,
        64 * 1024,
        Duration::from_millis(4),
    );
}

#[test]
#[ignore = "measurement: see open_progress_measure"]
fn measure_many_small_members_from_a_slow_source() {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&many_small_members(100_000)).unwrap();
    let bytes = encoder.finish().unwrap();
    let size = bytes.len();
    // 16 KiB every 20 ms, about 800 KB/s.
    measure_throttled(
        &format!(
            "tar.gz, 100000 small members ({} KiB compressed), source at 800 KB/s",
            size / 1024
        ),
        bytes,
        16 * 1024,
        Duration::from_millis(20),
    );
}

#[test]
#[ignore = "measurement: see open_progress_measure"]
fn measure_cancel_while_the_source_is_stalled() {
    use super::super::super::open_progress_measure::millis;
    let bytes = gzip_stored(&one_huge_member(4 * 1024 * 1024));
    let (reader, gate) = StalledReader::new(bytes, 1024 * 1024);
    let cancel = CancellationToken::new();
    let done = list_on_thread(reader, &budget(&cancel, None));
    assert!(gate.wait_stalled(Duration::from_secs(60)), "no stall");
    // The read stays blocked for 2 s after Cancel, as a share that answers
    // late would.
    let canceled = Instant::now();
    cancel.cancel();
    let outcome = done.recv_timeout(Duration::from_secs(2));
    gate.release();
    let released = Instant::now();
    let (latency, outcome) = match outcome {
        Ok((result, ended)) => (millis(ended - canceled), format!("{result:?}")),
        Err(_) => {
            let (result, ended) = done.recv().unwrap();
            (
                format!("{} (after the read returned)", millis(ended - canceled)),
                format!("{result:?}"),
            )
        }
    };
    assert!(gate.wait_dropped(Duration::from_secs(60)));
    let stopped = Instant::now() - released;
    println!(
        "CANCEL | tar.gz, decoder blocked in a read for 2 s after Cancel | stalled | {latency} | {outcome}; \
         decoder ended and closed the source {} after the read returned |",
        millis(stopped)
    );
}

#[test]
#[ignore = "isolated #545 measurement of the process's in-flight preview spool"]
fn canceled_tar_preview_removes_its_copy_before_a_blocked_read_returns() {
    use crate::archive::temporary::{process_session, use_process_root};
    use crate::archive::{PreviewRangeIntegrity, StreamLimits, prepare_entry_preview_range};

    struct ReleaseOnDrop(Arc<Gate>);

    impl Drop for ReleaseOnDrop {
        fn drop(&mut self) {
            self.0.release();
        }
    }

    let folder = Folder::new();
    use_process_root(folder.path("sessions"));
    let source_bytes = gzip_stored(&one_huge_member(4 * 1024 * 1024));
    let path = folder.write("Blocked read.tar.gz", &source_bytes);
    let archive = super::fixtures::open(&path).unwrap();
    let wanted = archive
        .entries
        .iter()
        .find(|e| e.name.display == "huge.bin")
        .unwrap()
        .id;
    let session = process_session().unwrap();
    let copies = || {
        fs::read_dir(session.path())
            .unwrap()
            .map(|entry| entry.unwrap().path().join("preview"))
            .filter(|file| file.is_file())
            .collect::<Vec<_>>()
    };
    let cancel = CancellationToken::new();
    let gate = Arc::new(Gate::default());
    let _release_on_drop = ReleaseOnDrop(Arc::clone(&gate));
    let (returned, result) = mpsc::channel();
    let preparing = {
        let archive = archive.clone();
        let cancel = cancel.clone();
        let gate = Arc::clone(&gate);
        thread::spawn(move || {
            NEXT_FILE_STALL.set(Some((1024 * 1024, gate)));
            let outcome = prepare_entry_preview_range(
                &archive,
                wanted,
                &StreamLimits::user_started(),
                &cancel,
                &OpenProgressSink::default(),
            );
            let _ = returned.send((Instant::now(), outcome));
        })
    };
    assert!(gate.wait_stalled(Duration::from_secs(5)));
    let paths = copies();
    assert_eq!(paths.len(), 1);
    let copy_directory = paths[0].parent().unwrap();
    let partial = fs::metadata(&paths[0]).unwrap().len();
    assert!((1..4 * 1024 * 1024).contains(&partial));

    let canceled = Instant::now();
    cancel.cancel();
    let (ended, outcome) = result.recv_timeout(Duration::from_secs(5)).unwrap();
    preparing.join().unwrap();
    assert!(
        matches!(outcome, Err(ArchiveError::Cancelled)),
        "{outcome:?}"
    );
    assert!(!copy_directory.exists());
    assert!(gate.is_stalled());

    let retry_started = Instant::now();
    let (returned, result) = mpsc::channel();
    let retrying = thread::spawn(move || {
        let outcome = prepare_entry_preview_range(
            &archive,
            wanted,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &OpenProgressSink::default(),
        );
        let _ = returned.send(outcome);
    });
    let retry = match result.recv_timeout(Duration::from_secs(5)) {
        Ok(result) => {
            retrying.join().unwrap();
            result.unwrap()
        }
        Err(error) => {
            // A retry that waits for the first decoder must fail the probe.
            // Release the reader so both workers have a chance to end.
            gate.release();
            if result.recv_timeout(Duration::from_secs(5)).is_ok() {
                retrying.join().unwrap();
            }
            panic!("retry did not return while the original decoder was stalled: {error}");
        }
    };
    let retry_cancel = CancellationToken::new();
    assert_eq!(retry.integrity(), PreviewRangeIntegrity::CompleteUnverified);
    assert_eq!(retry.size(), 4 * 1024 * 1024);
    let limits = ArchiveLimits::user_started();
    for offset in [0, retry.size() - 4096] {
        assert_eq!(
            retry.read(offset, &limits, &retry_cancel).unwrap().bytes,
            [0x5a; 4096]
        );
    }
    let paths = copies();
    assert_eq!(paths.len(), 1);
    drop(retry);
    assert!(!paths[0].parent().unwrap().exists());
    assert!(gate.is_stalled());
    let retry_elapsed = retry_started.elapsed();
    let released = Instant::now();
    gate.release();
    assert!(gate.wait_dropped(Duration::from_secs(5)));
    let released_elapsed = released.elapsed();
    assert_eq!(fs::read(path).unwrap(), source_bytes);
    println!(
        "{}",
        serde_json::json!({
            "bytes_written_when_blocked": partial,
            "cancel_until_copy_removed_us": ended.duration_since(canceled).as_micros(),
            "retry_and_cleanup_while_blocked_us": retry_elapsed.as_micros(),
            "release_until_reader_drop_observed_us": released_elapsed.as_micros(),
        })
    );
}
