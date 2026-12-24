//! A bounded adapter around the pinned zip crate's duplicate-preserving
//! iterator. The small header reads retain original evidence and validate the
//! allocation and range boundaries. The iterator checks our header fields
//! once. Plain Stored and Deflate reads use that same checked record.

mod added;
pub(in crate::archive) use added::{InputFolders, VerifiedFile, copy_verified};
// Only the CAB, RAR, 7z and WIM writers, which Unpacker Free leaves out, check
// a folder input this way; ZIP and TAR keep it open through `InputFolders`.
#[cfg(not(arcforge_variant = "unpacker-free"))]
pub(in crate::archive) use added::verify_directory;
mod create;
mod crypt;
#[cfg(not(arcforge_variant = "unpacker-free"))]
pub(in crate::archive) mod embedded;
mod entry_data;

pub(super) use create::{
    check_zip_creation, check_zip_destination, create_guarded as create_zip_guarded, create_zip,
    create_zip_at, new_zip_destination,
};
mod file_metadata;
mod headers;
mod io;
mod package;
mod payload;
mod preview_range;
#[cfg(test)]
mod preview_range_research;
mod representation;
mod rewrite;
pub(in crate::archive) use file_metadata::{CarriedMark, RewriteFileStamp, copy_download_mark};
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(in crate::archive) use file_metadata::{list_attributes, read_attribute};
pub(in crate::archive) use rewrite::{
    ExistingTarget, FileReview, ReviewBinding, StagingZip, carry_file_metadata, review_id,
    verify_reviewed_stage,
};
#[cfg(test)]
pub(in crate::archive) use rewrite::{
    INTRUDE_AFTER_LINK, INTRUDE_BEFORE_RENAME, Placement, test_file_system,
};
mod stream;

#[cfg(test)]
thread_local! {
    /// Tests on the calling thread can request a deterministic result
    /// from a real worker, even on a runner with just one logical CPU.
    pub(super) static DEFLATE_HITS: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) use rewrite::rewrite_edits_for_test as save_edits_with_publish_hook;
#[cfg(test)]
pub(super) use rewrite::rewrite_for_test as save_with_publish_hook;
#[cfg(test)]
pub(super) use rewrite::{
    fail_next_link, fail_next_replace, lose_next_link_reply, lose_next_replace_reply,
    pause_after_next_publication_stamp, pause_after_publication_stamp,
    rewrite_publication_for_test as save_publication_with_hook,
    rewrite_revalidated_for_test as save_revalidated_with_hook,
};

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fs::{self, File, Metadata};
use std::hash::BuildHasher as _;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Instant, SystemTime};

use same_file::Handle;

pub use file_metadata::DownloadMark;
pub(super) use file_metadata::EXTRACTED_MARK_NOT_KEPT;
use sha2::{Digest, Sha256};
use zip::read::{ArchiveOffset, Config};
use zip::unstable::read::ZipIterable;

use super::source::{ReadMeter, ReadSource};
use super::{
    ArchiveCapabilities, ArchiveCapability, ArchiveContents, ArchiveEdits, ArchiveEntry,
    ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSession, ArchiveStream, CancellationToken,
    CommentChoice, DecoderMemory, EntryAccess, EntryChecksum, EntryFacts, EntryId, EntryKind,
    EntryLink, FilenameChoice, FilenamePolicy, FormatCapabilities, HeaderNameEvidence,
    ModifiedTime, NameState, OpenPhase, OpenProgress, OpenProgressSink, OpenedArchive,
    PasswordStatus, ProviderDescriptor, ProviderSource, Publication, StreamLimits,
    Utf8EntryMetadata, WrittenArchive, resolve_names,
};
use crate::settings::hex_encode as hex;
use crypt::Encryption;
use headers::{
    CentralRecord, Footer, LocalRecord, checked_end, invalid, preflight, read_central, read_local,
    u16_at, u32_at, u64_at, zip64_extra, zip64_value,
};
pub(super) use io::BudgetReader;
#[cfg(test)]
pub(super) use io::spill_at_for_tests;
use payload::{Access, Plain, SessionPassword};

/// The methods ArcForge reads.
const CODECS: &[(u16, &str)] = &[
    (0, "stored"),
    (8, "deflate"),
    (9, "deflate64"),
    (12, "bzip2"),
    (14, "lzma"),
    (93, "zstd"),
    (95, "xz"),
    (98, "ppmd"),
];
/// The methods ArcForge compresses with: the two that every program reads,
/// Windows Explorer and macOS Archive Utility among them.
const WRITE_CODECS: &[&str] = &["stored", "deflate"];

/// The codec identity of a ZIP method, as in the support records.
pub(super) fn codec_name(method: u16) -> String {
    CODECS.iter().find(|&&(id, _)| id == method).map_or_else(
        || format!("zip-method-{method}"),
        |&(_, name)| name.to_owned(),
    )
}

const EDITING: &[ArchiveCapability] = &[
    ArchiveCapability::Delete,
    ArchiveCapability::Rename,
    ArchiveCapability::EditComment,
    ArchiveCapability::NewFolder,
    ArchiveCapability::AddFiles,
    ArchiveCapability::CopyEntries,
    ArchiveCapability::ChangePassword,
    ArchiveCapability::ConvertFilenames,
    ArchiveCapability::SaveCopy,
    ArchiveCapability::ReplaceArchive,
];

const APK_SIGNED: &str = "this Android package is signed as a whole, so any change would make its signature invalid. Sign a new package after changing its files with the Android tools";

pub(super) struct ZipProvider;

impl ZipProvider {
    fn written_capabilities(source: &SourceState) -> ArchiveCapabilities {
        let mut descriptor = <Self as super::ArchiveProvider>::descriptor(&Self);
        let format = descriptor.variants.remove(usize::from(source.uses_zip64()));
        ArchiveCapabilities::new(&descriptor, format).with_disabled(source.disabled_edits())
    }
}

impl super::ArchiveProvider for ZipProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let read = [
            ArchiveCapability::List,
            ArchiveCapability::Info,
            ArchiveCapability::Preview,
            ArchiveCapability::Extract,
            ArchiveCapability::Create,
            ArchiveCapability::ReinterpretNames,
            ArchiveCapability::Test,
            ArchiveCapability::Hash,
        ];
        let codecs: Vec<_> = CODECS.iter().map(|&(_, name)| name.to_owned()).collect();
        let zip = FormatCapabilities {
            id: "zip".into(),
            label: "ZIP".into(),
            extension: "zip".into(),
            operations: read.iter().chain(EDITING).copied().collect(),
            preview_compression: codecs.clone(),
            extraction_compression: codecs,
            write_compression: WRITE_CODECS.iter().map(|&name| name.to_owned()).collect(),
            encrypted_content: true,
            // A split ZIP's files are read as one archive (#491).
            multi_disk: true,
            write_encryption: vec![crypt::WRITTEN_CIPHER.into()],
            encrypted_headers: false,
            solid_streams: false,
            metadata_policies: super::zip_metadata::policy::ZIP_METADATA_POLICIES.to_vec(),
            write: true,
        };
        let zip64 = FormatCapabilities {
            id: "zip64".into(),
            label: "ZIP64".into(),
            ..zip.clone()
        };
        ProviderDescriptor {
            id: "zip-rs".into(),
            version: "9.10.1".into(),
            variants: vec![zip, zip64],
        }
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        matches!(
            prefix.get(..4),
            Some(b"PK\x03\x04" | b"PK\x05\x06" | b"PK\x06\x06" | b"PK\x07\x08")
        )
    }

    fn recognized_format(&self, _name: &str, _prefix: &[u8]) -> Option<String> {
        // ZIP64 shows in the end records, which opening reads.
        Some("zip".into())
    }

    fn reads_windows(&self) -> bool {
        true
    }

    fn reads_sets(&self) -> bool {
        true
    }

    fn reads_lent(&self) -> bool {
        true
    }

    fn meters_reads(&self) -> bool {
        true
    }

    fn open_window(
        &self,
        source: ProviderSource,
        window: super::source::SourceWindow,
        meter: &super::source::ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        let opened = read_zip_window(
            source,
            Some((window, meter.clone())),
            policy,
            limits,
            cancel,
            progress,
            #[cfg(test)]
            None,
        )?;
        opened_archive(opened, password, cancel)
    }

    fn open_set(
        &self,
        selected: ProviderSource,
        set: Arc<dyn ReadSource>,
        meter: &ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        validate_policy(policy, None)?;
        let ProviderSource { path, file, .. } = selected;
        let stamp = SourceStamp::of(&file)?;
        let identity = Some(Handle::from_file(file)?);
        let window = super::source::SourceWindow::whole(set.len());
        let reader =
            BudgetReader::over_source(Arc::clone(&set), Some(meter.clone()), limits, cancel);
        let opened = read_zip_from(
            ZipOrigin {
                path,
                identity,
                stamp,
                window,
                set: Some(set),
            },
            reader,
            policy,
            limits,
            cancel,
            progress,
            #[cfg(test)]
            None,
        )?;
        opened_archive(opened, password, cancel)
    }

    fn open_lent(
        &self,
        source: Arc<dyn ReadSource>,
        meter: &ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        validate_policy(policy, None)?;
        // The lent bytes take the place of a split's set: every read goes
        // through them and checks the host's stamp, there is no file to
        // reopen, and the archive is read only.
        let path = source
            .identity()
            .layers
            .first()
            .map(|layer| match layer {
                super::source::SourceLayer::Host { name, .. } => PathBuf::from(name),
                _ => PathBuf::new(),
            })
            .unwrap_or_default();
        let stamp = SourceStamp::lent(source.len());
        let window = super::source::SourceWindow::whole(source.len());
        let reader =
            BudgetReader::over_source(Arc::clone(&source), Some(meter.clone()), limits, cancel);
        let opened = read_zip_from(
            ZipOrigin {
                path,
                identity: None,
                stamp,
                window,
                set: Some(source),
            },
            reader,
            policy,
            limits,
            cancel,
            progress,
            #[cfg(test)]
            None,
        )?;
        opened_archive(opened, password, cancel)
    }

    fn open(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&super::ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open_with_progress(
            source,
            policy,
            limits,
            cancel,
            password,
            &OpenProgressSink::default(),
        )
    }

    fn open_with_progress(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&super::ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        let opened = read_zip(
            source,
            policy,
            limits,
            cancel,
            progress,
            #[cfg(test)]
            None,
        )?;
        opened_archive(opened, password, cancel)
    }
}

