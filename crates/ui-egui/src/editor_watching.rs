//! Observe editor saves on the temporary-copy worker and stage an explicit,
//! stable version through the same history and writer as other edits.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use arcforge_core::archive::temporary::{CopyOrigin, EditorCopy, EditorVersion, Sensitivity};
use arcforge_core::archive::{
    ArchiveCapability, ArchiveError, CancellationToken, EntryId, EntryKind, StagedInput,
};
use arcforge_core::settings::Appearance;

use super::{TemporaryCopy, archive_label, copy_label};
use crate::jobs::{Completed, PreparedDocument, Ticket};
use crate::lifecycle::{AlertAction, AlertKind, Dismiss, NativeAlert};

const PROBE_INTERVAL: Duration = Duration::from_millis(750);
const ALERT_RETRY: Duration = Duration::from_secs(5);

#[derive(Clone)]
struct Target {
    origin: CopyOrigin,
    source: PathBuf,
    revision: String,
    entry: EntryId,
}

pub(super) const ARCHIVE_CHANGED: &str = "The original archive has changed.";

impl Target {
    fn workspace_conflict(
        &self,
        token: u64,
        document: Option<&PreparedDocument>,
        source_changed: bool,
        last_staged: Option<&Path>,
    ) -> Option<&'static str> {
        let Some(document) = document.filter(|_| token == self.origin.document) else {
            return Some("The original archive is no longer open in this document.");
        };
        if source_changed {
            return Some(ARCHIVE_CHANGED);
        }
        self.conflict(document, last_staged)
    }

    fn conflict(
        &self,
        document: &PreparedDocument,
        last_staged: Option<&Path>,
    ) -> Option<&'static str> {
        if self.source != document.source.path()
            || self.revision != document.source.metadata_revision
        {
            return Some(ARCHIVE_CHANGED);
        }
        if document
            .source
            .location
            .as_ref()
            .is_some_and(|location| location.is_nested())
        {
            return Some("ArcForge cannot update files inside nested archives.");
        }
        if document
            .snapshot
            .require(ArchiveCapability::AddFiles)
            .is_err()
        {
            return Some("ArcForge cannot rewrite archives in this format.");
        }
        let Some(entry) = document.entry(self.entry) else {
            return Some("The original entry has been removed.");
        };
        // The entry ID still identifies the same member of this source
        // revision after a staged rename or move changes its displayed path.
        if entry.kind != EntryKind::File {
            return Some("The original entry has changed.");
        }
        if document
            .edits
            .files()
            .replaced
            .get(&self.entry)
            .is_some_and(|input| Some(input.source.as_path()) != last_staged)
        {
            return Some("A different replacement is already staged for this entry.");
        }
        None
    }
}

/// The ID that a Save gave the file entry `id` of `before`: the one file
/// in the saved archive at the entry's name after staged renames and moves.
fn saved_entry(
    before: &PreparedDocument,
    saved: &PreparedDocument,
    id: EntryId,
) -> Option<EntryId> {
    let entry = before.entry(id)?;
    let renamed = before.edits.changes().renamed.get(&id).cloned();
    let name = renamed.as_deref().unwrap_or(&entry.name.display);
    let mut found = saved
        .snapshot
        .entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::File && entry.name.display == name);
    let first = found.next()?;
    found.next().is_none().then_some(first.id)
}

pub(super) struct Probe {
    path: PathBuf,
    copy: EditorCopy,
    previous: Option<EditorVersion>,
    cancel: CancellationToken,
}

pub(super) struct Observation {
    path: PathBuf,
    cancel: CancellationToken,
    version: Result<Option<EditorVersion>, ArchiveError>,
    dragged_source_unchanged: Option<bool>,
}

impl Probe {
    pub(super) fn observe(self) -> Observation {
        // The editor can hold a lock, move the file out of the way, or
        // replace it during a probe. Any of these restarts settling.
        let version = self
            .copy
            .observe_after(self.previous.as_ref(), &self.cancel);
        let dragged_source_unchanged = match &version {
            Ok(Some(version)) if version.has_fingerprint() => self.copy.dragged_source_unchanged(),
            _ => None,
        };
        Observation {
            path: self.path,
            cancel: self.cancel,
            version,
            dragged_source_unchanged,
        }
    }
}

