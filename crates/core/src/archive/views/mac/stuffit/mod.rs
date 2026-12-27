//! StuffIt, the archive format of classic Mac OS: the container of versions
//! 1.5 to 4.5 and the one of versions 5 to 7. Each file has a data fork and a
//! resource fork, each packed and checked on its own.
//!
//! The readers of both containers and the decoders are ported from unretro
//! 0.3.0 (MIT, Rickard L); `docs/reference/unretro.md` lists the changes.
//! Here they read a bounded part of the archive at a time, and a fork is
//! decoded while it is copied.

mod arsenic;
mod classic;
mod deflate;
mod five;
mod fork;
mod huffman;
mod lz;
mod lzw;
mod runs;

pub(in crate::archive::views) use fork::Fork;

use super::super::index::{Index, Span, bad};
use super::{MacFile, POLICY, RESTORE_TIMES, local_time, usable};
use crate::archive::container::{ChecksumAlgorithm, EntryChecksum};
use crate::archive::registry::{ArchiveProvider, OpenedArchive, ProviderSource};
use crate::archive::source::{HostFile, ImageOrigin, ReadMeter, ReadSource, SourceWindow};
use crate::archive::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken,
    FilenamePolicy, FormatCapabilities, OpenProgressSink, ProviderDescriptor,
};
use fork::{Method, Record};
use std::sync::Arc;

pub(in crate::archive) const PROVIDER: &str = "stuffit-rs";
pub(in crate::archive) const FORMAT: &str = "stuffit";

/// How many folders can be inside each other. A damaged archive could go on
/// for as long as it has bytes.
const MAX_DEPTH: usize = 64;
/// The longest path, as for the files of a disk image.
const MAX_PATH: usize = 4096;
/// Messages about one archive. A damaged one could give one for each folder.
const MAX_NOTES: usize = 32;

/// Whether a file that starts with `prefix` is a StuffIt archive.
pub(in crate::archive) fn recognizes(prefix: &[u8]) -> bool {
    classic::recognizes(prefix) || five::recognizes(prefix)
}

/// What the header of a file says, whichever container it is in.
#[derive(Default)]
struct Item {
    /// Where the header is.
    at: u64,
    file: MacFile,
    data: Record,
    resource: Record,
    /// The header does not match its checksum.
    damaged_header: bool,
}

impl Item {
    /// Add the file or folder to `parent` and return its path. The path of a
    /// folder has a slash at its end.
    fn publish(
        mut self,
        ix: &mut Index<'_>,
        archive: Span,
        parent: &str,
    ) -> Result<String, ArchiveError> {
        let directory = self.file.directory;
        let stored = self.file.name.take().unwrap_or_default();
        let named = usable(&stored);
        let name = match (named, directory) {
            (true, _) => stored,
            (false, true) => "Unnamed folder".to_owned(),
            (false, false) => "Unnamed file".to_owned(),
        };
        if parent.len() + name.len() + 1 > MAX_PATH {
            return Err(ArchiveError::Unsupported(
                "ArcForge reads paths of up to 4095 bytes in a StuffIt archive.".into(),
            ));
        }
        let checksum = self.data.checksum();
        if !directory {
            self.file.data = Some(self.data.open(archive));
            self.file.resource = Some(self.resource.open(archive));
        }
        let id = self.file.publish_forks(ix, parent, &name)?;
        let row = ix.row_mut(id);
        row.local_header_offset = self.at;
        if let Some(crc) = checksum {
            row.container.checksums = vec![EntryChecksum {
                algorithm: ChecksumAlgorithm::Crc16,
                value: format!("{crc:04x}"),
            }];
        }
        if !named {
            row.warnings.push(format!(
                "The stored name cannot name a file. ArcForge shows it as “{name}”."
            ));
        }
        if self.damaged_header {
            row.warnings.push(
                "The header of this item does not match its checksum. Its name, dates or sizes can be wrong.".into(),
            );
            ix.damage.get_or_insert_with(|| {
                format!("The header of “{parent}{name}” does not match its checksum.")
            });
        }
        let end = if directory { "/" } else { "" };
        Ok(format!("{parent}{name}{end}"))
    }
}