/// The opened archive, with the password the user gave for it. One that the
/// first entry with a password check refuses is wrong, and the open says so.
fn opened_archive(
    opened: OpenedZip,
    password: Option<&ArchivePassword>,
    cancel: &CancellationToken,
) -> Result<OpenedArchive, ArchiveError> {
    if let Some(password) = password {
        opened.source.unlock(password, None, cancel)?;
    }
    let zip64 = opened.source.uses_zip64();
    let variant = if zip64 { "zip64" } else { "zip" };
    let disabled = opened.source.disabled_edits().to_vec();
    Ok(OpenedArchive {
        format: variant.into(),
        metadata_revision: hex(&opened.source.metadata_revision),
        contents: opened.contents,
        disabled,
        session: Arc::new(opened.source),
    })
}

#[derive(Debug)]
struct SourceState {
    path: PathBuf,
    // Keeping this original handle alive prevents filesystem identity reuse.
    // `None` for bytes a preview host lent, which have no file (#94).
    identity: Option<Handle>,
    /// Refreshed by Launch Services' record of an open, once the directory
    /// reads the same ([`check_session_source`]).
    stamp: KeptStamp,
    // Where the archive is in the file: all of it, or the part after a
    // program or inside another file. Archive offsets count from its start.
    window: super::source::SourceWindow,
    /// The files of a split ZIP (#491), read where they are as one disk,
    /// when the archive is one. `path`, `identity` and `stamp` are then the
    /// file the user selected, and every read goes through the set, which
    /// checks each of its files.
    set: Option<Arc<dyn ReadSource>>,
    // Central-directory/footer digest, checked before reading local evidence.
    fingerprint: [u8; 32],
    metadata_revision: [u8; 32],
    metadata_bytes: u64,
    footer: Footer,
    records: Vec<ProviderRecord>,
    /// Bytes of the file the open read.
    opened_read: u64,
    /// The password the user gave for this document.
    password: Mutex<Option<SessionPassword>>,
    /// The file has an Android signing block before its directory.
    apk_signed: bool,
}

impl SourceState {
    /// The handle of the file the archive was read from, which bytes a
    /// preview host lent do not have: nothing is written back to them.
    fn file_identity(&self) -> Result<&Handle, ArchiveError> {
        self.identity.as_ref().ok_or_else(|| {
            ArchiveError::Unsupported("a stream a preview host lent is read only".into())
        })
    }

    /// Whether rechecking the whole directory and every local header, as
    /// each preview does, keeps to `limits`.
    fn recheck_within(&self, limits: &ArchiveLimits) -> bool {
        self.footer.directory_size <= limits.max_central_directory_bytes
            && self.records.len() as u64 <= limits.max_entries
            && self.metadata_bytes <= limits.max_metadata_bytes
    }

    fn record(&self, id: EntryId) -> Result<&ProviderRecord, ArchiveError> {
        usize::try_from(id)
            .ok()
            .and_then(|index| self.records.get(index))
            .ok_or(ArchiveError::EntryNotFound(id))
    }

    /// Another handle to the session's password, for one operation.
    fn session_password(&self) -> Option<SessionPassword> {
        self.password_lock().as_ref().map(SessionPassword::share)
    }

    fn set_password(&self, password: Option<SessionPassword>) {
        *self.password_lock() = password;
    }

    fn password_lock(&self) -> MutexGuard<'_, Option<SessionPassword>> {
        self.password.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `used` opened an entry. A password the session no longer holds says
    /// nothing about the one it holds now.
    fn password_proven(&self, used: &ArchivePassword) {
        if let Some(kept) = self.password_lock().as_mut()
            && kept.password.same(used)
        {
            kept.checked = true;
        }
    }

    /// Whether the entry needs a password the session does not have.
    fn check_password_given(
        &self,
        record: &ProviderRecord,
        id: EntryId,
    ) -> Result<(), ArchiveError> {
        if encrypted(record) && self.password_lock().is_none() {
            return Err(ArchiveError::PasswordRequired { entry_id: Some(id) });
        }
        Ok(())
    }

    /// Read the whole data of an entry whose local header was checked.
    fn read_entry(
        &self,
        reader: &mut BudgetReader,
        record: &ProviderRecord,
        id: EntryId,
        memory: DecoderMemory,
        cancel: &CancellationToken,
        take: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
    ) -> Result<Plain, ArchiveError> {
        let access = self.access(record, id, memory, cancel);
        let plain = access.read(reader, take)?;
        // An empty file has no data to prove a password with, unless the
        // authentication code covers that.
        if let Some(used) = &access.password
            && (plain.size != 0 || matches!(record.encryption, Encryption::Aes(_)))
        {
            self.password_proven(&used.password);
        }
        Ok(plain)
    }

    fn access<'a>(
        &self,
        record: &'a ProviderRecord,
        id: EntryId,
        memory: DecoderMemory,
        cancel: &'a CancellationToken,
    ) -> Access<'a> {
        Access {
            record,
            id,
            password: encrypted(record).then(|| self.session_password()).flatten(),
            memory,
            cancel,
        }
    }

    /// What Info shows besides the facts every format has.
    fn format_details(&self) -> Vec<super::FormatDetail> {
        let mut details = match self.set.as_ref().and_then(|set| set.in_place_set()) {
            Some(set) => set.details.clone(),
            None => Vec::new(),
        };
        let mut push = |label, value| details.push(super::FormatDetail::new(label, value));
        let mut kinds = Vec::new();
        let mut sealed = 0;
        for kind in self
            .records
            .iter()
            .filter_map(|record| record.encryption.label())
        {
            sealed += 1;
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        if sealed != 0 {
            push(
                "Content encryption",
                format!(
                    "{sealed} of {} entries, {}",
                    self.records.len(),
                    kinds.join(", ")
                ),
            );
            if let Some(summary) = self.password_status().summary(false) {
                push("Password", summary.to_owned());
            }
        }
        let mut signatures: Vec<_> = self
            .apk_signed
            .then_some("Android package signature")
            .into_iter()
            .collect();
        for (_, kind) in package::signature_files(&self.records) {
            if !signatures.contains(&kind.label()) {
                signatures.push(kind.label());
            }
        }
        if !signatures.is_empty() {
            push(
                "Signed",
                format!(
                    "Yes, {}; a change would make it invalid",
                    signatures.join(", ")
                ),
            );
        }
        details
    }

    fn uses_zip64(&self) -> bool {
        self.footer.has_zip64
            || self.records.iter().any(|record| {
                let central = &record.raw.header;
                [20, 24, 42]
                    .iter()
                    .any(|&field| u32_at(central, field) == u32::MAX)
                    || [18, 22]
                        .iter()
                        .any(|&field| u32_at(&record.local.header, field) == u32::MAX)
                    || u16_at(central, 34) == u16::MAX
            })
    }

    fn disabled_edits(&self) -> &'static [ArchiveCapability] {
        // A ZIP64 extensible sector can describe an index or another feature
        // tied to the original directory. Its semantics aren't verified.
        // A ZIP in part of a file would be saved without the rest of it.
        // A split ZIP is read only: its directory is rewritten in memory.
        // An Android package's signing block covers every byte of it.
        if self.footer.has_zip64_extension
            || self.apk_signed
            || self.set.is_some()
            || self.window.start() != 0
            || self.window.len() != self.stamp.get().len
        {
            EDITING
        } else {
            &[]
        }
    }
}

#[derive(Debug)]
struct ProviderRecord {
    raw: CentralRecord,
    local: LocalRecord,
    last_modified: Option<zip::DateTime>,
    encryption: Encryption,
}

impl ProviderRecord {
    /// The method the entry's data was compressed with, under any
    /// encryption.
    fn method(&self) -> u16 {
        match self.encryption {
            Encryption::Aes(field) => field.method,
            _ => self.raw.method(),
        }
    }

    /// Whether the CRC-32 field is the plain data's. AE-2 records zero, and
    /// its authentication code covers the data instead.
    fn records_crc32(&self) -> bool {
        !matches!(self.encryption, Encryption::Aes(field) if !field.records_crc32())
    }

    fn check_rewrite_payload(&self, id: EntryId, replacing: bool) -> Result<(), ArchiveError> {
        // A link is carried over as it is; its target is its data.
        if !replacing {
            return stream::check_streamable(self, true)
                .map_err(|error| entry_edit_error(id, error));
        }
        if entry_kind(self) != EntryKind::File
            || matches!(self.encryption, Encryption::Unsupported(_))
        {
            return Err(ArchiveError::Unsupported(format!(
                "entry {id} cannot be replaced by a file",
            )));
        }
        Ok(())
    }

    fn check_writable_flags(&self, id: EntryId) -> Result<(), ArchiveError> {
        self.check_local_declarations()?;
        if self.raw.flags() & !(0x0800 | 0x000e | crypt::ENCRYPTED_FLAG) != 0 {
            return Err(ArchiveError::Unsupported(format!(
                "entry {id} uses ZIP flags that cannot be saved",
            )));
        }
        Ok(())
    }

    fn check_local_declarations(&self) -> Result<(), ArchiveError> {
        // EFS is reconciled with filename declarations. Operational flag
        // disagreement still cannot change how the payload is read.
        let local = &self.local;
        let central = &self.raw;
        if (local.flags() ^ central.flags()) & !representation::UTF8_FLAG != 0
            || u16_at(&local.header, 8) != central.method()
            || u16_at(&local.header, 10) != u16_at(&central.header, 12)
            || u16_at(&local.header, 12) != u16_at(&central.header, 14)
        {
            return invalid(
                "selected local flags, method, or timestamp disagree with central metadata",
            );
        }
        let aes = |extra| crypt::extra_fields(extra).find(|&(_, tag, _)| tag == crypt::AES_EXTRA);
        if matches!(self.encryption, Encryption::Aes(_))
            && aes(&local.extra).map(|(.., data)| data)
                != aes(&central.extra).map(|(.., data)| data)
        {
            return invalid("the local AES field disagrees with the central directory's");
        }
        Ok(())
    }

    fn representation(&self) -> representation::OriginalRepresentation<'_> {
        representation::OriginalRepresentation {
            local_name: &self.local.name,
            central_name: &self.raw.name,
            local_flags: self.local.flags(),
            central_flags: self.raw.flags(),
            local_extra: &self.local.extra,
            central_extra: &self.raw.extra,
            comment: &self.raw.comment,
        }
    }
}

fn entry_edit_error(id: EntryId, error: ArchiveError) -> ArchiveError {
    match error {
        ArchiveError::Unsupported(reason) => {
            ArchiveError::Unsupported(format!("entry {id}: {reason}"))
        }
        ArchiveError::LimitExceeded(reason) => {
            ArchiveError::LimitExceeded(format!("entry {id}: {reason}"))
        }
        error => error,
    }
}

