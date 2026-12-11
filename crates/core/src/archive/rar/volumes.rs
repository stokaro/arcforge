//! RAR volume sets (#84).
//!
//! A RAR archive can be written as a set of volumes: `name.part1.rar`,
//! `name.part2.rar` and so on (RAR 3 and later), or `name.rar`, `name.r00`
//! to `name.r99`, then `name.s00` (the older naming). The first volume may
//! be a self-extracting program, `name.part1.exe` or `name.exe`. A member
//! may begin in one volume and end in a later one.
//!
//! Opening any volume finds the set's first volume and every volume after
//! it by name, through the one [`SidecarResolver`] the open was given: a
//! plain name in the opened file's folder, or a file the user chose for that
//! name. Nothing else is searched. Each volume is parsed by rars from a
//! reader ArcForge gives it, never from a path rars opens itself, and is
//! checked before any payload is decoded: its recorded number must follow
//! the volume before it, it must belong to the same kind of set, a member
//! split at its start must continue the one the volume before ended with,
//! and it must not be cut short. The volume that fails is named.
//!
//! The volume files are held as one [`Parts`]: each is open only while it
//! is read, and one check covers them all.
//!
//! Every call into rars's volume interfaces is in this module, so a new
//! copy of rars changes one place.

use std::collections::{BTreeSet, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use rars::extract_engine::{VolumeSelection, VolumeSet as RarsVolumeSet, walk_selected_volumes};
use rars::volume_order::VolumeOrder;
use rars::{
    Archive, ArchiveFamily, ArchiveMember, ArchiveReadOptions, ArchiveReader, ErrorKind,
    ExtractedLink, VolumeMemberPlace, VolumeMembers,
};

use super::super::source::{
    PartFile, PartReader, Parts, SidecarAccess, SidecarKind, SidecarReference,
};
use super::super::{
    ArchiveError, ArchiveLimits, CancellationToken, OpenPhase, OpenProgress, OpenProgressSink,
};
use super::HeaderProgress;

/// Volumes Info names one by one before it says how many more there are.
const VOLUMES_LISTED: usize = 12;

// ---------------------------------------------------------------- naming

/// What a volume's own file name says about its place in a set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct NamedPlace {
    index: Option<usize>,
    part: bool,
}

fn named_place(path: &Path) -> Option<NamedPlace> {
    rars::volume_name::parse(path).map(|name| NamedPlace {
        index: name.index,
        part: name.naming == rars::volume_name::VolumeNaming::Part,
    })
}

/// The names the first volume of the set `selected` belongs to may have,
/// most likely first: `name.part1.rar` (with as many digits as the selected
/// volume's number, or fewer, since RAR widens the number when a set grows
/// past it), or `name.rar`, each also as a self-extracting `.exe` or `.sfx`,
/// and each in the case of the selected volume's extension, then in the
/// other case: a set copied between systems can have `name.part1.rar`
/// beside `name.part2.RAR`, which a case-sensitive file system tells apart.
pub(super) fn first_volume_names(selected: &Path) -> Vec<OsString> {
    let Some(name) = rars::volume_name::parse(selected) else {
        return Vec::new();
    };
    let Some(file_name) = selected.file_name() else {
        return Vec::new();
    };
    let mut names: Vec<OsString> = Vec::new();
    let mut push = |name: Option<PathBuf>| {
        if let Some(name) = name.and_then(|path| path.file_name().map(OsStr::to_owned))
            && !names.contains(&name)
        {
            names.push(name);
        }
    };
    let bare = Path::new(file_name);
    let upper = bare
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.starts_with(|c: char| c.is_ascii_uppercase()));
    let suffixes: [&str; 6] = if upper {
        ["RAR", "EXE", "SFX", "rar", "exe", "sfx"]
    } else {
        ["rar", "exe", "sfx", "RAR", "EXE", "SFX"]
    };
    if name.naming == rars::volume_name::VolumeNaming::Part {
        let number = name.index.map_or(0, |index| index.saturating_add(1));
        let digits = number.to_string().len();
        // A number with a leading zero has the set's width; one without
        // may have outgrown a narrower first volume.
        let widths: Vec<usize> = if name.width > digits {
            vec![name.width]
        } else {
            (1..=name.width.max(1)).rev().collect()
        };
        for width in widths {
            let Some(first) = rars::volume_name::part_style(bare, 0, width) else {
                continue;
            };
            for suffix in suffixes {
                push(Some(first.with_extension(suffix)));
            }
        }
    } else {
        for suffix in suffixes {
            push(Some(bare.with_extension(suffix)));
        }
    }
    names
}

/// The names the first volume of a set may have when `name` is a later
/// volume of it. Empty for a first volume and for a file that is no volume.
pub fn first_volume_of(name: &OsStr) -> Vec<OsString> {
    let name = Path::new(name);
    match rars::volume_name::parse(name) {
        Some(volume) if volume.index.is_some_and(|index| index > 0) => first_volume_names(name),
        _ => Vec::new(),
    }
}

