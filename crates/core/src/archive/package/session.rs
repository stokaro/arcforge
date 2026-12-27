//! An opened package: previews, extraction and testing.
//!
//! Every read starts from a fresh handle on the source, checked to be the
//! file that was opened. A member stored as it is takes a seek; members
//! behind a decoder are read in one pass when they are asked for in the
//! order of the listing, and a member before the current position starts the
//! decode again.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Instant, SystemTime};

use same_file::Handle;

use super::super::extraction::damaged::unread;
use super::super::registry::{ArchiveSession, EntryAccess};
use super::super::stream::{DecodeBudget, StreamFormat, XzWindows, declared_memory};
use super::super::tar::input::{ReadBudget, TarInput};
use super::super::tar::part::TarPart;
use super::super::{
    AppleDoubleContent, ArchiveEntry, ArchiveError, ArchiveLimits, ArchivePassword, ArchiveStream,
    CancellationToken, DownloadMark, EntryId, EntryStream, FilenamePolicy, FormatDetail, OpenPhase,
    OpenProgress, OpenProgressSink, PasswordStatus, ProviderMetadataProperties, SkipReason,
    StreamLimits, StreamProgress, StreamTotals, StreamedEntry,
};
use super::PackageFormat;
use super::digest::{Check, Checking};
use super::external::{part_reader, setup_memory};
use super::inno::Calls;
use super::input::{Layer, Part, PartInput, Window, WindowReader, open_member, open_part};
use super::model::{Body, Contents, Encoding, Item, Kind, Lead, Place, Section, build};

/// The file as it was opened, to notice a change before reading it again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Stamp {
    pub length: u64,
    pub modified: Option<SystemTime>,
}

