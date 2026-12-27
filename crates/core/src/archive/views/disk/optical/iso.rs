//! ISO 9660 with Joliet, the ISO 9660:1999 descriptor, Rock Ridge and
//! zisofs. The volume descriptors select one directory tree; nothing
//! merges names from different trees. What is wrong with one item is said
//! there, and the others are read.
mod disc;
use super::super::super::index::{Index, Piece, Span, bad, le16, le32, le64};
use super::super::filesystem::{self, Problem, apart};
use super::super::packed::Block;
use super::rock::{self, Rock};
use super::sessions::{Sessions, track_start};
use super::twins::{LOST, MOST, Twins};
use super::{Item, Kind, LINK_LIMIT, SECTOR};
use crate::archive::views::names::{Shape, first_guess};
use crate::archive::{ArchiveError, EntryId, FormatDetail};
use disc::Disc;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

/// How many files that can be cut a warning names.
const NAMED: usize = 8;
/// A volume descriptor set longer than this is not an optical image.
const DESCRIPTORS: u64 = 64;
const ZISOFS: &[u8; 8] = b"\x37\xe4\x53\x96\xc9\xdb\xd6\x07";
const ZISOFS2: &[u8; 8] = b"\xef\x22\x55\xa1\xbc\x1b\x95\xa0";
/// How many sectors are searched for the top folder of a session that was
/// made for another place of a disc.
const SEARCHED: u64 = 4096;

#[derive(Clone, Copy, PartialEq)]
enum Names {
    Plain,
    Revised,
    Joliet,
    RockRidge,
}

struct Tree {
    /// The record of the top folder.
    root: Vec<u8>,
    volume: Vec<u8>,
    names: Names,
}

/// The volume descriptors.
struct Descriptors {
    primary: Vec<u8>,
    joliet: Option<Vec<u8>>,
    revised: Option<Vec<u8>>,
    torito: bool,
    terminated: bool,
    sessions: Sessions,
}

impl Descriptors {
    /// The ones of the last session, which has the files of the others as well.
    fn read(ix: &mut Index<'_>, whole: Span) -> Result<Self, ArchiveError> {
        let sessions = Sessions::find(ix, whole)?;
        let mut primary = None;
        let mut found = Self {
            primary: Vec::new(),
            joliet: None,
            revised: None,
            torito: false,
            terminated: false,
            sessions,
        };
        let start = found.sessions.last() + super::FIRST;
        for i in 0..DESCRIPTORS {
            let Ok(place) = whole.part((start + i) * SECTOR, SECTOR) else {
                break;
            };
            let d = ix.read(place)?;
            if &d[1..6] != b"CD001" {
                break;
            }
            match (d[0], d[6]) {
                (0, _) => found.torito |= d[7..30] == *b"EL TORITO SPECIFICATION",
                (1, 1) if primary.is_none() => primary = Some(d),
                (2, 1)
                    if found.joliet.is_none() && matches!(&d[88..91], b"%/@" | b"%/C" | b"%/E") =>
                {
                    found.joliet = Some(d);
                }
                (2, 2) if found.revised.is_none() => found.revised = Some(d),
                (255, _) => {
                    found.terminated = true;
                    break;
                }
                _ => {}
            }
        }
        found.primary = primary.ok_or_else(|| bad("missing ISO 9660 primary volume descriptor"))?;
        Ok(found)
    }
}

/// `twins` are the files of the UDF tree. It learns which of them are here.
pub(super) fn read(ix: &mut Index<'_>, whole: Span, twins: &mut Twins) -> Result<(), ArchiveError> {
    let set = Descriptors::read(ix, whole)?;
    let (mut walk, tree) = Walk::open(ix, whole, &set)?;
    std::mem::swap(&mut walk.twins, twins);
    let done = walk.list(&tree.root).and_then(|()| walk.doubts(&set));
    walk.mark_empty();
    std::mem::swap(&mut walk.twins, twins);
    done?;
    facts(walk.ix, &set, &tree);
    walk.report();
    let is_session = walk.session;
    let start = walk.track + set.sessions.last();
    let stands_alone = walk.earliest >= walk.volume.at + start * SECTOR;
    if set.sessions.are_several() {
        let count = set.sessions.starts.len();
        ix.fact(
            "Sessions",
            format!(
                "{count}. This is the last one. Open As shows the disc after each earlier one."
            ),
        );
        if stands_alone {
            ix.note(
                "The disc has several sessions, and no file of the last one is from an earlier one. Those can have other files. Open As shows them (--open-as disc-sessions)."
                    .into(),
            );
        }
    }
    if let Some(sector) = set.sessions.lost.filter(|_| !is_session) {
        ix.note(format!(
            "Another session of the disc follows at sector {sector}, and its list of files is not in the image. ArcForge shows the one before, so files that were added or changed later are missing or old."
        ));
    }
    if let Some(sector) = set.sessions.other {
        ix.fact(
            "Other volume",
            format!(
                "Another ISO 9660 image starts at sector {sector}. Its files are not in this list."
            ),
        );
    }
    if !set.terminated {
        ix.warnings
            .push("The list of volume descriptors of the disc has no end.".into());
    }
    Ok(())
}

/// Whether the main tree has Rock Ridge names, which are the most complete
/// ones that a disc can have.
pub(super) fn has_rock_ridge(ix: &mut Index<'_>, whole: Span) -> Result<bool, ArchiveError> {
    let set = Descriptors::read(ix, whole)?;
    let (_, tree) = Walk::open(ix, whole, &set)?;
    Ok(tree.names == Names::RockRidge)
}

/// Whether the volume has a top folder.
pub(super) fn is_sound(ix: &mut Index<'_>, whole: Span) -> Result<bool, ArchiveError> {
    let set = Descriptors::read(ix, whole)?;
    Walk::open(ix, whole, &set).map(|_| true)
}

