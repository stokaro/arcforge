//! Go through the folders and publish each item. What is wrong with one item
//! or one folder is said there, and the others are read.
use super::super::claims::SYSTEM as SYSTEM_OWNER;
use super::super::filesystem::{self, Problem, apart};
use super::directory::{self, Child};
use super::record::{DATA, File, Form, INDEX, Stream};
use super::reparse::{self, Meaning};
use super::{
    ArchiveError, Claims, Index, Master, Packed, Piece, Shape, bad, le32, le64, number, text,
};
use crate::archive::wim::attribute_names;
use crate::archive::{EntryId, EntryKind, EntryLink, FormatDetail, ModifiedTime};
use std::collections::{HashMap, HashSet, VecDeque};

const ROOT: u64 = 5;
/// The records of the file system itself, which Windows hides.
const FIRST_USER: u64 = 16;

/// The longest file of Windows, 8 PiB.
const MAX_SIZE: u64 = 1 << 53;

const HIDDEN: u64 = 0x2;
const SYSTEM: u64 = 0x4;
const OFFLINE: u64 = 0x1000;
const ENCRYPTED: u64 = 0x4000;
const RECALL: u64 = 0x44_0000;

/// A folder whose names are to be read.
struct Folder {
    record: u64,
    path: String,
    entry: Option<EntryId>,
}

struct Walk<'a> {
    shape: &'a Shape,
    master: &'a mut Master,
    claims: Claims,
    queue: VecDeque<Folder>,
    folders: HashSet<u64>,
    /// The first name of each file, and why it is not read. Its other names
    /// are not read either then.
    files: HashMap<u64, (EntryId, Option<Problem>)>,
    /// Every entry with its record.
    items: Vec<(EntryId, u64)>,
    /// How many names are no UTF-16.
    odd: u64,
}

pub(super) fn list(
    ix: &mut Index<'_>,
    shape: &Shape,
    master: &mut Master,
    claims: Claims,
) -> Result<(), ArchiveError> {
    let mut walk = Walk {
        shape,
        master,
        claims,
        queue: VecDeque::from([Folder {
            record: ROOT,
            path: String::new(),
            entry: None,
        }]),
        folders: HashSet::from([ROOT]),
        files: HashMap::new(),
        items: Vec::new(),
        odd: 0,
    };
    walk.reserve(ix)?;
    while let Some(folder) = walk.queue.pop_front() {
        walk.folder(ix, &folder)?;
    }
    filesystem::note_names(ix, walk.odd, "UTF-16");
    walk.claims.mark(ix, &walk.items, ROOT, "clusters")
}

/// What is known about the contents of an item.
struct Contents {
    kind: EntryKind,
    pieces: Vec<Piece>,
    link: Option<EntryLink>,
    /// The type bits of a special file, which NTFS itself does not have.
    mode: Option<u32>,
    details: Vec<FormatDetail>,
    warnings: Vec<String>,
    problem: Option<Problem>,
}

impl Contents {
    fn new(kind: EntryKind, pieces: Vec<Piece>) -> Self {
        Self {
            kind,
            pieces,
            link: None,
            mode: None,
            details: Vec::new(),
            warnings: Vec::new(),
            problem: None,
        }
    }

    fn unread(kind: EntryKind, problem: Problem, size: Option<u64>) -> Self {
        Self {
            problem: Some(problem.clone()),
            ..Self::new(kind, vec![problem.piece(size)])
        }
    }

    /// A special file with the type bits `mode`, called `what`.
    fn special(mode: u32, what: &str) -> Self {
        let mut special = Self::new(EntryKind::Special, Vec::new());
        special.mode = Some(mode);
        special
            .warnings
            .push(format!("{what}. Extraction leaves it out."));
        special
    }

    fn link(target: String, directory: Option<bool>, junction: bool) -> Self {
        Self {
            link: Some(EntryLink::Symbolic {
                target: Some(target.clone()),
                directory,
                junction,
            }),
            ..Self::new(EntryKind::Symlink, vec![Piece::Ready(target.into_bytes())])
        }
    }
}

