//! Review explicit losses from a ZIP before staging portable cleanup.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::editing::effective_name;
use super::extraction::{portable_collision_key, validate_portable_path};
use super::{
    ArchiveCapability, ArchiveEdits, ArchiveEntry, ArchiveError, ArchiveSnapshot,
    CancellationToken, EntryId, EntryKind, ExtractionLimits, NameState, StagedFiles, StreamLimits,
    WorkProgressSink, begin_stream,
};

const MAC_METADATA_PREFIX: &str = "__MACOSX/";
const MAC_METADATA_RAW_PREFIX: &str = "5f5f4d41434f53582f";
// One decompressed candidate is held at a time. Keep larger candidates and
// enforce the caller's aggregate read, output, and deadline limits as well.
const MAX_INSPECTION_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum PortableMetadataLoss {
    FinderDirectorySettings,
    AppleDouble { entry_ids: Vec<u32> },
    EmptyMacMetadataDirectory,
}

impl PortableMetadataLoss {
    pub fn label(&self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::FinderDirectorySettings => "Finder directory settings".into(),
            Self::AppleDouble { entry_ids } => {
                let fields = entry_ids
                    .iter()
                    .map(|id| match id {
                        2 => "resource fork",
                        3 => "original filename",
                        4 => "comment",
                        5 | 6 => "icon",
                        8 => "file dates",
                        9 => "Finder info and associated attributes",
                        10 => "Macintosh file info",
                        11 => "ProDOS file info",
                        12 => "MS-DOS file info",
                        13 => "AFP short name",
                        14 => "AFP file info",
                        15 => "AFP directory ID",
                        _ => "unknown field",
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("AppleDouble metadata ({fields})").into()
            }
            Self::EmptyMacMetadataDirectory => "Empty macOS metadata directory".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CleanupRemoval {
    pub entry_id: EntryId,
    pub path: String,
    pub bytes: u64,
    pub metadata_loss: PortableMetadataLoss,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupKeepReason {
    AmbiguousPath,
    StagedChange,
    MissingCompanion,
    NotVerifiedMetadata,
    InspectionLimit,
}

impl CleanupKeepReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::AmbiguousPath => "Ambiguous or unsupported filename evidence",
            Self::StagedChange => "Has a staged change",
            Self::MissingCompanion => "No matching document or folder",
            Self::NotVerifiedMetadata => "Metadata format could not be verified",
            Self::InspectionLimit => "Exceeds the metadata inspection limit",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CleanupKeep {
    pub entry_id: EntryId,
    pub path: String,
    pub reason: CleanupKeepReason,
}

#[derive(Debug, Serialize)]
pub struct PortableCleanupPlan {
    pub id: String,
    pub metadata_revision: String,
    pub removals: Vec<CleanupRemoval>,
    pub retained_candidates: Vec<CleanupKeep>,
    #[serde(skip)]
    proofs: BTreeMap<EntryId, [u8; 32]>,
}

impl PortableCleanupPlan {
    /// Carry the approved content proofs into the eventual Save transaction.
    pub fn stage(&self, removed: &mut BTreeSet<EntryId>, files: &mut StagedFiles) {
        removed.extend(self.removals.iter().map(|item| item.entry_id));
        files
            .cleanup_proofs
            .extend(self.proofs.iter().map(|(&id, &hash)| (id, hash)));
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Candidate {
    Finder,
    Sidecar,
}

fn candidate(path: &str) -> Option<Candidate> {
    let leaf = path.rsplit('/').next()?;
    if leaf == ".DS_Store" {
        Some(Candidate::Finder)
    } else if leaf.starts_with("._") && leaf.len() > 2 {
        Some(Candidate::Sidecar)
    } else {
        None
    }
}

fn raw_candidate(entry: &ArchiveEntry) -> Option<Candidate> {
    if entry.raw_name_hex != entry.raw_local_name_hex {
        return None;
    }
    let bytes = entry.raw_name_hex.as_bytes();
    let slash = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .rposition(|byte| byte == b"2f");
    let leaf = &bytes[slash.map_or(0, |position| (position + 1) * 2)..];
    if leaf == b"2e44535f53746f7265" {
        Some(Candidate::Finder)
    } else if leaf.starts_with(b"2e5f") && leaf.len() > 4 {
        Some(Candidate::Sidecar)
    } else {
        None
    }
}

fn companion(path: &str) -> String {
    let path = path.strip_prefix(MAC_METADATA_PREFIX).unwrap_or(path);
    let (dir, leaf) = path.rsplit_once('/').unwrap_or(("", path));
    if dir.is_empty() {
        leaf[2..].to_owned()
    } else {
        format!("{dir}/{}", &leaf[2..])
    }
}

fn companion_matches_raw(sidecar: &ArchiveEntry, wrapped: bool, entry: &ArchiveEntry) -> bool {
    if entry.raw_name_hex != entry.raw_local_name_hex {
        return false;
    }
    let sidecar = if wrapped {
        let Some(raw) = sidecar.raw_name_hex.strip_prefix(MAC_METADATA_RAW_PREFIX) else {
            return false;
        };
        raw
    } else {
        &sidecar.raw_name_hex
    };
    let leaf = sidecar
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .rposition(|byte| byte == b"2f")
        .map_or(0, |position| (position + 1) * 2);
    // The dot-underscore prefix is ASCII in the raw ZIP evidence. Match the
    // entire remaining path, so Unicode extras alone cannot create a pair.
    let raw = if entry.is_directory {
        entry
            .raw_name_hex
            .strip_suffix("2f")
            .unwrap_or(&entry.raw_name_hex)
    } else {
        &entry.raw_name_hex
    };
    sidecar[leaf..]
        .strip_prefix("2e5f")
        .is_some_and(|name| raw.strip_prefix(&sidecar[..leaf]) == Some(name))
}

/// Recognize actual metadata payloads. Unknown records and a source document
/// that merely has a conventional spelling are kept.
///
/// The review is started by the user, who can cancel it: pass
/// [`StreamLimits::user_started`] for no entry, read or time limit. Each
/// inspected candidate is held in memory, so a candidate over 4 MiB is kept
/// without inspection whatever the limits.
pub fn plan_portable_cleanup(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<PortableCleanupPlan, ArchiveError> {
    plan_portable_cleanup_with_progress(
        snapshot,
        edits,
        limits,
        cancel,
        &WorkProgressSink::default(),
    )
}

/// [`plan_portable_cleanup`], reporting the entries it has gone through.
pub fn plan_portable_cleanup_with_progress(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<PortableCleanupPlan, ArchiveError> {
    let started = Instant::now();
    let check = || {
        cancel.check()?;
        if started.elapsed() >= limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded(
                "portable cleanup inspection deadline".into(),
            ));
        }
        Ok(())
    };
    check()?;
    snapshot.require(ArchiveCapability::Delete)?;
    snapshot.require(ArchiveCapability::SaveCopy)?;
    if snapshot.entries.len() as u64 > limits.max_entries {
        return Err(ArchiveError::LimitExceeded(
            "portable cleanup entry count".into(),
        ));
    }
    let active = snapshot
        .entries
        .iter()
        .filter(|entry| !edits.removed.contains(&entry.id));
    let staged_paths = edits
        .new_folders
        .iter()
        .chain(edits.files.added.keys())
        .chain(edits.files.copied.keys());
    let copied_ids: BTreeSet<_> = edits.files.copied.values().copied().collect();
    let mut paths = BTreeMap::new();
    let mut counts = BTreeMap::new();
    let path_limits = ExtractionLimits::default();
    let mut wrapper_safe = true;
    for entry in active.clone() {
        check()?;
        let path = effective_name(entry, &edits).trim_end_matches('/');
        *counts
            .entry(portable_collision_key(path))
            .or_insert(0_usize) += 1;
        if entry.name.state != NameState::Resolved
            || validate_portable_path(entry.id, path, &path_limits).is_err()
        {
            wrapper_safe = false;
            continue;
        }
        paths.insert(path, entry);
    }
    for path in staged_paths.clone() {
        check()?;
        *counts
            .entry(portable_collision_key(path.trim_end_matches('/')))
            .or_default() += 1;
    }
    let unique = |path: &str| counts.get(&portable_collision_key(path)) == Some(&1);
    let unstaged = |entry: &ArchiveEntry| {
        !edits.renamed.contains_key(&entry.id)
            && !edits.utf8.contains_key(&entry.id)
            && !edits.files.replaced.contains_key(&entry.id)
            && !copied_ids.contains(&entry.id)
    };

    let mut digest = Sha256::new();
    digest.update(b"arcforge-portable-cleanup-v1\0");
    digest.update(snapshot.metadata_revision.as_bytes());
    let mut removals = Vec::new();
    let mut retained_candidates = Vec::new();
    let mut proofs = BTreeMap::new();
    let inspection_limits = StreamLimits {
        operation_timeout: limits.operation_timeout.saturating_sub(started.elapsed()),
        ..limits.clone()
    };
    progress.report(super::WorkProgress::verifying());
    let mut stream = begin_stream(snapshot, &inspection_limits, cancel)?;
    let mut bytes = Vec::new();
    let total = active.clone().count();
    for (index, entry) in active.clone().enumerate() {
        check()?;
        progress.entry(index, total);
        let path = effective_name(entry, &edits);
        let Some(kind) = candidate(path) else {
            continue;
        };
        let kept = |reason| CleanupKeep {
            entry_id: entry.id,
            path: path.into(),
            reason,
        };
        if !unstaged(entry) {
            retained_candidates.push(kept(CleanupKeepReason::StagedChange));
            continue;
        }
        if !unique(path) || !paths.contains_key(path) || raw_candidate(entry) != Some(kind) {
            retained_candidates.push(kept(CleanupKeepReason::AmbiguousPath));
            continue;
        }
        if entry.kind != EntryKind::File || entry.encrypted {
            retained_candidates.push(kept(CleanupKeepReason::NotVerifiedMetadata));
            continue;
        }
        if entry.size > MAX_INSPECTION_BYTES.min(limits.max_entry_bytes) {
            retained_candidates.push(kept(CleanupKeepReason::InspectionLimit));
            continue;
        }
        if kind == Candidate::Sidecar {
            let target = companion(path);
            let present = paths.get(target.as_str()).is_some_and(|other| {
                matches!(other.kind, EntryKind::File | EntryKind::Directory)
                    && unstaged(other)
                    && companion_matches_raw(entry, path.starts_with(MAC_METADATA_PREFIX), other)
            });
            if !present
                || candidate(&target).is_some()
                || !unique(&target)
                || target.starts_with(MAC_METADATA_PREFIX)
            {
                retained_candidates.push(kept(CleanupKeepReason::MissingCompanion));
                continue;
            }
        }
        bytes.clear();
        match stream.copy_entry(entry.id, &mut bytes, &mut |_| {}) {
            Ok(result) if result.crc32_verified => {}
            Ok(_) => {
                retained_candidates.push(kept(CleanupKeepReason::NotVerifiedMetadata));
                continue;
            }
            Err(_) if stream.resume_after_entry_error() => {
                retained_candidates.push(kept(CleanupKeepReason::NotVerifiedMetadata));
                continue;
            }
            Err(error) => return Err(error),
        }
        let loss = match kind {
            Candidate::Finder => {
                finder_database(&bytes).map(|()| PortableMetadataLoss::FinderDirectorySettings)
            }
            Candidate::Sidecar => apple_double(&bytes)
                .map(|entry_ids| PortableMetadataLoss::AppleDouble { entry_ids }),
        };
        if let Some(metadata_loss) = loss {
            digest.update(entry.id.to_le_bytes());
            let content: [u8; 32] = Sha256::digest(&bytes).into();
            digest.update(content);
            proofs.insert(entry.id, content);
            removals.push(CleanupRemoval {
                entry_id: entry.id,
                path: path.into(),
                bytes: entry.size,
                metadata_loss,
            });
        } else {
            retained_candidates.push(kept(CleanupKeepReason::NotVerifiedMetadata));
        }
    }
    stream.finish()?;

    if wrapper_safe && !removals.is_empty() {
        let removed: BTreeSet<_> = removals.iter().map(|item| item.entry_id).collect();
        let affected: BTreeSet<_> = removals
            .iter()
            .filter(|item| item.path.starts_with(MAC_METADATA_PREFIX))
            .flat_map(|item| ancestors(&item.path).skip(1))
            .collect();
        let mut dirs = Vec::new();
        let mut protected = BTreeSet::new();
        for entry in active {
            check()?;
            if removed.contains(&entry.id) {
                continue;
            }
            let path = effective_name(entry, &edits);
            let plain = path.trim_end_matches('/');
            if entry.kind == EntryKind::Directory
                && entry.size == 0
                && unstaged(entry)
                && affected.contains(plain)
                && unique(plain)
                && entry.raw_name_hex == entry.raw_local_name_hex
                && entry.raw_name_hex.starts_with(MAC_METADATA_RAW_PREFIX)
            {
                dirs.push((entry.id, path));
            } else {
                protect_path(plain, &mut protected);
            }
        }
        for path in staged_paths {
            check()?;
            protect_path(path.trim_end_matches('/'), &mut protected);
        }
        for (id, path) in dirs {
            check()?;
            if !protected.contains(&portable_collision_key(path.trim_end_matches('/'))) {
                digest.update(id.to_le_bytes());
                removals.push(CleanupRemoval {
                    entry_id: id,
                    path: path.into(),
                    bytes: 0,
                    metadata_loss: PortableMetadataLoss::EmptyMacMetadataDirectory,
                });
            }
        }
    }
    removals.sort_unstable_by_key(|item| item.entry_id);
    for item in &removals {
        digest.update(item.entry_id.to_le_bytes());
        digest.update((item.path.len() as u64).to_le_bytes());
        digest.update(item.path.as_bytes());
    }
    check()?;
    Ok(PortableCleanupPlan {
        id: format!("{:x}", digest.finalize()),
        metadata_revision: snapshot.metadata_revision.clone(),
        removals,
        retained_candidates,
        proofs,
    })
}

fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(path), |path| {
        path.rsplit_once('/').map(|(parent, _)| parent)
    })
}

fn protect_path(path: &str, protected: &mut BTreeSet<String>) {
    let key = portable_collision_key(path);
    if key == "__macosx" || key.starts_with("__macosx/") {
        protected.extend(ancestors(&key).map(str::to_owned));
    }
}

fn be32(data: &[u8], offset: usize) -> Option<usize> {
    let word = u32::from_be_bytes(data.get(offset..)?.first_chunk().copied()?);
    usize::try_from(word).ok()
}

fn apple_double(data: &[u8]) -> Option<Vec<u32>> {
    if data.get(..8)? != [0x00, 0x05, 0x16, 0x07, 0x00, 0x02, 0x00, 0x00] {
        return None;
    }
    let count = usize::from(u16::from_be_bytes(data.get(24..26)?.try_into().ok()?));
    if !(1..=13).contains(&count) {
        return None;
    }
    let table_end = 26 + count * 12;
    let mut ranges = Vec::with_capacity(count);
    let mut ids = BTreeSet::new();
    for record in data.get(26..table_end)?.as_chunks::<12>().0 {
        let id = u32::try_from(be32(record, 0)?).ok()?;
        let offset = be32(record, 4)?;
        let end = offset.checked_add(be32(record, 8)?)?;
        // RFC 1740 reserves data-fork ID 1 for AppleSingle. An unknown ID
        // can carry arbitrary application data, so keep the entire file.
        if !matches!(id, 2..=6 | 8..=15)
            || !ids.insert(id)
            || offset < table_end
            || end > data.len()
        {
            return None;
        }
        ranges.push((offset, end));
    }
    ranges.sort_unstable();
    // Modern AppleDouble may have padding between entries. Unclaimed bytes
    // must be padding, so a header cannot mask a user payload or appendage.
    let mut end = table_end;
    for (start, next_end) in ranges {
        if data.get(end..start)?.iter().any(|&byte| byte != 0) {
            return None;
        }
        end = next_end;
    }
    data[end..]
        .iter()
        .all(|&byte| byte == 0)
        .then(|| ids.into_iter().collect())
}

fn finder_database(data: &[u8]) -> Option<()> {
    if data.get(..8)? != b"\0\0\0\x01Bud1" {
        return None;
    }
    let root = be32(data, 8)?;
    let size = be32(data, 12)?;
    if root < 32 || root % 32 != 0 || root != be32(data, 16)? || size < 32 {
        return None;
    }
    let start = root.checked_add(4)?;
    let block = data.get(start..start.checked_add(size)?)?;
    let count = be32(block, 0)?;
    let names = 8_usize.checked_add(count.div_ceil(256).checked_mul(1024)?)?;
    if count < 3 || be32(block, names)? != 1 {
        return None;
    }
    let entry = names.checked_add(4)?;
    if block.get(entry..entry.checked_add(5)?)? != b"\x04DSDB" {
        return None;
    }
    let master = be32(block, entry.checked_add(5)?)?;
    if !(1..count).contains(&master) {
        return None;
    }
    let address = |index: usize| -> Option<std::ops::Range<usize>> {
        let word = be32(block, 8_usize.checked_add(index.checked_mul(4)?)?)?;
        let offset = (word & !31).checked_add(4)?;
        let size = 1_usize.checked_shl((word & 31) as u32)?;
        let end = offset.checked_add(size)?;
        (offset >= 36 && size >= 32 && end <= data.len()).then_some(offset..end)
    };
    if address(0)? != (start..start.checked_add(size)?) {
        return None;
    }
    let header = data.get(address(master)?)?;
    let tree = be32(header, 0)?;
    let depth = be32(header, 4)?;
    let record_count = be32(header, 8)?;
    let node_count = be32(header, 12)?;
    if depth > 32 || node_count == 0 || node_count > count - 2 || be32(header, 16)? != 4096 {
        return None;
    }
    let mut ranges = Vec::with_capacity(count.min(data.len() / 32) + 1);
    ranges.push(0..36);
    for index in 0..count {
        if be32(block, 8 + index * 4)? != 0 {
            if ranges.len() > data.len() / 32 {
                return None;
            }
            ranges.push(address(index)?);
        }
    }
    ranges.sort_unstable_by_key(|range| range.start);
    if ranges.windows(2).any(|pair| pair[0].end > pair[1].start) {
        return None;
    }
    let allocated_end = ranges.last()?.end;
    if data[allocated_end..].iter().any(|&byte| byte != 0) {
        return None;
    }

    let mut queue = vec![(tree, 0_usize)];
    let mut visited = BTreeSet::from([0, master]);
    let mut records = 0_usize;
    let mut leaf_depth = None;
    while let Some((index, actual_depth)) = queue.pop() {
        if index >= count || index == 0 || !visited.insert(index) || visited.len() > node_count + 2
        {
            return None;
        }
        let node = data.get(address(index)?)?;
        let right = be32(node, 0)?;
        let entries = be32(node, 4)?;
        records = records.checked_add(entries)?;
        if actual_depth > 32 || records > record_count || entries > (node.len() - 8) / 12 {
            return None;
        }
        if right != 0 {
            queue.push((right, actual_depth + 1));
        } else if leaf_depth
            .replace(actual_depth)
            .is_some_and(|previous| previous != actual_depth)
        {
            return None;
        }
        let mut position = 8;
        for _ in 0..entries {
            if right != 0 {
                queue.push((be32(node, position)?, actual_depth + 1));
                position += 4;
            }
            position = finder_record(node, position)?;
        }
    }
    let actual_depth = leaf_depth?;
    // Writers count either levels or edges from the root to a leaf.
    if (depth != actual_depth && depth != actual_depth + 1)
        || visited.len() != node_count + 2
        || ranges.len() != visited.len() + 1
        || records != record_count
    {
        return None;
    }
    // Free blocks may extend beyond EOF because the allocator manages a
    // notional 2 GiB arena. They must not overlap any live block in the file.
    let mut position = entry + 9;
    for exponent in 0..32 {
        let free = be32(block, position)?;
        let list = position.checked_add(4)?;
        position = list.checked_add(free.checked_mul(4)?)?;
        for word in block.get(list..position)?.as_chunks::<4>().0 {
            let offset = (u32::from_be_bytes(*word) as usize).checked_add(4)?;
            if offset < data.len() {
                let end = offset
                    .checked_add(1_usize.checked_shl(exponent)?)?
                    .min(data.len());
                ranges.push(offset..end);
            }
        }
    }
    ranges.sort_unstable_by_key(|range| range.start);
    let mut end = 0;
    for range in ranges {
        if data.get(end..range.start)?.iter().any(|&byte| byte != 0) {
            return None;
        }
        end = range.end;
    }
    if data[end..].iter().any(|&byte| byte != 0) {
        return None;
    }
    Some(())
}

fn finder_record(node: &[u8], offset: usize) -> Option<usize> {
    let name_len = be32(node, offset)?.checked_mul(2)?;
    let name = offset.checked_add(4)?;
    let end = name.checked_add(name_len)?;
    if name_len == 0 || !valid_utf16_be(node.get(name..end)?) {
        return None;
    }
    let value = end.checked_add(8)?;
    let field = node.get(end..value)?;
    if !field[..4]
        .iter()
        .all(|byte| byte.is_ascii_graphic() || *byte == b' ')
    {
        return None;
    }
    let length = match &field[4..] {
        b"bool" => 1,
        b"long" | b"shor" | b"type" => 4,
        b"comp" | b"dutc" => 8,
        b"blob" => 4_usize.checked_add(be32(node, value)?)?,
        b"ustr" => {
            let length = be32(node, value)?.checked_mul(2)?;
            let start = value.checked_add(4)?;
            if !valid_utf16_be(node.get(start..start.checked_add(length)?)?) {
                return None;
            }
            4_usize.checked_add(length)?
        }
        _ => return None,
    };
    let next = value.checked_add(length)?;
    (next <= node.len()).then_some(next)
}

fn valid_utf16_be(bytes: &[u8]) -> bool {
    char::decode_utf16(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_be_bytes),
    )
    .all(|unit| unit.is_ok_and(|character| character != '\0'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(data: &mut [u8], offset: usize, value: u32) {
        data[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
    }

    #[test]
    fn finder_database_checks_real_allocations_and_complete_tree_records() {
        let mut bytes = vec![0; 4 + 4096 + 2048];
        bytes[..8].copy_from_slice(b"\0\0\0\x01Bud1");
        put(&mut bytes, 8, 4096);
        put(&mut bytes, 12, 2048);
        put(&mut bytes, 16, 4096);
        // Master block, root node (128-byte allocation), allocator.
        put(&mut bytes, 36, 2);
        put(&mut bytes, 44, 1);
        put(&mut bytes, 48, 1);
        put(&mut bytes, 52, 4096);
        put(&mut bytes, 136, 1);
        bytes[140..158].copy_from_slice(b"\0\0\0\x01\0xvSrnlong\0\0\0\x01");
        put(&mut bytes, 4100, 3);
        put(&mut bytes, 4108, 4096 | 11);
        put(&mut bytes, 4112, 32 | 5);
        put(&mut bytes, 4116, 128 | 7);
        let names = 4100 + 8 + 1024;
        put(&mut bytes, names, 1);
        bytes[names + 4..names + 13].copy_from_slice(b"\x04DSDB\0\0\0\x01");
        assert_eq!(finder_database(&bytes), Some(()));
        let mut appended = bytes.clone();
        appended.extend_from_slice(b"unrelated content");
        assert_eq!(finder_database(&appended), None);
        put(&mut bytes, 136, u32::MAX);
        assert_eq!(finder_database(&bytes), None);
    }
}
