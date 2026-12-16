//! Read-only disk images. Each reader receives just the selected window.
//! Partition labels describe the table's claim, not a filesystem verdict.
mod apple;
mod exfat;
mod ext;
mod fat;
mod filesystem;
mod gpt;
mod mbr;
mod ntfs;

use super::super::registry::{
    ArchiveProvider, OpenedArchive, ProviderSource, RawView, SignatureProbe,
};
use super::super::source::{HostFile, ReadMeter, SourceWindow};
use super::super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken,
    FilenamePolicy, FormatCapabilities, FormatDetail, MetadataOperation, MetadataPolicy,
    OpenProgressSink, ProviderDescriptor,
};
use super::index::{Index, Span, bad, component, le32};
use std::sync::Arc;

pub(in crate::archive) const PROVIDER: &str = "disk-images-rs";
pub(super) const RAW: &str = "raw-disk";
const RAW_LABEL: &str = "Raw disk image";
const FAT: &str = "fat";
const EXFAT: &str = "exfat";
const NTFS: &str = "ntfs";
const EXT2: &str = "ext2";
const EXT3: &str = "ext3";
const EXT4: &str = "ext4";

pub(super) fn is_volume(format: &str) -> bool {
    matches!(format, FAT | EXFAT | NTFS | EXT2 | EXT3 | EXT4)
}
const MBR: &str = "mbr";
const GPT: &str = "gpt";
const APM: &str = "apm";

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Copy the selected data to regular files with filesystem defaults. Leave disk layout, permissions and device settings alone.",
    &[super::EXTRACT_DEFAULT],
);

pub(super) fn is_table(format: &str) -> bool {
    matches!(format, MBR | GPT | APM)
}

pub(in crate::archive) struct DiskProvider {
    raw: bool,
}

pub(super) fn table_label(prefix: &[u8]) -> Option<&'static str> {
    match signature(prefix).or_else(|| ext::identify(prefix.get(1024..)?))? {
        MBR => Some("MBR partition table"),
        GPT => Some("GUID partition table"),
        APM => Some("Apple partition map"),
        FAT => Some("FAT volume"),
        EXFAT => Some("exFAT volume"),
        NTFS => Some("NTFS volume"),
        EXT2 => Some("ext2 volume"),
        EXT3 => Some("ext3 volume"),
        EXT4 => Some("ext4 volume"),
        _ => None,
    }
}

fn signature(prefix: &[u8]) -> Option<&'static str> {
    if prefix.len() < 512 {
        return None;
    }
    if prefix.starts_with(b"\xeb\x76\x90EXFAT   ") && prefix[510..512] == [0x55, 0xaa] {
        return Some(EXFAT);
    }
    if prefix[0] == 0xeb
        && prefix[2] == 0x90
        && &prefix[3..11] == b"NTFS    "
        && prefix[510..512] == [0x55, 0xaa]
    {
        return Some(NTFS);
    }
    if fat::recognizes(prefix) {
        return Some(FAT);
    }
    if prefix.starts_with(b"ER")
        && matches!(be16(prefix, 2), 512 | 2048 | 4096)
        && be32(prefix, 4) > 1
    {
        return Some(APM);
    }
    if prefix[510..512] != [0x55, 0xaa] || prefix.starts_with(b"MZ") {
        return None;
    }
    let slots = &prefix[446..510];
    if slots.as_chunks::<16>().0.iter().any(|s| s[4] == 0xee) {
        return Some(GPT);
    }
    // A boot record has the very same two-byte trailer. Require evidence
    // of a table, even when it contains no partitions.
    let used = slots
        .as_chunks::<16>()
        .0
        .iter()
        .any(|s| s[4] != 0 && matches!(s[0], 0 | 0x80));
    let empty = slots == [0; 64] && prefix[440..444] != [0; 4] && prefix[444..446] == [0; 2];
    (used || empty).then_some(MBR)
}

fn variant(id: &str, label: &str) -> FormatCapabilities {
    FormatCapabilities {
        id: id.into(),
        label: label.into(),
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
    }
}

impl DiskProvider {
    pub(in crate::archive) const TABLE: Self = Self { raw: false };

