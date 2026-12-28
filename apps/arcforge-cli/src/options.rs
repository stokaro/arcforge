//! From the options of a command to what the archive code takes: the checks
//! between options, the limits, and the rules for names. Nothing here opens
//! the archive.

use std::cell::OnceCell;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use arcforge_core::ArchiveOperation;
use arcforge_core::archive::preset::{
    Destination, ExtractPreset, ExtractRequest, PasswordPolicy, PresetFormat,
};
use arcforge_core::archive::{
    ArchiveLimits, ArchiveSnapshot, CancellationToken, CommentChoice, ConversionFormat,
    DecoderMemory, EntryId, ExtractionOptions, FileState, FilenameChoice, FilenamePolicy,
    ListingFormat, MAX_ARCHIVE_COMMENT_BYTES, OutputAccess, Placement, Publication, SidecarPolicy,
    SidecarReference, StreamLimits, TraversalBudget, TraversalLimits, UpdateMode,
};
use arcforge_core::settings::{AppleDoublePolicy, ZipWriteProfile};

use crate::cli::args::{
    EntryLimits, Inner, MemoryLimit, Names, OpenAs, Password, Save, WorkLimits, ZipLimits,
};
use crate::cli::commands::{
    ChangePassword, Comment, Convert, Delete, Edit, ExportEntry, ExportListing, ExportMessage,
    Extract, Hash, Info, Inventory, List, Mkdir, NamesConvert, NamesExportProfile, NamesPreview,
    Open, Preview, Rename, Scan, Test, Transfer, Update,
};
use crate::cli::usage::{Reason, Usage};
use crate::filter::{Filter, FilterArguments};
use crate::password::{self, NewPassword, PasswordSource};
use crate::{conversion, post_actions, preset};

/// The read and time limits a script set, as one budget for the command.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScriptBudget {
    pub started: Instant,
    pub time: Option<Duration>,
    pub read_bytes: Option<u64>,
    /// The `--max-memory-bytes` value, which every decoder of the command
    /// keeps to.
    pub memory: Option<u64>,
}

/// What is left of a [`ScriptBudget`] once the archive is open.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Remaining {
    pub time: Option<Duration>,
    pub read_bytes: Option<u64>,
    pub memory: Option<u64>,
}

impl Remaining {
    /// `limits` held to what is left: the smaller of each, and the memory
    /// the script set.
    pub fn bound(self, mut limits: StreamLimits) -> StreamLimits {
        if let Some(time) = self.time {
            limits.operation_timeout = limits.operation_timeout.min(time);
        }
        if let Some(bytes) = self.read_bytes {
            limits.max_read_bytes = limits.max_read_bytes.min(bytes);
        }
        if let Some(bytes) = self.memory {
            limits.decoder_memory = DecoderMemory::Allowed(bytes);
        }
        limits
    }
}

impl ScriptBudget {
    /// The traversal budget of everything the command opens: the selected
    /// file, each detection, and the copy and open of each --inner entry,
    /// password retries included. The script's read and time limits share
    /// this budget with its explicit nested limits.
    pub fn traversal(
        &self,
        limits: &ArchiveLimits,
        mut traversal: TraversalLimits,
        cancel: &CancellationToken,
    ) -> TraversalBudget {
        if let Some(read_bytes) = self.read_bytes {
            traversal.max_read_bytes = read_bytes;
        }
        if let Some(time) = self.time {
            traversal.time_limit = time.saturating_sub(self.started.elapsed());
        }
        traversal.max_metadata_bytes = limits.max_metadata_bytes;
        TraversalBudget::new(traversal, cancel)
    }

    /// What is left after an open of `snapshot`: the snapshot counts what
    /// its whole open read, with every archive it is inside. A provider
    /// that does not count what its open read is taken to have read the
    /// whole file once.
    pub fn after_open(&self, snapshot: &ArchiveSnapshot) -> Remaining {
        Remaining {
            memory: self.memory,
            time: self
                .time
                .map(|time| time.saturating_sub(self.started.elapsed())),
            read_bytes: self.read_bytes.map(|bytes| {
                let opened = snapshot.bytes_read_opening().unwrap_or_else(|| {
                    std::fs::metadata(snapshot.path()).map_or(bytes, |metadata| metadata.len())
                });
                bytes.saturating_sub(opened)
            }),
        }
    }
}

/// The option that chooses the ZIP write profile of create and of a ZIP
/// save, as ZIP Write Limits does in the desktop.
pub(crate) const ZIP_WRITE_LIMITS: &str = "--zip-write-limits";

/// Whether a `--zip-write-limits` profile sets limits. Standard and
/// large-archives do. No-limits, the default, asks for none, so a write of
/// another format, which never applies a profile, accepts it and refuses the
/// other two rather than ignore what they promise.
pub(crate) fn sets_zip_limits(profile: Option<ZipWriteProfile>) -> bool {
    profile.is_some_and(|profile| profile != ZipWriteProfile::NoLimits)
}

