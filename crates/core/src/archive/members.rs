//! A session over files that a reader finds in one source and decodes one
//! at a time, as the readers of ARJ and CHM do. The format says what its
//! files are and decodes one; the limits, the cancellation, the previews,
//! extraction and Test are here once.

pub(in crate::archive) mod fields;
pub(in crate::archive) mod forward;
pub(in crate::archive) mod held;
pub(in crate::archive) mod keys;
#[cfg(test)]
pub(in crate::archive) mod test_support;
pub(in crate::archive) mod volumes;
pub(in crate::archive) mod window;

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::{self, Write as _};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use super::derived::Output;
use super::message_export::{MessageList, NO_STORE};
use super::provider::BudgetReader;
use super::registry::{ArchiveSession, EntryAccess, WrittenArchive, unavailable};
use super::self_extracting;
use super::source::{HostFile, Parts, ReadSource, SourceWindow};
use super::{
    ArchiveCapability, ArchiveEdits, ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword,
    ArchiveStream, CancellationToken, ChangeWarning, DownloadMark, EntryId, EntryStream,
    ExtractionSelection, FilenamePolicy, FormatDetail, OpenPhase, OpenProgress, OpenProgressSink,
    PasswordStatus, ProviderMetadataProperties, Publication, ReviewRewrite, RewriteMetadataPreview,
    SkipReason, StreamLimits, StreamProgress, StreamTotals, StreamedEntry, WorkProgressSink,
    ZipReplacementMetadata,
};
use keys::{Keys, Protection, wrong};

/// The most a decoder gives its [`Decoded`] at once, so that a cancel is
/// seen inside a large file.
pub(in crate::archive) const CHUNK: usize = 64 * 1024;

const ENTRY_BYTES: &str = "per-entry streamed output bytes";
const TOTAL_BYTES: &str = "cumulative streamed output bytes";

/// What a file takes to read.
#[derive(Clone, Copy, Debug)]
pub(in crate::archive) struct Costs {
    /// `None` when only decoding shows it.
    pub size: Option<u64>,
    pub packed: u64,
    /// The memory its decoder holds.
    pub memory: u64,
    /// The bytes decoded and dropped to reach it.
    pub before: u64,
}

/// Where a decoder puts what it decodes.
pub(in crate::archive) trait Decoded {
    /// `count` more bytes were decoded only to reach the file.
    fn pass(&mut self, count: u64) -> Result<(), ArchiveError>;
    /// The next bytes of the file, at most [`CHUNK`].
    fn take(&mut self, bytes: &[u8]) -> Result<(), ArchiveError>;
}

