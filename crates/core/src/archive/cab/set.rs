//! A cabinet set: the cabinets in order, the folders that run across them,
//! and every file once.
//!
//! A folder that goes on in the next cabinet is listed in each cabinet it
//! spans, and its files with it: Windows' makecab lists every file of such
//! a folder in every cabinet it is in, marked as continued. A data block
//! can be cut across cabinets too; its parts before the last decode to
//! nothing. Both are joined here, and a file is listed once, where it first
//! appears.

use std::collections::HashSet;
use std::sync::Arc;

use super::super::source::{
    FileKey, PartFile, Parts, SidecarAccess, SidecarKind, SidecarReference,
};
use super::super::{ArchiveError, CancellationToken};
use super::bytes::part_cabinet;
use super::format::{
    BLOCK_SIZE, BOTH, Cabinet, FROM_PREVIOUS, FileRecord, MAX_PACKED, Method, Piece, TO_NEXT,
};

/// A data block of a folder: the parts it is stored in, which are
/// consecutive in [`Folder::pieces`], and where its data is decoded.
#[derive(Clone, Copy, Debug)]
pub(in crate::archive) struct Block {
    pub first: usize,
    pub count: usize,
    /// Where the block's data starts in the folder's decoded data.
    pub start: u64,
    pub size: u16,
}

/// A part of a block and the cabinet that stores it.
#[derive(Clone, Copy, Debug)]
pub(in crate::archive) struct SetPiece {
    pub cabinet: usize,
    pub piece: Piece,
}

/// A folder of the set: one run of data, compressed with one method,
/// which may span several cabinets.
#[derive(Clone, Debug)]
pub(in crate::archive) struct Folder {
    pub method: Method,
    /// The cabinets the folder is in, and its place among each one's
    /// folders.
    pub spans: Vec<(usize, usize)>,
    pub pieces: Vec<SetPiece>,
    pub blocks: Vec<Block>,
    /// The bytes the complete blocks decode to.
    pub size: u64,
    /// The folder starts in a cabinet before the first one that is open.
    pub starts_before: Option<String>,
    /// Why nothing after `size` can be read: damage, or the rest of the
    /// folder is in a cabinet after the last one that is open.
    pub end: Option<String>,
    /// A block whose parts were joined but whose last part is not here.
    open_block: Option<(usize, usize)>,
}

impl Folder {
    fn new(method: Method) -> Self {
        Self {
            method,
            spans: Vec::new(),
            pieces: Vec::new(),
            blocks: Vec::new(),
            size: 0,
            starts_before: None,
            end: None,
            open_block: None,
        }
    }

    /// Add the blocks of `cabinet`'s folder `index`.
    fn append(&mut self, cabinet: usize, index: usize, cabinets: &[Cabinet]) {
        self.spans.push((cabinet, index));
        if self.end.is_some() {
            return;
        }
        let record = &cabinets[cabinet].folders[index];
        let name = cabinets[cabinet].name();
        for piece in &record.pieces {
            let (first, packed) = self.open_block.take().unwrap_or((self.pieces.len(), 0));
            self.pieces.push(SetPiece {
                cabinet,
                piece: *piece,
            });
            let packed = packed + usize::from(piece.packed);
            if packed > MAX_PACKED {
                self.end = Some(format!(
                    "a block of the folder continued in “{name}” takes {packed} bytes, more than a block holds"
                ));
                return;
            }
            if piece.size == 0 {
                self.open_block = Some((first, packed));
                continue;
            }
            if self.method == Method::Stored && packed != usize::from(piece.size) {
                self.end = Some(format!(
                    "a stored block of the folder in “{name}” holds {packed} bytes and declares {}",
                    piece.size
                ));
                return;
            }
            self.blocks.push(Block {
                first,
                count: self.pieces.len() - first,
                start: self.size,
                size: piece.size,
            });
            self.size += u64::from(piece.size);
        }
        if let Some(damage) = &record.damage {
            self.end = Some(format!("“{name}” is damaged: {damage}"));
        }
    }
}

/// A file of the set, listed once.
#[derive(Clone, Debug)]
pub(in crate::archive) struct SetFile {
    /// The cabinet the file is listed in first.
    pub cabinet: usize,
    pub record: FileRecord,
    pub folder: usize,
    /// Why the file's data cannot be read.
    pub problem: Option<String>,
}

impl SetFile {
    pub(in crate::archive) fn end(&self) -> u64 {
        u64::from(self.record.offset) + u64::from(self.record.size)
    }
}