pub(crate) struct ArchiveOptions {
    pub path: PathBuf,
    pub json: bool,
    pub csv: bool,
    /// List the provider-neutral container model instead of ZIP records.
    pub container: bool,
    pub policy: FilenamePolicy,
    pub entries: Vec<u64>,
    pub folders: Vec<String>,
    pub name: Option<String>,
    /// The destination folder of `move` or the parent of `new-folder`;
    /// empty is the archive root.
    pub destination: Option<String>,
    pub output: Option<PathBuf>,
    pub metadata_revision: Option<String>,
    pub view_revision: Option<String>,
    pub expected_rewrite: Option<String>,
    pub limits: ArchiveLimits,
    pub stream_limits: StreamLimits,
    /// The ZIP write profile `--zip-write-limits` chose, the base of
    /// `stream_limits`; it applies to a ZIP save only.
    pub zip_profile: Option<ZipWriteProfile>,
    /// The read and time limits a script set for the whole command.
    pub budget: ScriptBudget,
    /// What is left of `budget` once the archive is open.
    pub remaining: Remaining,
    pub format: ListingFormat,
    pub expected_sha256: Option<String>,
    /// The sha256sum list `hash --check` verifies, read before the archive
    /// opens.
    pub checksums: Option<PathBuf>,
    pub filename_profile: Option<PathBuf>,
    pub comment_choice: CommentChoice,
    pub conversion: Option<(ConversionFormat, conversion::Consent)>,
    pub dry_run: bool,
    pub publication: Publication,
    /// The replacement archive comment for `comment`; empty removes it.
    pub archive_comment: Option<String>,
    /// What `password` does to the archive's password.
    pub new_password: Option<NewPassword>,
    pub encrypt_names: Option<bool>,
    /// Placement, layout and conflict choices of `extract`.
    pub extraction: ExtractionOptions,
    /// Files and folders on disk for `update`.
    pub sources: Vec<PathBuf>,
    pub mode: UpdateMode,
    pub skip_problems: bool,
    /// Read the entries from their local headers (Scan for Entries).
    pub scan_entries: bool,
    /// Where the password of an encrypted archive comes from.
    pub password: PasswordSource,
    /// How to read the selected file (`--open-as`), when not by default.
    pub open_as: Option<String>,
    /// Entries to open as archives, one inside the other (`--inner`).
    pub inner: Vec<InnerLayer>,
    /// The most one private copy of an `--inner` entry may hold.
    pub max_spool_bytes: Option<u64>,
    /// Limits shared across all `--inner` levels, independent of each entry's size.
    pub traversal_limits: TraversalLimits,
    /// Files chosen for names the archive needs beside it (`--sidecar`),
    /// such as the volumes of a set, by the name as the file system has
    /// it.
    pub sidecars: Vec<(OsString, PathBuf)>,
    /// What may be read beside the archive, with these files: see
    /// [`Self::beside`].
    pub beside: OnceCell<SidecarPolicy>,
    /// The archive when the command first looked at it, once it did.
    pub since: Option<FileState>,
    /// The entries to work on by rules instead of IDs, or for `update` the
    /// files to take.
    pub filter: Filter,
    /// The plan the preset of an extraction gave.
    pub preset: Option<preset::Plan>,
    /// What follows a successful extraction or save (`--after-*`).
    pub after: Option<Rc<post_actions::Actions>>,
}

/// One `--inner ID[=INTERPRETATION]`: an entry of the archive before it,
/// opened as an archive.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct InnerLayer {
    pub entry: EntryId,
    pub open_as: Option<String>,
}