/// `name` with its extension in the other case, when it is all lower or all
/// upper case.
fn other_case(name: &OsStr) -> Option<OsString> {
    let path = Path::new(name);
    let extension = path.extension()?.to_str()?;
    let flipped = if extension.bytes().all(|byte| !byte.is_ascii_uppercase()) {
        extension.to_ascii_uppercase()
    } else if extension.bytes().all(|byte| !byte.is_ascii_lowercase()) {
        extension.to_ascii_lowercase()
    } else {
        return None;
    };
    (flipped != extension).then(|| path.with_extension(flipped).into_os_string())
}

/// The name of volume `index` of the set whose first volume is named
/// `first`, as RAR names it, from the first volume's headers.
fn volume_name(first_archive: &Archive, first: &OsStr, index: usize) -> Option<OsString> {
    first_archive
        .volume_path(Path::new(first), index)
        .and_then(|path| path.file_name().map(OsStr::to_owned))
}

/// How the set names its volumes, for Info.
fn naming_label(archive: &Archive) -> &'static str {
    match archive.volume_naming() {
        rars::volume_name::VolumeNaming::Part => "Numbered parts (.part1.rar)",
        rars::volume_name::VolumeNaming::Old => "Older style (.rar, .r00, .r01)",
    }
}

// ----------------------------------------------------------------- parse

/// Parse the archive in `file` from `start`: without the password first,
/// and with it only when the headers are encrypted, as a single archive is.
fn parse_volume(
    file: &Arc<PartFile>,
    start: u64,
    options: ArchiveReadOptions<'_>,
    progress: &HeaderProgress,
) -> Result<Archive, rars::Error> {
    let reader = || Reporting {
        part: file.reader(start),
        position: 0,
        progress: progress.clone(),
    };
    let mut plain = options;
    plain.password = None;
    let result = match ArchiveReader::read_reader_with_options(reader(), plain) {
        Err(error) if error.kind() == ErrorKind::PasswordRequired && options.password.is_some() => {
            ArchiveReader::read_reader_with_options(reader(), options)
        }
        result => result,
    };
    // rars keeps the reader for later reads of the volume's data.
    progress.stop();
    result
}

/// A volume's reader that reports how far into the volume rars has read
/// its headers.
struct Reporting {
    part: PartReader,
    position: u64,
    progress: HeaderProgress,
}

impl Read for Reporting {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.part.read(buffer)?;
        self.position = self.position.saturating_add(count as u64);
        self.progress.report(self.position);
        Ok(count)
    }
}

impl Seek for Reporting {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.position = self.part.seek(to)?;
        Ok(self.position)
    }
}

/// The reports of a set's open: each volume as it is parsed, with its
/// number and the volumes found so far by name.
struct SetProgress<'a> {
    sink: &'a OpenProgressSink,
    /// The volumes named like the set's beside its first volume, once
    /// that is known.
    found: Option<u64>,
}

impl SetProgress<'_> {
    /// What reports the parse of volume `index` (from 0) of `file`,
    /// whose archive starts at `start`.
    fn volume(&self, index: usize, file: &PartFile, start: u64) -> HeaderProgress {
        let volume = index as u64 + 1;
        HeaderProgress::of(
            self.sink,
            OpenProgress {
                volume,
                // A volume past those found means they were not all of the
                // set: its count is not known.
                total_volumes: self.found.filter(|&found| found >= volume),
                ..OpenProgress::bytes(
                    OpenPhase::Reading,
                    0,
                    Some(file.len().saturating_sub(start)),
                )
            },
        )
    }
}

/// How many volumes, the first included, are named like the set's in a row
/// among `names`, in either case of the extension.
fn named_volumes(first_archive: &Archive, first: &OsStr, names: &[OsString]) -> u64 {
    let names: HashSet<&OsStr> = names.iter().map(OsString::as_os_str).collect();
    let mut found = 1_usize;
    while let Some(name) = volume_name(first_archive, first, found) {
        let present = names.contains(name.as_os_str())
            || other_case(&name).is_some_and(|other| names.contains(other.as_os_str()));
        if !present {
            break;
        }
        found += 1;
    }
    found as u64
}

// ------------------------------------------------------------------- set

/// One volume of an opened set.
#[derive(Debug)]
pub(super) struct VolumeInfo {
    /// The file name, for display.
    pub name: String,
    pub file: Arc<PartFile>,
    /// Where the archive starts in the file: after the program of a
    /// self-extracting first volume, else 0.
    pub start: u64,
    pub length: u64,
}

/// An opened volume set: each volume's archive as rars parsed it, in set
/// order, and where each member lies.
#[derive(Debug)]
pub(super) struct VolumeSet {
    pub archives: Vec<Archive>,
    pub volumes: Vec<VolumeInfo>,
    /// For each logical member, the volumes its parts are in.
    pub places: Vec<VolumeMemberPlace>,
    /// The volume the user opened.
    pub selected: usize,
    pub parts: Arc<Parts>,
    pub naming: &'static str,
}

