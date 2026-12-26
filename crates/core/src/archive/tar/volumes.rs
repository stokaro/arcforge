//! The volumes of one TAR archive, as `tar --multi-volume` writes them (#1113).
//!
//! Each volume but the first starts with a header of its own, which says how
//! the member that the volume before it could not hold goes on: a GNU `M`
//! header, or a PAX global header with `GNU.volume` records before a member
//! named `GNUFileParts`. A label with the number of the volume can come first.
//! Without these headers, the volumes joined in order are the archive.
//!
//! No volume says how the others are called. They are looked for beside the
//! selected one by the number in its name, through the sidecar resolver, and a
//! file belongs to the set only when its first header continues the archive
//! where it ended.

use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use super::super::ArchiveError;
use super::super::source::{
    FileKey, JoinedSource, PartSource, Parts, ReadSource, SidecarKind, SidecarPolicy,
    SidecarReference, SidecarResolver, TraversalBudget, os_string_from_bytes,
};
use super::header::{
    BLOCK, BLOCK_BYTES, Block, bytes, checksum_matches, field, is_zero, padded, text, unsigned,
};

/// The most bytes of PAX records read before a continued member.
const MAX_RECORDS: u64 = 1 << 20;

fn invalid(message: impl Into<String>) -> ArchiveError {
    ArchiveError::InvalidArchive(message.into())
}

/// The block at `at`, or `None` where the source ends before its end.
fn block(source: &dyn ReadSource, at: u64) -> Result<Option<Block>, ArchiveError> {
    let mut block = [0; BLOCK_BYTES];
    let mut filled = 0;
    while filled < BLOCK_BYTES {
        match source.read_at(at + filled as u64, &mut block[filled..])? {
            0 => return Ok(None),
            count => filled += count,
        }
    }
    Ok(Some(block))
}

/// The value of the PAX record `key` in `records`.
fn record<'a>(records: &'a [u8], key: &str) -> Option<&'a [u8]> {
    let mut rest = records;
    while let Some(space) = rest.iter().position(|&byte| byte == b' ') {
        let length: usize = std::str::from_utf8(&rest[..space]).ok()?.parse().ok()?;
        let line = rest.get(space + 1..length)?.strip_suffix(b"\n")?;
        if let Some(value) = line
            .strip_prefix(key.as_bytes())
            .and_then(|value| value.strip_prefix(b"="))
        {
            return Some(value);
        }
        rest = &rest[length..];
    }
    None
}

fn decimal(value: Option<&[u8]>) -> Option<u64> {
    std::str::from_utf8(value?).ok()?.parse().ok()
}

/// The PAX records behind the header at `at`, which says that it has `size`
/// bytes of them.
fn records(source: &dyn ReadSource, at: u64, size: u64) -> Result<Vec<u8>, ArchiveError> {
    let mut data = Vec::new();
    let mut from = at + BLOCK;
    while (data.len() as u64) < size.min(MAX_RECORDS) {
        let Some(part) = block(source, from)? else {
            break;
        };
        data.extend_from_slice(&part);
        from += BLOCK;
    }
    data.truncate(size.min(MAX_RECORDS) as usize);
    Ok(data)
}

/// How a volume starts that is not the first one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Start {
    /// Where the bytes go on that the volume before it could not hold.
    data_at: u64,
    /// How many bytes of a member are left there, when it says so.
    left: Option<u64>,
}

/// The number at the end of a label, `Backup Volume 2`.
fn labeled_number(label: &[u8]) -> Option<u64> {
    let label = std::str::from_utf8(label).ok()?;
    label.rsplit_once(" Volume ")?.1.parse().ok()
}