fn facts(ix: &mut Index<'_>, set: &Descriptors, tree: &Tree) {
    let primary = &set.primary;
    ix.fact("File system", "ISO 9660");
    ix.fact(
        "Names",
        match tree.names {
            Names::RockRidge => "Rock Ridge",
            Names::Joliet => "Joliet",
            Names::Revised => "ISO 9660:1999",
            Names::Plain => "ISO 9660",
        },
    );
    let mut extensions = Vec::new();
    if set.joliet.is_some() {
        extensions.push("Joliet");
    }
    if tree.names == Names::RockRidge {
        extensions.push("Rock Ridge");
    }
    if set.torito {
        extensions.push("El Torito boot record");
    }
    if !extensions.is_empty() {
        ix.fact("Extensions", extensions.join(", "));
    }
    let name = if tree.names == Names::Joliet {
        joliet_text(&tree.volume[40..72])
    } else {
        latin(&tree.volume[40..72])
    };
    let name = name.trim_end_matches(['\0', ' ']).to_owned();
    if !name.is_empty() {
        ix.fact("Volume name", name);
    }
    ix.fact("Block size", le16(primary, 128).to_string());
    ix.fact("Volume blocks", le32(primary, 80).to_string());
    for (label, range) in [("Publisher", 318..446), ("Application", 574..702)] {
        let text = latin(&primary[range]);
        if !text.trim().is_empty() {
            ix.fact(label, text.trim().to_owned());
        }
    }
    if let Some(t) = rock::long(&primary[813..830])
        && let Ok(t) = jiff::Timestamp::from_second(t)
    {
        ix.fact("Created", t.strftime("%Y-%m-%d %H:%M:%S").to_string());
    }
}

struct Walk<'a, 'b> {
    ix: &'a mut Index<'b>,
    volume: Span,
    disc: Option<Arc<Disc>>,
    block: u64,
    /// The logical block of the volume's first byte, counted from the
    /// start of the disc.
    base: u64,
    /// Whether the volume is one track of a disc image, so files may lie
    /// in its other tracks.
    on_disc: bool,
    /// The sector of `volume` where the selected track starts.
    track: u64,
    /// The image is a later session, whose folders can name files of the
    /// earlier ones.
    session: bool,
    skip: Option<usize>,
    names: Names,
    /// The folders by their place, with their entries.
    folders: HashMap<u64, Option<EntryId>>,
    /// How many bytes of folders can still be read. Each belongs to one.
    left: u64,
    queue: VecDeque<Folder>,
    moved: Moved,
    lost: Losses,
    associated: u64,
    unnamed: u64,
    twins: Twins,
    /// Files with the data of their twin.
    completed: u64,
    /// Empty files that UDF does not have under the same path.
    empty: Vec<EntryId>,
    /// Where the data of a file starts that is the first one on the disc.
    earliest: u64,
    /// Where data starts and ends, with the entry when its size can be wrong.
    extents: Vec<(u64, u64, Option<EntryId>)>,
}

/// A folder whose records are to be read.
struct Folder {
    extent: u64,
    size: u64,
    path: String,
    /// Its own entry. The top folder has none.
    entry: Option<EntryId>,
    /// It is the one where Rock Ridge keeps folders that are too deep.
    relocation: bool,
}

/// Rock Ridge puts a folder that is more than eight levels deep into a folder
/// at the top, and a link to it where it belongs.
#[derive(Default)]
struct Moved {
    /// The folders that are only there for the links.
    folders: Vec<(Record, String, Option<EntryId>)>,
    /// The folder at the top, when nothing else is in it.
    hidden: Option<(Record, Vec<u8>)>,
    count: u64,
}

/// Why data is not in the image.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lost {
    /// The image ends before it does.
    Cut,
    /// It is in a session before this one.
    Earlier,
    /// Its sectors are missing or have another format.
    Sectors,
}

/// How many files are lost for each reason.
#[derive(Default)]
struct Losses {
    cut: u64,
    earlier: u64,
    sectors: u64,
    /// Only a part of the file is in this tree.
    short: u64,
}

impl Lost {
    fn problem(self) -> Problem {
        let (reason, damaged) = match self {
            Self::Cut => ("The image ends before the end of this file.", true),
            Self::Earlier => (
                "This file is in an earlier session of the disc, which the image does not have.",
                true,
            ),
            Self::Sectors => (
                "The disc sectors of this file are missing or have a different format.",
                false,
            ),
        };
        Problem {
            reason: reason.into(),
            damaged,
        }
    }
}

/// What UDF has for a file that is not complete here.
enum Completed {
    Read(Vec<Piece>, u64),
    Short(Problem, u64),
}

/// A file whose data goes on in the next record.
struct Pending {
    name: Vec<u8>,
    first: Record,
    parts: Vec<Piece>,
    size: u64,
    problem: Option<Problem>,
}

/// One directory record, already checked against its sector.
#[derive(Clone)]
struct Record {
    bytes: Vec<u8>,
    at: u64,
}

impl Record {
    /// Where the data starts. An extended attribute record can be in front.
    fn extent(&self) -> u64 {
        le32(&self.bytes, 2).saturating_add(self.bytes[1].into())
    }
    fn size(&self) -> u64 {
        le32(&self.bytes, 10)
    }
    fn flags(&self) -> u8 {
        self.bytes[25]
    }
    fn name(&self) -> &[u8] {
        &self.bytes[33..33 + usize::from(self.bytes[32])]
    }
    // CD-ROM XA stores a big-endian attribute word at offset 4 of
    // the 14-byte System Use record after the padded file identifier.
    fn form2(&self) -> bool {
        let start = (33 + self.name().len()).next_multiple_of(2);
        self.bytes.get(start..start + 14).is_some_and(|xa| {
            &xa[6..8] == b"XA" && u16::from_be_bytes([xa[4], xa[5]]) & 0x1000 != 0
        })
    }
    fn special(&self) -> bool {
        matches!(self.name(), [0] | [1])
    }
}

