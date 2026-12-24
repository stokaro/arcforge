//! The files of a set: how they are named, where they are found, and what a
//! volume says about its first and last file.

use std::collections::{BTreeSet, HashMap};
use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::header::{Common, u32_at, u64_at};
use crate::archive::ArchiveError;
use crate::archive::source::{
    ImageOrigin, PartSource, Parts, ReadSource, Siblings, SidecarAccess, SidecarKind,
    SidecarReference, SourceIdentity,
};

/// How a file of a set is named: `data` and 1 in `data1.cab`.
#[derive(Clone, Debug)]
pub(super) struct SetName {
    stem: String,
    pub number: u32,
    /// Whether it is a volume, and not `data1.hdr`.
    pub volume: bool,
    upper: bool,
}

impl SetName {
    /// A name without a number is taken for the first of its set.
    pub(super) fn parse(name: &str) -> Self {
        let (base, extension) = name.rsplit_once('.').unwrap_or((name, ""));
        let stem = base.trim_end_matches(|c: char| c.is_ascii_digit());
        Self {
            number: base[stem.len()..].parse().unwrap_or(1),
            stem: stem.to_owned(),
            volume: !extension.eq_ignore_ascii_case("hdr"),
            upper: extension.starts_with(|c: char| c.is_ascii_uppercase()),
        }
    }

    pub(super) fn header(&self) -> String {
        format!("{}1.{}", self.stem, if self.upper { "HDR" } else { "hdr" })
    }

    pub(super) fn cabinet(&self, number: u32) -> String {
        let extension = if self.upper { "CAB" } else { "cab" };
        format!("{}{number}.{extension}", self.stem)
    }

    /// The numbers of the volumes among `names`.
    fn volumes<'a>(&self, names: impl Iterator<Item = &'a str>) -> BTreeSet<u32> {
        names
            .filter_map(|name| {
                let number = name
                    .get(..self.stem.len())
                    .filter(|stem| stem.eq_ignore_ascii_case(&self.stem))
                    .and_then(|_| name[self.stem.len()..].rsplit_once('.'))
                    .filter(|(_, extension)| extension.eq_ignore_ascii_case("cab"))?
                    .0;
                let plain = !number.starts_with('0') && number.bytes().all(|b| b.is_ascii_digit());
                number.parse().ok().filter(|_| plain)
            })
            .collect()
    }
}

/// Where the other files of a set are.
pub(in crate::archive) enum Beside<'a> {
    /// In the folder of the file the user opened.
    Folder {
        access: &'a SidecarAccess,
        parts: Arc<Parts>,
        /// The names in each folder that was looked in.
        names: HashMap<Vec<String>, Vec<String>>,
    },
    /// In the archive around this one.
    Archive(&'a Siblings<'a>),
    /// Nowhere: the file is read alone.
    Alone,
}

impl<'a> Beside<'a> {
    /// The folder of `file`, which the user opened from `path`. Also returns
    /// the file as a source that counts for the files of the set.
    pub(in crate::archive) fn folder(
        access: &'a SidecarAccess,
        path: &Path,
        file: File,
    ) -> Result<(Self, Arc<dyn ReadSource>), ArchiveError> {
        // The reader meters what it reads, so the parts count for themselves.
        let parts = Parts::new(Arc::clone(&access.resolver), Arc::default(), &access.budget);
        let selected = parts.push_selected(path, file)?;
        let source = Arc::new(PartSource::new(Arc::clone(&parts), selected));
        let beside = Self::Folder {
            access,
            parts,
            names: HashMap::new(),
        };
        Ok((beside, source))
    }

    /// Whether the user can be asked for a file that is missing.
    pub(super) fn asks(&self) -> bool {
        matches!(self, Self::Folder { .. })
    }

    pub(super) fn parts(&self) -> Option<Arc<Parts>> {
        match self {
            Self::Folder { parts, .. } => Some(Arc::clone(parts)),
            _ => None,
        }
    }

    /// The numbers of the volumes that are there.
    pub(super) fn volumes(&mut self, set: &SetName) -> Result<BTreeSet<u32>, ArchiveError> {
        Ok(match self {
            Self::Folder { .. } => set.volumes(self.names(&[])?.iter().map(String::as_str)),
            Self::Archive(siblings) => set.volumes(siblings.paths()),
            Self::Alone => BTreeSet::new(),
        })
    }

    fn names(&mut self, folder: &[String]) -> Result<&[String], ArchiveError> {
        let Self::Folder { access, names, .. } = self else {
            return Ok(&[]);
        };
        if !names.contains_key(folder) {
            let found = if folder.is_empty() {
                access.resolver.names(&access.budget)?
            } else {
                access.resolver.names_below(folder, &access.budget)?
            };
            let found = found
                .into_iter()
                .filter_map(|name| name.into_string().ok())
                .collect();
            names.insert(folder.to_vec(), found);
        }
        Ok(&names[folder])
    }

