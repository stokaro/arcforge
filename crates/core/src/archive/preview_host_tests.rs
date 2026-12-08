//! Preview host sources and request lifetimes (#94) against synthetic host
//! streams and the independent native-preview fixture.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use super::*;

fn fixture_bytes() -> Vec<u8> {
    let hex: String = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/native-preview.hex"
    ))
    .split_whitespace()
    .collect();
    hex.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

/// A host stream over owned bytes, with knobs for the failures a host can
/// show: short reads, errors, a length it cannot report, a change after a
/// number of reads, a pause in each read.
#[derive(Default)]
struct Synthetic {
    bytes: Vec<u8>,
    /// The length the stream reports, when not the bytes' own.
    claimed: Option<u64>,
    /// The most bytes one read returns.
    short: Option<usize>,
    fail_reads: bool,
    no_length: bool,
    /// The reads after which the stamp's modification time changes.
    change_after: Option<usize>,
    pause: Option<Duration>,
    reads: Arc<AtomicUsize>,
    largest_offset: Arc<std::sync::atomic::AtomicU64>,
    _dropped: DropFlag,
}

/// Set when the stream that holds it is dropped.
#[derive(Default)]
struct DropFlag(Arc<AtomicBool>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl HostReader for Synthetic {
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let reads = self.reads.fetch_add(1, Ordering::SeqCst) + 1;
        self.largest_offset.fetch_max(offset, Ordering::SeqCst);
        if let Some(pause) = self.pause {
            std::thread::sleep(pause);
        }
        if self.fail_reads {
            return Err(io::Error::other("the host refused the read"));
        }
        let _ = reads;
        let Some(rest) = usize::try_from(offset)
            .ok()
            .and_then(|start| self.bytes.get(start..))
        else {
            return Ok(0);
        };
        let count = rest
            .len()
            .min(buffer.len())
            .min(self.short.unwrap_or(usize::MAX));
        buffer[..count].copy_from_slice(&rest[..count]);
        Ok(count)
    }

    fn stamp(&mut self) -> io::Result<HostStamp> {
        if self.no_length {
            return Err(io::Error::other("the stream cannot seek"));
        }
        let changed = self
            .change_after
            .is_some_and(|after| self.reads.load(Ordering::SeqCst) >= after);
        Ok(HostStamp {
            len: self.claimed.unwrap_or(self.bytes.len() as u64),
            modified: Some(if changed { 2 } else { 1 }),
        })
    }
}

fn lent(reader: Synthetic) -> PreviewSource {
    PreviewSource::Lent(HostStream::new(Box::new(reader), "Vacation Photos.zip").unwrap())
}

fn load(source: PreviewSource) -> PreviewOutcome {
    let requests = PreviewRequests::new();
    let ticket = requests.begin();
    load_preview(source, &ticket, &PreviewLimits::default())
}