/// The cabinets of a set, or one cabinet, and the folders and files they
/// hold together.
#[derive(Debug)]
pub(in crate::archive) struct CabinetSet {
    pub cabinets: Vec<Cabinet>,
    pub folders: Vec<Folder>,
    pub files: Vec<SetFile>,
}

/// Whether `previous`'s last folder goes on as `next`'s first.
fn joins(previous: &Cabinet, next: &Cabinet) -> bool {
    if previous.header.next.is_none() || previous.folders.is_empty() || next.folders.is_empty() {
        return false;
    }
    previous.folders.last().is_some_and(|folder| folder.split)
        || previous
            .files
            .iter()
            .any(|file| matches!(file.folder, TO_NEXT | BOTH))
        || next
            .files
            .iter()
            .any(|file| matches!(file.folder, FROM_PREVIOUS | BOTH))
}

/// Why `next` does not continue `previous`, when it does not: the folder
/// that goes on must keep its method, and the files that `previous` says go
/// on must be listed in `next`.
fn continuation_problem(previous: &Cabinet, next: &Cabinet) -> Option<String> {
    if !joins(previous, next) {
        return previous
            .folders
            .last()
            .is_some_and(|folder| folder.split)
            .then(|| {
                format!(
                    "“{}” has no folder to continue the block cut at the end of “{}”",
                    next.name(),
                    previous.name()
                )
            });
    }
    let (began, goes_on) = (
        previous.folders.last()?.method,
        next.folders.first()?.method,
    );
    if began != goes_on {
        return Some(format!(
            "“{}” continues a folder of “{}” with {}, and the folder began with {}",
            next.name(),
            previous.name(),
            goes_on.label(),
            began.label()
        ));
    }
    let continuing: HashSet<(u32, u32, &[u8])> = next
        .files
        .iter()
        .filter(|file| matches!(file.folder, FROM_PREVIOUS | BOTH))
        .map(|file| (file.offset, file.size, file.name.as_slice()))
        .collect();
    previous
        .files
        .iter()
        .filter(|file| matches!(file.folder, TO_NEXT | BOTH))
        .find(|file| !continuing.contains(&(file.offset, file.size, file.name.as_slice())))
        .map(|file| {
            format!(
                "“{}” does not list “{}”, which “{}” says goes on in it",
                next.name(),
                String::from_utf8_lossy(&file.name),
                previous.name()
            )
        })
}