/// The files of one format, by entry ID.
pub(in crate::archive) trait MemberFormat:
    fmt::Debug + Send + Sync + 'static
{
    /// The format's name in messages.
    const NAME: &'static str;
    /// Whether each file has a checksum, which `decode` compares.
    const CHECKSUMS: bool;
    /// See [`ArchiveSession::exports_messages`].
    const MESSAGES: bool = false;
    /// Whether ArcForge reads files that have a password.
    const PASSWORDS: bool = false;
    /// Whether the archive has a value that shows a wrong password. Then
    /// [`Self::decrypt`] says itself that a password is wrong, and what
    /// else it finds is damage.
    const CHECKS_PASSWORDS: bool = false;
    /// What a decoder keeps from one file to the next of the same pass.
    /// `decode` takes out what it goes on from, and puts it back only when
    /// the next file can use it, also after damage: the pass can go on then.
    type State: Default;

    /// `None` when there is no such entry.
    fn costs(&self, id: EntryId) -> Option<Costs>;
    fn is_directory(&self, id: EntryId) -> bool;
    /// Why ArcForge does not read this entry, by name. Damage is not one of
    /// the reasons: `decode` reports it.
    fn refusal(&self, id: EntryId) -> Option<&str>;
    /// Whether the refusal of this entry is damage after all, which a format
    /// can find while it lists the entries.
    fn damaged(&self, _id: EntryId) -> bool {
        false
    }
    /// Give all of the entry's bytes to `output`, or fail. The size, and the
    /// checksum of a format that has one, are compared here.
    fn decode(
        &self,
        id: EntryId,
        state: &mut Self::State,
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError>;
    /// What the archive says about a password of this file. A file that
    /// [`Self::refusal`] names has none here.
    fn protection(&self, _id: EntryId) -> Protection {
        Protection::None
    }
    /// [`Self::decode`] of a file that has this password.
    fn decrypt(
        &self,
        id: EntryId,
        _password: &ArchivePassword,
        state: &mut Self::State,
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        self.decode(id, state, reader, output)
    }
    /// Compare a password with the value that [`Self::CHECKS_PASSWORDS`]
    /// promises.
    fn check_password(&self, _password: &ArchivePassword) -> Result<(), ArchiveError> {
        Ok(())
    }
    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties;
    /// The state for a pass whose names are read by `policy`, for a format
    /// with files that have text in the encoding of the names.
    fn state(&self, _policy: &FilenamePolicy) -> Self::State {
        Self::State::default()
    }
    /// [`properties`](Self::properties) with their text read by `policy`.
    fn properties_by(
        &self,
        entry: Option<EntryId>,
        _policy: &FilenamePolicy,
    ) -> ProviderMetadataProperties {
        self.properties(entry)
    }
    fn checks(&self) -> Vec<String>;
    /// How many entries there are. Their IDs count from 0.
    fn count(&self) -> usize;
    /// An entry with its name read by `policy`.
    fn entry(&self, id: EntryId, policy: &FilenamePolicy) -> Option<ArchiveEntry>;

    /// Whether `decode` compares a checksum of this file. A format with
    /// checksums can have a file without one.
    fn checked(&self, _id: EntryId) -> bool {
        Self::CHECKSUMS
    }
    /// Where the bytes of a file are in the source as they are, when it has
    /// no checksum. An archive inside is then read without a copy.
    fn window(&self, _id: EntryId) -> Option<SourceWindow> {
        None
    }
    /// Fail when a file that the entry was read from is no longer the one
    /// that was opened. An archive of hundreds of files checks only those
    /// after an entry, and all of them when the pass ends.
    fn check_source(&self, _id: EntryId, source: &dyn ReadSource) -> Result<(), ArchiveError> {
        source.check_unchanged()
    }
    /// Compare the checksums of the archive besides those of its files, and
    /// say what does not match. `read` is told how many bytes were read for
    /// this so far.
    fn verify_rest(
        &self,
        _reader: &mut BudgetReader,
        _read: &mut dyn FnMut(u64),
    ) -> Result<Option<String>, ArchiveError> {
        Ok(None)
    }
    /// Files beside the archive that it reads and that are not part of it.
    fn shared_inputs(&self) -> Option<&Parts> {
        None
    }
    /// Where the list of files ended early, and why.
    fn damage(&self) -> Option<String> {
        None
    }
    /// How the archive is changed, for a format that ArcForge writes.
    fn edits(&self) -> Option<&dyn MemberEdits> {
        None
    }
    /// What the source holds that the list does not have.
    fn unlisted(&self) -> Option<String> {
        None
    }
    /// What a test and an extraction say of an archive that is not as it
    /// should be and lacks nothing, as sentences.
    fn notes(&self) -> Vec<String> {
        Vec::new()
    }
    /// See [`ArchiveSession::message_files`].
    fn message_files(
        &self,
        _source: &Arc<dyn ReadSource>,
        _selection: &ExtractionSelection,
        _policy: &FilenamePolicy,
        _cancel: &CancellationToken,
    ) -> Result<MessageList, ArchiveError> {
        Err(ArchiveError::Unsupported(NO_STORE.into()))
    }
    /// See [`ArchiveSession::has_messages`].
    fn has_messages(&self, _entry: EntryId) -> bool {
        false
    }
}

/// How a format is changed. [`ArchiveSession`] says what each check and save
/// is for.
pub(in crate::archive) trait MemberEdits {
    fn matches_host_file(&self, file: &HostFile) -> bool;
    fn change_warning(&self, name: &str) -> Option<ChangeWarning>;
    fn input_warnings(&self, edits: ArchiveEdits<'_>) -> Vec<String>;
    fn disabled_reason(&self, capability: ArchiveCapability) -> Option<String>;
    fn check_rename(&self, entry: EntryId, name: &str) -> Result<(), ArchiveError>;
    fn check_new_entries(&self, folder: &str) -> Result<(), ArchiveError>;
    fn check_deletion(&self, entry: EntryId) -> Result<(), ArchiveError>;
    /// What a link leads to once it has the path `name`.
    fn renamed_link(&self, entry: EntryId, name: &str) -> Option<String>;
    fn replacement_metadata(&self, entry: EntryId) -> Result<ZipReplacementMetadata, ArchiveError>;
    fn preview_rewrite(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        cancel: &CancellationToken,
    ) -> Result<RewriteMetadataPreview, ArchiveError>;
    #[expect(clippy::too_many_arguments, reason = "the session's save call")]
    fn save(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        review: Option<&ReviewRewrite<'_>>,
        progress: &WorkProgressSink,
    ) -> Result<WrittenArchive, ArchiveError>;
}

/// The entries of `format`, with their names read by `policy`.
pub(in crate::archive) fn entries<F: MemberFormat>(
    format: &F,
    policy: &FilenamePolicy,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<Vec<ArchiveEntry>, ArchiveError> {
    let total = format.count() as u64;
    let mut seen: HashMap<String, EntryId> = HashMap::new();
    let mut entries = Vec::with_capacity(format.count());
    for id in 0..total {
        if id % 1024 == 0 {
            cancel.check()?;
            progress.report(OpenProgress::entries(OpenPhase::Listing, id, Some(total)));
        }
        let mut entry = format
            .entry(id, policy)
            .ok_or(ArchiveError::EntryNotFound(id))?;
        if let Some(earlier) = seen.get(&entry.name.display) {
            entry.warnings.push(format!(
                "The name also occurs at entry {earlier}. Neither replaces the other: extracting both to one folder is refused, so extract them one at a time."
            ));
        } else {
            seen.insert(entry.name.display.clone(), id);
        }
        entries.push(entry);
    }
    cancel.check()?;
    progress.finish(OpenProgress::entries(
        OpenPhase::Listing,
        total,
        Some(total),
    ));
    Ok(entries)
}

pub(in crate::archive) fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// A comment as text when its bytes say what they are. Another encoding is
/// left to the bytes in Info, as for ZIP.
pub(in crate::archive) fn comment(raw: &[u8]) -> (Option<String>, Option<&'static str>) {
    match std::str::from_utf8(raw) {
        Ok("") | Err(_) => (None, None),
        Ok(text) => (
            Some(text.to_owned()),
            Some(if raw.is_ascii() { "ascii" } else { "utf-8" }),
        ),
    }
}

#[derive(Debug)]
pub(in crate::archive) struct MemberSession<F> {
    pub source: Arc<dyn ReadSource>,
    pub format: F,
    opened_read: u64,
    keys: Keys,
    /// Where the archive starts in its file.
    start: u64,
}

/// Counts what is decoded and gives nothing out.
struct Probe<'a>(&'a mut dyn Decoded);

impl Decoded for Probe<'_> {
    fn pass(&mut self, count: u64) -> Result<(), ArchiveError> {
        self.0.pass(count)
    }

    fn take(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        self.0.pass(bytes.len() as u64)
    }
}

/// A check that a job can cancel, with no output.
struct Check<'a>(&'a CancellationToken);