impl Stamp {
    pub(super) fn of(file: &File) -> Result<Self, ArchiveError> {
        let metadata = file.metadata()?;
        Ok(Self {
            length: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
    /// A handle held open across a callback still refers to the old file
    /// after a rename. Check both the current path and its contents stamp.
    pub(super) fn reopen(self, path: &Path, identity: &Handle) -> Result<File, ArchiveError> {
        let file =
            super::super::source::open_regular(path).map_err(|_| ArchiveError::SourceChanged)?;
        if Self::of(&file)? != self
            || Handle::from_file(file.try_clone()?).map_err(|_| ArchiveError::SourceChanged)?
                != *identity
        {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(file)
    }
}

#[derive(Debug)]
pub(super) struct PackageSession {
    pub format: PackageFormat,
    pub path: PathBuf,
    pub identity: Handle,
    pub stamp: Stamp,
    pub contents: Contents,
    /// The member of each entry, by entry ID.
    pub places: Vec<Place>,
    pub skips: HashMap<EntryId, SkipReason>,
    pub apple_double: HashMap<EntryId, AppleDoubleContent>,
    /// Bytes of the file the open read.
    pub opened_read: u64,
    /// What each part's decoder takes, as far as its first header says.
    pub first_memory: Vec<Option<u64>>,
    /// The most memory each part declares, once an extraction has walked
    /// its headers.
    pub part_memory: Mutex<HashMap<usize, Option<u64>>>,
}

impl Range<'_> {
    fn whole(&self) -> u64 {
        self.size + self.lead.map_or(0, |lead| lead.window.length)
    }
}

/// The most data that a pass keeps for the next entry, when that is another
/// file with the same data. A larger one is decoded again.
const KEPT: u64 = 64 * 1024 * 1024;

/// The data of the last entry, for the next one.
struct Kept {
    part: usize,
    offset: u64,
    bytes: Vec<u8>,
    /// The data passed its own check or that of its part.
    checked: bool,
}

impl Kept {
    fn is(&self, range: &Range<'_>) -> bool {
        (self.part, self.offset, self.bytes.len() as u64) == (range.part, range.offset, range.size)
    }
}

/// Where an entry's data is.
enum Data<'a> {
    /// None to read: a folder, a link, an empty member without data, or a
    /// special file. `attested` says whether a check covered the entry.
    None {
        attested: bool,
    },
    Range(Range<'a>),
    Alone {
        window: Window,
        encoding: &'a Encoding,
        size: u64,
        check: Option<&'a Check>,
    },
}

struct Range<'a> {
    part: usize,
    offset: u64,
    /// The first byte after the member in the part.
    end: u64,
    /// The bytes in the part.
    size: u64,
    /// What comes before them.
    lead: Option<&'a Lead>,
    /// Another entry has the same data: see [`Item::repeated`].
    repeated: bool,
    /// The TAR that stores the member, which may have holes.
    tar: Option<(&'a TarPart, usize)>,
    check: Option<&'a Check>,
    /// A digest the package lists besides, which only a test compares.
    listed: Option<&'a Check>,
    /// The open compared the data, and the file has not changed since.
    compared: bool,
    /// The call filter of Inno Setup is to be undone.
    calls: bool,
}

/// Name the entry in an error about the password of its data.
fn password_error(entry: EntryId) -> impl Fn(ArchiveError) -> ArchiveError {
    move |error| match error {
        ArchiveError::PasswordRequired { entry_id: None } => ArchiveError::PasswordRequired {
            entry_id: Some(entry),
        },
        ArchiveError::WrongPassword {
            entry_id: None,
            evidence,
        } => ArchiveError::WrongPassword {
            entry_id: Some(entry),
            evidence,
        },
        error => error,
    }
}

impl PackageSession {
    /// Whether the entry needs a password that was not given.
    fn locked(&self, id: EntryId) -> bool {
        self.contents
            .protection
            .as_ref()
            .is_some_and(|protection| protection.locked())
            && matches!(self.data(id), Ok(Data::Range(range)) if self.contents.parts[range.part].encrypted)
    }

    fn place(&self, id: EntryId) -> Result<Place, ArchiveError> {
        usize::try_from(id)
            .ok()
            .and_then(|id| self.places.get(id))
            .copied()
            .ok_or(ArchiveError::EntryNotFound(id))
    }

    fn item(&self, section: usize, item: usize) -> &Item {
        match &self.contents.sections[section] {
            Section::Items(items) => &items[item],
            Section::Tar { .. } => unreachable!("a place names the list it was made from"),
        }
    }

    fn data(&self, id: EntryId) -> Result<Data<'_>, ArchiveError> {
        match self.place(id)? {
            Place::Tar { section, data, .. } => {
                let Section::Tar {
                    part, tar, listed, ..
                } = &self.contents.sections[section]
                else {
                    unreachable!("a place names the list it was made from")
                };
                Ok(match tar.data(data)? {
                    None => Data::None {
                        attested: self.contents.parts[*part].covered,
                    },
                    Some(at) => Data::Range(Range {
                        part: *part,
                        offset: at.offset,
                        end: at.end,
                        size: at.size,
                        lead: None,
                        repeated: false,
                        tar: Some((tar.as_ref(), data)),
                        check: None,
                        listed: listed.get(&data),
                        compared: false,
                        calls: false,
                    }),
                })
            }
            Place::Item { section, item } => {
                let item = self.item(section, item);
                let item = item
                    .shares
                    .map_or(item, |shared| self.item(section, shared));
                if item.kind != Kind::File {
                    return Ok(Data::None {
                        attested: item.attested || item.check == Some(Check::Sum(0)),
                    });
                }
                if let Some(files) = &self.contents.external
                    && let Body::Range { part, .. } = &item.body
                {
                    files.file(*part)?;
                }
                match &item.body {
                    Body::None => Ok(Data::None {
                        attested: item.attested,
                    }),
                    Body::Range { part, offset } => {
                        let lead = item.lead.as_deref();
                        let size = item.size - lead.map_or(0, |lead| lead.window.length);
                        Ok(Data::Range(Range {
                            part: *part,
                            offset: *offset,
                            end: offset + size,
                            size,
                            lead,
                            repeated: item.repeated,
                            tar: None,
                            check: item.check.as_ref(),
                            listed: None,
                            compared: item.compared,
                            calls: item.calls,
                        }))
                    }
                    Body::Alone { window, encoding } => Ok(Data::Alone {
                        window: *window,
                        encoding,
                        size: item.size,
                        check: item.check.as_ref(),
                    }),
                    Body::Missing(reason) => Err(ArchiveError::InvalidArchive(reason.to_string())),
                    Body::Unsupported(reason) => Err(ArchiveError::Unsupported(reason.to_string())),
                }
            }
        }
    }

    fn reopen(&self) -> Result<File, ArchiveError> {
        if let Some(files) = &self.contents.external {
            files.check()?;
        }
        self.stamp.reopen(&self.path, &self.identity)
    }

    fn pass(&self, budget: ReadBudget) -> Result<Pass<'_>, ArchiveError> {
        Ok(Pass {
            session: self,
            file: Arc::new(self.reopen()?),
            budget,
            retired: 0,
            current: None,
            kept: None,
            claimed: BTreeSet::new(),
            damage: HashMap::new(),
            late: None,
        })
    }
}

/// One pass over the file: the part it is in, and what it has read.
struct Pass<'a> {
    session: &'a PackageSession,
    file: Arc<File>,
    budget: ReadBudget,
    /// Bytes read by inputs that are closed.
    retired: u64,
    current: Option<(usize, PartInput)>,
    kept: Option<Kept>,
    /// Parts with an entry reported verified on the strength of the part's
    /// check, which the pass must then see to the end.
    claimed: BTreeSet<usize>,
    /// Where a part stopped decoding, and why: members after it fail at
    /// once instead of decoding the part again.
    damage: HashMap<usize, (u64, ArchiveError)>,
    /// A part's check failed after its last member was read.
    late: Option<ArchiveError>,
}

/// What reading an entry's data showed.
struct Copied {
    bytes: u64,
    verified: bool,
}

/// A failure, and whether it is in the entry's own data, so that others can
/// still be read.
struct Failed {
    error: ArchiveError,
    entry: bool,
}

impl Failed {
    fn entry(error: ArchiveError) -> Self {
        let entry = matches!(
            error,
            ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_)
        );
        Self { error, entry }
    }
}

