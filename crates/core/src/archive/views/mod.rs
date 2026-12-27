//! File-backed, read-only views. Raw regions never need a second copy of
//! the source. Generated headers and text stay separate from original data.
pub(in crate::archive) mod disk;
mod firmware;
mod game;
mod ihex;
mod image;
mod index;
pub(in crate::archive) mod mac;
pub(in crate::archive) mod mail;
mod names;
pub(in crate::archive) mod objects;
mod pdf;
mod resources;
mod session;

use super::program::{PE_PROBE, pe_header, pe_offset};
use super::registry::{ArchiveProvider, OpenedArchive, ProviderSource, SignatureProbe};
use super::source::{HostFile, ReadMeter, ReadSource};
use super::zip_metadata::policy::{EXTRACT_DEFAULT, RESTORE_TIMES};
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken,
    FilenamePolicy, FormatCapabilities, MetadataOperation, MetadataPolicy, OpenProgressSink,
    ProviderDescriptor,
};
use index::{Index, Span};
use std::sync::Arc;

pub(super) const PROVIDER: &str = "object-views-rs";
/// The data behind a program.
pub(super) const OVERLAY: &str = "Overlay.bin";
const PE: &str = "pe";
const OBJECT: &str = "object-files";
const QUAKE: &str = "quake-pak";
const PDF: &str = "pdf";
const IHEX: &str = "ihex";
const UEFI: &str = "uefi";
const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Export data files with filesystem defaults. Do not copy executable permissions or attest to a program signature.",
    &[EXTRACT_DEFAULT],
);

pub(super) enum ObjectProvider {
    Automatic,
    PdfAttachments,
}
impl ObjectProvider {
    pub(super) fn describe() -> ProviderDescriptor {
        let mut pe = FormatCapabilities {
            id: PE.into(),
            label: "Windows program resources".into(),
            extension: String::new(),
            operations: vec![
                ArchiveCapability::List,
                ArchiveCapability::Info,
                ArchiveCapability::Preview,
                ArchiveCapability::Extract,
                ArchiveCapability::Test,
                ArchiveCapability::Hash,
            ],
            preview_compression: vec!["stored".into()],
            extraction_compression: vec!["stored".into()],
            write_compression: Vec::new(),
            write_encryption: Vec::new(),
            encrypted_content: false,
            encrypted_headers: false,
            multi_disk: false,
            solid_streams: false,
            metadata_policies: vec![POLICY],
            write: false,
        };
        let objects = FormatCapabilities {
            id: OBJECT.into(),
            label: "ELF, Mach-O, COFF and TE sections".into(),
            ..pe.clone()
        };
        let quake = FormatCapabilities {
            id: QUAKE.into(),
            label: "PAK and WAD of Quake and Doom".into(),
            ..objects.clone()
        };
        let codecs = [
            "stored",
            "deflate",
            "lzw",
            "run-length",
            "ascii85",
            "ascii-hex",
        ];
        let pdf = FormatCapabilities {
            id: PDF.into(),
            label: "PDF contents".into(),
            preview_compression: codecs.map(String::from).to_vec(),
            extraction_compression: codecs.map(String::from).to_vec(),
            encrypted_content: true,
            encrypted_headers: true,
            // The dates of attachments.
            metadata_policies: vec![POLICY, RESTORE_TIMES],
            ..objects.clone()
        };
        pe.operations.push(ArchiveCapability::TransformedExport);
        let hex = FormatCapabilities {
            id: IHEX.into(),
            label: "Intel HEX records".into(),
            ..pe.clone()
        };
        let uefi = FormatCapabilities {
            id: UEFI.into(),
            label: "UEFI firmware files".into(),
            preview_compression: firmware::CODECS.map(String::from).to_vec(),
            extraction_compression: firmware::CODECS.map(String::from).to_vec(),
            ..pe.clone()
        };
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![pe, objects, hex, uefi, quake, pdf],
        }
    }
}

pub(super) fn signature(bytes: &[u8]) -> Option<&'static str> {
    if let Some(label) = disk::table_label(bytes) {
        return Some(label);
    }
    if let Some(label) = game::label(bytes)
        .or_else(|| mail::label(bytes))
        .or_else(|| mac::label(bytes))
    {
        return Some(label);
    }
    ObjectProvider::Automatic.recognizes(bytes).then(|| {
        if ihex::recognizes(bytes) {
            "Intel HEX"
        } else if firmware::recognizes(bytes) {
            "UEFI firmware"
        } else if pe_offset(bytes).is_some() {
            "PE program"
        } else {
            "object file"
        }
    })
}