/// A file's length, modification time and change time, to notice a
/// change. The change time moves on every write, also when a tool such as
/// `cp -p` or `rsync -t` puts the old modification time back, and it
/// cannot be set by an application. On Unix it is the inode's ctime; on
/// Windows it is ChangeTime, read from an open handle, so a stamp to
/// compare against one from a handle is made with [`SourceStamp::of`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::archive) struct SourceStamp {
    len: u64,
    modified: Option<SystemTime>,
    changed: Option<i128>,
}

impl SourceStamp {
    /// The stamp of the file `metadata` describes. On Windows it lacks the
    /// change time, which needs a handle.
    pub(in crate::archive) fn from_metadata(metadata: Metadata) -> Result<Self, ArchiveError> {
        if !metadata.is_file() {
            return Err(ArchiveError::Unsupported(
                "source is not a regular file".into(),
            ));
        }
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            changed: change_time(&metadata),
        })
    }

    /// The stamp of bytes a preview host lent: their length alone. The
    /// lent source compares the host's own stamps on every check.
    pub(in crate::archive) fn lent(len: u64) -> Self {
        Self {
            len,
            modified: None,
            changed: None,
        }
    }

    /// The stamp of the open `file`, with its change time on every system.
    pub(in crate::archive) fn of(file: &File) -> Result<Self, ArchiveError> {
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut stamp = Self::from_metadata(file.metadata()?)?;
        #[cfg(windows)]
        {
            stamp.changed = Some(i128::from(arcforge_platform_fs::file_change_time(file)?));
        }
        Ok(stamp)
    }

    /// The stamp of the file at `path`, read from a handle opened for it.
    pub(in crate::archive) fn of_path(path: &Path) -> Result<Self, ArchiveError> {
        Self::of(&super::source::open_regular(path)?)
    }

    pub(in crate::archive) fn modified(&self) -> Option<SystemTime> {
        self.modified
    }

    /// Whether `other` has this stamp's length and modification time. A
    /// file whose stamp differs only in its change time had its status
    /// changed, such as its permissions or extended attributes, and not
    /// its bytes, unless a writer put the old modification time back.
    #[cfg(target_os = "macos")]
    fn same_length_and_modified(&self, other: &Self) -> bool {
        self.len == other.len && self.modified == other.modified
    }

    /// The stamp with its change time `nanos` earlier, as if it had been
    /// taken before a change that came that long before the file's last.
    #[cfg(all(test, target_os = "macos"))]
    pub(in crate::archive) fn changed_earlier(&self, nanos: i128) -> Self {
        Self {
            changed: self.changed.map(|changed| changed - nanos),
            ..self.clone()
        }
    }
}

/// The extended attribute in which Launch Services records that it handed
/// a file to an application (Finder, the Dock, `open`): a `struct timespec`
/// of when it did, in the machine's byte order.
#[cfg(target_os = "macos")]
const LAST_USED_DATE: &str = "com.apple.lastuseddate#PS";

/// How far the date Launch Services records may be from the start of the
/// open it records, on either side, and how long before its own write it
/// may be. On the macOS 15 runners the write followed the date by at most
/// 4 ms, and the date came between 103 ms before and 66 ms after ArcForge's
/// open started; on a heavily loaded Mac the write followed it by 257 ms.
#[cfg(target_os = "macos")]
const LAST_USED_SLACK_NANOS: i128 = 1_000_000_000;

/// Whether `file` went from the stamp `kept` to `current` only because
/// Launch Services recorded an open that started at one of `opened`
/// (nanoseconds since 1970). That needs the same length and modification
/// time, and a [`LAST_USED_DATE`] that is new: later than the change time
/// of `kept`, so written since, within [`LAST_USED_SLACK_NANOS`] of the
/// start of such an open, and at most that before the change time of
/// `current`, which its write set, never after it. Anything else, a change
/// of permissions or of another attribute among them, a later open by
/// another application, and every change on other systems or outside an
/// open, is a change of the file. The caller checks the file's identity.
pub(in crate::archive) fn launch_services_opened(
    file: &File,
    opened: &[i128],
    kept: &SourceStamp,
    current: &SourceStamp,
) -> bool {
    #[cfg(target_os = "macos")]
    {
        let (Some(before), Some(after)) = (kept.changed, current.changed) else {
            return false;
        };
        if opened.is_empty() || !kept.same_length_and_modified(current) {
            return false;
        }
        let Some(used) = last_used_date(file) else {
            return false;
        };
        before < used
            && used <= after
            && after - used <= LAST_USED_SLACK_NANOS
            && opened
                .iter()
                .any(|&start| (start - used).abs() <= LAST_USED_SLACK_NANOS)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (file, opened, kept, current);
        false
    }
}

/// The date in the open file's [`LAST_USED_DATE`], when it holds a valid
/// timespec. The attribute is read from the descriptor, so from the file
/// stamped and never through a link.
#[cfg(target_os = "macos")]
fn last_used_date(file: &File) -> Option<i128> {
    // One byte more than a timespec, so a longer value is not taken.
    let mut value = [0_u8; 17];
    let length = rustix::fs::fgetxattr(file, LAST_USED_DATE, &mut value[..]).ok()?;
    timespec_nanos(value.get(..length)?)
}

/// A `struct timespec` of 64-bit seconds and nanoseconds in the machine's
/// byte order, in nanoseconds since 1970: exactly 16 bytes, with
/// nanoseconds below a second.
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
pub(in crate::archive) fn timespec_nanos(value: &[u8]) -> Option<i128> {
    let value: &[u8; 16] = value.try_into().ok()?;
    let (seconds, nanos) = value.split_at(8);
    let seconds = i64::from_ne_bytes(seconds.try_into().ok()?);
    let nanos = i64::from_ne_bytes(nanos.try_into().ok()?);
    (0..1_000_000_000)
        .contains(&nanos)
        .then(|| i128::from(seconds) * 1_000_000_000 + i128::from(nanos))
}

/// The time now, in nanoseconds since 1970.
pub(in crate::archive) fn now_nanos() -> Option<i128> {
    let since = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?;
    i128::try_from(since.as_nanos()).ok()
}

/// When the open that took a stamp started, in nanoseconds since 1970,
/// known once that open has returned, and when the system asked ArcForge
/// to open the same file again since ([`Self::reopened_at`]). One is
/// shared by every stamp and seal an open keeps. Until the open returns a
/// change of the file makes the open read it again
/// ([`super::source::open_host`]); after it, Launch Services' record of
/// one of these opens is no change of the file.
#[derive(Clone, Debug, Default)]
pub(in crate::archive) struct OpenedAt(Arc<Mutex<Vec<i128>>>);

/// How many open starts an [`OpenedAt`] keeps: the latest, and the one
/// before it, whose record may still land.
const OPEN_STARTS: usize = 2;

impl OpenedAt {
    /// The one of the open running on this thread, which sets it when it
    /// returns. Outside an open, one that is never set.
    pub(in crate::archive) fn watched() -> Self {
        super::source::open_opened_at().unwrap_or_default()
    }

    fn lock(&self) -> MutexGuard<'_, Vec<i128>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The open that started at `started` returned.
    pub(in crate::archive) fn set(&self, started: i128) {
        let mut starts = self.lock();
        if starts.is_empty() {
            starts.push(started);
        }
    }

    /// The system asked ArcForge to open the file again at `at`, such as
    /// from Finder, after the open returned. Before that, or for stamps
    /// kept outside an open, nothing changes.
    pub(in crate::archive) fn reopened_at(&self, at: i128) {
        let mut starts = self.lock();
        if starts.is_empty() {
            return;
        }
        if starts.len() == OPEN_STARTS {
            starts.remove(0);
        }
        starts.push(at);
    }

    /// The starts of the opens whose record is no change.
    pub(in crate::archive) fn starts(&self) -> Vec<i128> {
        self.lock().clone()
    }
}

/// The stamp a reader keeps of its file for as long as it reads it. Once
/// the open that took it has returned, a stamp of the same file that
/// differs only by Launch Services' record of that open
/// ([`launch_services_opened`]) becomes the kept one. The caller checks the
/// file's identity.
#[derive(Debug)]
pub(in crate::archive) struct KeptStamp {
    stamp: Mutex<SourceStamp>,
    opened: OpenedAt,
}

impl KeptStamp {
    /// A stamp taken by the open running on this thread.
    pub(in crate::archive) fn new(stamp: SourceStamp) -> Self {
        Self {
            stamp: Mutex::new(stamp),
            opened: OpenedAt::watched(),
        }
    }

    /// A stamp of its own for another reader of the same file, from the
    /// same open.
    pub(in crate::archive) fn duplicate(&self) -> Self {
        Self {
            stamp: Mutex::new(self.get()),
            opened: self.opened.clone(),
        }
    }

    pub(in crate::archive) fn get(&self) -> SourceStamp {
        self.lock().clone()
    }

    fn lock(&self) -> MutexGuard<'_, SourceStamp> {
        self.stamp.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether `current`, a stamp of the open `file`, differs from the kept
    /// one only by Launch Services' record of the open, which has returned.
    pub(in crate::archive) fn opened_by_launch_services(
        &self,
        file: &File,
        current: &SourceStamp,
    ) -> bool {
        let kept = self.lock();
        *kept != *current && launch_services_opened(file, &self.opened.starts(), &kept, current)
    }

    /// Whether `current`, a stamp of the open `file`, is the kept one, or
    /// differs from it only by Launch Services' record of the open, which
    /// has returned, and then becomes the kept one.
    pub(in crate::archive) fn admits(&self, file: &File, current: &SourceStamp) -> bool {
        let mut kept = self.lock();
        if *kept == *current {
            return true;
        }
        if launch_services_opened(file, &self.opened.starts(), &kept, current) {
            current.clone_into(&mut kept);
            return true;
        }
        false
    }

    pub(in crate::archive) fn refresh(&self, current: SourceStamp) {
        *self.lock() = current;
    }
}

#[cfg(unix)]
fn change_time(metadata: &Metadata) -> Option<i128> {
    use std::os::unix::fs::MetadataExt;
    Some(i128::from(metadata.ctime()) * 1_000_000_000 + i128::from(metadata.ctime_nsec()))
}

#[cfg(not(unix))]
fn change_time(_: &Metadata) -> Option<i128> {
    None
}

