//! Read-only disk images. Each reader receives just the selected window.
//! Partition labels describe the table's claim, not a filesystem verdict.
mod apfs;
mod btrfs;
pub(super) use apfs::{COPY_NOTE, SNAPSHOTS};
pub(super) use btrfs::{Data as BtrfsData, is_btrfs};
mod apple;
mod cramfs;
mod squashfs;
mod stored;
pub(super) const SQUASHFS: &str = "squashfs";
mod ahead;
mod decoder;
mod packed;
mod unix;
pub(super) use ahead::{Blocks, Work};
pub(super) use packed::Block;
pub(super) const CRAMFS: &str = "cramfs";
mod udif;
pub(super) use udif::{Image as Udif, Unlocked};
pub(super) const DMG: &str = "dmg";
mod areas;
mod clusters;
mod image;
mod linked;
pub(super) use linked::is_linked;
mod qcow;
mod vdi;
mod vhd;
mod vhdx;
mod vmdk;
use image::Guest;
pub(super) use image::Mapping;
mod claims;
mod exfat;
mod ext;
mod fat;
mod filesystem;
pub(super) use filesystem::{Problem, apart, text_component};
mod gpt;
mod hfs;
mod lvm;
mod mac;
mod mbr;
mod ntfs;
pub(super) use ntfs::Packed as NtfsPacked;
mod optical;
mod tree;
mod xfs;
pub(super) use optical::{BOOT, ISO, SESSIONS, UDF};
mod disc;
pub(super) use disc::{CUE, ISZ, MDS, NRG, is_set as is_disc_set};

use super::super::registry::{
    ArchivePlacement, ArchiveProvider, OpenedArchive, ProgramSearch, ProviderSource,
    SignatureProbe, SourceView,
};
use super::super::source::{
    Beside, HostFile, ImageOrigin, ReadMeter, ReadSource, SetSource, Siblings, SidecarAccess,
    SourceWindow,
};
use super::super::zip_metadata::policy::{RESTORE_TIMES, RESTORE_TIMES_AND_PERMISSIONS};
use super::super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken,
    FilenamePolicy, FormatCapabilities, FormatDetail, MetadataOperation, MetadataPolicy,
    OpenProgressSink, ProviderDescriptor,
};
use super::index::{Index, Piece, Span, bad, component, le32};
use std::sync::Arc;

pub(in crate::archive) const PROVIDER: &str = "disk-images-rs";
pub(super) const RAW: &str = "raw-disk";
const RAW_LABEL: &str = "Raw disk image";
const VDI: &str = "vdi";
const VHD: &str = "vhd";
const VHDX: &str = "vhdx";
const VMDK: &str = "vmdk";
const QCOW: &str = "qcow";
const QCOW2: &str = "qcow2";
pub(super) fn is_virtual(format: &str) -> bool {
    matches!(format, VDI | VHD | VHDX | VMDK | QCOW | QCOW2)
}
/// Physical volumes of LVM, with the logical volumes of their group.
const LVM: &str = "lvm";
const XFS: &str = "xfs";
use btrfs::{BTRFS, SUBVOLUMES};

/// Formats that can have a part of their data on other partitions.
pub(super) fn uses_partitions(format: &str) -> bool {
    matches!(format, LVM | BTRFS | SUBVOLUMES)
}
const FAT: &str = "fat";
const EXFAT: &str = "exfat";
const NTFS: &str = "ntfs";
const EXT2: &str = "ext2";
const EXT3: &str = "ext3";
const EXT4: &str = "ext4";

pub(super) fn is_volume(format: &str) -> bool {
    matches!(
        format,
        FAT | EXFAT
            | NTFS
            | EXT2
            | EXT3
            | EXT4
            | XFS
            | BTRFS
            | SUBVOLUMES
            | hfs::HFS
            | hfs::HFSPLUS
            | hfs::HFSX
            | apfs::APFS
    )
}

/// What the link target `target` names below the top folder of the volume. A
/// volume with macOS or a disc is no top of a file system for its links: a disk
/// image has a link to `/Applications` of the computer that it is opened on.
pub(super) fn target_from_top<'a>(format: &str, target: &'a str) -> Option<&'a str> {
    let path = target.strip_prefix('/')?;
    match format {
        SQUASHFS | CRAMFS | EXT2 | EXT3 | EXT4 | XFS => Some(path),
        // Two slashes are the start of a network path of Windows.
        NTFS => Some(path).filter(|path| !path.starts_with('/')),
        _ => None,
    }
}

/// A file system identified by its superblock 1024 bytes in: ext, HFS or
/// HFS+.
fn superblock(s: &[u8]) -> Option<&'static str> {
    ext::identify(s).or_else(|| hfs::identify(s))
}
const MBR: &str = "mbr";
const GPT: &str = "gpt";
const APM: &str = "apm";

const POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Extract,
    "Copy the selected data to regular files with their times and, from Unix file systems, their permissions, less the umask.",
    &[super::EXTRACT_DEFAULT],
);

pub(super) fn is_table(format: &str) -> bool {
    matches!(format, MBR | GPT | APM)
}

/// What an open of a recognized image lists.
#[derive(Clone, Copy, PartialEq)]
enum View {
    /// The partitions or files of the image.
    Contents,
    /// The original bytes, as one item.
    Raw,
    /// An image of each snapshot of an APFS container.
    Snapshots,
    /// All subvolumes of a Btrfs volume.
    Subvolumes,
    /// A partition table of an image that opens as something else.
    Table(&'static str),
    /// The images that a computer starts from an optical disc.
    Boot,
    /// A disc after each of its earlier sessions.
    Sessions,
    /// A file system of a disc that opens as another one.
    Tree(&'static str),
}

pub(in crate::archive) struct DiskProvider {
    view: View,
}

pub(super) fn table_label(prefix: &[u8]) -> Option<&'static str> {
    let found = signature(prefix)
        .filter(|id| !is_table(id))
        .or_else(|| superblock(prefix.get(1024..)?))
        .or_else(|| optical_prefix(prefix))
        .or_else(|| signature(prefix))
        .or_else(|| label(prefix))
        .or_else(|| {
            let (at, len) = btrfs::SIGNATURE;
            let magic = prefix.get(at as usize..at as usize + len)?;
            btrfs::identify(magic).then_some(BTRFS)
        });
    match found? {
        ISO => Some("ISO 9660 image"),
        UDF => Some("UDF image"),
        CUE => Some("CUE sheet"),
        NRG => Some("Nero image"),
        MDS => Some("Alcohol 120% image"),
        ISZ => Some("ISZ image"),
        disc::SECTORS => Some("Raw CD sectors"),
        DMG => Some("DMG (UDIF)"),
        CRAMFS => Some("CramFS volume"),
        SQUASHFS => Some("SquashFS volume"),
        VDI => Some("VirtualBox disk image"),
        VHD => Some("Virtual hard disk"),
        VHDX => Some("Hyper-V disk image"),
        VMDK => Some("VMware disk image"),
        QCOW => Some("QCOW disk image"),
        QCOW2 => Some("QCOW2 disk image"),
        MBR => Some("MBR partition table"),
        GPT => Some("GUID partition table"),
        APM => Some("Apple partition map"),
        FAT => Some("FAT volume"),
        EXFAT => Some("exFAT volume"),
        NTFS => Some("NTFS volume"),
        EXT2 => Some("ext2 volume"),
        EXT3 => Some("ext3 volume"),
        EXT4 => Some("ext4 volume"),
        hfs::HFS => Some("HFS volume"),
        hfs::HFSPLUS => Some("HFS+ volume"),
        hfs::HFSX => Some("HFSX volume"),
        apfs::APFS => Some("APFS container"),
        LVM => Some("LVM physical volume"),
        XFS => Some("XFS volume"),
        BTRFS => Some("Btrfs volume"),
        _ => None,
    }
}

/// A physical volume of LVM has its label in one of the first sectors.
fn label(prefix: &[u8]) -> Option<&'static str> {
    let mut sectors = prefix
        .as_chunks::<512>()
        .0
        .iter()
        .take(lvm::LABELS as usize);
    sectors.any(|sector| lvm::identify(sector)).then_some(LVM)
}

/// The optical decision for bytes already in memory, such as a long
/// partition prefix.
fn optical_prefix(prefix: &[u8]) -> Option<&'static str> {
    let sector = |n: u64| prefix.get((n * 2048) as usize..(n * 2048 + 8) as usize);
    (optical::FIRST + 1..=optical::LAST)
        .filter_map(sector)
        .find_map(optical::nsr)
        .or_else(|| sector(optical::FIRST).and_then(optical::primary))
}