/// What [`open_set`] needs from the provider's open.
pub(super) struct SetRequest<'a, 'o> {
    pub path: &'a Path,
    pub file: File,
    /// Where the archive starts in the selected file.
    pub start: u64,
    /// The selected file's archive, when the caller has parsed it already:
    /// the set keeps it, with the reader it was parsed through, rather than
    /// parse and report the same headers again.
    pub selected: Option<Archive>,
    pub access: &'a SidecarAccess,
    pub options: ArchiveReadOptions<'o>,
    pub limits: &'a ArchiveLimits,
    pub cancel: &'a CancellationToken,
    pub read: &'a Arc<AtomicU64>,
    /// Receives Reading for each volume parsed, with its number.
    pub progress: &'a OpenProgressSink,
}

/// The facts every volume of one set shares.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SetIdentity {
    family: ArchiveFamily,
    solid: Option<bool>,
    headers_encrypted: bool,
    naming: rars::volume_name::VolumeNaming,
}

impl SetIdentity {
    fn of(archive: &Archive) -> Self {
        let (solid, headers_encrypted) = match archive {
            Archive::Rar15To40(inner) => {
                (Some(inner.main.is_solid()), inner.main.flags & 0x0080 != 0)
            }
            Archive::Rar50Plus(inner) => {
                (Some(inner.main.is_solid()), inner.main.encrypted_headers)
            }
            _ => (None, false),
        };
        Self {
            family: archive.family(),
            solid,
            headers_encrypted,
            naming: archive.volume_naming(),
        }
    }

    /// Why `other` cannot be a volume of the set this one describes.
    fn differs(&self, other: &Self) -> Option<&'static str> {
        if self.family != other.family {
            Some("it is another version of RAR")
        } else if self.solid != other.solid {
            Some("its solid flag differs from the first volume's")
        } else if self.headers_encrypted != other.headers_encrypted {
            Some("its headers are encrypted differently from the first volume's")
        } else if self.naming != other.naming {
            Some("it names its volumes differently from the first volume")
        } else {
            None
        }
    }
}

/// `error` about a volume, or, when the user chose its file, the refusal
/// of that choice, which offers Choose File… again: an explicit choice is
/// used before a file beside the archive, so a wrong one must not stay.
fn refuse_chosen(file: &PartFile, error: ArchiveError) -> ArchiveError {
    match &error {
        ArchiveError::InvalidArchive(problem) => file
            .refused_choice(&format!("is not the volume this set needs: {problem}"))
            .unwrap_or(error),
        _ => error,
    }
}

/// The error for volume `index` (from 0) named `name`.
fn in_volume(index: usize, name: &str, problem: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!(
        "volume {} (“{name}”) {problem}",
        index.saturating_add(1)
    ))
}

/// The ArcForge error for rars's failure to read volume `index`'s headers.
/// A password problem keeps its kind, so the user is asked for it.
fn volume_error(index: usize, name: &str, error: &rars::Error) -> ArchiveError {
    match super::map_error(error, None) {
        error @ (ArchiveError::WrongPassword { .. }
        | ArchiveError::PasswordRequired { .. }
        | ArchiveError::Cancelled
        | ArchiveError::SourceChanged
        | ArchiveError::LimitExceeded(_)) => error,
        _ => in_volume(index, name, format_args!("cannot be read: {error}")),
    }
}

fn display_name(name: &OsStr) -> String {
    name.to_string_lossy().into_owned()
}

/// The volume's place in its set: from its headers, which must agree with
/// its name when both say.
fn selected_place(archive: &Archive, path: &Path) -> Result<usize, ArchiveError> {
    let named = named_place(path).and_then(|place| place.index);
    let recorded = archive
        .volume_index()
        .and_then(|index| usize::try_from(index).ok());
    let name = path.file_name().map(display_name).unwrap_or_default();
    match (recorded, named) {
        (Some(recorded), Some(named)) if recorded != named => {
            Err(ArchiveError::InvalidArchive(format!(
                "“{name}” is named as volume {} of its set, but its headers say it is volume {}",
                named + 1,
                recorded + 1
            )))
        }
        (Some(recorded), _) => Ok(recorded),
        (None, Some(named)) => Ok(named),
        (None, None) if archive.is_first_volume() == Some(false) => {
            Err(ArchiveError::InvalidArchive(format!(
                "“{name}” is a later volume of a set, and neither its name nor its headers say which; open the set's first volume"
            )))
        }
        (None, None) => Ok(0),
    }
}

/// The whole member's size as one part's file header records it. A part
/// written before the size was known, as from standard input, marks it
/// unknown; only the last part's header then has it. RAR 5 has a flag for
/// that. RAR 4 writes all ones, as 32 bits or, with its high size field,
/// as 64, and UnRAR reads either as unknown.
fn recorded_size(archive: &Archive, member: &ArchiveMember, last: bool) -> Option<u64> {
    match archive {
        Archive::Rar50Plus(inner) => {
            let mut files = inner.blocks.iter().filter_map(|block| match block {
                rars::rar50::Block::File(header) => Some(header),
                _ => None,
            });
            let header = if last {
                files.next_back()
            } else {
                files.next()
            }?;
            if header.name != member.meta.name {
                return None;
            }
            header.known_unpacked_size()
        }
        _ => Some(member.meta.unpacked_size)
            .filter(|size| *size != u64::from(u32::MAX) && *size != u64::MAX),
    }
}