impl<'a, 'b> Walk<'a, 'b> {
    /// Find the tree with the most complete names whose top folder is there.
    fn open(
        ix: &'a mut Index<'b>,
        whole: Span,
        set: &Descriptors,
    ) -> Result<(Self, Tree), ArchiveError> {
        let base = track_start(ix, whole)?;
        let on_disc = base.is_some();
        let base = base.unwrap_or(0);
        let block = le16(&set.primary, 128);
        if !matches!(block, 512 | 1024 | 2048) {
            return Err(bad("invalid ISO 9660 logical block size"));
        }
        let disc = if on_disc { Disc::open(ix)? } else { None };
        let (volume, track, base) = match &disc {
            Some(view) => (view.iso, base, 0),
            None => (whole, 0, base),
        };
        let mut walk = Self {
            ix,
            volume,
            disc,
            block,
            base: base
                .checked_mul(SECTOR / block)
                .ok_or_else(|| bad("ISO 9660 track position overflow"))?,
            on_disc,
            track,
            session: false,
            skip: None,
            names: Names::Plain,
            folders: HashMap::new(),
            left: volume.len,
            queue: VecDeque::new(),
            moved: Moved::default(),
            lost: Losses::default(),
            associated: 0,
            unnamed: 0,
            twins: Twins::default(),
            completed: 0,
            empty: Vec::new(),
            earliest: u64::MAX,
            extents: Vec::new(),
        };
        let root = |volume: &[u8]| volume[156..190].to_vec();
        let main = root(&set.primary);
        let mut first = apart(walk.first_record(le32(&main, 2), le32(&main, 10)))?;
        if first
            .as_ref()
            .map_or(true, |record| le32(record, 2) != le32(&main, 2))
            && let Some(sector) = walk.find_session(&main)?
        {
            walk.base = (le32(&main, 2) - sector * (SECTOR / block)).max(walk.base);
            walk.session = true;
            first = apart(walk.first_record(le32(&main, 2), le32(&main, 10)))?;
        }
        // A tree with SUSP entries but no NM entries (hdiutil) keeps Joliet
        // names.
        let mut marked = true;
        let mut skip = first.as_ref().ok().and_then(|first| rock::sharing(first));
        if skip.is_none() {
            skip = first.as_ref().ok().and_then(|first| rock::traces(first));
            marked = false;
        }
        let main_skip = skip;
        let mut trees = Vec::new();
        if let Some(skip) = skip
            && walk.has_names(&main, skip)?
        {
            trees.push((&set.primary, Names::RockRidge));
        }
        trees.extend(set.joliet.as_ref().map(|d| (d, Names::Joliet)));
        trees.extend(set.revised.as_ref().map(|d| (d, Names::Revised)));
        trees.push((&set.primary, Names::Plain));
        let mut problem = None;
        for (volume, names) in trees {
            let root = root(volume);
            match apart(walk.first_record(le32(&root, 2), le32(&root, 10)))? {
                Ok(first) => {
                    walk.names = names;
                    walk.skip = match names {
                        Names::RockRidge | Names::Plain => main_skip,
                        _ => rock::sharing(&first),
                    };
                    if names == Names::RockRidge && !marked {
                        walk.ix.damaged(
                            "The mark for the Rock Ridge names of the disc is damaged. ArcForge reads the names all the same."
                                .into(),
                        );
                    }
                    if problem.is_some() {
                        walk.ix.damaged(
                            "One of the folder trees of the disc is damaged. ArcForge read another one, whose names can be shorter."
                                .into(),
                        );
                    }
                    let volume = volume.clone();
                    return Ok((
                        walk,
                        Tree {
                            root,
                            volume,
                            names,
                        },
                    ));
                }
                Err(found) => {
                    problem.get_or_insert(found);
                }
            }
        }
        let at = le32(&main, 2)
            .saturating_sub(walk.base)
            .saturating_mul(block);
        Err(bad(if at >= volume.len && walk.disc.is_none() {
            "the image ends before the list of its files"
        } else {
            "invalid ISO 9660 directory start"
        }))
    }

    /// Find the sector of the top folder in an image that was made for a later
    /// place of a disc: a session of its own, or `mkisofs -C`. The folder
    /// starts with two records that have its place.
    fn find_session(&mut self, root: &[u8]) -> Result<Option<u64>, ArchiveError> {
        if self.disc.is_some() || self.on_disc {
            return Ok(None);
        }
        let extent = le32(root, 2);
        let blocks = SECTOR / self.block;
        let last = (self.volume.len / SECTOR)
            .min(SEARCHED)
            .min(extent / blocks);
        for sector in super::FIRST + 1..last {
            let b = self.ix.read(self.volume.part(sector * SECTOR, 256)?)?;
            let is_folder = |b: &[u8], name: u8| {
                b.len() >= 34
                    && b[0] >= 34
                    && b[32..34] == [1, name]
                    && b[2..10] == root[2..10]
                    && b[10..18] == root[10..18]
            };
            if is_folder(&b, 0) && b.get(usize::from(b[0])..).is_some_and(|b| is_folder(b, 1)) {
                return Ok(Some(sector));
            }
        }
        Ok(None)
    }

