//! Archives that games keep their files in: Valve VPK (#1023), the maps of
//! Quake, GoldSrc and Source (#1024), FreeSpace VP (#1025), Homeworld BIG,
//! Relic SGA 2 and Zanzarah PAK (#1033), and the catalogs of Egosoft's X games
//! (#1032).
//! `docs/game-archives.md` records the choices and the limits. Quake PAK and
//! WAD files are views, in `views/game.rs`.

use std::fmt;
use std::sync::Arc;

use super::provider::BudgetReader;
use super::registry::{ArchivePlacement, ArchiveProvider, OpenedArchive, ProviderSource};
use super::source::{
    Beside, HostFile, ReadMeter, ReadSource, Siblings, SidecarAccess, SourceSlice, SourceWindow,
    name_of,
};
use super::zip_metadata::policy::{EXTRACT_DEFAULT, RESTORE_TIMES};
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken,
    FilenamePolicy, FormatCapabilities, MetadataOperation, MetadataPolicy, OpenPhase, OpenProgress,
    OpenProgressSink, ProviderDescriptor,
};

mod bsp;
mod egosoft;
mod homeworld;
mod sga;
mod table;
#[cfg(test)]
pub(in crate::archive) mod tests;
mod vp;
mod vpk;
mod zanzarah;

use table::{Index, Opening};

pub(crate) const PROVIDER: &str = "game-archives-rs";
pub(crate) const VPK: &str = "vpk";
pub(crate) const BSP: &str = "bsp";
pub(crate) const VP: &str = "freespace-vp";
pub(crate) const HOMEWORLD: &str = "homeworld-big";
pub(crate) const SGA: &str = "relic-sga";
pub(crate) const ZANZARAH: &str = "zanzarah";
pub(crate) const CATALOG: &str = "egosoft-cat";
pub(crate) const PACKED: &str = "egosoft-pck";

/// The support record IDs of the compression methods.
const STORED: &str = "stored";
const LZMA: &str = "lzma";
const LZSS: &str = "lzss";
const ZLIB: &str = "zlib";
const DEFLATE: &str = "deflate";

/// What a Test says of a format that records no checksum.
const SIZE_ONLY: &str =
    "The format has no checksum. Reading a file compares only its size with the one in the list.";

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Extract files with filesystem defaults. A time that the archive records is restored only when selected.",
    &[EXTRACT_DEFAULT],
);

fn unsupported(reason: impl fmt::Display) -> ArchiveError {
    ArchiveError::Unsupported(reason.to_string())
}

/// The format that the signature at the start of a file names.
fn format_of(prefix: &[u8]) -> Option<&'static str> {
    if vpk::recognizes(prefix) {
        Some(VPK)
    } else if bsp::recognizes(prefix) {
        Some(BSP)
    } else if vp::recognizes(prefix) {
        Some(VP)
    } else if homeworld::recognizes(prefix) {
        Some(HOMEWORLD)
    } else if sga::recognizes(prefix) {
        Some(SGA)
    } else if egosoft::recognizes_packed(prefix) {
        Some(PACKED)
    } else {
        None
    }
}

/// The format without a signature whose whole index fits the file `name`.
/// `reader` is called only when the start of the file can be such an index.
fn indexed(
    name: &str,
    prefix: &[u8],
    index: &Index<'_>,
    reader: impl Fn() -> BudgetReader,
) -> Result<Option<&'static str>, ArchiveError> {
    if zanzarah::may_start(prefix) && zanzarah::fits(index, &mut reader(), prefix)? {
        return Ok(Some(ZANZARAH));
    }
    if egosoft::may_start(name, prefix) && egosoft::fits(index, &mut reader(), name, prefix)? {
        return Ok(Some(CATALOG));
    }
    Ok(None)
}

/// The most that [`format_of`] looks at.
const PREFIX: usize = 512;

fn prefix_of(source: &dyn ReadSource) -> Result<Vec<u8>, ArchiveError> {
    let mut prefix = vec![0; PREFIX];
    let mut read = 0;
    while read < PREFIX {
        match source.read_at(read as u64, &mut prefix[read..])? {
            0 => break,
            count => read += count,
        }
    }
    prefix.truncate(read);
    Ok(prefix)
}

fn open(opening: Opening<'_>) -> Result<OpenedArchive, ArchiveError> {
    opening.cancel.check()?;
    opening.selected.check_unchanged()?;
    opening
        .progress
        .report(OpenProgress::bytes(OpenPhase::Reading, 0, None));
    let prefix = prefix_of(&*opening.selected)?;
    opening.meter.add(prefix.len() as u64);
    let format = match format_of(&prefix) {
        None => indexed(opening.name, &prefix, &opening.index(), || {
            opening.reader(&opening.selected)
        })?,
        found => found,
    };
    match format {
        Some(VPK) => vpk::open(opening),
        Some(BSP) => bsp::open(opening, &prefix),
        Some(VP) => vp::open(opening),
        Some(HOMEWORLD) => homeworld::open(opening),
        Some(SGA) => sga::open(opening),
        Some(ZANZARAH) => zanzarah::open(opening),
        Some(CATALOG) => egosoft::open(opening, &prefix),
        Some(PACKED) => egosoft::open_packed(opening, &prefix),
        _ => Err(unsupported("This is not a game archive.")),
    }
}