struct Watch {
    path: PathBuf,
    target: Target,
    copy: EditorCopy,
    cancel: CancellationToken,
    observed: Option<EditorVersion>,
    last_checked: Option<EditorVersion>,
    offered: Option<EditorVersion>,
    pending: Option<EditorVersion>,
    last_staged: Option<PathBuf>,
    /// The version last staged, so a change already in the archive is not
    /// asked about again before a close.
    staged: Option<EditorVersion>,
    /// The version that an in-place Save wrote for the entry. The copy's
    /// original bytes are then a change of their own.
    in_archive: Option<EditorVersion>,
    dragged_source_unchanged: Option<bool>,
    package_reported: bool,
    automatic: bool,
}

impl Watch {
    /// The settled change the user has not decided on: one still to be
    /// offered, or one answered with Not Now.
    fn undecided(&self) -> Option<&EditorVersion> {
        self.pending.as_ref().or_else(|| {
            self.offered.as_ref().filter(|offered| {
                !self
                    .staged
                    .as_ref()
                    .is_some_and(|staged| staged.same_contents(offered))
            })
        })
    }

    /// Why this watch's change cannot be staged now, if it cannot.
    fn problem(
        &self,
        token: u64,
        document: Option<&PreparedDocument>,
        source_changed: bool,
    ) -> Option<&'static str> {
        let original_open = self.target.origin.document == token;
        match (original_open, self.dragged_source_unchanged) {
            (false, Some(true)) => None,
            (false, Some(false)) => Some(ARCHIVE_CHANGED),
            _ => self.target.workspace_conflict(
                token,
                document,
                source_changed,
                self.last_staged.as_deref(),
            ),
        }
    }

    fn observe(&mut self, version: Option<EditorVersion>) {
        let stable = self
            .last_checked
            .as_ref()
            .zip(version.as_ref())
            .is_some_and(|(earlier, current)| earlier.same_version(current));
        self.pending = version.as_ref().and_then(|current| {
            if !stable
                || self
                    .offered
                    .as_ref()
                    .is_some_and(|offered| offered.same_contents(current))
            {
                return None;
            }
            // An intervening stable save ends Not Now, even if the
            // editor briefly restores the original bytes.
            self.offered = None;
            if self
                .in_archive
                .as_ref()
                .is_some_and(|saved| saved.same_contents(current))
            {
                return None;
            }
            match current.matches_original() {
                Some(false) => Some(current.clone()),
                Some(true) if self.last_staged.is_some() || self.in_archive.is_some() => {
                    Some(current.clone())
                }
                _ => None,
            }
        });
        if version.as_ref().is_none_or(EditorVersion::has_fingerprint) {
            self.last_checked.clone_from(&version);
        }
        self.observed = version;
    }
}

#[derive(Default)]
pub(crate) struct EditorWatches {
    watches: VecDeque<Watch>,
    next_probe: Option<Instant>,
    attempt: Option<(Ticket, EditorOffer)>,
    failed: Option<EditorOffer>,
    retry_at: Option<Instant>,
}

impl EditorWatches {
    #[cfg(test)]
    pub(crate) fn sample(&mut self, now: Instant) -> Option<String> {
        let probe = self.probe(now).expect("a scheduled editor copy");
        self.observe(probe.observe())
    }

    pub(super) fn add(&mut self, copy: &TemporaryCopy) {
        for watch in &mut self.watches {
            if watch.target.origin.document == copy.origin().document
                && watch.target.entry == copy.entry()
            {
                watch.automatic = false;
            }
        }
        self.watches.push_back(Watch {
            path: copy.path().to_owned(),
            target: Target {
                origin: copy.origin(),
                source: copy.source().to_owned(),
                revision: copy.source_revision().to_owned(),
                entry: copy.entry(),
            },
            copy: copy.editor_copy(),
            cancel: CancellationToken::default(),
            observed: None,
            last_checked: None,
            offered: None,
            pending: None,
            last_staged: None,
            staged: None,
            in_archive: None,
            dragged_source_unchanged: None,
            package_reported: false,
            automatic: false,
        });
    }

