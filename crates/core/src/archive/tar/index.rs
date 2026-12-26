//! The member index of an opened TAR.
//!
//! Opening a file the user chose has no entry or metadata limit, so the
//! index must not grow without bound in memory. A small one stays in
//! memory. Once the members held reach [`SPILL_AT`] bytes they stay there,
//! and every later member goes to a file in a private folder of the
//! process's ArcForge session, the same place as the other private
//! temporary data, with only the place of each record in memory. Moving
//! the members already held to the file as well stopped the listing for
//! a fifth of a second with nothing to report (#563). The file is unlinked
//! as soon as it is created on Unix and deleted when it is closed on
//! Windows; the folder is removed with the document. After a crash only
//! the folder can remain, and the next start's scan offers to delete it.
//! The volume keeps its free-space reserve.

use std::borrow::Cow;
use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::sync::{Mutex, PoisonError};

use super::super::ArchiveError;
use super::super::free_space::{check_needed, volume_space};
use super::super::source::ListedFolder;
use super::super::temporary::{PrivateFolder, Sensitivity};
use super::header::HeaderFormat;
use super::parse::{Member, Role};

/// Bytes of members kept in memory before later members go to a file.
const SPILL_AT: u64 = 64 * 1024 * 1024;

/// Written bytes between two checks of the volume's free space.
pub(in crate::archive) const SPACE_CHECK: u64 = 32 * 1024 * 1024;

