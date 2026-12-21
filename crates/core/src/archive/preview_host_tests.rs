//! Preview host sources and request lifetimes (#94) against synthetic host
//! streams and the independent native-preview fixture.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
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
/// number of reads or when told, a pause in each read.
#[derive(Default)]
struct Synthetic {
    bytes: Vec<u8>,
    /// The length the stream reports, when not the bytes' own.
    claimed: Option<u64>,
    /// The most bytes one read returns.
    short: Option<usize>,
    /// The error every read returns.
    error: Option<(io::ErrorKind, String)>,
    no_length: bool,
    /// The reads after which the stamp's modification time changes.
    change_after: Option<usize>,
    /// Set by a test to change the stamp from then on.
    changed: Arc<AtomicBool>,
    pause: Option<Duration>,
    reads: Arc<AtomicUsize>,
    bytes_read: Arc<AtomicU64>,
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
        self.reads.fetch_add(1, Ordering::SeqCst);
        if let Some(pause) = self.pause {
            std::thread::sleep(pause);
        }
        if let Some((kind, message)) = &self.error {
            return Err(io::Error::new(*kind, message.clone()));
        }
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
        self.bytes_read.fetch_add(count as u64, Ordering::SeqCst);
        Ok(count)
    }

    fn stamp(&mut self) -> io::Result<HostStamp> {
        if self.no_length {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the stream cannot seek",
            ));
        }
        let changed = self.changed.load(Ordering::SeqCst)
            || self
                .change_after
                .is_some_and(|after| self.reads.load(Ordering::SeqCst) >= after);
        Ok(HostStamp {
            len: self.claimed.unwrap_or(self.bytes.len() as u64),
            modified: Some(if changed { 2 } else { 1 }),
        })
    }
}

/// A sparse stream: `head`, zeros, and `tail` from `tail_at`, without
/// holding the zeros.
struct Sparse {
    head: Vec<u8>,
    tail_at: u64,
    tail: Vec<u8>,
    bytes_read: Arc<AtomicU64>,
}

impl HostReader for Sparse {
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let len = self.tail_at + self.tail.len() as u64;
        let count = buffer
            .len()
            .min(usize::try_from(len.saturating_sub(offset)).unwrap_or(usize::MAX));
        for (index, byte) in buffer[..count].iter_mut().enumerate() {
            let at = offset + index as u64;
            *byte = if let Some(byte) = usize::try_from(at).ok().and_then(|at| self.head.get(at)) {
                *byte
            } else if at >= self.tail_at {
                self.tail[(at - self.tail_at) as usize]
            } else {
                0
            };
        }
        self.bytes_read.fetch_add(count as u64, Ordering::SeqCst);
        Ok(count)
    }

    fn stamp(&mut self) -> io::Result<HostStamp> {
        Ok(HostStamp {
            len: self.tail_at + self.tail.len() as u64,
            modified: None,
        })
    }
}

fn lent(reader: Synthetic) -> PreviewSource {
    lent_named(reader, "Vacation Photos.zip")
}

fn lent_named(reader: Synthetic, name: &str) -> PreviewSource {
    PreviewSource::Lent(HostStream::new(Box::new(reader), name).unwrap())
}