    fn watch_for(&self, token: u64, document: &PreparedDocument, entry: EntryId) -> Option<usize> {
        let mut matches = self.watches.iter().enumerate().filter(|(_, watch)| {
            watch.target.origin.document == token && watch.target.entry == entry
        });
        let (index, watch) = matches.next()?;
        (matches.next().is_none()
            && (watch.automatic
                || watch
                    .target
                    .conflict(document, watch.last_staged.as_deref())
                    .is_none()))
        .then_some(index)
    }

    pub(crate) fn automatic(
        &self,
        token: u64,
        document: &PreparedDocument,
        entry: EntryId,
    ) -> Option<bool> {
        self.watch_for(token, document, entry)
            .map(|index| self.watches[index].automatic)
    }

    pub(crate) fn set_automatic(
        &mut self,
        token: u64,
        document: &PreparedDocument,
        entry: EntryId,
        enabled: bool,
    ) -> bool {
        let Some(index) = self.watch_for(token, document, entry) else {
            return false;
        };
        let watch = &mut self.watches[index];
        if enabled
            && watch
                .target
                .conflict(document, watch.last_staged.as_deref())
                .is_some()
        {
            return false;
        }
        watch.automatic = enabled;
        true
    }

    pub(super) fn retain_owned(&mut self, copies: &[TemporaryCopy]) {
        self.watches.retain(|watch| {
            let owned = copies.iter().any(|copy| copy.path() == watch.path);
            if !owned {
                watch.cancel.cancel();
            }
            owned
        });
        if self
            .failed
            .as_ref()
            .is_some_and(|offer| !copies.iter().any(|copy| copy.path() == offer.path))
        {
            self.failed = None;
        }
    }

    /// After an in-place Save of document `token`, follow each watched entry
    /// into the saved archive, so that a later change can update it again.
    /// An entry that was deleted, or replaced by another file, is not
    /// followed: its copy no longer matches the archive.
    pub(crate) fn follow_save(
        &mut self,
        token: u64,
        before: &PreparedDocument,
        saved: &PreparedDocument,
    ) {
        if before.source.path() != saved.source.path() {
            return;
        }
        for watch in &mut self.watches {
            let target = &mut watch.target;
            if target.origin.document != token
                || target.source != before.source.path()
                || target.revision != before.source.metadata_revision
            {
                continue;
            }
            let replaced = before
                .edits
                .files()
                .replaced
                .get(&target.entry)
                .map(|input| input.source.as_path());
            if replaced.is_some() && replaced != watch.last_staged.as_deref() {
                continue;
            }
            let Some(entry) = saved_entry(before, saved, target.entry) else {
                continue;
            };
            if replaced.is_some() {
                watch.in_archive.clone_from(&watch.staged);
            }
            target.revision.clone_from(&saved.source.metadata_revision);
            target.entry = entry;
            watch.last_staged = None;
        }
    }

    pub(super) fn delay(&self, now: Instant) -> Option<Duration> {
        (!self.watches.is_empty()).then(|| {
            self.next_probe
                .map_or(Duration::ZERO, |next| next.saturating_duration_since(now))
        })
    }

    pub(super) fn probe(&mut self, now: Instant) -> Option<Probe> {
        if !self.delay(now)?.is_zero() {
            return None;
        }
        let watch = self.watches.pop_front()?;
        let probe = Probe {
            path: watch.path.clone(),
            copy: watch.copy.clone(),
            previous: watch.observed.clone(),
            cancel: watch.cancel.clone(),
        };
        self.watches.push_back(watch);
        self.next_probe = Some(now + PROBE_INTERVAL);
        Some(probe)
    }

