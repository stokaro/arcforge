use std::io;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cap_std::fs::OpenOptions;
use serde::Serialize;

use super::{
    ConversionConsent, ConversionFeature, ConversionFormat, ConversionReview, conversion_target,
    review_for_target,
};
use crate::archive::creation::CreationGuard;
use crate::archive::destination::{DestinationParent, private_directory_builder};
use crate::archive::free_space::{SpaceGuard, check_needed, volume_space};
use crate::archive::inputs::{InputStamp, StagedInput};
use crate::archive::sevenz::SevenZipWriteOptions;
use crate::archive::tar::{TarVariant, TarWriteOptions};
use crate::archive::temporary::{PrivateFolder, Sensitivity, process_session};
use crate::archive::{
    ArchiveError, ArchiveSnapshot, CancellationToken, CreateOptions, CreatePhase, CreateProgress,
    CreateReport, CreatedArchive, EntryKind, ExtractionLimits, NewArchiveInputs, StreamLimits,
    StreamProgress, StreamTotals, begin_stream,
};

#[derive(Clone, Copy, Debug)]
pub struct ConversionOptions {
    pub format: ConversionFormat,
    pub consent: ConversionConsent,
}

#[derive(Clone, Copy, Debug)]
pub enum ConversionProgress {
    Decoding {
        done: u64,
        total: u64,
        sample: StreamProgress,
    },
    Creating(CreateProgress),
    Publishing,
}

#[derive(Debug, Serialize)]
pub struct ConversionReport<'a> {
    #[serde(flatten)]
    pub review: ConversionReview<'a>,
    pub read: StreamTotals,
    pub written: CreateReport,
}

/// Decode each file once in the source provider's stream order, then write
/// and read back a new archive. Spool names never come from archive entries.
/// The source is revalidated before the new file is published exclusively.
pub fn convert_archive<'a>(
    snapshot: &'a ArchiveSnapshot,
    output: &Path,
    options: ConversionOptions,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ConversionProgress),
) -> Result<ConversionReport<'a>, ArchiveError> {
    let started = Instant::now();
    cancel.check()?;
    let target = conversion_target(output)?;
    let review = review_for_target(
        snapshot,
        &target,
        options.format,
        options.consent,
        limits,
        cancel,
    )?;
    if !review.blocked_by.is_empty() {
        let refused = review
            .blocked_by
            .iter()
            .map(|feature| match feature {
                ConversionFeature::Comments => "removing archive or entry comments",
                ConversionFeature::Encryption => "removing encryption",
                _ => "changing an archive feature",
            })
            .collect::<Vec<_>>()
            .join(" and ");
        return Err(ArchiveError::Unsupported(format!(
            "conversion requires explicit consent for {refused}"
        )));
    }

    let mut source = begin_stream(snapshot, &remaining(&limits.stream, started)?, cancel)?;
    source.preflight_entries(&mut review.entries.iter().map(|entry| entry.entry_id))?;
    let mark = source.download_mark()?;
    let folder = process_session()
        .map_err(|error| ArchiveError::Io(error.to_string()))?
        .private_folder("conversion", Sensitivity::Sensitive)?;
    check_needed(volume_space(folder.dir()), review.total_bytes.unwrap_or(0))?;
    let mut staged = Vec::with_capacity(review.entries.len());
    for (index, planned) in review.entries.iter().enumerate() {
        cancel.check()?;
        remaining(&limits.stream, started)?;
        let entry = snapshot
            .entry(planned.entry_id)
            .ok_or(ArchiveError::StaleEntryReference(planned.entry_id))?;
        let leaf = planned.entry_id.to_string();
        let size = if planned.kind == EntryKind::Directory {
            folder
                .dir()
                .create_dir_with(&leaf, &private_directory_builder())?;
            0
        } else {
            let mut file = spool_file(&folder, &leaf)?;
            let volume = file.try_clone()?;
            let result = source.verify_entry(
                planned.entry_id,
                &mut SpaceGuard::new(&mut file, volume),
                &mut |sample| {
                    progress(ConversionProgress::Decoding {
                        done: index as u64,
                        total: review.entries.len() as u64,
                        sample,
                    })
                },
            )?;
            if result.entry_id != planned.entry_id
                || planned
                    .size
                    .is_some_and(|size| size != result.bytes_written)
            {
                return Err(ArchiveError::InvalidArchive(format!(
                    "entry {} did not match the reviewed conversion input",
                    planned.entry_id
                )));
            }
            result.bytes_written
        };
        let path = folder.path().join(leaf);
        let (metadata, stamp) = InputStamp::read_path(&path)?;
        if metadata.is_dir() != (planned.kind == EntryKind::Directory)
            || (planned.kind == EntryKind::File && (!metadata.is_file() || metadata.len() != size))
        {
            return Err(ArchiveError::SourceChanged);
        }
        let mut input = StagedInput::new(path, &metadata, &jiff::tz::TimeZone::UTC, stamp);
        input.modified = entry.modified_time.utc_seconds.and_then(time_from_seconds);
        input.mode = entry
            .posix_permissions
            .map_or(if input.directory { 0o755 } else { 0o644 }, |mode| {
                mode & 0o777
            });
        staged.push((planned.path.clone(), input));
    }

    // Finish a bounded read before the writer draws from its remaining
    // budget. The final recheck then gets only what the writer did not use.
    // With no read limit we can keep one stream through publication.
    let mut source = Some(source);
    let mut read = if limits.stream.max_read_bytes == u64::MAX {
        None
    } else {
        Some(
            source
                .take()
                .expect("the conversion source stream")
                .finish()?,
        )
    };
    let mut writing = remaining(&limits.stream, started)?;
    let used = read.as_ref().map_or_else(
        || {
            source
                .as_ref()
                .expect("the conversion source stream")
                .totals()
                .bytes_read
        },
        |read| read.bytes_read,
    );
    writing.max_read_bytes = read_balance(writing.max_read_bytes, used)?;
    let inputs = NewArchiveInputs::from_conversion(staged);
    let mut check = |written_reads: u64| {
        if let Some(stream) = source.take() {
            read = Some(stream.finish()?);
        } else {
            let read = read.as_mut().expect("the bounded source read finished");
            let mut checking = remaining(&limits.stream, started)?;
            checking.max_read_bytes = read_balance(writing.max_read_bytes, written_reads)?;
            let verified = begin_stream(snapshot, &checking, cancel)?.finish()?;
            read.bytes_read += verified.bytes_read;
        }
        snapshot.check_backing()?;
        cancel.check()?;
        remaining(&limits.stream, started)?;
        Ok(())
    };
    let mut guard = CreationGuard {
        mark: mark.as_ref(),
        check: Some(&mut check),
    };
    let created = create_converted(
        options.format,
        &inputs,
        &target,
        &writing,
        cancel,
        &mut |at| {
            if at.phase == CreatePhase::Publishing {
                progress(ConversionProgress::Publishing);
            } else {
                progress(ConversionProgress::Creating(at));
            }
        },
        &mut guard,
    )?;
    Ok(ConversionReport {
        review,
        read: read.expect("creation checked the source before publishing"),
        written: created.report,
    })
}