fn signature(prefix: &[u8]) -> Option<&'static str> {
    if prefix.starts_with(b"hsqs") || prefix.starts_with(b"sqsh") {
        return Some(SQUASHFS);
    }
    if cramfs::recognizes(prefix) {
        return Some(CRAMFS);
    }
    if udif::is_encrypted(prefix) {
        return Some(DMG);
    }
    if apfs::identify(prefix) {
        return Some(apfs::APFS);
    }
    if prefix.len() >= 8 && prefix.starts_with(b"QFI\xfb") {
        return Some(if be32(prefix, 4) == 1 { QCOW } else { QCOW2 });
    }
    if disc::mds::recognizes(prefix) {
        return Some(MDS);
    }
    if disc::isz::recognizes(prefix) {
        return Some(ISZ);
    }
    if disc::cue::recognizes(prefix) {
        return Some(CUE);
    }
    if vmdk::is_descriptor(prefix) {
        return Some(VMDK);
    }
    if disc::raw::recognizes(prefix) {
        return Some(disc::SECTORS);
    }
    if prefix.len() < 512 {
        return None;
    }
    if prefix.starts_with(b"vhdxfile") {
        return Some(VHDX);
    }
    if prefix.starts_with(b"KDMV") {
        return Some(VMDK);
    }
    if prefix.starts_with(b"conectix") {
        return Some(VHD);
    }
    if xfs::identify(prefix) {
        return Some(XFS);
    }
    if le32(prefix, 64) == 0xbeda107f {
        return Some(VDI);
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
    let codecs = if id == SQUASHFS {
        ["stored", "deflate", "lzma2", "lzma", "lzo", "lz4", "zstd"]
            .map(String::from)
            .to_vec()
    } else if matches!(id, ISO | VMDK | QCOW) {
        vec!["stored".into(), "deflate".into()]
    } else if id == QCOW2 {
        vec!["stored".into(), "deflate".into(), "zstd".into()]
    } else if is_btrfs(id) {
        ["stored", "deflate", "lzo", "zstd"]
            .map(String::from)
            .to_vec()
    } else if id == ISZ {
        vec!["stored".into(), "deflate".into(), "bzip2".into()]
    } else if id == CRAMFS {
        vec!["deflate".into()]
    } else if id == NTFS {
        ["stored", "lznt1", "xpress", "lzx"]
            .map(String::from)
            .to_vec()
    } else if matches!(id, hfs::HFSPLUS | hfs::HFSX | apfs::APFS) {
        vec!["stored".into(), "deflate".into(), "lzfse".into()]
    } else if id == DMG {
        vec![
            "stored".into(),
            "deflate".into(),
            "bzip2".into(),
            "lzfse".into(),
            "lzma2".into(),
        ]
    } else {
        vec!["stored".into()]
    };
    let mut operations = vec![
        ArchiveCapability::List,
        ArchiveCapability::Info,
        ArchiveCapability::Preview,
        ArchiveCapability::Extract,
        ArchiveCapability::Test,
        ArchiveCapability::Hash,
    ];
    if matches!(id, FAT | ISO) {
        operations.push(ArchiveCapability::ReinterpretNames);
    }
    FormatCapabilities {
        id: id.into(),
        label: label.into(),
        extension: String::new(),
        operations,
        preview_compression: codecs.clone(),
        extraction_compression: codecs,
        write_compression: Vec::new(),
        write_encryption: Vec::new(),
        encrypted_content: id == DMG,
        encrypted_headers: id == DMG,
        // Descriptors, split images and overlays can read neighboring files.
        multi_disk: disc::is_set(id) || id == ISZ || uses_partitions(id) || is_linked(id),
        solid_streams: false,
        metadata_policies: match id {
            SQUASHFS
            | CRAMFS
            | EXT2
            | EXT3
            | EXT4
            | XFS
            | BTRFS
            | SUBVOLUMES
            | hfs::HFSPLUS
            | hfs::HFSX
            | apfs::APFS
            | ISO
            | UDF => vec![POLICY, RESTORE_TIMES_AND_PERMISSIONS],
            FAT | EXFAT | NTFS | hfs::HFS | SNAPSHOTS => vec![POLICY, RESTORE_TIMES],
            _ => vec![POLICY],
        },
        write: false,
    }
}

impl DiskProvider {
    pub(in crate::archive) const TABLE: Self = Self {
        view: View::Contents,
    };

    /// The format of a selected file whose tracks are in other files.
    fn head(&self, ix: &mut Index<'_>, whole: Span) -> Result<Vec<u8>, ArchiveError> {
        if self.view != View::Contents {
            return Ok(Vec::new());
        }
        ix.read(whole.part(0, 512.min(whole.len))?)
    }

