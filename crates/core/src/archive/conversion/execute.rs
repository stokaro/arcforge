use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cap_std::fs::OpenOptions;
use same_file::Handle;
use serde::Serialize;

use super::{
    ConversionConsent, ConversionEntry, ConversionFeature, ConversionFormat, ConversionReview,
    ConvertedLink, NO_SOURCE, ReviewedConversionTarget, conversion_target, review_for_target,
    verify_unoccupied,
};
use crate::archive::creation::CreationGuard;
use crate::archive::destination::{
    DestinationParent, directory_identity, private_directory_builder,
};
use crate::archive::extraction::{LinkTarget, portable_collision_key};
use crate::archive::free_space::{SpaceGuard, check_needed, volume_space};
use crate::archive::inputs::{InputStamp, StagedInput, link_warning};
use crate::archive::sevenz::SevenZipWriteOptions;
use crate::archive::tar::{TarVariant, TarWriteOptions};
use crate::archive::temporary::{PrivateFolder, Sensitivity, process_session};
use crate::archive::{
    ArchiveError, ArchiveSnapshot, CancellationToken, CreateOptions, CreatePhase, CreateProgress,
    CreateReport, CreatedArchive, EntryId, EntryKind, EntryLink, ExtractionLimits, InputSkip,
    LeftOut, LinkWarning, NewArchiveInputs, StreamLimits, StreamProgress, StreamTotals,
    begin_stream,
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
pub struct ConversionReport {
    #[serde(flatten)]
    pub review: ConversionReview,
    /// One sentence for each link that the user should know about.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub link_warnings: Vec<String>,
    pub read: StreamTotals,
    pub written: CreateReport,
}

/// Decode each file once in the source provider's stream order, then write
/// and read back a new archive. Spool names never come from archive entries.
/// The source is revalidated before the new file is published exclusively.
pub fn convert_archive(
    snapshot: &ArchiveSnapshot,
    output: &Path,
    options: ConversionOptions,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ConversionProgress),
) -> Result<ConversionReport, ArchiveError> {
    cancel.check()?;
    let target = ReviewedConversionTarget(conversion_target(output)?);
    target.convert(snapshot, options, limits, cancel, progress)
}

/// A checked conversion may discover an unreadable link target only when
/// decoding its payload. A revised plan has not created a destination.
#[cfg(target_os = "macos")]
#[derive(Debug)]
pub enum ConversionOutcome {
    Written(Box<ConversionReport>),
    Revised(Box<ConversionReview>),
}

#[cfg(not(target_os = "macos"))]
type ConversionOutcome = ConversionReport;

impl ReviewedConversionTarget {
    /// Write to the destination examined before confirmation.
    pub fn convert(
        &self,
        snapshot: &ArchiveSnapshot,
        options: ConversionOptions,
        limits: &ExtractionLimits,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(ConversionProgress),
    ) -> Result<ConversionReport, ArchiveError> {
        let report = convert_to_target(
            snapshot,
            &self.0,
            options,
            limits,
            cancel,
            progress,
            #[cfg(target_os = "macos")]
            None,
        )
        .map_err(|error| snapshot.or_changed(error))?;
        #[cfg(target_os = "macos")]
        let report = match report {
            ConversionOutcome::Written(report) => *report,
            ConversionOutcome::Revised(_) => return Err(ArchiveError::SourceChanged),
        };
        Ok(report)
    }

    /// Require exactly the reviewed omissions, including paths and reasons.
    /// The caller can present a revised plan and retry with the same target.
    #[cfg(target_os = "macos")]
    pub fn convert_reviewed(
        &self,
        snapshot: &ArchiveSnapshot,
        options: ConversionOptions,
        limits: &ExtractionLimits,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(ConversionProgress),
        omissions: &[LeftOut],
    ) -> Result<ConversionOutcome, ArchiveError> {
        convert_to_target(
            snapshot,
            &self.0,
            options,
            limits,
            cancel,
            progress,
            Some(omissions),
        )
        .map_err(|error| snapshot.or_changed(error))
    }
}