impl From<ArchiveError> for Failed {
    fn from(error: ArchiveError) -> Self {
        let entry = matches!(
            error,
            ArchiveError::PasswordRequired { .. } | ArchiveError::WrongPassword { .. }
        );
        Self { error, entry }
    }
}

type Sink<'s> = &'s mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>;

impl Pass<'_> {
    fn bytes_read(&self) -> u64 {
        self.retired
            + self
                .current
                .as_ref()
                .map_or(0, |(_, input)| input.bytes_read())
    }

    /// The budget for another input.
    fn left(&self) -> ReadBudget {
        ReadBudget {
            max_read: self.budget.max_read.saturating_sub(self.retired),
            ..self.budget.clone()
        }
    }

    /// Copy an entry's data to `sink`. `verify` reads for a test: it may
    /// rely on the check of the part around the data, which
    /// [`Self::settle`] then compares, and it compares what the package
    /// lists besides.
    fn copy(
        &mut self,
        data: &Data<'_>,
        verify: bool,
        passed: &mut dyn FnMut(u64),
        sink: Sink<'_>,
    ) -> Result<Copied, Failed> {
        match data {
            Data::None { attested } => Ok(Copied {
                bytes: 0,
                verified: *attested,
            }),
            Data::Range(range) => self.copy_range(range, verify, passed, sink),
            Data::Alone {
                window,
                encoding,
                size,
                check,
            } => self.copy_alone(*window, encoding, (*size, *check), sink),
        }
    }

    fn copy_range(
        &mut self,
        range: &Range<'_>,
        verify: bool,
        passed: &mut dyn FnMut(u64),
        sink: Sink<'_>,
    ) -> Result<Copied, Failed> {
        if let Some((at, error)) = self.damage.get(&range.part)
            && range.end > *at
        {
            return Err(Failed {
                error: error.clone(),
                entry: true,
            });
        }
        let lead = match range.lead {
            Some(lead) => self.copy_lead(lead, sink).map_err(Failed::entry)?,
            None => 0,
        };
        if let Some(kept) = self.kept.take().filter(|kept| kept.is(range)) {
            for chunk in kept.bytes.chunks(64 * 1024) {
                self.budget.cancel.check()?;
                sink(chunk)?;
            }
            let verified = kept.checked || range.compared;
            if range.repeated {
                self.kept = Some(kept);
            }
            return Ok(Copied {
                bytes: range.whole(),
                verified,
            });
        }
        let mut keep = (range.repeated
            && range.size <= KEPT
            && self.budget.memory.limit_for(range.size).is_none())
        .then(Vec::new);
        let part = &self.session.contents.parts[range.part];
        // Only the part's own check covers the data: read for it.
        let claims = verify && range.check.is_none() && part.covered;
        let sequential = claims && part.digest.is_some();
        self.select(range.part, range.offset, sequential)?;
        let checks = [range.check, range.listed.filter(|_| verify)];
        let mut checking: Vec<(Checking<'_>, &'static str)> = checks
            .into_iter()
            .flatten()
            .map(|check| (Checking::start(check), check.label()))
            .collect();
        let (_, current) = self.current.as_mut().expect("selected above");
        let result = current.forward_to(range.offset, passed).and_then(|()| {
            let input = current.input();
            let mut sink = |chunk: &[u8]| {
                for (checking, _) in &mut checking {
                    checking.update(chunk);
                }
                if let Some(keep) = &mut keep {
                    keep.extend_from_slice(chunk);
                }
                sink(chunk)
            };
            match range.tar {
                Some((tar, member)) => tar.copy(input, member, &mut sink),
                None if range.calls => {
                    let mut calls = Calls::new();
                    let bytes =
                        copy_bytes(input, range.size, &mut |chunk| calls.push(chunk, &mut sink))?;
                    calls.finish(&mut sink)?;
                    Ok(bytes)
                }
                None => copy_bytes(input, range.size, &mut sink),
            }
        });
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(error @ ArchiveError::InvalidArchive(_)) => {
                // Damaged compressed data fails the members from there on;
                // the members before it can still be read.
                let at = current.input().position();
                self.damage.insert(range.part, (at, error.clone()));
                return Err(Failed::entry(error));
            }
            Err(error) => return Err(error.into()),
        };
        // A trailer error belongs to the final file. Report it once,
        // like a file digest mismatch, so Test can retain earlier results.
        if part.exact_end
            && range.end == part.end
            && let PartInput::Decoded(decoded) = current
        {
            decoded.check_end(part.end).map_err(Failed::entry)?;
        }
        // A caller can publish a replacement as soon as copy_entry returns.
        // Recheck this part before success, even on the first pass.
        if let Some(files) = &self.session.contents.external {
            files.check_part(range.part)?;
        }
        let checked = !checking.is_empty();
        for (checking, label) in checking {
            passes(checking, label)?;
        }
        if claims {
            self.claimed.insert(range.part);
        }
        self.kept = keep.map(|bytes| Kept {
            part: range.part,
            offset: range.offset,
            checked: checked || claims,
            bytes,
        });
        Ok(Copied {
            bytes: lead + bytes,
            verified: checked || claims || range.compared,
        })
    }

    fn copy_lead(&mut self, lead: &Lead, sink: Sink<'_>) -> Result<u64, ArchiveError> {
        let part = Part::stored(lead.window);
        let mut input = open_part(&self.file, &part, &self.left(), None, false)?;
        let mut at = 0;
        let mut patched = Vec::new();
        let result = copy_bytes(input.input(), lead.window.length, &mut |chunk| {
            patched.clear();
            patched.extend_from_slice(chunk);
            lead.patch(at, &mut patched);
            at += chunk.len() as u64;
            sink(&patched)
        });
        self.retired += input.bytes_read();
        result
    }

    /// Make `part` the current input, at or before `offset`.
    fn select(&mut self, part: usize, offset: u64, sequential: bool) -> Result<(), ArchiveError> {
        let usable = match &mut self.current {
            Some((current, input)) if *current == part => match input {
                PartInput::Stored(_) => !sequential,
                PartInput::Decoded(input) => input.position() <= offset,
            },
            _ => false,
        };
        if usable {
            return Ok(());
        }
        match self.current.take() {
            Some((current, input)) if current == part => self.retired += input.bytes_read(),
            current => {
                self.current = current;
                self.settle()?;
            }
        }
        let contents = &self.session.contents;
        let left = self.left();
        let reader = part_reader(contents, part, &self.file, None, &left)?;
        let input = PartInput::reading(reader, &contents.parts[part], &left, sequential)?;
        self.current = Some((part, input));
        Ok(())
    }

    /// Close the current input. Where a claim or a complete read needs the
    /// part's check, read it to its end first; a failure is kept for
    /// [`Self::finish`], as the entries read are complete by then.
    fn settle(&mut self) -> Result<(), ArchiveError> {
        let Some((index, mut input)) = self.current.take() else {
            return Ok(());
        };
        let part = &self.session.contents.parts[index];
        let wanted = self.claimed.remove(&index) || input.input().position() >= part.end;
        if wanted
            && part.covered
            && let PartInput::Decoded(decoded) = &mut input
        {
            let finished = decoded.finish(&self.file)?;
            let failure = match finished.decoded {
                Ok(_) => finished.digests.iter().any(|d| !d.matches).then(|| {
                    ArchiveError::InvalidArchive(format!("{} does not match its digest", part.name))
                }),
                Err(failure) => Some(failure.into()),
            };
            match failure {
                Some(error @ ArchiveError::InvalidArchive(_)) => {
                    self.late.get_or_insert(error);
                }
                Some(error) => return Err(error),
                None => {}
            }
        }
        self.retired += input.bytes_read();
        Ok(())
    }

    fn finish(&mut self) -> Result<(), ArchiveError> {
        if let Some((_, error)) = self.damage.values().next() {
            return Err(error.clone());
        }
        self.settle()?;
        match self.late.take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Copy a member that is encoded on its own.
    fn copy_alone(
        &mut self,
        window: Window,
        encoding: &Encoding,
        (size, check): (u64, Option<&Check>),
        sink: Sink<'_>,
    ) -> Result<Copied, Failed> {
        self.settle()?;
        let mut head = [0; 6];
        let mut reader = WindowReader::new(&self.file, window, None);
        let mut filled = 0;
        while filled < head.len() {
            match reader
                .read(&mut head[filled..])
                .map_err(ArchiveError::from)?
            {
                0 => break,
                count => filled += count,
            }
        }
        let layers = encoding.layers(&head[..filled]).map_err(Failed::entry)?;
        if layers.is_empty() && window.length != size {
            return Err(Failed::entry(ArchiveError::InvalidArchive(format!(
                "the member is stored in {} bytes and declares {size}",
                window.length
            ))));
        }
        let part = Part::encoded(window, layers);
        let mut input = open_member(&self.file, &part, &self.left(), size)?;
        let mut checking = check.map(|check| (Checking::start(check), check.label()));
        let result = copy_bytes(input.input(), size, &mut |chunk| {
            if let Some((checking, _)) = &mut checking {
                checking.update(chunk);
            }
            sink(chunk)
        })
        .and_then(|bytes| {
            if input.input().read(&mut [0])? > 0 {
                return Err(ArchiveError::InvalidArchive(format!(
                    "the member holds more than the {size} bytes it declares"
                )));
            }
            Ok(bytes)
        });
        // The stream's own check is at its end.
        let finished = match (&result, &mut input) {
            (Ok(_), PartInput::Decoded(decoded)) => Some(decoded.finish(&self.file)),
            _ => None,
        };
        self.retired += filled as u64 + input.bytes_read();
        let bytes = result.map_err(Failed::entry)?;
        let mut verified = false;
        if let Some(finished) = finished {
            match finished?.decoded {
                Ok(decoded) => verified = decoded.checked,
                Err(failure) => return Err(Failed::entry(failure.into())),
            }
        }
        if let Some((checking, label)) = checking {
            passes(checking, label)?;
            verified = true;
        }
        Ok(Copied { bytes, verified })
    }
}