fn variant(id: &str, label: &str, extension: &str, codecs: &[&str]) -> FormatCapabilities {
    let codecs: Vec<String> = codecs.iter().map(|&codec| codec.into()).collect();
    FormatCapabilities {
        id: id.into(),
        label: label.into(),
        extension: extension.into(),
        operations: vec![
            ArchiveCapability::List,
            ArchiveCapability::Info,
            ArchiveCapability::Preview,
            ArchiveCapability::Extract,
            ArchiveCapability::Test,
            ArchiveCapability::Hash,
            ArchiveCapability::ReinterpretNames,
        ],
        preview_compression: codecs.clone(),
        extraction_compression: codecs,
        write_compression: Vec::new(),
        write_encryption: Vec::new(),
        encrypted_content: false,
        encrypted_headers: false,
        multi_disk: false,
        solid_streams: false,
        metadata_policies: vec![POLICY, RESTORE_TIMES],
        write: false,
    }
}

pub(crate) struct GameProvider;

impl ArchiveProvider for GameProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![
                FormatCapabilities {
                    multi_disk: true,
                    ..variant(VPK, "Valve VPK", "vpk", &[STORED])
                },
                variant(BSP, "Quake or Source map", "bsp", &[STORED, LZMA]),
                variant(VP, "FreeSpace VP", "vp", &[STORED]),
                variant(HOMEWORLD, "Homeworld BIG", "big", &[STORED, LZSS]),
                variant(SGA, "Relic SGA", "sga", &[STORED, ZLIB]),
                variant(ZANZARAH, "Zanzarah PAK", "pak", &[STORED]),
                FormatCapabilities {
                    multi_disk: true,
                    ..variant(CATALOG, "Egosoft X catalog", "cat", &[STORED])
                },
                variant(PACKED, "Egosoft packed file", "pck", &[DEFLATE]),
            ],
        }
    }

    fn recognizes(&self, prefix: &[u8]) -> bool {
        format_of(prefix).is_some()
    }

    fn recognized_format(&self, _name: &str, prefix: &[u8]) -> Option<String> {
        format_of(prefix).map(Into::into)
    }

    fn recognizes_index(
        &self,
        name: &str,
        prefix: &[u8],
        source: &Arc<dyn ReadSource>,
        meter: &ReadMeter,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<&'static str>, ArchiveError> {
        indexed(name, prefix, &Index { limits, cancel }, || {
            BudgetReader::over_source(Arc::clone(source), Some(meter.clone()), limits, cancel)
        })
    }

    fn needs_sidecars(&self, format: &str) -> bool {
        matches!(format, VPK | CATALOG)
    }
    fn reads_siblings(&self) -> bool {
        true
    }
    fn reads_windows(&self) -> bool {
        true
    }
    fn meters_reads(&self) -> bool {
        true
    }
    fn reads_lent(&self) -> bool {
        true
    }

    fn open(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        self.open_with_progress(
            source,
            policy,
            limits,
            cancel,
            password,
            &OpenProgressSink::default(),
        )
    }

    fn open_with_progress(
        &self,
        source: ProviderSource,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        let meter = source.meter.clone();
        let host = HostFile::from_open(source.path, source.file, None, true)?;
        self.open_lent(
            Arc::new(host),
            &meter,
            policy,
            limits,
            cancel,
            password,
            progress,
        )
    }

    fn open_window(
        &self,
        source: ProviderSource,
        window: SourceWindow,
        meter: &ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        let host = HostFile::from_open(source.path, source.file, None, true)?;
        let slice = SourceSlice::new(Arc::new(host), window.start(), window.len())?;
        self.open_lent(
            Arc::new(slice),
            meter,
            policy,
            limits,
            cancel,
            password,
            progress,
        )
    }

    fn open_lent(
        &self,
        source: Arc<dyn ReadSource>,
        meter: &ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        let name = name_of(&*source);
        open(Opening {
            selected: source,
            name: &name,
            beside: Beside::Alone,
            meter,
            before: meter.total(),
            policy,
            limits,
            cancel,
            progress,
        })
    }

    fn open_with_siblings(
        &self,
        source: Arc<dyn ReadSource>,
        siblings: &Siblings<'_>,
        meter: &ReadMeter,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        open(Opening {
            selected: source,
            name: siblings.name(),
            beside: Beside::Archive(siblings),
            meter,
            before: meter.total(),
            policy,
            limits,
            cancel,
            progress,
        })
    }

    fn open_with_sidecars(
        &self,
        source: ProviderSource,
        _placement: ArchivePlacement,
        sidecars: Option<&SidecarAccess>,
        policy: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        cancel.check()?;
        let Some(access) = sidecars else {
            return self
                .open_with_progress(source, policy, limits, cancel, password, progress)
                .map(Some);
        };
        let ProviderSource { path, file, meter } = source;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (selected, beside) = Beside::selected(&path, file, access)?;
        open(Opening {
            selected,
            name: &name,
            beside,
            meter: &meter,
            before: meter.total(),
            policy,
            limits,
            cancel,
            progress,
        })
        .map(Some)
    }
}