struct OpenedZip {
    source: SourceState,
    contents: ArchiveContents,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum OpenTestStage {
    BeforeFreeze,
    BeforeDiscovery,
}

#[cfg(test)]
type MetadataMutationHook<'a> = &'a dyn Fn(OpenTestStage, &Path);

#[cfg(test)]
pub(super) fn open_archive_with_metadata_hook(
    path: &Path,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    hook: MetadataMutationHook<'_>,
) -> Result<(), ArchiveError> {
    read_zip(
        ProviderSource::open(path)?,
        policy,
        limits,
        cancel,
        &OpenProgressSink::default(),
        Some(hook),
    )
    .map(|_| ())
}

fn read_zip(
    source: ProviderSource,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
    #[cfg(test)] mutation_hook: Option<MetadataMutationHook<'_>>,
) -> Result<OpenedZip, ArchiveError> {
    read_zip_window(
        source,
        None,
        policy,
        limits,
        cancel,
        progress,
        #[cfg(test)]
        mutation_hook,
    )
}

/// Read the ZIP in a window of the source file, counting reads into the
/// window's meter, or in all of the file, counting them into the source's
/// meter, when `window` is `None`.
fn read_zip_window(
    source: ProviderSource,
    window: Option<(super::source::SourceWindow, super::source::ReadMeter)>,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
    #[cfg(test)] mutation_hook: Option<MetadataMutationHook<'_>>,
) -> Result<OpenedZip, ArchiveError> {
    cancel.check()?;
    validate_policy(policy, None)?;
    let (window, meter) = window.unzip();
    let ProviderSource {
        path,
        file,
        meter: source_meter,
    } = source;
    let meter = Some(meter.unwrap_or(source_meter));
    let stamp = SourceStamp::of(&file)?;
    let window = window.unwrap_or(super::source::SourceWindow::whole(stamp.len));
    if window.end() > stamp.len {
        return invalid("the archive's window ends past the file");
    }
    let identity = Some(Handle::from_file(file.try_clone()?)?);
    let reader = BudgetReader::windowed(file, window, meter, limits, cancel);
    read_zip_from(
        ZipOrigin {
            path,
            identity,
            stamp,
            window,
            set: None,
        },
        reader,
        policy,
        limits,
        cancel,
        progress,
        #[cfg(test)]
        mutation_hook,
    )
}

/// Where a ZIP is read from: a window of one file, or the files of a split
/// ZIP read as one disk.
struct ZipOrigin {
    path: PathBuf,
    identity: Option<Handle>,
    stamp: SourceStamp,
    window: super::source::SourceWindow,
    set: Option<Arc<dyn ReadSource>>,
}

/// Read the ZIP that `reader` reads, from `origin`.
/// Whether the space between the last entry and the directory ends as the
/// signing block of an Android package does.
fn has_apk_signing_block(
    reader: &mut BudgetReader,
    footer: &Footer,
    records: &[ProviderRecord],
) -> Result<bool, ArchiveError> {
    let end = records.iter().map(|record| record.local.data_end).max();
    if footer.directory_offset - end.unwrap_or(0) < package::APK_SIGNING_BLOCK_MIN {
        return Ok(false);
    }
    let mut magic = [0; package::APK_SIGNING_MAGIC.len()];
    reader.read_at(footer.directory_offset - magic.len() as u64, &mut magic)?;
    Ok(magic == *package::APK_SIGNING_MAGIC)
}

fn read_zip_from(
    origin: ZipOrigin,
    mut reader: BudgetReader,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
    #[cfg(test)] mutation_hook: Option<MetadataMutationHook<'_>>,
) -> Result<OpenedZip, ArchiveError> {
    let ZipOrigin {
        path,
        identity,
        stamp,
        window,
        set,
    } = origin;
    let footer = preflight(&mut reader, window, limits)?;
    validate_policy(policy, Some(footer.count))?;
    #[cfg(test)]
    if let Some(hook) = mutation_hook {
        hook(OpenTestStage::BeforeFreeze, &path);
    }
    if footer.file_len != reader.len() {
        return invalid("the end record measured another length");
    }
    // The fingerprint is of the frozen bytes, hashed as they are copied:
    // hashing them again from the copy took as long as a pass over the
    // directory and reported nothing.
    let mut fingerprint = fingerprint_start(&footer);
    reader.freeze_metadata(
        footer.directory_offset,
        footer.eocd_offset,
        &mut |offset, piece| {
            let skip = footer.directory_offset.saturating_sub(offset);
            if let Some(hashed) = usize::try_from(skip)
                .ok()
                .and_then(|skip| piece.get(skip..))
            {
                fingerprint.update(hashed);
            }
        },
        &|done, total| {
            progress.report(OpenProgress::bytes(OpenPhase::Reading, done, Some(total)));
        },
    )?;
    let fingerprint: [u8; 32] = fingerprint.finalize().into();
    let total_entries = Some(footer.count);
    // Checking the live file once is insufficient: it may change between that
    // check and a dependency allocation. Validate exactly the immutable bytes
    // that the dependency will see, then reject any changed directory layout.
    if preflight(&mut reader, window, limits)? != footer {
        return Err(ArchiveError::SourceChanged);
    }
    check_source_identity(&reader, &path, identity.as_ref(), &stamp)?;
    reader.directory_view(footer.eocd_offset);
    #[cfg(test)]
    if let Some(hook) = mutation_hook {
        hook(OpenTestStage::BeforeDiscovery, &path);
    }
    let mut archive = ZipIterable::try_new(
        reader,
        Config {
            archive_offset: ArchiveOffset::Known(0),
        },
    )?;
    if archive.len() as u64 != footer.count {
        return invalid("provider selected a different central directory");
    }
    let count = usize::try_from(footer.count).map_err(|_| {
        ArchiveError::LimitExceeded("entry count does not fit this platform".into())
    })?;
    let mut central_records = Vec::new();
    central_records.try_reserve(count).map_err(|_| {
        ArchiveError::LimitExceeded("could not reserve bounded entry metadata".into())
    })?;
    let files = archive.files()?;
    let directory_end = footer.directory_offset + footer.directory_size;
    let mut next_offset = footer.directory_offset;
    for index in 0..count {
        files.reader_mut().check()?;
        progress.report(OpenProgress {
            bytes: next_offset - footer.directory_offset,
            total_bytes: Some(footer.directory_size),
            ..OpenProgress::entries(OpenPhase::Reading, index as u64, total_entries)
        });
        let raw = read_central(files.reader_mut(), next_offset, directory_end)?;
        // The crate refuses a whole archive for one AES field it cannot
        // read. ArcForge reads that field itself, so the crate sees an
        // unknown one and lists the entry.
        let extra = next_offset + 46 + raw.name.len() as u64;
        files.reader_mut().hide_tags(
            crypt::extra_fields(&raw.extra)
                .filter(|&(_, tag, _)| tag == crypt::AES_EXTRA)
                .map(|(at, _, _)| extra + at as u64)
                .collect(),
        );
        let metadata = files.next().ok_or_else(|| {
            ArchiveError::InvalidArchive("central directory ended early".into())
        })??;
        if metadata.central_header_start() != next_offset
            || metadata.header_start() != raw.local_offset
            || metadata.size() != raw.size
            || metadata.compressed_size() != raw.compressed_size
            || metadata.crc32() != raw.crc32()
        {
            return invalid("provider metadata disagrees with original central-header fields");
        }
        checked_end(
            raw.local_offset,
            30,
            footer.directory_offset,
            "local-header offset",
        )?;
        checked_end(
            raw.local_offset,
            raw.compressed_size,
            footer.directory_offset,
            "entry extent",
        )?;
        next_offset = raw.next_offset;
        // The sizes, CRC and offsets agree. Only the decoded date is
        // missing from the original record. Release the iterator's copy
        // of the name, extra fields and comment before the next entry.
        central_records.push((raw, metadata.last_modified()));
    }
    if next_offset != directory_end || files.next().is_some() {
        return invalid("central-directory count and byte extent disagree");
    }
    files.reader_mut().resume_file_reads()?;
    let starts = local_header_starts(&central_records)?;
    let mut records = Vec::with_capacity(count);
    let mut metadata_bytes = footer.directory_size + footer.comment.len() as u64;
    for (index, (raw, last_modified)) in central_records.into_iter().enumerate() {
        files.reader_mut().check()?;
        progress.report(OpenProgress::entries(
            OpenPhase::Checking,
            index as u64,
            total_entries,
        ));
        let local = read_local(
            files.reader_mut(),
            &raw,
            footer.directory_offset,
            limits.max_metadata_bytes.saturating_sub(metadata_bytes),
            room_before_next(&starts, raw.local_offset, footer.directory_offset),
        )?;
        metadata_bytes += local.metadata_len(); // bounded by the remaining allowance
        records.push(ProviderRecord {
            encryption: Encryption::of(&raw),
            raw,
            local,
            last_modified,
        });
    }
    // The directory is hashed again from the file, so Verifying starts with
    // its bytes and then counts the entries.
    progress.report(OpenProgress::bytes(
        OpenPhase::Verifying,
        0,
        Some(footer.file_len - footer.directory_offset),
    ));
    check_source_identity(files.reader_mut(), &path, identity.as_ref(), &stamp)?;
    let rehashed = metadata_fingerprint(files.reader_mut(), &footer, &|done, total| {
        progress.report(OpenProgress::bytes(OpenPhase::Verifying, done, Some(total)));
    })?;
    if rehashed != fingerprint {
        return Err(ArchiveError::SourceChanged);
    }
    // Bind the returned snapshot to the same local bytes used for resolution,
    // including when a writer restored the file's timestamp during discovery.
    for (index, record) in records.iter().enumerate() {
        progress.report(OpenProgress::entries(
            OpenPhase::Verifying,
            index as u64,
            total_entries,
        ));
        verify_local_evidence(files.reader_mut(), record)?;
    }
    let apk_signed = has_apk_signing_block(files.reader_mut(), &footer, &records)?;
    check_source_identity(files.reader_mut(), &path, identity.as_ref(), &stamp)?;
    let metadata_revision = evidence_revision(&fingerprint, &records, window, stamp.len);
    let name_timeout = files.reader_mut().remaining_time();
    let (entries, compressed_size, uncompressed_size) =
        build_entries(&records, policy, cancel, name_timeout, progress)?;
    let opened_read = files.reader_mut().bytes_read();
    Ok(OpenedZip {
        contents: ArchiveContents {
            entries,
            compressed_size,
            uncompressed_size,
            comment_hex: hex(&footer.comment),
            warnings: ZIP_NOTES.map(str::to_owned).to_vec(),
        },
        source: SourceState {
            path,
            identity,
            stamp: KeptStamp::new(stamp),
            window,
            set,
            fingerprint,
            metadata_revision,
            metadata_bytes,
            footer,
            records,
            opened_read,
            password: Mutex::new(None),
            apk_signed,
        },
    })
}

/// Every entry's local-header offset, in file order. Two entries that point
/// at one local header are refused: each would hold its own copy of that
/// header's name and extra field, so a small file could make an open hold
/// far more than its own size.
fn local_header_starts(
    records: &[(CentralRecord, Option<zip::DateTime>)],
) -> Result<Vec<u64>, ArchiveError> {
    let mut starts = Vec::new();
    starts.try_reserve_exact(records.len()).map_err(|_| {
        ArchiveError::LimitExceeded("could not reserve the local-header offsets".into())
    })?;
    starts.extend(records.iter().map(|(raw, _)| raw.local_offset));
    starts.sort_unstable();
    if starts.windows(2).any(|pair| pair[0] == pair[1]) {
        return invalid("two entries point at one local header");
    }
    Ok(starts)
}

/// The bytes from `start` to the next local header in `starts`, or to the
/// central directory after the last one.
fn room_before_next(starts: &[u64], start: u64, directory_offset: u64) -> u64 {
    let next = starts[starts.partition_point(|&other| other <= start)..]
        .first()
        .copied()
        .unwrap_or(directory_offset);
    next.saturating_sub(start)
}

impl ArchiveSession for SourceState {
    fn matches_host_file(&self, file: &super::source::HostFile) -> bool {
        self.identity
            .as_ref()
            .is_some_and(|handle| file.matches_handle(handle))
    }

