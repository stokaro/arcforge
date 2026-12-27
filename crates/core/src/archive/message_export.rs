//! Messages of a mail store as `.eml` files (#1043). A store such as an
//! Outlook file has the properties of a message and not the file that was
//! received, so each one is rebuilt, and [`RebuiltMessage`] says what the new
//! file does not have.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;

use super::extraction::damaged::{names_damaged, problem};
use super::extraction::{ChosenFile, export_entry_to_chosen};
use super::inventory::current_view_revision;
use super::registry::{ArchiveContents, ArchiveSession};
use super::{
    AppleDoubleChoice, ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveSnapshot,
    CancellationToken, ConflictChoice, EntryId, ExtractionLimits, ExtractionOptions,
    ExtractionProgress, ExtractionSelection, ExtractionStatus, NameChoice, Placement, SkipReason,
    StreamLimits, StreamProgress, extract_archive_with,
};

/// What every file that is made here does not have.
pub const REBUILT: &str = "Rebuilt from an Outlook file. This is not the message as it was received: its MIME structure is not kept, and Outlook's categories, flags and other properties are left out.";

pub(in crate::archive) const NO_STORE: &str = "Only messages of an Outlook file are exported as EML. In a mailbox, the .eml entries are the messages as they were received: extract them.";

const NO_MESSAGE: &str = "There is no message in the selection, so nothing was exported.";

const ONLY_PARTS: &str = "Only parts of a message are selected, and an EML file has a whole message. Select the message, or extract the parts.";

const MADE_HEADERS: &str =
    "The store has no headers for it. They are made from its other properties.";

/// One of the files, and what it does not have.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct RebuiltMessage {
    /// The message in the store.
    pub entry_id: EntryId,
    /// Its file: below the folder, or as it was given for one message.
    pub path: String,
    pub bytes_written: u64,
    /// What the item is when it is no mail, such as an appointment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The store has no transport headers. The sender, the recipients, the
    /// subject and the date are made from its other properties.
    pub made_headers: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// Text whose encoding the store does not record, and how it was read.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guessed: Vec<String>,
    /// What could not be read, because the store is damaged.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub damaged: Vec<String>,
}

/// What to say about an item that is no mail. `kind` is what it is.
pub(in crate::archive) fn other_item(kind: &str) -> String {
    format!(
        "This is {kind} and not a message. Its own fields, such as times, are not in the EML file."
    )
}

impl RebuiltMessage {
    /// What to know about the file, except for damage: what the item is, what
    /// the store does not have for it, and what is a guess.
    pub fn notes(&self) -> Vec<String> {
        let kind = self.kind.as_deref().map(other_item);
        let headers = self.made_headers.then(|| MADE_HEADERS.to_owned());
        let others = self.missing.iter().chain(&self.guessed).cloned();
        kind.into_iter().chain(headers).chain(others).collect()
    }
}

/// What the files that were written do not have, by their number, or why a
/// message could not be written.
#[derive(Debug, Default)]
pub(in crate::archive) struct RebuildLog(Mutex<BTreeMap<EntryId, Result<RebuiltMessage, String>>>);

impl RebuildLog {
    pub fn add(&self, file: EntryId, message: Result<RebuiltMessage, &ArchiveError>) {
        let mut log = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        log.insert(file, message.map_err(problem));
    }

    fn take(&self, file: EntryId) -> Option<Result<RebuiltMessage, String>> {
        let mut log = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        log.remove(&file)
    }
}

/// A message that has no file, because the store does not give it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct UnreadMessage {
    pub path: String,
    pub reason: String,
}

/// What an export wrote.
#[derive(Clone, Debug, Serialize)]
pub struct MessageExportReport {
    /// The folder or the file. For display only.
    pub destination: String,
    pub status: ExtractionStatus,
    /// How many messages were selected, with those that have no file.
    pub planned: u64,
    pub files: Vec<RebuiltMessage>,
    pub bytes_written: u64,
    pub unread: Vec<UnreadMessage>,
    /// Selected entries that are only a part of a message. They have no file.
    pub parts_left_out: u64,
    pub error: Option<ArchiveError>,
    pub warnings: Vec<String>,
}

impl MessageExportReport {
    /// Whether something that was asked for could not be read.
    pub fn incomplete(&self) -> bool {
        !self.unread.is_empty() || self.files.iter().any(|file| !file.damaged.is_empty())
    }
}