impl Decoded for Check<'_> {
    fn pass(&mut self, _count: u64) -> Result<(), ArchiveError> {
        self.0.check()
    }

    fn take(&mut self, _bytes: &[u8]) -> Result<(), ArchiveError> {
        self.0.check()
    }
}

impl<F: MemberFormat> MemberSession<F> {
    /// `opened_read` is what opening read of the source.
    pub fn new(source: Arc<dyn ReadSource>, format: F, opened_read: u64) -> Self {
        Self {
            source,
            format,
            opened_read,
            keys: Keys::default(),
            start: 0,
        }
    }

    /// The archive starts at `start` in its file, after a program when that
    /// is not 0.
    pub fn after_program(mut self, start: u64) -> Self {
        self.start = start;
        self
    }

    /// Take the password that the user gave with the archive.
    pub fn with_password(mut self, password: Option<&ArchivePassword>) -> Self {
        if F::PASSWORDS {
            let strongest = (0..self.format.count() as u64)
                .map(|id| self.format.protection(id))
                .max()
                .unwrap_or_default();
            self.keys = Keys::new(strongest, password);
            if let Some(password) = password.filter(|_| F::CHECKS_PASSWORDS)
                && self.format.check_password(password).is_ok()
            {
                self.keys.prove(password);
            }
        }
        self
    }