    pub(super) fn observe(&mut self, observation: Observation) -> Option<String> {
        if observation.cancel.is_cancelled() {
            return None;
        }
        let watch = self
            .watches
            .iter_mut()
            .find(|watch| watch.path == observation.path)?;
        match observation.version {
            Ok(version) => {
                watch.package_reported = false;
                watch.dragged_source_unchanged = observation.dragged_source_unchanged;
                watch.observe(version);
            }
            Err(ArchiveError::Unsupported(reason)) => {
                watch.observe(None);
                if !std::mem::replace(&mut watch.package_reported, true) {
                    return Some(reason);
                }
            }
            Err(_) => watch.observe(None),
        }
        None
    }

    pub(super) fn next_offer(
        &mut self,
        copies: &[TemporaryCopy],
        document_token: u64,
        document: Option<&PreparedDocument>,
        source_changed: bool,
    ) -> Option<EditorOffer> {
        if self.retry_at.is_some_and(|retry| retry > Instant::now()) {
            return None;
        }
        self.retry_at = None;
        let eligible = |watch: &Watch| {
            let version = watch.pending.as_ref()?;
            let original_open = watch.target.origin.document == document_token;
            let problem = watch.problem(document_token, document, source_changed);
            (!original_open || !watch.automatic || version.completed() || problem.is_some())
                .then_some(problem)
        };
        if let Some(offer) = self.failed.take() {
            let newer = self
                .watches
                .iter()
                .any(|watch| watch.path == offer.path && eligible(watch).is_some());
            if !newer {
                return Some(offer);
            }
        }
        let (watch, problem) = self.watches.iter_mut().find_map(|watch| {
            let problem = eligible(watch)?;
            Some((watch, problem))
        })?;
        let copy = copies.iter().find(|copy| copy.path() == watch.path)?;
        let version = watch.pending.take()?;
        watch.offered = Some(version.clone());
        let automatic = watch.target.origin.document == document_token
            && watch.automatic
            && version.completed();
        Some(EditorOffer {
            path: watch.path.clone(),
            label: copy_label(copy),
            archive: archive_label(copy.source()),
            sensitive: copy.sensitivity() == Sensitivity::Sensitive,
            replacement: EditorReplacement {
                target: watch.target.clone(),
                copy: watch.copy.clone(),
                version,
                last_staged: watch.last_staged.clone(),
                reopened: false,
            },
            problem,
            automatic,
        })
    }

    /// Whether the copy at `path` has an undecided change that could be
    /// staged now.
    pub(super) fn can_update(
        &self,
        path: &Path,
        document_token: u64,
        document: Option<&PreparedDocument>,
        source_changed: bool,
    ) -> bool {
        self.watches.iter().any(|watch| {
            watch.path == path
                && watch.undecided().is_some()
                && watch
                    .problem(document_token, document, source_changed)
                    .is_none()
        })
    }

    /// The copies of document `token` with an undecided change that the
    /// document could stage now.
    pub(super) fn undecided(
        &self,
        document_token: u64,
        document: Option<&PreparedDocument>,
        source_changed: bool,
    ) -> Vec<PathBuf> {
        self.watches
            .iter()
            .filter(|watch| {
                watch.target.origin.document == document_token
                    && watch.undecided().is_some()
                    && watch
                        .problem(document_token, document, source_changed)
                        .is_none()
            })
            .map(|watch| watch.path.clone())
            .collect()
    }

    /// The undecided change of `copy` as an offer the user has accepted,
    /// when it can be staged now.
    pub(super) fn accepted_offer(
        &mut self,
        copy: &TemporaryCopy,
        document_token: u64,
        document: Option<&PreparedDocument>,
        source_changed: bool,
    ) -> Option<EditorOffer> {
        let watch = self
            .watches
            .iter_mut()
            .find(|watch| watch.path == copy.path())?;
        if watch
            .problem(document_token, document, source_changed)
            .is_some()
        {
            return None;
        }
        let version = watch.undecided()?.clone();
        watch.pending = None;
        watch.offered = Some(version.clone());
        Some(EditorOffer {
            path: watch.path.clone(),
            label: copy_label(copy),
            archive: archive_label(copy.source()),
            sensitive: copy.sensitivity() == Sensitivity::Sensitive,
            replacement: EditorReplacement {
                target: watch.target.clone(),
                copy: watch.copy.clone(),
                version,
                last_staged: watch.last_staged.clone(),
                reopened: false,
            },
            problem: None,
            automatic: false,
        })
    }