/// What a session gives for a selection.
pub struct MessageList {
    pub(in crate::archive) session: Arc<dyn ArchiveSession>,
    pub(in crate::archive) entries: Vec<ArchiveEntry>,
    pub(in crate::archive) log: Arc<RebuildLog>,
    /// How many entries of the selection are only a part of a message.
    pub(in crate::archive) parts: u64,
    /// The name for the file when there is one message.
    pub(in crate::archive) name: Option<String>,
}

/// The messages of a selection, ready to be written.
#[derive(Debug)]
pub struct MessageFiles {
    list: ArchiveSnapshot,
    log: Arc<RebuildLog>,
    parts: u64,
    /// The name to propose for the file when there is one message.
    pub name: Option<String>,
}

impl ArchiveSnapshot {
    /// Whether messages of this file can be written with [`message_files`].
    pub fn exports_messages(&self) -> bool {
        self.session.exports_messages()
    }

    /// Whether the entry is a message that can be written as a mail file, or
    /// a folder with such messages.
    pub fn has_messages(&self, entry: EntryId) -> bool {
        self.session.has_messages(entry)
    }
}

/// The messages in `selection`. A selected mail folder stands for those in
/// it, and a message is written whole.
pub fn message_files(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    cancel: &CancellationToken,
) -> Result<MessageFiles, ArchiveError> {
    cancel.check()?;
    snapshot.require(ArchiveCapability::Extract)?;
    snapshot.check_backing()?;
    let MessageList {
        session,
        entries,
        log,
        parts,
        name,
    } = snapshot
        .session
        .message_files(selection, &snapshot.policy, cancel)
        .map_err(|error| snapshot.or_changed(error))?;
    if entries.is_empty() {
        let reason = if parts > 0 { ONLY_PARTS } else { NO_MESSAGE };
        return Err(ArchiveError::Unsupported(reason.into()));
    }
    let list = ArchiveSnapshot::from_parts(
        snapshot.id.clone(),
        snapshot.path.clone(),
        snapshot.metadata_revision.clone(),
        ArchiveContents {
            entries,
            compressed_size: 0,
            uncompressed_size: 0,
            comment_hex: String::new(),
            warnings: Vec::new(),
        },
        snapshot.policy.clone(),
        snapshot.capabilities.clone(),
        session,
    )
    .with_origin_of(snapshot);
    Ok(MessageFiles {
        list,
        log,
        parts,
        name,
    })
}

impl MessageFiles {
    #[cfg(test)]
    pub(in crate::archive) fn set_path(&mut self, index: usize, path: &str) {
        self.list.entries[index].name.display = path.into();
    }

    pub fn count(&self) -> usize {
        self.list.entries.len()
    }