    /// Give all of an entry's bytes to `output`, with the password when it
    /// needs one.
    fn decode(
        &self,
        id: EntryId,
        state: &mut F::State,
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let password = self.keys.given();
        match (self.format.protection(id), password) {
            (Protection::None, _) => self.format.decode(id, state, reader, output),
            (Protection::Encrypted, None) => {
                Err(ArchiveError::PasswordRequired { entry_id: Some(id) })
            }
            (Protection::Encrypted, Some(password)) => {
                self.decrypt(id, &password, state, reader, output)
            }
            (Protection::Unmarked, None) => {
                self.format
                    .decode(id, state, reader, output)
                    .map_err(|error| match error {
                        ArchiveError::InvalidArchive(problem) => self.keys.suspect(id, problem),
                        error => error,
                    })
            }
            (Protection::Unmarked, Some(password)) => {
                // Nothing says whether the password is for this file. What
                // it gives is compared with the checksum before any of it
                // goes out, so a wrong password gives no data.
                let probe = self.format.decrypt(
                    id,
                    &password,
                    &mut F::State::default(),
                    reader,
                    &mut Probe(output),
                );
                match probe {
                    Ok(()) => self.decrypt(id, &password, state, reader, output),
                    Err(ArchiveError::InvalidArchive(_)) => self
                        .format
                        .decode(id, state, reader, output)
                        .map_err(wrong(id)),
                    Err(error) => Err(error),
                }
            }
        }
    }

    fn decrypt(
        &self,
        id: EntryId,
        password: &ArchivePassword,
        state: &mut F::State,
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let result = self.format.decrypt(id, password, state, reader, output);
        if F::CHECKS_PASSWORDS {
            result?;
        } else {
            result.map_err(wrong(id))?;
        }
        if self.costs(id)?.packed > 0 {
            self.keys.prove(password);
        }
        Ok(())
    }

    /// A file with a password that is quick to read.
    fn smallest_encrypted(&self) -> Option<EntryId> {
        (0..self.format.count() as u64)
            .filter(|&id| self.format.protection(id) == Protection::Encrypted)
            .min_by_key(|&id| self.format.costs(id).map_or(u64::MAX, |costs| costs.packed))
    }

    fn costs(&self, id: EntryId) -> Result<Costs, ArchiveError> {
        self.format.costs(id).ok_or(ArchiveError::EntryNotFound(id))
    }

    fn allowed(&self, id: EntryId) -> Result<(), ArchiveError> {
        match self.format.refusal(id) {
            None => Ok(()),
            Some(reason) if self.format.damaged(id) => {
                Err(ArchiveError::InvalidArchive(reason.to_owned()))
            }
            Some(reason) => Err(ArchiveError::Unsupported(reason.to_owned())),
        }
    }

    /// `properties`, and for the archive what the session knows about it:
    /// the program in front of it and the password.
    fn with_facts(
        &self,
        entry: Option<EntryId>,
        mut properties: ProviderMetadataProperties,
    ) -> ProviderMetadataProperties {
        if entry.is_none() {
            let details = self_extracting::details(self.start);
            properties.format_details.splice(0..0, details);
            if let Some(summary) = self.keys.status().summary(false) {
                let password = FormatDetail::new("Password", summary.to_owned());
                properties.format_details.push(password);
            }
        }
        properties
    }

    fn stream_reader(&self, limits: &StreamLimits, cancel: &CancellationToken) -> BudgetReader {
        let reads = ArchiveLimits {
            max_read_bytes: limits.max_read_bytes,
            operation_timeout: limits.operation_timeout,
            ..ArchiveLimits::default()
        };
        BudgetReader::over_source(Arc::clone(&self.source), None, &reads, cancel)
    }
}

/// The bytes of a preview.
struct Preview<'a> {
    bytes: Vec<u8>,
    passed: u64,
    costs: Costs,
    /// The most bytes that a preview has.
    most: u64,
    cancel: &'a CancellationToken,
    progress: &'a OpenProgressSink,
}

impl Preview<'_> {
    fn report(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        self.progress.report(
            OpenProgress::bytes(OpenPhase::Copying, self.bytes.len() as u64, self.costs.size)
                .decoded(
                    self.passed,
                    (self.costs.before > 0).then_some(self.costs.before),
                ),
        );
        Ok(())
    }
}