    fn metadata_properties(&self, entry: Option<EntryId>) -> super::ProviderMetadataProperties {
        let (bytes, utf8) = match entry {
            Some(id) => match self.record(id) {
                Ok(record) => (
                    record.raw.comment.as_slice(),
                    record.raw.flags() & (1 << 11) != 0,
                ),
                Err(_) => return super::ProviderMetadataProperties::default(),
            },
            None => (self.footer.comment.as_slice(), false),
        };
        let encoding = if utf8 {
            Some("utf-8")
        } else if bytes.is_ascii() {
            Some("ascii")
        } else if entry.is_none() && std::str::from_utf8(bytes).is_ok() {
            // The end record has no encoding flag. ArcForge writes edited
            // archive comments as UTF-8, as most current tools do, and reads
            // strictly valid UTF-8 back the same way.
            Some("utf-8")
        } else {
            None
        };
        let decoded_comment =
            encoding.and_then(|_| std::str::from_utf8(bytes).ok().map(str::to_owned));
        super::ProviderMetadataProperties {
            header_encrypted: entry.is_none().then(|| {
                !self
                    .records
                    .iter()
                    .all(|record| record.raw.flags() & (1 << 13) == 0)
            }),
            volume_count: entry.is_none().then(|| {
                self.set
                    .as_ref()
                    .and_then(|set| set.in_place_set())
                    .map_or(1, |set| u32::try_from(set.volumes).unwrap_or(u32::MAX))
            }),
            comment_encoding: decoded_comment.as_ref().and(encoding),
            decoded_comment,
            format_details: if entry.is_none() {
                self.format_details()
            } else {
                Vec::new()
            },
        }
    }

    fn disabled_reason(&self, capability: ArchiveCapability) -> Option<String> {
        (self.apk_signed && EDITING.contains(&capability)).then(|| APK_SIGNED.to_owned())
    }

    fn source_length(&self) -> Option<u64> {
        self.set
            .as_ref()
            .and_then(|set| set.in_place_set())
            .map(|set| set.total)
    }

    fn verify_metadata(
        &self,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        let mut reader = open_source_reader(self, limits, cancel)?;
        verify_source(&mut reader, self)
    }

    fn check_entry(&self, access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        let record = self.record(id)?;
        match access {
            EntryAccess::Preview => check_previewable(record)?,
            // A link is extracted as a link: its target is read with
            // `verify_entry`, never written out as a file.
            EntryAccess::Extract => stream::check_streamable(record, true)?,
        }
        self.check_password_given(record, id)
    }

    fn unlock(
        &self,
        password: &ArchivePassword,
        entry: Option<EntryId>,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        // The entry the user asked for, else the first with AES's 2-byte
        // verifier, else the first with ZipCrypto's one byte.
        let readable = |id: &usize| {
            let record = &self.records[*id];
            encrypted(record) && check_readable(record).is_ok()
        };
        let aes = |id: &usize| matches!(self.records[*id].encryption, Encryption::Aes(_));
        let wanted = entry
            .and_then(|id| usize::try_from(id).ok())
            .filter(|&id| id < self.records.len())
            .filter(readable)
            .or_else(|| (0..self.records.len()).find(|id| aes(id) && readable(id)))
            .or_else(|| (0..self.records.len()).find(readable));
        let Some(index) = wanted else {
            // Nothing is encrypted, or only in ways ArcForge does not read,
            // which each entry says when it is asked for.
            return Ok(());
        };
        let record = &self.records[index];
        let limits = ArchiveLimits::user_started();
        let mut reader = open_source_reader(self, &limits, cancel)?;
        check_session_source(&mut reader, self)?;
        verify_local_evidence(&mut reader, record)?;
        let given = SessionPassword {
            password: password.share(),
            checked: false,
        };
        Access {
            record,
            id: index as EntryId,
            password: Some(given),
            memory: limits.decoder_memory,
            cancel,
        }
        .check_password(&mut reader)
        .map_err(|error| match error {
            // Without an entry the user asked for, the password is wrong for
            // the archive.
            ArchiveError::WrongPassword { evidence, .. } => ArchiveError::WrongPassword {
                entry_id: entry,
                evidence,
            },
            error => error,
        })?;
        check_session_source(&mut reader, self)?;
        cancel.check()?;
        *self.password_lock() = Some(SessionPassword {
            password: password.share(),
            checked: aes(&index),
        });
        Ok(())
    }

    fn forget_password(&self) {
        self.password_lock().take();
    }

    fn password_for_reopen(&self) -> Option<ArchivePassword> {
        self.session_password().map(|kept| kept.password)
    }

    fn password_status(&self) -> PasswordStatus {
        let readable = |record| encrypted(record) && check_readable(record).is_ok();
        if !self.records.iter().any(readable) {
            return PasswordStatus::NotNeeded;
        }
        match &*self.password_lock() {
            None => PasswordStatus::Missing,
            Some(kept) if kept.checked => PasswordStatus::Checked,
            Some(_) => PasswordStatus::Unchecked,
        }
    }

    fn reinterpret(
        &self,
        policy: &FilenamePolicy,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Vec<ArchiveEntry>, ArchiveError> {
        validate_policy(policy, Some(self.records.len() as u64))?;
        // Reading the names another way is a listing the user waits for and
        // can cancel, so it has no time limit.
        let (entries, _, _) = build_entries(
            &self.records,
            policy,
            cancel,
            ArchiveLimits::user_started().operation_timeout,
            progress,
        )?;
        Ok(entries)
    }

    fn preview_within(&self, _entry: EntryId, limits: &ArchiveLimits) -> bool {
        self.recheck_within(limits)
    }

    fn bytes_read_opening(&self) -> Option<u64> {
        Some(self.opened_read)
    }

    fn preview(
        &self,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ArchiveError> {
        preview_zip_entry(self, self.record(entry)?, entry, policy, limits, cancel)
    }

    fn supports_positioned_reads(&self) -> bool {
        true
    }

    fn start_positioned(
        &self,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        if !self.recheck_within(limits) {
            return Err(ArchiveError::LimitExceeded(
                "snapshot exceeds operation metadata limits".into(),
            ));
        }
        self.verify_metadata(limits, cancel)
    }

    fn open_positioned(
        self: Arc<Self>,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<super::EntryPreviewRange>, ArchiveError> {
        Ok(
            preview_range::StoredZipRange::from_session(self, entry, policy, limits, cancel)?
                .map(|range| super::EntryPreviewRange::new(entry, range.size(), range)),
        )
    }

    fn supports_preview_range(&self, entry: EntryId) -> bool {
        preview_range::StoredZipRange::supports(self, entry)
    }

    fn open_preview_range(
        self: Arc<Self>,
        entry: EntryId,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<super::EntryPreviewRange>, ArchiveError> {
        Ok(
            preview_range::StoredZipRange::open(self, entry, policy, limits, cancel)?
                .map(|(range, _)| super::EntryPreviewRange::new(entry, range.size(), range)),
        )
    }

    fn protected_folder_tail(&self, id: EntryId) -> Result<Option<EntryId>, ArchiveError> {
        // Each ZIP stream checks its own CRC or AES authentication code.
        self.check_entry(EntryAccess::Extract, id)?;
        Ok(None)
    }

    fn begin_positioned_stream<'a>(
        &'a self,
        reads: &'a super::PositionedReads,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        Ok(Box::new(stream::from_session(self, reads, limits, cancel)?))
    }

    fn begin_stream<'a>(
        &'a self,
        policy: &'a FilenamePolicy,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        Ok(Box::new(stream::begin_zip_stream(
            self, policy, limits, cancel,
        )?))
    }

    /// A ZIP link stores its target as its data, which a save copies
    /// unchanged under the new name.
    fn edits_links(&self) -> bool {
        true
    }

    fn check_rename(&self, id: EntryId, name: &str) -> Result<(), ArchiveError> {
        super::capabilities::require_editing()?;
        representation::serialize(
            self.record(id)?.representation(),
            representation::NameWrite::Utf8(name),
            representation::CommentWrite::Preserve,
        )
        .map(|_| ())
        .map_err(|error| entry_edit_error(id, error))
    }

    fn check_archive_comment(&self, comment: &str) -> Result<(), ArchiveError> {
        super::capabilities::require_editing()?;
        super::editing::check_archive_comment(comment)
    }

    fn archive_comment_limit(&self) -> Option<usize> {
        Some(super::editing::MAX_ZIP_COMMENT_BYTES)
    }

    fn check_copy(
        &self,
        id: EntryId,
        name: &str,
        conversion: Option<&super::Utf8Conversion>,
    ) -> Result<(), ArchiveError> {
        super::capabilities::require_editing()?;
        let record = self.record(id)?;
        record.check_rewrite_payload(id, false)?;
        record.check_writable_flags(id)?;
        representation::serialize(
            record.representation(),
            representation::NameWrite::Utf8(name),
            conversion.map_or(representation::CommentWrite::Preserve, |value| {
                representation::CommentWrite::Utf8(value.comment())
            }),
        )
        .map(|_| ())
        .map_err(|error| entry_edit_error(id, error))
    }