impl Walk<'_> {
    fn folder(&mut self, ix: &mut Index<'_>, folder: &Folder) -> Result<(), ArchiveError> {
        let file = File::read(ix, self.shape, self.master, folder.record);
        let found = file.and_then(|file| directory::read(ix, self.shape, &file));
        let (children, damage) = match found {
            Ok(found) => found,
            // Without the top folder there is nothing to show.
            Err(error) if folder.entry.is_none() => return Err(error),
            Err(error) => (Vec::new(), Some(error)),
        };
        let mut long = 0;
        for child in children {
            if !self.item(ix, folder, child)? {
                long += 1;
            }
        }
        if let Some(error) = damage {
            let reason = Problem::of(error)?.reason;
            let reason = reason.trim_start_matches("Damaged: ").trim_end_matches('.');
            let name = if folder.path.is_empty() {
                "The top folder of the volume".to_owned()
            } else {
                format!("The folder “{}”", folder.path)
            };
            ix.damaged(format!(
                "{name} is damaged, and names in it can be missing: {reason}."
            ));
            if let Some(id) = folder.entry {
                ix.row_mut(id).warnings.push(format!(
                    "The folder is damaged, and names in it can be missing: {reason}."
                ));
            }
        }
        if long > 0
            && let Some(id) = folder.entry
        {
            ix.not_read(id, format!(
                "{long} items in this folder are not listed, because their paths are longer than 4095 bytes."
            ), false)?;
        }
        Ok(())
    }

    /// Publish one name. `false` if its path is too long for the list.
    fn item(
        &mut self,
        ix: &mut Index<'_>,
        folder: &Folder,
        child: Child,
    ) -> Result<bool, ArchiveError> {
        let id = number(child.reference);
        if folder.record == ROOT && id < FIRST_USER {
            return Ok(true);
        }
        ix.check_count(1)?;
        let name = text(&child.name);
        // A unit that is no text is shown as “�”, which a name can have too.
        let whole = name
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .eq(child.name.iter().copied());
        let (name, valid) = filesystem::component(name.as_bytes());
        let path = match filesystem::unix_path(&folder.path, &name) {
            Ok(path) => path,
            Err(ArchiveError::Unsupported(_)) => return Ok(false),
            Err(error) => return Err(error),
        };
        let file = if self.folders.contains(&id) {
            Err(bad("the same folder is in another place as well"))
        } else if id < FIRST_USER {
            Err(bad("it names a record of the file system itself"))
        } else {
            File::read(ix, self.shape, self.master, id).and_then(|file| {
                if file.reference != child.reference {
                    return Err(bad("its file record now belongs to another file"));
                }
                Ok(file)
            })
        };
        let entry = match apart(file)? {
            Ok(file) => self.publish(ix, path, folder, &child, &file)?,
            Err(problem) => {
                let details = vec![FormatDetail::new("MFT record", id.to_string())];
                let entry = ix.add(path, &child.name, 0, vec![problem.piece(None)], details)?;
                if child.folder {
                    let row = ix.row_mut(entry);
                    row.kind = EntryKind::Directory;
                    row.is_directory = true;
                }
                entry
            }
        };
        self.odd += u64::from(!valid || !whole);
        ix.retain(2 * size_of::<(EntryId, u64)>() as u64)?;
        self.items.push((entry, id));
        Ok(true)
    }

    fn publish(
        &mut self,
        ix: &mut Index<'_>,
        path: String,
        folder: &Folder,
        child: &Child,
        file: &File,
    ) -> Result<EntryId, ArchiveError> {
        let id = number(child.reference);
        let info = file.values(0x10).next().filter(|info| info.len() >= 36);
        let flags = info.map_or(0, |info| le32(info, 32));
        let first = self.files.get(&id).cloned();
        if first.is_none() {
            self.claim(ix, file, id, id | STREAM)?;
        }
        let contents = match &first {
            Some((_, Some(problem))) => Err(problem.clone()),
            _ => apart(self.contents(ix, file, flags))?,
        };
        let mut found = match contents {
            Ok(found) => found,
            Err(problem) => {
                let kind = if file.directory {
                    EntryKind::Directory
                } else {
                    EntryKind::File
                };
                let size = file.length("").filter(|size| *size <= MAX_SIZE);
                Contents::unread(kind, problem, size)
            }
        };
        let mut details = vec![
            FormatDetail::new("MFT record", id.to_string()),
            FormatDetail::new("Sequence number", (child.reference >> 48).to_string()),
            FormatDetail::new("Attributes", attribute_names(flags as u32)),
        ];
        // A short name goes with the long name of the same folder. Another
        // name of the file there has none.
        let paired = child.form == directory::LONG;
        let mut names = 0;
        let mut known = false;
        let mut short = None;
        for key in file.values(0x30) {
            let Ok((name, form)) = directory::name(key) else {
                continue;
            };
            let here = number(le64(key, 0)) == folder.record;
            known |= here && name == child.name;
            if form == directory::SHORT {
                short = short.or((here && paired).then(|| text(name)));
            } else {
                names += 1;
            }
        }
        if let Some(short) = short {
            details.push(FormatDetail::new("Short name", short));
        }
        let time = |at| {
            let time = info.map_or(0, |info| le64(info, at));
            ModifiedTime {
                utc_seconds: (time != 0).then(|| (time / 10_000_000) as i64 - 11_644_473_600),
                dos_seconds: None,
            }
        };
        if let Some(created) = time(0).in_zone(&jiff::tz::TimeZone::UTC) {
            details.push(FormatDetail::new("Created", format!("{created} UTC")));
        }
        if names > 1 {
            details.push(FormatDetail::new(
                "Hard links",
                format!("{names} names of this file on the volume"),
            ));
        }
        let streams = file.streams();
        if !streams.is_empty() {
            let left = streams.iter().filter(|(name, _)| name != WOF).count();
            if left > 0 {
                found.warnings.push(format!(
                    "{left} alternate data {} left out by extraction.",
                    if left == 1 {
                        "stream is"
                    } else {
                        "streams are"
                    }
                ));
            }
            let shown = streams
                .into_iter()
                .map(|(name, size)| format!("{name}, {size} bytes"));
            details.push(FormatDetail::list(
                "Alternate data streams",
                shown.collect(),
            ));
        }
        details.extend(found.details);
        let kind = found.kind;
        let entry = ix.add(
            path.clone(),
            &child.name,
            self.master.place(self.shape, id),
            found.pieces,
            details,
        )?;
        let row = ix.row_mut(entry);
        row.kind = kind;
        row.is_directory = kind == EntryKind::Directory;
        row.modified_time = time(8);
        row.modified = row.modified_time.in_zone(&jiff::tz::TimeZone::UTC);
        row.link = found.link;
        row.unix_mode = found.mode;
        row.warnings.extend(found.warnings);
        if info.is_none() {
            row.warnings
                .push("Its times and attributes are damaged.".into());
        }
        if !known {
            row.warnings
                .push("The record of the file does not have this name.".into());
        }
        if kind == EntryKind::Directory {
            ix.retain((size_of::<Folder>() + path.len() + 32) as u64)?;
            self.folders.insert(id);
            self.queue.push_back(Folder {
                record: id,
                path,
                entry: Some(entry),
            });
        } else if let Some((source, _)) = first {
            if kind == EntryKind::File {
                row.link = Some(EntryLink::HardLink { source });
            }
        } else {
            ix.retain(64)?;
            self.files.insert(id, (entry, found.problem));
        }
        Ok(entry)
    }

    /// What the item is, and its data.
    fn contents(
        &mut self,
        ix: &mut Index<'_>,
        file: &File,
        flags: u64,
    ) -> Result<Contents, ArchiveError> {
        let meaning = match file.stream(ix, self.shape, 0xc0, "")? {
            Some(value) => Some(reparse::meaning(&value.bytes(
                ix,
                self.shape,
                reparse::MOST,
            )?)),
            None => None,
        };
        if file.directory {
            return Ok(folder(meaning));
        }
        let size = file.length("");
        if size.is_some_and(|size| size > MAX_SIZE) {
            return Err(bad("its size is more than a file can have"));
        }
        let (mut details, mut system, mut cloud) = (Vec::new(), None, false);
        match meaning {
            None => {}
            Some(Meaning::Link { target, junction }) => {
                return Ok(Contents::link(target, Some(false), junction));
            }
            Some(Meaning::Unread(problem)) => {
                return Ok(Contents::unread(EntryKind::File, problem, size));
            }
            Some(Meaning::Special(mode, what)) => return Ok(Contents::special(mode, what)),
            Some(Meaning::Plain(what)) => {
                details.push(FormatDetail::new("Reparse point", what));
            }
            Some(Meaning::System(how)) => system = Some(how),
            Some(Meaning::Cloud) => cloud = true,
        }
        let form = file.form(if system.is_some() { WOF } else { "" });
        if form.encrypted || flags & ENCRYPTED != 0 {
            return Ok(Contents::unread(
                EntryKind::File,
                Problem::unsupported(
                    "Encrypted by the Encrypting File System (EFS), whose key the volume does not hold.",
                ),
                size,
            ));
        }
        let size = size.ok_or_else(|| bad("the file has no data attribute"))?;
        if let Some(how) = system {
            let stream = file
                .stream(ix, self.shape, DATA, WOF)?
                .ok_or_else(|| bad("the stream with its compressed data is missing"))?;
            stream.present(self.shape)?;
            if let Stream::Inline(bytes) = &stream {
                ix.retain(bytes.len() as u64)?;
            }
            let packed = Packed::system(how, stream, size);
            return Ok(Contents::new(
                EntryKind::File,
                vec![Piece::Ntfs(Box::new(packed))],
            ));
        }
        let data = file.stream(ix, self.shape, DATA, "");
        if cloud {
            let reason = if flags & (OFFLINE | RECALL) != 0 {
                Some("A file of a cloud store. Its data is not on the volume.")
            } else if matches!(&data, Ok(Some(Stream::Mapped(runs))) if runs.has_gaps(form.compression == 1))
            {
                Some(
                    "A file of a cloud store. The volume has no data for a part of it: this part is in the cloud, or it is only zeros. The volume does not say which.",
                )
            } else {
                None
            };
            if let Some(reason) = reason {
                let problem = Problem::unsupported(reason);
                return Ok(Contents::unread(EntryKind::File, problem, Some(size)));
            }
            details.push(FormatDetail::new(
                "Reparse point",
                "File of a cloud store, with all of its data on the volume".into(),
            ));
        }
        let data = data?.ok_or_else(|| bad("the file has no data attribute"))?;
        // Windows gives every file of its own a name of another form.
        let unix = file
            .values(0x30)
            .filter_map(|key| directory::name(key).ok())
            .all(|(_, form)| form == 0);
        if flags & (SYSTEM | HIDDEN) == SYSTEM && unix && size < 2 {
            return Ok(if size == 0 {
                Contents::special(0o010_000, "FIFO of a Unix system")
            } else {
                Contents::special(0o140_000, "Socket of a Unix system")
            });
        }
        if flags & SYSTEM != 0 && form.compression == 0 && (10..=MAX_INTERIX).contains(&size) {
            let special = match &data {
                Stream::Inline(bytes) => interix(bytes),
                Stream::Mapped(runs) if runs.has_holes() || runs.valid < size => None,
                Stream::Mapped(runs) => interix(&runs.read(ix, self.shape, 0, size)?),
            };
            if let Some(special) = special {
                return Ok(special);
            }
        }
        let pieces = pieces(ix, self.shape, data, form)?;
        Ok(Contents {
            details,
            ..Contents::new(EntryKind::File, pieces)
        })
    }

    /// The clusters of a file or folder belong to it alone, also when it is not
    /// read. Those of something else than its data or its names go to
    /// another owner.
    fn claim(
        &mut self,
        ix: &mut Index<'_>,
        file: &File,
        owner: u64,
        others: u64,
    ) -> Result<(), ArchiveError> {
        for (kind, name) in file.mapped() {
            let own = match kind {
                DATA => name.is_empty() || name == WOF,
                _ => kind == INDEX && name == "$I30",
            };
            // What is wrong with a map is said when it is read.
            if let Ok(Some(Stream::Mapped(runs))) = apart(file.stream(ix, self.shape, kind, &name))?
            {
                let owner = if own { owner } else { others };
                runs.claim(ix, self.shape, &mut self.claims, owner)?;
            }
        }
        Ok(())
    }

    /// Give the clusters of the hidden files to the file system. A file with
    /// one of them is damaged. The top folder is among them, and in the list.
    fn reserve(&mut self, ix: &mut Index<'_>) -> Result<(), ArchiveError> {
        let mut seen = HashSet::new();
        let mut rest: Vec<u64> = (1..FIRST_USER).collect();
        while let Some(id) = rest.pop() {
            if !seen.insert(id) {
                continue;
            }
            ix.retain(48)?;
            let Ok(file) = apart(File::read(ix, self.shape, self.master, id))? else {
                continue;
            };
            // A file that was deleted while a program had it open goes to a
            // hidden folder, and can have a name elsewhere as well.
            let names = file
                .values(0x30)
                .filter_map(|key| directory::name(key).ok());
            if id >= FIRST_USER && names.filter(|(_, form)| *form != directory::SHORT).count() > 1 {
                continue;
            }
            let owner = if id == ROOT { ROOT } else { SYSTEM_OWNER };
            self.claim(ix, &file, owner, SYSTEM_OWNER)?;
            // The folder $Extend has more of them, and folders.
            if file.directory
                && id != ROOT
                && let Ok((children, _)) = apart(directory::read(ix, self.shape, &file))?
            {
                rest.extend(children.iter().map(|child| number(child.reference)));
            }
        }
        Ok(())
    }
}

