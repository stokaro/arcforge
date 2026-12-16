//! Resolve installer storage once, keeping the exact cabinet and file
//! identities from the open. No installer service or temporary CAB.
use crate::archive::cab::format::Method;
use crate::archive::source::Parts;
use sha2::Digest;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::layout::Stream;
use super::{Context, invalid, paths, unsupported};
use crate::archive::ArchiveError;
use crate::archive::cab::bytes::{CabinetBytes, CabinetFile};
use crate::archive::cab::format::Cabinet;
use crate::archive::cab::set::CabinetSet;
use crate::archive::source::{HostFile, PartFile, ReadMeter, ReadSource, SidecarKind};

#[derive(Debug)]
pub(in crate::archive::compound) enum Payload {
    Directory,
    Table(Vec<u8>),
    Cabinet {
        set: Arc<CabinetSet>,
        index: usize,
        input: std::ops::Range<u64>,
    },
    Loose(Arc<PartFile>),
    Unavailable(ArchiveError),
}

#[derive(Debug)]
enum Storage {
    Embedded(Arc<HostFile>, Stream),
    External(Arc<PartFile>),
}

/// The shared cabinet reader buffers metadata. Charge those actual reads
/// to the open, including a failed probe, then let FolderReader enforce
/// the separate input budget of each later preview, test or extraction.
#[derive(Debug)]
struct Bytes {
    storage: Storage,
    opening: AtomicBool,
    limited: AtomicBool,
    meter: ReadMeter,
    end: u64,
}

impl CabinetBytes for Bytes {
    fn len(&self) -> u64 {
        match &self.storage {
            Storage::Embedded(_, stream) => stream.len,
            Storage::External(file) => file.len(),
        }
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        match &self.storage {
            Storage::Embedded(source, _) => source.check_unchanged(),
            Storage::External(file) => file.check_unchanged(),
        }
    }
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        let opening = self.opening.load(Ordering::Relaxed);
        if opening && (buffer.len() as u64) > self.end.saturating_sub(self.meter.total()) {
            self.limited.store(true, Ordering::Relaxed);
            return Err(ArchiveError::LimitExceeded(
                "installer cabinet input".into(),
            ));
        }
        match &self.storage {
            Storage::Embedded(source, stream) => {
                let n = stream.read_at(source, offset, buffer)?;
                if opening {
                    self.meter.add(n as u64);
                }
                Ok(n)
            }
            // Parts already counts reads for external files.
            Storage::External(file) => file.read_at(offset, buffer),
        }
    }
}

/// Resolution temporarily pins a candidate for validation. It becomes a
/// dependency only when at least one entry actually uses that file.
pub(super) struct Candidate {
    parts: Arc<Parts>,
    file: Arc<PartFile>,
    used: bool,
}

impl Candidate {
    pub(super) fn new(parts: &Arc<Parts>, file: Arc<PartFile>) -> Self {
        Self {
            parts: parts.clone(),
            file,
            used: false,
        }
    }
}

impl Drop for Candidate {
    fn drop(&mut self) {
        if !self.used {
            self.parts.forget(&self.file);
        }
    }
}

struct Media {
    candidate: Option<Candidate>,
    // Prefix sums let every row share the cost of indexing a solid folder.
    block_input: Vec<Vec<u64>>,
    set: Arc<CabinetSet>,
    keys: BTreeMap<Vec<u8>, usize>,
}

