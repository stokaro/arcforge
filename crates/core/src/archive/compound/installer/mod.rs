//! Static Windows Installer projection, backed by an open compound file.
mod database;
mod media;
mod paths;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use sha2::{Digest, Sha256};

use super::layout::Document;
use crate::archive::source::{Parts, ReadMeter, SidecarAccess, SidecarKind, SidecarReference};
use crate::archive::{ArchiveError, ArchiveLimits, CancellationToken};

pub(super) use media::Payload;
pub(super) const FORMAT: &str = "msi";
pub(super) const DATABASE: [u8; 16] = [
    0x84, 0x10, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];

/// MSI encodes stream names in pairs of letters. Preserve any storage
/// hierarchy and fall back to the escaped CFB component for opaque names.
pub(super) fn raw_path(member: &super::directory::Member) -> String {
    if !member.slot.storage
        && !member.path.contains('/')
        && let Ok((table, name)) = database::stream_name(&member.slot.raw)
        && !matches!(name.as_str(), "" | "." | "..")
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
    {
        let prefix = if table { "!" } else { "" };
        return format!("Raw storage/{prefix}{name}");
    }
    format!("Raw storage/{}", member.path)
}

fn invalid(detail: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("Windows Installer: {detail}"))
}
fn unsupported(detail: &str) -> ArchiveError {
    ArchiveError::Unsupported(format!("Windows Installer: {detail}"))
}

#[derive(Debug)]
pub(super) struct Item {
    pub path: String,
    pub size: u64,
    pub source: String,
    pub payload: Payload,
}

#[derive(Debug, Default)]
pub(super) struct Index {
    pub items: Vec<Item>,
    pub parts: Option<Arc<Parts>>,
    pub warnings: Vec<String>,
    pub unlisted: Option<String>,
    pub damage: Option<String>,
}

impl Index {
    pub fn check(&self) -> Result<(), ArchiveError> {
        if let Some(parts) = &self.parts {
            parts.check_unchanged()?;
        }
        Ok(())
    }
}

struct Context<'a> {
    doc: &'a Document,
    streams: BTreeMap<(bool, String), usize>,
    sidecars: Option<&'a SidecarAccess>,
    parts: Option<Arc<Parts>>,
    limits: &'a ArchiveLimits,
    cancel: &'a CancellationToken,
    started: Instant,
    meter: ReadMeter,
    initial: u64,
    charged: u64,
    cabinet_entries: u64,
    hash: Sha256,
}

