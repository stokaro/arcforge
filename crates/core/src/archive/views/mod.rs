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
mod objects;
mod pdf;
mod resources;
mod session;

use super::registry::{ArchiveProvider, OpenedArchive, ProviderSource, SignatureProbe};
use super::source::{HostFile, ReadSource};
use super::zip_metadata::policy::EXTRACT_DEFAULT;
use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken,
    FilenamePolicy, FormatCapabilities, MetadataOperation, MetadataPolicy, OpenProgressSink,
    ProviderDescriptor,
};
use index::{Index, Span, le16, le32};
use std::sync::Arc;

pub(super) const PROVIDER: &str = "object-views-rs";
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
            label: "Quake PAK and WAD".into(),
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
            preview_compression: vec!["stored".into(), "lzma".into()],
            extraction_compression: vec!["stored".into(), "lzma".into()],
            ..pe.clone()
        };
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![pe, objects, hex, uefi, quake, pdf],
        }
    }
}

pub(super) fn pe_offset(bytes: &[u8]) -> Option<u64> {
    if !bytes.starts_with(b"MZ") || bytes.len() < 64 {
        return None;
    }
    let offset = le32(bytes, 60);
    (offset >= 64).then_some(offset)
}

// A stub may contain the PE magic without an image header. Recognize
// the combination of signature, section count and optional header
// layout before offering an outer view, even after a long DOS stub.
const PE_PROBE: usize = 26;

pub(super) fn pe_header(header: &[u8]) -> bool {
    header.len() >= PE_PROBE
        && header.starts_with(b"PE\0\0")
        && le16(header, 6) != 0
        && match le16(header, 24) {
            0x10b => le16(header, 20) >= 96,
            0x20b => le16(header, 20) >= 112,
            _ => false,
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
        objects::recognizes(prefix) || image::is_coff(prefix) || image::is_te(prefix)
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
    let bytes = index.read(whole.part(0, whole.len.min(64))?)?;
    let format = if let Some(label) = game::container(&bytes) {
        game::read(&mut index, whole, &bytes, label)?;
        QUAKE
    } else if ihex::recognizes(&bytes) {
        ihex::read(&mut index, whole)?;
        IHEX
    } else if firmware::recognizes(&bytes) {
        firmware::read(&mut index, whole, &bytes)?;
        UEFI
    } else if let Some(at) = pe_offset(&bytes) {
        image::pe(&mut index, whole, at)?;
        PE
    } else {
        if image::is_te(&bytes) || image::is_coff(&bytes) {
            image::object(&mut index, whole, &bytes)?;
        } else {
            objects::read(&mut index, whole, &bytes)?;
        }
        OBJECT
    };
    index.finish(marked, format)
}