    /// Say what was left out or changed on the whole disc.
    fn report(&mut self) {
        let files = |count: u64| if count == 1 { "file" } else { "files" };
        let Losses {
            cut,
            earlier,
            sectors,
            short,
        } = self.lost;
        if cut != 0 {
            self.ix.damaged(format!(
                "The disc image ends before the data of {cut} {}.",
                files(cut)
            ));
        }
        if earlier != 0 {
            self.ix.damaged(format!(
                "The data of {earlier} {} is in an earlier session of the disc, which the image does not have.",
                files(earlier)
            ));
        }
        if sectors != 0 {
            self.ix.warnings.push(format!(
                "ArcForge cannot read {sectors} {} because the required disc sectors are missing or have a different format.",
                files(sectors)
            ));
        }
        if short != 0 {
            self.ix.note(format!(
                "ISO 9660 has only a part of {short} {}. Open As UDF shows all of the data.",
                files(short)
            ));
        }
        if self.completed != 0 {
            self.ix.fact(
                "Files from UDF",
                format!(
                    "{}, because ISO 9660 has only a part of them",
                    self.completed
                ),
            );
        }
        if self.unnamed != 0 {
            self.ix.damaged(format!(
                "The Rock Ridge data of {} {} is damaged. Names, links and permissions can be wrong.",
                self.unnamed,
                if self.unnamed == 1 { "item" } else { "items" }
            ));
        }
        if self.associated != 0 {
            self.ix.warnings.push(
                "ArcForge skipped ISO 9660 associated files, such as Apple resource forks.".into(),
            );
        }
        if self.session {
            self.ix.fact(
                "Session",
                format!(
                    "Made for sector {} of a disc",
                    self.base * self.block / SECTOR
                ),
            );
        }
        if self.moved.count != 0 {
            self.ix.fact(
                "Moved folders",
                format!(
                    "{}, shown in their own places. The disc keeps them in a folder at the top.",
                    self.moved.count
                ),
            );
        }
    }

    /// Where data is in the image.
    fn locate(&self, extent: u64, len: u64) -> Result<Span, Lost> {
        let Some(first) = extent.checked_sub(self.base) else {
            return Err(if self.session {
                Lost::Earlier
            } else {
                Lost::Sectors
            });
        };
        let area = first
            .checked_mul(self.block)
            .and_then(|at| self.volume.part(at, len).ok());
        match (area, &self.disc) {
            (Some(area), None) => Ok(area),
            (Some(area), Some(disc)) => disc.checked(area).map_err(|_| Lost::Sectors),
            // Without the other tracks it can be in one of them.
            (None, None) if self.on_disc => Err(Lost::Sectors),
            (None, _) => Err(Lost::Cut),
        }
    }

    fn lose(&mut self, lost: Lost) -> Problem {
        match lost {
            Lost::Cut => self.lost.cut += 1,
            Lost::Earlier => self.lost.earlier += 1,
            Lost::Sectors => self.lost.sectors += 1,
        }
        lost.problem()
    }

    /// The records of a folder, and what is wrong with a part of them. A
    /// record never crosses a 2048-byte logical sector, so the next sector
    /// starts with a new one. A zero length byte pads to it.
    fn records(
        &mut self,
        extent: u64,
        size: u64,
    ) -> Result<(Vec<Record>, Option<&'static str>), ArchiveError> {
        let mut out = Vec::new();
        let mut wrong = None;
        let span = match self.locate(extent, size) {
            Ok(span) => span,
            Err(lost) => {
                wrong = Some(match lost {
                    Lost::Cut => "the image ends before its end",
                    Lost::Earlier => "it is in an earlier session of the disc",
                    Lost::Sectors => "its disc sectors are missing or have a different format",
                });
                // The first part of a folder can still be there.
                match self.locate(extent, 0) {
                    Ok(start) if lost == Lost::Cut && self.disc.is_none() => Span {
                        at: start.at,
                        len: self.volume.end() - start.at,
                    },
                    _ => return Ok((out, wrong)),
                }
            }
        };
        if span.len > self.left {
            return Ok((out, Some("its size cannot be right")));
        }
        self.left -= span.len;
        let mut at = span.at;
        while at < span.end() {
            let end = ((at / SECTOR + 1) * SECTOR).min(span.end());
            let sector = self.ix.read(Span { at, len: end - at })?;
            let mut i = 0;
            while i < sector.len() && sector[i] != 0 {
                let len = usize::from(sector[i]);
                if len < 34 || i + len > sector.len() || 33 + usize::from(sector[i + 32]) > len {
                    wrong.get_or_insert("it has a wrong record");
                    break;
                }
                // The first record is the folder itself. Without it, this is
                // the data of something else.
                if out.is_empty() && sector[i + 32..i + 34] != [1, 0] {
                    return Ok((out, Some("it does not start as a folder does")));
                }
                self.ix.check_count(1)?;
                out.push(Record {
                    bytes: sector[i..i + len].to_vec(),
                    at: at + i as u64,
                });
                i += len;
            }
            at = end;
        }
        Ok((out, wrong))
    }

    /// The "." record of a directory, which carries the SP entry and the
    /// directory's own extent.
    fn first_record(&mut self, extent: u64, size: u64) -> Result<Vec<u8>, ArchiveError> {
        let start = self
            .locate(extent, 0)
            .map_err(|_| bad("ISO 9660 directory outside its container"))?;
        let len = size.min(SECTOR).min(self.volume.end() - start.at);
        if len < 34 {
            return Err(bad("invalid ISO 9660 directory size"));
        }
        let place = Span { at: start.at, len };
        if let Some(disc) = &self.disc {
            disc.checked(place)?;
        }
        let head = self.ix.read(place)?;
        let len = usize::from(head[0]);
        if len < 34 || len > head.len() || head[32] != 1 || head[33] != 0 {
            return Err(bad("invalid ISO 9660 directory start"));
        }
        Ok(head[..len].to_vec())
    }

