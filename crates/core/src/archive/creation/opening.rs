//! Open a new archive in several files after it has its names.

use std::fmt;
use std::path::Path;
use std::sync::mpsc::channel;

use super::{
    CreateOptions, CreatePhase, CreateProgress, CreateReport, CreatedFiles, NewArchiveEncryption,
    create_archive_files,
};
use crate::archive::registry::builtin_registry;
use crate::archive::{
    ArchiveError, ArchivePassword, ArchiveSnapshot, CancellationToken, NewArchiveInputs,
    OpenProgress, OpenProgressSink, StreamLimits,
};

/// Why a new archive, which has its name, is not open.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum NotOpened {
    /// The caller asked for the files only.
    NotAsked,
    /// The user canceled while it was opened.
    Canceled,
    Failed(ArchiveError),
}

impl fmt::Display for NotOpened {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAsked => formatter.write_str("nothing asked for it"),
            Self::Canceled => formatter.write_str("this was canceled"),
            Self::Failed(error) => error.fmt(formatter),
        }
    }
}

impl From<ArchiveError> for NotOpened {
    fn from(error: ArchiveError) -> Self {
        match error {
            ArchiveError::Cancelled => Self::Canceled,
            error => Self::Failed(error),
        }
    }
}

/// [`create_archive_files`](super::create_archive_files), and open the new
/// archive. An error means that there is no archive. One in several files is
/// opened after it has its names, in the phase [`CreatePhase::Opening`], from
/// the files where they are; when that fails or is canceled, the report says
/// what was created and the snapshot why it is not open.
pub fn create_and_open_archive(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &CreateOptions,
    encryption: Option<&NewArchiveEncryption>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedFiles, ArchiveError> {
    let mut created = create_archive_files(
        inputs,
        destination,
        options,
        encryption,
        limits,
        cancel,
        progress,
    )?;
    open(&mut created, destination, encryption, cancel, progress);
    Ok(created)
}

/// Open `created` when it is not open yet.
pub(super) fn open(
    created: &mut CreatedFiles,
    destination: &Path,
    encryption: Option<&NewArchiveEncryption>,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) {
    if !matches!(created.snapshot, Err(NotOpened::NotAsked)) {
        return;
    }
    let path = created.report.file_to_open(destination);
    let password = encryption.map(|encryption| &encryption.password);
    created.snapshot =
        open_set(path, &created.report, password, cancel, progress).map_err(NotOpened::from);
}

fn open_set(
    path: &Path,
    report: &CreateReport,
    password: Option<&ArchivePassword>,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<ArchiveSnapshot, ArchiveError> {
    progress(CreateProgress {
        phase: CreatePhase::Opening,
        entries_done: 0,
        entries_total: 0,
        bytes_done: 0,
        bytes_total: report.bytes_written,
    });
    cancel.check()?;
    // A reader may report from a thread of its own, and `progress` stays on
    // this one.
    let (sender, receiver) = channel();
    #[cfg(test)]
    let forgotten = crate::archive::stamp::FORGOTTEN.get();
    std::thread::scope(|scope| {
        let opening = scope.spawn(move || {
            #[cfg(test)]
            crate::archive::stamp::FORGOTTEN.set(forgotten);
            let steps = sender.clone();
            let sink = OpenProgressSink::new(move |step| {
                let _ = steps.send(Some(step));
            });
            let opened = builtin_registry().open_written_set(path, cancel, password, &sink);
            // The open archive can keep the sink.
            let _ = sender.send(None);
            opened
        });
        while let Ok(Some(step)) = receiver.recv() {
            progress(sample(&step, report));
        }
        opening
            .join()
            .unwrap_or_else(|_| Err(ArchiveError::Io("the reader of the archive stopped".into())))
    })
}

fn sample(step: &OpenProgress, report: &CreateReport) -> CreateProgress {
    let mut sample = CreateProgress {
        phase: CreatePhase::Opening,
        entries_done: step.entries,
        entries_total: step.total_entries.unwrap_or(0),
        bytes_done: step.bytes,
        bytes_total: step.total_bytes.unwrap_or(0),
    };
    if step.volume != 0 {
        // The bytes of one volume, as the open counts them.
        let before = usize::try_from(step.volume - 1).unwrap_or(usize::MAX);
        let before = report.volumes.iter().take(before).filter_map(|volume| {
            let volume = std::fs::metadata(volume).ok()?;
            Some(volume.len())
        });
        sample.bytes_done = before.sum::<u64>() + step.bytes;
        sample.bytes_total = report.bytes_written;
    }
    sample
}
