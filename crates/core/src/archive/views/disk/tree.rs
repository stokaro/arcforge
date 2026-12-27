//! Go through the folders of a Unix file system and publish each item. What is
//! wrong with one item or one folder is said there, and the others are read.
use super::super::index::{Index, Piece, bad};
use super::filesystem::{self, Problem, apart};
use super::unix;
use crate::archive::{ArchiveError, EntryId, EntryKind, EntryLink, FormatDetail};
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;

const TYPE: u32 = 0xf000;
pub(super) const FILE: u32 = 0x8000;
pub(super) const FOLDER: u32 = 0x4000;
pub(super) const LINK: u32 = 0xa000;
/// No file system has longer targets.
const LONGEST_TARGET: u64 = 64 << 10;

/// A name in a folder.
pub(super) struct Name<Id> {
    pub id: Id,
    /// The type of the item as the bits of a mode, when the folder has it.
    pub kind: Option<u32>,
    pub raw: Vec<u8>,
}

/// Some of the names in a folder, and why others can be missing.
pub(super) struct Part<Id> {
    pub names: Vec<Name<Id>>,
    pub problem: Option<String>,
}

/// What an inode says.
#[derive(Default)]
pub(super) struct Facts {
    /// Its offset in the image.
    pub at: u64,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub links: u64,
    pub size: u64,
    /// Seconds since 1970 and nanoseconds.
    pub modified: (i64, u32),
    pub device: Option<(u64, u64)>,
    pub details: Vec<FormatDetail>,
    /// Why the contents are not read, although nothing is damaged.
    pub unread: Option<Problem>,
    pub warnings: Vec<String>,
}

pub(super) trait Volume {
    type Id: Copy + Eq + Hash;
    type Node;
    /// Where a folder is read.
    type Folder;

    fn node(&mut self, ix: &mut Index<'_>, id: Self::Id) -> Result<Self::Node, ArchiveError>;
    fn facts(&self, node: &Self::Node) -> Facts;
    /// The number that Info shows for an item.
    fn number(id: Self::Id) -> String;
    fn folder(
        &mut self,
        ix: &mut Index<'_>,
        node: &Self::Node,
    ) -> Result<Self::Folder, ArchiveError>;
    /// The next names of a folder.
    fn names(
        &mut self,
        ix: &mut Index<'_>,
        folder: &mut Self::Folder,
    ) -> Result<Option<Part<Self::Id>>, ArchiveError>;
    /// The data of a file. It is the `first` name of the file.
    fn contents(
        &mut self,
        ix: &mut Index<'_>,
        node: &Self::Node,
        first: bool,
    ) -> Result<Vec<Piece>, ArchiveError>;
    /// The target of a symbolic link.
    fn target(
        &mut self,
        ix: &mut Index<'_>,
        node: &Self::Node,
        first: bool,
    ) -> Result<Vec<u8>, ArchiveError>;
}

/// A folder whose names are to be read.
struct Folder<Node> {
    node: Node,
    path: String,
    /// Its own entry. The top folder has none.
    entry: Option<EntryId>,
}

struct Walk<'a, V: Volume> {
    volume: &'a mut V,
    queue: VecDeque<Folder<V::Node>>,
    folders: HashSet<V::Id>,
    /// The first name of each item that is no folder, and why it is not read.
    /// Its other names are not read either then.
    files: HashMap<V::Id, (EntryId, Option<Problem>)>,
    items: Vec<(EntryId, V::Id)>,
    /// How many names are no UTF-8.
    odd: u64,
}

/// List everything below the folder `top`. The result is every entry with its
/// inode.
pub(super) fn list<V: Volume>(
    ix: &mut Index<'_>,
    volume: &mut V,
    top: V::Id,
) -> Result<Vec<(EntryId, V::Id)>, ArchiveError> {
    let node = volume.node(ix, top)?;
    if volume.facts(&node).mode & TYPE != FOLDER {
        return Err(bad("the top folder of the volume is no folder"));
    }
    let mut walk = Walk {
        volume,
        queue: VecDeque::from([Folder {
            node,
            path: String::new(),
            entry: None,
        }]),
        folders: HashSet::from([top]),
        files: HashMap::new(),
        items: Vec::new(),
        odd: 0,
    };
    while let Some(folder) = walk.queue.pop_front() {
        walk.folder(ix, &folder)?;
    }
    filesystem::note_names(ix, walk.odd, "UTF-8");
    Ok(walk.items)
}