impl ArchiveOptions {
    /// What a command without options does with `path`.
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            json: false,
            csv: false,
            container: false,
            policy: FilenamePolicy::default(),
            entries: Vec::new(),
            folders: Vec::new(),
            name: None,
            destination: None,
            output: None,
            metadata_revision: None,
            view_revision: None,
            expected_rewrite: None,
            // The user started the command and can stop it, so nothing has an
            // entry, metadata, read or time limit unless an option sets one.
            limits: ArchiveLimits::user_started(),
            stream_limits: StreamLimits::user_started(),
            zip_profile: None,
            budget: ScriptBudget {
                started: Instant::now(),
                time: None,
                read_bytes: None,
                memory: None,
            },
            remaining: Remaining::default(),
            format: ListingFormat::default(),
            expected_sha256: None,
            checksums: None,
            filename_profile: None,
            comment_choice: CommentChoice::default(),
            conversion: None,
            dry_run: false,
            publication: Publication::NewFile,
            archive_comment: None,
            new_password: None,
            encrypt_names: None,
            extraction: ExtractionOptions::default(),
            sources: Vec::new(),
            mode: UpdateMode::AddReplace,
            skip_problems: false,
            scan_entries: false,
            password: PasswordSource::None,
            open_as: None,
            inner: Vec::new(),
            max_spool_bytes: None,
            traversal_limits: TraversalLimits::default(),
            sidecars: Vec::new(),
            beside: OnceCell::new(),
            since: None,
            filter: Filter::default(),
            preset: None,
            after: None,
        }
    }

    /// Plain names beside the archive, and the files given for names. One policy for
    /// the whole command, which knows in the end what was asked for.
    pub fn beside(&self) -> &SidecarPolicy {
        self.beside.get_or_init(|| {
            let mut policy = SidecarPolicy::siblings_of(&self.path);
            for (name, path) in &self.sidecars {
                policy.approve(&SidecarReference::Derived(name.clone()), path.clone());
            }
            policy
        })
    }

    /// A command that opens `path`.
    fn opening(
        path: PathBuf,
        open: Open,
        entry: EntryLimits,
        zip: ZipLimits,
    ) -> Result<Self, Usage> {
        let mut options = Self::new(path);
        options.set_password(open.password);
        options.set_open_as(open.open_as)?;
        options.set_names(open.names)?;
        options.set_limits(open.work, open.memory, entry, zip);
        Ok(options)
    }

    fn set_password(&mut self, password: Password) {
        self.password = PasswordSource::from(password);
    }

    fn set_open_as(&mut self, open_as: OpenAs) -> Result<(), Usage> {
        self.open_as = open_as.open_as;
        self.sidecars = distinct_sidecars(open_as.sidecar)?;
        Ok(())
    }

    fn set_names(&mut self, names: Names) -> Result<(), Usage> {
        self.policy.archive.encoding = names.filename_encoding.and_then(|choice| choice.0);
        self.policy.archive.recovery = names.filename_encoding_mode.unwrap_or_default();
        let choices = names
            .entry_encoding
            .into_iter()
            .map(|choice| (choice, false))
            .chain(names.recover_entry.into_iter().map(|choice| (choice, true)))
            .map(|(choice, recovery)| {
                let decision = FilenameChoice {
                    encoding: choice.encoding.0,
                    recovery,
                    ..FilenameChoice::default()
                };
                (choice.entry, decision)
            })
            .chain(names.entry_name.into_iter().map(|choice| {
                let decision = FilenameChoice {
                    representation: Some(choice.candidate),
                    ..FilenameChoice::default()
                };
                (choice.entry, decision)
            }));
        for (id, choice) in choices {
            if self.policy.entries.insert(id, choice).is_some() {
                return Err(Usage::new(
                    Reason::RepeatedOption,
                    format!("entry {id} has more than one choice for its name"),
                ));
            }
        }
        self.policy.validate()?;
        if !self.policy.entries.is_empty() && names.metadata_revision.is_none() {
            return Err(needs_revision("a choice for the name of one entry"));
        }
        self.metadata_revision = names.metadata_revision;
        self.filename_profile = names.filename_profile;
        Ok(())
    }

    /// A limit a script sets bounds opening the archive too, so a commit and
    /// the archive it opened agree on the record count. The read and time
    /// limits are one budget: the operation gets what the open left.
    fn set_limits(
        &mut self,
        work: WorkLimits,
        memory: MemoryLimit,
        entry: EntryLimits,
        zip: ZipLimits,
    ) {
        self.zip_profile = zip.zip_write_limits;
        // The profile is the base; a limit option changes one of its values.
        let base = match zip.zip_write_limits {
            Some(profile) => profile.limits(),
            None => StreamLimits::user_started(),
        };
        self.stream_limits = limited(base, work, memory, entry);
        self.budget.time = work.time_limit_seconds.map(Duration::from_secs);
        self.budget.read_bytes = work.max_read_bytes;
        self.budget.memory = memory.max_memory_bytes;
        if let Some(entries) = work.max_entries {
            self.limits.max_entries = entries;
        }
        if let Some(bytes) = work.max_read_bytes {
            self.limits.max_read_bytes = bytes;
        }
        if let Some(time) = self.budget.time {
            self.limits.operation_timeout = time;
        }
        if let Some(bytes) = memory.max_memory_bytes {
            self.limits.decoder_memory = DecoderMemory::Allowed(bytes);
        }
    }

    fn set_inner(&mut self, inner: Inner) -> Result<(), Usage> {
        if inner.inner.is_empty() {
            let given = [
                ("--max-spool-bytes", inner.max_spool_bytes.is_some()),
                ("--max-inner-depth", inner.max_inner_depth.is_some()),
                (
                    "--max-inner-decoded-bytes",
                    inner.max_inner_decoded_bytes.is_some(),
                ),
                (
                    "--max-inner-temp-bytes",
                    inner.max_inner_temp_bytes.is_some(),
                ),
            ];
            if let Some((option, _)) = given.into_iter().find(|(_, given)| *given) {
                return Err(Usage::prerequisite(format!(
                    "'{option}' is a limit of '--inner', which is missing"
                ))
                .about(option));
            }
            return Ok(());
        }
        self.inner = inner
            .inner
            .into_iter()
            .map(|(entry, open_as)| InnerLayer { entry, open_as })
            .collect();
        self.max_spool_bytes = inner.max_spool_bytes;
        let limits = &mut self.traversal_limits;
        limits.max_depth = inner.max_inner_depth.unwrap_or(limits.max_depth);
        limits.max_decoded_bytes = inner
            .max_inner_decoded_bytes
            .unwrap_or(limits.max_decoded_bytes);
        limits.max_temp_bytes = inner.max_inner_temp_bytes.unwrap_or(limits.max_temp_bytes);
        Ok(())
    }

    fn set_entries(&mut self, entries: Vec<EntryId>) -> Result<(), Usage> {
        let mut seen = BTreeSet::new();
        if let Some(id) = entries.iter().find(|id| !seen.insert(**id)) {
            return Err(Usage::new(
                Reason::RepeatedOption,
                format!("entry {id} was selected more than once"),
            )
            .about("--entry"));
        }
        self.entries = entries;
        Ok(())
    }

    fn set_folders(&mut self, folders: Vec<String>) -> Result<(), Usage> {
        let mut seen = BTreeSet::new();
        for folder in &folders {
            if folder.is_empty() {
                return Err(
                    Usage::invalid("'--folder' needs the path of a folder").about("--folder")
                );
            }
            if !seen.insert(folder) {
                return Err(Usage::new(
                    Reason::RepeatedOption,
                    format!("folder {folder:?} was selected more than once"),
                )
                .about("--folder"));
            }
        }
        self.folders = folders;
        Ok(())
    }

    /// A command that saves the archive with a change.
    fn editing(command: &str, path: PathBuf, edit: Edit) -> Result<Self, Usage> {
        let Edit {
            save,
            after,
            open,
            entry_limits,
            zip,
            json,
        } = edit;
        let mut options = Self::opening(path, open, entry_limits, zip)?;
        options.json = json.json;
        options.set_save(command, save)?;
        options.after =
            post_actions::Options::from(after).into_actions(json.json, options.dry_run)?;
        Ok(options)
    }

    fn set_save(&mut self, command: &str, save: Save) -> Result<(), Usage> {
        self.publication = if save.in_place {
            Publication::ReplaceSource
        } else if save.overwrite {
            Publication::ReplaceExisting
        } else {
            Publication::NewFile
        };
        if save.overwrite && save.output.is_none() {
            return Err(Usage::prerequisite(
                "'--overwrite' is about the file of '--output', which is missing",
            )
            .about("--overwrite"));
        }
        self.dry_run = save.dry_run;
        self.expected_rewrite = save.expect_rewrite;
        self.output = save.output;
        // These two can also be reviewed before there is a destination.
        let reviews_alone = matches!(command, "update" | "names convert") && self.dry_run;
        if !self.has_save_target() && !reviews_alone {
            return Err(Usage::missing(format!(
                "'{command}' needs '--output' with a new archive, or '--in-place'"
            ))
            .about("--output"));
        }
        Ok(())
    }

    pub fn has_save_target(&self) -> bool {
        self.output.is_some() || self.publication == Publication::ReplaceSource
    }
}