fn passes(checking: Checking<'_>, label: &str) -> Result<(), Failed> {
    if checking.passes() {
        Ok(())
    } else {
        Err(Failed::entry(ArchiveError::InvalidArchive(format!(
            "the data does not match its recorded {label}"
        ))))
    }
}

/// Copy `size` bytes of `input`.
fn copy_bytes(
    input: &mut dyn TarInput,
    size: u64,
    sink: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
) -> Result<u64, ArchiveError> {
    let mut buffer = vec![0; size.clamp(1, 64 * 1024) as usize];
    let mut left = size;
    while left > 0 {
        let step = left.min(buffer.len() as u64) as usize;
        let count = input.read(&mut buffer[..step])?;
        if count == 0 {
            return Err(ArchiveError::InvalidArchive(format!(
                "the data ends {left} bytes before the size its header declares"
            )));
        }
        sink(&buffer[..count])?;
        left -= count as u64;
    }
    Ok(size)
}

impl ArchiveSession for PackageSession {
    fn volume_files(&self) -> Vec<PathBuf> {
        let Some(parts) = self
            .contents
            .external
            .as_ref()
            .and_then(|files| files.parts.as_ref())
        else {
            return Vec::new();
        };
        let mut files = parts
            .files()
            .iter()
            .map(|file| file.path().to_owned())
            .collect::<Vec<_>>();
        if !files.is_empty() {
            files.insert(0, self.path.clone());
        }
        files
    }
    fn shared_inputs(&self) -> Option<&crate::archive::source::Parts> {
        self.contents.external.as_ref()?.parts.as_deref()
    }
    fn source_length(&self) -> Option<u64> {
        let files = self.contents.external.as_ref()?;
        let initial = self.stamp.length;
        let Some(parts) = &files.parts else {
            return Some(initial);
        };
        parts
            .files()
            .iter()
            .try_fold(initial, |sum, f| sum.checked_add(f.len()))
    }
    fn reinterpret(
        &self,
        policy: &FilenamePolicy,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Vec<ArchiveEntry>, ArchiveError> {
        policy.validate().map_err(ArchiveError::Unsupported)?;
        let replaces = self.format.later_replaces();
        Ok(build(&self.contents, replaces, policy, (cancel, progress))?.entries)
    }

    fn bytes_read_opening(&self) -> Option<u64> {
        Some(self.opened_read)
    }

    fn solid_group(&self, entry: EntryId) -> Option<u64> {
        let Data::Range(range) = self.data(entry).ok()? else {
            return None;
        };
        self.contents.parts[range.part]
            .solid
            .then_some(range.part as u64)
    }

    /// A stored or independently encoded member needs only its own bytes.
    /// For a member in a compressed payload, estimate the input through
    /// the end of the member. The actual read enforces the same budget.
    fn preview_within(&self, entry: EntryId, limits: &ArchiveLimits) -> bool {
        let budget = limits
            .max_read_bytes
            .min(limits.max_preview_compressed_bytes);
        let range = match self.data(entry) {
            Ok(Data::Range(range)) => range,
            Ok(Data::Alone { window, .. }) => return window.length <= budget,
            _ => return true,
        };
        let part = &self.contents.parts[range.part];
        if part.seeks() {
            return range.end.saturating_sub(range.offset) <= budget;
        }
        let decoded = part.end.max(range.end).max(1);
        let compressed =
            (u128::from(range.end) * u128::from(part.window.length)).div_ceil(u128::from(decoded));
        let memory = self.first_memory[range.part]
            .is_none_or(|needed| limits.decoder_memory.limit_for(needed).is_none());
        range.offset <= limits.max_preview_bytes && compressed <= u128::from(budget) && memory
    }

    fn extraction_skip(&self, entry: EntryId) -> Option<SkipReason> {
        self.skips.get(&entry).copied()
    }

    fn apple_double_checked(&self, entry: EntryId) -> Option<AppleDoubleContent> {
        match self.place(entry) {
            // The TAR listing read each of them.
            Ok(Place::Tar { .. }) => {
                Some(self.apple_double.get(&entry).cloned().unwrap_or_else(|| {
                    AppleDoubleContent::NotMetadata {
                        reason: "it is not stored as a plain file".into(),
                    }
                }))
            }
            _ => None,
        }
    }

    fn later_entries_replace(&self) -> bool {
        self.format.later_replaces()
    }

    fn target_from_top<'a>(&self, target: &'a str) -> Option<&'a str> {
        self.contents
            .from_top
            .then(|| target.strip_prefix('/'))
            .flatten()
    }

    fn cautions(&self) -> Vec<String> {
        self.contents.cautions.clone()
    }

    fn damage(&self) -> Option<String> {
        self.contents.damage.clone()
    }

    fn contents_in_doubt(&self) -> bool {
        self.contents.doubt
    }

    fn unlisted_part(&self) -> Option<String> {
        self.damage().or_else(|| self.contents.unlisted.clone())
    }

    fn checks(&self) -> Vec<String> {
        self.contents.checks.clone()
    }

    fn metadata_properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then(|| {
                let protection = self.contents.protection.as_ref();
                protection.is_some_and(|protection| protection.headers())
            }),
            volume_count: entry.is_none().then(|| {
                let files = self.contents.external.as_ref();
                files.map_or(1, |files| files.volumes.max(1))
            }),
            decoded_comment: None,
            comment_encoding: None,
            format_details: match entry {
                None => {
                    let mut details = self.contents.facts.clone();
                    if let Some(protection) = &self.contents.protection
                        && let Some(summary) = protection.status().summary(protection.headers())
                    {
                        details.push(FormatDetail::new("Password", summary.to_owned()));
                    }
                    details.push(FormatDetail::new("Checks", self.contents.checks.join(" ")));
                    details
                }
                Some(id) => self.entry_details(id).unwrap_or_default(),
            },
        }
    }

    fn verify_metadata(
        &self,
        _limits: &ArchiveLimits,
        _cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        self.reopen().map(drop)
    }

    fn unread_reason(&self, id: EntryId) -> Option<Cow<'_, str>> {
        self.data(id).err().as_ref().and_then(unread)
    }

    fn unlock(
        &self,
        password: &ArchivePassword,
        entry: Option<EntryId>,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        let Some(protection) = &self.contents.protection else {
            return Err(ArchiveError::Unsupported(
                "ArcForge has no use for a password in this file".into(),
            ));
        };
        protection
            .unlock(password, cancel)
            .map_err(|error| match entry {
                Some(entry) => password_error(entry)(error),
                None => error,
            })
    }

    fn password_status(&self) -> PasswordStatus {
        let protection = self.contents.protection.as_ref();
        protection.map_or(PasswordStatus::NotNeeded, |protection| protection.status())
    }

    fn forget_password(&self) {
        if let Some(protection) = &self.contents.protection {
            protection.forget();
        }
    }

    fn password_for_reopen(&self) -> Option<ArchivePassword> {
        self.contents.protection.as_ref()?.given()
    }

    fn check_entry(&self, _access: EntryAccess, id: EntryId) -> Result<(), ArchiveError> {
        if self.locked(id) {
            return Err(ArchiveError::PasswordRequired { entry_id: Some(id) });
        }
        if self.contents.external.is_some() {
            return self.data(id).map(drop);
        }
        match self.data(id) {
            Err(error @ (ArchiveError::EntryNotFound(_) | ArchiveError::Unsupported(_))) => {
                Err(error)
            }
            _ => Ok(()),
        }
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

    /// The bytes read, as Copying of the member's size; for a member of a
    /// compressed payload, apart from them, the bytes decoded to reach it.
    fn preview_with_progress(
        &self,
        entry: EntryId,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Vec<u8>, ArchiveError> {
        self.preview_with_integrity(entry, _policy, limits, cancel, progress)
            .map(|(bytes, _)| bytes)
    }

    fn preview_with_integrity(
        &self,
        entry: EntryId,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<(Vec<u8>, bool), ArchiveError> {
        let data = self.data(entry)?;
        let (size, to_reach) = match &data {
            Data::None { .. } if self.is_file(entry)? => (0, None),
            Data::None { .. } => {
                return Err(ArchiveError::Unsupported(
                    "only files have a preview".into(),
                ));
            }
            Data::Range(range) => (
                range.whole(),
                (!self.contents.parts[range.part].seeks()).then_some(range.offset),
            ),
            Data::Alone { size, .. } => (*size, None),
        };
        if size > limits.max_preview_bytes {
            return Err(ArchiveError::LimitExceeded(format!(
                "entry needs {size} bytes; whole-entry preview limit is {} bytes",
                limits.max_preview_bytes
            )));
        }
        let mut pass = self.pass(ReadBudget {
            max_read: limits
                .max_read_bytes
                .min(limits.max_preview_compressed_bytes),
            read_limit: "preview input bytes".into(),
            deadline: Instant::now().checked_add(limits.operation_timeout),
            time_limit: "preview time".into(),
            cancel: cancel.clone(),
            memory: limits.decoder_memory,
            recorded_size: None,
        })?;
        let copying = |read: usize, decoded: u64| {
            OpenProgress::bytes(OpenPhase::Copying, read as u64, Some(size))
                .decoded(decoded, to_reach)
        };
        // Memory grows with the data that is there: a size without data
        // behind it takes none.
        let mut bytes = Vec::new();
        let decoded = std::cell::Cell::new(0);
        let copied = pass
            .copy(
                &data,
                false,
                &mut |passed| {
                    decoded.set(passed);
                    progress.report(copying(0, passed));
                },
                &mut |chunk| {
                    bytes.extend_from_slice(chunk);
                    progress.report(copying(bytes.len(), decoded.get()));
                    Ok(())
                },
            )
            .map_err(|failed| password_error(entry)(failed.error))?;
        cancel.check()?;
        self.reopen()?;
        Ok((bytes, copied.verified))
    }

    /// Some members have a check of their own, and others rely on that of
    /// the payload around them, which a preview does not reach.
    fn preview_checks_data(&self) -> bool {
        matches!(self.format, PackageFormat::Inno)
    }

    fn begin_stream<'a>(
        &'a self,
        _policy: &'a FilenamePolicy,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<ArchiveStream<'a>, ArchiveError> {
        cancel.check()?;
        let started = Instant::now();
        let pass = self.pass(ReadBudget {
            max_read: limits.max_read_bytes,
            read_limit: "entry input bytes".into(),
            deadline: limits.deadline(started),
            time_limit: "extraction time".into(),
            cancel: cancel.clone(),
            memory: limits.decoder_memory,
            recorded_size: None,
        })?;
        Ok(Box::new(PackageEntries {
            session: self,
            limits: limits.clone(),
            cancel: cancel.clone(),
            started,
            totals: StreamTotals::default(),
            failure: None,
            pass,
            entry_error: false,
        }))
    }
}

impl PackageSession {
    /// Whether the entry is a file, one without data included.
    fn is_file(&self, id: EntryId) -> Result<bool, ArchiveError> {
        Ok(match self.place(id)? {
            Place::Item { section, item } => self.item(section, item).kind == Kind::File,
            Place::Tar { .. } => false,
        })
    }

    /// What Info shows for an entry: the member, and where it is stored.
    fn entry_details(&self, id: EntryId) -> Result<Vec<FormatDetail>, ArchiveError> {
        let (part, mut details) = match self.place(id)? {
            Place::Tar {
                section, member, ..
            } => {
                let Section::Tar {
                    part, tar, listed, ..
                } = &self.contents.sections[section]
                else {
                    unreachable!("a place names the list it was made from")
                };
                let mut details = tar.details(member)?;
                if let Some(check) = listed.get(&member) {
                    details.push(FormatDetail::new(
                        "Listed digest",
                        format!("{}: {}", check.label(), check.value()),
                    ));
                }
                (Some(*part), details)
            }
            Place::Item { section, item } => {
                let item = self.item(section, item);
                let source = item
                    .shares
                    .map_or(item, |shared| self.item(section, shared));
                let part = match source.body {
                    Body::Range { part, .. } => Some(part),
                    _ => None,
                };
                (part, item.details())
            }
        };
        if let Some(name) = part
            .map(|part| &self.contents.parts[part].name)
            .filter(|name| !name.is_empty())
        {
            details.insert(0, FormatDetail::new("Stored in", name.clone()));
        }
        Ok(details)
    }

    /// The most memory the decoders of `data` take: every block or frame of
    /// the streams, from their headers.
    fn memory(&self, pass: &mut Pass<'_>, data: &Data<'_>) -> Result<Option<u64>, ArchiveError> {
        let (window, format, part) = match data {
            Data::Range(range) => {
                let part = &self.contents.parts[range.part];
                if part
                    .layers
                    .first()
                    .is_some_and(|l| l.setup_header().is_some())
                {
                    if let Some(memory) = self.first_memory[range.part] {
                        return Ok(Some(memory));
                    }
                    // The password was not known when the archive was opened.
                    let left = pass.left();
                    let found = setup_memory(&self.contents, range.part, &pass.file, None, &left)?;
                    pass.retired += found.1;
                    return Ok(found.0);
                }
                if let Some(memory) = part.block_memory() {
                    return Ok(Some(memory));
                }
                match part.layers.first() {
                    Some(Layer::Stream(format)) => (part.window, *format, Some(range.part)),
                    Some(Layer::NsisBzip2) => return Ok(self.first_memory[range.part]),
                    _ => return Ok(None),
                }
            }
            Data::Alone {
                window,
                encoding: Encoding::Xz | Encoding::Lzma,
                ..
            } => (*window, StreamFormat::Xz, None),
            _ => return Ok(None),
        };
        let mut known = self
            .part_memory
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(declared) = part.and_then(|part| known.get(&part)) {
            return Ok(*declared);
        }
        let budget = DecodeBudget {
            max_output: u64::MAX,
            output_limit: "decoded payload bytes",
            max_input: pass.budget.max_read.saturating_sub(pass.bytes_read()),
            input_limit: "entry input bytes",
            deadline: pass.budget.deadline,
            time_limit: "extraction time",
            cancel: &pass.budget.cancel,
            memory: pass.budget.memory,
            recorded_size: None,
        };
        let mut reader = match (&self.contents.external, part) {
            (Some(files), Some(index)) => WindowReader::sidecar(files.file(index)?, window),
            _ => WindowReader::new(&pass.file, window, None),
        };
        let mut read = 0;
        let declared =
            declared_memory(format, &mut reader, &budget, &mut read, XzWindows::Declared);
        pass.retired += read;
        let declared = declared
            .map_err(ArchiveError::from)?
            .map(|declared| budget.memory_for(format, declared))
            .or(part.and_then(|part| self.first_memory[part]));
        if let Some(part) = part {
            known.insert(part, declared);
        }
        Ok(declared)
    }
}

struct PackageEntries<'a> {
    session: &'a PackageSession,
    limits: StreamLimits,
    cancel: CancellationToken,
    started: Instant,
    totals: StreamTotals,
    failure: Option<ArchiveError>,
    pass: Pass<'a>,
    /// The last failure was in an entry's own data.
    entry_error: bool,
}

impl PackageEntries<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        self.cancel.check()?;
        if self.started.elapsed() >= self.limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded("extraction time".into()));
        }
        Ok(())
    }

    fn size_fits(&self, size: u64) -> Result<(), ArchiveError> {
        if size > self.limits.max_entry_bytes {
            return Err(ArchiveError::LimitExceeded(
                "per-entry streamed output bytes".into(),
            ));
        }
        if self
            .totals
            .bytes_written
            .checked_add(size)
            .is_none_or(|total| total > self.limits.max_total_bytes)
        {
            return Err(ArchiveError::LimitExceeded(
                "cumulative streamed output bytes".into(),
            ));
        }
        Ok(())
    }

    fn read(
        &mut self,
        entry: EntryId,
        verify: bool,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.entry_error = false;
        let result = self.read_entry(entry, verify, sink, progress);
        result.map_err(|mut failed| {
            failed.error = password_error(entry)(failed.error);
            if failed.entry {
                self.entry_error = true;
            } else {
                self.failure = Some(failed.error.clone());
            }
            failed.error
        })
    }

    fn read_entry(
        &mut self,
        entry: EntryId,
        verify: bool,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, Failed> {
        self.check()?;
        if self.totals.entries >= self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("streamed entry count".into()).into());
        }
        let data = self.session.data(entry).map_err(Failed::entry)?;
        let entry_size = match &data {
            Data::None { .. } => 0,
            Data::Range(range) => range.whole(),
            Data::Alone { size, .. } => *size,
        };
        self.size_fits(entry_size)?;
        let before = self.totals.bytes_written;
        let discarded_before = self.totals.bytes_discarded;
        let discarded = std::cell::Cell::new(0);
        let mut written = 0;
        let report = std::cell::RefCell::new(progress);
        let at = |written: u64| StreamProgress {
            entry_id: entry,
            bytes_discarded: discarded_before + discarded.get(),
            entry_bytes_written: written,
            total_bytes_written: before + written,
            entry_size,
        };
        let result = self.pass.copy(
            &data,
            verify,
            &mut |passed| {
                discarded.set(passed);
                (report.borrow_mut())(at(0));
            },
            &mut |chunk| {
                sink.write_all(chunk).map_err(ArchiveError::from)?;
                written += chunk.len() as u64;
                (report.borrow_mut())(at(written));
                Ok(())
            },
        );
        self.totals.bytes_discarded = discarded_before + discarded.get();
        self.totals.bytes_written += written;
        self.totals.bytes_read = self.pass.bytes_read();
        let copied = result?;
        self.totals.entries += 1;
        Ok(StreamedEntry {
            entry_id: entry,
            bytes_written: copied.bytes,
            crc32_verified: copied.verified,
        })
    }
}