impl Decoded for Preview<'_> {
    fn pass(&mut self, count: u64) -> Result<(), ArchiveError> {
        self.passed = self.passed.saturating_add(count);
        self.report()
    }

    fn take(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        if bytes.len() as u64 > self.most.saturating_sub(self.bytes.len() as u64) {
            return Err(ArchiveError::LimitExceeded("preview bytes".into()));
        }
        self.bytes
            .try_reserve(bytes.len())
            .map_err(|_| ArchiveError::LimitExceeded("preview memory".into()))?;
        self.bytes.extend_from_slice(bytes);
        self.report()
    }
}

impl<F: MemberFormat> ArchiveSession for MemberSession<F> {
    fn matches_host_file(&self, file: &HostFile) -> bool {
        self.format
            .edits()
            .is_some_and(|edits| edits.matches_host_file(file))
    }

    fn change_warning(&self, name: &str) -> Option<ChangeWarning> {
        self.format.edits()?.change_warning(name)
    }

    fn input_warnings(&self, edits: ArchiveEdits<'_>) -> Vec<String> {
        self.format
            .edits()
            .map(|format| format.input_warnings(edits))
            .unwrap_or_default()
    }

    fn disabled_reason(&self, capability: ArchiveCapability) -> Option<String> {
        self.format.edits()?.disabled_reason(capability)
    }

    /// The files beside the archive are not part of it.
    fn saves_alone(&self) -> bool {
        self.format.edits().is_some()
    }

    fn check_rename(&self, entry: EntryId, name: &str) -> Result<(), ArchiveError> {
        match self.format.edits() {
            Some(edits) => edits.check_rename(entry, name),
            None => Err(unavailable(ArchiveCapability::Rename)),
        }
    }

    fn edits_links(&self) -> bool {
        self.format.edits().is_some()
    }

    fn renamed_link(&self, entry: EntryId, name: &str) -> Option<String> {
        self.format.edits()?.renamed_link(entry, name)
    }

    fn check_new_entries(&self, folder: &str) -> Result<(), ArchiveError> {
        self.format
            .edits()
            .map_or(Ok(()), |edits| edits.check_new_entries(folder))
    }

    fn check_deletion(&self, entry: EntryId) -> Result<(), ArchiveError> {
        self.format
            .edits()
            .map_or(Ok(()), |edits| edits.check_deletion(entry))
    }

    /// The ZIP write profile does not cover these saves.
    fn save_limits(&self, profile: &StreamLimits) -> StreamLimits {
        if self.format.edits().is_some() {
            StreamLimits::user_started()
        } else {
            profile.clone()
        }
    }

    fn preview_replacement_metadata(
        &self,
        entry: EntryId,
        _edits: ArchiveEdits<'_>,
        _mode: u32,
    ) -> Result<ZipReplacementMetadata, ArchiveError> {
        match self.format.edits() {
            Some(edits) => edits.replacement_metadata(entry),
            None => Err(unavailable(ArchiveCapability::AddFiles)),
        }
    }

    fn preview_rewrite(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        _limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<RewriteMetadataPreview, ArchiveError> {
        match self.format.edits() {
            Some(format) => format.preview_rewrite(policy, edits, destination, publication, cancel),
            None => Err(unavailable(ArchiveCapability::SaveCopy)),
        }
    }

    fn save_copy_reviewed(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        review: Option<&ReviewRewrite<'_>>,
        progress: &WorkProgressSink,
    ) -> Result<WrittenArchive, ArchiveError> {
        match self.format.edits() {
            Some(format) => format.save(
                policy,
                edits,
                destination,
                publication,
                limits,
                cancel,
                review,
                progress,
            ),
            None => Err(unavailable(ArchiveCapability::SaveCopy)),
        }
    }

    fn metadata_properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        self.with_facts(entry, self.format.properties(entry))
    }

    fn unlock(
        &self,
        password: &ArchivePassword,
        _entry: Option<EntryId>,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        if !self.keys.takes_one() {
            return Err(ArchiveError::Unsupported(format!(
                "ArcForge has no use for a password in this {} archive",
                F::NAME
            )));
        }
        cancel.check()?;
        // Without a value to check it with, only reading a file does.
        self.format.check_password(password)?;
        self.keys.give(password);
        if F::CHECKS_PASSWORDS {
            self.keys.prove(password);
        }
        Ok(())
    }