    pub(super) fn stop(&mut self, path: &Path) {
        self.watches.retain(|watch| {
            if watch.path != path {
                return true;
            }
            watch.cancel.cancel();
            false
        });
    }

    pub(super) fn review_again(&mut self, path: &Path) {
        if let Some(watch) = self.watches.iter_mut().find(|watch| watch.path == path) {
            watch.cancel.cancel();
            watch.cancel = CancellationToken::default();
            watch.observed = None;
            watch.last_checked = None;
            watch.pending = None;
            watch.offered = None;
        }
    }

    pub(super) fn suspend(&mut self) {
        for watch in &mut self.watches {
            watch.cancel.cancel();
            watch.cancel = CancellationToken::default();
        }
    }

    pub(super) fn defer(&mut self, offer: EditorOffer) {
        self.failed = Some(offer);
    }

    pub(super) fn retry_alert(&mut self, offer: EditorOffer) -> Duration {
        self.defer(offer);
        self.retry_at = Some(Instant::now() + ALERT_RETRY);
        ALERT_RETRY
    }

    pub(super) fn start_update(&mut self, ticket: Ticket, offer: EditorOffer) {
        self.attempt = Some((ticket, offer));
    }

    pub(crate) fn cancel_update(&mut self) {
        self.attempt = None;
    }

    pub(crate) fn update_finished(
        &mut self,
        ticket: Ticket,
        document_token: u64,
        result: &Result<Completed, ArchiveError>,
    ) -> bool {
        if self
            .attempt
            .as_ref()
            .is_none_or(|(active, _)| *active != ticket)
        {
            return false;
        }
        let (_, mut offer) = self.attempt.take().expect("matching editor update");
        match result {
            Ok(Completed::Edited { document, .. }) => {
                if let Some(watch) = self
                    .watches
                    .iter_mut()
                    .find(|watch| watch.path == offer.path)
                {
                    if offer.replacement.reopened {
                        watch.target.origin.document = document_token;
                    }
                    watch.staged = Some(offer.replacement.version.clone());
                    watch.last_staged = document
                        .edits
                        .files()
                        .replaced
                        .get(&watch.target.entry)
                        .map(|input| input.source.clone());
                }
                true
            }
            Ok(Completed::EditorFileChanged) => {
                self.review_again(&offer.path);
                false
            }
            Err(ArchiveError::Cancelled) => false,
            Err(error) => {
                offer.automatic = false;
                offer.problem = Some(match error {
                    ArchiveError::SourceChanged => ARCHIVE_CHANGED,
                    _ => "ArcForge could not stage this version of the edited file.",
                });
                self.failed = Some(offer);
                false
            }
            Ok(_) => false,
        }
    }
}

#[derive(Clone)]
pub(super) struct EditorOffer {
    pub(super) path: PathBuf,
    label: String,
    /// The archive's file name, which the question may show even for a
    /// decrypted copy whose own name it must not.
    archive: String,
    sensitive: bool,
    pub(super) replacement: EditorReplacement,
    pub(super) problem: Option<&'static str>,
    pub(super) automatic: bool,
}

impl EditorOffer {
    pub(super) fn requires_reopen(&self, token: u64) -> bool {
        token != self.replacement.target.origin.document
    }

