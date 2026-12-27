//! Unix inode facts from a read-only image. The extraction policy handles
//! links and special records. An extraction restores a safe part of the mode when
//! it is asked to.
use super::super::index::{Index, Piece, bad};
use crate::archive::{ArchiveError, EntryId, EntryKind, EntryLink, FormatDetail};

pub(super) struct Inode {
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub modified: Option<u32>,
    pub device: Option<u32>,
}

impl Inode {
    pub fn publish(
        &self,
        ix: &mut Index<'_>,
        path: String,
        name: &[u8],
        at: u64,
        pieces: Vec<Piece>,
    ) -> Result<(), ArchiveError> {
        self.publish_with(ix, path, name, at, pieces, Vec::new())
            .map(drop)
    }

    /// Publish with `more` after the facts of every inode.
    pub fn publish_with(
        &self,
        ix: &mut Index<'_>,
        path: String,
        name: &[u8],
        at: u64,
        pieces: Vec<Piece>,
        more: Vec<FormatDetail>,
    ) -> Result<EntryId, ArchiveError> {
        let kind = match self.mode & 0xf000 {
            0x8000 => EntryKind::File,
            0x4000 => EntryKind::Directory,
            0xa000 => EntryKind::Symlink,
            0x1000 | 0x2000 | 0x6000 | 0xc000 => EntryKind::Special,
            _ => return Err(bad("unknown file type in inode")),
        };
        let mut details = vec![
            FormatDetail::new("Mode", format!("{:04o}", self.mode & 0o7777)),
            FormatDetail::new("User ID", self.uid.to_string()),
            FormatDetail::new("Group ID", self.gid.to_string()),
        ];
        if let Some(device) = self.device {
            details.push(FormatDetail::new("Device number", device.to_string()))
        }
        details.extend(more);
        let id = ix.add(path, name, at, pieces, details)?;
        let row = ix.row_mut(id);
        row.unix_mode = Some(self.mode);
        row.kind = kind;
        row.posix_permissions =
            matches!(kind, EntryKind::File | EntryKind::Directory).then_some(self.mode & 0o7777);
        row.is_directory = kind == EntryKind::Directory;
        if kind == EntryKind::Symlink {
            row.link = Some(EntryLink::Symbolic {
                target: None,
                directory: None,
                junction: false,
            });
        }
        if let Some(time) = self.modified {
            row.modified_time.utc_seconds = Some(i64::from(time));
            row.modified = row.modified_time.in_zone(&jiff::tz::TimeZone::UTC);
        }
        Ok(id)
    }
}