/// What a host shows of a model: each row's ID, label, depth and hidden
/// flag, in order, and the full and visible totals.
fn shape(model: &ArchivePreviewModel) -> Vec<String> {
    fn walk(
        model: &ArchivePreviewModel,
        parent: Option<usize>,
        depth: usize,
        out: &mut Vec<String>,
    ) {
        for (index, node) in model.children(parent, true) {
            out.push(format!(
                "{depth} {:?} {} hidden={} size={:?}",
                node.id,
                node.label,
                node.hidden,
                node.record.as_ref().and_then(|record| record.original_size)
            ));
            walk(model, Some(index), depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(model, None, 0, &mut out);
    out.push(format!("{:?}", model.summary(true).archive));
    out.push(format!("{:?}", model.summary(false).visible));
    out
}

#[test]
fn a_lent_stream_previews_the_same_hierarchy_as_the_file() {
    let bytes = fixture_bytes();
    let file = TempArchive::new(&bytes);
    let from_path = load(PreviewSource::Path(file.path.clone()));
    let dropped = Arc::new(AtomicBool::new(false));
    let from_stream = load(lent(Synthetic {
        bytes: bytes.clone(),
        _dropped: DropFlag(Arc::clone(&dropped)),
        ..Synthetic::default()
    }));
    assert_eq!(from_path.model.state, PreviewState::Complete);
    assert_eq!(from_stream.model.state, PreviewState::Complete);
    assert_eq!(from_stream.diagnostic, None);
    assert_eq!(shape(&from_stream.model), shape(&from_path.model));
    let identity = from_stream.model.identity.as_ref().unwrap();
    assert_eq!(identity.format, "zip");
    // The stream is released when the request's load returns.
    assert!(dropped.load(Ordering::SeqCst));
    assert_eq!(fs::read(&file.path).unwrap(), bytes);
}

#[test]
fn short_reads_are_not_an_end() {
    let reads = Arc::new(AtomicUsize::new(0));
    let outcome = load(lent(Synthetic {
        bytes: fixture_bytes(),
        short: Some(7),
        reads: Arc::clone(&reads),
        ..Synthetic::default()
    }));
    assert_eq!(outcome.model.state, PreviewState::Complete);
    assert_eq!(outcome.model.summary(true).archive.unwrap().records, 8);
    assert!(reads.load(Ordering::SeqCst) > 100);
}

#[test]
fn every_host_read_asks_for_a_bounded_chunk_inside_the_stream() {
    struct Measuring(Synthetic, Arc<AtomicUsize>);
    impl HostReader for Measuring {
        fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
            self.1.fetch_max(buffer.len(), Ordering::SeqCst);
            assert!(offset < self.0.bytes.len() as u64);
            self.0.read_at(offset, buffer)
        }
        fn stamp(&mut self) -> io::Result<HostStamp> {
            self.0.stamp()
        }
    }
    let largest = Arc::new(AtomicUsize::new(0));
    let stream = HostStream::new(
        Box::new(Measuring(
            Synthetic {
                bytes: fixture_bytes(),
                ..Synthetic::default()
            },
            Arc::clone(&largest),
        )),
        "fixture.zip",
    )
    .unwrap();
    let outcome = load(PreviewSource::Lent(stream));
    assert_eq!(outcome.model.state, PreviewState::Complete);
    let asked = largest.load(Ordering::SeqCst);
    assert!(asked > 0 && asked <= source::READ_CHUNK, "{asked}");
}

#[test]
fn a_stream_without_a_length_is_refused_before_any_read() {
    let reads = Arc::new(AtomicUsize::new(0));
    let error = HostStream::new(
        Box::new(Synthetic {
            bytes: fixture_bytes(),
            no_length: true,
            reads: Arc::clone(&reads),
            ..Synthetic::default()
        }),
        "pipe.zip",
    )
    .unwrap_err();
    assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
    assert_eq!(reads.load(Ordering::SeqCst), 0);
}

#[test]
fn host_read_errors_are_unreadable_and_bounded() {
    let outcome = load(lent(Synthetic {
        bytes: fixture_bytes(),
        fail_reads: true,
        ..Synthetic::default()
    }));
    assert_eq!(
        outcome.model.state,
        PreviewState::Unavailable(PreviewFailure::Unreadable)
    );
    let diagnostic = outcome.diagnostic.unwrap();
    assert!(diagnostic.contains("refused"), "{diagnostic}");
    assert!(diagnostic.len() <= 1024);
}

#[test]
fn a_stream_shorter_than_it_claims_has_changed() {
    let bytes = fixture_bytes();
    let outcome = load(lent(Synthetic {
        claimed: Some(bytes.len() as u64 + 4096),
        bytes,
        ..Synthetic::default()
    }));
    assert!(
        matches!(
            outcome.model.state,
            PreviewState::Unavailable(PreviewFailure::SourceChanged | PreviewFailure::Corrupt)
        ),
        "{:?}",
        outcome.model.state
    );
}

#[test]
fn a_stream_that_changes_during_the_open_is_reported_as_changed() {
    let outcome = load(lent(Synthetic {
        bytes: fixture_bytes(),
        change_after: Some(2),
        ..Synthetic::default()
    }));
    assert_eq!(
        outcome.model.state,
        PreviewState::Unavailable(PreviewFailure::SourceChanged)
    );
}

#[test]
fn a_lent_snapshot_checks_the_host_stamp_and_is_read_only() {
    let reads = Arc::new(AtomicUsize::new(0));
    let stream = HostStream::new(
        Box::new(Synthetic {
            bytes: fixture_bytes(),
            change_after: Some(usize::MAX),
            reads: Arc::clone(&reads),
            ..Synthetic::default()
        }),
        "fixture.zip",
    )
    .unwrap();
    let snapshot = open_lent_archive(
        stream,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    snapshot.check_backing().unwrap();
    assert!(
        snapshot
            .capabilities()
            .read_only_reason(ArchiveCapability::Rename)
            .is_some_and(|reason| reason.contains("preview host")),
        "{:?}",
        snapshot.capabilities()
    );
    assert_eq!(snapshot.path(), Path::new("fixture.zip"));
}

#[test]
fn truncated_and_empty_streams_are_corrupt_or_empty() {
    let bytes = fixture_bytes();
    let truncated = load(lent(Synthetic {
        bytes: bytes[..bytes.len() - 10].to_vec(),
        ..Synthetic::default()
    }));
    assert!(
        matches!(
            truncated.model.state,
            PreviewState::Unavailable(PreviewFailure::Corrupt | PreviewFailure::Unsupported)
        ),
        "{:?}",
        truncated.model.state
    );
    let empty = load(lent(Synthetic {
        bytes: zip_fixture(&[], b"").bytes,
        ..Synthetic::default()
    }));
    assert_eq!(empty.model.state, PreviewState::Empty);
}

#[test]
fn a_format_read_only_from_files_is_refused_not_copied() {
    // A one-member ustar archive: the TAR provider reads files, so the
    // lent stream is refused rather than spooled.
    let mut header = [0u8; 512];
    header[..5].copy_from_slice(b"a.txt");
    header[100..108].copy_from_slice(b"0000644\0");
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    header[124..136].copy_from_slice(b"00000000000\0");
    header[136..148].copy_from_slice(b"00000000000\0");
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    header[148..156].copy_from_slice(b"        ");
    let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut bytes = header.to_vec();
    bytes.resize(512 * 4, 0);
    let file = TempArchive::new(&bytes);
    let from_path = load(PreviewSource::Path(file.path.clone()));
    assert_eq!(
        from_path.model.state,
        PreviewState::Complete,
        "{:?}",
        from_path.diagnostic
    );
    let largest = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let outcome = load(lent(Synthetic {
        bytes,
        largest_offset: Arc::clone(&largest),
        ..Synthetic::default()
    }));
    assert_eq!(
        outcome.model.state,
        PreviewState::Unavailable(PreviewFailure::Unsupported)
    );
    assert!(
        outcome.diagnostic.as_deref().unwrap().contains("stream"),
        "{:?}",
        outcome.diagnostic
    );
}

#[test]
fn a_canceled_request_reads_nothing_more() {
    let requests = PreviewRequests::new();
    let ticket = requests.begin();
    requests.close();
    let reads = Arc::new(AtomicUsize::new(0));
    let outcome = load_preview(
        lent(Synthetic {
            bytes: fixture_bytes(),
            reads: Arc::clone(&reads),
            ..Synthetic::default()
        }),
        &ticket,
        &PreviewLimits::default(),
    );
    assert_eq!(
        outcome.model.state,
        PreviewState::Unavailable(PreviewFailure::Cancelled)
    );
    assert_eq!(reads.load(Ordering::SeqCst), 0);
    assert!(ticket.accept(outcome.model).is_none());
}

#[test]
fn a_slow_host_stops_at_the_preview_time_limit() {
    let limits = PreviewLimits {
        archive: ArchiveLimits {
            operation_timeout: Duration::from_millis(60),
            ..ArchiveLimits::default()
        },
        ..PreviewLimits::default()
    };
    let requests = PreviewRequests::new();
    let ticket = requests.begin();
    let started = std::time::Instant::now();
    let outcome = load_preview(
        lent(Synthetic {
            bytes: fixture_bytes(),
            short: Some(16),
            pause: Some(Duration::from_millis(5)),
            ..Synthetic::default()
        }),
        &ticket,
        &limits,
    );
    assert!(
        matches!(
            outcome.model.state,
            PreviewState::Unavailable(PreviewFailure::Limit(_) | PreviewFailure::Cancelled)
        ),
        "{:?}",
        outcome.model.state
    );
    // One host call may overrun the limit; the next is not made.
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_new_request_or_closing_makes_the_previous_result_stale() {
    let requests = PreviewRequests::new();
    let first = requests.begin();
    assert!(first.is_current());
    let second = requests.begin();
    assert!(first.cancellation().is_cancelled());
    assert!(!first.is_current());
    assert_eq!(first.accept(1), None);
    assert_eq!(second.accept(2), Some(2));
    assert!(second.generation() > first.generation());
    requests.close();
    assert!(second.cancellation().is_cancelled());
    assert_eq!(second.accept(2), None);
    let third = requests.begin();
    drop(requests);
    // A ticket outliving its surface is stale and canceled.
    assert!(third.cancellation().is_cancelled());
    assert_eq!(third.accept(3), None);
}

#[test]
fn results_of_replaced_requests_on_worker_threads_are_dropped() {
    let requests = PreviewRequests::new();
    let bytes = fixture_bytes();
    let (sender, receiver) = std::sync::mpsc::channel();
    for _ in 0..8 {
        let ticket = requests.begin();
        let sender = sender.clone();
        let bytes = bytes.clone();
        std::thread::spawn(move || {
            let outcome = load_preview(
                lent(Synthetic {
                    bytes,
                    short: Some(512),
                    ..Synthetic::default()
                }),
                &ticket,
                &PreviewLimits::default(),
            );
            sender.send((ticket.clone(), outcome)).unwrap();
        });
    }
    drop(sender);
    let current = requests.generation();
    let mut accepted = Vec::new();
    for (ticket, outcome) in receiver {
        if let Some(outcome) = ticket.accept(outcome) {
            accepted.push(outcome);
        }
    }
    assert_eq!(accepted.len(), 1);
    assert_eq!(accepted[0].generation, current);
    assert_eq!(accepted[0].model.state, PreviewState::Complete);
}