    #[expect(clippy::too_many_arguments, reason = "what every way to open gives")]
    fn open_region(
        &self,
        source: ProviderSource,
        window: Option<SourceWindow>,
        sidecars: Option<&SidecarAccess>,
        names: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        cancel.check()?;
        let origin = Arc::new(ImageOrigin {
            path: source.path.clone(),
            file: source.file.try_clone()?,
        });
        let host = Arc::new(HostFile::from_open(
            source.path.clone(),
            source.file.try_clone()?,
            None,
            true,
        )?);
        let full = SourceWindow::whole(host.len());
        let range = window.unwrap_or(full);
        let mut ix =
            Index::new(host, source.meter.clone(), limits, cancel, progress).within(range)?;
        ix.policy = names.clone();
        let whole = Span::whole(range.len());
        let head = self.head(&mut ix, whole)?;
        if window.is_none()
            && let Some(format) = signature(&head)
            && (disc::is_set(format) || (format == ISZ && disc::isz::segmented(&head)))
        {
            return disc::open_set(source, format, head, sidecars, limits, cancel, progress);
        }
        // Only the image that was opened by itself has a folder.
        let access = sidecars
            .filter(|_| window.is_none() && signature(&head).is_some_and(is_linked))
            .map(linked::access);
        let beside = match &access {
            Some(access) => {
                let (file, beside) =
                    Beside::selected(&origin.path, origin.file.try_clone()?, access)?;
                ix.replace_source(file);
                beside
            }
            None => Beside::Alone,
        };
        self.open_index(ix, whole, origin, head, beside, password)
    }
    fn open_index(
        &self,
        mut ix: Index<'_>,
        whole: Span,
        origin: Arc<ImageOrigin>,
        head: Vec<u8>,
        beside: Beside<'_>,
        password: Option<&ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        let format = if self.view == View::Snapshots {
            apfs::read_snapshots(&mut ix, whole)?;
            apfs::SNAPSHOTS
        } else if self.view == View::Subvolumes {
            btrfs::read(&mut ix, whole, &beside, true)?;
            SUBVOLUMES
        } else if let View::Table(format) = self.view {
            let head = ix.read(whole.part(0, 512)?)?;
            match format {
                GPT => gpt::read(&mut ix, whole, &head, true)?,
                APM => apple::read(&mut ix, whole, &head, true)?,
                _ => mbr::read_hybrid(&mut ix, whole, &head)?,
            }
            format
        } else if self.view == View::Boot {
            optical::read_boot(&mut ix, whole)?;
            optical::BOOT
        } else if self.view == View::Sessions {
            optical::read_sessions(&mut ix, whole)?;
            SESSIONS
        } else if let View::Tree(format) = self.view {
            let note = optical::others(&mut ix, whole, format)?;
            let format = match format {
                ISO | UDF => {
                    optical::read(&mut ix, whole, format)?;
                    format
                }
                _ => hfs::read(&mut ix, whole)?,
            };
            if let Some(note) = note {
                ix.fact("Other file systems", note);
            }
            format
        } else if self.view == View::Raw {
            ix.raw(
                "Disk image.bin".into(),
                b"",
                whole,
                vec![FormatDetail::new("Length", whole.len.to_string())],
            )?;
            RAW
        } else {
            let trailer = if let Some(probe) = self.trailer_signature(whole.len) {
                (probe.identify)(&ix.read(whole.part(probe.offset, probe.length as u64)?)?)
            } else {
                None
            };
            // The same order as detection: a trailer, then an ext or HFS
            // superblock, then optical descriptors, which also beat a
            // hybrid image's partition table, then the first sector.
            let first = signature(&head);
            let probe = if first.is_none() && whole.len > 1024 {
                ix.read(whole.part(1024, 512.min(whole.len - 1024))?)?
            } else {
                Vec::new()
            };
            let at_1024 = superblock(&probe);
            let optical = if trailer.is_none() && at_1024.is_none() && first.is_none_or(is_table) {
                optical::identify(&mut ix, whole)?
            } else {
                None
            };
            let mut found = trailer.or(at_1024).or(optical).or(first);
            // Other systems leave the sector of the label alone, so it can be old.
            if found.is_none() {
                let start = whole.part(0, whole.len.min(lvm::LABELS * 512))?;
                found = label(&ix.read(start)?);
            }
            let (at, len) = btrfs::SIGNATURE;
            if found.is_none()
                && let Ok(magic) = whole.part(at, len as u64)
                && btrfs::identify(&ix.read(magic)?)
            {
                found = Some(BTRFS);
            }
            if found.is_none()
                && let Some(at) = fat::table_start(&head)
                && let Ok(table) = whole.part(at, 3)
                && fat::is_table(&ix.read(table)?)
            {
                found = Some(FAT);
            }
            let format = match found {
                Some(format) => optical::settle(&mut ix, whole, format)?,
                None => EXT2,
            };
            match format {
                ISO | UDF => {
                    let note = optical::others(&mut ix, whole, format)?;
                    optical::read(&mut ix, whole, format)?;
                    if let Some(note) = note {
                        ix.fact("Other file systems", note);
                    }
                }
                hfs::HFS | hfs::HFSPLUS | hfs::HFSX => {
                    let found = hfs::read(&mut ix, whole)?;
                    return ix.finish_from(origin, found);
                }
                EXT2 | EXT3 | EXT4 => {
                    let found = ext::read(&mut ix, whole)?;
                    return ix.finish_from(origin, found);
                }
                NRG => disc::nrg::read(&mut ix, whole)?,
                ISZ => disc::isz::read(&mut ix, whole)?,
                disc::SECTORS => disc::raw::read(&mut ix, whole, &head)?,
                CUE | MDS => {
                    return Err(ArchiveError::Unsupported(
                        "This disc image keeps its tracks in files beside it. Open it from its own folder.".into(),
                    ));
                }
                SQUASHFS => {
                    ix.book_scratch();
                    squashfs::read(&mut ix, whole, &head)?
                }
                CRAMFS => {
                    ix.book_scratch();
                    cramfs::read(&mut ix, whole, &head)?
                }
                DMG => udif::read(&mut ix, whole, &head, password)?,
                VDI => vdi::read(&mut ix, whole, &head)?.publish(&mut ix)?,
                VHD => vhd::read(&mut ix, whole, &head)?.publish(&mut ix)?,
                VHDX => vhdx::read(&mut ix, whole)?.publish(&mut ix)?,
                VMDK | QCOW | QCOW2 => linked::read(&mut ix, beside, format)?,
                MBR => mbr::read(&mut ix, whole, &head)?,
                GPT => gpt::read(&mut ix, whole, &head, false)?,
                APM => apple::read(&mut ix, whole, &head, false)?,
                FAT => fat::read(&mut ix, whole, &head)?,
                EXFAT => exfat::read(&mut ix, whole, &head)?,
                NTFS => ntfs::read(&mut ix, whole, &head)?,
                apfs::APFS => apfs::read(&mut ix, whole)?,
                LVM => lvm::read(&mut ix, whole, &beside)?,
                XFS => xfs::read(&mut ix, whole)?,
                BTRFS => btrfs::read(&mut ix, whole, &beside, false)?,
                _ => unreachable!(),
            }
            format
        };
        ix.finish_from(origin, format)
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
                variant(XFS, "XFS volume"),
                variant(BTRFS, "Btrfs volume"),
                variant(SUBVOLUMES, "Btrfs subvolumes"),
                variant(hfs::HFS, "HFS volume"),
                variant(hfs::HFSPLUS, "HFS+ volume"),
                variant(hfs::HFSX, "HFSX volume"),
                variant(apfs::APFS, "APFS container"),
                variant(apfs::SNAPSHOTS, "APFS snapshots"),
                variant(LVM, "LVM physical volume"),
                variant(DMG, "DMG (UDIF)"),
                variant(CRAMFS, "CramFS volume"),
                variant(SQUASHFS, "SquashFS volume"),
                variant(ISO, "ISO 9660 image"),
                variant(UDF, "UDF image"),
                variant(BOOT, "El Torito boot images"),
                variant(SESSIONS, "Earlier disc sessions"),
                variant(CUE, "CUE sheet"),
                variant(NRG, "Nero image"),
                variant(MDS, "Alcohol 120% image"),
                variant(ISZ, "ISZ image"),
                variant(disc::SECTORS, "Raw CD sectors"),
                variant(VDI, "VirtualBox disk image"),
                variant(VHD, "Virtual hard disk"),
                variant(VHDX, "Hyper-V disk image"),
                variant(VMDK, "VMware disk image"),
                variant(QCOW, "QCOW disk image"),
                variant(QCOW2, "QCOW2 disk image"),
            ],
        }
    }
    fn recognizes(&self, prefix: &[u8]) -> bool {
        signature(prefix).is_some()
    }
    fn recognized_format(&self, _name: &str, prefix: &[u8]) -> Option<String> {
        signature(prefix).map(String::from)
    }
    fn trailer_signature(&self, len: u64) -> Option<SignatureProbe> {
        if len < 1024 {
            return None;
        }
        Some(SignatureProbe {
            offset: len - 512,
            length: 512,
            // A guest's final sector may begin with the cookie. Only
            // a plausible VHD header should take precedence over it.
            identify: |b| {
                if b.starts_with(b"koly") && be32(b, 4) == 4 && be32(b, 8) == 512 {
                    return Some(DMG);
                }
                if disc::nrg::trailer(b) {
                    return Some(NRG);
                }
                (b.starts_with(b"conectix")
                    && be32(b, 12) == 0x10000
                    && be32(b, 8) & !3 == 0
                    && matches!(be32(b, 60), 2..=4))
                .then_some(VHD)
            },
        })
    }
    fn embeds_first_stream(&self, format: &str) -> bool {
        format == DMG
    }
    fn signatures_at(&self, prefix: &[u8]) -> Vec<SignatureProbe> {
        let first = signature(prefix);
        let mut probes = Vec::new();
        if prefix.len() != 512 {
            return probes;
        }
        // Later probes win. A hybrid image's partition table yields to
        // its ISO 9660 or UDF volume; an ext or HFS superblock beats both.
        if first.is_none()
            && let Some(offset) = fat::table_start(prefix)
        {
            probes.push(SignatureProbe {
                offset,
                length: 3,
                identify: |b| fat::is_table(b).then_some(FAT),
            });
        }
        if first.is_none() {
            // The first sector is there already.
            let is_first = lvm::identify(prefix);
            probes.extend(lvm::PROBES.into_iter().skip(usize::from(!is_first)));
            let (offset, length) = btrfs::SIGNATURE;
            probes.push(SignatureProbe {
                offset,
                length,
                identify: |magic| btrfs::identify(magic).then_some(BTRFS),
            });
        }
        if first.is_none_or(is_table) {
            probes.push(SignatureProbe {
                offset: optical::FIRST * 2048,
                length: 8,
                identify: optical::primary,
            });
            for sector in optical::FIRST + 1..=optical::LAST {
                probes.push(SignatureProbe {
                    offset: sector * 2048,
                    length: 8,
                    identify: optical::nsr,
                });
            }
        }
        if first.is_none() {
            probes.push(SignatureProbe {
                offset: 1024,
                // Up to the HFS wrapper's embedded volume signature and extent.
                length: 130,
                identify: superblock,
            });
        }
        probes
    }
    fn settle(
        &self,
        format: &'static str,
        source: &Arc<dyn ReadSource>,
        meter: &ReadMeter,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<&'static str>, ArchiveError> {
        if format != UDF && !hfs::is_hfs(format) {
            return Ok(None);
        }
        let mut settled = format;
        look(Arc::clone(source), meter, limits, cancel, |ix, whole| {
            settled = optical::settle(ix, whole, format)?;
            Ok(true)
        })?;
        Ok(Some(settled))
    }
    fn views(&self, format: &str) -> Vec<SourceView> {
        let mut views = vec![SourceView {
            format: RAW,
            evidence: "All bytes of the image, including unallocated space.",
            reader: || Box::new(Self { view: View::Raw }),
            check: None,
        }];
        if matches!(format, ISO | UDF | GPT | MBR | APM) {
            views.extend(other_views(format));
        }
        if format == apfs::APFS {
            views.push(SourceView {
                format: apfs::SNAPSHOTS,
                evidence: "The snapshots of the volumes, each with its files of that time.",
                reader: || {
                    Box::new(Self {
                        view: View::Snapshots,
                    })
                },
                check: Some(|source, meter, limits, cancel| {
                    look(source, meter, limits, cancel, apfs::has_snapshots)
                }),
            });
        }
        if format == BTRFS {
            views.push(SourceView {
                format: SUBVOLUMES,
                evidence: "All subvolumes and snapshots, each in its folder.",
                reader: || {
                    Box::new(Self {
                        view: View::Subvolumes,
                    })
                },
                check: Some(|source, meter, limits, cancel| {
                    look(source, meter, limits, cancel, btrfs::has_others)
                }),
            });
        }
        views
    }
    fn recognizes_after_program(&self, prefix: &[u8]) -> bool {
        squashfs::program::is_program(prefix)
    }
    fn locate_after_program(
        &self,
        file: &std::fs::File,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        _: &OpenProgressSink,
    ) -> Result<ProgramSearch, ArchiveError> {
        squashfs::program::locate(file, limits, cancel)
    }
    fn meters_reads(&self) -> bool {
        true
    }
    fn reads_mapped(&self) -> bool {
        true
    }
    fn open_mapped(
        &self,
        source: Arc<dyn ReadSource>,
        meter: &ReadMeter,
        names: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        let origin = Arc::clone(
            source
                .image_origin()
                .ok_or_else(|| bad("missing disk origin"))?,
        );
        let whole = Span::whole(source.len());
        let mut ix = Index::from_source(
            source,
            origin.path.clone(),
            meter.clone(),
            limits,
            cancel,
            progress,
        );
        ix.policy = names.clone();
        let head = self.head(&mut ix, whole)?;
        // No password comes with a mapped source, so asking for one would
        // not end.
        if udif::is_encrypted(&head) {
            return Err(ArchiveError::Unsupported(
                "Extract this encrypted DMG, and open the copy.".into(),
            ));
        }
        self.open_index(ix, whole, origin, head, Beside::Alone, None)
    }
    fn reads_windows(&self) -> bool {
        true
    }
    fn needs_sidecars(&self, format: &str) -> bool {
        disc::is_set(format) || format == ISZ || uses_partitions(format) || is_linked(format)
    }
    fn reads_siblings(&self) -> bool {
        true
    }
    /// A disk image in an archive, as in an OVA file, finds the other files
    /// of its disk there.
    fn open_with_siblings(
        &self,
        source: Arc<dyn ReadSource>,
        siblings: &Siblings<'_>,
        meter: &ReadMeter,
        names: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        let origin = SetSource::new(&source)?
            .image_origin()
            .cloned()
            .ok_or_else(|| {
                ArchiveError::Unsupported(
                    "ArcForge reads this disk image from a file, not from a stream.".into(),
                )
            })?;
        let whole = Span::whole(source.len());
        let mut ix = Index::from_source(
            source,
            origin.path.clone(),
            meter.clone(),
            limits,
            cancel,
            progress,
        );
        ix.policy = names.clone();
        let head = self.head(&mut ix, whole)?;
        self.open_index(ix, whole, origin, head, Beside::Archive(siblings), password)
    }
    fn open(
        &self,
        source: ProviderSource,
        names: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
    ) -> Result<OpenedArchive, ArchiveError> {
        let progress = OpenProgressSink::default();
        self.open_region(
            source, None, None, names, limits, cancel, password, &progress,
        )
    }
    /// Disc descriptors and split ISZ images resolve neighbors through `sidecars`.
    fn open_with_sidecars(
        &self,
        source: ProviderSource,
        placement: ArchivePlacement,
        sidecars: Option<&SidecarAccess>,
        names: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<Option<OpenedArchive>, ArchiveError> {
        let window = match placement {
            ArchivePlacement::Whole => None,
            ArchivePlacement::AfterProgram { start: None } => return Ok(None),
            ArchivePlacement::AfterProgram { start: Some(start) } => {
                let length = source.file.metadata()?.len();
                let rest = length
                    .checked_sub(start)
                    .ok_or(ArchiveError::SourceChanged)?;
                Some(SourceWindow::new(start, rest)?)
            }
        };
        self.open_region(
            source, window, sidecars, names, limits, cancel, password, progress,
        )
        .map(Some)
    }
    fn open_window(
        &self,
        mut source: ProviderSource,
        window: SourceWindow,
        meter: &ReadMeter,
        names: &FilenamePolicy,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
        password: Option<&ArchivePassword>,
        progress: &OpenProgressSink,
    ) -> Result<OpenedArchive, ArchiveError> {
        source.meter = meter.clone();
        self.open_region(
            source,
            Some(window),
            None,
            names,
            limits,
            cancel,
            password,
            progress,
        )
    }
}