/// `base` with the limits a command gave.
pub(crate) fn limited(
    base: StreamLimits,
    work: WorkLimits,
    memory: MemoryLimit,
    entry: EntryLimits,
) -> StreamLimits {
    StreamLimits {
        max_entries: work.max_entries.unwrap_or(base.max_entries),
        max_entry_bytes: entry.max_entry_bytes.unwrap_or(base.max_entry_bytes),
        max_total_bytes: entry.max_total_bytes.unwrap_or(base.max_total_bytes),
        max_read_bytes: work.max_read_bytes.unwrap_or(base.max_read_bytes),
        operation_timeout: work
            .time_limit_seconds
            .map_or(base.operation_timeout, Duration::from_secs),
        decoder_memory: memory
            .max_memory_bytes
            .map_or(base.decoder_memory, DecoderMemory::Allowed),
    }
}

fn needs_revision(what: &str) -> Usage {
    Usage::prerequisite(format!("{what} needs '--metadata-revision'"))
        .about("--metadata-revision")
        .next("'afc info' and 'afc list' show the revision. An entry ID is good for that revision only.")
}

/// The files of `--sidecar`, each name once.
pub(crate) fn distinct_sidecars(
    sidecars: Vec<(OsString, PathBuf)>,
) -> Result<Vec<(OsString, PathBuf)>, Usage> {
    let mut seen = BTreeSet::new();
    if let Some((name, _)) = sidecars.iter().find(|(name, _)| !seen.insert(name)) {
        return Err(Usage::new(
            Reason::RepeatedOption,
            format!("'--sidecar' names {name:?} more than once"),
        )
        .about("--sidecar"));
    }
    Ok(sidecars)
}

/// What a filter of a command that reads entries asks for.
fn entry_filter(
    filter: crate::cli::args::Filter,
    list_affected: bool,
    csv: bool,
) -> Result<FilterArguments, Usage> {
    if csv && !list_affected {
        return Err(Usage::prerequisite(
            "'--csv' is about the listing of '--list-affected', which is missing",
        )
        .about("--csv"));
    }
    Ok(FilterArguments::new(filter, false, list_affected))
}

pub(crate) fn list(list: List) -> Result<ArchiveOptions, Usage> {
    let mut options = ArchiveOptions::opening(
        list.archive,
        list.open,
        EntryLimits::default(),
        ZipLimits::default(),
    )?;
    options.json = list.json.json;
    options.csv = list.output.csv;
    options.container = list.output.container;
    if options.container && !options.json {
        return Err(Usage::prerequisite("'--container' needs '--json'").about("--container"));
    }
    options.scan(list.scan);
    options.set_inner(list.inner)?;
    options.filter =
        FilterArguments::new(list.filter, false, list.list_affected.list_affected).finish()?;
    Ok(options)
}

