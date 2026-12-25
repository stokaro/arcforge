//! Disposable typed automation experiment. Run scripts/probe_automation.py.

use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{TrySendError, sync_channel};
use std::time::Duration;

use arcforge_core::archive::{
    AppleDoubleChoice, ArchiveCapability, ArchiveError, ArchiveLimits, ArchiveSnapshot,
    CancellationToken, ConflictChoice, ConversionConsent, ConversionFeature, ConversionFormat,
    ConversionOptions, EntryId, ExtractionLimits, ExtractionOptions, ExtractionProgress,
    ExtractionReport, ExtractionSelection, ExtractionStatus, FilenameChoice, FilenameEncoding,
    FilenamePolicy, NameChoice, Placement, SkipReason, extract_archive_with, open_archive,
    prepare_conversion,
};
use arcforge_core::{
    ArchiveOperation, COMMANDS, Command, CommandError, VERSION, diagnostics, execute,
};
use serde::Serialize;
use serde_json::json;

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "encoding", content = "units", rename_all = "snake_case")]
enum NativePath {
    #[cfg(unix)]
    UnixBytes(Vec<u8>),
    #[cfg(windows)]
    WindowsUtf16(Vec<u16>),
}

impl NativePath {
    fn from_os(path: &OsStr) -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            Self::UnixBytes(path.as_bytes().to_vec())
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            Self::WindowsUtf16(path.encode_wide().collect())
        }
    }

    fn to_os(&self) -> OsString {
        match self {
            #[cfg(unix)]
            Self::UnixBytes(units) => {
                use std::os::unix::ffi::OsStringExt;
                OsString::from_vec(units.clone())
            }
            #[cfg(windows)]
            Self::WindowsUtf16(units) => {
                use std::os::windows::ffi::OsStringExt;
                OsString::from_wide(units)
            }
        }
    }
}

#[derive(Debug, Serialize)]
struct Job {
    id: &'static str,
    snapshot: String,
    metadata_revision: String,
    selected: Vec<EntryId>,
    options: serde_json::Value,
    progress_count: u64,
    latest_progress: Option<ExtractionProgress>,
    terminal: Terminal,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", content = "detail", rename_all = "snake_case")]
enum Terminal {
    Completed(ExtractionReport),
    Cancelled(ExtractionReport),
    Failed(ExtractionReport),
    Rejected(ArchiveError),
}

impl Job {
    fn run(
        id: &'static str,
        snapshot: &ArchiveSnapshot,
        selected: &[EntryId],
        destination: &Path,
        limits: &ExtractionLimits,
        mut observe: impl FnMut(&ExtractionProgress, &CancellationToken),
    ) -> Self {
        let token = CancellationToken::new();
        let mut latest_progress = None;
        let mut progress_count = 0_u64;

        let options = ExtractionOptions {
            placement: Placement::NewDirectory,
            preserve_metadata: false,
            flatten: false,
            skip_empty_folders: false,
            files: ConflictChoice::Stop,
            folders: ConflictChoice::Merge,
            names: NameChoice::Change,
            choices: BTreeMap::new(),
            apple_double: AppleDoubleChoice::default(),
            leave_out_download_mark: false,
            whole_files: false,
            selected_by_rule: false,
        };
        let result = extract_archive_with(
            snapshot,
            &ExtractionSelection::ExactEntries(selected.to_vec()),
            destination,
            &options,
            limits,
            &token,
            &mut |progress| {
                observe(&progress, &token);
                // A slow observer needs only the latest progress and the terminal result.
                progress_count = progress_count.saturating_add(1);
                latest_progress = Some(progress);
            },
        );

        let terminal = match result {
            Ok(report) => match report.status {
                ExtractionStatus::Completed => Terminal::Completed(report),
                ExtractionStatus::Cancelled => Terminal::Cancelled(report),
                ExtractionStatus::Failed => Terminal::Failed(report),
            },
            Err(error) => Terminal::Rejected(error),
        };
        // Simulate a late cancel request. Observers still get the recorded result.
        token.cancel();
        Self {
            id,
            snapshot: snapshot.id.clone(),
            metadata_revision: snapshot.metadata_revision.clone(),
            selected: selected.to_vec(),
            options: json!({
                "placement": options.placement,
                "flatten": options.flatten,
                "skip_empty_folders": options.skip_empty_folders,
                "files": options.files,
                "folders": options.folders,
                "choices": options.choices
            }),
            progress_count,
            latest_progress,
            terminal,
        }
    }

    fn publish(&self) -> Result<(), Box<dyn Error>> {
        // Both a transcript and an observer use this record without running
        // providers or translating their results a second time.
        let record = serde_json::to_value(self)?;
        println!("{}", json!({"event":"terminal", "job":record}));
        Ok(())
    }
}

fn policy() -> FilenamePolicy {
    FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Utf8),
            ..FilenameChoice::default()
        },
        ..FilenamePolicy::default()
    }
}