    fn unlock_for_extraction(
        &self,
        password: &ArchivePassword,
        entry: Option<EntryId>,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        let encrypted = |id: &EntryId| self.format.protection(*id) == Protection::Encrypted;
        if let Some(id) = entry
            .filter(encrypted)
            .or_else(|| self.smallest_encrypted())
            .filter(|_| !F::CHECKS_PASSWORDS)
        {
            limits.decoder_memory.check(self.costs(id)?.memory)?;
            let mut reader = self.stream_reader(limits, cancel);
            self.format
                .decrypt(
                    id,
                    password,
                    &mut F::State::default(),
                    &mut reader,
                    &mut Check(cancel),
                )
                .map_err(wrong(id))?;
        }
        self.unlock(password, entry, cancel)
    }

    fn password_status(&self) -> PasswordStatus {
        self.keys.status()
    }

    fn may_need_password(&self, id: EntryId) -> bool {
        self.keys.suspects(id)
    }

    fn password_was_asked(&self) {
        self.keys.clear_suspects();
    }

    fn forget_password(&self) {
        self.keys.forget();
    }

    fn password_for_reopen(&self) -> Option<ArchivePassword> {
        self.keys.given()
    }

    fn metadata_properties_by(
        &self,
        entry: Option<EntryId>,
        policy: &FilenamePolicy,
    ) -> ProviderMetadataProperties {
        self.with_facts(entry, self.format.properties_by(entry, policy))
    }

    fn bytes_read_opening(&self) -> Option<u64> {
        Some(self.opened_read)
    }

    fn verify_metadata(
        &self,
        _limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        cancel.check()?;
        self.source.check_unchanged()
    }

    fn check_entry(&self, access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        self.costs(id)?;
        self.allowed(id)?;
        if access == EntryAccess::Preview && self.format.is_directory(id) {
            return Err(ArchiveError::Unsupported(format!(
                "Select a regular {} file to preview.",
                F::NAME
            )));
        }
        if self.format.protection(id) == Protection::Encrypted && self.keys.given().is_none() {
            return Err(ArchiveError::PasswordRequired { entry_id: Some(id) });
        }
        Ok(())
    }

    fn extraction_skip(&self, id: EntryId) -> Option<SkipReason> {
        self.format.refusal(id).map(|_| SkipReason::NotRead)
    }