#[test]
fn the_not_archive_preference_skips_named_streams_and_paths_before_reading() {
    let requests = PreviewRequests::new();
    let limits = PreviewLimits::default();
    let mut settings = crate::settings::Settings::default();
    settings.set_not_archives(&crate::settings::extension_list(".ZIP"));
    let fixture = TempArchive::new(b"");
    let file = fixture.directory.join("Vacation Photos.ZIP");
    let bytes = fixture_bytes();
    fs::write(&file, &bytes).unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    let stream = || {
        lent_named(
            Synthetic {
                bytes: bytes.clone(),
                reads: Arc::clone(&reads),
                ..Synthetic::default()
            },
            "Vacation Photos.ZIP",
        )
    };

    for source in [stream(), PreviewSource::Path(file.clone())] {
        let outcome = load_preview_with_exclusions(
            source,
            &requests.begin(),
            &limits,
            &settings.not_archives(),
        );
        assert_eq!(
            outcome.model.state,
            PreviewState::Unavailable(PreviewFailure::ExcludedBySettings)
        );
        assert!(outcome.model.nodes.is_empty());
    }
    assert_eq!(reads.load(Ordering::SeqCst), 0);
    let missing = fixture.directory.join("Missing.ZIP");
    let outcome = load_preview_with_exclusions(
        PreviewSource::Path(missing),
        &requests.begin(),
        &limits,
        &settings.not_archives(),
    );
    assert_eq!(
        outcome.model.state,
        PreviewState::Unavailable(PreviewFailure::ExcludedBySettings)
    );

    settings.set_not_archives(&[]);
    for source in [stream(), PreviewSource::Path(file)] {
        let outcome = load_preview_with_exclusions(
            source,
            &requests.begin(),
            &limits,
            &settings.not_archives(),
        );
        assert_eq!(outcome.model.state, PreviewState::Complete);
        assert!(!outcome.model.nodes.is_empty());
    }
    assert!(reads.load(Ordering::SeqCst) > 0);
}

fn load(source: PreviewSource) -> PreviewOutcome {
    load_with(source, &PreviewLimits::default())
}