impl CabinetSet {
    /// Join `cabinets`, which are a whole set in order or one cabinet
    /// opened alone. `cancel` is checked between files.
    pub(in crate::archive) fn join(
        cabinets: Vec<Cabinet>,
        cancel: &dyn Fn() -> Result<(), ArchiveError>,
    ) -> Result<Self, ArchiveError> {
        let mut folders: Vec<Folder> = Vec::new();
        // The set folder of each cabinet's folders.
        let mut places: Vec<Vec<usize>> = Vec::with_capacity(cabinets.len());
        for (index, cabinet) in cabinets.iter().enumerate() {
            let mut local = Vec::with_capacity(cabinet.folders.len());
            for (place, record) in cabinet.folders.iter().enumerate() {
                let continued = place == 0
                    && index > 0
                    && joins(&cabinets[index - 1], cabinet)
                    && places[index - 1].last().is_some();
                let id = if continued {
                    let id = *places[index - 1].last().expect("checked above");
                    let folder = &mut folders[id];
                    if folder.method != record.method && folder.end.is_none() {
                        folder.end = Some(format!(
                            "“{}” continues the folder with {}, and it began with {}",
                            cabinet.name(),
                            record.method.label(),
                            folder.method.label()
                        ));
                    }
                    folder.append(index, place, &cabinets);
                    id
                } else {
                    let mut folder = Folder::new(record.method);
                    if index == 0 && place == 0 {
                        folder.starts_before =
                            cabinet.header.previous.as_ref().and_then(|previous| {
                                cabinet
                                    .files
                                    .iter()
                                    .any(|file| matches!(file.folder, FROM_PREVIOUS | BOTH))
                                    .then(|| previous.name())
                            });
                    }
                    folder.append(index, place, &cabinets);
                    folders.push(folder);
                    folders.len() - 1
                };
                local.push(id);
            }
            // A block cut at the end of a cabinet must go on in the next.
            if let Some(&last) = local.last() {
                let goes_on = cabinets
                    .get(index + 1)
                    .is_some_and(|next| joins(cabinet, next));
                let folder = &mut folders[last];
                if folder.open_block.is_some() && !goes_on && folder.end.is_none() {
                    folder.end = Some(match &cabinet.header.next {
                        Some(next) if index + 1 == cabinets.len() => {
                            format!("the rest of the folder is in “{}”", next.name())
                        }
                        _ => format!(
                            "a block of the folder is cut at the end of “{}” and does not go on",
                            cabinet.name()
                        ),
                    });
                }
                if index + 1 == cabinets.len() && folder.end.is_none() {
                    let continued = cabinet
                        .files
                        .iter()
                        .any(|file| matches!(file.folder, TO_NEXT | BOTH));
                    if let (Some(next), true) = (&cabinet.header.next, continued) {
                        folder.end =
                            Some(format!("the rest of the folder is in “{}”", next.name()));
                    }
                }
            }
            places.push(local);
        }
        let mut files = Vec::new();
        let mut seen = HashSet::new();
        for (index, cabinet) in cabinets.iter().enumerate() {
            let local = &places[index];
            for (count, record) in cabinet.files.iter().enumerate() {
                if count % 1024 == 0 {
                    cancel()?;
                }
                let place = match record.folder {
                    FROM_PREVIOUS | BOTH => 0,
                    TO_NEXT => local.len() - 1,
                    place => usize::from(place),
                };
                let folder = local[place];
                if !seen.insert((folder, record.offset, record.size, record.name.clone())) {
                    continue;
                }
                let set_folder = &folders[folder];
                let end = u64::from(record.offset) + u64::from(record.size);
                let problem = if let Some(reason) = set_folder.method.unsupported() {
                    Some(reason)
                } else if let Some(before) = &set_folder.starts_before {
                    Some(format!(
                        "its folder starts in “{before}”, the cabinet before this one, which is not open with it"
                    ))
                } else if end > set_folder.size {
                    Some(set_folder.end.clone().unwrap_or_else(|| {
                        format!(
                            "the file ends at byte {end} of its folder, which holds {} bytes",
                            set_folder.size
                        )
                    }))
                } else {
                    None
                };
                files.push(SetFile {
                    cabinet: index,
                    record: record.clone(),
                    folder,
                    problem,
                });
            }
        }
        Ok(Self {
            cabinets,
            folders,
            files,
        })
    }

    /// Fail with `SourceChanged` once a cabinet is no longer the one that
    /// was opened.
    pub(in crate::archive) fn check_unchanged(&self) -> Result<(), ArchiveError> {
        for cabinet in &self.cabinets {
            cabinet.file.check_unchanged()?;
        }
        Ok(())
    }

    /// Blocks of every folder, and those that record a checksum.
    pub(in crate::archive) fn block_counts(&self) -> (u64, u64) {
        let mut blocks = 0;
        let mut checked = 0;
        for folder in &self.folders {
            for piece in &folder.pieces {
                blocks += 1;
                if piece.piece.checksum != 0 {
                    checked += 1;
                }
            }
        }
        (blocks, checked)
    }

    /// The memory reading `folder` takes: its decoder's window, a block
    /// as stored and a block decoded.
    pub(in crate::archive) fn decoder_memory(&self, folder: usize) -> u64 {
        self.folders[folder].method.window() + 2 * BLOCK_SIZE as u64 + MAX_PACKED as u64
    }
}

/// What the open of a set needs besides the cabinets.
pub(super) struct SetOpening<'a> {
    pub parts: &'a Arc<Parts>,
    pub access: &'a SidecarAccess,
    pub cancel: &'a CancellationToken,
    /// Called with each cabinet read, to count its records.
    pub charge: &'a dyn Fn(&Cabinet) -> Result<(), ArchiveError>,
}

/// `error` about a cabinet, or, when the user chose its file, the refusal
/// of that choice, which offers Choose File… again.
fn refuse_chosen(file: &PartFile, error: ArchiveError) -> ArchiveError {
    match &error {
        ArchiveError::InvalidArchive(problem) => file
            .refused_choice(&format!("is not the cabinet this set needs: {problem}"))
            .unwrap_or(error),
        _ => error,
    }
}

/// Which way the walk goes.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Direction {
    Previous,
    Next,
}