/// Whether the member split at the start of `next_archive` can continue
/// the member `previous_archive` ended with. Every part's header repeats
/// the member's name, encryption, compression, size, modification time and
/// attributes, so a volume of another set made from files of the same
/// names and sizes still differs in its times or attributes.
fn continues(
    (previous_archive, previous): (&Archive, &ArchiveMember),
    (next_archive, next): (&Archive, &ArchiveMember),
) -> Result<(), &'static str> {
    if previous.meta.name != next.meta.name {
        return Err("does not continue the member the volume before it ends with");
    }
    if previous.meta.is_encrypted != next.meta.is_encrypted {
        return Err("continues a member with different encryption");
    }
    if super::codec_id(previous) != super::codec_id(next)
        || super::method_level(previous) != super::method_level(next)
    {
        return Err("continues a member with a different compression method");
    }
    if let (Some(before), Some(after)) = (
        recorded_size(previous_archive, previous, true),
        recorded_size(next_archive, next, false),
    ) && before != after
    {
        return Err("continues a member of a different size");
    }
    if previous.meta.modification_time() != next.meta.modification_time() {
        return Err("continues a member with a different modification time");
    }
    if previous.meta.file_attr != next.meta.file_attr || previous.meta.host_os != next.meta.host_os
    {
        return Err("continues a member with different attributes");
    }
    Ok(())
}

/// A volume parsed and checked against the set so far.
struct Checked {
    archive: Archive,
    file: Arc<PartFile>,
    name: String,
    start: u64,
}

/// Why a file found under a name the first volume may have is not it.
enum Rejected {
    /// Not a volume of this set at all: another archive, a whole archive,
    /// a later volume or another set's first volume.
    Unrelated(ArchiveError),
    /// This set's first volume as far as can be told, but unreadable.
    Damaged(ArchiveError),
    /// Cancellation, a password, a changed file or a limit: it ends the
    /// search rather than pass over the name.
    Stop(ArchiveError),
}

/// Find the first volume of the set whose volume `selected` the user
/// opened: try every name it may have and take the one that is a first
/// volume of the same kind of set. An unrelated file under one of the
/// names, such as a whole archive `name.rar` beside `name.exe` and
/// `name.r00`, is passed over. When none is, a damaged candidate is
/// reported first, then a refused one, then a missing one.
fn find_first(
    path: &Path,
    selected_name: &str,
    selected: usize,
    identity: SetIdentity,
    (parts, chain): (&Arc<Parts>, &mut Vec<super::super::source::FileKey>),
    (access, read, options, limits, cancel): (
        &SidecarAccess,
        &Arc<AtomicU64>,
        ArchiveReadOptions<'_>,
        &ArchiveLimits,
        &CancellationToken,
    ),
    reports: &SetProgress<'_>,
) -> Result<Checked, ArchiveError> {
    let names = first_volume_names(path);
    if names.is_empty() {
        return Err(ArchiveError::InvalidArchive(format!(
            "“{selected_name}” is volume {} of a set, and its name does not say what the first volume is called; open the first volume",
            selected + 1
        )));
    }
    let (mut damaged, mut denied, mut missing, mut unrelated) = (None, None, None, None);
    // A file the user chose that is not the first volume: reported before
    // anything else, as a refused choice the user can make again.
    let mut refused = None;
    for name in names {
        cancel.check()?;
        access.budget.check()?;
        let reference = SidecarReference::Derived(name);
        let display = reference.display();
        let file = match parts.resolve(
            SidecarKind::Volume { index: 0 },
            reference,
            chain,
            &access.budget,
        ) {
            Ok(file) => file,
            Err(error @ ArchiveError::MissingSidecar { .. }) => {
                missing.get_or_insert(error);
                continue;
            }
            Err(error @ ArchiveError::SidecarDenied { .. }) => {
                denied.get_or_insert(error);
                continue;
            }
            Err(error) => return Err(error),
        };
        match check_first(
            &file,
            &display,
            identity,
            (read, options, limits, cancel),
            reports,
        ) {
            Ok(checked) => {
                chain.push(checked.file.key());
                return Ok(checked);
            }
            Err(Rejected::Stop(error)) => return Err(error),
            Err(rejected) => {
                parts.forget(&file);
                match rejected {
                    Rejected::Damaged(error) | Rejected::Unrelated(error) if file.chosen() => {
                        refused.get_or_insert(refuse_chosen(&file, error))
                    }
                    Rejected::Damaged(error) => damaged.get_or_insert(error),
                    Rejected::Unrelated(error) | Rejected::Stop(error) => {
                        unrelated.get_or_insert(error)
                    }
                };
            }
        }
    }
    Err(refused
        .or(damaged)
        .or(denied)
        .or(missing)
        .or(unrelated)
        .unwrap_or(ArchiveError::InvalidArchive(
            "no first volume was found".into(),
        )))
}