/// How `source` starts, when it is a volume after the first.
fn start(source: &dyn ReadSource) -> Result<Option<Start>, ArchiveError> {
    let mut at = 0;
    let mut numbered = false;
    // A label comes first, and at most two headers of PAX records follow it.
    for _ in 0..4 {
        let Some(header) = block(source, at)? else {
            return Ok(None);
        };
        if is_zero(&header) || !checksum_matches(&header) {
            break;
        }
        let size = unsigned(bytes(&header, field::SIZE)).ok().flatten();
        let size = size.unwrap_or(0);
        match header[field::TYPEFLAG] {
            b'V' if at == 0 => {
                numbered = labeled_number(text(&header, field::NAME)).is_some_and(|n| n > 1);
                at += BLOCK;
            }
            b'M' => {
                return Ok(Some(Start {
                    data_at: at + BLOCK,
                    left: Some(size),
                }));
            }
            b'g' => {
                let records = records(source, at, size)?;
                let Some(length) = padded(size) else {
                    return Ok(None);
                };
                at += BLOCK + length;
                if record(&records, "GNU.volume.filename").is_none() {
                    continue;
                }
                let left = decimal(record(&records, "GNU.volume.size"));
                // The member that holds the rest, with its own records.
                for _ in 0..2 {
                    let Some(header) = block(source, at)? else {
                        return Ok(None);
                    };
                    if !checksum_matches(&header) {
                        return Ok(None);
                    }
                    at += BLOCK;
                    if header[field::TYPEFLAG] != b'x' {
                        return Ok(Some(Start { data_at: at, left }));
                    }
                    let size = unsigned(bytes(&header, field::SIZE)).ok().flatten();
                    let Some(length) = padded(size.unwrap_or(0)) else {
                        return Ok(None);
                    };
                    at += length;
                }
                return Ok(None);
            }
            _ => break,
        }
    }
    // The archive goes on with a whole member behind the label.
    Ok(numbered.then_some(Start {
        data_at: at,
        left: None,
    }))
}

/// Where the headers of an archive that is read volume by volume are.
#[derive(Default)]
struct Walk {
    /// Where the next header is in the joined bytes, or where the data of the
    /// last member ends.
    next: u64,
    /// The size that PAX records give the next member.
    size: Option<u64>,
    ended: bool,
}

impl Walk {
    /// Follow the headers to the end of the archive, or of `source`.
    fn go_on(
        &mut self,
        source: &dyn ReadSource,
        budget: &TraversalBudget,
    ) -> Result<(), ArchiveError> {
        while !self.ended && self.next < source.len() {
            budget.check()?;
            let Some(header) = block(source, self.next)? else {
                return Err(invalid("a volume ends inside a header"));
            };
            if is_zero(&header) {
                self.next += BLOCK;
                // The second block of the end can be in the next volume.
                self.ended = self.next < source.len();
                continue;
            }
            if !checksum_matches(&header) {
                return Err(invalid("a volume does not go on with a TAR header"));
            }
            let typeflag = header[field::TYPEFLAG];
            let mut size = unsigned(bytes(&header, field::SIZE))
                .map_err(|_| invalid("a TAR header has no valid size"))?
                .unwrap_or(0);
            if typeflag == b'x' {
                let records = records(source, self.next, size)?;
                self.size = decimal(record(&records, "size")).or(self.size);
            } else if !matches!(typeflag, b'g' | b'L' | b'K') {
                size = self.size.take().unwrap_or(size);
            }
            // Links, folders and devices have no data, and a label none.
            if matches!(typeflag, b'1'..=b'6' | b'V') && !(typeflag == b'1' && size > 0) {
                size = 0;
            }
            let mut next = self.next + BLOCK;
            // The map of a GNU sparse file goes on in more blocks.
            let mut more = typeflag == b'S' && header[field::GNU_IS_EXTENDED] != 0;
            while more {
                let Some(map) = block(source, next)? else {
                    return Err(invalid("a volume ends inside a sparse map"));
                };
                more = map[504] != 0;
                next += BLOCK;
            }
            self.next = padded(size)
                .and_then(|size| next.checked_add(size))
                .ok_or_else(|| invalid("a member is too large"))?;
        }
        Ok(())
    }
}

