//! The other files of an archive that has several: where they are found, and
//! how they are read one after another.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{
    FileKey, ImageOrigin, PartFile, PartSource, Parts, ReadSource, Siblings, SidecarAccess,
    SidecarKind, SidecarReference, SourceIdentity, SourceLayer,
};
use crate::archive::{ArchiveError, EntryId};

/// The name of the innermost file that a source is.
pub(in crate::archive) fn name_of(source: &dyn ReadSource) -> String {
    let path = source
        .identity()
        .layers
        .iter()
        .rev()
        .find_map(|layer| match layer {
            SourceLayer::File { path, .. } => Some(path.as_str()),
            SourceLayer::Entry { name, .. } | SourceLayer::Host { name, .. } => Some(name),
            _ => None,
        })
        .unwrap_or_default();
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}

/// A file that was found, and what it is in a folder or in an archive.
pub(in crate::archive) struct Neighbor {
    pub source: Arc<dyn ReadSource>,
    pub file: Option<Arc<PartFile>>,
    pub entry: Option<EntryId>,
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
    /// The file that the user opened, as the first part of its set, and
    /// where to look for the others.
    pub fn selected(
        path: &Path,
        file: File,
        access: &'a SidecarAccess,
    ) -> Result<(Arc<dyn ReadSource>, Self), ArchiveError> {
        // The reader meters what it reads, so the parts count for themselves.
        let parts = Parts::new(Arc::clone(&access.resolver), Arc::default(), &access.budget);
        let selected = parts.push_selected(path, file)?;
        let source = Arc::new(PartSource::new(Arc::clone(&parts), selected));
        let beside = Self::Folder {
            access,
            parts,
            names: HashMap::new(),
        };
        Ok((source, beside))
    }

    /// The folder of an archive that is one file, which its reader opens
    /// itself: only the files beside it are parts.
    pub fn around(access: &'a SidecarAccess) -> Self {
        Self::Folder {
            access,
            parts: Parts::new(Arc::clone(&access.resolver), Arc::default(), &access.budget),
            names: HashMap::new(),
        }
    }

    /// The other partitions of the disk that the source is a partition of.
    pub fn partitions(&self) -> Result<Vec<Arc<dyn ReadSource>>, ArchiveError> {
        match self {
            Self::Archive(siblings) => siblings.partitions(),
            _ => Ok(Vec::new()),
        }
    }

    /// Whether the user can be asked for a file that is missing.
    pub fn asks(&self) -> bool {
        matches!(self, Self::Folder { .. })
    }

    pub fn parts(&self) -> Option<Arc<Parts>> {
        match self {
            Self::Folder { parts, .. } => Some(Arc::clone(parts)),
            _ => None,
        }
    }

    /// Whether a file was wanted from the folder and the folder may not be
    /// read.
    pub fn folder_refused(&self) -> bool {
        matches!(self, Self::Folder { access, .. } if access.budget.folder_refused())
    }