/// Marks the owner of an alternate stream or another attribute. The file itself
/// can be read when something else has the clusters of one.
const STREAM: u64 = 1 << 62;

/// The stream that holds the data of a file that Windows compressed.
const WOF: &str = "WofCompressedData";

fn folder(meaning: Option<Meaning>) -> Contents {
    let mut plain = Contents::new(EntryKind::Directory, Vec::new());
    match meaning {
        Some(Meaning::Link { target, junction }) => {
            return Contents::link(target, Some(true), junction);
        }
        Some(Meaning::Cloud) => plain.details.push(FormatDetail::new(
            "Reparse point",
            "Folder of a cloud store".into(),
        )),
        Some(Meaning::Unread(problem)) => plain.warnings.push(format!(
            "{} Extraction makes a plain folder.",
            problem.reason
        )),
        Some(_) => plain.warnings.push(
            "The folder has a reparse point of a file. Extraction makes a plain folder.".into(),
        ),
        None => {}
    }
    plain
}

fn pieces(
    ix: &mut Index<'_>,
    shape: &Shape,
    data: Stream,
    form: Form,
) -> Result<Vec<Piece>, ArchiveError> {
    data.present(shape)?;
    match data {
        Stream::Inline(bytes) => Ok(vec![Piece::Ready(bytes)]),
        Stream::Mapped(runs) if form.compression == 0 => runs.pieces(ix, shape),
        Stream::Mapped(runs) if form.compression == 1 => {
            Ok(vec![Piece::Ntfs(Box::new(Packed::lznt1(runs)?))])
        }
        Stream::Mapped(_) => Err(ArchiveError::Unsupported(format!(
            "NTFS compressed the file with method {}, which ArcForge does not know.",
            form.compression
        ))),
    }
}

/// The signature of a link and the longest target of a Unix system.
const MAX_INTERIX: u64 = 8 + 2 * 4096;

/// The links and devices that Interix (Services for UNIX) and ntfs-3g write: a
/// system file that starts with a signature. Their FIFOs are empty, and their
/// sockets have one byte.
fn interix(data: &[u8]) -> Option<Contents> {
    if let Some(target) = data.strip_prefix(b"IntxLNK\x01") {
        let target = text(target);
        return (!target.is_empty()).then(|| Contents::link(target, None, false));
    }
    let (mode, what) = match data.get(..8)? {
        b"IntxCHR\0" => (0o020_000, "Character device of a Unix system"),
        b"IntxBLK\0" => (0o060_000, "Block device of a Unix system"),
        _ => return None,
    };
    if data.len() != 24 {
        return None;
    }
    let mut special = Contents::special(mode, what);
    special.details.push(FormatDetail::new(
        "Device",
        format!("{}, {}", le64(data, 8), le64(data, 16)),
    ));
    Some(special)
}