impl ArchiveOptions {
    fn scan(&mut self, scan: Scan) {
        self.scan_entries = scan.scan_entries;
    }
}

pub(crate) fn info(info: Info) -> Result<ArchiveOptions, Usage> {
    let mut options = ArchiveOptions::opening(
        info.archive,
        info.open,
        EntryLimits::default(),
        ZipLimits::default(),
    )?;
    options.json = info.json.json;
    options.scan(info.scan);
    options.set_inner(info.inner)?;
    options.set_entries(info.entry)?;
    Ok(options)
}

pub(crate) fn preview(preview: Preview) -> Result<ArchiveOptions, Usage> {
    let mut options = ArchiveOptions::opening(
        preview.archive,
        preview.open,
        EntryLimits::default(),
        ZipLimits::default(),
    )?;
    options.json = preview.json.json;
    options.scan(preview.scan);
    options.set_inner(preview.inner)?;
    options.entries = vec![preview.entry];
    if let Some(bytes) = preview.max_bytes {
        options.limits.max_preview_bytes = bytes;
    }
    Ok(options)
}

pub(crate) fn test(test: Test) -> Result<ArchiveOptions, Usage> {
    let mut options = ArchiveOptions::opening(
        test.archive,
        test.open,
        EntryLimits::default(),
        ZipLimits::default(),
    )?;
    options.json = test.json.json;
    options.csv = test.csv.csv;
    options.scan(test.scan);
    options.set_inner(test.inner)?;
    options.set_entries(test.entries.entry)?;
    options.filter =
        entry_filter(test.filter, test.list_affected.list_affected, test.csv.csv)?.finish()?;
    Ok(options)
}

pub(crate) fn hash(hash: Hash) -> Result<ArchiveOptions, Usage> {
    let mut options = ArchiveOptions::opening(
        hash.archive,
        hash.open,
        EntryLimits::default(),
        ZipLimits::default(),
    )?;
    options.json = hash.json.json;
    options.csv = hash.csv.csv;
    options.scan(hash.scan);
    options.set_inner(hash.inner)?;
    options.set_entries(hash.entries.entry)?;
    if hash.expect.is_some() && options.entries.len() != 1 {
        return Err(
            Usage::prerequisite("'--expect' needs exactly one '--entry'").about("--expect"),
        );
    }
    options.expected_sha256 = hash.expect;
    options.checksums = hash.check;
    options.filter =
        entry_filter(hash.filter, hash.list_affected.list_affected, hash.csv.csv)?.finish()?;
    Ok(options)
}

pub(crate) fn inventory(inventory: Inventory) -> Result<ArchiveOptions, Usage> {
    let mut options = ArchiveOptions::opening(
        inventory.archive,
        inventory.open,
        EntryLimits::default(),
        ZipLimits::default(),
    )?;
    options.json = true;
    options.set_inner(inventory.inner)?;
    Ok(options)
}

pub(crate) fn export_listing(export: ExportListing) -> Result<ArchiveOptions, Usage> {
    let mut options = ArchiveOptions::opening(
        export.archive,
        export.open,
        EntryLimits::default(),
        ZipLimits::default(),
    )?;
    options.json = export.json.json;
    options.set_inner(export.inner)?;
    options.set_entries(export.entry)?;
    options.format = export.format.unwrap_or_default();
    options.output = Some(export.output);
    Ok(options)
}

pub(crate) fn export_entry(export: ExportEntry) -> Result<ArchiveOptions, Usage> {
    let mut options = ArchiveOptions::opening(
        export.archive,
        export.open,
        export.entry_limits,
        ZipLimits::default(),
    )?;
    options.json = export.json.json;
    options.set_inner(export.inner)?;
    options.entries = vec![export.entry];
    options.view_revision = Some(export.view_revision);
    options.output = Some(export.output);
    Ok(options)
}

pub(crate) fn export_message(export: ExportMessage) -> Result<ArchiveOptions, Usage> {
    let mut options = ArchiveOptions::opening(
        export.archive,
        export.open,
        export.entry_limits,
        ZipLimits::default(),
    )?;
    options.json = export.json.json;
    options.csv = export.csv.csv;
    options.set_inner(export.inner)?;
    options.set_entries(export.entry)?;
    let list_affected = export.list_affected.list_affected;
    options.filter = entry_filter(export.filter, list_affected, export.csv.csv)?.finish()?;
    if export.directory.is_some() {
        options.extraction.placement = Placement::ExistingDirectory;
    }
    options.output = export.output.or(export.directory);
    Ok(options)
}

