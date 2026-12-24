use std::io::{Read, Seek, SeekFrom};
use std::ops::{ControlFlow, Range};

use sha2::{Digest as _, Sha256};

use crate::entry::{Checksum, Entry, EntryProblem, File, Kind, Sha256Sums};
use crate::error::{Error, ReadOnly, Result, invalid};
use crate::header::{Header, Limits};
use crate::list::{self, Hidden, Listing};
use crate::progress::{Count, Phase, Progress, unwatched};
use crate::read::FileReader;

/// The list of a new archive.
pub(crate) const EMPTY: &str = r#"{"files":{}}"#;

/// The list of an archive, taken apart. It does not hold the source, so
/// threads can share it and read files at the same time, each with a source
/// of its own.
///
/// # Indexes
///
/// Methods that take the index of an entry mean its place in
/// [`entries`](Self::entries) of this archive. An index is worth nothing for
/// another archive, or for this one after a change. One that the archive does
/// not have gives `None`, `false` or [`Error::NoEntry`]. It is never a panic.
#[derive(Clone, Debug)]
pub struct Archive {
    pub(crate) entries: Vec<Entry>,
    data_start: u64,
    /// The length of the file, or 0 for an archive that has none yet.
    length: u64,
    list_sha256: [u8; 32],
    unpacked: Unpacked,
    read_only: Option<ReadOnly>,
}

/// Where the data of an entry is.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Data {
    /// A folder or a link has no data.
    None,
    /// In the archive, from the first position up to the second.
    Inside(Range<u64>),
    /// In a file of its own. When the archive is `app.asar`, the file is in
    /// the folder `app.asar.unpacked` beside it and has the path there that
    /// it has in the archive.
    Unpacked,
    /// The archive ends before it.
    Cut,
    /// The list does not say it in a way that can be read.
    Invalid(EntryProblem),
}

/// What lies beside the archive and is not changed with it.
#[derive(Clone, Debug, Default)]
struct Unpacked {
    /// The folders that the list marks and those that they are in, in the
    /// order of [`place`]. Their paths would take many times the space of a
    /// list that has a long name above many of them.
    folders: Vec<u32>,
    /// For each entry, whether it or something in it is beside the archive.
    holds: Vec<bool>,
}

impl Unpacked {
    fn of(entries: &[Entry]) -> Self {
        let mut holds = vec![false; entries.len()];
        let mut on_the_way = vec![false; entries.len()];
        for (index, entry) in entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.unpacked)
        {
            let seen = if entry.kind == Kind::Folder {
                &mut on_the_way
            } else {
                &mut holds
            };
            let mut at = Some(index);
            while let Some(index) = at.filter(|&index| !seen[index]) {
                seen[index] = true;
                at = entries[index].parent();
            }
        }
        let mut folders: Vec<u32> = (0..)
            .zip(on_the_way)
            .filter_map(|(index, seen)| seen.then_some(index))
            .collect();
        folders.sort_unstable_by_key(|&index| (place(entries, index), index));
        Self { folders, holds }
    }
}

/// The folder that an entry is in, and its name there.
fn place(entries: &[Entry], index: u32) -> (Option<u32>, &str) {
    let entry = &entries[index as usize];
    (entry.parent, &entry.name)
}

/// The names from the top of the archive to an entry.
fn names(entries: &[Entry], index: usize) -> Vec<&str> {
    let mut names = Vec::new();
    let mut at = Some(index);
    while let Some(entry) = at.and_then(|at| entries.get(at)) {
        names.push(&*entry.name);
        // A folder comes before what is in it, so this ends.
        at = entry.parent();
    }
    names.reverse();
    names
}

impl Archive {
    /// Read the list of an archive, with the default [`Limits`].
    ///
    /// The archive has to start at the start of `source` and to end where
    /// that ends.
    pub fn open<R: Read + Seek>(source: R) -> Result<Self> {
        let limits = Limits::default();
        Self::from_header(&Header::read(source, &limits)?, &limits, unwatched)
    }