/// Check that `file`, found as `name`, is the first volume of a set like
/// the one `identity` describes.
fn check_first(
    file: &Arc<PartFile>,
    name: &str,
    identity: SetIdentity,
    (read, options, limits, cancel): (
        &Arc<AtomicU64>,
        ArchiveReadOptions<'_>,
        &ArchiveLimits,
        &CancellationToken,
    ),
    reports: &SetProgress<'_>,
) -> Result<Checked, Rejected> {
    let start =
        archive_start(file, read, options, limits, cancel, reports.sink).map_err(|error| {
            match error {
                ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_) => {
                    Rejected::Unrelated(in_volume(0, name, "is not a RAR archive"))
                }
                other => Rejected::Stop(other),
            }
        })?;
    let archive =
        parse_volume(file, start, options, &reports.volume(0, file, start)).map_err(|error| {
            match volume_error(0, name, &error) {
                error @ ArchiveError::InvalidArchive(_) => Rejected::Damaged(error),
                other => Rejected::Stop(other),
            }
        })?;
    if !archive.is_volume() {
        return Err(Rejected::Unrelated(in_volume(
            0,
            name,
            "is a whole archive, not a volume of a set",
        )));
    }
    if archive.volume_index().is_some_and(|index| index != 0)
        || archive.is_first_volume() == Some(false)
    {
        return Err(Rejected::Unrelated(in_volume(
            0,
            name,
            "is not the first volume of the set: its headers say it is a later one",
        )));
    }
    if identity.differs(&SetIdentity::of(&archive)).is_some() {
        return Err(Rejected::Unrelated(in_volume(
            0,
            name,
            "is the first volume of another set",
        )));
    }
    Ok(Checked {
        archive,
        file: Arc::clone(file),
        name: name.to_owned(),
        start,
    })
}