fn open(path: &Path) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive(
        path,
        &policy(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
}

fn list(snapshot: &ArchiveSnapshot) -> Result<(), Box<dyn Error>> {
    snapshot.require(ArchiveCapability::List)?;
    snapshot.require(ArchiveCapability::Extract)?;
    let path = NativePath::from_os(snapshot.path().as_os_str());
    assert_eq!(path.to_os(), snapshot.path().as_os_str());
    println!(
        "{}",
        json!({
            "event": "inventory",
            "snapshot": snapshot.id,
            "revision": snapshot.metadata_revision,
            "source": path,
            "policy": snapshot.policy,
            "entries": snapshot.entries.iter().map(|entry| {
                json!({"id": entry.id, "name": entry.name.display, "raw_name_hex": entry.raw_name_hex})
            }).collect::<Vec<_>>()
        })
    );
    Ok(())
}

fn verify_complete(job: &Job, expected: &[EntryId]) {
    let Terminal::Completed(report) = &job.terminal else {
        panic!("expected completion: {:?}", job.terminal);
    };
    assert_eq!(report.completed_entries, expected);
    assert!(report.crc32_verified);
    assert!(report.error.is_none());
    assert!(job.progress_count > 0);
}

fn verify_partial(job: &Job, destination: &Path, expected: &[u8]) -> Result<(), Box<dyn Error>> {
    let Terminal::Cancelled(report) = &job.terminal else {
        panic!("expected a partial outcome: {:?}", job.terminal);
    };
    assert_eq!(report.error, Some(ArchiveError::Cancelled));
    assert_eq!(report.completed_entries, [0]);
    assert_eq!(report.files_written, 1);
    assert_eq!(fs::read(destination.join("first.txt"))?, b"first");
    let partial = report.incomplete.as_ref().expect("incomplete entry");
    assert_eq!(partial.entry_id, 1);
    assert_eq!(partial.path, "payload.bin");
    let bytes = fs::read(destination.join(&partial.path))?;
    assert!(!bytes.is_empty() && bytes.len() < expected.len());
    assert_eq!(bytes, expected[..bytes.len()]);
    assert_eq!(partial.bytes_written, bytes.len() as u64);
    assert_eq!(report.bytes_written, 5 + partial.bytes_written);
    assert!(!destination.join("later.txt").exists());
    Ok(())
}

/// The damaged file is left out, and the files before and after it are not.
fn verify_damaged(job: &Job, destination: &Path) -> Result<(), Box<dyn Error>> {
    let Terminal::Completed(report) = &job.terminal else {
        panic!("expected completion: {:?}", job.terminal);
    };
    assert_eq!((report.files_written, report.unread()), (2, 1));
    assert_eq!(report.skipped[0].entry_id, Some(1));
    assert_eq!(report.skipped[0].reason, SkipReason::Damaged);
    assert!(report.incomplete.is_none() && !report.crc32_verified);
    assert_eq!(fs::read(destination.join("first.txt"))?, b"first");
    assert!(!destination.join("payload.bin").exists());
    assert!(destination.join("later.txt").exists());
    Ok(())
}

fn verify_conversion(
    snapshot: &ArchiveSnapshot,
    output: &Path,
    limits: &ExtractionLimits,
) -> Result<(), Box<dyn Error>> {
    let error = execute(Command::Archive(ArchiveOperation::Convert)).unwrap_err();
    assert_eq!(error, CommandError::ArgumentsRequired("convert"));

    let destination = output.join("converted.tar");
    let cancel = CancellationToken::new();
    let mut options = ConversionOptions {
        format: ConversionFormat::Tar,
        consent: ConversionConsent::default(),
    };
    let (review, prepared) = prepare_conversion(
        snapshot,
        &destination,
        options.format,
        options.consent,
        limits,
        &cancel,
    )?;
    assert_eq!(review.blocked_by, [ConversionFeature::Comments]);
    assert!(!destination.exists());
    assert!(matches!(
        prepared.convert(snapshot, options, limits, &cancel, &mut |_| {}),
        Err(ArchiveError::Unsupported(_))
    ));
    assert!(!destination.exists());
    options.consent.allow_comment_loss = true;
    let report = prepared.convert(snapshot, options, limits, &cancel, &mut |_| {})?;
    assert!(report.review.blocked_by.is_empty());
    assert_eq!(report.written.files, 2);
    assert_eq!(report.written.folders, 0);
    println!(
        "{}",
        json!({
            "event": "conversion",
            "review": review,
            "written": {"files": report.written.files, "folders": report.written.folders},
        })
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args_os().skip(1).peekable();
    if arguments.peek().is_some_and(|arg| arg == "--version") {
        arguments.next();
        if arguments.next().is_none() {
            println!("{VERSION}");
            return Ok(());
        }
        return Err("--version does not accept arguments".into());
    }
    let batch_only = arguments.peek().is_some_and(|arg| arg == "--batch-only");
    if batch_only {
        arguments.next();
    }
    let paths: Vec<PathBuf> = arguments.map(PathBuf::from).collect();
    let [duplicates, unicode, streaming, corrupt, output] = paths.as_slice() else {
        return Err("usage: automation_probe [--batch-only] DUPLICATES UNICODE STREAMING CORRUPT NEW_OUTPUT".into());
    };
    fs::create_dir(output)?;
    println!(
        "{}",
        json!({"event":"capabilities", "protocol":1, "application": diagnostics(), "commands": COMMANDS})
    );

    let left = open(Path::new(
        &NativePath::from_os(duplicates.as_os_str()).to_os(),
    ))?;
    let right = open(Path::new(&NativePath::from_os(unicode.as_os_str()).to_os()))?;
    list(&left)?;
    list(&right)?;
    assert_eq!(left.entries.len(), 2);
    assert_eq!(left.entries[0].name.display, left.entries[1].name.display);
    assert_ne!(left.entries[0].id, left.entries[1].id);

    let limits = ExtractionLimits::default();
    let job = Job::run(
        "duplicate",
        &left,
        &[1],
        &output.join("left"),
        &limits,
        |_, _| {},
    );
    verify_complete(&job, &[1]);
    assert_eq!(fs::read(output.join("left/same.txt"))?, b"second");
    job.publish()?;
    let job = Job::run(
        "unicode",
        &right,
        &[0],
        &output.join("right"),
        &limits,
        |_, _| {},
    );
    verify_complete(&job, &[0]);
    assert_eq!(fs::read(output.join("right/é.txt"))?, b"unicode");
    assert!(!output.join("right/unselected.txt").exists());
    job.publish()?;

    if batch_only {
        return Ok(());
    }

    let good = open(streaming)?;
    let bad = open(corrupt)?;
    for (id, snapshot, cancel) in [("cancel", &good, Some(6)), ("corrupt", &bad, None)] {
        let destination = output.join(id);
        let job = Job::run(
            id,
            snapshot,
            &[0, 1, 2],
            &destination,
            &limits,
            |progress, token| {
                if cancel.is_some_and(|limit| progress.bytes_written >= limit) {
                    token.cancel();
                }
            },
        );
        if cancel.is_some() {
            verify_partial(&job, &destination, &vec![b'x'; 100_000])?;
        } else {
            verify_damaged(&job, &destination)?;
        }
        job.publish()?;
    }

    // A client stops receiving after the first real write. Later progress
    // deliveries fail without blocking the worker, while the job retains its
    // terminal result for another observer.
    let (progress_tx, progress_rx) = sync_channel(1);
    let mut client = Some(progress_rx);
    let mut delivery_failed = false;
    let orphaned = output.join("client_disconnected");
    let job = Job::run(
        "client_disconnected",
        &good,
        &[0, 1, 2],
        &orphaned,
        &limits,
        |progress, _| {
            if let Err(TrySendError::Disconnected(_)) = progress_tx.try_send(progress.phase) {
                delivery_failed = true;
            }
            if progress.bytes_written > 0 {
                drop(client.take());
            }
        },
    );
    assert!(delivery_failed);
    verify_complete(&job, &[0, 1, 2]);
    assert_eq!(fs::read(orphaned.join("payload.bin"))?, vec![b'x'; 100_000]);
    job.publish()?;

    let stale_path = output.join("stale.zip");
    fs::copy(duplicates, &stale_path)?;
    let stale = open(&stale_path)?;
    fs::rename(&stale_path, output.join("old-source.zip"))?;
    fs::copy(unicode, &stale_path)?;
    let replaced_bytes = fs::read(&stale_path)?;
    let small_limits = ExtractionLimits {
        stream: arcforge_core::archive::StreamLimits {
            max_entry_bytes: 1,
            ..limits.stream.clone()
        },
        ..limits.clone()
    };
    let expired_limits = ExtractionLimits {
        stream: arcforge_core::archive::StreamLimits {
            operation_timeout: Duration::ZERO,
            ..limits.stream.clone()
        },
        ..limits.clone()
    };
    for (id, snapshot, destination, limits) in [
        ("source_changed", &stale, output.join("stale"), &limits),
        ("destination_exists", &right, output.join("right"), &limits),
        (
            "limit_exceeded",
            &right,
            output.join("limit"),
            &small_limits,
        ),
        (
            "deadline_exceeded",
            &right,
            output.join("timed-out"),
            &expired_limits,
        ),
    ] {
        let job = Job::run(id, snapshot, &[0], &destination, limits, |_, _| {});
        match (&job.terminal, id) {
            (Terminal::Rejected(ArchiveError::SourceChanged), "source_changed")
            | (Terminal::Rejected(ArchiveError::DestinationExists(_)), "destination_exists")
            | (
                Terminal::Rejected(ArchiveError::LimitExceeded(_)),
                "limit_exceeded" | "deadline_exceeded",
            ) => {}
            (terminal, _) => panic!("unexpected {id} result: {terminal:?}"),
        }
        assert_eq!(destination.exists(), id == "destination_exists");
        job.publish()?;
    }
    assert_eq!(fs::read(&stale_path)?, replaced_bytes);
    assert_eq!(fs::read(output.join("right/é.txt"))?, b"unicode");

    verify_conversion(&right, output, &limits)
}