fn convert_to_target(
    snapshot: &ArchiveSnapshot,
    target: &DestinationParent,
    options: ConversionOptions,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(ConversionProgress),
    #[cfg(target_os = "macos")] approved: Option<&[LeftOut]>,
) -> Result<ConversionOutcome, ArchiveError> {
    crate::archive::capabilities::require_creating()?;
    let started = Instant::now();
    cancel.check()?;
    target.verify_parent()?;
    let _reservation = DestinationReservation::claim(target)?;
    verify_unoccupied(target)?;
    let mut review = review_for_target(
        snapshot,
        target,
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
    source.preflight_entries(
        &mut (review.entries.iter())
            .filter(|planned| reads_data(snapshot, planned))
            .map(|planned| planned.entry_id),
    )?;
    let mark = source.download_mark()?;
    let session = process_session().map_err(|error| ArchiveError::Io(error.to_string()))?;
    let folder = session.private_folder("conversion", Sensitivity::Sensitive)?;
    let spool_error = |error| match error {
        ArchiveError::InsufficientSpace {
            available,
            needed,
            reserve,
        } => ArchiveError::SpoolSpace {
            folder: session
                .path()
                .parent()
                .unwrap_or(session.path())
                .to_string_lossy()
                .into_owned(),
            available,
            needed,
            reserve,
        },
        other => other,
    };
    check_needed(volume_space(folder.dir()), review.total_bytes.unwrap_or(0))
        .map_err(spool_error)?;
    let mut staged = Staged::default();
    for (index, planned) in review.entries.iter().enumerate() {
        cancel.check()?;
        remaining(&limits.stream, started)?;
        let entry = snapshot
            .entry(planned.entry_id)
            .ok_or(ArchiveError::StaleEntryReference(planned.entry_id))?;
        let modified = entry.modified_time.utc_seconds.and_then(time_from_seconds);
        let leaf = planned.entry_id.to_string();
        if let Some(link) = planned.link {
            let target = match (link, &entry.link) {
                (ConvertedLink::HardLink { source } | ConvertedLink::Copy { source }, _) => {
                    let hard = matches!(link, ConvertedLink::HardLink { .. })
                        && options.format == ConversionFormat::Tar;
                    staged.same_file(planned, source, hard, modified);
                    continue;
                }
                (
                    _,
                    Some(EntryLink::Symbolic {
                        target: Some(text), ..
                    }),
                ) => Ok(text.clone()),
                _ => {
                    let limit = limits.max_path_bytes;
                    if entry.recorded_size().unwrap_or(entry.size) > limit as u64 {
                        Err("the target is too long".to_owned())
                    } else {
                        let mut data = Vec::new();
                        source.verify_entry(planned.entry_id, &mut data, &mut |_| {})?;
                        String::from_utf8(data).map_err(|_| "the target is not UTF-8 text".into())
                    }
                }
            };
            // The folder holds the place of the link on the disk.
            let (metadata, stamp) = InputStamp::read_path(folder.path())?;
            let mut input = StagedInput::new(
                folder.path().join(leaf),
                &metadata,
                &jiff::tz::TimeZone::UTC,
                stamp,
            );
            input.modified = modified;
            staged.symbolic(planned, target, input);
            continue;
        }
        let size = if planned.kind == EntryKind::Directory {
            folder
                .dir()
                .create_dir_with(&leaf, &private_directory_builder())?;
            0
        } else {
            let mut file = spool_file(&folder, &leaf)?;
            let volume = file.try_clone()?;
            let result = source
                .verify_entry(
                    planned.entry_id,
                    &mut SpaceGuard::new(&mut file, volume),
                    &mut |sample| {
                        progress(ConversionProgress::Decoding {
                            done: index as u64,
                            total: review.entries.len() as u64,
                            sample,
                        })
                    },
                )
                .map_err(spool_error)?;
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
        input.modified = modified;
        input.mode = entry
            .posix_permissions
            .map_or(if input.directory { 0o755 } else { 0o644 }, |mode| {
                mode & 0o777
            });
        staged.files.insert(planned.entry_id, staged.items.len());
        staged
            .items
            .push(Item::Ready(planned.path.clone(), input, None));
    }
    #[cfg(target_os = "macos")]
    let known = review.left_out.len();
    let staged = staged.finish(
        options.format.stores_links(),
        limits.max_path_bytes,
        &mut review.left_out,
    );
    #[cfg(target_os = "macos")]
    if let Some(approved) = approved {
        if review.left_out.len() > known {
            // Staging keeps the order of the unique planned output paths.
            // Do not call an omitted link a kept file in the next review.
            let mut retained = staged.iter().peekable();
            review
                .entries
                .retain(|entry| retained.next_if(|item| item.0 == entry.path).is_some());
            if retained.next().is_some() {
                return Err(ArchiveError::SourceChanged);
            }
            review.total_bytes = None;
            for effect in &mut review.effects {
                if effect.feature == ConversionFeature::Links {
                    effect.action = super::MetadataAction::Transform;
                    effect.description = "Keep supported links. Omit the listed links whose targets could not be stored.";
                }
            }
        }
        if review.left_out != approved {
            source.finish()?;
            snapshot.check_backing()?;
            cancel.check()?;
            remaining(&limits.stream, started)?;
            // A new decision covers the entire plan, including comments and
            // encryption already accepted in the superseded one.
            review.blocked_by = review
                .effects
                .iter()
                .filter_map(|effect| {
                    matches!(
                        effect.feature,
                        ConversionFeature::Comments | ConversionFeature::Encryption
                    )
                    .then_some(effect.feature)
                })
                .collect();
            return Ok(ConversionOutcome::Revised(Box::new(review)));
        }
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
        target,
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
    let report = ConversionReport {
        review,
        link_warnings: inputs.preview().warnings(),
        read: read.expect("creation checked the source before publishing"),
        written: created.report,
    };
    #[cfg(target_os = "macos")]
    let report = ConversionOutcome::Written(Box::new(report));
    Ok(report)
}

/// Whether the conversion decodes the data of this entry.
fn reads_data(snapshot: &ArchiveSnapshot, planned: &ConversionEntry) -> bool {
    match planned.link {
        None => planned.kind == EntryKind::File,
        Some(ConvertedLink::HardLink { .. } | ConvertedLink::Copy { .. }) => false,
        Some(ConvertedLink::Symbolic | ConvertedLink::Followed) => !matches!(
            snapshot
                .entry(planned.entry_id)
                .and_then(|entry| entry.link.as_ref()),
            Some(EntryLink::Symbolic {
                target: Some(_),
                ..
            })
        ),
    }
}

/// The inputs of the new archive in the order of the old one.
#[derive(Default)]
struct Staged {
    items: Vec<Item>,
    /// Where the files are in `items`.
    files: HashMap<EntryId, usize>,
}

enum Item {
    Ready(String, StagedInput, Option<LinkWarning>),
    /// A symbolic link with its target. With `follow` the file that it leads
    /// to is looked up when all files are there.
    Link {
        path: String,
        target: String,
        input: StagedInput,
        follow: bool,
    },
    LeftOut(LeftOut),
}

impl Staged {
    fn leave_out(&mut self, path: &str, reason: String) {
        self.items.push(Item::LeftOut(LeftOut {
            path: path.to_owned(),
            reason: InputSkip::LinkTarget { reason },
        }));
    }

    /// Another name of the entry `source`, or a copy of it.
    fn same_file(
        &mut self,
        planned: &ConversionEntry,
        source: EntryId,
        hard: bool,
        modified: Option<SystemTime>,
    ) {
        let file = self.files.get(&source).map(|&at| &self.items[at]);
        let Some(Item::Ready(path, input, _)) = file else {
            return self.leave_out(&planned.path, NO_SOURCE.into());
        };
        let mut input = input.clone();
        input.modified = modified.or(input.modified);
        if hard {
            input.hard_link = Some(input.hard_link.unwrap_or_else(|| path.clone()));
            input.size = 0;
        }
        self.files.insert(planned.entry_id, self.items.len());
        self.items
            .push(Item::Ready(planned.path.clone(), input, None));
    }

    fn symbolic(
        &mut self,
        planned: &ConversionEntry,
        target: Result<String, String>,
        input: StagedInput,
    ) {
        match target {
            Ok(target) => self.items.push(Item::Link {
                path: planned.path.clone(),
                target,
                input,
                follow: planned.link == Some(ConvertedLink::Followed),
            }),
            Err(reason) => self.leave_out(&planned.path, reason),
        }
    }

    /// The file that the link at `path` leads to through other links.
    fn leads_to(
        &self,
        places: &HashMap<&str, usize>,
        path: &str,
        target: &str,
        max_bytes: usize,
    ) -> Result<StagedInput, &'static str> {
        const NOT_THERE: &str = "the file that it leads to is not in the archive";
        let (mut path, mut target) = (path, target);
        for _ in 0..MOST_LINKS {
            let depth = path.matches('/').count();
            let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
            let checked = LinkTarget::check(target, depth, max_bytes).map_err(|_| NOT_THERE)?;
            let at = places.get(&*checked.resolve(parent)).ok_or(NOT_THERE)?;
            match &self.items[*at] {
                Item::Ready(_, input, _) if input.directory => {
                    return Err("it leads to a folder");
                }
                Item::Ready(_, input, _) => {
                    let mut input = input.clone();
                    input.hard_link = None;
                    input.size = input.stamp.size();
                    return Ok(input);
                }
                Item::Link {
                    path: next,
                    target: further,
                    ..
                } => (path, target) = (next, further),
                Item::LeftOut(_) => return Err(NOT_THERE),
            }
        }
        Err("it leads to itself")
    }

    /// The items to write. What cannot be stored goes to `left_out`.
    fn finish(
        self,
        stores_links: bool,
        max_bytes: usize,
        left_out: &mut Vec<LeftOut>,
    ) -> Vec<(String, StagedInput, Option<LinkWarning>)> {
        let places: HashMap<&str, usize> = (self.items.iter().enumerate())
            .filter_map(|(at, item)| match item {
                Item::Ready(path, ..) | Item::Link { path, .. } => {
                    Some((path.trim_end_matches('/'), at))
                }
                Item::LeftOut(_) => None,
            })
            .collect();
        let mut written = Vec::with_capacity(self.items.len());
        for item in &self.items {
            let (path, target, input, follow) = match item {
                Item::Ready(path, input, warning) => {
                    written.push((path.clone(), input.clone(), *warning));
                    continue;
                }
                Item::LeftOut(item) => {
                    left_out.push(item.clone());
                    continue;
                }
                Item::Link {
                    path,
                    target,
                    input,
                    follow,
                } => (path, target, input, *follow),
            };
            let mut reason = None;
            if follow {
                match self.leads_to(&places, path, target, max_bytes) {
                    Ok(file) => {
                        written.push((path.clone(), file, None));
                        continue;
                    }
                    Err(why) => reason = Some(why.to_owned()),
                }
            }
            if stores_links {
                match link_warning(target, path.matches('/').count(), max_bytes) {
                    Ok(warning) => {
                        let input = input.clone().converted_link(target.clone());
                        written.push((path.clone(), input, warning));
                        continue;
                    }
                    Err(why) => reason = Some(why),
                }
            }
            left_out.push(LeftOut {
                path: path.clone(),
                reason: InputSkip::LinkTarget {
                    reason: reason.unwrap_or_default(),
                },
            });
        }
        written
    }
}

/// How many links a link may lead through, as for the kernel of Linux.
const MOST_LINKS: usize = 40;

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

/// Conversions in two windows may proceed independently. Only the writer
/// holding a destination slot may decode and write for that name. Holding
/// the directory identity also catches two paths to the same directory.
struct DestinationReservation(Arc<DestinationKey>);

#[derive(PartialEq, Eq)]
struct DestinationKey {
    parent: Handle,
    leaf: OsString,
}

static DESTINATIONS: Mutex<Vec<Arc<DestinationKey>>> = Mutex::new(Vec::new());

impl DestinationReservation {
    fn claim(target: &DestinationParent) -> Result<Self, ArchiveError> {
        let leaf = target.leaf.to_str().map_or_else(
            || target.leaf.clone(),
            |name| OsString::from(portable_collision_key(name.trim_end_matches(['.', ' ']))),
        );
        let claim = Arc::new(DestinationKey {
            parent: directory_identity(&target.parent)?,
            leaf,
        });
        let mut active = DESTINATIONS.lock().unwrap_or_else(PoisonError::into_inner);
        if active.contains(&claim) {
            return Err(ArchiveError::Unsupported(
                "another conversion is already writing to the chosen destination".into(),
            ));
        }
        active.push(Arc::clone(&claim));
        Ok(Self(claim))
    }
}

impl Drop for DestinationReservation {
    fn drop(&mut self) {
        DESTINATIONS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|claim| !Arc::ptr_eq(claim, &self.0));
    }
}