    fn preview_replacement_metadata(
        &self,
        id: EntryId,
        edits: ArchiveEdits<'_>,
        mode: u32,
    ) -> Result<super::ZipReplacementMetadata, ArchiveError> {
        super::capabilities::require_editing()?;
        rewrite::replacement_metadata(
            self.record(id)?,
            id,
            &hex(&self.metadata_revision),
            edits,
            mode,
        )
    }

    fn prepare_utf8_entry(
        &self,
        id: EntryId,
        name: &str,
        choice: CommentChoice,
        replacing_payload: bool,
    ) -> Result<Utf8EntryMetadata, ArchiveError> {
        super::capabilities::require_editing()?;
        let record = self.record(id)?;
        record.check_rewrite_payload(id, replacing_payload)?;
        record.check_writable_flags(id)?;
        representation::prepare_utf8(record.representation(), name, choice)
            .map_err(|error| entry_edit_error(id, error))
    }

    fn check_conversion_output(
        &self,
        edits: ArchiveEdits<'_>,
        deadline: Option<Instant>,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        super::capabilities::require_editing()?;
        rewrite::check_conversion_output(self, edits, deadline, cancel)
    }

    fn preview_rewrite(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<super::RewriteMetadataPreview, ArchiveError> {
        super::capabilities::require_editing()?;
        rewrite::preview_rewrite(
            self,
            policy,
            edits,
            destination,
            publication,
            limits,
            cancel,
        )
    }

    fn save_copy_reviewed(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        review: Option<&super::ReviewRewrite<'_>>,
        progress: &super::WorkProgressSink,
    ) -> Result<WrittenArchive, ArchiveError> {
        super::capabilities::require_editing()?;
        #[cfg(test)]
        let started = Instant::now();
        rewrite::rewrite(
            self,
            policy,
            edits,
            destination,
            publication,
            limits,
            cancel,
            review,
            progress,
            None,
            #[cfg(test)]
            || started.elapsed(),
            #[cfg(test)]
            || {},
        )
    }

    fn save_sealed_copy(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        review: &super::ReviewRewrite<'_>,
        progress: &super::WorkProgressSink,
    ) -> Result<(WrittenArchive, [u8; 32]), ArchiveError> {
        super::capabilities::require_editing()?;
        let output_sha256 = std::cell::Cell::new([0; 32]);
        #[cfg(test)]
        let started = Instant::now();
        let written = rewrite::rewrite(
            self,
            policy,
            edits,
            destination,
            Publication::NewFile,
            limits,
            cancel,
            Some(review),
            progress,
            Some(&output_sha256),
            #[cfg(test)]
            || started.elapsed(),
            #[cfg(test)]
            || {},
        )?;
        Ok((written, output_sha256.get()))
    }
}

fn supports_codec(method: u16) -> bool {
    CODECS.iter().any(|&(id, _)| id == method)
}

fn check_previewable(record: &ProviderRecord) -> Result<(), ArchiveError> {
    if is_directory(record) {
        return Err(ArchiveError::Unsupported(
            "directories have no file preview".into(),
        ));
    }
    check_readable(record)
}

/// Whether ArcForge reads the entry's method and encryption. A missing or
/// wrong password is not this function's to say.
fn check_readable(record: &ProviderRecord) -> Result<(), ArchiveError> {
    if let Encryption::Unsupported(kind) = record.encryption {
        return Err(ArchiveError::Unsupported(format!(
            "the entry is encrypted with {kind}, which ArcForge does not read"
        )));
    }
    if !supports_codec(record.method()) {
        return Err(unsupported_method(record.method()));
    }
    Ok(())
}

fn unsupported_method(method: u16) -> ArchiveError {
    let mut known = String::new();
    for (index, (_, name)) in CODECS.iter().enumerate() {
        if index > 0 {
            known.push_str(", ");
        }
        known.push_str(name);
    }
    ArchiveError::Unsupported(format!(
        "the entry uses ZIP method {method}; ArcForge reads {known}"
    ))
}

/// Read one complete small payload. Success requires matching local
/// metadata, output size and the entry's check, and unchanged source
/// observations.
fn preview_zip_entry(
    source: &SourceState,
    record: &ProviderRecord,
    entry_id: EntryId,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, ArchiveError> {
    let raw = &record.raw;
    check_previewable(record)?;
    source.check_password_given(record, entry_id)?;
    if raw.size > limits.max_preview_bytes {
        return Err(ArchiveError::LimitExceeded(format!(
            "entry needs {} bytes; whole-entry preview limit is {} bytes",
            raw.size, limits.max_preview_bytes,
        )));
    }
    if raw.compressed_size > limits.max_preview_compressed_bytes {
        return Err(ArchiveError::LimitExceeded(
            "compressed preview input bytes".into(),
        ));
    }
    if !source.recheck_within(limits) {
        return Err(ArchiveError::LimitExceeded(
            "snapshot exceeds operation metadata limits".into(),
        ));
    }
    let mut reader = open_source_reader(source, limits, cancel)?;
    verify_source(&mut reader, source)?;
    let choice = policy.choice_for(entry_id);
    let local = validate_local(
        &mut reader,
        record,
        source.footer.directory_offset,
        Some(choice),
    )?;
    let mut bytes = Vec::new();
    let capacity = usize::try_from(raw.size).map_err(|_| {
        ArchiveError::LimitExceeded("preview size does not fit this platform".into())
    })?;
    bytes.try_reserve_exact(capacity).map_err(|_| {
        ArchiveError::LimitExceeded("could not reserve bounded preview bytes".into())
    })?;
    source.read_entry(
        &mut reader,
        record,
        entry_id,
        limits.decoder_memory,
        cancel,
        &mut |chunk| {
            cancel.check()?;
            // The payload reader never passes on more than the declared
            // size, which fits the limit.
            bytes.extend_from_slice(chunk);
            Ok(())
        },
    )?;
    if raw.flags() & 8 != 0 {
        validate_descriptor(
            &mut reader,
            record,
            local.data_end,
            source.footer.directory_offset,
        )?;
    }
    let after = validate_local(
        &mut reader,
        record,
        source.footer.directory_offset,
        Some(choice),
    )?;
    if after != local {
        return Err(ArchiveError::SourceChanged);
    }
    verify_source(&mut reader, source)?;
    reader.check()?;
    Ok(bytes)
}

fn validate_policy(policy: &FilenamePolicy, count: Option<u64>) -> Result<(), ArchiveError> {
    policy
        .validate()
        .map_err(|message| ArchiveError::Unsupported(format!("filename policy: {message}")))?;
    if let Some(count) = count
        && let Some(id) = policy.entries.keys().find(|&&id| id >= count)
    {
        return Err(ArchiveError::EntryNotFound(*id));
    }
    Ok(())
}

fn build_entries(
    records: &[ProviderRecord],
    policy: &FilenamePolicy,
    cancel: &CancellationToken,
    timeout: std::time::Duration,
    progress: &OpenProgressSink,
) -> Result<(Vec<ArchiveEntry>, u64, u64), ArchiveError> {
    let started = Instant::now();
    let mut entries = Vec::with_capacity(records.len());
    let mut names = RepeatedNames::new(records.len());
    let mut compressed = 0_u64;
    let mut uncompressed = 0_u64;
    let total = Some(records.len() as u64);
    for (ordinal, record) in records.iter().enumerate() {
        cancel.check()?;
        progress.report(OpenProgress::entries(
            OpenPhase::Listing,
            ordinal as u64,
            total,
        ));
        if started.elapsed() >= timeout {
            return Err(ArchiveError::LimitExceeded(
                "filename interpretation time budget".into(),
            ));
        }
        let id = ordinal as u64;
        let raw = &record.raw;
        compressed = compressed
            .checked_add(raw.compressed_size)
            .ok_or_else(|| ArchiveError::InvalidArchive("compressed-size total overflow".into()))?;
        uncompressed = uncompressed.checked_add(raw.size).ok_or_else(|| {
            ArchiveError::InvalidArchive("uncompressed-size total overflow".into())
        })?;
        let mut warnings = Vec::new();
        let name = resolve_record_name(record, policy.choice_for(id));
        // The bytes alone do not tell a folder from a file whose last
        // character ends in 0x5c. The decoded name does.
        let kind = match entry_kind(record) {
            EntryKind::File if may_be_directory(record) && name.display.ends_with('/') => {
                EntryKind::Directory
            }
            kind => kind,
        };
        if kind == EntryKind::Symlink {
            warnings.push("Symbolic-link metadata; preview reads its stored payload without following a target.".into());
        }
        if kind == EntryKind::Special {
            warnings.push(
                "Unsupported or conflicting entry type metadata; extraction is unavailable.".into(),
            );
        }
        match (record.encryption, record.encryption.label()) {
            (Encryption::Unsupported(_), Some(kind)) => {
                warnings.push(format!(
                    "Encrypted with {kind}, which ArcForge does not read."
                ));
            }
            (_, Some(kind)) => warnings.push(format!(
                "Encrypted with {kind}; reading it needs the archive's password."
            )),
            (_, None) => {}
        }
        let modified_time = modified_time(record);
        let modified = record
            .last_modified
            .map(|date| date.to_string())
            .or_else(|| {
                let timestamp = jiff::Timestamp::from_second(modified_time.utc_seconds?).ok()?;
                Some(
                    timestamp
                        .strftime(super::zip_metadata::UTC_DATE_FORMAT)
                        .to_string(),
                )
            });
        entries.push(ArchiveEntry {
            id,
            name,
            raw_name_hex: hex(&raw.name),
            raw_extra_hex: hex(&raw.extra),
            raw_comment_hex: hex(&raw.comment),
            flags: raw.flags(),
            raw_local_name_hex: hex(&record.local.name),
            raw_local_extra_hex: hex(&record.local.extra),
            local_flags: record.local.flags(),
            compressed_size: raw.compressed_size,
            size: raw.size,
            compression_method: raw.method(),
            crc32: raw.crc32(),
            kind,
            unix_mode: raw_unix_mode(record),
            // The creator identifiers 3 (Unix) and 19 (Darwin) encode POSIX
            // modes in the high half of the external attributes.
            posix_permissions: if matches!(record.raw.header[5], 3 | 19) {
                raw_unix_mode(record).map(|mode| mode & 0o7777)
            } else {
                None
            },
            is_directory: kind == EntryKind::Directory,
            encrypted: encrypted(record),
            local_header_offset: raw.local_offset,
            modified,
            modified_time,
            warnings,
            container: EntryFacts {
                size: Some(raw.size),
                packed_size: Some(raw.compressed_size),
                checksums: record
                    .records_crc32()
                    .then(|| EntryChecksum::crc32(raw.crc32()))
                    .into_iter()
                    .collect(),
                codec: Some(codec_name(record.method())),
            },
            // A ZIP link made on Unix stores its target as its data.
            link: (kind == EntryKind::Symlink).then_some(EntryLink::Symbolic {
                target: None,
                directory: None,
                junction: false,
            }),
        });
        names.compare(&entries, &raw.name);
    }
    names.warn(&mut entries, cancel)?;
    cancel.check()?;
    progress.finish(OpenProgress::entries(
        OpenPhase::Listing,
        records.len() as u64,
        total,
    ));
    if started.elapsed() >= timeout {
        return Err(ArchiveError::LimitExceeded(
            "filename interpretation time budget".into(),
        ));
    }
    Ok((entries, compressed, uncompressed))
}

fn modified_time(record: &ProviderRecord) -> ModifiedTime {
    let dos_seconds = record.last_modified.and_then(|date| {
        civil_seconds(
            date.year(),
            date.month(),
            date.day(),
            date.hour(),
            date.minute(),
            date.second(),
        )
    });
    ModifiedTime {
        utc_seconds: extra_utc_seconds(&record.raw.extra)
            .or_else(|| extra_utc_seconds(&record.local.extra)),
        dos_seconds,
    }
}

/// The modification time from an NTFS (0x000a) or extended (0x5455) extra
/// field, preferring NTFS. Malformed fields are ignored.
pub(super) fn extra_utc_seconds(extra: &[u8]) -> Option<i64> {
    let mut extended = None;
    let mut rest = extra;
    while let [a, b, c, d, tail @ ..] = rest {
        let id = u16::from_le_bytes([*a, *b]);
        let Some(data) = tail.get(..usize::from(u16::from_le_bytes([*c, *d]))) else {
            break;
        };
        match id {
            0x000a => {
                if let Some(seconds) = ntfs_modified(data) {
                    return Some(seconds);
                }
            }
            0x5455 => {
                if let [flags, a, b, c, d, ..] = data
                    && flags & 1 == 1
                {
                    // Writers disagree on whether this count is signed. With
                    // the high bit set it is either before 1970 or after
                    // January 2038, so it is not used.
                    let seconds = u32::from_le_bytes([*a, *b, *c, *d]);
                    if seconds < 0x8000_0000 {
                        extended.get_or_insert(i64::from(seconds));
                    }
                }
            }
            _ => {}
        }
        rest = &tail[data.len()..];
    }
    extended
}

fn ntfs_modified(data: &[u8]) -> Option<i64> {
    let mut rest = data.get(4..)?;
    while let [a, b, c, d, tail @ ..] = rest {
        let value = tail.get(..usize::from(u16::from_le_bytes([*c, *d])))?;
        if u16::from_le_bytes([*a, *b]) == 1 {
            let ticks = u64::from_le_bytes(value.get(..8)?.try_into().ok()?);
            // 100-nanosecond intervals since 1601-01-01 UTC.
            return (ticks != 0).then(|| (ticks / 10_000_000) as i64 - 11_644_473_600);
        }
        rest = &tail[value.len()..];
    }
    None
}

/// Seconds since 1970-01-01 00:00 for a civil date and time read as UTC.
/// An impossible date, such as February 30, gives `None`.
pub(super) fn civil_seconds(
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
) -> Option<i64> {
    let small = |value: u8| i8::try_from(value).ok();
    let civil = jiff::civil::DateTime::new(
        i16::try_from(year).ok()?,
        small(month)?,
        small(day)?,
        small(hour)?,
        small(minute)?,
        small(second)?,
        0,
    )
    .ok()?;
    let timestamp = jiff::tz::TimeZone::UTC.to_timestamp(civil).ok()?;
    Some(timestamp.as_second())
}

/// The names that occur more than once, found as the entries are listed.
/// Comparing a million names in a pass of its own left the progress of an
/// open standing still for a third of a second.
struct RepeatedNames<'a> {
    /// The first entry with these original bytes.
    raw: HashMap<&'a [u8], usize>,
    /// The first entry with an interpreted name of this hash. A name is not
    /// held here, because the list of entries that owns it still grows.
    shown: HashMap<u64, usize>,
    /// First entry, later entry, and whether the interpreted name repeats.
    found: Vec<(usize, usize, bool)>,
}

impl<'a> RepeatedNames<'a> {
    fn new(entries: usize) -> Self {
        Self {
            raw: HashMap::with_capacity(entries),
            shown: HashMap::with_capacity(entries),
            found: Vec::new(),
        }
    }