/// Read the cabinet `name` that comes before or after `known`.
fn neighbor(
    known: &Cabinet,
    direction: Direction,
    chain: &mut Vec<FileKey>,
    opening: &SetOpening<'_>,
) -> Result<Cabinet, ArchiveError> {
    let link = match direction {
        Direction::Previous => known.header.previous.as_ref(),
        Direction::Next => known.header.next.as_ref(),
    }
    .expect("the caller follows a link");
    let name = link.name();
    opening.cancel.check()?;
    opening.access.budget.check()?;
    let file = opening.parts.resolve(
        SidecarKind::Cabinet,
        SidecarReference::Stored(name.clone()),
        chain,
        &opening.access.budget,
    )?;
    let in_cabinet = |problem: String| {
        refuse_chosen(
            &file,
            ArchiveError::InvalidArchive(format!("the cabinet “{name}” {problem}")),
        )
    };
    let cancel = || opening.cancel.check();
    let cabinet = match Cabinet::read(part_cabinet(Arc::clone(&file), &name), &cancel) {
        Ok(cabinet) => cabinet,
        Err(ArchiveError::InvalidArchive(problem)) => {
            return Err(in_cabinet(format!("cannot be read: {problem}")));
        }
        Err(error) => return Err(error),
    };
    let (header, expected) = (&cabinet.header, &known.header);
    if header.set_id != expected.set_id {
        return Err(in_cabinet(format!(
            "belongs to another set: its set ID is {}, and “{}” has {}",
            header.set_id,
            known.name(),
            expected.set_id
        )));
    }
    // makecab records as the previous cabinet the one where the folder that
    // goes on began, which may be several cabinets before; the walk forward
    // reads the ones between.
    let (order, linked) = match direction {
        Direction::Previous => (header.index < expected.index, header.next.is_some()),
        Direction::Next => (
            expected.index.checked_add(1) == Some(header.index),
            header.previous.is_some(),
        ),
    };
    if !order {
        return Err(in_cabinet(format!(
            "is cabinet {} of its set, and “{}”, cabinet {}, names it as the one {}",
            u32::from(header.index) + 1,
            known.name(),
            u32::from(expected.index) + 1,
            match direction {
                Direction::Previous => "before it",
                Direction::Next => "after it",
            }
        )));
    }
    if !linked {
        return Err(in_cabinet(format!(
            "does not name “{}” as the cabinet {} it",
            known.name(),
            match direction {
                Direction::Previous => "after",
                Direction::Next => "before",
            }
        )));
    }
    if direction == Direction::Next
        && let Some(problem) = continuation_problem(known, &cabinet)
    {
        return Err(refuse_chosen(&file, ArchiveError::InvalidArchive(problem)));
    }
    (opening.charge)(&cabinet)?;
    chain.push(file.key());
    Ok(cabinet)
}

/// Every cabinet of the set `selected` belongs to, in order. The walk
/// goes back to the first cabinet through the names each records of an
/// earlier one, then forward through the names each records of the next,
/// taking a cabinet it has read already as it is.
pub(super) fn walk(
    selected: Cabinet,
    opening: &SetOpening<'_>,
) -> Result<Vec<Cabinet>, ArchiveError> {
    let mut chain = vec![opening.access.selected];
    // From the selected cabinet back; the last is the first of the set.
    let mut known = vec![selected];
    while let Some(first) = known.last()
        && first.header.previous.is_some()
    {
        let cabinet = neighbor(first, Direction::Previous, &mut chain, opening)?;
        known.push(cabinet);
    }
    let mut cabinets = vec![known.pop().expect("the selected cabinet at least")];
    while let Some(last) = cabinets.last()
        && last.header.next.is_some()
    {
        let follows = known
            .last()
            .is_some_and(|read| last.header.index.checked_add(1) == Some(read.header.index));
        let cabinet = if follows {
            let read = known.pop().expect("checked above");
            if read.header.previous.is_none() {
                return Err(ArchiveError::InvalidArchive(format!(
                    "the cabinet “{}” does not name “{}” as the cabinet before it",
                    read.name(),
                    last.name()
                )));
            }
            if let Some(problem) = continuation_problem(last, &read) {
                return Err(ArchiveError::InvalidArchive(problem));
            }
            read
        } else {
            neighbor(last, Direction::Next, &mut chain, opening)?
        };
        cabinets.push(cabinet);
    }
    if let Some(left) = known.last() {
        return Err(ArchiveError::InvalidArchive(format!(
            "the cabinet “{}” is cabinet {} of its set, and the cabinets before it do not lead to it",
            left.name(),
            u32::from(left.header.index) + 1
        )));
    }
    Ok(cabinets)
}