impl<V: Volume> Walk<'_, V> {
    fn folder(&mut self, ix: &mut Index<'_>, folder: &Folder<V::Node>) -> Result<(), ArchiveError> {
        let mut problem = None;
        let mut long = 0;
        match self.names(ix, folder, &mut problem, &mut long) {
            Ok(()) => {}
            // Without the top folder there is nothing to show.
            Err(error) if folder.entry.is_none() && ix.is_empty() => return Err(error),
            Err(error) => {
                problem.get_or_insert(Problem::of(error)?.reason);
            }
        }
        if let Some(reason) = problem {
            let reason = reason.trim_start_matches("Damaged: ").trim_end_matches('.');
            filesystem::damaged_folder(ix, &folder.path, folder.entry, reason);
        }
        if long > 0 {
            filesystem::long_paths(ix, folder.entry, long)?;
        }
        Ok(())
    }

    fn names(
        &mut self,
        ix: &mut Index<'_>,
        folder: &Folder<V::Node>,
        problem: &mut Option<String>,
        long: &mut u64,
    ) -> Result<(), ArchiveError> {
        let mut place = self.volume.folder(ix, &folder.node)?;
        while let Some(part) = self.volume.names(ix, &mut place)? {
            if problem.is_none() {
                *problem = part.problem;
            }
            for name in part.names {
                if !self.item(ix, folder, &name)? {
                    *long += 1;
                }
            }
        }
        Ok(())
    }

    /// Publish one name. `false` when its path is too long.
    fn item(
        &mut self,
        ix: &mut Index<'_>,
        folder: &Folder<V::Node>,
        name: &Name<V::Id>,
    ) -> Result<bool, ArchiveError> {
        ix.check_count(1)?;
        let (text, valid) = filesystem::component(&name.raw);
        let path = match filesystem::unix_path(&folder.path, &text) {
            Ok(path) => path,
            Err(ArchiveError::Unsupported(_)) => return Ok(false),
            Err(error) => return Err(error),
        };
        let node = if self.folders.contains(&name.id) {
            Err(Problem::of(bad(
                "the same folder is in another place as well",
            ))?)
        } else {
            apart(self.volume.node(ix, name.id))?
        };
        let id = match node {
            Ok(node) => self.publish(ix, path, name, node)?,
            Err(problem) => {
                let details = vec![FormatDetail::new("Inode", V::number(name.id))];
                let id = ix.add(path, &name.raw, 0, vec![problem.piece(None)], details)?;
                let row = ix.row_mut(id);
                (row.kind, row.is_directory) = match name.kind {
                    Some(FOLDER) => (EntryKind::Directory, true),
                    None | Some(FILE | LINK) => (EntryKind::File, false),
                    Some(_) => (EntryKind::Special, false),
                };
                id
            }
        };
        ix.retain(2 * size_of::<(EntryId, V::Id)>() as u64)?;
        self.items.push((id, name.id));
        self.odd += u64::from(!valid);
        Ok(true)
    }

    fn publish(
        &mut self,
        ix: &mut Index<'_>,
        path: String,
        name: &Name<V::Id>,
        node: V::Node,
    ) -> Result<EntryId, ArchiveError> {
        let facts = self.volume.facts(&node);
        let known = self.files.get(&name.id).cloned();
        let kind = facts.mode & TYPE;
        let first = known.is_none();
        let mut target = None;
        let pieces = match (&known, &facts.unread) {
            (Some((_, Some(problem))), _) | (_, Some(problem)) => Err(problem.clone()),
            _ => apart(match kind {
                FILE => self.volume.contents(ix, &node, first),
                LINK if facts.size == 0 || facts.size > LONGEST_TARGET => {
                    Err(bad("the target of the link has a wrong length"))
                }
                LINK => self.volume.target(ix, &node, first).map(|bytes| {
                    target = String::from_utf8(bytes.clone()).ok();
                    vec![Piece::Ready(bytes)]
                }),
                _ => Ok(Vec::new()),
            })?,
        };
        let (pieces, problem) = match pieces {
            Ok(pieces) => (pieces, None),
            Err(problem) => {
                // A size past every limit is a part of the damage.
                let size = (kind == FILE && facts.size < 1 << 60).then_some(facts.size);
                (vec![problem.clone().piece(size)], Some(problem))
            }
        };
        let mut details = vec![FormatDetail::new("Inode", V::number(name.id))];
        details.extend(facts.details);
        if kind != FOLDER && facts.links > 1 {
            details.push(FormatDetail::new(
                "Hard links",
                format!("{} names of this file on the volume", facts.links),
            ));
        }
        if let Some((major, minor)) = facts.device {
            details.push(FormatDetail::new("Device", format!("{major}, {minor}")));
        }
        let (seconds, nanoseconds) = facts.modified;
        if let Ok(time) = jiff::Timestamp::new(seconds, nanoseconds as i32)
            && nanoseconds != 0
        {
            details.push(FormatDetail::new("Exact time", time.to_string()));
        }
        let inode = unix::Inode {
            mode: facts.mode,
            uid: facts.uid,
            gid: facts.gid,
            modified: None,
            device: None,
        };
        let id = inode.publish_with(ix, path.clone(), &name.raw, facts.at, pieces, details)?;
        let row = ix.row_mut(id);
        row.modified_time.utc_seconds = Some(seconds);
        row.modified = row.modified_time.in_zone(&jiff::tz::TimeZone::UTC);
        if let Some(EntryLink::Symbolic { target: shown, .. }) = &mut row.link {
            *shown = target;
        }
        row.warnings.extend(facts.warnings);
        // The type is stored twice. Linux goes by the inode.
        if name.kind.is_some_and(|named| named != kind) {
            row.warnings
                .push("Its folder gives it another type than its inode.".into());
        }
        if kind == FOLDER {
            ix.retain((size_of::<Folder<V::Node>>() + path.len() + 1024) as u64)?;
            self.folders.insert(name.id);
            self.queue.push_back(Folder {
                node,
                path,
                entry: Some(id),
            });
        } else if let Some((source, _)) = known {
            if kind == FILE {
                row.link = Some(EntryLink::HardLink { source });
            }
        } else {
            ix.retain(64)?;
            self.files.insert(name.id, (id, problem));
        }
        Ok(id)
    }
}