    /// Compare the last of `entries`, whose original bytes are `raw`, with
    /// those before it.
    fn compare(&mut self, entries: &[ArchiveEntry], raw: &'a [u8]) {
        let Some(last) = entries.len().checked_sub(1) else {
            return;
        };
        match self.raw.entry(raw) {
            Entry::Occupied(first) => self.found.push((*first.get(), last, false)),
            Entry::Vacant(place) => {
                place.insert(last);
            }
        }
        let name = entries[last].name.display.as_str();
        let mut hash = self.shown.hasher().hash_one(name);
        // Two different names of one hash take neighboring places.
        while let Some(&first) = self.shown.get(&hash) {
            if entries[first].name.display == name {
                self.found.push((first, last, true));
                return;
            }
            hash = hash.wrapping_add(1);
        }
        self.shown.insert(hash, last);
    }

    /// Add the warnings to the entries of every repeated name.
    fn warn(
        self,
        entries: &mut [ArchiveEntry],
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        for (first, current, interpreted) in self.found {
            cancel.check()?;
            let kind = if interpreted {
                "Interpreted filename"
            } else {
                "Original filename bytes"
            };
            let general = format!("{kind} repeats; records remain distinct by entry ID.");
            if !entries[first].warnings.contains(&general) {
                entries[first].warnings.push(general);
            }
            entries[current].warnings.push(format!(
                "{kind} also occurs at entry {first}; records remain distinct."
            ));
        }
        Ok(())
    }
}

fn is_directory(record: &ProviderRecord) -> bool {
    entry_kind(record) == EntryKind::Directory
}

/// Whether a record that [`entry_kind`] takes for a file is a folder when
/// its last byte turns out to be a separator: an empty one without a type.
fn may_be_directory(record: &ProviderRecord) -> bool {
    backslash_separates(record)
        && record.raw.name.ends_with(b"\\")
        && record.raw.size == 0
        && raw_unix_mode(record).unwrap_or(0) & 0o170_000 == 0
}

fn raw_unix_mode(record: &ProviderRecord) -> Option<u32> {
    let mode = u32_at(&record.raw.header, 38) >> 16;
    (mode != 0).then_some(mode)
}

fn entry_kind(record: &ProviderRecord) -> EntryKind {
    let attributes = u32_at(&record.raw.header, 38);
    // Volume labels, devices and Windows reparse points are not regular files.
    if attributes & 0x0448 != 0 {
        return EntryKind::Special;
    }
    let name = &record.raw.name;
    // The second byte of a character in Shift JIS, GBK or Big5 can be 0x5c.
    let separator = backslash_separates(record)
        && name.ends_with(b"\\")
        && (name.is_ascii() || record.raw.flags() & (1 << 11) != 0);
    let directory_hint = name.ends_with(b"/") || separator || attributes & 0x10 != 0;
    let file_type = raw_unix_mode(record).unwrap_or(0) & 0o170_000;
    match file_type {
        0o100_000 if directory_hint => EntryKind::Special,
        0o100_000 => EntryKind::File,
        0o040_000 => EntryKind::Directory,
        0o120_000 if directory_hint => EntryKind::Special,
        0o120_000 => EntryKind::Symlink,
        0 if directory_hint => EntryKind::Directory,
        0 => EntryKind::File,
        _ => EntryKind::Special,
    }
}

fn encrypted(record: &ProviderRecord) -> bool {
    record.encryption != Encryption::None
}

/// What the warnings of every ZIP say. They tell nothing about the one that
/// was opened.
pub(super) const ZIP_NOTES: [&str; 2] = [
    "Read-only metadata snapshot with retained local and central filename evidence. Selected entry structure is rechecked before placement.",
    "Listing does not verify payloads. CRC is verified only for successful complete entry reads.",
];

fn open_source_reader(
    source: &SourceState,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<BudgetReader, ArchiveError> {
    if let Some(set) = &source.set {
        set.check_unchanged()?;
        return Ok(BudgetReader::over_source(
            Arc::clone(set),
            None,
            limits,
            cancel,
        ));
    }
    SourceStamp::from_metadata(
        fs::metadata(&source.path).map_err(|_| ArchiveError::SourceChanged)?,
    )
    .map_err(|_| ArchiveError::SourceChanged)?;
    let file =
        super::source::open_regular(&source.path).map_err(|_| ArchiveError::SourceChanged)?;
    let current_identity = Handle::from_file(file.try_clone()?)?;
    if Some(&current_identity) != source.identity.as_ref() {
        return Err(ArchiveError::SourceChanged);
    }
    Ok(BudgetReader::windowed(
        file,
        source.window,
        None,
        limits,
        cancel,
    ))
}

fn check_source_identity(
    reader: &BudgetReader,
    path: &Path,
    identity: Option<&Handle>,
    stamp: &SourceStamp,
) -> Result<(), ArchiveError> {
    reader.check()?;
    let Some(file) = reader.file() else {
        // A split ZIP's set checks each of its files, the selected one
        // among them, by identity and stamp.
        if let Some(set) = reader.source() {
            set.check_unchanged()?;
        }
        return reader.check();
    };
    let current = SourceStamp::of(file)?;
    let path_stamp = SourceStamp::of_path(path).ok();
    if &current != stamp || path_stamp.as_ref() != Some(stamp) {
        return Err(ArchiveError::SourceChanged);
    }
    let path_identity =
        super::source::identity_at(path).map_err(|_| ArchiveError::SourceChanged)?;
    if Some(&path_identity) != identity {
        return Err(ArchiveError::SourceChanged);
    }
    reader.check()?;
    Ok(())
}

/// Check the open session's file before or after reading it, as
/// [`check_source_identity`] does with its kept stamp. A single file that
/// is the one opened and changed only by Launch Services' record of an
/// open ([`launch_services_opened`]) is taken as unchanged once its
/// directory and end records read the same: the stamp is refreshed and the
/// check passes. A failure to read the stamp or the records, a limit among
/// them, leaves the change a change; only a cancel is told as one. The
/// volumes of a set take the record in their own stamps
/// ([`KeptStamp::admits`]).
fn check_session_source(
    reader: &mut BudgetReader,
    source: &SourceState,
) -> Result<(), ArchiveError> {
    reader.forget_prefetched();
    let kept = source.stamp.get();
    let checked = check_source_identity(reader, &source.path, source.identity.as_ref(), &kept);
    if checked != Err(ArchiveError::SourceChanged) {
        return checked;
    }
    let Some(file) = reader.file() else {
        return checked;
    };
    let Ok(current) = SourceStamp::of(file) else {
        return checked;
    };
    let named = super::source::identity_at(&source.path).ok();
    if !source.stamp.opened_by_launch_services(file, &current)
        || SourceStamp::of_path(&source.path).ok().as_ref() != Some(&current)
        || named.as_ref() != source.identity.as_ref()
    {
        return checked;
    }
    match metadata_fingerprint(reader, &source.footer, &|_, _| {}) {
        Ok(fingerprint) if fingerprint == source.fingerprint => {}
        Err(ArchiveError::Cancelled) => return Err(ArchiveError::Cancelled),
        Ok(_) | Err(_) => return checked,
    }
    source.stamp.refresh(current);
    reader.check()
}

/// Check, between the entries of one pass, that the file read is unchanged,
/// from the handle read: its stamp is the kept one. Whether the path still
/// names that file is checked once where the pass starts and once where it
/// ends ([`verify_source`]); the handle reads the same file in between,
/// and each entry's local header, read again after its data, and CRC cover
/// what is read. A stamp that differs takes the full check, which knows
/// Launch Services' record of an open; a split ZIP's set checks each of its
/// files, as the full check does.
fn check_session_handle(
    reader: &mut BudgetReader,
    source: &SourceState,
) -> Result<(), ArchiveError> {
    reader.forget_prefetched();
    reader.check()?;
    match reader.file() {
        Some(file) if SourceStamp::of(file)? == source.stamp.get() => reader.check(),
        _ => check_session_source(reader, source),
    }
}

fn verify_source(reader: &mut BudgetReader, source: &SourceState) -> Result<(), ArchiveError> {
    check_session_source(reader, source)?;
    if metadata_fingerprint(reader, &source.footer, &|_, _| {})? != source.fingerprint {
        return Err(ArchiveError::SourceChanged);
    }
    for record in &source.records {
        verify_local_evidence(reader, record)?;
    }
    check_session_source(reader, source)
}

fn evidence_revision(
    central: &[u8; 32],
    records: &[ProviderRecord],
    window: super::source::SourceWindow,
    file_len: u64,
) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"arcforge-zip-name-evidence-v1\0");
    hash.update(central);
    // A ZIP in part of a file is bound to where it is; a whole file keeps
    // the revision it always had.
    if window.start() != 0 || window.len() != file_len {
        hash.update(b"window\0");
        hash.update(window.start().to_le_bytes());
        hash.update(window.len().to_le_bytes());
    }
    for record in records {
        hash.update(record.raw.local_offset.to_le_bytes());
        hash.update(record.local.metadata_len().to_le_bytes());
        hash.update(record.local.fingerprint);
    }
    hash.finalize().into()
}