    fn unread_reason(&self, id: EntryId) -> Option<Cow<'_, str>> {
        self.format.refusal(id).map(Cow::Borrowed)
    }

    fn copy_workspace(&self, id: EntryId) -> Result<u64, ArchiveError> {
        Ok(self.costs(id)?.memory + CHUNK as u64)
    }

    fn preview_within(&self, id: EntryId, limits: &ArchiveLimits) -> bool {
        self.costs(id).is_ok_and(|costs| {
            costs.before <= limits.max_preview_bytes
                && limits.decoder_memory.check(costs.memory).is_ok()
        })
    }

    fn decoded_before(&self, id: EntryId) -> u64 {
        self.costs(id).map_or(0, |costs| costs.before)
    }

    fn preview_checks_data(&self) -> bool {
        F::CHECKSUMS
    }

    fn preview_with_integrity(
        &self,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<(Vec<u8>, bool), ArchiveError> {
        let bytes = self.preview_with_progress(entry, policy, limits, cancel, progress)?;
        Ok((bytes, self.format.checked(entry)))
    }

    fn entry_window(&self, id: EntryId) -> Result<Option<SourceWindow>, ArchiveError> {
        self.source.check_unchanged()?;
        let Some(window) = self.format.window(id) else {
            return Ok(None);
        };
        // An archive after a program is only found in a file of its own.
        let mut start = [0; 16];
        let read = self.source.read_at(window.start(), &mut start)?;
        let start = &start[..read];
        let named = || {
            let entry = self.format.entry(id, &FilenamePolicy::default());
            entry.is_some_and(|entry| {
                self_extracting::old_program(&entry.name.display, start).is_some()
            })
        };
        let program = start.starts_with(b"MZ") || named();
        Ok(Some(window).filter(|window| !program && window.len() < self.source.len()))
    }

    fn source_length(&self) -> Option<u64> {
        (!self.volume_files().is_empty()).then(|| self.source.len())
    }

    fn volume_files(&self) -> Vec<PathBuf> {
        if self.source.joined_parts() > 1 {
            self.source.set_files()
        } else {
            Vec::new()
        }
    }

    fn shared_inputs(&self) -> Option<&Parts> {
        self.format.shared_inputs()
    }

    fn checks(&self) -> Vec<String> {
        self.format.checks()
    }

    fn damage(&self) -> Option<String> {
        self.format.damage()
    }

    fn verify_rest(
        &self,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        read: &mut dyn FnMut(u64),
    ) -> Result<(Option<String>, u64), ArchiveError> {
        let mut reader = self.stream_reader(limits, cancel);
        let damage = self.format.verify_rest(&mut reader, read)?;
        Ok((damage, reader.bytes_read()))
    }

    fn unlisted_part(&self) -> Option<String> {
        self.format.damage().or_else(|| self.format.unlisted())
    }

    fn found_while_reading(&self) -> Vec<String> {
        self.format.notes()
    }

    fn message_files(
        &self,
        selection: &ExtractionSelection,
        policy: &FilenamePolicy,
        cancel: &CancellationToken,
    ) -> Result<MessageList, ArchiveError> {
        self.format
            .message_files(&self.source, selection, policy, cancel)
    }

    fn exports_messages(&self) -> bool {
        F::MESSAGES
    }

    fn has_messages(&self, entry: EntryId) -> bool {
        self.format.has_messages(entry)
    }

    fn reinterpret(
        &self,
        policy: &FilenamePolicy,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Vec<ArchiveEntry>, ArchiveError> {
        policy.validate().map_err(ArchiveError::Unsupported)?;
        entries(&self.format, policy, cancel, progress)
    }

    fn preview(
        &self,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ArchiveError> {
        self.preview_with_progress(entry, policy, limits, cancel, &OpenProgressSink::default())
    }

    fn preview_with_progress(
        &self,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Vec<u8>, ArchiveError> {
        self.check_entry(EntryAccess::Preview, entry)?;
        let costs = self.costs(entry)?;
        if costs
            .size
            .is_some_and(|size| size > limits.max_preview_bytes)
            || costs.packed > limits.max_preview_compressed_bytes
        {
            return Err(ArchiveError::LimitExceeded(format!(
                "{} preview bytes",
                F::NAME
            )));
        }
        limits.decoder_memory.check(costs.memory)?;
        self.verify_metadata(limits, cancel)?;
        let mut reader = BudgetReader::over_source(Arc::clone(&self.source), None, limits, cancel);
        let mut preview = Preview {
            bytes: Vec::new(),
            passed: 0,
            costs,
            most: limits.max_preview_bytes,
            cancel,
            progress,
        };
        self.decode(
            entry,
            &mut self.format.state(policy),
            &mut reader,
            &mut preview,
        )?;
        self.source.check_unchanged()?;
        Ok(preview.bytes)
    }

    fn begin_stream<'a>(
        &'a self,
        policy: &'a FilenamePolicy,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        cancel.check()?;
        self.source.check_unchanged()?;
        let started = Instant::now();
        Ok(Box::new(Members {
            session: self,
            reader: self.stream_reader(limits, cancel),
            state: self.format.state(policy),
            limits: limits.clone(),
            cancel: cancel.clone(),
            deadline: limits.deadline(started),
            totals: StreamTotals::default(),
            failure: None,
            entry_error: false,
        }))
    }
}

/// One pass over the entries of a session.
struct Members<'a, F: MemberFormat> {
    session: &'a MemberSession<F>,
    reader: BudgetReader,
    state: F::State,
    limits: StreamLimits,
    cancel: CancellationToken,
    deadline: Option<Instant>,
    totals: StreamTotals,
    /// What ended the pass.
    failure: Option<ArchiveError>,
    /// The failure is in one entry's own data, so the caller can go on with
    /// the others.
    entry_error: bool,
}

/// Output of one entry, with the bytes dropped on the way to it.
struct Entry<'a> {
    output: Output<'a>,
    /// The most bytes that the entry can still have, and what they are.
    most: (u64, &'static str),
    discarded: &'a mut u64,
}

impl Decoded for Entry<'_> {
    fn pass(&mut self, count: u64) -> Result<(), ArchiveError> {
        *self.discarded = self.discarded.saturating_add(count);
        self.output.check()?;
        self.output.send(&[], *self.discarded)
    }

    fn take(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        // The size of an entry can be unknown before it is decoded.
        let (most, name) = self.most;
        if bytes.len() as u64 > most.saturating_sub(*self.output.written) {
            return Err(ArchiveError::LimitExceeded(name.into()));
        }
        self.output.send(bytes, *self.discarded)
    }
}

