use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Instant;

use super::{FolderIndex, FolderItem, FolderPlatform, ItemId, Omission, names::with_suffix};
use crate::archive::{
    ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveSnapshot, CancellationToken, EntryKind,
    EntryLink, ExtractionLimits, ModifiedTime, SkipReason, extraction::LinkTarget,
};

#[derive(Clone, Copy)]
struct Work<'a> {
    cancel: &'a CancellationToken,
    deadline: Option<Instant>,
}

impl Work<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if self.deadline.is_some_and(|end| Instant::now() >= end) {
            return Err(ArchiveError::LimitExceeded("folder index time".into()));
        }
        Ok(())
    }
}

pub(super) fn build(
    snapshot: &ArchiveSnapshot,
    platform: FolderPlatform,
    limits: &ExtractionLimits,
    cancel: &CancellationToken,
) -> Result<FolderIndex, ArchiveError> {
    let work = Work {
        cancel,
        deadline: limits.stream.deadline(Instant::now()),
    };
    work.check()?;
    snapshot.require(ArchiveCapability::List)?;
    if snapshot.entries.len() as u64 > limits.stream.max_entries {
        return Err(ArchiveError::LimitExceeded(
            "folder index entry count".into(),
        ));
    }
    let tree = FolderIndex {
        platform,
        snapshot_id: snapshot.id.clone(),
        revision: snapshot.metadata_revision.clone(),
        items: vec![FolderItem::directory(None, "", false)],
        by_entry: vec![None; snapshot.entries.len()],
        children: Vec::new(),
        omissions: Vec::new(),
    };
    let mut builder = Builder {
        snapshot,
        tree,
        name_budget: limits.max_plan_bytes,
        ordered: BTreeMap::new(),
        ambiguous: HashSet::new(),
        ordinary_items: 0,
        directories: HashMap::new(),
        counters: HashMap::new(),
        own: None,
        limits,
        work,
    };
    // A symbolic link may name a later entry. Build the ordinary files
    // and their directories first. Do not retain another list of entries.
    let mut has_links = false;
    for (ordinal, entry) in snapshot.entries.iter().enumerate() {
        work.check()?;
        if entry.id != ordinal as u64 {
            return Err(ArchiveError::InvalidArchive(
                "invalid folder entry ordinal".into(),
            ));
        }
        if entry.is_top_folder() {
            continue;
        }
        if entry.kind == EntryKind::Symlink {
            has_links = true;
        } else {
            builder.add(entry)?;
        }
    }
    if has_links {
        // A later link or one of its implied parents can collide with an
        // ordinary item. Find those collisions before accepting any link.
        builder.ordinary_items = builder.tree.items.len();
        for entry in &snapshot.entries {
            work.check()?;
            if entry.kind == EntryKind::Symlink && platform != FolderPlatform::Windows {
                builder.mark_link_conflict(entry)?;
            }
        }
        for entry in &snapshot.entries {
            work.check()?;
            if entry.kind == EntryKind::Symlink {
                builder.add(entry)?;
            }
        }
        builder
            .tree
            .omissions
            .sort_unstable_by_key(|&(entry, _)| entry);
    }
    builder.finish()
}

struct Builder<'a> {
    snapshot: &'a ArchiveSnapshot,
    tree: FolderIndex,
    name_budget: usize,
    // Use original components to identify an implicit folder, even when
    // two different folders have the same displayed name on this system.
    directories: HashMap<(ItemId, &'a str), ItemId>,
    ordered: BTreeMap<(ItemId, Box<str>), ItemId>,
    ambiguous: HashSet<ItemId>,
    ordinary_items: usize,
    counters: HashMap<(ItemId, Box<str>), usize>,
    /// The keys of the paths whose last name is shown as it is, by their
    /// path in the archive. Made when the first name has to change: an
    /// extraction gives no such name to another item either.
    own: Option<HashSet<String>>,
    limits: &'a ExtractionLimits,
    work: Work<'a>,
}

impl FolderItem {
    fn directory(parent: Option<ItemId>, name: &str, renamed: bool) -> Self {
        Self {
            parent,
            source: None,
            kind: EntryKind::Directory,
            size: None,
            modified: ModifiedTime::default(),
            mode: None,
            encrypted: false,
            data_entry: None,
            name: name.into(),
            folded: None,
            link_target: None,
            renamed,
            children: 0..0,
        }
    }
}