/// Open the volume set the selected file belongs to: find its first volume
/// and every volume after it, and check each before anything is decoded.
pub(super) fn open_set(request: SetRequest<'_, '_>) -> Result<VolumeSet, ArchiveError> {
    let SetRequest {
        path,
        file,
        start,
        selected: parsed,
        access,
        options,
        limits,
        cancel,
        read,
        progress,
    } = request;
    let mut reports = SetProgress {
        sink: progress,
        found: None,
    };
    let parts = Parts::new(
        Arc::clone(&access.resolver),
        Arc::clone(read),
        &access.budget,
    );
    let selected_file = parts.push_selected(path, file)?;
    let selected_name = path.file_name().map(display_name).unwrap_or_default();
    // Only the selected file's headers say which volume it is, so its
    // parse reports no volume number.
    let selected_archive = match parsed {
        Some(archive) => archive,
        None => parse_volume(
            &selected_file,
            start,
            options,
            &HeaderProgress::new(progress, Some(selected_file.len().saturating_sub(start))),
        )
        .map_err(|error| volume_error(0, &selected_name, &error))?,
    };
    let selected = selected_place(&selected_archive, path)?;
    let mut chain = vec![access.selected];
    // Opening a set is work the user started and can cancel; it has no
    // size or time limit of its own beyond the open's budget.
    let check_budget = || -> Result<(), ArchiveError> {
        cancel.check()?;
        access.budget.check()
    };

    // The first volume: the selected file, or found by name.
    let first = if selected == 0 {
        Checked {
            archive: selected_archive.clone(),
            file: Arc::clone(&selected_file),
            name: selected_name.clone(),
            start,
        }
    } else {
        find_first(
            path,
            &selected_name,
            selected,
            SetIdentity::of(&selected_archive),
            (&parts, &mut chain),
            (access, read, options, limits, cancel),
            &reports,
        )?
    };
    // The later volumes are named after the first volume's name in the
    // set: the one a chosen file was chosen for, which it need not have.
    let first_name: OsString = first.file.chosen_for().unwrap_or_else(|| {
        first
            .file
            .path()
            .file_name()
            .map(OsStr::to_owned)
            .unwrap_or_default()
    });
    // Counting them lists the folder, which only an open that reports
    // has a use for.
    if progress.is_active() {
        reports.found = Some(
            named_volumes(
                &first.archive,
                &first_name,
                &access.resolver.names(&access.budget)?,
            )
            .max(selected as u64 + 1),
        );
    }
    let identity = SetIdentity::of(&first.archive);
    let mut order = VolumeOrder::after(&first.archive);
    let mut members = VolumeMembers::new();
    members
        .push(&first.archive)
        .map_err(|error| in_volume(0, &first.name, error))?;
    let naming = naming_label(&first.archive);
    let mut archives = vec![first.archive.clone()];
    let mut volumes = vec![VolumeInfo {
        name: first.name.clone(),
        length: first.file.len(),
        file: first.file,
        start: first.start,
    }];
    let mut previous = archives[0].clone();
    if previous.truncation().is_some() {
        return Err(in_volume(
            0,
            &volumes[0].name,
            "is cut short: it ends before its last header",
        ));
    }
    // RAR ends every volume of a set with an end header, or none: a
    // volume without one in a set whose others have it was cut short at a
    // header, which loses the files after the cut without a damaged header
    // to show for it.
    let mut ended = previous.has_next_volume().is_some();
    let mut unended = (!ended).then_some(0_usize);
    loop {
        let index = archives.len();
        if let (true, Some(at)) = (ended, unended) {
            return Err(in_volume(
                at,
                &volumes[at].name,
                "is cut short: it has no end header, which the other volumes of the set have",
            ));
        }
        let required = match previous.has_next_volume() {
            Some(more) => more,
            // The headers do not say: the set goes on while a member is
            // split, or until the opened volume.
            None => members.is_pending() || index <= selected,
        };
        let known_end = previous.has_next_volume() == Some(false);
        if known_end && index <= selected {
            return Err(ArchiveError::InvalidArchive(format!(
                "the set ends at volume {index}, but “{selected_name}” says it is volume {}",
                selected + 1
            )));
        }
        if known_end {
            if members.is_pending() {
                return Err(in_volume(
                    index - 1,
                    &volumes[index - 1].name,
                    "says it ends the set, but its last file goes on in a volume after it",
                ));
            }
            break;
        }
        check_budget()?;
        let checked = if index == selected {
            if !chain.contains(&selected_file.key()) {
                chain.push(selected_file.key());
            }
            Checked {
                archive: selected_archive.clone(),
                file: Arc::clone(&selected_file),
                name: selected_name.clone(),
                start,
            }
        } else {
            let Some(name) = volume_name(&archives[0], &first_name, index) else {
                return Err(ArchiveError::InvalidArchive(format!(
                    "volume {} has no name: RAR's older naming ends at .z99",
                    index + 1
                )));
            };
            // The selected file is in the chain from the start, so a name
            // that resolves to it before its place is refused as a cycle.
            let resolve = |name: OsString| {
                let reference = SidecarReference::Derived(name);
                let display = reference.display();
                parts
                    .resolve(
                        SidecarKind::Volume {
                            index: index as u64,
                        },
                        reference,
                        &chain,
                        &access.budget,
                    )
                    .map(|file| (file, display))
            };
            // A set copied between systems can name a volume `.RAR` where
            // the first volume's headers give `.rar`.
            let found = match resolve(name.clone()) {
                Err(missing @ ArchiveError::MissingSidecar { .. }) => {
                    match other_case(&name).map(resolve) {
                        Some(Err(ArchiveError::MissingSidecar { .. })) | None => Err(missing),
                        Some(other) => other,
                    }
                }
                other => other,
            };
            let (file, display) = match found {
                Ok(found) => found,
                Err(ArchiveError::MissingSidecar { .. }) if !required => break,
                Err(error) => return Err(error),
            };
            let archive = parse_volume(&file, 0, options, &reports.volume(index, &file, 0))
                .map_err(|error| refuse_chosen(&file, volume_error(index, &display, &error)))?;
            chain.push(file.key());
            Checked {
                archive,
                file,
                name: display,
                start: 0,
            }
        };
        let Checked {
            archive,
            file,
            name,
            start,
        } = checked;
        // A file the user chose that is not the volume the set needs is a
        // refused choice, so the user can choose again. When a volume does
        // not continue the one before, either may be wrong: a chosen one
        // of the two is the one in doubt.
        let before = volumes
            .last()
            .map(|volume: &VolumeInfo| Arc::clone(&volume.file));
        let either = |error: ArchiveError| match &before {
            Some(before) if !file.chosen() => refuse_chosen(before, error),
            _ => error,
        };
        let checks = (|| -> Result<(), ArchiveError> {
            if !archive.is_volume() {
                return Err(in_volume(
                    index,
                    &name,
                    "is a whole archive, not a volume of this set",
                ));
            }
            if let Some(problem) = identity.differs(&SetIdentity::of(&archive)) {
                return Err(in_volume(
                    index,
                    &name,
                    format_args!("belongs to another archive: {problem}"),
                ));
            }
            if let Err(error) = order.next(&archive) {
                let recorded = archive.volume_index().map_or_else(String::new, |at| {
                    format!(": its headers say it is volume {}", at + 1)
                });
                return Err(in_volume(
                    index,
                    &name,
                    format_args!("is out of order{recorded} ({error})"),
                ));
            }
            if archive.truncation().is_some() {
                return Err(in_volume(
                    index,
                    &name,
                    "is cut short: it ends before its last header",
                ));
            }
            if let (Some(last), Some(next)) = (previous.members().last(), archive.members().next())
                && next.meta.is_split_before
            {
                continues((&previous, &last), (&archive, &next))
                    .map_err(|problem| either(in_volume(index, &name, problem)))?;
            }
            members.push(&archive).map_err(|error| {
                either(in_volume(
                    index,
                    &name,
                    format_args!("does not follow the volume before it: {error}"),
                ))
            })?;
            Ok(())
        })();
        checks.map_err(|error| refuse_chosen(&file, error))?;
        if archive.has_next_volume().is_some() {
            ended = true;
        } else {
            unended.get_or_insert(index);
        }
        previous = archive.clone();
        archives.push(archive);
        volumes.push(VolumeInfo {
            name,
            length: file.len(),
            file,
            start,
        });
    }
    if selected >= archives.len() {
        return Err(ArchiveError::InvalidArchive(format!(
            "the set ends at volume {}, but “{selected_name}” says it is volume {}",
            archives.len(),
            selected + 1
        )));
    }
    if members.is_pending() {
        let index = archives.len();
        let native = volume_name(&archives[0], &first_name, index).unwrap_or_default();
        return Err(ArchiveError::MissingSidecar {
            kind: SidecarKind::Volume {
                index: index as u64,
            }
            .label(),
            reference: native.to_string_lossy().into_owned(),
            native: Box::new(native),
            searched: access
                .resolver
                .policy()
                .roots()
                .iter()
                .map(|root| root.to_string_lossy().into_owned())
                .collect(),
        });
    }
    let places = members.places().to_vec();
    Ok(VolumeSet {
        archives,
        volumes,
        places,
        selected,
        parts,
        naming,
    })
}