impl<F: MemberFormat> Members<'_, F> {
    fn check(&self) -> Result<(), ArchiveError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        self.reader.check()
    }

    /// Check one more entry of `costs` after `entries` entries of `total`
    /// bytes, and return the new total.
    fn allow(&self, costs: Costs, entries: u64, total: u64) -> Result<u64, ArchiveError> {
        self.reader.check()?;
        if entries >= self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("streamed entry count".into()));
        }
        let size = costs.size.unwrap_or(0);
        if size > self.limits.max_entry_bytes {
            return Err(ArchiveError::LimitExceeded(ENTRY_BYTES.into()));
        }
        self.limits.decoder_memory.check(costs.memory)?;
        total
            .checked_add(size)
            .filter(|&sum| sum <= self.limits.max_total_bytes)
            .ok_or_else(|| ArchiveError::LimitExceeded(TOTAL_BYTES.into()))
    }

    fn read(
        &mut self,
        id: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        let costs = self.session.costs(id)?;
        let base = self.totals.bytes_written;
        self.allow(costs, self.totals.entries, base)?;
        self.session.allowed(id)?;
        let total = self.limits.max_total_bytes.saturating_sub(base);
        let most = if total < self.limits.max_entry_bytes {
            (total, TOTAL_BYTES)
        } else {
            (self.limits.max_entry_bytes, ENTRY_BYTES)
        };
        let mut written = 0;
        let result = self.session.decode(
            id,
            &mut self.state,
            &mut self.reader,
            &mut Entry {
                output: Output {
                    entry: id,
                    size: costs.size.unwrap_or(0),
                    base,
                    written: &mut written,
                    sink,
                    progress,
                    cancel: &self.cancel,
                    deadline: self.deadline,
                },
                most,
                discarded: &mut self.totals.bytes_discarded,
            },
        );
        self.totals.bytes_written = base.saturating_add(written);
        result?;
        // A format without checksums has nothing else to show that the
        // source was replaced while it was read.
        self.session
            .format
            .check_source(id, &*self.session.source)?;
        self.totals.entries += 1;
        Ok(StreamedEntry {
            entry_id: id,
            bytes_written: written,
            crc32_verified: self.session.format.checked(id),
        })
    }
}

impl<F: MemberFormat> EntryStream for Members<'_, F> {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        let result: Result<(), ArchiveError> = (|| {
            self.check()?;
            self.session.source.check_unchanged()?;
            let mut total = self.totals.bytes_written;
            let locked = self.session.keys.given().is_none();
            for (count, id) in (self.totals.entries..).zip(entries) {
                total = self.allow(self.session.costs(id)?, count, total)?;
                if locked && self.session.format.protection(id) == Protection::Encrypted {
                    return Err(ArchiveError::PasswordRequired { entry_id: Some(id) });
                }
            }
            Ok(())
        })();
        if let Err(error) = &result {
            self.failure = Some(error.clone());
        }
        result
    }

    fn copy_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.check()?;
        let result = self.read(entry, sink, progress);
        if let Err(error) = &result {
            self.failure = Some(error.clone());
            self.entry_error = matches!(
                error,
                ArchiveError::InvalidArchive(_)
                    | ArchiveError::Unsupported(_)
                    | ArchiveError::DamagedOrEncrypted { .. }
                    | ArchiveError::PasswordRequired { .. }
                    | ArchiveError::WrongPassword { .. }
            );
        }
        result
    }

    fn resume_after_entry_error(&mut self) -> bool {
        if !std::mem::take(&mut self.entry_error) {
            return false;
        }
        self.failure = None;
        true
    }

    fn totals(&self) -> StreamTotals {
        StreamTotals {
            bytes_read: self.reader.bytes_read(),
            ..self.totals
        }
    }

    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        if let Some(origin) = self.session.source.image_origin() {
            return origin.mark();
        }
        if let Some(file) = self.session.source.host_window().transpose()? {
            return Ok(DownloadMark::read(&file.file, &file.path)?);
        }
        Ok(None)
    }

    fn finish(self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        self.check()?;
        self.session.source.check_unchanged()?;
        Ok(self.totals())
    }
}