    /// The file at `path`, whatever its case, as Windows finds it.
    pub(in crate::archive) fn open(
        &mut self,
        kind: SidecarKind,
        path: &[String],
    ) -> Result<Arc<dyn ReadSource>, ArchiveError> {
        if let Self::Archive(siblings) = self
            && let Some(source) = siblings.open(&path.join("/"))?
        {
            return Ok(source);
        }
        let mut actual: Vec<String> = Vec::with_capacity(path.len());
        for part in path {
            let names = self.names(&actual)?;
            let found = (!names.contains(part))
                .then(|| names.iter().find(|name| name.eq_ignore_ascii_case(part)))
                .flatten()
                .unwrap_or(part)
                .clone();
            actual.push(found);
        }
        let Self::Folder { access, parts, .. } = self else {
            return Err(ArchiveError::MissingSidecar {
                kind: kind.label(),
                reference: path.join("/"),
                searched: Vec::new(),
                native: Box::new(OsString::from(path.join("/"))),
            });
        };
        let reference = match actual.as_slice() {
            [name] => SidecarReference::Derived(name.into()),
            _ => SidecarReference::Below(actual),
        };
        let file = parts.resolve(kind, reference, &[access.selected], &access.budget)?;
        Ok(Arc::new(PartSource::new(Arc::clone(parts), file)))
    }
}

/// What a volume says about the files it has.
#[derive(Clone, Copy, Debug)]
pub(super) struct Volume {
    /// Where the volume starts in the [`SetSource`], and its length.
    pub at: u64,
    pub length: u64,
    pub first: u32,
    pub last: u32,
    /// The offset and the length of what the volume has of its first file,
    /// which can go on from the volume before.
    pub first_part: (u64, u64),
    /// And of its last file, which can go on in the next volume.
    pub last_part: (u64, u64),
}

/// The most a volume says about its files.
pub(super) const VOLUME_HEAD: usize = 20 + 64;

impl Volume {
    /// `head` is the start of the volume, [`VOLUME_HEAD`] bytes if it has
    /// them. `None` when it is not a volume of a set of this version.
    pub(super) fn parse(head: &[u8], at: u64, length: u64, major: u32) -> Option<Self> {
        if Common::parse(head)?.major() != major {
            return None;
        }
        let word = |number: usize| {
            if major <= 5 {
                u32_at(head, 36 + 4 * number).map(u64::from)
            } else {
                u64_at(head, 36 + 8 * number)
            }
        };
        Some(Self {
            at,
            length,
            first: u32_at(head, 28)?,
            last: u32_at(head, 32)?,
            first_part: (word(0)?, word(2)?),
            last_part: (word(3)?, word(5)?),
        })
    }

    pub(super) fn has(&self, index: u32) -> bool {
        (self.first..=self.last).contains(&index)
    }
}

/// The files of a set one after another.
#[derive(Debug)]
pub(in crate::archive) struct SetSource {
    files: Vec<Arc<dyn ReadSource>>,
    /// Where each file starts.
    starts: Vec<u64>,
    length: u64,
    /// Those of the file the set was opened from.
    identity: SourceIdentity,
    origin: Option<Arc<ImageOrigin>>,
}

impl SetSource {
    /// `selected` is the file the set was opened from. Its download mark is
    /// the mark of the set.
    pub(in crate::archive) fn new(selected: &Arc<dyn ReadSource>) -> Result<Self, ArchiveError> {
        let origin = match selected.image_origin() {
            Some(origin) => Some(Arc::clone(origin)),
            None => selected.host_window().transpose()?.map(|host| {
                Arc::new(ImageOrigin {
                    path: host.path,
                    file: host.file,
                })
            }),
        };
        Ok(Self {
            files: Vec::new(),
            starts: Vec::new(),
            length: 0,
            identity: selected.identity().clone(),
            origin,
        })
    }

    /// Add a file and return where it starts.
    pub(in crate::archive) fn push(
        &mut self,
        file: Arc<dyn ReadSource>,
    ) -> Result<u64, ArchiveError> {
        let at = self.length;
        self.length = at
            .checked_add(file.len())
            .ok_or_else(|| ArchiveError::LimitExceeded("a set of more than 2^64 bytes".into()))?;
        self.starts.push(at);
        self.files.push(file);
        Ok(at)
    }

    pub(super) fn count(&self) -> usize {
        self.files.len()
    }
}

impl ReadSource for SetSource {
    fn len(&self) -> u64 {
        self.length
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        self.read_counted(offset, buffer, &mut 0)
    }

    fn read_counted(
        &self,
        offset: u64,
        buffer: &mut [u8],
        charged: &mut u64,
    ) -> Result<usize, ArchiveError> {
        if offset >= self.length || buffer.is_empty() {
            return Ok(0);
        }
        let index = self.starts.partition_point(|&start| start <= offset) - 1;
        let within = offset - self.starts[index];
        let left = usize::try_from(self.files[index].len() - within).unwrap_or(usize::MAX);
        let count = buffer.len().min(left);
        match self.files[index].read_counted(within, &mut buffer[..count], charged)? {
            // The file is shorter than when it was opened.
            0 => Err(ArchiveError::SourceChanged),
            read => Ok(read),
        }
    }

    fn identity(&self) -> &SourceIdentity {
        &self.identity
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.files
            .iter()
            .try_for_each(|file| file.check_unchanged())
    }

    fn image_origin(&self) -> Option<&Arc<ImageOrigin>> {
        self.origin.as_ref()
    }

    fn joined_parts(&self) -> usize {
        self.files.len()
    }

    fn set_files(&self) -> Vec<PathBuf> {
        self.files
            .iter()
            .flat_map(|file| file.set_files())
            .collect()
    }
}