    /// The paths of the files below the destination.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.list
            .entries
            .iter()
            .map(|entry| entry.name.display.as_str())
    }

    /// The files that were written, with the path that each has.
    fn written<'a>(&self, files: impl Iterator<Item = (EntryId, &'a str)>) -> Vec<RebuiltMessage> {
        files
            .filter_map(|(id, path)| {
                let mut file = self.log.take(id)?.ok()?;
                file.path = path.into();
                Some(file)
            })
            .collect()
    }

    /// Write the files into a folder that exists, with the folders of the
    /// store. Nothing there is replaced: a file whose name is taken gets
    /// another one, and so does one whose name the file system does not allow.
    pub fn write_into(
        &self,
        folder: &Path,
        limits: &ExtractionLimits,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(ExtractionProgress),
    ) -> Result<MessageExportReport, ArchiveError> {
        let report = extract_archive_with(
            &self.list,
            &ExtractionSelection::All,
            folder,
            &ExtractionOptions {
                placement: Placement::ExistingDirectory,
                files: ConflictChoice::KeepBoth,
                folders: ConflictChoice::Merge,
                names: NameChoice::Change,
                apple_double: AppleDoubleChoice::Keep,
                whole_files: true,
                ..ExtractionOptions::default()
            },
            limits,
            cancel,
            progress,
        )?;
        let mut left_out = HashSet::new();
        let mut unread = Vec::new();
        for output in &report.skipped {
            let Some(id) = output.entry_id.filter(|_| output.reason.is_missing()) else {
                continue;
            };
            left_out.insert(id);
            let reason = match self.list.session.unread_reason(id) {
                _ if output.reason == SkipReason::UnsafePath => {
                    "its path leads out of the folder or is too long".into()
                }
                Some(reason) => reason.into_owned(),
                None => {
                    let problem = self.log.take(id).and_then(Result::err);
                    problem.unwrap_or_else(|| "its data is damaged".into())
                }
            };
            unread.push(UnreadMessage {
                path: output.path.clone(),
                reason,
            });
        }
        // Every entry is a file, and only those that could not be read are left
        // out after the plan, so the two lists have the same order without them.
        let done = report.completed_entries.iter().copied();
        let done = done.filter(|id| !left_out.contains(id));
        let files = self.written(done.zip(report.outputs.iter().map(String::as_str)));
        Ok(MessageExportReport {
            bytes_written: files.iter().map(|file| file.bytes_written).sum(),
            destination: report.destination,
            status: report.status,
            planned: self.count() as u64,
            files,
            unread,
            parts_left_out: self.parts,
            error: report.error,
            // The damaged messages are named with their reasons above.
            warnings: report
                .warnings
                .into_iter()
                .filter(|warning| !names_damaged(warning))
                .collect(),
        })
    }

    /// Write the only message to a file. The bytes go to a hidden file first,
    /// so a failure or a cancel leaves nothing behind and keeps a file that
    /// would have been replaced.
    pub fn write_one(
        &self,
        file: ChosenFile,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<MessageExportReport, ArchiveError> {
        let [message] = &self.list.entries[..] else {
            return Err(ArchiveError::Unsupported(
                "one file can have only one message: choose a folder for several".into(),
            ));
        };
        let revision = current_view_revision(&self.list)?;
        let destination = file.path().to_string_lossy().into_owned();
        let mut warnings = Vec::new();
        let written = export_entry_to_chosen(
            &self.list,
            message.id,
            &revision,
            file,
            limits,
            cancel,
            progress,
            &mut warnings,
        )?;
        Ok(MessageExportReport {
            status: ExtractionStatus::Completed,
            planned: 1,
            files: self.written([(message.id, &*destination)].into_iter()),
            bytes_written: written.bytes_written,
            unread: Vec::new(),
            parts_left_out: self.parts,
            error: None,
            warnings,
            destination,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::extraction::damaged_tests::open;
    use crate::archive::members::test_support::Folder;

    /// The list is an LHA archive here: only the order of its files matters.
    #[test]
    fn a_damaged_message_has_no_file_and_the_others_keep_their_notes() {
        let folder = Folder::new();
        let list = open(
            &folder,
            &[
                ("1.eml", b"one", false),
                ("2.eml", b"two", true),
                ("3.eml", b"three", true),
                ("4.eml", b"four", false),
            ],
        );
        let log = Arc::new(RebuildLog::default());
        for id in [0, 1, 3] {
            log.add(
                id,
                Ok(RebuiltMessage {
                    entry_id: id,
                    path: String::new(),
                    bytes_written: id,
                    kind: None,
                    made_headers: false,
                    missing: Vec::new(),
                    guessed: Vec::new(),
                    damaged: Vec::new(),
                }),
            );
        }
        let reason = ArchiveError::InvalidArchive("invalid Outlook archive: a lost block".into());
        log.add(2, Err(&reason));
        let files = MessageFiles {
            list,
            log,
            parts: 0,
            name: None,
        };
        let output = folder.path().join("mail");
        std::fs::create_dir(&output).unwrap();
        let report = files
            .write_into(
                &output,
                &ExtractionLimits::default(),
                &CancellationToken::new(),
                &mut |_| {},
            )
            .unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
        assert!(report.incomplete());
        let written: Vec<_> = (report.files.iter())
            .map(|file| (file.entry_id, &*file.path))
            .collect();
        assert_eq!(written, [(0, "1.eml"), (3, "4.eml")]);
        let unread: Vec<_> = (report.unread.iter())
            .map(|message| (&*message.path, &*message.reason))
            .collect();
        assert_eq!(
            unread,
            [("2.eml", "its data is damaged"), ("3.eml", "a lost block")]
        );
        assert_eq!(report.warnings, [""; 0]);
        assert_eq!(std::fs::read_dir(&output).unwrap().count(), 2);
    }
}