impl Context<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if self.started.elapsed() >= self.limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded("installer catalog time".into()));
        }
        Ok(())
    }

    fn read(&self) -> u64 {
        self.doc
            .read
            .saturating_add(self.meter.total().saturating_sub(self.initial))
    }

    fn remaining(&self) -> u64 {
        self.limits
            .max_read_bytes
            .saturating_sub(self.read())
            .min(self.limits.max_metadata_bytes.saturating_sub(self.charged))
    }

    /// The tables, expanded strings, generated views and cabinet indexes
    /// share a single allowance, including the compound directory.
    fn charge(&mut self, n: u64) -> Result<(), ArchiveError> {
        self.check()?;
        self.charged = self
            .charged
            .checked_add(n)
            .filter(|v| *v <= self.limits.max_metadata_bytes)
            .ok_or_else(|| ArchiveError::LimitExceeded("installer metadata bytes".into()))?;
        self.limits.decoder_memory.check(self.charged)
    }

    fn lookup(&self, table: bool, name: &str) -> Option<usize> {
        self.streams.get(&(table, name.to_owned())).copied()
    }

    fn bytes(&mut self, id: usize) -> Result<Vec<u8>, ArchiveError> {
        let stream = &self.doc.members[id].stream;
        let size = stream.len;
        if size > self.remaining() {
            return Err(ArchiveError::LimitExceeded("installer table input".into()));
        }
        self.charge(size)?;
        let n = usize::try_from(size).map_err(|_| invalid("table too large"))?;
        let mut data = Vec::new();
        data.try_reserve_exact(n)
            .map_err(|_| ArchiveError::LimitExceeded("installer table allocation".into()))?;
        data.resize(n, 0);
        let mut pos = 0;
        while pos < n {
            self.check()?;
            let end = (pos + 32768).min(n);
            let count = stream.read_at(&self.doc.source, pos as u64, &mut data[pos..end])?;
            if count == 0 {
                return Err(invalid("truncated table"));
            }
            self.meter.add(count as u64);
            pos += count;
        }
        self.hash.update((id as u64).to_le_bytes());
        self.hash.update(size.to_le_bytes());
        self.hash.update(&data);
        Ok(data)
    }

    fn table(&mut self, name: &str) -> Result<Option<Vec<u8>>, ArchiveError> {
        self.lookup(true, name).map(|id| self.bytes(id)).transpose()
    }

    fn required(&mut self, name: &str) -> Result<Vec<u8>, ArchiveError> {
        self.table(name)?
            .ok_or_else(|| invalid(&format!("missing {name} stream")))
    }

    fn sidecar(&self, name: &str, kind: SidecarKind) -> Result<media::Candidate, ArchiveError> {
        crate::archive::source::validate_sidecar_name(name).map_err(|why| invalid(&why))?;
        let (Some(parts), Some(access)) = (&self.parts, self.sidecars) else {
            return Err(unsupported(&format!(
                "the file “{name}” is unavailable inside this source"
            )));
        };
        let file = parts.resolve(
            kind,
            SidecarReference::Stored(name.to_owned()),
            &[access.selected],
            &access.budget,
        )?;
        Ok(media::Candidate::new(parts, file))
    }

    fn check_count(&self, n: usize) -> Result<(), ArchiveError> {
        if self.doc.members.len().saturating_add(n) as u64 > self.limits.max_entries {
            return Err(ArchiveError::LimitExceeded("installer entry count".into()));
        }
        Ok(())
    }

    fn index(&mut self) -> Result<Index, ArchiveError> {
        for (i, member) in self.doc.members.iter().enumerate() {
            self.check()?;
            if member.slot.storage || member.path.contains('/') {
                continue;
            }
            let key = database::stream_name(&member.slot.raw)?;
            self.charge(96 + key.1.len() as u64)?;
            if self.streams.insert(key, i).is_some() {
                return Err(invalid("ambiguous compound stream names"));
            }
        }
        let summary = self
            .lookup(false, "\u{5}SummaryInformation")
            .ok_or_else(|| invalid("missing Summary Information"))?;
        let flags = database::summary(&self.bytes(summary)?)?;
        let mut tables = database::parse(self)?;
        let files = paths::files(self, &tables, flags)?;
        let mut result = Index::default();
        let mut folders = BTreeSet::new();
        result.folders(self, &mut folders, "Raw storage/")?;
        let mut sources = media::Sources::default();
        for file in files {
            self.check()?;
            result.folders(self, &mut folders, &file.path)?;
            let source = format!("File.{} (Directory, Component, File and Media)", file.key);
            let payload = match sources.resolve(self, &file) {
                Ok(payload) => payload,
                Err(e) if recoverable(&e) => {
                    let reason = format!("{}: {e}", file.path);
                    self.charge(reason.len() as u64)?;
                    if matches!(e, ArchiveError::InvalidArchive(_)) && result.damage.is_none() {
                        result.damage = Some(reason.clone());
                    }
                    result.warnings.push(reason);
                    Payload::Unavailable(e)
                }
                Err(e) => return Err(e),
            };
            self.check_count(result.items.len() + 1)?;
            result.items.push(Item {
                path: file.path,
                size: file.size,
                source,
                payload,
            });
        }
        for &name in database::VIEWS {
            let Some(rows) = tables.remove(name).filter(|rows| !rows.is_empty()) else {
                continue;
            };
            result.folders(self, &mut folders, "Tables/")?;
            self.check_count(result.items.len() + 1)?;
            let view = View {
                synthetic: true,
                source_table: name,
                rows,
            };
            let mut writer = ViewWriter {
                cx: self,
                bytes: Vec::new(),
                failure: None,
            };
            let written = serde_json::to_writer_pretty(&mut writer, &view);
            if let Some(error) = writer.failure {
                return Err(error);
            }
            written.map_err(|_| invalid("cannot serialize a table view"))?;
            let bytes = writer.bytes;
            result.items.push(Item {
                path: format!("Tables/{name}.json"),
                size: bytes.len() as u64,
                source: format!("Synthetic JSON view of the {name} table"),
                payload: Payload::Table(bytes),
            });
        }
        result.parts = self.parts.clone();
        Ok(result)
    }
}