/// The number in a file name that counts volumes: the last run of digits.
#[derive(Clone, Debug)]
struct Numbered {
    before: Vec<u8>,
    after: Vec<u8>,
    width: usize,
    number: u64,
}

impl Numbered {
    fn parse(name: &[u8]) -> Option<Self> {
        let end = name.iter().rposition(u8::is_ascii_digit)? + 1;
        let start = name[..end]
            .iter()
            .rposition(|byte| !byte.is_ascii_digit())
            .map_or(0, |last| last + 1);
        Some(Self {
            before: name[..start].to_vec(),
            after: name[end..].to_vec(),
            width: end - start,
            number: std::str::from_utf8(&name[start..end]).ok()?.parse().ok()?,
        })
    }

    fn name(&self, number: u64) -> OsString {
        let mut name = self.before.clone();
        name.extend_from_slice(format!("{number:0width$}", width = self.width).as_bytes());
        name.extend_from_slice(&self.after);
        os_string_from_bytes(name)
    }

    /// The names that the volume before this one can have.
    fn before(&self) -> Vec<OsString> {
        let numbered = self.number.checked_sub(1).map(|number| self.name(number));
        let first = (self.number == 2).then(|| self.without_number()).flatten();
        numbered.into_iter().chain(first).collect()
    }

    /// The name of a first volume without a number: `x.tar` before `x.tar-2`,
    /// `x-2.tar` or `x.2.tar`.
    fn without_number(&self) -> Option<OsString> {
        let mut name = self.before.clone();
        if matches!(name.last(), Some(b'-' | b'.' | b'_' | b' ')) {
            name.pop();
        }
        name.extend_from_slice(&self.after);
        (!name.is_empty()).then(|| os_string_from_bytes(name))
    }
}

/// The names that the second volume of `first`, a name without a number, can
/// have.
fn second_names(first: &[u8]) -> Vec<Numbered> {
    let dot = first
        .iter()
        .rposition(|&byte| byte == b'.')
        .unwrap_or(first.len());
    let (stem, extension) = first.split_at(dot);
    let mut names = Vec::new();
    for separator in [&b"-"[..], b".", b"_", b""] {
        names.push(([first, separator].concat(), Vec::new()));
        names.push(([stem, separator].concat(), extension.to_vec()));
    }
    names
        .into_iter()
        .map(|(before, after)| Numbered {
            before,
            after,
            width: 1,
            number: 2,
        })
        .collect()
}

/// The set that a volume belongs to, joined, and how many volumes it has.
pub(in crate::archive) struct VolumeSet {
    pub source: JoinedSource,
    pub volumes: usize,
}

struct Finder<'a> {
    parts: Arc<Parts>,
    chain: Vec<FileKey>,
    budget: &'a TraversalBudget,
}

impl<'a> Finder<'a> {
    fn new(
        selected: &Path,
        sidecars: Option<&SidecarPolicy>,
        budget: &'a TraversalBudget,
    ) -> Result<Self, ArchiveError> {
        let policy = sidecars
            .cloned()
            .unwrap_or_else(|| SidecarPolicy::siblings_of(selected));
        let parts = Parts::new(
            Arc::new(SidecarResolver::new(policy)),
            Arc::new(AtomicU64::new(0)),
            budget,
        );
        Ok(Self {
            parts,
            chain: Vec::new(),
            budget,
        })
    }

    fn select(&mut self, selected: &Path) -> Result<(), ArchiveError> {
        let file = super::super::source::open_for_reading(selected, true)?;
        self.chain.push(FileKey::of(&file)?);
        self.parts.push_selected(selected, file)?;
        Ok(())
    }

