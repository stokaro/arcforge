//! Observe editor saves on the temporary-copy worker and stage an explicit,
//! stable version through the same history and writer as other edits.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use arcforge_core::archive::temporary::{CopyOrigin, EditorCopy, EditorVersion};
use arcforge_core::archive::{
    ArchiveCapability, ArchiveError, CancellationToken, EntryId, EntryKind, StagedInput,
};
use arcforge_core::settings::Appearance;

use super::{TemporaryCopy, copy_label};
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
    name: String,
}

impl Target {
    fn conflict(
        &self,
        document: &PreparedDocument,
        last_staged: Option<&Path>,
    ) -> Option<&'static str> {
        if self.source != document.source.path()
            || self.revision != document.source.metadata_revision
        {
            return Some("The original archive has changed.");
        }
        if document
            .source
            .location
            .as_ref()
            .is_some_and(|location| location.is_nested())
        {
            return Some("Changes to files in nested archives cannot be imported.");
        }
        if document
            .snapshot
            .require(ArchiveCapability::AddFiles)
            .is_err()
        {
            return Some("This archive does not support replacing files.");
        }
        let Some(entry) = document.entry(self.entry) else {
            return Some("The original entry has been removed.");
        };
        if entry.kind != EntryKind::File || entry.name.display != self.name {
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

pub(super) struct Probe {
    path: PathBuf,
    copy: EditorCopy,
    previous: Option<EditorVersion>,
    cancel: CancellationToken,
}

pub(super) struct Observation {
    path: PathBuf,
    version: Result<Option<EditorVersion>, ArchiveError>,
}

impl Probe {
    pub(super) fn observe(self) -> Observation {
        // The editor can hold a lock, move the file out of the way, or
        // replace it during a probe. Any of these restarts settling.
        let version = self
            .copy
            .observe_after(self.previous.as_ref(), &self.cancel);
        Observation {
            path: self.path,
            version,
        }
    }
}

struct Watch {
    path: PathBuf,
    target: Target,
    copy: EditorCopy,
    cancel: CancellationToken,
    observed: Option<EditorVersion>,
    offered: Option<EditorVersion>,
    pending: Option<EditorVersion>,
    last_staged: Option<PathBuf>,
    package_reported: bool,
}

impl Watch {
    fn observe(&mut self, version: Option<EditorVersion>) {
        let stable = self
            .observed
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
            // An intervening stable save ends Ignore Once, even if the
            // editor briefly restores the original bytes.
            self.offered = None;
            match current.matches_original() {
                Some(false) => Some(current.clone()),
                Some(true) if self.last_staged.is_some() => Some(current.clone()),
                _ => None,
            }
        });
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

    pub(super) fn add(&mut self, copy: &TemporaryCopy, name: String) {
        self.watches.push_back(Watch {
            path: copy.path().to_owned(),
            target: Target {
                origin: copy.origin(),
                source: copy.source().to_owned(),
                revision: copy.source_revision().to_owned(),
                entry: copy.entry(),
                name,
            },
            copy: copy.editor_copy(),
            cancel: CancellationToken::default(),
            observed: None,
            offered: None,
            pending: None,
            last_staged: None,
            package_reported: false,
        });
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
        let watch = self
            .watches
            .iter_mut()
            .find(|watch| watch.path == observation.path)?;
        match observation.version {
            Ok(version) => {
                watch.package_reported = false;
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
        if let Some(offer) = self.failed.take() {
            let newer = self
                .watches
                .iter()
                .any(|watch| watch.path == offer.path && watch.pending.is_some());
            if !newer {
                return Some(offer);
            }
        }
        let watch = self
            .watches
            .iter_mut()
            .find(|watch| watch.pending.is_some())?;
        let copy = copies.iter().find(|copy| copy.path() == watch.path)?;
        let version = watch.pending.take()?;
        watch.offered = Some(version.clone());
        let mut offer = EditorOffer {
            path: watch.path.clone(),
            label: copy_label(copy),
            replacement: EditorReplacement {
                target: watch.target.clone(),
                copy: watch.copy.clone(),
                version,
                last_staged: watch.last_staged.clone(),
            },
            problem: None,
        };
        offer.problem = offer.conflict(document_token, document, source_changed);
        Some(offer)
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
                offer.problem = Some(match error {
                    ArchiveError::SourceChanged => "The original archive has changed.",
                    _ => "ArcForge could not stage this version of the edited file.",
                });
                self.failed = Some(offer);
                false
            }
            Ok(_) => false,
        }
    }
}

pub(super) struct EditorOffer {
    pub(super) path: PathBuf,
    label: String,
    pub(super) replacement: EditorReplacement,
    pub(super) problem: Option<&'static str>,
}

impl EditorOffer {
    pub(super) fn conflict(
        &self,
        token: u64,
        document: Option<&PreparedDocument>,
        source_changed: bool,
    ) -> Option<&'static str> {
        let replacement = &self.replacement;
        if token != replacement.target.origin.document {
            return Some("The original archive is no longer open in this document.");
        }
        let Some(document) = document else {
            return Some("The original archive is no longer open in this document.");
        };
        if source_changed {
            return Some("The original archive has changed.");
        }
        replacement
            .target
            .conflict(document, replacement.last_staged.as_deref())
    }

    pub(super) fn alert(&self, appearance: Appearance) -> NativeAlert {
        let (question, detail, primary, key, kind) = match self.problem {
            Some(problem) => (
                format!("Keep the changes to {}?", self.label),
                format!(
                    "{problem} You can save the edited file separately. Ignore Once keeps the copy and watches for the next save."
                ),
                "Save Copy…",
                's',
                AlertKind::Warning,
            ),
            None => (
                format!("Update the archive with changes to {}?", self.label),
                format!(
                    "The edited file is {}. Finish saving in the other app before updating. ArcForge stages this change for your next archive save.",
                    crate::format_bytes(self.replacement.version.size())
                ),
                "Update Archive",
                'u',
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
                    access_key: 'w',
                },
                AlertAction {
                    label: "Ignore Once".into(),
                    access_key: 'i',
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

#[derive(Clone)]
pub(crate) struct EditorReplacement {
    target: Target,
    copy: EditorCopy,
    version: EditorVersion,
    last_staged: Option<PathBuf>,
}

impl EditorReplacement {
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