fn spool_file(folder: &PrivateFolder, leaf: &str) -> io::Result<cap_std::fs::File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    folder.dir().open_with(leaf, &options)
}

fn create_converted(
    format: ConversionFormat,
    inputs: &NewArchiveInputs,
    target: &DestinationParent,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
    guard: &mut CreationGuard<'_>,
) -> Result<CreatedArchive, ArchiveError> {
    use crate::archive::{provider, sevenz, tar};
    match format {
        ConversionFormat::Zip => {
            let options = CreateOptions::default();
            let started = Instant::now();
            provider::check_zip_creation(inputs, &options, false, limits, cancel)?;
            provider::create_zip_guarded(
                inputs, target, &options, None, limits, started, cancel, progress, guard,
            )
            .map(|(archive, _)| archive)
        }
        ConversionFormat::SevenZip => sevenz::create_guarded(
            inputs,
            target,
            &SevenZipWriteOptions::default(),
            None,
            false,
            limits,
            cancel,
            progress,
            guard,
        ),
        ConversionFormat::Tar => tar::create_guarded(
            inputs,
            target,
            &TarWriteOptions {
                variant: TarVariant::Pax,
                compression: None,
            },
            false,
            limits,
            cancel,
            progress,
            guard,
        ),
    }
}

fn remaining(limits: &StreamLimits, started: Instant) -> Result<StreamLimits, ArchiveError> {
    let operation_timeout = if limits.operation_timeout == Duration::MAX {
        Duration::MAX
    } else {
        limits
            .operation_timeout
            .checked_sub(started.elapsed())
            .filter(|remaining| !remaining.is_zero())
            .ok_or_else(|| ArchiveError::LimitExceeded("conversion time".into()))?
    };
    Ok(StreamLimits {
        operation_timeout,
        ..limits.clone()
    })
}

fn read_balance(allowance: u64, read: u64) -> Result<u64, ArchiveError> {
    if allowance == u64::MAX {
        Ok(u64::MAX)
    } else {
        allowance
            .checked_sub(read)
            .ok_or_else(|| ArchiveError::LimitExceeded("conversion archive bytes read".into()))
    }
}

fn time_from_seconds(seconds: i64) -> Option<SystemTime> {
    let distance = Duration::from_secs(seconds.unsigned_abs());
    if seconds < 0 {
        UNIX_EPOCH.checked_sub(distance)
    } else {
        UNIX_EPOCH.checked_add(distance)
    }
}