impl ArchiveProvider for ObjectProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        Self::describe()
    }
    // Opening a PDF normally must still select the document preview.
    fn explicit_reader(&self, format: &str) -> Option<Box<dyn ArchiveProvider>> {
        (format == PDF).then(|| Box::new(Self::PdfAttachments) as Box<dyn ArchiveProvider>)
    }
    fn recognizes(&self, prefix: &[u8]) -> bool {
        if matches!(self, Self::PdfAttachments) {
            return pdf::recognizes(prefix);
        }
        if game::label(prefix).is_some() || ihex::recognizes(prefix) || firmware::recognizes(prefix)
        {
            return true;
        }
        if let Some(at) = pe_offset(prefix) {
            return usize::try_from(at)
                .ok()
                .and_then(|i| prefix.get(i..))
                .is_some_and(pe_header);
        }
        objects::recognizes(prefix)
            || image::is_coff(prefix)
            || image::is_big_coff(prefix)
            || image::is_te(prefix)
    }
    fn prefer_embedded_archive(&self, prefix: &[u8]) -> bool {
        objects::sectionless(prefix)
    }
    fn signature_at(&self, prefix: &[u8]) -> Option<SignatureProbe> {
        game::directory_probe(prefix).or_else(|| {
            pe_offset(prefix)
                .filter(|at| at + PE_PROBE as u64 > prefix.len() as u64)
                .map(|offset| SignatureProbe {
                    offset,
                    length: PE_PROBE,
                    identify: |header| pe_header(header).then_some(PE),
                })
        })
    }
    /// A firmware image can start with a jump or with empty space. A volume of
    /// firmware can be in any disk image as well, so its places count only when
    /// nothing else is recognized.
    fn recognizes_index(
        &self,
        _name: &str,
        prefix: &[u8],
        source: &Arc<dyn ReadSource>,
        meter: &ReadMeter,
        _limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<&'static str>, ArchiveError> {
        if !firmware::begins_empty(prefix) {
            return Ok(None);
        }
        for offset in firmware::probes() {
            cancel.check()?;
            let mut header = [0; firmware::HEADER];
            let count = source.read_at(offset, &mut header)?;
            meter.add(count as u64);
            if firmware::probe(&header[..count]) {
                return Ok(Some(UEFI));
            }
        }
        Ok(None)
    }
    fn recognized_format(&self, _name: &str, prefix: &[u8]) -> Option<String> {
        Some(
            if game::label(prefix).is_some() {
                QUAKE
            } else if ihex::recognizes(prefix) {
                IHEX
            } else if firmware::recognizes(prefix) {
                UEFI
            } else if pe_offset(prefix).is_some() {
                PE
            } else {
                OBJECT
            }
            .into(),
        )
    }
    fn meters_reads(&self) -> bool {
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
        if matches!(self, Self::PdfAttachments) {
            cancel.check()?;
            let host = HostFile::from_open(source.path, source.file, None, true)?;
            return pdf::open(
                Arc::new(host),
                Some(source.meter),
                policy,
                limits,
                cancel,
                password,
                progress,
            );
        }
        open_source(source, limits, cancel, progress)
    }
}

fn open_source(
    source: ProviderSource,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<OpenedArchive, ArchiveError> {
    cancel.check()?;
    let marked = source.file.try_clone()?;
    let host = Arc::new(HostFile::from_open(source.path, source.file, None, true)?);
    let whole = Span::whole(host.len());
    let mut index = Index::new(host, source.meter, limits, cancel, progress);
    let sector = index.read(whole.part(0, whole.len.min(512))?)?;
    let bytes = &sector[..sector.len().min(64)];
    let format = if let Some(label) = game::container(bytes) {
        game::read(&mut index, whole, bytes, label)?;
        QUAKE
    } else if ihex::recognizes(bytes) {
        ihex::read(&mut index, whole)?;
        IHEX
    } else if firmware::recognizes(&sector) || firmware::begins_empty(&sector) {
        firmware::read(&mut index, whole, &sector)?;
        UEFI
    } else if let Some(at) = pe_offset(bytes) {
        image::pe(&mut index, whole, at)?;
        PE
    } else {
        if image::is_te(bytes) || image::is_big_coff(bytes) || image::is_coff(bytes) {
            image::object(&mut index, whole, bytes)?;
        } else {
            objects::read(&mut index, whole, bytes)?;
        }
        OBJECT
    };
    index.finish(marked, format)
}