/// What can be determined from metadata alone. A ZIP link whose target is
/// member data needs a verified read before it can be offered.
fn content<'a>(
    tree: &FolderIndex,
    entry: &'a ArchiveEntry,
) -> Result<(Option<ItemId>, Option<&'a str>), Omission> {
    match (entry.kind, &entry.link) {
        (EntryKind::Directory | EntryKind::File, None) => Ok((None, None)),
        (EntryKind::File, Some(EntryLink::HardLink { source } | EntryLink::Copy { source })) => {
            // The provider requires an earlier entry. Its own chain has
            // already been resolved. Never walk a chain per directory read.
            let prior = tree
                .for_entry(*source)
                .filter(|id| tree.items[id.index()].kind == EntryKind::File)
                .ok_or(Omission::UnsupportedLink)?;
            Ok((Some(prior), None))
        }
        (
            EntryKind::Symlink,
            Some(EntryLink::Symbolic {
                target: Some(target),
                junction: false,
                ..
            }),
        ) if tree.platform != FolderPlatform::Windows && !entry.encrypted => {
            Ok((None, Some(target)))
        }
        (EntryKind::Special, _) => Err(Omission::SpecialFile),
        _ => Err(Omission::UnsupportedLink),
    }
}

impl<'a> Builder<'a> {
    fn add(&mut self, entry: &'a ArchiveEntry) -> Result<(), ArchiveError> {
        let path = self.tree.platform.path(entry, self.limits);
        let prepared = path.and_then(|(raw, mapped)| {
            let (data, link) = content(&self.tree, entry)?;
            if let Some(target) = link {
                self.check_target(raw, target)?;
            }
            Ok((raw, mapped, data, link))
        });
        let (raw, mapped, data, link) = match prepared {
            Ok(values) => values,
            Err(reason) => {
                self.tree.omissions.push((entry.id, reason));
                return Ok(());
            }
        };
        let mut id = ItemId::ROOT;
        let mut path_len = 0usize;
        // How much of `raw` is the folder that the item is in.
        let mut above = 0usize;
        let mut parts = raw.split('/').zip(mapped.split('/')).peekable();
        while let Some((original, name)) = parts.next() {
            self.work.check()?;
            let directory = parts.peek().is_some() || entry.kind == EntryKind::Directory;
            let parent = id;
            id = if directory && let Some(&known) = self.directories.get(&(parent, original)) {
                known
            } else {
                let added = self.insert(parent, (&raw[..above], original), name, directory)?;
                if directory {
                    self.directories.insert((parent, original), added);
                }
                added
            };
            above += original.len() + 1;
            let component = self.tree.items[id.index()].name();
            path_len =
                path_len.saturating_add(component.len() + usize::from(parent != ItemId::ROOT));
            if path_len > self.limits.max_path_bytes {
                return Err(ArchiveError::LimitExceeded(
                    "folder index path length".into(),
                ));
            }
        }
        if self.tree.items[id.index()].source.is_some() {
            self.ambiguous.insert(id);
            self.tree
                .omissions
                .push((entry.id, Omission::DuplicateDirectory));
            return Ok(());
        }
        self.charge(link.map_or(0, str::len))?;
        let (data_entry, size, encrypted) = if let Some(data) = data {
            let payload = &self.tree.items[data.index()];
            (
                payload.data_entry,
                payload.size,
                entry.encrypted || payload.encrypted,
            )
        } else {
            (
                (entry.kind == EntryKind::File
                    && self.snapshot.session.extraction_skip(entry.id)
                        != Some(SkipReason::NotRead))
                .then_some(entry.id),
                entry.recorded_size(),
                entry.encrypted,
            )
        };
        let item = &mut self.tree.items[id.index()];
        item.source = Some(entry.id);
        item.data_entry = data_entry;
        item.kind = entry.kind;
        item.size = size;
        item.modified = entry.modified_time;
        item.mode = entry.posix_permissions.map(|mode| mode & 0o555);
        item.encrypted = encrypted;
        item.link_target = link.map(Into::into);
        self.tree.by_entry[entry.id as usize] = Some(id);
        Ok(())
    }

    // Follow exact source directories just as add() will. If the first
    // missing component has an existing display key, the two names will
    // occupy different slots. Neither can be a reliable link target.
    fn mark_link_conflict(&mut self, entry: &ArchiveEntry) -> Result<(), ArchiveError> {
        let platform = self.tree.platform;
        let Ok((path, _)) = platform.path(entry, self.limits) else {
            return Ok(());
        };
        let mut parent = ItemId::ROOT;
        let mut parts = path.split('/').peekable();
        while let Some(name) = parts.next() {
            self.work.check()?;
            if parts.peek().is_some()
                && let Some(&known) = self.directories.get(&(parent, name))
            {
                parent = known;
                continue;
            }
            let key = platform.key(name).into_owned().into_boxed_str();
            if let Some(&taken) = self.ordered.get(&(parent, key)) {
                self.ambiguous.insert(taken);
            }
            break;
        }
        Ok(())
    }