pub(crate) fn extract(extract: Extract) -> Result<ArchiveOptions, Usage> {
    let mut options = ArchiveOptions::opening(
        extract.archive,
        extract.open,
        extract.entry_limits,
        ZipLimits::default(),
    )?;
    options.json = extract.json.json;
    options.csv = extract.csv.csv;
    options.dry_run = extract.dry_run;
    options.scan(extract.scan);
    options.set_inner(extract.inner)?;
    options.set_entries(extract.entry)?;
    let list_affected = extract.list_affected.list_affected;
    let mut filter = entry_filter(extract.filter, list_affected, extract.csv.csv)?;
    let mut after = post_actions::Options::from(extract.after);
    if let Some(choice) = extract.apple_double
        && !choice.is_available()
    {
        return Err(Usage::new(
            Reason::Unavailable,
            "'--apple-double apply' needs macOS, which stores this metadata. Use keep or skip",
        )
        .about("--apple-double"));
    }
    let placement = extract
        .into
        .is_some()
        .then_some(Placement::ExistingDirectory);
    options.output = extract.output.or(extract.into);
    let extraction = &mut options.extraction;
    for (path, choice) in extract.choice {
        if let Some(twice) = extraction
            .choices
            .insert(path.clone(), choice)
            .map(|_| path)
        {
            return Err(Usage::new(
                Reason::RepeatedOption,
                format!("'--choice' was given more than once for {twice:?}"),
            )
            .about("--choice"));
        }
    }
    if let Some(placement) = placement {
        extraction.placement = placement;
    }
    if let Some(choice) = extract.if_exists {
        extraction.files = choice;
    }
    if let Some(choice) = extract.folders {
        extraction.folders = choice;
    }
    if let Some(choice) = extract.names {
        extraction.names = choice;
    }
    if let Some(choice) = extract.apple_double {
        extraction.apple_double = choice;
    }
    extraction.flatten = extract.flat;
    extraction.skip_empty_folders = extract.skip_empty_folders;
    extraction.preserve_metadata = extract.preserve_metadata;
    if extract.private {
        extraction.access = OutputAccess::Private;
    }
    extraction.leave_out_download_mark = extract.leave_out_download_mark;
    let preset = preset::PresetArguments::from(extract.preset);
    if preset.is_used() {
        let (resolved, shown) = preset.load()?.extract(
            ExtractRequest {
                explicit: ExtractPreset {
                    placement: options
                        .output
                        .as_ref()
                        .map(|_| options.extraction.placement),
                    existing_files: extract.if_exists,
                    existing_folders: extract.folders,
                    flat: extract.flat.then_some(true),
                    skip_empty_folders: extract.skip_empty_folders.then_some(true),
                    preserve_metadata: extract.preserve_metadata.then_some(true),
                    apple_double: extract.apple_double.map(AppleDoublePolicy::Always),
                    leave_out_download_mark: extract.leave_out_download_mark.then_some(true),
                    filter: filter.chosen_rules()?,
                    after: std::mem::take(&mut after).into_plan()?,
                    ..ExtractPreset::default()
                },
                path: options.output.take(),
                password_given: options.password != PasswordSource::None,
                preset: None,
                archive: &options.path,
            },
            options.dry_run || list_affected,
        )?;
        options.output = match resolved.destination {
            Destination::Path(path) => Some(path),
            Destination::Ask if list_affected => None,
            Destination::Ask => {
                return Err(Usage::missing(
                    "the preset asks for the destination: add '--output' with a new folder, or '--into' with an existing one",
                )
                .about("--output"));
            }
        };
        options.extraction = ExtractionOptions {
            names: options.extraction.names,
            choices: std::mem::take(&mut options.extraction.choices),
            access: options.extraction.access,
            // The option of the command wins over the preset.
            preserve_metadata: resolved.options.preserve_metadata
                && options.extraction.access != OutputAccess::Private,
            ..resolved.options
        };
        filter.resolve(resolved.filter, false);
        after.resolve(resolved.after);
        // Without a terminal nothing is asked, and an archive that needs a
        // password says so. One that needs none is extracted.
        if resolved.password != PasswordPolicy::None
            && options.password == PasswordSource::None
            && password::terminal_available()
        {
            options.password = PasswordSource::Terminal;
        }
        options.preset = Some(shown);
    }
    if options.output.is_none() && !list_affected {
        return Err(Usage::missing(
            "'extract' needs '--output' with a new folder, or '--into' with an existing one",
        )
        .about("--output"));
    }
    options.filter = filter.finish()?;
    options.after = after.into_actions(options.json, options.dry_run)?;
    Ok(options)
}

pub(crate) fn convert(convert: Convert) -> Result<ArchiveOptions, Usage> {
    let format = conversion_format(convert.format, &convert.output)?;
    let mut options = ArchiveOptions::opening(
        convert.archive,
        convert.open,
        convert.entry_limits,
        ZipLimits::default(),
    )?;
    options.json = convert.json.json;
    options.dry_run = convert.dry_run;
    options.set_inner(convert.inner)?;
    options.output = Some(convert.output);
    options.conversion = Some((
        format,
        conversion::Consent {
            allow_comment_loss: convert.allow_comment_loss,
            allow_encryption_loss: convert.allow_encryption_loss,
            follow_links: convert.follow_links,
        },
    ));
    Ok(options)
}