    fn has_names(&mut self, root: &[u8], skip: usize) -> Result<bool, ArchiveError> {
        self.skip = Some(skip);
        let left = self.left;
        let (records, _) = self.records(le32(root, 2), le32(root, 10))?;
        self.left = left;
        for record in records.iter().filter(|record| !record.special()) {
            if self.rock(record)?.name.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn rock(&mut self, record: &Record) -> Result<Rock, ArchiveError> {
        match self.skip {
            Some(skip) => Rock::parse(
                self.ix,
                self.volume,
                self.block,
                self.base,
                &record.bytes,
                skip,
            ),
            None => Ok(Rock::default()),
        }
    }

    fn list(&mut self, root: &[u8]) -> Result<(), ArchiveError> {
        self.folders.insert(le32(root, 2), None);
        self.queue.push_back(Folder {
            extent: le32(root, 2),
            size: le32(root, 10),
            path: String::new(),
            entry: None,
            relocation: false,
        });
        loop {
            while let Some(folder) = self.queue.pop_front() {
                self.folder(folder)?;
            }
            // A moved folder without a link to it is shown where it is.
            let Some((record, path, entry)) = self.moved.folders.pop() else {
                return Ok(());
            };
            if self.folders.contains_key(&record.extent()) {
                self.moved.count += 1;
                continue;
            }
            let (mut path, mut entry) = (path, entry);
            if let Some((top, name)) = self.moved.hidden.take() {
                let rock = self.rock_or_nothing(&top)?;
                let item = self.item(&top, &rock, "", name, Kind::Directory)?;
                path.clone_from(&item.path);
                let id = item.publish(self.ix, None, Vec::new())?;
                entry = Some(id);
                for (_, folder, parent) in &mut self.moved.folders {
                    folder.clone_from(&path);
                    *parent = entry;
                }
            }
            let rock = self.rock_or_nothing(&record)?;
            let name = self.original(&record, &rock);
            let parent = Folder {
                extent: 0,
                size: 0,
                path,
                entry,
                relocation: true,
            };
            match self.directory(&record, &rock, &parent, name) {
                Err(ArchiveError::Unsupported(_)) => {
                    filesystem::long_paths(self.ix, parent.entry, 1)?;
                }
                result => result?,
            }
        }
    }

    /// The Rock Ridge data of a record. What is damaged there leaves the data
    /// of the file alone.
    fn rock_or_nothing(&mut self, record: &Record) -> Result<Rock, ArchiveError> {
        let rock = self.rock(record)?;
        self.unnamed += u64::from(rock.damaged);
        Ok(rock)
    }

    fn original(&self, record: &Record, rock: &Rock) -> Vec<u8> {
        match (&rock.name, self.names) {
            (Some(name), Names::RockRidge) => name.clone(),
            _ => record.name().to_vec(),
        }
    }

    fn folder(&mut self, folder: Folder) -> Result<(), ArchiveError> {
        let (records, mut wrong) = self.records(folder.extent, folder.size)?;
        let mut pending: Option<Pending> = None;
        let mut long = 0;
        for record in records.iter().filter(|r| !r.special()) {
            if record.flags() & 4 != 0 {
                self.associated += 1;
                continue;
            }
            let rock = self.rock_or_nothing(record)?;
            if rock.relocated || folder.relocation && self.is_moved(record)? {
                self.moved
                    .folders
                    .push((record.clone(), folder.path.clone(), folder.entry));
                continue;
            }
            let original = self.original(record, &rock);
            let result = if record.flags() & 2 == 0 && rock.child.is_none() {
                // A file larger than an extent continues in the next records,
                // which carry the same name.
                if let Some(before) = pending.take_if(|before| before.name != original) {
                    wrong.get_or_insert("the last part of a file is missing");
                    self.unfinished(&folder, before)?;
                }
                self.file(record, rock, &folder, original, &mut pending)
            } else {
                if let Some(before) = pending.take() {
                    wrong.get_or_insert("the last part of a file is missing");
                    self.unfinished(&folder, before)?;
                }
                self.directory(record, &rock, &folder, original)
            };
            match result {
                Err(ArchiveError::Unsupported(_)) => long += 1,
                result => result?,
            }
        }
        if let Some(before) = pending.take() {
            wrong.get_or_insert("the last part of a file is missing");
            self.unfinished(&folder, before)?;
        }
        if let Some(reason) = wrong {
            filesystem::damaged_folder(self.ix, &folder.path, folder.entry, reason);
        }
        if long != 0 {
            filesystem::long_paths(self.ix, folder.entry, long)?;
        }
        Ok(())
    }

    /// A file whose last part is missing.
    fn unfinished(&mut self, folder: &Folder, file: Pending) -> Result<(), ArchiveError> {
        let rock = self.rock_or_nothing(&file.first)?;
        let problem = file.problem.unwrap_or_else(|| Problem {
            reason: "Damaged: the last part of this file is missing.".into(),
            damaged: true,
        });
        let item = self.item(&file.first, &rock, &folder.path, file.name, Kind::File)?;
        item.publish(self.ix, folder.entry, vec![problem.piece(Some(file.size))])?;
        Ok(())
    }

    /// The name as text, and what makes it of the text when the disc does not
    /// say the encoding.
    fn name(&self, original: &[u8], rock: &Rock) -> (String, Option<Shape>) {
        let shape: Shape = match self.names {
            Names::Joliet => return (strip(&joliet_text(original)), None),
            Names::RockRidge if rock.name.is_some() => str::to_owned,
            Names::RockRidge | Names::Plain | Names::Revised => strip,
        };
        match std::str::from_utf8(original) {
            Ok(text) => (shape(text), None),
            Err(_) => (first_guess(original, shape, &self.ix.policy), Some(shape)),
        }
    }

    fn item(
        &self,
        record: &Record,
        rock: &Rock,
        parent: &str,
        original: Vec<u8>,
        kind: Kind,
    ) -> Result<Item, ArchiveError> {
        let (name, undeclared) = self.name(&original, rock);
        let path = filesystem::unix_path(parent, &filesystem::text_component(&name))?;
        let mut details = Vec::new();
        if let Some((high, low)) = rock.device {
            let device = (u64::from(high) << 32) | u64::from(low);
            details.push(FormatDetail::new("Device number", device.to_string()));
        }
        if record.flags() & 1 != 0 {
            details.push(FormatDetail::new("Hidden", "Yes".to_owned()));
        }
        Ok(Item {
            path,
            original,
            at: record.at,
            kind,
            mode: rock.owner.map(|(mode, ..)| mode),
            uid: rock.owner.map(|(_, uid, _)| uid),
            gid: rock.owner.map(|(.., gid)| gid),
            modified: rock.modified.or_else(|| rock::short(&record.bytes[18..25])),
            details,
            undeclared,
        })
    }

    /// Where the data of one record is. An entry without data can have any
    /// place, such as -16 from libarchive.
    fn extent(&mut self, record: &Record) -> Result<Vec<Piece>, Problem> {
        if record.size() == 0 {
            return Ok(Vec::new());
        }
        if record.bytes[26] != 0 || record.bytes[27] != 0 {
            return Err(Problem::unsupported(
                "The parts of this file are interleaved with other data, which ArcForge does not read.",
            ));
        }
        let first = record.extent();
        let found = if record.form2() {
            // XA Form 2 data needs the original disc tracks.
            self.disc
                .as_ref()
                .filter(|_| self.block == SECTOR)
                .and_then(|disc| disc.form2(first, record.size()).ok())
                .ok_or(Lost::Sectors)
        } else {
            self.locate(first, record.size())
        };
        match found {
            Ok(span) => Ok(vec![Piece::Source(span)]),
            Err(lost) => Err(self.lose(lost)),
        }
    }

    fn file(
        &mut self,
        record: &Record,
        rock: Rock,
        folder: &Folder,
        original: Vec<u8>,
        pending: &mut Option<Pending>,
    ) -> Result<(), ArchiveError> {
        let mode = rock.owner.map_or(0x8000, |(mode, ..)| mode & 0xf000);
        let kind = match mode {
            _ if rock.link.is_some() || rock.link_damaged => Kind::Symlink,
            0xa000 => Kind::Symlink,
            0x1000 | 0x2000 | 0x6000 | 0xc000 => Kind::Special,
            _ => Kind::File,
        };
        let mut file = pending.take().unwrap_or_else(|| Pending {
            name: original,
            first: record.clone(),
            parts: Vec::new(),
            size: 0,
            problem: None,
        });
        // What the link and the special file are is in the Rock Ridge data.
        if rock.link.is_none() && kind != Kind::Special && file.problem.is_none() {
            match self.extent(record) {
                Ok(parts) => file.parts.extend(parts),
                Err(problem) => file.problem = Some(problem),
            }
        }
        file.size = file.size.saturating_add(record.size());
        if record.flags() & 0x80 != 0 {
            *pending = Some(file);
            return Ok(());
        }
        let mut size = file.size;
        let start = match file.parts.first() {
            Some(Piece::Source(span)) => Some(span.at),
            _ => None,
        };
        self.earliest = self.earliest.min(start.unwrap_or(u64::MAX));
        let mut item = self.item(record, &rock, &folder.path, file.name, kind)?;
        if kind == Kind::File
            && let Some(done) = self.complete(&mut item, &file.parts, size, rock.zisofs.is_some())
        {
            match done {
                Completed::Read(parts, all) => {
                    (file.parts, file.problem, size) = (parts, None, all);
                }
                Completed::Short(problem, all) => {
                    (file.problem, size) = (Some(problem), all);
                }
            }
        }
        if kind == Kind::File && rock.damaged && rock.zisofs.is_none() {
            file.problem = match file.problem {
                None if self.is_packed(&file.parts)? => Some(Problem {
                    reason: "Damaged: the file is compressed, and what the disc says about that cannot be read."
                        .into(),
                    damaged: true,
                }),
                problem => problem,
            };
        }
        let data = if let Some(problem) = file.problem {
            Err(problem)
        } else if rock.link_damaged {
            Err(Problem {
                reason: "Damaged: the target of this link cannot be read.".into(),
                damaged: true,
            })
        } else if let Some(target) = &rock.link {
            Ok(vec![Piece::Ready(target.clone())])
        } else if kind == Kind::Special {
            Ok(Vec::new())
        } else if kind == Kind::Symlink {
            // hdiutil records the mode but keeps the target as the data.
            if (1..=LINK_LIMIT).contains(&size) {
                Ok(file.parts)
            } else {
                apart(Err(bad("invalid ISO 9660 symbolic link data")))?
            }
        } else if rock.sparse {
            Err(Problem::unsupported(
                "This is a Rock Ridge sparse file, which ArcForge does not read.",
            ))
        } else if let Some(z) = rock.zisofs {
            size = z.size;
            apart(self.zisofs(&file.parts, z))?
        } else {
            Ok(file.parts)
        };
        let parts = data.unwrap_or_else(|problem| vec![problem.piece(Some(size))]);
        let is_unknown = kind == Kind::File && size == 0 && !self.twins.has_path(&item.path);
        let id = item.publish(self.ix, folder.entry, parts)?;
        if is_unknown && self.twins.can_lose() {
            self.ix.retain(size_of::<EntryId>() as u64)?;
            self.empty.push(id);
        }
        // An empty file has a place, too, and genisoimage says that a file of
        // exactly 4 GiB is empty.
        let start = match start {
            None if kind == Kind::File && size == 0 => {
                let place = self.locate(file.first.extent(), 0).ok();
                place.map(|span| span.at)
            }
            _ => start,
        };
        if let Some(start) = start.filter(|_| self.can_be_short()) {
            self.ix
                .retain(size_of::<(u64, u64, Option<EntryId>)>() as u64)?;
            let id = (kind == Kind::File && !self.twins.has(start)).then_some(id);
            self.extents.push((start, start + size, id));
        }
        Ok(())
    }

    /// A size of exactly 4 GiB is zero in the records of genisoimage. The place
    /// of such a file says nothing, as empty files have one, too.
    fn mark_empty(&mut self) {
        if !self.twins.has_lost() {
            return;
        }
        for id in std::mem::take(&mut self.empty) {
            self.ix.row_mut(id).warnings.push(
                "ISO 9660 says that this file is empty. UDF has a file of 4 GiB or a multiple of it that is not in this list, and it can be this one. Open As UDF shows it."
                    .into(),
            );
        }
    }

    /// Whether nothing says that the sizes are right. In a smaller image they
    /// are.
    fn can_be_short(&self) -> bool {
        self.twins.incomplete.is_some() && self.volume.len > u64::from(u32::MAX)
    }

    /// Say which files can be larger than ISO 9660 says when UDF cannot be
    /// asked. The size there is the largest one, or too small by a multiple of
    /// 4 GiB, and then this much is free behind the file.
    fn doubts(&mut self, set: &Descriptors) -> Result<(), ArchiveError> {
        let Some(problem) = &self.twins.incomplete else {
            return Ok(());
        };
        let (reason, damaged) = (problem.reason.clone(), problem.damaged);
        let mut extents = std::mem::take(&mut self.extents);
        extents.extend(self.folders.keys().filter_map(|extent| {
            let span = self.locate(*extent, 0).ok()?;
            Some((span.at, span.at, None))
        }));
        extents.sort_unstable();
        let end = le32(&set.primary, 80)
            .saturating_mul(self.block)
            .min(self.volume.len)
            + self.volume.at;
        let mut names = Vec::new();
        // From the last one on, to know where the next data starts. Files can
        // have the same data.
        let (mut here, mut next) = (end, end);
        let mut has_data = false;
        for (start, until, id) in extents.iter().rev() {
            self.ix.check()?;
            if *start != here {
                (here, next) = (*start, here);
                has_data = false;
            }
            // The data belongs to the file with a size, which comes first.
            has_data |= until > start;
            let is_most = until - start == MOST;
            if let Some(id) = id.filter(|_| !has_data || until > start)
                && (is_most || until.next_multiple_of(SECTOR).saturating_add(LOST) <= next)
            {
                let row = self.ix.row_mut(id);
                row.warnings.push(if is_most {
                    "This file can be cut: it has the largest size that ISO 9660 can say.".into()
                } else {
                    "This file can be cut: the disc has more than 4 GiB behind its data, and ISO 9660 cannot say larger sizes."
                        .into()
                });
                names.push(row.name.display.clone());
            }
        }
        let reason = reason.trim_start_matches("Damaged: ").trim_end_matches('.');
        if !names.is_empty() {
            names.reverse();
            self.ix.doubt = true;
            let more = names.len().saturating_sub(NAMED);
            names.truncate(NAMED);
            let mut names = format!("“{}”", names.join("”, “"));
            if more != 0 {
                names.push_str(&format!(" and {more} more"));
            }
            self.ix.damaged(format!(
                "The UDF file system of the disc cannot be read as a whole ({reason}), and ISO 9660 can have only a part of a file of more than 4 GiB. These files can be cut: {names}."
            ));
        } else if self.lost.cut == 0 {
            let sentence = format!(
                "The UDF file system of the disc cannot be read as a whole ({reason}). ArcForge shows the ISO 9660 one."
            );
            if damaged {
                self.ix.damaged(sentence);
            } else {
                self.ix.note(sentence);
            }
        }
        Ok(())
    }

    /// Whether the data begins with the mark of zisofs.
    fn is_packed(&mut self, parts: &[Piece]) -> Result<bool, ArchiveError> {
        let Some(Piece::Source(span)) = parts.first() else {
            return Ok(false);
        };
        let Ok(start) = span.part(0, 8) else {
            return Ok(false);
        };
        let start = self.ix.read(start)?;
        Ok(start == ZISOFS || start == ZISOFS2)
    }

    /// Look for more of a file in UDF than the `size` bytes that this tree has.
    /// The size of a compressed file is the one of its stored bytes.
    fn complete(
        &mut self,
        item: &mut Item,
        parts: &[Piece],
        size: u64,
        packed: bool,
    ) -> Option<Completed> {
        let place = match parts.first() {
            Some(Piece::Source(span)) => Some(span.at),
            _ => None,
        };
        let twin = self.twins.whole(place, &item.path, size)?;
        let all = twin.size;
        if let Some(problem) = twin.problem() {
            return Some(Completed::Short(problem, all));
        }
        let Some(parts) = twin.parts().filter(|_| !packed) else {
            self.lost.short += 1;
            return Some(Completed::Short(
                Problem::unsupported(format!(
                    "ISO 9660 has only {size} of the {all} bytes of this file. Open As UDF (--open-as udf) shows all of it."
                )),
                all,
            ));
        };
        self.completed += 1;
        item.details.push(FormatDetail::new(
            "Data",
            format!(
                "From the UDF file system of the disc. ISO 9660 has only {size} of the {all} bytes."
            ),
        ));
        Some(Completed::Read(parts, all))
    }

    fn zisofs(&mut self, parts: &[Piece], z: rock::Zisofs) -> Result<Vec<Piece>, ArchiveError> {
        if !z.known {
            return Err(ArchiveError::Unsupported(
                "This file is compressed with a zisofs2 method that ArcForge does not read.".into(),
            ));
        }
        if z.size == 0 {
            return Ok(Vec::new());
        }
        let [Piece::Source(file)] = parts else {
            return Err(ArchiveError::Unsupported(
                "ArcForge reads zisofs files in one extent.".into(),
            ));
        };
        if z.block > 1 << 17 || z.block < 1 << 15 || z.header < 16 {
            return Err(bad("invalid zisofs header"));
        }
        let head = self.ix.read(file.part(0, z.header.min(24))?)?;
        // The second version has numbers of 64 bits.
        let (size, header, wide) = if head[..8] == *ZISOFS {
            (le32(&head, 8), head[12], false)
        } else if head[..8] == *ZISOFS2 && head.len() >= 24 && head[8] == 0 && head[10] == 1 {
            (le64(&head, 12), head[9], true)
        } else {
            return Err(bad("invalid zisofs header"));
        };
        if size != z.size || u64::from(header) * 4 != z.header {
            return Err(bad("zisofs header disagrees with its ZF entry"));
        }
        let count = z.size.div_ceil(z.block);
        let width = if wide { 8 } else { 4 };
        let table = file.table(z.header, count + 1, width)?;
        self.ix.with_list(table.len * 4, |ix| {
            let table = ix.read(table)?;
            let pointer = |n: u64| {
                let at = (n * width) as usize;
                if wide {
                    le64(&table, at)
                } else {
                    le32(&table, at)
                }
            };
            let mut out = Vec::with_capacity(count as usize);
            let mut left = z.size;
            for i in 0..count {
                let (start, end) = (pointer(i), pointer(i + 1));
                let n = left.min(z.block);
                if end < start {
                    return Err(bad("invalid zisofs block pointer"));
                }
                out.push(if start == end {
                    Piece::Zero(n)
                } else {
                    Piece::Packed(Block::new(file.part(start, end - start)?, n, 0, n)?)
                });
                left -= n;
            }
            Ok(out)
        })
    }

    fn directory(
        &mut self,
        record: &Record,
        rock: &Rock,
        parent: &Folder,
        original: Vec<u8>,
    ) -> Result<(), ArchiveError> {
        let mut wrong = None;
        let (extent, size) = match rock.child {
            // The folder itself is elsewhere, and the CL entry points to it.
            Some(child) => match apart(self.first_record(child, SECTOR))? {
                Ok(first) => (child, le32(&first, 10)),
                Err(_) => {
                    wrong = Some("its place on the disc has no folder");
                    (child, 0)
                }
            },
            None => (record.extent(), record.size()),
        };
        let relocation = parent.entry.is_none()
            && self.names == Names::RockRidge
            && [&b"rr_moved"[..], b".rr_moved"]
                .iter()
                .any(|name| original.eq_ignore_ascii_case(name));
        if relocation && self.has_only_moved(extent, size)? {
            self.moved.hidden = Some((record.clone(), original));
            return Ok(());
        }
        let item = self.item(record, rock, &parent.path, original, Kind::Directory)?;
        let path = item.path.clone();
        let id = item.publish(self.ix, parent.entry, Vec::new())?;
        if let Some(reason) = wrong {
            filesystem::damaged_folder(self.ix, &path, Some(id), reason);
            return Ok(());
        }
        // A folder without data can have any place, too.
        if size == 0 {
            return Ok(());
        }
        if let Some(other) = self.folders.get(&extent) {
            let other = other.map(|id| self.ix.row_mut(id).name.display.clone());
            let above = other
                .as_ref()
                .is_none_or(|other| path.starts_with(&format!("{other}/")));
            if above {
                let reason = "it leads back to a folder that it is in";
                filesystem::damaged_folder(self.ix, &path, Some(id), reason);
            } else if let Some(other) = other {
                self.ix.row_mut(id).warnings.push(format!(
                    "The disc has the folder “{other}” here once more. Its files are listed there."
                ));
                self.ix.note(format!(
                    "“{path}” is the folder “{other}” once more. ArcForge lists its files there."
                ));
            }
            return Ok(());
        }
        self.ix.retain(64)?;
        self.folders.insert(extent, Some(id));
        self.queue.push_back(Folder {
            extent,
            size,
            path,
            entry: Some(id),
            relocation,
        });
        Ok(())
    }

    /// Whether a folder in the one for deep folders was moved there. Some
    /// programs say so only in the ".." record of the folder itself.
    fn is_moved(&mut self, record: &Record) -> Result<bool, ArchiveError> {
        if record.flags() & 2 == 0 {
            return Ok(false);
        }
        let Ok(start) = self.locate(record.extent(), 0) else {
            return Ok(false);
        };
        let len = SECTOR.min(self.volume.end() - start.at);
        let head = self.ix.read(Span { at: start.at, len })?;
        let next = usize::from(*head.first().unwrap_or(&0));
        let Some(up) = head.get(next..).filter(|b| b.len() >= 34) else {
            return Ok(false);
        };
        let len = usize::from(up[0]);
        if len < 34 || len > up.len() || up[32..34] != [1, 1] {
            return Ok(false);
        }
        let up = Record {
            bytes: up[..len].to_vec(),
            at: start.at + next as u64,
        };
        Ok(self.rock(&up)?.parent)
    }

    /// Keep the folders of the one for deep folders apart, and say whether
    /// there is nothing else in it.
    fn has_only_moved(&mut self, extent: u64, size: u64) -> Result<bool, ArchiveError> {
        let left = self.left;
        let (records, wrong) = self.records(extent, size)?;
        self.left = left;
        let mut found = Vec::new();
        for record in records.into_iter().filter(|record| !record.special()) {
            let rock = self.rock(&record)?;
            if rock.damaged {
                return Ok(false);
            }
            if !rock.relocated && !self.is_moved(&record)? {
                return Ok(false);
            }
            found.push((record, String::new(), None));
        }
        if wrong.is_some() || found.is_empty() {
            return Ok(false);
        }
        self.moved.folders.extend(found);
        Ok(true)
    }
}

/// File identifiers end in ";version"; a name without an extension may
/// keep its separator dot.
fn strip(name: &str) -> String {
    let name = name.rsplit_once(';').map_or(name, |(n, v)| {
        if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) {
            n
        } else {
            name
        }
    });
    match name.strip_suffix('.') {
        Some(n) if !n.is_empty() => n.to_owned(),
        _ => name.to_owned(),
    }
}

fn latin(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
    }
}

/// UTF-16 text. A writer that cuts a name can leave half of a character.
fn joliet_text(bytes: &[u8]) -> String {
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_be_bytes(c));
    char::decode_utf16(units)
        .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}