impl EntryStream for PackageEntries<'_> {
    fn preflight_entries(
        &mut self,
        entries: &mut dyn Iterator<Item = EntryId>,
    ) -> Result<(), ArchiveError> {
        let result = (|| {
            self.check()?;
            let mut count = 0_u64;
            let mut total = 0_u64;
            let mut memory = 0_u64;
            let mut parts = BTreeSet::new();
            for id in entries {
                count += 1;
                // An entry that cannot be read fails when its turn comes.
                let data = match self.session.data(id) {
                    Ok(data) => data,
                    Err(error @ ArchiveError::EntryNotFound(_)) => return Err(error),
                    Err(_) => continue,
                };
                if self.session.locked(id) {
                    return Err(ArchiveError::PasswordRequired { entry_id: Some(id) });
                }
                let known = match &data {
                    Data::None { .. } => continue,
                    Data::Range(range) => {
                        total = total.saturating_add(range.whole());
                        !parts.insert(range.part)
                    }
                    Data::Alone { size, .. } => {
                        total = total.saturating_add(*size);
                        false
                    }
                };
                // What each decoder needs is checked before the caller
                // creates anything, as the decoder checks it again when it
                // starts.
                if !known {
                    let needed = self.session.memory(&mut self.pass, &data);
                    self.totals.bytes_read = self.pass.bytes_read();
                    if let Some(needed) = needed? {
                        memory = memory.max(needed);
                    }
                }
            }
            if count > self.limits.max_entries {
                return Err(ArchiveError::LimitExceeded("extraction entries".into()));
            }
            if total > self.limits.max_total_bytes {
                return Err(ArchiveError::LimitExceeded(
                    "cumulative streamed output bytes".into(),
                ));
            }
            self.limits.decoder_memory.check(memory)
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
        self.read(entry, false, sink, progress)
    }

    fn verify_entry(
        &mut self,
        entry: EntryId,
        sink: &mut dyn Write,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamedEntry, ArchiveError> {
        self.read(entry, true, sink, progress)
    }

    fn resume_after_entry_error(&mut self) -> bool {
        self.entry_error && self.failure.is_none()
    }

    fn totals(&self) -> StreamTotals {
        self.totals
    }

    fn download_mark(&self) -> Result<Option<DownloadMark>, ArchiveError> {
        Ok(DownloadMark::read(&self.pass.file, &self.session.path)?)
    }

    fn finish(mut self: Box<Self>) -> Result<StreamTotals, ArchiveError> {
        self.check()?;
        self.pass.finish()?;
        self.totals.bytes_read = self.pass.bytes_read();
        self.session.reopen()?;
        Ok(self.totals)
    }
}