    /// A target is a path in the archive. A collision suffix must never
    /// turn an absent or ambiguous name into a reference to another file.
    /// Do not traverse a symbolic link, even when it points inside the tree.
    fn check_target(&self, path: &str, text: &str) -> Result<(), Omission> {
        let target = LinkTarget::check(text, path.matches('/').count(), self.limits.max_path_bytes)
            .map_err(|_| Omission::UnsupportedLink)?;
        let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
        let mut id = ItemId::ROOT;
        for name in target
            .resolve(parent)
            .split('/')
            .filter(|name| !name.is_empty())
        {
            let key = self.tree.platform.key(name).into_owned().into_boxed_str();
            id = *self
                .ordered
                .get(&(id, key))
                .ok_or(Omission::UnsupportedLink)?;
            let item = &self.tree.items[id.index()];
            if id.get() > self.ordinary_items || item.renamed || self.ambiguous.contains(&id) {
                return Err(Omission::UnsupportedLink);
            }
        }
        // Keep the original text. A trailing slash or dot requires a
        // directory even though resolve() omits those components.
        if (text.ends_with('/') || text.ends_with("/."))
            && self.tree.items[id.index()].kind != EntryKind::Directory
        {
            return Err(Omission::UnsupportedLink);
        }
        Ok(())
    }

    fn charge(&mut self, bytes: usize) -> Result<(), ArchiveError> {
        self.name_budget = self
            .name_budget
            .checked_sub(bytes)
            .ok_or_else(|| ArchiveError::LimitExceeded("folder index names and keys".into()))?;
        Ok(())
    }

    /// Whether an entry of the archive has the path `path` and is shown by
    /// its name.
    fn is_own(&mut self, path: &str) -> Result<bool, ArchiveError> {
        let platform = self.tree.platform;
        if self.own.is_none() {
            let mut own = HashSet::new();
            for entry in &self.snapshot.entries {
                self.work.check()?;
                let Ok((raw, shown)) = platform.path(entry, self.limits) else {
                    continue;
                };
                let ends = raw.match_indices('/').map(|(at, _)| at);
                let names = raw.split('/').zip(shown.split('/'));
                for (end, (name, shown)) in ends.chain([raw.len()]).zip(names) {
                    if name == shown {
                        let key = platform.key(&raw[..end]);
                        if !own.contains(&*key) {
                            self.charge(key.len())?;
                            own.insert(key.into_owned());
                        }
                    }
                }
            }
            self.own = Some(own);
        }
        let own = self.own.as_ref().expect("made above");
        Ok(own.contains(&*platform.key(path)))
    }

    /// Add an item to `parent`. In the archive it is `original` in the folder
    /// `above`, which ends with a slash unless it is empty.
    fn insert(
        &mut self,
        parent: ItemId,
        (above, original): (&str, &str),
        name: &str,
        directory: bool,
    ) -> Result<ItemId, ArchiveError> {
        if self.ordered.len() >= self.limits.max_output_paths {
            return Err(ArchiveError::LimitExceeded(
                "folder index item count".into(),
            ));
        }
        let platform = self.tree.platform;
        let mut visible = name.to_owned();
        let mut key = (parent, platform.key(name).into_owned().into_boxed_str());
        let taken = self.ordered.get(&key).copied();
        if let Some(taken) = taken {
            self.ambiguous.insert(taken);
        }
        if taken.is_some() || (name != original && self.is_own(&format!("{above}{name}"))?) {
            // Remember the next candidate so 100,000 identical filenames
            // take 100,000 increments, not a fresh scan for each item.
            // A folder has its number in another place than a file.
            let mut first = key.clone();
            if directory {
                first.1 = format!("{}/", first.1).into();
            }
            let mut counter = self.counters.get(&first).copied().unwrap_or(0);
            loop {
                self.work.check()?;
                counter = counter
                    .checked_add(1)
                    .ok_or_else(|| ArchiveError::LimitExceeded("folder alias count".into()))?;
                visible = with_suffix(name, &format!(" ({counter})"), directory);
                key = (parent, platform.key(&visible).into_owned().into_boxed_str());
                if !self.ordered.contains_key(&key) && !self.is_own(&format!("{above}{visible}"))? {
                    break;
                }
            }
            if self.counters.insert(first, counter).is_none() {
                self.charge(name.len())?;
            }
        }
        self.charge(visible.len())?;
        self.charge(key.1.len())?;
        let id = self
            .tree
            .items
            .len()
            .checked_add(1)
            .and_then(ItemId::new)
            .ok_or_else(|| ArchiveError::LimitExceeded("folder item ID".into()))?;
        self.ordered.insert(key, id);
        self.tree.items.push(FolderItem::directory(
            Some(parent),
            &visible,
            visible != original,
        ));
        Ok(id)
    }

    fn finish(mut self) -> Result<FolderIndex, ArchiveError> {
        self.tree.children.reserve(self.ordered.len());
        for ((parent, key), id) in self.ordered {
            self.work.check()?;
            let item = &mut self.tree.items[id.index()];
            if item.name != key {
                item.folded = Some(key);
            }
            let start = self.tree.children.len();
            self.tree.children.push(id);
            let range = &mut self.tree.items[parent.index()].children;
            if range.start == range.end {
                range.start = start;
            }
            range.end = start + 1;
        }
        self.work.check()?;
        Ok(self.tree)
    }
}