fn load_with(source: PreviewSource, limits: &PreviewLimits) -> PreviewOutcome {
    let requests = PreviewRequests::new();
    let ticket = requests.begin();
    load_preview(source, &ticket, limits)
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

/// A one-member ustar archive of `size` zero bytes, padded to records.
fn tar_bytes(size: usize) -> Vec<u8> {
    let mut header = [0u8; 512];
    header[..5].copy_from_slice(b"a.txt");
    header[100..108].copy_from_slice(b"0000644\0");
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    header[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
    header[136..148].copy_from_slice(b"00000000000\0");
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    header[148..156].copy_from_slice(b"        ");
    let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut bytes = header.to_vec();
    bytes.resize(512 + size.div_ceil(512) * 512 + 1024, 0);
    bytes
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
fn a_zip64_past_four_gib_is_listed_from_a_lent_stream_with_bounded_reads() {
    let fixture = zip64_fixture();
    let central_offset = (1_u64 << 32) + 128;
    let mut tail = fixture.bytes[fixture.central_offset..].to_vec();
    let zip64_offset = fixture.eocd_offset - 20 - 56 - fixture.central_offset;
    tail[zip64_offset + 48..zip64_offset + 56].copy_from_slice(&central_offset.to_le_bytes());
    let locator_offset = zip64_offset + 56;
    tail[locator_offset + 8..locator_offset + 16]
        .copy_from_slice(&(central_offset + zip64_offset as u64).to_le_bytes());
    let bytes_read = Arc::new(AtomicU64::new(0));
    let stream = HostStream::new(
        Box::new(Sparse {
            head: fixture.bytes[..fixture.central_offset].to_vec(),
            tail_at: central_offset,
            tail,
            bytes_read: Arc::clone(&bytes_read),
        }),
        "large.zip",
    )
    .unwrap();
    let outcome = load(PreviewSource::Lent(stream));
    assert_eq!(
        outcome.model.state,
        PreviewState::Complete,
        "{:?}",
        outcome.diagnostic
    );
    assert_eq!(outcome.model.summary(true).archive.unwrap().records, 1);
    assert!(bytes_read.load(Ordering::SeqCst) < 1024 * 1024);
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
fn a_stream_that_cannot_seek_when_read_is_unsupported() {
    let outcome = load(lent(Synthetic {
        bytes: fixture_bytes(),
        error: Some((io::ErrorKind::Unsupported, "seek is not supported".into())),
        ..Synthetic::default()
    }));
    assert_eq!(
        outcome.model.state,
        PreviewState::Unavailable(PreviewFailure::Unsupported)
    );
}

#[test]
fn host_read_errors_are_unreadable_with_a_bounded_diagnostic() {
    let outcome = load(lent(Synthetic {
        bytes: fixture_bytes(),
        error: Some((io::ErrorKind::Other, "the host refused the read".into())),
        ..Synthetic::default()
    }));
    assert_eq!(
        outcome.model.state,
        PreviewState::Unavailable(PreviewFailure::Unreadable)
    );
    assert!(outcome.diagnostic.unwrap().contains("refused"));
    let long = load(lent(Synthetic {
        bytes: fixture_bytes(),
        error: Some((io::ErrorKind::Other, "é".repeat(3000))),
        ..Synthetic::default()
    }));
    let diagnostic = long.diagnostic.unwrap();
    assert!(diagnostic.len() <= 1024, "{}", diagnostic.len());
    assert!(diagnostic.ends_with('…'));
}

#[test]
fn a_stream_shorter_than_it_claims_has_changed() {
    let bytes = fixture_bytes();
    let outcome = load(lent(Synthetic {
        claimed: Some(bytes.len() as u64 + 4096),
        bytes,
        ..Synthetic::default()
    }));
    assert_eq!(
        outcome.model.state,
        PreviewState::Unavailable(PreviewFailure::SourceChanged)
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
fn a_lent_snapshot_lists_only_checks_the_host_stamp_and_has_no_path() {
    let changed = Arc::new(AtomicBool::new(false));
    let stream = HostStream::new(
        Box::new(Synthetic {
            bytes: fixture_bytes(),
            changed: Arc::clone(&changed),
            ..Synthetic::default()
        }),
        "fixture.zip",
    )
    .unwrap();
    let snapshot = open_lent_archive(
        Arc::new(stream),
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        LENT_COPY_BYTES,
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(snapshot.is_lent());
    snapshot.check_backing().unwrap();
    let capabilities = snapshot.capabilities();
    assert!(capabilities.supports(ArchiveCapability::List));
    for capability in [
        ArchiveCapability::Preview,
        ArchiveCapability::Extract,
        ArchiveCapability::Test,
        ArchiveCapability::Hash,
        ArchiveCapability::Rename,
        ArchiveCapability::SaveCopy,
    ] {
        assert!(!capabilities.supports(capability), "{capability:?}");
    }
    assert!(
        capabilities
            .read_only_reason(ArchiveCapability::Rename)
            .is_none_or(|reason| reason.contains("preview host"))
    );
    let model = build_archive_preview(
        &snapshot,
        1,
        &PreviewModelLimits::default(),
        &CancellationToken::new(),
    );
    assert!(!model.payload_preview_supported);
    assert_eq!(snapshot.path(), Path::new(""));
    assert_eq!(snapshot.location.as_ref().unwrap().file, "fixture.zip");
    assert!(matches!(
        revalidate_archive(
            &snapshot,
            &ArchiveLimits::default(),
            &CancellationToken::new()
        ),
        Err(ArchiveError::Unsupported(_))
    ));
    changed.store(true, Ordering::SeqCst);
    assert!(matches!(
        snapshot.check_backing(),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn the_host_name_of_a_lent_stream_is_never_opened() {
    // Unrecognized bytes named like a split ZIP's file, beside the set's
    // other file: a path would be checked for that layout, a lent name not.
    let folder = TempArchive::new(b"not an archive");
    fs::write(folder.directory.join("x.z01"), b"PK\x07\x08").unwrap();
    let name = folder.directory.join("x.z02");
    let outcome = load(lent_named(
        Synthetic {
            bytes: b"neither a ZIP nor anything else".to_vec(),
            ..Synthetic::default()
        },
        name.to_str().unwrap(),
    ));
    assert_eq!(
        outcome.model.state,
        PreviewState::Unavailable(PreviewFailure::Unsupported)
    );
    assert!(
        !outcome.diagnostic.as_deref().unwrap().contains("split"),
        "{:?}",
        outcome.diagnostic
    );
}

#[test]
fn damaged_truncated_and_empty_streams_match_the_file() {
    // A directory offset past the end is corrupt.
    let mut damaged = zip_fixture(&[EntryFixture::stored(b"a.txt", b"payload")], b"");
    let eocd = damaged.eocd_offset;
    damaged.bytes[eocd + 16..eocd + 20].copy_from_slice(&0x7fff_0000_u32.to_le_bytes());
    let outcome = load(lent(Synthetic {
        bytes: damaged.bytes.clone(),
        ..Synthetic::default()
    }));
    assert_eq!(
        outcome.model.state,
        PreviewState::Unavailable(PreviewFailure::Corrupt),
        "{:?}",
        outcome.diagnostic
    );
    // A ZIP cut before the end of its end record has none at its end,
    // which the ZIP provider refuses as a layout it does not read. The
    // content is read again and shows a damaged ZIP, as the application's
    // open alert says, for a file and for a lent stream.
    let bytes = fixture_bytes();
    let cut = bytes[..bytes.len() - 10].to_vec();
    let file = TempArchive::new(&cut);
    let from_path = load(PreviewSource::Path(file.path.clone()));
    assert_eq!(
        from_path.model.state,
        PreviewState::Unavailable(PreviewFailure::Corrupt),
        "{:?}",
        from_path.diagnostic
    );
    // The end record's signature is still in the tail, so the reason is
    // the one the application's alert gives for this file.
    let error = open_archive_for_preview(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap_err();
    let OpenFailure::Damaged { problem } = diagnose_open(&file.path, &error).failure else {
        panic!("the alert does not call the cut ZIP damaged");
    };
    assert_eq!(from_path.diagnostic, Some(problem));
    // Cut in the middle, the end record is gone: incomplete.
    let half = TempArchive::new(&bytes[..bytes.len() / 2]);
    let halved = load(PreviewSource::Path(half.path.clone()));
    assert_eq!(
        halved.model.state,
        PreviewState::Unavailable(PreviewFailure::Corrupt),
        "{:?}",
        halved.diagnostic
    );
    assert_eq!(
        halved.diagnostic.as_deref(),
        Some("the end of the ZIP archive is missing")
    );
    let truncated = load(lent(Synthetic {
        bytes: cut,
        ..Synthetic::default()
    }));
    assert_eq!(truncated.model.state, from_path.model.state);
    assert_eq!(truncated.diagnostic, from_path.diagnostic);
    // A file that is not an archive stays unsupported.
    let text = TempArchive::new(b"plain text, not an archive\n");
    let not_archive = load(PreviewSource::Path(text.path.clone()));
    assert_eq!(
        not_archive.model.state,
        PreviewState::Unavailable(PreviewFailure::Unsupported),
        "{:?}",
        not_archive.diagnostic
    );
    let empty = load(lent(Synthetic {
        bytes: zip_fixture(&[], b"").bytes,
        ..Synthetic::default()
    }));
    assert_eq!(empty.model.state, PreviewState::Empty);
}

#[test]
fn a_tar_from_a_lent_stream_is_listed_through_a_bounded_private_copy() {
    let bytes = tar_bytes(4096);
    let file = TempArchive::new(&bytes);
    let from_path = load(PreviewSource::Path(file.path.clone()));
    assert_eq!(
        from_path.model.state,
        PreviewState::Complete,
        "{:?}",
        from_path.diagnostic
    );
    let dropped = Arc::new(AtomicBool::new(false));
    let outcome = load(lent_named(
        Synthetic {
            bytes,
            _dropped: DropFlag(Arc::clone(&dropped)),
            ..Synthetic::default()
        },
        "a.tar",
    ));
    assert_eq!(
        outcome.model.state,
        PreviewState::Complete,
        "{:?}",
        outcome.diagnostic
    );
    assert_eq!(shape(&outcome.model), shape(&from_path.model));
    assert!(!outcome.model.payload_preview_supported);
    // The copy, and the stream it was made from, are gone with the request.
    assert!(dropped.load(Ordering::SeqCst));
}

#[test]
fn a_lent_stream_larger_than_the_copy_limit_is_refused_before_copying() {
    let bytes = tar_bytes(256 * 1024);
    let length = bytes.len() as u64;
    let bytes_read = Arc::new(AtomicU64::new(0));
    let outcome = load_with(
        lent_named(
            Synthetic {
                bytes,
                bytes_read: Arc::clone(&bytes_read),
                ..Synthetic::default()
            },
            "a.tar",
        ),
        &PreviewLimits {
            lent_copy_bytes: 64 * 1024,
            ..PreviewLimits::default()
        },
    );
    assert_eq!(
        outcome.model.state,
        PreviewState::Unavailable(PreviewFailure::Limit(PreviewLimit::Source))
    );
    assert!(outcome.diagnostic.as_deref().unwrap().contains("at most"));
    // Detection read the start of the stream, not a copy of all of it.
    assert!(bytes_read.load(Ordering::SeqCst) < length / 2);
}

#[test]
fn without_a_copy_limit_formats_read_from_files_are_unsupported() {
    let outcome = load_with(
        lent_named(
            Synthetic {
                bytes: tar_bytes(4096),
                ..Synthetic::default()
            },
            "a.tar",
        ),
        &PreviewLimits {
            lent_copy_bytes: 0,
            ..PreviewLimits::default()
        },
    );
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
fn a_path_preview_does_not_join_a_splits_parts() {
    let bytes = fixture_bytes();
    let folder = TempArchive::new(b"");
    let (first, second) = bytes.split_at(bytes.len().div_ceil(2));
    let part = folder.directory.join("trip.zip.001");
    fs::write(&part, first).unwrap();
    fs::write(folder.directory.join("trip.zip.002"), second).unwrap();
    let outcome = load(PreviewSource::Path(part.clone()));
    assert!(
        matches!(outcome.model.state, PreviewState::Unavailable(_)),
        "{:?}",
        outcome.model.state
    );
    // The same parts open joined when the user opens them.
    let opened = open_archive(
        &part,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(opened.entries.len(), 8);
}

#[test]
fn a_reader_that_panics_ends_the_request_as_unreadable() {
    struct Panicking;
    impl HostReader for Panicking {
        fn read_at(&mut self, _offset: u64, _buffer: &mut [u8]) -> io::Result<usize> {
            panic!("reader failure inside Secret Folder/secret.zip");
        }
        fn stamp(&mut self) -> io::Result<HostStamp> {
            Ok(HostStamp {
                len: 4096,
                modified: Some(1),
            })
        }
    }
    let requests = PreviewRequests::new();
    let ticket = requests.begin();
    let source = PreviewSource::Lent(HostStream::new(Box::new(Panicking), "a.zip").unwrap());
    let outcome = load_preview(source, &ticket, &PreviewLimits::default());
    assert_eq!(outcome.generation, ticket.generation());
    assert_eq!(
        outcome.model.state,
        PreviewState::Unavailable(PreviewFailure::Unreadable)
    );
    // The panic's message, which may name a path, is not passed on.
    assert_eq!(outcome.diagnostic.as_deref(), Some(PANIC_DIAGNOSTIC));
    assert!(ticket.accept(()).is_some(), "the request is still current");
}

#[test]
fn preview_failures_name_a_password_and_an_unavailable_provider() {
    assert_eq!(
        PreviewFailure::from_archive_error(&ArchiveError::PasswordRequired { entry_id: None }),
        PreviewFailure::PasswordRequired
    );
    assert_eq!(
        PreviewFailure::from_archive_error(&ArchiveError::WrongPassword {
            entry_id: Some(1),
            evidence: PasswordEvidence::Checksum,
        }),
        PreviewFailure::PasswordRequired
    );
    assert_eq!(
        PreviewFailure::from_archive_error(&ArchiveError::ProviderUnavailable {
            provider: "example".into(),
            reason: "not built".into(),
        }),
        PreviewFailure::Unsupported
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

#[cfg(not(arcforge_variant = "unpacker-free"))]
#[test]
fn direct_lha_previews_a_lent_stream_with_no_disk_allowance() {
    let bytes = fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/libarchive-lha/test_read_format_lha_filename_cp932.lzh"),
    )
    .unwrap();
    let outcome = load_with(
        lent_named(
            Synthetic {
                bytes,
                ..Synthetic::default()
            },
            "notes.lzh",
        ),
        &PreviewLimits {
            lent_copy_bytes: 0,
            ..PreviewLimits::default()
        },
    );
    assert_eq!(
        outcome.model.state,
        PreviewState::Complete,
        "{:?}",
        outcome.diagnostic
    );
    assert_eq!(outcome.model.summary(true).archive.unwrap().records, 2);
}