impl VolumeSet {
    /// The set's members, continuation headers folded into the member they
    /// continue.
    pub(super) fn members(&self) -> Result<Vec<ArchiveMember>, ArchiveError> {
        let mut members = VolumeMembers::new();
        for (index, archive) in self.archives.iter().enumerate() {
            members
                .push(archive)
                .map_err(|error| in_volume(index, &self.volumes[index].name, error))?;
        }
        members
            .finish()
            .map_err(|error| ArchiveError::InvalidArchive(error.to_string()))
    }

    /// The legacy name encoding rars detects across every volume.
    pub(super) fn legacy_name_encoding(&self) -> Option<rars::filename::LegacyNameEncoding> {
        rars::detect_volume_legacy_name_encoding(&self.archives)
    }

    /// Fail with `SourceChanged` once any volume is no longer the file
    /// that was opened, or has changed.
    pub(super) fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.parts.check_unchanged()
    }

    /// Parse every volume again and return the members, for a check that
    /// the headers are still the ones that were opened.
    pub(super) fn reparse(
        &self,
        options: ArchiveReadOptions<'_>,
    ) -> Result<Vec<ArchiveMember>, ArchiveError> {
        let mut members = VolumeMembers::new();
        for (index, volume) in self.volumes.iter().enumerate() {
            let archive = parse_volume(
                &volume.file,
                volume.start,
                options,
                &HeaderProgress::default(),
            )
            .map_err(|error| volume_error(index, &volume.name, &error))?;
            members
                .push(&archive)
                .map_err(|error| in_volume(index, &volume.name, error))?;
        }
        members
            .finish()
            .map_err(|error| ArchiveError::InvalidArchive(error.to_string()))
    }

    /// The volumes member `index`'s parts are in, from 0.
    pub(super) fn member_volumes(&self, index: usize) -> Option<(usize, usize)> {
        let place = self.places.get(index)?;
        Some((
            place.first_volume,
            place.last_volume.unwrap_or(place.first_volume),
        ))
    }

    /// Member `index`'s first part as its volume's file header lists it,
    /// with that volume's archive, for checks that read one header.
    pub(super) fn first_part(&self, index: usize) -> Option<(&Archive, usize)> {
        let place = self.places.get(index)?;
        Some((
            self.archives.get(place.first_volume)?,
            place.index_in_volume,
        ))
    }

    /// The set's rows for Info: how it names its volumes, each volume's
    /// file and size, and which one was opened.
    pub(super) fn details(&self) -> Vec<(&'static str, String)> {
        let mut details = vec![("Volume names", self.naming.to_owned())];
        let shown = self.volumes.len().min(VOLUMES_LISTED);
        let mut files: Vec<String> = self.volumes[..shown]
            .iter()
            .enumerate()
            .map(|(index, volume)| {
                format!(
                    "{}. {} ({})",
                    index + 1,
                    volume.name,
                    super::size_text(volume.length)
                )
            })
            .collect();
        if self.volumes.len() > shown {
            let last = self.volumes.len() - 1;
            files.push(format!(
                "… {} more, to {}. {}",
                self.volumes.len() - shown,
                last + 1,
                self.volumes[last].name
            ));
        }
        details.push(("Volume files", files.join("; ")));
        details.push((
            "Size of all volumes",
            super::super::free_space::size_with_bytes(self.total_length()),
        ));
        if let Some(volume) = self.volumes.get(self.selected) {
            details.push((
                "Opened from",
                format!("volume {} ({})", self.selected + 1, volume.name),
            ));
        }
        details
    }

    /// The row for Info that says which volumes hold member `index`.
    pub(super) fn member_details(&self, index: usize) -> Option<(&'static str, String)> {
        let (first, last) = self.member_volumes(index)?;
        let name = |at: usize| {
            self.volumes
                .get(at)
                .map_or("", |volume| volume.name.as_str())
        };
        Some(if first == last {
            ("Volume", format!("{} ({})", first + 1, name(first)))
        } else {
            (
                "Volumes",
                format!(
                    "{} to {} ({} to {})",
                    first + 1,
                    last + 1,
                    name(first),
                    name(last)
                ),
            )
        })
    }

    /// Where the archive starts in the first volume.
    pub(super) fn first_start(&self) -> u64 {
        self.volumes.first().map_or(0, |volume| volume.start)
    }

    /// The bytes of every volume, in total.
    pub(super) fn total_length(&self) -> u64 {
        self.volumes
            .iter()
            .map(|volume| volume.length)
            .fold(0, u64::saturating_add)
    }
}