/// Look for a view with an index from which nothing is opened, so that it
/// needs no path to keep.
fn look(
    source: Arc<dyn ReadSource>,
    meter: &ReadMeter,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    find: impl FnOnce(&mut Index<'_>, Span) -> Result<bool, ArchiveError>,
) -> Result<bool, ArchiveError> {
    let whole = Span::whole(source.len());
    let progress = OpenProgressSink::default();
    let path = std::path::PathBuf::new();
    let mut ix = Index::from_source(source, path, meter.clone(), limits, cancel, &progress);
    find(&mut ix, whole)
}

const MAC_TREE: &str = "The file system for the Mac on the same disc.";

/// The other tables of an image that has several, and the boot images and other
/// file systems of an optical disc.
fn other_views(format: &str) -> Vec<SourceView> {
    let views = [
        SourceView {
            format: GPT,
            evidence: "A GUID partition table beside the main content of the image.",
            reader: || {
                Box::new(DiskProvider {
                    view: View::Table(GPT),
                })
            },
            check: Some(|source, meter, limits, cancel| {
                look(source, meter, limits, cancel, gpt::is_present)
            }),
        },
        SourceView {
            format: MBR,
            evidence: "The partitions in the first sector of the image.",
            reader: || {
                Box::new(DiskProvider {
                    view: View::Table(MBR),
                })
            },
            check: Some(|source, meter, limits, cancel| {
                look(source, meter, limits, cancel, |ix, whole| {
                    let head = ix.read(whole.part(0, 512)?)?;
                    Ok(mbr::is_present(&head, whole.len / 512))
                })
            }),
        },
        SourceView {
            format: APM,
            evidence: "An Apple partition map beside the main content of the image.",
            reader: || {
                Box::new(DiskProvider {
                    view: View::Table(APM),
                })
            },
            check: Some(|source, meter, limits, cancel| {
                look(source, meter, limits, cancel, |ix, whole| {
                    let head = ix.read(whole.part(0, 512)?)?;
                    apple::is_present(ix, whole, &head)
                })
            }),
        },
        SourceView {
            format: BOOT,
            evidence: "The images that a computer starts from the disc.",
            reader: || Box::new(DiskProvider { view: View::Boot }),
            check: Some(|source, meter, limits, cancel| {
                look(source, meter, limits, cancel, optical::has_boot)
            }),
        },
        SourceView {
            format: SESSIONS,
            evidence: "The disc as it was after each session before the last one.",
            reader: || {
                Box::new(DiskProvider {
                    view: View::Sessions,
                })
            },
            check: Some(|source, meter, limits, cancel| {
                look(source, meter, limits, cancel, optical::has_sessions)
            }),
        },
        SourceView {
            format: ISO,
            evidence: "The ISO 9660 file system of the same disc.",
            reader: || {
                Box::new(DiskProvider {
                    view: View::Tree(ISO),
                })
            },
            check: Some(|source, meter, limits, cancel| {
                look(source, meter, limits, cancel, optical::has_primary)
            }),
        },
        SourceView {
            format: UDF,
            evidence: "The UDF file system of the same disc.",
            reader: || {
                Box::new(DiskProvider {
                    view: View::Tree(UDF),
                })
            },
            check: Some(|source, meter, limits, cancel| {
                look(source, meter, limits, cancel, optical::has_udf)
            }),
        },
        SourceView {
            format: hfs::HFS,
            evidence: MAC_TREE,
            reader: || {
                Box::new(DiskProvider {
                    view: View::Tree(hfs::HFS),
                })
            },
            check: Some(|source, meter, limits, cancel| {
                look(source, meter, limits, cancel, |ix, whole| {
                    Ok(hfs::find(ix, whole)? == Some(hfs::HFS))
                })
            }),
        },
        SourceView {
            format: hfs::HFSPLUS,
            evidence: MAC_TREE,
            reader: || {
                Box::new(DiskProvider {
                    view: View::Tree(hfs::HFSPLUS),
                })
            },
            check: Some(|source, meter, limits, cancel| {
                look(source, meter, limits, cancel, |ix, whole| {
                    Ok(hfs::find(ix, whole)? == Some(hfs::HFSPLUS))
                })
            }),
        },
    ];
    let disc = matches!(format, ISO | UDF);
    views
        .into_iter()
        .filter(|view| view.format != format && (disc || is_table(view.format)))
        .collect()
}

/// The table for each byte of eight that are taken at a time.
const CRC32C: [[u32; 256]; 8] = {
    let mut tables = [[0; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let mut r = i as u32;
        let mut n = 0;
        while n < 8 {
            r = if r & 1 != 0 {
                (r >> 1) ^ 0x82f6_3b78
            } else {
                r >> 1
            };
            n += 1;
        }
        tables[0][i] = r;
        i += 1;
    }
    let mut n = 1;
    while n < 8 {
        let mut i = 0;
        while i < 256 {
            let r = tables[n - 1][i];
            tables[n][i] = tables[0][(r & 0xff) as usize] ^ (r >> 8);
            i += 1;
        }
        n += 1;
    }
    tables
};

/// Update the uncomplemented CRC-32C state.
fn crc32c(seed: u32, bytes: &[u8]) -> u32 {
    let (blocks, rest) = bytes.as_chunks::<8>();
    let state = blocks.iter().fold(seed, |state, block| {
        let block = (u64::from_le_bytes(*block) ^ u64::from(state)).to_le_bytes();
        let tables = CRC32C.iter().rev();
        tables
            .zip(block)
            .fold(0, |sum, (table, byte)| sum ^ table[usize::from(byte)])
    });
    rest.iter().fold(state, |v, &b| {
        CRC32C[0][usize::from(v as u8 ^ b)] ^ (v >> 8)
    })
}

fn be64(b: &[u8], i: usize) -> u64 {
    u64::from_be_bytes(b[i..i + 8].try_into().expect("eight-byte field"))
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

/// Why a partition of a cut image is not read.
const CUT: &str = "The image ends before the end of this partition.";

/// Say how many partitions of a table are cut.
fn cut_partitions(ix: &mut Index<'_>, count: u64) {
    if count != 0 {
        ix.damaged(format!(
            "The image ends before the data of {count} {}.",
            if count == 1 {
                "partition"
            } else {
                "partitions"
            }
        ));
    }
}

struct Partition<'a> {
    number: u64,
    label: &'a str,
    original: &'a [u8],
    kind: String,
    sector: u64,
    span: Span,
    /// Why its data cannot be read.
    missing: Option<&'static str>,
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
        let data = match self.missing {
            None => Piece::Source(self.span),
            Some(reason) => Piece::NotRead {
                reason: reason.into(),
                size: (self.span.len != 0).then_some(self.span.len),
                damaged: true,
            },
        };
        ix.add(path, self.original, self.span.at, vec![data], details)?;
        Ok(())
    }
}