    fn open_region(
        &self,
        source: ProviderSource,
        window: SourceWindow,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        let marked = source.file.try_clone()?;
        let host = Arc::new(HostFile::from_open(source.path, source.file, None, true)?);
        let whole = Span::whole(window.len());
        let mut ix = Index::new(host, source.meter, limits, cancel, progress).within(window)?;
        let format = if self.raw {
            ix.raw(
                "Disk image.bin".into(),
                b"",
                whole,
                vec![FormatDetail::new("Length", whole.len.to_string())],
            )?;
            RAW
        } else {
            let head = ix.read(whole.part(0, 512)?)?;
            let Some(format) = signature(&head) else {
                let found = ext::read(&mut ix, whole)?;
                return ix.finish(marked, found);
            };
            match format {
                MBR => mbr::read(&mut ix, whole, &head)?,
                GPT => gpt::read(&mut ix, whole, &head)?,
                APM => apple::read(&mut ix, whole, &head)?,
                FAT => fat::read(&mut ix, whole, &head)?,
                EXFAT => exfat::read(&mut ix, whole, &head)?,
                NTFS => ntfs::read(&mut ix, whole, &head)?,
                _ => unreachable!(),
            }
            format
        };
        ix.finish(marked, format)
    }
}

impl ArchiveProvider for DiskProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor {
            id: PROVIDER.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            variants: vec![
                variant(MBR, "MBR partition table"),
                variant(GPT, "GUID partition table"),
                variant(APM, "Apple partition map"),
                variant(RAW, RAW_LABEL),
                variant(FAT, "FAT volume"),
                variant(EXFAT, "exFAT volume"),
                variant(NTFS, "NTFS volume"),
                variant(EXT2, "ext2 volume"),
                variant(EXT3, "ext3 volume"),
                variant(EXT4, "ext4 volume"),
            ],
        }
    }
    fn recognizes(&self, prefix: &[u8]) -> bool {
        signature(prefix).is_some()
    }
    fn recognized_format(&self, _name: &str, prefix: &[u8]) -> Option<String> {
        signature(prefix).map(String::from)
    }
    fn signature_at(&self, prefix: &[u8]) -> Option<SignatureProbe> {
        (prefix.len() == 512 && signature(prefix).is_none()).then_some(SignatureProbe {
            offset: 1024,
            length: 104,
            identify: ext::identify,
        })
    }
    fn raw_view(&self) -> Option<RawView> {
        Some(RawView {
            format: RAW,
            evidence: "All bytes of the image, including unallocated space.",
            reader: || Box::new(Self { raw: true }),
        })
    }
    fn meters_reads(&self) -> bool {
        true
    }
    fn reads_windows(&self) -> bool {
        true
    }
    fn open(
        &self,
        source: ProviderSource,
        _: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _: Option<&ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        let window = SourceWindow::whole(source.file.metadata()?.len());
        self.open_region(source, window, limits, cancel, &OpenProgressSink::default())
    }
    fn open_window(
        &self,
        mut source: ProviderSource,
        window: SourceWindow,
        meter: &ReadMeter,
        _: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        source.meter = meter.clone();
        self.open_region(source, window, limits, cancel, progress)
    }
}

fn be16(b: &[u8], i: usize) -> u64 {
    u16::from_be_bytes(b[i..i + 2].try_into().expect("two-byte field")).into()
}
fn be32(b: &[u8], i: usize) -> u64 {
    u32::from_be_bytes(b[i..i + 4].try_into().expect("four-byte field")).into()
}

fn blocks(image: Span, start: u64, count: u64, width: u64) -> Result<Span, ArchiveError> {
    if count == 0 || start == 0 {
        return Err(bad("empty partition or reserved block zero"));
    }
    let at = start
        .checked_mul(width)
        .ok_or_else(|| bad("partition table offset overflow"))?;
    image.table(at, count, width)
}

struct Partition<'a> {
    number: u64,
    label: &'a str,
    original: &'a [u8],
    kind: String,
    sector: u64,
    span: Span,
}

impl Partition<'_> {
    fn publish(&self, ix: &mut Index<'_>, extra: Vec<FormatDetail>) -> Result<(), ArchiveError> {
        let mut path = format!("Partition {}", self.number);
        if !self.label.is_empty() {
            path.push_str(" - ");
            path.push_str(&component(self.label.as_bytes()).replace("%20", " "));
        }
        path.push_str(".img");
        let mut details = vec![
            FormatDetail::new("Partition", self.number.to_string()),
            FormatDetail::new("Type", self.kind.clone()),
            FormatDetail::new("Sector size", self.sector.to_string()),
            FormatDetail::new("First sector", (self.span.at / self.sector).to_string()),
            FormatDetail::new("Byte offset", self.span.at.to_string()),
            FormatDetail::new("Length", self.span.len.to_string()),
        ];
        if !self.label.is_empty() {
            details.push(FormatDetail::new("Label", self.label.into()));
        }
        details.extend(extra);
        ix.raw(path, self.original, self.span, details)?;
        Ok(())
    }
}