    /// The names of the files in the folder of the archive. Those in an
    /// archive are in lowercase, and are paths when they are in a folder.
    pub fn names_here(&mut self) -> Result<Vec<&str>, ArchiveError> {
        if let Self::Archive(siblings) = self {
            return Ok(siblings.paths().collect());
        }
        Ok(self.names(&[])?.iter().map(String::as_str).collect())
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
    pub fn open(
        &mut self,
        kind: SidecarKind,
        path: &[String],
    ) -> Result<Arc<dyn ReadSource>, ArchiveError> {
        if let Self::Archive(siblings) = self
            && let Some(source) = siblings.open(&path.join("/"))?
        {
            return Ok(source);
        }
        let selected = self.selected_key();
        self.find_beside(kind, path, selected.as_slice())
            .map(|found| found.source)
    }

    /// The folder where the paths of [`Self::find`] start for the file that
    /// was opened.
    pub fn folder(&self) -> Vec<String> {
        match self {
            Self::Archive(siblings) => siblings.folder(),
            _ => Vec::new(),
        }
    }

    /// The file that was opened, as a neighbor of the others.
    pub fn itself(&self, source: Arc<dyn ReadSource>) -> Neighbor {
        Neighbor {
            source,
            file: self.parts().and_then(|p| p.files().first().cloned()),
            entry: match self {
                Self::Archive(siblings) => Some(siblings.itself()),
                _ => None,
            },
        }
    }

    /// The identity of the file that the user opened.
    pub fn selected_key(&self) -> Option<FileKey> {
        match self {
            Self::Folder { access, .. } => Some(access.selected),
            _ => None,
        }
    }

    /// Whether the user chose a file for `name`.
    pub fn is_chosen(&self, name: &str) -> bool {
        let name = SidecarReference::Derived(name.into());
        matches!(self, Self::Folder { access, .. }
            if access.resolver.policy().chosen_path(&name).is_some())
    }

    /// The file at `path` from the folder of the file that the user opened, or
    /// from the root of the archive around it. It must not be one of `chain`.
    /// A path of one part can also be a whole path that the user chose a file
    /// for.
    pub fn find(
        &mut self,
        kind: SidecarKind,
        path: &[String],
        chain: &[FileKey],
    ) -> Result<Neighbor, ArchiveError> {
        if let Self::Archive(siblings) = self
            && let Some((entry, source)) = siblings.open_at(&path.join("/"))?
        {
            return Ok(Neighbor {
                source,
                file: None,
                entry: Some(entry),
            });
        }
        self.find_beside(kind, path, chain)
    }

    fn find_beside(
        &mut self,
        kind: SidecarKind,
        path: &[String],
        chain: &[FileKey],
    ) -> Result<Neighbor, ArchiveError> {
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
        let file = parts.resolve(kind, reference, chain, &access.budget)?;
        Ok(Neighbor {
            source: Arc::new(PartSource::new(Arc::clone(parts), Arc::clone(&file))),
            file: Some(file),
            entry: None,
        })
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
    /// How many of the first files are the archive. The others are no parts of
    /// it.
    own: usize,
}

impl SetSource {
    /// `selected` is the file the set was opened from. Its download mark is
    /// the mark of the set.
    pub fn new(selected: &Arc<dyn ReadSource>) -> Result<Self, ArchiveError> {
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
            own: usize::MAX,
        })
    }

    /// A set whose first `own` files are the whole archive. The others only
    /// lie beside it, so a move or a save of the archive leaves them alone.
    pub fn with_companions(
        selected: &Arc<dyn ReadSource>,
        own: usize,
    ) -> Result<Self, ArchiveError> {
        Ok(Self {
            own,
            ..Self::new(selected)?
        })
    }

    /// The same set with its first file under another name.
    pub fn rebound(&self, first: Arc<dyn ReadSource>) -> Result<Self, ArchiveError> {
        let mut set = Self {
            own: self.own,
            ..Self::new(&first)?
        };
        set.push(first)?;
        for file in self.files.iter().skip(1) {
            set.push(Arc::clone(file))?;
        }
        Ok(set)
    }

    /// The files that the archive is made of.
    fn own_files(&self) -> &[Arc<dyn ReadSource>] {
        &self.files[..self.files.len().min(self.own)]
    }

    /// Add a file and return where it starts.
    pub fn push(&mut self, file: Arc<dyn ReadSource>) -> Result<u64, ArchiveError> {
        let at = self.length;
        self.length = at
            .checked_add(file.len())
            .ok_or_else(|| ArchiveError::LimitExceeded("a set of more than 2^64 bytes".into()))?;
        self.starts.push(at);
        self.files.push(file);
        Ok(at)
    }

    pub fn count(&self) -> usize {
        self.files.len()
    }

    /// Which file has the byte at `offset`, and where in it the byte is.
    pub fn locate(&self, offset: u64) -> (usize, u64) {
        let index = self.starts.partition_point(|&start| start <= offset);
        let index = index.saturating_sub(1);
        let start = self.starts.get(index).copied().unwrap_or(0);
        (index, offset - start)
    }

    /// Fail with `SourceChanged` when the file that has the byte at `offset`
    /// is no longer the one that was opened.
    pub fn check_file_at(&self, offset: u64) -> Result<(), ArchiveError> {
        match self.files.get(self.locate(offset).0) {
            Some(file) => file.check_unchanged(),
            None => Ok(()),
        }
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
        let (index, within) = self.locate(offset);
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
        self.own_files().len()
    }

    fn set_files(&self) -> Vec<PathBuf> {
        self.own_files()
            .iter()
            .flat_map(|file| file.set_files())
            .collect()
    }
}