    /// Take apart a list that was read before. `progress` is called for every
    /// 1,024 entries.
    pub fn from_header(
        header: &Header,
        limits: &Limits,
        mut progress: impl FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<Self> {
        let mut count = Count::new(&mut progress, Phase::Reading, 0);
        let listing = list::parse(header.json(), limits, &mut count)?;
        Ok(Self::new(
            listing,
            header.data_start,
            header.length,
            header.sha256(),
            std::str::from_utf8(header.json()).is_ok(),
        ))
    }

    /// An archive with nothing in it, to put files in. It is not in a file
    /// yet, so the source for [`plan`](Self::plan) is not read, and
    /// [`std::io::empty`] will do.
    pub fn empty() -> Self {
        let listing = Listing {
            entries: Vec::new(),
            unicode: true,
            repeated: false,
            hidden: Hidden::default(),
        };
        Self::new(listing, 0, 0, Sha256::digest(EMPTY).into(), true)
    }

    fn new(
        listing: Listing,
        data_start: u64,
        length: u64,
        list_sha256: [u8; 32],
        utf8: bool,
    ) -> Self {
        let mut archive = Self {
            unpacked: Unpacked::of(&listing.entries),
            entries: listing.entries,
            data_start,
            length,
            list_sha256,
            read_only: None,
        };
        let has = |problem: fn(&Self, usize) -> bool| {
            (0..archive.entries.len()).any(|index| problem(&archive, index))
        };
        archive.read_only = if archive.inside(0, listing.hidden.end).is_none()
            || has(|archive, index| archive.data(index) == Some(Data::Cut))
        {
            Some(ReadOnly::Cut)
        } else if listing.hidden.damaged
            || has(|archive, index| archive.entries[index].problem.is_some())
        {
            Some(ReadOnly::Damaged)
        } else if has(|archive, index| {
            let name = archive.entries[index].name();
            name.is_empty() || name.contains(['/', '\0'])
        }) {
            Some(ReadOnly::Name)
        } else if listing.repeated {
            Some(ReadOnly::Repeated)
        } else if !listing.unicode || !utf8 {
            Some(ReadOnly::NotUnicode)
        } else {
            None
        };
        archive
    }

    /// Whether there is no file yet that the archive was read from.
    pub(crate) fn is_new(&self) -> bool {
        self.length == 0
    }

    pub(crate) fn length(&self) -> u64 {
        self.length
    }

    pub(crate) fn entry(&self, index: usize) -> Result<&Entry> {
        self.entries.get(index).ok_or(Error::NoEntry(index))
    }

    /// All files, folders and links in the order of the list. A folder comes
    /// before what is in it.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The path of an entry with `/` between the names. See
    /// [`Entry::name`] for what a name can be.
    pub fn path(&self, index: usize) -> Option<String> {
        self.entries.get(index)?;
        Some(names(&self.entries, index).join("/"))
    }

    /// The entry with this path. Each call looks through the list. An entry
    /// with a slash in its name is not found.
    pub fn find(&self, path: &str) -> Option<usize> {
        let mut names = path.split('/');
        let mut wanted = names.next()?;
        let mut parent = None;
        // What is in a folder comes after it, so one pass finds all of it.
        for (index, entry) in self.entries.iter().enumerate() {
            if entry.parent() == parent && entry.name() == wanted {
                let Some(next) = names.next() else {
                    return Some(index);
                };
                wanted = next;
                parent = Some(index);
            }
        }
        None
    }

    /// The indexes of all that is in a folder and in the folders in it. They
    /// come right after that of the folder.
    pub fn below(&self, index: usize) -> Option<Range<usize>> {
        self.entries.get(index)?;
        let first = index + 1;
        let count = self.entries[first..]
            .iter()
            .take_while(|entry| entry.parent().is_some_and(|parent| parent >= index))
            .count();
        Some(first..first + count)
    }

    /// Where the data of an entry is.
    pub fn data(&self, index: usize) -> Option<Data> {
        let entry = self.entries.get(index)?;
        let Kind::File(file) = &entry.kind else {
            return Some(Data::None);
        };
        Some(match (entry.problem, file.offset) {
            (Some(problem), _) => Data::Invalid(problem),
            _ if entry.unpacked => Data::Unpacked,
            (None, offset) => self
                .inside(offset.unwrap_or(0), file.size)
                .map_or(Data::Cut, Data::Inside),
        })
    }

    fn inside(&self, offset: u64, size: u64) -> Option<Range<u64>> {
        let from = self.data_start.checked_add(offset)?;
        let to = from.checked_add(size)?;
        (to <= self.length).then_some(from..to)
    }

    fn file(&self, index: usize) -> Result<&File> {
        match &self.entry(index)?.kind {
            Kind::File(file) => Ok(file),
            _ => Err(Error::NoData {
                path: self.path(index).unwrap_or_default(),
            }),
        }
    }

    /// Read a file whose data is in the archive. `source` is what the archive
    /// was opened from, or another handle to the same file.
    ///
    /// ```no_run
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use std::fs::File;
    /// use arcforge_asar::Archive;
    ///
    /// let mut source = File::open("app.asar")?;
    /// let archive = Archive::open(&mut source)?;
    /// let index = archive.find("package.json").ok_or("there is no package.json")?;
    /// let mut package = archive.read(index, &mut source)?;
    /// std::io::copy(&mut package, &mut std::io::stdout())?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// The data of a file beside the archive is not there, and the error is
    /// [`Error::Unpacked`]. [`read_unpacked`](Self::read_unpacked) reads it.
    pub fn read<R: Read + Seek>(&self, index: usize, mut source: R) -> Result<FileReader<'_, R>> {
        let file = self.file(index)?;
        let place = match self.data(index) {
            Some(Data::Inside(place)) => place,
            Some(Data::Unpacked) => {
                return Err(Error::Unpacked {
                    path: self.path(index).unwrap_or_default(),
                    is_folder: false,
                });
            }
            Some(Data::Invalid(problem)) => return Err(invalid(problem)),
            _ => {
                return Err(invalid(
                    "the data of the file goes on past the end of the archive",
                ));
            }
        };
        let sums = sums(file)?;
        source.seek(SeekFrom::Start(place.start))?;
        FileReader::new(source, file.size, sums)
    }