/// The format `convert` writes: what `--format` says, or the suffix.
fn conversion_format(
    chosen: Option<ConversionFormat>,
    output: &Path,
) -> Result<ConversionFormat, Usage> {
    const WRITES: &str = "'convert' writes ZIP, 7z and TAR";
    if let Some(chosen) = chosen {
        let format = match chosen {
            ConversionFormat::Zip => PresetFormat::Zip,
            ConversionFormat::SevenZip => PresetFormat::SevenZip,
            ConversionFormat::Tar => PresetFormat::Tar(None),
        };
        contradiction(format, output, "--format")?;
        return Ok(chosen);
    }
    match PresetFormat::of_file_name(output) {
        Some(PresetFormat::Zip) => Ok(ConversionFormat::Zip),
        Some(PresetFormat::SevenZip) => Ok(ConversionFormat::SevenZip),
        Some(PresetFormat::Tar(None)) => Ok(ConversionFormat::Tar),
        Some(other) => Err(Usage::invalid(format!(
            "{WRITES}, and the name of the new archive is for {}",
            other.name()
        ))
        .about("--output")
        .next("Give a name that ends in .zip, .7z or .tar.")),
        None => Err(unknown_suffix(output).about("--output")),
    }
}

/// An error when the name of a new archive has the suffix of a format other
/// than `format`, which `from` chose.
pub(crate) fn contradiction(format: PresetFormat, output: &Path, from: &str) -> Result<(), Usage> {
    let Some(suffix) = format.suffix_of_another(output) else {
        return Ok(());
    };
    Err(Usage::conflict(format!(
        "'{from}' says {}, and the name of the new archive ends in .{suffix}",
        format.name()
    ))
    .about(from)
    .next(format!(
        "Give a name that ends in .{}, or another '--format'.",
        format.extension()
    )))
}

pub(crate) fn unknown_suffix(output: &Path) -> Usage {
    Usage::missing(format!(
        "the name {:?} does not say the format of the new archive: add '--format'",
        output.file_name().unwrap_or(output.as_os_str())
    ))
    .next("Run 'afc help formats' for the formats and their suffixes.")
}

pub(crate) fn update(update: Update) -> Result<ArchiveOptions, Usage> {
    let mut options = ArchiveOptions::editing("update", update.archive, update.edit)?;
    options.sources = update.inputs;
    options.destination = update.to.map(folder_in_archive);
    options.mode = update.mode.unwrap_or(UpdateMode::AddReplace);
    options.skip_problems = update.skip_problems;
    options.filter =
        FilterArguments::new(update.filter, update.gitignore.gitignore, false).finish()?;
    if options.mode == UpdateMode::Synchronize
        && options
            .after
            .as_ref()
            .is_some_and(|after| after.moves_sources())
    {
        return Err(Usage::conflict(
            "with '--mode sync' the archive follows the folder, so the folder cannot be moved away after it",
        )
        .about("--mode"));
    }
    Ok(options)
}

/// A folder inside the archive, where `/` and nothing are the top.
fn folder_in_archive(folder: String) -> String {
    folder.trim_start_matches('/').to_owned()
}

pub(crate) fn delete(delete: Delete) -> Result<ArchiveOptions, Usage> {
    let list_affected = delete.list_affected.list_affected;
    let filter = entry_filter(delete.filter, list_affected, delete.csv.csv)?;
    if !list_affected && delete.entry.is_empty() && !filter.has_rules() {
        return Err(
            Usage::missing("'delete' needs '--entry' or a filter such as '--include'")
                .about("--entry"),
        );
    }
    if filter.has_rules() && !filter.includes_something() {
        return Err(Usage::missing(
            "'delete' needs a filter that says what to delete, such as '--include'. '--exclude' alone would delete everything else",
        )
        .about("--include"));
    }
    let mut options = if list_affected {
        let Edit {
            save,
            after: _,
            open,
            entry_limits,
            zip,
            json,
        } = delete.edit;
        let mut options = ArchiveOptions::opening(delete.archive, open, entry_limits, zip)?;
        options.json = json.json;
        options.dry_run = save.dry_run;
        options
    } else {
        ArchiveOptions::editing("delete", delete.archive, delete.edit)?
    };
    options.csv = delete.csv.csv;
    options.set_entries(delete.entry)?;
    options.filter = filter.finish()?;
    Ok(options)
}

pub(crate) fn rename(rename: Rename) -> Result<ArchiveOptions, Usage> {
    if rename.entry.is_none() && rename.folder.is_none() {
        return Err(Usage::missing("'rename' needs '--entry' or '--folder'").about("--entry"));
    }
    if rename.name.is_empty() {
        return Err(Usage::invalid("'--name' cannot be empty").about("--name"));
    }
    let mut options = ArchiveOptions::editing("rename", rename.archive, rename.edit)?;
    options.entries = rename.entry.into_iter().collect();
    options.set_folders(rename.folder.into_iter().collect())?;
    options.name = Some(rename.name);
    Ok(options)
}

/// `move` and `copy`, which `operation` tells apart.
pub(crate) fn transfer(
    operation: ArchiveOperation,
    transfer: Transfer,
) -> Result<ArchiveOptions, Usage> {
    let command = operation.name();
    if transfer.entry.is_empty() && transfer.folder.is_empty() {
        return Err(Usage::missing(format!(
            "'{command}' needs at least one '--entry' or '--folder'"
        ))
        .about("--entry"));
    }
    let mut options = ArchiveOptions::editing(command, transfer.archive, transfer.edit)?;
    options.set_entries(transfer.entry)?;
    options.set_folders(transfer.folder)?;
    options.destination = Some(folder_in_archive(transfer.to));
    Ok(options)
}