    /// Add the file `name` as the next volume. `None` when there is none.
    fn take(&mut self, name: OsString) -> Result<Option<PartSource>, ArchiveError> {
        self.budget.check()?;
        let index = self.parts.files().len() as u64;
        match self.parts.resolve(
            SidecarKind::Volume { index },
            SidecarReference::Derived(name),
            &self.chain,
            self.budget,
        ) {
            Ok(file) => {
                self.chain.push(file.key());
                Ok(Some(PartSource::new(Arc::clone(&self.parts), file)))
            }
            Err(ArchiveError::MissingSidecar { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn missing(&self, name: OsString) -> ArchiveError {
        let index = self.parts.files().len() as u64;
        self.parts
            .resolve(
                SidecarKind::Volume { index },
                SidecarReference::Derived(name),
                &self.chain,
                self.budget,
            )
            .err()
            .unwrap_or(ArchiveError::SourceChanged)
    }
}

/// Whether `source`, the file `selected`, is a later volume of a set, or has a
/// file beside it that is the volume after it. This reads no more than the
/// first headers of each.
pub(in crate::archive) fn is_volume(
    selected: &Path,
    source: &dyn ReadSource,
    sidecars: Option<&SidecarPolicy>,
    budget: &TraversalBudget,
) -> Result<bool, ArchiveError> {
    let Some(header) = block(source, 0)? else {
        return Ok(false);
    };
    let Some(name) = selected.file_name() else {
        return Ok(false);
    };
    let name = name.as_encoded_bytes();
    if !is_zero(&header) && !checksum_matches(&header) {
        return Ok(false);
    }
    if start(source)?.is_some() {
        return Ok(true);
    }
    // One that starts with a whole member, or has only the end of the archive,
    // follows a later volume that has no end.
    if let Ok(Some((_, before))) = volume_before(selected, name, sidecars, budget)
        && start(&before)?.is_some()
        && runs_on(&before, budget)?
    {
        return Ok(true);
    }
    if is_zero(&header) {
        return Ok(false);
    }
    let mut finder = Finder::new(selected, sidecars, budget)?;
    finder.select(selected)?;
    for numbers in next_names(name) {
        // A file that may not be read is no volume here. The open says so.
        let known = finder.chain.len();
        if let Ok(Some(volume)) = finder.take(numbers.name(numbers.number)) {
            if start(&volume)?.is_some() {
                return Ok(true);
            }
            finder.forget_last(known);
        }
    }
    Ok(false)
}

/// Whether the archive goes on after `volume` with a whole member, or with the
/// end of the archive: its last member is complete, and nothing ends it.
fn runs_on(volume: &dyn ReadSource, budget: &TraversalBudget) -> Result<bool, ArchiveError> {
    let mut walk = Walk::default();
    if let Some(Start { data_at, left }) = start(volume)? {
        walk.next = padded(left.unwrap_or(0))
            .and_then(|left| data_at.checked_add(left))
            .unwrap_or(u64::MAX);
    }
    Ok(walk.go_on(volume, budget).is_ok() && !walk.ended && walk.next == volume.len())
}

/// The names that the volume after `name`, the first one, can have.
fn next_names(name: &[u8]) -> Vec<Numbered> {
    let own = Numbered::parse(name).map(|own| Numbered {
        number: own.number + 1,
        ..own
    });
    own.into_iter().chain(second_names(name)).collect()
}

/// The volume before the one that is called `name`, and its name.
fn volume_before(
    selected: &Path,
    name: &[u8],
    sidecars: Option<&SidecarPolicy>,
    budget: &TraversalBudget,
) -> Result<Option<(OsString, PartSource)>, ArchiveError> {
    let Some(numbers) = Numbered::parse(name) else {
        return Ok(None);
    };
    for name in numbers.before() {
        let mut finder = Finder::new(selected, sidecars, budget)?;
        finder.select(selected)?;
        if let Some(volume) = finder.take(name.clone())? {
            return Ok(Some((name, volume)));
        }
    }
    Ok(None)
}

/// The name of the first volume of the set that the file `selected` belongs
/// to.
fn first_volume(
    selected: &Path,
    source: &dyn ReadSource,
    sidecars: Option<&SidecarPolicy>,
    budget: &TraversalBudget,
) -> Result<OsString, ArchiveError> {
    let mut name = selected.file_name().unwrap_or_default().to_owned();
    let mut continues = start(source)?.is_some();
    loop {
        budget.check()?;
        let bytes = name.as_encoded_bytes();
        match volume_before(selected, bytes, sidecars, budget)? {
            Some((before, volume)) if continues || runs_on(&volume, budget)? => {
                continues = start(&volume)?.is_some();
                name = before;
            }
            _ if !continues => return Ok(name),
            _ => {
                let Some(missing) =
                    Numbered::parse(bytes).and_then(|numbers| numbers.before().into_iter().next())
                else {
                    return Err(ArchiveError::Unsupported(
                        "this file is a later volume of a TAR archive, and its name has no number that leads to the first one".into(),
                    ));
                };
                return Err(Finder::new(selected, sidecars, budget)?.missing(missing));
            }
        }
    }
}

/// The volumes of the set that the file `selected` belongs to, joined, for one
/// that [`is_volume`] says is one. `None` when the archive ends in it, or the
/// file beside it does not go on with it.
pub(in crate::archive) fn open_set(
    selected: &Path,
    source: &dyn ReadSource,
    sidecars: Option<&SidecarPolicy>,
    budget: &TraversalBudget,
) -> Result<Option<VolumeSet>, ArchiveError> {
    let Some(name) = selected.file_name() else {
        return Ok(None);
    };
    let first = first_volume(selected, source, sidecars, budget)?;
    let later = first != name;
    let mut finder = Finder::new(selected, sidecars, budget)?;
    if !later {
        finder.select(selected)?;
    } else if finder.take(first.clone())?.is_none() {
        return Err(finder.missing(first));
    }
    let mut namings = next_names(first.as_encoded_bytes());
    let mut skips = vec![0];
    let mut walk = Walk::default();
    loop {
        let joined = JoinedSource::with_skips(Arc::clone(&finder.parts), &skips)?;
        walk.go_on(&joined, budget)?;
        let volumes = skips.len();
        if walk.ended {
            return Ok((volumes > 1).then_some(VolumeSet {
                source: joined,
                volumes,
            }));
        }
        let end = joined.len();
        let mut next = None;
        for numbers in &namings {
            let name = numbers.name(numbers.number);
            let known = finder.chain.len();
            let Some(volume) = finder.take(name.clone())? else {
                continue;
            };
            let left = walk.next.saturating_sub(end);
            let fits = match start(&volume)? {
                Some(Start {
                    data_at,
                    left: Some(bytes),
                }) => (padded(bytes) == Some(left)).then_some(data_at),
                Some(Start {
                    data_at,
                    left: None,
                }) => (left == 0).then_some(data_at),
                // A volume that starts with a whole member says nothing of
                // the set. It goes on with one that is known.
                None => (left == 0 && volumes > 1).then_some(0),
            };
            if let Some(data_at) = fits {
                next = Some((numbers.clone(), data_at));
                break;
            }
            if later || volumes > 1 {
                return Err(invalid(format!(
                    "the volume “{}” does not go on where the one before it ends",
                    name.to_string_lossy()
                )));
            }
            finder.forget_last(known);
        }
        let Some((numbers, data_at)) = next else {
            // One volume alone, or the last one lacks the end of the archive.
            if volumes == 1 && !later {
                return Ok(None);
            }
            return match namings.first() {
                Some(numbers) if walk.next > end => {
                    Err(finder.missing(numbers.name(numbers.number)))
                }
                _ => Ok(Some(VolumeSet {
                    source: joined,
                    volumes,
                })),
            };
        };
        namings = vec![Numbered {
            number: numbers.number + 1,
            ..numbers
        }];
        skips.push(data_at);
    }
}

impl Finder<'_> {
    /// Leave out the last file, which is no volume of the set.
    fn forget_last(&mut self, known: usize) {
        self.chain.truncate(known);
        if let Some(last) = self.parts.files().last() {
            self.parts.forget(last);
        }
    }
}