#[cfg(test)]
thread_local! {
    /// A lower threshold for tests on this thread.
    static TEST_SPILL_AT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// Move the indexes this thread builds to a file once they hold `bytes`.
#[cfg(test)]
pub(super) fn spill_at_for_tests(bytes: Option<u64>) {
    TEST_SPILL_AT.with(|cell| cell.set(bytes));
    LAST_SPILL_FOLDER.with(|cell| *cell.borrow_mut() = None);
}

#[cfg(test)]
thread_local! {
    /// The private folder of the latest index this thread moved to a file.
    static LAST_SPILL_FOLDER: std::cell::RefCell<Option<std::path::PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// The private folder of the latest index this thread moved to a file.
#[cfg(test)]
pub(super) fn last_spill_folder_for_tests() -> Option<std::path::PathBuf> {
    LAST_SPILL_FOLDER.with(|cell| cell.borrow().clone())
}

fn spill_at() -> u64 {
    #[cfg(test)]
    if let Some(bytes) = TEST_SPILL_AT.with(std::cell::Cell::get) {
        return bytes;
    }
    SPILL_AT
}

/// What one member costs in memory, roughly.
fn cost(member: &Member) -> u64 {
    let strings: usize = member
        .xattrs
        .items
        .iter()
        .map(|(name, _)| name.len() + 32)
        .chain(member.acls.items.iter().map(String::len))
        .chain(member.other_keys.items.iter().map(String::len))
        .chain(member.warnings.iter().map(String::len))
        .sum();
    let map = member
        .sparse
        .as_ref()
        .map_or(0, |sparse| sparse.map.inline_len() * 16);
    (size_of::<Member>()
        + member.name.len()
        + member.link.len()
        + member.uname.len()
        + member.gname.len()
        + strings
        + map) as u64
}

#[derive(Debug)]
struct Spill {
    file: Mutex<File>,
    /// Where each record starts. The next start, or `length`, ends it.
    starts: Vec<u64>,
    length: u64,
    /// Open while the listing adds members.
    writer: Option<BufWriter<File>>,
    unchecked: u64,
    /// Declared after the file handles, so they close before the folder is
    /// removed: Windows deletes the file when its last handle closes and
    /// refuses to remove a folder that still holds it.
    _folder: ListedFolder,
}

/// Every member of a listing, in archive order.
#[derive(Debug, Default)]
pub(super) struct MemberIndex {
    memory: Vec<Member>,
    held: u64,
    spill: Option<Spill>,
    /// Some member uses a GNU extension.
    pub any_gnu: bool,
    /// Some member has holes.
    pub any_sparse: bool,
    /// Some member has PAX records, or the archive has a global header.
    pub any_pax: bool,
    /// Every header is a Seventh Edition header.
    pub all_v7: bool,
    /// PAX global headers.
    pub globals: u64,
}

impl MemberIndex {
    pub(super) fn new() -> Self {
        Self {
            all_v7: true,
            ..Self::default()
        }
    }

    pub(super) fn len(&self) -> usize {
        self.memory.len() + self.spill.as_ref().map_or(0, |spill| spill.starts.len())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether some members are in a file.
    #[cfg(test)]
    pub(super) fn spilled(&self) -> bool {
        self.spill.is_some()
    }

    pub(super) fn push(&mut self, member: Member) -> Result<(), ArchiveError> {
        self.any_gnu |= member.gnu;
        self.any_sparse |= member.sparse.is_some();
        self.any_pax |= member.pax || member.role == Role::Global;
        self.all_v7 &= member.format == HeaderFormat::V7;
        self.globals += u64::from(member.role == Role::Global);
        if let Some(spill) = &mut self.spill {
            return spill.write(&member);
        }
        self.held = self.held.saturating_add(cost(&member));
        self.memory.push(member);
        if self.held > spill_at() {
            self.memory.shrink_to_fit();
            self.spill = Some(Spill::new()?);
        }
        Ok(())
    }

    /// End the listing: the members written to a file can be read.
    pub(super) fn seal(&mut self) -> Result<(), ArchiveError> {
        if let Some(spill) = &mut self.spill
            && let Some(writer) = spill.writer.take()
        {
            writer
                .into_inner()
                .map_err(|error| ArchiveError::from(error.into_error()))?;
        }
        Ok(())
    }

    /// The member at `index`.
    pub(super) fn get(&self, index: usize) -> Result<Cow<'_, Member>, ArchiveError> {
        if let Some(member) = self.memory.get(index) {
            return Ok(Cow::Borrowed(member));
        }
        let index = index - self.memory.len();
        let Some(spill) = &self.spill else {
            return Err(ArchiveError::InvalidArchive("no such TAR member".into()));
        };
        let start = *spill
            .starts
            .get(index)
            .ok_or_else(|| ArchiveError::InvalidArchive("no such TAR member".into()))?;
        let end = spill.starts.get(index + 1).copied().unwrap_or(spill.length);
        let mut bytes = vec![0; usize::try_from(end - start).map_err(|_| index_damaged())?];
        let mut file = spill.file.lock().unwrap_or_else(PoisonError::into_inner);
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut bytes)?;
        drop(file);
        serde_json::from_slice(&bytes)
            .map(Cow::Owned)
            .map_err(|_| index_damaged())
    }

    /// Call `visit` with each member in order, reading a file index once
    /// from its start.
    pub(super) fn for_each(
        &self,
        mut visit: impl FnMut(usize, &Member) -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        for (index, member) in self.memory.iter().enumerate() {
            visit(index, member)?;
        }
        let Some(spill) = &self.spill else {
            return Ok(());
        };
        let held = self.memory.len();
        let mut file = spill.file.lock().unwrap_or_else(PoisonError::into_inner);
        file.seek(SeekFrom::Start(0))?;
        let mut reader = BufReader::with_capacity(256 * 1024, &mut *file);
        let mut bytes = Vec::new();
        for (index, &start) in spill.starts.iter().enumerate() {
            let end = spill.starts.get(index + 1).copied().unwrap_or(spill.length);
            bytes.resize(
                usize::try_from(end - start).map_err(|_| index_damaged())?,
                0,
            );
            reader.read_exact(&mut bytes)?;
            let member: Member = serde_json::from_slice(&bytes).map_err(|_| index_damaged())?;
            visit(held + index, &member)?;
        }
        Ok(())
    }
}

fn index_damaged() -> ArchiveError {
    ArchiveError::Io("the temporary TAR index could not be read back".into())
}

/// A new private folder of the process's session for `purpose`, with one
/// file in it, checked against the volume's free-space reserve. A TAR has
/// no encryption of its own, but one inside an encrypted ZIP or RAR is read
/// from a decrypted copy, so its names and data in the folder are decrypted
/// too: the folder is always marked sensitive, and so is the copy of a
/// checksum list, which names files of an archive. It is listed with the
/// private copies, so a CLI interrupted by a signal removes it before it
/// removes its session folder.
pub(in crate::archive) fn spill_file(purpose: &str) -> Result<(ListedFolder, File), ArchiveError> {
    let (folder, file) = nameless_file(purpose)?;
    check_needed(volume_space(&file), SPACE_CHECK)?;
    Ok((folder, file))
}

/// The same for a file that stays empty.
pub(in crate::archive) fn nameless_file(
    purpose: &str,
) -> Result<(ListedFolder, File), ArchiveError> {
    ListedFolder::create(purpose, Sensitivity::Sensitive, private_file)
}

impl Spill {
    fn new() -> Result<Self, ArchiveError> {
        let (folder, file) = spill_file("tar-index")?;
        #[cfg(test)]
        LAST_SPILL_FOLDER.with(|cell| *cell.borrow_mut() = Some(folder.path().to_path_buf()));
        Ok(Self {
            writer: Some(BufWriter::with_capacity(256 * 1024, file.try_clone()?)),
            file: Mutex::new(file),
            starts: Vec::new(),
            length: 0,
            unchecked: 0,
            _folder: folder,
        })
    }

    fn write(&mut self, member: &Member) -> Result<(), ArchiveError> {
        let bytes = serde_json::to_vec(member)
            .map_err(|error| ArchiveError::Io(format!("the TAR index: {error}")))?;
        let writer = self
            .writer
            .as_mut()
            .ok_or_else(|| ArchiveError::Io("the TAR index is sealed".into()))?;
        if self.unchecked >= SPACE_CHECK {
            self.unchecked = 0;
            check_needed(volume_space(writer.get_ref()), SPACE_CHECK)?;
        }
        writer.write_all(&bytes)?;
        self.starts.push(self.length);
        self.length += bytes.len() as u64;
        self.unchecked += bytes.len() as u64;
        Ok(())
    }
}

/// The file in `folder`, which only this user can reach. It is
/// unlinked at once on Unix, so only the open handle keeps it, and opened
/// for deletion on close and without sharing on Windows.
fn private_file(folder: &PrivateFolder) -> std::io::Result<File> {
    let path = folder.path().join("data");
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_FLAG_DELETE_ON_CLOSE`.
        const DELETE_ON_CLOSE: u32 = 0x0400_0000;
        options.custom_flags(DELETE_ON_CLOSE).share_mode(0);
    }
    let file = options.open(&path)?;
    #[cfg(unix)]
    std::fs::remove_file(&path)?;
    Ok(file)
}
