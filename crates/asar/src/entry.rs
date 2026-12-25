use std::fmt;

/// A file, a folder or a link of an archive.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Entry {
    pub(crate) parent: Option<u32>,
    pub(crate) name: Box<str>,
    /// The name as it is stored, when it is not Unicode.
    pub(crate) raw_name: Option<Box<[u8]>>,
    pub(crate) kind: Kind,
    pub(crate) unpacked: bool,
    pub(crate) overridden: u32,
    pub(crate) problem: Option<EntryProblem>,
}

impl Entry {
    /// The name in its folder. The list can have any text here, such as `..`
    /// or a text with slashes in it, so check a name before you use it on a
    /// disk. What is not Unicode in it is shown as `U+FFFD`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The bytes of the name. They differ from [`name`](Self::name) when that
    /// is not Unicode: half of a surrogate pair, which JavaScript can have in
    /// a name, is the three bytes that UTF-8 would have for it.
    pub fn raw_name(&self) -> &[u8] {
        self.raw_name.as_deref().unwrap_or(self.name.as_bytes())
    }

    /// The index of the folder that it is in. An entry at the top of the
    /// archive has none.
    pub fn parent(&self) -> Option<usize> {
        self.parent.map(|parent| parent as usize)
    }

    pub fn kind(&self) -> &Kind {
        &self.kind
    }

    /// Whether the list marks it as `unpacked`. The data of such a file is
    /// not in the archive but in the folder beside it. The asar program marks
    /// folders and links as well.
    pub fn is_unpacked(&self) -> bool {
        self.unpacked
    }

    /// How many entries of the same name the folder has before this one.
    /// Programs see only the last one, and only that is an [`Entry`].
    pub fn overridden(&self) -> usize {
        self.overridden as usize
    }
}

/// What an [`Entry`] is.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Kind {
    Folder,
    Link(Link),
    File(File),
}

/// A link of an archive.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct Link {
    /// The path that it leads to, from the top of the archive.
    /// [`relative_target`](crate::relative_target) gives it from the folder
    /// of the link.
    pub target: String,
    /// How many entries the list has below the link. Old versions of the asar
    /// program wrote them. Electron looks for files where the link leads to
    /// and never reads these, so they are not among the entries. A change
    /// keeps them with the link: their data stays, and their places in it are
    /// put right when it moves. When the data of one of them is missing or
    /// its size or place cannot be read, the archive is
    /// [read-only](crate::Archive::read_only), as for an entry.
    pub hidden: usize,
}

/// A file of an archive.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct File {
    /// The size in the list. It is 0 when the list has none.
    pub size: u64,
    /// Where the data starts, from the start of the data in the archive.
    /// [`Archive::data`](crate::Archive::data) has checked places. A file
    /// beside the archive has none, and an empty file need not have one.
    pub offset: Option<u64>,
    pub executable: bool,
    pub checksum: Checksum,
}

/// The checksum that the list has for a file.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Checksum {
    None,
    /// The one that the asar program writes. Reading the file compares it.
    Sha256(Box<Sha256Sums>),
    /// One by another algorithm, which has this name. It is not compared.
    Other(Box<str>),
    /// One that no file can match, so the file cannot be read.
    Invalid(ChecksumProblem),
}

/// The SHA-256 of a file and of its blocks.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct Sha256Sums {
    pub file: [u8; 32],
    /// The size of each block but the last.
    pub block_size: u64,
    pub blocks: Vec<[u8; 32]>,
}

/// What is wrong with a checksum in the list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ChecksumProblem {
    /// The checksum of the file is not 64 hexadecimal digits.
    File,
    /// The checksum of a block is not 64 hexadecimal digits.
    Block,
    /// There are blocks, and their size is 0.
    BlockSize,
}

/// What is wrong with a file in the list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum EntryProblem {
    /// It has no size. An entry of which the list says nothing is this too.
    NoSize,
    /// Its size is negative or not a whole number.
    Size,
    /// It has no offset.
    NoOffset,
    /// Its offset is negative or not a whole number.
    Offset,
}

impl fmt::Display for ChecksumProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::File => "its SHA-256 is not a SHA-256",
            Self::Block => "the SHA-256 of one of its blocks is not a SHA-256",
            Self::BlockSize => "its checksums are for blocks of 0 bytes",
        })
    }
}

impl fmt::Display for EntryProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::NoSize => "the list does not say what size the file has",
            Self::Size => "the size of the file in the list is not a whole number",
            Self::NoOffset => "the list does not say where the data of the file is",
            Self::Offset => "the place of the data of the file in the list is not a whole number",
        })
    }
}