/// What is wrong with the list of an archive that still opens.
#[derive(Default)]
struct Listing {
    notes: Vec<String>,
    /// The first reason why files can be missing.
    incomplete: Option<String>,
}

impl Listing {
    fn note(&mut self, text: String) {
        if self.notes.len() < MAX_NOTES && !self.notes.contains(&text) {
            self.notes.push(text);
        }
    }
    fn incomplete(&mut self, text: String) {
        self.incomplete.get_or_insert_with(|| text.clone());
        self.note(text);
    }
}

/// The dates of a file. They are the clock time where it was packed.
fn dates(file: &mut MacFile, created: u64, modified: u64) {
    if let (_, Some(created)) = local_time(created) {
        file.detail("Created", created);
    }
    file.modified = Some(local_time(modified));
}

pub(in crate::archive) struct StuffItProvider;

impl StuffItProvider {
    pub(in crate::archive) fn describe() -> ProviderDescriptor {
        let methods = Method::ALL.map(|method| method.name().to_owned()).to_vec();
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![FormatCapabilities {
                id: FORMAT.into(),
                label: "StuffIt archive".into(),
                extension: "sit".into(),
                operations: vec![
                    ArchiveCapability::List,
                    ArchiveCapability::Info,
                    ArchiveCapability::Preview,
                    ArchiveCapability::Extract,
                    ArchiveCapability::Test,
                    ArchiveCapability::Hash,
                ],
                preview_compression: methods.clone(),
                extraction_compression: methods,
                write_compression: Vec::new(),
                write_encryption: Vec::new(),
                encrypted_content: false,
                encrypted_headers: false,
                multi_disk: false,
                solid_streams: false,
                metadata_policies: vec![POLICY, RESTORE_TIMES],
                write: false,
            }],
        }
    }

    fn open_part(
        &self,
        source: ProviderSource,
        window: Option<SourceWindow>,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        let origin = Arc::new(ImageOrigin {
            path: source.path.clone(),
            file: source.file.try_clone()?,
        });
        let host = Arc::new(HostFile::from_open(source.path, source.file, None, true)?);
        let window = window.unwrap_or_else(|| SourceWindow::whole(host.len()));
        let mut ix = Index::new(host, source.meter, limits, cancel, progress).within(window)?;
        let whole = Span::whole(window.len());
        let header = ix.read(whole.part(0, whole.len.min(128))?)?;
        let mut listing = Listing::default();
        let version = if five::recognizes(&header) {
            five::list(&mut ix, whole, &header, &mut listing)?;
            "StuffIt 5 to 7"
        } else if classic::recognizes(&header) {
            classic::list(&mut ix, whole, &header, &mut listing)?;
            "StuffIt 1.5 to 4.5"
        } else {
            return Err(bad("not a StuffIt archive"));
        };
        // A list without one file says nothing about what is lost.
        if listing.incomplete.is_some() && ix.is_empty() {
            return Err(ArchiveError::InvalidArchive(format!(
                "no file of the StuffIt archive can be read. {}",
                listing.notes.join(" ")
            )));
        }
        ix.fact("Written by", version);
        ix.warnings.append(&mut listing.notes);
        if let Some(reason) = listing.incomplete {
            ix.damage = Some(reason);
        }
        ix.finish_from(origin, FORMAT)
    }
}

impl ArchiveProvider for StuffItProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        Self::describe()
    }
    fn recognizes(&self, prefix: &[u8]) -> bool {
        recognizes(prefix)
    }
    fn recognized_format(&self, _name: &str, _prefix: &[u8]) -> Option<String> {
        Some(FORMAT.into())
    }
    fn reads_windows(&self) -> bool {
        true
    }
    fn meters_reads(&self) -> bool {
        true
    }
    fn open(
        &self,
        source: ProviderSource,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open_part(source, None, limits, cancel, &OpenProgressSink::default())
    }
    fn open_with_progress(
        &self,
        source: ProviderSource,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open_part(source, None, limits, cancel, progress)
    }
    fn open_window(
        &self,
        mut source: ProviderSource,
        window: SourceWindow,
        meter: &ReadMeter,
        _policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        source.meter = meter.clone();
        self.open_part(source, Some(window), limits, cancel, progress)
    }
}