impl Media {
    fn open(cx: &mut Context<'_>, name: &str) -> Result<Self, ArchiveError> {
        let mut candidate = None;
        let storage = if let Some(stream) = name.strip_prefix('#') {
            let id = cx
                .lookup(false, stream)
                .ok_or_else(|| invalid(&format!("missing embedded cabinet “{stream}”")))?;
            let member = &cx.doc.members[id];
            cx.charge(member.stream.index_bytes())?;
            Storage::Embedded(cx.doc.source.clone(), member.stream.clone())
        } else {
            let external = cx.sidecar(name, SidecarKind::Cabinet)?;
            let file = external.file.clone();
            candidate = Some(external);
            Storage::External(file)
        };
        let before = cx.meter.total();
        let bytes = Arc::new(Bytes {
            storage,
            opening: AtomicBool::new(true),
            limited: AtomicBool::new(false),
            meter: cx.meter.clone(),
            end: before.saturating_add(cx.remaining()),
        });
        let file = CabinetFile::new(bytes.clone(), name);
        let parsed = Cabinet::read(file, &|| cx.check());
        bytes.opening.store(false, Ordering::Relaxed);
        cx.charge(cx.meter.total().saturating_sub(before))?;
        if bytes.limited.load(Ordering::Relaxed) {
            return Err(ArchiveError::LimitExceeded(
                "installer cabinet input".into(),
            ));
        }
        bytes.check_unchanged()?;
        let cabinet = parsed?;
        if cabinet.header.previous.is_some() || cabinet.header.next.is_some() {
            return Err(unsupported("a file spans linked cabinets"));
        }
        if let Some(reason) = cabinet.damage.first() {
            return Err(invalid(&format!("damaged cabinet “{name}”: {reason}")));
        }
        cx.cabinet_entries = cx
            .cabinet_entries
            .saturating_add(cabinet.files.len() as u64);
        if cx.cabinet_entries > cx.limits.max_entries {
            return Err(ArchiveError::LimitExceeded(
                "installer cabinet entries".into(),
            ));
        }
        for folder in &cabinet.folders {
            cx.charge(128 + folder.pieces.len() as u64 * 96)?;
        }
        for file in &cabinet.files {
            cx.charge(192 + file.name.len() as u64 * 3)?;
        }
        let set = Arc::new(CabinetSet::join(vec![cabinet], &|| cx.check())?);
        crate::archive::cab::hash_volumes(&set, &mut cx.hash);
        let mut block_input = Vec::with_capacity(set.folders.len());
        for folder in &set.folders {
            cx.charge((folder.blocks.len() as u64 + 1) * 8)?;
            let mut prefix = Vec::with_capacity(folder.blocks.len() + 1);
            let mut total = 0u64;
            prefix.push(total);
            for block in &folder.blocks {
                cx.check()?;
                for part in &folder.pieces[block.first..block.first + block.count] {
                    total += u64::from(part.piece.packed)
                        + u64::from(set.cabinets[part.cabinet].header.data_reserve);
                }
                prefix.push(total);
            }
            block_input.push(prefix);
        }
        let mut keys = BTreeMap::new();
        for (index, file) in set.files.iter().enumerate() {
            cx.check()?;
            cx.hash.update(file.record.at.to_le_bytes());
            cx.hash.update(file.record.offset.to_le_bytes());
            cx.hash.update(file.record.size.to_le_bytes());
            cx.hash.update((file.folder as u64).to_le_bytes());
            cx.hash
                .update((file.record.name.len() as u64).to_le_bytes());
            cx.hash.update(&file.record.name);
            if keys.insert(file.record.name.clone(), index).is_some() {
                return Err(invalid("duplicate file identifier in a cabinet"));
            }
        }
        Ok(Self {
            set,
            keys,
            candidate,
            block_input,
        })
    }

    fn member(&mut self, file: &paths::File) -> Result<Payload, ArchiveError> {
        let &index = self
            .keys
            .get(file.key.as_bytes())
            .ok_or_else(|| invalid("missing cabinet member for File key"))?;
        let member = &self.set.files[index];
        if u64::from(member.record.size) != file.size {
            return Err(invalid("cabinet size differs from File.FileSize"));
        }
        if let Some(reason) = self.set.folders[member.folder].method.unsupported() {
            return Err(unsupported(&reason));
        }
        if let Some(problem) = &member.problem {
            return Err(invalid(problem));
        }
        let folder = &self.set.folders[member.folder];
        let offset = u64::from(member.record.offset);
        // FolderReader starts at the containing block for stored data,
        // or at the beginning for compressed data, including a partial block.
        let first = if folder.method == Method::Stored {
            folder
                .blocks
                .partition_point(|b| b.start + u64::from(b.size) <= offset)
        } else {
            0
        };
        let end = folder.blocks.partition_point(|b| b.start < member.end());
        let prefix = &self.block_input[member.folder];
        if let Some(sidecar) = &mut self.candidate {
            sidecar.used = true;
        }
        Ok(Payload::Cabinet {
            input: prefix[first]..prefix[end],
            set: self.set.clone(),
            index,
        })
    }
}

#[derive(Default)]
pub(super) struct Sources {
    cabinets: BTreeMap<String, Result<Media, ArchiveError>>,
    loose: BTreeMap<String, Candidate>,
}

impl Sources {
    pub fn resolve(
        &mut self,
        cx: &mut Context<'_>,
        file: &paths::File,
    ) -> Result<Payload, ArchiveError> {
        match &file.source {
            paths::Location::Cabinet(name) => self
                .cabinets
                .entry(name.clone())
                .or_insert_with(|| Media::open(cx, name))
                .as_mut()
                .map_err(|e| e.clone())?
                .member(file),
            paths::Location::Loose(name) => {
                let selected = match self.loose.entry(name.clone()) {
                    std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::btree_map::Entry::Vacant(e) => {
                        e.insert(cx.sidecar(name, SidecarKind::BackingFile)?)
                    }
                };
                if selected.file.len() != file.size {
                    return Err(invalid("loose file size differs from File.FileSize"));
                }
                selected.used = true;
                Ok(Payload::Loose(selected.file.clone()))
            }
            paths::Location::Unavailable(problem) => Err(unsupported(problem)),
        }
    }
}