    pub(super) fn conflict(
        &self,
        token: u64,
        document: Option<&PreparedDocument>,
        source_changed: bool,
    ) -> Option<&'static str> {
        self.replacement.target.workspace_conflict(
            token,
            document,
            source_changed,
            self.replacement.last_staged.as_deref(),
        )
    }

    pub(super) fn alert(&self, appearance: Appearance) -> NativeAlert {
        let archive = &self.archive;
        let (question, detail, primary, key, kind) = match self.problem {
            Some(problem) => (
                format!("Do you want to keep the changes to {}?", self.label),
                format!(
                    "“{archive}” cannot be updated. {problem} Keep saves the edited file to a place you choose and leaves the archive as it is. Not Now keeps the copy and asks again after the next change."
                ),
                "Keep…",
                'K',
                AlertKind::Warning,
            ),
            None => (
                update_question(&self.label, archive, self.sensitive),
                format!(
                    "The edited file is {}. Finish saving in the other app first. Update stages the change, and saving the archive writes it. Not Now asks again after the next change.",
                    crate::format_bytes(self.replacement.version.size())
                ),
                "Update",
                'U',
                AlertKind::Question,
            ),
        };
        NativeAlert {
            question,
            detail,
            details: None,
            actions: vec![
                AlertAction {
                    label: primary.into(),
                    access_key: key,
                },
                AlertAction {
                    label: "Stop Watching".into(),
                    access_key: 'W',
                },
                AlertAction {
                    label: "Not Now".into(),
                    access_key: 'N',
                },
            ],
            loses_data: false,
            destructive: None,
            document_close: false,
            kind,
            dismiss: Dismiss::Cancel,
            appearance,
            close_requested: None,
        }
    }
}

/// The question names the archive, and the file only when its name is not
/// secret: an alert's text can reach a helper process's command line.
fn update_question(label: &str, archive: &str, sensitive: bool) -> String {
    if sensitive {
        format!("Do you want to update a decrypted file in “{archive}”?")
    } else {
        format!("Do you want to update {label} in “{archive}”?")
    }
}

#[derive(Clone)]
pub(crate) struct EditorReplacement {
    target: Target,
    copy: EditorCopy,
    version: EditorVersion,
    last_staged: Option<PathBuf>,
    reopened: bool,
}

impl EditorReplacement {
    pub(super) fn source(&self) -> &Path {
        &self.target.source
    }

    pub(super) fn check_dragged_source(&self) -> Result<(), ArchiveError> {
        match self.copy.dragged_source_unchanged() {
            Some(true) => Ok(()),
            _ => Err(ArchiveError::SourceChanged),
        }
    }

    pub(super) fn bind_reopened(&mut self, document: &PreparedDocument) -> Option<&'static str> {
        if document
            .edits
            .changes()
            .renamed
            .contains_key(&self.target.entry)
        {
            return Some("The original entry has been renamed.");
        }
        if let Some(problem) = self.target.conflict(document, self.last_staged.as_deref()) {
            return Some(problem);
        }
        self.reopened = true;
        None
    }

    pub(crate) fn check_reopened_source(&self) -> Result<(), ArchiveError> {
        if self.reopened {
            self.check_dragged_source()?;
        }
        Ok(())
    }

    pub(crate) fn entry(&self) -> EntryId {
        self.target.entry
    }

    pub(crate) fn check(&self, document: &PreparedDocument) -> Result<(), ArchiveError> {
        match self.target.conflict(document, self.last_staged.as_deref()) {
            Some(reason) => Err(ArchiveError::Io(reason.into())),
            None => Ok(()),
        }
    }

    pub(crate) fn pin(
        &self,
        cancel: &CancellationToken,
        progress: &mut impl FnMut(u64),
    ) -> Result<Option<StagedInput>, ArchiveError> {
        self.copy.stage_version(&self.version, cancel, progress)
    }

    pub(super) fn export(&self, destination: &Path) -> Result<bool, ArchiveError> {
        self.copy
            .export_version(&self.version, destination, &CancellationToken::default())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_update_question_names_a_decrypted_file_only_by_its_archive() {
        assert_eq!(
            super::update_question("“notes.txt”", "Project.zip", false),
            "Do you want to update “notes.txt” in “Project.zip”?"
        );
        assert_eq!(
            super::update_question("a decrypted file from “Locked.zip”", "Locked.zip", true),
            "Do you want to update a decrypted file in “Locked.zip”?"
        );
    }
}