/// Where the archive starts in a volume file: at 0, or after the program of
/// a self-extracting first volume.
fn archive_start(
    file: &Arc<PartFile>,
    read: &Arc<AtomicU64>,
    options: ArchiveReadOptions<'_>,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    scanning: &OpenProgressSink,
) -> Result<u64, ArchiveError> {
    let mut head = [0u8; 8];
    let count = file.read_at(0, &mut head)?;
    if rars::detect_archive_family(&head[..count]).is_some() {
        return Ok(0);
    }
    // A program: the same search a self-extracting archive gets.
    let window = file.host_window()?;
    match super::after_program(
        &window.file,
        read,
        options,
        (limits, cancel),
        (scanning, &OpenProgressSink::default()),
    )? {
        Some((_, start)) => Ok(start),
        None => Err(ArchiveError::Unsupported(
            "no RAR archive follows the program".into(),
        )),
    }
}

// ------------------------------------------------------------------ read

/// Read member `index` of the set whole, for a preview. A non-solid set
/// reads only the volumes the member is in.
pub(super) fn read_member(
    set: &VolumeSet,
    index: usize,
    options: ArchiveReadOptions<'_>,
) -> Result<Option<Vec<u8>>, rars::Error> {
    rars::read_volume_member_at_with_options(&set.archives, index, options)
}

/// Decode the members `wanted` of the set (indices among its logical
/// members, each one with data) in one pass in archive order, giving each
/// a writer from `open`. A RAR 1.5 to 4 Unix link's target, which is its
/// data, goes to `legacy_link`.
///
/// A solid set is decoded from its first volume, as RAR does. In a set
/// that is not solid the walk starts at the volume the first wanted member
/// starts in and stops at the volume the last one ends in: the members
/// split across the edges of that run are left out, and those between
/// that are not wanted are passed over without decoding.
pub(super) fn walk_set(
    set: &VolumeSet,
    members: &[ArchiveMember],
    wanted: &BTreeSet<usize>,
    options: ArchiveReadOptions<'_>,
    open: &mut dyn FnMut(usize) -> rars::Result<Box<dyn Write>>,
    legacy_link: &mut dyn FnMut(usize, &[u8]) -> rars::Result<()>,
) -> rars::Result<()> {
    let (Some(&first), Some(&last)) = (wanted.first(), wanted.last()) else {
        return Ok(());
    };
    let solid = set.archives.iter().any(Archive::is_solid);
    let (run, offset) = if solid {
        (set.archives.clone(), 0)
    } else {
        let (from, _) = set
            .member_volumes(first)
            .ok_or(rars::Error::InvalidHeader("the member is not in the set"))?;
        let (_, to) = set
            .member_volumes(last)
            .ok_or(rars::Error::InvalidHeader("the member is not in the set"))?;
        let mut run = set.archives[from..=to].to_vec();
        if from > 0 || to + 1 < set.archives.len() {
            rars::drop_incomplete_members(&mut run);
        }
        let offset = set
            .places
            .iter()
            .position(|place| place.first_volume >= from)
            .unwrap_or(0);
        (run, offset)
    };
    let selection: HashSet<usize> = wanted.iter().map(|index| index - offset).collect();
    let cursor = std::cell::Cell::new(0usize);
    walk_selected_volumes(
        RarsVolumeSet::Opened(&run),
        options,
        &VolumeSelection {
            members: &selection,
            last_volume: None,
        },
        &mut |index, meta| {
            let logical = index + offset;
            if members.get(logical).map(|member| &member.meta.name) != Some(&meta.name) {
                return Err(rars::Error::InvalidHeader(
                    "member order differs from the opened listing",
                ));
            }
            cursor.set(logical + 1);
            open(logical)
        },
        &mut |meta, link| {
            let ExtractedLink::Symlink { target, .. } = link else {
                return Ok(());
            };
            let Some(&logical) = wanted.range(cursor.get()..).find(|&&index| {
                members.get(index).map(|member| &member.meta.name) == Some(&meta.name)
            }) else {
                return Err(rars::Error::InvalidHeader(
                    "member order differs from the opened listing",
                ));
            };
            cursor.set(logical + 1);
            legacy_link(logical, target)
        },
    )
}
