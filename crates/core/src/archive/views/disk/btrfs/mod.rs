//! Read Btrfs volumes. The volume is read as it is: its log is not replayed and
//! nothing is repaired. Written from the page "On-disk Format" of the
//! documentation of Btrfs, and from what `btrfs inspect-internal` shows.
mod data;
mod items;
mod map;
mod nodes;
mod sums;
mod volume;

use super::super::super::source::Beside;
use super::super::index::{Index, Piece, Span};
use super::filesystem::Problem;
use super::tree::{self, Facts, Part};
use crate::archive::source::ReadSource;
use crate::archive::{ArchiveError, FormatDetail};
pub(in crate::archive::views) use data::Data;
use items::{Folder, Inode};
pub(super) use volume::identify;
use volume::{FIRST, Id, TOP, Volume};

pub(super) const BTRFS: &str = "btrfs";
/// The view with all subvolumes.
pub(super) const SUBVOLUMES: &str = "btrfs-subvolumes";

pub(in crate::archive::views) fn is_btrfs(format: &str) -> bool {
    matches!(format, BTRFS | SUBVOLUMES)
}
/// Where the signature is, and its length.
pub(super) const SIGNATURE: (u64, usize) = (volume::MAGIC, 8);

/// Why a part of the volume is not read, inside of a sentence.
fn reason(error: ArchiveError) -> String {
    let reason = match error {
        ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_) => {
            Problem::of(error).map_or_else(|error| error.to_string(), |problem| problem.reason)
        }
        error => error.to_string(),
    };
    let reason = reason.trim_start_matches("Damaged: ");
    reason.trim_end_matches('.').to_owned()
}

/// List the subvolume that Linux mounts, or `all` of them in their folders.
pub(super) fn read(
    ix: &mut Index<'_>,
    whole: Span,
    beside: &Beside<'_>,
    all: bool,
) -> Result<(), ArchiveError> {
    ix.with_scratch(volume::CACHE, |ix| {
        let mut volume = Volume::read(ix, whole, beside)?;
        let mut names: Vec<String> = volume.subvolumes.keys().filter_map(|number| {
            let name = volume.name(*number)?;
            let shown = if *number == volume.default { ", the default one" } else { "" };
            Some(format!("{name} (number {number}{shown})"))
        }).take(MOST_NAMES + 1).collect();
        if names.len() > MOST_NAMES {
            names[MOST_NAMES] = "…".into();
        }
        if !names.is_empty() {
            ix.info.push(FormatDetail::list("Subvolumes", names));
        }
        let tree = if all { TOP } else { volume.default };
        if tree != TOP {
            let name = volume.name(tree).unwrap_or_default();
            ix.note(format!(
                "This is the subvolume “{name}”, which Linux mounts when no other is chosen. The view “Btrfs subvolumes” in Open As shows all of them."
            ));
        }
        let top = Id { tree, inode: FIRST, gone: 0 };
        tree::list(ix, &mut volume, top)?;
        Ok(())
    })
}

/// How many subvolumes Info shows.
const MOST_NAMES: usize = 200;

/// Whether the volume shows only one of its subvolumes.
pub(super) fn has_others(ix: &mut Index<'_>, whole: Span) -> Result<bool, ArchiveError> {
    ix.with_scratch(volume::CACHE, |ix| {
        Ok(Volume::read(ix, whole, &Beside::Alone)?.default != TOP)
    })
}

impl tree::Volume for Volume {
    type Id = Id;
    type Node = Inode;
    type Folder = Folder;

    fn node(&mut self, ix: &mut Index<'_>, id: Id) -> Result<Inode, ArchiveError> {
        Inode::read(ix, self, id)
    }

    fn facts(&self, node: &Inode) -> Facts {
        node.facts()
    }

    fn number(id: Id) -> String {
        match id {
            Id {
                tree: TOP,
                inode,
                gone: 0,
            } => inode.to_string(),
            Id {
                tree,
                inode,
                gone: 0,
            } => format!("{inode} in subvolume {tree}"),
            _ => "None".into(),
        }
    }

    fn folder(&mut self, _: &mut Index<'_>, node: &Inode) -> Result<Folder, ArchiveError> {
        Ok(Folder::open(node))
    }

    fn names(
        &mut self,
        ix: &mut Index<'_>,
        folder: &mut Folder,
    ) -> Result<Option<Part<Id>>, ArchiveError> {
        folder.next(ix, self)
    }

    fn contents(
        &mut self,
        ix: &mut Index<'_>,
        node: &Inode,
        _: bool,
    ) -> Result<Vec<Piece>, ArchiveError> {
        node.contents(ix, self)
    }

    fn target(
        &mut self,
        ix: &mut Index<'_>,
        node: &Inode,
        _: bool,
    ) -> Result<Vec<u8>, ArchiveError> {
        node.target(ix, self)
    }
}