    /// Read a file that is beside the archive. The caller opens it, because
    /// this crate opens no files. `source` starts with the data of the file,
    /// and `length` is the length that the file has now.
    ///
    /// That can differ from [`File::size`]: a program that signs an app
    /// changes the programs beside the archive after the list was written.
    /// The checksum is of the old file then, so nothing is compared.
    ///
    /// The path of the file comes from the list. Before you open it, make
    /// sure that no name in it leads out of the folder and that no link is on
    /// the way.
    pub fn read_unpacked<R: Read>(
        &self,
        index: usize,
        source: R,
        length: u64,
    ) -> Result<FileReader<'_, R>> {
        let file = self.file(index)?;
        let sums = sums(file)?.filter(|_| file.size == length);
        FileReader::new(source, length, sums)
    }

    /// Whether the data of an entry, or of a file in the folder that it is,
    /// lies beside the archive. Such an entry cannot be changed.
    pub fn holds_unpacked(&self, index: usize) -> bool {
        self.unpacked.holds.get(index).copied().unwrap_or(false)
    }

    /// The first folder on `path` whose files belong beside the archive, as
    /// the start of `path`. Nothing can be added there. `path` can name the
    /// folder itself.
    pub fn unpacked_folder<'p>(&self, path: &'p str) -> Option<&'p str> {
        let folders = &self.unpacked.folders;
        let mut parent = None;
        let mut end = 0;
        for name in path.split('/') {
            end += name.len();
            let wanted = (parent, name);
            let at = folders.partition_point(|&index| place(&self.entries, index) < wanted);
            let index = *folders.get(at)?;
            if place(&self.entries, index) != wanted {
                return None;
            }
            if self.entries[index as usize].unpacked {
                return path.get(..end);
            }
            parent = Some(index);
            end += 1;
        }
        None
    }

    /// Why the archive cannot be changed, or `None` when it can.
    pub fn read_only(&self) -> Option<ReadOnly> {
        self.read_only
    }

    /// The checksum that Electron compares with the one stored in the app.
    /// See [the overview](crate#electrons-checksum-of-the-list).
    pub fn header_sha256(&self) -> [u8; 32] {
        self.list_sha256
    }

    /// Where the data of the files starts in the archive.
    pub fn data_start(&self) -> u64 {
        self.data_start
    }
}

/// The checksums that reading a file compares.
pub(crate) fn sums(file: &File) -> Result<Option<&Sha256Sums>> {
    match &file.checksum {
        Checksum::Sha256(sums) => Ok(Some(sums)),
        Checksum::Invalid(problem) => Err(invalid(format_args!(
            "the list is wrong for a file: {problem}"
        ))),
        Checksum::None | Checksum::Other(_) => Ok(None),
    }
}