#[derive(serde::Serialize)]
struct View<'a> {
    synthetic: bool,
    source_table: &'a str,
    rows: Vec<database::Row>,
}

struct ViewWriter<'a, 'b> {
    cx: &'a mut Context<'b>,
    bytes: Vec<u8>,
    failure: Option<ArchiveError>,
}

impl std::io::Write for ViewWriter<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if let Err(e) = self.cx.charge(bytes.len() as u64) {
            self.failure = Some(e);
            return Err(std::io::Error::other("table view budget"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Index {
    fn folders(
        &mut self,
        cx: &mut Context<'_>,
        folders: &mut BTreeSet<String>,
        path: &str,
    ) -> Result<(), ArchiveError> {
        for (at, _) in path.match_indices('/') {
            let name = &path[..=at];
            if !folders.contains(name) {
                cx.check_count(self.items.len() + 1)?;
                cx.charge(name.len() as u64 * 2 + 128)?;
                folders.insert(name.to_owned());
                self.items.push(Item {
                    path: name.to_owned(),
                    size: 0,
                    source: "Installer view".into(),
                    payload: Payload::Directory,
                });
            }
        }
        Ok(())
    }
}

fn recoverable(e: &ArchiveError) -> bool {
    matches!(
        e,
        ArchiveError::InvalidArchive(_)
            | ArchiveError::Unsupported(_)
            | ArchiveError::MissingSidecar { .. }
            | ArchiveError::SidecarDenied { .. }
    )
}

pub(super) fn project(
    document: &mut Document,
    meter: ReadMeter,
    sidecars: Option<&SidecarAccess>,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    started: Instant,
) -> Result<Index, ArchiveError> {
    let mut hash = Sha256::new();
    hash.update(&document.revision);
    let initial = meter.total();
    let parts = sidecars.map(|a| Parts::new(a.resolver.clone(), meter.counter(), &a.budget));
    let mut cx = Context {
        doc: document,
        streams: BTreeMap::new(),
        sidecars,
        parts,
        limits,
        cancel,
        started,
        meter,
        initial,
        charged: document.read,
        cabinet_entries: 0,
        hash,
    };
    let names = document
        .members
        .iter()
        .map(|m| m.path.len() as u64 + 12)
        .sum::<u64>();
    cx.charge(names)?;
    let index = match cx.index() {
        Ok(index) => index,
        Err(e) if recoverable(&e) => {
            let reason = format!("{e}. Only raw compound streams are available.");
            let mut index = Index {
                warnings: vec![reason.clone()],
                damage: matches!(e, ArchiveError::InvalidArchive(_)).then(|| reason.clone()),
                unlisted: Some(reason),
                ..Index::default()
            };
            index.folders(&mut cx, &mut BTreeSet::new(), "Raw storage/")?;
            index
        }
        Err(e) => return Err(e),
    };
    cx.check()?;
    index.check()?;
    for item in &index.items {
        cx.hash.update(item.size.to_le_bytes());
        cx.hash.update(item.path.as_bytes());
        cx.hash
            .update([u8::from(matches!(item.payload, Payload::Unavailable(_)))]);
    }
    let read = cx.read();
    let revision = format!("{:x}", cx.hash.finalize());
    document.read = read;
    document.revision = revision;
    Ok(index)
}