pub(crate) fn mkdir(mkdir: Mkdir) -> Result<ArchiveOptions, Usage> {
    let path = mkdir.folder.trim_matches('/');
    if path.is_empty() {
        return Err(
            Usage::invalid("the path of the new folder has no name in it").about("<folder>"),
        );
    }
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    let (parent, name) = (parent.to_owned(), name.to_owned());
    let mut options = ArchiveOptions::editing("mkdir", mkdir.archive, mkdir.edit)?;
    options.destination = Some(parent);
    options.name = Some(name);
    Ok(options)
}

pub(crate) fn comment(comment: Comment) -> Result<ArchiveOptions, Usage> {
    if comment.text.is_none() && comment.text_file.is_none() && !comment.clear {
        return Err(
            Usage::missing("'comment' needs one of '--text', '--text-file' and '--clear'")
                .about("--text"),
        );
    }
    let mut options = ArchiveOptions::editing("comment", comment.archive, comment.edit)?;
    // The file is read when everything else is right, so that a mistake never
    // waits for a terminal or a pipe.
    options.archive_comment = Some(match comment.text_file {
        Some(file) => read_comment_file(&file)?,
        None => comment.text.unwrap_or_default(),
    });
    Ok(options)
}

pub(crate) fn password(change: ChangePassword) -> Result<ArchiveOptions, Usage> {
    let new_password = if change.ask_new_password {
        NewPassword::Terminal
    } else if change.new_password_stdin {
        NewPassword::Stdin
    } else if change.remove_password {
        NewPassword::Remove
    } else {
        return Err(Usage::missing(
            "'password' needs one of '--ask-new-password', '--new-password-stdin' and '--remove-password'",
        )
        .about("--ask-new-password"));
    };
    let encrypt_names = match (change.encrypt_names, change.no_encrypt_names) {
        (false, false) => None,
        (encrypt, _) => Some(encrypt),
    };
    if encrypt_names.is_some() && new_password == NewPassword::Remove {
        return Err(Usage::conflict(
            "'--encrypt-names' and '--no-encrypt-names' are about a new password, and '--remove-password' sets none",
        )
        .about("--remove-password"));
    }
    let mut options = ArchiveOptions::editing("password", change.archive, change.edit)?;
    options.new_password = Some(new_password);
    options.encrypt_names = encrypt_names;
    Ok(options)
}

pub(crate) fn names_preview(preview: NamesPreview) -> Result<ArchiveOptions, Usage> {
    let mut options = ArchiveOptions::opening(
        preview.archive,
        preview.open,
        EntryLimits::default(),
        ZipLimits::default(),
    )?;
    options.json = preview.json.json;
    options.set_inner(preview.inner)?;
    options.set_entries(preview.entry)?;
    if !options.entries.is_empty()
        && let Some(id) = options
            .policy
            .entries
            .keys()
            .find(|id| !options.entries.contains(id))
    {
        return Err(Usage::conflict(format!(
            "entry {id} has a choice for its name and is not one of the '--entry' options"
        ))
        .about("--entry"));
    }
    Ok(options)
}

/// The ZIP of a view for Midnight Commander and the choices for its names.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn view(path: PathBuf, names: Names) -> Result<ArchiveOptions, Usage> {
    let mut options = ArchiveOptions::new(path);
    options.set_names(names)?;
    Ok(options)
}

pub(crate) fn names_export_profile(export: NamesExportProfile) -> Result<ArchiveOptions, Usage> {
    let mut options = ArchiveOptions::opening(
        export.archive,
        export.open,
        EntryLimits::default(),
        ZipLimits::default(),
    )?;
    options.json = export.json.json;
    options.set_inner(export.inner)?;
    options.output = Some(export.output);
    Ok(options)
}

pub(crate) fn names_convert(convert: NamesConvert) -> Result<ArchiveOptions, Usage> {
    let comment_choice = CommentChoice {
        encoding: convert.comment_encoding.and_then(|choice| choice.0),
        recovery: convert.comment_recovery,
    };
    comment_choice
        .validate()
        .map_err(|error| Usage::prerequisite(error.to_string()).about("--comment-recovery"))?;
    let mut options = ArchiveOptions::editing("names convert", convert.archive, convert.edit)?;
    options.comment_choice = comment_choice;
    options.set_entries(convert.entry)?;
    if !options.entries.is_empty() && options.metadata_revision.is_none() {
        return Err(needs_revision("'--entry'"));
    }
    Ok(options)
}

/// Read a comment file without loading more than any archive's comment can
/// hold. The archive's own limit is checked when the comment is staged.
fn read_comment_file(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| {
            file.take(MAX_ARCHIVE_COMMENT_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|error| format!("could not read --text-file: {error}"))?;
    if bytes.len() > MAX_ARCHIVE_COMMENT_BYTES {
        return Err(format!(
            "--text-file is longer than the {MAX_ARCHIVE_COMMENT_BYTES} bytes any archive comment can hold"
        ));
    }
    String::from_utf8(bytes).map_err(|_| "--text-file must contain UTF-8 text".into())
}