/// Re-read only the original bounded extent, never lengths changed by a writer.
fn verify_local_evidence(
    reader: &mut BudgetReader,
    record: &ProviderRecord,
) -> Result<(), ArchiveError> {
    reader.check()?;
    reader.seek(SeekFrom::Start(record.raw.local_offset))?;
    let mut remaining = record.local.metadata_len();
    let mut hash = Sha256::new();
    // Most local headers fit in a few hundred bytes. Rechecking them
    // should not clear 16 KiB for each file on every pass.
    let mut short = [0; 256];
    let mut long;
    let chunk: &mut [u8] = if remaining <= short.len() as u64 {
        &mut short
    } else {
        long = [0; 16 * 1024];
        &mut long
    };
    while remaining != 0 {
        reader.check()?;
        let size = remaining.min(chunk.len() as u64) as usize;
        reader.read_exact(&mut chunk[..size])?;
        hash.update(&chunk[..size]);
        remaining -= size as u64;
    }
    if <[u8; 32]>::from(hash.finalize()) != record.local.fingerprint {
        return Err(ArchiveError::SourceChanged);
    }
    Ok(())
}

/// Whether a backslash in the name separates folders. ZIP requires `/`, but
/// some programs on Windows wrote a backslash, .NET before 4.6.1 among them.
/// On Unix (3) and Darwin (19) it is a part of the name.
fn backslash_separates(record: &ProviderRecord) -> bool {
    !matches!(record.raw.header[5], 3 | 19)
}

fn resolve_record_name(record: &ProviderRecord, choice: FilenameChoice) -> super::NameResolution {
    let mut name = resolve_names(
        HeaderNameEvidence {
            raw: &record.raw.name,
            flags: record.raw.flags(),
            extra: &record.raw.extra,
        },
        Some(HeaderNameEvidence {
            raw: &record.local.name,
            flags: record.local.flags(),
            extra: &record.local.extra,
        }),
        choice,
    );
    if backslash_separates(record) {
        name.separate_backslashes();
    }
    name
}

/// The hash of the directory and everything after it, with the archive's
/// length and the directory's offset, before those bytes are added.
fn fingerprint_start(footer: &Footer) -> Sha256 {
    let mut hash = Sha256::new();
    hash.update(footer.file_len.to_le_bytes());
    hash.update(footer.directory_offset.to_le_bytes());
    hash
}

/// The fingerprint of the bytes `reader` reads now from the directory to the
/// end, with `progress` told the bytes hashed of those to hash.
fn metadata_fingerprint(
    reader: &mut BudgetReader,
    footer: &Footer,
    progress: &dyn Fn(u64, u64),
) -> Result<[u8; 32], ArchiveError> {
    let mut hash = fingerprint_start(footer);
    let total = footer.file_len - footer.directory_offset;
    let mut remaining = total;
    reader.seek(SeekFrom::Start(footer.directory_offset))?;
    let mut chunk = [0; 64 * 1024];
    while remaining != 0 {
        reader.check()?;
        let size = usize::try_from(remaining.min(chunk.len() as u64))
            .map_err(|_| ArchiveError::LimitExceeded("metadata hash chunk size".into()))?;
        reader.read_exact(&mut chunk[..size])?;
        hash.update(&chunk[..size]);
        remaining -= size as u64;
        progress(total - remaining, total);
    }
    Ok(hash.finalize().into())
}

fn validate_local<'a>(
    reader: &mut BudgetReader,
    record: &'a ProviderRecord,
    directory_offset: u64,
    choice: Option<FilenameChoice>,
) -> Result<&'a LocalRecord, ArchiveError> {
    verify_local_evidence(reader, record)?;
    let central = &record.raw;
    let local = &record.local;
    let header = &local.header;
    record.check_local_declarations()?;
    checked_end(
        central.local_offset,
        local.metadata_len(),
        directory_offset,
        "local filename and extra fields",
    )?;
    checked_end(
        local.data_start,
        central.compressed_size,
        directory_offset,
        "selected compressed data",
    )?;
    let zip64 = zip64_extra(&local.extra)?;
    let mut position = 0;
    let size = zip64_value(u32_at(header, 22), zip64, &mut position)?;
    let compressed_size = zip64_value(u32_at(header, 18), zip64, &mut position)?;
    let descriptor = central.flags() & 8 != 0;
    if (!descriptor || u32_at(header, 14) != 0) && u32_at(header, 14) != central.crc32()
        || (!descriptor || size != 0) && size != central.size
        || (!descriptor || compressed_size != 0) && compressed_size != central.compressed_size
    {
        return invalid("selected local CRC or sizes disagree with central metadata");
    }
    if let Some(choice) = choice {
        let name = resolve_record_name(record, choice);
        if name.state == NameState::Conflict {
            return invalid("selected filename declarations conflict");
        }
        if (choice.representation.is_some() || local.name != central.name)
            && name.state != NameState::Resolved
        {
            return invalid("selected filename representation is not valid for this entry");
        }
    } else if local.name != central.name {
        return invalid("local and central filename bytes disagree without an explicit choice");
    }
    Ok(local)
}

struct Descriptor {
    end: u64,
    needs_central_sizes: bool,
}

fn validate_descriptor(
    reader: &mut BudgetReader,
    record: &ProviderRecord,
    offset: u64,
    directory_offset: u64,
) -> Result<Descriptor, ArchiveError> {
    let raw = &record.raw;
    let mut local_sizes = [0; 8];
    reader.read_at(raw.local_offset + 18, &mut local_sizes)?;
    let wide_required = raw.size >= u64::from(u32::MAX)
        || raw.compressed_size >= u64::from(u32::MAX)
        || u32_at(&local_sizes, 0) == u32::MAX
        || u32_at(&local_sizes, 4) == u32::MAX;
    let central_sizes = u32_at(&raw.header, 20) == u32::MAX || u32_at(&raw.header, 24) == u32::MAX;
    // A central size sentinel may be the only width declaration. Do not
    // treat a ZIP64 offset as evidence about the descriptor sizes.
    let widths: &[bool] = if wide_required {
        &[true]
    } else if central_sizes {
        &[true, false]
    } else {
        &[false]
    };
    let minimum = if wide_required { 20 } else { 12 };
    checked_end(offset, minimum, directory_offset, "data descriptor")?;
    let mut bytes = [0; 24];
    let available = (directory_offset - offset).min(if wide_required || central_sizes {
        24
    } else {
        16
    }) as usize;
    reader.read_at(offset, &mut bytes[..available])?;
    for &wide in widths {
        let length = if wide { 20 } else { 12 };
        // A CRC may equal the optional descriptor signature. Accept either
        // complete matching layout after comparing CRC and both sizes.
        for start in [0, 4] {
            if available < start + length || start == 4 && bytes[..4] != *b"PK\x07\x08" {
                continue;
            }
            let crc = u32_at(&bytes, start);
            let (compressed, size) = if wide {
                (u64_at(&bytes, start + 4), u64_at(&bytes, start + 12))
            } else {
                (
                    u64::from(u32_at(&bytes, start + 4)),
                    u64::from(u32_at(&bytes, start + 8)),
                )
            };
            if crc == raw.crc32() && compressed == raw.compressed_size && size == raw.size {
                return Ok(Descriptor {
                    end: offset + (start + length) as u64,
                    needs_central_sizes: wide && !wide_required,
                });
            }
        }
    }
    invalid("selected data descriptor disagrees with central metadata")
}

fn payload_read_error(error: std::io::Error) -> ArchiveError {
    // flate2 reports malformed Deflate bytes as InvalidInput. Keep OS errors
    // and the reader's typed budget/cancellation errors on their usual path.
    if error.kind() == std::io::ErrorKind::InvalidInput && error.raw_os_error().is_none() {
        ArchiveError::InvalidArchive(error.to_string())
    } else {
        error.into()
    }
}
